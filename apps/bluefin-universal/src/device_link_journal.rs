//! Independent installation identity and durable claim journal. No account authority.
use crate::protocol::Result;
use mesh_connect::{
    ConnectInvite,
    device_link::{Peer, SERVICE},
};
use serde::{Deserialize, Serialize};
#[cfg(any(target_arch = "wasm32", test))]
use serde_json::{Value, json};
use zeroize::Zeroize;

pub const MAX_BYTES: usize = 256 * 1024;
pub const MAX_PEERS: usize = 64;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Preparing,
    Confirming,
    Acknowledging,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pending {
    pub invitation: ConnectInvite,
    pub request_id: [u8; 16],
    pub phase: Phase,
}
impl Pending {
    pub fn peer(&self) -> Peer {
        Peer {
            endpoint_id: self.invitation.endpoint_id,
            certificate_sha256: self.invitation.server_certificate_sha256,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub version: u8,
    pub seed: [u8; 32],
    pub peers: Vec<Peer>,
    pub pending: Option<Pending>,
    pub issue: Option<[u8; 16]>,
}
impl Drop for Profile {
    fn drop(&mut self) {
        self.seed.zeroize();
    }
}
impl Profile {
    pub fn new(seed: [u8; 32]) -> Self {
        Self {
            version: 1,
            seed,
            peers: Vec::new(),
            pending: None,
            issue: None,
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.version != 1
            || self.seed == [0; 32]
            || self.peers.len() > MAX_PEERS
            || self.issue == Some([0; 16])
            || self.pending.is_some() && self.issue.is_some()
        {
            return Err(
                "The saved device-link identity is invalid. It has not been replaced.".into(),
            );
        }
        let mut ids = std::collections::BTreeSet::new();
        for peer in &self.peers {
            if peer.endpoint_id == [0; 32]
                || peer.certificate_sha256 == [0; 32]
                || !ids.insert(peer.endpoint_id)
            {
                return Err("The saved device list is invalid.".into());
            }
        }
        if let Some(pending) = &self.pending {
            pending
                .invitation
                .require_service(SERVICE)
                .map_err(|_| "The saved invitation is invalid.")?;
            if pending.request_id == [0; 16]
                || pending.invitation.account_hint.is_some()
                || pending.invitation.authority_id != pending.invitation.endpoint_id
                || pending.phase == Phase::Acknowledging && !self.peers.contains(&pending.peer())
            {
                return Err(
                    "The saved claim is invalid. Resume with the original installation.".into(),
                );
            }
        }
        Ok(())
    }
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn decode(text: &str) -> Result<Self> {
        if text.is_empty() || text.len() > MAX_BYTES {
            return Err("Device journal size limit.".into());
        }
        let profile: Self =
            serde_json::from_str(text).map_err(|_| "The device journal could not be read.")?;
        profile.validate()?;
        Ok(profile)
    }
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn encode(&self) -> Result<String> {
        self.validate()?;
        let text =
            serde_json::to_string(self).map_err(|_| "The device journal could not be saved.")?;
        if text.len() > MAX_BYTES {
            return Err("Device journal size limit.".into());
        }
        Ok(text)
    }
    pub fn remember(&mut self, peer: Peer) -> Result<()> {
        if peer.endpoint_id == [0; 32] || peer.certificate_sha256 == [0; 32] {
            return Err("Invalid device identity.".into());
        }
        if let Some(existing) = self
            .peers
            .iter()
            .find(|p| p.endpoint_id == peer.endpoint_id)
        {
            return if *existing == peer {
                Ok(())
            } else {
                Err("This device's identity changed. Verify it before linking again.".into())
            };
        }
        if self.peers.len() >= MAX_PEERS {
            return Err("Remove a linked device before adding another.".into());
        }
        self.peers.push(peer);
        Ok(())
    }
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn public(&self) -> Value {
        json!({"schema":1,"peers":self.peers.iter().map(|peer| json!({
            "id":hex(&peer.endpoint_id),"certificate":hex(&peer.certificate_sha256),
            "label":format!("Bluefin {}",&hex(&peer.endpoint_id)[..8])})).collect::<Vec<_>>(),
            "pending":self.pending.as_ref().map(|p| json!({"phase":p.phase,
                "expiresAtUnixMs":p.invitation.expires_at_unix_ms})),"issuing":self.issue.is_some()})
    }
}
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn peer(n: u8) -> Peer {
        Peer {
            endpoint_id: [n; 32],
            certificate_sha256: [n + 1; 32],
        }
    }
    #[test]
    fn device_public_view_contains_no_seed_or_account_authority() {
        let mut value = Profile::new([42; 32]);
        value.remember(peer(3)).unwrap();
        let public = value.public().to_string();
        assert!(!public.contains("seed"));
        assert!(!public.contains("account"));
        assert_eq!(
            Profile::decode(&value.encode().unwrap()).unwrap().peers,
            vec![peer(3)]
        );
    }
    #[test]
    fn duplicate_or_changed_peer_keys_cannot_replace_an_existing_link() {
        let mut value = Profile::new([42; 32]);
        value.remember(peer(3)).unwrap();
        value.remember(peer(3)).unwrap();
        assert_eq!(value.peers.len(), 1);
        assert!(
            value
                .remember(Peer {
                    certificate_sha256: [7; 32],
                    ..peer(3)
                })
                .is_err()
        );
        value.peers.push(peer(3));
        assert!(value.validate().is_err());
    }
    #[test]
    fn corrupt_identity_never_becomes_a_fresh_identity() {
        assert!(Profile::decode("{}").is_err());
        assert!(Profile::new([0; 32]).encode().is_err());
        let mut value = Profile::new([42; 32]);
        for n in 1..=64 {
            value.remember(peer(n)).unwrap();
        }
        assert!(value.remember(peer(65)).is_err());
    }
}
