//! Bounded PQ transport for receiver-bound approvals, separate from account and peer endpoints.
use super::{DeviceIdentity, PqcConnection, PqcEndpoint, RelayPolicy};
use crate::approval_return::{Action, Claim, Enrollment, MAX_CONNECTIONS};
pub use crate::approval_return::{Delivery, DeliveryState, Receipt, ReceiveState, SERVICE, Status};
use crate::{ConnectInvite, DeviceApprovalRequest, Error, InviteIntent, Result};
use hkdf::Hkdf;
#[cfg(target_arch = "wasm32")]
use n0_future::{
    task::{JoinHandle, JoinSet, spawn},
    time::{Instant, SystemTime, sleep, sleep_until, timeout},
};
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{net::SocketAddr, time::SystemTime};
use subtle::ConstantTimeEq;
#[cfg(not(target_arch = "wasm32"))]
use tokio::{
    task::{JoinHandle, JoinSet, spawn},
    time::{Instant, sleep, sleep_until, timeout},
};
use zeroize::Zeroizing;

struct Authority {
    request: DeviceApprovalRequest,
    deadline: Instant,
    enrollment: Mutex<Enrollment>,
}

/// One bounded return listener. Its identity is derived from the installation key
/// with a separate purpose and per-request nonce; account endpoints are untouched.
pub struct ApprovalReturnHost {
    authority: Arc<Authority>,
    endpoint: PqcEndpoint,
    worker: JoinHandle<()>,
}

impl ApprovalReturnHost {
    /// Open a new bounded listener without replacing the installation key.
    ///
    /// # Errors
    /// Rejects invalid identity/nonce/label, unavailable routes, or oversized requests.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn prepare(
        installation: &DeviceIdentity,
        label: String,
        nonce: [u8; 32],
        bind: SocketAddr,
        relays: Vec<String>,
    ) -> Result<Self> {
        Self::prepare_with_lifetime(
            installation,
            label,
            nonce,
            bind,
            relays,
            crate::DEFAULT_CONNECT_WINDOW_SECONDS,
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn prepare_with_lifetime(
        installation: &DeviceIdentity,
        label: String,
        nonce: [u8; 32],
        bind: SocketAddr,
        relays: Vec<String>,
        lifetime_seconds: u64,
    ) -> Result<Self> {
        if !(30..=crate::MAX_CONNECT_WINDOW_SECONDS).contains(&lifetime_seconds) {
            return Err(Error::InvalidFields);
        }
        let identity = receiver_identity(installation, nonce)?;
        let endpoint = PqcEndpoint::bind_server(&identity, bind, relays, SERVICE).await?;
        Self::prepare_endpoint(installation, label, endpoint, lifetime_seconds).await
    }

    /// Open a browser return listener under its existing relay allowlist.
    ///
    /// # Errors
    /// Rejects invalid identity/nonce/label, unavailable routes, or oversized requests.
    #[cfg(target_arch = "wasm32")]
    pub async fn prepare(
        installation: &DeviceIdentity,
        label: String,
        nonce: [u8; 32],
        relays: Vec<String>,
    ) -> Result<Self> {
        let identity = receiver_identity(installation, nonce)?;
        let endpoint = PqcEndpoint::device_server(&identity, relays, SERVICE).await?;
        Self::prepare_endpoint(
            installation,
            label,
            endpoint,
            crate::DEFAULT_CONNECT_WINDOW_SECONDS,
        )
        .await
    }

    async fn prepare_endpoint(
        installation: &DeviceIdentity,
        label: String,
        endpoint: PqcEndpoint,
        lifetime_seconds: u64,
    ) -> Result<Self> {
        let result = async {
            let address = endpoint.ready_peer_address().await?;
            let request = DeviceApprovalRequest::new_with_lifetime(
                Sha256::digest(installation.public_key()).into(),
                label,
                now_ms()?,
                lifetime_seconds,
            )?;
            let invitation = ConnectInvite {
                authority_id: address.endpoint_id,
                authority_generation: 1,
                authority_epoch: random()?,
                endpoint_id: address.endpoint_id,
                server_certificate_sha256: address.server_certificate_sha256,
                invitation_id: random()?,
                secret: random()?,
                expires_at_unix_ms: request.expires_at_unix_ms,
                service: SERVICE.into(),
                intent: InviteIntent::Login,
                account_hint: None,
                relay_urls: address.relay_urls,
                direct_addresses: address.direct_addresses,
            };
            request.with_return(invitation)
        }
        .await;
        match result {
            Ok(request) => Self::start(request, None, endpoint).await,
            Err(error) => {
                endpoint.close().await;
                Err(error)
            }
        }
    }

    /// Reopen the exact saved listener and optionally its durable delivery.
    ///
    /// # Errors
    /// Rejects expiry, changed identity/nonce/relay policy, or invalid saved delivery.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn resume(
        installation: &DeviceIdentity,
        request: DeviceApprovalRequest,
        nonce: [u8; 32],
        bind: SocketAddr,
        relays: Vec<String>,
        saved: Option<Delivery>,
    ) -> Result<Self> {
        let identity = resume_identity(installation, &request, nonce, &relays)?;
        let endpoint = resume_endpoint(&identity, &request, bind, relays).await?;
        Self::start(request, saved, endpoint).await
    }

    /// Reopen the exact saved browser listener and durable delivery.
    ///
    /// # Errors
    /// Rejects expiry, changed identity/nonce/relay policy, or invalid saved delivery.
    #[cfg(target_arch = "wasm32")]
    pub async fn resume(
        installation: &DeviceIdentity,
        request: DeviceApprovalRequest,
        nonce: [u8; 32],
        relays: Vec<String>,
        saved: Option<Delivery>,
    ) -> Result<Self> {
        let identity = resume_identity(installation, &request, nonce, &relays)?;
        let endpoint = PqcEndpoint::device_server(&identity, relays, SERVICE).await?;
        Self::start(request, saved, endpoint).await
    }

    async fn start(
        request: DeviceApprovalRequest,
        saved: Option<Delivery>,
        endpoint: PqcEndpoint,
    ) -> Result<Self> {
        let prepared = (|| {
            let now = now_ms()?;
            request.validate_at(now)?;
            let _ = request.to_code()?;
            let enrollment = Enrollment::new(&request, saved, now)?;
            Ok((enrollment, now))
        })();
        let (enrollment, now) = match prepared {
            Ok(value) => value,
            Err(error) => {
                endpoint.close().await;
                return Err(error);
            }
        };
        let authority = Arc::new(Authority {
            deadline: Instant::now() + Duration::from_millis(request.expires_at_unix_ms - now),
            request,
            enrollment: Mutex::new(enrollment),
        });
        let worker = spawn(serve(endpoint.clone(), Arc::clone(&authority)));
        Ok(Self {
            authority,
            endpoint,
            worker,
        })
    }

    /// Verify a saved listener binding without opening a second endpoint.
    ///
    /// # Errors
    /// Rejects expiry or a changed key, nonce, route identity, or relay policy.
    pub fn verify_resume(
        installation: &DeviceIdentity,
        request: &DeviceApprovalRequest,
        nonce: [u8; 32],
        relays: &[String],
    ) -> Result<()> {
        resume_identity(installation, request, nonce, relays).map(|_| ())
    }

    /// The exact request to persist before displaying its code or QR.
    pub fn request(&self) -> &DeviceApprovalRequest {
        &self.authority.request
    }

    /// Observe state without acknowledging or replacing a delivery.
    ///
    /// # Errors
    /// Fails if the clock or listener state is unavailable.
    pub fn status(&self) -> Result<Status> {
        let expired = Instant::now() >= self.authority.deadline
            || now_ms()? >= self.authority.request.expires_at_unix_ms;
        Ok(self
            .authority
            .enrollment
            .lock()
            .map_err(|_| Error::Closed)?
            .status(expired))
    }

    /// The caller must have atomically saved this exact delivery and its exact
    /// enrollment request. Merely displaying a received approval is insufficient.
    ///
    /// # Errors
    /// Rejects expiry, cancellation or any change to the exact received delivery.
    pub fn mark_persisted(&self, saved: &Delivery) -> Result<Status> {
        saved.validate(&self.authority.request, now_ms()?)?;
        if Instant::now() >= self.authority.deadline {
            return Err(Error::Expired);
        }
        self.authority
            .enrollment
            .lock()
            .map_err(|_| Error::Closed)?
            .persisted(saved)?;
        self.status()
    }

    /// Refuse later delivery messages while retaining the last local observation.
    ///
    /// # Errors
    /// Fails if the listener state or clock cannot be observed.
    pub fn cancel(&self) -> Result<Status> {
        self.authority
            .enrollment
            .lock()
            .map_err(|_| Error::Closed)?
            .cancel();
        self.status()
    }

    /// Stop only this listener and its bounded connection tasks.
    pub async fn retire(mut self) {
        self.worker.abort();
        let _ = (&mut self.worker).await;
        self.endpoint.close().await;
    }
}
impl Drop for ApprovalReturnHost {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn resume_endpoint(
    identity: &DeviceIdentity,
    request: &DeviceApprovalRequest,
    bind: SocketAddr,
    relays: Vec<String>,
) -> Result<PqcEndpoint> {
    let route = request
        .return_invitation
        .as_ref()
        .ok_or(Error::InvalidFields)?;
    let old_port = route
        .direct_addresses
        .iter()
        .find(|address| address.is_ipv4() == bind.is_ipv4())
        .map(SocketAddr::port);
    let preferred = if bind.port() == 0 {
        SocketAddr::new(bind.ip(), old_port.unwrap_or(0))
    } else {
        bind
    };
    match PqcEndpoint::bind_server(identity, preferred, relays.clone(), SERVICE).await {
        Ok(endpoint) => Ok(endpoint),
        Err(error) if bind.port() == 0 && preferred.port() != 0 && !route.relay_urls.is_empty() => {
            // Only an already-present, independently allowed relay can recover
            // an occupied old direct port. Never add a route from imported data.
            let _ = error;
            PqcEndpoint::bind_server(identity, bind, relays, SERVICE).await
        }
        Err(error) => Err(error),
    }
}

fn receiver_identity(installation: &DeviceIdentity, nonce: [u8; 32]) -> Result<DeviceIdentity> {
    if nonce == [0; 32] {
        return Err(Error::InvalidFields);
    }
    derive_identity(installation, b"receiver", &nonce)
}
fn derive_identity(
    installation: &DeviceIdentity,
    role: &[u8],
    context: &[u8],
) -> Result<DeviceIdentity> {
    let seed = installation.export_seed();
    let hkdf = Hkdf::<Sha256>::new(
        Some(b"bluefin/device-approval-return/identity/v1\0"),
        seed.as_ref(),
    );
    let mut info = Vec::with_capacity(role.len() + 1 + context.len());
    info.extend_from_slice(role);
    info.push(0);
    info.extend_from_slice(context);
    let mut derived = Zeroizing::new([0; 32]);
    hkdf.expand(&info, derived.as_mut())
        .map_err(|_| Error::Crypto)?;
    DeviceIdentity::from_seed(*derived)
}
fn resume_identity(
    installation: &DeviceIdentity,
    request: &DeviceApprovalRequest,
    nonce: [u8; 32],
    relays: &[String],
) -> Result<DeviceIdentity> {
    request.validate_at(now_ms()?)?;
    let invitation = request
        .return_invitation
        .as_ref()
        .ok_or(Error::InvalidFields)?;
    let identity = receiver_identity(installation, nonce)?;
    if request.recipient_fingerprint != <[u8; 32]>::from(Sha256::digest(installation.public_key()))
        || identity.listener_endpoint_id()? != invitation.endpoint_id
        || identity.certificate_sha256() != invitation.server_certificate_sha256
        || invitation
            .relay_urls
            .iter()
            .any(|url| !relays.contains(url))
    {
        return Err(Error::Authentication);
    }
    Ok(identity)
}

/// Deliver the same approved MC1 and ID until the receiver persists it.
/// A final acknowledgement is attempted inside this operation. A lost final
/// reply may return Persisted, which already proves the receiver's durable save.
/// The caller must serialize concurrent retries of the same installation/request/ID.
///
/// # Errors
/// Rejects invalid bindings, denied relay policy, expiry, or transport failure.
pub async fn deliver(
    request: &DeviceApprovalRequest,
    approval: &ConnectInvite,
    installation: &DeviceIdentity,
    policy: RelayPolicy,
    delivery_id: [u8; 32],
) -> Result<Receipt> {
    deliver_when(request, approval, installation, policy, delivery_id, || {
        true
    })
    .await
}

/// The local owner may fence a queued return without replacing its saved payload.
/// Ownership is checked again immediately before every application-level send.
///
/// # Errors
/// Also rejects retirement by the supplied local owner fence.
pub async fn deliver_when(
    request: &DeviceApprovalRequest,
    approval: &ConnectInvite,
    installation: &DeviceIdentity,
    policy: RelayPolicy,
    delivery_id: [u8; 32],
    current: impl Fn() -> bool,
) -> Result<Receipt> {
    if !current() {
        return Err(Error::Closed);
    }
    let mut context = Vec::from(request.request_hash()?);
    context.extend_from_slice(&delivery_id);
    let identity = derive_identity(installation, b"sender", &context)?;
    let delivery = Delivery {
        request_hash: request.request_hash()?,
        delivery_id,
        approval_hash: crate::approval_return::approval_hash(approval)?,
        code: approval.to_code()?,
        recipient_fingerprint: request.recipient_fingerprint,
        sender_endpoint_id: identity.listener_endpoint_id()?,
        sender_certificate_sha256: identity.certificate_sha256(),
    };
    delivery.validate(request, now_ms()?)?;
    let invitation = request
        .return_invitation
        .as_ref()
        .ok_or(Error::InvalidFields)?;
    #[cfg(not(target_arch = "wasm32"))]
    let endpoint = PqcEndpoint::client_with_policy(&identity, policy).await?;
    #[cfg(target_arch = "wasm32")]
    let endpoint = PqcEndpoint::device_client_with_policy(&identity, policy).await?;
    let remaining = Duration::from_millis(request.expires_at_unix_ms.saturating_sub(now_ms()?));
    let operation = async {
        let receipt = exchange(&endpoint, invitation, &delivery, Action::Offer, &current).await?;
        if receipt.state != DeliveryState::Persisted {
            return Ok(receipt);
        }
        // Durability has already been proved. Losing only this final reply must
        // not cause a replacement grant or a new sender identity on the retry.
        Ok(exchange(
            &endpoint,
            invitation,
            &delivery,
            Action::Acknowledge,
            &current,
        )
        .await
        .unwrap_or(receipt))
    };
    let cancelled = async {
        loop {
            if !current() {
                break;
            }
            sleep(Duration::from_millis(25)).await;
        }
    };
    let mut operation = std::pin::pin!(operation);
    let mut cancelled = std::pin::pin!(cancelled);
    let result = timeout(
        remaining.min(Duration::from_secs(30)),
        std::future::poll_fn(|cx| {
            if cancelled.as_mut().poll(cx).is_ready() {
                return std::task::Poll::Ready(Err(Error::Closed));
            }
            operation.as_mut().poll(cx)
        }),
    )
    .await
    .map_err(|_| Error::Timeout)
    .and_then(|result| result);
    endpoint.close().await;
    if !current() {
        return Err(Error::Closed);
    }
    result
}

async fn exchange(
    endpoint: &PqcEndpoint,
    invitation: &ConnectInvite,
    delivery: &Delivery,
    action: Action,
    current: &impl Fn() -> bool,
) -> Result<Receipt> {
    if !current() {
        return Err(Error::Closed);
    }
    let mut connection = endpoint.connect(invitation).await?;
    let result = async {
        if !current() {
            return Err(Error::Closed);
        }
        connection
            .send(&Claim {
                invitation_id: invitation.invitation_id,
                secret: invitation.secret,
                delivery: delivery.clone(),
                action,
            })
            .await?;
        let receipt: Receipt = connection.receive().await?;
        if receipt.request_hash != delivery.request_hash
            || receipt.delivery_id != delivery.delivery_id
            || receipt.approval_hash != delivery.approval_hash
            || matches!(action, Action::Acknowledge) && receipt.state == DeliveryState::Pending
        {
            return Err(Error::Authentication);
        }
        Ok(receipt)
    }
    .await;
    connection.close().await;
    result
}

async fn serve(endpoint: PqcEndpoint, authority: Arc<Authority>) {
    let mut tasks = JoinSet::new();
    let deadline = sleep_until(authority.deadline);
    let mut deadline = std::pin::pin!(deadline);
    enum Event {
        Expired,
        Completed,
        Incoming(Box<Result<super::PendingConnection>>),
    }
    loop {
        let incoming = endpoint.incoming();
        let mut incoming = std::pin::pin!(incoming);
        let event = std::future::poll_fn(|cx| {
            if deadline.as_mut().poll(cx).is_ready() {
                return std::task::Poll::Ready(Event::Expired);
            }
            if !tasks.is_empty() {
                let completed = tasks.join_next();
                let mut completed = std::pin::pin!(completed);
                if completed.as_mut().poll(cx).is_ready() {
                    return std::task::Poll::Ready(Event::Completed);
                }
            }
            incoming
                .as_mut()
                .poll(cx)
                .map(|value| Event::Incoming(Box::new(value)))
        })
        .await;
        match event {
            Event::Expired => break,
            Event::Completed => (),
            Event::Incoming(incoming) => {
                let Ok(incoming) = *incoming else { break };
                if tasks.len() >= MAX_CONNECTIONS {
                    incoming.refuse();
                    continue;
                }
                let authority = Arc::clone(&authority);
                tasks.spawn(serve_one(incoming, authority));
            }
        }
    }
    tasks.shutdown().await;
    endpoint.close().await;
}

async fn serve_one(incoming: super::PendingConnection, authority: Arc<Authority>) {
    let deadline = (Instant::now() + Duration::from_secs(10)).min(authority.deadline);
    let authenticated = timeout(
        deadline.saturating_duration_since(Instant::now()),
        incoming.authenticate(),
    )
    .await;
    if let Ok(Ok(mut connection)) = authenticated {
        let _ = timeout(
            deadline.saturating_duration_since(Instant::now()),
            accept(&mut connection, &authority),
        )
        .await;
        connection.close().await;
    }
}

async fn accept(connection: &mut PqcConnection, authority: &Authority) -> Result<()> {
    let claim: Claim = connection.receive().await?;
    let invitation = authority
        .request
        .return_invitation
        .as_ref()
        .ok_or(Error::InvalidFields)?;
    if claim.invitation_id != invitation.invitation_id
        || !bool::from(claim.secret.ct_eq(&invitation.secret))
    {
        return Err(Error::Authentication);
    }
    claim.delivery.validate(&authority.request, now_ms()?)?;
    if claim.delivery.sender_endpoint_id != *connection.outer.remote_id().as_bytes()
        || claim.delivery.sender_certificate_sha256
            != connection
                .peer_device()
                .ok_or(Error::Authentication)?
                .certificate_sha256()
    {
        return Err(Error::Authentication);
    }
    let receipt = {
        let mut enrollment = authority.enrollment.lock().map_err(|_| Error::Closed)?;
        if Instant::now() >= authority.deadline {
            return Err(Error::Expired);
        }
        enrollment.accept(claim.delivery, claim.action)?
    };
    timeout(Duration::from_secs(2), connection.send(&receipt))
        .await
        .map_err(|_| Error::Timeout)??;
    let _ = timeout(Duration::from_secs(2), connection.receive::<Receipt>()).await;
    Ok(())
}

fn random() -> Result<[u8; 32]> {
    let mut value = [0; 32];
    getrandom::fill(&mut value).map_err(|_| Error::Randomness)?;
    if value == [0; 32] {
        return Err(Error::Randomness);
    }
    Ok(value)
}
fn now_ms() -> Result<u64> {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| Error::Expired)?
        .as_millis()
        .try_into()
        .map_err(|_| Error::Expired)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "approval_return_runtime_tests.rs"]
mod tests;
