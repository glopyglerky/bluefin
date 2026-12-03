//! Versioned onboarding messages. Account policy and consumption belong to
//! the live application owner; these types cannot authorize an invitation.
use crate::{ConnectInviteV1, Error, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
pub const VERSION: u16 = 1;
pub const MAX_FRAME_BYTES: usize = 65_536;
/// The installation control route has a bounded compact JSON import envelope.
pub const DEVICE_CONTROL_PATH: &str = "/Bluefin/Connect/Devices";
pub const DEVICE_CONTROL_MAX_BYTES: usize = 60_000;
pub const DEVICE_CONTROL_RESPONSE_MAX_BYTES: usize = 16 * 1024 * 1024;
pub const GOSSIP_SERVICE: &str = "bluefin/gossip/1";
pub const ML_DSA_65_PUBLIC_KEY_BYTES: usize = 1_952;
pub const ML_DSA_65_SIGNATURE_BYTES: usize = 3_309;

/// A fixed version envelope keeps future formats from being silently accepted.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope<T> {
    pub version: u16,
    pub body: T,
}
impl<T> Envelope<T> {
    pub fn new(body: T) -> Self {
        Self {
            version: VERSION,
            body,
        }
    }
    pub fn require_version(&self) -> Result<()> {
        if self.version != VERSION {
            return Err(Error::UnsupportedVersion);
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    DeviceEnroll {
        request_id: [u8; 32],
        invitation: ConnectInviteV1,
        device_label: String,
    },
    Begin {
        request_id: [u8; 32],
        invitation: ConnectInviteV1,
        device_public_key: Vec<u8>,
        device_label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_name: Option<String>,
    },
    Finish {
        request_id: [u8; 32],
        challenge_id: String,
        passkey_response: serde_json::Value,
        device_signature: Vec<u8>,
    },
}

/// Explicitly reconcile and retire one saved enrollment attempt without minting
/// a new session. A prior active grant is returned for exact recovery/revocation.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceEnrollResolutionRequest {
    #[serde(rename = "type")]
    kind: DeviceEnrollResolutionKind,
    /// The complete original enrollment body; its canonical digest stays unchanged.
    pub enrollment: Request,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DeviceEnrollResolutionKind {
    DeviceEnrollResolve,
}
impl DeviceEnrollResolutionRequest {
    /// Construct resolution only for an exact saved DeviceEnroll operation.
    ///
    /// # Errors
    /// Rejects any other operation or invalid original enrollment fields.
    pub fn new(enrollment: Request) -> Result<Self> {
        let value = Self {
            kind: DeviceEnrollResolutionKind::DeviceEnrollResolve,
            enrollment,
        };
        value.validate()?;
        Ok(value)
    }
    /// Check the complete nested operation before reaching durable storage.
    ///
    /// # Errors
    /// Rejects non-enrollment operations and malformed original bindings.
    pub fn validate(&self) -> Result<()> {
        if !matches!(self.enrollment, Request::DeviceEnroll { .. }) {
            return Err(Error::InvalidMessage);
        }
        self.enrollment.validate()
    }
}

/// Ephemeral native ceremony input. It is separate from receipted requests so
/// an account password can never enter a Begin/Finish digest or saved receipt.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasskeyOptionsRequest<Password> {
    #[serde(rename = "type")]
    kind: PasskeyOptionsKind,
    /// Correlates this response only; it never creates a session receipt.
    pub request_id: [u8; 32],
    /// The original device's live Begin challenge.
    pub challenge_id: String,
    /// Ephemeral account proof. Servers use their zeroizing secret type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<Password>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PasskeyOptionsKind {
    PasskeyOptions,
}
impl<Password> PasskeyOptionsRequest<Password> {
    /// Constructs an options request; call validate before transport dispatch.
    pub fn new(request_id: [u8; 32], challenge_id: String, password: Option<Password>) -> Self {
        Self {
            kind: PasskeyOptionsKind::PasskeyOptions,
            request_id,
            challenge_id,
            password,
        }
    }
    /// Validates correlation and claim identifiers independently of passwords.
    pub fn validate(&self) -> Result<()> {
        if !valid_id(&self.request_id) || !valid_challenge(&self.challenge_id) {
            return Err(Error::InvalidMessage);
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    /// Exact operation/key proof that no active grant remains. Only produced by
    /// the durable enrollment resolver, never from a generic transport failure.
    DeviceEnrollRejected {
        /// Identifier of the exact saved enrollment operation.
        request_id: [u8; 32],
        /// Canonical fingerprint of that complete original operation.
        request_hash: [u8; 32],
        /// The original one-use owner capability.
        invitation_id: [u8; 32],
        /// SHA-256 of the authenticated installation public key.
        device_fingerprint: [u8; 32],
    },
    BeginResult {
        request_id: [u8; 32],
        challenge_id: String,
        expires_at_unix_ms: u64,
        passkey_options: serde_json::Value,
        device_proof_message: String,
    },
    PasskeyOptionsResult {
        request_id: [u8; 32],
        challenge_id: String,
        passkey_options: serde_json::Value,
    },
    /// An immutable owner receipt proving this exact Finish issued no grant.
    /// Only this bound result permits a client to retire its prepared request.
    FinishRejected {
        request_id: [u8; 32],
        request_hash: [u8; 32],
        challenge_id: String,
        reason: FinishRejectionReason,
    },
    FinishResult {
        request_id: [u8; 32],
        /// An owner-defined public descriptor, never an unbound bearer token.
        session: serde_json::Value,
    },
    Error {
        request_id: [u8; 32],
        code: FailureCode,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishRejectionReason {
    AccountChanged,
    CredentialChanged,
    /// The account no longer permits connection; retire this unissued attempt.
    AccountUnavailable,
    /// The original claim expired without a grant; a new invitation is required.
    ClaimExpired,
}
impl Response {
    /// Verify a terminal no-active-grant proof from the pinned authenticated NAS.
    /// Generic Used, epoch or transport errors never satisfy this proof.
    ///
    /// # Errors
    /// Rejects a different operation, key, request digest, ID or invitation.
    pub fn verified_device_enroll_rejection(
        &self,
        request: &Request,
        device_public_key: &[u8],
    ) -> Result<bool> {
        let Self::DeviceEnrollRejected {
            request_id,
            request_hash,
            invitation_id,
            device_fingerprint,
        } = self
        else {
            return Ok(false);
        };
        let Request::DeviceEnroll {
            request_id: expected_id,
            invitation,
            ..
        } = request
        else {
            return Err(Error::InvalidMessage);
        };
        if device_public_key.len() != ML_DSA_65_PUBLIC_KEY_BYTES
            || request_id != expected_id
            || *request_hash != request.fingerprint()?
            || *invitation_id != invitation.invitation_id
            || *device_fingerprint != <[u8; 32]>::from(Sha256::digest(device_public_key))
        {
            return Err(Error::InvalidMessage);
        }
        Ok(true)
    }

    /// A transport error or a generic denial is never evidence of no grant.
    /// Call this only on a response from the pinned, authenticated owner.
    pub fn verified_finish_rejection(
        &self,
        request: &Request,
    ) -> Result<Option<FinishRejectionReason>> {
        let Self::FinishRejected {
            request_id,
            request_hash,
            challenge_id,
            reason,
        } = self
        else {
            return Ok(None);
        };
        let Request::Finish {
            request_id: expected_id,
            challenge_id: expected_challenge,
            ..
        } = request
        else {
            return Err(Error::InvalidMessage);
        };
        if request_id != expected_id
            || challenge_id != expected_challenge
            || *request_hash != request.fingerprint()?
        {
            return Err(Error::InvalidMessage);
        }
        Ok(Some(*reason))
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    Invalid,
    Expired,
    Used,
    Denied,
    RetryLater,
    /// The peer has no trusted distribution profile for in-app passkeys.
    NativeUnavailable,
}
fn valid_device_label(label: &str) -> bool {
    !label.is_empty() && label.len() <= 128 && !label.chars().any(char::is_control)
}
fn valid_id(id: &[u8; 32]) -> bool {
    *id != [0; 32]
}
fn valid_challenge(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
impl Request {
    /// Canonical digest used by the owner ledger and exact Finish outcome checks.
    /// Password/options requests cannot enter this type or its digest.
    pub fn fingerprint(&self) -> Result<[u8; 32]> {
        self.validate()?;
        Ok(Sha256::digest(serde_json::to_vec(self).map_err(|_| Error::InvalidMessage)?).into())
    }
    pub fn request_id(&self) -> [u8; 32] {
        match self {
            Self::Begin { request_id, .. }
            | Self::Finish { request_id, .. }
            | Self::DeviceEnroll { request_id, .. } => *request_id,
        }
    }
    /// Call after decoding, before invoking the account owner.
    pub fn validate(&self) -> Result<()> {
        if !valid_id(&self.request_id()) {
            return Err(Error::InvalidMessage);
        }
        match self {
            Self::DeviceEnroll {
                invitation,
                device_label,
                ..
            } => {
                invitation.validate()?;
                if !matches!(
                    invitation.intent,
                    crate::InviteIntent::DeviceApproval | crate::InviteIntent::DeviceConnect
                ) || !valid_device_label(device_label)
                {
                    return Err(Error::InvalidMessage);
                }
            }
            Self::Begin {
                invitation,
                device_public_key,
                device_label,
                account_name,
                ..
            } => {
                invitation.validate()?;
                if matches!(
                    invitation.intent,
                    crate::InviteIntent::DeviceApproval | crate::InviteIntent::DeviceConnect
                ) {
                    return Err(Error::InvalidMessage);
                }
                if let Some(name) = account_name
                    && (invitation.intent == crate::InviteIntent::Login
                        || name.is_empty()
                        || name.len() > 64
                        || name.chars().any(char::is_control))
                {
                    return Err(Error::InvalidMessage);
                }
                if device_public_key.len() != ML_DSA_65_PUBLIC_KEY_BYTES
                    || !valid_device_label(device_label)
                {
                    return Err(Error::InvalidMessage);
                }
            }
            Self::Finish {
                challenge_id,
                device_signature,
                passkey_response,
                ..
            } => {
                if !valid_challenge(challenge_id)
                    || device_signature.len() != ML_DSA_65_SIGNATURE_BYTES
                    || !passkey_response.is_object()
                {
                    return Err(Error::InvalidMessage);
                }
            }
        }
        Ok(())
    }
}
/// Serialization intentionally has no logging and never includes payloads in
/// an error. Framing bounds apply even to application-specific messages.
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::InvalidMessage)?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME_BYTES {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    if bytes.is_empty() || bytes.len() > MAX_FRAME_BYTES {
        return Err(Error::TooLarge);
    }
    serde_json::from_slice(bytes).map_err(|_| Error::InvalidMessage)
}

#[cfg(test)]
mod finish_rejection_tests {
    use super::*;
    fn finish() -> Request {
        Request::Finish {
            request_id: [1; 32],
            challenge_id: "a".repeat(64),
            passkey_response: serde_json::json!({"type":"public-key","response":{"signature":"signed"}}),
            device_signature: vec![2; ML_DSA_65_SIGNATURE_BYTES],
        }
    }
    fn rejection(request: &Request) -> Response {
        Response::FinishRejected {
            request_id: request.request_id(),
            request_hash: request.fingerprint().unwrap(),
            challenge_id: "a".repeat(64),
            reason: FinishRejectionReason::AccountChanged,
        }
    }
    #[test]
    fn finish_rejection_requires_exact_request_id_hash_and_challenge() {
        let request = finish();
        let rejected = rejection(&request);
        assert_eq!(
            rejected.verified_finish_rejection(&request).unwrap(),
            Some(FinishRejectionReason::AccountChanged)
        );
        for field in ["request_id", "request_hash", "challenge_id"] {
            let mut wire = serde_json::to_value(&rejected).unwrap();
            wire[field] = if field == "challenge_id" {
                serde_json::json!("b".repeat(64))
            } else {
                serde_json::json!(vec![9u8; 32])
            };
            let wrong: Response = serde_json::from_value(wire).unwrap();
            assert!(
                wrong.verified_finish_rejection(&request).is_err(),
                "{field}"
            );
        }
        let mut changed = finish();
        if let Request::Finish {
            passkey_response, ..
        } = &mut changed
        {
            *passkey_response = serde_json::json!({"different":"credential"});
        }
        assert!(rejected.verified_finish_rejection(&changed).is_err());
        let mut changed = finish();
        if let Request::Finish {
            device_signature, ..
        } = &mut changed
        {
            device_signature[0] ^= 1;
        }
        assert!(rejected.verified_finish_rejection(&changed).is_err());
        let encoded = serde_json::to_value(Envelope::new(rejected)).unwrap();
        assert_eq!(encoded["body"]["type"], "finish_rejected");
        assert_eq!(encoded["body"]["reason"], "account_changed");
    }
    #[test]
    fn generic_finish_errors_and_successes_never_prove_no_grant() {
        let request = finish();
        for code in [
            FailureCode::Denied,
            FailureCode::Used,
            FailureCode::Invalid,
            FailureCode::RetryLater,
        ] {
            assert_eq!(
                Response::Error {
                    request_id: request.request_id(),
                    code
                }
                .verified_finish_rejection(&request)
                .unwrap(),
                None
            );
        }
        assert_eq!(
            Response::FinishResult {
                request_id: request.request_id(),
                session: serde_json::json!({"kind":"session"})
            }
            .verified_finish_rejection(&request)
            .unwrap(),
            None
        );
        let mut malformed = serde_json::to_value(rejection(&request)).unwrap();
        malformed["reason"] = serde_json::json!("unknown");
        assert!(serde_json::from_value::<Response>(malformed).is_err());
    }

    #[test]
    fn claim_expired_is_a_bound_terminal_receipt_not_a_generic_expiry() {
        let request = finish();
        let rejected = Response::FinishRejected {
            request_id: request.request_id(),
            request_hash: request.fingerprint().unwrap(),
            challenge_id: "a".repeat(64),
            reason: FinishRejectionReason::ClaimExpired,
        };
        let wire = serde_json::to_value(&rejected).unwrap();
        assert_eq!(wire["reason"], "claim_expired");
        let restored: Response = serde_json::from_value(wire).unwrap();
        assert_eq!(
            restored.verified_finish_rejection(&request).unwrap(),
            Some(FinishRejectionReason::ClaimExpired)
        );
        assert_eq!(
            Response::Error {
                request_id: request.request_id(),
                code: FailureCode::Expired
            }
            .verified_finish_rejection(&request)
            .unwrap(),
            None
        );
        let mut changed = finish();
        if let Request::Finish { request_id, .. } = &mut changed {
            *request_id = [8; 32];
        }
        assert!(restored.verified_finish_rejection(&changed).is_err());
    }
}
