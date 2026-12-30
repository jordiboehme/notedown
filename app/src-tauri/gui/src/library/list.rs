//! The list in both forms: its scrolling, its keys and what VoiceOver knows of it.

use egui::accesskit::Role;
use egui::{
    CornerRadius, EventFilter, Id, Key, PointerButton, Rect, Response, ScrollArea, Sense, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use notedown_app_model::library::Library;
use notedown_app_model::rows::{Form, Move, RowId, RowKind, RowView};
use notedown_app_model::sort::ListKind;

use super::{Frame, alone, cards, put, results, table};
use crate::{bidi, metrics, theme, widgets};

#[derive(Debug)]
pub(super) struct ListUi {
    /// Where the next frame scrolls to.
    jump: Option<f32>,
    /// The row of the last click. The second click of two counts only for the same row: after the
    /// first one another row can be under the pointer.
    pub(super) clicked: Option<RowId>,
}

impl Default for ListUi {
    /// egui can still know where the window of before was scrolled to.
    fn default() -> Self {
        Self {
            jump: Some(0.0),
            clicked: None,
        }
    }
}

impl ListUi {
    pub(super) fn leave_account(&mut self) {
        self.clicked = None;
    }
}

/// The colours of a row.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub picked: bool,
    pub first: egui::Color32,
    pub second: egui::Color32,
}

/// What the user did with a row.
enum Did {
    Click,
    DoubleClick,
    RightClick,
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
        if !ui.memory(|memory| memory.has_focus(id)) {
            return;
        }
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
        if let Some(top) = self.library.take_jump().or(jump) {
            area = area.vertical_scroll_offset(top);
        }
        let output = area.show_viewport(&mut inner, |ui, viewport| {
            let commands = self.library.scrolled(viewport.min.y, viewport.height());
            self.commands.core.extend(commands);
            self.rows(ui, view.below, ring)
        });
        let did = output.inner;
        // The size of the view or the click on a row can ask for another place.
        if let Some((row, did)) = did {
            response.request_focus();
            self.did(&row, &did);
        }
        self.window.list.jump = self.library.take_jump();
        if self.window.list.jump.is_some() {
            ui.ctx().request_repaint();
        }
    }

    fn did(&mut self, row: &RowId, did: &Did) {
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
            Did::RightClick => self.act(|library| library.right_click(row)),
        }
    }

    /// Draws the rows in view into a `Ui` that stands for the whole list.
    fn rows(&mut self, ui: &mut Ui, below: Option<&str>, ring: bool) -> Option<(RowId, Did)> {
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
        let whole =
            Rect::from_min_size(ui.max_rect().min, vec2(ui.available_width(), rows.height()));
        let end = if below.is_some() {
            metrics::TABLE_ROW
        } else {
            0.0
        };
        ui.expand_to_include_rect(whole.with_max_y(whole.bottom() + end));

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
        for (index, row) in (first..).zip(view) {
            let slot = slot_of(row);
            let is_picked = picked == Some(index);
            let response = row_response(ui, list, slot, row, index, is_picked, kind);
            did = did_with(&response, &row.id).or(did);
            if !ui.is_rect_visible(slot) {
                continue;
            }
            let look = ground(ui, &response, is_picked);
            let whole_text = match (form, row.kind) {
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
            if let Some(text) = whole_text {
                bidi::tooltip(response, &text, bidi::Start::AsWritten);
            }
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

fn did_with(response: &Response, row: &RowId) -> Option<(RowId, Did)> {
    let did = if response.double_clicked() {
        Did::DoubleClick
    } else if response.clicked() {
        Did::Click
    } else if response.secondary_clicked() {
        Did::RightClick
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
fn ground(ui: &Ui, response: &Response, picked: bool) -> Look {
    let p = theme::palette(ui);
    let (ground, first, second) = if picked {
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
