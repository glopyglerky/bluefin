#![cfg(feature = "native")]

use mesh_connect::Error;
use mesh_connect::native::{
    DeviceIdentity, RelayPolicy,
    peer_media::{MAX_READ, PeerMediaHost, PeerMediaReader, Recipient},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

const AUDIO: &[u8] = b"first local bytes belong to only one authorized peer";

async fn host(tv: &DeviceIdentity, ttl: Duration, reads: Arc<AtomicUsize>) -> PeerMediaHost {
    PeerMediaHost::start(
        &DeviceIdentity::from_seed([1; 32]).unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        vec![],
        Recipient::from_device(tv).unwrap(),
        [9; 32],
        ttl,
        move |offset, buffer| {
            reads.fetch_add(1, Ordering::Relaxed);
            let tail = AUDIO.get(offset as usize..).unwrap_or_default();
            let size = tail.len().min(buffer.len());
            buffer[..size].copy_from_slice(&tail[..size]);
            Ok(size)
        },
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn peer_media_direct_reads_are_pairwise_and_revocable() {
    let tv = DeviceIdentity::from_seed([2; 32]).unwrap();
    let other = DeviceIdentity::from_seed([3; 32]).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let host = host(&tv, Duration::from_secs(90), reads.clone()).await;
    let share = host.share().clone();
    assert!(share.address.relay_urls.is_empty());
    assert!(!share.address.direct_addresses.is_empty());

    let mut known = PeerMediaReader::connect(&tv, RelayPolicy::direct_only(), &share)
        .await
        .unwrap();
    assert_eq!(known.read(0, 10).await.unwrap(), AUDIO[..10]);
    assert_eq!(known.read(10, MAX_READ).await.unwrap(), AUDIO[10..]);
    assert!(matches!(
        known.read(0, MAX_READ + 1).await,
        Err(Error::InvalidFields)
    ));

    let mut forwarded = PeerMediaReader::connect(&other, RelayPolicy::direct_only(), &share)
        .await
        .unwrap();
    assert!(matches!(
        forwarded.read(0, 10).await,
        Err(Error::Authentication)
    ));
    forwarded.close().await;

    known.close().await;
    let mut altered = serde_json::to_value(&share).unwrap();
    let first = altered["grant_id"][0].as_u64().unwrap();
    altered["grant_id"][0] = serde_json::json!(first ^ 1);
    altered["grant_id"][31] = serde_json::json!(255);
    let altered = serde_json::from_value(altered).unwrap();
    let mut wrong_grant = PeerMediaReader::connect(&tv, RelayPolicy::direct_only(), &altered)
        .await
        .unwrap();
    assert!(matches!(
        wrong_grant.read(0, 10).await,
        Err(Error::Authentication)
    ));
    wrong_grant.close().await;
    assert_eq!(reads.load(Ordering::Relaxed), 2);

    let mut known = PeerMediaReader::connect(&tv, RelayPolicy::direct_only(), &share)
        .await
        .unwrap();
    host.revoke().await;
    assert!(known.read(0, 10).await.is_err());
    known.close().await;
    assert_eq!(reads.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn peer_media_expiry_stops_an_authenticated_connection() {
    let tv = DeviceIdentity::from_seed([4; 32]).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let host = host(&tv, Duration::from_secs(4), reads.clone()).await;
    let mut receiver = PeerMediaReader::connect(&tv, RelayPolicy::direct_only(), host.share())
        .await
        .unwrap();
    assert_eq!(receiver.read(0, 5).await.unwrap(), AUDIO[..5]);

    tokio::time::timeout(Duration::from_secs(6), async {
        while host.is_active() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert!(receiver.read(0, 5).await.is_err());
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    receiver.close().await;
    host.revoke().await;
}

#[tokio::test]
async fn peer_media_relays_cannot_be_admitted_from_a_share() {
    let tv = DeviceIdentity::from_seed([5; 32]).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let host = host(&tv, Duration::from_secs(90), reads.clone()).await;
    let mut share = host.share().clone();
    share.address.direct_addresses.clear();
    share.address.relay_urls = vec!["https://unapproved.invalid/".into()];
    assert!(matches!(
        PeerMediaReader::connect(&tv, RelayPolicy::direct_only(), &share).await,
        Err(Error::RelayNotAllowed)
    ));
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    host.revoke().await;
}

#[tokio::test]
async fn peer_media_still_serves_directly_without_relay_registration() {
    // Keep the address reserved without speaking relay TLS. This distinguishes
    // a configured relay from one that has actually registered the listener.
    let unavailable = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let relay = format!("https://{}/", unavailable.local_addr().unwrap());
    let tv = DeviceIdentity::from_seed([6; 32]).unwrap();
    let host = PeerMediaHost::start(
        &DeviceIdentity::from_seed([7; 32]).unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        vec![relay],
        Recipient::from_device(&tv).unwrap(),
        [10; 32],
        Duration::from_secs(90),
        |_, buf| {
            buf[0] = 42;
            Ok(1)
        },
    )
    .await
    .unwrap();
    assert!(host.share().address.relay_urls.is_empty());
    let mut receiver = PeerMediaReader::connect(&tv, RelayPolicy::direct_only(), host.share())
        .await
        .unwrap();
    assert_eq!(receiver.read(0, 1).await.unwrap(), [42]);
    receiver.close().await;
    host.revoke().await;
}

#[tokio::test]
async fn peer_media_expiry_during_a_local_read_never_emits_returned_bytes() {
    let receiver_identity = DeviceIdentity::from_seed([31; 32]).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let observed = reads.clone();
    let host = PeerMediaHost::start(
        &DeviceIdentity::from_seed([32; 32]).unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        vec![],
        Recipient::from_device(&receiver_identity).unwrap(),
        [33; 32],
        Duration::from_secs(4),
        move |_, buffer| {
            observed.fetch_add(1, Ordering::Relaxed);
            // Deliberately delay the current-thread runtime's expiry task too:
            // the emission itself must reject bytes returned after the deadline.
            std::thread::sleep(Duration::from_millis(4100));
            buffer[0] = 42;
            Ok(1)
        },
    )
    .await
    .unwrap();
    let mut receiver =
        PeerMediaReader::connect(&receiver_identity, RelayPolicy::direct_only(), host.share())
            .await
            .unwrap();
    assert!(receiver.read(0, 1).await.is_err());
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    receiver.close().await;
    host.revoke().await;
}

#[tokio::test]
async fn peer_media_range_streams_share_one_endpoint_without_closing_siblings() {
    let device = DeviceIdentity::from_seed([34; 32]).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let host = host(&device, Duration::from_secs(90), reads.clone()).await;
    let mut factory = PeerMediaReader::connect(&device, RelayPolicy::direct_only(), host.share())
        .await
        .unwrap();
    assert_eq!(factory.read(0, 1).await.unwrap(), AUDIO[..1]);
    let mut first = factory.fork().await.unwrap();
    let mut second = factory.fork().await.unwrap();
    assert_eq!(first.read(1, 2).await.unwrap(), AUDIO[1..3]);
    first.close().await;
    assert_eq!(second.read(3, 4).await.unwrap(), AUDIO[3..7]);
    second.close().await;
    assert_eq!(factory.read(7, 1).await.unwrap(), AUDIO[7..8]);
    factory.close().await;
    host.revoke().await;
    assert_eq!(reads.load(Ordering::Relaxed), 4);
}
