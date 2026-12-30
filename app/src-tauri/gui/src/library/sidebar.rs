//! The sidebar: New, All notes, the folders of the Supernote and the state at its foot.

use std::sync::Arc;

use egui::accesskit::Role;
use egui::{
    Align2, CornerRadius, EventFilter, Galley, Id, Key, Modifiers, PointerButton, Rect, Response,
    ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use notedown_app_model::library::{Library, NameAt, SidebarRow};
use notedown_app_model::place::At;
use notedown_app_model::tree::{Built, TreeRow};

use super::drop::View;
use super::file_menu::menu_key;
use super::{Frame, put};
use crate::bidi::{self, Start};
use crate::icons::{self, Icon};
use crate::widgets::{self, OpenedBy, group_name, nav_row};
use crate::{metrics, theme};

#[derive(Debug, Default)]
pub(super) struct TreeUi {
    /// The folder where the keys are. It is not the shown one until Return.
    pub(super) at: Option<String>,
    /// Where it was scrolled to in the last frame. `None` before the first one: egui can still know
    /// the place of the window of before.
    top: Option<f32>,
    /// The folder of `at` must come into view.
    reveal: bool,
    /// For a drag.
    pub(super) view: View,
    /// What the window showed in the last frame.
    shown: Option<At>,
    slots: Slots,
}

impl TreeUi {
    pub(super) fn leave_account(&mut self) {
        self.at = None;
        self.shown = None;
        self.slots = Slots::default();
    }

    /// When something else than the tree chose another folder, the keys start from that one.
    fn follow(&mut self, now: &At) {
        if self.shown.as_ref() != Some(now) {
            if matches!(now, At::Folder(_)) {
                self.at = None;
            }
            self.shown = Some(now.clone());
        }
    }
}

const KEYS: [Key; 8] = [
    Key::ArrowUp,
    Key::ArrowDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::Home,
    Key::End,
    Key::Enter,
    Key::Space,
];

/// The most lines of the error of a folder. The tooltip has all of it.
const ERROR_LINES: usize = 2;

const SLOT: f32 = metrics::ROW + metrics::ROW_GAP;

/// What the user did in the tree.
enum Did {
    Show(String),
    Toggle(String),
    Menu(String),
}

impl Frame<'_> {
    pub(super) fn tree_id(&self) -> Id {
        self.root.with("tree")
    }

    pub(super) fn sidebar(&mut self, ui: &mut Ui, place: Rect) {
        let side = theme::palette(ui).side;
        ui.painter().rect_filled(place, 0.0, side);
        let mut ui = self.part(ui, "sidebar", place);
        theme::set_ground(&mut ui, side);
        let ui = &mut ui;
        ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(Role::Navigation);
            node.set_label("Library");
        });

        let rows = place
            .with_min_y(place.top() + metrics::SIDEBAR_TOP)
            .shrink2(vec2(metrics::SPACE_8, 0.0));
        let mut top = self.part(ui, "places", rows);
        top.set_clip_rect(place);
        let view = self.library.sidebar();
        let (new, all, bin) = (view.new.clone(), view.all.clone(), view.bin.clone());
        if place_row(&mut top, Icon::Notebook, &new, |row| self.new_menu(row)) {
            self.act(|library| library.show(At::New));
        }
        top.add_space(metrics::ROW_GAP);
        if place_row(&mut top, Icon::Layers, &all, |_| {}) {
            self.act(|library| library.show(At::All));
        }
        if let Some(bin) = bin {
            top.add_space(metrics::ROW_GAP);
            if place_row(&mut top, Icon::Trash, &bin, |_| {}) {
                self.act(|library| library.show(At::Bin));
            }
        }

        let foot = place.with_min_y(place.bottom() - self.status_height());
        let words = Rect::from_min_max(
            pos2(
                place.left() + metrics::SPACE_16 + metrics::SPACE_2,
                top.min_rect().bottom() + metrics::SPACE_24,
            ),
            pos2(place.right() - metrics::SPACE_12, foot.top()),
        );
        let mut below = self.part(ui, "supernote", words);
        group_name(&mut below, "Supernote");
        let from = below.min_rect().bottom();
        let tree = Rect::from_min_max(pos2(place.left(), from), pos2(place.right(), foot.top()));
        if let Some(instead) = self.library.sidebar().state {
            below.add_space(metrics::SPACE_8);
            let colour = theme::palette(&below).muted;
            bidi::sentence(&mut below, &instead.text, metrics::secondary(), colour);
            below.add_space(metrics::SPACE_12);
            self.settings_button(&mut below, &instead);
            self.window.tree.view = View::default();
        } else {
            self.tree(ui, tree);
        }
        self.status(ui, foot);
    }

    /// The menu of New. Without anything new there is none.
    fn new_menu(&mut self, row: &Response) {
        let items = self.library.new_menu();
        let texts: Vec<_> = items.iter().filter(|item| item.enabled).collect();
        let texts: Vec<_> = texts.into_iter().map(|item| item.text).collect();
        let is_dragging = self.window.drop.drag.is_on();
        if !texts.is_empty()
            && !is_dragging
            && widgets::right_click_menu(row, "New", &texts).is_some()
        {
            self.act(Library::mark_all_seen);
        }
    }

    // The tree

    fn tree(&mut self, ui: &mut Ui, place: Rect) {
        let id = self.tree_id();
        self.window.tree.follow(self.library.place().at());
        let mut dids = self.tree_keys(ui);
        self.do_all(&mut dids);
        let response = ui.interact(place, id, Sense::click());
        if response.clicked_by(PointerButton::Primary) {
            response.request_focus();
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Tree, true, "Folders"));
        let ring = response.has_focus() && self.window.by_key;

        let mut inner = ui.new_child(
            UiBuilder::new()
                .scope_id(self.root.with("folders"))
                .accessibility_parent(id)
                .max_rect(place),
        );
        theme::fade_nothing(&mut inner);
        let to_folder = self.library.take_tree_scroll();
        let named = match self.name_at() {
            Some(NameAt::TreeRow(path)) => Some(path),
            _ => None,
        };
        let Some(rows) = self.library.sidebar().tree else {
            return;
        };
        let built = self.library.tree().built();
        self.window
            .tree
            .slots
            .fit(&inner, built, rows, place.width());
        let slots = &self.window.tree.slots.all;
        let mut area = ScrollArea::vertical()
            .id_salt("scroll")
            .auto_shrink(false)
            .max_height(place.height());
        let at = self.window.tree.at.as_deref();
        let marked = marked(rows, at);
        let reveal = std::mem::take(&mut self.window.tree.reveal);
        let to = to_folder.or(marked.filter(|_| reveal));
        let top = self.window.tree.top;
        if let Some(slot) = to.and_then(|to| slots.get(to)) {
            let top = into_view(top.unwrap_or(0.0), place.height(), slot);
            area = area.vertical_scroll_offset(top);
        } else if let Some(top) = self
            .window
            .tree
            .view
            .pull
            .take()
            .or(top.is_none().then_some(0.0))
        {
            area = area.vertical_scroll_offset(top);
        }
        let pointed = &mut self.pointed;
        let output = area.show_viewport(&mut inner, |ui, viewport| {
            let origin = ui.max_rect().min;
            let width = ui.available_width();
            let end = slots.last().map_or(0.0, |slot| slot.bottom);
            ui.expand_to_include_rect(Rect::from_min_size(origin, vec2(width, end)));
            let from = slots.partition_point(|slot| slot.bottom < viewport.min.y);
            let mut dids = Vec::new();
            let mut name = None;
            for (index, row) in rows.iter().enumerate().skip(from) {
                let slot = &slots[index];
                if slot.top > viewport.max.y {
                    break;
                }
                let line = Rect::from_min_size(
                    pos2(origin.x + metrics::SPACE_8, origin.y + slot.top),
                    vec2(width - metrics::SPACE_16, metrics::ROW),
                );
                pointed.tree(row, line, origin.y + slot.bottom, place);
                let is_named = named.as_ref() == Some(&row.path);
                if is_named {
                    name = Some(line.with_min_x(line.left() - metrics::SPACE_8 + words_x(row)));
                }
                let did = folder(ui, id, line, row, ring && marked == Some(index), is_named);
                if marked == Some(index) {
                    ui.ctx().accesskit_node_builder(id, |node| {
                        node.set_active_descendant(id.with(&row.path).accesskit_id());
                    });
                }
                dids.extend(did);
                if let Some(error) = &row.error {
                    error_below(ui, id, line, row, error);
                }
            }
            // Its row can be out of view.
            let away = || {
                let at = rows
                    .iter()
                    .position(|row| named.as_ref() == Some(&row.path))?;
                let line = pos2(origin.x + words_x(&rows[at]), origin.y + slots[at].top);
                Some(Rect::from_min_size(
                    line,
                    vec2(metrics::FIELD_W, metrics::ROW),
                ))
            };
            (dids, name.or_else(away), ui.new_child(UiBuilder::new()))
        });
        let top = output.state.clamped_offset().y;
        self.window.tree.top = Some(top);
        self.window.tree.view = View {
            place,
            top,
            whole: output.content_size.y,
            pull: None,
        };
        let (all, name, mut over) = output.inner;
        if let Some(name) = name {
            self.typed_name(&mut over, name);
        }
        dids = all;
        if let Some(Did::Show(path) | Did::Toggle(path) | Did::Menu(path)) = dids.first() {
            response.request_focus();
            self.window.tree.at = Some(path.clone());
        }
        if let Some(Did::Menu(path)) = dids.first() {
            let at = ui.input(|input| input.pointer.interact_pos());
            self.open_tree_menu(path, at.unwrap_or(place.min), OpenedBy::Pointer);
        }
        self.do_all(&mut dids);
    }

    fn do_all(&mut self, dids: &mut Vec<Did>) {
        for did in dids.drain(..) {
            match did {
                Did::Show(path) => self.act(|library| library.show(At::Folder(path))),
                Did::Toggle(path) => self.act(|library| library.toggle(&path)),
                Did::Menu(_) => {}
            }
        }
    }

    /// Up and down go from folder to folder, right opens one, left closes it or goes to the one
    /// above it, and Return shows it.
    fn tree_keys(&mut self, ui: &Ui) -> Vec<Did> {
        let mut dids = Vec::new();
        let id = self.tree_id();
        if !ui.memory(|memory| memory.has_focus(id)) || self.window.menu.is_open() {
            return dids;
        }
        let filter = EventFilter {
            vertical_arrows: true,
            horizontal_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
        if menu_key(ui.ctx()) {
            self.tree_menu_at_mark();
            return dids;
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F2)) {
            self.rename_at_mark();
            return dids;
        }
        let enters = ui.input(|input| {
            widgets::key_goes_down(input, Key::Enter) || widgets::key_goes_down(input, Key::Space)
        });
        let keys = widgets::keys(ui.ctx(), &KEYS);
        if keys.is_empty() {
            return dids;
        }
        let Some(rows) = self.library.sidebar().tree else {
            return dids;
        };
        let Some(mut at) = marked(rows, self.window.tree.at.as_deref()) else {
            return dids;
        };
        for key in &keys {
            let row = &rows[at];
            match key {
                Key::ArrowUp => at = at.saturating_sub(1),
                Key::ArrowDown => at = (at + 1).min(rows.len() - 1),
                Key::Home => at = 0,
                Key::End => at = rows.len() - 1,
                Key::ArrowRight if row.open => {
                    let below = rows.get(at + 1).is_some_and(|next| next.depth > row.depth);
                    at += usize::from(below);
                }
                Key::ArrowLeft if !row.open || row.empty => {
                    let above = rows[..at].iter().rposition(|other| other.depth < row.depth);
                    at = above.unwrap_or(at);
                }
                // The rows are other ones after it, so what was pressed after it is left out.
                Key::ArrowRight | Key::ArrowLeft => {
                    dids.push(Did::Toggle(row.path.clone()));
                    break;
                }
                _ if enters => {
                    dids.push(Did::Show(row.path.clone()));
                    break;
                }
                _ => {}
            }
        }
        self.window.tree.at = Some(rows[at].path.clone());
        self.window.tree.reveal = true;
        self.acted = true;
        dids
    }

    /// Types a new name for the folder where the keys are. The folders of the device keep theirs.
    fn rename_at_mark(&mut self) {
        let rows = self.library.sidebar().tree;
        let at = rows.and_then(|rows| Some(&rows[marked(rows, self.window.tree.at.as_deref())?]));
        let Some(path) = at.map(|row| row.path.clone()) else {
            return;
        };
        if let Some(item) = self.library.tree_menu(&path).item {
            self.act(|library| library.begin_rename_in_tree(&item));
        }
        self.window.tree.at = Some(path);
        self.window.tree.reveal = true;
    }

    /// The menu of the folder where the keys are, below it.
    fn tree_menu_at_mark(&mut self) {
        let tree = &self.window.tree;
        let Some(rows) = self.library.sidebar().tree else {
            return;
        };
        let Some(marked) = marked(rows, tree.at.as_deref()) else {
            return;
        };
        let (row, view) = (&rows[marked], tree.view);
        let bottom = tree
            .slots
            .all
            .get(marked)
            .map_or(0.0, |slot| slot.top + metrics::ROW);
        let y = (view.place.top() + bottom - view.top).max(view.place.top());
        let at = pos2(view.place.left() + words_x(row), y.min(view.place.bottom()));
        let path = row.path.clone();
        self.window.tree.at = Some(path.clone());
        self.open_tree_menu(&path, at, OpenedBy::Keys);
    }
}

/// The row where the keys are: the one of `at` or the nearest above it, else the shown folder.
fn marked(rows: &[TreeRow], at: Option<&str>) -> Option<usize> {
    let mut path = at;
    while let Some(now) = path {
        if let Some(index) = rows.iter().position(|row| row.path == now) {
            return Some(index);
        }
        path = now.rsplit_once('/').map(|(above, _)| above);
    }
    let shown = rows.iter().position(|row| row.selected);
    shown.or((!rows.is_empty()).then_some(0))
}

/// Where the view must begin so that it has all of `slot`. It moves as little as it can.
fn into_view(top: f32, height: f32, slot: &Slot) -> f32 {
    if slot.top < top {
        slot.top
    } else if slot.bottom > top + height {
        slot.bottom - height
    } else {
        top
    }
}

/// Where a folder stands in the tree, with the error below it.
#[derive(Clone, Copy, Debug)]
struct Slot {
    top: f32,
    bottom: f32,
}

/// The places of all folders of the tree. They are kept, because there can be thousands.
#[derive(Debug, Default)]
struct Slots {
    all: Vec<Slot>,
    /// What they were made for: the rows, the width and how many pixels a point has.
    made_for: Option<(Option<Built>, f32, f32)>,
}

impl Slots {
    /// Makes them anew when the tree or the room is another one.
    fn fit(&mut self, ui: &Ui, built: Option<Built>, rows: &[TreeRow], width: f32) {
        let now = Some((built, width, ui.pixels_per_point()));
        if std::mem::replace(&mut self.made_for, now) == now {
            return;
        }
        // The ring of the first row needs a little room.
        let mut top = metrics::SPACE_6;
        self.all.clear();
        self.all.extend(rows.iter().map(|row| {
            let below = row.error.as_ref().map_or(0.0, |error| {
                error_lines(ui, row, error, width).size().y + metrics::SPACE_6
            });
            let slot = Slot {
                top,
                bottom: top + SLOT + below,
            };
            top = slot.bottom;
            slot
        }));
    }
}

/// The error of `row` in a tree that is `width` wide.
fn error_lines(ui: &Ui, row: &TreeRow, error: &str, width: f32) -> Arc<Galley> {
    let width = width - words_x(row) - metrics::SPACE_16;
    let colour = theme::palette(ui).muted;
    let font = metrics::small();
    bidi::some_lines(ui, error, Start::Left, font, colour, width, ERROR_LINES)
}

/// From the edge of the sidebar to the name of the folder.
fn words_x(row: &TreeRow) -> f32 {
    let arrow = metrics::SPACE_16 + metrics::ICON_SMALL;
    arrow + metrics::ICON + metrics::FIELD_PAD + indent(row)
}

fn indent(row: &TreeRow) -> f32 {
    row.depth as f32 * metrics::INDENT
}

fn folder(ui: &Ui, tree: Id, line: Rect, row: &TreeRow, ring: bool, is_named: bool) -> Option<Did> {
    let p = theme::palette(ui);
    let id = tree.with(&row.path);
    // Not a stop for Tab: the tree has the focus.
    let response = ui.interact(line, id, Sense::CLICK);
    let arrow = Rect::from_min_size(
        pos2(line.left() + indent(row), line.top()),
        vec2(metrics::SPACE_24, line.height()),
    );
    let toggle = (!row.empty).then(|| ui.interact(arrow, id.with("open"), Sense::CLICK));
    response.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, row.name.as_str()));
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_selected(row.selected);
        node.set_level(row.depth + 1);
        if !row.empty {
            node.set_expanded(row.open);
        }
        if let Some(error) = &row.error {
            node.set_description(error.as_str());
        } else if row.loading {
            node.set_description("Loading");
        }
    });

    let over = response.hovered() || toggle.as_ref().is_some_and(Response::hovered);
    let ground = if response.is_pointer_button_down_on() {
        Some(p.tint_pressed())
    } else if row.selected && over {
        Some(p.tint_hover())
    } else if row.selected || over {
        Some(p.tint)
    } else {
        None
    };
    if let Some(ground) = ground {
        let radius = CornerRadius::same(metrics::RADIUS);
        ui.painter().rect_filled(line, radius, ground);
    }
    let second = if ground.is_some() {
        p.second_on_tint()
    } else {
        p.muted
    };
    let middle = line.center().y;
    if let Some(toggle) = &toggle {
        let way = if row.open { "Close" } else { "Open" };
        let name = format!("{way} {}", row.name);
        toggle.widget_info(|| WidgetInfo::labeled(Role::Button, true, name.as_str()));
        let (icon, colour) = match (row.open, toggle.hovered()) {
            (true, true) => (Icon::ChevronDown, p.ink),
            (true, false) => (Icon::ChevronDown, second),
            (false, true) => (Icon::ChevronRight, p.ink),
            (false, false) => (Icon::ChevronRight, second),
        };
        let at = pos2(arrow.center().x, middle);
        icons::paint(ui, icon, at, metrics::ICON_SMALL, colour);
    }
    let icon_x = arrow.left() + metrics::SPACE_16 + metrics::SPACE_6 + metrics::ICON * 0.5;
    let colour = if row.selected { p.ink } else { second };
    let icon = if row.open && !row.empty {
        Icon::FolderOpen
    } else {
        Icon::Folder
    };
    icons::paint(ui, icon, pos2(icon_x, middle), metrics::ICON, colour);

    let painter = ui.painter_at(line);
    let left = line.left() - metrics::SPACE_8 + words_x(row);
    let mut free = line.with_min_x(left);
    free.max.x -= metrics::FIELD_PAD;
    if row.loading {
        let right = Align2::RIGHT_CENTER;
        let (dots, _) = put(ui, &painter, "...", metrics::small(), second, free, right);
        free.max.x = dots.left() - metrics::SPACE_8;
    }
    let font = if row.selected {
        metrics::body_medium()
    } else {
        metrics::body()
    };
    let align = Align2::LEFT_CENTER;
    let name = if is_named { "" } else { &row.name };
    let (_, name) = put(ui, &painter, name, font, p.ink, free, align);
    if ring {
        widgets::paint_ring(ui, line, metrics::RADIUS);
    }
    if widgets::right_clicked(&response) {
        return Some(Did::Menu(row.path.clone()));
    }
    let shown = response.clicked();
    widgets::whole_text(response, &name, &row.name);
    if toggle.is_some_and(|toggle| toggle.clicked()) {
        Some(Did::Toggle(row.path.clone()))
    } else {
        shown.then(|| Did::Show(row.path.clone()))
    }
}

fn error_below(ui: &Ui, tree: Id, line: Rect, row: &TreeRow, text: &str) {
    let at = pos2(
        line.left() - metrics::SPACE_8 + words_x(row),
        line.bottom() + metrics::ROW_GAP,
    );
    let error = error_lines(ui, row, text, line.width() + metrics::SPACE_16);
    let place = Rect::from_min_size(at, error.size());
    let is_cut = error.elided;
    ui.painter().galley(at, error, theme::palette(ui).muted);
    let response = ui.interact(place, tree.with(&row.path).with("error"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    if is_cut {
        bidi::tooltip(response, text, Start::Left);
    }
}

/// New or All notes. Gives whether it was chosen.
fn place_row(ui: &mut Ui, icon: Icon, row: &SidebarRow, menu: impl FnOnce(&Response)) -> bool {
    let response = nav_row(ui, icon, row.label, row.count.as_deref(), row.selected);
    menu(&response);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use notedown_app_model::library::Memory;

    use super::*;

    /// The places of thousands of folders are made once, and again when they are other ones.
    #[test]
    fn the_places_of_the_folders_are_kept() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let library = || Library::new(Memory::default(), None, true).0;
        let (one, other) = (library(), library());
        let mut slots = Slots::default();
        let mut fit = |library: &Library, width: f32| {
            let tree = library.tree();
            let mut output = ctx.run_ui(Default::default(), |ui| {
                slots.fit(ui, tree.built(), tree.rows(), width);
            });
            output.textures_delta.clear();
            assert_eq!(slots.all.len(), tree.rows().len());
            // Marks them: what is made anew has no mark.
            let was_kept = slots.all[0].top < 0.0;
            slots.all[0].top = -1.0;
            was_kept
        };
        assert!(!fit(&one, 200.0));
        assert!(fit(&one, 200.0));
        assert!(!fit(&one, 240.0));
        assert!(fit(&one, 240.0));
        assert!(!fit(&other, 240.0));
    }
}
