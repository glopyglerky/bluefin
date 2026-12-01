//! Admission for pairwise block custody. This module performs no I/O.
//!
//! Logical bytes and entries are reserved whether or not some physical bytes
//! can be reused. A peer therefore cannot query deduplication through its quota.

use crate::resource_grant::{Grant, Liveness, Scope, Subject, authorize};

/// Bounds for custody, replicated from the local owner's committed policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Quota {
    pub bytes: u64,
    pub entries: u32,
}

/// The actual aggregate of the durable alias records under one grant.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Usage {
    pub bytes: u64,
    pub entries: u32,
}

impl Quota {
    /// Charge a new alias once, before touching a block file. A claim that
    /// another peer already uploaded the data cannot reduce this charge.
    pub fn admit(self, used: Usage, bytes: u64) -> Option<Usage> {
        if bytes == 0 {
            return None;
        }
        let next = Usage {
            bytes: used.bytes.checked_add(bytes)?,
            entries: used.entries.checked_add(1)?,
        };
        (next.bytes <= self.bytes && next.entries <= self.entries).then_some(next)
    }

    /// All approved quotas must fit without depending on a future dedup hit.
    /// The free-space snapshot already excludes bytes held by this store.
    pub fn can_reserve(
        self,
        committed: Quota,
        requested: Quota,
        free_bytes: u64,
        physical_bytes: u64,
        floor_bytes: u64,
    ) -> bool {
        let usable = physical_bytes.saturating_add(free_bytes.saturating_sub(floor_bytes));
        requested.bytes != 0
            && requested.entries != 0
            && committed
                .bytes
                .checked_add(requested.bytes)
                .is_some_and(|sum| sum <= self.bytes.min(usable))
            && committed
                .entries
                .checked_add(requested.entries)
                .is_some_and(|sum| sum <= self.entries)
    }
}

/// A block alias can be accessed only by the exact recipient of a currently
/// active storage grant. The transport must derive `peer` from live key proof.
/// Hold the owner transaction through access and emission so a completed
/// revocation fences delivery.
pub fn permits(
    grant: &Grant,
    owner: Subject,
    peer: Subject,
    resource: [u8; 32],
    generation: u64,
    now_ms: u64,
    live: Liveness,
) -> bool {
    generation == grant.generation
        && authorize(
            Some(grant),
            owner,
            peer,
            resource,
            Scope::StorageCapacity,
            now_ms,
            live,
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_alias_uses_quota_and_overflow_refuses() {
        let limit = Quota {
            bytes: 12,
            entries: 2,
        };
        let first = limit.admit(Usage::default(), 6).unwrap();
        let second = limit.admit(first, 6).unwrap();
        assert_eq!(
            second,
            Usage {
                bytes: 12,
                entries: 2
            }
        );
        assert!(limit.admit(second, 1).is_none());
        assert!(
            limit
                .admit(
                    Usage {
                        bytes: u64::MAX,
                        entries: 1
                    },
                    1
                )
                .is_none()
        );
        assert!(limit.admit(Usage::default(), 0).is_none());
    }

    #[test]
    fn simulated_disk_pressure_adapts_new_reservations() {
        let limit = Quota {
            bytes: 1000,
            entries: 100,
        };
        let committed = Quota {
            bytes: 400,
            entries: 40,
        };
        let requested = Quota {
            bytes: 200,
            entries: 20,
        };
        assert!(limit.can_reserve(committed, requested, 600, 100, 100));
        assert!(!limit.can_reserve(committed, requested, 500, 100, 100));
        assert!(!limit.can_reserve(committed, requested, 50, 100, 100));
    }

    #[test]
    fn storage_consent_is_exact_and_never_inherits_media_access() {
        let owner = Subject {
            account: [1; 32],
            endpoint: [2; 32],
        };
        let peer = Subject {
            account: [3; 32],
            endpoint: [4; 32],
        };
        let resource = [5; 32];
        let grant = Grant {
            id: [6; 32],
            issuer: owner,
            subject: peer,
            resource,
            scope: Scope::StorageCapacity,
            generation: 2,
            not_before_ms: 10,
            expires_ms: 30,
        };
        let live = Liveness::Active { generation: 2 };
        assert!(permits(&grant, owner, peer, resource, 2, 20, live));
        assert!(!permits(&grant, owner, peer, resource, 1, 20, live));
        assert!(!permits(&grant, owner, peer, resource, 2, 30, live));
        assert!(!permits(
            &grant,
            owner,
            peer,
            resource,
            2,
            20,
            Liveness::Revoked
        ));
        let same_endpoint = Subject {
            account: [7; 32],
            ..peer
        };
        assert!(!permits(
            &grant,
            owner,
            same_endpoint,
            resource,
            2,
            20,
            live
        ));
        let media_grant = Grant {
            scope: Scope::MediaRead,
            ..grant
        };
        assert!(!permits(&media_grant, owner, peer, resource, 2, 20, live));
    }
}
