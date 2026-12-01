//! Transport adapters for the same durable /2 enrollment state machine.
use super::{DeviceIdentity, PqcConnection, PqcEndpoint, RelayPolicy};
use crate::device_link::{Claim, Enrollment, LIFETIME, MAX_CONNECTIONS, Receipt, Reservation};
pub use crate::device_link::{ClaimAction, ClaimState, IssueState, IssueStatus, Peer, SERVICE};
use crate::{ConnectInvite, Error, InviteIntent, Result};
#[cfg(target_arch = "wasm32")]
use n0_future::{
    task::{JoinHandle, JoinSet, spawn},
    time::{Instant, SystemTime, sleep_until, timeout},
};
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
    time::{Instant, sleep_until, timeout},
};

struct Authority {
    deadline: Instant,
    invitation_id: [u8; 32],
    secret: [u8; 32],
    enrollment: Mutex<Enrollment>,
}

pub struct DeviceLinkHost {
    invitation: ConnectInvite,
    authority: Arc<Authority>,
    endpoint: PqcEndpoint,
    worker: JoinHandle<()>,
}

impl DeviceLinkHost {
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn issue(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
    ) -> Result<Self> {
        let endpoint = PqcEndpoint::bind_server(identity, bind, relays, SERVICE).await?;
        Self::issue_endpoint(endpoint).await
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn issue(identity: &DeviceIdentity, relays: Vec<String>) -> Result<Self> {
        let endpoint = PqcEndpoint::device_server(identity, relays, SERVICE).await?;
        Self::issue_endpoint(endpoint).await
    }

    async fn issue_endpoint(endpoint: PqcEndpoint) -> Result<Self> {
        let address = match endpoint.ready_peer_address().await {
            Ok(address) => address,
            Err(error) => {
                endpoint.close().await;
                return Err(error);
            }
        };
        let invitation = ConnectInvite {
            authority_id: address.endpoint_id,
            authority_generation: 1,
            authority_epoch: random()?,
            endpoint_id: address.endpoint_id,
            server_certificate_sha256: address.server_certificate_sha256,
            invitation_id: random()?,
            secret: random()?,
            expires_at_unix_ms: now_ms()?
                .checked_add(LIFETIME.as_millis() as u64)
                .ok_or(Error::Expired)?,
            service: address.service,
            intent: InviteIntent::Login,
            account_hint: None,
            relay_urls: address.relay_urls,
            direct_addresses: address.direct_addresses,
        };
        invitation.validate()?;
        let authority = Arc::new(Authority {
            invitation_id: invitation.invitation_id,
            secret: invitation.secret,
            deadline: Instant::now() + LIFETIME,
            enrollment: Mutex::new(Enrollment::Open),
        });
        let worker = spawn(serve(endpoint.clone(), Arc::clone(&authority)));
        Ok(Self {
            invitation,
            authority,
            endpoint,
            worker,
        })
    }

    pub fn invitation(&self) -> &ConnectInvite {
        &self.invitation
    }

    pub fn status(&self) -> Result<IssueStatus> {
        let enrollment = self
            .authority
            .enrollment
            .lock()
            .map_err(|_| Error::Closed)?;
        Ok(enrollment.status(Instant::now() >= self.authority.deadline))
    }

    /// Serialize retirement with confirmation and return the winning peer
    /// even if confirmation arrived after the caller's last status poll.
    pub fn seal(&self, saved_peer: Option<Peer>) -> Result<IssueStatus> {
        let mut enrollment = self
            .authority
            .enrollment
            .lock()
            .map_err(|_| Error::Closed)?;
        enrollment.seal(saved_peer)?;
        Ok(enrollment.status(Instant::now() >= self.authority.deadline))
    }

    pub async fn retire(mut self) {
        self.worker.abort();
        let _ = (&mut self.worker).await;
        self.endpoint.close().await;
    }
}

impl Drop for DeviceLinkHost {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

/// Each phase is retried using the same request ID and authenticated device.
/// The owner never sends the final confirmation before its peer is saved.
pub async fn claim(
    invitation: &ConnectInvite,
    device: &DeviceIdentity,
    policy: RelayPolicy,
    request_id: [u8; 16],
    action: ClaimAction,
) -> Result<(ClaimState, Peer)> {
    invitation.require_service(SERVICE)?;
    invitation.validate_at(now_ms()?)?;
    if invitation.account_hint.is_some()
        || invitation.authority_id != invitation.endpoint_id
        || request_id == [0; 16]
    {
        return Err(Error::InvalidFields);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let endpoint = PqcEndpoint::client_with_policy(device, policy).await?;
    #[cfg(target_arch = "wasm32")]
    let endpoint = PqcEndpoint::device_client_with_policy(device, policy).await?;
    let result = async {
        let mut connection = endpoint.connect(invitation).await?;
        let response = async {
            connection
                .send(&Claim {
                    invitation_id: invitation.invitation_id,
                    secret: invitation.secret,
                    request_id,
                    action,
                })
                .await?;
            let receipt: Receipt = connection.receive().await?;
            if receipt.invitation_id != invitation.invitation_id || receipt.request_id != request_id
            {
                return Err(Error::InvalidMessage);
            }
            match (action, receipt.state) {
                (ClaimAction::Prepare, ClaimState::Prepared)
                | (
                    ClaimAction::Confirm | ClaimAction::Acknowledge,
                    ClaimState::Pending | ClaimState::Confirmed,
                ) => {}
                _ => return Err(Error::InvalidMessage),
            }
            Ok((
                receipt.state,
                Peer {
                    endpoint_id: invitation.endpoint_id,
                    certificate_sha256: invitation.server_certificate_sha256,
                },
            ))
        }
        .await;
        connection.close().await;
        response
    }
    .await;
    endpoint.close().await;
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
                .map(|incoming| Event::Incoming(Box::new(incoming)))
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
                tasks.spawn(async move {
                    if let Ok(mut connection) = incoming.authenticate().await {
                        let _ = accept(&mut connection, &authority).await;
                        connection.close().await;
                    }
                });
            }
        }
    }
    tasks.shutdown().await;
    endpoint.close().await;
}

async fn accept(connection: &mut PqcConnection, authority: &Authority) -> Result<()> {
    let claim: Claim = connection.receive().await?;
    if claim.invitation_id != authority.invitation_id
        || !bool::from(claim.secret.ct_eq(&authority.secret))
        || claim.request_id == [0; 16]
    {
        return Err(Error::Authentication);
    }

    let peer = Peer {
        endpoint_id: *connection.outer.remote_id().as_bytes(),
        certificate_sha256: connection
            .peer_device()
            .ok_or(Error::Authentication)?
            .certificate_sha256(),
    };
    let state = {
        let mut enrollment = authority.enrollment.lock().map_err(|_| Error::Closed)?;
        if Instant::now() >= authority.deadline {
            return Err(Error::Expired);
        }
        enrollment.claim(
            Reservation {
                peer,
                request_id: claim.request_id,
            },
            claim.action,
        )?
    };
    let receipt = Receipt {
        invitation_id: claim.invitation_id,
        request_id: claim.request_id,
        state,
    };
    timeout(Duration::from_secs(2), connection.send(&receipt))
        .await
        .map_err(|_| Error::Timeout)??;
    // Wait for the client to read the receipt or close its stream before closing
    // outer QUIC, which could otherwise discard a successfully queued receipt.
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
