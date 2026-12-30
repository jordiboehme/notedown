//! The results of a search in the place of the list: where it looks, the lines between the rows and
//! the rows themselves.

use egui::accesskit::Role;
use egui::{Align2, FontId, Id, Painter, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use notedown_app_model::library::Library;
use notedown_app_model::rows::{Form, RowKind, RowView};
use notedown_app_model::search::{Line, NOT_HERE, Scope};

use super::list::{Drawn, Look, tooltip_of};
use super::status_line::LINES;
use super::{Frame, cards, put, table};
use crate::bidi::{Marks, found_lines, one_line_with};
use crate::{icons, metrics, theme, widgets};

const BUSY: &str = "Searching...";

impl Frame<'_> {
    pub(super) fn is_searching(&self) -> bool {
        self.library.is_searching()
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
        let labels = search.labels;
        widgets::segmented_without(&mut part, "Search in", &mut chosen, &labels, off);
        if chosen != before {
            self.act(|library| library.set_scope(Scope::ALL[chosen]));
        }
        self.under(ui, bar);
        bar.bottom()
    }

    /// In a wide list "Searching..." has room beside the switch. Else it stands beside the title.
    pub(super) fn has_room_for_busy(&self, ui: &Ui, width: f32) -> bool {
        let switch = widgets::segmented_width(ui, &self.library.search().labels);
        let busy = widgets::width_of(ui, BUSY, metrics::small());
        let between = metrics::SPACE_16 + metrics::SPACE_8;
        between + switch + busy + metrics::SPACE_16 <= width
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
    pub(super) fn lines(&mut self, ui: &mut Ui, whole: Rect) {
        let lines = self.library.rows().lines();
        let place = |top: f32, height: f32| {
            let size = vec2(whole.width(), height);
            let slot = Rect::from_min_size(pos2(whole.left(), whole.top() + top), size);
            let words = slot.shrink2(vec2(metrics::SPACE_20, 0.0));
            ui.is_rect_visible(slot).then_some(words)
        };
        let mut problems = Vec::new();
        for (index, (top, line)) in lines.iter().enumerate() {
            let (role, text, font) = match line {
                Line::Heading(text) => (Role::Heading, *text, metrics::small_medium()),
                Line::Text(text) => (Role::Label, *text, metrics::secondary()),
                Line::Error(text) => {
                    let (height, most) = match self.library.rows().form() {
                        Form::Table => (metrics::TABLE_ROW, 1),
                        Form::Cards => (metrics::PROBLEM_ROW, LINES),
                    };
                    let words = place(*top, height);
                    problems.extend(words.map(|words| (index, words, text.clone(), most)));
                    continue;
                }
            };
            let Some(words) = place(*top, metrics::TABLE_ROW) else {
                continue;
            };
            let colour = theme::palette(ui).muted;
            let painter = ui.painter().clone();
            let left = Align2::LEFT_CENTER;
            let (at, line) = put(ui, &painter, text, font, colour, words, left);
            let id = self.list_id().with(("line", index));
            widgets::whole_text(label(ui, at, id, role, text), &line, text);
        }
        for (index, words, text, most) in problems {
            let mut part = self.part(ui, "problem", words);
            part.push_id(index, |ui| {
                ui.set_clip_rect(words.expand(metrics::SPACE_6).intersect(ui.clip_rect()));
                if self.problem(ui, &text, "Try Again", most) {
                    self.act(Library::try_again);
                }
            });
        }
    }
}

fn label(ui: &Ui, place: Rect, id: Id, role: Role, text: &str) -> egui::Response {
    let response = ui.interact(place, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(role, true, text));
    response
}

/// Draws a result. Gives the whole text when a part of it was cut.
pub(super) fn row(ui: &Ui, place: Rect, row: &RowView, form: Form, look: Look) -> Drawn {
    match (form, &row.marks) {
        (Form::Cards, Some(_)) => cards::card(ui, place, row, look),
        (Form::Cards, None) => two_lines(ui, place, row, look),
        (Form::Table, _) => wide(ui, place, row, look),
    }
}

/// In the table: the name on the left and the folder on the right. A note that was found by its text
/// has its page at the end and the found line below.
fn wide(ui: &Ui, place: Rect, row: &RowView, look: Look) -> Drawn {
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
    let mut is_cut = marked_name(ui, &painter, row, font, look, name);
    let (font, colour) = (metrics::secondary(), look.second);
    let (_, shown) = put(ui, &painter, &row.folder, font, colour, folder, left);
    is_cut |= shown.elided;

    let mut text_is_cut = false;
    if let (Some(second), Some(text), Some(places)) = (second, &row.text, &row.marks) {
        let second = second.with_min_x(name.left());
        let marks = Marks::new(text.as_str(), places, look.first);
        let (font, colour) = (metrics::secondary(), look.second);
        let line = found_lines(ui, text.as_str(), &marks, font, colour, second.width(), 1);
        text_is_cut = line.elided;
        let at = left.align_size_within_rect(line.size(), second);
        painter.galley(at.min, line, colour);
    }
    Drawn {
        cut: tooltip_of(row, is_cut, text_is_cut),
        name,
    }
}

/// Beside a note: a file with its folder below its name.
fn two_lines(ui: &Ui, place: Rect, row: &RowView, look: Look) -> Drawn {
    let painter = ui.painter_at(place);
    let left = Align2::LEFT_CENTER;
    let (first, second) = halves(place.shrink2(vec2(metrics::SPACE_12, 0.0)));
    let first = icon(ui, first, row.kind, look);
    let font = metrics::body_medium();
    let name_is_cut = marked_name(ui, &painter, row, font, look, first);
    let second = second.with_min_x(first.left());
    let (font, colour) = (metrics::small(), look.second);
    let (_, folder) = put(ui, &painter, &row.folder, font, colour, second, left);
    Drawn {
        cut: tooltip_of(row, name_is_cut || folder.elided, false),
        name: first,
    }
}

/// Draws the name with what was found in it. True when a part of it was cut.
fn marked_name(
    ui: &Ui,
    painter: &Painter,
    row: &RowView,
    font: FontId,
    look: Look,
    place: Rect,
) -> bool {
    if look.is_named {
        return false;
    }
    let marks = Marks::new(&row.name, &row.name_marks, look.first);
    let line = one_line_with(ui, &row.name, &marks, font, look.first, place.width());
    let is_cut = line.elided;
    let at = Align2::LEFT_CENTER.align_size_within_rect(line.size(), place);
    painter.galley(at.min, line, look.first);
    is_cut
}

/// The two lines in the middle of a row. What is higher than [`metrics::DOUBLE_ROW`] is room around
/// them.
fn halves(place: Rect) -> (Rect, Rect) {
    let middle = place.center().y;
    let size = vec2(place.width(), metrics::DOUBLE_ROW);
    let place = Rect::from_center_size(place.center(), size);
    (place.with_max_y(middle), place.with_min_y(middle))
}

/// Draws what kind of file it is. Gives the place right of it.
fn icon(ui: &Ui, line: Rect, kind: RowKind, look: Look) -> Rect {
    let x = line.left() + metrics::SPACE_2 + metrics::ICON * 0.5;
    let at = pos2(x, line.center().y);
    icons::paint(ui, table::icon_of(kind), at, metrics::ICON, look.second);
    line.with_min_x(x + metrics::ICON * 0.5 + metrics::FIELD_PAD)
}
