//! The page Account: who is logged in where.

use std::borrow::Cow;

use notedown_app_core::actions::LoggedIn;
use notedown_app_core::config::{AppConfig, Mode, without_userinfo};
use notedown_app_core::login::NO_MODE;

use super::Tone;
use crate::text::silent;

/// The question before "Log out".
pub const QUESTION: &str = "Log out?";
pub const QUESTION_LINE: &str =
    "This deletes the login from this Mac. The notes stay where they are.";

pub const WRITE_NOTE: &str = "The app may change files on the Supernote only with write access.";

const LEAVES: &str =
    "Deletes the login from this Mac and forgets the account. The notes stay where they are.";
const OCR_STAYS: &str = "Log out leaves the OCR connection to the other machine.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Doing {
    LogIn,
    /// Makes an account, then logs in with it.
    Create,
    LogOut,
}

pub struct Account {
    /// The field of the form.
    pub email: String,
    /// The Keychain has a token for the account of the config.
    has_login: bool,
    doing: Option<Doing>,
    asks: bool,
    login: Option<(String, Tone)>,
    logout: Option<(String, Tone)>,
    /// How many logins and log outs there were. A read of the Keychain that is older does not count.
    changes: u64,
}

silent!(Account);

impl Account {
    pub(super) fn new(config: &AppConfig) -> Self {
        Self {
            email: config.email.clone().unwrap_or_default(),
            has_login: false,
            doing: None,
            asks: false,
            login: None,
            logout: None,
            changes: 0,
        }
    }

    pub(super) fn opened(&mut self, config: &AppConfig) {
        self.email = config.email.clone().unwrap_or_default();
        self.asks = false;
        self.login = None;
        self.logout = None;
    }

    /// Whether the question before "Log out" is there.
    pub fn asks(&self) -> bool {
        self.asks
    }

    /// Also with an account that is made for it.
    pub fn logs_in(&self) -> bool {
        matches!(self.doing, Some(Doing::LogIn | Doing::Create))
    }

    /// Nothing runs.
    pub(super) fn is_free(&self) -> bool {
        self.doing.is_none()
    }

    pub fn logs_out(&self) -> bool {
        self.doing == Some(Doing::LogOut)
    }

    pub(super) fn is_logged_in(&self, config: &AppConfig) -> bool {
        self.has_login && config.account.is_some()
    }

    pub(super) fn can_log_in(&self, config: &AppConfig, has_password: bool) -> bool {
        let is_ready = config.mode != Mode::NotSet;
        self.doing.is_none() && is_ready && has_password && !self.email.trim().is_empty()
    }

    /// Also an account without a token: a log out forgets it.
    pub(super) fn can_log_out(&self, config: &AppConfig) -> bool {
        self.doing.is_none() && config.account.is_some()
    }

    pub(super) fn login_note(&self, config: &AppConfig) -> (Cow<'_, str>, Tone) {
        if self.logs_in() {
            return ("Logging in.".into(), Tone::Plain);
        }
        if let Some((text, tone)) = &self.login {
            return (text.into(), *tone);
        }
        let same = |email: &str| email.trim().to_lowercase();
        let own = config.email.as_deref().unwrap_or_default();
        let text = match &config.account {
            _ if config.mode == Mode::NotSet => NO_MODE.into(),
            Some(account) if self.has_login && same(&self.email) != same(own) => {
                format!("Logging in as another account replaces {account}.").into()
            }
            _ => "Notedown keeps a write token in the Keychain of this Mac.".into(),
        };
        (text, Tone::Plain)
    }

    pub(super) fn logout_note(&self, config: &AppConfig) -> (String, Tone) {
        if let Some(note) = &self.logout {
            return note.clone();
        }
        let keeps_ocr = config.mode == Mode::Remote && self.is_logged_in(config);
        let text = match keeps_ocr {
            true => format!("{LEAVES} {OCR_STAYS}"),
            false => LEAVES.to_owned(),
        };
        (text, Tone::Plain)
    }

    pub(super) fn question(&mut self, asks: bool) {
        self.asks = asks;
    }

    pub(super) fn begin(&mut self, doing: Doing) {
        self.doing = Some(doing);
        self.asks = false;
        self.changes += 1;
        match doing {
            Doing::LogIn | Doing::Create => self.login = None,
            Doing::LogOut => self.logout = None,
        }
    }

    /// The number of a read of the Keychain.
    pub(super) fn read(&self) -> u64 {
        self.changes
    }

    /// The place or the account is another one, so an older read says nothing. Gives the number of the next.
    pub(super) fn another_login(&mut self) -> u64 {
        self.changes += 1;
        self.has_login = false;
        self.changes
    }

    /// What came of the last login says nothing of another server.
    pub(super) fn another_place(&mut self) {
        self.login = None;
        self.logout = None;
    }

    pub(super) fn was_read(&mut self, number: u64, has_login: bool) {
        if number == self.changes {
            self.has_login = has_login;
        }
    }

    pub(super) fn logged_in(&mut self, answer: Result<Box<LoggedIn>, String>) {
        self.doing = None;
        let done = match answer {
            Ok(done) => *done,
            Err(why) => {
                self.login = Some((why, Tone::Bad));
                return;
            }
        };
        self.has_login = true;
        self.logout = None;
        let (who, tone) = logged_in_line(&done);
        self.login = Some(match done.not_connected {
            Some(why) if tone == Tone::Fine => {
                (format!("{who} The OCR did not connect: {why}"), Tone::Bad)
            }
            _ => (who, tone),
        });
    }

    pub(super) fn logged_out(&mut self, answer: Result<(), String>) {
        self.doing = None;
        self.logout = Some(match answer {
            Ok(()) => {
                self.has_login = false;
                self.login = None;
                let gone = "Logged out. The login is deleted from this Mac.";
                (gone.to_owned(), Tone::Fine)
            }
            Err(why) => (why, Tone::Bad),
        });
    }
}

/// That the login worked, with what the Keychain said.
pub(super) fn logged_in_line(done: &LoggedIn) -> (String, Tone) {
    let who = done.config.account.as_deref().unwrap_or_default();
    let who = format!("Logged in as {who}.");
    match &done.keychain {
        Some(keychain) => (format!("{who} {keychain}"), Tone::Bad),
        None => (who, Tone::Fine),
    }
}

/// Who is logged in where: the names of the rows and what they say.
pub(super) fn rows(config: &AppConfig) -> [(&'static str, Cow<'_, str>); 3] {
    let server = match config.mode {
        Mode::Local => "This Mac".into(),
        Mode::Remote => match &config.server_url {
            Some(url) => without_userinfo(url).into(),
            None => "Not set".into(),
        },
        Mode::NotSet => "Not set up yet".into(),
    };
    [
        (
            "Account",
            config.account.as_deref().unwrap_or("None yet").into(),
        ),
        (
            "E-mail",
            config.email.as_deref().unwrap_or("None yet").into(),
        ),
        ("Server", server),
    ]
}
