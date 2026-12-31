//! The library and the settings: opening, closing, and what they remember.

use std::sync::{Arc, Mutex};

use eframe::egui_glow::CallbackFn;
use egui::{
    Context, Id, PaintCallback, Rect, Sense, Ui, Vec2, ViewportBuilder, ViewportCommand,
    ViewportId, ViewportInfo,
};
use notedown_app_core::notify::LibraryAt;
use notedown_app_model::SettingsPage;
use notedown_app_model::actions::Item;
use notedown_app_model::command::Command;
use notedown_app_model::library::Library;
use notedown_app_model::memory::{ColumnsMemory, Frame};

use super::super::inbox::{Inbox, Message, Window};
use super::super::panel_place::{Why, spot};
#[cfg(feature = "fake")]
use super::super::script;
use super::super::windows::Wanted;
use super::{Effect, State, World, library_id, lock, settings_id};
use crate::library::{Action, Around, Columns, Saved, pointer_in_window};
use crate::{library, metrics, settings};

pub const SMALL_TITLE: &str = "Notedown";
pub const LIBRARY_TITLE: &str = "Notedown Library";
pub const SETTINGS_TITLE: &str = "Notedown Settings";

/// The library while its window is there.
pub struct LibraryWindow {
    window: library::Window,
    /// Where it opened. macOS moves a window when this changes, so it does not.
    place: Option<Frame>,
    frame: Option<Frame>,
    pub is_seen: bool,
    is_new: bool,
    /// Whether the open note could be saved in the last frame.
    can_save: bool,
}

pub struct SettingsWindow {
    window: settings::Window,
    place: Option<Frame>,
    frame: Option<Frame>,
    pub is_seen: bool,
    is_new: bool,
}

impl SettingsWindow {
    #[cfg(test)]
    pub fn window(&self) -> &settings::Window {
        &self.window
    }
}

impl LibraryWindow {
    #[cfg(test)]
    pub fn library(&self) -> &Library {
        self.window.library()
    }

    #[cfg(test)]
    pub fn stands_at(&mut self, frame: Frame) {
        self.frame = Some(frame);
    }

    pub(super) fn note_to_save(&self) -> Option<Item> {
        self.window.library().note_to_save()
    }
}

impl State {
    pub(super) fn is_open(&self, window: Window) -> bool {
        match window {
            Window::Library => self.library.is_some(),
            Window::Settings => self.settings.is_some(),
        }
    }

    /// The window that a click in the Dock brings to the front.
    pub(super) fn last_window(&self) -> Option<Window> {
        self.was_in_front
            .into_iter()
            .chain([Window::Library, Window::Settings])
            .find(|window| self.is_open(*window))
    }

    /// Does something with the open library, and asks for its next frame.
    pub(super) fn act(&mut self, act: impl FnOnce(&mut Library) -> Vec<Command>) {
        if let Some(open) = &mut self.library {
            open.window.act(act);
            self.ctx.request_repaint_of(library_id());
        }
    }

    pub(super) fn open_library(
        &mut self,
        at: Option<LibraryAt>,
        world: &World,
        out: &mut Vec<Effect>,
    ) {
        self.hide_small(false, world.now, out);
        if self.library.is_some() {
            self.act(|library| library.open_at(at));
            self.engine.library_again();
            return out.push(Effect::Front(Window::Library));
        }
        let saved = Saved {
            memory: self.memory.library.clone(),
            columns: columns_of(&self.memory.columns),
        };
        let account = self.engine.account();
        let window = library::Window::open(
            self.engine.clone(),
            &self.events,
            self.ctx.clone(),
            library_id(),
            saved,
            account.as_deref(),
        );
        let mut window = match window {
            Ok(window) => window,
            Err(text) => {
                return out.push(Effect::Alert {
                    title: "Notedown",
                    text,
                });
            }
        };
        window.act(|library| library.open_at(at));
        let wanted = Wanted {
            saved: self.memory.library_frame,
            first: metrics::LIBRARY_SIZE,
            least: metrics::LIBRARY_MIN,
        };
        self.library = Some(LibraryWindow {
            window,
            place: place(wanted, world),
            frame: None,
            is_seen: true,
            is_new: true,
            can_save: false,
        });
        self.look();
        self.opened(out);
    }

    pub(super) fn open_settings(
        &mut self,
        page: Option<SettingsPage>,
        world: &World,
        out: &mut Vec<Effect>,
    ) {
        self.hide_small(false, world.now, out);
        self.config_changed(out);
        if self.settings.is_some() {
            let page = page.unwrap_or(self.pages.page());
            let asks = self.pages.show(page);
            self.at_page(page);
            self.do_asks(asks, out);
            self.ctx.request_repaint_of(settings_id());
            return out.push(Effect::Front(Window::Settings));
        }
        let page = page.unwrap_or(self.memory.settings_page);
        self.at_page(page);
        let asks = self.pages.open(page);
        self.do_asks(asks, out);
        let wanted = Wanted {
            saved: self.memory.settings_frame,
            first: metrics::SETTINGS_SIZE,
            least: metrics::SETTINGS_MIN,
        };
        self.settings = Some(SettingsWindow {
            window: settings::Window::default(),
            place: place(wanted, world),
            frame: None,
            is_seen: true,
            is_new: true,
        });
        self.look_at_settings();
        self.opened(out);
    }

    fn opened(&mut self, out: &mut Vec<Effect>) {
        // First the Dock icon, so that the window comes to the front with its menu.
        out.extend([Effect::Dock(true), Effect::Windows]);
        self.tell_core(false);
    }

    pub(super) fn close(&mut self, window: Window, out: &mut Vec<Effect>) {
        if !self.is_open(window) {
            return;
        }
        match window {
            Window::Library => self.close_library(),
            Window::Settings => self.close_settings(),
        }
        if self.in_front == Some(window) {
            self.in_front = None;
        }
        self.write_memory();
        out.push(Effect::Windows);
        if self.last_window().is_none() {
            out.push(Effect::Dock(false));
        }
        out.push(Effect::GiveBackMemory);
        self.tell_core(false);
        self.save_item(out);
    }

    /// What it shows goes with it: the note, the pictures and their threads.
    pub(super) fn close_library(&mut self) {
        let Some(open) = self.library.take() else {
            return;
        };
        let saved = open.window.close(&mut self.work, &self.files);
        self.memory.library = saved.memory;
        self.memory.columns = memory_of(&saved.columns);
        self.memory.library_frame = open.frame.or(self.memory.library_frame);
        self.can_save = false;
    }

    pub(super) fn close_settings(&mut self) {
        if let Some(mut open) = self.settings.take() {
            open.window.close(&self.ctx);
            self.memory.settings_frame = open.frame.or(self.memory.settings_frame);
            self.drop_settings_dialog();
            self.pages.closed();
        }
    }

    pub(super) fn seen(&mut self, window: Window, is_seen: bool, world: &World) {
        match window {
            Window::Library => {
                let Some(open) = &mut self.library else {
                    return;
                };
                if std::mem::replace(&mut open.is_seen, is_seen) == is_seen {
                    return;
                }
                self.act(|library| library.visible(is_seen, world.now_ms));
                if is_seen {
                    self.look();
                }
            }
            Window::Settings => {
                if let Some(open) = &mut self.settings
                    && !std::mem::replace(&mut open.is_seen, is_seen)
                {
                    self.draw_settings_again();
                    self.look_at_settings();
                }
            }
        }
        self.tell_core(false);
    }

    /// The jobs of the app go on with and without a window.
    pub(super) fn take_files(&mut self, now_ms: u64) {
        let answers: Vec<_> = self.files.answers().collect();
        let has_news = !answers.is_empty();
        for answer in answers {
            let next = answer.tell(&mut self.work, now_ms);
            self.files.run(next);
        }
        if self.library.is_none() {
            self.work.tick(now_ms);
            let told = self.work.tell(None);
            self.files.run(told.files);
        } else if has_news {
            self.ctx.request_repaint_of(library_id());
        }
    }

    // Drawing.

    /// The windows that have to be there, for the frame of the small one.
    pub fn viewports(&self) -> [Option<ViewportBuilder>; 2] {
        let library = self.library.as_ref();
        let library =
            library.map(|open| placed(open.place, metrics::LIBRARY_MIN).with_title(LIBRARY_TITLE));
        let settings = self.settings.as_ref();
        let settings = settings
            .map(|open| placed(open.place, metrics::SETTINGS_MIN).with_title(SETTINGS_TITLE));
        [library, settings]
    }

    /// The small window.
    pub fn draw_small(&mut self, ui: &mut Ui) {
        let is_first = !std::mem::replace(&mut self.small.had_frame, true);
        if !self.small.is_open {
            // eframe shows it after the first frame, whatever the options say.
            if is_first {
                ui.send_viewport_cmd(ViewportCommand::Visible(false));
            }
            return;
        }
        let shown = self.small.ui.show(ui, &self.view);
        if let Some(action) = shown.action {
            self.inbox.send(Message::Panel(action, shown.pause_menu_at));
        }
        if shown.height != self.small.height {
            return self.inbox.send(Message::PanelHeight(shown.height));
        }
        let area = Vec2::new(self.small.area.width as f32, self.small.area.height as f32);
        let is_ready = (ui.ctx().content_rect().size() - area).length() < metrics::PANEL_ROUNDING;
        let is_new = |(needs, _)| self.viewed >= needs;
        if is_ready && self.small.waits.is_some_and(is_new) {
            when_painted(ui, &self.inbox, Message::PanelPainted, self.viewed);
        }
    }

    pub fn draw_library(&mut self, ui: &mut Ui) {
        #[cfg(feature = "fake")]
        script::count(script::Drawn::Library);
        let Some(open) = &mut self.library else {
            return;
        };
        if ui.input(|input| input.viewport().close_requested()) {
            return self.inbox.send(Message::Closed(Window::Library));
        }
        open.frame = frame(ui).or(open.frame);
        moves_window(ui);
        let around = Around {
            now_ms: (self.clock)(),
            local: &self.local,
            status: &self.view,
            pointer: &pointer_in_window,
        };
        let actions = open.window.show(ui, &mut self.work, &self.files, &around);
        for action in actions {
            self.inbox.send(Message::Library(action));
        }
        let can_save = open.window.library().note_to_save().is_some();
        if std::mem::replace(&mut open.can_save, can_save) != can_save {
            self.inbox.send(Message::CanSave(can_save));
        }
        if std::mem::take(&mut open.is_new) {
            when_painted(ui, &self.inbox, Message::Painted, Window::Library);
        }
    }

    pub fn draw_settings(&mut self, ui: &mut Ui) {
        #[cfg(feature = "fake")]
        script::count(script::Drawn::Settings);
        let Some(open) = &mut self.settings else {
            return;
        };
        if ui.input(|input| input.viewport().close_requested()) {
            return self.inbox.send(Message::Closed(Window::Settings));
        }
        open.frame = frame(ui).or(open.frame);
        moves_window(ui);
        let around = settings::Around {
            words: &self.words,
            opens_with: self.memory.opens_with,
            now_ms: (self.clock)(),
            local: &self.local,
        };
        for action in open.window.show(ui, &mut self.pages, &around) {
            self.inbox.send(Message::Settings(action));
        }
        if std::mem::take(&mut open.is_new) {
            when_painted(ui, &self.inbox, Message::Painted, Window::Settings);
        }
        // Another page can have the address.
        self.needs_address();
        self.at_page(self.pages.page());
    }

    /// The settings come back at this page, also after a crash.
    fn at_page(&mut self, page: SettingsPage) {
        if std::mem::replace(&mut self.memory.settings_page, page) != page {
            self.write_memory();
        }
    }

    pub(super) fn library_asks(&mut self, action: Action, world: &World, out: &mut Vec<Effect>) {
        match action {
            Action::OpenSettings(page) => self.open_settings(page, world, out),
            Action::OpenSmallWindow => {
                if !self.small.is_open {
                    self.show_small(Why::Asked(world.mouse), world, out);
                }
            }
            Action::AddFiles(folder) => self.ask_files(folder, out),
            Action::SaveMarkdown(item) => self.save_text(&item, false, out),
            Action::SavePdf(place) => self.save_pdf(place),
            Action::Page(page) => self.page(page, out),
            Action::OpenLink(address) => {
                let lost = || Message::Failed(NOT_OPENED.to_owned());
                self.worker.run_or_not(lost, move |engine| {
                    engine
                        .open_link(address.as_str())
                        .err()
                        .map(Message::Failed)
                });
            }
        }
    }
}

/// Makes the windows that have to be there. Each draws itself, also when the small one does not.
pub fn show_windows(
    ctx: &Context,
    state: &Arc<Mutex<State>>,
    [library, settings]: [Option<ViewportBuilder>; 2],
) {
    let show = |id, builder: Option<ViewportBuilder>, draw: fn(&mut State, &mut Ui)| {
        if let Some(builder) = builder {
            let state = state.clone();
            ctx.show_viewport_deferred(id, builder, move |ui, _| {
                if let Some(mut state) = lock(&state) {
                    draw(&mut state, ui);
                }
            });
        }
    };
    show(library_id(), library, State::draw_library);
    show(settings_id(), settings, State::draw_settings);
}

/// Hears that a window in the Dock, or behind others, was closed. eframe draws no frame of it, so it cannot
/// say so itself. Call it for each frame of the small window, also when eframe draws nothing of that one.
pub fn hear_closed(ctx: &Context, inbox: &Inbox) {
    let closes = |id| {
        ctx.input_for(ViewportId::ROOT, |input| {
            let window = input.raw.viewports.get(&id);
            window.is_some_and(ViewportInfo::close_requested)
        })
    };
    for (window, id) in [
        (Window::Library, library_id()),
        (Window::Settings, settings_id()),
    ] {
        if closes(id) {
            inbox.send(Message::Closed(window));
        }
    }
}

pub const NOT_OPENED: &str = "The browser did not open.";

/// Sends the message after this frame is on the screen.
fn when_painted<T: Copy + Send + Sync + 'static>(
    ui: &Ui,
    inbox: &Inbox,
    message: fn(T) -> Message,
    what: T,
) {
    let inbox = inbox.clone();
    ui.painter().add(PaintCallback {
        rect: ui.max_rect(),
        // It is called while the frame is painted. The message is read after that.
        callback: Arc::new(CallbackFn::new(move |_, _| inbox.send(message(what)))),
    });
}

/// The empty parts of the bar on top move the window, and a double click makes it large, as the bar of
/// macOS does. Say it before the controls are drawn: the last one at a place gets the mouse.
fn moves_window(ui: &Ui) {
    let all = ui.max_rect();
    let bar = Rect::from_min_max(all.min, all.right_top() + Vec2::new(0.0, metrics::TOP_BAR));
    let bar = ui.interact(bar, Id::unique("title bar"), Sense::click_and_drag());
    if bar.double_clicked() {
        let is_large = ui.input(|input| input.viewport().maximized == Some(true));
        ui.send_viewport_cmd(ViewportCommand::Maximized(!is_large));
    } else if bar.drag_started() {
        ui.send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

fn place(wanted: Wanted, world: &World) -> Option<Frame> {
    let here = spot(&world.screens, None, Why::Asked(world.mouse));
    wanted.place(&world.screens, here.map_or(0, |here| here.screen))
}

fn placed(place: Option<Frame>, least: Vec2) -> ViewportBuilder {
    // The app draws below the bar of macOS, whose three buttons stay. `voice_over` shows the window.
    let builder = ViewportBuilder::default()
        .with_visible(false)
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    let Some(place) = place else {
        return builder.with_inner_size(least);
    };
    let size = Vec2::new(place.width, place.height);
    builder
        .with_position([place.x, place.y])
        .with_inner_size(size)
        // On a small screen it is smaller.
        .with_min_inner_size(least.min(size))
}

/// Where the window is. A window over the whole screen or in the Dock has no place of its own.
fn frame(ui: &Ui) -> Option<Frame> {
    ui.input(|input| {
        let window = input.viewport();
        if window.fullscreen == Some(true) || window.minimized == Some(true) {
            return None;
        }
        let (outer, inner) = (window.outer_rect?, window.inner_rect?);
        Some(Frame {
            x: outer.min.x,
            y: outer.min.y,
            width: inner.width(),
            height: inner.height(),
        })
    })
}

/// The sizes of the file, as far as the window can have them.
fn columns_of(memory: &ColumnsMemory) -> Columns {
    let usual = Columns::default();
    let within = |size: Option<f32>, usual: f32, least: f32, most: f32| {
        size.unwrap_or(usual).clamp(least, most)
    };
    Columns {
        sidebar: within(
            memory.sidebar,
            usual.sidebar,
            metrics::SIDEBAR_MIN,
            metrics::SIDEBAR_MAX,
        ),
        list: within(
            memory.list,
            usual.list,
            metrics::LIST_MIN,
            metrics::LIST_MAX,
        ),
        pages: memory.pages.unwrap_or(usual.pages),
        markdown: memory.markdown.unwrap_or(usual.markdown),
    }
}

fn memory_of(columns: &Columns) -> ColumnsMemory {
    ColumnsMemory {
        sidebar: Some(columns.sidebar),
        list: Some(columns.list),
        pages: Some(columns.pages),
        markdown: Some(columns.markdown),
    }
}
