//! What the user does in the app, where it takes several parts of the core: each action is one
//! blocking method of [`AppCore`]. Run it off the main thread: it can wait for the disk, a call,
//! the Keychain or a child that ends. An action of one part only is a method of that part.
//!
//! An action that starts the children or changes the login uses the server for its whole run
//! ([`ImportJobs::use_server`](crate::import_job::ImportJobs::use_server)): it is refused while
//! an import holds the server, and no import starts before it is through, also not while the
//! pipeline still starts again after the answer.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::{AppCore, Event};
use crate::config::{AppConfig, Mode, NotificationChoices, SetupChange};
use crate::hand::HandJob;
use crate::import_job::{self, ANOTHER_RUNS, BackupFolder, Checked, UseGuard};
use crate::info::{self, Info, Wanted};
use crate::library::{Entry, Found, Key, LibraryError, Which};
use crate::links::allowed_link;
use crate::login::{self, Password};
use crate::notify::deliver::{Authorization, Deliver};
use crate::pause::PauseChoice;
use crate::pause_control::{self, pause_ocr_with, resume_ocr_with};
use crate::place::{log_in_to, log_out_of, set_place};
use crate::process::ChildKind;
use crate::processes::ProcessStates;
use crate::quit::quit_needs_question;
use crate::search::{self, ContentHit};
use crate::setup;
use crate::starts::Starting;
use crate::state::{ConfigAnswer, ConfigState, expand_home, file_time_ms};

/// How many lines of each child's log the Server page shows.
pub const LOG_SHOWN: usize = 30;
/// The most files a name search answers.
pub const FIND_LIMIT: usize = 200;
/// What the imports refuse without a backup folder in the setup record.
pub const NO_BACKUP_DIR: &str = "Choose the backup folder first.";
/// What a resume refuses without the address of the Supernote in the setup record.
pub const NO_BACKUP_URL: &str = "Enter the address of the Supernote first.";
/// What the app data imports refuse without a `.snbak` file (and without the empty choice).
pub const NO_SNBAK: &str = "Choose the .snbak file first.";

/// What the Notifications page gets back from a change: the saved config and the permission.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationsAnswer {
    pub config: AppConfig,
    pub authorization: Authorization,
}

/// What a login did that may also have connected the OCR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedIn {
    pub config: AppConfig,
    /// The note about a Keychain problem, as in [`ConfigAnswer`].
    pub keychain: Option<String>,
    /// Why the OCR did not connect with the same password. The login holds anyway.
    pub not_connected: Option<String>,
}

/// The last lines of both children's output, for the Server page.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessLogs {
    pub server: Vec<String>,
    pub pipeline: Vec<String>,
}

/// What the MCP config of an agent names: the sidecar and the data folder.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpInfo {
    pub sidecar: String,
    pub data_dir: String,
}

/// A listing the library window shows: a folder, or only its folders (the tree).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownListing {
    pub path: String,
    #[serde(default)]
    pub folders_only: bool,
}

/// The server and the login.
impl AppCore {
    /// Sets where the server runs (the mode control on the Server page). When the mode, the
    /// folder or the address changed, both children start afresh for it: the start first stops
    /// what runs. `autostart` turns Start at login on; it runs once, after the first change to
    /// this Mac.
    pub fn set_mode(
        &self,
        mode: Mode,
        data_dir: Option<PathBuf>,
        server_url: Option<String>,
        autostart: impl FnOnce(),
    ) -> Result<ConfigAnswer, String> {
        let _server = self.jobs.use_server()?;
        let serve_info = self.processes.serve_info();
        set_place(
            &self.config,
            &self.gate,
            &*self.tokens,
            &self.library,
            mode,
            data_dir,
            server_url,
            // The start reads the config inside its lock: the newest place wins.
            || {
                self.hand.follow_account();
                self.processes.start_with(|| self.config.current());
            },
            &serve_info,
            autostart,
        )
    }

    /// Starts both children afresh as the config asks (Start on the Server page). A start first
    /// stops what runs, which can take the grace.
    pub fn start_processes(&self) -> Result<ProcessStates, String> {
        let _server = self.jobs.use_server()?;
        self.processes.start_with(|| self.config.current());
        Ok(self.processes.states())
    }

    /// Starts one child that waits after a failure, or gave up because another Notedown did its
    /// job (Try Again). The other child runs on.
    ///
    /// It blocks: it waits for a start or a stop in work and for the old child to end, so never
    /// call it on the thread that draws. `Ok` also comes when there was nothing to do, for example
    /// because the child runs again already: show the state, not this answer.
    pub fn try_again(&self, kind: ChildKind) -> Result<(), String> {
        let _server = self.jobs.use_server()?;
        self.processes
            .try_again_with(kind, || self.config.current());
        Ok(())
    }

    /// Stops both children (Stop on the Server page).
    pub fn stop_processes(&self) -> ProcessStates {
        self.processes.stop_all();
        self.processes.states()
    }

    /// Logs in with an e-mail and a password. The answer is the config with the new account; the
    /// password and the token never come back. Then the library binds to the new login, the
    /// pipeline starts again with the account's folder and the status polls again.
    pub fn log_in(&self, email: &str, password: Password) -> Result<ConfigAnswer, String> {
        let _start = self.may_start()?;
        self.log_in_with(email, &password)
    }

    /// [`log_in`](Self::log_in), and then [`connect_pipeline`](Self::connect_pipeline) with the same
    /// password where the OCR needs a login of its own ([`needs_connection`]). The error is the one of
    /// the login; nothing is connected then.
    pub fn log_in_and_connect(&self, email: &str, password: Password) -> Result<LoggedIn, String> {
        // For both: a restart between them would leave the OCR without its login.
        let _start = self.may_start()?;
        // As it is before the login: that one makes the status new.
        let status = self.poller.status();
        let config = self.config.current();
        // The status knows the folder only after its first look.
        let is_connected = crate::config::existing_setup(&config.data_dir).pipeline;
        let connects = needs_connection(config.mode, is_connected, status.ocr.token_refused);
        let ConfigAnswer { config, keychain } = self.log_in_with(email, &password)?;
        let connected = match connects {
            true => self.connect_with(password).map(|answer| answer.config),
            false => Ok(config.clone()),
        };
        let (config, not_connected) = match connected {
            Ok(config) => (config, None),
            Err(why) => (config, Some(why)),
        };
        Ok(LoggedIn {
            config,
            keychain,
            not_connected,
        })
    }

    fn log_in_with(&self, email: &str, password: &Password) -> Result<ConfigAnswer, String> {
        let server = self.jobs.use_server()?;
        let serve_info = self.processes.serve_info();
        let saved = log_in_to(
            &self.gate,
            &self.config,
            &serve_info,
            &*self.tokens,
            &self.library,
            email,
            password,
        )
        .map_err(|e| e.to_string());
        self.hand.follow_account();
        let saved = saved?;
        self.login_changed(server);
        Ok(saved)
    }

    /// Whether the store keeps a login for the account in the config.
    pub fn has_login(&self) -> Result<bool, String> {
        login::has_login(&*self.tokens, &self.config.current())
    }

    /// Logs out: deletes the token, forgets the account, stops the library and asks the server to
    /// revoke the token (without waiting for it), then polls again. It may wait for a running
    /// login.
    pub fn log_out(&self) -> Result<AppConfig, String> {
        let server = self.jobs.use_server()?;
        let serve_info = self.processes.serve_info();
        let after = log_out_of(
            &self.gate,
            &*self.tokens,
            &self.config,
            &self.library,
            &serve_info,
        );
        self.hand.follow_account();
        let after = after?;
        self.login_changed(server);
        Ok(after)
    }

    /// Makes an account on this Mac's server (Local mode only) with the sidecar, then logs in
    /// with it as [`log_in`](Self::log_in) does. The password goes to the sidecar over stdin
    /// only. When the account was made but the login failed, the error says to log in with it.
    pub fn create_account(
        &self,
        slug: &str,
        email: &str,
        password: Password,
    ) -> Result<ConfigAnswer, String> {
        let _start = self.may_start()?;
        let server = self.jobs.use_server()?;
        let serve_info = self.processes.serve_info();
        let answer = setup::create_and_log_in(
            &self.sidecar,
            &self.gate,
            &self.config,
            &serve_info,
            &*self.tokens,
            &self.library,
            slug,
            email,
            &password,
        );
        drop(password);
        self.hand.follow_account();
        // Also after a failed login: the server has the account now.
        self.login_changed(server);
        answer
    }

    /// Asks the server and the OCR how they are (Check again). It blocks until the status says it.
    pub fn check(&self) -> Result<(), String> {
        self.poller.check()
    }

    /// Connects this Mac's pipeline to the server on another machine (Remote mode only) with the
    /// config's address, folder and e-mail; then the pipeline starts and the status polls again.
    /// The password goes to the sidecar over stdin only.
    pub fn connect_pipeline(&self, password: Password) -> Result<ConfigAnswer, String> {
        let _start = self.may_start()?;
        self.connect_with(password)
    }

    fn connect_with(&self, password: Password) -> Result<ConfigAnswer, String> {
        let server = self.jobs.use_server()?;
        setup::connect_configured(&self.sidecar, &self.config.current(), &password)?;
        drop(password);
        self.login_changed(server);
        Ok(ConfigAnswer {
            config: self.config.current(),
            keychain: None,
        })
    }

    /// The pipeline starts again when its arguments changed, on a thread that keeps `server`
    /// until it is through, and the status polls again.
    fn login_changed(&self, server: UseGuard) {
        self.relaunch_pipeline(server);
        self.poller.poll_now();
    }

    fn relaunch_pipeline(&self, server: UseGuard) {
        pause_control::relaunch_pipeline(&self.config, &self.processes, server);
    }

    /// Whether Quit asks first ([`quit_needs_question`]).
    pub fn needs_quit_question(&self) -> bool {
        quit_needs_question(self.config.current().mode, &self.processes.states().server)
    }

    /// The last lines of both children's output.
    pub fn process_logs(&self) -> ProcessLogs {
        ProcessLogs {
            server: last_lines(self.processes.server().log(), LOG_SHOWN),
            pipeline: last_lines(self.processes.pipeline().log(), LOG_SHOWN),
        }
    }
}

/// Whether a login on the server of `mode` connects the OCR of this Mac too. Only another machine has a
/// login of its own for it: when there is none yet (`connected`), or when that server refused it, which
/// it does after a change of the password.
fn needs_connection(mode: Mode, connected: bool, refused: bool) -> bool {
    mode == Mode::Remote && (!connected || refused)
}

/// The OCR.
impl AppCore {
    /// Sets the Markdown folder of the logged-in account and answers it. When the pipeline's
    /// arguments changed, the pipeline starts again with them on a thread of its own after the
    /// answer (its stop can take the grace); the server runs on.
    pub fn set_markdown_dir(&self, dir: PathBuf) -> Result<Option<String>, String> {
        let server = self.jobs.use_server()?;
        let saved = self.config.set_markdown_dir(dir)?;
        self.relaunch_pipeline(server);
        Ok(saved.markdown_dir().map(|dir| dir.display().to_string()))
    }

    /// Sets the model idle time of the pipeline and answers the config. The pipeline starts again
    /// as after [`set_markdown_dir`](Self::set_markdown_dir).
    pub fn set_model_idle(&self, minutes: u32) -> Result<AppConfig, String> {
        let server = self.jobs.use_server()?;
        let saved = self.config.set_model_idle(minutes)?;
        self.relaunch_pipeline(server);
        Ok(saved)
    }

    /// Pauses the OCR ([`pause_ocr_with`]), tells [`Event::PauseChanged`] and polls again.
    pub fn pause_ocr(&self, choice: PauseChoice) -> Result<(), String> {
        pause_ocr_with(
            &self.config,
            &self.processes,
            &self.jobs.server_use(),
            choice,
            self.processes.now_ms(),
        )?;
        self.pause_changed();
        Ok(())
    }

    /// Ends the OCR pause ([`resume_ocr_with`]), tells [`Event::PauseChanged`] and polls again.
    /// When the pause ended by itself just before, that told it already.
    pub fn resume_ocr(&self) -> Result<(), String> {
        if resume_ocr_with(&self.config, &self.processes, &self.jobs.server_use())? {
            self.pause_changed();
        } else {
            self.poller.poll_now();
        }
        Ok(())
    }

    fn pause_changed(&self) {
        let _ = self.tell.send(Event::PauseChanged);
        self.poller.poll_now();
    }
}

/// The backup and the imports of the setup.
impl AppCore {
    /// Backs the Supernote at `url` up into `dir` (Make a backup, or Resume with `resume`). The
    /// folder is checked first; progress and the end come as events.
    pub fn backup_start(&self, url: &str, dir: &Path, resume: bool) -> Result<(), String> {
        let _start = self.may_start()?;
        self.jobs.backup(url, &expand_home(dir)?, resume)
    }

    /// Saves the address of the Supernote and the folder in the setup record, then makes a new backup
    /// ([`backup_start`](Self::backup_start)). While another job runs nothing is saved: the folder of the
    /// record belongs to that job.
    pub fn backup_new(&self, url: &str, dir: &Path) -> Result<(), String> {
        let _start = self.may_start()?;
        if self.jobs.busy() {
            return Err(ANOTHER_RUNS.to_owned());
        }
        self.config.set_setup_record(SetupChange {
            backup_url: Some(Some(url.to_owned())),
            backup_dir: Some(Some(dir.to_owned())),
            ..SetupChange::default()
        })?;
        // Not by `backup_start`: the door can be closed since then, and the record is saved.
        self.jobs.backup(url, &expand_home(dir)?, false)
    }

    /// Goes on with the backup of the setup record, which did not finish.
    pub fn backup_resume(&self) -> Result<(), String> {
        let url = self.config.current().setup.backup_url;
        let url = url.ok_or_else(|| NO_BACKUP_URL.to_owned())?;
        self.backup_start(&url, &self.backup_dir()?, true)
    }

    /// The backup folder of the setup record and what it holds.
    pub fn backup_found(&self) -> Option<(PathBuf, BackupFolder)> {
        let dir = self.config.current().setup.backup_dir?;
        let holds = import_job::backup_folder_state(&dir);
        Some((dir, holds))
    }

    /// The `.snbak` file of the setup record and when it was written, in ms since 1970. `None` when it is
    /// gone.
    pub fn snbak_found(&self) -> Option<(PathBuf, u64)> {
        let file = self.config.current().setup.snbak?;
        let written_ms = file_time_ms(&file).ok()?;
        Some((file, written_ms))
    }

    /// Saves this `.snbak` file in the setup record. One that cannot be read is not saved.
    pub fn use_snbak(&self, file: &Path) -> Result<(PathBuf, u64), String> {
        let written_ms = file_time_ms(&expand_home(file)?)?;
        let config = self.config.set_setup_record(SetupChange {
            snbak: Some(Some(file.to_owned())),
            ..SetupChange::default()
        })?;
        let file = config.setup.snbak.ok_or_else(|| NO_SNBAK.to_owned())?;
        Ok((file, written_ms))
    }

    /// Saves that somebody saw the deletes of the first sync.
    pub fn see_first_sync(&self) -> Result<(), String> {
        let seen = SetupChange {
            sync_acknowledged: Some(true),
            ..SetupChange::default()
        };
        self.config.set_setup_record(seen).map(drop)
    }

    /// Checks the import of the backup folder of the setup record (`cloud import --dry-run`).
    pub fn import_dry_run(&self, replace: bool, allow_empty: bool) -> Result<(), String> {
        let _start = self.may_start()?;
        self.jobs
            .import_dry_run(&self.backup_dir()?, replace, allow_empty)
    }

    /// Imports the backup folder of the setup record, with the app's server stopped (the stop
    /// can take the children's grace). A backup older than 24 hours, or not newer than the last
    /// device sync (the status or the device files on disk), is refused (design note 12; the
    /// Setup page checks it too). It is also refused when it is not what was `checked`.
    pub fn import_run(
        &self,
        replace: bool,
        allow_empty: bool,
        checked: Option<&Checked>,
    ) -> Result<(), String> {
        let _start = self.may_start()?;
        let dir = self.backup_dir()?;
        let from_status = self.poller.status().device.last_sync_ms;
        // The status knows no sync while the server is not running: the disk is read too.
        let last_sync_ms = import_job::last_device_sync(&self.config.current(), from_status);
        import_job::backup_fresh(&dir, import_job::now_ms(), last_sync_ms)?;
        self.jobs.import(&dir, replace, allow_empty, checked)
    }

    /// Checks the import of the app data: the `.snbak` of the setup record, or none with `empty`.
    pub fn app_data_dry_run(&self, empty: bool, replace: bool) -> Result<(), String> {
        let _start = self.may_start()?;
        self.jobs
            .app_data_dry_run(self.snbak(empty)?.as_deref(), replace)
    }

    /// Imports the app data, with the app's server stopped, when it is what was `checked`.
    pub fn app_data_run(
        &self,
        empty: bool,
        replace: bool,
        checked: Option<&Checked>,
    ) -> Result<(), String> {
        let _start = self.may_start()?;
        let snbak = self.snbak(empty)?;
        // A .snbak older than 24 hours is refused (design note 12; the Setup page checks it too).
        if let Some(path) = snbak.as_deref() {
            import_job::snbak_fresh(path, import_job::now_ms())?;
        }
        self.jobs.app_data(snbak.as_deref(), replace, checked)
    }

    /// The backup folder of the setup record.
    fn backup_dir(&self) -> Result<PathBuf, String> {
        self.config
            .current()
            .setup
            .backup_dir
            .ok_or_else(|| NO_BACKUP_DIR.to_owned())
    }

    /// The `.snbak` of the setup record, or none for the empty choice.
    fn snbak(&self, empty: bool) -> Result<Option<PathBuf>, String> {
        if empty {
            return Ok(None);
        }
        self.config
            .current()
            .setup
            .snbak
            .map(Some)
            .ok_or_else(|| NO_SNBAK.to_owned())
    }
}

/// The library and the notes.
impl AppCore {
    /// The listings the library window shows now, and whether it shows the recycle bin. The
    /// library keeps and follows only these, and lists only these again after a gap or a long
    /// pause; while the bin is shown it follows the events even without a listing, so a delete
    /// from elsewhere sends `recycle`. It only takes short locks. Call it in the order of the
    /// changes: the last call wins.
    pub fn library_shown(&self, listings: &[ShownListing], bin_shown: bool) {
        let keys: Vec<Key> = listings
            .iter()
            .map(|l| Key::new(&l.path, l.folders_only))
            .collect();
        // The bin first: a step between the two calls never sees neither.
        self.library.set_bin_shown(bin_shown);
        self.library.set_shown(&keys);
    }

    /// The files below the folder `under` (the whole library without it) whose name holds
    /// `text`, at most [`FIND_LIMIT`], and whether there were more.
    pub fn library_find(&self, text: &str, under: Option<&str>) -> Result<Found, String> {
        self.library
            .find(text, under.unwrap_or(""), FIND_LIMIT)
            .map_err(|e| e.to_string())
    }

    /// As [`library_find`](Self::library_find) for a search with a `number` of its own, as
    /// [`notes_search`](Self::notes_search) has it. Both calls of one search have the same one. The
    /// walk ends with [`LibraryError::Changed`] when a newer search began, also before its first
    /// call.
    pub fn find_names(
        &self,
        number: u64,
        text: &str,
        under: Option<&str>,
    ) -> Result<Found, LibraryError> {
        let wanted = || self.searches.is_current(number);
        self.library
            .find_while(text, under.unwrap_or(""), FIND_LIMIT, &wanted)
    }

    /// The file or folder at `path` as the server has it now. Blocking.
    pub fn entry_at(&self, path: &str) -> Result<Entry, String> {
        self.library.entry_at(path).map_err(|e| e.to_string())
    }

    /// What "Info" shows where the lists do not have it. Blocking.
    pub fn info(&self, wanted: Wanted<'_>) -> Info {
        info::read(&self.library, &self.notes, wanted)
    }

    /// Saves the note `which` as a PDF at `target`, see [`Review::save_pdf`](crate::review::Review::save_pdf).
    /// `of` is the binding that the window showed. The next save starts in the folder of `target`.
    /// Blocking, and it can take minutes.
    pub fn save_pdf(&self, of: u64, which: &Which, target: &Path) -> Result<(), String> {
        self.review.save_pdf(of, which, target)?;
        if let Some(folder) = target.parent()
            && let Err(why) = self.config.set_last_markdown_save_dir(folder.to_owned())
        {
            eprintln!("notedown: the folder of the save was not kept: {why}");
        }
        Ok(())
    }

    /// The notes whose text holds `query`, one per note at its first block, by the bundled
    /// sidecar. With `under`, only the notes at or below that folder. A query of fewer than two
    /// characters or without a letter or digit gives nothing and runs no sidecar.
    ///
    /// `number` is the search's own from [`Searches::begin`](search::Searches::begin), taken when
    /// the user asks and not on the thread of the search: one that waited for its thread while a
    /// newer one began gives nothing and runs no sidecar.
    pub fn notes_search(
        &self,
        number: u64,
        query: &str,
        under: Option<&str>,
    ) -> Result<Vec<ContentHit>, String> {
        search::notes_search(
            &self.sidecar,
            &self.config.current(),
            &self.notes,
            query,
            under,
            &|| self.searches.is_current(number),
        )
    }
}

/// The settings and the start.
impl AppCore {
    /// Saves the notification choices, then asks macOS for the permission when they were turned
    /// on (a system dialog the first time). It waits for the answer.
    pub fn set_notifications(
        &self,
        choices: NotificationChoices,
    ) -> Result<NotificationsAnswer, String> {
        apply_notifications(&self.config, &*self.deliver, choices)
    }

    /// What macOS allows now, without asking. It waits for the answer of the system.
    pub fn notification_permission(&self) -> Authorization {
        self.deliver.authorization()
    }

    /// What the MCP config of an agent names.
    pub fn mcp_info(&self) -> McpInfo {
        McpInfo {
            sidecar: self.sidecar_path.display().to_string(),
            data_dir: self.config.current().data_dir.display().to_string(),
        }
    }

    /// Whether something runs that a quit would cut off: a backup, an import or a check of one, a new
    /// account or a login, the download of the OCR model or a step of the handwriting.
    pub fn is_working(&self) -> bool {
        self.starts.is_starting()
            || self.jobs.busy()
            || self.model.is_pulling()
            || self.hand.is_running()
    }

    /// Refuses new jobs from now on, or no more, see [`Starts`](crate::starts::Starts). Those that run go on.
    pub fn refuse_jobs(&self, refuses: bool) {
        self.starts.refuse(refuses);
    }

    /// How many jobs were let in, see [`Starts::let_in`](crate::starts::Starts::let_in).
    pub fn jobs_let_in(&self) -> u64 {
        self.starts.let_in()
    }

    /// Whoever starts a job by another way than the calls of this app asks first, and holds the answer until
    /// the job runs. The error is for the user.
    pub fn may_start(&self) -> Result<Starting, String> {
        self.starts.may()
    }

    /// Starts the download of the OCR model.
    pub fn pull_model(&self) -> Result<(), String> {
        let _start = self.may_start()?;
        self.model.pull()
    }

    /// Starts a long step of the handwriting.
    pub fn start_hand(&self, job: HandJob) -> Result<(), String> {
        let _start = self.may_start()?;
        self.hand.start(job)
    }

    /// Whether the browser may open `url`: one of the About links, the setup's links, FlatCraft's
    /// website or a model's page on Hugging Face (the licences of the OCR page).
    pub fn may_open(&self, url: &str) -> bool {
        allowed_link(url, &self.model.model_pages())
    }

    /// What `open` says of `url`. `None` when the browser may not open it, then it is not called.
    pub fn open_own<T>(&self, url: &str, open: impl FnOnce(&str) -> T) -> Option<T> {
        self.may_open(url).then(|| open(url))
    }

    /// Saves when the updater last got an answer.
    pub fn check_done(&self, at_ms: u64) {
        if let Err(why) = self.config.set_last_update_check(at_ms) {
            eprintln!("notedown: the time of the update check was not saved: {why}");
        }
    }

    /// Whether this is the first start, which opens Settings at Setup, once. A config that cannot
    /// be saved still gets the setup (then at the next start too).
    pub fn take_first_start(&self) -> bool {
        self.config.take_first_start().unwrap_or_else(|why| {
            eprintln!("notedown: the first start was not saved: {why}");
            true
        })
    }
}

/// Saves the choices, then asks macOS for the permission when the switch went from off to on
/// (a system dialog the first time); any other change only reads the permission. The question
/// comes after the save and outside the config's lock, so a dialog never holds up another
/// change. A denial keeps the switch on: the page says how to allow it. Blocks while macOS
/// answers, so it never runs on the main thread.
fn apply_notifications(
    state: &ConfigState,
    deliver: &dyn Deliver,
    choices: NotificationChoices,
) -> Result<NotificationsAnswer, String> {
    let (before, config) = state.set_notifications(choices)?;
    let authorization = if !before.notifications.enabled && config.notifications.enabled {
        deliver.request()
    } else {
        deliver.authorization()
    };
    Ok(NotificationsAnswer {
        config,
        authorization,
    })
}

/// The last `n` of `lines`.
fn last_lines(mut lines: Vec<String>, n: usize) -> Vec<String> {
    let skip = lines.len().saturating_sub(n);
    lines.drain(..skip);
    lines
}

#[cfg(test)]
mod tests;
