//! Steps 2 and 3 of the setup: the account, and whether the server and the OCR work with it.

use notedown_app_core::config::Mode;
use notedown_app_core::login::{NO_MODE, NOT_ONE_LINE, Password};
use notedown_app_core::setup::ACCOUNT_MADE;
use notedown_app_core::status::Connection;

use super::super::account::{Doing, logged_in_line};
use super::super::checklist::{Seen, StepId};
use super::super::ocr::RECONNECT;
use super::super::{Answer, Ask, Row, Settings, Tone};
use crate::panel::Mark;
use crate::text::{NAME, one_line, silent};

/// The longest name of an account, as the command line takes it.
const LONGEST_NAME: usize = 64;

/// What step 2 does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountForm {
    #[default]
    LogIn,
    Create,
}

impl AccountForm {
    pub const ALL: [Self; 2] = [Self::LogIn, Self::Create];

    pub fn title(self) -> &'static str {
        match self {
            Self::LogIn => "Log in",
            Self::Create => "Create an account",
        }
    }
}

/// What the fields of the passwords have. The passwords stay in them until all is right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    pub has_password: bool,
    /// The program takes only the first line.
    pub is_one_line: bool,
    /// Both fields have the same.
    pub is_same: bool,
}

/// The row "Connect the OCR".
#[derive(Clone, PartialEq, Eq)]
pub struct Connect {
    pub note: String,
    pub tone: Tone,
    /// The button behind the field of the password. `None` when there is nothing to connect any more.
    pub button: Option<&'static str>,
}

silent!(Connect);

/// The name of an account from the part of its e-mail before the "@".
pub fn account_name(email: &str) -> String {
    let own = email.split('@').next().unwrap_or_default().to_lowercase();
    let mut name = String::new();
    for letter in own.chars() {
        match letter {
            'a'..='z' | '0'..='9' | '_' => name.push(letter),
            _ if name.ends_with('-') => {}
            _ => name.push('-'),
        }
    }
    let ends = ['-', '_'];
    let name = name.trim_matches(ends);
    // Only letters of one byte are left.
    let name = name[..name.len().min(LONGEST_NAME)].trim_end_matches(ends);
    match name {
        "" => "me".to_owned(),
        name => name.to_owned(),
    }
}

/// What makes the account on the other machine.
pub fn account_command(email: &str) -> String {
    let typed = one_line(email, NAME);
    let email = match typed.trim() {
        "" => "you@example.org",
        typed => typed,
    };
    let name = account_name(typed.trim());
    format!("notedown cloud account --data ~/notedown-data add {name} --email {email}")
}

/// The answers of the checks in step 3.
fn connection_rows(seen: &Seen, mode: Mode, has_login: bool) -> Vec<Row> {
    use Connection::{Failed, Reached, Refused, Unknown, Unreachable};
    const YES: (&str, Mark) = ("Yes", Mark::Fine);
    const UNKNOWN: (&str, Mark) = ("Not known yet", Mark::Off);
    let no = |value| (value, Mark::Problem);
    let answers = match seen.connection {
        Reached | Refused => YES,
        Unreachable | Failed => no("No"),
        Unknown => UNKNOWN,
    };
    let login = match seen.connection {
        Reached => YES,
        Refused => no("No. Log in again."),
        Unreachable | Failed | Unknown => UNKNOWN,
    };
    let writes = match seen.connection {
        Reached if has_login => YES,
        _ => UNKNOWN,
    };
    let ocr = match seen.connection {
        // Before the first answer nobody has looked at the folder yet.
        Unknown if !seen.pipeline => UNKNOWN,
        // That is only what comes next.
        _ if !seen.pipeline => ("Not connected yet", Mark::Waits),
        _ if seen.token_refused => no("No. Connect again."),
        _ => YES,
    };
    let mut rows = vec![
        ("The server answers", answers),
        ("The login works", login),
        ("Write access", writes),
    ];
    if mode == Mode::Remote {
        rows.push(("The OCR on this Mac reads from the server", ocr));
    }
    let rows = rows.into_iter();
    rows.map(|(title, (value, mark))| Row::new(title).value(value).mark(mark))
        .collect()
}

/// Step 2. The e-mail is [`super::super::account::Account::email`].
impl Settings {
    /// Which form is there. Only the server on this Mac can make an account from here.
    pub fn account_form(&self) -> AccountForm {
        match self.is_local() {
            true => self.setup.form,
            false => AccountForm::LogIn,
        }
    }

    pub fn choose_account_form(&mut self, form: AccountForm) {
        self.setup.form = form;
        self.setup.account_note = None;
    }

    /// The name of the new account, which follows the e-mail until somebody changes it.
    pub fn account_name(&self) -> String {
        if let Some(name) = &self.setup.name {
            return name.clone();
        }
        match self.account.email.trim() {
            "" => String::new(),
            email => account_name(email),
        }
    }

    pub fn name_account(&mut self, name: String) {
        self.setup.name = Some(name);
    }

    pub fn account_note(&self) -> (String, Tone) {
        if let Some(note) = &self.setup.account_note {
            return note.clone();
        }
        match self.account_form() {
            AccountForm::LogIn => {
                let (text, tone) = self.login_note();
                (text.into_owned(), tone)
            }
            AccountForm::Create => {
                let note = "Notedown makes the account and logs in with it.";
                (note.to_owned(), Tone::Plain)
            }
        }
    }

    /// Whether the button can be pressed. A form that is not right says so after the press.
    pub fn can_send_account(&self) -> bool {
        // While the place is saved nobody knows yet where it would go.
        let has_way = !self.server.saves() && self.waits(StepId::Account).is_none();
        self.account.is_free() && has_way
    }

    /// Whether the form is right. Else its note says why.
    pub fn check_account(&mut self, typed: Typed) -> bool {
        let Typed {
            has_password,
            is_one_line,
            is_same,
        } = typed;
        let is_empty = |text: &str| text.trim().is_empty();
        let no_email = is_empty(&self.account.email);
        let problem = match self.account_form() {
            AccountForm::LogIn if !self.has_place() => Some(NO_MODE),
            AccountForm::LogIn if no_email || !has_password => {
                Some("Enter the e-mail and the password.")
            }
            AccountForm::LogIn => (!is_one_line).then_some(NOT_ONE_LINE),
            AccountForm::Create if no_email => Some("Enter the e-mail."),
            AccountForm::Create if is_empty(&self.account_name()) => {
                Some("Enter the account name.")
            }
            AccountForm::Create if !has_password => Some("Enter a password."),
            AccountForm::Create if !is_one_line => Some(NOT_ONE_LINE),
            AccountForm::Create if !is_same => Some("The two passwords are not the same."),
            AccountForm::Create => None,
        };
        self.setup.account_note = problem.map(|why| (why.to_owned(), Tone::Bad));
        problem.is_none()
    }

    /// Logs in or makes the account, after [`check_account`](Self::check_account).
    pub fn send_account(&mut self, password: Password) -> Vec<Ask> {
        let typed = Typed {
            has_password: true,
            is_one_line: password.one_line().is_ok(),
            is_same: true,
        };
        if !self.can_send_account() || !self.check_account(typed) {
            return Vec::new();
        }
        self.setup.not_connected = None;
        let email = self.account.email.trim().to_owned();
        match self.account_form() {
            AccountForm::LogIn => {
                self.account.begin(Doing::LogIn);
                vec![Ask::LogIn { email, password }]
            }
            AccountForm::Create => {
                self.account.begin(Doing::Create);
                let name = self.account_name().trim().to_owned();
                vec![Ask::CreateAccount {
                    name,
                    email,
                    password,
                }]
            }
        }
    }

    /// Both ways to an account end here. An error of the OCR shows in step 3.
    pub(in crate::settings) fn setup_logged_in(&mut self, answer: &Answer) {
        let (Answer::LoggedIn(answer) | Answer::AccountCreated(answer)) = answer else {
            return;
        };
        self.setup.secrets += 1;
        self.setup.account_note = Some(match answer {
            Ok(done) => {
                self.setup.not_connected.clone_from(&done.not_connected);
                logged_in_line(done)
            }
            Err(why) if why == ACCOUNT_MADE => {
                // Only the login after it failed, so the form for that comes with the same e-mail.
                self.setup.form = AccountForm::LogIn;
                (why.clone(), Tone::Plain)
            }
            Err(why) => (why.clone(), Tone::Bad),
        });
    }

    /// The command that makes the account on the other machine. `None` on this Mac.
    pub fn account_command(&self) -> Option<String> {
        let is_elsewhere = self.config.mode == Mode::Remote;
        is_elsewhere.then(|| account_command(&self.account.email))
    }

    /// The same for the clipboard. The row says from now on that it was copied.
    pub fn copy_account_command(&mut self) -> Option<String> {
        let command = self.account_command();
        self.setup.has_copied = command.is_some();
        command
    }

    /// The row "No account yet?".
    pub fn command_note(&self) -> (&'static str, Tone) {
        match self.setup.has_copied {
            true => (
                "Copied. Run it on the other machine. It asks for the password.",
                Tone::Fine,
            ),
            false => (
                "Make the account on the other machine with this command.",
                Tone::Plain,
            ),
        }
    }
}

/// Step 3. A press of "Connect the OCR" is [`Settings::connect_ocr`].
impl Settings {
    pub fn connection_rows(&self) -> Vec<Row> {
        connection_rows(&self.seen(), self.config.mode, self.may_write())
    }

    pub fn check_note(&self) -> (&str, Tone) {
        match &self.setup.checked {
            _ if self.setup.checks => ("Checking...", Tone::Plain),
            None => ("Notedown checks the server and the OCR now.", Tone::Plain),
            Some(Ok(())) => ("Checked. The answers above are new.", Tone::Plain),
            Some(Err(why)) => (why, Tone::Bad),
        }
    }

    pub fn is_checking(&self) -> bool {
        self.setup.checks
    }

    pub fn check_again(&mut self) -> Vec<Ask> {
        if self.is_checking() {
            return Vec::new();
        }
        self.setup.checks = true;
        self.setup.checked = None;
        vec![Ask::CheckAgain]
    }

    pub(in crate::settings) fn was_checked(&mut self, answer: Result<(), String>) {
        self.setup.checks = false;
        self.setup.checked = Some(answer);
    }

    /// The row "Connect the OCR". `None` when there is no such row.
    pub fn connect_row(&self) -> Option<Connect> {
        let seen = self.seen();
        let is_known = seen.pipeline || seen.connection != Connection::Unknown;
        let is_elsewhere = self.config.mode == Mode::Remote && is_known;
        let first = "The OCR on this Mac logs in to the server with your password.";
        let (note, button) = match (seen.pipeline, seen.token_refused) {
            _ if !is_elsewhere => (None, None),
            (false, _) => (Some(first), Some("Connect")),
            (true, true) => (Some(RECONNECT), Some("Connect again")),
            (true, false) => (None, None),
        };
        // What the last press did stays after there is nothing to connect any more, but only when it worked.
        let last = self.ocr.connected();
        let last = last.filter(|(_, tone)| button.is_some() || *tone == Tone::Fine);
        let not_connected = self.setup.not_connected.as_deref();
        let (text, tone) = match (last, not_connected, note) {
            (Some(last), ..) => last,
            (None, Some(why), Some(_)) => (why, Tone::Bad),
            (None, _, note) => (note?, Tone::Plain),
        };
        Some(Connect {
            note: text.to_owned(),
            tone,
            button,
        })
    }
}
