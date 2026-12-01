//! Durable no-grant outcomes for exact native Finish requests.
//! A generic error, missing active session, or failed receipt replay proves
//! nothing about historical issuance and must never enter this path.
use super::{
    ApiError, Ceremony, Envelope, MAX_RECORDS, Pending, Request, Response, Row, Service, Value,
    credential_state, digest, failed, guid_to_db, json, storage,
};
use bluefin_mesh_connect::protocol::FinishRejectionReason;

fn reset_claim(pending: &mut Pending, request_id: [u8; 32], request_hash: [u8; 32]) {
    if !pending.native || pending.finish_attempt != Some((request_id, request_hash)) {
        return;
    }
    let user = match &pending.ceremony {
        Ceremony::VerifyAccount { user }
        | Ceremony::EnrollLogin { user, .. }
        | Ceremony::Login { user, .. } => *user,
        Ceremony::Signup { .. } => return,
    };
    // Current Options will either verify the changed account or select its
    // newly registered key. Never reuse the rejected registration challenge.
    pending.replace_ceremony(
        Ceremony::VerifyAccount { user },
        "account_verification",
        &json!({"publicKey":null}),
    );
}

impl Service {
    /// Reconcile cancellation after COMMIT but before the in-memory reset.
    /// Replaying an old tombstone may never reset a newer prepared Finish.
    pub(super) async fn reconcile_finish_rejection(
        &self,
        peer: &[u8],
        request: &Request,
        reason: FinishRejectionReason,
    ) -> Result<(), ApiError> {
        let Request::Finish {
            request_id,
            challenge_id,
            ..
        } = request
        else {
            return Err(failed());
        };
        let hash = request.fingerprint().map_err(|_| failed())?;
        let mut pending = self.pending.lock().await;
        if reason == FinishRejectionReason::ClaimExpired {
            if pending
                .get(challenge_id)
                .is_some_and(|claim| claim.peer == peer)
            {
                pending.remove(challenge_id);
            }
            return Ok(());
        }
        if let Some(claim) = pending
            .get_mut(challenge_id)
            .filter(|claim| claim.peer == peer)
        {
            reset_claim(claim, *request_id, hash);
        }
        Ok(())
    }

    /// Takes the same writer transaction that observed the definitive change.
    /// The request ID shares the success-receipt primary key, so no later grant
    /// can replace this outcome, and no already issued receipt can be reclassified.
    pub(super) async fn reject_native_finish(
        &self,
        mut tx: sqlx::Transaction<'_, sqlx::Sqlite>,
        pending: &mut Pending,
        request_id: [u8; 32],
        request_hash: [u8; 32],
        challenge: &str,
        reason: FinishRejectionReason,
    ) -> Result<Value, ApiError> {
        if !pending.native
            || pending.finish_attempt != Some((request_id, request_hash))
            || pending.response["body"]["challenge_id"].as_str() != Some(challenge)
        {
            return Err(failed());
        }
        let user = match &pending.ceremony {
            Ceremony::EnrollLogin { user, .. } | Ceremony::Login { user, .. } => *user,
            _ => return Err(failed()),
        };
        self.live_tx(&mut tx).await?;
        // Recheck the reason under this writer fence. This owner never turns an
        // arbitrary WebAuthn/storage/transport error into permission to clear.
        let definitive = match reason {
            FinishRejectionReason::ClaimExpired => return Err(failed()),
            FinishRejectionReason::AccountChanged => {
                let Ceremony::EnrollLogin {
                    credential_state: verified,
                    ..
                } = &pending.ceremony
                else {
                    return Err(failed());
                };
                let account = sqlx::query(
                    "SELECT Username,AuthenticationProviderId,Password FROM Users WHERE Id=?",
                )
                .bind(guid_to_db(user))
                .fetch_optional(&mut *tx)
                .await
                .map_err(storage)?
                .ok_or_else(failed)?;
                credential_state(
                    account.get::<&str, _>("Username"),
                    account.get::<&str, _>("AuthenticationProviderId"),
                    account.get::<Option<&str>, _>("Password"),
                ) != *verified
            }
            FinishRejectionReason::CredentialChanged => {
                if !matches!(pending.ceremony, Ceremony::EnrollLogin { .. }) {
                    return Err(failed());
                }
                sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM BluefinPasskeys WHERE UserId=? AND RelyingPartyId=? AND NativeServerIdentity=? AND NativeAccountBinding IS NOT NULL)")
                    .bind(guid_to_db(user)).bind(self.relying_party(true)?).bind(self.address.identity())
                    .fetch_one(&mut *tx).await.map_err(storage)?
            }
            FinishRejectionReason::AccountUnavailable => {
                use ferrofin_db::enums::PermissionKind;
                !sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM Users u WHERE u.Id=? AND NOT EXISTS(SELECT 1 FROM Permissions p WHERE p.UserId=u.Id AND p.Kind=? AND p.Value!=0) AND EXISTS(SELECT 1 FROM Permissions p WHERE p.UserId=u.Id AND p.Kind=? AND p.Value!=0))")
                    .bind(guid_to_db(user)).bind(i32::from(PermissionKind::IsDisabled)).bind(i32::from(PermissionKind::EnableRemoteAccess))
                    .fetch_one(&mut *tx).await.map_err(storage)?
            }
        };
        if !definitive {
            return Err(failed());
        }
        let capsule = pending.invite.to_code().map_err(|_| failed())?;
        // Grant issuance atomically spends this invitation with OutcomeId and
        // its immutable receipt. The spend trigger forbids returning it to
        // claimed state. An absent active session alone is deliberately NOT
        // used: expired or revoked successful grants retain their success receipt.
        let unissued:bool=sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM BluefinMeshInvites i WHERE i.Id=? AND i.Epoch=? AND i.CapsuleHash=? AND i.Intent='login' AND i.UserId=? AND i.State='claimed' AND i.OutcomeId IS NULL AND i.ClaimedDevice=? AND i.ClaimRequestId=? AND i.ClaimRequestHash=? AND NOT EXISTS(SELECT 1 FROM BluefinMeshSignups s WHERE s.InvitationId=i.Id)) AND NOT EXISTS(SELECT 1 FROM BluefinMeshReceipts WHERE RequestId=?)")
            .bind(pending.invite.invitation_id.to_vec()).bind(self.epoch.to_vec()).bind(digest(capsule.as_bytes()).to_vec())
            .bind(guid_to_db(user)).bind(&pending.peer).bind(pending.begin_id.to_vec()).bind(pending.begin_hash.to_vec()).bind(request_id.to_vec())
            .fetch_one(&mut *tx).await.map_err(storage)?;
        if !unissued {
            return Err(failed());
        }
        let response = self
            .commit_finish_rejection(
                tx,
                &pending.peer,
                request_id,
                request_hash,
                challenge,
                reason,
            )
            .await?;
        reset_claim(pending, request_id, request_hash);
        Ok(response)
    }

    /// The caller owns the same writer transaction that proves no grant.
    /// The shared receipt primary key makes every committed outcome immutable.
    pub(super) async fn commit_finish_rejection(
        &self,
        mut tx: sqlx::Transaction<'_, sqlx::Sqlite>,
        peer: &[u8],
        request_id: [u8; 32],
        request_hash: [u8; 32],
        challenge: &str,
        reason: FinishRejectionReason,
    ) -> Result<Value, ApiError> {
        let response = serde_json::to_value(Envelope::new(Response::FinishRejected {
            request_id,
            request_hash,
            challenge_id: challenge.to_owned(),
            reason,
        }))
        .map_err(storage)?;
        let inserted=sqlx::query("INSERT INTO BluefinMeshReceipts(RequestId,DevicePublicKey,RequestHash,Response) SELECT ?,?,?,? WHERE (SELECT COUNT(*) FROM BluefinMeshReceipts)<?")
            .bind(request_id.to_vec()).bind(peer).bind(request_hash.to_vec()).bind(serde_json::to_string(&response).map_err(storage)?)
            .bind(MAX_RECORDS).execute(&mut *tx).await.map_err(storage)?.rows_affected();
        if inserted != 1 {
            return Err(ApiError::ServiceUnavailable(
                "The connection receipt store is full.".into(),
            ));
        }
        tx.commit().await.map_err(storage)?;
        Ok(response)
    }
}
