//! Process-local projection cache. Provider state and tokens never enter it.
use crate::{err, Result};
use bluefin_contract::unified_music::LibraryCache;
use serde_json::Value;
use std::sync::{Mutex, OnceLock};
static CACHE: OnceLock<Mutex<LibraryCache>> = OnceLock::new();
pub fn call(value: &Value, operation: &str) -> Result<Value> {
    let mut fields = value
        .as_object()
        .cloned()
        .ok_or_else(|| err("Invalid library request."))?;
    fields.remove("operation");
    fields.remove("relayAllowlist");
    fields.remove("clientPlatform");
    let input = Value::Object(fields).to_string();
    let mut cache = CACHE
        .get_or_init(|| Mutex::new(LibraryCache::default()))
        .lock()
        .map_err(|_| err("Local library is unavailable."))?;
    let output = cache.execute(operation, &input).map_err(err)?;
    serde_json::from_str(&output).map_err(|_| err("Invalid local library result."))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn local_library_rejects_credential_fields_before_indexing() {
        assert!(call(
            &json!({"operation":"musicLibraryReplace","context":"x",
            "observations":[],"token":"not-accepted"}),
            "musicLibraryReplace"
        )
        .is_err());
    }
    #[test]
    fn local_library_cache_needs_no_server_or_gpu() {
        let _serial = crate::tests::FFI_TEST_LOCK.lock().unwrap();
        let result = call(
            &json!({"operation":"musicLibraryReplace","context":"test-library",
            "observations":[],"relayAllowlist":[]}),
            "musicLibraryReplace",
        )
        .unwrap();
        assert_eq!(result["total"], 0);
        assert_eq!(result["revision"].as_str().unwrap().len(), 64);
        call(
            &json!({"operation":"musicLibraryClear","context":"test-library"}),
            "musicLibraryClear",
        )
        .unwrap();
    }
    #[test]
    fn cached_library_calls_do_not_wait_for_network_admission() {
        use std::sync::atomic::Ordering;
        let _serial = crate::tests::FFI_TEST_LOCK.lock().unwrap();
        struct Restore(usize);
        impl Drop for Restore {
            fn drop(&mut self) {
                crate::ACTIVE.store(self.0, Ordering::SeqCst);
            }
        }
        let _restore = Restore(crate::ACTIVE.swap(4, Ordering::SeqCst));
        let input = serde_json::to_vec(&json!({"operation":"musicLibraryReplace",
            "context":"local-admission-test","observations":[]}))
        .unwrap();
        assert_eq!(crate::envelope(&input)["ok"], true);
        let input = serde_json::to_vec(&json!({"operation":"musicLibraryClear",
            "context":"local-admission-test"}))
        .unwrap();
        assert_eq!(crate::envelope(&input)["ok"], true);
        let ordinary = serde_json::to_vec(&json!({"operation":"info"})).unwrap();
        assert_eq!(crate::envelope(&ordinary)["error"], "Client busy");
    }
}
