//! The page Server: where the server runs, how it is and what it said last.

use notedown_app_core::actions::ProcessLogs;
use notedown_app_core::config::{AppConfig, Mode};
use notedown_app_core::state::is_new_server;
use notedown_app_core::status::Status;
use notedown_app_core::supervisor::ChildState;

use super::{Place, Row, Tone};
use crate::panel::Mark;
use crate::text::{ERROR, one_line, silent};

/// The question before a change that deletes the login.
pub const QUESTION: &str = "Use another server?";
pub const QUESTION_LINE: &str =
    "This deletes the login from this Mac. The notes stay where they are.";

pub const SERVER_NOTE: &str =
    "This Mac runs the server for the Supernote, or another machine does.";
pub const ADDRESS_NOTE: &str = "The address of the Notedown server, such as http://pi.local:19072.";
/// In the empty field of the address.
pub const ADDRESS_HINT: &str = "http://pi.local:19072";
pub const RUN_NOTE: &str = "Stop ends the server and the OCR on this Mac. Start runs them again.";
/// Instead of the addresses while there is none.
pub const NO_ADDRESS: &str = "No address yet";
pub const NO_ADDRESS_NOTE: &str = "The address shows while the server runs.";
pub const FIXED_ADDRESS: &str = "Give this Mac a fixed address in your router. The Supernote \
                                 finds the server only at this address.";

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

/// The fields for the place of the server, on this page and in the setup.
#[derive(Clone, PartialEq, Eq)]
pub struct ServerForm {
    pub runs: Where,
    /// Only for another machine.
    pub address: String,
    pub folder: String,
}

silent!(ServerForm);

impl ServerForm {
    pub fn of(config: &AppConfig) -> Self {
        Self {
            runs: match config.mode {
                Mode::Remote => Where::Elsewhere,
                Mode::Local | Mode::NotSet => Where::Here,
            },
            address: config.server_url.clone().unwrap_or_default(),
            folder: folder(config),
        }
    }

    /// What is typed, as the core gets it.
    pub fn place(&self) -> Place {
        let address = self.address.trim().to_owned();
        Place {
            mode: self.runs.mode(),
            folder: self.folder.trim().to_owned(),
            address: (self.runs == Where::Elsewhere).then_some(address),
        }
    }

    /// Whether it is another place than the one of `config`.
    pub fn is_changed(&self, config: &AppConfig) -> bool {
        let place = self.place();
        let now = config.server_url.as_deref().unwrap_or_default();
        place.mode != config.mode
            || place.folder != folder(config)
            || place.address.is_some_and(|address| address != now)
    }

    /// Whether to save it would delete a login. The core refuses a wrong place before that.
    pub fn deletes_login(&self, config: &AppConfig) -> bool {
        let place = self.place();
        let address = place.address.as_deref();
        config.account.is_some() && is_new_server(config, place.mode, &place.folder, address)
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

enum Doing {
    Save,
    Run(Run),
}

pub struct Server {
    pub form: ServerForm,
    doing: Option<Doing>,
    asks: bool,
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
            asks: false,
            saved: None,
            not_run: None,
            logs: Default::default(),
            logs_come: false,
            read_ms: None,
        }
    }

    /// What runs goes on.
    pub(super) fn opened(&mut self, config: &AppConfig) {
        self.form = ServerForm::of(config);
        self.asks = false;
        self.saved = None;
        self.not_run = None;
    }

    pub fn save_note(&self) -> (&str, Tone) {
        match &self.saved {
            Some((text, tone)) => (text, *tone),
            None => ("Notedown starts again with the new place.", Tone::Plain),
        }
    }

    /// Whether the question before a new server is there.
    pub fn asks(&self) -> bool {
        self.asks
    }

    pub fn saves(&self) -> bool {
        matches!(self.doing, Some(Doing::Save))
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

    pub(super) fn question(&mut self, asks: bool) {
        self.asks = asks;
    }

    pub(super) fn begin_save(&mut self) -> Place {
        self.begin(Doing::Save);
        self.form.place()
    }

    pub(super) fn begin_run(&mut self, run: Run) {
        self.begin(Doing::Run(run));
    }

    fn begin(&mut self, doing: Doing) {
        self.doing = Some(doing);
        self.asks = false;
        self.saved = None;
        self.not_run = None;
    }

    pub(super) fn was_saved(&mut self, answer: Result<Option<String>, String>, config: &AppConfig) {
        self.doing = None;
        self.saved = Some(match answer {
            Ok(keychain) => {
                // As the core wrote it: "~" is a whole path now.
                self.form.folder = folder(config);
                match keychain {
                    Some(why) => (why, Tone::Bad),
                    None => (
                        "Saved. Notedown started again with it.".to_owned(),
                        Tone::Fine,
                    ),
                }
            }
            Err(why) => (why, Tone::Bad),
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
