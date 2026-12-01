ALTER TABLE BluefinMeshInvites ADD COLUMN DeviceApprovalFingerprint BLOB
 CHECK(DeviceApprovalFingerprint IS NULL OR
       (Intent='login' AND length(DeviceApprovalFingerprint)=32));
