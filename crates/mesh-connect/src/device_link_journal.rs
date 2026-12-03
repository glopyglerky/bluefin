//! Independent installation identity and durable claim journal. No account authority.
type Result<T> = std::result::Result<T, String>;
use crate::{
    ConnectInvite, Error, ServerAddress,
    device_link::{Peer, SERVICE},
};
use serde::{Deserialize, Serialize};
#[cfg(any(target_arch = "wasm32", test))]
use serde_json::{Value, json};
use std::net::SocketAddr;
use zeroize::Zeroize;

pub const MAX_BYTES: usize = 256 * 1024;
pub const MAX_PEERS: usize = 64;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerRoute {
    pub peer: Peer,
    pub relay_urls: Vec<String>,
    pub direct_addresses: Vec<SocketAddr>,
}

impl PeerRoute {
    /// A saved pairing may have no currently usable route. It remains a pin,
    /// not permission to guess an address or contact an unapproved relay.
    pub fn validate(&self) -> crate::Result<()> {
        if self.peer.endpoint_id == [0; 32] || self.peer.certificate_sha256 == [0; 32] {
            return Err(Error::InvalidFields);
        }
        if self.relay_urls.is_empty() && self.direct_addresses.is_empty() {
            return Ok(());
        }
        self.address(crate::device_link::SERVICE).map(|_| ())
    }

    pub fn address(&self, service: &str) -> crate::Result<ServerAddress> {
        let address = ServerAddress {
            endpoint_id: self.peer.endpoint_id,
            server_certificate_sha256: self.peer.certificate_sha256,
            service: service.into(),
            relay_urls: self.relay_urls.clone(),
            direct_addresses: self.direct_addresses.clone(),
        };
        if service == crate::protocol::GOSSIP_SERVICE
            && address.relay_urls.is_empty()
            && address.direct_addresses.is_empty()
        {
            // A group roster is authorization for this saved pin, even when
            // no dial route is currently known. The transport still refuses
            // an outbound connection without a validated route.
            self.validate()?;
        } else {
            address.validate()?;
        }
        Ok(address)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotificationGroup {
    pub topic: [u8; 32],
    pub label: String,
    pub peers: Vec<[u8; 32]>,
}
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
    #[serde(default)]
    pub notification_groups: Vec<NotificationGroup>,
    #[serde(default)]
    pub mesh_paused: bool,
    #[serde(default)]
    pub peer_routes: Vec<PeerRoute>,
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
            notification_groups: Vec::new(),
            mesh_paused: false,
            peer_routes: Vec::new(),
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
        if self.notification_groups.len() > 32 || self.peer_routes.len() > MAX_PEERS {
            return Err("The saved mesh policy exceeds the installation limit.".into());
        }
        let mut topics = std::collections::BTreeSet::new();
        for group in &self.notification_groups {
            if group.topic == [0; 32]
                || !topics.insert(group.topic)
                || group.label.trim().is_empty()
                || group.label.len() > 160
                || group.label.chars().any(char::is_control)
                || group.peers.len() > MAX_PEERS
            {
                return Err("Invalid saved notification scope.".into());
            }
            let mut selected = std::collections::BTreeSet::new();
            if group
                .peers
                .iter()
                .any(|peer| !ids.contains(peer) || !selected.insert(*peer))
            {
                return Err("Notification scopes must select confirmed peers.".into());
            }
        }
        let mut routes = std::collections::BTreeSet::new();
        for route in &self.peer_routes {
            if !self.peers.contains(&route.peer) || !routes.insert(route.peer.endpoint_id) {
                return Err("Saved routes must retain the confirmed device pins.".into());
            }
            route
                .address(SERVICE)
                .map_err(|_| "Invalid saved device route.")?;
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
    /// Route hints may be saved only after the exact pairing was committed.
    /// Relay hints do not become application relay permission.
    pub fn remember_route(
        &mut self,
        peer: Peer,
        relay_urls: Vec<String>,
        direct_addresses: Vec<std::net::SocketAddr>,
    ) -> Result<bool> {
        if !self.peers.contains(&peer) {
            return Err("Confirm the device before saving its routes.".into());
        }
        let route = PeerRoute {
            peer,
            relay_urls,
            direct_addresses,
        };
        route
            .address(SERVICE)
            .map_err(|_| "Invalid saved device route.")?;
        if let Some(saved) = self
            .peer_routes
            .iter_mut()
            .find(|saved| saved.peer.endpoint_id == peer.endpoint_id)
        {
            if *saved == route {
                return Ok(false);
            }
            *saved = route;
        } else {
            self.peer_routes.push(route);
        }
        self.validate()?;
        Ok(true)
    }
    pub fn forget(&mut self, endpoint: [u8; 32]) -> bool {
        let before = self.peers.len();
        self.peers.retain(|peer| peer.endpoint_id != endpoint);
        self.peer_routes
            .retain(|route| route.peer.endpoint_id != endpoint);
        for group in &mut self.notification_groups {
            group.peers.retain(|peer| *peer != endpoint);
        }
        self.peers.len() != before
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
    fn older_journals_gain_no_implicit_mesh_permissions_and_forget_prunes_scopes() {
        let mut old = serde_json::to_value(Profile::new([42; 32])).unwrap();
        for key in ["notification_groups", "mesh_paused", "peer_routes"] {
            old.as_object_mut().unwrap().remove(key);
        }
        let mut profile = Profile::decode(&old.to_string()).unwrap();
        assert!(profile.notification_groups.is_empty());
        assert!(profile.peer_routes.is_empty());
        profile.remember(peer(3)).unwrap();
        assert!(
            profile
                .remember_route(peer(5), vec!["https://relay.example/".into()], vec![])
                .is_err()
        );
        assert!(
            profile
                .remember_route(peer(3), vec!["https://relay.example/".into()], vec![])
                .unwrap()
        );
        assert!(
            !profile
                .remember_route(peer(3), vec!["https://relay.example/".into()], vec![])
                .unwrap()
        );
        profile.notification_groups.push(NotificationGroup {
            topic: [8; 32],
            label: "Explicit group".into(),
            peers: vec![peer(3).endpoint_id],
        });
        let mut decoded = Profile::decode(&profile.encode().unwrap()).unwrap();
        assert!(decoded.forget(peer(3).endpoint_id));
        decoded.validate().unwrap();
        assert!(decoded.peer_routes.is_empty());
        assert!(decoded.notification_groups[0].peers.is_empty());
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
