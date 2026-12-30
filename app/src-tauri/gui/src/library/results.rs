//! The results of a search in the place of the list: where it looks, the lines between the rows and
//! the rows themselves.

use egui::accesskit::Role;
use egui::{Align2, Id, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use notedown_app_model::rows::{Form, RowKind, RowView};
use notedown_app_model::search::{Line, NOT_HERE, Scope};

use super::list::{Look, tooltip_of};
use super::{Frame, cards, put, table};
use crate::bidi::{Marks, one_line_with};
use crate::{icons, metrics, theme, widgets};

const BUSY: &str = "Searching...";

impl Frame<'_> {
    pub(super) fn is_searching(&self) -> bool {
        self.library.search().is_on
    }

    /// The bar above the results: "This folder" or "Everywhere". Gives where it ends.
    pub(super) fn scope_bar(&mut self, ui: &mut Ui, below: Rect, left: f32) -> f32 {
        let bar = below.with_max_y(below.top() + metrics::SCOPE_BAR);
        let search = self.library.search();
        let known = Scope::ALL.iter().position(|scope| *scope == search.scope);
        let before = known.unwrap_or_default();
        let off = (!search.can_be_here).then_some((0, NOT_HERE));
        let place = Align2::LEFT_CENTER.align_size_within_rect(
            vec2(bar.width() - left, metrics::CONTROL),
            bar.with_min_x(bar.left() + left),
        );
        let mut part = self.part(ui, "scope", place);
        part.set_clip_rect(place.expand(metrics::SPACE_4));
        let mut chosen = before;
        let labels = Scope::ALL.map(Scope::label);
        widgets::segmented_without(&mut part, "Search in", &mut chosen, &labels, off);
        if chosen != before {
            self.act(|library| library.set_scope(Scope::ALL[chosen]));
        }
        self.under(ui, bar);
        bar.bottom()
    }

    /// Says at the right end of `place` that it searches. Gives where that begins.
    pub(super) fn busy(&self, ui: &Ui, place: Rect) -> f32 {
        if !self.library.search().is_busy {
            return place.right();
        }
        let colour = theme::palette(ui).muted;
        let painter = ui.painter().clone();
        let right = Align2::RIGHT_CENTER;
        let (at, _) = put(ui, &painter, BUSY, metrics::small(), colour, place, right);
        label(ui, at, self.root.with("busy"), Role::Label, BUSY);
        at.left()
    }

    /// The headings and the sentences between the rows. `whole` is the place of all rows.
    pub(super) fn lines(&self, ui: &Ui, whole: Rect) {
        for (index, (top, line)) in self.library.rows().lines().iter().enumerate() {
            let (role, text, font) = match line {
                Line::Heading(text) => (Role::Heading, *text, metrics::small_medium()),
                Line::Text(text) => (Role::Label, *text, metrics::secondary()),
            };
            let size = vec2(whole.width(), metrics::TABLE_ROW);
            let slot = Rect::from_min_size(pos2(whole.left(), whole.top() + top), size);
            if !ui.is_rect_visible(slot) {
                continue;
            }
            let words = slot.shrink2(vec2(metrics::SPACE_20, 0.0));
            let colour = theme::palette(ui).muted;
            let painter = ui.painter().clone();
            let left = Align2::LEFT_CENTER;
            let (at, line) = put(ui, &painter, text, font, colour, words, left);
            let id = self.list_id().with(("line", index));
            widgets::whole_text(label(ui, at, id, role, text), &line, text);
        }
    }
}

fn label(ui: &Ui, place: Rect, id: Id, role: Role, text: &str) -> egui::Response {
    let response = ui.interact(place, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(role, true, text));
    response
}

/// Draws a result. Gives the whole text when a part of it was cut.
pub(super) fn row(ui: &Ui, place: Rect, row: &RowView, form: Form, look: Look) -> Option<String> {
    match (form, &row.marks) {
        (Form::Cards, Some(_)) => cards::card(ui, place, row, look),
        (Form::Cards, None) => two_lines(ui, place, row, look),
        (Form::Table, _) => wide(ui, place, row, look),
    }
}

/// In the table: the name on the left and the folder on the right. A note that was found by its text
/// has its page at the end and the found line below.
fn wide(ui: &Ui, place: Rect, row: &RowView, look: Look) -> Option<String> {
    let painter = ui.painter_at(place);
    let (left, right) = (Align2::LEFT_CENTER, Align2::RIGHT_CENTER);
    let free = place.shrink2(vec2(metrics::SPACE_12, 0.0));
    let (first, second) = if row.marks.is_some() {
        let (first, second) = halves(free);
        (first, Some(second))
    } else {
        (free, None)
    };
    let name = first.with_max_x(first.center().x - metrics::SPACE_12);
    let name = icon(ui, name, row.kind, look);
    let mut folder = first.with_min_x(first.center().x);
    if !row.pages.is_empty() {
        let (font, colour) = (metrics::small(), look.second);
        let (page, _) = put(ui, &painter, &row.pages, font, colour, folder, right);
        folder.max.x = page.left() - metrics::SPACE_12;
    }
    let font = if look.picked || second.is_some() {
        metrics::body_medium()
    } else {
        metrics::body()
    };
    let (_, shown) = put(ui, &painter, &row.name, font, look.first, name, left);
    let mut is_cut = shown.elided;
    let (font, colour) = (metrics::secondary(), look.second);
    let (_, shown) = put(ui, &painter, &row.folder, font, colour, folder, left);
    is_cut |= shown.elided;

    let mut text_is_cut = false;
    if let (Some(second), Some(text), Some(places)) = (second, &row.text, &row.marks) {
        let second = second.with_min_x(name.left());
        let marks = Marks::new(text.as_str(), places, look.first);
        let (font, colour) = (metrics::secondary(), look.second);
        let line = one_line_with(ui, text.as_str(), &marks, font, colour, second.width());
        text_is_cut = line.elided;
        let at = left.align_size_within_rect(line.size(), second);
        painter.galley(at.min, line, colour);
    }
    tooltip_of(row, is_cut, text_is_cut)
}

/// Beside a note: a file with its folder below its name.
fn two_lines(ui: &Ui, place: Rect, row: &RowView, look: Look) -> Option<String> {
    let painter = ui.painter_at(place);
    let left = Align2::LEFT_CENTER;
    let (first, second) = halves(place.shrink2(vec2(metrics::SPACE_12, 0.0)));
    let first = icon(ui, first, row.kind, look);
    let font = metrics::body_medium();
    let (_, name) = put(ui, &painter, &row.name, font, look.first, first, left);
    let second = second.with_min_x(first.left());
    let (font, colour) = (metrics::small(), look.second);
    let (_, folder) = put(ui, &painter, &row.folder, font, colour, second, left);
    tooltip_of(row, name.elided || folder.elided, false)
}

/// The two lines of a row of [`metrics::DOUBLE_ROW`].
fn halves(place: Rect) -> (Rect, Rect) {
    let place = place.shrink2(vec2(0.0, metrics::SPACE_2));
    let middle = place.center().y;
    (place.with_max_y(middle), place.with_min_y(middle))
}

/// Draws what kind of file it is. Gives the place right of it.
fn icon(ui: &Ui, line: Rect, kind: RowKind, look: Look) -> Rect {
    let x = line.left() + metrics::SPACE_2 + metrics::ICON * 0.5;
    let at = pos2(x, line.center().y);
    icons::paint(ui, table::icon_of(kind), at, metrics::ICON, look.second);
    line.with_min_x(x + metrics::ICON * 0.5 + metrics::FIELD_PAD)
}
