use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use bluefin_catalog::{CatalogIdentity, SourceStatus};
use bluefin_contract::public_catalog::{CatalogId, CatalogKind};
use bluefin_discovery::{
    Audience, DiscoveryService, Error, Viewer,
    catalog::metadata::{MetadataDocument, MetadataFuture, MetadataReader},
};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Default)]
struct Reader {
    replies: Mutex<VecDeque<MetadataDocument>>,
    searches: Mutex<Vec<(CatalogKind, String, u32)>>,
    details: Mutex<Vec<CatalogIdentity>>,
}

impl Reader {
    fn new(replies: impl IntoIterator<Item = MetadataDocument>) -> Self {
        Self {
            replies: Mutex::new(replies.into_iter().collect()),
            ..Self::default()
        }
    }

    fn next(&self) -> MetadataDocument {
        self.replies.lock().unwrap().pop_front().unwrap()
    }
}

impl MetadataReader for Reader {
    fn search<'a>(&'a self, kind: CatalogKind, term: &'a str, page: u32) -> MetadataFuture<'a> {
        Box::pin(async move {
            self.searches
                .lock()
                .unwrap()
                .push((kind, term.into(), page));
            self.next()
        })
    }

    fn details<'a>(&'a self, identity: &'a CatalogIdentity) -> MetadataFuture<'a> {
        Box::pin(async move {
            self.details.lock().unwrap().push(identity.clone());
            self.next()
        })
    }
}

fn document(body: Value) -> MetadataDocument {
    MetadataDocument {
        body: Some(body),
        observed_at: 123,
        status: SourceStatus::Complete,
    }
}

fn open(reader: Arc<Reader>) -> (tempfile::TempDir, Arc<DiscoveryService>) {
    let root = tempfile::tempdir().unwrap();
    let service =
        DiscoveryService::open_with_metadata_reader(&root.path().join("discovery.json"), reader)
            .unwrap();
    (root, service)
}

#[tokio::test]
async fn configured_metadata_is_cached_and_projected_without_private_discovery_authority() {
    let artist = Uuid::from_u128(123);
    let reader = Arc::new(Reader::new([document(json!({
        "count": 1,
        "offset": 0,
        "artists": [{
            "id": artist,
            "name": "Public artist",
            "apiKey": "private-provider-secret",
            "mediaInfo": {"requests": [{"userId": 7}]}
        }]
    }))]));
    let (_root, service) = open(Arc::clone(&reader));
    let catalog = service.catalog().unwrap();
    let first = catalog
        .metadata_search(CatalogKind::Artist, "  Public artist  ", 1)
        .await
        .unwrap();
    let second = catalog
        .metadata_search(CatalogKind::Artist, "Public artist", 1)
        .await
        .unwrap();

    assert_eq!(first, second);
    assert_eq!(first.results[0].id, CatalogId::MusicBrainzArtist(artist));
    assert_eq!(first.results[0].title, "Public artist");
    assert_eq!(first.sources[0].observed_at, 123);
    assert_eq!(
        *reader.searches.lock().unwrap(),
        [(CatalogKind::Artist, "Public artist".into(), 1)]
    );
    let wire = serde_json::to_string(&first).unwrap();
    assert!(!wire.contains("private-provider-secret"));
    assert!(!wire.contains("mediaInfo"));
    assert!(!wire.contains("userId"));

    let viewer = Viewer::new(Uuid::from_u128(42), false);
    assert!(
        service
            .capabilities(viewer.clone(), Audience::Client)
            .await
            .is_none()
    );
    assert!(matches!(
        service.search(viewer, Audience::Client, "film", 1).await,
        Err(Error::Unavailable)
    ));
}

#[tokio::test]
async fn configured_video_search_rejects_a_different_page_and_allows_a_fresh_retry() {
    let page = |number| {
        document(json!({
            "page": number,
            "total_pages": 2,
            "total_results": 21,
            "results": [{"id": 42, "title": "Public movie"}]
        }))
    };
    let reader = Arc::new(Reader::new([page(1), page(2)]));
    let (_root, service) = open(Arc::clone(&reader));
    let catalog = service.catalog().unwrap();
    let failure = catalog
        .metadata_search(CatalogKind::Movie, "film", 2)
        .await
        .unwrap_err();
    assert_eq!(failure.status(), SourceStatus::InvalidResponse);

    let result = catalog
        .metadata_search(CatalogKind::Movie, "film", 2)
        .await
        .unwrap();
    assert_eq!(result.results[0].id, CatalogId::TmdbMovie(42));
    assert_eq!(result.next_page, None);
    assert_eq!(
        catalog
            .metadata_search(CatalogKind::Movie, "film", 2)
            .await
            .unwrap(),
        result
    );
    assert_eq!(reader.searches.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn configured_video_details_reject_a_different_identity_without_poisoning_the_cache() {
    let reader = Arc::new(Reader::new([
        document(json!({"id": 99, "title": "Wrong movie"})),
        document(json!({"id": 42, "title": "Requested movie"})),
    ]));
    let (_root, service) = open(Arc::clone(&reader));
    let catalog = service.catalog().unwrap();
    let failure = catalog
        .metadata_details(CatalogKind::Movie, "42")
        .await
        .unwrap_err();
    assert_eq!(failure.status(), SourceStatus::IdentityMismatch);

    let result = catalog
        .metadata_details(CatalogKind::Movie, "42")
        .await
        .unwrap();
    assert_eq!(result.id, CatalogId::TmdbMovie(42));
    assert_eq!(result.title, "Requested movie");
    assert_eq!(
        catalog
            .metadata_details(CatalogKind::Movie, "42")
            .await
            .unwrap(),
        result
    );
    let requests = reader.details.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(
        requests
            .iter()
            .all(|identity| identity.id("tmdb") == Some("movie/42"))
    );
}

#[tokio::test]
async fn configured_reader_failure_remains_distinct_from_a_successful_empty_search() {
    let reader = Arc::new(Reader::new([
        MetadataDocument::failure(SourceStatus::RateLimited),
        document(json!({"count": 0, "offset": 0, "artists": []})),
    ]));
    let (_root, service) = open(Arc::clone(&reader));
    let catalog = service.catalog().unwrap();
    let failure = catalog
        .metadata_search(CatalogKind::Artist, "unknown artist", 1)
        .await
        .unwrap_err();
    assert_eq!(failure.status(), SourceStatus::RateLimited);

    let empty = catalog
        .metadata_search(CatalogKind::Artist, "unknown artist", 1)
        .await
        .unwrap();
    assert!(empty.results.is_empty());
    assert_eq!(empty.total_results, Some(0));
    assert_eq!(empty.sources[0].observed_at, 123);
    assert_eq!(reader.searches.lock().unwrap().len(), 2);
}

#[test]
fn configured_reader_cannot_bypass_invalid_optional_or_authoritative_settings() {
    let root = tempfile::tempdir().unwrap();
    let catalog_path = root.path().join("bluefin-catalog.json");
    std::fs::write(&catalog_path, b"{invalid").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&catalog_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let path = root.path().join("discovery.json");
    let reader = Arc::new(Reader::default());
    let service = DiscoveryService::open_with_metadata_reader(&path, reader.clone()).unwrap();
    assert!(service.catalog().is_none());
    assert!(reader.searches.lock().unwrap().is_empty());
    assert!(reader.details.lock().unwrap().is_empty());

    std::fs::write(&path, b"{invalid").unwrap();
    assert!(DiscoveryService::open_with_metadata_reader(&path, reader).is_err());
}
