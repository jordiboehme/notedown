//! The page General: the start at login.

use super::Tone;

const NOTE: &str = "Notedown opens in the menu bar when you log in.";

#[derive(Debug, Default)]
pub struct General {
    /// What is set. `None` until it was read.
    at_login: Option<bool>,
    /// What it will be, while the change runs.
    wanted: Option<bool>,
    problem: Option<String>,
}

impl General {
    /// Whether the switch is on, and whether it can be changed.
    pub fn at_login(&self) -> (bool, bool) {
        let on = self.wanted.or(self.at_login).unwrap_or(false);
        (on, self.at_login.is_some() && self.wanted.is_none())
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

    pub(super) fn is_busy(&self) -> bool {
        self.wanted.is_some()
    }

    pub(super) fn set(&mut self, on: bool) -> bool {
        let can = self.at_login().1;
        if can {
            self.wanted = Some(on);
            self.problem = None;
        }
        can
    }

    /// A read that a change overtook is old.
    pub(super) fn read(&mut self, on: bool) {
        if !self.is_busy() {
            self.at_login = Some(on);
        }
    }

    pub(super) fn was_set(&mut self, on: bool, problem: Option<String>) {
        *self = Self {
            at_login: Some(on),
            wanted: None,
            problem,
        };
    }
}
