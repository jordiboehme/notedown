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
mod drop;
mod file_menu;
mod jobs_line;
mod list;
mod naming;
mod question;
mod results;
mod sidebar;
mod status_line;
mod table;
mod toolbar;

use std::sync::Arc;
use std::time::Duration;

use egui::accesskit::{Action as NodeAction, Role};
use egui::{
    Align2, Color32, Context, CursorIcon, EventFilter, FontId, Galley, Id, Key, Modifiers, Painter,
    Popup, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, ViewportId, WidgetInfo, pos2, vec2,
};
use notedown_app_model::SettingsPage;
use notedown_app_model::actions::{FolderAt, Item};
use notedown_app_model::command::Command;
use notedown_app_model::escape::{Ends, On, escape};
use notedown_app_model::file_command::FileCommand;
use notedown_app_model::library::{Focus, Instead, Library, Memory, NameAt};
use notedown_app_model::names::End;
use notedown_app_model::panel::PanelView;
use notedown_app_model::rows::Heights;
use notedown_app_model::search::Line;
use notedown_app_model::time::LocalTime;
use notedown_app_model::work::Work;

pub use drop::pointer_in_window;

use crate::files::FileWorker;
use crate::worker::{Core, Events, Worker};
use crate::{bidi, metrics, theme, widgets};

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
    /// For the core, in this order: see [`Worker::run`].
    pub core: Vec<Command>,
    /// For the jobs and the bin, in this order: see [`FileWorker::run`].
    pub files: Vec<FileCommand>,
    /// For the app.
    pub app: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Without a page the settings open where they were.
    OpenSettings(Option<SettingsPage>),
    /// Opens the small window under the menu bar icon, as a click on the icon does.
    OpenSmallWindow,
    /// Asks for files. Give them to [`Work::add_files`] with this folder.
    AddFiles(FolderAt),
    /// Asks where the text of this note goes. Say [`Work::look_up`] was done for it already.
    SaveMarkdown(Item),
}

/// How wide the user made the columns, to be saved with the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Columns {
    pub sidebar: f32,
    pub list: f32,
}

impl Default for Columns {
    fn default() -> Self {
        Self {
            sidebar: metrics::SIDEBAR_W,
            list: metrics::LIST_W,
        }
    }
}

/// What belongs only to the drawing. Make a new one for each window that opens.
pub struct LibraryUi {
    columns: Columns,
    /// No frame was drawn yet.
    opening: bool,
    /// The folded columns were brought back beside the open note.
    unfolded: bool,
    /// The last thing used was the keyboard, so the ring of the focus shows in the list and the tree.
    by_key: bool,
    /// Whether the window was in front in the last frame.
    in_front: bool,
    /// Where the focus goes as soon as that part is drawn.
    wants: Option<Part>,
    search_id: Option<Id>,
    /// See [`Library::accounts_left`].
    accounts_left: u64,
    /// A column that is dragged, and how wide it was before.
    dragged: Option<(Column, f32)>,
    list: list::ListUi,
    tree: sidebar::TreeUi,
    menu: file_menu::MenuUi,
    drop: drop::DropUi,
    jobs: jobs_line::JobsUi,
    /// The field of the name that is typed.
    name_id: Option<Id>,
    /// The restore whose field has the focus, and since when it asks. The next frame takes it.
    restores: Option<(String, u64)>,
    /// The question of the page that has the focus.
    in_question: Option<&'static str>,
    /// When the button of the mouse went down last.
    pressed_ms: u64,
    /// The questions of the page that are drawn, and those of the frame before.
    questions: Vec<(&'static str, Rect)>,
    were_questions: Vec<(&'static str, Rect)>,
    /// The question in which the mouse was pressed last, until something has the focus again. A click
    /// takes the focus from the answer that is marked.
    clicked: Option<&'static str>,
}

/// Without what the user did in it, which has names.
impl std::fmt::Debug for LibraryUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryUi")
            .field("columns", &self.columns)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    List,
    Tree,
    Note,
    Search,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Sidebar,
    List,
}

impl LibraryUi {
    pub fn new(columns: Columns) -> Self {
        Self {
            columns,
            opening: true,
            unfolded: false,
            by_key: false,
            in_front: true,
            wants: Some(Part::List),
            search_id: None,
            accounts_left: 0,
            dragged: None,
            list: list::ListUi::default(),
            tree: sidebar::TreeUi::default(),
            menu: file_menu::MenuUi::default(),
            drop: drop::DropUi::default(),
            jobs: jobs_line::JobsUi::default(),
            name_id: None,
            restores: None,
            in_question: None,
            pressed_ms: 0,
            questions: Vec::new(),
            were_questions: Vec::new(),
            clicked: None,
        }
    }

    pub fn columns(&self) -> Columns {
        self.columns
    }

    /// Forgets what can have a name of the account of before.
    fn leave_account(&mut self, ctx: &Context) {
        for id in [self.search_id, self.name_id].into_iter().flatten() {
            widgets::forget_typing(ctx, id);
        }
        self.list.leave_account();
        self.tree.leave_account();
        self.menu.leave_account();
        self.drop.leave_account();
    }
}

/// Where the parts stand in this frame. A folded one has no place.
#[derive(Clone, Copy, Debug)]
struct Places {
    sidebar: Option<Rect>,
    list: Option<Rect>,
    note: Option<Rect>,
    /// The line at the foot of the list and the note.
    foot: Option<Rect>,
}

/// One frame.
struct Frame<'a> {
    window: &'a mut LibraryUi,
    library: &'a mut Library,
    work: &'a mut Work,
    around: &'a Around<'a>,
    commands: &'a mut Commands,
    /// The ids of the parts come from this one, so they stay when the parts move.
    root: Id,
    /// Something changed after it was drawn.
    acted: bool,
    /// What had the focus was gone at the end of the last frame.
    lost: bool,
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
    fn act(&mut self, act: impl FnOnce(&mut Library) -> Vec<Command>) {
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
            } else if input.events.iter().any(is_key) {
                self.window.by_key = true;
            }
        });
        let is_wide = ui.max_rect().width() >= metrics::SIDEBAR_FOLDS;
        if is_wide || self.library.place().note().is_none() {
            self.window.unfolded = false;
        }
        self.lost = widgets::focus_is_lost(ctx);
    }

    /// The keys that work wherever the focus is, and Escape.
    fn keys(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::F)) {
            self.window.wants = Some(Part::Search);
        }
        let restores = self.window.restores.take();
        let is_dragging = self.window.dragged.is_some() || self.window.drop.drag.is_on();
        // An open menu takes Escape itself, and so does a question that has the focus.
        let is_taken = Popup::is_any_open(ctx) || (self.was_in_question.is_some() && !is_dragging);
        if is_taken || !widgets::escape(ctx) {
            return;
        }
        if let Some((key, since)) = restores.filter(|_| !is_dragging) {
            if self.is_meant(ctx, since) {
                self.cancel_restore(&key);
            }
            return;
        }
        let focused = ctx.memory(|memory| memory.focused());
        let list_is_there = self.places(ui.max_rect()).list.is_some();
        let on = On {
            dragging: is_dragging,
            naming: self.name_at().is_some(),
            typed: focused.is_some()
                && focused == self.window.search_id
                && !self.library.search().text.is_empty(),
            in_note: focused == Some(self.note_id()) && list_is_there,
            note: self.library.place().note().is_some(),
            searching: self.is_searching(),
            ..On::default()
        };
        match escape(&on) {
            Some(Ends::Drag) => {
                if let Some((column, before)) = self.window.dragged.take() {
                    *self.width(column) = before;
                }
                self.window.drop.drag.stop();
                ctx.stop_dragging();
            }
            Some(Ends::NameField) => {
                let back = match self.name_at() {
                    Some(NameAt::TreeRow(_)) => Part::Tree,
                    _ => Part::List,
                };
                self.end_name(End::Escape, back);
            }
            Some(Ends::SearchText | Ends::Search) => self.act(Library::end_search),
            Some(Ends::NoteFocus) => self.window.wants = Some(Part::List),
            Some(Ends::Note) => self.act(Library::close_note),
            _ => {}
        }
    }

    fn places(&mut self, all: Rect) -> Places {
        let note = self.library.place().note().is_some();
        // A column stays while a name is typed in it.
        let (names_in_tree, names_in_list) = match self.name_at() {
            Some(NameAt::TreeRow(_)) => (true, false),
            Some(NameAt::Row(_) | NameAt::NewFolder) => (false, true),
            None => (false, false),
        };
        let folds = |below: f32| note && !self.window.unfolded && all.width() < below;
        let Columns { sidebar, list } = self.window.columns;
        let mut left = all;
        let mut take = |least: f32, wide: f32, others: f32| {
            let wide = wide.min(left.width() - others).max(least);
            let (part, rest) = left.split_left_right_at_x(left.left() + wide);
            left = rest;
            part
        };
        let others = metrics::NOTE_MIN + if note { metrics::LIST_MIN } else { 0.0 };
        let sidebar = (names_in_tree || !folds(metrics::SIDEBAR_FOLDS))
            .then(|| take(metrics::SIDEBAR_MIN, sidebar, others));
        // The foot is below the list and the note.
        let notice = self.library.notice().map_or(0.0, |_| metrics::FOOT_BAR);
        let foot_height = notice + self.jobs_height;
        let foot_top = all.bottom() - foot_height;
        // Else nobody would see what a search finds.
        let shows_list = names_in_list || self.is_searching() || !folds(metrics::LIST_FOLDS);
        let list = (note && shows_list).then(|| take(metrics::LIST_MIN, list, metrics::NOTE_MIN));
        let mut foot = None;
        let mut above = |part: Rect| {
            if foot_height <= 0.0 {
                return part;
            }
            let bar = part.with_min_y(foot_top);
            foot = Some(foot.map_or(bar, |foot: Rect| foot.union(bar)));
            part.with_max_y(foot_top)
        };
        let (list, note) = if note {
            (list.map(&mut above), Some(above(left)))
        } else {
            (Some(above(left)), None)
        };
        Places {
            sidebar,
            list,
            note,
            foot,
        }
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
        let text = self.library.notice().map(str::to_owned).or(error);
        let text = text.or(state.map(|state| state.text)).unwrap_or_default();
        widgets::live_text_unseen(ui, "State of the library", &text);
        let jobs = self.jobs_spoken();
        widgets::live_text_unseen(ui, "State of the files", &jobs);
    }

    /// The place of the open note. So far it has only its bar.
    fn note(&mut self, ui: &mut Ui, place: Rect, places: Places) {
        let bar = place.with_max_y(place.top() + metrics::TOP_BAR);
        let below = place.with_min_y(bar.bottom());
        let id = self.note_id();
        let response = ui.interact(below, id, Sense::click());
        if response.clicked_by(egui::PointerButton::Primary) {
            response.request_focus();
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Group, true, "Open note"));
        alone(ui, below, "There is nothing to show here yet.");
        if response.has_focus() && self.window.by_key {
            widgets::paint_ring(ui, below.shrink(metrics::SPACE_4), metrics::RADIUS);
        }
        self.note_bar(ui, bar, places);
        self.under(ui, bar);
    }

    /// The line at the lower edge of a bar.
    fn under(&self, ui: &Ui, bar: Rect) {
        let line = Stroke::new(metrics::LINE, theme::palette(ui).rule);
        let y = bar.bottom() - metrics::LINE * 0.5;
        ui.painter().hline(bar.x_range(), y, line);
    }

    // The columns

    fn width(&mut self, column: Column) -> &mut f32 {
        match column {
            Column::Sidebar => &mut self.window.columns.sidebar,
            Column::List => &mut self.window.columns.list,
        }
    }

    /// The line right of `place`, which makes it wider and narrower.
    fn divider(&mut self, ui: &Ui, column: Column, place: Rect) {
        let (name, least, most) = match column {
            Column::Sidebar => (
                "Width of the sidebar",
                metrics::SIDEBAR_MIN,
                metrics::SIDEBAR_MAX,
            ),
            Column::List => ("Width of the list", metrics::LIST_MIN, metrics::LIST_MAX),
        };
        let x = place.right() - metrics::LINE * 0.5;
        let grab = Rect::from_center_size(
            pos2(x, place.center().y),
            vec2(metrics::GRAB, place.height()),
        );
        let id = self.root.with(name);
        let response = ui
            .interact(grab, id, Sense::drag())
            .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
        let shown = place.width();
        let mut wide = None;
        if response.drag_started() {
            let before = *self.width(column);
            self.window.dragged = Some((column, before));
        }
        if response.dragged()
            && self.window.dragged.is_some()
            && let Some(at) = response.interact_pointer_pos()
        {
            wide = Some(at.x - place.left());
        }
        if response.drag_stopped() {
            self.window.dragged = None;
        }
        if response.has_focus() {
            let filter = EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
            for key in widgets::keys(ui.ctx(), &[Key::ArrowLeft, Key::ArrowRight]) {
                let step = match key {
                    Key::ArrowLeft => -metrics::SPACE_16,
                    _ => metrics::SPACE_16,
                };
                wide = Some(wide.unwrap_or(shown) + step);
            }
        }
        let asked = |action| ui.input(|input| input.num_accesskit_action_requests(id, action));
        let steps = asked(NodeAction::Increment) as f32 - asked(NodeAction::Decrement) as f32;
        if steps != 0.0 {
            wide = Some(shown + steps * metrics::SPACE_16);
        }
        if let Some(wide) = wide {
            let wide = wide.clamp(least, most);
            self.acted |= std::mem::replace(self.width(column), wide) != wide;
        }

        response.widget_info(|| WidgetInfo::labeled(Role::Splitter, true, name));
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_numeric_value(f64::from(shown.round()));
            node.set_min_numeric_value(f64::from(least));
            node.set_max_numeric_value(f64::from(most));
            node.add_action(NodeAction::Increment);
            node.add_action(NodeAction::Decrement);
        });
        let p = theme::palette(ui);
        let line = if response.has_focus() {
            Stroke::new(metrics::FOCUS_LINE, p.ink)
        } else if response.hovered() || response.dragged() {
            Stroke::new(metrics::LINE, p.edge)
        } else {
            Stroke::new(metrics::LINE, p.rule)
        };
        ui.painter().vline(x, place.y_range(), line);
    }

    // The end of the frame

    fn end(&mut self, ui: &Ui, places: Places) {
        let ctx = ui.ctx();
        match self.library.take_focus() {
            Some(Focus::List) => self.window.wants = Some(Part::List),
            Some(Focus::Note) => self.window.wants = Some(Part::Note),
            None => {}
        }
        // After the last control Tab leaves nothing focused for a frame, and then the first one is.
        let nothing = ctx.memory(|memory| memory.focused().is_none());
        let is_down = ctx.input(|input| input.pointer.any_down());
        if !nothing && !is_down {
            self.window.clicked = None;
        }
        if let Some(name) = self.window.clicked {
            let is_it = |(other, _): &(&str, Rect)| *other == name;
            let is_drawn = self.window.questions.iter().any(is_it);
            let was_drawn = self.window.were_questions.iter().any(is_it);
            if !is_drawn && !was_drawn && !is_down {
                // Nothing had the focus before the question, so nothing got it back.
                self.window.clicked = None;
                self.window.wants = self.window.wants.or(Some(Part::List));
            } else if nothing && !is_down && (!is_drawn || self.comes(ctx).takes_focus) {
                ctx.request_repaint();
            }
        } else if self.lost && nothing && self.window.wants.is_none() {
            self.window.wants = Some(Part::List);
        }
        // What was asked for in this frame can change which parts are there. Then the next one knows.
        if !self.acted {
            let to = match self.window.wants.take() {
                // The list is folded, so the note is the next best place.
                Some(Part::List) if places.list.is_none() => Some(self.note_id()),
                Some(Part::List) => Some(self.list_id()),
                Some(Part::Tree) if places.sidebar.is_none() => Some(self.list_id()),
                Some(Part::Tree) => Some(self.tree_id()),
                Some(Part::Note) if places.note.is_none() => Some(self.list_id()),
                Some(Part::Note) => Some(self.note_id()),
                Some(Part::Search) => {
                    if let Some(id) = self.window.search_id {
                        widgets::select_all(ui, id, self.library.search().text);
                        ctx.request_repaint();
                    }
                    None
                }
                None => None,
            };
            if let Some(id) = to {
                ctx.memory_mut(|memory| memory.request_focus(id));
                ctx.request_repaint();
            }
        }
        if self.acted {
            ctx.request_repaint();
            return;
        }
        let dues = [
            self.library.next_change_ms(),
            self.work.next_change_ms(),
            self.window.drop.drag.next_change_ms(),
        ];
        if let Some(due) = dues.into_iter().flatten().min() {
            let rest = due.saturating_sub(self.around.now_ms);
            ctx.request_repaint_after(Duration::from_millis(rest));
        }
    }

    // The ids

    fn list_id(&self) -> Id {
        self.root.with("list")
    }

    fn note_id(&self) -> Id {
        self.root.with("note")
    }

    /// A `Ui` for `place` whose controls keep their ids wherever it stands.
    fn part(&self, ui: &mut Ui, name: &str, place: Rect) -> Ui {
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

fn is_key(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::Key { pressed: true, modifiers, .. } if !modifiers.command
    )
}

/// A quiet sentence in the middle of an empty place. Gives where it ends.
fn alone(ui: &mut Ui, place: Rect, text: &str) -> f32 {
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
fn put(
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

/// The library window with the worker that asks the core.
///
/// Make it when the window opens and [`close`](Self::close) it when the window closes. It holds
/// nothing that another window needs.
pub struct Window {
    ui: LibraryUi,
    library: Library,
    worker: Worker,
}

/// What the next window starts from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub memory: Memory,
    pub columns: Columns,
}

impl Window {
    /// `account` is `token_key` of the config of now. The error is for the user: the system gave no
    /// thread.
    pub fn open(
        core: Arc<dyn Core>,
        events: &Events,
        ctx: Context,
        viewport: ViewportId,
        saved: Saved,
        account: Option<&str>,
    ) -> Result<Self, String> {
        let worker = Worker::start(core, events, ctx, viewport)?;
        let (library, commands) = Library::new(saved.memory, account, true);
        worker.run(commands);
        Ok(Self {
            ui: LibraryUi::new(saved.columns),
            library,
            worker,
        })
    }

    /// One pass of a frame: takes the answers, draws, and asks. Do each action that comes back. `work`
    /// and `files` belong to the app, which gives the answers of `files` to `work` itself.
    #[must_use = "what the app has to do"]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        work: &mut Work,
        files: &FileWorker,
        around: &Around<'_>,
    ) -> Vec<Action> {
        for answer in self.worker.answers() {
            let next = answer.tell(&mut self.library);
            self.worker.run(next);
        }
        let mut commands = Commands::default();
        let (window, library) = (&mut self.ui, &mut self.library);
        show(ui, window, library, work, around, &mut commands);
        self.worker.run(commands.core);
        files.run(commands.files);
        commands.app
    }

    /// For what comes from outside of the window: [`Library::open_at`], [`Library::visible`],
    /// [`Library::words_changed`]. Ask for a frame after it.
    pub fn act(&mut self, act: impl FnOnce(&mut Library) -> Vec<Command>) {
        self.worker.run(act(&mut self.library));
    }

    /// Takes the name that is typed, and gives what to save.
    pub fn close(mut self, work: &mut Work, files: &FileWorker) -> Saved {
        self.library.end_name(End::Left);
        let told = work.tell(Some(&mut self.library));
        self.worker.run(told.library);
        files.run(told.files);
        let (memory, commands) = self.library.close();
        self.worker.run(commands);
        Saved {
            memory,
            columns: self.ui.columns,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_stays_of_the_account_of_before() {
        let mut ui = LibraryUi::new(Columns::default());
        let as_new = format!("{:?}", (&ui.list.clicked, &ui.tree.at));
        let row = notedown_app_model::rows::RowId::Note("Garden".to_owned());
        ui.list.clicked = Some(row);
        ui.tree.at = Some("NOTE/Note/Garden".to_owned());
        ui.leave_account(&Context::default());
        let now = format!("{:?}", (&ui.list.clicked, &ui.tree.at));
        assert_eq!(now, as_new);
    }
}
