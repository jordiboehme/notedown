//! The real app: its folders, its socket, the Keychain, the notices and the programs that it starts. This
//! is the only file that names them, and a build with the feature `fake` does not have it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock, mpsc};

use notedown_app_core::actions::{LoggedIn, ProcessLogs};
use notedown_app_core::app::{AppCore, Outside, Paths};
use notedown_app_core::config::{AppConfig, Mode, NotificationChoices};
use notedown_app_core::hand::{HandInfo, HandJob, HandState, Practice, Written};
use notedown_app_core::identifier;
use notedown_app_core::import_job::{BackupFolder, JobKind, now_ms};
use notedown_app_core::library::CHANGED;
use notedown_app_core::login::Password;
use notedown_app_core::model::{LicenceFile, ModelState};
use notedown_app_core::notes::{NOTE_GONE, NoteSummary, ReadNew};
use notedown_app_core::notify::deliver::Authorization;
use notedown_app_core::notify::macos::MacDeliver;
use notedown_app_core::page_image::{self, write_share};
use notedown_app_core::pause::{OcrPause, PauseChoice};
use notedown_app_core::process::{ChildKind, sidecar_path};
use notedown_app_core::save_markdown::{NO_TEXT, markdown_of, start_folder};
use notedown_app_core::setup::{existing_details, free_backup_folder, setup_folders};
use notedown_app_core::state::NEEDS_ACCOUNT;
use notedown_app_core::supervisor::system_clock;
use notedown_app_core::token::{KeychainStore, token_key};
use notedown_app_core::update::Checked;
use notedown_app_core::update::install::{InstallError, Installer, Trust};
use notedown_app_core::update::latest::{self, Download};
use notedown_app_model::settings::import_flow::Run;
use notedown_app_model::settings::setup::Found;
use objc2_app_kit::NSView;

use super::app::Launch;
use super::autostart::AtLogin;
use super::engine::{Engine, Saves, Shown};
use super::inbox::Message;
use super::single::is_taken;
use super::start::Places;
use super::state::NOT_OPENED;
use super::told::Told;

/// The one of the released app, so that it and this one never run at the same time.
const SOCKET: &str = "/tmp/io_github_jordiboehme_notedown_si.sock";

/// Set at the start of the core, which does not keep them.
static PLACES: OnceLock<Places> = OnceLock::new();
/// Knows the path of the program from the start: after an update macOS gives another one.
static INSTALLER: OnceLock<Installer> = OnceLock::new();

pub fn launch() -> Result<Launch, String> {
    let home = std::env::home_dir().filter(|home| home.is_absolute());
    let home = home.ok_or("macOS did not say where the home folder is.")?;
    let support = home.join("Library/Application Support").join(identifier());
    let places = Places {
        config: support.clone(),
        data: support,
        cache: home.join("Library/Caches").join(identifier()),
        downloads: home.join("Downloads"),
        socket: SOCKET.into(),
        agents: home.join("Library/LaunchAgents"),
        home,
    };
    let program = std::env::current_exe().map_err(|why| why.to_string())?;
    let trust = Trust::release(env!("CARGO_PKG_VERSION"));
    let _ = INSTALLER.set(Installer::new(program.clone(), std::env::temp_dir(), trust));
    Ok(Launch {
        at_login: AtLogin::new(&places.agents, program),
        clock: system_clock(),
        engine: {
            let places = places.clone();
            Box::new(move |told| start(places, told))
        },
        places,
    })
}

fn start(places: Places, told: Told) -> Result<Arc<dyn Engine>, String> {
    // On each start, whatever the choices say: a click on a notice of an earlier run comes here too.
    let (clicked, clicks) = mpsc::channel();
    let deliver = Arc::new(MacDeliver::start(clicked));
    let inbox = told.inbox.clone();
    std::thread::Builder::new()
        .name("notices".to_owned())
        .spawn(move || {
            for target in clicks {
                inbox.send(Message::Notice(target));
            }
        })
        .map_err(|why| why.to_string())?;
    let paths = Paths {
        config_dir: places.config.clone(),
        data_dir: places.data.clone(),
        cache_dir: places.cache.clone(),
        downloads: Some(places.downloads.clone()),
        sidecar: sidecar_path().map_err(|why| why.to_string())?,
    };
    let outside = Outside {
        deliver,
        tokens: Arc::new(KeychainStore::new()),
        clock: system_clock(),
    };
    let _ = PLACES.set(places);
    // Without a thread the next start does it.
    let _ = std::thread::Builder::new()
        .name("leftovers".to_owned())
        .spawn(|| INSTALLER.get().iter().for_each(|one| one.clean()));
    let core = AppCore::start(paths, outside, Box::new(move |event| told.tell(event)))?;
    Ok(core)
}

/// Puts the page on the clipboard. Only on the main thread.
pub fn copy_image(png: &[u8]) -> bool {
    page_image::copy(png)
}

/// Opens the share menu of macOS at this place of `view`.
pub fn share(view: &NSView, file: &Path, at: (f64, f64)) -> bool {
    let view = std::ptr::from_ref(view).cast_mut().cast();
    // SAFETY: a view is only on the main thread, and this one lives for the whole call.
    unsafe { page_image::share(view, file, at) }
}

fn places() -> Result<&'static Places, String> {
    // The core started, so they are set.
    PLACES.get().ok_or_else(|| "Notedown did not start.".into())
}

/// The error ends a sentence.
fn installer() -> Result<&'static Installer, String> {
    // The start sets it.
    INSTALLER.get().ok_or_else(|| "it is not ready yet".into())
}

/// Whether macOS opened this folder or page.
fn opens(what: &OsStr) -> bool {
    let status = Command::new("/usr/bin/open").arg("--").arg(what).status();
    status.is_ok_and(|status| status.success())
}

/// The state at the end of a command. The page asks for more ink when it needs some.
fn info(state: Result<HandState, String>) -> Result<HandInfo, String> {
    state.and_then(|state| state.info(None))
}

/// What `read` gives, when `account` is the one of `config`.
fn text_for(
    config: &AppConfig,
    account: Option<&str>,
    read: impl FnOnce(&AppConfig) -> Result<String, String>,
) -> Result<String, String> {
    if token_key(config).as_deref() != account {
        return Err(CHANGED.to_owned());
    }
    read(config)
}

impl Engine for AppCore {
    fn account(&self) -> Option<String> {
        token_key(&self.config.current())
    }

    fn set_visible(&self, shown: Shown, opened: bool) {
        self.set_visible(shown.panel, shown.library, shown.settings, opened);
    }

    fn library_again(&self) {
        self.library.set_visible(true);
    }

    fn clock_moved(&self) {
        self.clock_moved();
    }

    fn look_at_address(&self) {
        self.look_at_address();
    }

    fn is_working(&self) -> bool {
        self.is_working()
    }

    fn refuse_jobs(&self, refuses: bool) {
        self.refuse_jobs(refuses);
    }

    fn jobs_let_in(&self) -> u64 {
        self.jobs_let_in()
    }

    fn pause(&self) -> Option<OcrPause> {
        self.config.current().ocr_pause
    }

    fn config(&self) -> AppConfig {
        self.config.current()
    }

    fn program(&self) -> String {
        self.mcp_info().sidecar
    }

    fn look_outside(&self) {
        self.processes.reprobe_with(|| self.config.current());
    }

    fn read_new(&self) -> Result<ReadNew, String> {
        self.notes.read_new()
    }

    fn dismiss_reset(&self) -> Result<(), String> {
        self.config.dismiss_reset()
    }

    fn try_again(&self, kind: ChildKind) -> Result<(), String> {
        self.try_again(kind)
    }

    fn check_again(&self) {
        self.poller.poll_now();
    }

    fn check(&self) -> Result<(), String> {
        self.check()
    }

    fn create_account(
        &self,
        name: &str,
        email: &str,
        password: Password,
    ) -> Result<LoggedIn, String> {
        let made = self.create_account(name, email, password)?;
        Ok(LoggedIn {
            config: made.config,
            keychain: made.keychain,
            not_connected: None,
        })
    }

    fn find_setups(&self) -> Found {
        let home = places().ok().map(|places| places.home.clone());
        let folders = setup_folders(&self.config.current(), home.as_deref());
        Found {
            folders: existing_details(&folders),
            home,
        }
    }

    fn see_first_sync(&self) -> Result<(), String> {
        self.see_first_sync()
    }

    fn begin_job(&self, run: &Run) -> Result<(), String> {
        match run {
            Run::Backup { address, folder } => self.backup_new(address, folder),
            Run::Resume => self.backup_resume(),
            Run::Check => self.import_dry_run(false, false),
            Run::Import {
                replace,
                allow_empty,
                checked,
            } => self.import_run(*replace, *allow_empty, Some(checked)),
            Run::CheckDigests { empty, replace } => self.app_data_dry_run(*empty, *replace),
            Run::ImportDigests {
                empty,
                replace,
                checked,
            } => self.app_data_run(*empty, *replace, Some(checked)),
        }
    }

    fn pause_backup(&self) -> Result<(), String> {
        self.jobs.pause();
        Ok(())
    }

    fn running_job(&self) -> Option<JobKind> {
        self.jobs.state()
    }

    fn backup_found(&self) -> Option<(PathBuf, BackupFolder)> {
        self.backup_found()
    }

    fn free_backup_folder(&self) -> Option<PathBuf> {
        let home = &places().ok()?.home;
        Some(free_backup_folder(home, now_ms()))
    }

    fn snbak_found(&self) -> Option<(PathBuf, u64)> {
        self.snbak_found()
    }

    fn use_snbak(&self, file: &Path) -> Result<(PathBuf, u64), String> {
        self.use_snbak(file)
    }

    fn pause_ocr(&self, choice: PauseChoice) -> Result<(), String> {
        self.pause_ocr(choice)
    }

    fn resume_ocr(&self) -> Result<(), String> {
        self.resume_ocr()
    }

    fn note_with_text(&self, path: &str) -> Result<NoteSummary, String> {
        // A page that the window shows with text can be newer than the index.
        self.notes.refresh();
        let note = self.notes.live_at(path).ok_or(NOTE_GONE)?;
        if note.pages_with_text == 0 {
            return Err(NO_TEXT.to_owned());
        }
        Ok(note)
    }

    fn markdown(&self, key: &str, account: Option<&str>) -> Result<String, String> {
        text_for(&self.config.current(), account, |config| {
            markdown_of(&self.sidecar, config, key)
        })
    }

    fn save_folder(&self, what: Saves) -> PathBuf {
        let config = self.config.current();
        let last = match what {
            Saves::Text => config.last_markdown_save_dir,
            Saves::Image => config.last_image_save_dir,
            Saves::Handwriting => None,
        };
        let downloads = places().map(|places| places.downloads.as_path());
        start_folder(last.as_deref(), downloads.unwrap_or(Path::new("/")))
    }

    fn keep_save_folder(&self, what: Saves, folder: &Path) {
        let folder = folder.to_owned();
        let kept = match what {
            Saves::Text => self.config.set_last_markdown_save_dir(folder),
            Saves::Image => self.config.set_last_image_save_dir(folder),
            Saves::Handwriting => return,
        };
        if let Err(why) = kept {
            eprintln!("notedown: the folder of the save was not kept: {why}");
        }
    }

    fn share_file(&self, name: &str, png: &[u8]) -> Result<PathBuf, String> {
        write_share(&places()?.cache, name, png)
    }

    fn open_own_link(&self, url: &str) -> Result<(), String> {
        self.open_own(url, |url| Engine::open_link(self, url))
            .unwrap_or_else(|| Err(NOT_OPENED.to_owned()))
    }

    fn open_link(&self, url: &str) -> Result<(), String> {
        match opens(url.as_ref()) {
            true => Ok(()),
            false => Err(NOT_OPENED.to_owned()),
        }
    }

    fn notification_permission(&self) -> Authorization {
        self.notification_permission()
    }

    fn set_notifications(&self, choices: NotificationChoices) -> Result<Authorization, String> {
        self.set_notifications(choices)
            .map(|answer| answer.authorization)
    }

    fn has_login(&self) -> bool {
        // As without one when the Keychain does not say it.
        self.has_login().unwrap_or(false)
    }

    fn log_in_and_connect(&self, email: &str, password: Password) -> Result<LoggedIn, String> {
        self.log_in_and_connect(email, password)
    }

    fn log_out(&self) -> Result<(), String> {
        self.log_out().map(|_| ())
    }

    fn set_place(
        &self,
        mode: Mode,
        folder: &str,
        address: Option<String>,
        at_login: &dyn Fn(),
    ) -> Result<Option<String>, String> {
        self.set_mode(mode, Some(folder.into()), address, at_login)
            .map(|answer| answer.keychain)
    }

    fn start_programs(&self) -> Result<(), String> {
        self.start_processes().map(|_| ())
    }

    fn stop_programs(&self) {
        self.stop_processes();
    }

    fn process_logs(&self) -> ProcessLogs {
        self.process_logs()
    }

    fn connect_ocr(&self, password: Password) -> Result<(), String> {
        self.connect_pipeline(password).map(|_| ())
    }

    fn set_markdown_folder(&self, folder: PathBuf) -> Result<(), String> {
        self.set_markdown_dir(folder).map(|_| ())
    }

    fn show_markdown_folder(&self) -> Result<(), String> {
        let folder = self.config.current().markdown_dir();
        let folder = folder.ok_or(NEEDS_ACCOUNT)?;
        std::fs::create_dir_all(&folder)
            .map_err(|why| format!("The folder could not be made: {why}"))?;
        match opens(folder.as_os_str()) {
            true => Ok(()),
            false => Err("The Finder did not open.".to_owned()),
        }
    }

    fn set_model_idle(&self, minutes: u32) -> Result<(), String> {
        self.set_model_idle(minutes).map(|_| ())
    }

    fn model(&self) -> ModelState {
        self.model.state()
    }

    fn model_licences(&self) -> Result<Vec<LicenceFile>, String> {
        self.model.licences()
    }

    fn pull_model(&self) -> Result<(), String> {
        self.pull_model()
    }

    fn pause_model(&self) -> ModelState {
        self.model.pause();
        self.model.state()
    }

    fn remove_model(&self) -> Result<ModelState, String> {
        self.model.remove()
    }

    fn clean_old_model(&self) -> Result<ModelState, String> {
        self.model.clean_old()
    }

    fn hand(&self, from: Option<&str>) -> Result<HandInfo, String> {
        self.hand.status()?.info(from)
    }

    fn start_hand(&self, job: HandJob) -> Result<(), String> {
        self.start_hand(job)
    }

    fn stop_hand(&self) -> Result<HandInfo, String> {
        info(self.hand.stop())
    }

    fn answer_hand(&self, id: &str, text: Option<&str>, leave_out: bool) -> Result<(), String> {
        self.hand.answer(id, text, leave_out)
    }

    fn practise(&self, count: usize) -> Result<Practice, String> {
        Practice::read(&self.hand.practice(count)?)
    }

    fn write_by_hand(&self, text: &str, seed: u64) -> Result<Written, String> {
        Written::read(&self.hand.write(text, seed)?)
    }

    fn swap_hand(&self) -> Result<HandInfo, String> {
        info(self.hand.swap())
    }

    fn export_hand(&self, target: &dyn Fn() -> Option<PathBuf>) -> Result<Option<PathBuf>, String> {
        self.hand.export(target)
    }

    fn delete_hand(&self) -> Result<HandInfo, String> {
        info(self.hand.delete())
    }

    fn check_update(&self) -> Checked<Download> {
        latest::check(latest::LATEST, env!("CARGO_PKG_VERSION"), latest::LIMIT)
    }

    fn update_checked(&self, at_ms: u64) {
        self.check_done(at_ms);
    }

    fn prepare_update(
        &self,
        version: &str,
        download: &Download,
        progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<(), InstallError> {
        installer()
            .map_err(InstallError::Failed)?
            .prepare(version, download, progress)
    }

    fn install_update(&self) -> Result<(), InstallError> {
        installer().map_err(InstallError::Failed)?.install()
    }

    fn start_again(&self) -> Result<(), String> {
        let place = places()?.starts();
        installer()?.start_again(&|| is_taken(&place))
    }

    fn take_first_start(&self) -> bool {
        self.take_first_start()
    }

    fn stop_for_good(&self) {
        // First, so that a download ends at once. It waits for a swap that runs.
        INSTALLER.get().iter().for_each(|one| one.stop());
        self.stop_for_good();
    }
}

#[cfg(test)]
mod tests {
    use notedown_app_core::config::Mode;

    use super::*;

    /// Only the check: nothing of the real app starts here.
    #[test]
    fn the_text_of_a_note_is_only_for_its_own_account() {
        let config = AppConfig {
            mode: Mode::Local,
            data_dir: "/made/up".into(),
            account: Some("mia".to_owned()),
            ..AppConfig::default()
        };
        let own = token_key(&config).unwrap();
        let read = |_: &AppConfig| Ok("the text".to_owned());
        let text = text_for(&config, Some(&own), read);
        assert_eq!(text, Ok("the text".to_owned()));
        let nobody = AppConfig {
            account: None,
            ..config.clone()
        };
        for (config, account) in [
            (&config, Some("else")),
            (&config, None),
            (&nobody, Some(own.as_str())),
        ] {
            let text = text_for(config, account, |_| panic!("it was read"));
            assert_eq!(text, Err(CHANGED.to_owned()));
        }
    }
}
