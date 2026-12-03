#![cfg(feature = "native")]

use mesh_connect::native::{DeviceIdentity, PqcEndpoint};
use serde_json::{Value, json};
use std::time::Duration;

/// This qualification needs real interface enumeration. A container that
/// prohibits netlink cannot publish a genuine address for a wildcard bind.
/// Run explicitly on a native host; never replace its routes with loopback.
#[tokio::test]
#[ignore = "requires native interface discovery; run on a host with network monitoring available"]
async fn wildcard_listener_waits_for_real_routes_before_publishing() {
    tokio::time::timeout(Duration::from_secs(45), async {
        let identity = DeviceIdentity::generate().unwrap();
        let server = PqcEndpoint::server(
            &identity,
            "0.0.0.0:0".parse().unwrap(),
            vec![],
            "bluefin/installation-interface/1",
        )
        .await
        .expect("wildcard startup must await actual interface publication");
        let address = server.server_address().unwrap();
        assert!(!address.direct_addresses.is_empty());
        assert!(
            address
                .direct_addresses
                .iter()
                .all(|route| !route.ip().is_unspecified()
                    && !route.ip().is_multicast()
                    && route.port() != 0)
        );
        let accepting = server.clone();
        let worker = tokio::spawn(async move {
            let mut channel = accepting.accept().await.unwrap();
            let value: Value = channel.receive().await.unwrap();
            channel.send(&value).await.unwrap();
            // Keep the response live until the client acknowledges receipt.
            assert_eq!(channel.receive::<Value>().await.unwrap()["received"], true);
            channel.close().await;
        });
        let client = PqcEndpoint::client(&DeviceIdentity::generate().unwrap())
            .await
            .unwrap();
        let mut channel = client.connect_server(&address).await.unwrap();
        channel.send(&json!({ "published": true })).await.unwrap();
        assert_eq!(channel.receive::<Value>().await.unwrap()["published"], true);
        channel.send(&json!({ "received": true })).await.unwrap();
        worker.await.unwrap();
        channel.close().await;
        client.close().await;
        server.close().await;
    })
    .await
    .expect("native interface discovery and connection must be bounded");
}
