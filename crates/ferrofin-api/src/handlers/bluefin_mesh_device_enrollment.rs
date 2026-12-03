//! Non-minting reconciliation of one exact built-in-key enrollment attempt.
//! Cancellation spends a real capability once. Prior positive receipts remain
//! unchanged when their exact session is recovered or permanently revoked.
use super::*;
use bluefin_mesh_connect::protocol::DeviceEnrollResolutionRequest;

impl Service {
    pub(super) async fn resolve_device_enrollment(
        &self,
        state: &AppState,
        peer: &[u8],
        input: Value,
    ) -> Result<Value, ApiError> {
        let envelope: Envelope<DeviceEnrollResolutionRequest> =
            serde_json::from_value(input).map_err(|_| failed())?;
        envelope.require_version().map_err(|_| failed())?;
        envelope.body.validate().map_err(|_| failed())?;
        let request = &envelope.body.enrollment;
        let Request::DeviceEnroll { invitation, .. } = request else {
            return Err(failed());
        };
        if invitation.service != SERVICE
            || invitation.endpoint_id != self.address.endpoint_id
            || invitation.server_certificate_sha256 != self.address.server_certificate_sha256
        {
            return Err(failed());
        }
        let _gate = self.gate.lock().await;
        let _policy = state.account_gate.lock().await;
        let mut tx = self
            .db
            .writer()
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        self.live_tx(&mut tx).await?;
        let request_id = request.request_id();
        let request_hash = request.fingerprint().map_err(|_| failed())?;
        let row = sqlx::query("SELECT DevicePublicKey,RequestHash,Response FROM BluefinMeshReceipts WHERE RequestId=?")
            .bind(request_id.to_vec()).fetch_optional(&mut *tx).await.map_err(storage)?;
        let rejection = serde_json::to_value(Envelope::new(Response::DeviceEnrollRejected {
            request_id,
            request_hash,
            invitation_id: invitation.invitation_id,
            device_fingerprint: digest(peer),
        }))
        .map_err(storage)?;
        let response = if let Some(row) = row {
            if row.get::<Vec<u8>, _>("DevicePublicKey") != peer
                || row.get::<Vec<u8>, _>("RequestHash") != request_hash
            {
                return Err(failed());
            }
            let saved: Value =
                serde_json::from_str(&row.get::<String, _>("Response")).map_err(storage)?;
            Self::resolve_prior_enrollment(&mut tx, peer, request, saved, rejection).await?
        } else {
            self.cancel_unissued_enrollment(&mut tx, peer, request, &rejection)
                .await?;
            rejection
        };
        tx.commit().await.map_err(storage)?;
        Ok(response)
    }

    async fn cancel_unissued_enrollment(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        peer: &[u8],
        request: &Request,
        rejection: &Value,
    ) -> Result<(), ApiError> {
        let Request::DeviceEnroll { invitation, .. } = request else {
            return Err(failed());
        };
        if invitation.authority_id != self.authority
            || invitation.authority_generation != self.generation
        {
            return Err(failed());
        }
        let fingerprint = match invitation.intent {
            InviteIntent::DeviceApproval => Some(digest(peer).to_vec()),
            InviteIntent::DeviceConnect => None,
            _ => return Err(failed()),
        };
        // The canonical capsule hash covers the secret, exact account hint,
        // routing pins, intent and original expiry. Expiry does not prevent
        // reconciliation, but an invented or rewritten capsule cannot allocate.
        let capsule_hash = digest(invitation.to_code().map_err(|_| failed())?.as_bytes());
        let row = sqlx::query(
            "SELECT State,ClaimRequestId FROM BluefinMeshInvites
             WHERE Id=? AND Epoch=? AND CapsuleHash=? AND Intent='login'
               AND UserId IS NOT NULL AND DeviceApprovalFingerprint IS ?",
        )
        .bind(invitation.invitation_id.to_vec())
        .bind(invitation.authority_epoch.to_vec())
        .bind(capsule_hash.to_vec())
        .bind(fingerprint)
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage)?
        .ok_or_else(failed)?;
        Self::require_no_enrollment_grant(tx, peer, request.request_id()).await?;
        match row.get::<String, _>("State").as_str() {
            // The schema's terminal-state trigger prevents either outcome from
            // becoming mintable again. New request IDs need no additional row.
            "revoked" | "consumed" => return Ok(()),
            "issued" if row.get::<Option<Vec<u8>>, _>("ClaimRequestId").is_none() => (),
            _ => return Err(failed()),
        }
        let changed = sqlx::query(
            "UPDATE BluefinMeshInvites SET State='revoked',ClaimedDevice=?,ClaimRequestId=?,ClaimRequestHash=?
             WHERE Id=? AND State='issued' AND ClaimRequestId IS NULL",
        ).bind(peer).bind(request.request_id().to_vec())
            .bind(request.fingerprint().map_err(|_| failed())?.to_vec())
            .bind(invitation.invitation_id.to_vec()).execute(&mut **tx).await.map_err(storage)?
            .rows_affected();
        if changed != 1 {
            return Err(failed());
        }
        let changed = sqlx::query(
            "INSERT INTO BluefinMeshReceipts(RequestId,DevicePublicKey,RequestHash,Response)
             SELECT ?,?,?,? WHERE (SELECT COUNT(*) FROM BluefinMeshReceipts)<?",
        )
        .bind(request.request_id().to_vec())
        .bind(peer)
        .bind(request.fingerprint().map_err(|_| failed())?.to_vec())
        .bind(serde_json::to_string(rejection).map_err(storage)?)
        .bind(MAX_RECORDS)
        .execute(&mut **tx)
        .await
        .map_err(storage)?
        .rows_affected();
        if changed != 1 {
            return Err(ApiError::ServiceUnavailable(
                "The connection receipt store is full.".into(),
            ));
        }
        Ok(())
    }

    async fn resolve_prior_enrollment(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        peer: &[u8],
        request: &Request,
        saved: Value,
        rejection: Value,
    ) -> Result<Value, ApiError> {
        let typed: Envelope<Response> = serde_json::from_value(saved.clone()).map_err(storage)?;
        typed.require_version().map_err(|_| failed())?;
        if typed
            .body
            .verified_device_enroll_rejection(request, peer)
            .map_err(|_| failed())?
        {
            Self::require_no_enrollment_grant(tx, peer, request.request_id()).await?;
            return Ok(saved);
        }
        let Response::FinishResult {
            request_id,
            session,
        } = typed.body
        else {
            return Err(failed());
        };
        if request_id != request.request_id() || session["kind"] != "session" {
            return Err(failed());
        }
        let id = session["id"]
            .as_str()
            .filter(|id| id_valid(id))
            .ok_or_else(failed)?;
        let row = sqlx::query(
            "SELECT UserId,Revoked,Expires FROM BluefinMeshSessions WHERE Id=? AND DevicePublicKey=?",
        ).bind(id).bind(peer).fetch_optional(&mut **tx).await.map_err(storage)?;
        if let Some(row) = row
            && row.get::<i64, _>("Revoked") == 0
        {
            let user: String = row.get("UserId");
            // These are the same SQL policy predicates used by the grant CAS.
            // Read them inside this writer; service/storage failures never
            // become a terminal no-grant proof.
            let allowed: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM Users u WHERE u.Id=?
                 AND NOT EXISTS(SELECT 1 FROM Permissions p WHERE p.UserId=u.Id AND p.Kind=? AND p.Value!=0)
                 AND EXISTS(SELECT 1 FROM Permissions p WHERE p.UserId=u.Id AND p.Kind=? AND p.Value!=0))",
            ).bind(user).bind(i32::from(PermissionKind::IsDisabled))
                .bind(i32::from(PermissionKind::EnableRemoteAccess))
                .fetch_one(&mut **tx).await.map_err(storage)?;
            if row.get::<i64, _>("Expires") > now() && allowed {
                return Ok(saved);
            }
            // Expiry or proven account denial cannot revive after a clock or
            // permission change. Keep the original positive receipt untouched.
            sqlx::query(
                "UPDATE BluefinMeshSessions SET Revoked=1 WHERE Id=? AND DevicePublicKey=?",
            )
            .bind(id)
            .bind(peer)
            .execute(&mut **tx)
            .await
            .map_err(storage)?;
        }
        Self::require_no_enrollment_grant(tx, peer, request.request_id()).await?;
        Ok(rejection)
    }

    async fn require_no_enrollment_grant(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        peer: &[u8],
        request_id: [u8; 32],
    ) -> Result<(), ApiError> {
        // Even an expired but not yet permanently revoked session is unknown
        // here. Only the exact positive-receipt path may retire it first.
        let unrevoked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM BluefinMeshInvites i
             JOIN BluefinMeshSessions s ON s.Id=i.OutcomeId
             WHERE i.ClaimRequestId=? AND i.ClaimedDevice=? AND s.Revoked=0)",
        )
        .bind(request_id.to_vec())
        .bind(peer)
        .fetch_one(&mut **tx)
        .await
        .map_err(storage)?;
        if unrevoked {
            return Err(failed());
        }
        Ok(())
    }
}
