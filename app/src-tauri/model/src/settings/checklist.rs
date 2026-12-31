//! The seven steps of the page Setup: which one is done, works or waits, and what its line says. Nothing
//! of it is saved: it comes new from the status, the config, the model and the job that runs.

use notedown_app_core::config::{AppConfig, Mode, without_userinfo};
use notedown_app_core::import_job::JobKind;
use notedown_app_core::model::ModelState;
use notedown_app_core::setup::has_own_mark;
use notedown_app_core::status::{Connection, ImportState, OUTSIDE_LINE, Status};
use notedown_app_core::supervisor::ChildState;

use super::model_files::SIZE;
use super::ocr::REFUSED;
use crate::panel::Mark;
use crate::text::{ERROR, NAME, count, one_line, silent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepId {
    Server,
    Account,
    Connection,
    Model,
    Import,
    Supernote,
    Agent,
}

/// Each of these steps needs all the ones before it. The model and the agent need none and hold none up:
/// the import does not use the OCR.
const CHAIN: [StepId; 5] = [
    StepId::Server,
    StepId::Account,
    StepId::Connection,
    StepId::Import,
    StepId::Supernote,
];

impl StepId {
    pub const ALL: [Self; 7] = [
        Self::Server,
        Self::Account,
        Self::Connection,
        Self::Model,
        Self::Import,
        Self::Supernote,
        Self::Agent,
    ];

    pub fn number(self) -> usize {
        self as usize + 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Done,
    Todo,
    /// An earlier step is not done yet.
    Blocked,
    /// A job or a download runs. The step does not count as done.
    Working,
    Optional,
}

impl State {
    pub fn mark(self) -> (Mark, &'static str) {
        match self {
            Self::Done => (Mark::Fine, "Done"),
            Self::Todo => (Mark::Waits, "To do"),
            Self::Blocked => (Mark::Off, "Waiting"),
            Self::Working => (Mark::Waits, "Working"),
            Self::Optional => (Mark::Off, "Optional"),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Step {
    pub id: StepId,
    pub state: State,
    pub line: String,
    /// The first step that this one waits for.
    pub blocked_by: Option<StepId>,
}

impl Step {
    pub fn title(&self) -> &'static str {
        match self.id {
            StepId::Server => "1. Choose the server",
            StepId::Account => "2. Log in",
            StepId::Connection => "3. Check the connection",
            StepId::Model => "4. Download the OCR model",
            StepId::Import => "5. Back up and import the Supernote",
            StepId::Supernote => "6. Connect the Supernote",
            StepId::Agent => "7. Connect an agent",
        }
    }

    /// Whether the controls of the step are there. The import has its own rule for that.
    pub fn shows_controls(&self) -> bool {
        self.state != State::Blocked
    }
}

/// What the steps need of the status. Before the first status nothing is known.
#[derive(Clone, PartialEq, Eq)]
pub struct Seen {
    pub(super) server: Option<ChildState>,
    pub(super) connection: Connection,
    pub(super) account: Option<ImportState>,
    /// The OCR has a connection to a server on another machine.
    pub(super) pipeline: bool,
    pub(super) token_refused: bool,
    pub(super) last_sync_ms: Option<u64>,
    first_sync_error: Option<String>,
    agents: Vec<String>,
}

silent!(Step, Seen);

impl Default for Seen {
    fn default() -> Self {
        Self {
            server: None,
            connection: Connection::Unknown,
            account: None,
            pipeline: false,
            token_refused: false,
            last_sync_ms: None,
            first_sync_error: None,
            agents: Vec::new(),
        }
    }
}

impl Seen {
    pub fn new(status: &Status) -> Self {
        let agents = status.agents.iter();
        Self {
            server: status.server.state.clone(),
            connection: status.connection,
            account: status.account,
            pipeline: status.existing.pipeline,
            token_refused: status.ocr.token_refused,
            last_sync_ms: status.device.last_sync_ms,
            first_sync_error: status.first_sync_error.clone(),
            agents: agents.map(|agent| one_line(&agent.name, NAME)).collect(),
        }
    }
}

impl Seen {
    /// Somebody else is logged in, or nobody. The programs are the same ones.
    pub(super) fn another_login(&mut self) {
        *self = Self {
            server: self.server.take(),
            pipeline: self.pipeline,
            ..Self::default()
        };
    }
}

/// All that the steps depend on.
pub struct Facts<'a> {
    pub seen: &'a Seen,
    pub config: &'a AppConfig,
    /// `None` until it was read.
    pub model: Option<&'a ModelState>,
    /// The job of the backup and the import that runs.
    pub job: Option<JobKind>,
    /// The Keychain has a login for the account of the config.
    pub has_login: bool,
    /// The last check of the backup found files on the server.
    pub files_on_server: bool,
    /// "Import again" was pressed, and not both imports are done since then.
    pub again_runs: bool,
    /// What the last backup or import left to do, when it stopped before its end.
    pub stopped: Option<&'static str>,
}

/// A step by itself, without the ones before it.
struct Own {
    state: State,
    line: String,
    /// The later steps of the chain do not wait for it, though it is to do.
    lets_pass: bool,
}

fn own(state: State, line: impl Into<String>) -> Own {
    Own {
        state,
        line: line.into(),
        lets_pass: false,
    }
}

fn done(line: impl Into<String>) -> Own {
    own(State::Done, line)
}

fn todo(line: impl Into<String>) -> Own {
    own(State::Todo, line)
}

pub fn steps(facts: &Facts<'_>) -> [Step; 7] {
    // The first step of the chain that the later ones wait for.
    let mut holds = None;
    StepId::ALL.map(|id| {
        let own = match id {
            StepId::Server => server(facts),
            StepId::Account => account(facts),
            StepId::Connection => connection(facts),
            StepId::Model => model(facts),
            StepId::Import => import(facts),
            StepId::Supernote => supernote(facts),
            StepId::Agent => agent(facts),
        };
        let is_chained = CHAIN.contains(&id);
        let blocked_by = holds.filter(|_| is_chained && own.state != State::Working);
        // What works again is not done either.
        if is_chained && own.state != State::Done && !own.lets_pass {
            holds = holds.or(Some(id));
        }
        match blocked_by {
            Some(before) => Step {
                id,
                state: State::Blocked,
                line: format!("Do step {} first.", before.number()),
                blocked_by,
            },
            None => Step {
                id,
                state: own.state,
                line: own.line,
                blocked_by,
            },
        }
    })
}

/// The step at which the page opens. `None` when there is nothing left to do: then it opens at its top.
pub fn opens_first(steps: &[Step; 7]) -> Option<StepId> {
    let left = |step: &&Step| !matches!(step.state, State::Done | State::Optional);
    steps.iter().find(left).map(|step| step.id)
}

/// The step whose main button is the one of the page. There is one at most.
pub fn main_step(steps: &[Step; 7]) -> Option<StepId> {
    let next = steps.iter().find(|step| step.state == State::Todo);
    next.map(|step| step.id)
}

/// Whether step 1 has the button "Start": for a server on this Mac that does not run and that no import
/// holds. Not while its state is not known, and not while it changes.
pub fn start_offered(facts: &Facts<'_>) -> bool {
    let is_off = facts.seen.server.as_ref().is_some_and(|state| {
        !matches!(
            state,
            ChildState::Running { .. } | ChildState::Starting | ChildState::Stopping
        )
    });
    facts.config.mode == Mode::Local && is_off && !holds_server(facts.job)
}

/// The import stopped the server of this Mac and starts it again after it.
fn holds_server(job: Option<JobKind>) -> bool {
    matches!(job, Some(JobKind::Import | JobKind::AppData))
}

fn server(facts: &Facts<'_>) -> Own {
    match facts.config.mode {
        Mode::NotSet => todo("Choose where the server runs."),
        Mode::Local if holds_server(facts.job) => done("The import holds the server on this Mac."),
        Mode::Local => match &facts.seen.server {
            None => todo("Checking the server."),
            Some(ChildState::Outside { .. }) => todo(OUTSIDE_LINE),
            Some(ChildState::Running { .. }) => done("The server runs on this Mac."),
            Some(ChildState::Starting) => todo("The server is starting."),
            Some(ChildState::Stopping) => todo("The server is stopping."),
            Some(ChildState::Backoff { .. }) => {
                todo("The server stopped with an error. Press Start.")
            }
            Some(ChildState::Stopped | ChildState::NotConnected) => {
                todo("The server is stopped. Press Start.")
            }
        },
        Mode::Remote => match facts.seen.connection {
            Connection::Reached | Connection::Refused => {
                let url = facts.config.server_url.as_deref().map(without_userinfo);
                let place = match &url {
                    Some(url) if !url.is_empty() => one_line(url, NAME),
                    _ => "the other machine".to_owned(),
                };
                done(format!("The server at {place} answers."))
            }
            Connection::Unknown => todo("Checking the server."),
            Connection::Unreachable | Connection::Failed => todo("The server does not answer."),
        },
    }
}

fn account(facts: &Facts<'_>) -> Own {
    match &facts.config.account {
        Some(account) if facts.has_login => {
            done(format!("Logged in as {}.", one_line(account, NAME)))
        }
        None if facts.has_login => done("Logged in."),
        _ if facts.config.mode == Mode::Local => todo("Log in, or create an account."),
        _ => todo("Log in with your account on the server."),
    }
}

fn connection(facts: &Facts<'_>) -> Own {
    let is_elsewhere = facts.config.mode == Mode::Remote;
    // It worked before the import could start.
    if facts.config.mode == Mode::Local && holds_server(facts.job) {
        return done("The import holds the server.");
    }
    match facts.seen.connection {
        Connection::Unknown => todo("Checking the connection."),
        Connection::Unreachable => todo("The server does not answer."),
        Connection::Failed => todo("The server answered with an error. Check again."),
        Connection::Refused => todo("The server refused the login. Log in again."),
        Connection::Reached if facts.seen.account.is_none() => todo("Checking the connection."),
        Connection::Reached if is_elsewhere && !facts.seen.pipeline => {
            todo("The OCR is not connected to the server yet.")
        }
        // The import and the Supernote do not use the login of the OCR.
        Connection::Reached if is_elsewhere && facts.seen.token_refused => Own {
            lets_pass: true,
            ..todo(REFUSED)
        },
        Connection::Reached => done("The server answers, and the login works."),
    }
}

fn model(facts: &Facts<'_>) -> Own {
    match facts.model {
        None => todo("Checking the OCR model."),
        Some(model) if model.pulling => own(State::Working, "Downloading the OCR model."),
        Some(model) if model.installed => done("The OCR model is on this Mac."),
        Some(model) if model.size_bytes > 0 => {
            todo("The OCR model is partly downloaded. Download the rest.")
        }
        Some(_) => todo(format!("Download the OCR model. It is about {SIZE}.")),
    }
}

fn import(facts: &Facts<'_>) -> Own {
    let is_elsewhere = facts.config.mode == Mode::Remote;
    // A server that does not say what is imported is older than this app. On this Mac both come together,
    // so the old one still runs.
    let too_old = match is_elsewhere {
        true => "Update the server on the other machine.",
        false => "Restart Notedown, then look here again.",
    };
    if let Some(job) = facts.job {
        let line = match job {
            JobKind::Backup => "Backing up the Supernote.",
            JobKind::ImportDryRun => "Checking the backup.",
            JobKind::Import => "Importing the files.",
            JobKind::AppDataDryRun => "Checking the digests.",
            JobKind::AppData => "Importing the digests.",
        };
        return own(State::Working, line);
    }
    // On another machine nothing is imported from here.
    if let Some(stopped) = facts.stopped.filter(|_| !is_elsewhere) {
        return todo(stopped);
    }
    // The server still says "imported" from the first time.
    if facts.again_runs {
        return todo("Import again is not finished yet.");
    }
    let Some(account) = facts.seen.account else {
        return todo("Notedown cannot see the import yet.");
    };
    match (account.imported, account.app_data_imported) {
        (None, _) => todo(too_old),
        (Some(false), _) if is_elsewhere => todo("Import the Supernote on the other machine."),
        (Some(false), _) if facts.files_on_server => {
            todo("The last import did not finish. Import again with Replace.")
        }
        (Some(false), _) => todo("Back up the Supernote and import it."),
        // Whether the digests are there is a thing of the other machine.
        (Some(true), _) if is_elsewhere => done("The Supernote is imported."),
        (Some(true), None) => todo(too_old),
        (Some(true), Some(false)) => todo("The files are imported. Import the digests next."),
        (Some(true), Some(true)) => done("The Supernote is imported."),
    }
}

fn supernote(facts: &Facts<'_>) -> Own {
    const CONNECT: &str = "Connect the Supernote and sync it once.";
    let record = &facts.config.setup;
    if !has_own_mark(facts.config) {
        // An import without the app: the first sync is enough. With a server elsewhere the app takes the
        // mark when it first sees the import, and only a sync after that counts.
        let is_adopted = facts.config.mode == Mode::Local && facts.seen.last_sync_ms.is_some();
        return match is_adopted {
            true => done(
                "Notedown did not check this first sync for deletes, because the import was done \
                 outside the app. Now turn Auto Sync on, on the Supernote.",
            ),
            false => todo(CONNECT),
        };
    }
    let Some(checked) = &record.sync_checked else {
        let why = facts.seen.first_sync_error.as_deref().unwrap_or_default();
        let why = one_line(why, ERROR);
        let why = why.trim_end_matches('.').trim_end();
        return todo(match why {
            "" => CONNECT.to_owned(),
            why => format!(
                "Notedown could not check the first sync: {why}. It tries again every minute."
            ),
        });
    };
    let deletes = checked.files + checked.folders + checked.digests.unwrap_or(0);
    if !checked.cannot_tell && deletes == 0 {
        return done("The first sync worked. Now turn Auto Sync on, on the Supernote.");
    }
    if record.sync_acknowledged {
        return done("The first sync is done. Now turn Auto Sync on, on the Supernote.");
    }
    todo(match checked.cannot_tell {
        true => "Notedown cannot tell what the first sync changed. Check the recycle bin.",
        false => "The first sync deleted files on the server. Look at the recycle bin.",
    })
}

fn agent(facts: &Facts<'_>) -> Own {
    match &facts.seen.agents[..] {
        [] => own(State::Optional, "Give an agent the notes over MCP."),
        [one] => done(format!("{one} reads the notes.")),
        all => done(format!(
            "{} read the notes.",
            count(all.len() as u64, "agent", "agents")
        )),
    }
}
