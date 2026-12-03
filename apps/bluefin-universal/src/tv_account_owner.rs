//! Page-local account admission and retirement. A transition retains its slot
//! until a late connection has been closed; cleanup waits for that same slot.
use crate::protocol::Result;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    task::{Poll, Waker},
};

pub(crate) struct Owner {
    epoch: Cell<u64>,
    next: Cell<u64>,
    transition: Cell<Option<u64>>,
    foreground: Cell<bool>,
    retiring: Cell<bool>,
    session: RefCell<Option<String>>,
    waiter: RefCell<Option<Waker>>,
}
impl Default for Owner {
    fn default() -> Self {
        Self {
            epoch: Cell::new(1),
            next: Cell::new(0),
            transition: Cell::new(None),
            foreground: Cell::new(true),
            retiring: Cell::new(false),
            session: RefCell::new(None),
            waiter: RefCell::new(None),
        }
    }
}
fn retired() -> String {
    "This operation belongs to a retired TV account owner.".into()
}
impl Owner {
    pub(crate) fn begin(self: &Rc<Self>, resume: bool) -> Result<Transition> {
        if self.retiring.get() || self.transition.get().is_some() {
            return Err(
                "The saved account operation is still finishing. Resume after it completes.".into(),
            );
        }
        if resume {
            self.foreground.set(true);
        }
        if !self.foreground.get() {
            return Err(retired());
        }
        let id = self.next.get().checked_add(1).ok_or_else(retired)?;
        self.next.set(id);
        self.transition.set(Some(id));
        Ok(Transition {
            owner: self.clone(),
            epoch: self.epoch.get(),
            id,
        })
    }
    pub(crate) fn capture(&self, handle: &str) -> Result<u64> {
        let epoch = self.epoch.get();
        self.require(epoch, handle)?;
        Ok(epoch)
    }
    pub(crate) fn require(&self, epoch: u64, handle: &str) -> Result<()> {
        if epoch != self.epoch.get()
            || !self.foreground.get()
            || self.retiring.get()
            || self.session.borrow().as_deref() != Some(handle)
        {
            return Err(retired());
        }
        Ok(())
    }
    fn fence(&self) -> Option<String> {
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.session.take()
    }
    pub(crate) fn suspend(&self) -> Option<String> {
        self.foreground.set(false);
        self.fence()
    }
    pub(crate) fn retire(&self, expected: Option<&str>) -> Result<Option<String>> {
        if let Some(handle) = expected {
            self.capture(handle)?;
        }
        self.retiring.set(true);
        Ok(self.fence())
    }
    pub(crate) async fn idle(&self) {
        futures_util::future::poll_fn(|cx| {
            if self.transition.get().is_none() {
                Poll::Ready(())
            } else {
                self.waiter.replace(Some(cx.waker().clone()));
                Poll::Pending
            }
        })
        .await;
    }
    pub(crate) fn retired(&self) {
        self.retiring.set(false);
    }
}
pub(crate) struct Transition {
    owner: Rc<Owner>,
    epoch: u64,
    id: u64,
}
impl Transition {
    pub(crate) fn current(&self) -> Result<()> {
        if self.owner.epoch.get() != self.epoch
            || !self.owner.foreground.get()
            || self.owner.retiring.get()
        {
            return Err(retired());
        }
        Ok(())
    }
    /// `close` runs before this transition releases its slot. A subsequent
    /// Resume cannot be closed accidentally by disposal of this old result.
    pub(crate) async fn connected<F: std::future::Future<Output = Result<()>>>(
        &self,
        handle: String,
        close: impl FnOnce(String) -> F,
    ) -> Result<()> {
        if let Err(error) = self.current() {
            close(handle).await?;
            return Err(error);
        }
        self.owner.session.replace(Some(handle));
        Ok(())
    }
}
impl Drop for Transition {
    fn drop(&mut self) {
        if self.owner.transition.get() == Some(self.id) {
            self.owner.transition.set(None);
            if let Some(waker) = self.owner.waiter.take() {
                waker.wake();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn suspended_delayed_resume_closes_before_a_new_owner_can_enter() {
        let owner = Rc::new(Owner::default());
        let transition = owner.begin(true).unwrap();
        let closed = Rc::new(Cell::new(false));
        let (send, ready) = tokio::sync::oneshot::channel();
        let finish = async {
            let handle = ready.await.unwrap();
            let result = transition
                .connected(handle, |_| async {
                    assert!(
                        owner.begin(true).is_err(),
                        "late disposal still owns the transition slot"
                    );
                    closed.set(true);
                    Ok(())
                })
                .await;
            assert!(result.is_err());
            drop(transition);
        };
        let suspend = async {
            assert!(
                owner.suspend().is_none(),
                "endpoint creation has not returned a handle yet"
            );
            assert!(owner.begin(true).is_err());
            send.send("late-owner".into()).unwrap();
            owner.idle().await;
            assert!(closed.get());
            assert!(owner.capture("late-owner").is_err());
            assert!(owner.begin(true).is_ok());
        };
        tokio::join!(finish, suspend);
    }
    #[tokio::test]
    async fn explicit_retirement_survives_background_and_waits_for_inflight_transition() {
        let owner = Rc::new(Owner::default());
        let transition = owner.begin(true).unwrap();
        owner.retire(None).unwrap();
        owner.suspend();
        assert!(owner.begin(true).is_err());
        let cleanup = async {
            owner.idle().await;
            assert!(owner.retiring.get());
            owner.retired();
        };
        let finish = async {
            assert!(transition.current().is_err());
            drop(transition);
        };
        tokio::join!(cleanup, finish);
        assert!(!owner.foreground.get());
        let next = owner.begin(true).unwrap();
        next.connected("current".into(), |_| async {
            panic!("current result must not close")
        })
        .await
        .unwrap();
        drop(next);
        let epoch = owner.capture("current").unwrap();
        assert_eq!(
            owner.retire(Some("current")).unwrap(),
            Some("current".into())
        );
        assert!(owner.require(epoch, "current").is_err());
    }
}
