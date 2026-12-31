//! The commands the webview calls for the config and the children.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use notedown_app_core::actions::{McpInfo, NotificationsAnswer, ProcessLogs, ShownListing};
use notedown_app_core::app::AppCore;
use tauri::{AppHandle, Manager, State};

use crate::config::{self, AppConfig, Mode, NotificationChoices, StartView};
use crate::hand::{HandJob, HandJobs, HandState};
use crate::import_job::{self, BackupFolder, ImportJobs, JobKind};
use crate::library::{
    Choice, Entry, Found, Job, Library, Listed, RecyclePage, StateView, UploadAsk,
};
use crate::login::Password;
use crate::menu_model::{MenuTarget, TrayEntry};
use crate::model::{ModelControl, ModelState};
use crate::notes::{NoteSummary, Notes};
use crate::notify::LibraryAt;
use crate::notify::deliver::{Authorization, Deliver};
use crate::pause::PauseChoice;
use crate::pause_control::{OcrPauseControl, panel_ocr_resume_with, panel_pause_menu_with};
use crate::poller::Poller;
use crate::processes::{ProcessStates, Processes};
use crate::review::{DataUrl, NoteView, Review};
use crate::search::ContentHit;
use crate::setup::{self, ExistingFolder};
use crate::state::{ConfigAnswer, ConfigState, NEEDS_ACCOUNT, expand_home, file_time_ms};
use crate::status::Status;
use crate::windows::{self, Opening, WindowKind};

/// Runs `work` with the core on a blocking thread: an action can wait for the disk, a call, the
/// Keychain or a child that ends, and the caller is the main thread or the async runtime.
async fn act<T: Send + 'static>(
    core: State<'_, Arc<AppCore>>,
    work: impl FnOnce(&AppCore) -> T + Send + 'static,
) -> Result<T, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(&core))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_config(state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    state
        .config
        .lock()
        .map(|c| c.clone())
        .map_err(|e| e.to_string())
}

/// Sets where the server runs (the mode control on the Server page). When the mode, the folder
/// or the address changed, both children start afresh for it, off the main thread: the start
/// first stops what runs.
#[tauri::command]
pub async fn set_mode(
    app: AppHandle,
    core: State<'_, Arc<AppCore>>,
    mode: Mode,
    data_dir: Option<PathBuf>,
    server_url: Option<String>,
) -> Result<ConfigAnswer, String> {
    act(core, move |core| {
        let data_dir = data_dir.map(|dir| typed_dir(dir, &core.config.current().data_dir));
        core.set_mode(mode, data_dir, server_url, || {
            use tauri_plugin_autostart::ManagerExt;
            if let Err(e) = app.autolaunch().enable() {
                eprintln!("notedown: Start at login could not be turned on: {e}");
            }
        })
    })
    .await?
}

/// The folder of the form without the blanks around it. The one of the config is not typed: a blank at its
/// end belongs to its name.
fn typed_dir(dir: PathBuf, saved: &Path) -> PathBuf {
    if dir == saved {
        return dir;
    }
    match dir.to_str() {
        Some(text) => text.trim().into(),
        None => dir,
    }
}

/// Saves the folder view, off the main thread: the save waits for the disk.
#[tauri::command]
pub async fn set_start_view(
    state: State<'_, ConfigState>,
    start_view: StartView,
) -> Result<AppConfig, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || state.set_start_view(start_view))
        .await
        .map_err(|e| e.to_string())?
}

/// Saves the notification choices (the Notifications page), off the main thread: the save
/// waits for the disk and turning them on waits for the answer of macOS.
#[tauri::command]
pub async fn set_notifications(
    core: State<'_, Arc<AppCore>>,
    choices: NotificationChoices,
) -> Result<NotificationsAnswer, String> {
    act(core, move |core| core.set_notifications(choices)).await?
}

/// Whether macOS lets Notedown show notifications, without asking. Off the main thread: the
/// notification center answers in a callback.
#[tauri::command]
pub async fn notification_authorization(
    deliver: State<'_, Arc<dyn Deliver>>,
) -> Result<Authorization, String> {
    let deliver = deliver.inner().clone();
    tauri::async_runtime::spawn_blocking(move || deliver.authorization())
        .await
        .map_err(|e| e.to_string())
}

/// Starts both children afresh as the config asks (Start on the Server page). Off the main
/// thread: a start first stops what runs, which can take the grace.
#[tauri::command]
pub async fn start_processes(core: State<'_, Arc<AppCore>>) -> Result<ProcessStates, String> {
    act(core, AppCore::start_processes).await?
}

/// Stops both children (Stop on the Server page), off the main thread.
#[tauri::command]
pub async fn stop_processes(core: State<'_, Arc<AppCore>>) -> Result<ProcessStates, String> {
    act(core, AppCore::stop_processes).await
}

/// The status as it is now, from the last answers of the poller. It waits for no call.
#[tauri::command]
pub fn get_status(poller: State<'_, Poller>) -> Status {
    poller.status()
}

#[tauri::command]
pub fn process_states(processes: State<'_, Arc<Processes>>) -> ProcessStates {
    processes.states()
}

/// Opens the library window: at the review of the note at `note` (its path) when given, at New
/// with `new_notes`, else as it is. Async, so the window is made off the main thread.
#[tauri::command]
pub async fn open_library(
    app: AppHandle,
    note: Option<String>,
    new_notes: Option<bool>,
) -> Result<(), String> {
    let opening = windows::library_opening(note, new_notes);
    windows::show_window(&app, WindowKind::Library, opening).map_err(|e| e.to_string())
}

/// Opens the settings window, at `page` when given.
#[tauri::command]
pub async fn open_settings(app: AppHandle, page: Option<String>) -> Result<(), String> {
    let opening = page.map_or(Opening::Plain, Opening::Page);
    windows::show_window(&app, WindowKind::Settings, opening).map_err(|e| e.to_string())
}

/// Quit: stops every child, then ends the app. Returns at once.
#[tauri::command]
pub fn quit_app(app: AppHandle) {
    crate::quit_app(&app);
}

/// Quit, but ask first in the panel while the Supernote needs the server.
#[tauri::command]
pub fn request_quit(app: AppHandle) {
    crate::request_quit(&app);
}

/// What the updater knows now; the About page reads it when it opens and then follows
/// `update-state`.
#[tauri::command]
pub fn update_state(updates: State<'_, crate::AppUpdates>) -> crate::update::UpdateState {
    updates.state()
}

/// Checks GitHub for a newer version now, off the main thread. The answer is also told as
/// `update-state`.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<Option<crate::update::UpdateInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || crate::check_update_now(&app))
        .await
        .map_err(|e| e.to_string())?
}

/// Downloads and installs the update found last, then stops the server and the pipeline and
/// starts the new version. Async, so it never runs on the main thread: there a restart would
/// skip the exit events and the stop would block the menu bar.
#[tauri::command]
pub async fn install_update_and_restart(app: AppHandle) -> Result<(), String> {
    crate::install_update_and_restart(app).await
}

/// Log in with an e-mail and a password, off the main thread: the client is made, used and
/// dropped on a blocking thread. The answer is the config with the new account; the password
/// and the token never come back. Then the library binds to the new login and the status polls
/// again.
#[tauri::command]
pub async fn log_in(
    core: State<'_, Arc<AppCore>>,
    email: String,
    password: String,
) -> Result<ConfigAnswer, String> {
    let password = Password::new(password);
    act(core, move |core| core.log_in(&email, password)).await?
}

/// Ends the OCR pause (Settings > OCR); the menu bar calls the core itself, the panel has
/// [`panel_ocr_resume`]. The core tells the tray menu.
#[tauri::command]
pub async fn ocr_resume(core: State<'_, Arc<AppCore>>) -> Result<(), String> {
    act(core, AppCore::resume_ocr).await?
}

/// The app's pause control: the core's pause and resume, and the native menu over
/// `window` (the panel; `None` for the tray, which shows no popup).
pub struct AppPause<'a> {
    pub app: &'a AppHandle,
    pub window: Option<&'a tauri::WebviewWindow>,
}

impl OcrPauseControl for AppPause<'_> {
    fn popup(&self, items: &[TrayEntry], at: Option<(f64, f64)>) -> Result<(), String> {
        use tauri::menu::{IsMenuItem, Menu};
        let window = self.window.ok_or("no window for the menu")?;
        let native = crate::tray::render(self.app, items).map_err(|e| e.to_string())?;
        let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = native.iter().map(|i| &**i).collect();
        let menu = Menu::with_items(self.app, &refs).map_err(|e| e.to_string())?;
        match at {
            Some((x, y)) => window
                .popup_menu_at(&menu, tauri::LogicalPosition::new(x, y))
                .map_err(|e| e.to_string()),
            None => window.popup_menu(&menu).map_err(|e| e.to_string()),
        }
    }

    fn pause(&self, choice: PauseChoice) -> Result<(), String> {
        self.app.state::<Arc<AppCore>>().pause_ocr(choice)
    }

    fn resume(&self) -> Result<(), String> {
        self.app.state::<Arc<AppCore>>().resume_ocr()
    }
}

/// The panel opens the Pause OCR menu ([`panel_pause_menu_with`]). A pick goes through the
/// menu bar's handler to [`AppCore::pause_ocr`]: the tray menu, the status and Settings show it
/// at once. On the main thread, as every native menu.
#[tauri::command]
pub fn panel_pause_menu(window: tauri::WebviewWindow, x: f64, y: f64) -> Result<(), String> {
    let app = window.app_handle().clone();
    let control = AppPause {
        app: &app,
        window: Some(&window),
    };
    panel_pause_menu_with(&control, x, y)
}

/// Ends the OCR pause from the panel's Resume OCR Now, as [`ocr_resume`] does for Settings.
#[tauri::command]
pub async fn panel_ocr_resume(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        panel_ocr_resume_with(&AppPause {
            app: &app,
            window: None,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Whether the Keychain keeps a login for the account in the config, off the main thread.
#[tauri::command]
pub async fn has_login(core: State<'_, Arc<AppCore>>) -> Result<bool, String> {
    act(core, AppCore::has_login).await?
}

/// Log out: deletes the token from the Keychain, forgets the account, stops the library and
/// asks the server to revoke the token (without waiting for it), off the main thread (where
/// it may wait for a running login), then polls again.
#[tauri::command]
pub async fn log_out(core: State<'_, Arc<AppCore>>) -> Result<AppConfig, String> {
    act(core, AppCore::log_out).await?
}

/// Polls the server and the pipeline now (Check again on the Setup page). The new status
/// comes as an event.
#[tauri::command]
pub fn recheck(poller: State<'_, Poller>) {
    poller.poll_now();
}

/// Makes an account on this Mac's server (Local mode only) with the sidecar, then logs in with
/// it as Log in does, off the main thread. The password goes to the sidecar over stdin only.
/// When the account was made but the login failed, the error says to log in with it.
#[tauri::command]
pub async fn create_account(
    core: State<'_, Arc<AppCore>>,
    slug: String,
    email: String,
    password: String,
) -> Result<ConfigAnswer, String> {
    let password = Password::new(password);
    act(core, move |core| {
        core.create_account(&slug, &email, password)
    })
    .await?
}

/// Connects this Mac's pipeline to the server on another machine (Remote mode only) with the
/// config's address, folder and e-mail, off the main thread; then the pipeline starts and the
/// status polls again. The password goes to the sidecar over stdin only.
#[tauri::command]
pub async fn connect_pipeline(
    core: State<'_, Arc<AppCore>>,
    password: String,
) -> Result<ConfigAnswer, String> {
    let password = Password::new(password);
    act(core, move |core| core.connect_pipeline(password)).await?
}

/// The home folder of this Mac's user, for the setup to write paths with `~`; null when the
/// app has none.
#[tauri::command]
pub fn home_dir() -> Option<String> {
    std::env::var_os("HOME")
        .map(|home| home.to_string_lossy().into_owned())
        .filter(|home| !home.is_empty())
}

/// What the config's data folder, `~/notedown-data` and `~/notedown-mac` hold (a server with
/// its accounts, a pipeline with its server), off the main thread.
#[tauri::command]
pub async fn existing_details(
    config: State<'_, ConfigState>,
) -> Result<Vec<ExistingFolder>, String> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let dirs = setup::setup_folders(&config.current(), home.as_deref());
    tauri::async_runtime::spawn_blocking(move || setup::existing_details(&dirs))
        .await
        .map_err(|e| e.to_string())
}

/// The Markdown folder of the logged-in account (the OCR page); `null` without an account.
#[tauri::command]
pub fn markdown_dir(config: State<'_, ConfigState>) -> Option<String> {
    config
        .current()
        .markdown_dir()
        .map(|dir| dir.display().to_string())
}

/// Sets the Markdown folder of the logged-in account (Choose... on the OCR page) and answers
/// it. When the pipeline's arguments changed, the pipeline starts again with them on a thread of
/// its own after the answer (its stop can take the grace); the server runs on.
#[tauri::command]
pub async fn set_markdown_dir(
    core: State<'_, Arc<AppCore>>,
    dir: PathBuf,
) -> Result<Option<String>, String> {
    act(core, move |core| core.set_markdown_dir(dir)).await?
}

/// Sets the model idle time of the pipeline (Free memory after on the OCR page) and answers the
/// config. When the pipeline's arguments changed, the pipeline starts again with them on a
/// thread of its own after the answer; the server runs on.
#[tauri::command]
pub async fn set_model_idle(
    core: State<'_, Arc<AppCore>>,
    minutes: u32,
) -> Result<AppConfig, String> {
    act(core, move |core| core.set_model_idle(minutes)).await?
}

/// Show in Finder for the Markdown folder: makes it when it is not there yet (the pipeline
/// makes it too, with its first note), then `/usr/bin/open -- <dir>`.
fn finder_command(dir: &Path) -> Result<std::process::Command, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("The folder could not be made: {e}"))?;
    let mut command = std::process::Command::new("/usr/bin/open");
    command.arg("--").arg(dir);
    Ok(command)
}

/// Opens the Markdown folder of the logged-in account in the Finder, off the main thread.
#[tauri::command]
pub async fn show_markdown_dir(config: State<'_, ConfigState>) -> Result<(), String> {
    let dir = config.current().markdown_dir().ok_or(NEEDS_ACCOUNT)?;
    tauri::async_runtime::spawn_blocking(move || {
        let status = finder_command(&dir)?.status().map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("The Finder did not open.".to_owned())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The state of the library, its text and its Settings page, for the library window when it
/// opens; `null` before the first binding (a `state` event follows). It reads only what the
/// library keeps: no call and no Keychain read.
#[tauri::command]
pub fn library_state(library: State<'_, Library>) -> Option<StateView> {
    library.state()
}

/// The folder at `path` as loaded so far, with the cursor of its next page: the first page
/// without `cursor`, else the page after it. `foldersOnly` lists only its folders (the tree).
/// The calls run off the main thread.
#[tauri::command]
pub async fn library_list(
    library: State<'_, Library>,
    path: String,
    cursor: Option<String>,
    folders_only: Option<bool>,
) -> Result<Listed, String> {
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        library.list(&path, cursor.as_deref(), folders_only.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// The listings the library window shows now, and whether it shows the recycle bin. The
/// library keeps and follows only these, and lists only these again after a gap or a long
/// pause; while the bin is shown it follows the events even without a listing, so a delete
/// from elsewhere sends `recycle`. Async, so it never waits on the main thread; not on a blocking
/// thread, where a later call could overtake an earlier one.
#[tauri::command]
pub async fn library_shown(
    core: State<'_, Arc<AppCore>>,
    listings: Vec<ShownListing>,
    bin_shown: bool,
) -> Result<(), String> {
    core.library_shown(&listings, bin_shown);
    Ok(())
}

/// One file or folder by its id.
#[tauri::command]
pub async fn library_entry(library: State<'_, Library>, id: u64) -> Result<Entry, String> {
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || library.entry(id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// A page of the recycle bin: the first one without `cursor`.
#[tauri::command]
pub async fn library_recycle(
    library: State<'_, Library>,
    cursor: Option<String>,
) -> Result<RecyclePage, String> {
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || library.recycle(cursor.as_deref()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Runs a change of the library off the main thread and answers its job as it ended.
async fn change(
    library: &Library,
    work: impl FnOnce(Library) -> Job + Send + 'static,
) -> Result<Job, String> {
    let library = library.clone();
    tauri::async_runtime::spawn_blocking(move || work(library))
        .await
        .map_err(|e| e.to_string())
}

/// Makes the folder `name` in `parent`, as a change job.
#[tauri::command]
pub async fn library_new_folder(
    library: State<'_, Library>,
    parent: String,
    name: String,
) -> Result<Job, String> {
    change(&library, move |l| l.new_folder(&parent, &name)).await
}

/// Renames the file or folder `id` to `name` in its folder, as a change job.
#[tauri::command]
pub async fn library_rename(
    library: State<'_, Library>,
    id: u64,
    name: String,
) -> Result<Job, String> {
    change(&library, move |l| l.rename(id, &name)).await
}

/// Moves the file or folder `id` into the folder `toFolder`, as a change job.
#[tauri::command]
pub async fn library_move(
    library: State<'_, Library>,
    id: u64,
    to_folder: String,
) -> Result<Job, String> {
    change(&library, move |l| l.move_to(id, &to_folder)).await
}

/// Moves the file or folder `id` to the recycle bin, as a change job.
#[tauri::command]
pub async fn library_delete(library: State<'_, Library>, id: u64) -> Result<Job, String> {
    change(&library, move |l| l.delete(id)).await
}

/// Brings the bin item `key` back, at `path` or where it was, as a change job. A taken path
/// answers the job as `asking` with the clash; the window asks for a name and calls again
/// with `path`, which goes on with the same job.
#[tauri::command]
pub async fn library_restore(
    library: State<'_, Library>,
    key: String,
    path: Option<String>,
) -> Result<Job, String> {
    change(&library, move |l| l.restore(&key, path.as_deref())).await
}

/// Removes every deleted item from the recycle bin for good, as a change job.
#[tauri::command]
pub async fn library_empty(library: State<'_, Library>) -> Result<Job, String> {
    change(&library, |l| l.empty_bin()).await
}

/// Uploads the drop `drop_id` (files and folders dropped on the library window; Rust kept their
/// paths) into `folder`. Answers a question to ask first, or none when the jobs are queued: the
/// window then follows their `job` events. Call it again with `many` after "Upload 1,234
/// files to Trip?", and with `packages` (true: go into them, false: leave them out) after the
/// package question.
#[tauri::command]
pub async fn library_upload(
    library: State<'_, Library>,
    drop_id: u64,
    folder: String,
    many: Option<bool>,
    packages: Option<bool>,
) -> Result<Option<UploadAsk>, String> {
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        library.upload(drop_id, &folder, many.unwrap_or(false), packages)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The answer to an upload that asks about a name in the way: replace, keepBoth or skip.
#[tauri::command]
pub async fn library_answer(
    library: State<'_, Library>,
    job: u64,
    choice: Choice,
) -> Result<(), String> {
    library.answer(job, choice)
}

/// Tries a failed upload again.
#[tauri::command]
pub async fn library_retry(library: State<'_, Library>, job: u64) -> Result<(), String> {
    library.retry(job)
}

/// Cancels a job: an upload wherever it is, or a restore that asks for a name.
#[tauri::command]
pub async fn library_cancel(library: State<'_, Library>, job: u64) -> Result<(), String> {
    library.cancel(job);
    Ok(())
}

/// Cancel all: every job of the drop `drop_id` ends, and an unused drop is forgotten.
#[tauri::command]
pub async fn library_cancel_drop(library: State<'_, Library>, drop_id: u64) -> Result<(), String> {
    library.cancel_drop(drop_id);
    Ok(())
}

/// Downloads the file `id` into the Downloads folder: answers the queued `download` job, whose
/// events follow. Retry and Cancel are `library_retry` and `library_cancel`.
#[tauri::command]
pub async fn library_download(library: State<'_, Library>, id: u64) -> Result<Job, String> {
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || library.download(id))
        .await
        .map_err(|e| e.to_string())?
}

/// Show in Finder: `/usr/bin/open -R -- <path>`, only for a file Notedown downloaded in this
/// run, by the path its job answered.
#[tauri::command]
pub async fn library_reveal(library: State<'_, Library>, path: String) -> Result<(), String> {
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let status = library
            .reveal_command(&path)?
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("The Finder did not open.".to_owned())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The notes with text the user has not opened since it came, newest first (the panel and the
/// library). It scans the store first, off the main thread.
#[tauri::command]
pub async fn notes_new(notes: State<'_, Notes>) -> Result<Vec<NoteSummary>, String> {
    let notes = notes.inner().clone();
    tauri::async_runtime::spawn_blocking(move || notes.new_notes())
        .await
        .map_err(|e| e.to_string())
}

/// Every note with text, newest first (the library's All notes). It scans the store first, off
/// the main thread.
#[tauri::command]
pub async fn notes_all(notes: State<'_, Notes>) -> Result<Vec<NoteSummary>, String> {
    let notes = notes.inner().clone();
    tauri::async_runtime::spawn_blocking(move || notes.all())
        .await
        .map_err(|e| e.to_string())
}

/// The library opened the note `key`: its text up to now is seen. Off the main thread.
#[tauri::command]
pub async fn note_seen(notes: State<'_, Notes>, key: String) -> Result<(), String> {
    let notes = notes.inner().clone();
    tauri::async_runtime::spawn_blocking(move || notes.seen(&key))
        .await
        .map_err(|e| e.to_string())?
}

/// The library cleared the New count: every note that is new now is marked seen, in one write.
/// Answers how many notes it marked. Off the main thread.
#[tauri::command]
pub async fn notes_seen_all(notes: State<'_, Notes>) -> Result<usize, String> {
    let notes = notes.inner().clone();
    tauri::async_runtime::spawn_blocking(move || notes.seen_all())
        .await
        .map_err(|e| e.to_string())?
}

/// The files below the folder `under` (the whole library without it) whose name holds `text`,
/// at most [`FIND_LIMIT`](notedown_app_core::actions::FIND_LIMIT), and whether there were more.
/// Off the main thread.
#[tauri::command]
pub async fn library_find(
    core: State<'_, Arc<AppCore>>,
    text: String,
    under: Option<String>,
) -> Result<Found, String> {
    act(core, move |core| core.library_find(&text, under.as_deref())).await?
}

/// The notes whose text holds `query`, one per note at its first block, by the bundled
/// sidecar. With `under`, only the notes at or below that folder. A query of fewer than two
/// characters or without a letter or digit gives nothing and runs no sidecar. Off the main
/// thread.
#[tauri::command]
pub async fn notes_search(
    core: State<'_, Arc<AppCore>>,
    query: String,
    under: Option<String>,
) -> Result<Vec<ContentHit>, String> {
    // Before the wait for a thread: a newer search makes one that still waits stale.
    let number = core.searches.begin();
    act(core, move |core| {
        core.notes_search(number, &query, under.as_deref())
    })
    .await?
}

/// The library opens the native context menu of `target` at the pointer. The items and their
/// work are Rust's (menus.rs).
#[tauri::command]
pub fn library_menu(window: tauri::WebviewWindow, target: MenuTarget) -> Result<(), String> {
    crate::menus::popup(&window, target)
}

/// Saves the Markdown of the note at `path` into a file the user picks in the save dialog.
/// Answers the saved file, `None` when the user cancelled or the save failed (Rust shows that
/// in a dialog). Off the main thread: the dialog waits for the user.
#[tauri::command]
pub async fn note_save_markdown(app: tauri::AppHandle, path: String) -> Option<String> {
    let shown = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        crate::save_ui::save(&app, &path, crate::save_markdown::SaveFrom::Review)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match saved {
        Ok(file) => file.map(|f| f.to_string_lossy().into_owned()),
        Err(error) => {
            crate::save_ui::show_error(&shown, &error);
            None
        }
    }
}

/// The review shows the note at `path` (`None` when it closed), which can be saved when
/// `can_save`: the File menu's "Save Markdown..." follows.
#[tauri::command]
pub fn review_shown(app: tauri::AppHandle, path: Option<String>, can_save: bool) {
    crate::save_ui::review_shown(&app, path, can_save);
}

/// The note at `path` for the review: the Markdown of each page from the pipeline's store, and
/// whether it is catching up. Off the main thread (it scans the store and asks the server).
#[tauri::command]
pub async fn note_open(review: State<'_, Review>, path: String) -> Result<NoteView, String> {
    let review = review.inner().clone();
    tauri::async_runtime::spawn_blocking(move || review.open(&path))
        .await
        .map_err(|e| e.to_string())?
}

/// Page `index` (0-based) of the note at `path` as a `data:image/png;base64,...` URL, rendered
/// alone when it is not cached. Off the main thread: it may download the note and render.
#[tauri::command]
pub async fn note_page_image(
    review: State<'_, Review>,
    path: String,
    index: usize,
) -> Result<DataUrl, String> {
    let review = review.inner().clone();
    tauri::async_runtime::spawn_blocking(move || review.page_image(&path, index))
        .await
        .map_err(|e| e.to_string())?
}

/// The review of the note at `path` closed: its waiting calls end and its renders that no
/// other review waits for are killed. Off the main thread.
#[tauri::command]
pub async fn note_close(review: State<'_, Review>, path: String) -> Result<(), String> {
    let review = review.inner().clone();
    tauri::async_runtime::spawn_blocking(move || review.close(&path))
        .await
        .map_err(|e| e.to_string())
}

/// The review of the note at `path` does not show page `index` anymore (it went far out of
/// view): its waiting call ends and its render stops when no other review waits for it. Off
/// the main thread.
#[tauri::command]
pub async fn note_page_drop(
    review: State<'_, Review>,
    path: String,
    index: usize,
) -> Result<(), String> {
    let review = review.inner().clone();
    tauri::async_runtime::spawn_blocking(move || review.drop_page(&path, index))
        .await
        .map_err(|e| e.to_string())
}

/// The last lines of both children's output, for the Server page.
#[tauri::command]
pub fn process_logs(core: State<'_, Arc<AppCore>>) -> ProcessLogs {
    core.process_logs()
}

/// What the MCP config of an agent names: the sidecar and the data folder.
#[tauri::command]
pub fn mcp_info(core: State<'_, Arc<AppCore>>) -> McpInfo {
    core.mcp_info()
}

/// Opens one of the About links, the setup's links, FlatCraft's website or a model's page on
/// Hugging Face (the licences of the OCR page) in the browser. No other address opens.
#[tauri::command]
pub async fn open_link(core: State<'_, Arc<AppCore>>, url: String) -> Result<(), String> {
    if !core.may_open(&url) {
        return Err("This link does not open.".to_owned());
    }
    tauri::async_runtime::spawn_blocking(move || {
        std::process::Command::new("/usr/bin/open")
            .arg(&url)
            .status()
            .map_err(|e| e.to_string())
            .and_then(|status| {
                if status.success() {
                    Ok(())
                } else {
                    Err("The browser did not open.".to_owned())
                }
            })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Whether Notedown starts at login (a LaunchAgent).
#[tauri::command]
pub async fn get_autostart(app: AppHandle) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

/// Turns the start at login on or off; returns what is set now.
#[tauri::command]
pub async fn set_autostart(app: AppHandle, on: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    if on {
        manager.enable()
    } else {
        manager.disable()
    }
    .map_err(|e| e.to_string())?;
    manager.is_enabled().map_err(|e| e.to_string())
}

/// The OCR model as it is now. Off the main thread: `model verify` reads every byte.
#[tauri::command]
pub async fn model_state(model: State<'_, ModelControl>) -> Result<ModelState, String> {
    let model = model.inner().clone();
    tauri::async_runtime::spawn_blocking(move || model.state())
        .await
        .map_err(|e| e.to_string())
}

/// Starts the model download; the progress comes as events. Refused while one runs. Async, so
/// the spawn does not run on the main thread.
#[tauri::command]
pub async fn model_pull(model: State<'_, ModelControl>) -> Result<(), String> {
    model.pull()
}

/// Stops the model download (Download continues it), then says what is on disk.
#[tauri::command]
pub async fn model_pause(model: State<'_, ModelControl>) -> Result<ModelState, String> {
    let model = model.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        model.pause();
        model.state()
    })
    .await
    .map_err(|e| e.to_string())
}

/// Deletes the model files. Refused while a download runs.
#[tauri::command]
pub async fn model_remove(model: State<'_, ModelControl>) -> Result<ModelState, String> {
    let model = model.inner().clone();
    tauri::async_runtime::spawn_blocking(move || model.remove())
        .await
        .map_err(|e| e.to_string())?
}

/// The licences of the model files, shown before the download. Nothing is downloaded for it.
#[tauri::command]
pub async fn model_licences(
    model: State<'_, ModelControl>,
) -> Result<Vec<crate::model::LicenceFile>, String> {
    let model = model.inner().clone();
    tauri::async_runtime::spawn_blocking(move || model.licences())
        .await
        .map_err(|e| e.to_string())?
}

/// Deletes the model files of notedown 0.1, then says what is on disk.
#[tauri::command]
pub async fn model_clean_old(model: State<'_, ModelControl>) -> Result<ModelState, String> {
    let model = model.inner().clone();
    tauri::async_runtime::spawn_blocking(move || model.clean_old())
        .await
        .map_err(|e| e.to_string())?
}

/// Runs `work` with the handwriting jobs off the main thread: every call waits for a program or
/// for the disk.
async fn with_hand<T: Send + 'static>(
    hand: State<'_, HandJobs>,
    work: impl FnOnce(&HandJobs) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let hand = hand.inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(&hand))
        .await
        .map_err(|e| e.to_string())?
}

/// The own hand of the logged-in account as it is now, and the running step.
#[tauri::command]
pub async fn hand_status(hand: State<'_, HandJobs>) -> Result<HandState, String> {
    with_hand(hand, HandJobs::status).await
}

/// Downloads the base model. The progress and the end come as events, as for the look and the
/// learning. Refused while one of the three runs.
#[tauri::command]
pub async fn hand_pull(hand: State<'_, HandJobs>) -> Result<(), String> {
    with_hand(hand, |hand| hand.start(HandJob::Pull)).await
}

/// Looks for the written lines in the notes.
#[tauri::command]
pub async fn hand_look(hand: State<'_, HandJobs>) -> Result<(), String> {
    with_hand(hand, |hand| hand.start(HandJob::Look)).await
}

/// Learns the hand from the good lines.
#[tauri::command]
pub async fn hand_learn(hand: State<'_, HandJobs>) -> Result<(), String> {
    with_hand(hand, |hand| hand.start(HandJob::Learn)).await
}

/// Ends the running step without an event, then says what is there.
#[tauri::command]
pub async fn hand_stop(hand: State<'_, HandJobs>) -> Result<HandState, String> {
    with_hand(hand, HandJobs::stop).await
}

/// Keeps the answer for a line: its right text, or `leave_out`. With neither the answer is
/// taken back.
#[tauri::command]
pub async fn hand_answer(
    hand: State<'_, HandJobs>,
    id: String,
    text: Option<String>,
    leave_out: Option<bool>,
) -> Result<(), String> {
    with_hand(hand, move |hand| {
        hand.answer(&id, text.as_deref(), leave_out.unwrap_or(false))
    })
    .await
}

/// At most `count` sentences to copy by hand, and the rare letters.
#[tauri::command]
pub async fn hand_practice(
    hand: State<'_, HandJobs>,
    count: usize,
) -> Result<serde_json::Value, String> {
    with_hand(hand, move |hand| hand.practice(count)).await
}

/// Writes a line in the own hand.
#[tauri::command]
pub async fn hand_write(
    hand: State<'_, HandJobs>,
    text: String,
    seed: u64,
) -> Result<serde_json::Value, String> {
    with_hand(hand, move |hand| hand.write(&text, seed)).await
}

/// Uses the model before the last learning again. Refused while a learning runs.
#[tauri::command]
pub async fn hand_swap(hand: State<'_, HandJobs>) -> Result<HandState, String> {
    with_hand(hand, HandJobs::swap).await
}

/// Ends the running step, then deletes the answers and the models.
#[tauri::command]
pub async fn hand_delete(hand: State<'_, HandJobs>) -> Result<HandState, String> {
    with_hand(hand, HandJobs::delete).await
}

/// Saves the model to a place the person picks; the answer is its path, `null` for Cancel.
#[tauri::command]
pub async fn hand_export(app: AppHandle) -> Result<Option<String>, String> {
    let saved = tauri::async_runtime::spawn_blocking(move || crate::save_ui::export(&app))
        .await
        .map_err(|e| e.to_string())??;
    Ok(saved.map(|path| path.display().to_string()))
}

/// Backs the Supernote at `url` up into `dir` (Make a backup, or Resume with `resume`). The
/// folder is checked first; progress and the end come as events. Off the main thread: the
/// check reads the folder.
#[tauri::command]
pub async fn backup_start(
    core: State<'_, Arc<AppCore>>,
    url: String,
    dir: PathBuf,
    resume: bool,
) -> Result<(), String> {
    act(core, move |core| core.backup_start(&url, &dir, resume)).await?
}

/// Stops the running backup; Resume continues it. Returns when it is gone.
#[tauri::command]
pub async fn backup_pause(jobs: State<'_, ImportJobs>) -> Result<(), String> {
    let jobs = jobs.inner().clone();
    tauri::async_runtime::spawn_blocking(move || jobs.pause())
        .await
        .map_err(|e| e.to_string())
}

/// What a backup folder holds, off the main thread.
#[tauri::command]
pub async fn backup_folder(dir: PathBuf) -> Result<BackupFolder, String> {
    let dir = expand_home(&dir)?;
    tauri::async_runtime::spawn_blocking(move || import_job::backup_folder_state(&dir))
        .await
        .map_err(|e| e.to_string())
}

/// Checks the import of the backup folder of the setup record (`cloud import --dry-run`).
#[tauri::command]
pub async fn import_dry_run(
    core: State<'_, Arc<AppCore>>,
    replace: bool,
    allow_empty: bool,
) -> Result<(), String> {
    act(core, move |core| core.import_dry_run(replace, allow_empty)).await?
}

/// Imports the backup folder of the setup record, with the app's server stopped. Off the main
/// thread: the stop can take the children's grace. An old backup is refused
/// ([`AppCore::import_run`]).
#[tauri::command]
pub async fn import_run(
    core: State<'_, Arc<AppCore>>,
    replace: bool,
    allow_empty: bool,
) -> Result<(), String> {
    act(core, move |core| {
        core.import_run(replace, allow_empty, None)
    })
    .await?
}

/// Checks the import of the app data: the `.snbak` of the setup record, or none with `empty`.
#[tauri::command]
pub async fn app_data_dry_run(
    core: State<'_, Arc<AppCore>>,
    empty: bool,
    replace: bool,
) -> Result<(), String> {
    act(core, move |core| core.app_data_dry_run(empty, replace)).await?
}

/// Imports the app data, with the app's server stopped.
#[tauri::command]
pub async fn app_data_run(
    core: State<'_, Arc<AppCore>>,
    empty: bool,
    replace: bool,
) -> Result<(), String> {
    act(core, move |core| core.app_data_run(empty, replace, None)).await?
}

/// The step that runs, if any.
#[tauri::command]
pub fn job_state(jobs: State<'_, ImportJobs>) -> Option<JobKind> {
    jobs.state()
}

/// Saves the backup address, the backup folder, the `.snbak` file or that the deletes of the
/// first sync were seen, off the main thread.
#[tauri::command]
pub async fn set_setup_record(
    config: State<'_, ConfigState>,
    change: config::SetupChange,
) -> Result<AppConfig, String> {
    let state = config.inner().clone();
    tauri::async_runtime::spawn_blocking(move || state.set_setup_record(change))
        .await
        .map_err(|e| e.to_string())?
}

/// The check of the first sync of the login and whether its deletes were seen.
#[tauri::command]
pub fn sync_state(config: State<'_, ConfigState>) -> crate::setup::SyncState {
    crate::setup::sync_state(&config.current())
}

/// Opens the library window at the recycle bin (the deletes of the first sync are there).
#[tauri::command]
pub async fn open_recycle_bin(app: AppHandle) -> Result<(), String> {
    windows::show_window(&app, WindowKind::Library, Opening::At(LibraryAt::Bin))
        .map_err(|e| e.to_string())
}

/// When a `.snbak` file was last written, in milliseconds since 1970.
#[tauri::command]
pub async fn snbak_time(path: PathBuf) -> Result<u64, String> {
    let path = expand_home(&path)?;
    tauri::async_runtime::spawn_blocking(move || file_time_ms(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pages send the field as it is. A blank at the end would make a new folder and forget the login.
    #[test]
    fn a_typed_folder_loses_its_blanks() {
        let saved = Path::new("/Users/mia/notes ");
        let typed = |text: &str| typed_dir(text.into(), saved);
        assert_eq!(typed(" /Users/mia/other "), Path::new("/Users/mia/other"));
        assert_eq!(typed("/Users/mia/other"), Path::new("/Users/mia/other"));
        // The page shows it like this, so it is not typed.
        assert_eq!(typed("/Users/mia/notes "), saved);
        // The command does it.
        let source = include_str!("commands.rs");
        let body = &source[source.find("pub async fn set_mode(").unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(body.contains("typed_dir("));
    }

    #[test]
    fn show_in_finder_makes_the_markdown_folder_first() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Documents").join("Markdown");
        let command = finder_command(&folder).unwrap();
        assert!(folder.is_dir(), "the folder was not made");
        assert_eq!(command.get_program(), "/usr/bin/open");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, [std::ffi::OsStr::new("--"), folder.as_os_str()]);
        // A folder that is there already is fine.
        finder_command(&folder).unwrap();
        // A file in the way is an error, said plainly.
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        let err = finder_command(&file.join("md")).unwrap_err();
        assert!(err.starts_with("The folder could not be made:"), "{err}");
    }

    /// The commands of the core's actions cannot run without the app, and their webview sees no
    /// difference when one blocks the async runtime: so this reads the file as text. What the
    /// actions do is tested in the core (`actions/tests.rs`).
    #[test]
    fn the_actions_that_wait_run_on_a_blocking_thread() {
        let source = include_str!("commands.rs");
        let body = |start: &str| {
            let at = source.find(start).unwrap_or_else(|| panic!("no {start}"));
            let body = &source[at..];
            &body[..body.find("\n}\n").unwrap()]
        };
        assert!(body("async fn act<").contains("spawn_blocking(move || work(&core))"));
        for command in [
            "set_mode",
            "start_processes",
            "stop_processes",
            "log_in",
            "log_out",
            "has_login",
            "create_account",
            "connect_pipeline",
            "set_markdown_dir",
            "set_model_idle",
            "set_notifications",
            "ocr_resume",
            "library_find",
            "notes_search",
            "backup_start",
            "import_dry_run",
            "import_run",
            "app_data_dry_run",
            "app_data_run",
        ] {
            let body = body(&format!("pub async fn {command}("));
            assert_eq!(body.matches("act(core, ").count(), 1, "{command}");
        }
    }
}
