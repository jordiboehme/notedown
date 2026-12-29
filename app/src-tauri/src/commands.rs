//! The commands the webview calls for the config and the children.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::config::{self, AppConfig, Mode, NotificationChoices, StartView};
use crate::hand::{HandJob, HandJobs, HandState};
use crate::import_job::{self, BackupFolder, ImportJobs, JobKind};
use crate::library::{
    Choice, Entry, Found, Job, Key, Library, Listed, RecyclePage, StateView, UploadAsk,
};
use crate::links::allowed_link;
use crate::login::{self, LoginGate, Password};
use crate::menu_model::{self, MenuTarget, TrayEntry};
use crate::model::{ModelControl, ModelState};
use crate::notes::{NoteSummary, Notes};
use crate::notify::LibraryAt;
use crate::notify::deliver::{Authorization, Deliver};
use crate::pause::PauseChoice;
use crate::pause_control::{
    PauseTick, PauseWatch, pause_ocr_with, relaunch_pipeline, resume_ocr_with,
};
use crate::place::{log_in_to, log_out_of, set_place};
use crate::poller::Poller;
use crate::processes::{ProcessStates, Processes};
use crate::review::{DataUrl, NoteView, Review};
use crate::search::{self, ContentHit};
use crate::setup::{self, ExistingFolder, Sidecar};
use crate::state::{ConfigAnswer, ConfigState, NEEDS_ACCOUNT, expand_home, file_time_ms};
use crate::status::Status;
use crate::token::KeychainStore;
use crate::windows::{self, Opening, WindowKind};

/// How many lines of each child's log the Server page shows.
pub const LOG_SHOWN: usize = 30;

pub fn last_lines(mut lines: Vec<String>, n: usize) -> Vec<String> {
    let skip = lines.len().saturating_sub(n);
    lines.drain(..skip);
    lines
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
#[allow(clippy::too_many_arguments)]
pub async fn set_mode(
    app: AppHandle,
    state: State<'_, ConfigState>,
    processes: State<'_, Arc<Processes>>,
    gate: State<'_, Arc<LoginGate>>,
    library: State<'_, Library>,
    jobs: State<'_, ImportJobs>,
    hand: State<'_, HandJobs>,
    mode: Mode,
    data_dir: Option<PathBuf>,
    server_url: Option<String>,
) -> Result<ConfigAnswer, String> {
    let _server = jobs.use_server()?;
    let processes = processes.inner().clone();
    let serve_info = processes.serve_info();
    let reader = state.reader();
    let hand = hand.inner().clone();
    let state = state.inner().clone();
    let gate = gate.inner().clone();
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        set_place(
            &state,
            &gate,
            &KeychainStore::new(),
            &library,
            mode,
            data_dir,
            server_url,
            // The start reads the config inside its lock: the newest place wins.
            || {
                hand.follow_account();
                processes.start_with(|| reader.current());
            },
            &serve_info,
            || {
                use tauri_plugin_autostart::ManagerExt;
                if let Err(e) = app.autolaunch().enable() {
                    eprintln!("notedown: Start at login could not be turned on: {e}");
                }
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?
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

/// What the Notifications page gets back from a change: the saved config and the permission.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationsAnswer {
    pub config: AppConfig,
    pub authorization: Authorization,
}

/// Saves the choices, then asks macOS for the permission when the switch went from off to on
/// (a system dialog the first time); any other change only reads the permission. The question
/// comes after the save and outside the config's lock, so a dialog never holds up another
/// change. A denial keeps the switch on: the page says how to allow it. Blocks while macOS
/// answers, so it never runs on the main thread.
pub fn apply_notifications(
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

/// Saves the notification choices (the Notifications page), off the main thread: the save
/// waits for the disk and turning them on waits for the answer of macOS.
#[tauri::command]
pub async fn set_notifications(
    state: State<'_, ConfigState>,
    deliver: State<'_, Arc<dyn Deliver>>,
    choices: NotificationChoices,
) -> Result<NotificationsAnswer, String> {
    let state = state.inner().clone();
    let deliver = deliver.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        apply_notifications(&state, deliver.as_ref(), choices)
    })
    .await
    .map_err(|e| e.to_string())?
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
pub async fn start_processes(
    config: State<'_, ConfigState>,
    processes: State<'_, Arc<Processes>>,
    jobs: State<'_, ImportJobs>,
) -> Result<ProcessStates, String> {
    let _server = jobs.use_server()?;
    let config = config.reader();
    let processes = processes.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        processes.start_with(|| config.current());
        processes.states()
    })
    .await
    .map_err(|e| e.to_string())
}

/// Stops both children (Stop on the Server page), off the main thread.
#[tauri::command]
pub async fn stop_processes(processes: State<'_, Arc<Processes>>) -> Result<ProcessStates, String> {
    let processes = processes.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        processes.stop_all();
        processes.states()
    })
    .await
    .map_err(|e| e.to_string())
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
#[allow(clippy::too_many_arguments)]
pub async fn log_in(
    config: State<'_, ConfigState>,
    processes: State<'_, Arc<Processes>>,
    poller: State<'_, Poller>,
    gate: State<'_, Arc<LoginGate>>,
    library: State<'_, Library>,
    jobs: State<'_, ImportJobs>,
    hand: State<'_, HandJobs>,
    email: String,
    password: String,
) -> Result<ConfigAnswer, String> {
    let server = jobs.use_server()?;
    let state = config.inner().clone();
    let gate = gate.inner().clone();
    let library = library.inner().clone();
    let serve_info = processes.serve_info();
    let password = Password::new(password);
    let hand = hand.inner().clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        let saved = log_in_to(
            &gate,
            &state,
            &serve_info,
            &KeychainStore::new(),
            &library,
            &email,
            &password,
        )
        .map_err(|e| e.to_string());
        hand.follow_account();
        saved
    })
    .await
    .map_err(|e| e.to_string())??;
    relaunch_pipeline(config.inner(), processes.inner(), server);
    poller.poll_now();
    Ok(saved)
}

/// [`pause_ocr_with`] in the app, for the menu bar: then the status polls again.
pub fn pause_ocr(app: &AppHandle, choice: PauseChoice) -> Result<(), String> {
    let processes = app.state::<Arc<Processes>>();
    pause_ocr_with(
        app.state::<ConfigState>().inner(),
        processes.inner(),
        &app.state::<ImportJobs>().server_use(),
        choice,
        processes.now_ms(),
    )?;
    pause_changed(app);
    Ok(())
}

/// [`resume_ocr_with`] in the app, for the command and the menu bar.
pub fn resume_ocr(app: &AppHandle) -> Result<(), String> {
    resume_ocr_with(
        app.state::<ConfigState>().inner(),
        app.state::<Arc<Processes>>().inner(),
        &app.state::<ImportJobs>().server_use(),
    )?;
    pause_changed(app);
    Ok(())
}

/// [`PauseWatch::tick`] in the app, on each tick of the pause watch: an ended pause shows in
/// the tray menu and the status at once.
pub fn end_expired_pause(app: &AppHandle, watch: &mut PauseWatch) {
    let processes = app.state::<Arc<Processes>>();
    let tick = watch.tick(
        app.state::<ConfigState>().inner(),
        processes.inner(),
        &app.state::<ImportJobs>().server_use(),
        processes.now_ms(),
    );
    match tick {
        PauseTick::Holds => {}
        PauseTick::Ended => pause_changed(app),
        PauseTick::EndedNotSaved(why) => {
            eprintln!("notedown: the ended OCR pause was not cleared: {why}");
            pause_changed(app);
        }
    }
}

/// After a pause, its end or a resume: the tray menu and the status show it at once.
fn pause_changed(app: &AppHandle) {
    crate::tray::set_menu(app);
    if let Some(poller) = app.try_state::<Poller>() {
        poller.poll_now();
    }
}

/// Ends the OCR pause (Settings > OCR); the menu bar calls [`resume_ocr`] itself, the panel
/// has [`panel_ocr_resume`].
#[tauri::command]
pub async fn ocr_resume(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || resume_ocr(&app))
        .await
        .map_err(|e| e.to_string())?
}

/// What the pause controls ask of the app: show the Pause OCR menu, pause, resume. The app's
/// side is [`AppPause`]; the tests use a fake.
pub trait OcrPauseControl {
    /// Pops up `items` at `at` (logical points of the window), or at the pointer.
    fn popup(&self, items: &[TrayEntry], at: Option<(f64, f64)>) -> Result<(), String>;
    fn pause(&self, choice: PauseChoice) -> Result<(), String>;
    fn resume(&self) -> Result<(), String>;
}

/// The app's pause control: [`pause_ocr`] and [`resume_ocr`], and the native menu over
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
        pause_ocr(self.app, choice)
    }

    fn resume(&self) -> Result<(), String> {
        resume_ocr(self.app)
    }
}

/// Shows the Pause OCR menu at `x`, `y` (CSS pixels of the window: under the pressed button),
/// with the tray's Pause OCR items. A point off the window is moved onto it; one that is not a
/// number shows the menu at the pointer.
pub fn panel_pause_menu_with(control: &impl OcrPauseControl, x: f64, y: f64) -> Result<(), String> {
    let at = (x.is_finite() && y.is_finite()).then(|| (x.max(0.0), y.max(0.0)));
    control.popup(&menu_model::pause_items(), at)
}

/// The pick of menu item `id`: pauses for its choice, `None` when `id` is no pause item. The
/// tray's submenu and the panel's menu both end here (`tray::on_menu_event`).
pub fn pause_pick_with(control: &impl OcrPauseControl, id: &str) -> Option<Result<(), String>> {
    menu_model::pause_choice(id).map(|choice| control.pause(choice))
}

/// Resume OCR Now in the panel.
pub fn panel_ocr_resume_with(control: &impl OcrPauseControl) -> Result<(), String> {
    control.resume()
}

/// The panel opens the Pause OCR menu ([`panel_pause_menu_with`]). A pick goes through the
/// menu bar's handler to [`pause_ocr`]: the tray menu, the status and Settings show it at once.
/// On the main thread, as every native menu.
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
pub async fn has_login(config: State<'_, ConfigState>) -> Result<bool, String> {
    let config = config.current();
    tauri::async_runtime::spawn_blocking(move || login::has_login(&KeychainStore::new(), &config))
        .await
        .map_err(|e| e.to_string())?
}

/// Log out: deletes the token from the Keychain, forgets the account, stops the library and
/// asks the server to revoke the token (without waiting for it), off the main thread (where
/// it may wait for a running login), then polls again.
#[tauri::command]
pub async fn log_out(
    config: State<'_, ConfigState>,
    processes: State<'_, Arc<Processes>>,
    poller: State<'_, Poller>,
    gate: State<'_, Arc<LoginGate>>,
    library: State<'_, Library>,
    jobs: State<'_, ImportJobs>,
    hand: State<'_, HandJobs>,
) -> Result<AppConfig, String> {
    let server = jobs.use_server()?;
    let state = config.inner().clone();
    let gate = gate.inner().clone();
    let library = library.inner().clone();
    let serve_info = processes.serve_info();
    let hand = hand.inner().clone();
    let after = tauri::async_runtime::spawn_blocking(move || {
        let after = log_out_of(&gate, &KeychainStore::new(), &state, &library, &serve_info);
        hand.follow_account();
        after
    })
    .await
    .map_err(|e| e.to_string())??;
    relaunch_pipeline(config.inner(), processes.inner(), server);
    poller.poll_now();
    Ok(after)
}

/// Polls the server and the pipeline now (Check again on the Setup page). The new status
/// comes as an event.
#[tauri::command]
pub async fn recheck(poller: State<'_, Poller>) -> Result<(), String> {
    let poller = poller.inner().clone();
    tauri::async_runtime::spawn_blocking(move || poller.poll_now())
        .await
        .map_err(|e| e.to_string())
}

/// Makes an account on this Mac's server (Local mode only) with the sidecar, then logs in with
/// it as Log in does, off the main thread. The password goes to the sidecar over stdin only.
/// When the account was made but the login failed, the error says to log in with it.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn create_account(
    config: State<'_, ConfigState>,
    processes: State<'_, Arc<Processes>>,
    poller: State<'_, Poller>,
    gate: State<'_, Arc<LoginGate>>,
    library: State<'_, Library>,
    sidecar: State<'_, Sidecar>,
    jobs: State<'_, ImportJobs>,
    hand: State<'_, HandJobs>,
    slug: String,
    email: String,
    password: String,
) -> Result<ConfigAnswer, String> {
    let server = jobs.use_server()?;
    let state = config.inner().clone();
    let gate = gate.inner().clone();
    let library = library.inner().clone();
    let spawn = sidecar.0.clone();
    let serve_info = processes.serve_info();
    let password = Password::new(password);
    let hand = hand.inner().clone();
    let answer = tauri::async_runtime::spawn_blocking(move || {
        let answer = setup::create_and_log_in(
            &spawn,
            &gate,
            &state,
            &serve_info,
            &KeychainStore::new(),
            &library,
            &slug,
            &email,
            &password,
        );
        hand.follow_account();
        answer
    })
    .await
    .map_err(|e| e.to_string())?;
    // Also after a failed login: the server has the account now.
    relaunch_pipeline(config.inner(), processes.inner(), server);
    poller.poll_now();
    answer
}

/// Connects this Mac's pipeline to the server on another machine (Remote mode only) with the
/// config's address, folder and e-mail, off the main thread; then the pipeline starts and the
/// status polls again. The password goes to the sidecar over stdin only.
#[tauri::command]
pub async fn connect_pipeline(
    config: State<'_, ConfigState>,
    processes: State<'_, Arc<Processes>>,
    poller: State<'_, Poller>,
    sidecar: State<'_, Sidecar>,
    jobs: State<'_, ImportJobs>,
    password: String,
) -> Result<ConfigAnswer, String> {
    let server = jobs.use_server()?;
    let current = config.current();
    let spawn = sidecar.0.clone();
    let password = Password::new(password);
    tauri::async_runtime::spawn_blocking(move || {
        setup::connect_configured(&spawn, &current, &password)
    })
    .await
    .map_err(|e| e.to_string())??;
    relaunch_pipeline(config.inner(), processes.inner(), server);
    poller.poll_now();
    Ok(ConfigAnswer {
        config: config.current(),
        keychain: None,
    })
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
    let dirs = setup::setup_folders(&config.current());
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
    config: State<'_, ConfigState>,
    processes: State<'_, Arc<Processes>>,
    jobs: State<'_, ImportJobs>,
    dir: PathBuf,
) -> Result<Option<String>, String> {
    let server = jobs.use_server()?;
    let state = config.inner().clone();
    let saved = tauri::async_runtime::spawn_blocking(move || state.set_markdown_dir(dir))
        .await
        .map_err(|e| e.to_string())??;
    relaunch_pipeline(config.inner(), processes.inner(), server);
    Ok(saved.markdown_dir().map(|dir| dir.display().to_string()))
}

/// Sets the model idle time of the pipeline (Free memory after on the OCR page) and answers the
/// config. When the pipeline's arguments changed, the pipeline starts again with them on a
/// thread of its own after the answer; the server runs on.
#[tauri::command]
pub async fn set_model_idle(
    config: State<'_, ConfigState>,
    processes: State<'_, Arc<Processes>>,
    jobs: State<'_, ImportJobs>,
    minutes: u32,
) -> Result<AppConfig, String> {
    let server = jobs.use_server()?;
    let state = config.inner().clone();
    let saved = tauri::async_runtime::spawn_blocking(move || state.set_model_idle(minutes))
        .await
        .map_err(|e| e.to_string())??;
    relaunch_pipeline(config.inner(), processes.inner(), server);
    Ok(saved)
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

/// A listing the library window shows: a folder, or only its folders (the tree).
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownListing {
    pub path: String,
    #[serde(default)]
    pub folders_only: bool,
}

/// The listings the library window shows now, and whether it shows the recycle bin. The
/// library keeps and follows only these, and lists only these again after a gap or a long
/// pause; while the bin is shown it follows the events even without a listing, so a delete
/// from elsewhere sends `recycle`. Async, so it never waits on the main thread.
#[tauri::command]
pub async fn library_shown(
    library: State<'_, Library>,
    listings: Vec<ShownListing>,
    bin_shown: bool,
) -> Result<(), String> {
    let keys: Vec<Key> = listings
        .iter()
        .map(|l| Key::new(&l.path, l.folders_only))
        .collect();
    // The bin first: a step between the two calls never sees neither.
    library.set_bin_shown(bin_shown);
    library.set_shown(&keys);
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
/// files?", and with `packages` (true: go into them, false: leave them out) after the package
/// question.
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

/// The most files a name search answers.
pub const FIND_LIMIT: usize = 200;

/// The files below the folder `under` (the whole library without it) whose name holds `text`,
/// at most [`FIND_LIMIT`], and whether there were more. Off the main thread.
#[tauri::command]
pub async fn library_find(
    library: State<'_, Library>,
    text: String,
    under: Option<String>,
) -> Result<Found, String> {
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        library
            .find(&text, under.as_deref().unwrap_or(""), FIND_LIMIT)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The notes whose text holds `query`, one per note at its first block, by the bundled
/// sidecar. With `under`, only the notes at or below that folder. A query of fewer than two
/// characters or without a letter or digit gives nothing and runs no sidecar. Off the main
/// thread.
#[tauri::command]
pub async fn notes_search(
    notes: State<'_, Notes>,
    config: State<'_, ConfigState>,
    sidecar: State<'_, Sidecar>,
    searches: State<'_, Arc<search::Searches>>,
    query: String,
    under: Option<String>,
) -> Result<Vec<ContentHit>, String> {
    let notes = notes.inner().clone();
    let config = config.current();
    let spawn = sidecar.0.clone();
    let searches = searches.inner().clone();
    let mine = searches.begin();
    tauri::async_runtime::spawn_blocking(move || {
        let wanted = || searches.is_current(mine);
        search::notes_search(&spawn, &config, &notes, &query, under.as_deref(), &wanted)
    })
    .await
    .map_err(|e| e.to_string())?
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
        crate::save_markdown::save(&app, &path, crate::save_markdown::SaveFrom::Review)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match saved {
        Ok(file) => file.map(|f| f.to_string_lossy().into_owned()),
        Err(error) => {
            crate::save_markdown::show_error(&shown, &error);
            None
        }
    }
}

/// The review shows the note at `path` (`None` when it closed), which can be saved when
/// `can_save`: the File menu's "Save Markdown..." follows.
#[tauri::command]
pub fn review_shown(app: tauri::AppHandle, path: Option<String>, can_save: bool) {
    crate::save_markdown::review_shown(&app, path, can_save);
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
#[derive(Debug, Clone, Serialize)]
pub struct ProcessLogs {
    pub server: Vec<String>,
    pub pipeline: Vec<String>,
}

#[tauri::command]
pub fn process_logs(processes: State<'_, Arc<Processes>>) -> ProcessLogs {
    ProcessLogs {
        server: last_lines(processes.server().log(), LOG_SHOWN),
        pipeline: last_lines(processes.pipeline().log(), LOG_SHOWN),
    }
}

/// What the MCP config of an agent names: the sidecar and the data folder.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpInfo {
    pub sidecar: String,
    pub data_dir: String,
}

#[tauri::command]
pub fn mcp_info(config: State<'_, ConfigState>) -> Result<McpInfo, String> {
    let sidecar = crate::process::sidecar_path().map_err(|e| e.to_string())?;
    Ok(McpInfo {
        sidecar: sidecar.display().to_string(),
        data_dir: config.current().data_dir.display().to_string(),
    })
}

/// Opens one of the About links, the setup's links, FlatCraft's website or a model's page on
/// Hugging Face (the licences of the OCR page) in the browser. No other address opens.
#[tauri::command]
pub async fn open_link(model: State<'_, ModelControl>, url: String) -> Result<(), String> {
    if !allowed_link(&url, &model.model_pages()) {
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
    let saved = tauri::async_runtime::spawn_blocking(move || crate::hand::export(&app))
        .await
        .map_err(|e| e.to_string())??;
    Ok(saved.map(|path| path.display().to_string()))
}

/// What the import commands refuse without a backup folder in the setup record.
pub const NO_BACKUP_DIR: &str = "Choose the backup folder first.";
/// What the app data commands refuse without a `.snbak` file (and without the empty choice).
pub const NO_SNBAK: &str = "Choose the .snbak file first.";

/// Backs the Supernote at `url` up into `dir` (Make a backup, or Resume with `resume`). The
/// folder is checked first; progress and the end come as events. Off the main thread: the
/// check reads the folder.
#[tauri::command]
pub async fn backup_start(
    jobs: State<'_, ImportJobs>,
    url: String,
    dir: PathBuf,
    resume: bool,
) -> Result<(), String> {
    let jobs = jobs.inner().clone();
    let dir = expand_home(&dir)?;
    tauri::async_runtime::spawn_blocking(move || jobs.backup(&url, &dir, resume))
        .await
        .map_err(|e| e.to_string())?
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

/// The backup folder of the setup record.
fn backup_dir(config: &ConfigState) -> Result<PathBuf, String> {
    config
        .current()
        .setup
        .backup_dir
        .ok_or_else(|| NO_BACKUP_DIR.to_owned())
}

/// The `.snbak` of the setup record, or none for the empty choice.
fn snbak(config: &ConfigState, empty: bool) -> Result<Option<PathBuf>, String> {
    if empty {
        return Ok(None);
    }
    config
        .current()
        .setup
        .snbak
        .map(Some)
        .ok_or_else(|| NO_SNBAK.to_owned())
}

/// Checks the import of the backup folder of the setup record (`cloud import --dry-run`).
#[tauri::command]
pub async fn import_dry_run(
    config: State<'_, ConfigState>,
    jobs: State<'_, ImportJobs>,
    replace: bool,
    allow_empty: bool,
) -> Result<(), String> {
    let dir = backup_dir(&config)?;
    let jobs = jobs.inner().clone();
    tauri::async_runtime::spawn_blocking(move || jobs.import_dry_run(&dir, replace, allow_empty))
        .await
        .map_err(|e| e.to_string())?
}

/// Imports the backup folder of the setup record, with the app's server stopped. Off the main
/// thread: the stop can take the children's grace. A backup older than 24 hours, or not newer
/// than the last device sync (the status or the device files on disk), is refused (design note 12; the Setup page
/// checks it too).
#[tauri::command]
pub async fn import_run(
    config: State<'_, ConfigState>,
    jobs: State<'_, ImportJobs>,
    poller: State<'_, Poller>,
    replace: bool,
    allow_empty: bool,
) -> Result<(), String> {
    let dir = backup_dir(&config)?;
    let jobs = jobs.inner().clone();
    let from_status = poller.status().device.last_sync_ms;
    let current = config.current();
    tauri::async_runtime::spawn_blocking(move || {
        // The status knows no sync while the server is not running: the disk is read too.
        let last_sync_ms = import_job::last_device_sync(&current, from_status);
        import_job::backup_fresh(&dir, import_job::now_ms(), last_sync_ms)?;
        jobs.import(&dir, replace, allow_empty)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Checks the import of the app data: the `.snbak` of the setup record, or none with `empty`.
#[tauri::command]
pub async fn app_data_dry_run(
    config: State<'_, ConfigState>,
    jobs: State<'_, ImportJobs>,
    empty: bool,
    replace: bool,
) -> Result<(), String> {
    let snbak = snbak(&config, empty)?;
    let jobs = jobs.inner().clone();
    tauri::async_runtime::spawn_blocking(move || jobs.app_data_dry_run(snbak.as_deref(), replace))
        .await
        .map_err(|e| e.to_string())?
}

/// Imports the app data, with the app's server stopped.
#[tauri::command]
pub async fn app_data_run(
    config: State<'_, ConfigState>,
    jobs: State<'_, ImportJobs>,
    empty: bool,
    replace: bool,
) -> Result<(), String> {
    let snbak = snbak(&config, empty)?;
    let jobs = jobs.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        // A .snbak older than 24 hours is refused (design note 12; the Setup page checks it too).
        if let Some(path) = snbak.as_deref() {
            import_job::snbak_fresh(path, import_job::now_ms())?;
        }
        jobs.app_data(snbak.as_deref(), replace)
    })
    .await
    .map_err(|e| e.to_string())?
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
    use crate::notify::deliver::FakeDeliver;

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

    fn choices(enabled: bool) -> NotificationChoices {
        NotificationChoices {
            enabled,
            ..NotificationChoices::default()
        }
    }

    #[test]
    fn turning_notifications_on_asks_and_a_denial_keeps_them_on() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        let deliver = FakeDeliver::new(Authorization::Unknown, Authorization::Denied);
        let answer = apply_notifications(&state, &deliver, choices(true)).unwrap();
        assert!(answer.config.notifications.enabled);
        assert_eq!(answer.authorization, Authorization::Denied);
        assert_eq!(deliver.requests(), 1);
        assert_eq!(config::load(dir.path()).notifications, choices(true));
        let json = serde_json::to_value(&answer).unwrap();
        assert_eq!(json["authorization"], "denied");
        assert_eq!(json["config"]["notifications"]["enabled"], true);
    }

    #[test]
    fn only_a_change_from_off_to_on_asks() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        let deliver = FakeDeliver::new(Authorization::Allowed, Authorization::Allowed);
        // Off to off with one choice changed.
        let off = NotificationChoices {
            sync: false,
            ..choices(false)
        };
        let answer = apply_notifications(&state, &deliver, off).unwrap();
        assert_eq!(answer.config.notifications, off);
        assert_eq!(answer.authorization, Authorization::Allowed);
        assert_eq!(deliver.requests(), 0);
        // Off to on asks once.
        apply_notifications(&state, &deliver, choices(true)).unwrap();
        assert_eq!(deliver.requests(), 1);
        // On to on with one choice changed, then on to off: no question.
        let on = NotificationChoices {
            agent: false,
            ..choices(true)
        };
        let answer = apply_notifications(&state, &deliver, on).unwrap();
        assert_eq!(answer.config.notifications, on);
        apply_notifications(&state, &deliver, choices(false)).unwrap();
        assert_eq!(deliver.requests(), 1);
        assert_eq!(state.current().notifications, choices(false));
    }

    #[test]
    fn notifications_not_saved_do_not_ask() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load_with(
            dir.path().to_owned(),
            Arc::new(|_: &Path, _: &AppConfig| Err(std::io::Error::other("disk full"))),
        );
        let deliver = FakeDeliver::new(Authorization::Unknown, Authorization::Allowed);
        assert!(apply_notifications(&state, &deliver, choices(true)).is_err());
        assert_eq!(deliver.requests(), 0);
        assert!(!state.current().notifications.enabled);
    }

    #[test]
    fn the_log_shows_its_last_lines() {
        let lines: Vec<String> = (0..50).map(|i| i.to_string()).collect();
        let last = last_lines(lines, 3);
        assert_eq!(last, vec!["47", "48", "49"]);
        assert_eq!(last_lines(vec!["a".into()], 3), vec!["a"]);
    }

    // The next three read this file as text: the commands cannot run without the app.

    #[test]
    fn the_commands_that_touch_the_server_hold_the_guard() {
        // Each command that starts the children or changes the login holds the guard.
        let source = include_str!("commands.rs");
        for command in [
            "start_processes",
            "set_mode",
            "log_in",
            "log_out",
            "create_account",
            "connect_pipeline",
            "set_markdown_dir",
        ] {
            let start = source
                .find(&format!("pub async fn {command}("))
                .unwrap_or_else(|| panic!("no command {command}"));
            let body = &source[start..];
            let body = &body[..body.find("\n}\n").unwrap()];
            // Bound to a name: `let _ =` would drop the guard at once.
            assert!(
                body.contains("let _server = jobs.use_server()?;")
                    || body.contains("let server = jobs.use_server()?;"),
                "{command} has no guard"
            );
            assert!(
                !body.contains("let _ = jobs.use_server()"),
                "{command} drops its guard at once"
            );
        }
    }

    #[test]
    fn the_import_command_reads_the_last_sync_from_the_disk() {
        // The command uses `last_device_sync`.
        let source = include_str!("commands.rs");
        let start = source.find("pub async fn import_run(").unwrap();
        let body = &source[start..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(body.contains("import_job::last_device_sync("), "{body}");
    }

    #[test]
    fn set_mode_places_and_restarts_off_the_calling_thread() {
        // set_place blocks for the restart of the children: it runs on a blocking thread.
        let source = include_str!("commands.rs");
        let start = source.find("pub async fn set_mode(").unwrap();
        let body = &source[start..];
        let body = &body[..body.find("\n}\n").unwrap()];
        let blocking = body.find("spawn_blocking(").expect("no blocking thread");
        let placing = body.find("set_place(").expect("no set_place");
        assert!(blocking < placing, "{body}");
    }

    mod panel_pause {
        use super::*;
        use crate::menu_model::{self, TrayEntry};
        use std::cell::RefCell;

        /// One popup: its items and where it showed.
        type Popup = (Vec<TrayEntry>, Option<(f64, f64)>);

        /// Records what the panel's commands asked of the app.
        #[derive(Default)]
        struct FakeControl {
            calls: RefCell<Vec<String>>,
            popups: RefCell<Vec<Popup>>,
        }

        impl OcrPauseControl for FakeControl {
            fn popup(&self, items: &[TrayEntry], at: Option<(f64, f64)>) -> Result<(), String> {
                self.calls.borrow_mut().push("popup".into());
                self.popups.borrow_mut().push((items.to_vec(), at));
                Ok(())
            }
            fn pause(&self, choice: PauseChoice) -> Result<(), String> {
                self.calls.borrow_mut().push(format!("pause {choice:?}"));
                Ok(())
            }
            fn resume(&self) -> Result<(), String> {
                self.calls.borrow_mut().push("resume".into());
                Ok(())
            }
        }

        fn ids(items: &[TrayEntry]) -> Vec<String> {
            items
                .iter()
                .filter_map(|e| match e {
                    TrayEntry::Item { id, .. } => Some(id.clone()),
                    _ => None,
                })
                .collect()
        }

        #[test]
        fn the_menu_pops_up_the_tray_items_under_the_button() {
            let fake = FakeControl::default();
            panel_pause_menu_with(&fake, 12.0, 40.5).unwrap();
            // Off the window or not a number: clamped, or at the pointer.
            panel_pause_menu_with(&fake, -3.0, 8.0).unwrap();
            panel_pause_menu_with(&fake, f64::NAN, 8.0).unwrap();
            panel_pause_menu_with(&fake, 8.0, f64::INFINITY).unwrap();
            let popups = fake.popups.borrow();
            let at: Vec<_> = popups.iter().map(|(_, at)| *at).collect();
            assert_eq!(at, [Some((12.0, 40.5)), Some((0.0, 8.0)), None, None]);
            for (items, _) in popups.iter() {
                assert_eq!(*items, menu_model::pause_items());
            }
            assert_eq!(*fake.calls.borrow(), ["popup"; 4]);
        }

        #[test]
        fn a_pick_in_the_menu_pauses_for_its_choice() {
            // Every item the panel's menu shows pauses with its choice through the control,
            // whose app side is commands::pause_ocr.
            let fake = FakeControl::default();
            panel_pause_menu_with(&fake, 0.0, 0.0).unwrap();
            let shown = fake.popups.borrow()[0].0.clone();
            for id in ids(&shown) {
                assert_eq!(pause_pick_with(&fake, &id), Some(Ok(())), "{id}");
            }
            assert_eq!(
                fake.calls.borrow()[1..],
                [
                    "pause OneMinute",
                    "pause FiveMinutes",
                    "pause OneHour",
                    "pause UntilResumed"
                ]
            );
            // Other ids are no pause.
            assert_eq!(pause_pick_with(&fake, menu_model::RESUME_OCR_ID), None);
            assert_eq!(pause_pick_with(&fake, menu_model::QUIT_ID), None);
            assert_eq!(fake.calls.borrow().len(), 5);
        }

        #[test]
        fn resume_ocr_now_resumes_through_the_control() {
            let fake = FakeControl::default();
            panel_ocr_resume_with(&fake).unwrap();
            assert_eq!(*fake.calls.borrow(), ["resume"]);
        }
    }
}
