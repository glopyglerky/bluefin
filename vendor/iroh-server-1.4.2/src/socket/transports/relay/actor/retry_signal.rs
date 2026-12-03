//! Bluefin relay recovery signal, 2026-11-28.
//! See BLUEFIN-RELAY-RECOVERY.txt at the crate root for modification details.

use tokio::sync::watch;

/// Coalesces network hints and records which ones a new dial already covers.
///
/// A connected actor may leave a hint pending while it finishes a write. Starting
/// the next dial acknowledges that hint before opening a new socket, so an old
/// notification cannot cancel the replacement. A change during the new attempt
/// remains observable, including after that attempt fails and enters backoff.
#[derive(Debug)]
pub(super) struct RetrySignal {
    sender: watch::Sender<()>,
    receiver: watch::Receiver<()>,
}

impl RetrySignal {
    pub(super) fn new() -> Self {
        let (sender, receiver) = watch::channel(());
        Self { sender, receiver }
    }

    pub(super) fn sender(&self) -> watch::Sender<()> {
        self.sender.clone()
    }

    pub(super) fn begin_attempt(&mut self) {
        self.receiver.mark_unchanged();
    }

    pub(super) async fn changed(&mut self) -> Result<(), watch::error::RecvError> {
        self.receiver.changed().await
    }
}

#[cfg(test)]
mod tests {
    use super::RetrySignal;
    use std::{
        future::Future,
        pin::Pin,
        task::{Context, Waker},
    };

    fn assert_pending(future: Pin<&mut impl Future>) {
        let mut context = Context::from_waker(Waker::noop());
        assert!(future.poll(&mut context).is_pending());
    }

    #[tokio::test]
    async fn duplicate_hints_coalesce_without_losing_the_next_change() {
        let mut signal = RetrySignal::new();
        let sender = signal.sender();
        signal.begin_attempt();
        for _ in 0..64 {
            sender.send_replace(());
        }
        signal.changed().await.unwrap();
        let next = signal.changed();
        tokio::pin!(next);
        assert_pending(next.as_mut());
        sender.send_replace(());
        next.await.unwrap();
    }

    #[tokio::test]
    async fn a_hint_left_by_a_connected_actor_cannot_cancel_its_fresh_dial() {
        let mut signal = RetrySignal::new();
        let sender = signal.sender();
        signal.begin_attempt();
        // A healthy connection is finishing a write when the hint arrives.
        sender.send_replace(());
        // It later fails for another reason. Its replacement uses the current
        // network, so the preceding hint must not cancel that replacement.
        signal.begin_attempt();
        let changed = signal.changed();
        tokio::pin!(changed);
        assert_pending(changed.as_mut());
        sender.send_replace(());
        changed.await.unwrap();
    }

    #[tokio::test]
    async fn cancelling_a_wait_preserves_a_change_for_backoff() {
        let mut signal = RetrySignal::new();
        let sender = signal.sender();
        signal.begin_attempt();
        {
            let changed = signal.changed();
            tokio::pin!(changed);
            assert_pending(changed.as_mut());
            // The dial's other select branch completes; this wait is cancelled.
        }
        sender.send_replace(());
        // Backoff must observe the intervening change without starting a new
        // attempt first, otherwise it would acknowledge a change it never used.
        signal.changed().await.unwrap();
    }
}
