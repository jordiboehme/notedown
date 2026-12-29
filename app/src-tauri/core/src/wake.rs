//! The sleep of a thread that waits for work: until a time, or until another thread wakes it.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// A sleep that others can end. A wake stays until the next [`clear`](Self::clear), so one that
/// comes before the wait ends it at once. Who wakes changes what it is about first; who sleeps
/// clears first, then looks, then waits. For one sleeping thread: with two, the one could clear
/// the wake of the other.
#[derive(Default)]
pub(crate) struct Wake {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    woken: bool,
    /// The time of the wait that runs.
    #[cfg(test)]
    sleeps: Option<Option<Duration>>,
}

impl Wake {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn wake(&self) {
        self.state().woken = true;
        self.changed.notify_all();
    }

    pub(crate) fn clear(&self) {
        self.state().woken = false;
    }

    /// Waits for `time`, or until it is woken. `None`: only a wake ends it. The time does not
    /// pass while the Mac sleeps, and a new time of the wall clock does not change it.
    pub(crate) fn wait(&self, time: Option<Duration>) {
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut state = self.state();
        #[cfg(test)]
        {
            state.sleeps = Some(time);
        }
        let state = match time {
            Some(time) => self
                .changed
                .wait_timeout_while(state, time, |state| !state.woken)
                .map(|(state, _)| state)
                .unwrap_or_else(|e| e.into_inner().0),
            None => self
                .changed
                .wait_while(state, |state| !state.woken)
                .unwrap_or_else(PoisonError::into_inner),
        };
        #[cfg(test)]
        let mut state = state;
        #[cfg(test)]
        {
            state.sleeps = None;
        }
        drop(state);
    }

    /// A callback that wakes. It never blocks and holds nothing else.
    pub(crate) fn waker(self: &Arc<Self>) -> impl Fn() + Send + Sync + 'static + use<> {
        let wake = self.clone();
        move || wake.wake()
    }

    #[cfg(test)]
    pub(crate) fn is_woken(&self) -> bool {
        self.state().woken
    }

    /// The time of the wait that runs and that no wake ended yet.
    #[cfg(test)]
    pub(crate) fn sleeps(&self) -> Option<Option<Duration>> {
        let state = self.state();
        state.sleeps.filter(|_| !state.woken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::tests::wait_until;

    #[test]
    fn a_wake_before_the_wait_ends_it() {
        let wake = Wake::default();
        wake.wake();
        assert!(wake.is_woken());
        // Without a time it would hang.
        wake.wait(None);
        wake.clear();
        assert!(!wake.is_woken());
        wake.wait(Some(Duration::from_millis(1)));
        assert_eq!(wake.sleeps(), None);
    }

    #[test]
    fn a_wake_ends_a_sleep_without_a_time() {
        let wake = Arc::new(Wake::default());
        let sleeper = wake.clone();
        let thread = std::thread::spawn(move || sleeper.wait(None));
        assert!(wait_until(|| wake.sleeps() == Some(None)));
        wake.waker()();
        thread.join().unwrap();
    }
}
