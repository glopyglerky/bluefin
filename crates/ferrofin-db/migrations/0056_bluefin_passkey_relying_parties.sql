-- NULL retains the legacy web credential namespace during rolling upgrades.
-- Native app credentials always store an explicit distribution relying party.
ALTER TABLE BluefinPasskeys ADD COLUMN RelyingPartyId TEXT;
ALTER TABLE BluefinMeshSignups ADD COLUMN RelyingPartyId TEXT;
CREATE INDEX IX_BluefinPasskeys_UserRelyingParty
    ON BluefinPasskeys(UserId, RelyingPartyId);

-- Only native keys have a device-verified NAS/account scope. A changed NAS pin
-- cannot reuse a handle from another authority; old credentials remain intact.
ALTER TABLE BluefinPasskeys ADD COLUMN NativeAccountBinding TEXT;
ALTER TABLE BluefinPasskeys ADD COLUMN NativeServerIdentity TEXT;
ALTER TABLE BluefinMeshSignups ADD COLUMN NativeAccountBinding TEXT;
ALTER TABLE BluefinMeshSignups ADD COLUMN NativeServerIdentity TEXT;
