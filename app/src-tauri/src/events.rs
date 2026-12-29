//! What the core tells ([`Event`]), as the windows and the menu bar icon get it.

use std::cell::Cell;
use std::sync::mpsc::Receiver;

use notedown_app_core::app::{Event, Sink};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter};

use crate::import_job::{
    JobEvent, SETUP_JOB_DONE_EVENT, SETUP_JOB_FAILED_EVENT, SETUP_JOB_PAUSED_EVENT,
    SETUP_JOB_PROGRESS_EVENT,
};
use crate::library::LIBRARY_EVENT;
use crate::menu_model::{TrayIconKind, tray_icon_for};
use crate::model::{MODEL_FAILED_EVENT, MODEL_PROGRESS_EVENT, MODEL_READY_EVENT, ModelEvent};
use crate::notes::NOTES_EVENT;
use crate::setup::SETUP_RECORD_EVENT;
use crate::tray;
use crate::windows::WindowKind;

/// The event that reports a new state of a child: `{ kind: "server" | "pipeline", state }`.
pub const PROCESS_STATE_EVENT: &str = "process-state";

/// The event that carries a new [`Status`](crate::status::Status).
pub const STATUS_EVENT: &str = "status";

/// The sink of the core. The core tells its first events before the app has managed it, and the
/// tray menu reads the managed config: so the sink waits until `setup` lets go of the other end
/// of `managed`. Meanwhile the events wait in the core's channel; nobody waits for the sink.
pub fn sink(app: AppHandle, managed: Receiver<()>) -> Sink {
    let icon = Cell::new(TrayIconKind::Normal);
    once_managed(managed, move |event| {
        if let Event::Status(status) = &event {
            let kind = tray_icon_for(&status.attention);
            if kind != icon.replace(kind) {
                tray::set_icon(&app, kind);
            }
        }
        emit(&app, &event);
    })
}

/// `handle` for every event, the first one not before the sender of `managed` is dropped (a
/// setup that failed drops it too).
fn once_managed(managed: Receiver<()>, handle: impl Fn(Event) + Send + 'static) -> Sink {
    Box::new(move |event| {
        // An error at once as soon as the sender is gone. Nothing is ever sent.
        let _ = managed.recv();
        handle(event);
    })
}

/// Sends `event` to its windows, or builds the tray menu again.
fn emit(app: &AppHandle, event: &Event) {
    let Some((windows, name, payload)) = route(event) else {
        tray::set_menu(app);
        return;
    };
    if windows == WindowKind::ALL {
        let _ = app.emit(name, payload);
        return;
    }
    for window in windows {
        let _ = app.emit_to(window.label(), name, payload.clone());
    }
}

/// The windows that get `event`, its name there and what it carries; `None` for
/// [`Event::PauseChanged`], which only the tray menu follows. The handwriting goes to the
/// settings window alone: its events hold texts and strokes.
fn route(event: &Event) -> Option<(Vec<WindowKind>, &'static str, Value)> {
    let all = || WindowKind::ALL.to_vec();
    Some(match event {
        Event::Status(status) => (all(), STATUS_EVENT, json!(status)),
        Event::Process { kind, state } => (
            all(),
            PROCESS_STATE_EVENT,
            json!({ "kind": kind.name(), "state": state }),
        ),
        Event::Library(event) => (vec![WindowKind::Library], LIBRARY_EVENT, json!(event)),
        Event::Notes(changed) => (
            vec![WindowKind::Panel, WindowKind::Library],
            NOTES_EVENT,
            json!(changed),
        ),
        Event::Model(event) => {
            let (name, payload) = match event {
                ModelEvent::Progress(progress) => (MODEL_PROGRESS_EVENT, json!(progress)),
                ModelEvent::Ready(state) => (MODEL_READY_EVENT, json!(state)),
                ModelEvent::Failed { text } => (MODEL_FAILED_EVENT, json!({ "text": text })),
            };
            (all(), name, payload)
        }
        Event::Hand(event) => {
            let (name, payload) = event.payload();
            (vec![WindowKind::Settings], name, payload)
        }
        Event::Job(event) => {
            let (name, payload) = match event {
                JobEvent::Progress(progress) => (SETUP_JOB_PROGRESS_EVENT, json!(progress)),
                JobEvent::Done(result) => (SETUP_JOB_DONE_EVENT, json!(result)),
                JobEvent::Failed { kind, text } => (
                    SETUP_JOB_FAILED_EVENT,
                    json!({ "kind": kind, "text": text }),
                ),
                JobEvent::Paused { kind } => (SETUP_JOB_PAUSED_EVENT, json!({ "kind": kind })),
            };
            (all(), name, payload)
        }
        Event::SetupRecord => (all(), SETUP_RECORD_EVENT, Value::Null),
        Event::PauseChanged => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    use serde_json::json;

    use super::*;
    use crate::hand::{HandEvent, HandJob};
    use crate::import_job::{JobKind, JobProgress, JobResult};
    use crate::library::{LibraryEvent, LibraryState, StateView};
    use crate::notes::NotesChanged;
    use crate::process::ChildKind;
    use crate::supervisor::ChildState;
    use WindowKind::{Library, Panel, Settings};

    const EVERYWHERE: [WindowKind; 3] = [Panel, Library, Settings];

    #[track_caller]
    fn goes(event: Event, windows: &[WindowKind], name: &str, payload: serde_json::Value) {
        assert_eq!(route(&event), Some((windows.to_vec(), name, payload)));
    }

    #[test]
    fn the_handwriting_goes_to_the_settings_only() {
        goes(
            Event::Hand(HandEvent::Progress {
                job: HandJob::Look,
                value: 0.5,
            }),
            &[Settings],
            "hand-progress",
            json!({ "job": "look", "value": 0.5 }),
        );
        goes(
            Event::Hand(HandEvent::Failed {
                job: HandJob::Learn,
                done: true,
                text: "no".into(),
            }),
            &[Settings],
            "hand-failed",
            json!({ "job": "learn", "done": true, "text": "no" }),
        );
    }

    #[test]
    fn the_notes_go_to_the_panel_and_the_library() {
        goes(
            Event::Notes(NotesChanged {
                paths: vec!["NOTE/Note/A.note".into()],
            }),
            &[Panel, Library],
            "notes",
            json!({ "paths": ["NOTE/Note/A.note"] }),
        );
    }

    #[test]
    fn the_library_events_go_to_the_library() {
        goes(
            Event::Library(LibraryEvent::Relist { leave: true }),
            &[Library],
            "library",
            json!({ "type": "relist", "leave": true }),
        );
        goes(
            Event::Library(LibraryEvent::State(StateView::of(LibraryState::Ready))),
            &[Library],
            "library",
            json!({ "type": "state", "state": "ready", "text": null, "page": null }),
        );
    }

    #[test]
    fn a_child_goes_to_all_windows() {
        for (kind, name) in [
            (ChildKind::Server, "server"),
            (ChildKind::Pipeline, "pipeline"),
        ] {
            let state = ChildState::Running {
                pid: 7,
                since_ms: 8,
            };
            goes(
                Event::Process {
                    kind,
                    state: state.clone(),
                },
                &EVERYWHERE,
                "process-state",
                json!({ "kind": name, "state": state }),
            );
        }
    }

    #[test]
    fn a_status_goes_to_all_windows_as_get_status_answers_it() {
        let dir = tempfile::tempdir().unwrap();
        let status = a_status(dir.path());
        goes(
            Event::Status(Box::new(status.clone())),
            &EVERYWHERE,
            "status",
            serde_json::to_value(&status).unwrap(),
        );
    }

    #[test]
    fn the_model_goes_to_all_windows() {
        goes(
            Event::Model(ModelEvent::Failed { text: "no".into() }),
            &EVERYWHERE,
            "model-failed",
            json!({ "text": "no" }),
        );
    }

    #[test]
    fn the_jobs_of_the_setup_go_to_all_windows() {
        let kind = JobKind::Backup;
        goes(
            Event::Job(JobEvent::Progress(JobProgress {
                kind,
                files: Some(1),
                bytes: Some(2),
                done: None,
                total: None,
                phase: None,
            })),
            &EVERYWHERE,
            "setup-job-progress",
            json!({
                "kind": "backup", "files": 1, "bytes": 2,
                "done": null, "total": null, "phase": null
            }),
        );
        goes(
            Event::Job(JobEvent::Done(JobResult {
                kind,
                ok: true,
                json: json!({ "files": 3 }),
            })),
            &EVERYWHERE,
            "setup-job-done",
            json!({ "kind": "backup", "ok": true, "json": { "files": 3 } }),
        );
        goes(
            Event::Job(JobEvent::Failed {
                kind,
                text: "no".into(),
            }),
            &EVERYWHERE,
            "setup-job-failed",
            json!({ "kind": "backup", "text": "no" }),
        );
        goes(
            Event::Job(JobEvent::Paused { kind }),
            &EVERYWHERE,
            "setup-job-paused",
            json!({ "kind": "backup" }),
        );
    }

    #[test]
    fn a_setup_record_goes_to_all_windows_and_a_pause_to_none() {
        goes(
            Event::SetupRecord,
            &EVERYWHERE,
            crate::setup::SETUP_RECORD_EVENT,
            serde_json::Value::Null,
        );
        // Only the tray menu follows it here; the windows see it in the status.
        assert!(route(&Event::PauseChanged).is_none());
    }

    /// The status of a poller that asked nobody yet.
    fn a_status(data: &std::path::Path) -> crate::status::Status {
        crate::status::status_from(
            &crate::status::Parts {
                config: crate::config::AppConfig {
                    data_dir: data.to_path_buf(),
                    ..Default::default()
                },
                config_reset: false,
                existing: crate::config::existing_setup(data),
                server: ChildState::Stopped,
                pipeline: ChildState::Stopped,
                device_urls: Vec::new(),
                pipeline_status: None,
                account: None,
                sync_count: None,
            },
            0,
        )
    }

    #[test]
    fn an_event_before_the_core_is_managed_waits_and_is_not_lost() {
        let handled = std::sync::Arc::new(AtomicUsize::new(0));
        let count = handled.clone();
        let (managed, wait) = mpsc::channel::<()>();
        let sink = once_managed(wait, move |_| {
            count.fetch_add(1, Ordering::SeqCst);
        });
        let (started, runs) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            started.send(()).unwrap();
            sink(Event::PauseChanged);
            sink(Event::SetupRecord);
        });
        runs.recv().unwrap();
        assert_eq!(handled.load(Ordering::SeqCst), 0);
        // The setup is done with it, or failed: both let go of the other end.
        drop(managed);
        thread.join().unwrap();
        assert_eq!(handled.load(Ordering::SeqCst), 2);
    }
}
