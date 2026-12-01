//! An expired native claim can retire an unsent prepared Finish only after the
//! owner durably proves its original, device-bound claim issued no grant.
use super::{
    ApiError, FinishRejectionReason, Pending, Row, Service, Value, digest, failed, hex, now,
    storage, used, verify_device_signature,
};

impl Service {
    /// Commit native selection before publishing any native credential options.
    /// A legacy claim or a body that merely resembles a native credential is
    /// never enough evidence to authorize terminal recovery.
    pub(super) async fn mark_native_claim(&self, pending: &Pending) -> Result<(), ApiError> {
        if !pending.native || self.native_passkeys.is_none() {
            return Err(failed());
        }
        let challenge = pending.response["body"]["challenge_id"]
            .as_str()
            .ok_or_else(failed)?;
        let capsule = pending.invite.to_code().map_err(|_| failed())?;
        let mut tx = self
            .db
            .writer()
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        self.live_tx(&mut tx).await?;
        let changed=sqlx::query("UPDATE BluefinMeshInvites SET ClaimNativePasskey=1 WHERE Id=? AND Epoch=? AND CapsuleHash=? AND State='claimed' AND OutcomeId IS NULL AND ClaimedDevice=? AND ClaimRequestId=? AND ClaimRequestHash=? AND ClaimChallengeId=? AND ClaimExpires=? AND ClaimExpires>? AND Expires>? AND ClaimProofMessage=? AND ClaimServerIdentity=? AND ClaimAuthorityGeneration=? AND ClaimExpiredRequestId IS NULL")
            .bind(pending.invite.invitation_id.to_vec()).bind(self.epoch.to_vec()).bind(digest(capsule.as_bytes()).to_vec())
            .bind(&pending.peer).bind(pending.begin_id.to_vec()).bind(pending.begin_hash.to_vec()).bind(challenge)
            .bind(pending.expires).bind(now()).bind(now()).bind(&pending.proof)
            .bind(self.address.identity()).bind(i64::try_from(self.generation).map_err(storage)?)
            .execute(&mut *tx).await.map_err(storage)?.rows_affected();
        if changed != 1 {
            return Err(used());
        }
        tx.commit().await.map_err(storage)
    }

    pub(super) async fn reject_expired_native_finish(
        &self,
        peer: &[u8],
        request_id: [u8; 32],
        request_hash: [u8; 32],
        challenge: &str,
        signature: &[u8],
    ) -> Result<Value, ApiError> {
        let tx = self
            .db
            .writer()
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        self.reject_expired_native_finish_tx(
            tx,
            peer,
            request_id,
            request_hash,
            challenge,
            signature,
        )
        .await
    }

    /// Can also consume the writer transaction whose grant-time check observed
    /// expiry. This is a negative-only path: no prior epoch is made live again.
    pub(super) async fn reject_expired_native_finish_tx(
        &self,
        mut tx: sqlx::Transaction<'_, sqlx::Sqlite>,
        peer: &[u8],
        request_id: [u8; 32],
        request_hash: [u8; 32],
        challenge: &str,
        signature: &[u8],
    ) -> Result<Value, ApiError> {
        self.live_tx(&mut tx).await?;
        let authority:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM BluefinMeshAuthority WHERE Id=1 AND AuthorityId=? AND LiveEpoch=? AND Generation=?)")
            .bind(self.authority.to_vec()).bind(self.epoch.to_vec()).bind(i64::try_from(self.generation).map_err(storage)?)
            .fetch_one(&mut *tx).await.map_err(storage)?;
        if !authority || self.native_passkeys.is_none() {
            return Err(used());
        }
        let row=sqlx::query("SELECT Id,Epoch,State,Expires,OutcomeId,ClaimedDevice,ClaimRequestId,ClaimRequestHash,ClaimChallengeId,ClaimExpires,ClaimProofMessage,ClaimServerIdentity,ClaimAuthorityGeneration,ClaimNativePasskey,ClaimExpiredRequestId FROM BluefinMeshInvites WHERE ClaimChallengeId=?")
            .bind(challenge).fetch_optional(&mut *tx).await.map_err(storage)?.ok_or_else(used)?;
        let epoch: Vec<u8> = row.get("Epoch");
        let begin_id: Option<Vec<u8>> = row.get("ClaimRequestId");
        let begin_hash: Option<Vec<u8>> = row.get("ClaimRequestHash");
        let deadline: Option<i64> = row.get("ClaimExpires");
        let proof: Option<String> = row.get("ClaimProofMessage");
        let state: String = row.get("State");
        if epoch.len() != 32
            || !begin_id
                .as_ref()
                .is_some_and(|id| id.len() == 32 && id.iter().any(|byte| *byte != 0))
            || begin_hash.as_ref().is_none_or(|hash| hash.len() != 32)
            || row.get::<Option<Vec<u8>>, _>("ClaimedDevice").as_deref() != Some(peer)
            || row.get::<Option<String>, _>("ClaimChallengeId").as_deref() != Some(challenge)
            || row
                .get::<Option<String>, _>("ClaimServerIdentity")
                .as_deref()
                != Some(self.address.identity().as_str())
            || row.get::<Option<i64>, _>("ClaimAuthorityGeneration")
                != Some(i64::try_from(self.generation).map_err(storage)?)
            || row.get::<i64, _>("ClaimNativePasskey") != 1
            || row
                .get::<Option<Vec<u8>>, _>("ClaimExpiredRequestId")
                .is_some()
            || row.get::<Option<String>, _>("OutcomeId").is_some()
            || !matches!(
                (state.as_str(), epoch.as_slice() == self.epoch.as_slice()),
                ("claimed", true) | ("revoked", false)
            )
        {
            return Err(used());
        }
        let deadline = deadline.filter(|deadline| *deadline > 0).ok_or_else(used)?;
        if deadline > now() && row.get::<i64, _>("Expires") > now() {
            return Err(used());
        }
        // Preserve exact signed bytes and independently reconstruct their binding
        // from the immutable original claim, including its retired epoch.
        let expected = format!(
            "bluefin-mesh-device-v1:{}:{}:{}:{}",
            hex(&self.authority),
            hex(&epoch),
            challenge,
            hex(begin_hash.as_deref().ok_or_else(used)?)
        );
        let proof = proof.filter(|proof| proof == &expected).ok_or_else(used)?;
        verify_device_signature(peer, proof.as_bytes(), signature).map_err(|_| failed())?;
        let invite: Vec<u8> = row.get("Id");
        // Issuance spends this invitation, assigns OutcomeId and records its
        // receipt atomically. The terminal-spend trigger prevents resurrection.
        // Absence of an active session is deliberately not a no-grant proof.
        let unissued:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM BluefinMeshSignups WHERE InvitationId=?) AND NOT EXISTS(SELECT 1 FROM BluefinMeshReceipts WHERE RequestId=?)")
            .bind(&invite).bind(request_id.to_vec()).fetch_one(&mut *tx).await.map_err(storage)?;
        if !unissued {
            return Err(used());
        }
        // One terminal request owns this claim forever. This also prevents
        // restoring wall time or changing request IDs from reviving the claim.
        let retired=sqlx::query("UPDATE BluefinMeshInvites SET State='revoked',ClaimExpiredRequestId=? WHERE Id=? AND State=? AND OutcomeId IS NULL AND ClaimExpiredRequestId IS NULL")
            .bind(request_id.to_vec()).bind(invite).bind(state)
            .execute(&mut *tx).await.map_err(storage)?.rows_affected();
        if retired != 1 {
            return Err(used());
        }
        self.commit_finish_rejection(
            tx,
            peer,
            request_id,
            request_hash,
            challenge,
            FinishRejectionReason::ClaimExpired,
        )
        .await
    }
}
