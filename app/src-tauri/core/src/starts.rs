//! Whether a new job may start. While an update takes the place of the app, none does: the restart right
//! after it would cut the job off, and nobody was asked about that.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The answer to somebody who starts a job then.
pub const INSTALLING: &str = "Notedown is installing an update. Try again in a moment.";

/// Cheap to clone; every clone is the same door.
#[derive(Clone, Default)]
pub struct Starts(Arc<Mutex<Door>>);

#[derive(Default)]
struct Door {
    is_closed: bool,
    /// Jobs that are let in and not known anywhere else yet.
    starting: usize,
    /// All that were ever let in.
    let_in: u64,
}

/// Held while a job starts, until it is known elsewhere that it runs.
#[must_use]
pub struct Starting(Starts);

impl Starts {
    fn door(&self) -> MutexGuard<'_, Door> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Refuses all from now on, or no more. Ask [`is_starting`](Self::is_starting) and what else runs only
    /// after it: then no job slips through between the two.
    pub fn refuse(&self, refuses: bool) {
        self.door().is_closed = refuses;
    }

    /// Ask it before a job starts, and hold what it gives until the start is through.
    pub fn may(&self) -> Result<Starting, String> {
        let mut door = self.door();
        if door.is_closed {
            return Err(INSTALLING.to_owned());
        }
        door.starting += 1;
        door.let_in += 1;
        drop(door);
        Ok(Starting(self.clone()))
    }

    /// How many jobs were let in until now. The same number as before means that none began meanwhile.
    pub fn let_in(&self) -> u64 {
        self.door().let_in
    }

    pub fn is_starting(&self) -> bool {
        self.door().starting > 0
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        self.0.door().starting -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_door_lets_nobody_in() {
        let starts = Starts::default();
        let first = starts.may().unwrap();
        assert!(starts.is_starting());
        assert_eq!(starts.let_in(), 1);
        starts.clone().refuse(true);
        assert_eq!(starts.may().err().as_deref(), Some(INSTALLING));
        // The one that was let in before still counts.
        assert!(starts.is_starting());
        assert_eq!(starts.let_in(), 1);
        drop(first);
        assert!(!starts.is_starting());
        starts.refuse(false);
        assert!(starts.may().is_ok());
        assert_eq!(starts.let_in(), 2);
    }
}
