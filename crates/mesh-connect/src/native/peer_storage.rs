//! Pairwise storage custody over an independent pinned PQ service.

use super::{DeviceIdentity, PqcConnection, PqcEndpoint};
use crate::{Error, Result, ServerAddress, device_link::Peer, resource_grant::Subject};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::Mutex,
    task::{JoinHandle, JoinSet},
    time::timeout,
};
use zeroize::Zeroizing;

const SERVICE: &str = "bluefin/peer-storage/1";
const MAX_CONNECTIONS: usize = 3;
const ACK_TIMEOUT: Duration = Duration::from_secs(2);
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(55);
pub const MAX_BLOCK_BYTES: usize = 32 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub address: ServerAddress,
    pub grant_id: [u8; 32],
    pub generation: u64,
}

impl Offer {
    pub(crate) fn validate(&self, host: Peer) -> Result<()> {
        self.address.validate()?;
        if self.address.service != SERVICE
            || self.address.server_certificate_sha256 != host.certificate_sha256
            || self.grant_id == [0; 32]
            || self.generation == 0
        {
            return Err(Error::Authentication);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Put,
    Get,
    Remove,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub grant_id: [u8; 32],
    pub generation: u64,
    pub alias: [u8; 32],
    pub operation: Operation,
}

/// The storage account is the local linked-device principal. A NAS user,
/// library, and media grant have no role in authorizing this namespace.
pub fn linked_subject(peer: Peer) -> Result<Subject> {
    if peer.endpoint_id == [0; 32] || peer.certificate_sha256 == [0; 32] {
        return Err(Error::InvalidIdentity);
    }
    let mut hash = Sha256::new();
    hash.update(b"bluefin/storage-principal/v1\0");
    hash.update(peer.certificate_sha256);
    Ok(Subject {
        account: hash.finalize().into(),
        endpoint: peer.endpoint_id,
    })
}

pub fn local_subject(identity: &DeviceIdentity) -> Result<Subject> {
    linked_subject(Peer {
        endpoint_id: identity.listener_endpoint_id()?,
        certificate_sha256: identity.certificate_sha256(),
    })
}

fn routing_key(identity: &DeviceIdentity) -> Result<iroh::SecretKey> {
    let seed = identity.export_seed();
    let key = hkdf::Hkdf::<Sha256>::new(Some(b"bluefin/storage-route/v1"), seed.as_ref());
    let mut derived = Zeroizing::new([0; 32]);
    key.expand(b"iroh/ed25519", derived.as_mut())
        .map_err(|_| Error::Crypto)?;
    Ok(iroh::SecretKey::from_bytes(&derived))
}

pub fn now_ms() -> Result<u64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Expired)?;
    elapsed.as_millis().try_into().map_err(|_| Error::Expired)
}

/// This callback owns authorized, bounded disk transactions. A successful
/// update must have reached durable storage. Responses expose no digest or
/// deduplication result. The deadline of the accepted grant fences sending.
pub struct Reply {
    pub data: Vec<u8>,
    pub expires_ms: u64,
}

pub struct Host<B> {
    address: ServerAddress,
    endpoint: PqcEndpoint,
    state: Arc<Mutex<B>>,
    task: JoinHandle<()>,
}

impl<B: Send + 'static> Host<B> {
    pub async fn start(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
        backend: B,
        apply: fn(&mut B, Subject, u64, Request, &[u8]) -> Result<Reply>,
    ) -> Result<Self> {
        let endpoint = PqcEndpoint::bind_server_with_key(
            identity,
            bind,
            relays,
            SERVICE,
            routing_key(identity)?,
        )
        .await?;
        let address = match endpoint.ready_peer_address().await {
            Ok(address) => address,
            Err(error) => {
                endpoint.close().await;
                return Err(error);
            }
        };
        let state = Arc::new(Mutex::new(backend));
        let task = tokio::spawn(serve(endpoint.clone(), state.clone(), apply));
        Ok(Self {
            address,
            endpoint,
            state,
            task,
        })
    }

    pub fn offer(&self, grant_id: [u8; 32], generation: u64) -> Offer {
        Offer {
            address: self.address.clone(),
            grant_id,
            generation,
        }
    }

    /// Local issue/revoke operations take the same fence as positive sends.
    pub async fn control<T>(&self, operation: impl FnOnce(&mut B) -> T) -> T {
        let mut state = self.state.lock().await;
        operation(&mut state)
    }

    pub async fn close(mut self) {
        self.endpoint.close().await;
        let _ = (&mut self.task).await;
    }
}

impl<B> Drop for Host<B> {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve<B: Send + 'static>(
    endpoint: PqcEndpoint,
    state: Arc<Mutex<B>>,
    apply: fn(&mut B, Subject, u64, Request, &[u8]) -> Result<Reply>,
) {
    let mut workers = JoinSet::new();
    loop {
        tokio::select! {
            _ = workers.join_next(), if !workers.is_empty() => {}
            incoming = endpoint.incoming() => {
                let Ok(incoming) = incoming else { break };
                if workers.len() == MAX_CONNECTIONS {
                    incoming.refuse();
                    continue;
                }
                let state = state.clone();
                workers.spawn(async move {
                    let _ = timeout(EXCHANGE_TIMEOUT, async {
                        let mut connection = incoming.authenticate().await?;
                        if serve_one(&mut connection, &state, apply).await.is_err() {
                            connection.abort();
                        } else {
                            connection.close().await;
                        }
                        Ok::<(), Error>(())
                    }).await;
                });
            }
        }
    }
    workers.shutdown().await;
}

async fn serve_one<B: Send>(
    channel: &mut PqcConnection,
    owner: &Mutex<B>,
    apply: fn(&mut B, Subject, u64, Request, &[u8]) -> Result<Reply>,
) -> Result<()> {
    let peer = linked_subject(Peer {
        endpoint_id: *channel.outer.remote_id().as_bytes(),
        certificate_sha256: channel
            .peer_device()
            .ok_or(Error::Authentication)?
            .certificate_sha256(),
    })?;
    let request: Request = channel.receive().await?;
    let body = if matches!(request.operation, Operation::Put) {
        channel.receive_frame().await?
    } else {
        Vec::new()
    };
    if body.len() > MAX_BLOCK_BYTES {
        return Err(Error::TooLarge);
    }
    let mut state = owner.lock().await;
    let reply = apply(&mut state, peer, now_ms()?, request, &body);
    match reply {
        Ok(reply) if reply.data.len() <= MAX_BLOCK_BYTES => {
            let remaining = reply
                .expires_ms
                .checked_sub(now_ms()?)
                .filter(|ms| *ms > 0)
                .ok_or(Error::Expired)?;
            let mut response = vec![1];
            response.extend(reply.data);
            timeout(
                Duration::from_millis(remaining).min(ACK_TIMEOUT),
                channel.send_frame(&response),
            )
            .await
            .map_err(|_| Error::Timeout)??;
        }
        _ => channel.send_frame(&[0]).await?,
    }
    drop(state);
    let _ = timeout(ACK_TIMEOUT, channel.receive_frame()).await;
    Ok(())
}

/// Use the caller-approved saved device identity and relay policy. An offer
/// from a different certificate cannot create a connection.
pub async fn exchange(
    endpoint: &PqcEndpoint,
    approved_host: Peer,
    offer: &Offer,
    operation: Operation,
    alias: [u8; 32],
    block: &[u8],
) -> Result<Vec<u8>> {
    offer.validate(approved_host)?;
    let mut channel = endpoint.connect_server(&offer.address).await?;
    let result = exchange_channel(&mut channel, offer, operation, alias, block).await;
    if result.is_err() {
        channel.abort();
    } else {
        channel.close().await;
    }
    result
}

pub(crate) async fn exchange_channel(
    channel: &mut PqcConnection,
    offer: &Offer,
    operation: Operation,
    alias: [u8; 32],
    block: &[u8],
) -> Result<Vec<u8>> {
    if alias == [0; 32]
        || block.len() > MAX_BLOCK_BYTES
        || matches!(operation, Operation::Put) == block.is_empty()
    {
        return Err(Error::InvalidFields);
    }
    timeout(EXCHANGE_TIMEOUT, async {
        channel
            .send(&Request {
                grant_id: offer.grant_id,
                generation: offer.generation,
                alias,
                operation,
            })
            .await?;
        if matches!(operation, Operation::Put) {
            channel.send_frame(block).await?;
        }
        let frame = channel.receive_frame().await?;
        let _ = channel.send_frame(&[2]).await;
        match frame.split_first() {
            Some((1, data)) if data.len() <= MAX_BLOCK_BYTES => Ok(data.to_vec()),
            _ => Err(Error::Authentication),
        }
    })
    .await
    .map_err(|_| Error::Timeout)?
}
