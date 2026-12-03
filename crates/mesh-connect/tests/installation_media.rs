#![cfg(feature = "native")]

use mesh_connect::native::{
    DeviceIdentity, RelayPolicy,
    device_link::DeviceLinkHost,
    peer_media::{PeerMediaHost, PeerMediaReader, Recipient},
};
use std::time::Duration;

async fn share(owner: &DeviceIdentity, recipient: &DeviceIdentity, value: u8) -> PeerMediaHost {
    PeerMediaHost::start(
        owner,
        "127.0.0.1:0".parse().unwrap(),
        vec![],
        Recipient::from_device(recipient).unwrap(),
        [value; 32],
        Duration::from_secs(90),
        move |_, bytes| {
            bytes[0] = value;
            Ok(1)
        },
    )
    .await
    .expect("independently authorized media shares must coexist")
}

#[tokio::test]
async fn three_grants_keep_their_own_authority_on_one_installation_endpoint() {
    tokio::time::timeout(Duration::from_secs(25), async {
        let owner = DeviceIdentity::generate().unwrap();
        let b = DeviceIdentity::generate().unwrap();
        let c = DeviceIdentity::generate().unwrap();
        let first = share(&owner, &b, 41).await;
        let second = share(&owner, &b, 42).await;
        let third = share(&owner, &c, 43).await;
        assert_eq!(first.share().address, second.share().address);
        assert_eq!(first.share().address, third.share().address);

        let mut first_reader =
            PeerMediaReader::connect(&b, RelayPolicy::direct_only(), first.share())
                .await
                .unwrap();
        let mut second_reader =
            PeerMediaReader::connect(&b, RelayPolicy::direct_only(), second.share())
                .await
                .unwrap();
        let mut third_reader =
            PeerMediaReader::connect(&c, RelayPolicy::direct_only(), third.share())
                .await
                .unwrap();
        assert_eq!(first_reader.read(0, 1).await.unwrap(), [41]);
        assert_eq!(second_reader.read(0, 1).await.unwrap(), [42]);
        assert_eq!(third_reader.read(0, 1).await.unwrap(), [43]);

        // Knowing C's descriptor does not give B access to C's resource.
        let mut forwarded = PeerMediaReader::connect(&b, RelayPolicy::direct_only(), third.share())
            .await
            .unwrap();
        assert!(forwarded.read(0, 1).await.is_err());
        forwarded.close().await;
        assert_eq!(first_reader.read(0, 1).await.unwrap(), [41]);

        // A separate pairing listener shares the same installation. Retiring
        // that invitation must not interrupt its active media grants.
        let invitation = DeviceLinkHost::issue(&owner, "127.0.0.1:0".parse().unwrap(), vec![])
            .await
            .unwrap();
        assert_eq!(
            invitation.invitation().endpoint_id,
            first.share().address.endpoint_id
        );
        assert_eq!(
            invitation.invitation().direct_addresses,
            first.share().address.direct_addresses
        );
        invitation.retire().await;
        assert_eq!(third_reader.read(0, 1).await.unwrap(), [43]);

        first.revoke().await;
        assert!(first_reader.read(0, 1).await.is_err());
        first_reader.close().await;
        assert_eq!(second_reader.read(0, 1).await.unwrap(), [42]);
        assert_eq!(third_reader.read(0, 1).await.unwrap(), [43]);
        second_reader.close().await;
        second.revoke().await;
        assert_eq!(third_reader.read(0, 1).await.unwrap(), [43]);
        third_reader.close().await;
        third.revoke().await;
    })
    .await
    .expect("one grant's cleanup must not block the installation");
}
