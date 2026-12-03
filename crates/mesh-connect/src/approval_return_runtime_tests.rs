use super::*;
use crate::approval_return::{Action, Claim, approval_hash};

struct Fixture {
    receiver: DeviceIdentity,
    sender: DeviceIdentity,
    nonce: [u8; 32],
    host: ApprovalReturnHost,
    approval: ConnectInvite,
}
impl Fixture {
    async fn new() -> Self {
        // Each concurrently running fixture represents a different installation.
        // A repeated identity would contend for the same live protocol lease.
        let receiver = DeviceIdentity::generate().unwrap();
        let sender = DeviceIdentity::generate().unwrap();
        let nonce = [203; 32];
        let host = ApprovalReturnHost::prepare(
            &receiver,
            "Living Room TV".into(),
            nonce,
            ([127, 0, 0, 1], 0).into(),
            Vec::new(),
        )
        .await
        .unwrap();
        let approval = approval(host.request().expires_at_unix_ms);
        Self {
            receiver,
            sender,
            nonce,
            host,
            approval,
        }
    }
}
fn approval(expires: u64) -> ConnectInvite {
    ConnectInvite {
        authority_id: [31; 32],
        authority_generation: 1,
        authority_epoch: [32; 32],
        endpoint_id: [33; 32],
        server_certificate_sha256: [34; 32],
        invitation_id: [35; 32],
        secret: [36; 32],
        expires_at_unix_ms: expires,
        service: "bluefin/connect/1".into(),
        intent: InviteIntent::DeviceApproval,
        account_hint: Some([37; 32]),
        relay_urls: Vec::new(),
        direct_addresses: vec![([127, 0, 0, 1], 9).into()],
    }
}
async fn sender(f: &Fixture, id: [u8; 32]) -> (PqcEndpoint, Delivery) {
    let mut context = Vec::from(f.host.request().request_hash().unwrap());
    context.extend_from_slice(&id);
    let identity = derive_identity(&f.sender, b"sender", &context).unwrap();
    let delivery = Delivery {
        request_hash: f.host.request().request_hash().unwrap(),
        delivery_id: id,
        approval_hash: approval_hash(&f.approval).unwrap(),
        code: f.approval.to_code().unwrap(),
        recipient_fingerprint: f.host.request().recipient_fingerprint,
        sender_endpoint_id: identity.listener_endpoint_id().unwrap(),
        sender_certificate_sha256: identity.certificate_sha256(),
    };
    (PqcEndpoint::client(&identity).await.unwrap(), delivery)
}
async fn wait_state(host: &ApprovalReturnHost, expected: ReceiveState) {
    timeout(Duration::from_secs(5), async {
        while host.status().unwrap().state != expected {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}
async fn drop_receipt(
    endpoint: &PqcEndpoint,
    host: &ApprovalReturnHost,
    delivery: &Delivery,
    action: Action,
    expected: ReceiveState,
) {
    let invite = host.request().return_invitation.as_ref().unwrap();
    let mut connection = endpoint.connect(invite).await.unwrap();
    connection
        .send(&Claim {
            invitation_id: invite.invitation_id,
            secret: invite.secret,
            delivery: delivery.clone(),
            action,
        })
        .await
        .unwrap();
    wait_state(host, expected).await;
    // This is an actual authenticated exchange whose response is not read.
    connection.close().await;
}

#[tokio::test]
async fn pq_approval_return_persists_before_ack_and_recovers_dropped_ack_and_receiver_restart() {
    let f = Fixture::new().await;
    let request = f.host.request().clone();
    let return_invite = request.return_invitation.as_ref().unwrap();
    assert_ne!(
        return_invite.endpoint_id,
        f.receiver.listener_endpoint_id().unwrap()
    );
    assert_ne!(
        return_invite.server_certificate_sha256,
        f.receiver.certificate_sha256()
    );
    let id = [204; 32];
    let (endpoint, exact) = sender(&f, id).await;
    drop_receipt(
        &endpoint,
        &f.host,
        &exact,
        Action::Offer,
        ReceiveState::Received,
    )
    .await;
    endpoint.close().await;
    assert_eq!(
        deliver(
            &request,
            &f.approval,
            &f.sender,
            RelayPolicy::direct_only(),
            id
        )
        .await
        .unwrap()
        .state,
        DeliveryState::Pending
    );
    let received = f.host.status().unwrap().delivery.unwrap();
    assert!(received == exact);
    let mut competing = received.clone();
    competing.delivery_id = [205; 32];
    assert!(f.host.mark_persisted(&competing).is_err());
    f.host.mark_persisted(&received).unwrap();
    // Lose a real final acknowledgement response, then retry the same tuple.
    let (endpoint, _) = sender(&f, id).await;
    drop_receipt(
        &endpoint,
        &f.host,
        &exact,
        Action::Acknowledge,
        ReceiveState::Acknowledged,
    )
    .await;
    endpoint.close().await;
    assert_eq!(
        deliver(
            &request,
            &f.approval,
            &f.sender,
            RelayPolicy::direct_only(),
            id
        )
        .await
        .unwrap()
        .state,
        DeliveryState::Acknowledged
    );
    let bind = return_invite.direct_addresses[0];
    f.host.retire().await;
    assert!(ApprovalReturnHost::verify_resume(&f.receiver, &request, [1; 32], &[]).is_err());
    let restored = ApprovalReturnHost::resume(
        &f.receiver,
        request.clone(),
        f.nonce,
        bind,
        Vec::new(),
        Some(received),
    )
    .await
    .unwrap();
    assert_eq!(restored.status().unwrap().state, ReceiveState::Persisted);
    assert_eq!(
        deliver(
            &request,
            &f.approval,
            &f.sender,
            RelayPolicy::direct_only(),
            id
        )
        .await
        .unwrap()
        .state,
        DeliveryState::Acknowledged
    );
    restored.retire().await;
}

#[tokio::test]
async fn pq_approval_return_rejects_competing_sender_id_code_fingerprint_and_intent() {
    let f = Fixture::new().await;
    let request = f.host.request().clone();
    let invite = request.return_invitation.as_ref().unwrap();
    let (endpoint, exact) = sender(&f, [206; 32]).await;
    assert_eq!(
        exchange(&endpoint, invite, &exact, Action::Offer, &|| true)
            .await
            .unwrap()
            .state,
        DeliveryState::Pending
    );
    let stranger = DeviceIdentity::from_seed([207; 32]).unwrap();
    assert!(
        deliver(
            &request,
            &f.approval,
            &stranger,
            RelayPolicy::direct_only(),
            [206; 32]
        )
        .await
        .is_err()
    );
    for kind in [
        "id",
        "code",
        "fingerprint",
        "intent",
        "request_hash",
        "approval_hash",
    ] {
        let mut changed = exact.clone();
        match kind {
            "id" => changed.delivery_id = [208; 32],
            "code" | "intent" => {
                let mut invite = f.approval.clone();
                if kind == "code" {
                    invite.invitation_id = [209; 32];
                } else {
                    invite.intent = InviteIntent::DeviceConnect;
                }
                changed.code = invite.to_code().unwrap();
                changed.approval_hash = approval_hash(&invite).unwrap();
            }
            "fingerprint" => changed.recipient_fingerprint = [210; 32],
            "request_hash" => changed.request_hash = [211; 32],
            _ => changed.approval_hash = [212; 32],
        }
        assert!(
            exchange(&endpoint, invite, &changed, Action::Offer, &|| true)
                .await
                .is_err(),
            "{kind}"
        );
        assert!(
            f.host.status().unwrap().delivery.as_ref() == Some(&exact),
            "{kind}"
        );
    }
    endpoint.close().await;
    f.host.retire().await;
}

#[tokio::test]
async fn pq_approval_return_cancellation_and_expiry_never_ack_an_unsaved_approval() {
    let f = Fixture::new().await;
    let request = f.host.request().clone();
    let (endpoint, exact) = sender(&f, [213; 32]).await;
    let invite = request.return_invitation.as_ref().unwrap();
    assert!(
        exchange(&endpoint, invite, &exact, Action::Acknowledge, &|| true)
            .await
            .is_err()
    );
    assert_eq!(f.host.status().unwrap().state, ReceiveState::Waiting);
    assert_eq!(
        exchange(&endpoint, invite, &exact, Action::Offer, &|| true)
            .await
            .unwrap()
            .state,
        DeliveryState::Pending
    );
    f.host.cancel().unwrap();
    assert!(f.host.mark_persisted(&exact).is_err());
    assert!(
        exchange(&endpoint, invite, &exact, Action::Offer, &|| true)
            .await
            .is_err()
    );
    assert_eq!(f.host.status().unwrap().state, ReceiveState::Cancelled);
    let mut expired = request.clone();
    expired.issued_at_unix_ms = 1;
    expired.expires_at_unix_ms = 2;
    expired
        .return_invitation
        .as_mut()
        .unwrap()
        .expires_at_unix_ms = 2;
    let mut expired_approval = f.approval.clone();
    expired_approval.expires_at_unix_ms = expired.expires_at_unix_ms;
    assert!(matches!(
        deliver(
            &expired,
            &expired_approval,
            &f.sender,
            RelayPolicy::direct_only(),
            [213; 32]
        )
        .await,
        Err(Error::Expired)
    ));
    let mut approval = f.approval.clone();
    approval.expires_at_unix_ms += 1;
    assert!(
        deliver(
            &request,
            &approval,
            &f.sender,
            RelayPolicy::direct_only(),
            [213; 32]
        )
        .await
        .is_err()
    );
    endpoint.close().await;
    f.host.retire().await;
}

#[tokio::test]
async fn pq_approval_return_owner_fence_prevents_a_queued_delivery() {
    let f = Fixture::new().await;
    assert!(matches!(
        deliver_when(
            f.host.request(),
            &f.approval,
            &f.sender,
            RelayPolicy::direct_only(),
            [214; 32],
            || false
        )
        .await,
        Err(Error::Closed)
    ));
    assert_eq!(f.host.status().unwrap().state, ReceiveState::Waiting);
    assert!(f.host.status().unwrap().delivery.is_none());
    f.host.retire().await;
}

#[tokio::test]
async fn pq_approval_return_idle_claims_release_all_slots_within_the_connection_budget() {
    let f = Fixture::new().await;
    let invite = f.host.request().return_invitation.as_ref().unwrap();
    let mut endpoints = Vec::new();
    let mut connections = Vec::new();
    for seed in 221..=224 {
        let endpoint = PqcEndpoint::client(&DeviceIdentity::from_seed([seed; 32]).unwrap())
            .await
            .unwrap();
        connections.push(endpoint.connect(invite).await.unwrap());
        endpoints.push(endpoint);
    }
    timeout(Duration::from_secs(14), async {
        for connection in &mut connections {
            assert!(connection.receive::<Receipt>().await.is_err());
        }
    })
    .await
    .expect("idle authenticated peers must not occupy the four slots for five minutes");
    assert_eq!(f.host.status().unwrap().state, ReceiveState::Waiting);
    for mut connection in connections {
        connection.close().await;
    }
    for endpoint in endpoints {
        endpoint.close().await;
    }
    assert_eq!(
        deliver(
            f.host.request(),
            &f.approval,
            &f.sender,
            RelayPolicy::direct_only(),
            [225; 32]
        )
        .await
        .unwrap()
        .state,
        DeliveryState::Pending
    );
    f.host.retire().await;
}

#[tokio::test]
async fn saved_approval_delivery_remains_structurally_verifiable_after_both_deadlines() {
    let f = Fixture::new().await;
    let (endpoint, mut delivery) = sender(&f, [226; 32]).await;
    let mut request = f.host.request().clone();
    request.issued_at_unix_ms = 1;
    request.expires_at_unix_ms = 300_001;
    request
        .return_invitation
        .as_mut()
        .unwrap()
        .expires_at_unix_ms = request.expires_at_unix_ms;
    let mut approval = f.approval.clone();
    approval.expires_at_unix_ms = 300_000;
    delivery.request_hash = request.request_hash().unwrap();
    delivery.code = approval.to_code().unwrap();
    delivery.approval_hash = approval_hash(&approval).unwrap();
    delivery.validate_bindings(&request).unwrap();
    assert!(matches!(
        delivery.validate(&request, 300_001),
        Err(Error::Expired)
    ));
    let mut changed = delivery.clone();
    changed.recipient_fingerprint[0] ^= 1;
    assert!(changed.validate_bindings(&request).is_err());
    endpoint.close().await;
    f.host.retire().await;
}
