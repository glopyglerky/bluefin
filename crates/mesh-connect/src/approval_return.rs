//! Receiver-bound approval return. This service carries an invitation, never a session.
use crate::{ConnectInvite, DeviceApprovalRequest, Error, InviteIntent, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The separate application protocol for approval return only.
pub const SERVICE: &str = crate::approval_request::RETURN_SERVICE;
pub(crate) const MAX_CONNECTIONS: usize = 4;

/// Canonical code hash exposed by both issuance and delivery receipts.
///
/// # Errors
/// Returns an encoding error if the invitation is invalid.
pub fn approval_hash(invite: &ConnectInvite) -> Result<[u8; 32]> {
    Ok(Sha256::digest(invite.to_code()?.as_bytes()).into())
}

/// Exact receiver journal entry. The sender's two authenticated identities are pinned.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Delivery {
    #[serde(with = "hex32")]
    /// Canonical BR2 text digest.
    pub request_hash: [u8; 32],
    #[serde(with = "hex32")]
    /// Sender-owned identifier retained for all retries of this delivery.
    pub delivery_id: [u8; 32],
    #[serde(with = "hex32")]
    /// Canonical receiver-bound MC1 text digest.
    pub approval_hash: [u8; 32],
    /// Canonical grouped DeviceApproval MC1; never a session descriptor.
    pub code: String,
    #[serde(with = "hex32")]
    /// SHA-256 of the receiving installation ML-DSA public key.
    pub recipient_fingerprint: [u8; 32],
    #[serde(with = "hex32")]
    /// Authenticated separated sender routing key.
    pub sender_endpoint_id: [u8; 32],
    #[serde(with = "hex32")]
    /// Authenticated sender ML-DSA certificate pin.
    pub sender_certificate_sha256: [u8; 32],
}
impl Delivery {
    /// Verify a saved journal even after its original deadline has passed.
    /// This never permits a new delivery or enrollment after expiry.
    ///
    /// # Errors
    /// Rejects unbound, noncanonical or mismatched approval deliveries.
    pub fn validate_bindings(&self, request: &DeviceApprovalRequest) -> Result<()> {
        request.validate()?;
        let invite = ConnectInvite::parse(&self.code)?;
        invite.require_service("bluefin/connect/1")?;
        invite.validate()?;
        if request.return_invitation.is_none()
            || self.request_hash != request.request_hash()?
            || self.delivery_id == [0; 32]
            || self.recipient_fingerprint != request.recipient_fingerprint
            || self.sender_endpoint_id == [0; 32]
            || self.sender_certificate_sha256 == [0; 32]
            || invite.intent != InviteIntent::DeviceApproval
            || invite.expires_at_unix_ms <= request.issued_at_unix_ms
            || invite.expires_at_unix_ms > request.expires_at_unix_ms
            || invite.account_hint.is_none()
            || self.code != invite.to_code()?
            || self.approval_hash != approval_hash(&invite)?
        {
            return Err(Error::Authentication);
        }
        Ok(())
    }

    /// Validate bindings and both live deadlines before any network delivery.
    ///
    /// # Errors
    /// Also rejects expired request or approval capabilities.
    pub fn validate(&self, request: &DeviceApprovalRequest, now: u64) -> Result<()> {
        self.validate_bindings(request)?;
        request.validate_at(now)?;
        ConnectInvite::parse(&self.code)?.validate_at(now)
    }
}

/// Receiver state is observable without granting enrollment or exposing a session.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiveState {
    /// No delivery has reserved this request.
    Waiting,
    /// A delivery is present but not durably saved.
    Received,
    /// The receiver saved the exact enrollment operation.
    Persisted,
    /// The sender confirmed the durable receipt.
    Acknowledged,
    /// The original request deadline passed.
    Expired,
    /// The local owner cancelled this listener.
    Cancelled,
}
/// Local receiver observation; it grants no account authority.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Current state; only Persisted or Acknowledged proves a durable receiver save.
    pub state: ReceiveState,
    /// The exact reserved delivery, retained even after cancellation or expiry.
    pub delivery: Option<Delivery>,
}

/// A persisted receipt means the receiver saved the exact enrollment operation.
/// Acknowledged additionally means the sender confirmed reading that receipt.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryState {
    /// The receiver has not yet confirmed its durable journal.
    Pending,
    /// The receiver saved the exact enrollment operation.
    Persisted,
    /// The sender confirmed the durable receipt.
    Acknowledged,
}
/// Authenticated response bound to exactly one request and approval.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Receipt {
    #[serde(with = "hex32")]
    /// Canonical BR2 text digest.
    pub request_hash: [u8; 32],
    #[serde(with = "hex32")]
    /// Sender-owned identifier retained for all retries of this delivery.
    pub delivery_id: [u8; 32],
    #[serde(with = "hex32")]
    /// Canonical receiver-bound MC1 text digest.
    pub approval_hash: [u8; 32],
    /// Current state; only Persisted or Acknowledged proves a durable receiver save.
    pub state: DeliveryState,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Offer,
    Acknowledge,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Claim {
    pub invitation_id: [u8; 32],
    pub secret: [u8; 32],
    /// The exact reserved delivery, retained even after cancellation or expiry.
    pub delivery: Delivery,
    pub action: Action,
}

pub(crate) struct Enrollment {
    state: ReceiveState,
    delivery: Option<Delivery>,
}
impl Enrollment {
    pub(crate) fn new(
        request: &DeviceApprovalRequest,
        saved: Option<Delivery>,
        now: u64,
    ) -> Result<Self> {
        if let Some(delivery) = &saved {
            delivery.validate(request, now)?;
        }
        Ok(Self {
            state: if saved.is_some() {
                ReceiveState::Persisted
            } else {
                ReceiveState::Waiting
            },
            delivery: saved,
        })
    }

    pub(crate) fn status(&self, expired: bool) -> Status {
        let state = if self.state == ReceiveState::Cancelled {
            ReceiveState::Cancelled
        } else if expired {
            ReceiveState::Expired
        } else {
            self.state
        };
        Status {
            state,
            delivery: self.delivery.clone(),
        }
    }

    pub(crate) fn accept(&mut self, delivery: Delivery, action: Action) -> Result<Receipt> {
        if self.state == ReceiveState::Cancelled {
            return Err(Error::Closed);
        }
        if let Some(saved) = &self.delivery {
            if saved != &delivery {
                return Err(Error::Authentication);
            }
        } else if matches!(action, Action::Offer) {
            self.delivery = Some(delivery.clone());
            self.state = ReceiveState::Received;
        } else {
            return Err(Error::Authentication);
        }
        if matches!(action, Action::Acknowledge)
            && matches!(
                self.state,
                ReceiveState::Persisted | ReceiveState::Acknowledged
            )
        {
            self.state = ReceiveState::Acknowledged;
        }
        let state = match self.state {
            ReceiveState::Received => DeliveryState::Pending,
            ReceiveState::Persisted => DeliveryState::Persisted,
            ReceiveState::Acknowledged => DeliveryState::Acknowledged,
            _ => return Err(Error::Authentication),
        };
        Ok(Receipt {
            request_hash: delivery.request_hash,
            delivery_id: delivery.delivery_id,
            approval_hash: delivery.approval_hash,
            state,
        })
    }

    pub(crate) fn persisted(&mut self, saved: &Delivery) -> Result<()> {
        if self.delivery.as_ref() != Some(saved) || self.state == ReceiveState::Cancelled {
            return Err(Error::Authentication);
        }
        if self.state == ReceiveState::Received {
            self.state = ReceiveState::Persisted;
        }
        Ok(())
    }

    pub(crate) fn cancel(&mut self) {
        self.state = ReceiveState::Cancelled;
    }
}

mod hex32 {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(value: &[u8; 32], serializer: S) -> Result<S::Ok, S::Error> {
        use std::fmt::Write;
        let mut text = String::with_capacity(64);
        for byte in value {
            write!(text, "{byte:02x}").map_err(serde::ser::Error::custom)?;
        }
        serializer.serialize_str(&text)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 32], D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.len() != 64
            || !text
                .bytes()
                .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
        {
            return Err(serde::de::Error::custom("expected lowercase 32-byte hex"));
        }
        let mut output = [0; 32];
        for (index, byte) in output.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)
                .map_err(serde::de::Error::custom)?;
        }
        Ok(output)
    }
}
