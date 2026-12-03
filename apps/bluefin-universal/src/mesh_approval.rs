//! Installation-owned approval return and exact outbound delivery journals.
use super::*;
use mesh_connect::approval_return::{Delivery, DeliveryState, Receipt, ReceiveState};
use mesh_connect::browser::approval_return::{self as wire, ApprovalReturnHost};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ReturnJournal {
    pub request_code: String,
    pub nonce: [u8; 32],
    pub delivery: Option<Delivery>,
}
impl ReturnJournal {
    pub(super) fn validate(&self, saved: &Saved) -> Result<()> {
        use sha2::{Digest, Sha256};
        let request = mesh_connect::DeviceApprovalRequest::parse(&self.request_code)
            .map_err(|_| "Invalid saved device request.")?;
        request
            .validate()
            .map_err(|_| "Invalid saved device request.")?;
        let identity = DeviceIdentity::from_seed(saved.seed).map_err(|_| failure())?;
        if self.nonce == [0; 32]
            || request.return_invitation.is_none()
            || self.request_code != request.to_code().map_err(|_| failure())?
            || request.recipient_fingerprint
                != <[u8; 32]>::from(Sha256::digest(identity.public_key()))
        {
            return Err("The saved approval request does not belong to this installation.".into());
        }
        match (&saved.state, &self.delivery) {
            (Phase::ApprovalWaiting, None) => Ok(()),
            (
                Phase::Enrolling {
                    invite,
                    device_label,
                    ..
                },
                Some(delivery),
            ) => {
                delivery
                    .validate_bindings(&request)
                    .map_err(|_| "Invalid saved approval delivery.")?;
                if invite.to_code().map_err(|_| failure())? != delivery.code
                    || device_label != &request.device_label
                {
                    return Err("The saved enrollment differs from its approval delivery.".into());
                }
                Ok(())
            }
            (Phase::Connected { .. }, Some(delivery)) => delivery
                .validate_bindings(&request)
                .map_err(|_| "Invalid saved approval delivery.".into()),
            _ => Err("The saved approval is not attached to its enrollment.".into()),
        }
    }
}
impl Drop for ReturnJournal {
    fn drop(&mut self) {
        self.nonce.zeroize();
        self.request_code.zeroize();
        if let Some(delivery) = &mut self.delivery {
            delivery.code.zeroize();
        }
    }
}
thread_local! {
    static HOST: RefCell<Option<ApprovalReturnHost>> = const { RefCell::new(None) };
    static RETURN_GENERATION: Cell<u64> = const { Cell::new(0) };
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
    #[wasm_bindgen(js_name = meshAccountRevision)]
    fn account_revision() -> f64;
    #[wasm_bindgen(catch, js_name = loadMeshApprovalOutbox)]
    async fn load_outbox() -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = saveMeshApprovalOutbox)]
    async fn save_outbox(
        revision: f64,
        value: Option<String>,
    ) -> std::result::Result<JsValue, JsValue>;
}

pub(super) fn suspend() {
    RETURN_GENERATION.with(|value| value.set(value.get().wrapping_add(1)));
    if let Some(host) = HOST.with(|host| host.borrow_mut().take()) {
        wasm_bindgen_futures::spawn_local(host.retire());
    }
}
fn require_return_owner(generation: u64) -> Result<()> {
    ensure_page()?;
    if RETURN_GENERATION.with(Cell::get) != generation {
        return Err("The approval listener was closed. Its saved request is retained.".into());
    }
    Ok(())
}
async fn close_host() {
    let host = HOST.with(|slot| slot.borrow_mut().take());
    if let Some(host) = host {
        host.retire().await;
    }
}
fn preview(
    request: &mesh_connect::DeviceApprovalRequest,
    state: &str,
    ready: bool,
) -> Result<Value> {
    let code = request.to_code().map_err(|_| failure())?;
    Ok(
        json!({"state":state,"code":code,"deviceLabel":request.device_label,
        "expiresAtUnixMs":request.expires_at_unix_ms,"enrollmentReady":ready,
        "image":qr_image(&code,mesh_connect::QrAppearance::Light,"svg")?}),
    )
}
async fn restore_host(saved: &Saved, journal: &ReturnJournal, generation: u64) -> Result<()> {
    let request = mesh_connect::DeviceApprovalRequest::parse(&journal.request_code)
        .map_err(|_| "Invalid saved device request.")?;
    let relays = relay_urls().await?;
    let identity = DeviceIdentity::from_seed(saved.seed).map_err(|_| failure())?;
    ApprovalReturnHost::verify_resume(&identity, &request, journal.nonce, &relays)
        .map_err(|_| "The saved device request no longer matches its installation or route.")?;
    let existing = HOST.with(|slot| {
        let slot = slot.borrow();
        match slot.as_ref() {
            Some(host) if host.request() == &request => Ok(true),
            Some(_) => Err("A different device request owns this listener.".to_owned()),
            None => Ok(false),
        }
    })?;
    require_return_owner(generation)?;
    if existing {
        return Ok(());
    }
    let host = ApprovalReturnHost::resume(
        &identity,
        request,
        journal.nonce,
        relays,
        journal.delivery.clone(),
    )
    .await
    .map_err(|_| "The saved approval listener could not resume.")?;
    if let Err(error) = require_return_owner(generation) {
        host.retire().await;
        return Err(error);
    }
    HOST.with(|slot| *slot.borrow_mut() = Some(host));
    Ok(())
}

/// The request is stored before its public QR can leave this operation.
pub async fn request_access(remember: bool) -> Result<Value> {
    let _operation = Operation::enter()?;
    let generation = RETURN_GENERATION.with(Cell::get);
    select_connection_storage(remember).await?;
    let mut vault = Vault::load().await?;
    if vault.saved.is_some() {
        return Err("Resume or discard the saved connection before requesting access.".into());
    }
    close_host().await;
    let seed = installation_identity().await?;
    let identity = DeviceIdentity::from_seed(seed).map_err(|_| failure())?;
    let nonce = random()?;
    let host = ApprovalReturnHost::prepare(
        &identity,
        "Bluefin browser".into(),
        nonce,
        relay_urls().await?,
    )
    .await
    .map_err(|_| "Bluefin could not prepare the secure approval return.")?;
    if let Err(error) = require_return_owner(generation) {
        host.retire().await;
        return Err(error);
    }
    let request = host.request().clone();
    let code = request.to_code().map_err(|_| failure())?;
    vault.saved = Some(Saved {
        version: 1,
        seed,
        state: Phase::ApprovalWaiting,
        approval_return: Some(ReturnJournal {
            request_code: code,
            nonce,
            delivery: None,
        }),
    });
    if let Err(error) = vault.save().await {
        host.retire().await;
        return Err(error);
    }
    if let Err(error) = require_return_owner(generation) {
        host.retire().await;
        return Err(error);
    }
    HOST.with(|slot| *slot.borrow_mut() = Some(host));
    preview(&request, "waiting", false)
}

pub async fn request_status() -> Result<Value> {
    let _operation = Operation::enter()?;
    let generation = RETURN_GENERATION.with(Cell::get);
    let mut vault = Vault::load().await?;
    let saved = vault
        .saved
        .as_ref()
        .ok_or("No saved device request.")?
        .clone();
    let journal = saved
        .approval_return
        .as_ref()
        .ok_or("No saved device request.")?;
    let request = mesh_connect::DeviceApprovalRequest::parse(&journal.request_code)
        .map_err(|_| "Invalid saved device request.")?;
    if matches!(saved.state, Phase::Connected { .. }) {
        return preview(&request, "connected", true);
    }
    if request.expires_at_unix_ms <= now_ms().map_err(|_| failure())? {
        close_host().await;
        return preview(
            &request,
            "expired",
            matches!(saved.state, Phase::Enrolling { .. }),
        );
    }
    restore_host(&saved, journal, generation).await?;
    require_return_owner(generation)?;
    let status = HOST.with(|slot| {
        slot.borrow()
            .as_ref()
            .ok_or_else(failure)?
            .status()
            .map_err(|_| failure())
    })?;
    if let Some(delivery) = &status.delivery {
        delivery
            .validate(&request, now_ms().map_err(|_| failure())?)
            .map_err(|_| "Invalid returned approval.")?;
        match &saved.state {
            Phase::ApprovalWaiting => {
                if journal.delivery.is_some() {
                    return Err("The saved delivery changed.".into());
                }
                let invite = ConnectInvite::parse(&delivery.code).map_err(|_| failure())?;
                let mut next = saved.clone();
                next.approval_return.as_mut().ok_or_else(failure)?.delivery =
                    Some(delivery.clone());
                next.state = Phase::Enrolling {
                    invite,
                    request_id: random()?,
                    device_label: request.device_label.clone(),
                    discard_requested: false,
                };
                vault.saved = Some(next);
                // This durable operation includes the exact MC1, label, request ID,
                // installation seed, return nonce and sender/delivery bindings.
                vault.save().await?;
            }
            Phase::Enrolling {
                invite,
                device_label,
                ..
            } => {
                if journal.delivery.as_ref() != Some(delivery)
                    || invite.to_code().map_err(|_| failure())? != delivery.code
                    || device_label != &request.device_label
                {
                    return Err("The saved approval no longer matches its enrollment.".into());
                }
            }
            _ => return Err("A different connection owns this approval.".into()),
        }
        require_return_owner(generation)?;
        let persisted = HOST.with(|slot| {
            slot.borrow()
                .as_ref()
                .ok_or_else(failure)?
                .mark_persisted(delivery)
                .map_err(|_| "The approval receipt could not be confirmed.".to_owned())
        })?;
        let state = if persisted.state == ReceiveState::Acknowledged {
            "acknowledged"
        } else {
            "persisted"
        };
        return preview(&request, state, true);
    }
    preview(
        &request,
        match status.state {
            ReceiveState::Expired => "expired",
            ReceiveState::Cancelled => "cancelled",
            _ => "waiting",
        },
        false,
    )
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OutboxOwner {
    session_id: String,
    user_id: String,
    server: ServerAddress,
    api_origin: String,
    installation_fingerprint: [u8; 32],
}
async fn issuer_owner() -> Result<(OutboxOwner, Rc<Connected>)> {
    use sha2::{Digest, Sha256};
    let vault = Vault::load().await?;
    let saved = vault
        .saved
        .as_ref()
        .ok_or("Resume the issuing Bluefin account first.")?;
    let Phase::Connected {
        descriptor,
        logout_id: None,
    } = &saved.state
    else {
        return Err("Resume the issuing Bluefin account first.".into());
    };
    let active = connected(&format!("{HANDLE_PREFIX}{}", descriptor.id))?;
    ensure_current(&active).await?;
    let identity = DeviceIdentity::from_seed(active.saved.seed).map_err(|_| failure())?;
    let owner = OutboxOwner {
        session_id: active.descriptor.id.clone(),
        user_id: active.descriptor.user_id.clone(),
        server: active.descriptor.server.clone(),
        api_origin: active.descriptor.api_origin.clone(),
        installation_fingerprint: Sha256::digest(identity.public_key()).into(),
    };
    Ok((owner, active))
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Outbox {
    version: u16,
    owner: OutboxOwner,
    request_code: String,
    approval_code: String,
    delivery_id: [u8; 32],
    receipt: Option<Receipt>,
}
impl Drop for Outbox {
    fn drop(&mut self) {
        self.request_code.zeroize();
        self.approval_code.zeroize();
    }
}
async fn persist_outbox(revision: &mut u64, outbox: &Outbox) -> Result<()> {
    let value = zeroize::Zeroizing::new(serde_json::to_string(outbox).map_err(|_| failure())?);
    save_outbox(*revision as f64, Some(value.to_string()))
        .await
        .map_err(|_| "Approval delivery changed or could not be saved. Resume its exact code.")?;
    *revision += 1;
    Ok(())
}

fn outbox_binding(outbox: &Outbox) -> Result<(mesh_connect::DeviceApprovalRequest, ConnectInvite)> {
    let request = mesh_connect::DeviceApprovalRequest::parse(&outbox.request_code)
        .map_err(|_| "Invalid saved receiving request.")?;
    request
        .validate()
        .map_err(|_| "Invalid saved receiving request.")?;
    let approval = ConnectInvite::parse(&outbox.approval_code)
        .map_err(|_| "Invalid saved device approval.")?;
    approval
        .validate()
        .map_err(|_| "Invalid saved device approval.")?;
    approval.require_service(SERVICE).map_err(|_| failure())?;
    if outbox.version != 1
        || !valid_id(&outbox.owner.session_id)
        || uuid::Uuid::parse_str(&outbox.owner.user_id).is_err()
        || outbox.owner.installation_fingerprint == [0; 32]
        || origin(&outbox.owner.api_origin).is_err()
        || outbox.owner.server.validate().is_err()
        || approval.server_address().identity() != outbox.owner.server.identity()
        || outbox.delivery_id == [0; 32]
        || request.return_invitation.is_none()
        || request.to_code().map_err(|_| failure())? != outbox.request_code
        || approval.to_code().map_err(|_| failure())? != outbox.approval_code
        || approval.intent != InviteIntent::DeviceApproval
        || approval.account_hint.is_none()
        || approval.expires_at_unix_ms <= request.issued_at_unix_ms
        || approval.expires_at_unix_ms > request.expires_at_unix_ms
    {
        return Err("The saved delivery is not bound to this request.".into());
    }
    if let Some(receipt) = &outbox.receipt {
        if receipt.request_hash != request.request_hash().map_err(|_| failure())?
            || receipt.approval_hash
                != mesh_connect::approval_return::approval_hash(&approval).map_err(|_| failure())?
            || receipt.delivery_id != outbox.delivery_id
        {
            return Err("The saved receipt does not match its exact delivery.".into());
        }
    }
    Ok((request, approval))
}
async fn read_outbox() -> Result<(u64, Option<Outbox>)> {
    let loaded = load_outbox()
        .await
        .map_err(|_| "Saved approval delivery is unavailable.")?;
    let loaded: VaultReply = serde_json::from_str(
        &loaded
            .as_string()
            .ok_or("Invalid approval delivery journal.")?,
    )
    .map_err(|_| "Invalid approval delivery journal.")?;
    if loaded.revision > 9_007_199_254_740_990 {
        return Err("Approval delivery revision limit.".into());
    }
    let previous: Option<Outbox> = loaded
        .value
        .map(|value| serde_json::from_str(&value))
        .transpose()
        .map_err(|_| "Invalid saved approval delivery. It has not been replaced.")?;
    if let Some(outbox) = &previous {
        outbox_binding(outbox)?;
    }
    Ok((loaded.revision, previous))
}
fn outbox_retired(outbox: &Outbox, now: u64) -> Result<bool> {
    let (request, approval) = outbox_binding(outbox)?;
    Ok(request.expires_at_unix_ms <= now
        || approval.expires_at_unix_ms <= now
        || outbox.receipt.as_ref().is_some_and(|receipt| {
            matches!(
                receipt.state,
                DeliveryState::Persisted | DeliveryState::Acknowledged
            )
        }))
}
// Changing storage must not strand a still-live delivery in another owner.
// Confirmed/expired offers carry no cleanup authority and may be retired.
pub(super) async fn settle_storage() -> Result<()> {
    let (revision, saved) = read_outbox().await?;
    if let Some(saved) = saved {
        if !outbox_retired(&saved, now_ms().map_err(|_| failure())?)? {
            return Err("Resume the saved approval delivery before changing storage.".into());
        }
        save_outbox(revision as f64, None)
            .await
            .map_err(|_| "The approval delivery changed. Resume it before changing storage.")?;
    }
    Ok(())
}
async fn send_outbox(mut revision: u64, mut outbox: Outbox, generation: u64) -> Result<Value> {
    let owner_revision = account_revision();
    let (owner, active) = issuer_owner().await?;
    if owner != outbox.owner || account_revision() != owner_revision {
        return Err("This approval belongs to a different saved account or installation.".into());
    }
    let (request, approval) = outbox_binding(&outbox)?;
    let now = now_ms().map_err(|_| failure())?;
    request
        .validate_at(now)
        .map_err(|_| "The receiving-device request expired.")?;
    approval
        .validate_at(now)
        .map_err(|_| "The device approval expired.")?;
    persist_outbox(&mut revision, &outbox).await?;
    let identity = DeviceIdentity::from_seed(active.saved.seed).map_err(|_| failure())?;
    let relay_policy = policy().await?;
    ensure_current(&active).await?;
    ensure_ceremony(generation)?;
    if account_revision() != owner_revision {
        return Err("The issuing account changed.".into());
    }
    let receipt = wire::deliver_when(
        &request,
        &approval,
        &identity,
        relay_policy,
        outbox.delivery_id,
        || {
            ensure_owner(&active).is_ok()
                && !active.blocked.get()
                && account_revision() == owner_revision
                && PAIRING_GENERATION.with(Cell::get) == generation
        },
    )
    .await
    .map_err(|_| "Automatic delivery is unconfirmed. Resume this saved approval.")?;
    outbox.receipt = Some(receipt.clone());
    outbox_binding(&outbox)?;
    persist_outbox(&mut revision, &outbox).await?;
    serde_json::to_value(receipt).map_err(|_| failure())
}
/// Repeated UI attempts recover the one saved delivery ID and exact approval.
pub async fn deliver(request_code: String, approval_code: String) -> Result<Value> {
    let _operation = Operation::enter()?;
    let generation = PAIRING_GENERATION.with(Cell::get);
    let request = mesh_connect::DeviceApprovalRequest::parse(&request_code)
        .map_err(|_| "Invalid receiving-device request.")?;
    let approval = ConnectInvite::parse(&approval_code).map_err(|_| "Invalid device approval.")?;
    let request_code = request.to_code().map_err(|_| failure())?;
    let approval_code = approval.to_code().map_err(|_| failure())?;
    let (owner, _) = issuer_owner().await?;
    let (revision, previous) = read_outbox().await?;
    let outbox = if let Some(old) = previous {
        if old.request_code == request_code && old.approval_code == approval_code {
            old
        } else {
            if !outbox_retired(&old, now_ms().map_err(|_| failure())?)? {
                return Err("An approval is still pending. Resume its saved delivery before approving another device.".into());
            }
            Outbox {
                version: 1,
                owner,
                request_code,
                approval_code,
                delivery_id: random()?,
                receipt: None,
            }
        }
    } else {
        Outbox {
            version: 1,
            owner,
            request_code,
            approval_code,
            delivery_id: random()?,
            receipt: None,
        }
    };
    send_outbox(revision, outbox, generation).await
}
/// Recover after a reload without exposing the saved capability to presentation code.
pub async fn resume_delivery() -> Result<Value> {
    let _operation = Operation::enter()?;
    let generation = PAIRING_GENERATION.with(Cell::get);
    let (revision, saved) = read_outbox().await?;
    let Some(saved) = saved else {
        return Ok(json!({"state":"empty"}));
    };
    let (request, approval) = outbox_binding(&saved)?;
    if request.expires_at_unix_ms <= now_ms().map_err(|_| failure())?
        || approval.expires_at_unix_ms <= now_ms().map_err(|_| failure())?
    {
        return Ok(json!({"state":"expired"}));
    }
    send_outbox(revision, saved, generation).await
}
