#![cfg(all(feature = "native", feature = "images"))]

use mesh_connect::{
    Error, QrTheme, decode_qr_image,
    native::{
        DeviceIdentity, RelayPolicy,
        device_link::{ClaimAction, ClaimState, DeviceLinkHost, claim},
    },
    qr_png_for_text,
};

#[tokio::test]
async fn displayed_invitation_delivers_one_durable_receipt_and_can_be_replaced() {
    let issuer = DeviceIdentity::from_seed([22; 32]).unwrap();
    let first = DeviceIdentity::from_seed([23; 32]).unwrap();
    let second = DeviceIdentity::from_seed([24; 32]).unwrap();
    let bind = ([127, 0, 0, 1], 0).into();
    let host = DeviceLinkHost::issue_with_lifetime(&issuer, bind, Vec::new(), 7_200)
        .await
        .unwrap();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let remaining = host.invitation().expires_at_unix_ms as u128 - now_ms;
    assert!((7_190_000..=7_200_000).contains(&remaining));
    let code = host.invitation().to_code().unwrap();
    let link = format!("bluefin://connect/{code}");
    let images = [QrTheme::bluefin_light(), QrTheme::bluefin_dark()].map(|theme| {
        let image = qr_png_for_text(&link, &theme).unwrap();
        decode_qr_image(&image).unwrap()
    });
    assert_eq!(images[0].invitation_id, images[1].invitation_id);
    let policy = RelayPolicy::direct_only;
    let (one, two) = tokio::join!(
        claim(&images[0], &first, policy(), [1; 16], ClaimAction::Prepare),
        claim(&images[1], &second, policy(), [2; 16], ClaimAction::Prepare),
    );
    let (winner, loser, id, issuer_peer) = match (one, two) {
        (Ok((ClaimState::Prepared, peer)), Err(_)) => (&first, &second, [1; 16], peer),
        (Err(_), Ok((ClaimState::Prepared, peer))) => (&second, &first, [2; 16], peer),
        _ => panic!("exactly one device may prepare a claim"),
    };
    assert_eq!(issuer_peer.certificate_sha256, issuer.certificate_sha256());
    assert_eq!(
        issuer_peer.endpoint_id,
        issuer.listener_endpoint_id().unwrap()
    );
    let issued = host.status().unwrap();
    assert!(issued.peer.is_none());
    assert!(!issued.replaceable);

    let invite = &images[0];
    let (wrong_device, wrong_request) = tokio::join!(
        claim(invite, loser, policy(), id, ClaimAction::Confirm),
        claim(invite, winner, policy(), [3; 16], ClaimAction::Confirm),
    );
    assert!(wrong_device.is_err());
    assert!(wrong_request.is_err());
    assert_eq!(
        claim(invite, winner, policy(), id, ClaimAction::Confirm)
            .await
            .unwrap(),
        (ClaimState::Pending, issuer_peer)
    );

    // The last status was issued. Retire must still see the racing confirm.
    let sealed = host.seal(None).unwrap();
    let peer = sealed.peer.unwrap();
    assert_eq!(peer.endpoint_id, winner.listener_endpoint_id().unwrap());
    assert_eq!(peer.certificate_sha256, winner.certificate_sha256());
    assert!(!sealed.replaceable);
    assert!(host.seal(Some(issuer_peer)).is_err());
    assert_eq!(
        claim(invite, winner, policy(), id, ClaimAction::Confirm)
            .await
            .unwrap()
            .0,
        ClaimState::Pending
    );

    assert!(!host.seal(Some(peer)).unwrap().replaceable);
    // A dropped confirm response is recoverable until the recipient has saved it.
    for _ in 0..2 {
        assert_eq!(
            claim(invite, winner, policy(), id, ClaimAction::Confirm)
                .await
                .unwrap(),
            (ClaimState::Confirmed, issuer_peer)
        );
        assert!(!host.status().unwrap().replaceable);
    }
    assert!(
        claim(invite, loser, policy(), id, ClaimAction::Acknowledge)
            .await
            .is_err()
    );
    assert_eq!(
        claim(invite, winner, policy(), id, ClaimAction::Acknowledge)
            .await
            .unwrap()
            .0,
        ClaimState::Confirmed
    );
    let settled = host.seal(Some(peer)).unwrap();
    assert!(settled.replaceable);
    assert_eq!(settled.peer, Some(peer));

    let mut expired = invite.clone();
    expired.expires_at_unix_ms = 1;
    assert!(matches!(
        claim(&expired, winner, policy(), id, ClaimAction::Confirm).await,
        Err(Error::Expired)
    ));
    host.retire().await;
    let fresh = DeviceLinkHost::issue(&issuer, bind, Vec::new())
        .await
        .unwrap();
    assert_ne!(fresh.invitation().invitation_id, invite.invitation_id);
    assert!(fresh.status().unwrap().peer.is_none());
    assert_eq!(
        claim(
            fresh.invitation(),
            loser,
            policy(),
            [4; 16],
            ClaimAction::Prepare
        )
        .await
        .unwrap()
        .0,
        ClaimState::Prepared
    );
    fresh.retire().await;
}

#[tokio::test]
async fn a_standalone_qr_can_link_locally_while_the_relay_is_unavailable() {
    // Hold the configured port open without implementing relay registration.
    let unavailable = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let relay = format!("https://{}/", unavailable.local_addr().unwrap());
    let issuer = DeviceIdentity::from_seed([27; 32]).unwrap();
    let recipient = DeviceIdentity::from_seed([28; 32]).unwrap();
    let host = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        DeviceLinkHost::issue(&issuer, ([127, 0, 0, 1], 0).into(), vec![relay]),
    )
    .await
    .expect("a configured relay must not block a direct device link")
    .unwrap();
    let link = format!("bluefin://connect/{}", host.invitation().to_code().unwrap());
    let png = qr_png_for_text(&link, &QrTheme::bluefin_light()).unwrap();
    let invitation = decode_qr_image(&png).unwrap();
    assert!(invitation.relay_urls.is_empty());
    let policy = RelayPolicy::direct_only;
    let request = [5; 16];
    let (prepared, owner) = claim(
        &invitation,
        &recipient,
        policy(),
        request,
        ClaimAction::Prepare,
    )
    .await
    .unwrap();
    assert_eq!(prepared, ClaimState::Prepared);
    assert_eq!(owner.endpoint_id, issuer.listener_endpoint_id().unwrap());
    assert_eq!(
        claim(
            &invitation,
            &recipient,
            policy(),
            request,
            ClaimAction::Confirm
        )
        .await
        .unwrap()
        .0,
        ClaimState::Pending
    );
    let peer = host.seal(None).unwrap().peer.unwrap();
    assert_eq!(peer.endpoint_id, recipient.listener_endpoint_id().unwrap());
    host.seal(Some(peer)).unwrap();
    assert_eq!(
        claim(
            &invitation,
            &recipient,
            policy(),
            request,
            ClaimAction::Confirm
        )
        .await
        .unwrap(),
        (ClaimState::Confirmed, owner)
    );
    assert_eq!(
        claim(
            &invitation,
            &recipient,
            policy(),
            request,
            ClaimAction::Acknowledge
        )
        .await
        .unwrap()
        .0,
        ClaimState::Confirmed
    );
    assert!(host.status().unwrap().replaceable);
    host.retire().await;
}

#[tokio::test]
async fn retirement_winning_before_confirm_prevents_a_first_link() {
    let issuer = DeviceIdentity::from_seed([25; 32]).unwrap();
    let recipient = DeviceIdentity::from_seed([26; 32]).unwrap();
    let host = DeviceLinkHost::issue(&issuer, ([127, 0, 0, 1], 0).into(), Vec::new())
        .await
        .unwrap();
    let invite = host.invitation();
    let policy = RelayPolicy::direct_only;
    let id = [17; 16];
    assert_eq!(
        claim(invite, &recipient, policy(), id, ClaimAction::Prepare)
            .await
            .unwrap()
            .0,
        ClaimState::Prepared
    );
    let sealed = host.seal(None).unwrap();
    assert!(sealed.replaceable);
    assert!(sealed.peer.is_none());
    assert!(
        claim(invite, &recipient, policy(), id, ClaimAction::Confirm)
            .await
            .is_err()
    );
    assert!(host.status().unwrap().peer.is_none());
    host.retire().await;
}
