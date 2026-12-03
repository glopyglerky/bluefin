//! Saved /2 invitations keep approved relay routes through a cold relay start.
use super::*;
use iroh::{RelayUrl, Watcher};

/// Use the actual shared installation owner, then withdraw its configured
/// transport routes before issuing a code. The application policy is unchanged.
/// Only the explicitly approved relay is reinserted by the live case below.
async fn delayed_relay_listener(
    identity: &DeviceIdentity,
    relay_policy: RelayPolicy,
) -> PqcEndpoint {
    let endpoint = PqcEndpoint::bind_server(
        identity,
        "127.0.0.1:0".parse().unwrap(),
        relay_policy.allowed.iter().cloned().collect(),
        SERVICE,
    )
    .await
    .unwrap();
    for relay in &relay_policy.allowed {
        let url: RelayUrl = relay.parse().unwrap();
        assert!(endpoint.endpoint.remove_relay(&url).await.is_some());
    }
    let mut status = endpoint.endpoint.home_relay_status();
    tokio::time::timeout(Duration::from_secs(10), async {
        while status.get().iter().any(|relay| relay.is_connected()) {
            status.updated().await.unwrap();
        }
    })
    .await
    .expect("configured relay routes must be withdrawn before code issuance");
    endpoint
}

#[tokio::test]
async fn cold_peer_invitation_keeps_configured_hints_and_independent_relay_policy() {
    let primary = "https://a-relay.example/".to_owned();
    let alternate = "https://b-relay.example/".to_owned();
    let policy = RelayPolicy::allowlist(vec![alternate.clone(), primary.clone()]).unwrap();
    let endpoint =
        delayed_relay_listener(&DeviceIdentity::from_seed([120; 32]).unwrap(), policy).await;
    assert!(
        endpoint
            .endpoint
            .home_relay_status()
            .get()
            .iter()
            .all(|relay| !relay.is_connected())
    );
    let original = endpoint.server_address().unwrap();
    let retired = endpoint.clone();
    let host = DeviceLinkHost::issue_endpoint(endpoint, 60).await.unwrap();
    let saved = ConnectInvite::parse(&host.invitation().to_code().unwrap()).unwrap();
    host.retire().await;
    assert!(matches!(
        DeviceLinkHost::issue_endpoint(retired, 60).await,
        Err(Error::Closed)
    ));

    assert_eq!(
        saved.relay_urls,
        vec![primary.clone(), alternate.clone()],
        "an invite issued before relay registration must retain configured routes"
    );
    assert_eq!(saved.endpoint_id, original.endpoint_id);
    assert_eq!(
        saved.server_certificate_sha256,
        original.server_certificate_sha256
    );
    assert_eq!(saved.authority_id, original.endpoint_id);
    assert_eq!(saved.service, SERVICE);
    assert_eq!(saved.direct_addresses, original.direct_addresses);

    let relay_only = crate::ServerAddress {
        direct_addresses: Vec::new(),
        ..saved.server_address()
    };
    assert!(matches!(
        RelayPolicy::direct_only().validate_server_address(&relay_only),
        Err(Error::RelayNotAllowed)
    ));
    let restricted = RelayPolicy::allowlist(vec![alternate.clone()])
        .unwrap()
        .permitted_routes(&relay_only)
        .unwrap();
    assert_eq!(restricted.relay_urls, vec![alternate.clone()]);
    let broader = RelayPolicy::allowlist(vec![
        primary.clone(),
        alternate.clone(),
        "https://unannounced.example/".to_owned(),
    ])
    .unwrap()
    .permitted_routes(&relay_only)
    .unwrap();
    assert_eq!(broader.relay_urls, vec![primary, alternate]);
}

#[tokio::test]
#[ignore = "late relay registration proof requires an explicitly approved relay and its own source-bound Forge run"]
async fn saved_peer_invitation_connects_after_late_relay_registration() {
    let relay =
        std::env::var("BLUEFIN_TEST_RELAY_URL").expect("explicit independently approved relay URL");
    assert!(matches!(
        relay.as_str(),
        "https://use1-1.relay.n0.iroh.link./" | "https://usw1-1.relay.n0.iroh.link./"
    ));
    let policy = RelayPolicy::allowlist(vec![relay.clone()]).unwrap();
    let identity = DeviceIdentity::generate().unwrap();
    let endpoint = delayed_relay_listener(&identity, policy.clone()).await;
    let registrar = endpoint.endpoint.clone();
    assert!(
        registrar
            .home_relay_status()
            .get()
            .iter()
            .all(|status| !status.is_connected())
    );
    let host = DeviceLinkHost::issue_endpoint(endpoint, 180).await.unwrap();
    let encoded = host.invitation().to_code().unwrap();
    let saved = ConnectInvite::parse(&encoded).unwrap();
    let result: std::result::Result<(), String> = async {
        if saved.relay_urls != vec![relay.clone()] {
            return Err("saved peer code lost its approved cold-start relay".into());
        }
        let url: RelayUrl = relay.parse().unwrap();
        let configured = policy.mode().unwrap().relay_map();
        let config = configured.get(&url).unwrap();
        registrar.insert_relay(url.clone(), config).await;
        tokio::time::timeout(Duration::from_secs(30), registrar.online())
            .await
            .map_err(|_| "the explicitly approved relay did not register")?;
        if !registrar
            .home_relay_status()
            .get()
            .iter()
            .any(|status| status.url() == &url && status.is_connected())
        {
            return Err("late registration did not reach the configured relay".into());
        }
        // Decode exactly the original code again; the saved routing hints are
        // neither rewritten nor refreshed after registration.
        let still_saved = ConnectInvite::parse(&encoded).unwrap();
        if still_saved != saved {
            return Err("saved invitation changed".into());
        }
        let remote = DeviceIdentity::generate().unwrap();
        let client = PqcEndpoint::relay_only_client(&remote, policy)
            .await
            .map_err(|error| format!("relay-only endpoint: {error:?}"))?;
        let exchange = async {
            let mut connection = client
                .connect(&still_saved)
                .await
                .map_err(|error| format!("saved code connection: {error:?}"))?;
            let relay_only = {
                let paths = connection.outer.paths();
                paths.iter().any(|path| path.is_relay()) && paths.iter().all(|path| path.is_relay())
            };
            let request_id = [121; 16];
            let response = async {
                if !relay_only {
                    return Err("peer proof used a direct transport".to_owned());
                }
                connection
                    .send(&Claim {
                        invitation_id: saved.invitation_id,
                        secret: saved.secret,
                        request_id,
                        action: ClaimAction::Prepare,
                    })
                    .await
                    .map_err(|error| format!("prepare: {error:?}"))?;
                let receipt: Receipt = connection
                    .receive()
                    .await
                    .map_err(|error| format!("receipt: {error:?}"))?;
                if receipt.invitation_id != saved.invitation_id
                    || receipt.request_id != request_id
                    || receipt.state != ClaimState::Prepared
                {
                    return Err("peer receipt binding differs".into());
                }
                Ok(())
            }
            .await;
            connection.close().await;
            response
        }
        .await;
        client.close().await;
        exchange
    }
    .await;
    host.retire().await;
    assert!(result.is_ok(), "{result:?}");
}
