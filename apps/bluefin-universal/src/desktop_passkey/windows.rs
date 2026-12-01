//! Windows WebAuthn. Only the system DLL is loaded; a native HWND owns its sheet.
use super::{Cancellation, Parent, Profile, decode};
use crate::protocol::Result;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{
    ptr,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        Networking::WindowsWebServices::*,
        System::Threading::GetCurrentProcessId,
        UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow},
    },
    core::{BOOL, GUID, HRESULT, PCWSTR},
};

struct Api {
    _library: libloading::Library,
    version: unsafe extern "system" fn() -> u32,
    available: unsafe extern "system" fn(*mut BOOL) -> HRESULT,
    cancellation: unsafe extern "system" fn(*mut GUID) -> HRESULT,
    cancel: unsafe extern "system" fn(*const GUID) -> HRESULT,
    create: unsafe extern "system" fn(
        HWND,
        *const WEBAUTHN_RP_ENTITY_INFORMATION,
        *const WEBAUTHN_USER_ENTITY_INFORMATION,
        *const WEBAUTHN_COSE_CREDENTIAL_PARAMETERS,
        *const WEBAUTHN_CLIENT_DATA,
        *const WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS,
        *mut *mut WEBAUTHN_CREDENTIAL_ATTESTATION,
    ) -> HRESULT,
    get: unsafe extern "system" fn(
        HWND,
        PCWSTR,
        *const WEBAUTHN_CLIENT_DATA,
        *const WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS,
        *mut *mut WEBAUTHN_ASSERTION,
    ) -> HRESULT,
    free_creation: unsafe extern "system" fn(*const WEBAUTHN_CREDENTIAL_ATTESTATION),
    free_assertion: unsafe extern "system" fn(*const WEBAUTHN_ASSERTION),
}
fn api() -> Result<&'static Api> {
    static API: OnceLock<Result<Api>> = OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: LOAD_LIBRARY_SEARCH_SYSTEM32 excludes the working directory,
        // PATH and application plugins. Symbols use the SDK's exact ABI.
        unsafe {
            let library =
                libloading::os::windows::Library::load_with_flags("webauthn.dll", 0x0000_0800)
                    .map(libloading::Library::from)
                    .map_err(
                        |_| "Windows native passkeys require Windows 10 version 1903 or later.",
                    )?;
            macro_rules! symbol {
                ($name:literal) => {
                    *library
                        .get(concat!($name, "\0").as_bytes())
                        .map_err(|_| "Windows WebAuthn is incomplete.")?
                };
            }
            Ok(Api {
                version: symbol!("WebAuthNGetApiVersionNumber"),
                available: symbol!("WebAuthNIsUserVerifyingPlatformAuthenticatorAvailable"),
                cancellation: symbol!("WebAuthNGetCancellationId"),
                cancel: symbol!("WebAuthNCancelCurrentOperation"),
                create: symbol!("WebAuthNAuthenticatorMakeCredential"),
                get: symbol!("WebAuthNAuthenticatorGetAssertion"),
                free_creation: symbol!("WebAuthNFreeCredentialAttestation"),
                free_assertion: symbol!("WebAuthNFreeAssertion"),
                _library: library,
            })
        }
    })
    .as_ref()
    .map_err(Clone::clone)
}
pub(super) fn preflight(parent: &Parent) -> Result<()> {
    let api = api()?;
    // Reject a destroyed or recycled HWND, including one now owned by another
    // process. The UI captures this value from its actual native window.
    let mut process = 0;
    if parent.windows == 0
        || unsafe { IsWindow(parent.windows as HWND) } == 0
        || unsafe { GetWindowThreadProcessId(parent.windows as HWND, &mut process) } == 0
        || process != unsafe { GetCurrentProcessId() }
    {
        return Err("The Bluefin window is not available for the passkey prompt.".into());
    }
    // This query distinguishes an API failure from absence of Windows Hello.
    // Absence of Hello still permits a native external FIDO2 authenticator.
    let mut available = 0;
    if unsafe { (api.version)() } < 1 || unsafe { (api.available)(&mut available) } < 0 {
        return Err("Windows could not determine its native passkey capability.".into());
    }
    Ok(())
}
fn wide(value: &str) -> Result<Vec<u16>> {
    if value.is_empty() || value.len() > 4096 || value.contains('\0') {
        return Err("Invalid passkey label.".into());
    }
    Ok(value.encode_utf16().chain(Some(0)).collect())
}
fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| "Invalid native passkey options.".into())
}
fn timeout(value: &Value) -> u32 {
    value["timeout"]
        .as_u64()
        .unwrap_or(60_000)
        .clamp(1_000, 120_000) as u32
}
struct Operation {
    done: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Operation {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}
fn watch(api: &'static Api, id: GUID, cancel: Arc<Cancellation>) -> Result<Operation> {
    let done = Arc::new(AtomicBool::new(false));
    let finished = done.clone();
    let retry_cancel = cancel.clone();
    let worker = std::thread::Builder::new()
        .name("bluefin-passkey-cancel".into())
        .spawn(move || {
            while !finished.load(Ordering::Acquire) {
                if retry_cancel.canceled() {
                    // Retrying closes the race where Cancel precedes OS registration.
                    unsafe {
                        (api.cancel)(&id);
                    }
                }
                std::thread::park_timeout(Duration::from_millis(50));
            }
        })
        .map_err(|_| "The passkey cancellation owner could not start.")?;
    let thread = worker.thread().clone();
    cancel.hook(Arc::new(move || {
        unsafe {
            (api.cancel)(&id);
        }
        thread.unpark();
    }));
    Ok(Operation {
        done,
        worker: Some(worker),
    })
}
unsafe fn bytes(pointer: *const u8, length: u32, max: usize) -> Result<String> {
    let length = length as usize;
    if pointer.is_null() || length == 0 || length > max {
        return Err("Windows returned invalid credential bytes.".into());
    }
    // SAFETY: only a successful OS result reaches this helper. Its owner stays
    // alive until the bounded bytes have been copied and is then freed by Windows.
    Ok(URL_SAFE_NO_PAD.encode(unsafe { std::slice::from_raw_parts(pointer, length) }))
}
struct Creation(*mut WEBAUTHN_CREDENTIAL_ATTESTATION, &'static Api);
impl Drop for Creation {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1.free_creation)(self.0) }
        }
    }
}
struct Assertion(*mut WEBAUTHN_ASSERTION, &'static Api);
impl Drop for Assertion {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1.free_assertion)(self.0) }
        }
    }
}

pub(super) fn credential(
    profile: &Profile,
    parent: &Parent,
    options: &Value,
    cancel: &Arc<Cancellation>,
) -> Result<Option<Value>> {
    preflight(parent)?;
    profile.validate(options)?;
    let api = api()?;
    let mut id = GUID::from_u128(0);
    if unsafe { (api.cancellation)(&mut id) } < 0 {
        return Err("Windows could not create a cancellable passkey request.".into());
    }
    let _operation = watch(api, id, cancel.clone())?;
    if cancel.canceled() {
        return Ok(None);
    }
    let public = &options["publicKey"];
    let registration = options["kind"] == "registration";
    let client = json!({"type":if registration{"webauthn.create"}else{"webauthn.get"},
        "challenge":public["challenge"],"origin":profile.origin,"crossOrigin":false});
    let mut encoded = client.to_string().into_bytes();
    let client = WEBAUTHN_CLIENT_DATA {
        dwVersion: 1,
        cbClientDataJSON: encoded.len() as u32,
        pbClientDataJSON: encoded.as_mut_ptr(),
        pwszHashAlgId: windows_sys::core::w!("SHA-256"),
    };
    let rp = wide(&profile.rp)?;
    let list = public[if registration {
        "excludeCredentials"
    } else {
        "allowCredentials"
    }]
    .as_array();
    if list.is_some_and(|items| items.len() > 128) {
        return Err("Passkey credential list exceeds bounds.".into());
    }
    let mut ids = Vec::new();
    for item in list.into_iter().flatten() {
        if item["type"] != "public-key" {
            return Err("Unsupported passkey credential type.".into());
        }
        ids.push(decode(string(item, "id")?, 2048)?);
    }
    let mut credentials: Vec<_> = ids
        .iter_mut()
        .map(|bytes| WEBAUTHN_CREDENTIAL {
            dwVersion: 1,
            cbId: bytes.len() as u32,
            pbId: bytes.as_mut_ptr(),
            pwszCredentialType: windows_sys::core::w!("public-key"),
        })
        .collect();
    let list = WEBAUTHN_CREDENTIALS {
        cCredentials: credentials.len() as u32,
        pCredentials: if credentials.is_empty() {
            ptr::null_mut()
        } else {
            credentials.as_mut_ptr()
        },
    };
    let response = if registration {
        let rp_name = wide(public["rp"]["name"].as_str().unwrap_or("Bluefin"))?;
        let user = &public["user"];
        let name = wide(string(user, "name")?)?;
        let display = wide(
            user["displayName"]
                .as_str()
                .unwrap_or(string(user, "name")?),
        )?;
        let mut handle = decode(string(user, "id")?, 16)?;
        let user = WEBAUTHN_USER_ENTITY_INFORMATION {
            dwVersion: 1,
            cbId: handle.len() as u32,
            pbId: handle.as_mut_ptr(),
            pwszName: name.as_ptr(),
            pwszDisplayName: display.as_ptr(),
            pwszIcon: ptr::null(),
        };
        let rp = WEBAUTHN_RP_ENTITY_INFORMATION {
            dwVersion: 1,
            pwszId: rp.as_ptr(),
            pwszName: rp_name.as_ptr(),
            pwszIcon: ptr::null(),
        };
        let algorithms = public["pubKeyCredParams"]
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= 16)
            .ok_or("Invalid passkey algorithm list.")?;
        let mut parameters = algorithms
            .iter()
            .map(|value| {
                if value["type"] != "public-key" {
                    return Err("Unsupported passkey algorithm type.".to_owned());
                }
                let algorithm = value["alg"]
                    .as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                    .ok_or("Invalid passkey algorithm.")?;
                Ok(WEBAUTHN_COSE_CREDENTIAL_PARAMETER {
                    dwVersion: 1,
                    pwszCredentialType: windows_sys::core::w!("public-key"),
                    lAlg: algorithm,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let parameters = WEBAUTHN_COSE_CREDENTIAL_PARAMETERS {
            cCredentialParameters: parameters.len() as u32,
            pCredentialParameters: parameters.as_mut_ptr(),
        };
        let make = WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS {
            dwVersion: 3,
            dwTimeoutMilliseconds: timeout(public),
            CredentialList: list,
            bRequireResidentKey: 1,
            dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            dwAttestationConveyancePreference: WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE,
            pCancellationId: &mut id,
            ..Default::default()
        };
        let mut response = Creation(ptr::null_mut(), api);
        let status = unsafe {
            (api.create)(
                parent.windows as HWND,
                &rp,
                &user,
                &parameters,
                &client,
                &make,
                &mut response.0,
            )
        };
        if status < 0 {
            return outcome(status, cancel);
        }
        if response.0.is_null() {
            return Err("Windows returned no credential.".into());
        }
        let value = unsafe { &*response.0 };
        let id = unsafe { bytes(value.pbCredentialId, value.cbCredentialId, 2048)? };
        json!({"id":id,"rawId":id,"type":"public-key","clientExtensionResults":{},
            "response":{"clientDataJSON":URL_SAFE_NO_PAD.encode(&encoded),
                "attestationObject":unsafe{bytes(value.pbAttestationObject,value.cbAttestationObject,32*1024)?}}})
    } else {
        let get = WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS {
            dwVersion: 4,
            dwTimeoutMilliseconds: timeout(public),
            CredentialList: list,
            dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            pCancellationId: &mut id,
            ..Default::default()
        };
        let mut response = Assertion(ptr::null_mut(), api);
        let status = unsafe {
            (api.get)(
                parent.windows as HWND,
                rp.as_ptr(),
                &client,
                &get,
                &mut response.0,
            )
        };
        if status < 0 {
            return outcome(status, cancel);
        }
        if response.0.is_null() {
            return Err("Windows returned no credential.".into());
        }
        let value = unsafe { &*response.0 };
        let id = unsafe { bytes(value.Credential.pbId, value.Credential.cbId, 2048)? };
        json!({"id":id,"rawId":id,"type":"public-key","clientExtensionResults":{},
            "response":{"clientDataJSON":URL_SAFE_NO_PAD.encode(&encoded),
                "authenticatorData":unsafe{bytes(value.pbAuthenticatorData,value.cbAuthenticatorData,8192)?},
                "signature":unsafe{bytes(value.pbSignature,value.cbSignature,8192)?},
                "userHandle":unsafe{bytes(value.pbUserId,value.cbUserId,16)?}}})
    };
    if cancel.canceled() {
        Ok(None)
    } else {
        Ok(Some(response))
    }
}
fn outcome(status: HRESULT, cancel: &Cancellation) -> Result<Option<Value>> {
    // NTE_USER_CANCELLED, HRESULT_FROM_WIN32(ERROR_CANCELLED), and
    // NTE_NOT_FOUND are ordinary closed/timed-out/no-match sheets.
    if cancel.canceled() || matches!(status as u32, 0x8009_0036 | 0x8007_04c7 | 0x8009_0011) {
        Ok(None)
    } else {
        Err(format!(
            "Windows could not complete this passkey request (0x{:08x}). Your connection is saved.",
            status as u32
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_api_symbols_and_cancellation_id_are_available_without_a_prompt() {
        let api = api().expect("Windows 10 1903 or later must expose the native WebAuthn API");
        assert!(unsafe { (api.version)() } >= 1);
        let mut available = 0;
        assert!(unsafe { (api.available)(&mut available) } >= 0);
        let mut id = GUID::from_u128(0);
        assert!(unsafe { (api.cancellation)(&mut id) } >= 0);
        assert!(
            id.data1 != 0
                || id.data2 != 0
                || id.data3 != 0
                || id.data4.iter().any(|byte| *byte != 0)
        );
        assert!(preflight(&Parent::default()).is_err());
    }
    #[test]
    fn closed_sheet_is_distinct_from_other_native_failure() {
        let cancel = Cancellation::default();
        for code in [0x8009_0036u32, 0x8007_04c7, 0x8009_0011] {
            assert!(outcome(code as HRESULT, &cancel).unwrap().is_none());
        }
        assert!(outcome(0x8000_4005u32 as HRESULT, &cancel).is_err());
    }
}
