//! The library window: the sidebar, the list and the place of the open note.
//!
//! [`show`] draws a [`Library`] and tells it every click and key. It asks the core nothing: what is to
//! do comes out in [`Commands`]. [`Window`] is all of it together with the worker that runs them.
//!
//! The rows of the list and the folders of the tree are not controls of their own. The list has the
//! focus as a whole and names the picked row to VoiceOver, so a row that scrolls away or goes takes no
//! focus with it. The tree does the same.

mod bin;
mod cards;
mod columns;
mod drop;
mod file_menu;
mod info;
mod jobs_line;
mod keys;
mod list;
mod naming;
mod question;
mod results;
mod sidebar;
mod state;
mod status_line;
mod table;
mod toolbar;
mod window;

use std::sync::Arc;

use egui::{
    Align2, Color32, Context, FontId, Galley, Id, Painter, Pos2, Rect, Stroke, Ui, UiBuilder, vec2,
};
use notedown_app_model::SettingsPage;
use notedown_app_model::actions::{FolderAt, Item};
use notedown_app_model::command::Command;
use notedown_app_model::file_command::FileCommand;
use notedown_app_model::library::{Instead, Library};
use notedown_app_model::markdown::Address;
use notedown_app_model::panel::PanelView;
use notedown_app_model::pdfs::PdfPlace;
use notedown_app_model::rows::Heights;
use notedown_app_model::search::Line;
use notedown_app_model::time::LocalTime;
use notedown_app_model::work::Work;

pub use crate::note::PageDo;
pub use drop::pointer_in_window;
pub use state::{Columns, LibraryUi};
pub use window::{Saved, Window};

use crate::{bidi, metrics, theme, widgets};
pub(crate) use columns::{Divider, Places};
pub(crate) use file_menu::menu_key;
pub(crate) use info::INFO;
pub(crate) use state::{Column, Part};

/// What the window needs to know besides the library, new in each frame.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    pub now_ms: u64,
    pub local: &'a dyn LocalTime,
    /// What the small window says. The foot of the sidebar has its first line.
    pub status: &'a PanelView,
    /// Where the pointer is while files hover: [`pointer_in_window`], or a place in a test.
    pub pointer: &'a dyn Fn(&Context) -> Option<Pos2>,
}

/// What is to do after a frame. egui can draw a frame twice, and only the first pass sees a click. So
/// use one value for all passes, or do at once what each pass says.
#[derive(Debug, Default)]
pub struct Commands {
    /// For the core, in this order: see [`Worker::run`](crate::worker::Worker::run).
    pub core: Vec<Command>,
    /// For the jobs and the bin, in this order: see [`FileWorker::run`](crate::files::FileWorker::run).
    pub files: Vec<FileCommand>,
    /// For the app.
    pub app: Vec<Action>,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    /// Without a page the settings open where they were.
    OpenSettings(Option<SettingsPage>),
    /// Opens the small window under the menu bar icon, as a click on the icon does.
    OpenSmallWindow,
    /// Asks for files. Give them to [`Work::add_files`] with this folder.
    AddFiles(FolderAt),
    /// Asks where the text of this note goes. Say [`Work::look_up`] was done for it already.
    SaveMarkdown(Item),
    /// Asks where the PDF of a note goes, with the file name of this. Give both to [`Work::save_pdf`], or
    /// drop this after Cancel.
    SavePdf(PdfPlace),
    /// Something from the menu of a page.
    Page(PageDo),
    /// Opens a link of a note in the browser. An [`Address`] is always one of the web.
    OpenLink(Address),
}

/// One frame.
pub(crate) struct Frame<'a> {
    pub(crate) window: &'a mut LibraryUi,
    pub(crate) library: &'a mut Library,
    pub(crate) work: &'a mut Work,
    pub(crate) around: &'a Around<'a>,
    pub(crate) commands: &'a mut Commands,
    /// The ids of the parts come from this one, so they stay when the parts move.
    pub(crate) root: Id,
    /// Something changed after it was drawn.
    pub(crate) acted: bool,
    /// What had the focus was gone at the end of the last frame.
    pub(crate) lost: bool,
    /// What a drag has below it.
    pointed: drop::Pointed,
    /// How high the jobs are at the foot.
    jobs_height: f32,
    /// The question that had the focus when the last frame ended.
    was_in_question: Option<&'static str>,
}

/// Draws the window into all of `ui`, and does with `library` and `work` what the user did.
pub fn show(
    ui: &mut Ui,
    window: &mut LibraryUi,
    library: &mut Library,
    work: &mut Work,
    around: &Around<'_>,
    commands: &mut Commands,
) {
    let root = ui.scope_id().with("library");
    Frame {
        window,
        library,
        work,
        around,
        commands,
        root,
        acted: false,
        lost: false,
        pointed: drop::Pointed::new(ui.ctx(), around.pointer),
        jobs_height: 0.0,
        was_in_question: None,
    }
    .show(ui);
}

impl Frame<'_> {
    pub(crate) fn act(&mut self, act: impl FnOnce(&mut Library) -> Vec<Command>) {
        self.commands.core.extend(act(self.library));
        self.acted = true;
    }

    fn show(&mut self, ui: &mut Ui) {
        self.start(ui);
        self.keys(ui);
        let all = ui.max_rect();
        let places = self.places(all);
        ui.painter()
            .rect_filled(all, 0.0, theme::palette(ui).background);
        self.live(ui);
        self.start_note(ui);
        if let Some(page) = self.page_alone() {
            self.window.drop.drag.stop();
            self.large_view(ui, all, page);
            self.page_menu(ui);
            self.end(ui, places);
            return;
        }
        if let Some(place) = places.sidebar {
            self.sidebar(ui, place);
        }
        match (places.list, places.note) {
            (list, Some(note)) => {
                // Before the results, so that Tab goes from it to them.
                let bar = note.with_max_y(note.top() + metrics::TOP_BAR);
                self.search_field(ui, self.search_place(bar));
                if let Some(list) = list {
                    self.narrow_list(ui, list, places.sidebar.is_none());
                }
                self.note(ui, note, places);
            }
            (Some(list), None) => self.wide_list(ui, list),
            (None, None) => {}
        }
        if let Some(foot) = places.foot {
            let jobs = foot.with_min_y(foot.bottom() - self.jobs_height);
            self.notice(ui, foot.with_max_y(jobs.top()));
            self.jobs(ui, jobs);
        }
        if let Some(sidebar) = places.sidebar {
            self.divider(ui, Column::Sidebar, sidebar);
        }
        if let (Some(list), Some(_)) = (places.list, places.note) {
            self.divider(ui, Column::List, list);
        }
        if self.drags(ui) {
            self.did_row();
        }
        self.menu(ui);
        self.info(ui);
        self.page_menu(ui);
        self.end(ui, places);
    }

    fn start(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        if std::mem::take(&mut self.window.opening) {
            widgets::forget_focus(ctx);
            self.library.set_heights(Heights {
                row: metrics::TABLE_ROW + metrics::ROW_GAP,
                card: metrics::CARD + metrics::SPACE_4,
                line: metrics::TABLE_ROW + metrics::ROW_GAP,
                double: metrics::DOUBLE_ROW + metrics::SPACE_4 + metrics::ROW_GAP,
                hit: metrics::HIT_ROW + metrics::ROW_GAP,
                problem: metrics::PROBLEM_ROW,
            });
        }
        let left = self.library.accounts_left();
        if std::mem::replace(&mut self.window.accounts_left, left) != left {
            self.window.leave_account(ctx);
        }
        // The line can go while it is dragged. Then nothing tells its end.
        if let Some((column, _)) = self.window.dragged {
            let places = self.places(ui.max_rect());
            let is_there = match column {
                Column::Sidebar => places.sidebar.is_some(),
                Column::List => places.list.is_some() && places.note.is_some(),
                Column::Pages => self.window.note.is_split() && self.page_alone().is_none(),
            };
            if !is_there {
                self.window.dragged = None;
            }
        }
        let commands = self.library.tick(self.around.now_ms);
        self.commands.core.extend(commands);
        self.work.tick(self.around.now_ms);
        // What the last frame did with `work`, and the names that were typed.
        let told = self.work.tell(Some(self.library));
        self.commands.core.extend(told.library);
        self.commands.files.extend(told.files);
        self.jobs_height = self.jobs_height(ui, ui.max_rect());
        self.was_in_question = std::mem::take(&mut self.window.in_question);
        self.window.were_questions = std::mem::take(&mut self.window.questions);
        let in_front = ui.input(|input| input.focused);
        if in_front && !std::mem::replace(&mut self.window.in_front, in_front) {
            self.act(Library::window_focused);
        }
        self.window.in_front = in_front;
        let questions = &self.window.were_questions;
        ui.input(|input| {
            if input.pointer.primary_pressed() {
                // The row below it says it again with its item.
                self.window.drop.drag.press(None, Default::default(), true);
            }
            if input.pointer.any_pressed() {
                self.window.by_key = false;
                self.window.pressed_ms = self.around.now_ms;
                let at = input.pointer.interact_pos();
                let is_at = |place: &Rect| at.is_some_and(|at| place.contains(at));
                let clicked = questions.iter().find(|(_, place)| is_at(place));
                self.window.clicked = clicked.map(|(name, _)| *name);
            } else if input.events.iter().any(keys::is_key) {
                self.window.by_key = true;
            }
        });
        let is_wide = ui.max_rect().width() >= metrics::SIDEBAR_FOLDS;
        if is_wide || self.library.place().note().is_none() {
            self.window.unfolded = false;
        }
        self.lost = widgets::focus_is_lost(ctx);
    }

    /// What VoiceOver reads out by itself: only what went wrong, and why there is nothing to see. That
    /// the window still looks is said at each opening, so it is not read out.
    fn live(&mut self, ui: &Ui) {
        let list = self.library.list();
        let state = self.library.sidebar().state;
        let state = state.filter(|_| self.library.knows_state());
        // While a search is on, the errors stand between its results.
        let lines = self.library.rows().lines().iter();
        let failed = lines.filter_map(|(_, line)| match line {
            Line::Error(text) => Some(text.as_str()),
            Line::Heading(_) | Line::Text(_) => None,
        });
        let failed = failed.collect::<Vec<_>>().join(" ");
        let error = list.error.or((!failed.is_empty()).then_some(failed));
        let text = self.library.notice().map(str::to_owned);
        let note = self.library.note();
        let of_note = note.and_then(|note| note.error().or(note.stale()));
        let text = text.or(of_note.map(str::to_owned)).or(error);
        let text = text.or(state.map(|state| state.text)).unwrap_or_default();
        widgets::live_text_unseen(ui, "State of the library", &text);
        let jobs = self.jobs_spoken();
        widgets::live_text_unseen(ui, "State of the files", &jobs);
    }

    /// The line at the lower edge of a bar.
    pub(crate) fn under(&self, ui: &Ui, bar: Rect) {
        let line = Stroke::new(metrics::LINE, theme::palette(ui).rule);
        let y = bar.bottom() - metrics::LINE * 0.5;
        ui.painter().hline(bar.x_range(), y, line);
    }

    // The ids

    fn list_id(&self) -> Id {
        self.root.with("list")
    }

    pub(crate) fn note_id(&self) -> Id {
        self.root.with("note")
    }

    /// A `Ui` for `place` whose controls keep their ids wherever it stands.
    pub(crate) fn part(&self, ui: &mut Ui, name: &str, place: Rect) -> Ui {
        let mut part = ui.new_child(
            UiBuilder::new()
                .scope_id(self.root.with(("part", name)))
                .max_rect(place)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        part.shrink_clip_rect(place);
        part.spacing_mut().item_spacing = vec2(metrics::SPACE_8, 0.0);
        part
    }

    /// The button that helps when the library cannot be read.
    fn settings_button(&mut self, ui: &mut Ui, instead: &Instead) {
        if let Some(page) = instead.settings
            && widgets::button(ui, "Settings", widgets::Kind::Plain).clicked()
        {
            self.commands.app.push(Action::OpenSettings(Some(page)));
        }
    }
}

/// A quiet sentence in the middle of an empty place. Gives where it ends.
pub(crate) fn alone(ui: &mut Ui, place: Rect, text: &str) -> f32 {
    let colour = theme::palette(ui).muted;
    let width = metrics::EMPTY_W.min(place.width() - metrics::SPACE_24 - metrics::SPACE_24);
    let lines = bidi::some_lines(
        ui,
        text,
        bidi::Start::Left,
        metrics::body(),
        colour,
        width,
        usize::MAX,
    );
    // A little above the middle looks like the middle.
    let middle = place.center() - vec2(0.0, metrics::TOP_BAR * 0.5);
    let at = Rect::from_center_size(middle, lines.size());
    bidi::label(
        &mut ui.new_child(UiBuilder::new().max_rect(at)),
        lines,
        text,
    );
    at.bottom()
}

/// Puts `text` into the line `place`. Gives where it stands, and the line, which can be cut.
pub(crate) fn put(
    ui: &Ui,
    painter: &Painter,
    text: &str,
    font: FontId,
    colour: Color32,
    place: Rect,
    align: Align2,
) -> (Rect, Arc<Galley>) {
    let line = bidi::one_line(ui, text, font, colour, place.width());
    let at = align.align_size_within_rect(line.size(), place);
    painter.galley(at.min, line.clone(), colour);
    (at, line)
}
