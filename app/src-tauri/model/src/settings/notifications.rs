//! The page Notifications: which notices come, and what macOS allows.

use notedown_app_core::config::NotificationChoices;
use notedown_app_core::notify::deliver::Authorization;

use super::Tone;

pub const FOOTER: &str = "The dot on the menu bar icon shows problems also with notifications off.";

/// The switches of the page, from top to bottom. The first one is for all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Show,
    Sync,
    Ocr,
    Agent,
    Problems,
}

impl Choice {
    pub const ALL: [Self; 5] = [
        Self::Show,
        Self::Sync,
        Self::Ocr,
        Self::Agent,
        Self::Problems,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Show => "Show notifications",
            Self::Sync => "The Supernote synced",
            Self::Ocr => "OCR is done",
            Self::Agent => "An agent read new notes",
            Self::Problems => "Something needs attention",
        }
    }

    /// Empty for the first one, whose line says what macOS allows.
    pub fn note(self) -> &'static str {
        match self {
            Self::Show => "",
            Self::Sync => "How many files changed.",
            Self::Ocr => "How many notes are ready to read.",
            Self::Agent => "Which agent read them.",
            Self::Problems => {
                "The server does not answer, the OCR stopped or the Supernote has not synced for \
                 7 days."
            }
        }
    }

    fn of(self, choices: &mut NotificationChoices) -> &mut bool {
        match self {
            Self::Show => &mut choices.enabled,
            Self::Sync => &mut choices.sync,
            Self::Ocr => &mut choices.ocr,
            Self::Agent => &mut choices.agent,
            Self::Problems => &mut choices.problems,
        }
    }
}

/// What macOS allows, in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permission {
    pub text: &'static str,
    pub tone: Tone,
    /// Only System Settings can change it.
    pub opens_settings: bool,
}

#[derive(Debug, Default)]
pub struct Notifications {
    permission: Option<Authorization>,
    /// What the choices will be, while they are saved.
    wanted: Option<(Choice, NotificationChoices)>,
    /// How many changes there were. A read that is older than one does not count.
    changes: u64,
    problem: Option<String>,
}

impl Notifications {
    /// `None` until it was read.
    pub fn permission(&self) -> Option<Permission> {
        let (text, tone) = match self.permission? {
            Authorization::Allowed => ("Notedown may show notifications.", Tone::Plain),
            Authorization::Denied => (
                "Turned off in System Settings. Open System Settings to allow Notedown.",
                Tone::Bad,
            ),
            Authorization::Unknown => ("Notedown asks when you turn this on.", Tone::Plain),
            Authorization::Unavailable => ("Notifications need the installed app.", Tone::Plain),
        };
        Some(Permission {
            text,
            tone,
            opens_settings: self.permission == Some(Authorization::Denied),
        })
    }

    /// Why the last change was not saved.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub(super) fn opened(&mut self) {
        self.problem = None;
    }

    /// Whether the switch is on, and whether it is enabled. The one that is saved stays enabled, so that it
    /// keeps the focus, but a press does nothing then.
    pub(super) fn shows(&self, saved: NotificationChoices, choice: Choice) -> (bool, bool) {
        let mut choices = self.wanted.map_or(saved, |(_, choices)| choices);
        let is_free = self.wanted.is_none_or(|(changes, _)| changes == choice);
        let is_enabled = is_free && (choice == Choice::Show || choices.enabled);
        (*choice.of(&mut choices), is_enabled)
    }

    pub(super) fn set(
        &mut self,
        saved: NotificationChoices,
        choice: Choice,
        on: bool,
    ) -> Option<NotificationChoices> {
        if self.wanted.is_some() || !self.shows(saved, choice).1 {
            return None;
        }
        let mut choices = saved;
        *choice.of(&mut choices) = on;
        self.wanted = Some((choice, choices));
        self.changes += 1;
        self.problem = None;
        Some(choices)
    }

    /// The number of a read, `None` while a change runs. That one brings its own answer.
    pub(super) fn read(&self) -> Option<u64> {
        self.wanted.is_none().then_some(self.changes)
    }

    pub(super) fn was_read(&mut self, number: u64, permission: Authorization) {
        if self.read() == Some(number) {
            self.permission = Some(permission);
        }
    }

    pub(super) fn was_set(&mut self, answer: Result<Authorization, String>) {
        self.wanted = None;
        match answer {
            Ok(permission) => self.permission = Some(permission),
            Err(why) => self.problem = Some(why),
        }
    }
}
