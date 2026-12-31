//! The page Setup: what its seven steps have beside the parts of the other pages. The steps themselves are
//! in [`super::checklist`], the backup and the import in [`super::import_flow`].
//!
//! Step 1 uses the form of the page Server, with its question before a change that deletes the login. Step 2
//! uses the login of the page Account, step 3 the connection of the page OCR, step 4 its model and step 7 the
//! config of the page Agents.
//!
//! The page opens at the first step that is not done. That is known only after the first reads, and it is
//! decided once, so that nothing jumps while somebody works in it.

mod login;
mod place;

use std::path::PathBuf;

use notedown_app_core::config::AppConfig;
use notedown_app_core::import_job::JobEvent;
use notedown_app_core::status::{Status, Subject};
use notedown_app_core::supervisor::ChildState;

use super::checklist::{Facts, Seen, State, Step, StepId, opens_first, steps};
use super::import_flow::{
    Command, ImportState, Input, Known, Line, Lines, Press, Reply, View, next,
};
use super::model_files::{ModelAnswer, ModelAsk};
use super::server::ServerForm;
use super::supernote::{self, FirstSync};
use super::{Answer, Ask, Row, Settings, Tone};
use crate::SettingsPage;
use crate::text::{ERROR, one_line, silent};
use crate::time::LocalTime;

pub use login::{AccountForm, Connect, Typed, account_command, account_name};
pub(super) use place::short_path;
pub use place::{Found, FoundRow};

pub const ACCOUNT_NOTE: &str = "Log in to an account of this server, or create one.";
pub const EMAIL_NOTE: &str = "The same e-mail the Supernote uses.";
pub const NAME_NOTE: &str = "Made from the e-mail. You can change it.";
pub const INSTRUCTIONS_NOTE: &str = "How to set up Notedown on the other machine.";
pub const KEEP_OFF: &str = "Do not write on the Supernote until this step is done.";
/// Why nothing can be sent from a step that stays open though it waits.
const WAITS: &str = "Do the steps above first.";
pub const BIN_NOTE: &str = "Restore what the Supernote should not have deleted.";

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
    /// How often the place was another one.
    places: u64,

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

silent!(Setup);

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
            places: self.places,
            checks: self.checks,
            waits: waits.chain(status).collect(),
            ..Self::default()
        };
    }

    fn look(&mut self) -> Ask {
        self.looks += 1;
        Ask::Find(self.looks)
    }

    /// Another place has other accounts, and no password goes to a server that it was not typed for.
    fn another_place(&mut self) {
        self.form = AccountForm::LogIn;
        self.name = None;
        self.account_note = None;
        self.has_copied = false;
        self.secrets += 1;
        self.places += 1;
        self.not_connected = None;
        self.checked = None;
        self.sync_problem = None;
    }

    fn came(&mut self, what: Wait) {
        self.waits.retain(|wait| *wait != what);
    }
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
            self.setup.another_place();
            self.account.another_place();
            self.ocr.another_place();
        } else if is_other_login && let Some(seen) = &mut self.seen {
            seen.another_login();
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

    /// The place and the account of the config. Only a status about them counts.
    pub fn subject(&self) -> Subject {
        Subject::of(&self.config)
    }

    /// The newest status. Give the newest config to [`Settings::know`] before it. One about another place or
    /// account is dropped: its answers began before the change, and the next status is on its way.
    pub fn know_status(&mut self, status: &Status, now_ms: u64) -> Vec<Ask> {
        if status.subject != self.subject() {
            return Vec::new();
        }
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
            Answer::Import(Reply::Job(..) | Reply::JobNotRead) => Wait::Job,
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
            stopped: self.import.stopped(),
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

    /// The form of the step was sent, and its answer is still to come.
    pub fn is_sending(&self, step: StepId) -> bool {
        match step {
            StepId::Server => !self.can_run(),
            StepId::Account => self.account.logs_in(),
            StepId::Connection => self.ocr.connects(),
            _ => false,
        }
    }

    /// Why the button of its form is off while an earlier step is to do. What is typed stays.
    pub fn waits(&self, step: StepId) -> Option<&'static str> {
        let is_blocked = self.steps()[step as usize].state == State::Blocked;
        is_blocked.then_some(WAITS)
    }

    /// The note beside that button, with the reason. What went wrong before stays, and so does what runs.
    pub fn waiting_note(&self, step: StepId, (note, tone): (&str, Tone)) -> (String, Tone) {
        match self.waits(step).filter(|_| !self.is_sending(step)) {
            None => (note.to_owned(), tone),
            Some(why) if tone == Tone::Bad => {
                (format!("{}. {why}", note.trim_end_matches('.')), tone)
            }
            Some(why) => (why.to_owned(), Tone::Plain),
        }
    }

    /// Whether the step has something that somebody typed and that is not saved. The fields of the passwords are
    /// the page's own.
    pub fn has_changed_form(&self, step: StepId) -> bool {
        let is_other = |typed: &str, saved: &Option<String>| {
            let saved = saved.as_deref().unwrap_or_default();
            typed.trim().to_lowercase() != saved.trim().to_lowercase()
        };
        match step {
            StepId::Server => self.server.form.is_changed(&self.config),
            StepId::Account => is_other(&self.account.email, &self.config.email),
            StepId::Import => {
                let typed = self.import.address();
                let is_empty = typed.trim().is_empty();
                !is_empty && is_other(typed, &self.config.setup.backup_url)
            }
            _ => false,
        }
    }

    fn can_run(&self) -> bool {
        self.server.can_run()
    }

    /// The same for the pages that keep what is typed while a login runs: only another place empties them.
    pub fn place_round(&self) -> u64 {
        self.setup.places
    }

    /// The fields of the passwords have to be empty when this is another number.
    pub fn password_round(&self) -> u64 {
        self.setup.secrets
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
    pub(super) fn tick_import(&mut self, now_ms: u64) -> Vec<Ask> {
        self.flow(Input::Tick(now_ms))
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
                list: Lines::default(),
                controls: Vec::new(),
            });
        }
        Some(view)
    }

    /// The same for a step 5 that stays open because somebody works in its fields. Nothing begins from there
    /// while an earlier step holds it up.
    pub fn held_import_view(&self, local: &dyn LocalTime) -> Option<View> {
        let waits = || {
            let mut view = self.import.view(local, self.setup.found.home.as_deref());
            view.waits(WAITS);
            view
        };
        let view = self.import_view(local);
        view.or_else(|| self.is_local().then(waits))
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
        supernote::setup_rows(&self.config, url, is_done)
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
