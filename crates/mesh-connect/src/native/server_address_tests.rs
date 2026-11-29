//! Public descriptor regression for a configured relay temporarily losing its home.
//! The real endpoint stays loopback-only so this offline fixture contacts no relay.
use super::*;

#[tokio::test]
async fn server_address_retains_configured_relays_without_a_live_home() {
    let identity = DeviceIdentity::from_seed([113; 32]).unwrap();
    let mut server = PqcEndpoint::server(
        &identity,
        "127.0.0.1:0".parse().unwrap(),
        Vec::new(),
        "bluefin/connect/1",
    )
    .await
    .unwrap();
    let direct_only = server.server_address().unwrap();
    let had_live_home = server.endpoint.addr().relay_urls().next().is_some();

    // Model the moment after a home-relay connection disappears: configuration
    // remains known, but the endpoint's live address advertises no relay.
    // This changes only fixture metadata, not the endpoint's network transports.
    let primary = "https://a-relay.example/".to_owned();
    let alternate = "https://b-relay.example/".to_owned();
    server.relay_policy = RelayPolicy::allowlist(vec![alternate.clone(), primary.clone()]).unwrap();
    let advertised = server.server_address();
    server.close().await;

    assert!(!had_live_home);
    assert!(direct_only.relay_urls.is_empty());
    let advertised = advertised.unwrap();
    assert_eq!(
        advertised.relay_urls,
        vec![primary.clone(), alternate.clone()],
        "saved server addresses must retain every configured relay hint during home-relay loss"
    );
    assert_eq!(advertised.endpoint_id, direct_only.endpoint_id);
    assert_eq!(
        advertised.server_certificate_sha256,
        direct_only.server_certificate_sha256
    );
    advertised.validate().unwrap();
    let stored = serde_json::to_vec(&advertised).unwrap();
    let persisted: ServerAddress = serde_json::from_slice(&stored).unwrap();
    assert_eq!(persisted, advertised);
    persisted.validate().unwrap();

    // A server-provided fallback is still only a hint. The client must
    // independently approve it, and its broader policy cannot add new routes.
    let relay_only = ServerAddress {
        direct_addresses: Vec::new(),
        ..persisted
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
