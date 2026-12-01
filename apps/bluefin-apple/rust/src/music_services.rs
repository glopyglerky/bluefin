//! Stateless music metadata operations. Account and provider effects stay in the
//! existing platform adapters, never in this shared comparison boundary.
use crate::{err, Result};
use serde_json::Value;

pub fn call(value: &Value, operation: &str) -> Result<Value> {
    let mut fields = value
        .as_object()
        .cloned()
        .ok_or_else(|| err("Invalid music request."))?;
    fields.remove("operation");
    // The native presentation bridge supplies this transport context even for
    // local calls. It has no role in comparisons and is never passed to a service.
    fields.remove("relayAllowlist");
    fields.remove("clientPlatform");
    let fields = Value::Object(fields);
    if fields.to_string().len() > bluefin_contract::music_services::MAX_REQUEST_BYTES {
        return Err(err("Music request limit exceeded."));
    }
    match operation {
        "musicServicesMatch" => {
            let request =
                serde_json::from_value(fields).map_err(|_| err("Invalid music match request."))?;
            let result = bluefin_contract::music_services::match_track(&request).map_err(err)?;
            serde_json::to_value(result).map_err(|_| err("Could not encode music match."))
        }
        "musicServicesImport" => {
            let request = serde_json::from_value(fields)
                .map_err(|_| err("Invalid playlist import request."))?;
            let result =
                bluefin_contract::music_services::import_playlist(&request).map_err(err)?;
            serde_json::to_value(result).map_err(|_| err("Could not encode imported playlist."))
        }
        "musicServicesAdditions" => {
            let request = serde_json::from_value(fields)
                .map_err(|_| err("Invalid playlist additions request."))?;
            let result = bluefin_contract::music_services::additions(&request).map_err(err)?;
            serde_json::to_value(result).map_err(|_| err("Could not encode playlist additions."))
        }
        _ => Err(err("Unknown music metadata operation.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn local_metadata_operations_need_no_server_or_account_session() {
        let result = crate::call(&json!({"operation":"musicServicesAdditions",
            "relayAllowlist":[], "previous":["a"],"current":["a","a"]}))
        .unwrap();
        assert_eq!(result, json!({"indices":[1]}));
    }
    #[test]
    fn credentials_do_not_enter_the_pure_metadata_request() {
        assert!(crate::call(&json!({"operation":"musicServicesAdditions",
            "previous":[],"current":[],"token":"not-an-input"}))
        .is_err());
    }
    #[test]
    fn enlarged_input_bound_applies_only_to_pure_music_metadata_operations() {
        let _ffi = crate::tests::FFI_TEST_LOCK.lock().unwrap();
        let large = vec!["a".repeat(24); 2000];
        let input = serde_json::to_vec(&json!({"operation":"musicServicesAdditions",
            "previous":large,"current":large}))
        .unwrap();
        assert!(input.len() > crate::INPUT_MAX);
        assert_eq!(crate::envelope(&input)["ok"], true);
        let input = serde_json::to_vec(&json!({"operation":"publicMusicDetail",
            "padding":"x".repeat(crate::INPUT_MAX)}))
        .unwrap();
        assert_eq!(crate::envelope(&input)["ok"], false);
    }
}
