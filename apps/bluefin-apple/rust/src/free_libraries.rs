//! Shared anonymous catalogs, explicit public feeds and cancellable native requests.
use super::{err, Result};
use bluefin_catalog::{
    external_sources, external_sources_http::ExternalSourceClient, free_libraries as catalog,
    free_libraries_http::FreeLibraryClient,
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::watch;
enum Request {
    Active(watch::Sender<bool>),
    Cancelled(Instant),
}
static REQUESTS: OnceLock<Mutex<BTreeMap<String, Request>>> = OnceLock::new();
struct Lease(String);
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(requests) = REQUESTS.get() {
            if let Ok(mut requests) = requests.lock() {
                requests.remove(&self.0);
            }
        }
    }
}
fn request_id(input: &Value) -> Result<String> {
    input["requestId"]
        .as_str()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 64
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .map(String::from)
        .ok_or_else(|| err("Invalid free library request identifier"))
}
fn prune(requests: &mut BTreeMap<String, Request>) {
    requests.retain(|_, entry| !matches!(entry, Request::Cancelled(at) if at.elapsed() > Duration::from_secs(120)));
}
fn cancellation(id: String) -> Result<(Lease, watch::Receiver<bool>)> {
    let mut requests = REQUESTS
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .map_err(|_| err("Free library cancellation is unavailable"))?;
    prune(&mut requests);
    match requests.get(&id) {
        Some(Request::Cancelled(_)) => return Err(err("Free library request cancelled")),
        Some(Request::Active(_)) => return Err(err("Free library request is already active")),
        None => {}
    }
    if requests.len() >= 256 {
        return Err(err("Too many pending free library requests"));
    }
    let (sender, receiver) = watch::channel(false);
    requests.insert(id.clone(), Request::Active(sender));
    Ok((Lease(id), receiver))
}
fn cancel(input: &Value) -> Result<Value> {
    let id = request_id(input)?;
    let mut requests = REQUESTS
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .map_err(|_| err("Free library cancellation is unavailable"))?;
    prune(&mut requests);
    if let Some(Request::Active(sender)) = requests.get(&id) {
        let _ = sender.send(true);
    } else {
        if !requests.contains_key(&id) && requests.len() >= 256 {
            return Err(err("Too many pending free library requests"));
        }
        requests.insert(id, Request::Cancelled(Instant::now()));
    }
    Ok(serde_json::json!({"cancelled":true}))
}

pub(super) fn dispatch(input: &Value) -> Result<Value> {
    let operation = input["operation"]
        .as_str()
        .ok_or_else(|| err("Missing library operation"))?;
    if operation == "freeLibraryCancel" {
        return cancel(input);
    }
    let mut clean = input.clone();
    clean
        .as_object_mut()
        .ok_or_else(|| err("Invalid library request"))?
        .remove("requestId");
    let external = operation.starts_with("externalSource");
    let directory = operation.starts_with("publicLiveDirectory");
    let guide = operation == "publicLiveGuide";
    let resource = matches!(operation, "freeLibraryResource" | "externalSourceResource");
    if resource {
        bluefin_catalog::public_resources::Request::parse(&clean).map_err(str::to_owned)?;
    } else if guide {
        bluefin_catalog::public_live_guide::validate(&clean).map_err(str::to_owned)?;
    } else if directory {
        bluefin_catalog::public_live_directory::Request::parse(&clean).map_err(str::to_owned)?;
    } else if external {
        let plan = external_sources::prepare(&clean).map_err(str::to_owned)?;
        if let Some(response) = plan.get("response") {
            return Ok(response.clone());
        }
    } else {
        let request = catalog::Request::parse(&clean).map_err(str::to_owned)?;
        if let Some(response) = catalog::local_response(&request).map_err(str::to_owned)? {
            if !FreeLibraryClient::needs_publisher_lookup(&request) {
                return Ok(response);
            }
        }
    }
    static CLIENT: OnceLock<Result<FreeLibraryClient>> = OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            FreeLibraryClient::new().map_err(|_| err("Free library catalogs are unavailable"))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let cancellation = if input.get("requestId").is_some() {
        Some(cancellation(request_id(input)?)?)
    } else {
        None
    };
    super::mesh_connection::runtime()?.block_on(async {
        let work=async {
            if resource {bluefin_catalog::public_resources_http::PublicResourceClient::new().read(&clean).await.map_err(str::to_owned)}
            else if guide {bluefin_catalog::public_live_guide_http::dispatch(&clean).await.map_err(str::to_owned)}
            else if directory {bluefin_catalog::public_live_directory_http::dispatch(&clean).await.map_err(str::to_owned)}
            else if external {ExternalSourceClient::new().dispatch(&clean).await.map_err(str::to_owned)}
            else {client.dispatch(&clean).await.map_err(str::to_owned)}
        };
        if let Some((_lease,mut receiver))=cancellation {
            tokio::select! {biased; _=receiver.changed()=>Err(err("Free library request cancelled")), result=work=>result}
        }else{work.await}
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn sources_and_bundled_media_are_available_without_an_account() {
        let sources =
            dispatch(&json!({"operation":"freeLibrarySources","country":"unselected"})).unwrap();
        assert!(["blender", "ccmixter", "librivox", "loc"].iter().all(|id| {
            sources["sources"]
                .as_array()
                .unwrap()
                .iter()
                .any(|source| source["id"] == *id)
        }));
        let plan=dispatch(&json!({"operation":"freeLibraryPlan","sourceId":"blender",
            "itemId":"sample-bunny","country":"unselected","enabled":true,"freeLibrariesEnabled":true})).unwrap();
        assert_eq!(plan["item"]["title"], "Big Buck Bunny");
    }
    #[test]
    fn admitted_generic_books_reach_the_cancellable_publisher_lookup() {
        for id in ["ebook-1342", "ebook-84"] {
            let input = json!({"operation":"freeLibraryPlan","sourceId":"gutenberg",
                "country":"US","enabled":true,"freeLibrariesEnabled":true,"itemId":id,"action":"read"});
            let request = catalog::Request::parse(&input).unwrap();
            assert!(catalog::local_response(&request).unwrap().is_some());
            assert!(FreeLibraryClient::needs_publisher_lookup(&request));
        }
        let request = catalog::Request::parse(&json!({"operation":"freeLibraryPlan","sourceId":"blender",
            "country":"unselected","enabled":true,"freeLibrariesEnabled":true,"itemId":"sample-bunny"})).unwrap();
        assert!(!FreeLibraryClient::needs_publisher_lookup(&request));
    }
    #[test]
    fn current_switches_and_credential_rejection_precede_all_native_reads() {
        let mut input = json!({"operation":"freeLibraryBrowse","sourceId":"ccmixter","country":"US",
            "enabled":true,"freeLibrariesEnabled":false,"cursor":"remote:0"});
        assert!(dispatch(&input).is_err());
        input["freeLibrariesEnabled"] = json!(true);
        input["token"] = json!("private");
        assert!(dispatch(&input).is_err());
    }
    #[test]
    fn public_channel_directory_switch_and_credentials_are_checked_before_network() {
        let mut input = json!({"operation":"publicLiveDirectoryBrowse","providerId":"iptv-org",
            "enabled":false,"freeTVEnabled":true});
        assert_eq!(
            dispatch(&input).unwrap_err(),
            "This public channel directory is turned off"
        );
        input["enabled"] = json!(true);
        input["token"] = json!("private");
        assert!(dispatch(&input).unwrap_err().contains("credentials"));
    }
    #[test]
    fn cancellation_before_remote_admission_and_active_cancellation_are_bounded() {
        let id = "external-cancel-before-admission".to_string();
        cancel(&json!({"operation":"freeLibraryCancel","requestId":id})).unwrap();
        assert!(cancellation(id).is_err());
        let id = "external-cancel-active".to_string();
        let (lease, receiver) = cancellation(id.clone()).unwrap();
        cancel(&json!({"operation":"freeLibraryCancel","requestId":id})).unwrap();
        assert!(*receiver.borrow());
        drop(lease);
        assert!(cancellation(id).is_ok());
    }
}
