//! The Notedown menu bar app.

pub mod commands;
pub mod config;
pub mod hand;
pub mod import_job;
pub mod library;
pub mod links;
pub mod login;
pub mod menu_model;
pub mod menus;
pub mod model;
pub mod notes;
pub mod notify;
pub mod page_image;
pub mod pause;
pub mod pause_control;
pub mod pidfile;
pub mod place;
pub mod poller;
pub mod probe;
pub mod process;
pub mod processes;
pub mod quit;
pub mod rest;
pub mod review;
pub mod save_markdown;
pub mod save_ui;
pub mod search;
pub mod serve_info;
pub mod setup;
pub mod state;
pub mod status;
pub mod supervisor;
#[cfg(test)]
mod test_procs;
pub mod token;
pub mod transfer;
pub mod tray;
pub mod update;
pub mod windows;

use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use tauri::{AppHandle, Emitter, Manager, RunEvent};

use hand::{HandEvent, HandJobs};
use import_job::{AppHost as ImportHost, ImportJobs, JobEvent};
use library::{LIBRARY_EVENT, Library, LibraryEvent};
use menu_model::{TrayIconKind, tray_icon_for};
use model::{ModelControl, ModelEvent};
use notes::{NOTES_EVENT, NOTES_EVERY, Notes, NotesChanged};
#[cfg(target_os = "macos")]
use notify::deliver::Deliver;
use notify::notifier::StopNotifier;
#[cfg(target_os = "macos")]
use notify::notifier::{self, Notifier, Reads};
use poller::{Inputs, Poller, RealSources, TICK_EVERY};
use process::ChildKind;
use processes::{Options, Processes, REPROBE_EVERY};
use quit::{ExitDecision, QuitFlow};
use status::Status;
use supervisor::ChildState;
use token::KeychainStore;
use update::{Checked, Round, UpdateInfo, UpdateState, Updates};
use windows::{Opening, Shown, WindowKind};

/// The updater's state, with the plugin's update handle.
pub type AppUpdates = Updates<tauri_plugin_updater::Update>;

/// The bundle identifier of the app, as `tauri.conf.json` names it. The app's config, data and
/// Keychain entries are filed under it.
pub fn identifier() -> &'static str {
    "io.github.jordiboehme.notedown"
}

/// The event that reports a new state of a child: `{ kind: "server" | "pipeline", state }`.
pub const PROCESS_STATE_EVENT: &str = "process-state";

/// How long a stopped model download may take to end before SIGKILL. A download has nothing
/// to save: its part file is kept as it is.
const MODEL_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// The event that carries a new [`Status`].
pub const STATUS_EVENT: &str = "status";

#[derive(Clone, serde::Serialize)]
struct ProcessStateEvent {
    kind: &'static str,
    state: ChildState,
}

pub fn run() {
    let app = tauri::Builder::default()
        // First: a second launch hands over to the running app and ends inside this plugin,
        // before `setup` could reclaim the running app's children as its own.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            windows::show_panel(app);
        }))
        // "Start at login" on the General page. Only Rust calls it (get_autostart,
        // set_autostart); no window has its permissions. It is off until the user turns it on.
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .macos_launcher(tauri_plugin_autostart::MacosLauncher::LaunchAgent)
                .build(),
        )
        // The folder picker of the Markdown folder; only the settings window may open it.
        .plugin(tauri_plugin_dialog::init())
        // The self-updater (update.rs). Only Rust calls it; no window has its permissions.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .menu(tray::app_menu)
        .on_menu_event(|app, event| tray::on_menu_event(app, event.id().as_ref()))
        .on_window_event(windows::on_window_event)
        .manage(Shown::default())
        .manage(menus::MenuTargetState::default())
        .manage(save_markdown::SaveTarget::default())
        .manage(save_ui::SaveMenuItem::default())
        .manage(Arc::new(QuitFlow::new()))
        .manage(Arc::new(login::LoginGate::default()))
        .setup(|app| {
            // A menu bar app: no Dock icon until a library or settings window shows. The
            // Info.plist says so too (LSUIElement), so the bundle never shows one at launch.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            tray::build(app.handle())?;
            app.manage(windows::PollerVisibility::start(app.handle()));
            // The notification center's delegate, on every start and whatever the choices
            // say: a click on a notice of an earlier run reaches it too. Kept for the app's
            // life (the center holds it weakly); its clicks wait in the channel until the
            // end of the setup.
            #[cfg(target_os = "macos")]
            let clicks = {
                let (tx, rx) = mpsc::channel::<notify::Target>();
                let deliver: Arc<dyn Deliver> = Arc::new(notify::macos::MacDeliver::start(tx));
                app.manage(deliver);
                rx
            };
            let config_dir = app.path().app_config_dir()?;
            let config = state::ConfigState::load(config_dir.clone());
            // Before the pipeline first starts with `--markdown-dir`: an account without a
            // Markdown folder in the app keeps the one the pipeline was set up with.
            if let Err(why) = config.seed_markdown_dir() {
                eprintln!("notedown: the Markdown folder was not kept: {why}");
            }
            let reader = config.reader();
            let library_reader = config.reader();
            // What the notifications remember; the poller writes the count of each device sync.
            let notify = Arc::new(notify::store::NotifyStore::load(&config_dir));
            app.manage(notify.clone());
            let notes = notes_for(app.handle().clone(), config.reader(), config_dir);
            notes.start_scanning(NOTES_EVERY);
            let library_notes = notes.clone();
            app.manage(notes);
            app.manage(config);
            let sidecar = process::sidecar_path()?;
            let sidecar_spawn = process::spawn_program(sidecar.clone());
            let processes = Arc::new(Processes::new(Options {
                spawn: sidecar_spawn.clone(),
                clock: supervisor::system_clock(),
                sidecar,
                run_dir: app.path().app_data_dir()?.join("run"),
                parent: std::process::id(),
                server_grace: ChildKind::Server.grace(),
                pipeline_grace: ChildKind::Pipeline.grace(),
            }));
            app.manage(model_control(app.handle().clone(), sidecar_spawn.clone()));
            app.manage(hand_jobs(app.handle().clone(), sidecar_spawn.clone()));
            app.manage(setup::Sidecar(sidecar_spawn.clone()));
            app.manage(Arc::new(search::Searches::default()));
            let poller = status_poller(sidecar_spawn.clone(), reader, processes.clone(), notify);
            let marking = app.state::<state::ConfigState>().inner().clone();
            let told = app.handle().clone();
            poller.on_sync_mark(move |mark| match marking.take_sync_mark(mark) {
                Ok(true) => {
                    let _ = told.emit(setup::SETUP_RECORD_EVENT, ());
                }
                Ok(false) => {}
                Err(why) => eprintln!("notedown: the import mark was not saved: {why}"),
            });
            let checking = app.state::<state::ConfigState>().inner().clone();
            let told = app.handle().clone();
            poller.on_sync_checked(move |key, check| {
                match checking.set_sync_checked(&key, check) {
                    Ok(true) => {
                        let _ = told.emit(setup::SETUP_RECORD_EVENT, ());
                    }
                    Ok(false) => {}
                    Err(why) => eprintln!("notedown: the first sync check was not saved: {why}"),
                }
            });
            app.manage(import_jobs(
                app.handle().clone(),
                sidecar_spawn.clone(),
                ImportHost {
                    config: app.state::<state::ConfigState>().inner().clone(),
                    processes: processes.clone(),
                    poller: poller.clone(),
                },
            ));
            let library = library_for(
                app.handle().clone(),
                library_reader,
                processes.clone(),
                library_notes,
            );
            // The review renders pages with the sidecar into the app cache. It holds the
            // library and the notes index; neither holds it.
            // The files of the shares of the last run (page_image.rs): none runs now.
            page_image::clear_shares(&app.path().app_cache_dir()?);
            app.manage(review::Review::new(
                library.clone(),
                app.state::<Notes>().inner().clone(),
                sidecar_spawn.clone(),
                app.path().app_cache_dir()?,
                rest::monotonic_clock(),
                review::CACHE_LIMIT,
            ));
            let rebind = library_worker(library.clone());
            library.start_following(library::FOLLOW_EVERY);
            app.manage(library);
            let serve_rebind = rebind.clone();
            processes.on_serve_info(move || {
                let _ = serve_rebind.send(());
            });
            report_states(
                app.handle().clone(),
                &processes,
                poller.clone(),
                rebind.clone(),
            );
            // The first binding reads the Keychain: on the library's own thread.
            let _ = rebind.send(());
            #[cfg(target_os = "macos")]
            notify_statuses(app.handle(), &poller);
            report_status(app.handle().clone(), &poller);
            app.manage(processes);
            app.manage(poller.clone());
            supervise(app.handle().clone());
            poll(poller);
            app.manage(updates_for(app.handle().clone()));
            check_updates(app.handle().clone());
            // The first start opens Settings at Setup, once. Last: showing a window tells the
            // poller, the library and the notes, which are all managed by now.
            // A config that cannot be saved still gets the setup (then at the next start too).
            let first = app
                .state::<state::ConfigState>()
                .take_first_start()
                .unwrap_or_else(|why| {
                    eprintln!("notedown: the first start was not saved: {why}");
                    true
                });
            if first
                && let Err(why) = windows::show_window(
                    app.handle(),
                    WindowKind::Settings,
                    Opening::Page("setup".into()),
                )
            {
                eprintln!("notedown: the setup did not open: {why}");
            }
            // Last: a click opens a window, which tells the poller, the library and the notes.
            #[cfg(target_os = "macos")]
            route_clicks(app.handle().clone(), clicks);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::set_mode,
            commands::set_start_view,
            commands::set_notifications,
            commands::notification_authorization,
            commands::start_processes,
            commands::stop_processes,
            commands::process_states,
            commands::get_status,
            commands::open_library,
            commands::open_settings,
            commands::quit_app,
            commands::request_quit,
            commands::log_in,
            commands::has_login,
            commands::log_out,
            commands::process_logs,
            commands::mcp_info,
            commands::open_link,
            commands::get_autostart,
            commands::set_autostart,
            commands::model_state,
            commands::model_pull,
            commands::model_pause,
            commands::model_remove,
            commands::model_licences,
            commands::model_clean_old,
            commands::hand_status,
            commands::hand_pull,
            commands::hand_look,
            commands::hand_learn,
            commands::hand_stop,
            commands::hand_answer,
            commands::hand_practice,
            commands::hand_write,
            commands::hand_swap,
            commands::hand_delete,
            commands::hand_export,
            commands::library_state,
            commands::library_list,
            commands::library_entry,
            commands::library_recycle,
            commands::library_shown,
            commands::library_new_folder,
            commands::library_rename,
            commands::library_move,
            commands::library_delete,
            commands::library_restore,
            commands::library_empty,
            commands::library_upload,
            commands::library_answer,
            commands::library_retry,
            commands::library_cancel,
            commands::library_cancel_drop,
            commands::library_download,
            commands::library_reveal,
            commands::library_find,
            commands::notes_new,
            commands::notes_all,
            commands::note_seen,
            commands::notes_seen_all,
            commands::notes_search,
            commands::library_menu,
            commands::note_save_markdown,
            commands::review_shown,
            commands::note_open,
            commands::note_page_image,
            commands::note_close,
            commands::note_page_drop,
            commands::markdown_dir,
            commands::set_markdown_dir,
            commands::show_markdown_dir,
            commands::set_model_idle,
            commands::recheck,
            commands::create_account,
            commands::connect_pipeline,
            commands::existing_details,
            commands::home_dir,
            commands::backup_start,
            commands::backup_pause,
            commands::backup_folder,
            commands::import_dry_run,
            commands::import_run,
            commands::app_data_dry_run,
            commands::app_data_run,
            commands::job_state,
            commands::set_setup_record,
            commands::snbak_time,
            commands::sync_state,
            commands::open_recycle_bin,
            commands::update_state,
            commands::check_for_update,
            commands::install_update_and_restart,
            commands::ocr_resume,
            commands::panel_pause_menu,
            commands::panel_ocr_resume
        ])
        .build(tauri::generate_context!())
        .expect("the Notedown app could not start");
    app.run(|app, event| match event {
        // Any exit request waits for the Quit flow; closing the last window (no code) never
        // quits a menu bar app. The restart after an update is let through (quit.rs).
        RunEvent::ExitRequested { code, api, .. } => {
            match app.state::<Arc<QuitFlow>>().on_exit_request(code) {
                ExitDecision::Allow => {}
                ExitDecision::Prevent => api.prevent_exit(),
                ExitDecision::PreventAndQuit => {
                    api.prevent_exit();
                    quit_app(app);
                }
            }
        }
        // The last stop for a way out that skips the Quit flow (the Dock's native Quit,
        // logout). After the Quit flow it finds nothing left to stop.
        RunEvent::Exit => stop_for_good(app),
        _ => {}
    });
}

/// Quit: hides the windows, stops every child off the main thread, then ends the app.
/// [`request_quit`], the Quit of the panel's question and every exit request run this; a
/// second call while it runs does nothing.
pub fn quit_app(app: &AppHandle) {
    let flow = app.state::<Arc<QuitFlow>>().inner().clone();
    let stop_app = app.clone();
    let exit_app = app.clone();
    windows::hide_all(app);
    flow.quit_with(move || stop_for_good(&stop_app), move || exit_app.exit(0));
}

/// The restart after an installed update: hides the windows, stops every child off the main
/// thread like Quit, then starts the new version. Tauri's restart runs `RunEvent::Exit` and
/// the plugins' cleanup (the single-instance socket) before it starts the app again. Nothing
/// happens while the Quit flow runs: the app ends, and the next start is the new version.
pub fn restart_app(app: &AppHandle) {
    let flow = app.state::<Arc<QuitFlow>>().inner().clone();
    let stop_app = app.clone();
    let restart_app = app.clone();
    windows::hide_all(app);
    flow.restart_with(
        move || stop_for_good(&stop_app),
        // From this thread of the flow, Tauri asks the event loop to exit with the restart
        // code and waits for it.
        move || restart_app.restart(),
    );
}

/// The updater's state; every new state goes to the settings window.
fn updates_for(app: AppHandle) -> AppUpdates {
    Updates::new(Arc::new(move |state: &UpdateState| {
        let _ = app.emit_to(
            WindowKind::Settings.label(),
            update::UPDATE_STATE_EVENT,
            state.clone(),
        );
    }))
}

/// Opens the settings window on the About page, which shows the update and asks.
fn show_about(app: &AppHandle) {
    if let Err(why) = windows::show_window(app, WindowKind::Settings, Opening::Page("about".into()))
    {
        eprintln!("notedown: the About page did not open: {why}");
    }
}

/// Saves when the updater last got an answer.
fn save_update_check(app: &AppHandle, at_ms: u64) {
    if let Err(why) = app
        .state::<state::ConfigState>()
        .set_last_update_check(at_ms)
    {
        eprintln!("notedown: the time of the update check was not saved: {why}");
    }
}

/// Saves the version a found update was shown for.
fn save_update_shown(app: &AppHandle, version: &str) {
    if let Err(why) = app
        .state::<state::ConfigState>()
        .set_last_update_shown(version)
    {
        eprintln!("notedown: the update shown was not saved: {why}");
    }
}

/// Asks GitHub's `latest.json` (the endpoint of tauri.conf.json) whether a newer version is
/// there; the plugin compares the versions. It blocks: run it off the main thread and off the
/// async runtime.
fn check_github(app: &AppHandle) -> Checked<tauri_plugin_updater::Update> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|e| e.to_string())?;
    let found = tauri::async_runtime::block_on(updater.check()).map_err(|e| e.to_string())?;
    Ok(found.map(|update| {
        let info = UpdateInfo {
            version: update.version.clone(),
            notes: update.body.clone().filter(|notes| !notes.trim().is_empty()),
        };
        (info, update)
    }))
}

/// The automatic check: at start, then every hour it checks when 24 hours have passed since
/// the last answer. A found update opens Settings on About once per new version
/// ([`update::should_show`]); a failure is only logged.
fn check_updates(app: AppHandle) {
    std::thread::spawn(move || {
        let clock = supervisor::system_clock();
        loop {
            let last = app
                .state::<state::ConfigState>()
                .current()
                .last_update_check_ms;
            let round = update::auto_round(
                app.state::<AppUpdates>().inner(),
                last,
                clock(),
                |at| save_update_check(&app, at),
                || check_github(&app),
            );
            match round {
                Round::Checked(Ok(Some(found))) => {
                    let shown = app
                        .state::<state::ConfigState>()
                        .current()
                        .last_update_shown;
                    if update::should_show(&found.version, shown.as_deref()) {
                        save_update_shown(&app, &found.version);
                        show_about(&app);
                    }
                }
                Round::Checked(Err(why)) => eprintln!("notedown: the update check failed: {why}"),
                _ => {}
            }
            std::thread::sleep(update::WAKE_EVERY);
        }
    });
}

/// A check the user asked for (the tray item, the About page). It blocks: run it off the main
/// thread.
pub fn check_update_now(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    let answer = app.state::<AppUpdates>().check_now(|| check_github(app));
    if let Ok(found) = &answer {
        save_update_check(app, supervisor::system_clock()());
        // The user sees it now: the daily check does not open About for it again.
        if let Some(found) = found {
            save_update_shown(app, &found.version);
        }
    }
    answer
}

/// "Check for Updates..." in the tray: opens Settings on About, which shows the check and its
/// answer, and checks.
pub fn check_update_from_menu(app: &AppHandle) {
    show_about(app);
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(why) = check_update_now(&app) {
            eprintln!("notedown: the update check failed: {why}");
        }
    });
}

/// Downloads and installs the update found last, then restarts into it. A download or install
/// that fails leaves everything running and says why.
pub async fn install_update_and_restart(app: AppHandle) -> Result<(), String> {
    let updates = app.state::<AppUpdates>();
    let Some((_, found)) = updates.start_install() else {
        if updates.is_installing() {
            // A second click: the first install runs on.
            return Err("the update is being installed already".to_owned());
        }
        // The page showed an update that is no longer known: check again, so it shows the
        // answer (up to date, a found update or why the check failed).
        let checking = app.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || check_update_now(&checking)).await;
        return Err("there is no update to install".to_owned());
    };
    if let Err(why) = found.download_and_install(|_, _| {}, || {}).await {
        let reason = why.to_string();
        app.state::<AppUpdates>().install_failed(&reason);
        return Err(reason);
    }
    restart_app(&app);
    Ok(())
}

/// Quit as the user asks for it (the Quit items, Cmd+Q, the panel's Quit): while the app's own
/// server runs in Local mode, the panel opens and asks first; otherwise the app quits at once.
/// The decision reads the supervisors, so it runs off the main thread.
pub fn request_quit(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let ask = match (
            app.try_state::<state::ConfigState>(),
            app.try_state::<Arc<Processes>>(),
        ) {
            (Some(config), Some(processes)) => {
                quit::quit_needs_question(config.current().mode, &processes.states().server)
            }
            _ => false,
        };
        if ask {
            if !app.state::<Shown>().is_visible(windows::WindowKind::Panel) {
                windows::show_panel(&app);
            }
            let _ = app.emit_to(
                windows::WindowKind::Panel.label(),
                quit::CONFIRM_QUIT_EVENT,
                (),
            );
        } else {
            quit_app(&app);
        }
    });
}

/// Probes again what runs outside the app (when the panel opens), off the main thread: a probe
/// can wait for an answer.
pub fn reprobe_outside(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        // A second launch can open the panel before `setup` has managed these.
        if let (Some(config), Some(processes)) = (
            app.try_state::<state::ConfigState>(),
            app.try_state::<Arc<Processes>>(),
        ) {
            let config = config.reader();
            processes.reprobe_with(|| config.current());
        }
    });
}

/// Stops both children, the model download, the handwriting step and the setup's backup or
/// import for good, all at once.
fn stop_for_good(app: &AppHandle) {
    if let Some(poller) = app.try_state::<Poller>() {
        poller.stop();
    }
    // Quitting the children makes statuses that look like problems: no notice for them.
    if let Some(notifier) = app.try_state::<StopNotifier>() {
        notifier.stop();
    }
    // Kills the running renders; it does not wait.
    if let Some(review) = app.try_state::<review::Review>() {
        review.quit();
    }
    let model = app.try_state::<ModelControl>().map(|m| m.inner().clone());
    let hand = app.try_state::<HandJobs>().map(|h| h.inner().clone());
    let jobs = app.try_state::<ImportJobs>().map(|j| j.inner().clone());
    std::thread::scope(|s| {
        if let Some(model) = model {
            s.spawn(move || model.quit());
        }
        if let Some(hand) = hand {
            s.spawn(move || hand.quit());
        }
        // An import that Quit ends does not start the server again.
        if let Some(jobs) = jobs {
            s.spawn(move || jobs.quit());
        }
        if let Some(processes) = app.try_state::<Arc<Processes>>() {
            processes.quit();
        }
    });
}

/// The model download. Its events only go into a channel; a thread of its own emits them.
fn model_control(app: AppHandle, spawn: process::SpawnFn) -> ModelControl {
    let (tx, rx) = mpsc::channel::<ModelEvent>();
    std::thread::spawn(move || {
        for event in rx {
            let _ = match event {
                ModelEvent::Progress(progress) => app.emit(model::MODEL_PROGRESS_EVENT, progress),
                ModelEvent::Ready(state) => app.emit(model::MODEL_READY_EVENT, state),
                ModelEvent::Failed { text } => app.emit(
                    model::MODEL_FAILED_EVENT,
                    serde_json::json!({ "text": text }),
                ),
            };
        }
    });
    ModelControl::new(
        spawn,
        MODEL_GRACE,
        Arc::new(move |event: &ModelEvent| {
            let _ = tx.send(event.clone());
        }),
    )
}

/// The handwriting steps. Their events only go into a channel; a thread of its own sends them
/// to the settings window alone: they hold texts and strokes.
fn hand_jobs(app: AppHandle, spawn: process::SpawnFn) -> HandJobs {
    let config = app.state::<state::ConfigState>().reader();
    let (tx, rx) = mpsc::channel::<HandEvent>();
    std::thread::spawn(move || {
        for event in rx {
            let (name, payload) = event.payload();
            let _ = app.emit_to(WindowKind::Settings.label(), name, payload);
        }
    });
    HandJobs::new(
        spawn,
        hand::HAND_GRACE,
        Arc::new(move || config.current()),
        Arc::new(move |event: &HandEvent| {
            let _ = tx.send(event.clone());
        }),
    )
}

/// The backup and the imports of the setup. Their events only go into a channel; a thread of
/// its own emits them.
fn import_jobs(app: AppHandle, spawn: process::SpawnFn, host: ImportHost) -> ImportJobs {
    let (tx, rx) = mpsc::channel::<JobEvent>();
    std::thread::spawn(move || {
        for event in rx {
            let _ = match event {
                JobEvent::Progress(progress) => {
                    app.emit(import_job::SETUP_JOB_PROGRESS_EVENT, progress)
                }
                JobEvent::Done(result) => app.emit(import_job::SETUP_JOB_DONE_EVENT, result),
                JobEvent::Failed { kind, text } => app.emit(
                    import_job::SETUP_JOB_FAILED_EVENT,
                    serde_json::json!({ "kind": kind, "text": text }),
                ),
                JobEvent::Paused { kind } => app.emit(
                    import_job::SETUP_JOB_PAUSED_EVENT,
                    serde_json::json!({ "kind": kind }),
                ),
            };
        }
    });
    ImportJobs::new(
        spawn,
        import_job::JOB_GRACE,
        Arc::new(move |event: &JobEvent| {
            let _ = tx.send(event.clone());
        }),
        Arc::new(host),
    )
}

/// Starts the children as the config asks, then probes what is `Outside` every 30 s. A pause
/// whose end came while the app was closed is cleared first.
fn supervise(app: AppHandle) {
    std::thread::spawn(move || {
        let processes = app.state::<Arc<Processes>>().inner().clone();
        let state = app.state::<state::ConfigState>().inner().clone();
        // The watch starts after this clear: a failure is told here once, not again by it.
        let watch = match state.clear_expired_pause(processes.now_ms()) {
            Ok(_) => pause_control::PauseWatch::default(),
            Err(e) => {
                eprintln!("notedown: the ended OCR pause was not cleared: {e}");
                pause_control::PauseWatch::after_failed_clear(state.current().ocr_pause)
            }
        };
        watch_the_pause(app.clone(), watch);
        // The icon was built before the config was there: now the menu shows a kept pause.
        tray::set_menu(&app);
        let config = state.reader();
        processes.start_with(|| config.current());
        loop {
            std::thread::sleep(REPROBE_EVERY);
            processes.reprobe_with(|| config.current());
        }
    });
}

/// How often the app looks whether a timed OCR pause has ended.
const PAUSE_TICK: std::time::Duration = std::time::Duration::from_secs(1);

/// Ends a timed OCR pause at its time: clears it and starts the pipeline, as Resume does. A
/// clear that cannot be saved still starts the pipeline, and is told once.
fn watch_the_pause(app: AppHandle, mut watch: pause_control::PauseWatch) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(PAUSE_TICK);
            commands::end_expired_pause(&app, &mut watch);
        }
    });
}

/// The status poller. It reads the config and the children through handles of their own, so
/// it holds no handle to the app.
fn status_poller(
    spawn: process::SpawnFn,
    config: state::ConfigReader,
    processes: Arc<Processes>,
    notify: Arc<notify::store::NotifyStore>,
) -> Poller {
    Poller::new(
        Arc::new(RealSources::new(spawn)),
        Arc::new(KeychainStore::new()),
        Arc::new(move || Inputs {
            config: config.current(),
            config_reset: config.was_reset(),
            processes: processes.states(),
            serve_info: processes.serve_info(),
            notify: notify.clone(),
        }),
        supervisor::system_clock(),
    )
}

/// Ticks the poller once a second: it starts the polls that are due and makes the status
/// again (the dot for a server that does not answer depends on the time).
fn poll(poller: Poller) {
    std::thread::spawn(move || {
        loop {
            poller.tick();
            std::thread::sleep(TICK_EVERY);
        }
    });
}

/// The notifier thread: the poller's listener only puts each status into its channel. Needs
/// the deliverer, the config, the import jobs and the notes managed.
#[cfg(target_os = "macos")]
fn notify_statuses(app: &AppHandle, poller: &Poller) {
    let config = app.state::<state::ConfigState>().reader();
    let jobs = app.state::<ImportJobs>().inner().clone();
    let notes = app.state::<Notes>().inner().clone();
    let reads = Reads {
        config: Box::new(move || config.current()),
        holds_server: Box::new(move || jobs.holds_server()),
        notes_newer_than: Box::new(move |seq| notes.notes_newer_than(seq)),
        now_ms: Box::new(import_job::now_ms),
    };
    let (tx, rx) = mpsc::channel();
    let (notifier, stop) = Notifier::new(
        app.state::<Arc<notify::store::NotifyStore>>()
            .inner()
            .clone(),
        app.state::<Arc<dyn Deliver>>().inner().clone(),
        reads,
        tx.clone(),
    );
    let login = app.state::<state::ConfigState>().reader();
    poller.on_status(notifier::listener(tx, move || {
        token::token_key(&login.current())
    }));
    std::thread::spawn(move || notifier.run(rx));
    app.manage(stop);
}

/// Opens what each clicked notice points to. The delegate only sends the target; this thread
/// calls the window API.
#[cfg(target_os = "macos")]
fn route_clicks(app: AppHandle, clicks: mpsc::Receiver<notify::Target>) {
    std::thread::spawn(move || {
        for target in clicks {
            windows::route(&app, &target);
        }
    });
}

/// Sends every new status to the webview. The poller's listener only puts it into a channel;
/// a thread of its own emits the events.
fn report_status(app: AppHandle, poller: &Poller) {
    let (tx, rx) = mpsc::channel::<Status>();
    poller.on_status(move |status| {
        let _ = tx.send(status.clone());
    });
    std::thread::spawn(move || {
        let mut icon = TrayIconKind::Normal;
        for status in rx {
            let kind = tray_icon_for(&status.attention);
            if kind != icon {
                tray::set_icon(&app, kind);
                icon = kind;
            }
            let _ = app.emit(STATUS_EVENT, status);
        }
    });
}

/// The library of the account in the config. It reads the config and the server's start lines
/// through handles of their own, so it holds no handle to the app; its events go into a
/// channel, and a thread of its own sends them to the library window. Each binding (the start,
/// a login, a log out, a new place) also wakes a scan of the notes, so a new account gets its
/// baseline at its login.
fn library_for(
    app: AppHandle,
    config: state::ConfigReader,
    processes: Arc<Processes>,
    notes: Notes,
) -> Library {
    // The Downloads folder in the user's home. Nothing reads it before the first download.
    let downloads = app
        .path()
        .home_dir()
        .ok()
        .map(|home| home.join("Downloads"));
    let (tx, rx) = mpsc::channel::<LibraryEvent>();
    std::thread::spawn(move || {
        for event in rx {
            if let LibraryEvent::Relist { leave } = &event {
                notes.wake();
                // Another account (a login, a log out, another server) leaves the review: the
                // window shows another place, and no render of the old one runs on. Looked up
                // per event, so the review is not held here (it holds the library).
                if *leave && let Some(review) = app.try_state::<review::Review>() {
                    review.close_all();
                }
            }
            let _ = app.emit_to(windows::WindowKind::Library.label(), LIBRARY_EVENT, event);
        }
    });
    let library = Library::new(
        Arc::new(KeychainStore::new()),
        Arc::new(move || (config.current(), processes.serve_info())),
        Arc::new(move |event| {
            let _ = tx.send(event);
        }),
    );
    if let Some(downloads) = downloads {
        library.set_downloads(downloads);
    }
    library
}

/// The notes index of the account in the config. It reads the config through a handle of its
/// own; its events go into a channel, and a thread of its own tells the panel and the library.
fn notes_for(app: AppHandle, config: state::ConfigReader, config_dir: PathBuf) -> Notes {
    let (tx, rx) = mpsc::channel::<NotesChanged>();
    std::thread::spawn(move || {
        for changed in rx {
            for kind in [windows::WindowKind::Panel, windows::WindowKind::Library] {
                let _ = app.emit_to(kind.label(), NOTES_EVENT, changed.clone());
            }
        }
    });
    Notes::new(
        Arc::new(move || {
            let config = config.current();
            (config.data_dir, config.account)
        }),
        config_dir,
        Arc::new(move |changed| {
            let _ = tx.send(changed);
        }),
    )
}

/// The thread that binds the library again when the server's address may have changed (a new
/// start line, a new state of the server) and once at start. A send never blocks; sends that
/// pile up while it binds make one binding.
fn library_worker(library: Library) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            while rx.try_recv().is_ok() {}
            library.refresh();
        }
    });
    tx
}

/// Sends every state change to the webview, makes the status again and tells the library,
/// whose address may have changed with the server. The supervisors' listeners only put the
/// change into a channel, which never blocks; a thread of its own emits the events.
fn report_states(app: AppHandle, processes: &Processes, poller: Poller, rebind: mpsc::Sender<()>) {
    let (tx, rx) = mpsc::channel::<ProcessStateEvent>();
    for sup in [processes.server(), processes.pipeline()] {
        let tx = tx.clone();
        let kind = sup.kind().name();
        sup.on_change(move |state| {
            let _ = tx.send(ProcessStateEvent {
                kind,
                state: state.clone(),
            });
        });
    }
    std::thread::spawn(move || {
        for event in rx {
            let _ = app.emit(PROCESS_STATE_EVENT, event);
            poller.refresh();
            let _ = rebind.send(());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// `<name>.rs` and every `.rs` file below `<name>/`.
    fn rust_files_of(src: &std::path::Path, name: &str) -> Vec<PathBuf> {
        let mut files = vec![src.join(format!("{name}.rs"))];
        let mut folders = vec![src.join(name)];
        while let Some(folder) = folders.pop() {
            if !folder.is_dir() {
                continue;
            }
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    files.push(path);
                }
            }
        }
        files
    }

    /// These modules move to the core: they may not name a UI toolkit or a module of the shell.
    #[test]
    fn the_core_modules_know_no_ui() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let shell = ["commands", "tray", "windows", "menus", "save_ui"];
        for name in [
            "state",
            "place",
            "pause_control",
            "links",
            "menu_model",
            "notify",
            "login",
            "setup",
            "import_job",
            "library",
            "processes",
            "save_markdown",
            "page_image",
            "hand",
            "quit",
            "update",
            "model",
            "notes",
            "poller",
            "probe",
            "process",
            "pidfile",
            "rest",
            "review",
            "search",
            "serve_info",
            "status",
            "supervisor",
            "test_procs",
            "token",
            "transfer",
            "pause",
            "config",
        ] {
            for file in rust_files_of(&src, name) {
                let text = std::fs::read_to_string(&file).unwrap();
                for (n, line) in text.lines().enumerate() {
                    let code = line.trim_start();
                    if code.starts_with("//") {
                        continue;
                    }
                    assert!(
                        !code.contains("tauri::") && !code.contains("tauri_"),
                        "{file:?}:{}",
                        n + 1
                    );
                    for module in shell {
                        assert!(
                            !code.contains(&format!("crate::{module}")),
                            "{file:?}:{}",
                            n + 1
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_restart_code_is_tauris() {
        assert_eq!(quit::RESTART_EXIT_CODE, tauri::RESTART_EXIT_CODE);
    }

    /// The capability files, read from the folder, so a new file is never left out.
    fn capability_files() -> Vec<(String, serde_json::Value)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let text = std::fs::read_to_string(&path).unwrap();
                (name, serde_json::from_str(&text).unwrap())
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files
    }

    /// Every permission a window has, from all capability files that name it.
    fn permissions(window: &str) -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        for (_, cap) in capability_files() {
            let windows = cap["windows"].as_array().unwrap();
            if !windows.iter().any(|w| w == window) {
                continue;
            }
            for permission in cap["permissions"].as_array().unwrap() {
                all.insert(permission.as_str().unwrap().to_owned());
            }
        }
        all
    }

    /// The app commands a window may call.
    fn granted(window: &str) -> BTreeSet<String> {
        permissions(window)
            .iter()
            // App permissions have no plugin prefix: `allow-get-status`.
            .filter_map(|name| name.strip_prefix("allow-"))
            .map(|command| command.replace('-', "_"))
            .collect()
    }

    /// The core and plugin permissions of a window: everything with a prefix.
    fn core(window: &str) -> BTreeSet<String> {
        permissions(window)
            .into_iter()
            .filter(|name| name.contains(':'))
            .collect()
    }

    /// The commands build.rs gives permissions to, in its `COMMANDS` list.
    fn manifest_commands() -> BTreeSet<String> {
        let build = include_str!("../build.rs");
        let start = build
            .find("const COMMANDS")
            .expect("no COMMANDS in build.rs");
        let list = &build[start..build[start..].find("];").unwrap() + start];
        list.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    const SETTINGS_ONLY: [&str; 58] = [
        "get_config",
        "set_mode",
        "set_start_view",
        "set_notifications",
        "notification_authorization",
        "start_processes",
        "stop_processes",
        "set_autostart",
        "get_autostart",
        "log_in",
        "has_login",
        "log_out",
        "model_pull",
        "model_pause",
        "model_remove",
        "model_licences",
        "model_clean_old",
        "model_state",
        "hand_status",
        "hand_pull",
        "hand_look",
        "hand_learn",
        "hand_stop",
        "hand_answer",
        "hand_practice",
        "hand_write",
        "hand_swap",
        "hand_delete",
        "hand_export",
        "mcp_info",
        "process_logs",
        "open_link",
        "process_states",
        "markdown_dir",
        "set_markdown_dir",
        "show_markdown_dir",
        "set_model_idle",
        "recheck",
        "create_account",
        "connect_pipeline",
        "existing_details",
        "home_dir",
        "backup_start",
        "backup_pause",
        "backup_folder",
        "import_dry_run",
        "import_run",
        "app_data_dry_run",
        "app_data_run",
        "job_state",
        "set_setup_record",
        "snbak_time",
        "sync_state",
        "open_recycle_bin",
        "update_state",
        "check_for_update",
        "install_update_and_restart",
        "ocr_resume",
    ];

    #[test]
    fn each_window_may_call_only_its_commands() {
        assert_eq!(
            granted("panel"),
            set(&[
                "get_status",
                "notes_new",
                "open_library",
                "open_settings",
                "request_quit",
                "quit_app",
                // The OCR row's Pause OCR menu and Resume OCR Now.
                "panel_pause_menu",
                "panel_ocr_resume"
            ])
        );
        assert_eq!(
            granted("library"),
            set(&[
                "get_status",
                // The view button reads the saved start view and saves a new one.
                "get_config",
                "set_start_view",
                "library_state",
                "library_list",
                "library_entry",
                "library_recycle",
                "library_shown",
                "library_new_folder",
                "library_rename",
                "library_move",
                "library_delete",
                "library_restore",
                "library_empty",
                "library_upload",
                "library_answer",
                "library_retry",
                "library_cancel",
                "library_cancel_drop",
                "library_download",
                "library_reveal",
                "library_find",
                "notes_new",
                "notes_all",
                "note_seen",
                "notes_seen_all",
                "notes_search",
                "library_menu",
                "note_open",
                "note_page_image",
                "note_close",
                "note_page_drop",
                "note_save_markdown",
                "review_shown",
                "open_settings"
            ])
        );
        let mut settings = set(&SETTINGS_ONLY);
        settings.remove("process_states");
        settings.insert("get_status".into());
        assert_eq!(granted("settings"), settings);
        for command in SETTINGS_ONLY {
            assert!(!granted("panel").contains(command), "panel has {command}");
            // The library shares only the start view with the settings.
            if !["get_config", "set_start_view"].contains(&command) {
                assert!(
                    !granted("library").contains(command),
                    "library has {command}"
                );
            }
        }
    }

    #[test]
    fn the_capabilities_are_one_file_per_window_that_calls_tauri() {
        let names: Vec<String> = capability_files().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["library.json", "panel.json", "settings.json"]);
    }

    #[test]
    fn each_window_has_only_the_core_permissions_it_uses() {
        // The panel follows the status and the Quit question, and fits its height.
        assert_eq!(
            core("panel"),
            set(&[
                "core:event:allow-listen",
                "core:event:allow-unlisten",
                "core:window:allow-set-size",
            ])
        );
        // The settings follow events, name the window after the page and show the version.
        // They alone open the folder picker (the Markdown folder, the backup folder, the
        // `.snbak` file).
        assert_eq!(
            core("settings"),
            set(&[
                "core:app:allow-version",
                "dialog:allow-open",
                "core:event:allow-listen",
                "core:event:allow-unlisten",
                "core:window:allow-set-title",
            ])
        );
        // The library follows its events.
        assert_eq!(
            core("library"),
            set(&["core:event:allow-listen", "core:event:allow-unlisten"])
        );
    }

    /// The commands of `generate_handler!` in this file.
    fn handler_commands() -> BTreeSet<String> {
        let source = include_str!("lib.rs");
        let start = source
            .find(concat!("generate_handler", "!["))
            .expect("no command list in lib.rs");
        let list = &source[start..];
        let list = &list[list.find('[').unwrap() + 1..list.find(']').unwrap()];
        list.split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(|entry| entry.rsplit("::").next().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn the_handler_list_is_the_manifest() {
        assert_eq!(handler_commands(), manifest_commands());
        assert_eq!(handler_commands().len(), 96);
    }

    #[test]
    fn every_app_command_is_in_the_manifest() {
        let all = set(&[
            "get_config",
            "set_mode",
            "set_start_view",
            "set_notifications",
            "notification_authorization",
            "start_processes",
            "stop_processes",
            "process_states",
            "get_status",
            "open_library",
            "open_settings",
            "quit_app",
            "request_quit",
            "log_in",
            "has_login",
            "log_out",
            "process_logs",
            "mcp_info",
            "open_link",
            "get_autostart",
            "set_autostart",
            "model_state",
            "model_pull",
            "model_pause",
            "model_remove",
            "model_licences",
            "model_clean_old",
            "hand_status",
            "hand_pull",
            "hand_look",
            "hand_learn",
            "hand_stop",
            "hand_answer",
            "hand_practice",
            "hand_write",
            "hand_swap",
            "hand_delete",
            "hand_export",
            "library_state",
            "library_list",
            "library_entry",
            "library_recycle",
            "library_shown",
            "library_new_folder",
            "library_rename",
            "library_move",
            "library_delete",
            "library_restore",
            "library_empty",
            "library_upload",
            "library_answer",
            "library_retry",
            "library_cancel",
            "library_cancel_drop",
            "library_download",
            "library_reveal",
            "library_find",
            "notes_new",
            "notes_all",
            "note_seen",
            "notes_seen_all",
            "notes_search",
            "library_menu",
            "note_open",
            "note_page_image",
            "note_close",
            "note_page_drop",
            "note_save_markdown",
            "review_shown",
            "markdown_dir",
            "set_markdown_dir",
            "show_markdown_dir",
            "set_model_idle",
            "recheck",
            "create_account",
            "connect_pipeline",
            "existing_details",
            "home_dir",
            "backup_start",
            "backup_pause",
            "backup_folder",
            "import_dry_run",
            "import_run",
            "app_data_dry_run",
            "app_data_run",
            "job_state",
            "set_setup_record",
            "snbak_time",
            "sync_state",
            "open_recycle_bin",
            "update_state",
            "check_for_update",
            "install_update_and_restart",
            "ocr_resume",
            "panel_pause_menu",
            "panel_ocr_resume",
        ]);
        assert_eq!(manifest_commands(), all);
        // Every granted command is a real one.
        for window in ["panel", "library", "settings"] {
            assert!(granted(window).is_subset(&all), "{window}");
        }
    }

    #[test]
    fn library_state_is_only_the_librarys() {
        for window in ["panel", "settings"] {
            for command in [
                "library_state",
                "library_list",
                "library_entry",
                "library_recycle",
                "library_shown",
                "library_new_folder",
                "library_rename",
                "library_move",
                "library_delete",
                "library_restore",
                "library_empty",
                "library_upload",
                "library_answer",
                "library_retry",
                "library_cancel",
                "library_cancel_drop",
                "library_download",
                "library_reveal",
                "library_find",
            ] {
                assert!(!granted(window).contains(command), "{window} has {command}");
            }
        }
    }

    #[test]
    fn notes_new_is_the_panels_and_the_librarys_and_the_rest_only_the_librarys() {
        for window in ["panel", "library"] {
            assert!(granted(window).contains("notes_new"), "{window}");
        }
        assert!(!granted("settings").contains("notes_new"));
        for command in [
            "notes_all",
            "note_seen",
            "notes_seen_all",
            "notes_search",
            "library_menu",
        ] {
            assert!(granted("library").contains(command), "{command}");
            for window in ["panel", "settings"] {
                assert!(!granted(window).contains(command), "{window} has {command}");
            }
        }
    }

    #[test]
    fn the_panels_pause_commands_are_only_the_panels() {
        for command in ["panel_pause_menu", "panel_ocr_resume"] {
            assert!(granted("panel").contains(command), "{command}");
            for window in ["library", "settings"] {
                assert!(!granted(window).contains(command), "{window} has {command}");
            }
        }
        // The panel ends a pause with its own command, not with the settings' one.
        assert!(!granted("panel").contains("ocr_resume"));
    }

    #[test]
    fn the_review_is_only_the_librarys() {
        for command in [
            "note_open",
            "note_page_image",
            "note_close",
            "note_page_drop",
            "note_save_markdown",
            "review_shown",
        ] {
            assert!(granted("library").contains(command), "{command}");
            for window in ["panel", "settings"] {
                assert!(!granted(window).contains(command), "{window} has {command}");
            }
        }
    }

    #[test]
    fn the_bundle_carries_the_notices_and_the_updater_files() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let bundle = &config["bundle"];
        assert_eq!(bundle["createUpdaterArtifacts"], true);
        assert_eq!(
            bundle["resources"],
            serde_json::json!({
                "resources/THIRD-PARTY-NOTICES.txt": "THIRD-PARTY-NOTICES.txt"
            })
        );
        let updater = &config["plugins"]["updater"];
        assert_eq!(
            updater["endpoints"],
            serde_json::json!([
                "https://github.com/jordiboehme/notedown/releases/latest/download/latest.json"
            ])
        );
        // The minisign public key of the release key, base64 as `tauri signer` writes it.
        assert_eq!(
            updater["pubkey"],
            concat!(
                "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEYwNDE0N0EwNEY5QzM0REEKUldU",
                "YU5KeFBvRWRCOEJuMmJYODBmb2NKK2ZXa3hkSmRPTVozVkppMzBqVW1qTmM3Q2ZXY0gvVjQK"
            )
        );
    }

    #[test]
    fn the_identifier_is_notedowns() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], identifier());
        assert_eq!(identifier(), "io.github.jordiboehme.notedown");
    }
}
