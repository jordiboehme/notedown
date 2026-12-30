//! The narrow list beside an open note: a card for each note, a line for the rest.

use egui::{Align2, Rect, Stroke, Ui, pos2, vec2};
use notedown_app_model::rows::RowView;

use super::list::{Look, new_dot, tooltip_of};
use super::{put, table};
use crate::{bidi, icons, metrics, theme};

/// How many lines of the note a card shows.
const LINES: usize = 2;

/// Draws a card. Gives the whole text when a part of it was cut.
pub(super) fn card(ui: &Ui, place: Rect, row: &RowView, look: Look) -> Option<String> {
    let painter = ui.painter_at(place);
    let free = place.shrink2(vec2(metrics::SPACE_12, 0.0));
    let line = |top: f32, height: f32| {
        Rect::from_min_size(
            pos2(free.left(), place.top() + top),
            vec2(free.width(), height),
        )
    };
    let head = line(metrics::SPACE_8, metrics::SPACE_20);
    let right = Align2::RIGHT_CENTER;
    let left = Align2::LEFT_CENTER;
    let (when, _) = put(
        ui,
        &painter,
        // A note that a search found by its text says where it is.
        if row.marks.is_some() {
            &row.pages
        } else {
            &row.when
        },
        metrics::small(),
        look.second,
        head,
        right,
    );
    let name = head.with_max_x(when.left() - metrics::SPACE_12);
    let font = metrics::body_strong();
    let (_, name) = put(ui, &painter, &row.name, font, look.first, name, left);
    if row.new {
        new_dot(ui, place, head.center().y, look.first);
    }
    let mut text_is_cut = false;
    // While the text is still on its way, the folder keeps the place that most cards have.
    let mut folder_y = if row.text_is_known {
        metrics::CARD_TEXT_Y
    } else {
        metrics::CARD_FOLDER_Y
    };
    if let Some(text) = &row.text {
        let places = row.marks.as_deref().unwrap_or_default();
        let marks = bidi::Marks::new(text.as_str(), places, look.first);
        let text = bidi::some_lines_with(
            ui,
            text.as_str(),
            &marks,
            bidi::Start::AsWritten,
            metrics::secondary(),
            look.second,
            free.width(),
            LINES,
        );
        text_is_cut = text.elided;
        folder_y = metrics::CARD_TEXT_Y + text.size().y + metrics::SPACE_4;
        let at = pos2(free.left(), place.top() + metrics::CARD_TEXT_Y);
        painter.galley(at, text, look.second);
    }
    let foot = line(folder_y, metrics::SPACE_16);
    let font = metrics::small();
    let (_, folder) = put(ui, &painter, &row.folder, font, look.second, foot, left);
    tooltip_of(row, name.elided || folder.elided, text_is_cut)
}

/// Draws a folder or a file that is not a note.
pub(super) fn line(ui: &Ui, place: Rect, row: &RowView, look: Look) -> Option<String> {
    let painter = ui.painter_at(place);
    let free = place.shrink2(vec2(metrics::SPACE_12, 0.0));
    let x = free.left() + metrics::ICON * 0.5;
    let icon = table::icon_of(row.kind);
    let at = pos2(x, place.center().y);
    icons::paint(ui, icon, at, metrics::ICON, look.second);
    let right = Align2::RIGHT_CENTER;
    let (when, _) = put(
        ui,
        &painter,
        &row.when,
        metrics::small(),
        look.second,
        free,
        right,
    );
    let mut name = free.with_max_x(when.left() - metrics::SPACE_12);
    name.min.x = x + metrics::ICON * 0.5 + metrics::SPACE_8;
    let font = if look.picked {
        metrics::body_medium()
    } else {
        metrics::body()
    };
    let left = Align2::LEFT_CENTER;
    let (_, name) = put(ui, &painter, &row.name, font, look.first, name, left);
    tooltip_of(row, name.elided, false)
}

/// The line between a card and the next row.
pub(super) fn rule_below(ui: &Ui, slot: Rect) {
    let line = Stroke::new(metrics::LINE, theme::palette(ui).rule);
    let x = slot.shrink2(vec2(metrics::SPACE_20, 0.0)).x_range();
    ui.painter().hline(x, slot.bottom() - metrics::LINE, line);
}
