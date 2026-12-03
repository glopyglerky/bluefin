//! Bluefin client protocol over pinned, mutually authenticated PQ TLS.
//! Native adapters keep the device seed in their device-only secure store.
//! This module never accepts a QR relay as permission to contact that relay.
use super::{RESPONSE_MAX, Result, err, text};
use crate::native::{DeviceIdentity, RelayPolicy};
use crate::{
    Error as MeshError, ServerAddress,
    protocol::{Envelope, FinishRejectionReason, Request, Response},
};
use base64_022::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
#[path = "mesh_pool.rs"]
pub(crate) mod pool;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{sync::OnceLock, time::Duration};
use tokio::runtime::Runtime;
use url::Url;
static RUNTIME: OnceLock<std::result::Result<Runtime, String>> = OnceLock::new();
/// Process runtime retained independently of UI and decoder lifetimes.
pub fn runtime() -> Result<&'static Runtime> {
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("bluefin-mesh")
                .enable_all()
                .build()
                .map_err(|_| err("The mesh runtime is unavailable."))
        })
        .as_ref()
        .map_err(Clone::clone)
}
fn failure() -> String {
    err(
        "The secure Bluefin connection failed. Check that the server is reachable and the connection is still approved.",
    )
}
/// Encode protected identity bytes without changing their representation.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}
/// Validate and decode one lowercase 32-byte identity or request identifier.
pub fn bytes32(value: &str) -> Result<[u8; 32]> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(err("Invalid saved connection identity."));
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).map_err(|_| failure())?;
    }
    Ok(out)
}
fn random() -> Result<[u8; 32]> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| failure())?;
    Ok(bytes)
}
/// Restore the protected device identity from its stored seed.
pub fn identity(v: &Value) -> Result<DeviceIdentity> {
    DeviceIdentity::from_seed(bytes32(text(v, "deviceSeed")?)?).map_err(|_| failure())
}
/// Validate the saved Bluefin endpoint, certificate and service pins.
pub fn address(v: &Value) -> Result<ServerAddress> {
    let address: ServerAddress = serde_json::from_value(v.clone())
        .map_err(|_| err("The saved server address is invalid."))?;
    address.validate().map_err(|_| failure())?;
    if address.service != "bluefin/connect/1" {
        return Err(err("This connection belongs to another application."));
    }
    Ok(address)
}
/// Compute the canonical server identity used for account binding.
pub fn server_identity(address: &ServerAddress) -> String {
    address.identity()
}
/// Read the application's relay allowlist, never invitation authorization.
pub fn policy(v: &Value) -> Result<RelayPolicy> {
    let urls = match v.get("relayAllowlist") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(values)) if values.len() <= 16 => values
            .iter()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(failure))
            .collect::<Result<Vec<_>>>()?,
        _ => return Err(err("Invalid application relay policy.")),
    };
    RelayPolicy::allowlist(urls).map_err(|_| err("The configured relay policy is invalid."))
}
async fn exchange(
    v: &Value,
    identity: &DeviceIdentity,
    server: &ServerAddress,
    message: &Value,
) -> Result<Value> {
    exchange_at_generation(v, identity, server, message, pool::generation()).await
}
async fn exchange_at_generation(
    v: &Value,
    identity: &DeviceIdentity,
    server: &ServerAddress,
    message: &Value,
    generation: u64,
) -> Result<Value> {
    let relay_policy = policy(v)?;
    // Pairing retries retain their original request IDs and use a fresh PQ proof.
    // The process endpoint remains shared with ordinary and media requests.
    tokio::time::timeout(Duration::from_secs(45),async{
        let first=exchange_once(identity,&relay_policy,server,message,generation).await;
        // Only exact owner-deduplicated requests may be replayed after unknown
        // delivery. Password/options requests require an explicit user retry.
        if onboarding_retry_allowed(message) && first.as_ref().err().is_some_and(pool::Failure::transport_retry) {
            pool::network_changed().await;
            exchange_once(identity,&relay_policy,server,message,generation).await
        } else { first }
    }).await.map_err(|_|err("The server did not answer in time. Your connection is saved; resume when it is reachable."))?
        .map_err(pool::Failure::message)
}
fn onboarding_retry_allowed(message: &Value) -> bool {
    matches!(
        message["body"]["type"].as_str(),
        Some("begin" | "finish" | "status" | "device_enroll" | "device_enroll_resolve")
    )
}
async fn exchange_once(
    identity: &DeviceIdentity,
    relay_policy: &RelayPolicy,
    server: &ServerAddress,
    message: &Value,
    generation: u64,
) -> std::result::Result<Value, pool::Failure> {
    let mut lease = pool::acquire(
        identity,
        relay_policy,
        server,
        "onboarding",
        generation,
        false,
    )
    .await?;
    let connection = lease.channel();
    connection.send(message).await?;
    Ok(connection.receive::<Value>().await?)
}
pub(super) fn native_passkey_options(value: &Value) -> Result<()> {
    let rp = text(value, "rpId")?;
    let origin = text(value, "origin")?;
    let parsed = Url::parse(origin).map_err(|_| failure())?;
    if parsed.domain() != Some(rp) || origin != format!("https://{rp}") || parsed.port().is_some() {
        return Err(err(
            "The server returned an invalid Bluefin passkey identity.",
        ));
    }
    match value["kind"].as_str() {
        Some("account_verification") if value["publicKey"].is_null() => {
            if value["username"].as_str().is_none_or(|name| {
                name.is_empty() || name.len() > 64 || name.chars().any(char::is_control)
            }) {
                return Err(failure());
            }
        }
        Some(kind @ ("registration" | "assertion")) => {
            let public = &value["publicKey"];
            let supplied = if kind == "registration" {
                public["rp"]["id"].as_str()
            } else {
                public["rpId"].as_str()
            };
            if supplied != Some(rp)
                || public["challenge"]
                    .as_str()
                    .is_none_or(|s| s.is_empty() || s.len() > 256)
            {
                return Err(err(
                    "The server returned mismatched Bluefin passkey options.",
                ));
            }
        }
        _ => {
            return Err(err(
                "The server does not support passkeys inside this Bluefin app.",
            ));
        }
    }
    Ok(())
}
pub(super) fn validate_native_passkey_options(
    server: &ServerAddress,
    options: &Value,
) -> Result<Value> {
    native_passkey_options(options)?;
    let binding = text(options, "accountBindingId")?;
    let expected = server
        .native_passkey_user_handle(binding)
        .map_err(|_| err("The passkey account binding is invalid."))?;
    let expected = URL_SAFE_NO_PAD.encode(expected);
    if options
        .get("expectedUserHandle")
        .is_some_and(|value| value.as_str() != Some(expected.as_str()))
    {
        return Err(err(
            "The passkey belongs to a different Bluefin server or account.",
        ));
    }
    if options["kind"] == "registration"
        && options["publicKey"]["user"]["id"].as_str() != Some(expected.as_str())
    {
        return Err(err(
            "The passkey creation request belongs to a different Bluefin server or account.",
        ));
    }
    let mut validated = options.clone();
    // This value is always computed from the protected local address. A QR or
    // remote options field cannot select another NAS's common-RP credential.
    validated["expectedUserHandle"] = json!(expected);
    Ok(validated)
}
pub(super) fn validate_native_passkey_credential(
    server: &ServerAddress,
    options: &Value,
    credential: &Value,
) -> Result<Value> {
    let options = validate_native_passkey_options(server, options)?;
    if credential["type"] != "public-key" || !credential["response"].is_object() {
        return Err(failure());
    }
    match options["kind"].as_str() {
        Some("registration") => {}
        Some("assertion")
            if credential["response"]["userHandle"].as_str()
                == options["expectedUserHandle"].as_str() => {}
        _ => {
            return Err(err(
                "This passkey belongs to a different Bluefin server or account. Use this server's passkey.",
            ));
        }
    }
    Ok(credential.clone())
}

fn finish_rejection_descriptor(request: &Request, response: &Response) -> Result<Option<Value>> {
    let Some(reason) = response
        .verified_finish_rejection(request)
        .map_err(|_| failure())?
    else {
        return Ok(None);
    };
    let Response::FinishRejected {
        request_id,
        request_hash,
        challenge_id,
        ..
    } = response
    else {
        return Err(failure());
    };
    Ok(Some(
        json!({"kind":"finish_rejected","requestId":hex(request_id),"requestHash":hex(request_hash),
        "challengeId":challenge_id,"reason":reason}),
    ))
}
pub(super) fn verified_finish_rejection_result(
    request: &Request,
    result: &Value,
) -> Result<FinishRejectionReason> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Rejection {
        kind: String,
        request_id: String,
        request_hash: String,
        challenge_id: String,
        reason: FinishRejectionReason,
    }
    let result: Rejection = serde_json::from_value(result.clone()).map_err(|_| failure())?;
    if result.kind != "finish_rejected" {
        return Err(failure());
    }
    let response = Response::FinishRejected {
        request_id: bytes32(&result.request_id)?,
        request_hash: bytes32(&result.request_hash)?,
        challenge_id: result.challenge_id,
        reason: result.reason,
    };
    response
        .verified_finish_rejection(request)
        .map_err(|_| failure())?
        .ok_or_else(failure)
}

pub(super) fn verified_device_enroll_rejection_result(
    request: &Request,
    device_public_key: &[u8],
    result: &Value,
) -> Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Rejection {
        kind: String,
        request_id: String,
        request_hash: String,
        invitation_id: String,
        device_fingerprint: String,
    }
    let result: Rejection = serde_json::from_value(result.clone()).map_err(|_| failure())?;
    if result.kind != "device_enroll_rejected" {
        return Err(failure());
    }
    let response = Response::DeviceEnrollRejected {
        request_id: bytes32(&result.request_id)?,
        request_hash: bytes32(&result.request_hash)?,
        invitation_id: bytes32(&result.invitation_id)?,
        device_fingerprint: bytes32(&result.device_fingerprint)?,
    };
    if !response
        .verified_device_enroll_rejection(request, device_public_key)
        .map_err(|_| failure())?
    {
        return Err(failure());
    }
    Ok(())
}

/// Fence the current request generation and stop endpoints and proxies.
pub fn close_resources() -> Result<()> {
    // Fence old request generations before a late result can recreate an owner.
    let closed = runtime()?
        .block_on(pool::close_all())
        .map_err(pool::Failure::message);
    let approvals = super::mesh_approval_return::close_resources();
    let proxies = super::mesh_proxy::stop_all();
    closed?;
    approvals?;
    proxies
}
fn device_enrollment_request(v: &Value) -> Result<(Request, ServerAddress)> {
    // An expired capsule can still correlate an exact receipt after a lost reply.
    let invite = crate::ConnectInvite::parse(text(v, "code")?)
        .map_err(|_| err("This is not a valid Bluefin connection code."))?;
    invite
        .require_service("bluefin/connect/1")
        .map_err(|_| failure())?;
    if !matches!(
        invite.intent,
        crate::InviteIntent::DeviceConnect | crate::InviteIntent::DeviceApproval
    ) {
        return Err(err(
            "Create a new Bluefin Connect code for this device. An older sign-in code cannot enroll a device key.",
        ));
    }
    let server = invite.server_address();
    let request_id = bytes32(text(v, "requestId")?)?;
    let request = Request::DeviceEnroll {
        request_id,
        invitation: invite,
        device_label: text(v, "deviceLabel")?.into(),
    };
    request.validate().map_err(|_| failure())?;
    Ok((request, server))
}

fn device_enroll(v: &Value, resolve_only: bool) -> Result<Value> {
    let device = identity(v)?;
    let (request, server) = device_enrollment_request(v)?;
    let request_id = request.request_id();
    let response = runtime()?.block_on(async {
        // Resolution belongs to this same admitted operation, even if account
        // resources retire while the original reply is in flight.
        let generation = pool::generation();
        tokio::time::timeout(Duration::from_secs(45), async {
            let message = enrollment_message(&request, resolve_only)?;
            let value = exchange_at_generation(v, &device, &server, &message, generation).await?;
            let mut response: Envelope<Response> =
                serde_json::from_value(value).map_err(|_| failure())?;
            response.require_version().map_err(|_| failure())?;
            if !resolve_only
                && matches!(&response.body, Response::Error { request_id: reply,
                    code: crate::protocol::FailureCode::Used } if *reply == request_id)
            {
                // Used alone is not proof that no active grant exists. Resolve
                // exactly this saved request; never resolve a transport failure.
                let message = enrollment_message(&request, true)?;
                let value = exchange_at_generation(v, &device, &server, &message, generation).await?;
                response = serde_json::from_value(value).map_err(|_| failure())?;
                response.require_version().map_err(|_| failure())?;
            }
            Ok::<_, String>(response)
        })
        .await
        .map_err(|_| err("The server did not answer in time. Your connection is saved; resume when it is reachable."))?
    })?;
    if response
        .body
        .verified_device_enroll_rejection(&request, &device.public_key())
        .map_err(|_| failure())?
    {
        let Response::DeviceEnrollRejected {
            request_id,
            request_hash,
            invitation_id,
            device_fingerprint,
        } = response.body
        else {
            return Err(failure());
        };
        return Ok(
            json!({"kind":"device_enroll_rejected","requestId":hex(&request_id),
            "requestHash":hex(&request_hash),"invitationId":hex(&invitation_id),
            "deviceFingerprint":hex(&device_fingerprint)}),
        );
    }
    match response.body {
        Response::FinishResult {
            request_id: reply,
            session,
        } if reply == request_id && session["kind"] == "session" => {
            let returned = address(&session["server"])?;
            if server_identity(&server) != server_identity(&returned) {
                return Err(failure());
            }
            let origin = text(&session, "apiOrigin")?;
            let parsed = Url::parse(origin).map_err(|_| failure())?;
            if parsed.scheme() != "https"
                || parsed.domain().is_none()
                || parsed.origin().ascii_serialization() != origin
            {
                return Err(failure());
            }
            Ok(json!({"kind":"session","session":session,"serverAddress":server}))
        }
        _ => Err(err(
            "The device connection could not be confirmed. Resume or check the connected devices on your server.",
        )),
    }
}

fn enrollment_message(request: &Request, resolve: bool) -> Result<Value> {
    if resolve {
        let resolution = crate::protocol::DeviceEnrollResolutionRequest::new(request.clone())
            .map_err(|_| failure())?;
        serde_json::to_value(Envelope::new(resolution)).map_err(|_| failure())
    } else {
        serde_json::to_value(Envelope::new(request)).map_err(|_| failure())
    }
}

/// Execute one native PQ protocol or lifecycle operation.
pub fn call(v: &Value, operation: &str) -> Result<Value> {
    match operation {
        "meshRequestIdCreate" => Ok(json!({"requestId":hex(&random()?)})),
        "meshServerIdentity" => {
            Ok(json!({"serverIdentity":server_identity(&address(&v["serverAddress"])?) }))
        }
        "meshRevoke" => runtime()?.block_on(revoke(v)),
        "meshIdentityCreate" => {
            let device = DeviceIdentity::generate().map_err(|_| failure())?;
            let seed = device.export_seed();
            let fingerprint: [u8; 32] = Sha256::digest(device.public_key()).into();
            Ok(
                json!({"deviceSeed":hex(seed.as_ref()),"deviceId":format!("mesh-{}",hex(&fingerprint)),
                "beginRequestId":hex(&random()?),"finishRequestId":hex(&random()?)}),
            )
        }
        "meshDeviceEnroll" => device_enroll(v, false),
        "meshDeviceEnrollResolve" => device_enroll(v, true),
        "meshDeviceEnrollRejectionValidate" => {
            let device = identity(v)?;
            let (request, _) = device_enrollment_request(v)?;
            verified_device_enroll_rejection_result(
                &request,
                &device.public_key(),
                &v["rejection"],
            )?;
            Ok(v["rejection"].clone())
        }
        "meshBegin" => {
            let device = identity(v)?;
            let invite = super::mesh_onboarding::parse(text(v, "code")?)?;
            let server = invite.server_address();
            let request_id = bytes32(text(v, "requestId")?)?;
            let account_name = v
                .get("accountName")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let request = Request::Begin {
                request_id,
                invitation: invite,
                device_public_key: device.public_key(),
                device_label: text(v, "deviceLabel")?.into(),
                account_name,
            };
            request
                .validate()
                .map_err(|_| err("Invalid connection request."))?;
            let message = serde_json::to_value(Envelope::new(request)).map_err(|_| failure())?;
            let value = runtime()?.block_on(exchange(v, &device, &server, &message))?;
            let response: Envelope<Response> =
                serde_json::from_value(value).map_err(|_| failure())?;
            response.require_version().map_err(|_| failure())?;
            match response.body {
                Response::BeginResult {
                    request_id: reply,
                    challenge_id,
                    expires_at_unix_ms,
                    passkey_options,
                    device_proof_message,
                } if reply == request_id => {
                    let origin = passkey_options["origin"]
                        .as_str()
                        .ok_or_else(failure)?
                        .to_owned();
                    let parsed = Url::parse(&origin).map_err(|_| failure())?;
                    if parsed.scheme() != "https"
                        || parsed.domain().is_none()
                        || parsed.origin().ascii_serialization() != origin
                    {
                        return Err(err("The server has no valid passkey origin."));
                    }
                    Ok(
                        json!({"challengeId":challenge_id,"expiresAtUnixMs":expires_at_unix_ms,
                        "passkey":passkey_options,"deviceProofMessage":device_proof_message,"serverAddress":server,"apiOrigin":origin}),
                    )
                }
                _ => Err(err(
                    "This connection code is unavailable. Ask for a new code.",
                )),
            }
        }
        "meshPasskeyRequestValidate" => {
            let server = address(&v["serverAddress"])?;
            let validated = validate_native_passkey_options(&server, &v["options"])?;
            Ok(
                json!({"expectedUserHandle":validated["expectedUserHandle"],"validatedOptions":validated}),
            )
        }
        "meshPasskeyCredentialValidate" => {
            let server = address(&v["serverAddress"])?;
            Ok(
                json!({"credential":validate_native_passkey_credential(&server,&v["options"],&v["credential"])?}),
            )
        }
        "meshPasskeyOptions" => {
            let device = identity(v)?;
            let server = address(&v["serverAddress"])?;
            let challenge = text(v, "challengeId")?;
            bytes32(challenge)?;
            let request_id = random()?;
            let mut request = json!({"version":1,"body":{"type":"passkey_options","request_id":request_id,"challenge_id":challenge}});
            if let Some(password) = v.get("password").filter(|p| !p.is_null()) {
                let password = password
                    .as_str()
                    .filter(|p| !p.is_empty() && p.len() <= 512)
                    .ok_or_else(|| err("Enter your existing account password."))?;
                request["body"]["password"] = json!(password);
            }
            let response = runtime()?.block_on(exchange(v, &device, &server, &request))?;
            if response["version"] != 1 || response["body"]["request_id"] != json!(request_id) {
                return Err(failure());
            }
            if response["body"]["code"] == "native_unavailable" {
                return Err(err(
                    "This Bluefin server needs its native passkey profile configured. Update the server to connect in the app.",
                ));
            }
            if response["body"]["type"] != "passkey_options_result"
                || response["body"]["challenge_id"] != challenge
            {
                return Err(err(
                    "Your account could not be verified. Check your password and resume this connection.",
                ));
            }
            let options = response["body"]["passkey_options"].clone();
            validate_native_passkey_options(&server, &options)
        }
        "meshFinishPrepare" => {
            let device = identity(v)?;
            let proof = text(v, "deviceProofMessage")?;
            if !proof.starts_with("bluefin-mesh-device-v1:") {
                return Err(failure());
            }
            let request = Request::Finish {
                request_id: bytes32(text(v, "requestId")?)?,
                challenge_id: text(v, "challengeId")?.into(),
                passkey_response: v["passkeyResponse"].clone(),
                device_signature: device.sign(proof.as_bytes()).map_err(|_| failure())?,
            };
            request.validate().map_err(|_| failure())?;
            // Save these exact bytes before sending. ML-DSA may randomize a signature;
            // re-signing a retry would change the durable request digest.
            let wire = serde_json::to_value(Envelope::new(request)).map_err(|_| failure())?;
            Ok(json!({"request":wire}))
        }
        "meshFinishRejectionValidate" => {
            let request: Envelope<Request> =
                serde_json::from_value(v["request"].clone()).map_err(|_| failure())?;
            request.require_version().map_err(|_| failure())?;
            verified_finish_rejection_result(&request.body, &v["result"])?;
            Ok(v["result"].clone())
        }
        "meshFinish" => {
            let device = identity(v)?;
            let server = address(&v["serverAddress"])?;
            let request: Envelope<Request> =
                serde_json::from_value(v["request"].clone()).map_err(|_| failure())?;
            request.require_version().map_err(|_| failure())?;
            request.body.validate().map_err(|_| failure())?;
            if !matches!(request.body, Request::Finish { .. }) {
                return Err(failure());
            }
            let expected = request.body.request_id();
            let value = runtime()?.block_on(exchange(v, &device, &server, &v["request"]))?;
            let response: Envelope<Response> =
                serde_json::from_value(value).map_err(|_| failure())?;
            response.require_version().map_err(|_| failure())?;
            if let Some(rejected) = finish_rejection_descriptor(&request.body, &response.body)? {
                return Ok(rejected);
            }
            match response.body {
                Response::FinishResult {
                    request_id,
                    session,
                } if request_id == expected => {
                    if session["kind"] != "session" && session["kind"] != "signup" {
                        return Err(failure());
                    }
                    Ok(session)
                }
                _ => Err(err(
                    "This connection request could not be completed. Retry the saved request or create a new code.",
                )),
            }
        }
        "meshStatus" => {
            let device = identity(v)?;
            let server = address(&v["serverAddress"])?;
            let handle = text(v, "handle")?;
            bytes32(handle)?;
            let request = json!({"version":1,"body":{"type":"status","handle":handle}});
            let response = runtime()?.block_on(exchange(v, &device, &server, &request))?;
            if response["version"] != 1
                || response["body"]["type"] != "status_result"
                || response["body"]["handle"] != handle
            {
                return Err(failure());
            }
            Ok(response["body"].clone())
        }
        "meshSessionAdmit" => {
            let config = Config::admit(v)?;
            Ok(json!({"owner":hex(&config.owner_stamp()?)}))
        }
        "meshSessionOwner" => {
            let config = Config::validate(v)?;
            Ok(json!({"owner":hex(&config.owner_stamp()?)}))
        }
        "meshImage" => {
            let config = Config::from_request(v)?;
            let target = Url::parse(text(v, "resource")?).map_err(|_| failure())?;
            let path = config.path(&target)?;
            if !super::mesh_proxy::media_path(&path) {
                return Err(err("Unsupported mesh image route."));
            }
            let response = runtime()?.block_on(fetch(v, &config, "GET", &path, &[], None, true))?;
            if response.status != 200
                || !response.mime.starts_with("image/")
                || response.bytes.len() > 5 * 1024 * 1024
            {
                return Err(failure());
            }
            Ok(json!({"bytesBase64":STANDARD.encode(response.bytes),"mime":response.mime}))
        }
        "meshNetworkChanged" => {
            Ok(json!({"notified":runtime()?.block_on(pool::network_changed())}))
        }
        "meshWarmConnection" => {
            let config = Config::from_request(v)?;
            // A cold warmup includes QUIC and the pinned PQ handshake. Give it
            // the ordinary read budget instead of cancelling a valid handshake.
            let result = runtime()?.block_on(fetch_checked(
                &config,
                "GET",
                "/System/Ping",
                &[],
                None,
                false,
            ));
            let endpoint_id = hex(&config.server.endpoint_id);
            Ok(match result {
                Ok(response) if response.status == 200 => {
                    json!({"connected":true,"retryable":false,
                    "reason":"ready","endpointId":endpoint_id})
                }
                Ok(response) => json!({"connected":false,"retryable":response.status>=500,
                    "reason":if response.status==401||response.status==403{"authorization"}else{"server"},
                    "endpointId":endpoint_id}),
                Err(problem) => json!({"connected":false,"retryable":problem.retryable(),
                    "reason":problem.reason(),"endpointId":endpoint_id}),
            })
        }
        "meshSuspendResources" => {
            // An offline download owns a loopback proxy even without a player.
            // Its Tunnel guard retires it on completion; background must not.
            let retired = runtime()?
                .block_on(pool::suspend_idle())
                .map_err(pool::Failure::message);
            let approvals = super::mesh_approval_return::close_resources();
            let retired = retired?;
            approvals?;
            Ok(json!({"retired":retired}))
        }
        "meshCloseResources" => {
            close_resources()?;
            Ok(Value::Null)
        }
        _ => Err(err("Unsupported mesh operation.")),
    }
}
/// A validated account session captured with its process request generation.
#[derive(Clone)]
pub struct Config {
    /// Protected device key, reconstructed only from the adapter's durable store.
    pub identity: DeviceIdentity,
    /// Original endpoint, certificate and service pins.
    pub server: ServerAddress,
    /// Account grant bound to this device identity.
    pub session_id: String,
    /// Logical resource origin used only for same-session path validation.
    pub origin: Url,
    /// Application-configured relay permission.
    pub relay_policy: RelayPolicy,
    /// Process ownership generation captured before a network effect.
    pub generation: u64,
}
impl Config {
    /// Validate protected fields without granting network authority.
    /// The zero generation cannot acquire an endpoint or media route.
    pub fn validate(v: &Value) -> Result<Self> {
        let mesh = v
            .get("mesh")
            .filter(|m| m.is_object())
            .ok_or_else(|| err("No saved mesh connection."))?;
        let identity = identity(mesh)?;
        let server = address(&mesh["serverAddress"])?;
        let session_id = text(mesh, "sessionId")?.to_owned();
        bytes32(&session_id)?;
        let origin = Url::parse(text(mesh, "apiOrigin")?).map_err(|_| failure())?;
        if origin.scheme() != "https"
            || origin.domain().is_none()
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.query().is_some()
            || origin.fragment().is_some()
            || origin.path() != "/"
        {
            return Err(failure());
        }
        Ok(Self {
            identity,
            server,
            session_id,
            origin,
            relay_policy: policy(v)?,
            generation: 0,
        })
    }
    fn owner_binding(&self) -> ([u8; 32], [u8; 32]) {
        let mut grant = Sha256::new();
        grant.update(b"bluefin-native-session-grant-v1\n");
        grant.update(self.identity.public_key());
        grant.update(self.server.identity().as_bytes());
        grant.update(self.session_id.as_bytes());
        let grant: [u8; 32] = grant.finalize().into();
        let mut binding = Sha256::new();
        binding.update(b"bluefin-native-session-owner-v1\n");
        binding.update(grant);
        binding.update(self.origin.as_str().as_bytes());
        (grant, binding.finalize().into())
    }
    pub(super) fn admit(v: &Value) -> Result<Self> {
        let mut config = Self::validate(v)?;
        let (grant, binding) = config.owner_binding();
        let stamp = pool::admit_account(grant, binding).map_err(pool::Failure::message)?;
        config.generation =
            pool::account_generation(&grant, &binding, &stamp).map_err(pool::Failure::message)?;
        Ok(config)
    }
    pub(super) fn owner_stamp(&self) -> Result<[u8; 32]> {
        let (grant, binding) = self.owner_binding();
        pool::account_stamp(&grant, &binding).map_err(pool::Failure::message)
    }
    /// Retain the owner captured before dispatch; never recapture the pool generation.
    pub fn from_request(v: &Value) -> Result<Self> {
        let mut config = Self::validate(v)?;
        let stamp = v["meshOwner"]
            .as_str()
            .and_then(|value| bytes32(value).ok())
            .ok_or_else(|| pool::Failure::Retired.message())?;
        let (grant, binding) = config.owner_binding();
        config.generation =
            pool::account_generation(&grant, &binding, &stamp).map_err(pool::Failure::message)?;
        Ok(config)
    }
    // Only exact revocation and internally scoped playback cleanup may renew
    // transport after local retirement. This never creates an account owner.
    pub(super) fn for_retirement(v: &Value) -> Result<Self> {
        let mut config = Self::validate(v)?;
        config.generation = pool::generation();
        Ok(config)
    }
    /// Extract a bounded path only from the saved original logical origin.
    pub fn path(&self, target: &Url) -> Result<String> {
        if target.origin() != self.origin.origin()
            || !target.username().is_empty()
            || target.password().is_some()
            || target.fragment().is_some()
        {
            return Err(err("This resource is outside the paired server."));
        }
        let mut result = target.path().to_owned();
        if let Some(query) = target.query() {
            result.push('?');
            result.push_str(query);
        }
        if result.len() > 8192 {
            return Err(err("The resource path is too long."));
        }
        Ok(result)
    }
}
pub(super) struct HttpResponse {
    pub status: u16,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub etag: Option<String>,
}
fn request_payload(
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: Option<Vec<u8>>,
    media: bool,
) -> Result<Value> {
    let bytes = body.unwrap_or_default();
    if bytes.len() > request_body_limit(method, path) {
        return Err(err("This mesh request is too large."));
    }
    let mut request = json!({"method":method,"path":path,"headers":headers,"body":[]});
    if !media
        && ((method == "PUT" && path == "/sports/api/v1/preferences")
            || (method == "POST" && path == crate::protocol::DEVICE_CONTROL_PATH))
    {
        let value: Value =
            serde_json::from_slice(&bytes).map_err(|_| err("Invalid compact control request"))?;
        if !value.is_object() {
            return Err(err("Invalid compact control request"));
        }
        request["json_body"] = value;
    } else {
        request["body"] = json!(bytes);
    }
    Ok(request)
}
pub(super) async fn channel(
    config: &Config,
    reuse: bool,
) -> std::result::Result<pool::Lease, pool::Failure> {
    pool::acquire(
        &config.identity,
        &config.relay_policy,
        &config.server,
        &config.session_id,
        config.generation,
        reuse,
    )
    .await
}
pub(super) async fn fetch(
    _v: &Value,
    config: &Config,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: Option<Vec<u8>>,
    media: bool,
) -> Result<HttpResponse> {
    fetch_checked(config, method, path, headers, body, media)
        .await
        .map_err(pool::Failure::message)
}
async fn fetch_checked(
    config: &Config,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: Option<Vec<u8>>,
    media: bool,
) -> std::result::Result<HttpResponse, pool::Failure> {
    fetch_bounded(
        config,
        method,
        path,
        headers,
        body,
        media,
        Duration::from_secs(45),
    )
    .await
}
pub(super) async fn fetch_bounded(
    config: &Config,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: Option<Vec<u8>>,
    media: bool,
    budget: Duration,
) -> std::result::Result<HttpResponse, pool::Failure> {
    let request =
        request_payload(method, path, headers, body, media).map_err(pool::Failure::Local)?;
    tokio::time::timeout(budget, async {
        let first = fetch_attempt(config, &request, media).await;
        // A poisoned/stale transport may be retried once for reads. A mutation's
        // uncertain delivery is returned to its owner; this layer never replays it.
        if read_retry_allowed(method, path)
            && first
                .as_ref()
                .err()
                .is_some_and(pool::Failure::transport_retry)
        {
            fetch_attempt(config, &request, media).await
        } else {
            first
        }
    })
    .await
    .map_err(|_| pool::Failure::Transport(MeshError::Timeout))?
}
// Retry only known read routes. HTTP method alone cannot make an application
// endpoint safe: a legacy GET may create a session, challenge or other effect.
fn read_retry_allowed(method: &str, path: &str) -> bool {
    if !matches!(method, "GET" | "HEAD") {
        return false;
    }
    let route = path.split('?').next().unwrap_or("");
    let parts: Vec<_> = route.split('/').filter(|part| !part.is_empty()).collect();
    match parts.as_slice() {
        ["System", "Ping"] | ["Users", "Me"] | ["Items"] => true,
        ["Items", id] => !id.is_empty(),
        ["Items", id, "Images", ..] => !id.is_empty(),
        ["Users", user, "Items", ..] => !user.is_empty(),
        ["Shows", "NextUp" | "Upcoming"] => true,
        ["Shows", id, "Seasons" | "Episodes"] => !id.is_empty(),
        [
            "LiveTv",
            "Channels" | "Programs" | "RecommendedPrograms",
            ..,
        ] => true,
        ["sports", "api", "v1", "home" | "preferences" | "scoreboard"] => true,
        ["sports", "api", "v1", "standings" | "logos", id] => !id.is_empty(),
        ["sports", "api", "v1", "events", league, id] => !league.is_empty() && !id.is_empty(),
        _ => false,
    }
}
async fn fetch_attempt(
    config: &Config,
    request: &Value,
    media: bool,
) -> std::result::Result<HttpResponse, pool::Failure> {
    let response_limit = if media {
        RESPONSE_MAX
    } else {
        response_limit(
            request["method"].as_str().unwrap_or(""),
            request["path"].as_str().unwrap_or(""),
        )
    };
    let mut lease = channel(config, true).await?;
    let connection = lease.channel();
    connection
        .send(
            &json!({"version":1,"body":{"type":if media{"media"}else{"control"},
        "session_id":config.session_id,"binding":connection.binding(),"request":request}}),
        )
        .await?;
    let head: Value = connection.receive().await?;
    if head["version"] != 1 || head["body"]["type"] != "response_head" {
        return Err(MeshError::InvalidMessage.into());
    }
    let status = head["body"]["status"]
        .as_u64()
        .filter(|s| (100..=599).contains(s))
        .ok_or(MeshError::InvalidMessage)? as u16;
    let headers: Vec<(String, String)> = serde_json::from_value(head["body"]["headers"].clone())
        .map_err(|_| MeshError::InvalidMessage)?;
    let mime = headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let etag = headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("etag"))
        .map(|(_, v)| v.clone());
    let mut bytes = Vec::new();
    loop {
        let frame: Value = connection.receive().await?;
        if frame["version"] != 1 {
            return Err(MeshError::InvalidMessage.into());
        }
        match frame["body"]["type"].as_str() {
            Some("response_end") => break,
            Some("response_chunk") => {
                let chunk: Vec<u8> = serde_json::from_value(frame["body"]["bytes"].clone())
                    .map_err(|_| MeshError::InvalidMessage)?;
                if chunk.len() > 8192 || bytes.len().saturating_add(chunk.len()) > response_limit {
                    return Err(MeshError::TooLarge.into());
                }
                bytes.extend(chunk);
            }
            _ => return Err(MeshError::InvalidMessage.into()),
        }
    }
    lease.release();
    Ok(HttpResponse {
        status,
        mime,
        bytes,
        etag,
    })
}

fn request_body_limit(method: &str, path: &str) -> usize {
    if method == "PUT" && path == "/sports/api/v1/preferences" {
        60_000
    } else if method == "POST" && path == crate::protocol::DEVICE_CONTROL_PATH {
        crate::protocol::DEVICE_CONTROL_MAX_BYTES
    } else {
        8192
    }
}

pub(super) fn response_limit(method: &str, path: &str) -> usize {
    if matches!(method, "GET" | "POST") && path == crate::protocol::DEVICE_CONTROL_PATH {
        crate::protocol::DEVICE_CONTROL_RESPONSE_MAX_BYTES
    } else {
        RESPONSE_MAX
    }
}
/// Fetch a bounded JSON response over the pinned account session.
pub fn request(v: &Value, method: &str, target: &Url, body: Option<Value>) -> Result<Value> {
    request_with_headers(v, method, target, body, Vec::new()).map(|(value, _)| value)
}
/// Fetch JSON with caller-owned conditional headers and return its ETag.
pub fn request_with_headers(
    v: &Value,
    method: &str,
    target: &Url,
    body: Option<Value>,
    extra: Vec<(String, String)>,
) -> Result<(Value, Option<String>)> {
    let config = Config::from_request(v)?;
    request_captured(v, &config, method, target, body, extra)
}
pub(super) fn request_captured(
    v: &Value,
    config: &Config,
    method: &str,
    target: &Url,
    body: Option<Value>,
    mut extra: Vec<(String, String)>,
) -> Result<(Value, Option<String>)> {
    let path = config.path(target)?;
    let bytes = body
        .map(|b| serde_json::to_vec(&b).map_err(|_| failure()))
        .transpose()?;
    if bytes
        .as_ref()
        .is_some_and(|b| b.len() > request_body_limit(method, &path))
    {
        return Err(err("This mesh request is too large."));
    }
    if bytes.is_some() {
        extra.push(("content-type".into(), "application/json".into()));
    }
    let headers = extra;
    let response = runtime()?.block_on(fetch(v, config, method, &path, &headers, bytes, false))?;
    if v["operation"] == "meshAccountInvite"
        && method == "POST"
        && target.path().ends_with("/Bluefin/Accounts/Mesh/Invite")
        && super::mesh_passkey_required(response.status, &response.bytes)
    {
        return Err(super::MESH_PASSKEY_REQUIRED.into());
    }
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "The server refused this request (HTTP {}).",
            response.status
        ));
    }
    let value = if response.bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&response.bytes)
            .map_err(|_| err("The server returned an invalid response."))?
    };
    Ok((value, response.etag))
}

pub(super) async fn revoke(v: &Value) -> Result<Value> {
    let config = Config::for_retirement(v)?;
    let request_id = bytes32(text(v, "requestId")?)?;
    tokio::time::timeout(Duration::from_secs(30),async{
        // Revocation gets a fresh binding; its durable request ID owns retries.
        let mut lease=channel(&config,false).await.map_err(pool::Failure::message)?;
        let connection=lease.channel();
        connection.send(&json!({"version":1,"body":{"type":"revoke_session",
            "session_id":config.session_id,"request_id":request_id,"binding":connection.binding()}}))
            .await.map_err(|e|pool::Failure::from(e).message())?;
        let response:Value=connection.receive().await.map_err(|e|pool::Failure::from(e).message())?;
        if response["version"]!=1||response["body"]["type"]!="session_revoked"
            ||response["body"]["session_id"]!=config.session_id
            ||response["body"]["request_id"]!=json!(request_id){
            return Err(err("The server did not confirm revocation."));
        }
        Ok(Value::Null)
    }).await.map_err(|_|err("Remote sign-out is not confirmed yet."))?
}

#[cfg(test)]
mod sports_preference_body_tests {
    use super::{request_body_limit, request_payload, response_limit};
    use serde_json::json;
    #[test]
    fn installation_imports_fit_one_frame_only_on_the_exact_admin_route() {
        use crate::protocol::{
            DEVICE_CONTROL_MAX_BYTES, DEVICE_CONTROL_PATH, DEVICE_CONTROL_RESPONSE_MAX_BYTES,
            MAX_FRAME_BYTES,
        };
        use base64_022::{Engine as _, engine::general_purpose::STANDARD};
        let body = serde_json::to_vec(&json!({"action":"protocols","command":{"action":"import","label":"Owned sample","data":STANDARD.encode(vec![0x61;32*1024])}})).unwrap();
        let request =
            request_payload("POST", DEVICE_CONTROL_PATH, &[], Some(body.clone()), false).unwrap();
        assert!(request["json_body"].is_object());
        let envelope = json!({"version":1,"body":{"type":"control","session_id":"a".repeat(64),"binding":vec![1;32],"request":request}});
        assert!(serde_json::to_vec(&envelope).unwrap().len() < MAX_FRAME_BYTES);
        assert_eq!(
            request_body_limit("POST", DEVICE_CONTROL_PATH),
            DEVICE_CONTROL_MAX_BYTES
        );
        assert_eq!(
            response_limit("POST", DEVICE_CONTROL_PATH),
            DEVICE_CONTROL_RESPONSE_MAX_BYTES
        );
        for (method, path) in [
            ("PUT", DEVICE_CONTROL_PATH),
            ("POST", "/Bluefin/Connect/Devices/"),
            ("POST", "/Bluefin/Connect/Devices?admin=true"),
            ("POST", "/Items"),
        ] {
            assert_eq!(request_body_limit(method, path), 8192);
            assert!(request_payload(method, path, &[], Some(body.clone()), false).is_err());
            assert_eq!(response_limit(method, path), super::RESPONSE_MAX);
        }
        assert!(
            request_payload(
                "POST",
                DEVICE_CONTROL_PATH,
                &[],
                Some(vec![b' '; DEVICE_CONTROL_MAX_BYTES + 1]),
                false
            )
            .is_err()
        );
    }
    #[test]
    fn larger_body_requires_the_exact_preference_cas_route() {
        assert_eq!(
            request_body_limit("PUT", "/sports/api/v1/preferences"),
            60_000
        );
        for (method, path) in [
            ("POST", "/sports/api/v1/preferences"),
            ("GET", "/sports/api/v1/preferences"),
            ("PUT", "/sports/api/v1/preferences?userId=other"),
            ("PUT", "/sports/api/v1/preferences/"),
            ("PUT", "/Users/preferences"),
        ] {
            assert_eq!(request_body_limit(method, path), 8192);
        }
    }
    #[test]
    fn preference_json_fits_existing_mesh_frame_without_byte_array_expansion() {
        let value = json!({"teams":["x".repeat(59_000)]});
        let bytes = serde_json::to_vec(&value).unwrap();
        let headers = vec![("if-match".to_owned(), "\"1\"".to_owned())];
        let request = request_payload(
            "PUT",
            "/sports/api/v1/preferences",
            &headers,
            Some(bytes.clone()),
            false,
        )
        .unwrap();
        assert_eq!(request["body"], json!([]));
        assert_eq!(request["json_body"], value);
        assert_eq!(request["headers"], json!(headers));
        let frame = json!({"version":1,"body":{"type":"control","session_id":"s".repeat(64),
            "binding":"b".repeat(64),"request":request}});
        assert!(serde_json::to_vec(&frame).unwrap().len() < 65_536);
        assert!(
            request_payload(
                "POST",
                "/sports/api/v1/preferences",
                &headers,
                Some(bytes),
                false
            )
            .is_err()
        );
        let ordinary = request_payload(
            "POST",
            "/Sessions/Playing",
            &[],
            Some(b"{}".to_vec()),
            false,
        )
        .unwrap();
        assert!(ordinary.get("json_body").is_none());
        assert_eq!(ordinary["body"], json!([123, 125]));
        assert!(
            request_payload(
                "PUT",
                "/sports/api/v1/preferences",
                &headers,
                Some(b"null".to_vec()),
                false
            )
            .is_err()
        );
    }
}

#[cfg(test)]
#[path = "mesh_connection_tests.rs"]
mod connection_reuse_tests;
