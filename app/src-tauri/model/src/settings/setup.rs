//! The page Setup: what its seven steps have beside the parts of the other pages. The steps themselves are
//! in [`super::checklist`], the backup and the import in [`super::import_flow`].
//!
//! Step 1 uses the form of the page Server, with its question before a change that deletes the login. Step 2
//! uses the login of the page Account, step 3 the connection of the page OCR, step 4 its model and step 7 the
//! config of the page Agents.
//!
//! The page opens at the first step that is not done. That is known only after the first reads, and it is
//! decided once, so that nothing jumps while somebody works in it.

use std::path::{Path, PathBuf};

use notedown_app_core::config::{AppConfig, Mode};
use notedown_app_core::import_job::JobEvent;
use notedown_app_core::login::{NO_MODE, Password};
use notedown_app_core::setup::{ACCOUNT_MADE, ExistingFolder};
use notedown_app_core::status::{Connection, Status};
use notedown_app_core::supervisor::ChildState;

use super::account::{Doing, logged_in_line};
use super::checklist::{Facts, Seen, State, Step, StepId, opens_first, start_offered, steps};
use super::import_flow::{Command, ImportState, Input, Known, Line, Press, Reply, View, next};
use super::model_files::{ModelAnswer, ModelAsk};
use super::ocr::RECONNECT;
use super::server::{Run, ServerForm, Where};
use super::supernote::{self, FirstSync};
use super::{Answer, Ask, Row, Settings, Tone};
use crate::SettingsPage;
use crate::panel::Mark;
use crate::text::{ERROR, NAME, one_line, silent};
use crate::time::LocalTime;

pub const ACCOUNT_NOTE: &str = "Log in to an account of this server, or create one.";
pub const EMAIL_NOTE: &str = "The same e-mail the Supernote uses.";
pub const NAME_NOTE: &str = "Made from the e-mail. You can change it.";
pub const INSTRUCTIONS_NOTE: &str = "How to set up Notedown on the other machine.";
pub const KEEP_OFF: &str = "Do not write on the Supernote until this step is done.";
pub const BIN_NOTE: &str = "Restore what the Supernote should not have deleted.";

/// The longest name of an account, as the command line takes it.
const LONGEST_NAME: usize = 64;

/// What was found on this Mac.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The home folder, which shows as "~".
    pub home: Option<PathBuf>,
    pub folders: Vec<ExistingFolder>,
}

impl Found {
    pub(super) fn texts(&self) -> Vec<&str> {
        let folders = self.folders.iter().flat_map(|folder| {
            let accounts = folder.server.iter().flat_map(|server| &server.accounts);
            let names = accounts.flat_map(|account| [account.slug.as_str(), &account.email]);
            let url = folder.pipeline.iter().filter_map(|one| one.url.as_deref());
            folder.path.to_str().into_iter().chain(names).chain(url)
        });
        folders.collect()
    }
}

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

/// What the first look at the page waits for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    Status,
    Login,
    Model,
    Folder,
    Job,
}

/// What the steps 1 to 3 and 6 remember.
#[derive(Default)]
pub struct Setup {
    found: Found,
    /// The number of the newest look for the folders.
    looks: u64,
    /// The folder that the form got by itself. Another one was typed or picked, and stays.
    own_folder: String,
    /// The form from before "Use it", for when the place is not saved.
    before_use: Option<ServerForm>,
    /// The e-mail of the only account in the folder that is being saved.
    found_email: Option<String>,
    at_login_came: bool,

    form: AccountForm,
    /// The name of the account after somebody changed it.
    name: Option<String>,
    account_note: Option<(String, Tone)>,
    has_copied: bool,
    /// Goes on when the fields of the passwords have to be empty.
    secrets: u64,

    /// Why the OCR did not connect with the login of step 2.
    not_connected: Option<String>,
    /// Somebody waits for "Check again".
    checks: bool,
    checked: Option<Result<(), String>>,

    sync_problem: Option<String>,

    waits: Vec<Wait>,
    has_decided: bool,
    first: Option<StepId>,
}

silent!(Found, Setup, FoundRow, Connect);

/// A folder that was found on this Mac.
#[derive(Clone, PartialEq, Eq)]
pub struct FoundRow {
    pub note: String,
    /// The config uses it. Else it has the button "Use it".
    pub is_used: bool,
}

/// The row "Connect the OCR".
#[derive(Clone, PartialEq, Eq)]
pub struct Connect {
    pub note: String,
    pub tone: Tone,
    /// The button behind the field of the password. `None` when there is nothing to connect any more.
    pub button: Option<&'static str>,
}

impl Setup {
    fn opened(&mut self, form: &ServerForm, asks: &[Ask], knows_status: bool) {
        let waits = asks.iter().filter_map(|ask| match ask {
            Ask::HasLogin(_) => Some(Wait::Login),
            Ask::Model(ModelAsk::Read(_)) => Some(Wait::Model),
            Ask::Import(Command::ReadFolder(_)) => Some(Wait::Folder),
            Ask::Import(Command::ReadJob(_)) => Some(Wait::Job),
            _ => None,
        });
        let status = (!knows_status).then_some(Wait::Status);
        *self = Self {
            found: std::mem::take(&mut self.found),
            looks: self.looks,
            own_folder: form.folder.clone(),
            secrets: self.secrets + 1,
            checks: self.checks,
            waits: waits.chain(status).collect(),
            ..Self::default()
        };
    }

    fn look(&mut self) -> Ask {
        self.looks += 1;
        Ask::Find(self.looks)
    }

    /// Another mode has other accounts, and only this Mac can create one.
    fn another_mode(&mut self) {
        self.form = AccountForm::LogIn;
        self.name = None;
        self.account_note = None;
        self.has_copied = false;
        self.secrets += 1;
    }

    fn came(&mut self, what: Wait) {
        self.waits.retain(|wait| *wait != what);
    }
}

/// A path with the home folder as "~".
pub(super) fn short_path(path: &Path, home: Option<&Path>) -> String {
    let home = home.filter(|home| home.components().count() > 1);
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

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

/// The place that "Use it" saves. A folder with a server and an OCR counts as the one of a server.
fn place_of(folder: &ExistingFolder) -> ServerForm {
    let url = folder.pipeline.as_ref().and_then(|one| one.url.clone());
    let (runs, address) = match &folder.server {
        Some(_) => (Where::Here, String::new()),
        None => (Where::Elsewhere, url.unwrap_or_default()),
    };
    ServerForm {
        runs,
        address,
        folder: folder.path.display().to_string(),
    }
}

fn found_line(folder: &ExistingFolder, home: Option<&Path>) -> String {
    let place = one_line(&short_path(&folder.path, home), NAME);
    if let Some(server) = &folder.server {
        let names = server.accounts.iter();
        let names: Vec<_> = names.map(|one| one_line(&one.slug, NAME)).collect();
        let accounts = match &names[..] {
            [] => String::new(),
            [one] => format!(" with the account {one}"),
            [before @ .., last] => format!(" with the accounts {} and {last}", before.join(", ")),
        };
        return format!("Notedown found a server folder in {place}{accounts}.");
    }
    let url = folder.pipeline.as_ref().and_then(|one| one.url.as_deref());
    let to = url.map(|url| format!(" to {}", one_line(url, NAME)));
    let to = to.unwrap_or_default();
    format!("Notedown found an OCR connection in {place}{to}.")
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
        _ if !seen.pipeline => no("Not connected yet"),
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

/// The steps, and how the page opens and goes on.
impl Settings {
    /// What the page asks when it opens.
    pub(super) fn open_setup(&mut self) -> Vec<Ask> {
        let mut asks = vec![Ask::HasLogin(self.account.read())];
        asks.extend(self.model.opened());
        asks.extend(self.flow(Input::Opened));
        self.setup
            .opened(&self.server.form, &asks, self.seen.is_some());
        asks.push(self.setup.look());
        asks
    }

    /// The page is gone. A backup or an import that runs goes on.
    pub(super) fn close_setup(&mut self) {
        self.flow(Input::Closed);
        self.setup.secrets += 1;
        self.setup.at_login_came = false;
    }

    /// The config is another one. `before` is the last one.
    pub(super) fn setup_knows(&mut self, before: &AppConfig) -> Vec<Ask> {
        let now = &self.config;
        let is_other_place = before.mode != now.mode
            || before.data_dir != now.data_dir
            || before.server_url != now.server_url;
        let is_other_login = is_other_place || before.account != now.account;
        // What the status said belongs to the place and the account from before.
        if is_other_place {
            self.seen = None;
        } else if is_other_login && let Some(seen) = &mut self.seen {
            seen.another_login();
        }
        if before.mode != now.mode {
            self.setup.another_mode();
        }
        let is_there = self.page == SettingsPage::Setup;
        let came = !before.setup.autostart_offered && now.setup.autostart_offered;
        self.setup.at_login_came |= came && is_there;
        let mut asks = self.flow_knows();
        if is_other_login {
            let read = self.account.another_login();
            if is_there {
                asks.push(Ask::HasLogin(read));
            }
        }
        asks
    }

    /// The newest status. Give the newest config to [`Settings::know`] before it.
    pub fn know_status(&mut self, status: &Status, now_ms: u64) -> Vec<Ask> {
        self.seen = Some(Seen::new(status));
        self.flow(Input::Clock(now_ms));
        let asks = self.flow_knows();
        self.setup.came(Wait::Status);
        self.decide();
        asks
    }

    fn seen(&self) -> Seen {
        self.seen.clone().unwrap_or_default()
    }

    /// Something that the page waits for is there.
    pub(super) fn setup_hears(&mut self, answer: &Answer) {
        self.setup.came(match answer {
            Answer::HasLogin(..) => Wait::Login,
            Answer::Model(ModelAnswer::Read(..)) => Wait::Model,
            Answer::Import(Reply::Folder(..)) => Wait::Folder,
            Answer::Import(Reply::Job(..)) => Wait::Job,
            _ => return,
        });
    }

    /// Finds the step at which the page opens as soon as all is known, once.
    pub(super) fn decide(&mut self) {
        let is_there = self.page == SettingsPage::Setup;
        if is_there && !self.setup.has_decided && self.setup.waits.is_empty() {
            self.setup.first = opens_first(&self.steps());
            self.setup.has_decided = true;
        }
    }

    /// Whether all is known that the steps depend on. Until then the page only says that it looks.
    pub fn knows_steps(&self) -> bool {
        self.setup.has_decided
    }

    /// The step that is at the top of the view when the page opened. `None` while the first answers are
    /// still to come, and when nothing is left to do.
    pub fn first_step(&self) -> Option<StepId> {
        self.setup.first
    }

    fn with_facts<T>(&self, tell: impl FnOnce(&Facts<'_>) -> T) -> T {
        tell(&Facts {
            seen: &self.seen(),
            config: &self.config,
            model: self.model.state(),
            job: self.import.job(),
            has_login: self.may_write(),
            files_on_server: self.import.files_on_server(),
            again_runs: self.import.again_runs(),
        })
    }

    pub fn steps(&self) -> [Step; 7] {
        self.with_facts(steps)
    }

    /// Whether the controls of the step may be behind its title. One that works, that is to do or that has a
    /// problem is always open.
    pub fn can_fold(&self, step: &Step) -> bool {
        let is_bad = |note: &Option<(String, Tone)>| {
            let tone = note.as_ref().map(|(_, tone)| *tone);
            tone == Some(Tone::Bad)
        };
        let has_problem = match step.id {
            StepId::Server => {
                let is_bad = self.server.save_note().1 == Tone::Bad;
                is_bad || self.server.asks() || !self.can_run() || self.server.run_note().is_some()
            }
            StepId::Account => is_bad(&self.setup.account_note) || self.account.logs_in(),
            StepId::Connection => {
                let row = self.connect_row();
                row.is_some_and(|row| row.tone == Tone::Bad || row.button.is_some())
            }
            StepId::Model => self.model.problem().is_some(),
            StepId::Import => self.import.has_problem(),
            StepId::Supernote => self.setup.sync_problem.is_some(),
            StepId::Agent => false,
        };
        step.state == State::Done && !has_problem
    }

    fn can_run(&self) -> bool {
        self.server.can_run()
    }

    /// The fields of the passwords have to be empty when this is another number.
    pub fn password_round(&self) -> u64 {
        self.setup.secrets
    }
}

/// Step 1. The fields are [`super::server::Server::form`]; to save and the question before it are the ones of
/// the page Server.
impl Settings {
    pub fn found_folders(&self) -> Vec<FoundRow> {
        let home = self.setup.found.home.as_deref();
        let folders = self.setup.found.folders.iter();
        let rows = folders.map(|folder| FoundRow {
            note: found_line(folder, home),
            is_used: !place_of(folder).is_changed(&self.config),
        });
        rows.collect()
    }

    /// "Use it" on the row with this number: saves the folder, or asks first when that deletes the login.
    pub fn use_folder(&mut self, row: usize) -> Vec<Ask> {
        let Some(folder) = self.setup.found.folders.get(row) else {
            return Vec::new();
        };
        let accounts = folder.server.iter().flat_map(|server| &server.accounts);
        let mut emails = accounts.map(|account| &account.email);
        let email = match (emails.next(), emails.next()) {
            (Some(only), None) => Some(only.clone()),
            _ => None,
        };
        let form = place_of(folder);
        let before = std::mem::replace(&mut self.server.form, form);
        if !self.can_save() {
            self.server.form = before;
            return Vec::new();
        }
        let asks = self.save_place();
        self.setup.before_use = Some(before);
        self.setup.found_email = email;
        asks
    }

    /// The place was not saved, so the form is as it was before "Use it".
    pub(super) fn forget_use(&mut self) {
        self.setup.found_email = None;
        if let Some(before) = self.setup.before_use.take() {
            self.server.form = before;
        }
    }

    /// Another place needs another folder, unless somebody typed or picked one.
    pub fn choose_where(&mut self, runs: Where) {
        let form = &mut self.server.form;
        form.runs = runs;
        if form.folder != self.setup.own_folder {
            return;
        }
        let now = ServerForm::of(&self.config);
        let is_saved = self.config.mode != Mode::NotSet && now.runs == runs;
        // The OCR of another machine stays out of the folder of a server.
        let found = &self.setup.found;
        let mut folders = found.folders.iter();
        let has_server = folders.any(|folder| {
            let path = short_path(&folder.path, found.home.as_deref());
            folder.server.is_some() && path == "~/notedown-data"
        });
        form.folder = match has_server && runs == Where::Elsewhere && !is_saved {
            true => "~/notedown-mac".to_owned(),
            false => now.folder,
        };
        self.setup.own_folder.clone_from(&form.folder);
    }

    /// The place was saved, or not.
    pub(super) fn setup_saved(&mut self, is_saved: bool) -> Vec<Ask> {
        if self.page != SettingsPage::Setup {
            return Vec::new();
        }
        if !is_saved {
            self.forget_use();
            return Vec::new();
        }
        let found = self.setup.found_email.take();
        if let Some(email) = found.or_else(|| self.config.email.clone()) {
            self.account.email = email;
        }
        self.setup.before_use = None;
        self.setup.own_folder = self.config.data_dir.display().to_string();
        self.setup.not_connected = None;
        vec![self.setup.look()]
    }

    /// The note of the row "Start". `None` when there is nothing to start.
    pub fn start_note(&self) -> Option<(&str, Tone)> {
        let note = match self.server.run_note() {
            Some(why) => (why, Tone::Bad),
            None => (
                "Start runs the server and the OCR on this Mac.",
                Tone::Plain,
            ),
        };
        self.with_facts(start_offered).then_some(note)
    }

    pub fn start_server(&mut self) -> Vec<Ask> {
        match self.start_note().is_some() {
            true => self.run(Run::Start),
            false => Vec::new(),
        }
    }

    /// The row "Start at login", after the first save of "This Mac" turned that on.
    pub fn at_login_note(&self) -> Option<&'static str> {
        let note = "Start at login is on, so the Supernote can always sync.";
        self.setup.at_login_came.then_some(note)
    }

    pub(super) fn were_found(&mut self, number: u64, found: Found) {
        if number == self.setup.looks {
            self.setup.found = found;
        }
    }
}

/// Step 2. The e-mail is [`super::account::Account::email`].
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
        let name = self.setup.name.clone();
        name.unwrap_or_else(|| account_name(&self.account.email))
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
        self.account.is_free()
    }

    /// Whether the form is right. Else its note says why. The passwords stay in their fields for this:
    /// `is_same` says that both of them are the same.
    pub fn check_account(&mut self, has_password: bool, is_same: bool) -> bool {
        let is_empty = |text: &str| text.trim().is_empty();
        let no_email = is_empty(&self.account.email);
        let problem = match self.account_form() {
            AccountForm::LogIn if !self.has_place() => Some(NO_MODE),
            AccountForm::LogIn if no_email || !has_password => {
                Some("Enter the e-mail and the password.")
            }
            AccountForm::LogIn => None,
            AccountForm::Create if no_email => Some("Enter the e-mail."),
            AccountForm::Create if is_empty(&self.account_name()) => {
                Some("Enter the account name.")
            }
            AccountForm::Create if !has_password => Some("Enter a password."),
            AccountForm::Create if !is_same => Some("The two passwords are not the same."),
            AccountForm::Create => None,
        };
        self.setup.account_note = problem.map(|why| (why.to_owned(), Tone::Bad));
        problem.is_none()
    }

    /// Logs in or makes the account, after [`check_account`](Self::check_account).
    pub fn send_account(&mut self, password: Password) -> Vec<Ask> {
        if !self.can_send_account() || !self.check_account(true, true) {
            return Vec::new();
        }
        if let Err(why) = password.one_line() {
            self.setup.account_note = Some((why.to_owned(), Tone::Bad));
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
    pub(super) fn setup_logged_in(&mut self, answer: &Answer) {
        let (Answer::LoggedIn(answer) | Answer::AccountCreated(answer)) = answer else {
            return;
        };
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

    pub(super) fn was_checked(&mut self, answer: Result<(), String>) {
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

/// Step 5.
impl Settings {
    fn flow(&mut self, input: Input) -> Vec<Ask> {
        let (state, commands) = next(&self.import, input);
        self.import = state;
        commands.into_iter().map(Ask::Import).collect()
    }

    fn flow_knows(&mut self) -> Vec<Ask> {
        let known = Known::new(&self.config, &self.seen());
        self.flow(Input::Know(known))
    }

    /// A backup or an import says how it goes. It goes on without the page.
    pub fn hear_job(&mut self, event: JobEvent, now_ms: u64) -> Vec<Ask> {
        self.flow(Input::Clock(now_ms));
        self.flow(Input::Job(event))
    }

    pub(super) fn import_answer(&mut self, reply: Reply, now_ms: u64) -> Vec<Ask> {
        self.flow(Input::Clock(now_ms));
        self.flow(Input::Reply(reply))
    }

    /// Somebody picked the folder for the backup.
    pub(super) fn backup_chosen(&mut self, folder: PathBuf) {
        self.flow(Input::FolderChosen(folder));
    }

    pub(super) fn snbak_chosen(&mut self, file: PathBuf, now_ms: u64) -> Vec<Ask> {
        self.flow(Input::Clock(now_ms));
        self.flow(Input::SnbakChosen(file))
    }

    /// The clock moves while the page is there.
    pub(super) fn tick_import(&mut self, now_ms: u64) {
        self.flow(Input::Clock(now_ms));
    }

    pub fn type_backup_address(&mut self, address: String) {
        self.flow(Input::Address(address));
    }

    /// What step 5 shows. `None` while an earlier step holds it up and no job ended here.
    pub fn import_view(&self, local: &dyn LocalTime) -> Option<View> {
        let is_blocked = self.steps()[StepId::Import as usize].state == State::Blocked;
        let view = || self.import.view(local, self.setup.found.home.as_deref());
        if !is_blocked {
            return Some(view());
        }
        if !self.is_local() || !self.import.has_result() {
            return None;
        }
        let mut view = view();
        // The server starts again after an import, or it did not start.
        let server = self.seen.as_ref().and_then(|seen| seen.server.as_ref());
        let is_up = matches!(
            server,
            Some(ChildState::Running { .. } | ChildState::Starting)
        );
        if !is_up {
            view.rows.push(Line {
                title: "Server".to_owned(),
                note: "Press Start in step 1.".to_owned(),
                tone: Tone::Bad,
                list: Vec::new(),
                controls: Vec::new(),
            });
        }
        Some(view)
    }

    /// A press in step 5. One that is not offered does nothing.
    pub fn press_import(&mut self, press: Press, now_ms: u64) -> Vec<Ask> {
        self.flow(Input::Clock(now_ms));
        let view = self.import_view(&super::import_flow::NoWords);
        match view.is_some_and(|view| view.offers(press)) {
            true => self.flow(Input::Press(press)),
            false => Vec::new(),
        }
    }

    /// The state of step 5, for what [`Settings::import_view`] does not say.
    pub fn import(&self) -> &ImportState {
        &self.import
    }
}

/// Step 6.
impl Settings {
    /// What the check of the first sync found.
    pub fn first_sync(&self) -> FirstSync {
        supernote::first_sync(&self.config)
    }

    /// What to do on the Supernote, with the address of the newest look.
    pub fn device_rows(&self) -> Vec<Row> {
        let is_done = self.steps()[StepId::Supernote as usize].state == State::Done;
        let url = self.address.part().url.as_deref();
        supernote::setup_rows(self.config.mode, url, is_done)
    }

    /// "I have seen this": the deletes of the first sync are fine.
    pub fn see_first_sync(&mut self) -> Vec<Ask> {
        self.setup.sync_problem = None;
        vec![Ask::SeeFirstSync]
    }

    pub(super) fn first_sync_seen(&mut self, answer: Result<(), String>) {
        self.setup.sync_problem = answer.err();
    }

    pub fn sync_problem(&self) -> Option<String> {
        let problem = self.setup.sync_problem.as_deref();
        problem.map(|why| one_line(why, ERROR))
    }
}
