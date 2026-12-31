//! What the shell needs of the app itself. The real one is the core, and a run with made-up notes has
//! one of its own, so nothing else in the shell can tell the two apart.

use std::path::{Path, PathBuf};

use notedown_app_core::actions::{LoggedIn, ProcessLogs};
use notedown_app_core::config::{AppConfig, Mode, NotificationChoices};
use notedown_app_core::hand::{HandInfo, HandJob, Practice, Written};
use notedown_app_core::import_job::{BackupFolder, JobKind};
use notedown_app_core::login::Password;
use notedown_app_core::model::{LicenceFile, ModelState};
use notedown_app_core::notes::{NoteSummary, ReadNew};
use notedown_app_core::notify::deliver::Authorization;
use notedown_app_core::pause::{OcrPause, PauseChoice};
use notedown_app_core::process::ChildKind;
use notedown_app_core::update::Checked;
use notedown_app_core::update::install::InstallError;
use notedown_app_core::update::latest::Download;

use notedown_app_model::settings::import_flow::Run;
use notedown_app_model::settings::setup::Found;

use crate::files::FileCore;
use crate::worker::Core;

/// Which windows somebody can see.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub panel: bool,
    pub library: bool,
    pub settings: bool,
}

/// What is saved. Each kind has a folder of its own where its dialog opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saves {
    Text,
    Image,
    /// The model of a handwriting. Its dialog always opens in Downloads.
    Handwriting,
}

pub trait Engine: Core + FileCore {
    // These take a short lock at most, so the thread that draws may call them.

    /// Whose library it is, as `token_key` makes it.
    fn account(&self) -> Option<String>;
    /// `opened` says that the small window just opened: the status is then asked for at once.
    fn set_visible(&self, shown: Shown, opened: bool);
    /// An open library was opened again: it looks for changes at once.
    fn library_again(&self);
    /// The Mac woke up, or somebody set its clock.
    fn clock_moved(&self);
    /// Looks for the address of this Mac, and from now on also when something changes. The result comes as
    /// a message.
    fn look_at_address(&self);
    /// A backup, an import, the download of the model or a step of the handwriting runs.
    fn is_working(&self) -> bool;
    /// Refuses new jobs from now on, or no more. Those that run go on.
    fn refuse_jobs(&self, refuses: bool);
    /// How many jobs were let in since the start of the app.
    fn jobs_let_in(&self) -> u64;
    fn pause(&self) -> Option<OcrPause>;
    fn config(&self) -> AppConfig;
    /// The path of the program that an agent starts.
    fn program(&self) -> String;

    // All others can block.

    /// Looks whether a Notedown outside of the app still runs.
    fn look_outside(&self);
    fn read_new(&self) -> Result<ReadNew, String>;
    fn dismiss_reset(&self) -> Result<(), String>;
    fn try_again(&self, kind: ChildKind) -> Result<(), String>;
    /// The status is asked for at once.
    fn check_again(&self);
    /// The same, and it returns when the status has the answers.
    fn check(&self) -> Result<(), String>;
    fn pause_ocr(&self, choice: PauseChoice) -> Result<(), String>;
    fn resume_ocr(&self) -> Result<(), String>;
    /// The note at `path`, when it has a text to save. The error is for the user.
    fn note_with_text(&self, path: &str) -> Result<NoteSummary, String>;
    /// The text of the note with this key. Another account can have a note with the same key, so there is
    /// no text when somebody else than `account` is logged in.
    fn markdown(&self, key: &str, account: Option<&str>) -> Result<String, String>;
    /// Where the next dialog for `what` opens.
    fn save_folder(&self, what: Saves) -> PathBuf;
    fn keep_save_folder(&self, what: Saves, folder: &Path);
    /// Puts the file for a share where macOS can read it.
    fn share_file(&self, name: &str, png: &[u8]) -> Result<PathBuf, String>;
    /// Opens one of our links or the page of a model in the browser. No other one is opened.
    fn open_own_link(&self, url: &str) -> Result<(), String>;
    /// Opens a page in the browser. The caller made sure that it may be opened.
    fn open_link(&self, url: &str) -> Result<(), String>;
    /// What macOS allows, without a question.
    fn notification_permission(&self) -> Authorization;
    /// Saves them, and asks macOS for the permission when somebody turned them on.
    fn set_notifications(&self, choices: NotificationChoices) -> Result<Authorization, String>;
    /// Whether the Keychain has a login for the account.
    fn has_login(&self) -> bool;
    /// Logs in, and connects the OCR where it needs a login of its own.
    fn log_in_and_connect(&self, email: &str, password: Password) -> Result<LoggedIn, String>;
    fn log_out(&self) -> Result<(), String>;
    /// Saves where the server runs, and starts everything for it. `at_login` is called when the app
    /// should start at login from now on. Gives what the Keychain did not do.
    fn set_place(
        &self,
        mode: Mode,
        folder: &str,
        address: Option<String>,
        at_login: &dyn Fn(),
    ) -> Result<Option<String>, String>;
    fn start_programs(&self) -> Result<(), String>;
    fn stop_programs(&self);
    /// What the two programs said last.
    fn process_logs(&self) -> ProcessLogs;
    /// Connects the OCR again, which lost its login.
    fn connect_ocr(&self, password: Password) -> Result<(), String>;
    fn set_markdown_folder(&self, folder: PathBuf) -> Result<(), String>;
    /// Opens it in the Finder, and makes it before when it is not there.
    fn show_markdown_folder(&self) -> Result<(), String>;
    /// The minutes after which the OCR model leaves the memory.
    fn set_model_idle(&self, minutes: u32) -> Result<(), String>;

    // The files of the OCR model. How far a download is comes as an event.
    fn model(&self) -> ModelState;
    fn model_licences(&self) -> Result<Vec<LicenceFile>, String>;
    fn pull_model(&self) -> Result<(), String>;
    /// Stops the download. What was loaded stays.
    fn pause_model(&self) -> ModelState;
    fn remove_model(&self) -> Result<ModelState, String>;
    /// Deletes the files of Notedown 0.1.
    fn clean_old_model(&self) -> Result<ModelState, String>;

    // The handwriting. How far a step is and how it ends comes as an event.
    /// The state, with the ink of the line `from` and the next ones.
    fn hand(&self, from: Option<&str>) -> Result<HandInfo, String>;
    fn start_hand(&self, job: HandJob) -> Result<(), String>;
    fn stop_hand(&self) -> Result<HandInfo, String>;
    /// Keeps the answer for a line. Without a text and without `leave_out` it is taken back.
    fn answer_hand(&self, id: &str, text: Option<&str>, leave_out: bool) -> Result<(), String>;
    fn practise(&self, count: usize) -> Result<Practice, String>;
    fn write_by_hand(&self, text: &str, seed: u64) -> Result<Written, String>;
    fn swap_hand(&self) -> Result<HandInfo, String>;
    /// `target` waits for the dialog, and gives nothing after Cancel.
    fn export_hand(&self, target: &dyn Fn() -> Option<PathBuf>) -> Result<Option<PathBuf>, String>;
    fn delete_hand(&self) -> Result<HandInfo, String>;

    // The setup. How far a job is and how it ends comes as an event.
    /// Makes an account on the server of this Mac and logs in with it.
    fn create_account(
        &self,
        name: &str,
        email: &str,
        password: Password,
    ) -> Result<LoggedIn, String>;
    /// The home folder, and which folders on this Mac have a server or an OCR.
    fn find_setups(&self) -> Found;
    /// Saves that somebody saw the deletes of the first sync.
    fn see_first_sync(&self) -> Result<(), String>;
    fn begin_job(&self, run: &Run) -> Result<(), String>;
    /// Stops a backup, which can go on later.
    fn pause_backup(&self) -> Result<(), String>;
    fn running_job(&self) -> Option<JobKind>;
    /// The saved folder of the backup and what it holds.
    fn backup_found(&self) -> Option<(PathBuf, BackupFolder)>;
    /// The folder for a new backup.
    fn free_backup_folder(&self) -> Option<PathBuf>;
    /// The saved .snbak file and when it was written.
    fn snbak_found(&self) -> Option<(PathBuf, u64)>;
    /// Saves this one.
    fn use_snbak(&self, file: &Path) -> Result<(PathBuf, u64), String>;

    /// Asks the server for the newest version.
    fn check_update(&self) -> Checked<Download>;
    /// It answered at this time.
    fn update_checked(&self, at_ms: u64);
    /// Loads this version and checks it, until only the swap is left. `progress` gets the bytes that are
    /// there, and all of them when somebody knows how many.
    fn prepare_update(
        &self,
        version: &str,
        download: &Download,
        progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<(), InstallError>;
    /// Puts it in the place of this app.
    fn install_update(&self) -> Result<(), InstallError>;
    /// Starts the new app, after [`stop_for_good`](Self::stop_for_good) and after this one gave its place away.
    /// Waits until the new one is up. The error ends a sentence.
    fn start_again(&self) -> Result<(), String>;
    /// Whether this is the first start, which opens the setup. Once.
    fn take_first_start(&self) -> bool;
    /// Ends all that runs, and returns when it is gone. The second time there is nothing left to do.
    fn stop_for_good(&self);
}
