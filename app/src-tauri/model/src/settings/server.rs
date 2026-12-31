//! The page Server: where the server runs, how it is and what it said last.

use notedown_app_core::actions::ProcessLogs;
use notedown_app_core::config::{AppConfig, Mode, without_userinfo};
use notedown_app_core::state::is_new_server;
use notedown_app_core::status::Status;
use notedown_app_core::supervisor::ChildState;

use super::{Place, Row, Tone};
use crate::panel::Mark;
use crate::text::{ERROR, one_line, silent};

/// Below the question before a change that deletes the login.
pub const QUESTION_LINE: &str =
    "This deletes the login from this Mac. The notes stay where they are.";

pub const SERVER_NOTE: &str =
    "This Mac runs the server for the Supernote, or another machine does.";
pub const ADDRESS_NOTE: &str =
    "The address of the Notedown server, such as http://192.168.1.20:19072.";
/// In the empty field of the address.
pub const ADDRESS_HINT: &str = "http://192.168.1.20:19072";
pub const RUN_NOTE: &str = "Stop ends the server and the OCR on this Mac. Start runs them again.";

/// The output is read again after so long.
const LOGS_EVERY_MS: u64 = 5_000;
/// The most letters of a line of it.
const LOG_LINE: usize = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Here,
    Elsewhere,
}

impl Where {
    pub const ALL: [Self; 2] = [Self::Here, Self::Elsewhere];

    pub fn title(self) -> &'static str {
        match self {
            Self::Here => "This Mac",
            Self::Elsewhere => "Another machine",
        }
    }

    pub fn folder_note(self) -> &'static str {
        match self {
            Self::Here => "Where the notes live on this Mac.",
            Self::Elsewhere => "Where the OCR keeps its work on this Mac.",
        }
    }

    fn mode(self) -> Mode {
        match self {
            Self::Here => Mode::Local,
            Self::Elsewhere => Mode::Remote,
        }
    }
}

/// Set refuses a login in the address. One that an older version saved is not shown.
fn saved_address(config: &AppConfig) -> String {
    let url = config.server_url.as_deref();
    url.map(without_userinfo).unwrap_or_default()
}

/// The fields for the place of the server, on this page and in the setup.
#[derive(Clone, PartialEq, Eq)]
pub struct ServerForm {
    pub runs: Where,
    /// Only for another machine.
    pub address: String,
    pub folder: String,
    /// The folder of the config or of a dialog. A blank at its end belongs to its name.
    exact: String,
}

silent!(ServerForm);

impl ServerForm {
    pub fn of(config: &AppConfig) -> Self {
        let runs = match config.mode {
            Mode::Remote => Where::Elsewhere,
            Mode::Local | Mode::NotSet => Where::Here,
        };
        Self::new(runs, saved_address(config), folder(config))
    }

    pub(super) fn new(runs: Where, address: String, folder: String) -> Self {
        Self {
            runs,
            address,
            exact: folder.clone(),
            folder,
        }
    }

    /// The dialog gave this folder.
    pub(super) fn pick(&mut self, folder: String) {
        self.exact.clone_from(&folder);
        self.folder = folder;
    }

    /// What is typed, as the core gets it.
    pub fn place(&self) -> Place {
        let address = self.address.trim().to_owned();
        Place {
            mode: self.runs.mode(),
            folder: match self.folder == self.exact {
                true => self.folder.clone(),
                false => self.folder.trim().to_owned(),
            },
            address: (self.runs == Where::Elsewhere).then_some(address),
        }
    }

    /// Whether it is another place than the one of `config`.
    pub fn is_changed(&self, config: &AppConfig) -> bool {
        let place = self.place();
        let now = saved_address(config);
        place.mode != config.mode
            || place.folder != folder(config)
            || place.address.is_some_and(|address| address != now)
    }

    /// The question when to save it would delete a login. The core refuses a wrong place before that.
    fn question(&self, config: &AppConfig) -> Option<Question> {
        let place = self.place();
        let address = place.address.as_deref();
        let leaves = is_new_server(config, place.mode, &place.folder, address);
        (leaves && config.account.is_some()).then_some(
            // On this Mac each folder has its own notes and accounts.
            match (config.mode, place.mode) {
                (Mode::Local, Mode::Local) => Question::Folder,
                _ => Question::Server,
            },
        )
    }

    /// The fields for a place that is saved right now.
    fn while_saved(place: &Place, config: &AppConfig) -> Self {
        let own = Self::of(config);
        let runs = match place.mode {
            Mode::Remote => Where::Elsewhere,
            Mode::Local | Mode::NotSet => Where::Here,
        };
        let address = place.address.clone().unwrap_or(own.address);
        Self::new(runs, address, place.folder.clone())
    }
}

fn folder(config: &AppConfig) -> String {
    config.data_dir.display().to_string()
}

/// The two buttons for the programs on this Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    Start,
    Stop,
}

/// What the question before a change that deletes the login is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    Server,
    Folder,
}

enum Doing {
    /// With the place as it was sent.
    Save(Place),
    Run(Run),
}

pub struct Server {
    pub form: ServerForm,
    doing: Option<Doing>,
    asks: Option<Question>,
    saved: Option<(String, Tone)>,
    /// Why the last start or stop did not work.
    not_run: Option<String>,
    /// Of the server and of the OCR.
    logs: [String; 2],
    logs_come: bool,
    read_ms: Option<u64>,
}

silent!(Server);

impl Server {
    pub(super) fn new(config: &AppConfig) -> Self {
        Self {
            form: ServerForm::of(config),
            doing: None,
            asks: None,
            saved: None,
            not_run: None,
            logs: Default::default(),
            logs_come: false,
            read_ms: None,
        }
    }

    /// What runs goes on. The config has the place of a save only after its end.
    pub(super) fn opened(&mut self, config: &AppConfig) {
        self.form = match &self.doing {
            Some(Doing::Save(place)) => ServerForm::while_saved(place, config),
            _ => ServerForm::of(config),
        };
        self.asks = None;
        self.saved = None;
        self.not_run = None;
    }

    pub fn save_note(&self) -> (&str, Tone) {
        match &self.saved {
            Some((text, tone)) => (text, *tone),
            None => ("Notedown starts again with the new place.", Tone::Plain),
        }
    }

    /// Whether the question before a change that deletes the login is there.
    pub fn asks(&self) -> bool {
        self.asks.is_some()
    }

    /// The question while it is there, and the button that says yes.
    pub fn question(&self) -> Option<(&'static str, &'static str)> {
        Some(match self.asks? {
            Question::Server => ("Use another server?", "Use This Server"),
            Question::Folder => ("Use another folder?", "Use This Folder"),
        })
    }

    pub fn saves(&self) -> bool {
        matches!(self.doing, Some(Doing::Save(_)))
    }

    pub fn runs(&self) -> Option<Run> {
        match self.doing {
            Some(Doing::Run(run)) => Some(run),
            _ => None,
        }
    }

    pub fn run_note(&self) -> Option<&str> {
        self.not_run.as_deref()
    }

    /// The last lines of the server and of the OCR.
    pub fn logs(&self) -> [&str; 2] {
        [&self.logs[0], &self.logs[1]]
    }

    /// Whether nothing runs, so that "Start" can be pressed. "Stop" also needs
    /// [`super::Words::something_runs`].
    pub fn can_run(&self) -> bool {
        self.doing.is_none()
    }

    /// Asks when the change deletes the login of `config`. Gives whether it does.
    pub(super) fn ask(&mut self, config: &AppConfig) -> bool {
        self.asks = self.form.question(config);
        self.asks()
    }

    pub(super) fn keep(&mut self) {
        self.asks = None;
    }

    pub(super) fn begin_save(&mut self) -> Place {
        let place = self.form.place();
        self.begin(Doing::Save(place.clone()));
        place
    }

    pub(super) fn begin_run(&mut self, run: Run) {
        self.begin(Doing::Run(run));
    }

    fn begin(&mut self, doing: Doing) {
        self.doing = Some(doing);
        self.asks = None;
        self.saved = None;
        self.not_run = None;
    }

    pub(super) fn was_saved(&mut self, answer: Result<Option<String>, String>, config: &AppConfig) {
        let done = self.doing.take();
        let is_same = matches!(done, Some(Doing::Save(place)) if place == self.form.place());
        if answer.is_ok() && is_same {
            // As the core wrote it: "~" is a whole path now. What somebody typed since then stays.
            self.form = ServerForm::of(config);
        }
        let saved = "Saved. Notedown started again with it.";
        self.saved = Some(match answer {
            Ok(None) => (saved.to_owned(), Tone::Fine),
            Ok(Some(why)) | Err(why) => (why, Tone::Bad),
        });
    }

    pub(super) fn has_run(&mut self, answer: Result<(), String>) {
        self.doing = None;
        self.not_run = answer.err();
    }

    /// Whether to ask for the output now.
    pub(super) fn wants_logs(&mut self) -> bool {
        !std::mem::replace(&mut self.logs_come, true)
    }

    /// In how many ms the output is read again. `None` while it is read.
    pub(super) fn logs_in(&self, now_ms: u64) -> Option<u64> {
        if self.logs_come {
            return None;
        }
        // Another distance to the last time is a clock that was set.
        let gone = self.read_ms.map_or(LOGS_EVERY_MS, |at| now_ms.abs_diff(at));
        Some(LOGS_EVERY_MS.saturating_sub(gone))
    }

    pub(super) fn were_read(&mut self, logs: Option<&ProcessLogs>, now_ms: u64) {
        self.logs_come = false;
        self.read_ms = Some(now_ms);
        if let Some(logs) = logs {
            self.logs = [&logs.server, &logs.pipeline].map(|lines| {
                let lines = lines.iter().map(|line| one_line(line, LOG_LINE));
                lines.collect::<Vec<_>>().join("\n")
            });
        }
    }
}

pub(super) fn rows(status: Option<&Status>, mode: Mode) -> Vec<Row> {
    let Some(status) = status.filter(|_| mode != Mode::NotSet) else {
        return Vec::new();
    };
    let line = one_line(&status.server.line, ERROR);
    let server = Row::new("Server");
    let server = match mode {
        Mode::Local => server.value(&line).mark(mark(status.server.state.as_ref())),
        _ => server.note(&line),
    };
    let ocr = Row::new("OCR")
        .value(&one_line(&status.pipeline.line, ERROR))
        .mark(mark(Some(&status.pipeline.state)));
    vec![server, ocr]
}

fn mark(state: Option<&ChildState>) -> Mark {
    match state {
        Some(ChildState::Running { .. }) => Mark::Fine,
        Some(ChildState::Starting | ChildState::Stopping | ChildState::Outside { .. }) => {
            Mark::Waits
        }
        Some(ChildState::Backoff { .. }) => Mark::Problem,
        Some(ChildState::Stopped | ChildState::NotConnected) | None => Mark::Off,
    }
}

/// Whether there is something to stop.
pub(super) fn something_runs(status: &Status) -> bool {
    let all = [status.server.state.as_ref(), Some(&status.pipeline.state)];
    let runs = |state: &ChildState| {
        matches!(
            state,
            ChildState::Running { .. } | ChildState::Starting | ChildState::Backoff { .. }
        )
    };
    all.into_iter().flatten().any(runs)
}
