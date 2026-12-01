//! Only an authenticated, exact-request rejection can retire a prepared Finish.
//! The caller must commit the resulting journal with its existing CAS before
//! requesting fresh options or invoking a native credential provider.
use mesh_connect::protocol::{Envelope, FinishRejectionReason, Request, Response};
use serde_json::Value;

fn invalid() -> String {
    "The saved connection outcome could not be verified. Resume the exact saved request.".into()
}

pub(super) struct Rejection {
    wire: Value,
    request_id: [u8; 32],
    challenge: String,
    reason: FinishRejectionReason,
}

pub(super) fn verify(
    wire: &Value,
    expected_id: &[u8; 32],
    expected_challenge: &str,
    response: &Response,
) -> Result<Option<Rejection>, String> {
    let request: Envelope<Request> = serde_json::from_value(wire.clone()).map_err(|_| invalid())?;
    request.require_version().map_err(|_| invalid())?;
    request.body.validate().map_err(|_| invalid())?;
    let Request::Finish {
        request_id,
        challenge_id,
        ..
    } = &request.body
    else {
        return Err(invalid());
    };
    if request_id != expected_id || challenge_id != expected_challenge {
        return Err(invalid());
    }
    let Some(reason) = response
        .verified_finish_rejection(&request.body)
        .map_err(|_| invalid())?
    else {
        return Ok(None);
    };
    Ok(Some(Rejection {
        wire: wire.clone(),
        request_id: *request_id,
        challenge: challenge_id.clone(),
        reason,
    }))
}

impl Rejection {
    pub(super) fn terminal(&self) -> bool {
        matches!(
            &self.reason,
            FinishRejectionReason::AccountUnavailable | FinishRejectionReason::ClaimExpired
        )
    }

    pub(super) fn expired(&self) -> bool {
        matches!(&self.reason, FinishRejectionReason::ClaimExpired)
    }

    pub(super) fn require_current(
        &self,
        request_id: &[u8; 32],
        challenge: &str,
        finish: &Option<Value>,
    ) -> Result<(), String> {
        if request_id != &self.request_id
            || challenge != self.challenge
            || finish.as_ref() != Some(&self.wire)
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn rotate(
        self,
        request_id: &mut [u8; 32],
        challenge: &str,
        finish: &mut Option<Value>,
        native_options: &mut Option<Value>,
        fresh_id: [u8; 32],
    ) -> Result<(), String> {
        self.require_current(request_id, challenge, finish)?;
        if self.terminal() || fresh_id == [0; 32] || fresh_id == *request_id {
            return Err(invalid());
        }
        *request_id = fresh_id;
        *finish = None;
        *native_options = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mesh_connect::protocol::{FailureCode, ML_DSA_65_SIGNATURE_BYTES};
    use serde_json::json;

    fn fixture(reason: FinishRejectionReason) -> (Value, Response) {
        let request = Request::Finish {
            request_id: [3; 32],
            challenge_id: "a".repeat(64),
            passkey_response: json!({"type":"public-key","response":{"signature":"synthetic"}}),
            device_signature: vec![9; ML_DSA_65_SIGNATURE_BYTES],
        };
        let response = Response::FinishRejected {
            request_id: request.request_id(),
            request_hash: request.fingerprint().unwrap(),
            challenge_id: "a".repeat(64),
            reason,
        };
        (
            serde_json::to_value(Envelope::new(request)).unwrap(),
            response,
        )
    }

    #[test]
    fn a_receipted_rejection_replaces_only_its_exact_finish_and_stale_options() {
        for reason in [
            FinishRejectionReason::AccountChanged,
            FinishRejectionReason::CredentialChanged,
        ] {
            let (wire, response) = fixture(reason);
            let proof = verify(&wire, &[3; 32], &"a".repeat(64), &response)
                .unwrap()
                .unwrap();
            let mut id = [3; 32];
            let mut finish = Some(wire);
            let mut options = Some(json!({"kind":"registration"}));
            proof
                .rotate(&mut id, &"a".repeat(64), &mut finish, &mut options, [4; 32])
                .unwrap();
            assert_eq!(id, [4; 32]);
            assert!(finish.is_none());
            assert!(options.is_none());
        }
    }

    #[test]
    fn generic_denial_expiry_or_used_never_proves_that_a_finish_issued_nothing() {
        let (wire, _) = fixture(FinishRejectionReason::AccountChanged);
        for code in [
            FailureCode::Denied,
            FailureCode::Expired,
            FailureCode::Used,
            FailureCode::RetryLater,
        ] {
            let response = Response::Error {
                request_id: [3; 32],
                code,
            };
            assert!(
                verify(&wire, &[3; 32], &"a".repeat(64), &response)
                    .unwrap()
                    .is_none()
            );
        }
        let success = Response::FinishResult {
            request_id: [3; 32],
            session: json!({"kind":"session"}),
        };
        assert!(
            verify(&wire, &[3; 32], &"a".repeat(64), &success)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn substituted_request_hash_id_or_challenge_cannot_retire_a_finish() {
        let (wire, _) = fixture(FinishRejectionReason::AccountChanged);
        let request: Envelope<Request> = serde_json::from_value(wire.clone()).unwrap();
        let expected_hash = request.body.fingerprint().unwrap();
        for (id, hash, challenge) in [
            ([4; 32], expected_hash, "a".repeat(64)),
            ([3; 32], [7; 32], "a".repeat(64)),
            ([3; 32], expected_hash, "b".repeat(64)),
        ] {
            let response = Response::FinishRejected {
                request_id: id,
                request_hash: hash,
                challenge_id: challenge,
                reason: FinishRejectionReason::AccountChanged,
            };
            assert!(verify(&wire, &[3; 32], &"a".repeat(64), &response).is_err());
        }
    }

    #[test]
    fn rejection_of_an_old_request_cannot_clear_a_newer_journal() {
        let (wire, response) = fixture(FinishRejectionReason::AccountChanged);
        let proof = verify(&wire, &[3; 32], &"a".repeat(64), &response)
            .unwrap()
            .unwrap();
        let mut id = [4; 32];
        let mut newer = wire.clone();
        newer["body"]["request_id"] = serde_json::to_value([4u8; 32]).unwrap();
        let mut finish = Some(newer.clone());
        let mut options = Some(json!({"kind":"assertion"}));
        assert!(
            proof
                .rotate(&mut id, &"a".repeat(64), &mut finish, &mut options, [5; 32])
                .is_err()
        );
        assert_eq!(id, [4; 32]);
        assert_eq!(finish, Some(newer));
        assert_eq!(options, Some(json!({"kind":"assertion"})));
    }

    #[test]
    fn failed_id_allocation_leaves_all_recovery_state_intact() {
        for next in [[0; 32], [3; 32]] {
            let (wire, response) = fixture(FinishRejectionReason::AccountChanged);
            let proof = verify(&wire, &[3; 32], &"a".repeat(64), &response)
                .unwrap()
                .unwrap();
            let mut id = [3; 32];
            let mut finish = Some(wire.clone());
            let mut options = Some(json!({"kind":"registration"}));
            assert!(
                proof
                    .rotate(&mut id, &"a".repeat(64), &mut finish, &mut options, next)
                    .is_err()
            );
            assert_eq!(id, [3; 32]);
            assert_eq!(finish, Some(wire));
            assert_eq!(options, Some(json!({"kind":"registration"})));
        }
    }

    #[test]
    fn account_unavailable_proves_retirement_but_never_a_new_ceremony() {
        let (wire, response) = fixture(FinishRejectionReason::AccountUnavailable);
        let proof = verify(&wire, &[3; 32], &"a".repeat(64), &response)
            .unwrap()
            .unwrap();
        assert!(proof.terminal());
        proof
            .require_current(&[3; 32], &"a".repeat(64), &Some(wire.clone()))
            .unwrap();
        assert!(
            proof
                .require_current(&[4; 32], &"a".repeat(64), &Some(wire.clone()))
                .is_err()
        );
        let mut id = [3; 32];
        let mut finish = Some(wire.clone());
        let mut options = Some(json!({"kind":"registration"}));
        assert!(
            proof
                .rotate(&mut id, &"a".repeat(64), &mut finish, &mut options, [4; 32])
                .is_err()
        );
        assert_eq!(finish, Some(wire));
    }
    #[test]
    fn an_expired_claim_retires_only_with_its_exact_no_grant_receipt() {
        let (wire, response) = fixture(FinishRejectionReason::ClaimExpired);
        let proof = verify(&wire, &[3; 32], &"a".repeat(64), &response)
            .unwrap()
            .unwrap();
        assert!(proof.terminal());
        assert!(proof.expired());
        proof
            .require_current(&[3; 32], &"a".repeat(64), &Some(wire.clone()))
            .unwrap();
        assert!(
            proof
                .require_current(&[4; 32], &"a".repeat(64), &Some(wire.clone()))
                .is_err()
        );
        let mut id = [3; 32];
        let mut finish = Some(wire.clone());
        let mut options = Some(json!({"kind":"registration"}));
        assert!(
            proof
                .rotate(&mut id, &"a".repeat(64), &mut finish, &mut options, [4; 32])
                .is_err()
        );
        assert_eq!(id, [3; 32]);
        assert_eq!(finish, Some(wire));
    }
}
