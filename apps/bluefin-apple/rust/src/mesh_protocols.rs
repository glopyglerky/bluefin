//! Native adapter for the installation-owned, PQ-only Blobs/Gossip runtime.
//! The platform reads identity/pairs/scopes from its protected local stores and
//! invokes this interface outside account HTTP admission. No remote operation
//! can add a pair, scope or grant through a network service exposed here.

use crate::{err, mesh_connection, text, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use bluefin_mesh_connect::{
    native::{
        mesh_blobs::BlobShare,
        mesh_gossip::Notice,
        mesh_runtime::{MeshRuntime, PeerRoute},
    },
    Error,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub(super) const MAX_IMPORT_BYTES: usize = 32 * 1024;

struct Active {
    owner: [u8; 32],
    relays: Vec<String>,
    mesh: Arc<MeshRuntime>,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

fn failure(error: Error) -> String {
    match error {
        Error::Authentication => err("This peer or resource is not approved for this operation."),
        Error::TooLarge => err("The mesh operation exceeds the installation's resource limit."),
        Error::Expired => err("This resource grant has expired."),
        Error::Timeout => err("The peer did not answer in time. Its saved connection is retained."),
        _ => err("The mesh operation could not complete. Check the saved peer and its current sharing permission."),
    }
}

fn id(v: &Value, key: &str) -> Result<[u8; 32]> {
    mesh_connection::bytes32(text(v, key)?)
}
fn number(v: &Value, key: &str) -> Result<u64> {
    v[key]
        .as_u64()
        .ok_or_else(|| format!("Missing or invalid {key}"))
}

fn fields(operation: &str) -> Option<&'static [&'static str]> {
    Some(match operation {
        "meshProtocolsStart" => &["relayAllowlist"],
        "meshProtocolsPeers" => &["peers"],
        "meshProtocolsJoin" => &["topic", "peerEndpoints"],
        "meshProtocolsLeave" => &["topic"],
        "meshProtocolsEvents" => &["after"],
        "meshProtocolsNotify" => &["topic", "notice"],
        "meshProtocolsImport" => &["data"],
        "meshProtocolsGrant" => &["peerEndpoint", "hash", "expiresMs", "transferBudgetBytes"],
        "meshProtocolsFetch" => &["share", "offset"],
        "meshProtocolsRevoke" => &["grantId"],
        "meshProtocolsRevokePeer" => &["peerEndpoint"],
        "meshProtocolsLanProbe" | "meshProtocolsLanProbeDarwin" => &["txt", "addresses"],
        "meshProtocolsLanAdvertise" => &[],
        "meshProtocolsStatus" | "meshProtocolsNetworkChanged" | "meshProtocolsStop" => &[],
        _ => return None,
    })
}

fn validate(v: &Value, operation: &str) -> Result<()> {
    let allowed = fields(operation).ok_or_else(|| err("Unknown mesh protocol operation."))?;
    let object = v
        .as_object()
        .ok_or_else(|| err("Invalid mesh protocol request."))?;
    if object
        .keys()
        .any(|key| key != "operation" && key != "deviceSeed" && !allowed.contains(&key.as_str()))
        || serde_json::to_vec(v)
            .map_err(|_| err("Invalid mesh protocol request."))?
            .len()
            > 65_536
    {
        return Err(err("Invalid mesh protocol request fields."));
    }
    Ok(())
}

fn active(owner: [u8; 32]) -> Result<Arc<MeshRuntime>> {
    let active = ACTIVE
        .lock()
        .map_err(|_| err("The mesh runtime is unavailable."))?;
    active
        .as_ref()
        .filter(|slot| slot.owner == owner)
        .map(|slot| slot.mesh.clone())
        .ok_or_else(|| err("Start this installation's mesh runtime first."))
}

async fn status(mesh: &MeshRuntime) -> Result<Value> {
    let mut value = serde_json::to_value(mesh.status().await.map_err(failure)?)
        .map_err(|_| err("Invalid mesh status."))?;
    value["running"] = json!(true);
    value["bridge_import_max_bytes"] = json!(MAX_IMPORT_BYTES);
    value["max_import_bytes"] = json!(MAX_IMPORT_BYTES);
    Ok(value)
}

pub(super) fn call(v: &Value, operation: &str) -> Result<Value> {
    validate(v, operation)?;
    let identity = mesh_connection::identity(v)?;
    let owner = identity.certificate_sha256();
    let executor = mesh_connection::runtime()?;

    if operation == "meshProtocolsStart" {
        let mut relays: Vec<String> = serde_json::from_value(v["relayAllowlist"].clone())
            .map_err(|_| err("Invalid application relay policy."))?;
        if relays.len() > 2 {
            return Err(err("Too many application relays."));
        }
        mesh_connection::policy(v)?;
        relays.sort();
        relays.dedup();
        let mut active = ACTIVE
            .lock()
            .map_err(|_| err("The mesh runtime is unavailable."))?;
        if let Some(slot) = active.as_ref() {
            if slot.owner != owner || slot.relays != relays {
                return Err(err(
                    "Stop the current mesh owner before changing identity or relay policy.",
                ));
            }
            return executor.block_on(status(&slot.mesh));
        }
        let mesh = executor
            .block_on(MeshRuntime::start(
                &identity,
                ([0, 0, 0, 0], 0).into(),
                relays.clone(),
            ))
            .map_err(failure)?;
        let value = executor.block_on(status(&mesh))?;
        *active = Some(Active {
            owner,
            relays,
            mesh: Arc::new(mesh),
        });
        return Ok(value);
    }

    if operation == "meshProtocolsStop" {
        let mut active = ACTIVE
            .lock()
            .map_err(|_| err("The mesh runtime is unavailable."))?;
        if active.as_ref().is_some_and(|slot| slot.owner != owner) {
            return Err(err("This mesh belongs to another installation identity."));
        }
        if let Some(slot) = active.take() {
            executor.block_on(slot.mesh.stop());
        }
        return Ok(json!({"stopped":true}));
    }

    if operation == "meshProtocolsStatus" {
        let active = ACTIVE
            .lock()
            .map_err(|_| err("The mesh runtime is unavailable."))?;
        if active.is_none() {
            return Ok(
                json!({"running":false,"bridge_import_max_bytes":MAX_IMPORT_BYTES,"max_import_bytes":MAX_IMPORT_BYTES}),
            );
        }
    }
    let mesh = active(owner)?;
    executor.block_on(async {
        match operation {
            "meshProtocolsStatus" => status(&mesh).await,
            "meshProtocolsLanAdvertise" => {
                let ad = mesh.device_announcement().map_err(failure)?;
                let port = ad.direct_addresses().first().ok_or_else(|| err("No LAN route is currently available."))?.port();
                if ad.direct_addresses().iter().any(|address| address.port() != port) {
                    return Err(err("The device has no single LAN service port."));
                }
                Ok(json!({"serviceType":"_bluefin-mesh._udp.","name":ad.name(),"port":port,"txt":ad.to_txt()}))
            }
            "meshProtocolsLanProbe" | "meshProtocolsLanProbeDarwin" => {
                let ad = crate::mesh_discovery::device_advertisement(v, operation == "meshProtocolsLanProbeDarwin")?;
                let route = mesh.probe_discovered_peer(&ad).await.map_err(failure)?;
                // Persisted device routes retain the existing device-link
                // schema. The probe alone selects the static gossip ALPN.
                Ok(json!({"endpoint_id":route.peer.endpoint_id,
                    "server_certificate_sha256":route.peer.certificate_sha256,
                    "service":"bluefin/device-link/2","relay_urls":route.relay_urls,
                    "direct_addresses":route.direct_addresses}))
            }
            "meshProtocolsPeers" => {
                let peers: Vec<PeerRoute> = serde_json::from_value(v["peers"].clone()).map_err(|_| err("Invalid saved peer routes."))?;
                mesh.set_peers(peers).await.map_err(failure)?;
                status(&mesh).await
            }
            "meshProtocolsJoin" => {
                let peers = v["peerEndpoints"].as_array().ok_or_else(|| err("Invalid topic peer roster."))?;
                let peers = peers.iter().map(|peer| mesh_connection::bytes32(peer.as_str().ok_or_else(|| err("Invalid topic peer."))?)).collect::<Result<Vec<_>>>()?;
                mesh.join(id(v,"topic")?, peers).await.map_err(failure)?;
                status(&mesh).await
            }
            "meshProtocolsLeave" => { mesh.leave(id(v,"topic")?).await.map_err(failure)?; status(&mesh).await }
            "meshProtocolsEvents" => serde_json::to_value(mesh.events(number(v,"after")?).map_err(failure)?).map_err(|_| err("Invalid mesh events.")),
            "meshProtocolsNotify" => {
                let notice: Notice = serde_json::from_value(v["notice"].clone()).map_err(|_| err("Invalid mesh notice."))?;
                mesh.notify(id(v,"topic")?,notice).await.map_err(failure)?;
                Ok(json!({"queued":true}))
            }
            "meshProtocolsImport" => {
                let data = v["data"].as_str().filter(|data| data.len() <= MAX_IMPORT_BYTES.div_ceil(3) * 4).ok_or_else(|| err("Invalid or oversized mesh import."))?;
                let bytes = STANDARD.decode(data).map_err(|_| err("Invalid mesh import encoding."))?;
                if bytes.len() > MAX_IMPORT_BYTES { return Err(err("This import exceeds the native bridge limit.")); }
                let size = bytes.len();
                let hash = mesh.import_owned(bytes).await.map_err(failure)?;
                Ok(json!({"hash":mesh_connection::hex(&hash),"bytes":size}))
            }
            "meshProtocolsGrant" => {
                let share = mesh.grant(id(v,"peerEndpoint")?, id(v,"hash")?, number(v,"expiresMs")?, number(v,"transferBudgetBytes")?).await.map_err(failure)?;
                serde_json::to_value(share).map_err(|_| err("Invalid resource share."))
            }
            "meshProtocolsFetch" => {
                let share: BlobShare = serde_json::from_value(v["share"].clone()).map_err(|_| err("Invalid resource share."))?;
                let offset = number(v,"offset")?;
                let data = mesh.fetch_range(&share,offset).await.map_err(failure)?;
                Ok(json!({"data":STANDARD.encode(&data),"bytes":data.len(),"offset":offset,"size":share.size,"verified":true}))
            }
            "meshProtocolsRevoke" => Ok(json!({"revoked":mesh.revoke(id(v,"grantId")?).await.map_err(failure)?})),
            "meshProtocolsRevokePeer" => { mesh.revoke_peer(id(v,"peerEndpoint")?).await.map_err(failure)?; status(&mesh).await }
            "meshProtocolsNetworkChanged" => { mesh.network_change().await.map_err(failure)?; status(&mesh).await }
            _ => Err(err("Unknown mesh protocol operation.")),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(seed: &str, operation: &str, fields: Value) -> Value {
        let mut value = json!({"operation":operation,"deviceSeed":seed});
        value
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        crate::call(&value).unwrap()
    }

    #[test]
    fn native_bridge_transfers_verified_chunks_and_revokes_exact_peers() {
        use bluefin_mesh_connect::{device_link::Peer, native::DeviceIdentity};
        use std::time::{SystemTime, UNIX_EPOCH};
        let executor = mesh_connection::runtime().unwrap();
        let identity = DeviceIdentity::generate().unwrap();
        let seed = mesh_connection::hex(&*identity.export_seed());
        let remote_identity = DeviceIdentity::generate().unwrap();
        // The cloud test host cannot query wildcard interfaces. The actual
        // bridge and PQ services are exercised with explicit loopback custody;
        // installed-host qualification covers Start's wildcard bind separately.
        let (local, remote) = executor.block_on(async {
            (
                MeshRuntime::start(&identity, "127.0.0.1:0".parse().unwrap(), vec![])
                    .await
                    .unwrap(),
                MeshRuntime::start(&remote_identity, "127.0.0.1:0".parse().unwrap(), vec![])
                    .await
                    .unwrap(),
            )
        });
        let local_route = executor.block_on(local.status()).unwrap().gossip_address;
        let remote_route = executor.block_on(remote.status()).unwrap().gossip_address;
        let remote_peer = Peer {
            endpoint_id: remote_route.endpoint_id,
            certificate_sha256: remote_route.server_certificate_sha256,
        };
        let local_peer = Peer {
            endpoint_id: local_route.endpoint_id,
            certificate_sha256: local_route.server_certificate_sha256,
        };
        let local = Arc::new(local);
        assert!(ACTIVE
            .lock()
            .unwrap()
            .replace(Active {
                owner: identity.certificate_sha256(),
                relays: vec![],
                mesh: local.clone()
            })
            .is_none());
        let remote_route = PeerRoute {
            peer: remote_peer,
            relay_urls: remote_route.relay_urls,
            direct_addresses: remote_route.direct_addresses,
        };
        let local_route = PeerRoute {
            peer: local_peer,
            relay_urls: local_route.relay_urls,
            direct_addresses: local_route.direct_addresses,
        };
        let paired = request(&seed, "meshProtocolsPeers", json!({"peers":[remote_route]}));
        assert_eq!(paired["peers"].as_array().unwrap().len(), 1);
        assert!(paired["topics"].as_array().unwrap().is_empty());
        assert!(paired["grants"].as_array().unwrap().is_empty());
        assert_eq!(paired["max_import_bytes"], MAX_IMPORT_BYTES);
        executor
            .block_on(remote.set_peers(vec![local_route]))
            .unwrap();
        let bytes = vec![3; 30_000];
        let imported = request(
            &seed,
            "meshProtocolsImport",
            json!({"data":STANDARD.encode(&bytes)}),
        );
        let expires = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
            + 60_000;
        let share: BlobShare = serde_json::from_value(request(&seed,"meshProtocolsGrant",json!({"peerEndpoint":mesh_connection::hex(&remote_peer.endpoint_id),"hash":imported["hash"],"expiresMs":expires,"transferBudgetBytes":100_000}))).unwrap();
        assert_eq!(
            executor.block_on(remote.fetch_range(&share, 0)).unwrap(),
            bytes[..16_384]
        );
        let received = executor.block_on(async {
            let hash = remote.import_owned(vec![8; 100]).await.unwrap();
            remote
                .grant(local_peer.endpoint_id, hash, expires, 1000)
                .await
                .unwrap()
        });
        let result = request(
            &seed,
            "meshProtocolsFetch",
            json!({"share":received,"offset":0}),
        );
        assert_eq!(
            STANDARD.decode(result["data"].as_str().unwrap()).unwrap(),
            vec![8; 100]
        );
        assert_eq!(result["verified"], true);
        assert_eq!(
            request(
                &seed,
                "meshProtocolsRevoke",
                json!({"grantId":mesh_connection::hex(&share.grant_id)})
            )["revoked"],
            true
        );
        assert!(executor
            .block_on(remote.fetch_range(&share, 16_384))
            .is_err());
        request(
            &seed,
            "meshProtocolsRevokePeer",
            json!({"peerEndpoint":mesh_connection::hex(&remote_peer.endpoint_id)}),
        );
        assert!(crate::call(&json!({"operation":"meshProtocolsFetch","deviceSeed":seed,"share":received,"offset":0})).is_err(),"forget fences cached delivery");
        assert_eq!(
            request(&seed, "meshProtocolsStatus", json!({}))["peers"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            request(&seed, "meshProtocolsStop", json!({}))["stopped"],
            true
        );
        assert_eq!(
            request(&seed, "meshProtocolsStatus", json!({}))["running"],
            false
        );
        executor.block_on(remote.shutdown());
    }

    #[test]
    fn authority_decoration_and_unbounded_imports_are_rejected_before_runtime() {
        for key in [
            "mesh",
            "token",
            "server",
            "accountId",
            "password",
            "cookie",
            "clientPlatform",
            "path",
        ] {
            let mut value = json!({"operation":"meshProtocolsStatus","deviceSeed":"01".repeat(32)});
            value[key] = json!("unexpected");
            assert!(call(&value, "meshProtocolsStatus").is_err(), "{key}");
        }
        assert!(validate(&json!({"operation":"meshProtocolsImport","deviceSeed":"01".repeat(32),"data":"A".repeat(70_000)}), "meshProtocolsImport").is_err());
        assert!(validate(
            &json!({"operation":"meshProtocolsUnknown","deviceSeed":"01".repeat(32)}),
            "meshProtocolsUnknown"
        )
        .is_err());
    }
}
