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
        self.offers_page() || matches!(self.state, UpdateState::Failed { .. })
    }

    pub fn is_checking(&self) -> bool {
        self.state == UpdateState::Checking
    }

    pub fn can_check(&self) -> bool {
        !self.is_checking() && !self.state.is_installing()
    }

    /// Whether there is a new version that Notedown can install.
    pub fn can_install(&self) -> bool {
        let is_ready = ready_version(&self.state, self.found.as_deref()).is_some();
        // The same place would say no again.
        let is_closed = matches!(self.state, UpdateState::NotWritable { .. });
        is_ready && !is_closed && !self.state.is_under_way()
    }

    /// Whether it loads or installs one now.
    pub fn is_installing(&self) -> bool {
        self.state.is_installing()
    }

    /// The name of the button that installs, for what it does now or would do next.
    pub fn install_button(&self) -> &'static str {
        match self.state {
            UpdateState::Downloading { .. } => "Downloading...",
            UpdateState::Installing { .. } => "Installing...",
            UpdateState::InstallFailed { .. } => "Try Again",
            _ => "Install",
        }
    }

    /// Whether the page with the download is the way on, because the install failed.
    pub fn offers_page(&self) -> bool {
        matches!(
            self.state,
            UpdateState::InstallFailed { .. } | UpdateState::NotWritable { .. }
        )
    }

    /// How far the download is, from 0 to 1. The inner `None` stands for a download of unknown size.
    pub fn progress(&self) -> Option<Option<f32>> {
        let UpdateState::Downloading { done, total, .. } = self.state else {
            return None;
        };
        let total = total.filter(|total| *total > 0);
        Some(total.map(|total| (done as f64 / total as f64) as f32))
    }

    /// What VoiceOver reads out: the line, but of a download only that it runs and not each MB.
    pub fn said(&self) -> String {
        match &self.state {
            UpdateState::Downloading { version, .. } => format!("Downloading Notedown {version}."),
            _ => self.update_line().unwrap_or_default(),
        }
    }

    /// The update is ready, and something runs that it would cut off.
    pub fn question(&self) -> Option<String> {
        match &self.state {
            UpdateState::Asks { version } => Some(format!("Install Notedown {version} now?")),
            _ => None,
        }
    }
}

/// Below the question.
pub const QUESTION_LINE: &str = "Something is still running, for example an import, a backup or a \
                                 download. The update stops it.";

/// What the page says of an update. `found` is the version that is known from an earlier run.
pub fn update_line(state: &UpdateState, found: Option<&str>) -> Option<String> {
    Some(match state {
        UpdateState::Idle => return found.map(ready),
        UpdateState::Asks { .. } => return None,
        UpdateState::Checking => "Checking for an update...".to_owned(),
        UpdateState::Found { version, .. } => ready(version),
        UpdateState::UpToDate => "Notedown is up to date.".to_owned(),
        UpdateState::Failed { reason } => {
            format!("The update could not be checked: {}.", because(reason))
        }
        UpdateState::Downloading { done, total, .. } => downloading(*done, *total),
        UpdateState::Installing { version } => {
            format!("Installing Notedown {version}. Notedown starts again after the update.")
        }
        UpdateState::InstallFailed { version, reason } => not_installed(version, reason),
        UpdateState::NotWritable { version, reason } => {
            let why = not_installed(version, reason);
            format!("{why} Download it and move it to the Applications folder.")
        }
    })
}

fn ready(version: &str) -> String {
    format!("Notedown {version} is ready. Install it now? Notedown starts again after the update.")
}

fn not_installed(version: &str, reason: &str) -> String {
    let reason = because(reason);
    format!("Notedown {version} could not be installed: {reason}.")
}

/// In whole MB, so that the line does not flicker.
fn downloading(done: u64, total: Option<u64>) -> String {
    const MB: u64 = 1_000_000;
    let done = done / MB;
    match total.filter(|total| *total > 0) {
        Some(total) => format!("Downloading, {done} of {} MB", total.div_ceil(MB)),
        None => format!("Downloading, {done} MB"),
    }
}

/// A reason that ends a sentence: without a period of its own, and never empty.
fn because(reason: &str) -> String {
    let reason = one_line(reason, ERROR);
    match reason.trim_end_matches('.') {
        "" => "no reason given".to_owned(),
        reason => reason.to_owned(),
    }
}
