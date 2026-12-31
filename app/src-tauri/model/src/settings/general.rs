//! The page General: the start at login.

use super::Tone;

const NOTE: &str = "Notedown opens in the menu bar when you log in.";

#[derive(Debug, Default)]
pub struct General {
    /// What is set. `None` until it was read.
    at_login: Option<bool>,
    /// What it will be, while the change runs.
    wanted: Option<bool>,
    /// How many changes there were. A read that is older than one does not count.
    changes: u64,
    problem: Option<String>,
}

impl General {
    /// Whether the switch is on, and whether it is enabled. It stays enabled while its change runs, so
    /// that it keeps the focus, but a press does nothing then.
    pub fn at_login(&self) -> (bool, bool) {
        let on = self.wanted.or(self.at_login).unwrap_or(false);
        (on, self.at_login.is_some())
    }

    pub fn note(&self) -> (&str, Tone) {
        match &self.problem {
            Some(why) => (why, Tone::Bad),
            None => (NOTE, Tone::Plain),
        }
    }

    pub(super) fn opened(&mut self) {
        self.problem = None;
    }

    fn is_busy(&self) -> bool {
        self.wanted.is_some()
    }

    pub(super) fn set(&mut self, on: bool) -> bool {
        let can = self.at_login.is_some() && !self.is_busy();
        if can {
            self.wanted = Some(on);
            self.changes += 1;
            self.problem = None;
        }
        can
    }

    /// The number of a read, `None` while a change runs. That one brings its own answer.
    pub(super) fn read(&self) -> Option<u64> {
        (!self.is_busy()).then_some(self.changes)
    }

    pub(super) fn was_read(&mut self, number: u64, on: bool) {
        if number == self.changes {
            self.at_login = Some(on);
        }
    }

    pub(super) fn was_set(&mut self, on: bool, problem: Option<String>) {
        self.at_login = Some(on);
        self.wanted = None;
        self.problem = problem;
    }
}
