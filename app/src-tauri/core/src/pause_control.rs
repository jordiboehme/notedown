//! The OCR pause at work: a pause, a resume and the end of a timed pause save the config and
//! start the pipeline again.

use std::sync::Arc;
use std::time::Duration;

use crate::import_job;
use crate::menu_model::{self, TrayEntry};
use crate::pause::{self, OcrPause, PauseChoice};
use crate::processes::Processes;
use crate::state::ConfigState;

/// Starts the pipeline again when its arguments changed (another Markdown folder, or another
/// account: the folder belongs to it), on a thread that nobody waits for: the stop of the old
/// pipeline can take its grace. The config is read inside the start's lock, so the newest wins.
///
/// `server` is the command's use of the server ([`import_job::ImportJobs::use_server`]): it lasts
/// until the relaunch is over, so no import stops the children in the middle of it.
pub fn relaunch_pipeline(
    config: &ConfigState,
    processes: &Arc<Processes>,
    server: import_job::UseGuard,
) {
    let reader = config.reader();
    let processes = processes.clone();
    std::thread::spawn(move || {
        processes.relaunch_pipeline_with(|| reader.current());
        drop(server);
    });
}

/// Pauses the OCR (`choice` at `now_ms`): saves the pause, then kills the pipeline at once on a
/// thread of its own. While an import holds the server, only the pause is saved: the import's
/// own start of the children reads it. A new choice during a pause only moves its end.
pub fn pause_ocr_with(
    config: &ConfigState,
    processes: &Arc<Processes>,
    server: &import_job::ServerUse,
    choice: PauseChoice,
    now_ms: u64,
) -> Result<(), String> {
    config.set_ocr_pause(Some(pause::pause_for(choice, now_ms)))?;
    relaunch_unless_held(config, processes, server);
    Ok(())
}

/// Ends the OCR pause: clears it, then starts the pipeline on a thread of its own, as
/// [`pause_ocr_with`] does. True when there was one: the end of a timed pause can come first.
pub fn resume_ocr_with(
    config: &ConfigState,
    processes: &Arc<Processes>,
    server: &import_job::ServerUse,
) -> Result<bool, String> {
    let ended = config.end_ocr_pause()?;
    relaunch_unless_held(config, processes, server);
    Ok(ended)
}

/// Ends a timed pause whose end came by `now_ms`, as [`resume_ocr_with`] does. True when it
/// ended one.
pub fn end_expired_pause_with(
    config: &ConfigState,
    processes: &Arc<Processes>,
    server: &import_job::ServerUse,
    now_ms: u64,
) -> Result<bool, String> {
    let ended = config.clear_expired_pause(now_ms)?;
    if ended {
        relaunch_unless_held(config, processes, server);
    }
    Ok(ended)
}

/// The longest time between two looks at a timed pause. Its end is a time of the wall clock, and
/// the wait does not count the time the Mac sleeps. The app says when the Mac woke
/// ([`AppCore::clock_moved`](crate::app::AppCore::clock_moved)); without that word, and after
/// somebody set the clock, the watch looks again at most this long after it.
pub const LOOK_EVERY: Duration = Duration::from_secs(30);

/// The time to the next look at `pause`: to its end, at most [`LOOK_EVERY`]. Zero when the end
/// came. `None` without a timed pause: nothing ends by itself.
pub fn next_look(pause: Option<&OcrPause>, now_ms: u64) -> Option<Duration> {
    let until = pause?.until_ms?;
    Some(Duration::from_millis(until.saturating_sub(now_ms)).min(LOOK_EVERY))
}

/// The [`next_look`] after a tick at `now_ms` that left `pause` in the config. One whose end came
/// by then could not be cleared: the next try is [`LOOK_EVERY`] later, not at once.
pub fn look_again(pause: Option<&OcrPause>, now_ms: u64) -> Option<Duration> {
    next_look(pause, now_ms).map(|wait| if wait.is_zero() { LOOK_EVERY } else { wait })
}

/// What one tick of the pause watch did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PauseTick {
    /// No pause ended: none is set, it still holds, or its end was handled before.
    Holds,
    /// The pause ended: it was cleared and the pipeline starts.
    Ended,
    /// The pause ended, but its clear could not be saved (why): the pipeline starts anyway,
    /// as the plan treats an ended pause as over.
    EndedNotSaved(String),
}

/// The pause watch: [`end_expired_pause_with`] on each tick. An ended pause whose clear cannot
/// be saved (a full disk, a folder that cannot be written) is handled once: the pipeline starts
/// and the failure is told once, not on every tick. Later ticks try the clear again.
#[derive(Default)]
pub struct PauseWatch {
    /// The ended pause whose clear failed and was already handled.
    not_saved: Option<OcrPause>,
}

impl PauseWatch {
    /// A watch that starts after the start's own clear of `pause` failed and was told: its
    /// ticks do not tell that failure again.
    pub fn after_failed_clear(pause: Option<OcrPause>) -> Self {
        Self { not_saved: pause }
    }

    pub fn tick(
        &mut self,
        config: &ConfigState,
        processes: &Arc<Processes>,
        server: &import_job::ServerUse,
        now_ms: u64,
    ) -> PauseTick {
        match end_expired_pause_with(config, processes, server, now_ms) {
            Ok(true) => {
                self.not_saved = None;
                PauseTick::Ended
            }
            Ok(false) => PauseTick::Holds,
            Err(why) => {
                let ended = config.current().ocr_pause;
                if ended.is_some() && ended == self.not_saved {
                    return PauseTick::Holds;
                }
                self.not_saved = ended;
                relaunch_unless_held(config, processes, server);
                PauseTick::EndedNotSaved(why)
            }
        }
    }
}

/// [`relaunch_pipeline`] while no import holds the server.
fn relaunch_unless_held(
    config: &ConfigState,
    processes: &Arc<Processes>,
    server: &import_job::ServerUse,
) {
    if let Ok(server) = server.try_use() {
        relaunch_pipeline(config, processes, server);
    }
}

/// What the pause controls ask of the app: show the Pause OCR menu, pause, resume. The app's
/// side shows the native menu and calls [`AppCore`](crate::app::AppCore); the tests use a fake.
pub trait OcrPauseControl {
    /// Pops up `items` at `at` (logical points of the window), or at the pointer.
    fn popup(&self, items: &[TrayEntry], at: Option<(f64, f64)>) -> Result<(), String>;
    fn pause(&self, choice: PauseChoice) -> Result<(), String>;
    fn resume(&self) -> Result<(), String>;
}

/// Shows the Pause OCR menu at `x`, `y` (CSS pixels of the window: under the pressed button),
/// with the tray's Pause OCR items. A point off the window is moved onto it; one that is not a
/// number shows the menu at the pointer.
pub fn panel_pause_menu_with(control: &impl OcrPauseControl, x: f64, y: f64) -> Result<(), String> {
    let at = (x.is_finite() && y.is_finite()).then(|| (x.max(0.0), y.max(0.0)));
    control.popup(&menu_model::pause_items(), at)
}

/// The pick of menu item `id`: pauses for its choice, `None` when `id` is no pause item. The
/// tray's submenu and the panel's menu both end here (the app's menu handler).
pub fn pause_pick_with(control: &impl OcrPauseControl, id: &str) -> Option<Result<(), String>> {
    menu_model::pause_choice(id).map(|choice| control.pause(choice))
}

/// Resume OCR Now in the panel.
pub fn panel_ocr_resume_with(control: &impl OcrPauseControl) -> Result<(), String> {
    control.resume()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::config::{self, AppConfig};
    use crate::processes::tests::{NOW, Rig, pause, running_pid, wait_until};
    use crate::supervisor::ChildState;

    const MIN: u64 = 60_000;

    /// A Local setup that runs, its config saved in the rig's folder.
    fn running(rig: &Rig) -> (ConfigState, Arc<Processes>) {
        rig.listen_on(crate::probe::test_server::free_port());
        let config_dir = rig.dir.path().join("config");
        config::save(&config_dir, &rig.config()).unwrap();
        let state = ConfigState::load(config_dir);
        let p = Arc::new(rig.paused_processes());
        p.start_with(|| state.current());
        running_pid(p.server());
        running_pid(p.pipeline());
        (state, p)
    }

    /// Waits until no command uses the server: the relaunch on its thread is over.
    fn relaunched(server: &import_job::ServerUse) {
        assert!(
            wait_until(|| server.hold_for_test().is_some()),
            "the relaunch does not end"
        );
    }

    #[test]
    fn without_a_timed_pause_nothing_waits_for_its_end() {
        assert_eq!(next_look(None, NOW), None);
        assert_eq!(next_look(pause(None).as_ref(), NOW), None);
        assert_eq!(look_again(None, NOW), None);
        assert_eq!(look_again(pause(None).as_ref(), NOW), None);
    }

    /// A Mac that slept over the end, and a clock that was set back, are looked at soon.
    #[test]
    fn a_long_pause_is_looked_at_twice_a_minute() {
        let half = Some(Duration::from_secs(30));
        for left in [30_000, 30_001, 60 * MIN, 48 * 60 * MIN] {
            let p = pause(Some(NOW + left));
            assert_eq!(next_look(p.as_ref(), NOW), half, "{left}");
            assert_eq!(look_again(p.as_ref(), NOW), half, "{left}");
        }
    }

    #[test]
    fn a_short_rest_is_waited_out_exactly() {
        for left in [1, 4_000, 29_999] {
            let p = pause(Some(NOW + left));
            let want = Some(Duration::from_millis(left));
            assert_eq!(next_look(p.as_ref(), NOW), want);
            assert_eq!(look_again(p.as_ref(), NOW), want);
        }
    }

    /// The first look comes at once. After it, an ended pause is one that could not be cleared.
    #[test]
    fn an_end_that_is_not_saved_is_tried_again_later() {
        for over in [0, 1, 60 * MIN] {
            let p = pause(Some(NOW - over));
            assert_eq!(next_look(p.as_ref(), NOW), Some(Duration::ZERO));
            assert_eq!(look_again(p.as_ref(), NOW), Some(LOOK_EVERY));
        }
    }

    #[test]
    fn a_pause_is_saved_and_kills_the_pipeline_and_a_resume_starts_it() {
        let rig = Rig::new();
        rig.trap_term();
        let (state, p) = running(&rig);
        rig.wait_ready();
        let server = import_job::ServerUse::default();

        pause_ocr_with(&state, &p, &server, PauseChoice::FiveMinutes, NOW).unwrap();
        let saved = Some(OcrPause {
            until_ms: Some(NOW + 5 * MIN),
        });
        assert_eq!(state.current().ocr_pause, saved);
        assert_eq!(config::load(&state.dir).ocr_pause, saved);
        relaunched(&server);
        assert_eq!(p.pipeline().state(), ChildState::Stopped);
        assert!(!rig.got_term(), "the pipeline got a SIGTERM");
        assert_eq!(rig.pipeline_spawns(), 1);

        // Another choice during the pause only moves its end.
        pause_ocr_with(&state, &p, &server, PauseChoice::UntilResumed, NOW).unwrap();
        assert_eq!(state.current().ocr_pause, pause(None));
        relaunched(&server);
        assert_eq!(p.pipeline().state(), ChildState::Stopped);

        resume_ocr_with(&state, &p, &server).unwrap();
        assert_eq!(state.current().ocr_pause, None);
        assert_eq!(config::load(&state.dir).ocr_pause, None);
        relaunched(&server);
        running_pid(p.pipeline());
        assert_eq!(rig.pipeline_spawns(), 2);
        p.stop_all();
    }

    #[test]
    fn a_pause_and_a_resume_show_in_the_tray_menu() {
        // The panel's commands and the tray menu share pause_ocr_with and resume_ocr_with;
        // the tray menu is built again from the saved pause (pause_changed). Nothing runs:
        // only the config and the menu are looked at, at the fixed NOW.
        let rig = Rig::new();
        let config_dir = rig.dir.path().join("config");
        config::save(&config_dir, &rig.config()).unwrap();
        let state = ConfigState::load(config_dir);
        let p = Arc::new(rig.paused_processes());
        let server = import_job::ServerUse::default();
        let menu = |state: &ConfigState| {
            crate::menu_model::tray_entries(state.current().ocr_pause.as_ref(), NOW, |_| {
                "14:32".to_owned()
            })
        };
        let resume = crate::menu_model::TrayEntry::Item {
            id: crate::menu_model::RESUME_OCR_ID.to_owned(),
            text: "Resume OCR Now".to_owned(),
            enabled: true,
        };
        let line = |text: &str| crate::menu_model::TrayEntry::Item {
            id: crate::menu_model::PAUSE_STATUS_ID.to_owned(),
            text: text.to_owned(),
            enabled: false,
        };

        pause_ocr_with(&state, &p, &server, PauseChoice::OneMinute, NOW).unwrap();
        assert!(menu(&state).contains(&line("OCR paused until 14:32")));
        assert!(menu(&state).contains(&resume));
        pause_ocr_with(&state, &p, &server, PauseChoice::UntilResumed, NOW).unwrap();
        assert!(menu(&state).contains(&line("OCR paused")));
        resume_ocr_with(&state, &p, &server).unwrap();
        assert!(!menu(&state).contains(&resume));
        assert_eq!(config::load(&state.dir).ocr_pause, None);
        relaunched(&server);
    }

    #[test]
    fn a_pause_during_an_import_only_saves() {
        let rig = Rig::new();
        let (state, p) = running(&rig);
        let pid = running_pid(p.pipeline());
        let server = import_job::ServerUse::default();
        let import = server.hold_for_test().unwrap();

        pause_ocr_with(&state, &p, &server, PauseChoice::OneHour, NOW).unwrap();
        assert_eq!(
            config::load(&state.dir).ocr_pause,
            pause(Some(NOW + 60 * MIN))
        );
        // Nothing was relaunched: the import stops the children itself.
        assert_eq!(running_pid(p.pipeline()), pid);
        assert_eq!(rig.pipeline_spawns(), 1);

        // The import's own start reads the saved pause.
        drop(import);
        p.start_with(|| state.current());
        running_pid(p.server());
        assert_eq!(p.pipeline().state(), ChildState::Stopped);
        assert_eq!(rig.pipeline_spawns(), 1);
        p.stop_all();
    }

    #[test]
    fn a_pause_ends_at_its_time() {
        let rig = Rig::new();
        let (state, p) = running(&rig);
        let server = import_job::ServerUse::default();
        pause_ocr_with(&state, &p, &server, PauseChoice::OneMinute, NOW).unwrap();
        relaunched(&server);
        assert_eq!(p.pipeline().state(), ChildState::Stopped);

        // Before its time: nothing changes.
        assert_eq!(
            end_expired_pause_with(&state, &p, &server, NOW + MIN - 1),
            Ok(false)
        );
        assert!(state.current().ocr_pause.is_some());
        // At its time it is cleared and the pipeline starts.
        rig.set_now(NOW + MIN);
        assert_eq!(
            end_expired_pause_with(&state, &p, &server, NOW + MIN),
            Ok(true)
        );
        assert_eq!(config::load(&state.dir).ocr_pause, None);
        relaunched(&server);
        running_pid(p.pipeline());
        assert_eq!(rig.pipeline_spawns(), 2);
        // Once.
        assert_eq!(
            end_expired_pause_with(&state, &p, &server, NOW + MIN),
            Ok(false)
        );
        p.stop_all();
    }

    #[test]
    fn a_timed_pause_whose_clear_is_not_saved_still_ends_once() {
        let rig = Rig::new();
        rig.listen_on(crate::probe::test_server::free_port());
        let config_dir = rig.dir.path().join("config");
        config::save(&config_dir, &rig.config()).unwrap();
        // A config folder that cannot be written once `broken` is set (a full disk).
        let broken = Arc::new(AtomicBool::new(false));
        let fails = broken.clone();
        let state = ConfigState::load_with(
            config_dir,
            Arc::new(move |dir: &Path, c: &AppConfig| {
                if fails.load(Ordering::SeqCst) {
                    return Err(std::io::Error::other("the disk is full"));
                }
                config::save(dir, c)
            }),
        );
        let p = Arc::new(rig.paused_processes());
        p.start_with(|| state.current());
        running_pid(p.server());
        running_pid(p.pipeline());
        let server = import_job::ServerUse::default();
        pause_ocr_with(&state, &p, &server, PauseChoice::OneMinute, NOW).unwrap();
        relaunched(&server);
        assert_eq!(p.pipeline().state(), ChildState::Stopped);

        broken.store(true, Ordering::SeqCst);
        let mut watch = PauseWatch::default();
        // Before its end: nothing.
        assert_eq!(
            watch.tick(&state, &p, &server, NOW + MIN - 1),
            PauseTick::Holds
        );
        // At its end the clear fails, but the pipeline starts: the pause is over.
        rig.set_now(NOW + MIN);
        let first = watch.tick(&state, &p, &server, NOW + MIN);
        assert!(
            matches!(&first, PauseTick::EndedNotSaved(why) if why.contains("the disk is full")),
            "{first:?}"
        );
        relaunched(&server);
        running_pid(p.pipeline());
        assert_eq!(rig.pipeline_spawns(), 2);
        // The next ticks say nothing more: the failure is told once per pause.
        assert_eq!(
            watch.tick(&state, &p, &server, NOW + MIN + 1_000),
            PauseTick::Holds
        );
        assert!(
            state.current().ocr_pause.is_some(),
            "the clear was not saved"
        );

        // Once the folder can be written, the next tick clears it; the pipeline runs on.
        broken.store(false, Ordering::SeqCst);
        assert_eq!(
            watch.tick(&state, &p, &server, NOW + MIN + 2_000),
            PauseTick::Ended
        );
        relaunched(&server);
        assert_eq!(config::load(&state.dir).ocr_pause, None);
        running_pid(p.pipeline());
        assert_eq!(rig.pipeline_spawns(), 2);
        p.stop_all();
    }

    mod panel_pause {
        use super::*;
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
            // which the app gives to `AppCore::pause_ocr`.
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
