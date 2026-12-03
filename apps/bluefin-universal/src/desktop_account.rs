//! Desktop Bluefin Connect: one durable installation identity, account owner and PQ I/O.
use crate::{
    desktop_account_vault::{Store, Vault, erase},
    desktop_passkey::{Cancellation, Parent, Password, Platform, Provider},
    protocol::{self, Result, Session},
};
use serde_json::{Value, json};
use std::sync::{
    Arc, Condvar, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Duration;
use url::Url;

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
static VAULT: OnceLock<Mutex<Option<Vault>>> = OnceLock::new();
static PARENT: OnceLock<Mutex<Parent>> = OnceLock::new();
static OPERATIONS: OnceLock<Arc<OperationQueue>> = OnceLock::new();
static GENERATION: AtomicU64 = AtomicU64::new(0);
static ACTIVE: OnceLock<Mutex<Option<Arc<Active>>>> = OnceLock::new();
static STATUS: OnceLock<Mutex<String>> = OnceLock::new();
static WAKE: OnceLock<(Mutex<u64>, Condvar)> = OnceLock::new();
struct Active {
    token: String,
    fields: Value,
    wire: mesh_connect::account::SessionConnection,
    session: Session,
    generation: u64,
    blocked: AtomicBool,
    revoking: AtomicBool,
    adopted: AtomicBool,
}
impl Drop for Active {
    fn drop(&mut self) {
        erase(&mut self.fields);
    }
}
fn active_slot() -> &'static Mutex<Option<Arc<Active>>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}
fn status_set(value: &str) {
    if let Ok(mut text) = STATUS.get_or_init(|| Mutex::new(String::new())).lock() {
        *text = value.to_owned();
    }
}
pub fn status() -> String {
    STATUS
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .map(|v| v.clone())
        .unwrap_or_default()
}
pub(crate) fn set_parent(value: Parent) {
    if let Ok(mut parent) = PARENT.get_or_init(|| Mutex::new(Parent::default())).lock() {
        *parent = value;
    }
}
pub fn is_mesh(token: &str) -> bool {
    token.starts_with("bluefin-mesh-v1:")
}
pub fn has_saved() -> bool {
    Vault::has_saved()
}
pub fn launch_code() -> String {
    std::env::args()
        .skip(1)
        .find(|value| mesh_connect::ConnectInvite::parse(value).is_ok())
        .unwrap_or_default()
}
pub fn image_code(bytes: &[u8]) -> Result<String> {
    let value = mesh_connect::account::decode_image(bytes)?;
    value["code"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "The image has no valid Bluefin invitation.".into())
}
fn operations() -> &'static Arc<OperationQueue> {
    OPERATIONS.get_or_init(|| Arc::new(OperationQueue::default()))
}
pub fn cancel_passkey() {
    operations().cancel();
}
#[derive(Default)]
struct OperationQueue {
    state: Mutex<OperationState>,
    wake: Condvar,
}
#[derive(Default)]
struct OperationState {
    current: Option<Arc<Cancellation>>,
    closing: Option<Arc<ResourceClose>>,
    close_receipt: Option<Arc<ResourceClose>>,
}
#[derive(Default)]
struct ResourceClose {
    result: Mutex<Option<Result<()>>>,
    wake: Condvar,
}
impl ResourceClose {
    #[cfg(any(test, all(target_os = "linux", feature = "vega-device-links")))]
    fn wait(&self) -> Result<()> {
        let mut result = self
            .result
            .lock()
            .map_err(|_| "The account close receipt is unavailable.")?;
        while result.is_none() {
            result = self
                .wake
                .wait(result)
                .map_err(|_| "The account close receipt is unavailable.")?;
        }
        result.as_ref().unwrap().clone()
    }
    fn finish(&self, value: Result<()>) {
        if let Ok(mut result) = self.result.lock() {
            *result = Some(value);
            self.wake.notify_all();
        }
    }
}
struct Operation {
    queue: Arc<OperationQueue>,
    cancel: Arc<Cancellation>,
}
impl OperationQueue {
    fn acquire(self: &Arc<Self>, cancel: Arc<Cancellation>, wait: bool) -> Result<Operation> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "The account operation owner is unavailable.")?;
        while state.current.is_some() || state.closing.is_some() {
            if !wait {
                return Err(
                    "Another account operation is still finishing. Resume after it completes."
                        .into(),
                );
            }
            state = self
                .wake
                .wait(state)
                .map_err(|_| "The account operation owner is unavailable.")?;
        }
        state.current = Some(cancel.clone());
        Ok(Operation {
            queue: self.clone(),
            cancel,
        })
    }
    fn cancel(&self) {
        let current = self
            .state
            .lock()
            .ok()
            .and_then(|value| value.current.clone());
        if let Some(cancel) = current {
            cancel.cancel();
        }
    }
    fn begin_close(&self) -> Result<(Arc<ResourceClose>, bool)> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "The account operation owner is unavailable.")?;
        if let Some(current) = &state.current {
            current.cancel();
        }
        if let Some(close) = &state.closing {
            return Ok((close.clone(), false));
        }
        let close = Arc::new(ResourceClose::default());
        state.closing = Some(close.clone());
        state.close_receipt = Some(close.clone());
        Ok((close, true))
    }
    fn finish_close(&self, close: &Arc<ResourceClose>, result: Result<()>) {
        if let Ok(mut state) = self.state.lock() {
            if state
                .closing
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, close))
            {
                state.closing = None;
                // Publish while holding the admission lock: a waiter cannot
                // observe a successful receipt but still find a closing gate.
                close.finish(result);
                self.wake.notify_all();
            }
        } else {
            close.finish(Err("The account close owner is unavailable.".into()));
        }
    }
    fn spawn_close(
        self: &Arc<Self>,
        close: Arc<ResourceClose>,
        effect: impl FnOnce() -> Result<()> + Send + 'static,
    ) {
        let queue = self.clone();
        let receipt = close.clone();
        let spawned = std::thread::Builder::new()
            .name("bluefin-account-close".into())
            .spawn(move || {
                let result = (|| {
                    let mut state = queue
                        .state
                        .lock()
                        .map_err(|_| "The account operation owner is unavailable.")?;
                    while state.current.is_some() {
                        state = queue
                            .wake
                            .wait(state)
                            .map_err(|_| "The account operation owner is unavailable.")?;
                    }
                    drop(state);
                    effect()
                })();
                queue.finish_close(&receipt, result);
            });
        if spawned.is_err() {
            self.finish_close(
                &close,
                Err("The account close worker could not start.".into()),
            );
        }
    }
    #[cfg(all(target_os = "linux", feature = "vega-device-links"))]
    fn close_receipt(&self) -> Result<Option<Arc<ResourceClose>>> {
        self.state
            .lock()
            .map(|state| state.close_receipt.clone())
            .map_err(|_| "The account operation owner is unavailable.".into())
    }
}
impl Operation {
    fn enter(cancel: Arc<Cancellation>) -> Result<Self> {
        operations().acquire(cancel, false)
    }
    fn queued(cancel: Arc<Cancellation>) -> Result<Self> {
        operations().acquire(cancel, true)
    }
}
impl Drop for Operation {
    fn drop(&mut self) {
        if let Ok(mut state) = self.queue.state.lock() {
            if state
                .current
                .as_ref()
                .is_some_and(|value| Arc::ptr_eq(value, &self.cancel))
            {
                state.current = None;
                self.queue.wake.notify_all();
            }
        }
    }
}
struct CancelOnDrop(Arc<Cancellation>);
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
trait Core {
    fn call(&self, value: &Value) -> Result<Value>;
}
struct Shared;
fn with_relays<T>(
    value: &Value,
    relays: &[String],
    effect: impl FnOnce(&Value) -> Result<T>,
) -> Result<T> {
    let mut request = value.clone();
    if !request.is_object() {
        return Err("Invalid account request.".into());
    }
    request["relayAllowlist"] = json!(relays);
    let result = effect(&request);
    erase(&mut request);
    result
}
fn session_fields(mesh: Value, relays: &[String]) -> Value {
    json!({"mesh":mesh,"relayAllowlist":relays})
}
impl Core for Shared {
    fn call(&self, value: &Value) -> Result<Value> {
        with_relays(
            value,
            &crate::desktop_device_links::account_policy()?,
            mesh_connect::account::call,
        )
    }
}
fn transition<S: Store, C: Core>(
    store: &mut S,
    core: &C,
    operation: &str,
    mut input: Value,
) -> Result<Value> {
    input["operation"] = json!(operation);
    input["journal"] = store.journal().clone();
    let output = core.call(&input);
    erase(&mut input["password"]);
    let output = output?;
    if !output
        .get("journal")
        .is_some_and(|v| v.is_null() || v.is_object())
    {
        return Err("The native account core returned an invalid transition.".into());
    }
    // Persist the exact original request before any following network or OS call.
    // A failed commit leaves the caller at its old journal, with no next effect.
    store.commit(output["journal"].clone())?;
    if let Some(message) = output["view"]["message"].as_str() {
        status_set(message);
    }
    Ok(output)
}
fn pairing(output: &Value) -> PairingStep {
    PairingStep {
        awaiting_password: output["view"]["passkey"]["kind"] == "account_verification",
        account_name: output["view"]["passkey"]["username"]
            .as_str()
            .map(str::to_owned),
        awaiting_approval: output["view"]["phase"] == "signup",
        needs_begin_retry: output["journal"]["begin"].is_null(),
        needs_finish_retry: output["view"]["needsFinishRetry"] == true,
        device_enrollment: output["view"]["deviceEnrollment"] == true,
        needs_fresh_code: output["view"]["phase"] == "legacy",
        awaiting_device_approval: output["view"]["phase"] == "device_approval",
    }
}
enum Flow {
    Empty,
    AccountUnavailable,
    ClaimExpired,
    Pairing(PairingStep),
    Session(Value),
}
fn ended(output: &Value) -> Flow {
    match output["finishRejected"]["reason"].as_str() {
        Some("account_unavailable") => Flow::AccountUnavailable,
        Some("claim_expired") => Flow::ClaimExpired,
        _ => Flow::Empty,
    }
}
fn drive<S: Store, C: Core, P: Provider>(
    store: &mut S,
    core: &C,
    provider: &P,
    cancel: &Arc<Cancellation>,
    ceremony: bool,
    mut password: Option<Password>,
    discard: bool,
) -> Result<Flow> {
    let mut action = if discard { "discard" } else { "resume" };
    for _ in 0..12 {
        let output = transition(store, core, "meshNativeStep", json!({"action":action}))?;
        action = "resume";
        if output["journal"].is_null() {
            return Ok(ended(&output));
        }
        if output["again"] == true {
            continue;
        }
        if output["session"].is_object() {
            return Ok(Flow::Session(output["session"].clone()));
        }
        if output["view"]["passkey"].is_object() {
            provider.validate(&output["view"]["passkey"])?;
        }
        if output["view"]["phase"] != "passkey" || !ceremony || cancel.canceled() {
            return Ok(Flow::Pairing(pairing(&output)));
        }
        // Step always reconciles a prepared Finish first. Only an unprepared
        // claim can reach Options or a platform prompt.
        provider.preflight()?;
        let mut input = json!({});
        if let Some(secret) = password.take() {
            input["password"] = json!(secret.0);
        }
        let options = transition(store, core, "meshNativePasskeyOptions", input)?;
        if options["journal"].is_null() {
            return Ok(ended(&options));
        }
        if options["again"] == true {
            continue;
        }
        provider.validate(&options["view"]["passkey"])?;
        if options["view"]["passkey"]["kind"] == "account_verification" {
            return Ok(Flow::Pairing(pairing(&options)));
        }
        if cancel.canceled() {
            return Ok(Flow::Pairing(pairing(&options)));
        }
        let Some(credential) = provider.credential(&options["view"]["passkey"], cancel)? else {
            status_set("Passkey prompt closed. Resume this saved connection when ready.");
            return Ok(Flow::Pairing(pairing(&options)));
        };
        if cancel.canceled() {
            return Ok(Flow::Pairing(pairing(&options)));
        }
        transition(
            store,
            core,
            "meshNativeCredential",
            json!({"credential":credential}),
        )?;
    }
    Err("This account operation needs another explicit Resume. Its exact request is saved.".into())
}
enum Action {
    Begin(String, String),
    Resume,
    Proceed(Option<Password>),
    Discard,
}
async fn run(action: Action) -> Result<Progress> {
    let cancel = Arc::new(Cancellation::default());
    let guard = CancelOnDrop(cancel.clone());
    let result = tokio::task::spawn_blocking(move || {
        let _operation = if matches!(&action, Action::Discard) {
            Operation::queued(cancel.clone())?
        } else {
            Operation::enter(cancel.clone())?
        };
        let parent = PARENT
            .get_or_init(|| Mutex::new(Parent::default()))
            .lock()
            .map_err(|_| "The Bluefin window owner is unavailable.")?
            .clone();
        let provider = Platform::bundled(parent);
        let mut slot = VAULT
            .get_or_init(|| Mutex::new(None))
            .lock()
            .map_err(|_| "The account owner is unavailable.")?;
        if slot.is_none() {
            *slot = Some(Vault::open()?);
        }
        let store = slot.as_mut().ok_or("The account owner is unavailable.")?;
        if matches!(&action, Action::Begin(..)) {
            if !store.journal().is_null() {
                return Err(
                    "Resume or cancel the saved connection before using a new invitation.".into(),
                );
            }
        }
        // Preserve an existing journal identity before any explicit retirement.
        if store.journal().get("deviceSeed").and_then(Value::as_str).is_some() {
            let _ = store.installation_seed()?;
        }
        let (ceremony, password, discard) = match action {
            Action::Begin(code, name) => {
                let device_seed = store.installation_seed()?;
                transition(
                    store,
                    &Shared,
                    "meshNativeCreate",
                    json!({"code":code,"accountName":name,
                    "deviceSeed":device_seed.as_str(),"deviceLabel":format!("Bluefin {}",std::env::consts::OS)}),
                )?;
                (false, None, false)
            }
            Action::Resume => (false, None, false),
            Action::Proceed(password) => (false, password, false),
            Action::Discard => (false, None, true),
        };
        if store.journal().is_null() {
            return Ok(Progress::Empty);
        }
        match drive(
            store, &Shared, &provider, &cancel, ceremony, password, discard,
        )? {
            Flow::Empty => Ok(Progress::Empty),
            Flow::AccountUnavailable => Ok(Progress::AccountUnavailable),
            Flow::ClaimExpired => Ok(Progress::ClaimExpired),
            Flow::Pairing(step) => Ok(Progress::Pairing(step)),
            Flow::Session(saved) => {
                if cancel.canceled() {
                    return Err("Connection saved. Resume it in Bluefin.".into());
                }
                activate(saved, &cancel).map(Progress::Connected)
            }
        }
    })
    .await
    .map_err(|_| "The native account worker stopped. Resume its saved request.")?;
    drop(guard);
    result
}
async fn approval_operation(prepare: bool) -> Result<Value> {
    let cancel = Arc::new(Cancellation::default());
    let guard = CancelOnDrop(cancel.clone());
    let result = tokio::task::spawn_blocking(move || {
        let _operation = Operation::enter(cancel.clone())?;
        let mut slot = VAULT.get_or_init(|| Mutex::new(None)).lock()
            .map_err(|_| "The account owner is unavailable.")?;
        if slot.is_none() { *slot = Some(Vault::open()?); }
        let store = slot.as_mut().ok_or("The account owner is unavailable.")?;
        if prepare && !store.journal().is_null() {
            return Err("Resume or discard the saved connection before requesting access.".into());
        }
        let input = if prepare {
            let seed = store.installation_seed()?;
            json!({"deviceSeed":seed.as_str(),"deviceLabel":format!("Bluefin {}",std::env::consts::OS)})
        } else { json!({}) };
        let operation = if prepare { "meshNativeRequestAccess" } else { "meshNativeApprovalStatus" };
        let mut fields = input;
        fields["operation"] = json!(operation);
        fields["journal"] = store.journal().clone();
        let called = Shared.call(&fields);
        erase(&mut fields);
        let mut output = called?;
        if let Err(error) = store.commit(output["journal"].clone()) {
            if prepare {
                let _ = Shared.call(&json!({"operation":"meshApprovalReturnCancel",
                    "code":output["view"]["deviceRequest"]["code"]}));
            }
            erase(&mut output);
            return Err(error);
        }
        if let Some(message) = output["view"]["message"].as_str() { status_set(message); }
        let mut request = output["view"]["deviceRequest"].clone();
        let ready = output["journal"]["deviceEnrollment"] == true;
        erase(&mut output);
        if cancel.canceled() { return Err("The request is saved. Resume it in Bluefin.".into()); }
        if !request.is_object() { return Err("There is no saved device approval request.".into()); }
        request["enrollmentReady"] = json!(ready);
        Ok(request)
    }).await.map_err(|_| "The approval request worker stopped. Its saved request is retained.")?;
    drop(guard);
    result
}
pub async fn request_access(_remember: bool) -> Result<Value> {
    approval_operation(true).await
}
pub async fn request_status() -> Result<Value> {
    approval_operation(false).await
}

pub async fn begin(code: String, name: String, _insecure: bool) -> Result<Progress> {
    run(Action::Begin(code, name)).await
}
pub async fn resume() -> Result<Progress> {
    run(Action::Resume).await
}
pub async fn proceed() -> Result<Progress> {
    proceed_with_password(None).await
}
pub async fn proceed_with_password(password: Option<String>) -> Result<Progress> {
    run(Action::Proceed(password.map(Password))).await
}
pub async fn discard() -> Result<Progress> {
    cancel_passkey();
    run(Action::Discard).await
}

fn current(owner: &Active) -> bool {
    GENERATION.load(Ordering::Acquire) == owner.generation
        && active_slot()
            .lock()
            .is_ok_and(|value| value.as_ref().is_some_and(|v| v.token == owner.token))
}
fn admitted(owner: &Active) -> bool {
    !owner.blocked.load(Ordering::Acquire)
        && !owner.revoking.load(Ordering::Acquire)
        && current(owner)
}
fn lookup(token: &str) -> Result<Arc<Active>> {
    let owner = active_slot()
        .lock()
        .map_err(|_| "The connection owner is unavailable.")?
        .as_ref()
        .filter(|value| value.token == token)
        .cloned()
        .ok_or("This connection belongs to a retired account. Resume Bluefin Connect.")?;
    if !admitted(&owner) {
        return Err("This connection needs verification in Bluefin Connect.".into());
    }
    Ok(owner)
}
fn activate(saved: Value, cancel: &Cancellation) -> Result<Session> {
    let observed = GENERATION.load(Ordering::Acquire);
    if cancel.canceled() {
        return Err("Connection saved. Resume it in Bluefin.".into());
    }
    let checked = Shared.call(&json!({"operation":"meshNativeSession","session":saved}))?;
    let base = protocol::server(
        checked["server"]
            .as_str()
            .ok_or("Missing saved app identity.")?,
    )?;
    let user = checked["userId"]
        .as_str()
        .and_then(|v| uuid::Uuid::parse_str(v).ok())
        .filter(|v| !v.is_nil())
        .ok_or("Invalid saved account identity.")?;
    let fields = session_fields(
        checked["mesh"].clone(),
        &crate::desktop_device_links::account_policy()?,
    );
    let wire = mesh_connect::account::SessionConnection::new(&fields)?;
    let health = wire.health()?;
    if health["connected"] != true {
        return Err(
            "The saved library is not reachable or approved yet. Resume when it is available."
                .into(),
        );
    }
    if cancel.canceled() || GENERATION.load(Ordering::Acquire) != observed {
        return Err("Verification canceled. The protected connection is saved.".into());
    }
    let mut active = active_slot()
        .lock()
        .map_err(|_| "The connection owner is unavailable.")?;
    if cancel.canceled() || GENERATION.load(Ordering::Acquire) != observed {
        return Err("Verification canceled. The protected connection is saved.".into());
    }
    {
        if let Some(owner) = active.as_ref() {
            if owner.fields == fields && !owner.revoking.load(Ordering::Acquire) {
                if cancel.canceled() {
                    return Err("Verification canceled.".into());
                }
                if owner.blocked.swap(false, Ordering::AcqRel) {
                    start_health(owner.clone())?;
                }
                return Ok(owner.session.clone());
            }
            return Err(
                "Another account still owns local media. Sign out before connecting again.".into(),
            );
        }
    }
    let token = format!("bluefin-mesh-v1:{}", uuid::Uuid::new_v4().simple());
    let session = Session {
        base,
        token: token.clone(),
        user,
    };
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let owner = Arc::new(Active {
        token,
        fields,
        wire,
        session: session.clone(),
        generation,
        blocked: AtomicBool::new(false),
        revoking: AtomicBool::new(false),
        adopted: AtomicBool::new(false),
    });
    *active = Some(owner.clone());
    drop(active);
    status_set("Connected securely to your library.");
    if let Err(error) = start_health(owner) {
        let mut active = active_slot()
            .lock()
            .map_err(|_| "The connection owner is unavailable.")?;
        GENERATION.fetch_add(1, Ordering::AcqRel);
        *active = None;
        drop(active);
        mesh_connect::account::close_resources()?;
        return Err(error);
    }
    Ok(session)
}
fn start_health(owner: Arc<Active>) -> Result<()> {
    std::thread::Builder::new()
        .name("bluefin-account-health".into())
        .spawn(move || {
            let (lock, wake) = WAKE.get_or_init(|| (Mutex::new(0), Condvar::new()));
            let mut delay = Duration::from_secs(20);
            let mut retry = 1;
            while current(&owner) && !owner.revoking.load(Ordering::Acquire) {
                let Ok(counter) = lock.lock() else {
                    return;
                };
                let prior = *counter;
                let Ok((counter, _)) = wake.wait_timeout(counter, delay) else {
                    return;
                };
                let notified = *counter != prior;
                drop(counter);
                if !current(&owner) || owner.revoking.load(Ordering::Acquire) {
                    return;
                }
                if notified {
                    let _ = mesh_connect::account::network_changed();
                }
                let reply = owner.wire.health();
                if !current(&owner) || owner.revoking.load(Ordering::Acquire) {
                    return;
                }
                match reply {
                    Ok(value) if value["connected"] == true => {
                        status_set("Connected securely to your library.");
                        retry = 1;
                        delay = Duration::from_secs(20);
                    }
                    Ok(value) if value["retryable"] == true => {
                        status_set("Reconnecting to your library…");
                        delay = Duration::from_secs(retry);
                        retry = (retry * 2).min(30);
                    }
                    _ => {
                        owner.blocked.store(true, Ordering::Release);
                        status_set("This connection needs verification. Resume Bluefin Connect.");
                        return;
                    }
                }
            }
        })
        .map_err(|_| "The connection recovery worker could not start.")?;
    Ok(())
}
/// Foreground/network notifications wake the current owner, never old account work.
pub fn network_changed() {
    let (counter, wake) = WAKE.get_or_init(|| (Mutex::new(0), Condvar::new()));
    if let Ok(mut counter) = counter.lock() {
        *counter = counter.wrapping_add(1);
        wake.notify_all();
    }
}
/// Retire process resources while keeping the durable connection for next launch.
pub fn suspend() {
    let (close, fresh) = match operations().begin_close() {
        Ok(value) => value,
        Err(_) => {
            cancel_passkey();
            status_set("The account close owner is unavailable. Reopen Bluefin before resuming.");
            return;
        }
    };
    if let Ok(mut active) = active_slot().lock() {
        GENERATION.fetch_add(1, Ordering::AcqRel);
        *active = None;
    }
    network_changed();
    if fresh {
        operations().spawn_close(close, mesh_connect::account::close_resources);
    }
}
/// Wait for the suspension admitted synchronously by the native control lane.
#[cfg(all(target_os = "linux", feature = "vega-device-links"))]
pub(crate) async fn wait_for_suspension() -> Result<()> {
    let Some(close) = operations().close_receipt()? else {
        return Ok(());
    };
    tokio::task::spawn_blocking(move || close.wait())
        .await
        .map_err(|_| "The account close worker stopped.".to_owned())?
}
pub async fn request(
    base: &Url,
    token: &str,
    method: &str,
    path: &str,
    query: &[(&str, String)],
    body: Option<Value>,
) -> Result<Value> {
    if method == "POST" && path == "Sessions/Logout" && query.is_empty() && body.is_none() {
        return disconnect(base, token).await.map(|_| Value::Null);
    }
    let owner = lookup(token)?;
    if base != &owner.session.base {
        return Err("The API request belongs to another account.".into());
    }
    let target = protocol::api_url(base, path, query)?;
    let method = method.to_owned();
    tokio::task::spawn_blocking(move || {
        if !admitted(&owner) {
            return Err("The account owner changed.".into());
        }
        let value = owner.wire.request(&method, &target, body)?;
        if !admitted(&owner) {
            return Err("The account owner changed.".into());
        }
        Ok(value)
    })
    .await
    .map_err(|_| "The account request worker stopped.")?
}

/// A fixed NAS-device control lane captured before the presentation dispatches
/// any work. It never owns standalone identity or the library's lifecycle.
#[cfg(feature = "ui")]
#[derive(Clone)]
pub(crate) struct ConnectedLibraryOwner(Arc<Active>);
#[cfg(feature = "ui")]
pub(crate) fn capture_connected_library(session: &Session) -> Result<ConnectedLibraryOwner> {
    let owner = lookup(&session.token)?;
    if owner.session.base != session.base || owner.session.user != session.user || !admitted(&owner)
    {
        return Err("The current library connection has changed.".into());
    }
    Ok(ConnectedLibraryOwner(owner))
}
#[cfg(feature = "ui")]
impl ConnectedLibraryOwner {
    pub(crate) fn current(&self) -> bool {
        admitted(&self.0)
    }
    pub(crate) fn matches(&self, session: &Session) -> bool {
        self.current()
            && self.0.session.base == session.base
            && self.0.session.user == session.user
            && self.0.session.token == session.token
    }
    pub(crate) fn request(&self, body: Value) -> Result<Value> {
        if !self.current() {
            return Err("The current library connection has changed.".into());
        }
        if serde_json::to_vec(&body)
            .map_err(|_| "Invalid device command.")?
            .len()
            > 60_000
        {
            return Err("The device command exceeds its limit.".into());
        }
        let target = protocol::api_url(&self.0.session.base, "Bluefin/Connect/Devices", &[])?;
        let result = self.0.wire.request("POST", &target, Some(body))?;
        if !self.current() {
            return Err("The current library connection has changed.".into());
        }
        Ok(result)
    }
}
pub async fn artwork(token: &str, id: &str, backdrop: bool) -> Result<Vec<u8>> {
    artwork_for_cache(token, id, backdrop)
        .await
        .map_err(|error| error.to_string())
}
pub(crate) async fn artwork_for_cache(
    token: &str,
    id: &str,
    backdrop: bool,
) -> std::result::Result<Vec<u8>, protocol::ArtworkError> {
    let owner = lookup(token)?;
    let id = uuid::Uuid::parse_str(id).map_err(|_| "Invalid artwork identity.")?;
    let target = protocol::api_url(
        &owner.session.base,
        &format!(
            "Items/{}/Images/{}",
            id.simple(),
            if backdrop { "Backdrop" } else { "Primary" }
        ),
        &[
            ("maxWidth", if backdrop { "1200" } else { "400" }.into()),
            ("quality", "85".into()),
            ("format", "jpg".into()),
        ],
    )?;
    tokio::task::spawn_blocking(move || {
        if !admitted(&owner) {
            return Err("The account owner changed.".into());
        }
        let (status, bytes) = owner.wire.image_with_status(&target)?;
        if !admitted(&owner) {
            return Err("The account owner changed.".into());
        }
        if let Some(error) = protocol::ArtworkError::status(status) {
            return Err(error);
        }
        if bytes.len() > 2 * 1024 * 1024 {
            return Err(protocol::ArtworkError::Invalid);
        }
        Ok(bytes)
    })
    .await
    .map_err(|_| protocol::ArtworkError::from("The artwork worker stopped."))?
}
/// A decoder capability whose remote source is always this account's PQ session.
pub(crate) fn media_proxy(
    session: &Session,
    target: &Url,
) -> Result<(mesh_connect::account::MediaProxy, String)> {
    let owner = lookup(&session.token)?;
    if session.base != owner.session.base || !admitted(&owner) {
        return Err("The media owner changed.".into());
    }
    let proxy = owner.wire.media_proxy()?;
    let local = proxy.url(target)?.to_string();
    if !admitted(&owner) {
        return Err("The media owner changed.".into());
    }
    Ok((proxy, local))
}
/// TV HLS is read as whole resources by the Kepler Fetch implementation, so
/// video replies are capped on the PQ-to-loopback writer, before JS allocation.
#[cfg(feature = "vega-device-links")]
pub(crate) fn tv_media_proxy(
    session: &Session,
    target: &Url,
    video: bool,
) -> Result<(mesh_connect::account::MediaProxy, String)> {
    let owner = lookup(&session.token)?;
    if session.base != owner.session.base || !admitted(&owner) {
        return Err("The media owner changed.".into());
    }
    let proxy = owner
        .wire
        .tv_media_proxy(target, video.then_some(16 * 1024 * 1024))?;
    let local = proxy.url(target)?.to_string();
    if !admitted(&owner) {
        return Err("The media owner changed.".into());
    }
    Ok((proxy, local))
}
/// Mark a session accepted by the current UI epoch. A later verification never
/// owns authority to revoke that already-adopted session as stale login cleanup.
pub fn adopt(token: &str) {
    if let Ok(active) = active_slot().lock() {
        if let Some(owner) = active.as_ref().filter(|owner| owner.token == token) {
            owner.adopted.store(true, Ordering::Release);
        }
    }
}
pub fn stale_login_needs_revoke(token: &str) -> bool {
    active_slot().lock().is_ok_and(|active| {
        active
            .as_ref()
            .is_some_and(|owner| owner.token == token && !owner.adopted.load(Ordering::Acquire))
    })
}
fn save_discard<S: Store, C: Core>(store: &mut S, core: &C) -> Result<()> {
    if store.journal()["discardRequested"] != true {
        transition(store, core, "meshNativeStep", json!({"action":"discard"}))?;
    }
    Ok(())
}
fn retire<S: Store, C: Core>(
    store: &mut S,
    core: &C,
    cleanup: impl FnOnce() -> Result<()>,
) -> Result<()> {
    save_discard(store, core)?;
    cleanup()
}
async fn disconnect(base: &Url, token: &str) -> Result<()> {
    let owner = active_slot()
        .lock()
        .map_err(|_| "The account owner is unavailable.")?
        .as_ref()
        .filter(|owner| owner.token == token)
        .cloned()
        .ok_or("This sign-out belongs to a retired account.")?;
    if base != &owner.session.base {
        return Err("The sign-out belongs to another account.".into());
    }
    // Stop new admission while the single durable owner finishes any active
    // verification. Its cancellation cannot revoke an already-adopted session.
    owner.revoking.store(true, Ordering::Release);
    cancel_passkey();
    network_changed();
    tokio::task::spawn_blocking(move || {
        let cancel = Arc::new(Cancellation::default());
        let _operation = Operation::queued(cancel.clone())?;
        let mut slot = VAULT
            .get_or_init(|| Mutex::new(None))
            .lock()
            .map_err(|_| "The account owner is unavailable.")?;
        let store = slot.as_mut().ok_or("The saved account is unavailable.")?;
        let saved =
            Shared.call(&json!({"operation":"meshNativeInspect","journal":store.journal()}))?;
        let checked =
            Shared.call(&json!({"operation":"meshNativeSession","session":saved["session"]}))?;
        if checked["mesh"] != owner.fields["mesh"] {
            return Err("The saved account owner changed. It was not revoked.".into());
        }
        // Commit before closing sockets: cleanup failures and process death must
        // leave a disconnecting journal, never an auto-restorable connection.
        retire(store, &Shared, || {
            let mut active = active_slot()
                .lock()
                .map_err(|_| "The account owner is unavailable.")?;
            if !active
                .as_ref()
                .is_some_and(|value| value.token == owner.token)
            {
                return Err("The account owner changed before sign-out.".into());
            }
            GENERATION.fetch_add(1, Ordering::AcqRel);
            *active = None;
            drop(active);
            network_changed();
            mesh_connect::account::close_resources()
        })?;
        if store.journal().is_null() {
            return Ok(());
        }
        let provider = Platform::bundled(Parent::default());
        match drive(store, &Shared, &provider, &cancel, false, None, false)? {
            Flow::Empty | Flow::AccountUnavailable | Flow::ClaimExpired => Ok(()),
            _ => Err("Sign-out is saved but not confirmed. Resume to finish disconnecting.".into()),
        }
    })
    .await
    .map_err(|_| "The sign-out worker stopped. Resume to finish disconnecting.")?
}
#[cfg(test)]
#[path = "desktop_account_tests.rs"]
mod tests;
