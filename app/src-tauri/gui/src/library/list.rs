//! The list in both forms: its scrolling, its keys and what VoiceOver knows of it.

use egui::accesskit::Role;
use egui::{
    Align2, CornerRadius, EventFilter, Id, Key, PointerButton, Pos2, Rect, Response, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use notedown_app_model::bin::RESTORING;
use notedown_app_model::library::{Library, NameAt};
use notedown_app_model::rows::{Form, Move, RowId, RowKind, RowView};
use notedown_app_model::sort::ListKind;

use super::drop::View;
use super::{Frame, alone, cards, put, results, table};
use crate::icons::{self, Icon};
use crate::widgets::{self, OpenedBy};
use crate::{bidi, metrics, theme};

#[derive(Debug)]
pub(super) struct ListUi {
    /// Where the next frame scrolls to.
    jump: Option<f32>,
    /// The row of the last click. The second click of two counts only for the same row: after the
    /// first one another row can be under the pointer.
    pub(super) clicked: Option<RowId>,
    /// What the user did with a row in this frame.
    did: Option<(RowId, Did)>,
    /// For a drag.
    pub(super) view: View,
}

impl Default for ListUi {
    /// egui can still know where the window of before was scrolled to.
    fn default() -> Self {
        Self {
            jump: Some(0.0),
            clicked: None,
            did: None,
            view: View::default(),
        }
    }
}

impl ListUi {
    pub(super) fn leave_account(&mut self) {
        self.clicked = None;
        self.did = None;
    }

    pub(super) fn go_to_top(&mut self) {
        self.jump = Some(0.0);
    }
}

/// The colours of a row.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub picked: bool,
    /// There is a field in the place of its name.
    pub is_named: bool,
    pub first: egui::Color32,
    pub second: egui::Color32,
}

impl Look {
    /// The name to draw.
    pub fn name<'a>(&self, row: &'a RowView) -> &'a str {
        if self.is_named { "" } else { &row.name }
    }
}

/// What a row has to say after it was drawn.
pub(super) struct Drawn {
    /// The whole text when a part of it was cut.
    pub cut: Option<String>,
    /// Where its name stands.
    pub name: Rect,
}

/// What the user did with a row.
#[derive(Clone, Copy, Debug)]
enum Did {
    Click,
    DoubleClick,
    /// With the place of the pointer.
    RightClick(Pos2),
    Restore,
}

const KEYS: [Key; 8] = [
    Key::ArrowUp,
    Key::ArrowDown,
    Key::PageUp,
    Key::PageDown,
    Key::Home,
    Key::End,
    Key::Enter,
    Key::Space,
];

impl Frame<'_> {
    /// Call it before the list is drawn, so that this frame shows what the keys did.
    fn list_keys(&mut self, ui: &Ui) {
        let id = self.list_id();
        if !ui.memory(|memory| memory.has_focus(id)) || self.window.menu.is_open() {
            return;
        }
        self.file_keys(ui, self.menu_place());
        let filter = EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
        // A held Return opens one thing.
        let enters = ui.input(|input| {
            widgets::key_goes_down(input, Key::Enter) || widgets::key_goes_down(input, Key::Space)
        });
        let now_ms = self.around.now_ms;
        let mut entered = false;
        for key in widgets::keys(ui.ctx(), &KEYS) {
            let by = match key {
                Key::ArrowUp => Move::Up,
                Key::ArrowDown => Move::Down,
                Key::PageUp => Move::PageUp,
                Key::PageDown => Move::PageDown,
                Key::Home => Move::Home,
                Key::End => Move::End,
                _ => {
                    if enters && !std::mem::replace(&mut entered, true) {
                        self.act(Library::enter);
                    }
                    continue;
                }
            };
            self.act(|library| library.key(by, now_ms));
        }
    }

    /// Below the picked row, for a menu that a key opens.
    fn menu_place(&self) -> Pos2 {
        let (rows, view) = (self.library.rows(), self.window.list.view);
        let place = view.place;
        let bottom = rows
            .picked()
            .map_or(0.0, |row| rows.offset(row) + metrics::TABLE_ROW);
        let y = place.top() + bottom - view.top;
        pos2(
            place.left() + metrics::SPACE_24,
            y.clamp(place.top(), place.bottom().max(place.top())),
        )
    }

    /// The rows in `place`, or the text in their place.
    pub(super) fn list(&mut self, ui: &mut Ui, place: Rect) {
        self.list_keys(ui);
        // The ring of the last row needs some room.
        let place = place.with_max_y(place.bottom() - metrics::SPACE_4);
        let view = self.library.list();
        let id = self.list_id();
        let response = ui.interact(place, id, Sense::click());
        if response.clicked_by(PointerButton::Primary) {
            response.request_focus();
        }
        self.pointed.list(place);
        if widgets::right_clicked(&response) {
            response.request_focus();
            let at = response.interact_pointer_pos();
            self.open_list_menu(at.unwrap_or(place.min), OpenedBy::Pointer);
        }
        let is_searching = self.is_searching();
        let is_folder = self.library.kind() == ListKind::Folder;
        response.widget_info(|| {
            let name = if is_searching {
                "Search results"
            } else if is_folder {
                "Files and folders"
            } else {
                view.title.as_str()
            };
            WidgetInfo::labeled(Role::ListBox, true, name)
        });
        // macOS does not get the place of a row from it: accesskit_macos has no words for that. In the
        // name of each row it would be heard with every key, so it is left out there.
        if view.instead.is_none() {
            let count = self.library.rows().len();
            ui.ctx()
                .accesskit_node_builder(id, |node| node.set_size_of_set(count));
        }
        let ring = response.has_focus() && self.window.by_key;

        if let Some(instead) = &view.instead {
            let bottom = alone(ui, place, &instead.text);
            if instead.settings.is_some() {
                let below = place.with_min_y(bottom + metrics::SPACE_16);
                let mut part = self.part(ui, "help of the list", below);
                part.vertical_centered(|ui| self.settings_button(ui, instead));
            }
            if ring {
                widgets::paint_ring(ui, place.shrink(metrics::SPACE_4), metrics::RADIUS);
            }
            // Nothing scrolls here, also not below a drag.
            self.window.list.view = View::default();
            return;
        }

        let mut inner = ui.new_child(
            UiBuilder::new()
                .scope_id(self.root.with("rows"))
                .accessibility_parent(id)
                .max_rect(place),
        );
        theme::fade_nothing(&mut inner);
        let mut area = ScrollArea::vertical()
            .id_salt("scroll")
            .auto_shrink(false)
            .max_height(place.height());
        let jump = self.window.list.jump.take();
        let pull = self.window.list.view.pull.take();
        let room = self.new_folder_room();
        let row = self.library.take_jump();
        let row = row.map(|top| if top > 0.0 { top + room } else { top });
        if let Some(top) = pull.or(row).or(jump) {
            area = area.vertical_scroll_offset(top);
        }
        let output = area.show_viewport(&mut inner, |ui, viewport| {
            let top = (viewport.min.y - room).max(0.0);
            let commands = self.library.scrolled(top, viewport.height());
            self.commands.core.extend(commands);
            self.rows(ui, view.below, ring, room)
        });
        self.window.list.view = View {
            place,
            top: output.state.clamped_offset().y,
            whole: output.content_size.y,
            pull: None,
        };
        let did = output.inner;
        if did.is_some() {
            response.request_focus();
        }
        self.window.list.did = did;
        // The size of the view can ask for another place.
        let jump = self.library.take_jump();
        if jump.is_some() {
            self.window.list.jump = jump;
            ui.ctx().request_repaint();
        }
    }

    /// Does what the user did with a row. A drag that ends on a row is no click on it.
    pub(super) fn did_row(&mut self) {
        let Some((row, did)) = self.window.list.did.take() else {
            return;
        };
        let row = &row;
        match did {
            Did::Click => {
                self.window.list.clicked = Some(row.clone());
                self.act(|library| library.click(row));
            }
            Did::DoubleClick => {
                if self.window.list.clicked.as_ref() == Some(row) {
                    self.act(|library| library.double_click(row));
                }
            }
            Did::RightClick(at) => {
                self.act(|library| library.right_click(row));
                self.open_row_menu(at, OpenedBy::Pointer);
            }
            Did::Restore => {
                if let RowId::Bin(key) = row {
                    self.commands.files.extend(self.work.restore(key));
                    self.acted = true;
                }
            }
        }
    }

    /// Draws the rows in view into a `Ui` that stands for the whole list.
    fn rows(
        &mut self,
        ui: &mut Ui,
        below: Option<&str>,
        ring: bool,
        room: f32,
    ) -> Option<(RowId, Did)> {
        let rows = self.library.rows();
        let (count, form) = (rows.len(), rows.form());
        let first = rows.visible().rows.start;
        let picked = rows.picked();
        let is_searching = self.is_searching();
        // Results have a folder, whatever the list behind them is.
        let kind = if is_searching {
            ListKind::Notes
        } else {
            self.library.kind()
        };
        let above = Rect::from_min_size(ui.max_rect().min, vec2(ui.available_width(), room));
        let whole = Rect::from_min_size(above.left_bottom(), vec2(above.width(), rows.height()));
        let end = if below.is_some() {
            metrics::TABLE_ROW
        } else {
            0.0
        };
        ui.expand_to_include_rect(above.union(whole.with_max_y(whole.bottom() + end)));
        // The field for a name can be in a row that is out of view.
        let named = match self.name_at() {
            Some(NameAt::Row(path)) => self.library.rows().index_of_path(&path),
            _ => None,
        };
        let rows = self.library.rows();
        let mut name = named.map(|row| {
            let at = pos2(
                whole.left() + metrics::SPACE_20,
                whole.top() + rows.offset(row),
            );
            Rect::from_min_size(at, vec2(metrics::FIELD_W, metrics::TABLE_ROW))
        });

        self.lines(ui, whole);

        let list = self.list_id();
        let view = self
            .library
            .rows_in_view(self.around.now_ms, self.around.local);
        let slot_of = |row: &RowView| {
            let at = pos2(whole.left(), whole.top() + row.top);
            Rect::from_min_size(at, vec2(whole.width(), row.height))
        };
        let mut did = None;
        let mut pressed = None;
        let mut fields = Vec::new();
        let is_pressed = ui.input(|input| input.pointer.primary_pressed());
        for (index, row) in (first..).zip(view) {
            let slot = slot_of(row);
            let is_picked = picked == Some(index);
            let response = row_response(ui, list, slot, row, index, is_picked, kind);
            did = did_with(&response, &row.id).or(did);
            if is_pressed && response.is_pointer_button_down_on() {
                pressed = Some(row.id.clone());
            }
            if row.kind == RowKind::Folder {
                self.pointed.row(&row.id, response.rect, ui.clip_rect());
            }
            if !ui.is_rect_visible(slot) {
                continue;
            }
            let restore = match &row.id {
                RowId::Bin(key) => match self.work.bin.restoring(key) {
                    Some(now) if now.field.is_some() && !now.is_busy() => {
                        fields.push((key.clone(), row.kind, response.rect));
                        Restore::Field
                    }
                    Some(_) => Restore::Busy,
                    None => Restore::Button,
                },
                _ => Restore::None,
            };
            let is_named = named == Some(index) || restore == Restore::Field;
            let look = ground(ui, &response, is_picked, is_named);
            if restore == Restore::Field {
                continue;
            }
            let drawn = match (form, row.kind) {
                _ if is_searching => results::row(ui, response.rect, row, form, look),
                (Form::Table, _) => table::row(ui, response.rect, row, kind, look),
                (Form::Cards, RowKind::Note) => cards::card(ui, response.rect, row, look),
                (Form::Cards, _) => cards::line(ui, response.rect, row, look),
            };
            let is_card = row.kind == RowKind::Note && (!is_searching || row.marks.is_some());
            if form == Form::Cards
                && is_card
                && index + 1 < count
                && !is_picked
                && picked != Some(index + 1)
            {
                cards::rule_below(ui, slot);
            }
            if is_picked && ring {
                let mut around = ui.new_child(UiBuilder::new());
                // The first row and the last one have their ring outside of what scrolls.
                around.set_clip_rect(ui.clip_rect().expand(metrics::SPACE_4));
                widgets::paint_ring(&around, response.rect, metrics::RADIUS);
            }
            if named == Some(index) {
                name = Some(drawn.name);
            }
            if matches!(restore, Restore::Button | Restore::Busy)
                && restore_button(ui, &response, row, look, restore == Restore::Busy)
            {
                did = Some((row.id.clone(), Did::Restore));
            }
            if let Some(text) = drawn.cut {
                bidi::tooltip(response, &text, bidi::Start::AsWritten);
            }
        }
        if let Some(row) = pressed {
            self.press_row(ui, Some(&row));
        }
        for (key, kind, place) in fields {
            let mut place = place.shrink2(vec2(metrics::SPACE_12, 0.0));
            // Its buttons end where the ones of the other rows end.
            place.max.x += metrics::SPACE_4;
            let at = place.left() + metrics::SPACE_2 + metrics::ICON * 0.5;
            let colour = theme::palette(ui).ink;
            let (icon, at) = (table::icon_of(kind), pos2(at, place.center().y));
            icons::paint(ui, icon, at, metrics::ICON, colour);
            place.min.x = at.x + metrics::ICON * 0.5 + metrics::FIELD_PAD;
            self.restore_field(ui, &key, place, None);
        }
        if room > 0.0 {
            name = Some(new_folder_row(ui, above));
        }
        if let Some(name) = name {
            self.typed_name(ui, name);
        }
        // The keys start from the picked row also when it scrolled away, so VoiceOver has to know it.
        let away = self
            .library
            .picked_out_of_view(self.around.now_ms, self.around.local);
        if let Some((index, row)) = away {
            let response = row_response(ui, list, slot_of(&row), &row, index, true, kind);
            did = did_with(&response, &row.id).or(did);
        }
        if ring && picked.is_none() {
            let place = ui.clip_rect().shrink(metrics::SPACE_4);
            widgets::paint_ring(ui, place, metrics::RADIUS);
        }
        if let Some(text) = below {
            let line = Rect::from_min_size(
                pos2(whole.left() + metrics::SPACE_20, whole.bottom()),
                vec2(whole.width(), metrics::TABLE_ROW),
            );
            let colour = theme::palette(ui).muted;
            let painter = ui.painter().clone();
            let align = egui::Align2::LEFT_CENTER;
            put(
                ui,
                &painter,
                text,
                metrics::secondary(),
                colour,
                line,
                align,
            );
        }
        did
    }
}

/// How a row of the bin comes back.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Restore {
    /// It is no row of the bin.
    None,
    Button,
    Busy,
    Field,
}

/// The ground of the row for the name of a new folder. Gives where the name goes.
fn new_folder_row(ui: &Ui, slot: Rect) -> Rect {
    let p = theme::palette(ui);
    let row = slot.shrink2(vec2(metrics::SPACE_8, 0.0));
    let row = row.with_max_y(slot.bottom() - metrics::ROW_GAP);
    ui.painter().rect_filled(row, metrics::RADIUS, p.tint);
    let x = row.left() + metrics::SPACE_12 + metrics::SPACE_2 + metrics::ICON * 0.5;
    let at = pos2(x, row.center().y);
    icons::paint(ui, Icon::Folder, at, metrics::ICON, p.second_on_tint());
    let left = x + metrics::ICON * 0.5 + metrics::FIELD_PAD;
    let right = (left + metrics::FIELD_W).min(row.right() - metrics::SPACE_12);
    Rect::from_x_y_ranges(left..=right, row.y_range())
}

/// The button of a row of the bin. It is no stop for Tab, as the row: the menu of the row and the bar
/// above have the same for the keys.
fn restore_button(ui: &Ui, response: &Response, row: &RowView, look: Look, is_busy: bool) -> bool {
    let size = vec2(metrics::RESTORE_W, metrics::CONTROL);
    let place = response.rect.shrink2(vec2(metrics::SPACE_8, 0.0));
    let place = Align2::RIGHT_CENTER.align_size_within_rect(size, place);
    let sense = if is_busy { Sense::HOVER } else { Sense::CLICK };
    let button = ui.interact(place, response.id.with("restore"), sense);
    let text = if is_busy { RESTORING } else { "Restore" };
    button.widget_info(|| WidgetInfo::labeled(Role::Button, !is_busy, text));
    ui.ctx()
        .accesskit_node_builder(button.id, |node| node.set_description(row.name.as_str()));
    let p = theme::palette(ui);
    let (ground, colour) = if is_busy {
        (egui::Color32::TRANSPARENT, look.second)
    } else if button.hovered() {
        (look.first, if look.picked { p.ink } else { p.background })
    } else {
        (egui::Color32::TRANSPARENT, look.first)
    };
    let radius = CornerRadius::same(metrics::RADIUS);
    let edge = if is_busy { ground } else { look.second };
    let edge = Stroke::new(metrics::LINE, edge);
    ui.painter()
        .rect(place, radius, ground, edge, StrokeKind::Inside);
    let (font, middle) = (metrics::small_medium(), Align2::CENTER_CENTER);
    put(ui, ui.painter(), text, font, colour, place, middle);
    button.clicked()
}

fn did_with(response: &Response, row: &RowId) -> Option<(RowId, Did)> {
    let did = if widgets::right_clicked(response) {
        Did::RightClick(
            response
                .interact_pointer_pos()
                .unwrap_or(response.rect.center()),
        )
    } else if response.double_clicked() {
        Did::DoubleClick
    } else if response.clicked() {
        Did::Click
    } else {
        return None;
    };
    Some((row.clone(), did))
}

/// The part of the list that belongs to a row, and its node. The list names the picked one.
fn row_response(
    ui: &Ui,
    list: Id,
    slot: Rect,
    row: &RowView,
    index: usize,
    picked: bool,
    kind: ListKind,
) -> Response {
    let place = slot.shrink2(vec2(metrics::SPACE_8, 0.0));
    let place = place.with_max_y(slot.bottom() - metrics::ROW_GAP);
    // Not a stop for Tab: the list has the focus.
    let response = ui.interact(place, list.with(&row.id), Sense::CLICK);
    response.widget_info(|| WidgetInfo::labeled(Role::ListBoxOption, true, spoken(row, kind)));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_selected(picked);
        node.set_position_in_set(index);
        if let Some(text) = &row.text {
            node.set_description(text.as_str());
        }
    });
    if picked {
        let row = response.id.accesskit_id();
        ui.ctx()
            .accesskit_node_builder(list, |node| node.set_active_descendant(row));
    }
    response
}

/// A row in words: its name, what it is, and all that its columns say. In a folder everything is in
/// the same place, so that is not said.
fn spoken(row: &RowView, list: ListKind) -> String {
    let kind = match row.kind {
        RowKind::Folder => "folder",
        RowKind::File => "file",
        RowKind::Note if row.new => "new note",
        RowKind::Note => "note",
    };
    let pages = match row.pages.as_str() {
        "" => String::new(),
        // It has its word already.
        page if row.marks.is_some() => page.to_owned(),
        "1" => "1 page".to_owned(),
        pages => format!("{pages} pages"),
    };
    let folder = if list == ListKind::Folder {
        ""
    } else {
        row.folder.as_str()
    };
    let parts = [&row.name, kind, folder, &pages, &row.size, &row.when];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(", ")
}

/// Fills the row and says which colours can be read on it.
///
/// With a field in it the row is only tinted, so that the ring of the field can be seen.
fn ground(ui: &Ui, response: &Response, picked: bool, is_named: bool) -> Look {
    let p = theme::palette(ui);
    let picked = picked && !is_named;
    let (ground, first, second) = if is_named {
        (Some(p.tint), p.ink, p.second_on_tint())
    } else if picked {
        (Some(p.ink), p.background, p.second_on_ink())
    } else if response.is_pointer_button_down_on() {
        (Some(p.tint_pressed()), p.ink, p.ink)
    } else if response.hovered() {
        (Some(p.tint), p.ink, p.second_on_tint())
    } else {
        (None, p.ink, p.muted)
    };
    if let Some(ground) = ground {
        let radius = CornerRadius::same(metrics::RADIUS);
        ui.painter().rect_filled(response.rect, radius, ground);
    }
    Look {
        picked,
        is_named,
        first,
        second,
    }
}

/// The mark of a new note, before its name.
pub(super) fn new_dot(ui: &Ui, row: Rect, y: f32, colour: egui::Color32) {
    let at = pos2(row.left() + metrics::SPACE_2 + metrics::NEW_DOT * 0.5, y);
    ui.painter()
        .circle_filled(at, metrics::NEW_DOT * 0.5, colour);
}

/// The texts for the tooltip of a row: what was cut.
pub(super) fn tooltip_of(row: &RowView, name_is_cut: bool, text_is_cut: bool) -> Option<String> {
    let text = row.text.as_ref().filter(|_| text_is_cut);
    let parts = [
        name_is_cut.then_some(row.place.as_str()),
        text.map(|text| text.as_str()),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}
