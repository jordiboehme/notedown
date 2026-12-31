//! The page About: the version, the links, the search for a new version and the credits.

use notedown_app_core::update::UpdateState;

use crate::panel::ready_version;
use crate::text::{ERROR, one_line, silent};

pub const NAME: &str = "Notedown";
pub const MOTTO: &str = "Written by hand. Read by machine.";
pub const FOOTER: [&str; 3] = [
    "Powered by llama.cpp, Qwen and PaddlePaddle models",
    "Handwriting by Gargot and Ductus by Daniel Yordanov, learned from the IAM database",
    "Created with love by Jordi Böhme, AGPL-3.0",
];

pub struct About {
    state: UpdateState,
    /// The version that was found in an earlier run and is not installed yet.
    found: Option<String>,
}

silent!(About);

impl Default for About {
    fn default() -> Self {
        Self::new(UpdateState::Idle, None)
    }
}

impl About {
    pub(super) fn new(state: UpdateState, found: Option<String>) -> Self {
        Self { state, found }
    }

    pub fn update_line(&self) -> Option<String> {
        update_line(&self.state, self.found.as_deref())
    }

    /// What is new in the version that was found.
    pub fn notes(&self) -> Option<&str> {
        match &self.state {
            UpdateState::Found { notes, .. } => notes.as_deref(),
            _ => None,
        }
    }

    /// Whether the line says that something did not work.
    pub fn has_failed(&self) -> bool {
        matches!(
            self.state,
            UpdateState::Failed { .. } | UpdateState::InstallFailed { .. }
        )
    }

    pub fn is_checking(&self) -> bool {
        self.state == UpdateState::Checking
    }

    pub fn can_check(&self) -> bool {
        !self.is_checking() && !matches!(self.state, UpdateState::Installing { .. })
    }

    /// Whether there is a new version to get.
    pub fn offers_update(&self) -> bool {
        ready_version(&self.state, self.found.as_deref()).is_some()
    }
}

/// What the page says of an update. `found` is the version that is known from an earlier run.
pub fn update_line(state: &UpdateState, found: Option<&str>) -> Option<String> {
    Some(match state {
        UpdateState::Idle => return found.map(ready),
        UpdateState::Checking => "Checking for an update...".to_owned(),
        UpdateState::Found { version, .. } => ready(version),
        UpdateState::UpToDate => "Notedown is up to date.".to_owned(),
        UpdateState::Failed { reason } => {
            format!("The update could not be checked: {}.", because(reason))
        }
        UpdateState::Installing { version } => {
            format!("Installing Notedown {version}. Notedown starts again after the update.")
        }
        UpdateState::InstallFailed { version, reason } => {
            let reason = because(reason);
            format!("Notedown {version} could not be installed: {reason}.")
        }
    })
}

fn ready(version: &str) -> String {
    format!("Notedown {version} is ready. Update opens the page where you can download it.")
}

/// A reason that ends a sentence: without a period of its own, and never empty.
fn because(reason: &str) -> String {
    let reason = one_line(reason, ERROR);
    match reason.trim_end_matches('.') {
        "" => "no reason given".to_owned(),
        reason => reason.to_owned(),
    }
}
