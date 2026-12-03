//! Native JSON adapter for the separate approval-return endpoint.
use super::{Result, err, mesh_connection, mesh_onboarding, text};
use crate::native::approval_return::{
    ApprovalReturnHost, Delivery, ReceiveState, Status, deliver_when,
};
use crate::{ConnectInvite, DeviceApprovalRequest};
use serde_json::{Value, json};
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::Mutex;

static GENERATION: AtomicU64 = AtomicU64::new(1);
fn current(generation: u64) -> Result<()> {
    if GENERATION.load(Ordering::SeqCst) == generation {
        Ok(())
    } else {
        Err(err("The account owner retired this device request."))
    }
}
static SENDER: Mutex<()> = Mutex::const_new(());
static HOST: OnceLock<Mutex<Option<ApprovalReturnHost>>> = OnceLock::new();
fn host() -> &'static Mutex<Option<ApprovalReturnHost>> {
    HOST.get_or_init(|| Mutex::new(None))
}
fn failure() -> String {
    err(
        "The device approval return could not be verified. Keep the saved request and retry before it expires.",
    )
}
fn relays(value: &Value) -> Result<Vec<String>> {
    let _ = mesh_connection::policy(value)?;
    Ok(value["relayAllowlist"]
        .as_array()
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default())
}
fn request(value: &Value, key: &str) -> Result<DeviceApprovalRequest> {
    let request = DeviceApprovalRequest::parse(text(value, key)?).map_err(|_| failure())?;
    if request.return_invitation.is_none() {
        return Err(err(
            "This request does not support automatic approval return.",
        ));
    }
    Ok(request)
}
fn delivery(value: &Value, key: &str) -> Result<Delivery> {
    serde_json::from_value(value.get(key).cloned().ok_or_else(failure)?).map_err(|_| failure())
}

/// Execute bounded return operations. Seeds remain with the normal installation key.
///
/// # Errors
/// Rejects invalid bindings, retired owners, unavailable listeners or transport failure.
pub fn call(value: &Value, operation: &str) -> Result<Value> {
    let generation = GENERATION.load(Ordering::SeqCst);
    mesh_connection::runtime()?.block_on(async {
        current(generation)?;
        match operation {
            "meshApprovalReturnPrepare" => prepare(value, generation).await,
            "meshApprovalReturnListen" => listen(value, generation).await,
            "meshApprovalReturnDeliver" => send(value, generation).await,
            "meshApprovalReturnStatus"
            | "meshApprovalReturnPersisted"
            | "meshApprovalReturnCancel" => status(value, operation, generation).await,
            _ => Err(err("Unsupported approval return operation.")),
        }
    })
}
async fn prepare(value: &Value, generation: u64) -> Result<Value> {
    let lifetime = crate::connect_window_seconds(value.get("lifetimeSeconds"))
        .map_err(|_| err("Choose a connection code duration between 30 seconds and 2 hours."))?;
    let identity = mesh_connection::identity(value)?;
    let relays = relays(value)?;
    let label = text(value, "deviceLabel")?.to_owned();
    let mut owner = host().lock().await;
    current(generation)?;
    if let Some(active) = owner.as_ref() {
        if !matches!(
            active.status().map_err(|_| failure())?.state,
            ReceiveState::Expired | ReceiveState::Cancelled
        ) {
            return Err(err(
                "Resume or cancel the saved device request before replacing it.",
            ));
        }
    }
    if let Some(old) = owner.take() {
        old.retire().await;
    }
    let mut nonce = [0; 32];
    getrandom::fill(&mut nonce).map_err(|_| failure())?;
    let active = ApprovalReturnHost::prepare_with_lifetime(
        &identity,
        label,
        nonce,
        ([0, 0, 0, 0], 0).into(),
        relays,
        lifetime,
    )
    .await
    .map_err(|_| failure())?;
    if let Err(error) = current(generation) {
        active.retire().await;
        return Err(error);
    }
    let preview = mesh_onboarding::describe_request(active.request())?;
    let result = json!({"request":preview, "returnNonce":mesh_connection::hex(&nonce),
        "status":active.status().map_err(|_| failure())?});
    *owner = Some(active);
    Ok(result)
}
async fn listen(value: &Value, generation: u64) -> Result<Value> {
    let identity = mesh_connection::identity(value)?;
    let request = request(value, "code")?;
    let nonce = mesh_connection::bytes32(text(value, "returnNonce")?)?;
    let relays = relays(value)?;
    ApprovalReturnHost::verify_resume(&identity, &request, nonce, &relays)
        .map_err(|_| failure())?;
    let saved = value
        .get("savedDelivery")
        .filter(|v| !v.is_null())
        .map(|_| delivery(value, "savedDelivery"))
        .transpose()?;
    let mut owner = host().lock().await;
    current(generation)?;
    if let Some(active) = owner.as_ref() {
        if active.request() != &request {
            return Err(err("Another device request is still active."));
        }
        return serde_json::to_value(
            match saved {
                Some(saved) => active.mark_persisted(&saved),
                None => active.status(),
            }
            .map_err(|_| failure())?,
        )
        .map_err(|_| failure());
    }
    let active = ApprovalReturnHost::resume(
        &identity,
        request,
        nonce,
        ([0, 0, 0, 0], 0).into(),
        relays,
        saved,
    )
    .await
    .map_err(|_| failure())?;
    if let Err(error) = current(generation) {
        active.retire().await;
        return Err(error);
    }
    let result =
        serde_json::to_value(active.status().map_err(|_| failure())?).map_err(|_| failure())?;
    *owner = Some(active);
    Ok(result)
}
async fn status(value: &Value, operation: &str, generation: u64) -> Result<Value> {
    let request = request(value, "code")?;
    let mut owner = host().lock().await;
    current(generation)?;
    let active = owner.as_ref().filter(|active| active.request() == &request);
    if operation == "meshApprovalReturnCancel" && active.is_none() {
        return serde_json::to_value(Status {
            state: ReceiveState::Cancelled,
            delivery: None,
        })
        .map_err(|_| failure());
    }
    let active =
        active.ok_or_else(|| err("The saved device request is not listening. Resume it first."))?;
    let status = match operation {
        "meshApprovalReturnPersisted" => active.mark_persisted(&delivery(value, "delivery")?),
        "meshApprovalReturnCancel" => {
            GENERATION.fetch_add(1, Ordering::SeqCst);
            active.cancel()
        }
        _ => active.status(),
    }
    .map_err(|_| failure())?;
    if operation == "meshApprovalReturnCancel"
        && let Some(active) = owner.take()
    {
        active.retire().await;
    }
    serde_json::to_value(status).map_err(|_| failure())
}
async fn send(value: &Value, generation: u64) -> Result<Value> {
    let _sender = SENDER.try_lock().map_err(|_| {
        err("An approval delivery is already in progress. Retry the saved delivery.")
    })?;
    current(generation)?;
    let request = request(value, "requestCode")?;
    let approval = ConnectInvite::parse(text(value, "code")?).map_err(|_| failure())?;
    let identity = mesh_connection::identity(value)?;
    let delivery_id = mesh_connection::bytes32(text(value, "deliveryId")?)?;
    let receipt = deliver_when(
        &request,
        &approval,
        &identity,
        mesh_connection::policy(value)?,
        delivery_id,
        || GENERATION.load(Ordering::SeqCst) == generation,
    )
    .await
    .map_err(|_| failure())?;
    serde_json::to_value(receipt).map_err(|_| failure())
}

/// Close only this separate listener. Durable request/delivery journals remain
/// owned by the caller and can be resumed with the same installation identity.
///
/// # Errors
/// Fails if the existing native runtime is unavailable.
pub fn close_resources() -> Result<()> {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    mesh_connection::runtime()?.block_on(async {
        if let Some(active) = host().lock().await.take() {
            active.retire().await;
        }
        // A generation-cancelled sender closes its endpoint before releasing this lock.
        let _sender = SENDER.lock().await;
    });
    Ok(())
}
