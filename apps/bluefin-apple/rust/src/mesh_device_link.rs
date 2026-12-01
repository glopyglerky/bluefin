//! Journal-aware standalone invitations for native client adapters.

use crate::{err, mesh_connection, text, Result};
use bluefin_mesh_connect::{
    native::device_link::{self, ClaimAction, DeviceLinkHost, IssueState, IssueStatus, Peer},
    ConnectInvite,
};
use serde_json::{json, Value};
use std::sync::Mutex;

enum Session {
    Open(DeviceLinkHost),
    Settled(IssueStatus),
}

impl Session {
    fn status(&self) -> Result<IssueStatus> {
        match self {
            Self::Open(host) => host.status().map_err(|_| unavailable()),
            Self::Settled(status) => Ok(*status),
        }
    }

    fn response(&self) -> Result<Value> {
        let status = self.status()?;
        let mut result = json!(status);
        if let Self::Open(host) = self {
            let invite = host.invitation();
            result["expiresAtUnixMs"] = json!(invite.expires_at_unix_ms);
            if matches!(status.state, IssueState::Issued) {
                let code = invite.to_code().map_err(|_| unavailable())?;
                result["invitation"] = json!({
                    "code": code,
                    "link": format!("bluefin://connect/{code}"),
                    "handle": mesh_connection::hex(&invite.invitation_id),
                    "singleUse": true,
                    "expiresAtUnixMs": invite.expires_at_unix_ms,
                    "intent": "deviceLink",
                });
            }
        }
        Ok(result)
    }
}

struct Active {
    owner: [u8; 32],
    request_id: [u8; 16],
    session: Session,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

fn unavailable() -> String {
    err("Bluefin could not complete the device link.")
}

fn state(state: &str) -> Value {
    json!({"state": state, "replaceable": false})
}

fn request_id(v: &Value) -> Result<[u8; 16]> {
    let value = text(v, "requestId")?;
    if value.len() != 32
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(err("Invalid device link request ID."));
    }
    let mut id = [0; 16];
    for (index, byte) in id.iter_mut().enumerate() {
        *byte =
            u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).map_err(|_| unavailable())?;
    }
    if id == [0; 16] {
        return Err(err("Invalid device link request ID."));
    }
    Ok(id)
}

pub(super) fn call(v: &Value, operation: &str) -> Result<Value> {
    let identity = mesh_connection::identity(v)?;
    let owner = identity.certificate_sha256();
    let runtime = mesh_connection::runtime()?;
    let request_id = request_id(v)?;

    let action = match operation {
        "meshDeviceLinkClaimPrepare" => Some(ClaimAction::Prepare),
        "meshDeviceLinkClaimConfirm" => Some(ClaimAction::Confirm),
        "meshDeviceLinkClaimAcknowledge" => Some(ClaimAction::Acknowledge),
        _ => None,
    };
    if let Some(action) = action {
        let invite = ConnectInvite::parse(text(v, "code")?)
            .map_err(|_| err("This is not a valid Bluefin connection code."))?;
        let policy = mesh_connection::policy(v)?;
        return claim_response(runtime.block_on(device_link::claim(
            &invite, &identity, policy, request_id, action,
        )));
    }

    let mut active = ACTIVE.lock().map_err(|_| unavailable())?;
    let matching = active
        .as_ref()
        .is_some_and(|slot| slot.owner == owner && slot.request_id == request_id);
    match operation {
        "meshDeviceLinkIssue" => {
            if matching {
                return active.as_ref().ok_or_else(unavailable)?.session.response();
            }
            if let Some(slot) = active.as_ref() {
                if slot.owner != owner || !slot.session.status()?.replaceable {
                    return Ok(state("busy"));
                }
            }
            if let Some(Active {
                session: Session::Open(host),
                ..
            }) = active.take()
            {
                runtime.block_on(host.retire());
            }
            let relays: Vec<String> =
                serde_json::from_value(v["relayAllowlist"].clone()).map_err(|_| unavailable())?;
            let host = match runtime.block_on(DeviceLinkHost::issue(
                &identity,
                ([0, 0, 0, 0], 0).into(),
                relays,
            )) {
                Ok(host) => host,
                Err(_) => return Ok(state("unavailable")),
            };
            let session = Session::Open(host);
            let response = session.response()?;
            *active = Some(Active {
                owner,
                request_id,
                session,
            });
            Ok(response)
        }
        "meshDeviceLinkStatus" => {
            if matching {
                active.as_ref().ok_or_else(unavailable)?.session.response()
            } else {
                Ok(state("unavailable"))
            }
        }
        "meshDeviceLinkRetire" => {
            if !matching {
                return Ok(state("unavailable"));
            }
            let saved: Option<Peer> =
                serde_json::from_value(v["savedPeer"].clone()).map_err(|_| unavailable())?;
            let slot = active.as_mut().ok_or_else(unavailable)?;
            if let Session::Open(host) = &slot.session {
                let status = host.seal(saved).map_err(|_| unavailable())?;
                if status.replaceable {
                    let old = std::mem::replace(&mut slot.session, Session::Settled(status));
                    if let Session::Open(host) = old {
                        runtime.block_on(host.retire());
                    }
                }
            } else if let Some(peer) = saved {
                if slot.session.status()?.peer != Some(peer) {
                    return Err(unavailable());
                }
            }
            slot.session.response()
        }
        _ => Err(unavailable()),
    }
}

// A failed network exchange does not establish that the remote listener is
// absent. Preserve an adapter's uncertain receipt so the same request can retry.
// Only local invitation expiry is a terminal claim result.
fn claim_response(
    result: bluefin_mesh_connect::Result<(device_link::ClaimState, Peer)>,
) -> Result<Value> {
    match result {
        Ok((state, peer)) => Ok(json!({"state": state, "peer": peer})),
        Err(bluefin_mesh_connect::Error::Expired) => Ok(state("expired")),
        Err(_) => Err(unavailable()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncertain_claim_delivery_never_reports_a_missing_host() {
        for error in [
            bluefin_mesh_connect::Error::Timeout,
            bluefin_mesh_connect::Error::Closed,
            bluefin_mesh_connect::Error::Authentication,
        ] {
            assert!(claim_response(Err(error)).is_err());
        }
        let expired = claim_response(Err(bluefin_mesh_connect::Error::Expired)).unwrap();
        assert_eq!(expired["state"], "expired");
        assert!(expired.get("peer").is_none());
        let peer = Peer {
            endpoint_id: [1; 32],
            certificate_sha256: [2; 32],
        };
        let confirmed = claim_response(Ok((device_link::ClaimState::Confirmed, peer))).unwrap();
        assert_eq!(confirmed["state"], "confirmed");
        assert_eq!(confirmed["peer"], json!(peer));
    }
}
