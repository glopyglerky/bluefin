//! The installed instance owns its peer identity and durable enrollment receipts.
use crate::{ApiError, AppState, auth::RequireAdmin};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use bluefin_mesh_connect::{
    ConnectInvite, DEFAULT_CONNECT_WINDOW_SECONDS, Error, MAX_CONNECT_WINDOW_SECONDS,
    device_link::{ClaimAction, ClaimState, IssueState, Peer, SERVICE},
    device_link_journal::{
        MAX_BYTES, MAX_PEERS, NotificationGroup, PeerRoute, Pending, Phase, Profile,
    },
    mesh_protocols::{Command as ProtocolCommand, Manager, View as ProtocolView},
    native::{
        DeviceIdentity, RelayPolicy,
        device_link::{DeviceLinkHost, claim},
    },
};
use ferrofin_db::Database;
use serde::{Deserialize, Serialize};
use sqlx::Row as _;
use std::{
    net::SocketAddr,
    sync::{Arc, RwLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{Mutex, watch},
    time::Instant,
};

struct Owner {
    profile: Profile,
    revision: i64,
    host: Option<DeviceLinkHost>,
    next_attempt: Instant,
    error: Option<String>,
    protocols: Manager,
    attempt: Option<ClaimAttempt>,
}

struct ClaimAttempt {
    request: [u8; 16],
    phase: Phase,
    task: tokio::task::JoinHandle<bluefin_mesh_connect::Result<(ClaimState, Peer)>>,
}

impl Drop for ClaimAttempt {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// One durable standalone peer owner for the installed Bluefin instance.
pub struct Service {
    db: Database,
    identity: DeviceIdentity,
    endpoint: [u8; 32],
    bind: SocketAddr,
    relays: Vec<String>,
    policy: RelayPolicy,
    owner: Arc<Mutex<Owner>>,
    view: RwLock<Snapshot>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    peers: Vec<Peer>,
    pending: Option<Pending>,
    #[serde(default)]
    notification_groups: Vec<NotificationGroup>,
    #[serde(default)]
    mesh_paused: bool,
    #[serde(default)]
    peer_routes: Vec<PeerRoute>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    peers: Vec<Peer>,
    state: &'static str,
    code: Option<String>,
    expires_at_unix_ms: Option<u64>,
    error: Option<String>,
    can_cancel_pending: bool,
    pending_phase: Option<Phase>,
    issuing: bool,
    protocols: ProtocolView,
}

#[derive(Deserialize)]
#[serde(
    remote = "Self",
    tag = "action",
    rename_all = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Status,
    Issue {
        #[serde(rename = "lifetimeSeconds", default = "default_window")]
        lifetime_seconds: u64,
    },
    Claim {
        code: String,
    },
    Close,
    Resume,
    ClearExpired,
    CancelPending,
    Remove {
        endpoint: [u8; 32],
    },
    Protocols {
        command: ProtocolCommand,
    },
}

impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> serde::de::Visitor<'de> for Fields {
            type Value = (
                serde_json::Map<String, serde_json::Value>,
                Option<ProtocolCommand>,
            );
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a device control command")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut input: M,
            ) -> Result<Self::Value, M::Error> {
                let mut fields = serde_json::Map::new();
                let mut protocol = None;
                while let Some(key) = input.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(serde::de::Error::custom("Duplicate device command field."));
                    }
                    let value = if key == "command" {
                        // Decode directly so a nested duplicate field cannot
                        // disappear through serde_json::Value's map handling.
                        protocol = Some(input.next_value::<ProtocolCommand>()?);
                        serde_json::Value::Null
                    } else {
                        input.next_value::<serde_json::Value>()?
                    };
                    fields.insert(key, value);
                }
                Ok((fields, protocol))
            }
        }
        let (fields, protocol) = deserializer.deserialize_map(Fields)?;
        let allowed: &[&str] = match fields.get("action").and_then(serde_json::Value::as_str) {
            Some("status" | "close" | "resume" | "clearExpired" | "cancelPending") => &[],
            Some("issue") => &["lifetimeSeconds"],
            Some("claim") => &["code"],
            Some("remove") => &["endpoint"],
            Some("protocols") => &["command"],
            _ => return Err(serde::de::Error::custom("Unknown device command.")),
        };
        if fields
            .keys()
            .any(|key| key != "action" && !allowed.contains(&key.as_str()))
        {
            return Err(serde::de::Error::custom("Unknown device command field."));
        }
        if fields.get("action").and_then(serde_json::Value::as_str) == Some("protocols") {
            return Ok(Self::Protocols {
                command: protocol.ok_or_else(|| serde::de::Error::missing_field("command"))?,
            });
        }
        Command::deserialize(serde_json::Value::Object(fields)).map_err(serde::de::Error::custom)
    }
}

const fn default_window() -> u64 {
    DEFAULT_CONNECT_WINDOW_SECONDS
}

fn unavailable() -> ApiError {
    ApiError::ServiceUnavailable("Bluefin device links are unavailable.".into())
}

fn storage(_: impl std::fmt::Display) -> ApiError {
    ApiError::ServiceUnavailable("Bluefin could not save or restore its device links.".into())
}

fn network(error: Error) -> ApiError {
    match error {
        Error::Expired => ApiError::BadRequest("The device code expired.".into()),
        Error::Authentication | Error::InvalidIdentity => {
            ApiError::Forbidden("The other Bluefin identity could not be verified.".into())
        }
        Error::InvalidCode | Error::Checksum | Error::InvalidFields | Error::ServiceMismatch => {
            ApiError::BadRequest("Enter a valid Bluefin device code.".into())
        }
        Error::RelayNotAllowed => {
            ApiError::BadRequest("This code has no approved network route.".into())
        }
        _ => ApiError::ServiceUnavailable(
            "Bluefin could not reach the other device. The link can resume.".into(),
        ),
    }
}

fn now_ms() -> Result<u64, ApiError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(storage)?
        .as_millis()
        .try_into()
        .map_err(storage)
}

fn new_request() -> [u8; 16] {
    *uuid::Uuid::new_v4().as_bytes()
}

impl Service {
    /// Restore the exact protected peer identity and compare-and-swap journal.
    pub async fn open(
        db: Database,
        identity: DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
    ) -> Result<Arc<Self>, ApiError> {
        let endpoint = identity.listener_endpoint_id().map_err(network)?;
        let policy = RelayPolicy::allowlist(relays.iter().cloned()).map_err(network)?;
        sqlx::query(
            "INSERT OR IGNORE INTO BluefinDeviceLinkState(Id,Endpoint,Revision,Peers) VALUES(1,?,0,?)",
        )
        .bind(endpoint.as_slice())
        .bind(r#"{"peers":[],"pending":null}"#)
        .execute(db.writer()).await.map_err(storage)?;
        let row =
            sqlx::query("SELECT Endpoint,Revision,Peers FROM BluefinDeviceLinkState WHERE Id=1")
                .fetch_one(db.pool())
                .await
                .map_err(storage)?;
        let saved_endpoint: Vec<u8> = row.try_get("Endpoint").map_err(storage)?;
        if saved_endpoint != endpoint {
            return Err(ApiError::Conflict(
                "The saved Bluefin peer identity belongs to another installation.".into(),
            ));
        }
        let encoded: String = row.try_get("Peers").map_err(storage)?;
        if encoded.len() > MAX_BYTES {
            return Err(unavailable());
        }
        let saved: Saved = serde_json::from_str(&encoded).map_err(storage)?;
        let mut profile = Profile::new(*identity.export_seed());
        profile.peers = saved.peers;
        profile.pending = saved.pending;
        profile.notification_groups = saved.notification_groups;
        profile.mesh_paused = saved.mesh_paused;
        profile.peer_routes = saved.peer_routes;
        profile.validate().map_err(storage)?;
        let owner = Owner {
            profile,
            revision: row.try_get("Revision").map_err(storage)?,
            host: None,
            next_attempt: Instant::now(),
            error: None,
            protocols: Manager::with_bind(bind),
            attempt: None,
        };
        let view = Self::snapshot(&owner)?;
        Ok(Arc::new(Self {
            db,
            identity,
            endpoint,
            bind,
            relays,
            policy,
            owner: Arc::new(Mutex::new(owner)),
            view: RwLock::new(view),
        }))
    }

    async fn save(&self, owner: &mut Owner, profile: Profile) -> Result<(), ApiError> {
        profile.validate().map_err(storage)?;
        let serialized = serde_json::to_string(&Saved {
            peers: profile.peers.clone(),
            pending: profile.pending.clone(),
            notification_groups: profile.notification_groups.clone(),
            mesh_paused: profile.mesh_paused,
            peer_routes: profile.peer_routes.clone(),
        })
        .map_err(storage)?;
        if serialized.len() > MAX_BYTES {
            return Err(unavailable());
        }
        let revision = owner.revision.checked_add(1).ok_or_else(unavailable)?;
        let changed = sqlx::query(
            "UPDATE BluefinDeviceLinkState SET Revision=?,Peers=? WHERE Id=1 AND Endpoint=? AND Revision=?",
        ).bind(revision).bind(serialized).bind(self.endpoint.as_slice()).bind(owner.revision)
            .execute(self.db.writer()).await.map_err(storage)?;
        if changed.rows_affected() != 1 {
            return Err(ApiError::Conflict(
                "The device-link journal changed. Reload Bluefin before continuing.".into(),
            ));
        }
        owner.revision = revision;
        owner.profile = profile;
        Ok(())
    }

    async fn reconcile(&self, owner: &mut Owner) -> Result<(), ApiError> {
        let Some(host) = owner.host.as_ref() else {
            return Ok(());
        };
        let mut status = host.status().map_err(network)?;
        if let Some(peer) = status.peer {
            let address = host.peer_address().map_err(network)?;
            host.seal(None).map_err(network)?;
            let mut next = owner.profile.clone();
            let mut changed = !next.peers.contains(&peer);
            next.remember(peer).map_err(ApiError::Conflict)?;
            if let Some(address) = address {
                changed |= next
                    .remember_route(peer, address.relay_urls, address.direct_addresses)
                    .map_err(ApiError::Conflict)?;
            }
            if changed {
                self.save(owner, next).await?;
            }
            status = owner
                .host
                .as_ref()
                .ok_or_else(unavailable)?
                .seal(Some(peer))
                .map_err(network)?;
        }
        if status.replaceable
            && let Some(host) = owner.host.take()
        {
            host.retire().await;
        }
        Ok(())
    }

    async fn advance(&self, owner: &mut Owner) -> Result<(), ApiError> {
        let Some(pending) = owner.profile.pending.clone() else {
            owner.attempt.take();
            return Ok(());
        };
        let mut next = owner.profile.clone();
        if pending.invitation.expires_at_unix_ms <= now_ms()? {
            owner.attempt.take();
            if pending.phase == Phase::Acknowledging {
                next.pending = None;
                self.save(owner, next).await?;
            }
            return Ok(());
        }
        if owner.attempt.is_none() {
            if Instant::now() < owner.next_attempt {
                return Ok(());
            }
            let action = match pending.phase {
                Phase::Preparing => ClaimAction::Prepare,
                Phase::Confirming => ClaimAction::Confirm,
                Phase::Acknowledging => ClaimAction::Acknowledge,
            };
            let identity = self.identity.clone();
            let policy = self.policy.clone();
            owner.attempt = Some(ClaimAttempt {
                request: pending.request_id,
                phase: pending.phase,
                task: tokio::spawn(async move {
                    claim(
                        &pending.invitation,
                        &identity,
                        policy,
                        pending.request_id,
                        action,
                    )
                    .await
                }),
            });
            return Ok(());
        }
        if !owner
            .attempt
            .as_ref()
            .is_some_and(|attempt| attempt.task.is_finished())
        {
            return Ok(());
        }
        let mut attempt = owner.attempt.take().ok_or_else(unavailable)?;
        let result = (&mut attempt.task).await.map_err(|_| unavailable())?;
        // Only the exact saved request and phase may consume its reply. A
        // cancelled Prepare cannot complete a newly entered invitation.
        if attempt.request != pending.request_id || attempt.phase != pending.phase {
            return Ok(());
        }
        owner.next_attempt = Instant::now() + Duration::from_secs(3);
        let (state, peer) = result.map_err(network)?;
        if peer != pending.peer() {
            return Err(network(Error::Authentication));
        }
        match (pending.phase, state) {
            (Phase::Preparing, ClaimState::Prepared) => {
                next.pending.as_mut().ok_or_else(unavailable)?.phase = Phase::Confirming;
            }
            (Phase::Confirming, ClaimState::Pending)
            | (Phase::Acknowledging, ClaimState::Pending) => {
                return Ok(());
            }
            (Phase::Confirming, ClaimState::Confirmed) => {
                next.remember(peer).map_err(ApiError::Conflict)?;
                let hints = pending
                    .invitation
                    .relay_urls
                    .iter()
                    .filter(|relay| self.relays.contains(relay))
                    .cloned()
                    .collect();
                next.remember_route(peer, hints, pending.invitation.direct_addresses.clone())
                    .map_err(ApiError::Conflict)?;
                next.pending.as_mut().ok_or_else(unavailable)?.phase = Phase::Acknowledging;
            }
            (Phase::Acknowledging, ClaimState::Confirmed) => next.pending = None,
            _ => return Err(network(Error::InvalidMessage)),
        }
        self.save(owner, next).await?;
        owner.error = None;
        Ok(())
    }

    /// Reconcile the owner until shutdown, then join its independent resources.
    pub async fn run(&self, mut finish: watch::Receiver<bool>) {
        let mut timer = tokio::time::interval(Duration::from_secs(1));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while !*finish.borrow() {
            tokio::select! {
                changed = finish.changed() => {
                    if changed.is_err() { break; }
                }
                _ = timer.tick() => {
                    if let Ok(mut owner) = self.owner.try_lock() {
                        let result = async {
                            self.reconcile(&mut owner).await?;
                            if owner.profile.pending.is_some() {
                                self.advance(&mut owner).await?;
                            }
                            Ok::<_, ApiError>(())
                        };
                        let result = tokio::select! {
                            result = result => result,
                            _ = finish.changed() => break,
                        };
                        match result {
                            Ok(()) => {
                                if owner.profile.pending.is_none() {
                                    owner.error = None;
                                }
                            }
                            Err(error) => owner.error = Some(error.to_string()),
                        }
                        // Protocol reconciliation is independent of a pairing
                        // retry. A failed link must not stop unrelated peers.
                        self.poll_protocols(&mut owner).await;
                        let _ = self.publish(&owner);
                    }
                }
            }
        }
        let mut owner = self.owner.lock().await;
        if let Some(mut attempt) = owner.attempt.take() {
            attempt.task.abort();
            let _ = (&mut attempt.task).await;
        }
        owner.protocols.shutdown().await;
        if let Some(host) = owner.host.take() {
            host.retire().await;
        }
    }

    fn publish(&self, owner: &Owner) -> Result<Snapshot, ApiError> {
        let view = Self::snapshot(owner)?;
        *self.view.write().map_err(|_| unavailable())? = view.clone();
        Ok(view)
    }

    fn current_view(&self) -> Result<Snapshot, ApiError> {
        Ok(self.view.read().map_err(|_| unavailable())?.clone())
    }

    fn snapshot(owner: &Owner) -> Result<Snapshot, ApiError> {
        let mut view = Snapshot {
            peers: owner.profile.peers.clone(),
            state: if owner.profile.peers.is_empty() {
                "unlinked"
            } else {
                "linked"
            },
            code: None,
            expires_at_unix_ms: None,
            error: owner.error.clone(),
            can_cancel_pending: false,
            pending_phase: owner.profile.pending.as_ref().map(|pending| pending.phase),
            issuing: owner.host.is_some(),
            protocols: owner.protocols.snapshot(),
        };
        if let Some(pending) = &owner.profile.pending {
            view.can_cancel_pending = pending.phase == Phase::Preparing;
            view.expires_at_unix_ms = Some(pending.invitation.expires_at_unix_ms);
            view.state = if pending.invitation.expires_at_unix_ms <= now_ms()? {
                "expired"
            } else if owner.error.is_some() {
                "reconnecting"
            } else {
                "linking"
            };
        } else if let Some(host) = &owner.host {
            view.state = "linking";
            if matches!(host.status().map_err(network)?.state, IssueState::Issued) {
                view.code = Some(host.invitation().to_code().map_err(network)?);
                view.expires_at_unix_ms = Some(host.invitation().expires_at_unix_ms);
                view.state = "waiting";
            }
        }
        Ok(view)
    }

    async fn execute(&self, owner: &mut Owner, command: Command) -> Result<(), ApiError> {
        if !matches!(&command, Command::Protocols { .. }) {
            self.reconcile(owner).await?;
        }
        match command {
            Command::Status => (),
            Command::Issue { lifetime_seconds } => {
                if !(30..=MAX_CONNECT_WINDOW_SECONDS).contains(&lifetime_seconds) {
                    return Err(network(Error::InvalidFields));
                }
                if owner.profile.pending.is_some() || owner.profile.peers.len() >= MAX_PEERS {
                    return Err(ApiError::Conflict(
                        "Finish the pending link or remove an old peer first.".into(),
                    ));
                }
                if owner.host.is_none() {
                    owner.host = Some(
                        DeviceLinkHost::issue_with_lifetime(
                            &self.identity,
                            self.bind,
                            self.relays.clone(),
                            lifetime_seconds,
                        )
                        .await
                        .map_err(network)?,
                    );
                }
            }
            Command::Claim { code } => {
                let invite = ConnectInvite::parse_at(code.trim(), now_ms()?).map_err(network)?;
                invite.require_service(SERVICE).map_err(network)?;
                if invite.endpoint_id == self.endpoint
                    || invite.account_hint.is_some()
                    || invite.authority_id != invite.endpoint_id
                {
                    return Err(network(Error::InvalidFields));
                }
                self.policy
                    .validate_server_address(&invite.server_address())
                    .map_err(network)?;
                if let Some(saved) = &owner.profile.pending {
                    if saved.invitation.to_code().map_err(network)?
                        != invite.to_code().map_err(network)?
                    {
                        return Err(ApiError::Conflict(
                            "Finish the saved link before entering another code.".into(),
                        ));
                    }
                    owner.next_attempt = Instant::now();
                    return Ok(());
                }
                if owner.profile.peers.len() >= MAX_PEERS {
                    return Err(ApiError::Conflict(
                        "Remove an old peer before linking another device.".into(),
                    ));
                }
                if let Some(host) = &owner.host {
                    host.seal(None).map_err(network)?;
                    self.reconcile(owner).await?;
                    if owner.host.is_some() {
                        return Err(ApiError::Conflict(
                            "The other device is still finishing this link.".into(),
                        ));
                    }
                }
                let mut next = owner.profile.clone();
                next.pending = Some(Pending {
                    invitation: invite,
                    request_id: new_request(),
                    phase: Phase::Preparing,
                });
                self.save(owner, next).await?;
                owner.next_attempt = Instant::now();
            }
            Command::Close => {
                if let Some(host) = &owner.host {
                    host.seal(None).map_err(network)?;
                    self.reconcile(owner).await?;
                }
            }
            Command::Resume => owner.next_attempt = Instant::now(),
            cancel @ (Command::ClearExpired | Command::CancelPending) => {
                let pending = owner.profile.pending.as_ref().ok_or_else(unavailable)?;
                // Prepare never sends a confirmation. A lost Prepare reply can
                // leave a temporary reservation, but cannot save a link.
                let before_confirmation =
                    matches!(cancel, Command::CancelPending) && pending.phase == Phase::Preparing;
                if !before_confirmation && pending.invitation.expires_at_unix_ms > now_ms()? {
                    return Err(ApiError::Conflict(
                        "Resume the saved link or wait until its code expires.".into(),
                    ));
                }
                let mut next = owner.profile.clone();
                next.pending = None;
                owner.attempt.take();
                self.save(owner, next).await?;
                owner.error = None;
            }
            Command::Remove { endpoint } => {
                if owner.host.is_some() || owner.profile.pending.is_some() {
                    return Err(ApiError::Conflict(
                        "Finish the current device link first.".into(),
                    ));
                }
                let mut next = owner.profile.clone();
                // Revoke live grants before the durable forget. Manager keeps
                // this peer blocked if the compare-and-swap cannot commit.
                owner
                    .protocols
                    .forget(endpoint)
                    .await
                    .map_err(ApiError::Conflict)?;
                next.forget(endpoint);
                self.save(owner, next).await?;
            }
            Command::Protocols { command } => {
                if let Some(next) = owner
                    .protocols
                    .execute(command, &owner.profile, self.relays.clone())
                    .await
                    .map_err(ApiError::BadRequest)?
                {
                    self.save(owner, next).await?;
                }
            }
        }
        self.poll_protocols(owner).await;
        Ok(())
    }

    async fn poll_protocols(&self, owner: &mut Owner) {
        owner
            .protocols
            .poll(&owner.profile, self.relays.clone())
            .await;
    }

    /// Actual standalone endpoint routes for the server network owner's
    /// interface selector. No account or invitation fields are returned.
    pub fn direct_addresses(&self) -> Vec<SocketAddr> {
        self.view
            .read()
            .ok()
            .and_then(|view| {
                view.protocols
                    .status
                    .as_ref()
                    .map(|status| status.gossip_address.direct_addresses.clone())
            })
            .unwrap_or_default()
    }

    /// Maintain native LAN hints using only interfaces admitted by the server
    /// network owner. An empty list retires discovery without pausing the mesh.
    pub async fn maintain_lan(&self, admitted: Vec<SocketAddr>) -> Result<(), ApiError> {
        let Ok(mut owner) = self.owner.try_lock() else {
            return Ok(());
        };
        let next = {
            let Owner {
                profile, protocols, ..
            } = &mut *owner;
            protocols
                .poll_lan(profile, admitted)
                .await
                .map_err(ApiError::ServiceUnavailable)?
        };
        if let Some(next) = next {
            self.save(&mut owner, next).await?;
            self.poll_protocols(&mut owner).await;
        }
        self.publish(&owner)?;
        Ok(())
    }
}

fn reply(body: Snapshot) -> Response {
    (
        [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))],
        Json(body),
    )
        .into_response()
}

async fn status(
    State(state): State<AppState>,
    RequireAdmin(_): RequireAdmin,
) -> Result<Response, ApiError> {
    let service = state.device_links().ok_or_else(unavailable)?;
    Ok(reply(service.current_view()?))
}

async fn operate(service: Arc<Service>, command: Command) -> Result<Snapshot, ApiError> {
    if matches!(command, Command::Status) {
        return service.current_view();
    }
    let mut owner = service.owner.clone().try_lock_owned().map_err(|_| {
        ApiError::Conflict("Bluefin is still finishing the current operation.".into())
    })?;
    // Closing the caller must not interrupt the journal commit.
    tokio::spawn(async move {
        let outcome = service.execute(&mut owner, command).await;
        let view = service.publish(&owner);
        outcome?;
        view
    })
    .await
    .map_err(|_| unavailable())?
}

async fn dispatch(state: AppState, command: Command) -> Result<Response, ApiError> {
    let service = state.device_links().ok_or_else(unavailable)?.clone();
    Ok(reply(operate(service, command).await?))
}

async fn update(
    State(state): State<AppState>,
    RequireAdmin(_): RequireAdmin,
    Json(command): Json<Command>,
) -> Result<Response, ApiError> {
    dispatch(state, command).await
}

async fn scan(
    State(state): State<AppState>,
    RequireAdmin(_): RequireAdmin,
    body: Bytes,
) -> Result<Response, ApiError> {
    if body.is_empty() || body.len() > 8 * 1024 * 1024 {
        return Err(ApiError::BadRequest(
            "Choose a QR image smaller than 8 MiB.".into(),
        ));
    }
    let now = now_ms()?;
    let image =
        tokio::task::spawn_blocking(move || bluefin_mesh_connect::decode_qr_image_at(&body, now))
            .await
            .map_err(|_| unavailable())?
            .map_err(|_| {
                ApiError::BadRequest("No readable Bluefin device QR code was found.".into())
            })?;
    dispatch(
        state,
        Command::Claim {
            code: image.to_code().map_err(network)?,
        },
    )
    .await
}

#[derive(Deserialize)]
struct CodeImage {
    #[serde(default)]
    light: bool,
}

async fn code_image(
    State(state): State<AppState>,
    RequireAdmin(_): RequireAdmin,
    Query(theme): Query<CodeImage>,
) -> Result<Response, ApiError> {
    let service = state.device_links().ok_or_else(unavailable)?;
    let code = service
        .current_view()?
        .code
        .ok_or_else(|| ApiError::NotFound("There is no active device code.".into()))?;
    let image = tokio::task::spawn_blocking(move || {
        let theme = if theme.light {
            bluefin_mesh_connect::QrTheme::bluefin_light()
        } else {
            bluefin_mesh_connect::QrTheme::bluefin_dark()
        };
        bluefin_mesh_connect::qr_png_for_text(&format!("bluefin://connect/{code}"), &theme)
    })
    .await
    .map_err(|_| unavailable())?
    .map_err(network)?;
    Ok((
        [
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
        ],
        image,
    )
        .into_response())
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/Bluefin/Connect/Devices",
            get(status).post(update).layer(DefaultBodyLimit::max(
                bluefin_mesh_connect::protocol::DEVICE_CONTROL_MAX_BYTES,
            )),
        )
        .route("/Bluefin/Connect/Devices/Code.png", get(code_image))
        .route(
            "/Bluefin/Connect/Devices/Scan",
            post(scan).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
}

#[cfg(unix)]
#[path = "bluefin_device_links_local.rs"]
mod local;
#[cfg(unix)]
pub use local::LocalControl;

#[cfg(test)]
#[path = "bluefin_device_links_mesh_tests.rs"]
mod mesh_tests;

#[cfg(test)]
mod tests {
    use super::*;

    async fn database() -> Database {
        let db = Database::connect_in_memory().await.unwrap();
        db.run_migrations().await.unwrap();
        db
    }

    async fn peer(db: Database, seed: u8) -> Arc<Service> {
        Service::open(
            db,
            DeviceIdentity::from_seed([seed; 32]).unwrap(),
            ([127, 0, 0, 1], 0).into(),
            Vec::new(),
        )
        .await
        .unwrap()
    }

    async fn command(service: &Service, command: Command) -> Snapshot {
        let mut owner = service.owner.lock().await;
        service.execute(&mut owner, command).await.unwrap();
        service.publish(&owner).unwrap()
    }

    async fn wait_link(left: &Service, right: &Service) {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if [left, right]
                    .iter()
                    .all(|service| service.current_view().unwrap().state == "linked")
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("both Bluefin installations must commit and acknowledge the same link");
    }

    #[tokio::test]
    async fn the_installed_peer_issues_receives_and_preserves_links_across_restart() {
        let owner_db = database().await;
        let installed = peer(owner_db.clone(), 51).await;
        let mobile = peer(database().await, 52).await;
        let tv = peer(database().await, 53).await;
        let (stop, signal) = watch::channel(false);
        let start = |service: Arc<Service>| {
            let signal = signal.clone();
            tokio::spawn(async move { service.run(signal).await })
        };
        let installed_worker = start(installed.clone());
        let mobile_worker = start(mobile.clone());
        let tv_worker = start(tv.clone());

        let invite = command(
            &mobile,
            Command::Issue {
                lifetime_seconds: 7_200,
            },
        )
        .await;
        assert_eq!(invite.state, "waiting");
        assert!(invite.expires_at_unix_ms.unwrap() > now_ms().unwrap() + 7_190_000);
        command(
            &installed,
            Command::Claim {
                code: invite.code.unwrap(),
            },
        )
        .await;
        wait_link(&installed, &mobile).await;

        let invite = command(
            &installed,
            Command::Issue {
                lifetime_seconds: 1_800,
            },
        )
        .await;
        command(
            &tv,
            Command::Claim {
                code: invite.code.unwrap(),
            },
        )
        .await;
        wait_link(&installed, &tv).await;
        assert_eq!(installed.current_view().unwrap().peers.len(), 2);
        assert_eq!(installed.owner.lock().await.profile.peer_routes.len(), 2);

        stop.send_replace(true);
        for worker in [installed_worker, mobile_worker, tv_worker] {
            worker.await.unwrap();
        }
        drop(installed);
        let restarted = peer(owner_db.clone(), 51).await;
        assert_eq!(restarted.current_view().unwrap().peers.len(), 2);
        assert_eq!(restarted.owner.lock().await.profile.peer_routes.len(), 2);
        let outcome = Service::open(
            owner_db,
            DeviceIdentity::from_seed([54; 32]).unwrap(),
            ([127, 0, 0, 1], 0).into(),
            vec![],
        )
        .await;
        assert!(matches!(outcome, Err(ApiError::Conflict(_))));

        let peers = command(
            &restarted,
            Command::Remove {
                endpoint: mobile.endpoint,
            },
        )
        .await
        .peers;
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].endpoint_id, tv.endpoint);
    }

    #[tokio::test]
    async fn cancel_pending_releases_only_unconfirmed_work_and_survives_restart() {
        let db = database().await;
        let receiver = peer(db.clone(), 94).await;
        let issuer = peer(database().await, 95).await;
        let code = command(
            &issuer,
            Command::Issue {
                lifetime_seconds: 300,
            },
        )
        .await
        .code
        .unwrap();

        let preparing = command(&receiver, Command::Claim { code: code.clone() }).await;
        assert!(preparing.can_cancel_pending);
        command(&receiver, Command::CancelPending).await;
        assert!(receiver.owner.lock().await.profile.pending.is_none());
        assert!(receiver.current_view().unwrap().peers.is_empty());

        command(&receiver, Command::Claim { code }).await;
        {
            let mut owner = receiver.owner.lock().await;
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    receiver.advance(&mut owner).await.unwrap();
                    if owner.profile.pending.as_ref().unwrap().phase == Phase::Confirming {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("the owned Prepare attempt must finish before checking confirmation custody");
            assert_eq!(
                owner.profile.pending.as_ref().unwrap().phase,
                Phase::Confirming
            );
            let revision = owner.revision;
            assert!(matches!(
                receiver.execute(&mut owner, Command::CancelPending).await,
                Err(ApiError::Conflict(_))
            ));
            assert_eq!(owner.revision, revision);
            assert!(!receiver.publish(&owner).unwrap().can_cancel_pending);
        }
        drop(receiver);
        let restarted = peer(db, 94).await;
        {
            let mut owner = restarted.owner.lock().await;
            assert_eq!(
                owner.profile.pending.as_ref().unwrap().phase,
                Phase::Confirming
            );
            assert!(matches!(
                restarted.execute(&mut owner, Command::CancelPending).await,
                Err(ApiError::Conflict(_))
            ));
            assert!(owner.profile.peers.is_empty());
        }
        let host = issuer.owner.lock().await.host.take().unwrap();
        host.retire().await;
    }
}
