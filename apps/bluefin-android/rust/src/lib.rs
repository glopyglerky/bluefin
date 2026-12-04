//! Android owns JNI conversion only. Transport, authentication and storage stay in the shared core.
use jni::{
    objects::{JByteArray, JClass, JString},
    sys::jstring,
    JNIEnv,
};
use serde_json::{json, Value};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Mutex,
};
const MAX_INPUT: usize = 65536;
const MAX_LOCAL_REPLACE: usize = 8 * 1024 * 1024;
fn local_music_operation(op: &str) -> bool {
    matches!(
        op,
        "musicLibraryReplace"
            | "musicLibraryPage"
            | "musicLibrarySearch"
            | "musicLibraryRecommend"
            | "musicLibraryClear"
    )
}
fn free_library_operation(op: &str) -> bool {
    matches!(
        op,
        "freeLibrarySources"
            | "freeLibraryBrowse"
            | "freeLibraryPlan"
            | "freeLibraryResource"
            | "externalSourceResource"
            | "externalSourceInspect"
            | "externalSourceBrowse"
            | "externalSourcePlan"
            | "publicLiveGuide"
            | "publicLiveDirectoryBrowse"
            | "publicLiveDirectoryPlan"
            | "freeLibraryCancel"
    )
}
fn public_youtube_operation(op: &str) -> bool {
    matches!(
        op,
        "youtubePublicPrepare"
            | "youtubePublicEligibility"
            | "youtubePublicSourcePrepare"
            | "youtubePublicBrowse"
    )
}
fn public_sports_operation(op: &str) -> bool {
    matches!(
        op,
        "publicSportsScoreboard"
            | "publicSportsTeams"
            | "publicSportsEvent"
            | "publicSportsStandings"
            | "publicSportsDirectory"
            | "publicSportsCompetitionInfo"
            | "publicSportsCompetition"
            | "publicSportsEventContests"
            | "publicSportsContest"
    )
}
fn device_link_operation(op: &str) -> bool {
    matches!(
        op,
        "meshIdentityCreate"
            | "meshInviteDecode"
            | "meshInviteQr"
            | "meshDeviceLinkIssue"
            | "meshDeviceLinkStatus"
            | "meshDeviceLinkRetire"
            | "meshDeviceLinkClaimPrepare"
            | "meshDeviceLinkClaimConfirm"
            | "meshDeviceLinkClaimAcknowledge"
    )
}
fn validate_device_link_fields(v: &Value, op: &str) -> Result<(), String> {
    let fields: &[&str] = match op {
        "meshIdentityCreate" => &[],
        "meshInviteDecode" => &["code"],
        "meshInviteQr" => &["code", "appearance"],
        "meshDeviceLinkIssue" => &["deviceSeed", "requestId", "relayAllowlist", "lifetimeSeconds"],
        "meshDeviceLinkStatus" => &["deviceSeed", "requestId"],
        "meshDeviceLinkRetire" => &["deviceSeed", "requestId", "savedPeer"],
        "meshDeviceLinkClaimPrepare"
        | "meshDeviceLinkClaimConfirm"
        | "meshDeviceLinkClaimAcknowledge" => {
            &["deviceSeed", "requestId", "code", "relayAllowlist"]
        }
        _ => return Err("Unsupported device link operation".into()),
    };
    if v.as_object()
        .ok_or("Invalid request object")?
        .keys()
        .any(|key| {
            !matches!(key.as_str(), "operation" | "clientPlatform")
                && !fields.contains(&key.as_str())
        })
    {
        return Err(
            "Device links cannot carry library authority or caller transport settings".into(),
        );
    }
    Ok(())
}
fn owned_audio_operation(op: &str) -> bool {
    matches!(
        op,
        "ownedLibraryList"
            | "ownedLibraryImport"
            | "ownedLibraryRemove"
            | "peerMediaShare"
            | "peerMediaOpen"
            | "peerMediaRead"
            | "peerMediaRecipient"
            | "peerMediaShares"
    )
}
fn validate_owned_audio_fields(v: &Value, op: &str) -> Result<(), String> {
    let fields: &[&str] = match op {
        "ownedLibraryList" => &["libraryRoot"],
        "ownedLibraryImport" => &[
            "libraryRoot",
            "libraryId",
            "expectedRevision",
            "sourcePath",
            "title",
        ],
        "ownedLibraryRemove" => &["libraryRoot", "libraryId", "expectedRevision", "itemId"],
        "peerMediaShare" => &[
            "libraryRoot",
            "libraryId",
            "expectedRevision",
            "itemId",
            "deviceSeed",
            "recipient",
            "durationSeconds",
            "relayAllowlist",
        ],
        "peerMediaOpen" => &["deviceSeed", "share", "relayAllowlist"],
        "peerMediaRead" => &["handle", "offset", "count"],
        "peerMediaRecipient" | "peerMediaShares" => &["deviceSeed"],
        _ => return Err("Unsupported local song operation".into()),
    };
    if v.as_object()
        .ok_or("Invalid request object")?
        .keys()
        .any(|key| {
            !matches!(key.as_str(), "operation" | "clientPlatform")
                && !fields.contains(&key.as_str())
        })
    {
        return Err(
            "Local songs cannot carry library account authority or caller transport overrides"
                .into(),
        );
    }
    if op == "peerMediaRead" {
        let count = v["count"]
            .as_u64()
            .filter(|n| (1..=60 * 1024).contains(n))
            .ok_or("Invalid peer range")?;
        let offset = v["offset"]
            .as_u64()
            .filter(|n| *n <= 2 * 1024 * 1024 * 1024 - count)
            .ok_or("Invalid peer offset")?;
        let _ = offset;
    }
    Ok(())
}
fn peer_media_cleanup_operation(op: &str) -> bool {
    matches!(
        op,
        "peerMediaClose" | "peerMediaRevoke" | "peerMediaRevokePeer"
    )
}
fn mesh_protocol_fields(op: &str) -> Option<&'static [&'static str]> {
    Some(match op {
        "meshProtocolsStart" => &["relayAllowlist"],
        "meshProtocolsPeers" => &["peers"],
        "meshProtocolsJoin" => &["topic", "peerEndpoints"],
        "meshProtocolsLeave" => &["topic"],
        "meshProtocolsEvents" => &["after"],
        "meshProtocolsNotify" => &["topic", "notice"],
        "meshProtocolsImport" => &["data"],
        "meshProtocolsGrant" => &["peerEndpoint", "hash", "expiresMs", "transferBudgetBytes"],
        "meshProtocolsFetch" => &["share", "offset"],
        "meshProtocolsRevoke" => &["grantId"],
        "meshProtocolsRevokePeer" => &["peerEndpoint"],
        "meshProtocolsLanAdvertise" => &[],
        "meshProtocolsLanProbe" => &["txt", "addresses"],
        "meshProtocolsStatus" | "meshProtocolsNetworkChanged" | "meshProtocolsStop" => &[],
        _ => return None,
    })
}
fn validate_mesh_protocol_fields(v: &Value, op: &str) -> Result<(), String> {
    let allowed = mesh_protocol_fields(op).ok_or("Unsupported mesh protocol operation")?;
    let object = v.as_object().ok_or("Invalid request object")?;
    if !object.get("deviceSeed").is_some_and(Value::is_string)
        || object.keys().any(|key| {
            !matches!(key.as_str(), "operation" | "clientPlatform" | "deviceSeed")
                && !allowed.contains(&key.as_str())
        })
    {
        return Err("Mesh protocols accept only protected installation identity and explicit peer/resource fields".into());
    }
    Ok(())
}
fn validate_peer_cleanup_fields(v: &Value, op: &str) -> Result<(), String> {
    let fields: &[&str] = match op {
        "peerMediaClose" => &["handle"],
        "peerMediaRevoke" => &["grantId"],
        "peerMediaRevokePeer" => &["deviceSeed", "peer"],
        _ => return Err("Unsupported peer cleanup operation".into()),
    };
    if v.as_object()
        .ok_or("Invalid request object")?
        .keys()
        .any(|key| {
            !matches!(key.as_str(), "operation" | "clientPlatform")
                && !fields.contains(&key.as_str())
        })
    {
        return Err("Peer cleanup accepts only its exact resource identity".into());
    }
    Ok(())
}
const MAX_OUTPUT: usize = 8 * 1024 * 1024;
const MAX_IMAGE: usize = 8 * 1024 * 1024;
static CALL: Mutex<()> = Mutex::new(());
fn call_with_admission(
    request: &Value,
    account_calls: &Mutex<()>,
    core: impl Fn(&Value) -> Result<Value, String>,
) -> Result<Value, String> {
    let operation = request["operation"].as_str().unwrap_or_default();
    let hint = if operation == "meshNetworkChanged" {
        let fields = request.as_object().ok_or("Invalid request object")?;
        if fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "operation" | "clientPlatform" | "relayAllowlist"
            )
        }) || fields.get("relayAllowlist").is_some_and(|value| {
            !value
                .as_array()
                .is_some_and(|relays| relays.iter().all(Value::is_string))
        }) {
            return Err("Network change accepts no account or transport settings".into());
        }
        // CoreClient decorates mesh requests with its relay list. A route hint
        // only notifies existing owners; do not pass any route settings to it.
        Some(json!({"operation": operation, "clientPlatform": "android"}))
    } else {
        None
    };
    // Keep the health check and ordinary account operations serialized for
    // their full native call. Only the owner-free notification can pass them;
    // the shared endpoint registry already owns its physical synchronization.
    let _guard = if hint.is_some() {
        None
    } else {
        Some(account_calls.lock().map_err(|_| "Bridge unavailable")?)
    };
    // The current core has Apple identity/profiles. Require an explicit parent-owned
    // capability contract before making ANY server request on Android.
    let support = core(&json!({"operation":"androidSupport"}));
    let qualified = support.as_ref().is_ok_and(|s| {
        s["schemaVersion"] == 1
            && s["clientIdentity"] == "Bluefin Android"
            && s["media3Profiles"] == true
            && s["scopedStorage"] == true
            && s["signOutCleanup"] == true
    });
    if operation == "androidBridgeStatus" {
        return Ok(json!({"qualified":qualified,"schemaVersion":1,
            "meshOnboarding":qualified && support.as_ref().is_ok_and(|s|s["meshOnboarding"]==true)}));
    }
    if !qualified {
        return Err("Shared core Android identity, Media3 profile and scoped storage admission are not qualified".into());
    }
    if matches!(
        operation,
        "meshNativeCreate"
            | "meshNativeRequestAccess"
            | "meshNativeApprovalStatus"
            | "meshNativeInspect"
            | "meshNativeStep"
            | "meshNativeCallback"
            | "meshNativePasskeyOptions"
            | "meshNativeCredential"
            | "meshNativeSession"
    ) && !support.as_ref().is_ok_and(|s| s["meshOnboarding"] == true)
    {
        return Err("The shared core does not provide native mesh onboarding".into());
    }
    core(hint.as_ref().unwrap_or(request))
}
fn dispatch(input: &str) -> Value {
    let result = (|| -> Result<Value, String> {
        if input.len() > MAX_LOCAL_REPLACE {
            return Err("Request too large".into());
        }
        let mut v: Value = serde_json::from_str(input).map_err(|_| "Invalid JSON")?;
        if !v.is_object() {
            return Err("Invalid request object".into());
        }
        let operation = v["operation"].as_str().unwrap_or("").to_owned();
        if input.len() > MAX_INPUT && operation != "musicLibraryReplace" {
            return Err("Request too large".into());
        }
        if v.get("clientPlatform").is_some_and(|p| p != "android") {
            return Err("Android identity cannot be overridden".into());
        }
        v["clientPlatform"] = json!("android");
        if matches!(operation.as_str(), "meshSessionAdmit" | "meshSessionOwner") {
            // Local validation/capture must finish before the Kotlin owner is
            // deferred. These operations cannot create endpoints or send bytes.
            return bluefin_apple_core::call(&v);
        }
        // These exact independent contracts own their synchronization. Public
        // free-library reads never carry account authority and should not wait
        // behind unrelated credentialed HTTP or playback under the global gate.
        if local_music_operation(&operation) || free_library_operation(&operation) {
            if matches!(
                operation.as_str(),
                "freeLibraryResource" | "externalSourceResource"
            ) {
                // Only JNI's platform decoration is removed; the strict shared resource
                // contract still rejects every caller account/header/URL field.
                v.as_object_mut()
                    .ok_or("Invalid request object")?
                    .remove("clientPlatform");
            }
            return bluefin_apple_core::call(&v);
        }
        if public_sports_operation(&operation) || public_youtube_operation(&operation) {
            // This identity decoration belongs to JNI, not the strict public request.
            // Every caller-supplied private field remains for the shared contract to reject.
            v.as_object_mut()
                .ok_or("Invalid request object")?
                .remove("clientPlatform");
            return bluefin_apple_core::call(&v);
        }
        if device_link_operation(&operation) {
            validate_device_link_fields(&v, &operation)?;
            // The shared device-link lifecycle owns its lock. Retirement is cleanup:
            // it must never wait behind an unrelated account request or capability gate.
            return bluefin_apple_core::call(&v);
        }
        if owned_audio_operation(&operation) {
            validate_owned_audio_fields(&v, &operation)?;
            // Shared Rust catalog and pairwise resource locks own these operations.
            // A server account is unrelated to an explicitly imported local song.
            return bluefin_apple_core::call(&v);
        }
        if peer_media_cleanup_operation(&operation) {
            validate_peer_cleanup_fields(&v, &operation)?;
            // Resource release remains available while ordinary account admission is closed.
            return bluefin_apple_core::call(&v);
        }
        if mesh_protocol_fields(&operation).is_some() {
            validate_mesh_protocol_fields(&v, &operation)?;
            // The shared installation runtime owns admission and cancellation.
            // Remove only JNI's own decoration; never forward account authority.
            v.as_object_mut()
                .ok_or("Invalid request object")?
                .remove("clientPlatform");
            return bluefin_apple_core::call(&v);
        }
        call_with_admission(&v, &CALL, bluefin_apple_core::call)
    })();
    match result {
        Ok(value) => json!({"ok":true,"value":value}),
        Err(error) => json!({"ok":false,"error":error}),
    }
}

/// Decode a bounded encoded image with the shared Rust MC1 decoder.
/// This separate byte-array ABI does not widen the JSON request allowance.
#[no_mangle]
pub extern "system" fn Java_org_bluefin_android_NativeCore_decodeMeshImage(
    env: JNIEnv,
    _: JClass,
    input: JByteArray,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let size = env
            .get_array_length(&input)
            .map_err(|_| "Invalid image array")?;
        if size <= 0 || usize::try_from(size).map_err(|_| "Invalid image size")? > MAX_IMAGE {
            return Err("Choose an image no larger than 8 MiB");
        }
        let bytes = env
            .convert_byte_array(&input)
            .map_err(|_| "Image copy failed")?;
        let output = bluefin_apple_core::decode_mesh_qr_image(&bytes).to_string();
        if output.len() > MAX_INPUT {
            return Err("Decoded connection is too large");
        }
        env.new_string(output)
            .map(|s| s.into_raw())
            .map_err(|_| "JNI allocation failed")
    }));
    match result {
        Ok(Ok(s)) => s,
        Ok(Err(message)) => env
            .new_string(json!({"ok":false,"error":message}).to_string())
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        Err(_) => env
            .new_string(r#"{"ok":false,"error":"The connection image could not be decoded"}"#)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut()),
    }
}
#[no_mangle]
pub extern "system" fn Java_org_bluefin_android_NativeCore_invoke(
    mut env: JNIEnv,
    _: JClass,
    input: JString,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let raw: String = env
            .get_string(&input)
            .map_err(|_| "Invalid JNI string")?
            .into();
        let output = dispatch(&raw).to_string();
        let limit = if output.len() > MAX_OUTPUT {
            serde_json::from_str::<Value>(&raw)
                .ok()
                .map(|value| {
                    bluefin_apple_core::response_size_limit(
                        value["operation"].as_str().unwrap_or_default(),
                    )
                })
                .unwrap_or(MAX_OUTPUT)
        } else {
            MAX_OUTPUT
        };
        if output.len() > limit {
            return Err("Response too large");
        }
        env.new_string(output)
            .map(|s| s.into_raw())
            .map_err(|_| "JNI allocation failed")
    }));
    match result {
        Ok(Ok(s)) => s,
        _ => env
            .new_string(r#"{"ok":false,"error":"Native bridge failure"}"#)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn android_support() -> Value {
        json!({"schemaVersion":1,"clientIdentity":"Bluefin Android","media3Profiles":true,
            "scopedStorage":true,"signOutCleanup":true,"meshOnboarding":true})
    }

    #[test]
    fn route_hint_reaches_native_while_health_holds_account_admission() {
        use std::{
            sync::{mpsc, TryLockError},
            thread,
            time::Duration,
        };

        let account_calls = Mutex::new(());
        let lock = &account_calls;
        let (warm_entered, entered) = mpsc::channel();
        let (finish_warm, release) = mpsc::channel();
        let (hint_forwarded, forwarded) = mpsc::channel();
        let warm = json!({"operation":"meshWarmConnection", "clientPlatform":"android",
            "mesh":{"sessionId":"fixture"}});
        let hint = json!({"operation":"meshNetworkChanged", "clientPlatform":"android",
            "relayAllowlist":["https://relay.example."]});

        thread::scope(|scope| {
            let owned_warm = scope.spawn(move || {
                call_with_admission(&warm, lock, |request| {
                    if request["operation"] == "androidSupport" {
                        return Ok(android_support());
                    }
                    assert_eq!(request, &warm);
                    warm_entered.send(()).unwrap();
                    release.recv_timeout(Duration::from_secs(15)).unwrap();
                    Ok(json!({"connected":true}))
                })
            });
            entered.recv_timeout(Duration::from_secs(5)).unwrap();
            let native_hint = scope.spawn(move || {
                call_with_admission(&hint, lock, |request| {
                    if request["operation"] == "androidSupport" {
                        return Ok(android_support());
                    }
                    hint_forwarded.send(request.clone()).unwrap();
                    Ok(json!({"notified":1}))
                })
            });
            let before_release = forwarded.recv_timeout(Duration::from_secs(5));
            let warm_still_owns_admission =
                matches!(lock.try_lock(), Err(TryLockError::WouldBlock));
            finish_warm.send(()).unwrap();

            assert_eq!(
                before_release.unwrap(),
                json!({"operation":"meshNetworkChanged", "clientPlatform":"android"})
            );
            assert!(warm_still_owns_admission);
            assert_eq!(owned_warm.join().unwrap().unwrap()["connected"], true);
            assert_eq!(native_hint.join().unwrap().unwrap()["notified"], 1);
        });

        let revoke = json!({"operation":"meshRevoke", "clientPlatform":"android"});
        call_with_admission(&revoke, lock, |request| {
            assert!(matches!(lock.try_lock(), Err(TryLockError::WouldBlock)));
            if request["operation"] == "androidSupport" {
                return Ok(android_support());
            }
            assert_eq!(request, &revoke);
            Ok(Value::Null)
        })
        .unwrap();
    }

    #[test]
    fn route_hint_rejects_authority_and_still_checks_android_support() {
        let lock = Mutex::new(());
        let support_denied = |request: &Value| {
            assert_eq!(request, &json!({"operation":"androidSupport"}));
            let mut support = android_support();
            support["scopedStorage"] = false.into();
            Ok(support)
        };
        let valid = json!({"operation":"meshNetworkChanged","clientPlatform":"android"});
        assert_eq!(
            call_with_admission(&valid, &lock, support_denied).unwrap_err(),
            "Shared core Android identity, Media3 profile and scoped storage admission are not qualified"
        );
        for field in ["mesh", "token", "requestId", "serverAddress"] {
            let mut invalid = valid.clone();
            invalid[field] = json!("fixture");
            assert_eq!(
                dispatch(&invalid.to_string())["error"],
                "Network change accepts no account or transport settings"
            );
        }
        assert_eq!(
            dispatch(r#"{"operation":"meshNetworkChanged","relayAllowlist":{"relay":"value"}}"#)
                ["error"],
            "Network change accepts no account or transport settings"
        );
        assert_eq!(
            dispatch(r#"{"operation":"meshNetworkChanged","clientPlatform":"apple"}"#)["error"],
            "Android identity cannot be overridden"
        );
    }

    #[test]
    fn peer_cleanup_is_exact_and_independent_of_account_admission() {
        for (op, field) in [
            ("peerMediaClose", "handle"),
            ("peerMediaRevoke", "grantId"),
            ("peerMediaRevokePeer", "peer"),
        ] {
            assert!(peer_media_cleanup_operation(op));
            let value = json!({"operation":op, field:"fixture", "token":"private"});
            let reply = dispatch(&value.to_string());
            assert_eq!(reply["ok"], false);
            assert_eq!(
                reply["error"],
                "Peer cleanup accepts only its exact resource identity"
            );
        }
        assert!(!peer_media_cleanup_operation("peerMediaRead"));
        assert!(!peer_media_cleanup_operation("peerMediaShare"));
        assert!(!peer_media_cleanup_operation("peerMediaCloseAll"));
    }
    #[test]
    fn mesh_protocols_reject_account_authority_before_native_admission() {
        for operation in [
            "meshProtocolsStart",
            "meshProtocolsPeers",
            "meshProtocolsJoin",
            "meshProtocolsLeave",
            "meshProtocolsStatus",
            "meshProtocolsEvents",
            "meshProtocolsNotify",
            "meshProtocolsImport",
            "meshProtocolsGrant",
            "meshProtocolsFetch",
            "meshProtocolsRevoke",
            "meshProtocolsRevokePeer",
            "meshProtocolsNetworkChanged",
            "meshProtocolsStop",
            "meshProtocolsLanAdvertise",
            "meshProtocolsLanProbe",
        ] {
            assert!(mesh_protocol_fields(operation).is_some());
            let valid = json!({"operation":operation,"deviceSeed":"01".repeat(32),"clientPlatform":"android"});
            assert!(validate_mesh_protocol_fields(&valid, operation).is_ok());
            for field in ["token", "server", "accountId", "libraryRoot", "headers"] {
                let mut invalid = valid.clone();
                invalid[field] = json!("private");
                assert!(validate_mesh_protocol_fields(&invalid, operation).is_err());
            }
            assert!(
                validate_mesh_protocol_fields(&json!({"operation":operation}), operation).is_err()
            );
        }
        assert!(mesh_protocol_fields("meshProtocolsDeleteAll").is_none());
    }
    #[test]
    fn device_link_cleanup_is_independent_and_rejects_account_authority() {
        for op in [
            "meshDeviceLinkIssue",
            "meshDeviceLinkStatus",
            "meshDeviceLinkRetire",
            "meshDeviceLinkClaimPrepare",
            "meshDeviceLinkClaimConfirm",
            "meshDeviceLinkClaimAcknowledge",
        ] {
            assert!(device_link_operation(op));
            let response = dispatch(
                &json!({"operation":op, "deviceSeed":"01".repeat(32),
                "requestId":"02".repeat(16), "token":"private"})
                .to_string(),
            );
            assert_eq!(response["ok"], false);
            assert_eq!(
                response["error"],
                "Device links cannot carry library authority or caller transport settings"
            );
        }
        assert!(!device_link_operation("meshDeviceLinkClaim"));
        assert!(!device_link_operation("meshDeviceLinkRetireExtra"));
        assert!(!device_link_operation("playback"));
    }
    #[test]
    fn complete_public_resources_keep_strict_anonymous_fields_at_jni() {
        for operation in ["freeLibraryResource", "externalSourceResource"] {
            assert!(free_library_operation(operation));
            let request = json!({"operation":operation,"sourceId":"gutenberg","itemId":"ebook-1342",
                "country":"US","enabled":false,"freeLibrariesEnabled":true,"action":"read"});
            let result = dispatch(&request.to_string());
            assert_eq!(result["ok"], false);
            let mut private = request.clone();
            private["token"] = json!("synthetic-private");
            assert_eq!(dispatch(&private.to_string())["ok"], false);
            private["clientPlatform"] = json!("apple");
            assert_eq!(dispatch(&private.to_string())["ok"], false);
        }
        assert!(!free_library_operation("freeLibraryResourceTypo"));
    }

    #[test]
    fn anonymous_free_library_contract_is_independent_of_account_admission() {
        let sources = dispatch(r#"{"operation":"freeLibrarySources","country":"unselected"}"#);
        assert_eq!(sources["ok"], true);
        assert!(["blender", "ccmixter", "librivox", "loc"].iter().all(|id| {
            sources["value"]["sources"]
                .as_array()
                .unwrap()
                .iter()
                .any(|source| source["id"] == *id)
        }));
        let forbidden =
            dispatch(r#"{"operation":"freeLibrarySources","country":"US","token":"private"}"#);
        assert_eq!(forbidden["ok"], false);
        assert!(!free_library_operation("freeLibraryPlanTypo"));
        assert!(!free_library_operation("playback"));
    }
    #[test]
    fn custom_source_inspection_is_anonymous_and_cannot_bypass_the_strict_contract() {
        let response = dispatch(
            r#"{"operation":"externalSourceInspect","source":{"kind":"website","url":"https://publisher.example.org/library"}}"#,
        );
        assert_eq!(response["ok"], true);
        assert_eq!(response["value"]["schema"], 1);
        assert!(response["value"]["source"]["id"]
            .as_str()
            .unwrap()
            .starts_with("custom-"));
        let forbidden = dispatch(
            r#"{"operation":"externalSourceInspect","source":{"kind":"website","url":"https://publisher.example.org/library"},"token":"private"}"#,
        );
        assert_eq!(forbidden["ok"], false);
        assert!(free_library_operation("freeLibraryCancel"));
        assert!(!free_library_operation("externalSourcePlanTypo"));
    }
    #[test]
    fn channel_directory_is_anonymous_and_honors_both_switches() {
        for operation in ["publicLiveDirectoryBrowse", "publicLiveDirectoryPlan"] {
            assert!(free_library_operation(operation));
            let input = json!({"operation":operation,"providerId":"iptv-org",
                "enabled":false,"freeTVEnabled":true});
            let response = dispatch(&input.to_string());
            assert_eq!(response["ok"], false);
            assert_eq!(
                response["error"],
                "This public channel directory is turned off"
            );
        }
        assert!(!free_library_operation("publicLiveDirectoryBrowseTypo"));
    }
    #[test]
    fn disabled_public_plan_fails_before_network_or_account_routing() {
        let response = dispatch(
            r#"{"operation":"freeLibraryPlan","country":"unselected",
            "sourceId":"blender","itemId":"sample-bunny","enabled":false,"freeLibrariesEnabled":true}"#,
        );
        assert_eq!(response["ok"], false);
        assert_eq!(response["error"], "This free library is turned off");
    }

    #[test]
    fn discovered_sports_operations_reject_account_fields_before_transport() {
        for operation in [
            "publicSportsDirectory",
            "publicSportsCompetitionInfo",
            "publicSportsCompetition",
            "publicSportsEventContests",
            "publicSportsContest",
        ] {
            assert!(public_sports_operation(operation));
            let response = dispatch(&json!({"operation":operation,"token":"private"}).to_string());
            assert_eq!(response["ok"], false);
            assert!(response["error"]
                .as_str()
                .unwrap()
                .contains("account or transport"));
        }
        assert!(!public_sports_operation("publicSportsContestTypo"));
    }

    #[test]
    fn public_sports_strict_contract_has_no_account_or_platform_gate() {
        for op in [
            "publicSportsScoreboard",
            "publicSportsTeams",
            "publicSportsEvent",
            "publicSportsStandings",
        ] {
            assert!(public_sports_operation(op));
            let value =
                dispatch(&json!({"operation":op,"league":"nhl","token":"private"}).to_string());
            assert_eq!(value["ok"], false);
            assert_eq!(value["error"], "Invalid public sports request");
        }
        assert!(!public_sports_operation("sportsHome"));
        assert!(!public_sports_operation("publicSportsScoreboardTypo"));
        assert_eq!(
            dispatch(
                r#"{"operation":"publicSportsScoreboard","league":"nhl","date":"2026-02-30"}"#
            )["error"],
            "Invalid public sports request"
        );
        assert_eq!(
            dispatch(r#"{"operation":"publicSportsTeams","league":"invalid"}"#)["error"],
            "Invalid public sports request"
        );
        assert_eq!(
            dispatch(
                r#"{"operation":"publicSportsTeams","league":"nhl","clientPlatform":"apple"}"#
            )["error"],
            "Android identity cannot be overridden"
        );
    }
    #[test]
    fn rejects_large_and_invalid_input() {
        assert_eq!(dispatch(&"x".repeat(MAX_INPUT + 1))["ok"], false);
        assert_eq!(dispatch("{")["ok"], false);
    }
    #[test]
    fn large_input_allowance_is_only_for_exact_local_replace() {
        for operation in ["items", "musicLibrarySearch", "musicLibraryReplaceTypo"] {
            let request =
                json!({"operation": operation, "padding": "x".repeat(MAX_INPUT)}).to_string();
            assert_eq!(dispatch(&request)["error"], "Request too large");
        }
        assert_eq!(
            dispatch(&"x".repeat(MAX_LOCAL_REPLACE + 1))["error"],
            "Request too large"
        );
        assert!(!local_music_operation("items"));
        assert!(!local_music_operation("musicLibraryReplaceTypo"));
        assert!(local_music_operation("musicLibrarySearch"));
    }
    #[test]
    fn bridge_admission_is_target_specific_and_identity_cannot_be_overridden() {
        assert_eq!(
            dispatch(r#"{"operation":"androidBridgeStatus"}"#)["value"]["qualified"],
            cfg!(target_os = "android")
        );
        assert_eq!(
            dispatch(r#"{"operation":"androidBridgeStatus"}"#)["value"]["meshOnboarding"],
            cfg!(target_os = "android")
        );
        assert_eq!(
            dispatch(r#"{"operation":"meshNativeInspect","journal":null}"#)["ok"],
            cfg!(target_os = "android")
        );
        assert_eq!(
            dispatch(r#"{"operation":"login","server":"https://example.invalid"}"#)["ok"],
            false
        );
        assert_eq!(
            dispatch(
                r#"{"operation":"info","clientPlatform":"apple","server":"https://example.invalid"}"#
            )["ok"],
            false
        );
    }
}

#[cfg(test)]
mod owned_audio_contract_tests {
    use super::*;
    #[test]
    fn local_song_contract_is_independent_and_rejects_account_decoration() {
        for operation in [
            "ownedLibraryList",
            "ownedLibraryImport",
            "ownedLibraryRemove",
            "peerMediaShare",
            "peerMediaOpen",
            "peerMediaRead",
            "peerMediaRecipient",
            "peerMediaShares",
        ] {
            assert!(owned_audio_operation(operation));
            assert!(validate_owned_audio_fields(
                &json!({"operation":operation,"server":"https://private.invalid"}),
                operation
            )
            .is_err());
            assert!(validate_owned_audio_fields(
                &json!({"operation":operation,"token":"private"}),
                operation
            )
            .is_err());
        }
        assert!(!owned_audio_operation("ownedLibraryDeleteAll"));
    }
    #[test]
    fn peer_ranges_remain_bounded_before_native_transport() {
        assert!(validate_owned_audio_fields(
            &json!({"handle":"owned","offset":0,"count":61440}),
            "peerMediaRead"
        )
        .is_ok());
        for count in [0, 61441, u64::MAX] {
            assert!(validate_owned_audio_fields(
                &json!({"handle":"owned","offset":0,"count":count}),
                "peerMediaRead"
            )
            .is_err());
        }
        assert!(validate_owned_audio_fields(
            &json!({"handle":"owned","offset":2147483648_u64,"count":1}),
            "peerMediaRead"
        )
        .is_err());
        assert!(validate_owned_audio_fields(
            &json!({"handle":"owned","offset":0.5,"count":1}),
            "peerMediaRead"
        )
        .is_err());
    }
}

#[cfg(test)]
mod public_youtube_contract_tests {
    use super::*;
    #[test]
    fn public_youtube_selection_uses_the_shared_pure_contract_without_account_admission() {
        let value = dispatch(
            r#"{"operation":"youtubePublicPrepare","input":"https://youtu.be/M7lc1UVf-VE"}"#,
        );
        assert_eq!(value["ok"], true);
        assert_eq!(value["value"]["id"], "M7lc1UVf-VE");
        assert_eq!(value["value"]["kind"], "video");
        assert!(!public_youtube_operation("youtubePrepare"));
        assert!(!public_youtube_operation("youtubePublicEligibilityExtra"));
        assert_eq!(
            dispatch(
                r#"{"operation":"youtubePublicPrepare","input":"M7lc1UVf-VE","clientPlatform":"apple"}"#
            )["ok"],
            false
        );
    }
    #[test]
    fn public_youtube_rejects_private_fields_before_any_provider_request() {
        for operation in ["youtubePublicPrepare", "youtubePublicEligibility"] {
            for field in [
                "token",
                "server",
                "headers",
                "deviceId",
                "cacheRoot",
                "allowLocalHttp",
            ] {
                let mut input = json!({"operation":operation,"input":"M7lc1UVf-VE"});
                if operation == "youtubePublicEligibility" {
                    input["publicOrigin"] = json!("https://publisher.example.org");
                }
                input[field] = json!("private");
                assert_eq!(dispatch(&input.to_string())["ok"], false);
            }
        }
    }
}
