//! Pure tick policy for device-local public VOD progress. No I/O or allocation.
//! Host adapters supply account-scoped storage and observed native player time.

/// Event 0 observes a position; 1 completes; 2 explicitly clears/restarts.
/// Unknown events and invalid positions fail closed. Backward seeks are retained.
#[no_mangle]
pub extern "C" fn bluefin_public_progress_ticks(position: i64, duration: i64, event: u32) -> i64 {
    if event != 0 || position <= 0 || duration < 0 {
        return 0;
    }
    if duration > 0 && position >= duration {
        return 0;
    }
    position
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_relaunch_retains_51_seconds_and_backward_seek() {
        let persisted = bluefin_public_progress_ticks(510_000_000, 6_345_840_000, 0);
        assert_eq!(persisted, 510_000_000);
        assert_eq!(
            bluefin_public_progress_ticks(persisted, 6_345_840_000, 0),
            persisted
        );
        assert_eq!(
            bluefin_public_progress_ticks(410_000_000, 6_345_840_000, 0),
            410_000_000
        );
    }

    #[test]
    fn restart_clear_and_completion_do_not_resume() {
        for event in [1, 2, u32::MAX] {
            assert_eq!(
                bluefin_public_progress_ticks(510_000_000, 6_345_840_000, event),
                0
            );
        }
        assert_eq!(bluefin_public_progress_ticks(100, 100, 0), 0);
        assert_eq!(bluefin_public_progress_ticks(99, 100, 0), 99);
    }

    #[test]
    fn unknown_duration_is_usable_but_corrupt_ticks_are_rejected() {
        assert_eq!(
            bluefin_public_progress_ticks(510_000_000, 0, 0),
            510_000_000
        );
        for ticks in [i64::MIN, -1, 0, i64::MAX] {
            assert_eq!(bluefin_public_progress_ticks(ticks, 6_345_840_000, 0), 0);
        }
        assert_eq!(bluefin_public_progress_ticks(1, -1, 0), 0);
    }
}
