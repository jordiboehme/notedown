use std::ops::Range;

use egui::accesskit::{Action, Role};
use egui::text::LayoutJob;
use egui::{
    Align2, CursorIcon, Galley, Pos2, Rect, Response, Sense, Stroke, TextFormat, Ui, WidgetInfo,
    pos2, vec2,
};

use super::focus::id_of;
use super::{focus_ring, press_area};
use crate::{bidi, metrics, theme};

/// A paragraph with links in it. Each part has its words, and whether they are a link. Gives the number of
/// the part that was pressed.
///
/// VoiceOver reads the whole paragraph, and each link is a stop for Tab.
pub(crate) fn linked_text<'a>(
    ui: &mut Ui,
    parts: impl IntoIterator<Item = (&'a str, bool)>,
) -> Option<usize> {
    let p = theme::palette(ui);
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    let mut links: Vec<(usize, Range<usize>)> = Vec::new();
    for (n, (words, is_link)) in parts.into_iter().enumerate() {
        let start = job.text.chars().count();
        let mut format = TextFormat::simple(metrics::secondary(), p.muted);
        if is_link {
            format.color = if ui.is_enabled() { p.ink } else { p.muted };
            format.underline = Stroke::new(metrics::LINE, format.color);
            links.push((n, start..start + words.chars().count()));
        }
        job.append(words, 0.0, format);
    }
    let text = job.text.clone();
    let lines = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let at = bidi::label(ui, lines.clone(), &text).rect.min;
    let mut pressed = None;
    for (n, letters) in links {
        let words: String = text
            .chars()
            .skip(letters.start)
            .take(letters.len())
            .collect();
        let places = places(&lines, at, letters);
        if link(ui, &words, &places) {
            pressed = Some(n);
        }
    }
    pressed
}

/// A link with a place in each of its lines.
fn link(ui: &Ui, words: &str, places: &[Rect]) -> bool {
    let Some(all) = places.iter().copied().reduce(Rect::union) else {
        return false;
    };
    let id = id_of(ui, words);
    // The keyboard and VoiceOver have the first one, and the mouse presses each of them.
    let mut clicked = false;
    let is_enabled = ui.is_enabled();
    let mut one = |n: usize, place: &Rect| -> Response {
        let size = vec2(place.width(), place.height().max(metrics::SPACE_24));
        let area = Align2::CENTER_CENTER.align_size_within_rect(size, *place);
        let (id, sense) = match n {
            0 => (id, Sense::click()),
            n => (id.with(n), Sense::CLICK),
        };
        let response = press_area(ui, area, id, sense).on_hover_cursor(CursorIcon::PointingHand);
        clicked |= response.clicked();
        response
    };
    let Some((first, others)) = places.split_first() else {
        return false;
    };
    let response = one(0, first);
    for (n, place) in others.iter().enumerate() {
        one(n + 1, place);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Link, is_enabled, words));
    ui.ctx()
        .accesskit_node_builder(id, |node| node.add_action(Action::Click));
    focus_ring(ui, &response, all, metrics::RADIUS_INNER);
    clicked
}

/// Where these letters stand, for each line one place. `at` is the corner of the text.
fn places(lines: &Galley, at: Pos2, letters: Range<usize>) -> Vec<Rect> {
    let mut places = Vec::new();
    let mut before = 0;
    for row in &lines.rows {
        let start = before;
        before += row.glyphs.len();
        let from = letters.start.max(start);
        let to = letters.end.min(before);
        if from >= to {
            continue;
        }
        let (first, last) = (&row.glyphs[from - start], &row.glyphs[to - 1 - start]);
        let corner = at + row.pos.to_vec2();
        let left = corner.x + first.pos.x;
        let right = corner.x + last.pos.x + last.advance_width;
        let bottom = corner.y + row.size.y;
        places.push(Rect::from_min_max(
            pos2(left, corner.y),
            pos2(right, bottom),
        ));
    }
    places
}
