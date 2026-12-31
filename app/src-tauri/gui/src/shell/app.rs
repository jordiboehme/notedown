//! The program: what starts in which order, and the frames of eframe.

use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Ui, ViewportBuilder, ViewportCommand};
#[cfg(feature = "fake")]
use notedown_app_core::app::Event;
use notedown_app_core::supervisor::Clock;
use objc2::MainThreadMarker;

use super::autostart::AtLogin;
use super::engine::Engine;
use super::inbox::{Inbox, Message};
use super::single::{First, Own, Place, WAITS, start_as_one};
use super::start::{Build, Places, Start, what_to_start};
use super::state::{Parts, SMALL_TITLE, State};
use super::told::Told;
use super::{dialogs, mac};
use crate::worker::{Events, quiet_all_panics};
use crate::{metrics, motion, theme};

type StartEngine = Box<dyn FnOnce(Told) -> Result<Arc<dyn Engine>, String>>;

/// All in which a start with made-up notes differs from the real one.
pub struct Launch {
    pub places: Places,
    pub at_login: AtLogin,
    pub clock: Clock,
    pub engine: StartEngine,
    #[cfg(feature = "fake")]
    pub script: Option<Arc<crate::fake::FakeCore>>,
}

#[cfg(not(feature = "fake"))]
fn launch(start: Start) -> Result<Launch, String> {
    match start {
        Start::Real => super::real::launch(),
        Start::Fake { .. } => Err("This build has no made-up notes.".to_owned()),
    }
}

#[cfg(feature = "fake")]
fn launch(start: Start) -> Result<Launch, String> {
    use super::start::{fake_folder, temporary_folders};
    use crate::fake::FakeCore;

    let Start::Fake { folder, script } = start else {
        return Err("This build has only made-up notes.".to_owned());
    };
    let folder = fake_folder(&folder, &temporary_folders())?;
    let places = Places::within(&folder);
    places.make().map_err(|why| why.to_string())?;
    let clock = notedown_app_core::supervisor::system_clock();
    let core = Arc::new(FakeCore::new(places.clone(), clock.clone(), 400));
    Ok(Launch {
        at_login: AtLogin::new(&places.agents, folder.join("Notedown")),
        clock,
        script: script.then(|| core.clone()),
        engine: Box::new(move |told| {
            told.tell(Event::Status(Box::new(core.status())));
            told.tell(Event::Address(Box::new(core.address())));
            Ok(core)
        }),
        places,
    })
}

const NOT_STARTED: &str = "Notedown could not start.";

pub fn run() -> ExitCode {
    quiet_all_panics();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let program = std::env::current_exe().unwrap_or_default();
    let in_bundle = program
        .parent()
        .is_some_and(|folder| folder.ends_with("Contents/MacOS"));
    let launch = what_to_start(&args, Build::THIS, in_bundle).and_then(launch);
    let launch = match launch {
        Ok(launch) => launch,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    let place = Place {
        socket: launch.places.socket.clone(),
        lock: launch.places.config.join("app.lock"),
    };
    // Before all else: the core stops the children of an earlier run, and those of an app that runs look
    // the same.
    let own = match start_as_one(&place, WAITS) {
        First::Alone(own) => own,
        First::Handed | First::Runs => return ExitCode::SUCCESS,
    };
    match show(launch, own) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("notedown: {why}");
            if let Some(mtm) = MainThreadMarker::new() {
                dialogs::tell(NOT_STARTED, &why, mtm);
            }
            ExitCode::FAILURE
        }
    }
}

fn show(launch: Launch, own: Own) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(SMALL_TITLE)
            .with_inner_size([metrics::PANEL_W, metrics::PANEL_MIN_H])
            .with_visible(false)
            .with_active(false)
            .with_decorations(false)
            .with_resizable(false)
            // Its corners are round.
            .with_transparent(true)
            .with_always_on_top(),
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            builder
                .with_activation_policy(ActivationPolicy::Accessory)
                .with_default_menu(false)
                .with_activate_ignoring_other_apps(false);
        })),
        persist_window: false,
        ..Default::default()
    };
    let make = move |cc: &eframe::CreationContext<'_>| -> Result<Box<dyn eframe::App>, _> {
        Ok(Box::new(App::new(cc, launch, own)?))
    };
    eframe::run_native("Notedown", options, Box::new(make)).map_err(|why| why.to_string())
}

pub struct App {
    state: Arc<Mutex<State>>,
    inbox: Inbox,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, launch: Launch, own: Own) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("This is not the main thread.")?;
        let root = cc.winit_window().ok_or("macOS made no window.")?.clone();
        let ctx = cc.egui_ctx.clone();
        theme::install(&ctx);
        motion::follow(&ctx);
        let before = mac::Before::new(mtm)?;
        let inbox = mac::inbox();
        let to = inbox.clone();
        let guard = own.listen(move || to.send(Message::SecondStart));
        let events = Events::default();
        let engine = (launch.engine)(Told::new(ctx.clone(), events.clone(), inbox.clone()))?;
        let state = State::new(Parts {
            ctx: ctx.clone(),
            engine,
            events,
            inbox: inbox.clone(),
            clock: launch.clock.clone(),
            config: launch.places.config.clone(),
            at_login: launch.at_login.clone(),
        })?;
        let state = Arc::new(Mutex::new(state));
        mac::start(
            before,
            ctx,
            root,
            state.clone(),
            inbox.clone(),
            launch.clock,
            guard,
        )?;
        // It reads and can write a file.
        let at_login = launch.at_login;
        std::thread::spawn(move || {
            if let Err(why) = at_login.repair() {
                eprintln!("notedown: the start at login was not repaired: {why}");
            }
        });
        #[cfg(feature = "fake")]
        if let Some(core) = launch.script {
            super::script::start(launch.places, core);
        }
        Ok(Self { state, inbox })
    }
}

impl eframe::App for App {
    /// It runs for each frame of the small window, also when eframe draws nothing of it.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        #[cfg(feature = "fake")]
        super::script::count(super::script::Drawn::Nothing);
        super::state::hear_closed(ctx, &self.inbox);
        mac::with(mac::Mac::begins_frame);
    }

    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        mac::with(|mac| mac.add_keys(input));
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let Some(mut state) = super::state::lock(&self.state) else {
            return;
        };
        state.draw_small(ui);
        #[cfg(feature = "fake")]
        super::script::count(super::script::Drawn::Small);
        let viewports = state.viewports();
        drop(state);
        super::state::show_windows(&ctx, &self.state, viewports);
    }

    /// Behind the round corners of the small window there is nothing.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    /// Each way out ends here, also the one of macOS when the Mac shuts down.
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        mac::with(mac::Mac::quits);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.end_now();
        // Now the next start may begin.
        mac::with(mac::Mac::has_ended);
    }
}

#[cfg(test)]
mod tests {
    use eframe::App as _;
    use egui::{RawInput, ViewportEvent, ViewportInfo};

    use super::super::inbox::Window;
    use super::super::state::{library_id, settings_id};
    use super::*;
    use crate::fake::FakeCore;

    /// eframe draws no frame of a window in the Dock, so only the logic of the app can hear that it closes.
    #[test]
    fn the_app_hears_that_a_window_in_the_dock_closes() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::within(folder.path());
        places.make().unwrap();
        let clock = notedown_app_core::supervisor::system_clock();
        // The one of the state gets the answers of its threads. This one gets only what the logic says.
        let inbox = Inbox::new(|| {});
        let ctx = egui::Context::default();
        let state = State::new(Parts {
            ctx: ctx.clone(),
            engine: Arc::new(FakeCore::new(places.clone(), clock.clone(), 1)),
            events: Events::default(),
            inbox: Inbox::new(|| {}),
            clock,
            config: places.config,
            at_login: AtLogin::new(&places.agents, folder.path().join("Notedown")),
        });
        let mut app = App {
            state: Arc::new(Mutex::new(state.unwrap())),
            inbox: inbox.clone(),
        };
        let mut hears = |id, events| {
            let info = ViewportInfo {
                events,
                ..ViewportInfo::default()
            };
            let input = RawInput {
                viewports: [(id, info)].into_iter().collect(),
                ..RawInput::default()
            };
            let mut frame = eframe::Frame::_new_kittest();
            let _ = ctx.run_logic(&input, |ctx| app.logic(ctx, &mut frame));
            Vec::from(inbox.take())
        };
        assert!(hears(library_id(), vec![]).is_empty());
        let said = hears(library_id(), vec![ViewportEvent::Close]);
        assert!(matches!(said[..], [Message::Closed(Window::Library)]));
        let said = hears(settings_id(), vec![ViewportEvent::Close]);
        assert!(matches!(said[..], [Message::Closed(Window::Settings)]));
    }
}
