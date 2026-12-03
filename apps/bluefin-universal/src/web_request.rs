//! Limits at the JavaScript boundary, before restoring an account or parsing a
//! large JSON body. The authenticated transport independently enforces them.
pub(crate) fn body_limit(method: &str, path: &str, query_empty: bool) -> usize {
    if method == "POST" && path == "Bluefin/Connect/Devices" && query_empty {
        // A 32 KiB explicit import needs 43,692 base64 bytes and its envelope.
        // Match the fixed device-control route's bounded transport allowance.
        60_000
    } else {
        8192
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_explicit_import_reaches_the_authenticated_device_route() {
        let body = format!(
            r#"{{"action":"protocols","command":{{"action":"import","label":"Notes","data":"{}="}}}}"#,
            "A".repeat(43_691)
        );
        assert!(body.len() > 8192);
        assert!(body.len() <= body_limit("POST", "Bluefin/Connect/Devices", true));
    }

    #[test]
    fn the_import_allowance_does_not_expand_other_routes_or_methods() {
        for path in [
            "Items",
            "Bluefin/Connect/Devices/",
            "/Bluefin/Connect/Devices",
            "Bluefin/Connect/Devices?admin=true",
            "Bluefin/Connect/Devices#section",
            "Bluefin/Connect/%44evices",
            "Bluefin/Connect/../Connect/Devices",
            "https://example.invalid/Bluefin/Connect/Devices",
        ] {
            assert!(8193 > body_limit("POST", path, true), "{path}");
        }
        for method in ["GET", "PUT", "PATCH", "DELETE", "post"] {
            assert!(8193 > body_limit(method, "Bluefin/Connect/Devices", true));
        }
        assert!(8193 > body_limit("POST", "Bluefin/Connect/Devices", false));
    }

    #[test]
    fn oversized_device_commands_still_fail_the_boundary() {
        assert!(60_001 > body_limit("POST", "Bluefin/Connect/Devices", true));
    }
}
