//! Shared retirement rule for native and browser connection journals.
//! Prepared Finish requests may already have granted access and must be replayed.

/// Whether an unsent attempt may retire at its first expired deadline.
/// A prepared Finish always requires reconciliation, even after both deadlines.
pub fn expired_before_finish(
    invitation_expires: u64,
    challenge_expires: Option<u64>,
    finish_prepared: bool,
    now: u64,
) -> bool {
    !finish_prepared
        && (invitation_expires <= now || challenge_expires.is_some_and(|expires| expires <= now))
}

#[cfg(test)]
mod tests {
    use super::expired_before_finish;

    #[test]
    fn an_unanswered_begin_can_retire_only_at_its_invitation_deadline() {
        assert!(!expired_before_finish(600, None, false, 599));
        assert!(expired_before_finish(600, None, false, 600));
        assert!(expired_before_finish(600, None, false, 601));
    }

    #[test]
    fn the_earlier_passkey_deadline_can_retire_an_unsubmitted_finish() {
        assert!(!expired_before_finish(600, Some(300), false, 299));
        assert!(expired_before_finish(600, Some(300), false, 300));
        assert!(expired_before_finish(600, Some(300), false, 599));
    }

    #[test]
    fn an_invitation_deadline_is_not_extended_by_a_later_challenge() {
        assert!(expired_before_finish(600, Some(900), false, 600));
    }

    #[test]
    fn a_prepared_finish_always_retains_exact_recovery_even_after_all_deadlines() {
        for challenge in [None, Some(300), Some(900)] {
            for now in [0, 300, 600, 900, u64::MAX] {
                assert!(!expired_before_finish(600, challenge, true, now));
            }
        }
    }
}
