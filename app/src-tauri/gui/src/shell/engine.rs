//! What the shell needs of the app itself. The real one is the core, and a run with made-up notes has
//! one of its own, so nothing else in the shell can tell the two apart.

use std::path::{Path, PathBuf};

use notedown_app_core::actions::{LoggedIn, ProcessLogs};
use notedown_app_core::config::{AppConfig, Mode, NotificationChoices};
use notedown_app_core::login::Password;
use notedown_app_core::notes::{NoteSummary, ReadNew};
use notedown_app_core::notify::deliver::Authorization;
use notedown_app_core::pause::{OcrPause, PauseChoice};
use notedown_app_core::process::ChildKind;
use notedown_app_core::update::Checked;
use notedown_app_core::update::latest::Download;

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
    /// A backup, an import or the download of the model runs.
    fn is_working(&self) -> bool;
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
    fn check_again(&self);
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
    /// Asks the server for the newest version.
    fn check_update(&self) -> Checked<Download>;
    /// It answered at this time.
    fn update_checked(&self, at_ms: u64);
    /// Whether this is the first start, which opens the setup. Once.
    fn take_first_start(&self) -> bool;
    /// Ends all that runs, and returns when it is gone. The second time there is nothing left to do.
    fn stop_for_good(&self);
}
