//! Shared one-use device enrollment state. A linked identity is not a media grant.
//! Native and browser transports use the same bounded wire messages and transitions.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const SERVICE: &str = "bluefin/device-link/2";
pub(crate) const LIFETIME: Duration = Duration::from_secs(180);
pub(crate) const MAX_CONNECTIONS: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peer {
    pub endpoint_id: [u8; 32],
    pub certificate_sha256: [u8; 32],
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimAction {
    Prepare,
    Confirm,
    Acknowledge,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Claim {
    pub(crate) invitation_id: [u8; 32],
    pub(crate) secret: [u8; 32],
    pub(crate) request_id: [u8; 16],
    pub(crate) action: ClaimAction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimState {
    Prepared,
    Pending,
    Confirmed,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Receipt {
    pub(crate) invitation_id: [u8; 32],
    pub(crate) request_id: [u8; 16],
    pub(crate) state: ClaimState,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct Reservation {
    pub(crate) peer: Peer,
    pub(crate) request_id: [u8; 16],
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Delivery {
    AwaitingSave,
    AwaitingReceipt,
    Delivered,
}

#[derive(Clone, Copy)]
pub(crate) enum Enrollment {
    Open,
    Prepared(Reservation),
    Confirmed(Reservation),
    Sealed,
    SealedPeer(Reservation, Delivery),
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueState {
    Issued,
    Used,
    Expired,
    Retired,
}

#[derive(Clone, Copy, Serialize)]
pub struct IssueStatus {
    pub state: IssueState,
    pub peer: Option<Peer>,
    pub replaceable: bool,
}

impl Enrollment {
    pub(crate) fn status(self, expired: bool) -> IssueStatus {
        let (state, peer, replaceable) = match self {
            Self::Open | Self::Prepared(_) if expired => (IssueState::Expired, None, true),
            Self::Open | Self::Prepared(_) => (IssueState::Issued, None, false),
            Self::Confirmed(claim) => (IssueState::Used, Some(claim.peer), false),
            Self::Sealed => (IssueState::Retired, None, true),
            Self::SealedPeer(claim, delivery) => (
                IssueState::Used,
                Some(claim.peer),
                delivery == Delivery::Delivered || expired && delivery == Delivery::AwaitingReceipt,
            ),
        };
        IssueStatus {
            state,
            peer,
            replaceable,
        }
    }

    pub(crate) fn seal(&mut self, saved_peer: Option<Peer>) -> Result<()> {
        match (*self, saved_peer) {
            (Self::SealedPeer(claim, Delivery::AwaitingSave), Some(peer)) if claim.peer == peer => {
                *self = Self::SealedPeer(claim, Delivery::AwaitingReceipt);
            }
            (Self::SealedPeer(claim, _), Some(peer)) if claim.peer == peer => {}
            (_, Some(_)) => return Err(Error::Authentication),
            (Self::Open | Self::Prepared(_), None) => *self = Self::Sealed,
            (Self::Confirmed(claim), None) => {
                *self = Self::SealedPeer(claim, Delivery::AwaitingSave)
            }
            (Self::Sealed | Self::SealedPeer(..), None) => {}
        }
        Ok(())
    }

    pub(crate) fn claim(
        &mut self,
        reservation: Reservation,
        action: ClaimAction,
    ) -> Result<ClaimState> {
        if matches!((*self, action), (Self::Open, ClaimAction::Prepare)) {
            *self = Self::Prepared(reservation);
        }
        let claim = match *self {
            Self::Prepared(claim) | Self::Confirmed(claim) | Self::SealedPeer(claim, _) => claim,
            Self::Open | Self::Sealed => return Err(Error::Authentication),
        };
        if claim != reservation {
            return Err(Error::Authentication);
        }
        match action {
            ClaimAction::Prepare => Ok(ClaimState::Prepared),
            ClaimAction::Confirm => match *self {
                Self::Prepared(_) => {
                    *self = Self::Confirmed(claim);
                    Ok(ClaimState::Pending)
                }
                Self::SealedPeer(_, Delivery::AwaitingReceipt | Delivery::Delivered) => {
                    Ok(ClaimState::Confirmed)
                }
                _ => Ok(ClaimState::Pending),
            },
            ClaimAction::Acknowledge => match *self {
                Self::SealedPeer(_, Delivery::AwaitingReceipt | Delivery::Delivered) => {
                    *self = Self::SealedPeer(claim, Delivery::Delivered);
                    Ok(ClaimState::Confirmed)
                }
                _ => Ok(ClaimState::Pending),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn reservation() -> Reservation {
        Reservation {
            peer: Peer {
                endpoint_id: [7; 32],
                certificate_sha256: [8; 32],
            },
            request_id: [9; 16],
        }
    }
    #[test]
    fn both_transports_require_saved_peer_before_confirmed_receipt() {
        let mut enrollment = Enrollment::Open;
        let claim = reservation();
        assert_eq!(
            enrollment.claim(claim, ClaimAction::Prepare).unwrap(),
            ClaimState::Prepared
        );
        assert_eq!(
            enrollment.claim(claim, ClaimAction::Confirm).unwrap(),
            ClaimState::Pending
        );
        enrollment.seal(None).unwrap();
        assert!(!enrollment.status(false).replaceable);
        assert_eq!(
            enrollment.claim(claim, ClaimAction::Confirm).unwrap(),
            ClaimState::Pending
        );
        assert_eq!(
            enrollment.claim(claim, ClaimAction::Acknowledge).unwrap(),
            ClaimState::Pending
        );
        enrollment.seal(Some(claim.peer)).unwrap();
        assert_eq!(
            enrollment.claim(claim, ClaimAction::Confirm).unwrap(),
            ClaimState::Confirmed
        );
        assert!(!enrollment.status(false).replaceable);
        assert_eq!(
            enrollment.claim(claim, ClaimAction::Acknowledge).unwrap(),
            ClaimState::Confirmed
        );
        assert!(enrollment.status(false).replaceable);
        assert_eq!(
            enrollment.claim(claim, ClaimAction::Acknowledge).unwrap(),
            ClaimState::Confirmed
        );
    }
    #[test]
    fn a_retry_requires_both_exact_authenticated_identities_and_request() {
        let mut enrollment = Enrollment::Open;
        let claim = reservation();
        enrollment.claim(claim, ClaimAction::Prepare).unwrap();
        for changed in [
            Reservation {
                request_id: [3; 16],
                ..claim
            },
            Reservation {
                peer: Peer {
                    endpoint_id: [3; 32],
                    ..claim.peer
                },
                ..claim
            },
            Reservation {
                peer: Peer {
                    certificate_sha256: [3; 32],
                    ..claim.peer
                },
                ..claim
            },
        ] {
            for action in [
                ClaimAction::Prepare,
                ClaimAction::Confirm,
                ClaimAction::Acknowledge,
            ] {
                assert!(matches!(
                    enrollment.claim(changed, action),
                    Err(Error::Authentication)
                ));
            }
        }
        assert_eq!(
            enrollment.claim(claim, ClaimAction::Confirm).unwrap(),
            ClaimState::Pending
        );
    }
    #[test]
    fn retirement_never_discards_a_confirmed_unsaved_peer_even_after_expiry() {
        let claim = reservation();
        let mut enrollment = Enrollment::Open;
        enrollment.claim(claim, ClaimAction::Prepare).unwrap();
        enrollment.claim(claim, ClaimAction::Confirm).unwrap();
        enrollment.seal(None).unwrap();
        let status = enrollment.status(true);
        assert_eq!(status.peer, Some(claim.peer));
        assert!(!status.replaceable);
        assert!(
            enrollment
                .seal(Some(Peer {
                    endpoint_id: [4; 32],
                    ..claim.peer
                }))
                .is_err()
        );
        enrollment.seal(Some(claim.peer)).unwrap();
        assert!(enrollment.status(true).replaceable);
    }
    #[test]
    fn retirement_winning_before_confirmation_cannot_enroll_a_peer() {
        let claim = reservation();
        let mut enrollment = Enrollment::Open;
        enrollment.claim(claim, ClaimAction::Prepare).unwrap();
        enrollment.seal(None).unwrap();
        assert!(enrollment.claim(claim, ClaimAction::Confirm).is_err());
        assert!(enrollment.status(false).peer.is_none());
        assert!(enrollment.status(false).replaceable);
    }
    #[test]
    fn wire_messages_keep_v2_shape_and_reject_additional_authority() {
        let claim = Claim {
            invitation_id: [1; 32],
            secret: [2; 32],
            request_id: [3; 16],
            action: ClaimAction::Prepare,
        };
        let mut encoded = serde_json::to_value(claim).unwrap();
        assert_eq!(encoded.as_object().unwrap().len(), 4);
        assert_eq!(encoded["action"], "prepare");
        let decoded: Claim = serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(decoded.request_id, [3; 16]);
        encoded["accountToken"] = "not-a-device-grant".into();
        assert!(serde_json::from_value::<Claim>(encoded).is_err());
        let receipt = Receipt {
            invitation_id: [1; 32],
            request_id: [3; 16],
            state: ClaimState::Pending,
        };
        assert_eq!(serde_json::to_value(receipt).unwrap()["state"], "pending");
    }
}
