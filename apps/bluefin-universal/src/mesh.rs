//! Browser pairing and requests. Browser APIs are narrow platform bindings;
//! policy, retries, device identity and authorization framing remain in Rust.
use crate::protocol::{self, Result, Session};
use mesh_connect::{
    ConnectInvite, InviteIntent, ServerAddress,
    browser::{DeviceIdentity, PqcConnection, PqcEndpoint, RelayPolicy, now_ms},
    protocol::{Envelope, Request, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};
use url::Url;
use wasm_bindgen::prelude::*;
use zeroize::Zeroize;

#[path = "mesh_approval.rs"]
mod approval;
pub use approval::{deliver as deliver_approval, request_access, request_status, resume_delivery};

const HANDLE_PREFIX: &str = "bluefin-mesh-v1:";
const SERVICE: &str = "bluefin/connect/1";

#[cfg_attr(
    feature = "tv-web-host",
    wasm_bindgen(module = "/tv-account-platform.js")
)]
#[cfg_attr(
    not(feature = "tv-web-host"),
    wasm_bindgen(module = "/mesh-platform.js")
)]
extern "C" {
    #[wasm_bindgen(catch, js_name = loadMeshVault)]
    async fn load_vault() -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = saveMeshVault)]
    async fn save_vault(
        revision: f64,
        value: Option<String>,
    ) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = takeMeshLaunch)]
    fn take_launch() -> String;
    #[wasm_bindgen(catch, js_name = readMeshPolicy)]
    async fn read_policy() -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = selectMeshStorage)]
    async fn select_storage(remember: bool) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = meshRemembered)]
    fn remembered_storage() -> bool;
    #[wasm_bindgen(catch, js_name = loadOrCreateMeshInstallation)]
    async fn load_or_create_installation(candidate: &str) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = cancelMeshPasskey)]
    fn cancel_platform_passkey();
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    version: u16,
    enabled: bool,
    relays: Vec<String>,
}
async fn relay_urls() -> Result<Vec<String>> {
    let value = read_policy()
        .await
        .map_err(|_| "Browser mesh policy is unavailable.")?;
    let value: Policy =
        serde_json::from_str(&value.as_string().ok_or("Invalid browser mesh policy.")?)
            .map_err(|_| "Invalid browser mesh policy.")?;
    if value.version != 1 || !value.enabled {
        return Err("Secure browser pairing is not enabled for this installation.".into());
    }
    RelayPolicy::allowlist(value.relays.clone())
        .map_err(|_| "No approved browser relay is configured.")?;
    Ok(value.relays)
}
async fn policy() -> Result<RelayPolicy> {
    RelayPolicy::allowlist(relay_urls().await?)
        .map_err(|_| "No approved browser relay is configured.".into())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BeginReply {
    challenge: String,
    expires: u64,
    options: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_options: Option<Value>,
    proof: String,
    origin: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Descriptor {
    kind: String,
    id: String,
    user_id: String,
    username: String,
    expires_at_unix_ms: u64,
    server: ServerAddress,
    api_origin: String,
    authentication: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case", deny_unknown_fields)]
enum Phase {
    ApprovalWaiting,
    Enrolling {
        invite: ConnectInvite,
        request_id: [u8; 32],
        device_label: String,
        #[serde(default)]
        discard_requested: bool,
    },
    Pairing {
        invite: ConnectInvite,
        begin_id: [u8; 32],
        finish_id: [u8; 32],
        account_name: Option<String>,
        reply: Option<BeginReply>,
        finish: Option<Value>,
        #[serde(default)]
        discard_requested: bool,
    },
    Signup {
        server: ServerAddress,
        origin: String,
        handle: String,
        #[serde(default)]
        discard_requested: bool,
    },
    Connected {
        descriptor: Descriptor,
        logout_id: Option<[u8; 32]>,
    },
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u16,
    seed: [u8; 32],
    state: Phase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approval_return: Option<approval::ReturnJournal>,
}
impl Drop for Saved {
    fn drop(&mut self) {
        self.seed.zeroize();
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VaultReply {
    revision: u64,
    value: Option<String>,
}
struct Vault {
    revision: u64,
    saved: Option<Saved>,
}
impl Vault {
    async fn load() -> Result<Self> {
        let value = load_vault()
            .await
            .map_err(|_| "Browser connection state is unavailable.")?;
        let record: VaultReply =
            serde_json::from_str(&value.as_string().ok_or("Invalid connection journal.")?)
                .map_err(|_| "Invalid connection journal.")?;
        if record.revision > 9_007_199_254_740_990 {
            return Err("Connection revision limit.".into());
        }
        let saved: Option<Saved> = record
            .value
            .map(|text| serde_json::from_str(&text).map_err(|_| "Invalid saved connection."))
            .transpose()?;
        if saved
            .as_ref()
            .is_some_and(|saved| saved.version != 1 || saved.seed == [0; 32])
        {
            return Err("Invalid saved connection.".into());
        }
        if let Some(Saved {
            state:
                Phase::Enrolling {
                    invite,
                    request_id,
                    device_label,
                    ..
                },
            ..
        }) = &saved
        {
            crate::mesh_passkey::require_device_connection(invite)?;
            let request = Request::DeviceEnroll {
                request_id: *request_id,
                invitation: invite.clone(),
                device_label: device_label.clone(),
            };
            request
                .validate()
                .map_err(|_| "Invalid saved enrollment request.")?;
        }
        if let Some(saved) = &saved {
            if let Some(journal) = &saved.approval_return {
                journal.validate(saved)?;
            } else if matches!(saved.state, Phase::ApprovalWaiting) {
                return Err("The saved request has no approval listener.".into());
            }
        }
        Ok(Self {
            revision: record.revision,
            saved,
        })
    }
    async fn save(&mut self) -> Result<()> {
        let text = self
            .saved
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|_| "Connection could not be encoded.")?;
        save_vault(self.revision as f64, text).await
            .map_err(|_| "Connection changed in another tab or could not be saved. Resume the saved request.")?;
        self.revision += 1;
        Ok(())
    }
}

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static PAGE_RETIRED: Cell<bool> = const { Cell::new(false) };
    static PAIRING_GENERATION: Cell<u64> = const { Cell::new(0) };
    static NEXT_OWNER: Cell<u64> = const { Cell::new(0) };
    static SESSIONS: RefCell<HashMap<String, Rc<Connected>>> = RefCell::new(HashMap::new());
}
struct Operation;
impl Operation {
    fn enter() -> Result<Self> {
        ensure_page()?;
        if BUSY.with(|busy| busy.replace(true)) {
            return Err("Another connection operation is still finishing.".into());
        }
        Ok(Self)
    }
}
impl Drop for Operation {
    fn drop(&mut self) {
        BUSY.with(|busy| busy.set(false));
    }
}

fn failure() -> String {
    "The pinned secure connection failed. Check the peer and approved relay.".into()
}
fn random() -> Result<[u8; 32]> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Browser secure randomness is unavailable.")?;
    if bytes == [0; 32] {
        return Err("Browser secure randomness failed.".into());
    }
    Ok(bytes)
}
fn valid_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
fn origin(value: &str) -> Result<Url> {
    let parsed = Url::parse(value).map_err(|_| "Invalid paired origin.")?;
    if parsed.scheme() != "https"
        || parsed.domain().is_none()
        || parsed.origin().ascii_serialization() != value
    {
        return Err("The paired service has no valid HTTPS API origin.".into());
    }
    Ok(parsed)
}
#[derive(Clone)]
pub struct PairingStep {
    pub awaiting_password: bool,
    pub account_name: Option<String>,
    pub awaiting_approval: bool,
    pub needs_begin_retry: bool,
    pub needs_finish_retry: bool,
    pub device_enrollment: bool,
    pub needs_fresh_code: bool,
    pub awaiting_device_approval: bool,
}
pub enum Progress {
    Empty,
    AccountUnavailable,
    ClaimExpired,
    Pairing(PairingStep),
    Connected(Session),
}

fn step(saved: &Saved) -> Result<PairingStep> {
    let mut result = PairingStep {
        awaiting_password: false,
        account_name: None,
        awaiting_approval: false,
        needs_begin_retry: false,
        needs_finish_retry: false,
        device_enrollment: false,
        needs_fresh_code: false,
        awaiting_device_approval: false,
    };
    match &saved.state {
        Phase::ApprovalWaiting => result.awaiting_device_approval = true,
        Phase::Enrolling { .. } => {
            result.device_enrollment = true;
            result.needs_finish_retry = true;
        }
        Phase::Pairing { finish, .. } => {
            result.needs_finish_retry = finish.is_some();
            result.needs_fresh_code = finish.is_none();
        }
        Phase::Signup { .. } => result.awaiting_approval = true,
        _ => return Err("The saved connection is already complete.".into()),
    }
    Ok(result)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Installation {
    version: u16,
    seed: [u8; 32],
}
impl Drop for Installation {
    fn drop(&mut self) {
        self.seed.zeroize();
    }
}
async fn installation_identity() -> Result<[u8; 32]> {
    let candidate = Installation {
        version: 1,
        seed: random()?,
    };
    let serialized = zeroize::Zeroizing::new(
        serde_json::to_string(&candidate).map_err(|_| "Cannot encode the installation key.")?,
    );
    let value = load_or_create_installation(&serialized)
        .await
        .map_err(|_| "Bluefin could not save its installation key. No connection was sent.")?;
    let value = zeroize::Zeroizing::new(value.as_string().ok_or("Invalid installation key.")?);
    let saved: Installation =
        serde_json::from_str(&value).map_err(|_| "Invalid installation key.")?;
    if saved.version != 1 || saved.seed == [0; 32] {
        return Err("Invalid installation key.".into());
    }
    DeviceIdentity::from_seed(saved.seed).map_err(|_| "Invalid installation key.")?;
    Ok(saved.seed)
}

async fn select_connection_storage(remember: bool) -> Result<()> {
    if remember != remembered_storage() {
        approval::settle_storage().await?;
    }
    select_storage(remember)
        .await
        .map_err(|_| "Resume the existing connection storage owner first.")?;
    Ok(())
}

pub fn launch_code() -> String {
    take_launch()
}
pub fn image_code(bytes: &[u8]) -> Result<String> {
    let invite = mesh_connect::decode_qr_image_at(bytes, now_ms().map_err(|_| failure())?)
        .map_err(|_| "Choose an image containing one valid unexpired Bluefin connection code.")?;
    invite
        .require_service(SERVICE)
        .map_err(|_| "This code is for another application.")?;
    invite
        .to_code()
        .map_err(|_| "Invalid connection code.".into())
}

fn approval_request_preview(request: mesh_connect::DeviceApprovalRequest) -> Result<Value> {
    request
        .validate_at(now_ms().map_err(|_| failure())?)
        .map_err(|_| "This device request expired. Ask the device for a new one.")?;
    Ok(json!({"code":request.to_code().map_err(|_| failure())?,
        "deviceLabel":request.device_label,"expiresAtUnixMs":request.expires_at_unix_ms,
        "intent":"device_request","service":request.service(),"singleUse":false,
        "automaticReturn":request.return_invitation.is_some()}))
}
pub fn approval_request(code: &str) -> Result<Value> {
    approval_request_preview(
        mesh_connect::DeviceApprovalRequest::parse(code)
            .map_err(|_| "Import the receiving device's Bluefin request code.")?,
    )
}
pub fn approval_request_image(bytes: &[u8]) -> Result<Value> {
    match mesh_connect::decode_connect_qr_image(bytes)
        .map_err(|_| "Choose an image containing exactly one Bluefin device request QR code.")?
    {
        mesh_connect::ConnectCode::DeviceRequest(request) => approval_request_preview(request),
        mesh_connect::ConnectCode::Invitation(_) => {
            Err("This is an invitation. Import the request from the receiving device.".into())
        }
    }
}

async fn exchange_once(
    endpoint: &PqcEndpoint,
    server: &ServerAddress,
    message: &Value,
) -> mesh_connect::Result<Value> {
    let mut connection = endpoint.connect_server(server).await?;
    let result = async {
        connection.send(message).await?;
        connection.receive().await
    }
    .await;
    connection.close().await;
    result
}
async fn exchange(
    endpoint: &PqcEndpoint,
    server: &ServerAddress,
    message: &Value,
) -> Result<Value> {
    let generation = PAIRING_GENERATION.with(Cell::get);
    for attempt in 0..2 {
        match exchange_once(endpoint, server, message).await {
            Ok(value) => return Ok(value),
            Err(error)
                if crate::mesh_retry::retry_transport(
                    message["body"]["type"].as_str(),
                    attempt,
                    &error,
                ) && PAIRING_GENERATION.with(Cell::get) == generation
                    && ensure_page().is_ok() => {}
            Err(_) => return Err(failure()),
        }
    }
    Err(failure())
}
fn ensure_page() -> Result<()> {
    if PAGE_RETIRED.with(Cell::get) {
        Err("This browser page has retired. Reload to connect again.".into())
    } else {
        Ok(())
    }
}
async fn endpoint(saved: &Saved, server: &ServerAddress) -> Result<PqcEndpoint> {
    ensure_page()?;
    let policy = policy().await?;
    ensure_page()?;
    policy
        .permits(server)
        .map_err(|_| "This invitation has no browser route through an approved relay.")?;
    let device = DeviceIdentity::from_seed(saved.seed).map_err(|_| failure())?;
    let endpoint = PqcEndpoint::client_with_policy(&device, policy)
        .await
        .map_err(|_| failure())?;
    if let Err(error) = ensure_page() {
        endpoint.close().await;
        return Err(error);
    }
    Ok(endpoint)
}
async fn cleanup_endpoint(saved: &Saved, server: &ServerAddress) -> Result<PqcEndpoint> {
    let policy = policy().await?;
    policy
        .permits(server)
        .map_err(|_| "This invitation has no browser route through an approved relay.")?;
    let device = DeviceIdentity::from_seed(saved.seed).map_err(|_| failure())?;
    PqcEndpoint::client_with_policy(&device, policy)
        .await
        .map_err(|_| failure())
}

fn parsed_invitation(code: &str) -> Result<ConnectInvite> {
    let invite = ConnectInvite::parse_at(code, now_ms().map_err(|_| failure())?).map_err(
        |_| "This connection code is invalid or expired. Ask the sender for a new invitation.",
    )?;
    invite
        .require_service(SERVICE)
        .map_err(|_| "This invitation belongs to another application.")?;
    Ok(invite)
}

/// Check the capsule without selecting storage, creating a device or sending Begin.
/// A valid capsule still requires current routing and account-owner authorization.
pub fn check_invitation(code: &str) -> Result<()> {
    ensure_page()?;
    let invite = parsed_invitation(code)?;
    crate::mesh_passkey::require_device_connection(&invite)
}

/// Prepare the exact key-bound request before any enrollment transport.
pub async fn begin(code: String, _account_name: String, remember: bool) -> Result<Progress> {
    let _operation = Operation::enter()?;
    let invite = parsed_invitation(&code)?;
    crate::mesh_passkey::require_device_connection(&invite)?;
    select_connection_storage(remember).await?;
    policy()
        .await?
        .permits(&invite.server_address())
        .map_err(|_| "This invitation has no browser route through an approved relay.")?;
    let mut vault = Vault::load().await?;
    if let Some(saved) = &vault.saved {
        if !matches!(&saved.state, Phase::Enrolling { invite: old, .. } if old == &invite) {
            return Err("Resume or discard the saved connection before using another code.".into());
        }
    } else {
        let seed = installation_identity().await?;
        ensure_page()?;
        vault.saved = Some(Saved {
            version: 1,
            seed,
            approval_return: None,
            state: Phase::Enrolling {
                invite,
                request_id: random()?,
                device_label: "Bluefin browser".into(),
                discard_requested: false,
            },
        });
        vault.save().await?;
    }
    Ok(Progress::Pairing(step(
        vault.saved.as_ref().ok_or("Missing saved request.")?,
    )?))
}

pub async fn resume() -> Result<Progress> {
    resume_with_storage(None).await
}
pub async fn resume_remembered() -> Result<Progress> {
    resume_with_storage(Some(true)).await
}
async fn resume_with_storage(remember: Option<bool>) -> Result<Progress> {
    let _operation = Operation::enter()?;
    let generation = PAIRING_GENERATION.with(Cell::get);
    if let Some(remember) = remember {
        select_connection_storage(remember).await?;
    }
    let mut vault = Vault::load().await?;
    let Some(saved) = vault.saved.clone() else {
        return Ok(Progress::Empty);
    };
    match &saved.state {
        Phase::Connected {
            descriptor,
            logout_id,
        } => {
            if logout_id.is_some() {
                revoke_saved(&mut vault).await?;
                Ok(Progress::Empty)
            } else {
                install(saved.clone(), descriptor.clone(), generation)
                    .await
                    .map(Progress::Connected)
            }
        }
        _ => Ok(Progress::Pairing(step(&saved)?)),
    }
}

pub fn suspend_approval() {
    approval::suspend();
}

pub fn cancel_passkey() {
    PAIRING_GENERATION.with(|generation| generation.set(generation.get().wrapping_add(1)));
    cancel_platform_passkey();
}
fn ensure_ceremony(generation: u64) -> Result<()> {
    ensure_page()?;
    if PAIRING_GENERATION.with(Cell::get) != generation {
        return Err("Sign-in was closed. Resume this saved connection to continue.".into());
    }
    Ok(())
}
pub async fn proceed() -> Result<Progress> {
    proceed_with_password(None).await
}
pub async fn proceed_with_password(password: Option<String>) -> Result<Progress> {
    let _operation = Operation::enter()?;
    // Old callers may still supply this field. It cannot start credential proof.
    let _password = zeroize::Zeroizing::new(password);
    let mut vault = Vault::load().await?;
    advance_saved(&mut vault, PAIRING_GENERATION.with(Cell::get)).await
}

fn enrollment_wire(request: &Request, resolve: bool) -> Result<Value> {
    if resolve {
        let resolution =
            mesh_connect::protocol::DeviceEnrollResolutionRequest::new(request.clone())
                .map_err(|_| failure())?;
        serde_json::to_value(Envelope::new(resolution)).map_err(|_| failure())
    } else {
        serde_json::to_value(Envelope::new(request.clone())).map_err(|_| failure())
    }
}

async fn enroll_saved(vault: &mut Vault, saved: &Saved, generation: u64) -> Result<Progress> {
    let Phase::Enrolling {
        invite,
        request_id,
        device_label,
        discard_requested,
    } = &saved.state
    else {
        return Err(failure());
    };
    crate::mesh_passkey::require_device_connection(invite)?;
    let request = Request::DeviceEnroll {
        request_id: *request_id,
        invitation: invite.clone(),
        device_label: device_label.clone(),
    };
    request.validate().map_err(|_| failure())?;
    let server = invite.server_address();
    let ep = endpoint(saved, &server).await?;
    let result = async {
        ensure_ceremony(generation)?;
        let wire = enrollment_wire(&request, *discard_requested)?;
        let value = exchange(&ep, &server, &wire).await?;
        let mut response: Envelope<Response> =
            serde_json::from_value(value).map_err(|_| failure())?;
        response.require_version().map_err(|_| failure())?;
        if !*discard_requested
            && matches!(&response.body,
            Response::Error { request_id: reply, code: mesh_connect::protocol::FailureCode::Used }
                if reply == request_id)
        {
            ensure_ceremony(generation)?;
            let value = exchange(&ep, &server, &enrollment_wire(&request, true)?).await?;
            response = serde_json::from_value(value).map_err(|_| failure())?;
            response.require_version().map_err(|_| failure())?;
        }
        Ok::<_, String>(response)
    }
    .await;
    ep.close().await;
    let response = result?;
    let identity = DeviceIdentity::from_seed(saved.seed).map_err(|_| failure())?;
    if response
        .body
        .verified_device_enroll_rejection(&request, &identity.public_key())
        .map_err(|_| "The device cancellation receipt does not match the saved request.")?
    {
        vault.saved = None;
        vault.save().await?;
        approval::suspend();
        return Ok(Progress::Empty);
    }
    match response.body {
        Response::FinishResult { request_id: reply, session } if reply == *request_id => {
            let api_origin = session["apiOrigin"].as_str().ok_or("Invalid session origin.")?.to_owned();
            accept_descriptor(vault, saved, &server, &api_origin, session, generation).await
        }
        Response::Error { request_id: reply, code: mesh_connect::protocol::FailureCode::Used }
            if reply == *request_id =>
        {
            Err("This code has no matching connection receipt. The exact saved request and key are retained. Check connected devices on your server, then resume.".into())
        }
        _ => Err("The device connection is unconfirmed. Resume the exact saved request.".into()),
    }
}

async fn advance_saved(vault: &mut Vault, generation: u64) -> Result<Progress> {
    let saved = vault.saved.as_ref().ok_or("No saved connection.")?.clone();
    match &saved.state {
        Phase::ApprovalWaiting => return Ok(Progress::Pairing(step(&saved)?)),
        Phase::Enrolling { .. } => return enroll_saved(vault, &saved, generation).await,
        Phase::Pairing { finish: None, .. } => return Ok(Progress::Pairing(step(&saved)?)),
        Phase::Signup {
            server,
            origin: expected_origin,
            handle,
            ..
        } => {
            let ep = endpoint(&saved, server).await?;
            let value = exchange(
                &ep,
                server,
                &json!({"version":1,"body":{"type":"status","handle":handle}}),
            )
            .await;
            ep.close().await;
            let value = value?;
            if value["version"] != 1
                || value["body"]["type"] != "status_result"
                || value["body"]["handle"] != *handle
            {
                return Err(failure());
            }
            return match value["body"]["state"].as_str() {
                Some("pending") => Ok(Progress::Pairing(step(&saved)?)),
                Some("approved") => {
                    accept_descriptor(
                        vault,
                        &saved,
                        server,
                        expected_origin,
                        value["body"]["session"].clone(),
                        generation,
                    )
                    .await
                }
                Some("denied") => {
                    vault.saved = None;
                    vault.save().await?;
                    Ok(Progress::Empty)
                }
                _ => Err("The signup outcome is unconfirmed. Resume the saved request.".into()),
            };
        }
        Phase::Connected {
            descriptor,
            logout_id,
        } => {
            if logout_id.is_some() {
                revoke_saved(vault).await?;
                return Ok(Progress::Empty);
            }
            return install(saved.clone(), descriptor.clone(), generation)
                .await
                .map(Progress::Connected);
        }
        Phase::Pairing { .. } => {}
    }
    let Phase::Pairing {
        invite,
        finish_id,
        reply: Some(reply),
        finish: Some(wire),
        discard_requested,
        ..
    } = &saved.state
    else {
        return Err(failure());
    };
    // Only an already-persisted legacy Finish can reach transport. No options,
    // password exchange, RP matching or browser credential API occurs here.
    let ep = endpoint(&saved, &invite.server_address()).await?;
    let result = exchange(&ep, &invite.server_address(), wire).await;
    ep.close().await;
    let response: Envelope<Response> = serde_json::from_value(result?).map_err(|_| failure())?;
    response.require_version().map_err(|_| failure())?;
    if let Some(rejected) =
        crate::mesh_finish::verify(wire, finish_id, &reply.challenge, &response.body)?
    {
        let Some(Saved {
            state:
                Phase::Pairing {
                    finish_id: stored_id,
                    reply: Some(stored_reply),
                    finish: stored_finish,
                    ..
                },
            ..
        }) = &mut vault.saved
        else {
            return Err(failure());
        };
        rejected.require_current(stored_id, &stored_reply.challenge, stored_finish)?;
        if rejected.terminal() || *discard_requested {
            let expired = rejected.expired();
            vault.saved = None;
            vault.save().await?;
            return Ok(if *discard_requested {
                Progress::Empty
            } else if expired {
                Progress::ClaimExpired
            } else {
                Progress::AccountUnavailable
            });
        }
        rejected.rotate(
            stored_id,
            &stored_reply.challenge,
            stored_finish,
            &mut stored_reply.native_options,
            random()?,
        )?;
        vault.save().await?;
        return Ok(Progress::Pairing(step(
            vault.saved.as_ref().ok_or("Missing saved request.")?,
        )?));
    }
    let Response::FinishResult {
        request_id,
        session,
    } = response.body
    else {
        return Err("The saved connection has not completed. Resume it to retry.".into());
    };
    if request_id != *finish_id {
        return Err(failure());
    }
    if session["kind"] == "signup" {
        let handle = session["handle"]
            .as_str()
            .filter(|v| valid_id(v))
            .ok_or("Invalid signup handle.")?
            .to_owned();
        if let Some(stored) = &mut vault.saved {
            stored.state = Phase::Signup {
                server: invite.server_address(),
                origin: reply.origin.clone(),
                handle,
                discard_requested: *discard_requested,
            };
        }
        vault.save().await?;
        return Ok(Progress::Pairing(step(
            vault.saved.as_ref().ok_or("Missing saved request.")?,
        )?));
    }
    accept_descriptor(
        vault,
        &saved,
        &invite.server_address(),
        &reply.origin,
        session,
        generation,
    )
    .await
}

/// Explicit retirement preserves every request which may already have a grant.
pub async fn discard() -> Result<Progress> {
    discard_expected(None).await
}
/// Installed TV retirement has already fenced its page owner and serialized
/// behind the pending transition. Check its captured session before modifying
/// the durable journal; a replacement account is never retired by an old handle.
#[cfg(feature = "tv-web-host")]
pub(crate) async fn discard_tv(expected: Option<&str>) -> Result<Progress> {
    discard_expected(expected).await
}
async fn discard_expected(expected: Option<&str>) -> Result<Progress> {
    let _operation = Operation::enter()?;
    let mut vault = Vault::load().await?;
    if let Some(expected) = expected {
        if let Some(saved) = vault.saved.as_ref() {
            if !matches!(&saved.state, Phase::Connected{descriptor,..} if format!("{HANDLE_PREFIX}{}",descriptor.id)==expected)
            {
                return Err("The saved account changed before this TV signed out.".into());
            }
        }
    }
    let Some(saved) = &mut vault.saved else {
        return Ok(Progress::Empty);
    };
    match &mut saved.state {
        Phase::ApprovalWaiting | Phase::Pairing { finish: None, .. } => {
            approval::suspend();
            vault.saved = None;
            vault.save().await?;
            return Ok(Progress::Empty);
        }
        Phase::Pairing {
            discard_requested, ..
        }
        | Phase::Enrolling {
            discard_requested, ..
        }
        | Phase::Signup {
            discard_requested, ..
        } => *discard_requested = true,
        Phase::Connected { logout_id, .. } => {
            if logout_id.is_none() {
                *logout_id = Some(random()?);
            }
        }
    }
    vault.save().await?;
    advance_saved(&mut vault, PAIRING_GENERATION.with(Cell::get)).await
}

async fn accept_descriptor(
    vault: &mut Vault,
    saved: &Saved,
    expected: &ServerAddress,
    expected_origin: &str,
    value: Value,
    generation: u64,
) -> Result<Progress> {
    let descriptor: Descriptor =
        serde_json::from_value(value).map_err(|_| "Invalid device session.")?;
    validate_descriptor(&descriptor)?;
    if descriptor.server.endpoint_id != expected.endpoint_id
        || descriptor.server.server_certificate_sha256 != expected.server_certificate_sha256
        || descriptor.server.service != expected.service
        || descriptor.api_origin != expected_origin
    {
        return Err("The session belongs to another peer.".into());
    }
    let discarding = matches!(
        &saved.state,
        Phase::Enrolling {
            discard_requested: true,
            ..
        } | Phase::Pairing {
            discard_requested: true,
            ..
        } | Phase::Signup {
            discard_requested: true,
            ..
        }
    );
    let mut connected = saved.clone();
    connected.state = Phase::Connected {
        descriptor: descriptor.clone(),
        logout_id: if discarding { Some(random()?) } else { None },
    };
    vault.saved = Some(connected.clone());
    vault.save().await?;
    if discarding {
        revoke_saved(vault).await?;
        return Ok(Progress::Empty);
    }
    // Save even when the view closes, but never adopt it into a retired owner.
    ensure_ceremony(generation)?;
    // The spent invitation and its secret are absent from the saved session.
    install(connected, descriptor, generation)
        .await
        .map(Progress::Connected)
}

fn validate_descriptor(value: &Descriptor) -> Result<()> {
    if value.kind != "session"
        || value.authentication != "mldsa65-device"
        || !valid_id(&value.id)
        || value.server.service != SERVICE
        || value.expires_at_unix_ms <= now_ms().map_err(|_| failure())?
    {
        return Err("The saved device session is invalid or expired.".into());
    }
    value.server.validate().map_err(|_| failure())?;
    origin(&value.api_origin)?;
    uuid::Uuid::parse_str(&value.user_id).map_err(|_| "Invalid account identity.")?;
    Ok(())
}

struct Connected {
    saved: Saved,
    descriptor: Descriptor,
    endpoint: PqcEndpoint,
    owner: u64,
    idle: RefCell<Vec<IdleConnection>>,
    blocked: Cell<bool>,
    closing: Cell<bool>,
    active: Cell<usize>,
}
async fn install(saved: Saved, descriptor: Descriptor, generation: u64) -> Result<Session> {
    ensure_ceremony(generation)?;
    validate_descriptor(&descriptor)?;
    install_media_bridge();
    let endpoint = endpoint(&saved, &descriptor.server).await?;
    if let Err(error) = ensure_ceremony(generation) {
        endpoint.close().await;
        return Err(error);
    }
    let token = format!("{HANDLE_PREFIX}{}", descriptor.id);
    let session = Session {
        base: origin(&descriptor.api_origin)?,
        token: token.clone(),
        user: uuid::Uuid::parse_str(&descriptor.user_id)
            .map_err(|_| "Invalid account identity.")?,
    };
    let owner = NEXT_OWNER.with(|next| {
        let owner = next.get().wrapping_add(1).max(1);
        next.set(owner);
        owner
    });
    let connected = Rc::new(Connected {
        saved,
        descriptor,
        endpoint,
        owner,
        idle: RefCell::new(Vec::new()),
        blocked: Cell::new(false),
        closing: Cell::new(false),
        active: Cell::new(0),
    });
    let old = SESSIONS.with(|sessions| {
        sessions
            .borrow_mut()
            .insert(token.clone(), connected.clone())
    });
    if let Some(old) = old {
        old.closing.set(true);
        stop_recovery(&old);
        old.endpoint.close().await;
    }
    if let Err(error) = ensure_ceremony(generation).and_then(|_| ensure_owner(&connected)) {
        retire_local(&token, &connected).await;
        return Err(error);
    }
    start_mesh_recovery(&token, &owner.to_string());
    Ok(session)
}
pub fn is_mesh(handle: &str) -> bool {
    handle.starts_with(HANDLE_PREFIX)
}
pub(crate) fn restored_session(handle: &str) -> Result<Session> {
    ensure_page()?;
    let current = connected(handle)?;
    if current.closing.get() {
        return Err("This device is signing out.".into());
    }
    Ok(Session {
        base: origin(&current.descriptor.api_origin)?,
        token: handle.to_owned(),
        user: uuid::Uuid::parse_str(&current.descriptor.user_id).map_err(|_| failure())?,
    })
}
fn connected(handle: &str) -> Result<Rc<Connected>> {
    SESSIONS
        .with(|sessions| sessions.borrow().get(handle).cloned())
        .ok_or_else(|| "The device connection is not restored. Resume it before continuing.".into())
}
async fn retire_local(handle: &str, session: &Connected) {
    session.closing.set(true);
    stop_recovery(session);
    let owned = SESSIONS.with(|sessions| {
        let mut sessions = sessions.borrow_mut();
        if sessions
            .get(handle)
            .is_some_and(|current| std::ptr::eq(current.as_ref(), session))
        {
            sessions.remove(handle);
            true
        } else {
            false
        }
    });
    if owned {
        stop_mesh_output(handle);
    }
    session.endpoint.close().await;
}
async fn ensure_current(session: &Connected) -> Result<()> {
    ensure_owner(session)?;
    let current = Vault::load().await;
    ensure_owner(session)?;
    let matches = current
        .as_ref()
        .ok()
        .and_then(|vault| vault.saved.as_ref())
        .is_some_and(|saved| {
            matches!(&saved.state,
            Phase::Connected { descriptor, logout_id: None }
                if descriptor.id == session.descriptor.id && saved.seed == session.saved.seed
                    && descriptor.server == session.descriptor.server
                    && descriptor.api_origin == session.descriptor.api_origin
                    && descriptor.user_id == session.descriptor.user_id)
        });
    if !matches {
        let handle = format!("{HANDLE_PREFIX}{}", session.descriptor.id);
        retire_local(&handle, session).await;
        return Err(
            "This browser connection changed or is signing out. Resume its saved state.".into(),
        );
    }
    Ok(())
}

fn ensure_owner(session: &Connected) -> Result<()> {
    ensure_page()?;
    let owned = SESSIONS.with(|sessions| {
        sessions
            .borrow()
            .values()
            .any(|current| std::ptr::eq(current.as_ref(), session))
    });
    if session.closing.get() || !owned {
        return Err(
            "This connection owner has retired. Resume the current saved connection.".into(),
        );
    }
    validate_descriptor(&session.descriptor)
}
fn stop_recovery(session: &Connected) {
    stop_mesh_recovery(
        &format!("{HANDLE_PREFIX}{}", session.descriptor.id),
        &session.owner.to_string(),
    );
    session.idle.borrow_mut().clear();
}
struct IdleConnection {
    connection: PqcConnection,
    completed: u64,
}
fn reuse_connection(session: &Connected, connection: PqcConnection) {
    if ensure_owner(session).is_err() || session.blocked.get() || connection.is_closed() {
        return;
    }
    let Ok(completed) = now_ms() else {
        return;
    };
    let mut idle = session.idle.borrow_mut();
    if idle.len() < 2 {
        idle.push(IdleConnection {
            connection,
            completed,
        });
    }
}
fn ensure_transport(session: &Connected) -> std::result::Result<(), RequestFailure> {
    ensure_owner(session).map_err(RequestFailure::Local)?;
    if session.blocked.get() {
        return Err(RequestFailure::Local(
            "The secure connection needs verification. Resume the saved connection.".into(),
        ));
    }
    Ok(())
}
async fn acquire_connection(
    session: &Connected,
) -> std::result::Result<PqcConnection, RequestFailure> {
    ensure_transport(session)?;
    let now = now_ms().map_err(RequestFailure::Transport)?;
    loop {
        let saved = session.idle.borrow_mut().pop();
        let Some(saved) = saved else {
            break;
        };
        if !saved.connection.is_closed() && now.saturating_sub(saved.completed) < 25_000 {
            return Ok(saved.connection);
        }
    }
    let connection = session
        .endpoint
        .connect_server(&session.descriptor.server)
        .await
        .map_err(RequestFailure::Transport)?;
    ensure_transport(session)?;
    Ok(connection)
}
#[derive(Debug)]
enum RequestFailure {
    Transport(mesh_connect::Error),
    Local(String),
}
impl RequestFailure {
    fn retry_read(&self, method: &str, path: &str, attempt: u8) -> bool {
        matches!(self, Self::Transport(error) if crate::mesh_retry::retry_read(method, path, attempt, error))
    }
    fn message_for(self, method: &str, path: &str) -> String {
        if !crate::mesh_retry::read_retry_allowed(method, path)
            && matches!(&self,Self::Transport(error) if crate::mesh_retry::transient_transport(error))
        {
            return "The request outcome is unconfirmed. Bluefin is reconnecting; refresh before retrying this action.".into();
        }
        self.message()
    }
    fn message(self) -> String {
        match self {
            Self::Transport(error) if crate::mesh_retry::transient_transport(&error) => {
                "The NAS connection was interrupted. Bluefin is reconnecting automatically.".into()
            }
            Self::Transport(_) => failure(),
            Self::Local(message) => message,
        }
    }
}
fn transport_failed(session: &Connected, error: &RequestFailure) {
    if ensure_owner(session).is_err() {
        return;
    }
    if let RequestFailure::Transport(error) = error {
        let retryable = crate::mesh_retry::transient_transport(error);
        if !retryable {
            session.blocked.set(true);
            session.idle.borrow_mut().clear();
        }
        mesh_transport_failed(
            &format!("{HANDLE_PREFIX}{}", session.descriptor.id),
            &session.owner.to_string(),
            retryable,
        );
    }
}
async fn retry_read(session: &Connected) -> std::result::Result<(), RequestFailure> {
    ensure_current(session)
        .await
        .map_err(RequestFailure::Local)?;
    session.endpoint.network_change().await;
    n0_future::time::sleep(Duration::from_millis(200)).await;
    ensure_current(session).await.map_err(RequestFailure::Local)
}

struct Permit(Rc<Connected>);
impl Permit {
    fn acquire(session: Rc<Connected>) -> Result<Self> {
        ensure_owner(&session)?;
        if session.closing.get() || session.active.get() >= 6 {
            return Err("The device connection is busy or closing.".into());
        }
        validate_descriptor(&session.descriptor)?;
        session.active.set(session.active.get() + 1);
        Ok(Self(session))
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.active.set(self.0.active.get().saturating_sub(1));
    }
}

pub async fn request(
    base: &Url,
    handle: &str,
    method: &str,
    path: &str,
    query: &[(&str, String)],
    body: Option<Value>,
) -> Result<Value> {
    if path == "Sessions/Logout" && method == "POST" {
        return logout(handle).await.map(|()| Value::Null);
    }
    let session = connected(handle)?;
    let _permit = Permit::acquire(session.clone())?;
    ensure_current(&session).await?;
    if base.origin().ascii_serialization() != session.descriptor.api_origin {
        return Err("Paired origin mismatch.".into());
    }
    let url = protocol::api_url(base, path, query)?;
    let device_control =
        url.path() == mesh_connect::protocol::DEVICE_CONTROL_PATH && url.query().is_none();
    let body_limit = if device_control && method == "POST" {
        mesh_connect::protocol::DEVICE_CONTROL_MAX_BYTES
    } else {
        8192
    };
    let body = body
        .map(|value| serde_json::to_vec(&value).map_err(|_| failure()))
        .transpose()?;
    if body.as_ref().is_some_and(|bytes| bytes.len() > body_limit) {
        return Err("The mesh request exceeds its size limit.".into());
    }
    let mut headers = vec![];
    if body.is_some() {
        headers.push(("content-type".to_owned(), "application/json".to_owned()));
    }
    let (status, _, bytes) = fetch(
        &session,
        method,
        &url,
        &headers,
        body.unwrap_or_default(),
        false,
        if device_control && matches!(method, "GET" | "POST") {
            mesh_connect::protocol::DEVICE_CONTROL_RESPONSE_MAX_BYTES
        } else {
            protocol::MAX_RESPONSE
        },
    )
    .await?;
    ensure_page()?;
    match status {
        401 => return Err("The NAS did not authorize this request.".into()),
        403 => return Err("This account does not have permission for this action.".into()),
        409 => return Err("The server state changed. Reload before retrying.".into()),
        code if !(200..300).contains(&code) => {
            return Err(format!("The peer returned HTTP {code}."));
        }
        _ => {}
    }
    if bytes.is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_slice(&bytes).map_err(|_| "Invalid peer response.".into())
    }
}

/// Artwork uses the same device proof and peer pin; no bearer or image URL
/// leaves the Rust transport boundary.
pub(crate) async fn artwork(handle: &str, item: &str, backdrop: bool) -> Result<Vec<u8>> {
    artwork_for_cache(handle, item, backdrop)
        .await
        .map_err(|error| error.to_string())
}
pub(crate) async fn artwork_for_cache(
    handle: &str,
    item: &str,
    backdrop: bool,
) -> std::result::Result<Vec<u8>, protocol::ArtworkError> {
    let item = uuid::Uuid::parse_str(item).map_err(|_| "Invalid artwork item.")?;
    if item.is_nil() {
        return Err("Invalid artwork item.".into());
    }
    let session = connected(handle)?;
    let _permit = Permit::acquire(session.clone())?;
    ensure_current(&session).await?;
    let base = origin(&session.descriptor.api_origin)?;
    let path = format!(
        "Items/{}/Images/{}",
        item.simple(),
        if backdrop { "Backdrop" } else { "Primary" }
    );
    let url = protocol::api_url(
        &base,
        &path,
        &[
            ("maxWidth", if backdrop { "1200" } else { "400" }.into()),
            ("quality", "85".into()),
            ("format", "jpg".into()),
        ],
    )?;
    let (status, headers, bytes) = fetch(
        &session,
        "GET",
        &url,
        &[],
        Vec::new(),
        true,
        2 * 1024 * 1024,
    )
    .await?;
    if let Some(error) = protocol::ArtworkError::status(status) {
        return Err(error);
    }
    let allowed = headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-type")
            && ["image/jpeg", "image/png", "image/webp"]
                .contains(&value.split(';').next().unwrap_or("").trim())
    });
    if status != 200 || !allowed {
        return Err(protocol::ArtworkError::Invalid);
    }
    Ok(bytes)
}

/// Compare-and-swap only the signed-in account's Sports presentation choices.
pub(crate) async fn sports_preferences(handle: &str, version: &str, body: &str) -> Result<Value> {
    let revision: u64 = version.parse().map_err(|_| "Invalid Sports revision.")?;
    if revision.to_string() != version || body.len() > bluefin_contract::sports::MAX_BODY_BYTES {
        return Err("Invalid Sports preferences.".into());
    }
    let preferences: bluefin_contract::sports::Preferences =
        serde_json::from_str(body).map_err(|_| "Invalid Sports preferences.")?;
    if !preferences.is_valid() {
        return Err("Invalid Sports preferences.".into());
    }
    let session = connected(handle)?;
    let _permit = Permit::acquire(session.clone())?;
    ensure_current(&session).await?;
    let base = origin(&session.descriptor.api_origin)?;
    let url = protocol::api_url(&base, "sports/api/v1/preferences", &[])?;
    let headers = vec![
        ("content-type".into(), "application/json".into()),
        ("if-match".into(), format!(r#""{revision}""#)),
    ];
    let (status, _, bytes) = fetch(
        &session,
        "PUT",
        &url,
        &headers,
        body.as_bytes().to_vec(),
        false,
        protocol::MAX_RESPONSE,
    )
    .await?;
    ensure_current(&session).await?;
    if !(200..300).contains(&status) {
        return Err(format!("The peer returned HTTP {status}."));
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid Sports preferences response.".into())
}

/// Downloads an admitted Sing stem using the current device proof and pinned
/// peer. A manifest's byte count bounds the transfer; the caller verifies its
/// SHA-256 before decoding or playing any returned audio.
pub(crate) async fn karaoke_stem(
    handle: &str,
    item: &str,
    source: &str,
    revision: &str,
    role: &str,
    expected_bytes: u32,
) -> Result<Vec<u8>> {
    let resource =
        crate::media_resources::karaoke_stem(item, source, revision, role, expected_bytes)?;
    let session = connected(handle)?;
    let _permit = Permit::acquire(session.clone())?;
    ensure_current(&session).await?;
    let base = origin(&session.descriptor.api_origin)?;
    let url = protocol::api_url(&base, &resource.path, &[("MediaSourceId", resource.source)])?;
    let (status, headers, bytes) =
        fetch(&session, "GET", &url, &[], Vec::new(), true, resource.bytes).await?;
    ensure_current(&session).await?;
    let mime = response_mime(&headers);
    if status != 200
        || mime != "audio/wav"
        || !crate::media_resources::wav_matches(&bytes, resource.bytes)
    {
        return Err("The prepared Sing audio changed or is unavailable. Prepare it again.".into());
    }
    Ok(bytes)
}

/// Team artwork is addressed by a public asset digest, never a caller URL.
pub(crate) async fn sports_logo(handle: &str, asset: &str) -> Result<Vec<u8>> {
    let path = crate::media_resources::sports_logo(asset)?;
    let session = connected(handle)?;
    let _permit = Permit::acquire(session.clone())?;
    ensure_current(&session).await?;
    let base = origin(&session.descriptor.api_origin)?;
    let url = protocol::api_url(&base, &path, &[])?;
    let (status, headers, bytes) =
        fetch(&session, "GET", &url, &[], Vec::new(), true, 1024 * 1024).await?;
    ensure_current(&session).await?;
    if status != 200 || !crate::media_resources::image_matches(response_mime(&headers), &bytes) {
        return Err("Team artwork is unavailable.".into());
    }
    Ok(bytes)
}
fn response_mime(headers: &[(String, String)]) -> &str {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.split(';').next().unwrap_or("").trim())
        .unwrap_or("")
}

async fn open_request_once(
    session: &Connected,
    method: &str,
    url: &Url,
    headers: &[(String, String)],
    body: &[u8],
    media: bool,
) -> std::result::Result<(PqcConnection, u16, Vec<(String, String)>), RequestFailure> {
    use RequestFailure::{Local, Transport};
    if url.origin().ascii_serialization() != session.descriptor.api_origin
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(Local("Resource is outside the paired peer.".into()));
    }
    let mut path = url.path().to_owned();
    if let Some(query) = url.query() {
        path.push('?');
        path.push_str(query);
    }
    if path.len() > 8192 {
        return Err(Local("Resource path limit.".into()));
    }
    let compact_limit = if !media && method == "PUT" && url.path() == "/sports/api/v1/preferences" {
        Some(bluefin_contract::sports::MAX_BODY_BYTES)
    } else if !media && method == "POST" && path == mesh_connect::protocol::DEVICE_CONTROL_PATH {
        Some(mesh_connect::protocol::DEVICE_CONTROL_MAX_BYTES)
    } else {
        None
    };
    let request = if let Some(limit) = compact_limit {
        if body.len() > limit {
            return Err(Local("Control request size limit.".into()));
        }
        let value: Value = serde_json::from_slice(body)
            .map_err(|_| Local("Invalid compact control request.".into()))?;
        if !value.is_object() {
            return Err(Local("Invalid compact control request.".into()));
        }
        json!({"method":method,"path":path,"headers":headers,"json_body":value})
    } else {
        json!({"method":method,"path":path,"headers":headers,"body":body})
    };
    let mut connection = acquire_connection(session).await?;
    ensure_transport(session)?;
    connection
        .send(&json!({"version":1,"body":{
            "type":if media { "media" } else { "control" }, "session_id":session.descriptor.id,
            "binding":connection.binding(), "request":request
        }}))
        .await
        .map_err(Transport)?;
    let head: Value = connection.receive().await.map_err(Transport)?;
    ensure_transport(session)?;
    let head = crate::mesh_response::decode(&head).map_err(Transport)?;
    Ok((connection, head.status, head.headers))
}
async fn open_request(
    session: &Connected,
    method: &str,
    url: &Url,
    headers: &[(String, String)],
    body: Vec<u8>,
    media: bool,
) -> Result<(PqcConnection, u16, Vec<(String, String)>)> {
    for attempt in 0..2 {
        match open_request_once(session, method, url, headers, &body, media).await {
            Ok(response) => return Ok(response),
            Err(error) if error.retry_read(method, url.path(), attempt) => {
                retry_read(session).await.map_err(RequestFailure::message)?;
            }
            Err(error) => {
                transport_failed(session, &error);
                return Err(error.message_for(method, url.path()));
            }
        }
    }
    Err(failure())
}
async fn fetch_once(
    session: &Connected,
    method: &str,
    url: &Url,
    headers: &[(String, String)],
    body: &[u8],
    media: bool,
    limit: usize,
) -> std::result::Result<(u16, Vec<(String, String)>, Vec<u8>), RequestFailure> {
    use RequestFailure::Transport;
    let (mut connection, status, headers) =
        open_request_once(session, method, url, headers, body, media).await?;
    let result = n0_future::time::timeout(Duration::from_secs(45), async {
        let mut bytes = Vec::new();
        loop {
            let frame: Value = connection.receive().await.map_err(Transport)?;
            ensure_transport(session)?;
            if frame["version"] != 1 {
                return Err(Transport(mesh_connect::Error::InvalidMessage));
            }
            match frame["body"]["type"].as_str() {
                Some("response_end") => break,
                Some("response_chunk") => {
                    let chunk: Vec<u8> = serde_json::from_value(frame["body"]["bytes"].clone())
                        .map_err(|_| Transport(mesh_connect::Error::InvalidMessage))?;
                    if chunk.len() > 8192 {
                        return Err(Transport(mesh_connect::Error::TooLarge));
                    }
                    if bytes.len().saturating_add(chunk.len()) > limit {
                        return Err(RequestFailure::Local("Peer response limit.".into()));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                _ => return Err(Transport(mesh_connect::Error::InvalidMessage)),
            }
        }
        Ok((status, headers, bytes))
    })
    .await
    .unwrap_or(Err(Transport(mesh_connect::Error::Timeout)));
    match result {
        Ok(response) => {
            reuse_connection(session, connection);
            Ok(response)
        }
        Err(error) => {
            connection.close().await;
            Err(error)
        }
    }
}
async fn fetch(
    session: &Connected,
    method: &str,
    url: &Url,
    headers: &[(String, String)],
    body: Vec<u8>,
    media: bool,
    limit: usize,
) -> Result<(u16, Vec<(String, String)>, Vec<u8>)> {
    // Fully buffered reads on known routes may start over once. A mutation is sent once
    // even if its acknowledgement is lost; streaming bytes are never replayed.
    for attempt in 0..2 {
        match fetch_once(session, method, url, headers, &body, media, limit).await {
            Ok(response) => {
                ensure_current(session).await?;
                return Ok(response);
            }
            Err(error) if error.retry_read(method, url.path(), attempt) => {
                retry_read(session).await.map_err(RequestFailure::message)?;
            }
            Err(error) => {
                transport_failed(session, &error);
                return Err(error.message_for(method, url.path()));
            }
        }
    }
    Err(failure())
}
async fn recover_connection(
    handle: String,
    owner: String,
    changed: bool,
    probe: bool,
) -> &'static str {
    let Ok(session) = connected(&handle) else {
        return "retired";
    };
    if owner != session.owner.to_string() {
        return "retired";
    }
    if ensure_current(&session).await.is_err() {
        retire_local(&handle, &session).await;
        return "retired";
    }
    if session.blocked.get() {
        return "blocked";
    }
    if changed {
        session.endpoint.network_change().await;
        if ensure_current(&session).await.is_err() {
            retire_local(&handle, &session).await;
            return "retired";
        }
    }
    if !probe {
        return "woken";
    }
    if session.active.get() >= 6 {
        return "busy";
    }
    let Ok(_permit) = Permit::acquire(session.clone()) else {
        return "retired";
    };
    let Ok(base) = origin(&session.descriptor.api_origin) else {
        return "blocked";
    };
    let Ok(url) = protocol::api_url(&base, "System/Ping", &[]) else {
        return "blocked";
    };
    let result = fetch_once(&session, "GET", &url, &[], &[], false, 64 * 1024).await;
    if ensure_current(&session).await.is_err() {
        retire_local(&handle, &session).await;
        return "retired";
    }
    match result {
        Ok((status, _, _)) if (200..300).contains(&status) => "healthy",
        Err(RequestFailure::Transport(error)) if crate::mesh_retry::transient_transport(&error) => {
            "transient"
        }
        Err(error) => {
            transport_failed(&session, &error);
            session.blocked.set(true);
            "blocked"
        }
        Ok(_) => {
            session.blocked.set(true);
            session.idle.borrow_mut().clear();
            "blocked"
        }
    }
}

async fn revoke_identity(
    saved: &Saved,
    descriptor: &Descriptor,
    request_id: &[u8; 32],
) -> Result<()> {
    let endpoint = cleanup_endpoint(saved, &descriptor.server).await?;
    let result: Result<()> = async {
        let mut connection = endpoint
            .connect_server(&descriptor.server)
            .await
            .map_err(|_| failure())?;
        connection
            .send(
                &json!({"version":1,"body":{"type":"revoke_session","session_id":descriptor.id,
            "request_id":request_id,"binding":connection.binding()}}),
            )
            .await
            .map_err(|_| failure())?;
        let response: Value = connection.receive().await.map_err(|_| failure())?;
        connection.close().await;
        if response["version"] != 1
            || response["body"]["type"] != "session_revoked"
            || response["body"]["session_id"] != descriptor.id
            || response["body"]["request_id"] != json!(request_id)
        {
            return Err("The peer has not acknowledged sign-out.".into());
        }
        Ok(())
    }
    .await;
    endpoint.close().await;
    result
}
async fn revoke_saved(vault: &mut Vault) -> Result<()> {
    let saved = vault.saved.as_ref().ok_or("No saved connection.")?.clone();
    let Phase::Connected {
        descriptor,
        logout_id: Some(request_id),
    } = &saved.state
    else {
        return Err("No saved sign-out request.".into());
    };
    revoke_identity(&saved, descriptor, request_id).await?;
    vault.saved = None;
    vault.save().await
}

/// Page retirement fences every request synchronously. Browsers can suspend a
/// page before asynchronous work finishes, so this never claims remote revoke.
pub(crate) fn retire_page() {
    approval::suspend();
    cancel_passkey();
    PAGE_RETIRED.with(|retired| retired.set(true));
    let remembered = mesh_remembered();
    let sessions: Vec<_> = SESSIONS.with(|sessions| sessions.borrow_mut().drain().collect());
    for (handle, session) in sessions {
        session.closing.set(true);
        stop_recovery(&session);
        stop_mesh_output(&handle);
        wasm_bindgen_futures::spawn_local(async move {
            session.endpoint.close().await;
            if !remembered {
                if let Ok(request_id) = random() {
                    let _ = revoke_identity(&session.saved, &session.descriptor, &request_id).await;
                }
            }
        });
    }
    clear_ephemeral_vault();
}

pub(crate) async fn suspend(handle: &str) -> Result<()> {
    if let Ok(session) = connected(handle) {
        retire_local(handle, &session).await;
    }
    Ok(())
}
pub async fn logout(handle: &str) -> Result<()> {
    let session = connected(handle)?;
    // Stop local output and network resources before any fallible storage or
    // remote revocation step. Failure below retains an honest unknown outcome.
    notify_mesh_retiring(handle);
    session.closing.set(true);
    stop_recovery(&session);
    SESSIONS.with(|sessions| sessions.borrow_mut().remove(handle));
    session.endpoint.close().await;
    let _operation = Operation::enter()?;
    let mut vault = Vault::load().await?;
    let Some(Saved {
        state: Phase::Connected {
            descriptor,
            logout_id,
        },
        ..
    }) = &mut vault.saved
    else {
        return Err("The saved session changed before sign-out.".into());
    };
    if descriptor.id != session.descriptor.id {
        return Err("The saved account changed before sign-out.".into());
    }
    if logout_id.is_none() {
        *logout_id = Some(random()?);
        vault.save().await?;
    }
    revoke_saved(&mut vault).await
}

/// One media response. The browser pulls one bounded chunk at a time. The
/// service worker owns no device seed, account bearer or cryptographic handle.
#[wasm_bindgen]
pub struct MeshMediaStream {
    inner: Rc<MediaStream>,
}
struct MediaStream {
    session: Rc<Connected>,
    _permit: Permit,
    connection: RefCell<Option<PqcConnection>>,
    cancel: RefCell<Option<mesh_connect::browser::CancelHandle>>,
    head: String,
    closed: Cell<bool>,
}
#[wasm_bindgen]
impl MeshMediaStream {
    pub fn head(&self) -> String {
        self.inner.head.clone()
    }
    pub fn cancel(&self) {
        self.inner.closed.set(true);
        if let Some(cancel) = self.inner.cancel.borrow_mut().take() {
            cancel.cancel();
        }
        self.inner.connection.borrow_mut().take();
    }
    pub async fn next(&self) -> std::result::Result<JsValue, JsValue> {
        let stream = self.inner.clone();
        if stream.closed.get()
            || stream.session.blocked.get()
            || ensure_owner(&stream.session).is_err()
        {
            self.cancel();
            return Err(JsValue::from_str("Media connection closed"));
        }
        let mut connection = stream
            .connection
            .borrow_mut()
            .take()
            .ok_or_else(|| JsValue::from_str("A media read is already active"))?;
        let result: std::result::Result<Option<Vec<u8>>, RequestFailure> = async {
            let frame: Value = connection
                .receive()
                .await
                .map_err(RequestFailure::Transport)?;
            if frame["version"] != 1 {
                return Err(RequestFailure::Transport(
                    mesh_connect::Error::InvalidMessage,
                ));
            }
            match frame["body"]["type"].as_str() {
                Some("response_end") => Ok(None),
                Some("response_chunk") => {
                    let chunk: Vec<u8> = serde_json::from_value(frame["body"]["bytes"].clone())
                        .map_err(|_| {
                            RequestFailure::Transport(mesh_connect::Error::InvalidMessage)
                        })?;
                    if chunk.is_empty() || chunk.len() > 8192 {
                        return Err(RequestFailure::Transport(mesh_connect::Error::TooLarge));
                    }
                    Ok(Some(chunk))
                }
                _ => Err(RequestFailure::Transport(
                    mesh_connect::Error::InvalidMessage,
                )),
            }
        }
        .await;
        if stream.closed.get()
            || stream.session.blocked.get()
            || ensure_owner(&stream.session).is_err()
        {
            connection.close().await;
            return Err(JsValue::from_str("Media connection canceled"));
        }
        match result {
            Ok(Some(chunk)) => {
                *stream.connection.borrow_mut() = Some(connection);
                Ok(js_sys::Uint8Array::from(chunk.as_slice()).into())
            }
            Ok(None) => {
                stream.closed.set(true);
                // The completed owner no longer owns a cancellation handle for
                // this channel; dropping the stream must not abort its next lease.
                stream.cancel.borrow_mut().take();
                reuse_connection(&stream.session, connection);
                Ok(JsValue::NULL)
            }
            Err(error) => {
                stream.closed.set(true);
                transport_failed(&stream.session, &error);
                connection.close().await;
                Err(JsValue::from_str("Media connection interrupted"))
            }
        }
    }
}
impl Drop for MediaStream {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.get_mut().take() {
            cancel.cancel();
        }
    }
}

#[cfg_attr(
    feature = "tv-web-host",
    wasm_bindgen(module = "/tv-account-platform.js")
)]
#[cfg_attr(
    not(feature = "tv-web-host"),
    wasm_bindgen(module = "/mesh-platform.js")
)]
extern "C" {
    #[wasm_bindgen(js_name = notifyMeshRetiring)]
    fn notify_mesh_retiring(handle: &str);
    #[wasm_bindgen(js_name = meshRemembered)]
    fn mesh_remembered() -> bool;
    #[wasm_bindgen(js_name = clearEphemeralMeshVault)]
    fn clear_ephemeral_vault();
    #[wasm_bindgen(js_name = stopMeshOutput)]
    fn stop_mesh_output(handle: &str);
    #[wasm_bindgen(js_name = setMeshLifecycleHandler)]
    fn set_lifecycle_handler(handler: &js_sys::Function);
    #[wasm_bindgen(js_name = setMeshMediaHandler)]
    fn set_media_handler(handler: &js_sys::Function);
    #[wasm_bindgen(js_name = setMeshRecoveryHandler)]
    fn set_recovery_handler(handler: &js_sys::Function);
    #[wasm_bindgen(js_name = setMeshPageExitHandler)]
    fn set_page_exit_handler(handler: &js_sys::Function);
    #[wasm_bindgen(js_name = startMeshRecovery)]
    fn start_mesh_recovery(handle: &str, owner: &str);
    #[wasm_bindgen(js_name = stopMeshRecovery)]
    fn stop_mesh_recovery(handle: &str, owner: &str);
    #[wasm_bindgen(js_name = meshTransportFailed)]
    fn mesh_transport_failed(handle: &str, owner: &str, retryable: bool);
}
thread_local! { static MEDIA_INSTALLED: Cell<bool> = const { Cell::new(false) }; }
fn install_media_bridge() {
    if MEDIA_INSTALLED.with(|installed| installed.replace(true)) {
        return;
    }
    let callback = Closure::<dyn Fn(String, String, String, String) -> js_sys::Promise>::new(
        |handle, method, url, range| {
            wasm_bindgen_futures::future_to_promise(async move {
                open_media(handle, method, url, range)
                    .await
                    .map(JsValue::from)
                    .map_err(|_| JsValue::from_str("The paired media request was refused"))
            })
        },
    );
    use wasm_bindgen::JsCast;
    set_media_handler(callback.as_ref().unchecked_ref());
    let lifecycle = Closure::<dyn Fn(String) -> js_sys::Promise>::new(|handle: String| {
        wasm_bindgen_futures::future_to_promise(async move {
            let sessions: Vec<_> =
                SESSIONS.with(|sessions| sessions.borrow().values().cloned().collect());
            for session in sessions {
                let candidate = format!("{HANDLE_PREFIX}{}", session.descriptor.id);
                if handle == candidate
                    || (handle.is_empty() && ensure_current(&session).await.is_err())
                {
                    retire_local(&candidate, &session).await;
                }
            }
            Ok(JsValue::UNDEFINED)
        })
    });
    set_lifecycle_handler(lifecycle.as_ref().unchecked_ref());
    lifecycle.forget();
    let recovery = Closure::<dyn Fn(String, String, bool, bool) -> js_sys::Promise>::new(
        |handle, owner, changed, probe| {
            wasm_bindgen_futures::future_to_promise(async move {
                Ok(JsValue::from_str(
                    recover_connection(handle, owner, changed, probe).await,
                ))
            })
        },
    );
    set_recovery_handler(recovery.as_ref().unchecked_ref());
    recovery.forget();
    let page_exit = Closure::<dyn Fn()>::new(retire_page);
    set_page_exit_handler(page_exit.as_ref().unchecked_ref());
    page_exit.forget();
    // One callback belongs to this document, which also owns its Wasm instance.
    callback.forget();
}
pub(crate) async fn open_media(
    handle: String,
    method: String,
    raw_url: String,
    range: String,
) -> Result<MeshMediaStream> {
    if !matches!(method.as_str(), "GET" | "HEAD")
        || raw_url.len() > 8192
        || range.len() > 128
        || range.chars().any(char::is_control)
    {
        return Err("Invalid media request.".into());
    }
    let url = Url::parse(&raw_url).map_err(|_| "Invalid media URL.")?;
    let session = connected(&handle)?;
    let path = url.path().to_ascii_lowercase();
    if !["/videos/", "/audio/", "/items/", "/livetv/"]
        .iter()
        .any(|prefix| path.starts_with(prefix))
        && !(cfg!(feature = "tv-web-host")
            && tv_media_url(&url, &protocol::server(&session.descriptor.api_origin)?))
        || url
            .query_pairs()
            .any(|(name, _)| protocol::credential(&name))
    {
        return Err("Unsupported paired media route.".into());
    }
    let permit = Permit::acquire(session.clone())?;
    ensure_current(&session).await?;
    let headers = if range.is_empty() {
        vec![]
    } else {
        vec![("range".into(), range)]
    };
    let (connection, status, headers) =
        open_request(&session, &method, &url, &headers, vec![], true).await?;
    let cancel = connection.cancel_handle();
    let head = json!({"status":status,"headers":headers}).to_string();
    Ok(MeshMediaStream {
        inner: Rc::new(MediaStream {
            session,
            _permit: permit,
            connection: RefCell::new(Some(connection)),
            cancel: RefCell::new(Some(cancel)),
            head,
            closed: Cell::new(false),
        }),
    })
}

fn tv_media_url(url: &Url, base: &Url) -> bool {
    let Some(path) = url.path().strip_prefix(base.path()) else {
        return false;
    };
    let parts = path.split('/').collect::<Vec<_>>();
    matches!(parts.as_slice(), ["Bluefin","TV","v1","media",grant,resource]
        if grant.len()==64 && grant.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && !resource.is_empty() && resource.len()<=10 && resource.bytes().all(|b| b.is_ascii_digit())
        && resource.parse::<u32>().is_ok() && url.query().is_none())
}

/// A code for another device of the current account. This is deliberately not
/// labelled as granting another person access to the account or its resources.
pub struct IssuedInvite {
    pub code: String,
    pub link: String,
    pub image: String,
    pub handle: String,
    pub expires: u64,
}
impl IssuedInvite {
    pub fn from_response(value: Value) -> Result<Self> {
        Self::from_response_with_appearance(value, mesh_connect::QrAppearance::Light, "png")
    }
    pub fn from_response_with_appearance(
        value: Value,
        appearance: mesh_connect::QrAppearance,
        format: &str,
    ) -> Result<Self> {
        Self::from_response_for(value, appearance, format, InviteIntent::DeviceConnect)
    }
    pub fn approved_response_with_appearance(
        value: Value,
        appearance: mesh_connect::QrAppearance,
        format: &str,
    ) -> Result<Self> {
        Self::from_response_for(value, appearance, format, InviteIntent::DeviceApproval)
    }
    fn from_response_for(
        value: Value,
        appearance: mesh_connect::QrAppearance,
        format: &str,
        intent: InviteIntent,
    ) -> Result<Self> {
        let raw = value["code"]
            .as_str()
            .ok_or("Invalid invitation response.")?;
        let invite = ConnectInvite::parse_at(raw, now_ms().map_err(|_| failure())?)
            .map_err(|_| "The returned invitation is invalid or expired.")?;
        if invite.service != SERVICE
            || invite.intent != intent
            || value["singleUse"] != true
            || value["intent"]
                != if intent == InviteIntent::DeviceApproval {
                    "device_approval"
                } else {
                    "device_connect"
                }
            || (matches!(
                intent,
                InviteIntent::DeviceApproval | InviteIntent::DeviceConnect
            ) && invite
                .expires_at_unix_ms
                .saturating_sub(now_ms().map_err(|_| failure())?)
                > mesh_connect::approval_request::MAX_LIFETIME_MS)
        {
            return Err("The returned invitation has the wrong purpose.".into());
        }
        let handle = value["handle"]
            .as_str()
            .filter(|handle| valid_id(handle))
            .ok_or("Invalid invitation reference.")?
            .to_owned();
        let mut page = Url::parse(
            &web_sys::window()
                .ok_or("Browser unavailable.")?
                .location()
                .href()
                .map_err(|_| "Browser URL unavailable.")?,
        )
        .map_err(|_| "Invalid browser URL.")?;
        page.set_query(None);
        page.set_fragment(None);
        let base = mesh_connect::launch::WebLaunchBase::parse(page.as_str())
            .map_err(|_| "Open this application over trusted HTTPS before making a launch QR.")?;
        let link = base
            .invitation_url(&invite)
            .map_err(|_| "The launch link is too large.")?;
        let image = qr_image(&link, appearance, format)?;
        Ok(Self {
            code: invite.to_code().map_err(|_| failure())?,
            link,
            image,
            handle,
            expires: invite.expires_at_unix_ms,
        })
    }
    pub fn current(&self) -> bool {
        now_ms().is_ok_and(|now| now < self.expires)
    }
}
/// Rendering has no account, network, key, or invitation-issuance side effect.
pub fn qr_image(
    text: &str,
    appearance: mesh_connect::QrAppearance,
    format: &str,
) -> Result<String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    if text.is_empty() || text.len() > 4096 {
        return Err("QR text limit.".into());
    }
    let theme = match appearance {
        mesh_connect::QrAppearance::Light => mesh_connect::QrTheme::bluefin_light(),
        mesh_connect::QrAppearance::Dark => mesh_connect::QrTheme::bluefin_dark(),
    };
    let (mime, bytes) = match format {
        "svg" => (
            "image/svg+xml",
            mesh_connect::qr_svg_for_text(text, &theme)
                .map_err(|_| "This invitation is too large for a QR image. Copy its code instead.")?
                .into_bytes(),
        ),
        "png" => (
            "image/png",
            mesh_connect::qr_png_for_text(text, &theme).map_err(
                |_| "This invitation is too large for a QR image. Copy its code instead.",
            )?,
        ),
        _ => return Err("Choose SVG or PNG for this QR image.".into()),
    };
    if bytes.len() > 1024 * 1024 {
        return Err("QR image limit.".into());
    }
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

#[cfg_attr(
    feature = "tv-web-host",
    wasm_bindgen(module = "/tv-account-platform.js")
)]
#[cfg_attr(
    not(feature = "tv-web-host"),
    wasm_bindgen(module = "/mesh-platform.js")
)]
extern "C" {
    #[wasm_bindgen(catch, js_name = copyMeshCode)]
    pub async fn copy_code(value: &str) -> std::result::Result<JsValue, JsValue>;
}
