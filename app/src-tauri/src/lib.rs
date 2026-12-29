//! The Notedown menu bar app.

pub mod commands;
pub mod events;
pub mod menus;
pub mod save_ui;
pub mod tray;
pub mod windows;

/// Everything that is not UI, under the names the modules here use (`crate::status::...`).
pub use notedown_app_core::{
    config, hand, identifier, import_job, library, links, login, menu_model, model, notes, notify,
    page_image, pause, pause_control, pidfile, place, poller, probe, process, processes, quit,
    rest, review, save_markdown, search, serve_info, setup, state, status, supervisor, token,
    transfer, update,
};

use std::sync::{Arc, mpsc};

use notedown_app_core::app::{AppCore, Outside, Paths};
use tauri::{AppHandle, Emitter, Manager, RunEvent};

use notify::deliver::Deliver;
use processes::Processes;
use quit::{ExitDecision, QuitFlow};
use token::KeychainStore;
use update::{Checked, Round, UpdateInfo, UpdateState, Updates};
use windows::{Opening, Shown, WindowKind};

/// The updater's state, with the plugin's update handle.
pub type AppUpdates = Updates<tauri_plugin_updater::Update>;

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
        .setup(|app| {
            // A menu bar app: no Dock icon until a library or settings window shows. The
            // Info.plist says so too (LSUIElement), so the bundle never shows one at launch.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            tray::build(app.handle())?;
            // The notification center's delegate, on every start and whatever the choices
            // say: a click on a notice of an earlier run reaches it too. Kept for the app's
            // life (the center holds it weakly); its clicks wait in the channel until the
            // end of the setup.
            let (clicked, clicks) = mpsc::channel::<notify::Target>();
            let deliver: Arc<dyn Deliver> = Arc::new(notify::macos::MacDeliver::start(clicked));
            app.manage(deliver.clone());
            // Its first events wait until the parts are managed (events.rs).
            let (managed, wait) = mpsc::channel::<()>();
            let core = AppCore::start(
                Paths {
                    config_dir: app.path().app_config_dir()?,
                    data_dir: app.path().app_data_dir()?,
                    cache_dir: app.path().app_cache_dir()?,
                    downloads: app
                        .path()
                        .home_dir()
                        .ok()
                        .map(|home| home.join("Downloads")),
                    sidecar: process::sidecar_path()?,
                },
                Outside {
                    deliver,
                    tokens: Arc::new(KeychainStore::new()),
                    clock: supervisor::system_clock(),
                },
                events::sink(app.handle().clone(), wait),
            )?;
            manage_core(app.handle(), core);
            drop(managed);
            app.manage(updates_for(app.handle().clone()));
            check_updates(app.handle().clone());
            // The first start opens Settings at Setup, once. Last: showing a window tells the
            // core, which is managed by now.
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
            // Last: a click opens a window, which tells the core.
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

/// Manages the core, and its parts for the commands: each part is a handle to the same thing.
fn manage_core(app: &AppHandle, core: Arc<AppCore>) {
    app.manage(core.config.clone());
    app.manage(core.processes.clone());
    app.manage(core.poller.clone());
    app.manage(core.library.clone());
    app.manage(core.notes.clone());
    app.manage(core.review.clone());
    app.manage(core.model.clone());
    app.manage(core.hand.clone());
    app.manage(core.jobs.clone());
    app.manage(core.searches.clone());
    app.manage(core.gate.clone());
    app.manage(setup::Sidecar(core.sidecar.clone()));
    app.manage(core);
}

/// Stops everything of the core for good ([`AppCore::stop_for_good`]).
fn stop_for_good(app: &AppHandle) {
    if let Some(core) = app.try_state::<Arc<AppCore>>() {
        core.stop_for_good();
    }
}

/// Opens what each clicked notice points to. The delegate only sends the target; this thread
/// calls the window API.
fn route_clicks(app: AppHandle, clicks: mpsc::Receiver<notify::Target>) {
    std::thread::spawn(move || {
        for target in clicks {
            windows::route(&app, &target);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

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
