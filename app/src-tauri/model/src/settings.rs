//! The settings window: what its pages show, what a press asks of the core and what an answer changes.
//!
//! [`Settings`] is what somebody can change. It lives as long as the app, so that a change goes on and
//! is heard of when its page or the window is closed. [`Words`] is what only comes from the status, made
//! anew when that or the time changes.
//!
//! What a page needs of the core comes out as an [`Ask`]. Each has one [`Answer`], also when it could not
//! be done ([`Ask::lost`]). Before each answer the caller gives the newest config to [`Settings::know`].

pub mod about;
pub mod account;
pub mod address;
pub mod agents;
pub mod general;
pub mod notifications;
pub mod pages;
pub mod server;
pub mod supernote;

use std::borrow::Cow;
use std::net::Ipv4Addr;
use std::path::PathBuf;

use notedown_app_core::actions::{LoggedIn, ProcessLogs};
use notedown_app_core::config::{AppConfig, Mode, NotificationChoices};
use notedown_app_core::device_address::Addresses;
use notedown_app_core::links::{ABOUT_LINKS, DOWNLOAD_PAGE, NOTIFICATIONS_PANE, WIFI_PANE};
use notedown_app_core::login::Password;
use notedown_app_core::notify::deliver::Authorization;
use notedown_app_core::status::Status;
use notedown_app_core::update::UpdateState;

use crate::SettingsPage;
use crate::panel::Mark;
use crate::text::{NAME, one_line, silent};
use crate::time::{LocalTime, Times};
use about::About;
use account::{Account, Doing};
use address::Address;
use agents::Agents;
use general::General;
use notifications::{Choice, Notifications};
use server::{Run, Server};

/// How a line below a title is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Fine,
    Bad,
}

/// What the browser or System Settings can open from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Support,
    GitHub,
    /// Where the newest version can be downloaded.
    Download,
    /// What macOS allows Notedown to show.
    NotificationSettings,
    /// The networks, each with its private address.
    WifiSettings,
    /// The page of the router with this address, see [`Link::router`].
    Router(Ipv4Addr),
}

impl Link {
    /// One of each kind.
    pub const ALL: [Self; 6] = [
        Self::Support,
        Self::GitHub,
        Self::Download,
        Self::NotificationSettings,
        Self::WifiSettings,
        Self::Router(Ipv4Addr::new(192, 168, 1, 1)),
    ];

    /// `None` for an address that no router at home has.
    pub fn router(ip: Ipv4Addr) -> Option<Self> {
        ip.is_private().then_some(Self::Router(ip))
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Support => "Support Me",
            Self::GitHub => "GitHub",
            Self::Download => "Update",
            Self::NotificationSettings => "Open System Settings",
            Self::WifiSettings => "Open Wi-Fi Settings",
            Self::Router(_) => "Open Router Settings",
        }
    }

    pub fn url(self) -> Cow<'static, str> {
        let url = match self {
            Self::Support => ABOUT_LINKS[0],
            Self::GitHub => ABOUT_LINKS[1],
            Self::Download => DOWNLOAD_PAGE,
            Self::NotificationSettings => NOTIFICATIONS_PANE,
            Self::WifiSettings => WIFI_PANE,
            Self::Router(ip) => return format!("http://{ip}").into(),
        };
        url.into()
    }
}

/// Where the server runs, as somebody typed it.
#[derive(Clone, PartialEq, Eq)]
pub struct Place {
    pub mode: Mode,
    pub folder: String,
    pub address: Option<String>,
}

silent!(Place);

/// What the caller has to do. All of it can block but [`ChooseFolder`](Self::ChooseFolder).
pub enum Ask {
    /// Whether Notedown starts at login. The answer has the same number.
    AtLogin(u64),
    SetAtLogin(bool),
    /// What macOS allows. The answer has the same number.
    Permission(u64),
    SetNotifications(NotificationChoices),
    /// Whether the Keychain has a login. The answer has the same number.
    HasLogin(u64),
    /// The last output of the programs.
    Logs,
    SetPlace(Place),
    Run(Run),
    LogIn {
        email: String,
        password: Password,
    },
    LogOut,
    CheckUpdate,
    Open(Link),
    /// Opens the dialog for a folder, which begins at this one.
    ChooseFolder(String),
}

/// Without what is in it: an e-mail, a path.
impl std::fmt::Debug for Ask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::SetAtLogin(on) => return write!(f, "SetAtLogin({on})"),
            Self::Run(run) => return write!(f, "Run({run:?})"),
            Self::Open(link) => return write!(f, "Open({link:?})"),
            Self::AtLogin(_) => "AtLogin",
            Self::Permission(_) => "Permission",
            Self::SetNotifications(_) => "SetNotifications",
            Self::HasLogin(_) => "HasLogin",
            Self::Logs => "Logs",
            Self::SetPlace(_) => "SetPlace",
            Self::LogIn { .. } => "LogIn",
            Self::LogOut => "LogOut",
            Self::CheckUpdate => "CheckUpdate",
            Self::ChooseFolder(_) => "ChooseFolder",
        };
        f.write_str(name)
    }
}

/// What came of an [`Ask`]. The errors are for the user.
pub enum Answer {
    AtLogin(u64, bool),
    /// What is set after the change, and why it is not what was wanted.
    AtLoginSet(bool, Option<String>),
    Permission(u64, Authorization),
    Notifications(Result<Authorization, String>),
    HasLogin(u64, bool),
    Logs(ProcessLogs),
    /// With the note about a login that is still in the Keychain.
    Place(Result<Option<String>, String>),
    Ran(Result<(), String>),
    LoggedIn(Result<Box<LoggedIn>, String>),
    LoggedOut(Result<(), String>),
    NotOpened(Link, String),
    /// The folder that somebody picked. Nothing comes after Cancel.
    Folder(PathBuf),
    /// The read of this did not work. The page shows what it showed.
    NotRead,
    LogsNotRead,
}

const DID_NOT_WORK: &str = "That did not work.";

impl Ask {
    /// The answer when there is no other one: the call broke, or the system gave no thread.
    pub fn lost(&self) -> Answer {
        let why = || DID_NOT_WORK.to_owned();
        match self {
            Self::SetAtLogin(on) => Answer::AtLoginSet(!on, Some(why())),
            Self::SetNotifications(_) => Answer::Notifications(Err(why())),
            Self::Logs => Answer::LogsNotRead,
            Self::SetPlace(_) => Answer::Place(Err(why())),
            Self::Run(_) => Answer::Ran(Err(why())),
            Self::LogIn { .. } => Answer::LoggedIn(Err(why())),
            Self::LogOut => Answer::LoggedOut(Err(why())),
            Self::Open(link) => Answer::NotOpened(*link, why()),
            Self::AtLogin(_)
            | Self::Permission(_)
            | Self::HasLogin(_)
            | Self::CheckUpdate
            | Self::ChooseFolder(_) => Answer::NotRead,
        }
    }
}

/// A row that only says something.
#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub title: String,
    /// The line below the title.
    pub note: Option<String>,
    /// What stands at the right.
    pub value: Option<String>,
    /// The mark before the value.
    pub mark: Option<Mark>,
}

impl Row {
    fn new(title: &str) -> Self {
        Self {
            title: title.to_owned(),
            note: None,
            value: None,
            mark: None,
        }
    }

    fn note(self, note: &str) -> Self {
        Self {
            note: Some(note.to_owned()),
            ..self
        }
    }

    fn value(self, value: &str) -> Self {
        Self {
            value: Some(value.to_owned()),
            ..self
        }
    }

    fn mark(self, mark: Mark) -> Self {
        Self {
            mark: Some(mark),
            ..self
        }
    }
}

/// What the pages say of the status.
#[derive(Clone, PartialEq, Eq)]
pub struct Words {
    /// The state of the device.
    pub supernote: Vec<Row>,
    /// How far the import is.
    pub import: &'static str,
    /// What to do on the device.
    pub connect: Vec<Row>,
    pub agents: Vec<Row>,
    /// The server and the OCR. Empty until it is known where the server runs.
    pub programs: Vec<Row>,
    /// There is something to stop.
    pub something_runs: bool,
    /// When the words change only because time goes by.
    pub next_change_ms: Option<u64>,
    /// What the pages show of the config.
    config: Vec<String>,
}

silent!(Row, Words, Settings);

impl Words {
    /// `status` is `None` until the first one came.
    pub fn new(
        status: Option<&Status>,
        config: &AppConfig,
        now_ms: u64,
        local: &dyn LocalTime,
    ) -> Self {
        let mut times = Times::new(now_ms, local);
        let urls = status.map_or(&[][..], |status| &status.server.device_urls);
        let urls: Vec<_> = urls.iter().map(|url| one_line(url, NAME)).collect();
        let shown = [&config.account, &config.email, &config.server_url];
        let shown = shown.into_iter().flatten().cloned();
        Self {
            supernote: supernote::rows(status, &mut times),
            import: supernote::import(status.and_then(|status| status.account.as_ref())),
            connect: supernote::connect(config.mode, &urls),
            agents: agents::rows(status, &mut times),
            programs: server::rows(status, config.mode),
            something_runs: status.is_some_and(server::something_runs),
            next_change_ms: times.next_ms(),
            config: shown
                .chain([config.data_dir.display().to_string()])
                .collect(),
        }
    }

    /// Every text that came from outside or can have letters of any script. Give them to
    /// `fonts::ensure` on the worker before the window draws them.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let rows = [&self.supernote, &self.connect, &self.agents, &self.programs];
        let rows = rows.into_iter().flatten().flat_map(|row| {
            let more = [&row.note, &row.value].into_iter().flatten();
            std::iter::once(&row.title).chain(more)
        });
        rows.chain(&self.config).map(String::as_str)
    }
}

/// What somebody can change in the settings.
pub struct Settings {
    page: SettingsPage,
    config: AppConfig,
    /// The program that an agent starts.
    program: String,
    pub general: General,
    pub notifications: Notifications,
    pub agents: Agents,
    pub server: Server,
    pub account: Account,
    pub address: Address,
    pub about: About,
    not_opened: Option<(Link, String)>,
}

impl Settings {
    /// `program` is the path of the `notedown` program in the app.
    pub fn new(config: AppConfig, program: String) -> Self {
        Self {
            page: SettingsPage::General,
            general: General::default(),
            notifications: Notifications::default(),
            agents: Agents::default(),
            server: Server::new(&config),
            account: Account::new(&config),
            address: Address::new(&config),
            about: About::default(),
            not_opened: None,
            config,
            program,
        }
    }

    pub fn page(&self) -> SettingsPage {
        self.page
    }

    /// The window opens at `page`. What somebody typed before is gone.
    pub fn open(&mut self, page: SettingsPage) -> Vec<Ask> {
        self.page = page;
        self.not_opened = None;
        self.agents = Agents::default();
        self.general.opened();
        self.notifications.opened();
        self.server.opened(&self.config);
        self.account.opened(&self.config);
        self.address.is_open = false;
        self.address.comes_into_view = false;
        let mut asks = self.front();
        match page {
            SettingsPage::Server => asks.extend(self.logs()),
            SettingsPage::Account => asks.push(Ask::HasLogin(self.account.read())),
            _ => {}
        }
        asks
    }

    /// Goes to `page`. When it is there already, nothing changes.
    pub fn show(&mut self, page: SettingsPage) -> Vec<Ask> {
        match page == self.page {
            true => Vec::new(),
            false => self.open(page),
        }
    }

    /// The window came to the front: System Settings or the Finder can have changed something.
    pub fn front(&mut self) -> Vec<Ask> {
        match self.page {
            SettingsPage::General => {
                let read = self.general.read();
                read.map(Ask::AtLogin).into_iter().collect()
            }
            SettingsPage::Notifications => {
                let read = self.notifications.read();
                read.map(Ask::Permission).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// The config is another one now, or the same.
    pub fn know(&mut self, config: AppConfig) {
        self.config = config;
        self.address.make(&self.config);
    }

    /// What the last look for the address of this Mac found.
    pub fn know_address(&mut self, known: Addresses) {
        self.address.is(known, &self.config);
    }

    /// Opens the page with the address for the Supernote, at the address.
    pub fn show_address(&mut self) -> Vec<Ask> {
        let asks = self.show(SettingsPage::Supernote);
        self.address.comes_into_view = true;
        asks
    }

    /// The open page shows the address of this Mac, so somebody has to look for it.
    pub fn needs_address(&self) -> bool {
        address::is_on(self.page, self.config.mode)
    }

    pub fn answer(&mut self, answer: Answer, now_ms: u64) -> Vec<Ask> {
        match answer {
            Answer::AtLogin(number, on) => self.general.was_read(number, on),
            Answer::AtLoginSet(on, problem) => self.general.was_set(on, problem),
            Answer::Permission(number, allowed) => self.notifications.was_read(number, allowed),
            Answer::Notifications(answer) => self.notifications.was_set(answer),
            Answer::HasLogin(number, has_login) => self.account.was_read(number, has_login),
            Answer::Logs(logs) => self.server.were_read(Some(&logs), now_ms),
            Answer::LogsNotRead => self.server.were_read(None, now_ms),
            Answer::Place(answer) => {
                self.server.was_saved(answer, &self.config);
                return self.logs();
            }
            Answer::Ran(answer) => {
                self.server.has_run(answer);
                return self.logs();
            }
            Answer::LoggedIn(answer) => self.account.logged_in(answer),
            Answer::LoggedOut(answer) => self.account.logged_out(answer),
            Answer::NotOpened(link, why) => self.not_opened = Some((link, why)),
            Answer::Folder(folder) => self.server.form.folder = folder.display().to_string(),
            Answer::NotRead => {}
        }
        Vec::new()
    }

    /// What is due at `now_ms`. Only while somebody can see the window.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Ask> {
        match self.next_ms(now_ms) {
            Some(0) => self.logs(),
            _ => Vec::new(),
        }
    }

    /// In how many ms [`tick`](Self::tick) has something to do.
    pub fn next_ms(&self, now_ms: u64) -> Option<u64> {
        let is_there = self.page == SettingsPage::Server;
        self.server.logs_in(now_ms).filter(|_| is_there)
    }

    fn logs(&mut self) -> Vec<Ask> {
        match self.page == SettingsPage::Server && self.server.wants_logs() {
            true => vec![Ask::Logs],
            false => Vec::new(),
        }
    }

    // Links.

    pub fn open_link(&mut self, link: Link) -> Vec<Ask> {
        self.not_opened = None;
        vec![Ask::Open(link)]
    }

    /// Why the last link did not open.
    pub fn not_opened(&self) -> Option<&str> {
        self.failed_link().map(|(_, why)| why)
    }

    /// The last link that did not open, and why.
    pub fn failed_link(&self) -> Option<(Link, &str)> {
        let (link, why) = self.not_opened.as_ref()?;
        Some((*link, why))
    }

    // General and Notifications.

    pub fn set_at_login(&mut self, on: bool) -> Vec<Ask> {
        let can = self.general.set(on);
        can.then_some(Ask::SetAtLogin(on)).into_iter().collect()
    }

    /// Whether this switch is on, and whether it is enabled.
    pub fn notification(&self, choice: Choice) -> (bool, bool) {
        self.notifications.shows(self.config.notifications, choice)
    }

    pub fn set_notification(&mut self, choice: Choice, on: bool) -> Vec<Ask> {
        let saved = self.config.notifications;
        let choices = self.notifications.set(saved, choice, on);
        choices.map(Ask::SetNotifications).into_iter().collect()
    }

    // Agents.

    /// What an agent needs. Give it to `fonts::ensure` as the texts of [`Words`]: it has two paths.
    pub fn mcp_config(&self) -> String {
        let folder = self.config.data_dir.display().to_string();
        agents::mcp_config(&self.program, &folder)
    }

    /// The same for the clipboard. The row says from now on that it was copied.
    pub fn copy_mcp(&mut self) -> String {
        self.agents.copied = true;
        self.mcp_config()
    }

    pub fn path_warning(&self) -> Option<&'static str> {
        agents::path_warning(&self.program)
    }

    // The server.

    /// Somebody said where it runs.
    pub fn has_place(&self) -> bool {
        self.config.mode != Mode::NotSet
    }

    /// It runs on this Mac.
    pub fn is_local(&self) -> bool {
        self.config.mode == Mode::Local
    }

    pub fn can_save(&self) -> bool {
        // The config does not know yet of a login that runs, so there would be no question about it.
        let is_free = self.server.can_run() && !self.account.logs_in();
        is_free && self.server.form.is_changed(&self.config)
    }

    /// Saves the place in the form, or asks first when that deletes the login.
    pub fn save_place(&mut self) -> Vec<Ask> {
        if !self.can_save() {
            return Vec::new();
        }
        if self.server.ask(&self.config) {
            return Vec::new();
        }
        vec![Ask::SetPlace(self.server.begin_save())]
    }

    /// The question was answered with no.
    pub fn keep_place(&mut self) {
        self.server.keep();
    }

    /// The question was answered with yes.
    pub fn leave_server(&mut self) -> Vec<Ask> {
        if !self.server.asks() || !self.server.can_run() {
            return Vec::new();
        }
        vec![Ask::SetPlace(self.server.begin_save())]
    }

    pub fn choose_folder(&self) -> Vec<Ask> {
        vec![Ask::ChooseFolder(self.server.form.folder.trim().to_owned())]
    }

    pub fn run(&mut self, run: Run) -> Vec<Ask> {
        if !self.server.can_run() {
            return Vec::new();
        }
        self.server.begin_run(run);
        vec![Ask::Run(run)]
    }

    // The account.

    /// The names of the first rows and what they say.
    pub fn account_rows(&self) -> [(&'static str, &str); 3] {
        account::rows(&self.config)
    }

    /// The app keeps only logins that may write.
    pub fn may_write(&self) -> bool {
        self.account.is_logged_in(&self.config)
    }

    pub fn can_log_in(&self, has_password: bool) -> bool {
        self.account.can_log_in(&self.config, has_password)
    }

    pub fn login_note(&self) -> (Cow<'_, str>, Tone) {
        self.account.login_note(&self.config)
    }

    pub fn log_in(&mut self, password: Password) -> Vec<Ask> {
        if !self.can_log_in(true) {
            return Vec::new();
        }
        self.account.begin(Doing::LogIn);
        let email = self.account.email.clone();
        vec![Ask::LogIn { email, password }]
    }

    pub fn can_log_out(&self) -> bool {
        self.account.can_log_out(&self.config)
    }

    pub fn logout_note(&self) -> (String, Tone) {
        self.account.logout_note(&self.config)
    }

    /// Asks first.
    pub fn log_out(&mut self) {
        let can = self.can_log_out();
        self.account.question(can);
    }

    /// The question was answered with no.
    pub fn stay(&mut self) {
        self.account.question(false);
    }

    /// The question was answered with yes.
    pub fn leave_account(&mut self) -> Vec<Ask> {
        if !self.account.asks() || !self.can_log_out() {
            return Vec::new();
        }
        self.account.begin(Doing::LogOut);
        vec![Ask::LogOut]
    }

    // About.

    /// What the search for a new version says, and the version that an earlier run found.
    pub fn update(&mut self, state: UpdateState, found: Option<String>) {
        self.about = About::new(state, found);
    }

    pub fn check_update(&self) -> Vec<Ask> {
        let can = self.about.can_check();
        can.then_some(Ask::CheckUpdate).into_iter().collect()
    }
}
