//! What the core tells ([`Event`]), as the windows and the menu bar icon get it.

use std::cell::Cell;
use std::sync::mpsc::Receiver;

use notedown_app_core::app::{Event, Sink};
use serde_json::{Value, to_value};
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
    let wait = move || until_managed(&managed);
    once_managed(wait, move |event| {
        if let Event::Status(status) = &event {
            let kind = tray_icon_for(&status.attention);
            if kind != icon.replace(kind) {
                tray::set_icon(&app, kind);
            }
        }
        emit(&app, &event);
    })
}

/// Returns when the sender of `managed` is dropped (a setup that failed drops it too), at once
/// from then on. Nothing is ever sent.
fn until_managed(managed: &Receiver<()>) {
    let _ = managed.recv();
}

/// `handle` for every event, each one after `wait` ([`until_managed`]).
fn once_managed(wait: impl Fn() + Send + 'static, handle: impl Fn(Event) + Send + 'static) -> Sink {
    Box::new(move |event| {
        wait();
        handle(event);
    })
}

/// Sends `event` to its windows, or builds the tray menu again.
fn emit(app: &AppHandle, event: &Event) {
    let (windows, name, payload) = match route(event) {
        Ok(Some(routed)) => routed,
        Ok(None) => {
            tray::set_menu(app);
            return;
        }
        Err(_) => {
            // Not why: the error can name a part of the event, which can be handwriting.
            eprintln!("notedown: an event was lost, it could not be written as JSON");
            return;
        }
    };
    if windows == WindowKind::ALL {
        let _ = app.emit(name, payload);
        return;
    }
    for window in windows {
        let _ = app.emit_to(window.label(), name, payload.clone());
    }
}

/// The windows of an event, its name there and what it carries.
type Routed = (Vec<WindowKind>, &'static str, Value);

/// The windows that get `event`, its name there and what it carries; `None` for
/// [`Event::PauseChanged`], which only the tray menu follows, and for [`Event::Address`], which
/// this app never asks for. The handwriting goes to the
/// settings window alone: its events hold texts and strokes.
fn route(event: &Event) -> serde_json::Result<Option<Routed>> {
    let all = || WindowKind::ALL.to_vec();
    Ok(Some(match event {
        Event::Status(status) => (all(), STATUS_EVENT, to_value(status)?),
        Event::Process { kind, state } => (
            all(),
            PROCESS_STATE_EVENT,
            object([
                ("kind", to_value(kind.name())?),
                ("state", to_value(state)?),
            ]),
        ),
        Event::Library(event) => (vec![WindowKind::Library], LIBRARY_EVENT, to_value(event)?),
        Event::Notes(changed) => (
            vec![WindowKind::Panel, WindowKind::Library],
            NOTES_EVENT,
            to_value(changed)?,
        ),
        Event::Model(event) => {
            let (name, payload) = match event {
                ModelEvent::Progress(progress) => (MODEL_PROGRESS_EVENT, to_value(progress)?),
                ModelEvent::Ready(state) => (MODEL_READY_EVENT, to_value(state)?),
                ModelEvent::Failed { text } => {
                    (MODEL_FAILED_EVENT, object([("text", to_value(text)?)]))
                }
            };
            (all(), name, payload)
        }
        Event::Hand(event) => {
            let (name, payload) = event.payload()?;
            (vec![WindowKind::Settings], name, payload)
        }
        Event::Job(event) => {
            let (name, payload) = match event {
                JobEvent::Progress(progress) => (SETUP_JOB_PROGRESS_EVENT, to_value(progress)?),
                JobEvent::Done(result) => (SETUP_JOB_DONE_EVENT, to_value(result)?),
                JobEvent::Failed { kind, text } => (
                    SETUP_JOB_FAILED_EVENT,
                    object([("kind", to_value(kind)?), ("text", to_value(text)?)]),
                ),
                JobEvent::Paused { kind } => {
                    (SETUP_JOB_PAUSED_EVENT, object([("kind", to_value(kind)?)]))
                }
            };
            (all(), name, payload)
        }
        Event::SetupRecord => (all(), SETUP_RECORD_EVENT, Value::Null),
        Event::PauseChanged | Event::Address(_) => return Ok(None),
    }))
}

/// A JSON object. `json!` panics where a value cannot be written; [`route`] gives the error.
fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::from_iter(fields)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    use serde_json::json;

    use super::*;
    use crate::hand::{HandEvent, HandJob, HandState, Learned};
    use crate::import_job::{JobKind, JobProgress, JobResult};
    use crate::library::{Binding, LibraryEvent, LibraryState, StateView};
    use crate::model::{ModelState, Progress};
    use crate::notes::NotesChanged;
    use crate::process::ChildKind;
    use crate::supervisor::ChildState;
    use WindowKind::{Library, Panel, Settings};
    use notedown_app_core::test_procs::HANG_GUARD;

    const EVERYWHERE: [WindowKind; 3] = [Panel, Library, Settings];

    #[track_caller]
    fn goes(event: Event, windows: &[WindowKind], name: &str, payload: serde_json::Value) {
        let routed = route(&event).unwrap();
        assert_eq!(routed, Some((windows.to_vec(), name, payload)));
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
        goes(
            Event::Hand(HandEvent::Done {
                job: HandJob::Learn,
                status: HandState::for_test(json!({ "base": true })),
                learned: Some(Learned {
                    used: 3,
                    readable: 1,
                    words: 2,
                }),
            }),
            &[Settings],
            "hand-done",
            json!({
                "job": "learn",
                "status": { "base": true, "running": null },
                "learned": { "used": 3, "readable": 1, "words": 2 },
            }),
        );
    }

    /// A state that is no JSON object cannot be written into one.
    #[test]
    fn an_event_that_cannot_be_written_is_an_error_and_no_panic() {
        let event = Event::Hand(HandEvent::Done {
            job: HandJob::Look,
            status: HandState::for_test(json!("no object")),
            learned: None,
        });
        assert!(route(&event).is_err());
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
            Event::Library(LibraryEvent::Relist {
                leave: true,
                binding: Binding::default(),
            }),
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
            Event::Model(ModelEvent::Progress(Progress {
                file: "a.gguf".into(),
                done: 1,
                total: 2,
            })),
            &EVERYWHERE,
            "model-progress",
            json!({ "file": "a.gguf", "done": 1, "total": 2 }),
        );
        goes(
            Event::Model(ModelEvent::Ready(ModelState {
                installed: true,
                size_bytes: 3,
                folder: Some("/models".into()),
                files: vec!["a.gguf".into()],
                pulling: false,
                progress: None,
                problem: None,
                old_files: false,
                old_bytes: 0,
            })),
            &EVERYWHERE,
            "model-ready",
            json!({
                "installed": true, "sizeBytes": 3, "folder": "/models", "files": ["a.gguf"],
                "pulling": false, "progress": null, "problem": null,
                "oldFiles": false, "oldBytes": 0
            }),
        );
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
                checked: None,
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
        assert!(route(&Event::PauseChanged).unwrap().is_none());
        assert!(route(&Event::Address(Box::default())).unwrap().is_none());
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
        let (waits, waiting) = mpsc::channel();
        let sink = once_managed(
            move || {
                waits.send(()).unwrap();
                until_managed(&wait);
            },
            move |_| {
                count.fetch_add(1, Ordering::SeqCst);
            },
        );
        let thread = std::thread::spawn(move || {
            sink(Event::PauseChanged);
            sink(Event::SetupRecord);
        });
        // The first event is at its wait: a sink that handles it before has done so by now, and
        // one that does not wait never says so.
        waiting.recv_timeout(HANG_GUARD).expect("it does not wait");
        assert_eq!(handled.load(Ordering::SeqCst), 0);
        // The setup is done with it, or failed: both let go of the other end.
        drop(managed);
        thread.join().unwrap();
        assert_eq!(handled.load(Ordering::SeqCst), 2);
    }
}
