//! Standalone browser device links, isolated from account sessions and journals.
use crate::{
    device_link_journal::{MAX_BYTES, MAX_PEERS, Pending, Phase, Profile},
    protocol::Result,
};
use mesh_connect::{
    ConnectInvite, Error,
    browser::{
        DeviceIdentity, RelayPolicy,
        device_link::{DeviceLinkHost, claim},
        now_ms,
    },
    device_link::{ClaimAction, ClaimState, IssueState, SERVICE},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    time::Duration,
};
use wasm_bindgen::prelude::*;

#[cfg_attr(
    not(feature = "tv-web-host"),
    wasm_bindgen(module = "/device-links-platform.js")
)]
#[cfg_attr(
    feature = "tv-web-host",
    wasm_bindgen(module = "/tv-device-links-platform.js")
)]
extern "C" {
    #[wasm_bindgen(catch, js_name=openDeviceLinkVault)]
    async fn open_vault(remember: bool) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name=saveDeviceLinkVault)]
    async fn save_vault(revision: f64, value: String) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name=releaseDeviceLinkVault)]
    fn release_vault();
}
#[cfg_attr(
    not(feature = "tv-web-host"),
    wasm_bindgen(module = "/mesh-platform.js")
)]
#[cfg_attr(
    feature = "tv-web-host",
    wasm_bindgen(module = "/tv-device-links-platform.js")
)]
extern "C" {
    #[wasm_bindgen(catch,js_name=readMeshPolicy)]
    async fn read_policy() -> std::result::Result<JsValue, JsValue>;
}
#[cfg(feature = "tv-web-host")]
#[wasm_bindgen(module = "/tv-device-links-platform.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = tvDeviceInvitationURL)]
    fn tv_invitation_url(code: &str) -> std::result::Result<String, JsValue>;
}
#[cfg(feature = "tv-web-host")]
fn invitation_url(code: &str) -> Result<String> {
    tv_invitation_url(code)
        .map_err(|_| "The installed TV application identity is unavailable.".into())
}
#[cfg(not(feature = "tv-web-host"))]
fn invitation_url(code: &str) -> Result<String> {
    let location = web_sys::window().ok_or("Browser unavailable.")?.location();
    let mut url = url::Url::parse(
        &location
            .href()
            .map_err(|_| "Browser location unavailable.")?,
    )
    .map_err(|_| "Invalid browser location.")?;
    url.set_query(None);
    url.set_fragment(Some(&format!("bluefin-connect={code}")));
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err("A trusted HTTPS page is required.".into());
    }
    Ok(url.into())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    revision: u64,
    value: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    version: u16,
    enabled: bool,
    relays: Vec<String>,
}
async fn relays() -> Result<Vec<String>> {
    let value = read_policy()
        .await
        .map_err(|_| "The trusted application relay policy is unavailable.")?
        .as_string()
        .ok_or("Invalid application relay policy.")?;
    if value.len() > 8192 {
        return Err("Relay policy size limit.".into());
    }
    let value: Policy =
        serde_json::from_str(&value).map_err(|_| "Invalid application relay policy.")?;
    if value.version != 1 || !value.enabled || value.relays.len() > 2 {
        return Err("Browser device linking is not enabled for this installation.".into());
    }
    RelayPolicy::allowlist(value.relays.clone()).map_err(|_| "No approved relay is configured.")?;
    Ok(value.relays)
}
fn failure(error: Error) -> String {
    if matches!(error, Error::Expired) {
        "This device invitation expired. Ask for a fresh code.".into()
    } else {
        "The device link is not confirmed. Keep the saved request and resume when the other device is available.".into()
    }
}
thread_local! {
    static OWNER:RefCell<Option<Owner>>=const {RefCell::new(None)};
    static BUSY:Cell<bool>=const {Cell::new(false)};
    static RETIRED:Cell<bool>=const {Cell::new(false)};
}
pub(crate) fn ensure_current() -> Result<()> {
    if RETIRED.with(Cell::get) {
        Err("This page has closed. Reload Bluefin to connect.".into())
    } else {
        Ok(())
    }
}
struct Operation;
impl Operation {
    fn enter() -> Result<Self> {
        ensure_current()?;
        if BUSY.with(|b| b.replace(true)) {
            Err("Another device operation is still finishing.".into())
        } else {
            Ok(Self)
        }
    }
}
impl Drop for Operation {
    fn drop(&mut self) {
        BUSY.with(|b| b.set(false));
    }
}
struct Owner {
    profile: Profile,
    revision: u64,
    remember: bool,
    host: Option<DeviceLinkHost>,
    resources: crate::web_peer_audio::Resources,
    protocols: crate::mesh_protocols::Manager,
    protocols_suspended: bool,
}
impl Owner {
    async fn open(remember: bool) -> Result<Self> {
        let raw = open_vault(remember)
            .await
            .map_err(|error| {
                error
                    .as_string()
                    .unwrap_or_else(|| "Protected device storage is unavailable.".into())
            })?
            .as_string()
            .ok_or("Invalid device journal.")?;
        if raw.len() > MAX_BYTES * 2 {
            return Err("Device journal size limit.".into());
        }
        let record: Record = serde_json::from_str(&raw).map_err(|_| "Invalid device journal.")?;
        if record.revision > 9_007_199_254_740_990 {
            return Err("Device journal revision limit.".into());
        }
        let (profile, fresh) = match record.value {
            Some(text) => (Profile::decode(&text)?, false),
            None => {
                let device = DeviceIdentity::generate().map_err(failure)?;
                (Profile::new(*device.export_seed()), true)
            }
        };
        DeviceIdentity::from_seed(profile.seed).map_err(failure)?;
        let mut owner = Self {
            profile,
            revision: record.revision,
            remember,
            host: None,
            resources: Default::default(),
            protocols: Default::default(),
            protocols_suspended: false,
        };
        if fresh {
            owner.commit(owner.profile.clone()).await?;
        }
        // A listener is process-owned. Never resurrect a previously displayed
        // code after reload or assume that an interrupted claim failed.
        if owner.profile.issue.is_some() {
            let mut next = owner.profile.clone();
            next.issue = None;
            owner.commit(next).await?;
        }
        Ok(owner)
    }
    async fn commit(&mut self, next: Profile) -> Result<()> {
        let encoded = next.encode()?;
        save_vault(self.revision as f64,encoded).await.map_err(|_| "The device journal could not be saved. Keep this page open and resume the same request.")?;
        self.profile = next;
        self.revision += 1;
        Ok(())
    }
    async fn reconcile(&mut self) -> Result<()> {
        self.resources.reconcile().await;
        let Some(host) = self.host.as_ref() else {
            return Ok(());
        };
        let mut status = host.status().map_err(failure)?;
        if let Some(peer) = status.peer {
            let address = host.peer_address().map_err(failure)?;
            host.seal(None).map_err(failure)?;
            let mut next = self.profile.clone();
            let mut changed = !next.peers.contains(&peer);
            next.remember(peer)?;
            if let Some(address) = address {
                changed |=
                    next.remember_route(peer, address.relay_urls, address.direct_addresses)?;
            }
            if changed {
                self.commit(next).await?;
            }
            status = self
                .host
                .as_ref()
                .ok_or("The listener has closed.")?
                .seal(Some(peer))
                .map_err(failure)?;
        }
        if status.replaceable {
            if let Some(host) = self.host.take() {
                host.retire().await;
            }
            let mut next = self.profile.clone();
            next.issue = None;
            self.commit(next).await?;
        }
        Ok(())
    }
    fn view(&self) -> Result<Value> {
        let mut value = self.profile.public();
        value["remembered"] = self.remember.into();
        value["resources"] = self.resources.view()?;
        value["protocols"] = serde_json::to_value(self.protocols.snapshot())
            .map_err(|_| "The mesh status could not be displayed.")?;
        value["protocolsSuspended"] = self.protocols_suspended.into();
        if let Some(host) = &self.host {
            let status = host.status().map_err(failure)?;
            value["hostState"] =
                serde_json::to_value(status.state).map_err(|_| "Invalid device status.")?;
            value["replaceable"] = status.replaceable.into();
            if matches!(status.state, IssueState::Issued) {
                let invite = host.invitation();
                let code = invite.to_code().map_err(failure)?;
                let link = invitation_url(&code)?;
                value["invitation"] = json!({"code":code,"webLink":link,"expiresAtUnixMs":invite.expires_at_unix_ms,"singleUse":true});
            }
        }
        Ok(value)
    }
    async fn issue(&mut self, lifetime_seconds: u64) -> Result<()> {
        self.reconcile().await?;
        ensure_current()?;
        if self.host.is_some() {
            return Ok(());
        }
        if self.profile.pending.is_some() {
            return Err("Finish the saved claim before creating another code.".into());
        }
        if self.profile.peers.len() >= MAX_PEERS {
            return Err("Remove a linked device before adding another.".into());
        }
        let relay_urls = relays().await?;
        ensure_current()?;
        let identity = DeviceIdentity::from_seed(self.profile.seed).map_err(failure)?;
        let mut next = self.profile.clone();
        next.issue = Some(*uuid::Uuid::new_v4().as_bytes());
        self.commit(next).await?;
        ensure_current()?;
        match DeviceLinkHost::issue_with_lifetime(&identity, relay_urls, lifetime_seconds).await {
            Ok(host) => {
                if let Err(error) = ensure_current() {
                    host.retire().await;
                    return Err(error);
                }
                self.host = Some(host);
                Ok(())
            }
            Err(error) => {
                let mut next = self.profile.clone();
                next.issue = None;
                self.commit(next).await?;
                Err(failure(error))
            }
        }
    }
    async fn retire(&mut self) -> Result<()> {
        if let Some(host) = &self.host {
            host.seal(None).map_err(failure)?;
        }
        self.reconcile().await
    }
    async fn begin(&mut self, code: String) -> Result<()> {
        ensure_current()?;
        if self.host.is_some() || self.profile.issue.is_some() {
            return Err(
                "Close this device's displayed code before scanning another device.".into(),
            );
        }
        let invite = preview(&code)?;
        let identity = DeviceIdentity::from_seed(self.profile.seed).map_err(failure)?;
        if identity.listener_endpoint_id().map_err(failure)? == invite.endpoint_id {
            return Err("This is this browser's own code. Scan it on the other device.".into());
        }
        let policy = RelayPolicy::allowlist(relays().await?).map_err(failure)?;
        policy.permits(&invite.server_address()).map_err(|_| "This invitation has no approved browser relay route. Ask the other device to create a new code when its relay is connected.")?;
        ensure_current()?;
        if let Some(saved) = &self.profile.pending {
            if saved.invitation.to_code().map_err(failure)? != invite.to_code().map_err(failure)? {
                return Err("Resume the existing saved claim before scanning another code.".into());
            }
        } else {
            let mut next = self.profile.clone();
            next.pending = Some(Pending {
                invitation: invite,
                request_id: *uuid::Uuid::new_v4().as_bytes(),
                phase: Phase::Preparing,
            });
            self.commit(next).await?;
        }
        self.advance().await
    }
    async fn advance(&mut self) -> Result<()> {
        let Some(pending) = self.profile.pending.clone() else {
            return Ok(());
        };
        if pending.invitation.expires_at_unix_ms <= now_ms().map_err(failure)? {
            if pending.phase == Phase::Acknowledging {
                let mut next = self.profile.clone();
                next.pending = None;
                self.commit(next).await?;
                return Ok(());
            }
            return Err("The saved invitation expired. Clear it and scan a fresh code.".into());
        }
        let action = match pending.phase {
            Phase::Preparing => ClaimAction::Prepare,
            Phase::Confirming => ClaimAction::Confirm,
            Phase::Acknowledging => ClaimAction::Acknowledge,
        };
        let admitted_relays = relays().await?;
        let policy = RelayPolicy::allowlist(admitted_relays.clone()).map_err(failure)?;
        ensure_current()?;
        let identity = DeviceIdentity::from_seed(self.profile.seed).map_err(failure)?;
        let (state, peer) = claim(
            &pending.invitation,
            &identity,
            policy,
            pending.request_id,
            action,
        )
        .await
        .map_err(failure)?;
        if peer != pending.peer() {
            return Err("The claimed device identity changed.".into());
        }
        let mut next = self.profile.clone();
        match (pending.phase, state) {
            (Phase::Preparing, ClaimState::Prepared) => {
                next.pending
                    .as_mut()
                    .ok_or("The saved claim changed.")?
                    .phase = Phase::Confirming
            }
            (Phase::Confirming, ClaimState::Pending)
            | (Phase::Acknowledging, ClaimState::Pending) => return Ok(()),
            (Phase::Confirming, ClaimState::Confirmed) => {
                next.remember(peer)?;
                let relay_hints = pending
                    .invitation
                    .relay_urls
                    .iter()
                    .filter(|relay| admitted_relays.contains(relay))
                    .cloned()
                    .collect();
                next.remember_route(
                    peer,
                    relay_hints,
                    pending.invitation.direct_addresses.clone(),
                )?;
                next.pending
                    .as_mut()
                    .ok_or("The saved claim changed.")?
                    .phase = Phase::Acknowledging;
            }
            (Phase::Acknowledging, ClaimState::Confirmed) => next.pending = None,
            _ => return Err("The device returned an invalid claim receipt.".into()),
        }
        // A confirmed peer and acknowledgement phase are committed together.
        self.commit(next).await
    }
    async fn execute(&mut self, command: Command) -> Result<Value> {
        match command {
            Command::Status => self.reconcile().await?,
            Command::Issue { lifetime_seconds } => {
                let lifetime = mesh_connect::connect_window_seconds(lifetime_seconds.as_ref())
                    .map_err(|_| "Choose a connection code duration between 30 seconds and 2 hours.")?;
                self.issue(lifetime).await?;
            }
            Command::Retire => self.retire().await?,
            Command::Claim { code } => self.begin(code).await?,
            Command::Resume => self.advance().await?,
            Command::ClearExpired => {
                let pending = self
                    .profile
                    .pending
                    .as_ref()
                    .ok_or("No saved claim exists.")?;
                if pending.invitation.expires_at_unix_ms > now_ms().map_err(failure)? {
                    return Err(
                        "The claim outcome is uncertain. Resume it or wait for its real expiry."
                            .into(),
                    );
                }
                let mut next = self.profile.clone();
                next.pending = None;
                self.commit(next).await?;
            }
            Command::PeerPreview { code } => return self.resources.preview(&self.profile, &code),
            Command::PeerOpen { code } => {
                return self
                    .resources
                    .open(&self.profile, relays().await?, &code)
                    .await;
            }
            Command::PeerRevoke { id } => self.resources.revoke(&id).await?,
            Command::Protocols { command } => {
                if self.protocols_suspended {
                    return Err("Resume the application before changing network resources.".into());
                }
                let relay_urls = relays().await?;
                ensure_current()?;
                if let Some(next) = self
                    .protocols
                    .execute(command, &self.profile, relay_urls)
                    .await?
                {
                    self.commit(next).await?;
                }
            }
            Command::ProtocolsSuspend => {
                // Actual application backgrounding retires workers while the
                // protected owner and the user's saved pause choice survive.
                self.protocols_suspended = true;
                self.protocols.shutdown().await;
            }
            Command::ProtocolsResume => self.protocols_suspended = false,
            Command::Forget { id } => {
                if self.profile.pending.is_some() || self.host.is_some() {
                    return Err("Finish the active device operation before removing a link.".into());
                }
                if id.len() != 64 {
                    return Err("Invalid linked device.".into());
                }
                let mut next = self.profile.clone();
                let peer = next
                    .peers
                    .iter()
                    .find(|peer| crate::device_link_journal::hex(&peer.endpoint_id) == id)
                    .copied()
                    .ok_or("The linked device was not found.")?;
                next.forget(peer.endpoint_id);
                self.protocols.forget(peer.endpoint_id).await?;
                self.resources.forget(&id).await?;
                self.commit(next).await?;
            }
        }
        if !self.protocols_suspended {
            match relays().await {
                Ok(relay_urls) => self.protocols.poll(&self.profile, relay_urls).await,
                Err(error) => self.protocols.unavailable(error),
            }
        }
        ensure_current()?;
        self.view()
    }
}
#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase", deny_unknown_fields)]
enum Command {
    Status,
    Issue {
        #[serde(rename = "lifetimeSeconds")]
        lifetime_seconds: Option<Value>,
    },
    Retire,
    Claim {
        code: String,
    },
    Resume,
    ClearExpired,
    Forget {
        id: String,
    },
    PeerPreview {
        code: String,
    },
    PeerOpen {
        code: String,
    },
    PeerRevoke {
        id: String,
    },
    Protocols {
        command: crate::mesh_protocols::Command,
    },
    ProtocolsSuspend,
    ProtocolsResume,
}
pub async fn dispatch(input: &str, remember: bool) -> Result<Value> {
    if input.len() > 65536 {
        return Err("Device request size limit.".into());
    }
    let command: Command = serde_json::from_str(input).map_err(|_| "Invalid device operation.")?;
    let _operation = Operation::enter()?;
    let existing = OWNER.with(|value| value.borrow_mut().take());
    let mut owner = match existing {
        Some(value) => value,
        None => Owner::open(remember).await?,
    };
    let result = if owner.remember != remember {
        Err("Keep the current device storage choice until this page closes.".into())
    } else {
        owner.execute(command).await
    };
    OWNER.with(|value| *value.borrow_mut() = Some(owner));
    result
}
pub async fn share_file(peer: String, file: JsValue, remember: bool) -> Result<Value> {
    if peer.len() != 64 || !peer.bytes().all(|value| value.is_ascii_hexdigit()) {
        return Err("Choose an already linked recipient.".into());
    }
    let _operation = Operation::enter()?;
    let existing = OWNER.with(|value| value.borrow_mut().take());
    let mut owner = match existing {
        Some(owner) => owner,
        None => Owner::open(remember).await?,
    };
    let result = async {
        if owner.remember != remember {
            return Err("Keep the current device storage choice until this page closes.".into());
        }
        owner
            .resources
            .share(&owner.profile, relays().await?, &peer, file)
            .await?;
        owner.view()
    }
    .await;
    OWNER.with(|value| *value.borrow_mut() = Some(owner));
    result
}
/// Cleanup waits for an in-flight preparation to acknowledge cancellation. It
/// never opens a vault or changes the currently selected peer/stream owner.
pub async fn close_media(handle: &str) -> Result<()> {
    if handle.len() != 80 || !handle.starts_with("bluefin-peer-v1:") {
        return Err("Invalid shared song handle.".into());
    }
    crate::web_peer_audio::cancel_pending();
    while BUSY.with(|value| value.replace(true)) {
        n0_future::time::sleep(Duration::from_millis(25)).await;
    }
    let _operation = Operation;
    let existing = OWNER.with(|value| value.borrow_mut().take());
    if let Some(mut owner) = existing {
        let result = owner.resources.close(handle).await;
        OWNER.with(|value| *value.borrow_mut() = Some(owner));
        result
    } else {
        Ok(())
    }
}
pub fn preview(code: &str) -> Result<ConnectInvite> {
    let invite = ConnectInvite::parse_at(code, now_ms().map_err(failure)?).map_err(failure)?;
    invite.require_service(SERVICE).map_err(
        |_| "This code is for a library account. Use Connect a library account instead.",
    )?;
    if invite.account_hint.is_some() || invite.authority_id != invite.endpoint_id {
        return Err("Invalid standalone device invitation.".into());
    }
    Ok(invite)
}
pub fn image(bytes: &[u8]) -> Result<String> {
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("Choose a QR image smaller than 8 MiB.".into());
    }
    let invite =
        mesh_connect::decode_qr_image_at(bytes, now_ms().map_err(failure)?).map_err(failure)?;
    preview(&invite.to_code().map_err(failure)?)?
        .to_code()
        .map_err(failure)
}
pub async fn page_exit() {
    RETIRED.with(|value| value.set(true));
    crate::web_peer_audio::cancel_pending();
    // Keep the exclusive storage/endpoint lease until every in-flight phase
    // has returned and closed its transport. No timed takeover of a live key.
    while BUSY.with(Cell::get) {
        n0_future::time::sleep(Duration::from_millis(25)).await;
    }
    if let Some(mut owner) = OWNER.with(|value| value.borrow_mut().take()) {
        owner.resources.retire().await;
        owner.protocols.shutdown().await;
        let _ = owner.retire().await;
        if let Some(host) = owner.host.take() {
            host.retire().await;
        }
    }
    release_vault();
}
