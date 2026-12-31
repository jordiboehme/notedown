//! The seven steps of the setup: which one is done, waits or works, and what its line says.

use notedown_app_core::config::{ExistingSetup, SyncCheck, SyncMark};
use notedown_app_core::import_job::JobKind;
use notedown_app_core::model::ModelState;
use notedown_app_core::status::{Connection, ImportState, Status};
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::panel::Mark;
use notedown_app_model::settings::checklist::{
    self, Facts, Seen, State, Step, StepId, opens_first, start_offered,
};
use notedown_app_model::settings::model_files::SIZE;

use super::*;
use crate::common::{MINUTE, agent, backoff, not_set_up, outside, running, status};

/// What the steps are made of, to change one thing at a time.
struct Known {
    status: Option<Status>,
    config: AppConfig,
    model: Option<ModelState>,
    job: Option<JobKind>,
    has_login: bool,
    files_on_server: bool,
    again_runs: bool,
    stopped: Option<&'static str>,
}

impl Known {
    fn steps(&self) -> [Step; 7] {
        self.with(checklist::steps)
    }

    fn with<T>(&self, f: impl Fn(&Facts<'_>) -> T) -> T {
        f(&Facts {
            seen: &self.status.as_ref().map(Seen::new).unwrap_or_default(),
            config: &self.config,
            model: self.model.as_ref(),
            job: self.job,
            has_login: self.has_login,
            files_on_server: self.files_on_server,
            again_runs: self.again_runs,
            stopped: self.stopped,
        })
    }

    fn step(&self, id: StepId) -> Step {
        self.steps().into_iter().find(|step| step.id == id).unwrap()
    }

    fn line(&self, id: StepId) -> String {
        self.step(id).line
    }

    fn state(&self, id: StepId) -> State {
        self.step(id).state
    }

    fn status(&mut self) -> &mut Status {
        self.status.as_mut().unwrap()
    }

    /// What the server says of the import.
    fn imported(&mut self, files: Option<bool>, digests: Option<bool>) {
        self.status().account = Some(ImportState {
            imported: files,
            app_data_imported: digests,
        });
    }
}

fn model(change: impl Fn(&mut ModelState)) -> Option<ModelState> {
    let mut model = ModelState {
        installed: true,
        size_bytes: 3_600_000_000,
        folder: None,
        files: Vec::new(),
        pulling: false,
        progress: None,
        problem: None,
        old_files: false,
        old_bytes: 0,
    };
    change(&mut model);
    Some(model)
}

fn not_installed() -> Option<ModelState> {
    model(|model| (model.installed, model.size_bytes) = (false, 0))
}

/// Everything is done on this Mac, and the import was done outside the app.
fn done() -> Known {
    let mut known = Known {
        status: Some(status()),
        config: local(),
        model: model(|_| {}),
        job: None,
        has_login: true,
        files_on_server: false,
        again_runs: false,
        stopped: None,
    };
    known.status().existing = ExistingSetup {
        server: true,
        pipeline: false,
    };
    known.status().agents = vec![agent("claude", 0)];
    known.imported(Some(true), Some(true));
    known
}

/// Logged in with the model, before the import and the first sync.
fn before_import() -> Known {
    let mut known = done();
    known.imported(Some(false), Some(false));
    known.status().device.last_sync_ms = None;
    known
}

/// Everything is done, with the server on another machine.
fn elsewhere() -> Known {
    let mut known = done();
    known.config = remote();
    known.status().setup.mode = Mode::Remote;
    known.status().server.state = None;
    known.status().existing = ExistingSetup {
        server: false,
        pipeline: true,
    };
    known
}

/// A new Mac.
fn new_mac() -> Known {
    Known {
        status: Some(not_set_up()),
        config: nobody(AppConfig {
            mode: Mode::NotSet,
            ..local()
        }),
        model: None,
        has_login: false,
        ..done()
    }
}

/// The import was done with the app, and what its first sync did.
fn marked(known: &mut Known, checked: Option<SyncCheck>) {
    known.config.setup.sync_mark = Some(SyncMark {
        key: notedown_app_core::token::token_key(&known.config).unwrap(),
        seq: 40,
        at_ms: 1,
        sync_at_mark: None,
    });
    known.config.setup.sync_checked = checked;
}

fn check(files: u64, folders: u64, digests: Option<u64>) -> SyncCheck {
    SyncCheck {
        files,
        folders,
        digests,
        cannot_tell: false,
    }
}

fn cannot_tell() -> SyncCheck {
    SyncCheck {
        cannot_tell: true,
        ..check(0, 0, None)
    }
}

fn states(steps: &[Step; 7]) -> [State; 7] {
    steps.each_ref().map(|step| step.state)
}

const CHAIN: [StepId; 5] = [
    StepId::Server,
    StepId::Account,
    StepId::Connection,
    StepId::Import,
    StepId::Supernote,
];

#[test]
fn the_seven_steps_have_their_order_and_titles() {
    let steps = done().steps();
    let titles = steps.each_ref().map(Step::title);
    assert_eq!(
        titles,
        [
            "1. Choose the server",
            "2. Log in",
            "3. Check the connection",
            "4. Download the OCR model",
            "5. Back up and import the Supernote",
            "6. Connect the Supernote",
            "7. Connect an agent",
        ]
    );
    assert_eq!(steps.map(|step| step.id), StepId::ALL);
}

#[test]
fn on_a_new_mac_every_step_waits_for_the_server() {
    let known = new_mac();
    let server = known.step(StepId::Server);
    assert_eq!(server.state, State::Todo);
    assert_eq!(server.line, "Choose where the server runs.");
    for id in &CHAIN[1..] {
        let step = known.step(*id);
        assert_eq!(step.state, State::Blocked, "{id:?}");
        assert_eq!(step.blocked_by, Some(StepId::Server), "{id:?}");
        assert_eq!(step.line, "Do step 1 first.", "{id:?}");
    }
    // The model needs no server, and nobody has to have an agent.
    let model = known.step(StepId::Model);
    assert_eq!((model.state, model.blocked_by), (State::Todo, None));
    let mut known = known;
    known.status().agents.clear();
    let agent = known.step(StepId::Agent);
    assert_eq!((agent.state, agent.blocked_by), (State::Optional, None));
}

/// Before the first status nobody may say that something is missing.
#[test]
fn without_a_status_the_steps_say_that_they_look() {
    let mut known = done();
    known.status = None;
    assert_eq!(known.line(StepId::Server), "Checking the server.");
    known.config = remote();
    assert_eq!(known.line(StepId::Server), "Checking the server.");
    known.config = new_mac().config;
    let line = "Choose where the server runs.";
    assert_eq!(known.line(StepId::Server), line);
}

#[test]
fn after_login_and_model_the_import_is_next() {
    let known = before_import();
    use State::{Blocked, Done, Todo};
    let all = [Done, Done, Done, Done, Todo, Blocked, Done];
    assert_eq!(states(&known.steps()), all);
    let supernote = known.step(StepId::Supernote);
    assert_eq!(supernote.blocked_by, Some(StepId::Import));
    assert_eq!(supernote.line, "Do step 5 first.");
}

#[test]
fn a_sync_before_the_import_does_not_make_step_6_done() {
    let mut known = before_import();
    known.status().device.last_sync_ms = Some(NOW - MINUTE);
    known.config.setup.sync_checked = Some(check(0, 0, Some(0)));
    assert_eq!(known.state(StepId::Import), State::Todo);
    let supernote = known.step(StepId::Supernote);
    assert_eq!(supernote.state, State::Blocked);
    assert_eq!(supernote.blocked_by, Some(StepId::Import));
}

#[test]
fn an_older_server_is_updated_where_it_runs() {
    let mut known = elsewhere();
    known.imported(None, None);
    known.status().device.last_sync_ms = None;
    let import = known.step(StepId::Import);
    assert_eq!(import.state, State::Todo);
    assert_eq!(import.line, "Update the server on the other machine.");
    // Step 6 does not open before step 5, also when the Supernote synced.
    assert_eq!(known.state(StepId::Supernote), State::Blocked);
    known.status().device.last_sync_ms = Some(NOW);
    assert_eq!(known.state(StepId::Supernote), State::Blocked);

    let here = "Restart Notedown, then look here again.";
    let mut known = before_import();
    known.imported(None, None);
    assert_eq!(known.line(StepId::Import), here);
    // It knows the files but not the digests.
    known.imported(Some(true), None);
    assert_eq!(known.line(StepId::Import), here);
    assert_eq!(known.state(StepId::Import), State::Todo);
}

#[test]
fn nothing_waits_for_an_agent() {
    let mut known = new_mac();
    known.status().agents.clear();
    assert_eq!(known.state(StepId::Agent), State::Optional);
    known.status().agents = vec![agent("claude", 0)];
    assert_eq!(known.state(StepId::Agent), State::Done);
    let mut known = done();
    known.status().agents.clear();
    marked(&mut known, Some(check(0, 0, Some(0))));
    let steps = known.steps();
    assert_eq!(steps[6].state, State::Optional);
    assert!(steps[..6].iter().all(|step| step.state == State::Done));
}

#[test]
fn an_import_stops_the_server_and_does_not_wait_for_it() {
    for job in [JobKind::Import, JobKind::AppData] {
        let mut known = before_import();
        known.job = Some(job);
        known.status().server.state = Some(ChildState::Stopped);
        known.status().connection = Connection::Unreachable;
        known.status().account = None;
        let [server, _, connection, _, import, supernote, _] = known.steps();
        assert_eq!(server.state, State::Done);
        assert_eq!(connection.state, State::Done);
        assert_eq!(connection.line, "The import holds the server.");
        assert_eq!((import.state, import.blocked_by), (State::Working, None));
        assert_eq!(supernote.state, State::Blocked);
    }
    // The other jobs need no stopped server, so that is still to do.
    for job in [
        JobKind::Backup,
        JobKind::ImportDryRun,
        JobKind::AppDataDryRun,
    ] {
        let mut known = before_import();
        known.job = Some(job);
        known.status().server.state = Some(ChildState::Stopped);
        let server = known.step(StepId::Server);
        assert_eq!(server.state, State::Todo);
        assert_eq!(server.line, "The server is stopped. Press Start.");
        assert_eq!(known.state(StepId::Import), State::Working);
    }
}

#[test]
fn an_import_that_was_cut_needs_replace() {
    let mut known = before_import();
    known.files_on_server = true;
    let import = known.step(StepId::Import);
    assert_eq!(import.state, State::Todo);
    let cut = "The last import did not finish. Import again with Replace.";
    assert_eq!(import.line, cut);
    // On an empty server it is the first import and not a cut one.
    known.files_on_server = false;
    let first = "Back up the Supernote and import it.";
    assert_eq!(known.line(StepId::Import), first);
}

#[test]
fn a_server_elsewhere_that_refuses_the_login_answers() {
    let mut known = elsewhere();
    known.status().connection = Connection::Refused;
    known.status().account = None;
    assert_eq!(known.state(StepId::Server), State::Done);
    let connection = known.step(StepId::Connection);
    assert_eq!(connection.state, State::Todo);
    let refused = "The server refused the login. Log in again.";
    assert_eq!(connection.line, refused);
    known.status().connection = Connection::Unreachable;
    let server = known.step(StepId::Server);
    assert_eq!(server.state, State::Todo);
    assert_eq!(server.line, "The server does not answer.");
}

/// The step is to do again, but the import and the Supernote do not use the login of the OCR.
#[test]
fn a_refused_login_of_the_ocr_holds_nothing_up() {
    let mut known = elsewhere();
    known.status().ocr.token_refused = true;
    let connection = known.step(StepId::Connection);
    assert_eq!(connection.state, State::Todo);
    let line = "The server no longer accepts the OCR's login.";
    assert_eq!(connection.line, line);
    assert_ne!(known.state(StepId::Import), State::Blocked);
    assert_ne!(known.state(StepId::Supernote), State::Blocked);
    // An OCR without any connection does hold them up.
    known.status().existing.pipeline = false;
    assert_eq!(known.state(StepId::Import), State::Blocked);
    // On this Mac the OCR has no login.
    let mut known = done();
    known.status().ocr.token_refused = true;
    assert_eq!(known.state(StepId::Connection), State::Done);
}

#[test]
fn the_connection_waits_for_a_login() {
    let mut known = done();
    known.has_login = false;
    assert_eq!(known.state(StepId::Account), State::Todo);
    let connection = known.step(StepId::Connection);
    assert_eq!(connection.state, State::Blocked);
    assert_eq!(connection.blocked_by, Some(StepId::Account));
    assert_eq!(connection.line, "Do step 2 first.");
}

/// E71.
#[test]
fn the_account_says_who_is_logged_in() {
    let mut known = done();
    assert_eq!(known.line(StepId::Account), "Logged in as mia.");
    known.config.account = None;
    let account = known.step(StepId::Account);
    assert_eq!(account.state, State::Done);
    assert_eq!(account.line, "Logged in.");
    known.has_login = false;
    let here = "Log in, or create an account.";
    assert_eq!(known.line(StepId::Account), here);
    known = elsewhere();
    known.has_login = false;
    let there = "Log in with your account on the server.";
    assert_eq!(known.line(StepId::Account), there);
}

/// E78.
#[test]
fn the_model_says_how_far_it_is() {
    let mut known = done();
    let mut says = |model, state, line: &str| {
        known.model = model;
        let step = known.step(StepId::Model);
        assert_eq!((step.state, step.line.as_str()), (state, line));
    };
    says(None, State::Todo, "Checking the OCR model.");
    let downloads = "Downloading the OCR model.";
    says(model(|m| m.pulling = true), State::Working, downloads);
    let first = model(|m| (m.installed, m.pulling) = (false, true));
    says(first, State::Working, downloads);
    says(model(|_| {}), State::Done, "The OCR model is on this Mac.");
    let part = "The OCR model is partly downloaded. Download the rest.";
    says(model(|m| m.installed = false), State::Todo, part);
    let all = format!("Download the OCR model. It is about {SIZE}.");
    let all = all.as_str();
    assert!(all.contains("3.6 GB"));
    says(not_installed(), State::Todo, all);
}

#[test]
fn the_import_and_the_first_sync_do_not_wait_for_the_model() {
    let mut known = before_import();
    known.model = not_installed();
    assert_eq!(known.state(StepId::Model), State::Todo);
    assert_eq!(known.state(StepId::Import), State::Todo);
    let mut known = done();
    known.model = not_installed();
    assert_eq!(known.state(StepId::Import), State::Done);
    assert_eq!(known.state(StepId::Supernote), State::Done);
}

/// E68.
#[test]
fn start_is_there_only_when_it_helps() {
    let mut known = done();
    for (state, is_there) in [
        (Some(ChildState::Stopped), true),
        (Some(backoff()), true),
        (Some(outside()), true),
        (Some(ChildState::NotConnected), true),
        (Some(running()), false),
        (Some(ChildState::Starting), false),
        (Some(ChildState::Stopping), false),
        (None, false),
    ] {
        known.status().server.state = state.clone();
        assert_eq!(known.with(start_offered), is_there, "{state:?}");
    }
    known.status().server.state = Some(ChildState::Stopped);
    for (job, is_there) in [
        (JobKind::Backup, true),
        (JobKind::Import, false),
        (JobKind::AppData, false),
    ] {
        known.job = Some(job);
        assert_eq!(known.with(start_offered), is_there, "{job:?}");
    }
    known.job = None;
    known.config = remote();
    assert!(!known.with(start_offered));
}

#[test]
fn an_address_shows_without_a_login_in_it() {
    let mut known = elsewhere();
    known.config.server_url = Some("https://mia:geheim@pi.local:19072".to_owned());
    let line = "The server at https://pi.local:19072 answers.";
    assert_eq!(known.line(StepId::Server), line);
}

/// E63: a step of the chain is never done after one that is not.
#[test]
fn no_step_overtakes_the_chain() {
    let starts = [done, before_import, new_mac, elsewhere];
    let connections = [
        Connection::Reached,
        Connection::Refused,
        Connection::Unreachable,
        Connection::Failed,
        Connection::Unknown,
    ];
    let jobs = [None, Some(JobKind::Import), Some(JobKind::Backup)];
    let mut count = 0;
    for start in starts {
        for other in starts {
            for connection in connections {
                for job in jobs {
                    for bits in 0..8 {
                        let mut known = start();
                        known.config = other().config;
                        known.status().connection = connection;
                        known.job = job;
                        known.has_login = bits & 1 != 0;
                        known.again_runs = bits & 2 != 0;
                        if bits & 4 != 0 && known.config.account.is_some() {
                            marked(&mut known, None);
                        }
                        let steps = known.steps();
                        let mut open = true;
                        for id in CHAIN {
                            let step = steps.iter().find(|step| step.id == id).unwrap();
                            if !open {
                                assert_ne!(step.state, State::Done, "{id:?} {job:?} {bits}");
                            }
                            open &= step.state == State::Done;
                        }
                        count += 1;
                    }
                }
            }
        }
    }
    assert_eq!(count, 4 * 4 * 5 * 3 * 8);
}

/// E63: the first step that is not done holds the later ones up, not the nearest.
#[test]
fn a_step_names_the_first_one_that_it_waits_for() {
    let mut known = before_import();
    known.has_login = false;
    known.status().connection = Connection::Unreachable;
    known.status().account = None;
    assert_eq!(known.step(StepId::Supernote).line, "Do step 2 first.");
    known.status().server.state = Some(ChildState::Stopped);
    assert_eq!(known.step(StepId::Supernote).line, "Do step 1 first.");
    // What works shows it, also while an earlier step is not done. It does not count as done.
    known.job = Some(JobKind::Backup);
    assert_eq!(known.state(StepId::Import), State::Working);
    let mut known = done();
    known.job = Some(JobKind::Backup);
    assert_eq!(known.step(StepId::Supernote).line, "Do step 5 first.");
}

/// E65. The rows are in their order: each case also fits a later one.
#[test]
fn the_line_of_the_server() {
    let line = |known: &Known| {
        let step = known.step(StepId::Server);
        (step.state, step.line)
    };
    let says = |state, line: &str| (state, line.to_owned());
    // Without a place, though a server runs and an import holds it.
    let mut known = done();
    known.config.mode = Mode::NotSet;
    known.job = Some(JobKind::Import);
    let choose = "Choose where the server runs.";
    assert_eq!(line(&known), says(State::Todo, choose));
    // An import holds it, whatever its state is.
    known.config.mode = Mode::Local;
    let holds = "The import holds the server on this Mac.";
    for state in [None, Some(outside()), Some(ChildState::Starting)] {
        known.status().server.state = state;
        assert_eq!(line(&known), says(State::Done, holds));
    }
    known.job = None;
    let outside_line = "Notedown runs outside the app. Stop it there, then press Start.";
    for (state, step, text) in [
        (None, State::Todo, "Checking the server."),
        (Some(outside()), State::Todo, outside_line),
        (Some(running()), State::Done, "The server runs on this Mac."),
        (
            Some(ChildState::Starting),
            State::Todo,
            "The server is starting.",
        ),
        (
            Some(ChildState::Stopping),
            State::Todo,
            "The server is stopping.",
        ),
        (
            Some(backoff()),
            State::Todo,
            "The server stopped with an error. Press Start.",
        ),
        (
            Some(ChildState::Stopped),
            State::Todo,
            "The server is stopped. Press Start.",
        ),
        (
            Some(ChildState::NotConnected),
            State::Todo,
            "The server is stopped. Press Start.",
        ),
    ] {
        known.status().server.state = state;
        assert_eq!(line(&known), says(step, text));
    }
    // Elsewhere only the connection counts, no import and no program on this Mac.
    let mut known = elsewhere();
    known.job = Some(JobKind::Import);
    known.status().server.state = Some(ChildState::Stopped);
    let answers = "The server at http://192.168.1.20:19072 answers.";
    let away = "The server does not answer.";
    for (connection, step, text) in [
        (Connection::Reached, State::Done, answers),
        (Connection::Refused, State::Done, answers),
        (Connection::Unknown, State::Todo, "Checking the server."),
        (Connection::Unreachable, State::Todo, away),
        (Connection::Failed, State::Todo, away),
    ] {
        known.status().connection = connection;
        assert_eq!(line(&known), says(step, text));
    }
    known.status().connection = Connection::Reached;
    known.config.server_url = None;
    let nameless = "The server at the other machine answers.";
    assert_eq!(line(&known), says(State::Done, nameless));
}

/// E75, in its order.
#[test]
fn the_line_of_the_connection() {
    let line = |known: &Known| {
        let step = known.step(StepId::Connection);
        (step.state, step.line)
    };
    let says = |state, line: &str| (state, line.to_owned());
    // The import holds the server: it does not answer, and that is no problem.
    let mut known = done();
    known.job = Some(JobKind::AppData);
    let holds = "The import holds the server.";
    for connection in [
        Connection::Unknown,
        Connection::Unreachable,
        Connection::Refused,
    ] {
        known.status().connection = connection;
        assert_eq!(line(&known), says(State::Done, holds));
    }
    // Elsewhere no import holds anything. Each problem of the server comes before those of the OCR.
    let mut known = elsewhere();
    known.has_login = true;
    known.status().existing.pipeline = false;
    known.status().ocr.token_refused = true;
    let error = "The server answered with an error. Check again.";
    let refused = "The server refused the login. Log in again.";
    let not_yet = "The OCR is not connected to the server yet.";
    known.status().connection = Connection::Refused;
    assert_eq!(line(&known), says(State::Todo, refused));
    known.status().connection = Connection::Reached;
    known.status().account = None;
    let checks = "Checking the connection.";
    assert_eq!(line(&known), says(State::Todo, checks));
    known.imported(Some(true), None);
    assert_eq!(line(&known), says(State::Todo, not_yet));
    known.status().existing.pipeline = true;
    let ocr = "The server no longer accepts the OCR's login.";
    assert_eq!(line(&known), says(State::Todo, ocr));
    known.status().ocr.token_refused = false;
    let works = "The server answers, and the login works.";
    assert_eq!(line(&known), says(State::Done, works));
    // On this Mac the server can run and still not answer.
    let mut known = done();
    known.status().ocr.token_refused = true;
    known.status().existing.pipeline = false;
    for (connection, state, text) in [
        (Connection::Unknown, State::Todo, checks),
        (
            Connection::Unreachable,
            State::Todo,
            "The server does not answer.",
        ),
        (Connection::Failed, State::Todo, error),
        (Connection::Refused, State::Todo, refused),
        (Connection::Reached, State::Done, works),
    ] {
        known.status().connection = connection;
        assert_eq!(line(&known), says(state, text));
    }
}

/// E79, in its order.
#[test]
fn the_line_of_the_import() {
    let line = |known: &Known| {
        let step = known.step(StepId::Import);
        (step.state, step.line)
    };
    let says = |state, line: &str| (state, line.to_owned());
    // 1. A job, though "Import again" runs too and the server says nothing.
    let mut known = done();
    known.again_runs = true;
    known.files_on_server = true;
    known.status().account = None;
    for (job, text) in [
        (JobKind::Backup, "Backing up the Supernote."),
        (JobKind::ImportDryRun, "Checking the backup."),
        (JobKind::Import, "Importing the files."),
        (JobKind::AppDataDryRun, "Checking the digests."),
        (JobKind::AppData, "Importing the digests."),
    ] {
        known.job = Some(job);
        assert_eq!(line(&known), says(State::Working, text));
    }
    // 2. "Import again", though all is imported.
    known.job = None;
    known.imported(Some(true), Some(true));
    // What stopped comes before all that is to do.
    known.stopped = Some("The backup did not finish. Resume it.");
    let stopped = known.stopped.unwrap();
    assert_eq!(line(&known), says(State::Todo, stopped));
    // Nothing is imported from here into a server on another machine.
    let mut away = elsewhere();
    let before = line(&away);
    away.stopped = Some(stopped);
    assert_eq!(line(&away), before);
    known.stopped = None;
    let again = "Import again is not finished yet.";
    assert_eq!(line(&known), says(State::Todo, again));
    known.again_runs = false;
    // 3. No answer. With the connection of an import, which has none either.
    let mut held = done();
    held.config = remote();
    held.status().existing.pipeline = true;
    held.status().ocr.token_refused = true;
    held.status().account = None;
    assert_eq!(held.state(StepId::Import), State::Blocked);
    // 4. A server that does not say it, though files are there.
    known.imported(None, Some(true));
    let restart = "Restart Notedown, then look here again.";
    assert_eq!(line(&known), says(State::Todo, restart));
    // 5. Not imported, though the digests are.
    known.imported(Some(false), Some(true));
    let cut = "The last import did not finish. Import again with Replace.";
    assert_eq!(line(&known), says(State::Todo, cut));
    known.files_on_server = false;
    let first = "Back up the Supernote and import it.";
    assert_eq!(line(&known), says(State::Todo, first));
    // 7. On this Mac both have to be there.
    known.files_on_server = true;
    known.imported(Some(true), None);
    assert_eq!(line(&known), says(State::Todo, restart));
    known.imported(Some(true), Some(false));
    let digests = "The files are imported. Import the digests next.";
    assert_eq!(line(&known), says(State::Todo, digests));
    known.imported(Some(true), Some(true));
    let all = "The Supernote is imported.";
    assert_eq!(line(&known), says(State::Done, all));
    // 6. Elsewhere the files are enough, whatever is said of the digests.
    let mut known = elsewhere();
    known.files_on_server = true;
    for digests in [None, Some(false), Some(true)] {
        known.imported(Some(true), digests);
        assert_eq!(line(&known), says(State::Done, all));
    }
    known.imported(Some(false), None);
    let there = "Import the Supernote on the other machine.";
    assert_eq!(line(&known), says(State::Todo, there));
}

/// The step before it waits for the same answer, and says so first.
#[test]
fn without_an_answer_of_the_server_the_import_waits() {
    let mut known = done();
    known.status().account = None;
    assert_eq!(known.line(StepId::Import), "Do step 3 first.");
}

/// E90, in its order.
#[test]
fn the_line_of_the_supernote() {
    let line = |known: &Known| {
        let step = known.step(StepId::Supernote);
        (step.state, step.line)
    };
    let says = |state, line: &str| (state, line.to_owned());
    let connect = "Connect the Supernote and sync it once.";
    let adopted = "Notedown did not check this first sync for deletes, because the import was \
                   done outside the app. Now turn Auto Sync on, on the Supernote.";
    // No mark of this login: what was checked for another one does not count.
    for start in [elsewhere, done] {
        let mut known = start();
        known.config.setup.sync_checked = Some(check(3, 0, Some(0)));
        known.status().first_sync_error = Some("no answer".to_owned());
        let is_here = known.config.mode == Mode::Local;
        let expected = match is_here {
            true => says(State::Done, adopted),
            false => says(State::Todo, connect),
        };
        assert_eq!(line(&known), expected);
        marked(&mut known, Some(check(3, 0, Some(0))));
        known.config.setup.sync_mark.as_mut().unwrap().key = "local|other".to_owned();
        assert_eq!(line(&known), expected);
        known.status().device.last_sync_ms = None;
        assert_eq!(line(&known), says(State::Todo, connect));
    }
    // The mark is there and nothing is checked.
    let mut known = done();
    marked(&mut known, None);
    known.config.setup.sync_acknowledged = true;
    assert_eq!(line(&known), says(State::Todo, connect));
    known.status().first_sync_error = Some(" ... ".to_owned());
    assert_eq!(line(&known), says(State::Todo, connect));
    known.status().first_sync_error = Some("journal tail took too long.".to_owned());
    let failed = "Notedown could not check the first sync: journal tail took too long. It tries \
                  again every minute.";
    assert_eq!(line(&known), says(State::Todo, failed));
    // Checked. From here the error of an earlier try does not count.
    let clean = "The first sync worked. Now turn Auto Sync on, on the Supernote.";
    let deleted = "The first sync deleted files on the server. Look at the recycle bin.";
    let unknown = "Notedown cannot tell what the first sync changed. Check the recycle bin.";
    let seen = "The first sync is done. Now turn Auto Sync on, on the Supernote.";
    for (checked, acknowledged, state, text) in [
        (check(0, 0, Some(0)), true, State::Done, clean),
        (check(0, 0, None), false, State::Done, clean),
        (check(3, 0, Some(0)), true, State::Done, seen),
        (cannot_tell(), true, State::Done, seen),
        (cannot_tell(), false, State::Todo, unknown),
        (check(3, 0, Some(0)), false, State::Todo, deleted),
        (check(0, 1, None), false, State::Todo, deleted),
        (check(0, 0, Some(1)), false, State::Todo, deleted),
    ] {
        marked(&mut known, Some(checked));
        known.config.setup.sync_acknowledged = acknowledged;
        assert_eq!(line(&known), says(state, text));
    }
}

#[test]
fn another_machine_waits_for_its_mark() {
    let mut known = elsewhere();
    // The Supernote synced before, but nobody knows whether that was after the import.
    assert_eq!(known.state(StepId::Import), State::Done);
    assert_eq!(known.state(StepId::Supernote), State::Todo);
    marked(&mut known, None);
    assert_eq!(known.state(StepId::Supernote), State::Todo);
    marked(&mut known, Some(check(0, 0, None)));
    assert_eq!(known.state(StepId::Supernote), State::Done);
}

#[test]
fn import_again_holds_the_supernote_up_until_both_are_done() {
    let mut known = done();
    marked(&mut known, Some(check(0, 0, Some(0))));
    known.again_runs = true;
    let supernote = known.step(StepId::Supernote);
    assert_eq!(supernote.blocked_by, Some(StepId::Import));
    known.job = Some(JobKind::ImportDryRun);
    assert_eq!(known.state(StepId::Import), State::Working);
    assert_eq!(known.state(StepId::Supernote), State::Blocked);
    known.job = None;
    known.again_runs = false;
    assert_eq!(known.state(StepId::Import), State::Done);
    assert_eq!(known.state(StepId::Supernote), State::Done);
}

/// E93.
#[test]
fn the_line_of_the_agent() {
    let mut known = done();
    assert_eq!(known.line(StepId::Agent), "claude reads the notes.");
    known.status().agents.push(agent("codex", 2));
    assert_eq!(known.line(StepId::Agent), "2\u{a0}agents read the notes.");
    known.status().agents.clear();
    let optional = "Give an agent the notes over MCP.";
    assert_eq!(known.line(StepId::Agent), optional);
}

/// Names and errors come from outside.
#[test]
fn what_comes_from_outside_stays_in_one_line() {
    let mut known = done();
    known.status().agents = vec![agent("a\nb", 0)];
    assert_eq!(known.line(StepId::Agent), "a b reads the notes.");
    known.config.account = Some("m\u{202e}ia".to_owned());
    assert_eq!(known.line(StepId::Account), "Logged in as mia.");
    marked(&mut known, None);
    known.status().first_sync_error = Some("a\nb".to_owned());
    assert!(known.line(StepId::Supernote).contains(": a b. It"));
}

#[test]
fn each_state_has_its_mark_and_word() {
    for (state, mark, word) in [
        (State::Done, Mark::Fine, "Done"),
        (State::Todo, Mark::Waits, "To do"),
        (State::Blocked, Mark::Off, "Waiting"),
        (State::Working, Mark::Waits, "Working"),
        (State::Optional, Mark::Off, "Optional"),
    ] {
        assert_eq!(state.mark(), (mark, word));
    }
}

/// E63: the controls of the steps but the import, which has its own rule.
#[test]
fn a_step_that_waits_has_no_controls() {
    let steps = new_mac().steps();
    let shown = steps.each_ref().map(Step::shows_controls);
    assert_eq!(shown, [true, false, false, true, false, false, true]);
    // What is done keeps them.
    assert!(done().steps().iter().all(Step::shows_controls));
}

#[test]
fn the_page_opens_at_the_first_step_that_is_not_done() {
    let first = |known: &Known| opens_first(&known.steps());
    assert_eq!(first(&new_mac()), Some(StepId::Server));
    assert_eq!(first(&before_import()), Some(StepId::Import));
    let mut known = before_import();
    known.model = not_installed();
    assert_eq!(first(&known), Some(StepId::Model));
    // One that works is not done.
    known.model = model(|m| m.pulling = true);
    assert_eq!(first(&known), Some(StepId::Model));
    // Nobody has to have an agent: the page begins at its top.
    let mut known = done();
    known.status().agents.clear();
    assert_eq!(first(&known), None);
    known.status().agents.push(agent("claude", 0));
    assert_eq!(first(&known), None);
}
