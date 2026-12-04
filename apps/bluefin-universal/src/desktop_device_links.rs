//! One desktop owner of standalone links. No account or library credentials enter it.
use crate::{
    desktop_device_vault::Vault,
    device_link_journal::{MAX_PEERS, Pending, Phase, hex},
    protocol::Result,
};
use mesh_connect::{
    ConnectInvite, Error,
    device_link::{ClaimAction, ClaimState, IssueState, Peer, SERVICE},
    native::{
        DeviceIdentity, RelayPolicy,
        device_link::{DeviceLinkHost, claim},
    },
};
use serde::Deserialize;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::sync::{mpsc, watch};

#[derive(Clone, Default)]
pub struct Snapshot {
    pub loaded: bool,
    pub busy: bool,
    pub peers: Vec<Peer>,
    pub pending: Option<(Phase, u64)>,
    pub invitation: Option<ConnectInvite>,
    pub waiting_for_receipt: bool,
    pub error: String,
    pub shared_songs: Vec<crate::desktop_peer_audio::SharedSong>,
    pub song_preview: Option<(bluefin_contract::owned_library::OwnedTrack, Peer)>,
    pub song_output: Option<Arc<crate::desktop_peer_audio::Output>>,
    pub protocols: crate::mesh_protocols::View,
}
pub enum Command {
    Issue { lifetime_seconds: u64 },
    Retire,
    Claim(String),
    Resume,
    ClearExpired,
    Forget([u8; 32]),
    ShareSong {
        path: std::path::PathBuf,
        peer: Peer,
    },
    PreviewSong(String),
    PlaySong,
    StopSong,
    RevokeSong(String),
    Protocols(crate::mesh_protocols::Command),
}
struct Shared {
    snapshot: Mutex<Snapshot>,
    busy: AtomicBool,
    cancel_audio: Arc<AtomicBool>,
    #[cfg(all(target_os = "linux", feature = "vega-device-links"))]
    closed: AtomicBool,
}
pub struct Controller {
    commands: mpsc::Sender<Command>,
    stop: watch::Sender<bool>,
    shared: Arc<Shared>,
}
impl Controller {
    pub fn start() -> Result<Self> {
        Self::start_with_directory(None)
    }

    #[cfg(all(target_os = "linux", feature = "vega-device-links"))]
    pub(crate) fn start_at(directory: std::path::PathBuf) -> Result<Self> {
        Self::start_with_directory(Some(directory))
    }

    fn start_with_directory(directory: Option<std::path::PathBuf>) -> Result<Self> {
        let runtime = crate::public_transport::runtime()?;
        let (commands, receiver) = mpsc::channel(4);
        let (stop, shutdown) = watch::channel(false);
        let shared = Arc::new(Shared {
            snapshot: Mutex::new(Snapshot::default()),
            busy: AtomicBool::new(true),
            cancel_audio: Arc::new(AtomicBool::new(false)),
            #[cfg(all(target_os = "linux", feature = "vega-device-links"))]
            closed: AtomicBool::new(false),
        });
        let owner = Arc::clone(&shared);
        runtime.spawn(async move {
            run(receiver, shutdown, Arc::clone(&owner), directory).await;
            // The vault held by run has dropped, after acknowledged
            // retirement. A panic is not an acknowledgement.
            #[cfg(all(target_os = "linux", feature = "vega-device-links"))]
            owner.closed.store(true, Ordering::Release);
        });
        Ok(Self {
            commands,
            stop,
            shared,
        })
    }
    #[cfg(all(target_os = "linux", feature = "vega-device-links"))]
    pub(crate) fn closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
    }

    pub(crate) fn request_shutdown(&self) {
        self.cancel_audio();
        let _ = self.stop.send(true);
    }

    pub fn cancel_audio(&self) {
        self.shared.cancel_audio.store(true, Ordering::Release);
    }
    pub fn snapshot(&self) -> Snapshot {
        let mut result = self
            .shared
            .snapshot
            .lock()
            .map(|v| v.clone())
            .unwrap_or_else(|_| Snapshot {
                error: "Device state is unavailable.".into(),
                ..Default::default()
            });
        result.busy = self.shared.busy.load(Ordering::Acquire);
        result
    }
    pub fn send(&self, command: Command) -> Result<()> {
        if self
            .shared
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("Another device operation is still finishing.".into());
        }
        if self.commands.try_send(command).is_err() {
            self.shared.busy.store(false, Ordering::Release);
            return Err("The device owner has closed.".into());
        }
        Ok(())
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        self.request_shutdown();
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    version: u16,
    enabled: bool,
    relays: Vec<String>,
}
fn policy() -> Result<Vec<String>> {
    // Private packaging supplies the same reviewed policy as the browser. A
    // public build can link directly on a LAN without any server or relay.
    let text = option_env!("BLUEFIN_MESH_POLICY_JSON")
        .unwrap_or(r#"{"version":1,"enabled":true,"relays":[]}"#);
    parse_policy(text)
}
fn parse_policy(text: &str) -> Result<Vec<String>> {
    if text.len() > 8192 {
        return Err("Device relay policy size limit.".into());
    }
    let value: Policy =
        serde_json::from_str(text).map_err(|_| "Invalid application relay policy.")?;
    if value.version != 1 || !value.enabled || value.relays.len() > 2 {
        return Err("Device linking is disabled by this application's relay policy.".into());
    }
    RelayPolicy::allowlist(value.relays.clone())
        .map_err(|_| "Invalid approved application relay.")?;
    Ok(value.relays)
}
/// Native NAS Connect requires an explicit internet-capable distribution policy.
/// QR routing hints never supply this authority. Public LAN device-link fixtures
/// keep their separate, explicit direct-only default above.
pub(crate) fn account_policy() -> Result<Vec<String>> {
    account_policy_from(option_env!("BLUEFIN_MESH_POLICY_JSON"))
}
fn account_policy_from(text: Option<&str>) -> Result<Vec<String>> {
    let value = text.ok_or(
        "This Bluefin build has no approved relay policy. Install a configured Bluefin build.",
    )?;
    let relays = parse_policy(value)?;
    if relays.is_empty() {
        return Err("This Bluefin build has no approved internet relay. Install a configured Bluefin build.".into());
    }
    Ok(relays)
}
pub fn now_ms() -> Result<u64> {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| "The system clock is unavailable.")?
        .as_millis()
        .try_into()
        .map_err(|_| "Invalid system clock.".into())
}
fn failure(error: Error) -> String {
    if matches!(error, Error::Expired) {
        "This device invitation expired. Ask for a fresh code.".into()
    } else {
        "The device link is not confirmed. Keep the saved request and resume when the other device is available.".into()
    }
}
pub fn preview(code: &str) -> Result<ConnectInvite> {
    if code.len() > 4096 {
        return Err("Connection code size limit.".into());
    }
    let invite = ConnectInvite::parse_at(code.trim(), now_ms()?).map_err(failure)?;
    invite
        .require_service(SERVICE)
        .map_err(|_| "This invitation is for a library account, not a device link.")?;
    if invite.account_hint.is_some() || invite.authority_id != invite.endpoint_id {
        return Err("Invalid standalone device invitation.".into());
    }
    Ok(invite)
}
pub fn image(bytes: &[u8]) -> Result<String> {
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("Choose a QR image smaller than 8 MiB.".into());
    }
    let invite = mesh_connect::decode_qr_image_at(bytes, now_ms()?).map_err(failure)?;
    preview(&invite.to_code().map_err(failure)?)?
        .to_code()
        .map_err(failure)
}
struct Owner {
    vault: Vault,
    staged_audio: bool,
    host: Option<DeviceLinkHost>,
    auto_resume: bool,
    resources: crate::desktop_peer_audio::Resources,
    protocols: crate::mesh_protocols::Manager,
}
impl Owner {
    fn open(directory: Option<std::path::PathBuf>) -> Result<Self> {
        let staged_audio = directory.is_some();
        let mut vault = match directory {
            Some(path) => Vault::open_at(path)?,
            None => Vault::open()?,
        };
        DeviceIdentity::from_seed(vault.profile.seed).map_err(failure)?;
        if vault.profile.issue.is_some() {
            let mut next = vault.profile.clone();
            next.issue = None;
            vault.commit(next)?;
        }
        Ok(Self {
            vault,
            staged_audio,
            host: None,
            auto_resume: false,
            resources: Default::default(),
            protocols: Default::default(),
        })
    }
    fn snapshot(&self) -> Result<Snapshot> {
        let mut result = Snapshot {
            loaded: true,
            peers: self.vault.profile.peers.clone(),
            shared_songs: self.resources.shared(),
            song_preview: self.resources.previewed(),
            song_output: self.resources.output(),
            protocols: self.protocols.snapshot(),
            pending: self
                .vault
                .profile
                .pending
                .as_ref()
                .map(|p| (p.phase, p.invitation.expires_at_unix_ms)),
            ..Default::default()
        };
        if let Some(host) = &self.host {
            let status = host.status().map_err(failure)?;
            if matches!(status.state, IssueState::Issued) {
                result.invitation = Some(host.invitation().clone());
            }
            result.waiting_for_receipt =
                !status.replaceable && !matches!(status.state, IssueState::Issued);
        }
        Ok(result)
    }
    async fn reconcile(&mut self) -> Result<()> {
        self.poll_protocols().await;
        self.resources.reconcile().await?;
        let Some(host) = self.host.as_ref() else {
            return Ok(());
        };
        let mut status = host.status().map_err(failure)?;
        if let Some(peer) = status.peer {
            host.seal(None).map_err(failure)?;
            let mut next = self.vault.profile.clone();
            let mut changed = !next.peers.contains(&peer);
            next.remember(peer)?;
            if let Some(address) = host.peer_address().map_err(failure)? {
                changed |=
                    next.remember_route(peer, address.relay_urls, address.direct_addresses)?;
            }
            if changed {
                self.vault.commit(next)?;
            }
            status = self
                .host
                .as_ref()
                .ok_or("The device listener has closed.")?
                .seal(Some(peer))
                .map_err(failure)?;
        }
        if status.replaceable {
            if let Some(host) = self.host.take() {
                host.retire().await;
            }
            let mut next = self.vault.profile.clone();
            next.issue = None;
            self.vault.commit(next)?;
        }
        Ok(())
    }
    async fn poll_protocols(&mut self) {
        match policy() {
            Ok(relays) => {
                self.protocols
                    .poll(&self.vault.profile, relays.clone())
                    .await;
                let admitted = self
                    .protocols
                    .snapshot()
                    .status
                    .map(|status| {
                        mesh_connect::native::mesh_lan::local_interface_routes(
                            &status.gossip_address.direct_addresses,
                        )
                    })
                    .unwrap_or_default();
                match self.protocols.poll_lan(&self.vault.profile, admitted).await {
                    Ok(Some(next)) => match self.vault.commit(next) {
                        Ok(()) => self.protocols.poll(&self.vault.profile, relays).await,
                        Err(error) => self.protocols.unavailable(error),
                    },
                    Ok(None) => (),
                    Err(error) => self.protocols.unavailable(error),
                }
            }
            Err(error) => self.protocols.unavailable(error),
        }
    }
    async fn issue(&mut self, bind: std::net::SocketAddr, lifetime_seconds: u64) -> Result<()> {
        mesh_connect::connect_window_seconds(Some(&lifetime_seconds.into())).map_err(failure)?;
        self.reconcile().await?;
        if self.host.is_some() {
            return Ok(());
        }
        if self.vault.profile.pending.is_some() {
            return Err("Resume the saved claim before creating another code.".into());
        }
        if self.vault.profile.peers.len() >= MAX_PEERS {
            return Err("Remove a linked device before adding another.".into());
        }
        let relays = policy()?;
        let identity = DeviceIdentity::from_seed(self.vault.profile.seed).map_err(failure)?;
        let mut next = self.vault.profile.clone();
        next.issue = Some(*uuid::Uuid::new_v4().as_bytes());
        self.vault.commit(next)?;
        match DeviceLinkHost::issue_with_lifetime(
            &identity,
            bind,
            relays,
            lifetime_seconds,
        )
        .await
        {
            Ok(host) => {
                self.host = Some(host);
                Ok(())
            }
            Err(error) => {
                let mut next = self.vault.profile.clone();
                next.issue = None;
                self.vault.commit(next)?;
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
        if self.host.is_some() || self.vault.profile.issue.is_some() {
            return Err(
                "Close this device's displayed code before using another device's code.".into(),
            );
        }
        let invite = preview(&code)?;
        let identity = DeviceIdentity::from_seed(self.vault.profile.seed).map_err(failure)?;
        if identity.listener_endpoint_id().map_err(failure)? == invite.endpoint_id {
            return Err("This is this device's own code. Use it on the other device.".into());
        }
        RelayPolicy::allowlist(policy()?)
            .map_err(failure)?
            .validate_server_address(&invite.server_address())
            .map_err(|_| "This code has no route allowed by this application's policy.")?;
        if let Some(saved) = &self.vault.profile.pending {
            if saved.invitation.to_code().map_err(failure)? != invite.to_code().map_err(failure)? {
                return Err("Resume the existing saved claim before scanning another code.".into());
            }
        } else {
            let mut next = self.vault.profile.clone();
            next.pending = Some(Pending {
                invitation: invite,
                request_id: *uuid::Uuid::new_v4().as_bytes(),
                phase: Phase::Preparing,
            });
            self.vault.commit(next)?;
        }
        self.auto_resume = true;
        self.advance().await
    }
    async fn advance(&mut self) -> Result<()> {
        let Some(pending) = self.vault.profile.pending.clone() else {
            self.auto_resume = false;
            return Ok(());
        };
        if pending.invitation.expires_at_unix_ms <= now_ms()? {
            if pending.phase == Phase::Acknowledging {
                let mut next = self.vault.profile.clone();
                next.pending = None;
                self.vault.commit(next)?;
                self.auto_resume = false;
                return Ok(());
            }
            return Err("The saved invitation expired. Clear it and scan a fresh code.".into());
        }
        let action = match pending.phase {
            Phase::Preparing => ClaimAction::Prepare,
            Phase::Confirming => ClaimAction::Confirm,
            Phase::Acknowledging => ClaimAction::Acknowledge,
        };
        let identity = DeviceIdentity::from_seed(self.vault.profile.seed).map_err(failure)?;
        let admitted_relays = policy()?;
        let (state, peer) = claim(
            &pending.invitation,
            &identity,
            RelayPolicy::allowlist(admitted_relays.clone()).map_err(failure)?,
            pending.request_id,
            action,
        )
        .await
        .map_err(failure)?;
        if peer != pending.peer() {
            return Err("The claimed device identity changed.".into());
        }
        let mut next = self.vault.profile.clone();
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
                next.remember_route(
                    peer,
                    pending
                        .invitation
                        .relay_urls
                        .iter()
                        .filter(|relay| admitted_relays.contains(relay))
                        .cloned()
                        .collect(),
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
        self.vault.commit(next)?;
        self.auto_resume = self.vault.profile.pending.is_some();
        Ok(())
    }
    async fn execute(&mut self, command: Command, cancel: Arc<AtomicBool>) -> Result<()> {
        match command {
            Command::Protocols(command) => {
                let result = match policy() {
                    Ok(relays) => {
                        self.protocols
                            .execute(command, &self.vault.profile, relays)
                            .await
                    }
                    Err(error) => Err(error),
                };
                match result {
                    Ok(Some(next)) => {
                        if let Err(error) = self.vault.commit(next) {
                            self.protocols.unavailable(error);
                            return Ok(());
                        }
                    }
                    Ok(None) => (),
                    Err(error) => {
                        self.protocols.unavailable(error);
                        return Ok(());
                    }
                }
                self.poll_protocols().await;
                Ok(())
            }
            Command::Issue { lifetime_seconds } => {
                self.issue(([0, 0, 0, 0], 0).into(), lifetime_seconds).await
            }
            Command::Retire => self.retire().await,
            Command::Claim(code) => self.begin(code).await,
            Command::Resume => {
                self.auto_resume = true;
                self.advance().await
            }
            Command::ClearExpired => {
                if self
                    .vault
                    .profile
                    .pending
                    .as_ref()
                    .ok_or("No saved claim exists.")?
                    .invitation
                    .expires_at_unix_ms
                    > now_ms()?
                {
                    return Err("The outcome is uncertain. Resume this claim or wait for its actual expiry.".into());
                }
                let mut next = self.vault.profile.clone();
                next.pending = None;
                self.vault.commit(next)?;
                self.auto_resume = false;
                Ok(())
            }
            Command::ShareSong { path, peer } => {
                if cancel.load(Ordering::Acquire) {
                    return Err("Audio preparation was canceled.".into());
                }
                self.resources
                    .share(
                        &self.vault.profile,
                        policy()?,
                        self.vault.audio_directory()?,
                        path,
                        peer,
                        cancel,
                        self.staged_audio,
                    )
                    .await
            }
            Command::PreviewSong(code) => self.resources.preview(&self.vault.profile, &code),
            Command::PlaySong => {
                if cancel.load(Ordering::Acquire) {
                    return Err("Audio preparation was canceled.".into());
                }
                self.resources
                    .play(&self.vault.profile, policy()?, &cancel)
                    .await
            }
            Command::RevokeSong(id) => self.resources.revoke(&id).await,
            Command::StopSong => self.resources.stop_playback().await,
            Command::Forget(id) => {
                if self.host.is_some() || self.vault.profile.pending.is_some() {
                    return Err("Finish the active device operation before removing a link.".into());
                }
                let mut next = self.vault.profile.clone();
                if !next.forget(id) {
                    return Err("The linked device was not found.".into());
                }
                self.protocols.forget(id).await?;
                self.resources.forget(id).await?;
                self.vault.commit(next)
            }
        }
    }
    async fn shutdown(&mut self) -> Result<()> {
        self.auto_resume = false;
        self.protocols.shutdown().await;
        let audio = self.resources.shutdown().await;
        let links = self.retire().await;
        if let Some(host) = self.host.take() {
            host.retire().await;
        }
        // Both shutdown paths acknowledge endpoint retirement before this
        // owner can drop its file lease. A timeout alone is never that proof.
        audio.and(links)
    }
}
fn publish(shared: &Shared, owner: &Owner, error: &str) {
    let snapshot = owner
        .snapshot()
        .map(|mut s| {
            s.error = error.into();
            s
        })
        .unwrap_or_else(|e| Snapshot {
            loaded: true,
            error: e,
            ..Default::default()
        });
    if let Ok(mut current) = shared.snapshot.lock() {
        *current = snapshot;
    }
}
async fn run(
    mut commands: mpsc::Receiver<Command>,
    mut stop: watch::Receiver<bool>,
    shared: Arc<Shared>,
    directory: Option<std::path::PathBuf>,
) {
    let mut owner = match Owner::open(directory) {
        Ok(owner) => owner,
        Err(error) => {
            if let Ok(mut value) = shared.snapshot.lock() {
                value.error = error;
            }
            shared.busy.store(false, Ordering::Release);
            return;
        }
    };
    let mut error = String::new();
    owner.poll_protocols().await;
    publish(&shared, &owner, &error);
    shared.busy.store(false, Ordering::Release);
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if *stop.borrow() {
            break;
        }
        let result = tokio::select! {biased;
            changed=stop.changed()=>{if changed.is_err() || *stop.borrow(){break;}continue;},
            command=commands.recv()=>{let Some(command)=command else{break;};shared.busy.store(true,Ordering::Release);let value=owner.execute(command,shared.cancel_audio.clone()).await;if value.is_ok(){error.clear();}value},
            _=ticker.tick()=>{
                // User commands own the busy flag before entering the queue.
                // A background reconciliation must never release that claim.
                if shared.busy.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).is_err(){continue;}
                match owner.reconcile().await {Ok(()) if owner.auto_resume=>owner.advance().await,other=>other}
            },
        };
        let result = if shared.cancel_audio.load(Ordering::Acquire) {
            match owner.resources.cancel_preparation().await {
                Ok(()) => {
                    shared.cancel_audio.store(false, Ordering::Release);
                    result
                }
                Err(error) => Err(error),
            }
        } else {
            result
        };
        if let Err(value) = result {
            owner.auto_resume = false;
            error = value;
        }
        publish(&shared, &owner, &error);
        shared.busy.store(false, Ordering::Release);
    }
    shared.busy.store(true, Ordering::Release);
    if let Err(error) = owner.shutdown().await {
        publish(&shared, &owner, &error);
    }
}
pub fn label(peer: &Peer) -> String {
    format!("Bluefin {}", &hex(&peer.endpoint_id)[..8])
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_nas_policy_requires_explicit_enabled_nonempty_approved_relays() {
        let approved = r#"{"version":1,"enabled":true,"relays":["https://relay.example/"]}"#;
        assert_eq!(
            super::account_policy_from(Some(approved)).unwrap(),
            ["https://relay.example/"]
        );
        for value in [
            None,
            Some(r#"{"version":1,"enabled":true,"relays":[]}"#),
            Some(r#"{"version":1,"enabled":false,"relays":["https://relay.example/"]}"#),
            Some(r#"{"version":1,"enabled":true,"relays":["http://relay.example/"]}"#),
            Some(
                r#"{"version":1,"enabled":true,"relays":["https://relay.example/"],"fromInvite":true}"#,
            ),
        ] {
            assert!(super::account_policy_from(value).is_err());
        }
    }

    use super::*;
    fn invitation() -> ConnectInvite {
        ConnectInvite {
            authority_id: [2; 32],
            authority_generation: 1,
            authority_epoch: [3; 32],
            endpoint_id: [2; 32],
            server_certificate_sha256: [4; 32],
            invitation_id: [5; 32],
            secret: [6; 32],
            expires_at_unix_ms: now_ms().unwrap() + 180000,
            service: SERVICE.into(),
            intent: mesh_connect::InviteIntent::Login,
            account_hint: None,
            relay_urls: vec![],
            direct_addresses: vec!["127.0.0.1:12345".parse().unwrap()],
        }
    }
    #[test]
    fn desktop_import_keeps_library_codes_and_transitive_authority_out() {
        let mut value = invitation();
        assert!(preview(&value.to_code().unwrap()).is_ok());
        value.service = "bluefin/connect/1".into();
        assert!(preview(&value.to_code().unwrap()).is_err());
        value.service = SERVICE.into();
        value.authority_id = [9; 32];
        assert!(preview(&value.to_code().unwrap()).is_err());
    }
    #[test]
    fn desktop_import_accepts_the_shared_branded_qr_without_account_state() {
        let value = invitation();
        let png = mesh_connect::qr_png(&value, &mesh_connect::QrTheme::bluefin_dark()).unwrap();
        assert_eq!(image(&png).unwrap(), value.to_code().unwrap());
        assert!(image(&vec![0; 8 * 1024 * 1024 + 1]).is_err());
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn desktop_shutdown_keeps_identity_lease_until_delayed_output_acknowledgement() {
        struct Fixture(std::path::PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let fixture = Fixture(std::env::temp_dir().join(format!(
            "bluefin-delayed-retirement-{}",
            uuid::Uuid::new_v4()
        )));
        let (resources, output, complete) =
            crate::desktop_peer_audio::Resources::pending_retirement_fixture();
        assert!(
            resources.output().is_none(),
            "a local probe is never exposed as received music"
        );
        let mut owner = Owner {
            staged_audio: false,
            vault: Vault::open_at(fixture.0.clone()).unwrap(),
            host: None,
            auto_resume: false,
            resources,
            protocols: Default::default(),
        };
        let mut closing = tokio::spawn(async move {
            let result = owner.shutdown().await;
            drop(owner);
            result
        });
        tokio::time::timeout(Duration::from_secs(2), async {
            while output.active() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("owner requested output stop");
        // Previously both bounded 12-second attempts could fail and still
        // release the real file lease while the endpoint worker was alive.
        assert!(
            tokio::time::timeout(Duration::from_secs(26), &mut closing)
                .await
                .is_err()
        );
        assert!(!output.stopped());
        assert!(output.cleanup_receipt().unwrap_err().contains("pending"));
        assert!(Vault::open_at(fixture.0.clone()).is_err());
        complete
            .send(Err("Controlled final drain failure".into()))
            .unwrap();
        let error = tokio::time::timeout(Duration::from_secs(2), closing)
            .await
            .expect("acknowledged owner can finish")
            .unwrap()
            .unwrap_err();
        assert_eq!(error, "Controlled final drain failure");
        assert!(output.stopped());
        let reopened =
            Vault::open_at(fixture.0.clone()).expect("lease releases only after acknowledgement");
        drop(reopened);
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn desktop_device_pair_saves_both_peers_and_resumes_the_same_claim_after_restart() {
        struct Fixture(std::path::PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let fixture = Fixture(
            std::env::temp_dir().join(format!("bluefin-desktop-pair-{}", uuid::Uuid::new_v4())),
        );
        let bind = ([127, 0, 0, 1], 0).into();
        let a = fixture.0.join("first");
        let b = fixture.0.join("second");
        tokio::time::timeout(Duration::from_secs(30), async {
            let mut sender = Owner {
                staged_audio: false,
                vault: Vault::open_at(a).unwrap(),
                host: None,
                auto_resume: false,
                resources: Default::default(),
                protocols: crate::mesh_protocols::Manager::with_bind(bind),
            };
            sender
                .issue(bind, mesh_connect::DEFAULT_CONNECT_WINDOW_SECONDS)
                .await
                .unwrap();
            let invitation = sender.host.as_ref().unwrap().invitation().clone();
            let mut receiver = Owner {
                staged_audio: false,
                vault: Vault::open_at(b.clone()).unwrap(),
                host: None,
                auto_resume: false,
                resources: Default::default(),
                protocols: crate::mesh_protocols::Manager::with_bind(bind),
            };
            receiver.begin(invitation.to_code().unwrap()).await.unwrap();
            let request = receiver.vault.profile.pending.as_ref().unwrap().request_id;
            assert_eq!(
                receiver.vault.profile.pending.as_ref().unwrap().phase,
                Phase::Confirming
            );
            assert!(receiver.vault.profile.peers.is_empty());
            drop(receiver);
            let mut receiver = Owner {
                staged_audio: false,
                vault: Vault::open_at(b).unwrap(),
                host: None,
                auto_resume: false,
                resources: Default::default(),
                protocols: crate::mesh_protocols::Manager::with_bind(bind),
            };
            assert_eq!(
                receiver.vault.profile.pending.as_ref().unwrap().request_id,
                request
            );
            receiver.advance().await.unwrap();
            assert!(receiver.vault.profile.peers.is_empty());
            sender.reconcile().await.unwrap();
            assert_eq!(sender.vault.profile.peers.len(), 1);
            assert!(sender.host.is_some());
            receiver.advance().await.unwrap();
            assert_eq!(receiver.vault.profile.peers.len(), 1);
            assert_eq!(
                receiver.vault.profile.pending.as_ref().unwrap().phase,
                Phase::Acknowledging
            );
            receiver.advance().await.unwrap();
            assert!(receiver.vault.profile.pending.is_none());
            sender.reconcile().await.unwrap();
            assert!(sender.host.is_none());
            assert!(sender.vault.profile.issue.is_none());
            assert_eq!(
                receiver.vault.profile.peers[0].endpoint_id,
                invitation.endpoint_id
            );
            receiver.shutdown().await.unwrap();
            sender.shutdown().await.unwrap();
        })
        .await
        .expect("bounded desktop link handshake");
    }
}
