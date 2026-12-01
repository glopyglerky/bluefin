-- Add only new evidence. Existing claims have no recoverable challenge and
-- deliberately remain unproven; never manufacture a no-grant outcome for them.
ALTER TABLE BluefinMeshInvites ADD COLUMN ClaimChallengeId TEXT
 CHECK(ClaimChallengeId IS NULL OR (length(ClaimChallengeId)=64 AND ClaimChallengeId NOT GLOB '*[^0-9a-f]*'));
ALTER TABLE BluefinMeshInvites ADD COLUMN ClaimExpires INTEGER
 CHECK(ClaimExpires IS NULL OR ClaimExpires>0);
ALTER TABLE BluefinMeshInvites ADD COLUMN ClaimProofMessage TEXT
 CHECK(ClaimProofMessage IS NULL OR length(ClaimProofMessage) BETWEEN 1 AND 512);
ALTER TABLE BluefinMeshInvites ADD COLUMN ClaimServerIdentity TEXT
 CHECK(ClaimServerIdentity IS NULL OR (length(ClaimServerIdentity)=64 AND ClaimServerIdentity NOT GLOB '*[^0-9a-f]*'));
ALTER TABLE BluefinMeshInvites ADD COLUMN ClaimAuthorityGeneration INTEGER
 CHECK(ClaimAuthorityGeneration IS NULL OR ClaimAuthorityGeneration>0);
ALTER TABLE BluefinMeshInvites ADD COLUMN ClaimNativePasskey INTEGER NOT NULL DEFAULT 0
 CHECK(ClaimNativePasskey IN (0,1));
ALTER TABLE BluefinMeshInvites ADD COLUMN ClaimExpiredRequestId BLOB
 CHECK(ClaimExpiredRequestId IS NULL OR length(ClaimExpiredRequestId)=32);

CREATE UNIQUE INDEX BluefinMeshClaimChallenge ON BluefinMeshInvites(ClaimChallengeId)
 WHERE ClaimChallengeId IS NOT NULL;

-- Claim identity and the original signed bytes never follow later attempts.
CREATE TRIGGER BluefinMeshClaimEvidenceIsImmutable BEFORE UPDATE ON BluefinMeshInvites
WHEN OLD.ClaimChallengeId IS NOT NULL AND (
 NEW.ClaimedDevice IS NOT OLD.ClaimedDevice OR
 NEW.ClaimRequestId IS NOT OLD.ClaimRequestId OR
 NEW.ClaimRequestHash IS NOT OLD.ClaimRequestHash OR
 NEW.ClaimChallengeId IS NOT OLD.ClaimChallengeId OR
 NEW.ClaimExpires IS NOT OLD.ClaimExpires OR
 NEW.ClaimProofMessage IS NOT OLD.ClaimProofMessage OR
 NEW.ClaimServerIdentity IS NOT OLD.ClaimServerIdentity OR
 NEW.ClaimAuthorityGeneration IS NOT OLD.ClaimAuthorityGeneration OR
 (OLD.ClaimNativePasskey=1 AND NEW.ClaimNativePasskey!=1) OR
 (OLD.ClaimExpiredRequestId IS NOT NULL AND NEW.ClaimExpiredRequestId IS NOT OLD.ClaimExpiredRequestId)
)
BEGIN SELECT RAISE(ABORT,'mesh claim evidence is immutable'); END;
