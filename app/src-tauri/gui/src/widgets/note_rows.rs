use egui::{
    Align2, Color32, CornerRadius, EventFilter, FocusDirection, FontId, Rect, Response, Sense, Ui,
    WidgetInfo, accesskit::Role, pos2, vec2,
};

use super::picker::step;
use super::{focus_ring, one_line, place};
use crate::bidi::{Start, tooltip};
use crate::{metrics, theme};

/// One row of [`note_rows`].
#[derive(Clone, Copy)]
pub struct NoteLine<'a> {
    /// What stays when the note is moved or gets another title.
    pub key: &'a str,
    pub title: &'a str,
    pub folder: &'a str,
    /// The whole path with the title, for the tooltip.
    pub place: &'a str,
    /// The first words of the note, or nothing.
    pub text: &'a str,
    pub when: &'a str,
}

/// A few notes to open: the name and the time, below them the folder and the first words. Gives the
/// place of the one that was opened.
///
/// Tab goes to each row, and the arrows, Home and End move between them.
#[must_use = "the note to open"]
pub fn note_rows(ui: &mut Ui, notes: &[NoteLine<'_>]) -> Option<usize> {
    let rows: Vec<Response> = notes
        .iter()
        .enumerate()
        .map(|(i, note)| {
            if i > 0 {
                ui.add_space(metrics::ROW_GAP);
            }
            ui.push_id(note.key, |ui| row(ui, note)).inner
        })
        .collect();
    if let Some(at) = rows.iter().position(Response::has_focus) {
        let filter = EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(rows[at].id, filter));
        if let Some(to) = step(ui.ctx(), at, rows.len()) {
            ui.memory_mut(|memory| {
                memory.move_focus(FocusDirection::None);
                memory.request_focus(rows[to].id);
            });
        }
    }
    rows.iter().position(Response::clicked)
}

fn row(ui: &mut Ui, note: &NoteLine<'_>) -> Response {
    let size = vec2(ui.available_width(), metrics::DOUBLE_ROW);
    let (rect, response) = place(ui, "note", size, Sense::click());
    response.widget_info(|| {
        let parts = [note.title, note.folder, note.when];
        let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        WidgetInfo::labeled(Role::Button, ui.is_enabled(), parts.join(", "))
    });
    if !note.text.is_empty() {
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_description(note.text));
    }
    focus_ring(ui, &response, rect, metrics::RADIUS);

    let p = theme::palette(ui);
    let (ground, second) = if response.is_pointer_button_down_on() {
        (p.tint_pressed(), p.ink)
    } else if response.hovered() {
        (p.tint, p.second_on_tint())
    } else {
        (Color32::TRANSPARENT, p.muted)
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(metrics::RADIUS), ground);

    // Signs that stand on each other can be higher than their line. They stay in their row.
    let painter = ui.painter_at(rect);
    let free = rect.shrink2(vec2(metrics::SPACE_8, metrics::SPACE_6));
    let half = free.height() * 0.5;
    let upper = Rect::from_min_size(free.min, vec2(free.width(), half));
    let lower = upper.translate(vec2(0.0, half));
    // Puts a text into the line `place`, and gives where it ends and whether it was cut.
    let put = |text: &str, font: FontId, colour, place: Rect, align: Align2| {
        let line = one_line(ui, text, font, colour, place.width());
        let at = align.align_size_within_rect(line.size(), place);
        painter.galley(at.min, line.clone(), colour);
        (at, line)
    };
    let left = Align2::LEFT_CENTER;
    let (when, _) = put(
        note.when,
        metrics::small(),
        second,
        upper,
        Align2::RIGHT_CENTER,
    );
    let before_when = upper.with_max_x(when.left() - metrics::SPACE_12);
    put(note.title, metrics::body_medium(), p.ink, before_when, left);
    let mut rest = lower;
    if !note.folder.is_empty() {
        // The words get at least half of the line.
        let most = if note.text.is_empty() {
            lower
        } else {
            lower.with_max_x(lower.center().x)
        };
        let (folder, _) = put(note.folder, metrics::small_medium(), second, most, left);
        rest.min = pos2(folder.right() + metrics::SPACE_8, lower.top());
    }
    if !note.text.is_empty() {
        put(note.text, metrics::small(), second, rest, left);
    }
    tooltip(response, note.place, Start::AsWritten)
}
