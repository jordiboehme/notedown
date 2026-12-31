//! The title of a step, with how far it is. The controls of a done step are behind it.

use egui::accesskit::Role;
use egui::{CornerRadius, Rect, Response, Sense, Ui, UiBuilder, WidgetInfo, vec2};
use notedown_app_model::settings::checklist::{State, Step};

use super::super::state;
use crate::bidi::{self, Start};
use crate::icons::{self, Icon};
use crate::widgets::{focus_ring, place, place_title, state_mark, width_of};
use crate::{metrics, theme};

/// Draws the title. `is_open` is there for a step that opens and closes with a press.
/// With `has_arrows` some title of the page is such a one, and the words of all steps end in one column.
pub(super) fn show(ui: &mut Ui, step: &Step, is_open: Option<bool>, has_arrows: bool) -> Response {
    let p = theme::palette(ui);
    let (mark, word) = step.state.mark();
    // What needs nobody now is quiet.
    let is_quiet = matches!(step.state, State::Done | State::Blocked | State::Optional);
    let (font, pad) = match is_quiet {
        true => (metrics::body_medium(), metrics::SPACE_12),
        false => (metrics::title(), metrics::SPACE_16),
    };
    let ink = match step.state {
        State::Blocked => p.muted,
        _ => p.ink,
    };
    let width = ui.available_width();
    let arrow = match has_arrows {
        true => metrics::ICON_SMALL + metrics::SPACE_8,
        false => 0.0,
    };
    let beside = width_of(ui, word, metrics::secondary()) + arrow;
    let room = width - beside - metrics::SPACE_16;
    let lay_out = |ui: &Ui, text: &str, font, colour, width| {
        bidi::some_lines(ui, text, Start::Left, font, colour, width, usize::MAX)
    };
    let title = lay_out(ui, step.title(), font, ink, room);
    let line_room = room - metrics::DOT - metrics::SPACE_8;
    let line = lay_out(ui, &step.line, metrics::secondary(), p.muted, line_room);
    let words = title.size().y + metrics::SPACE_4 + line.size().y;

    let size = vec2(width, pad + words + pad);
    let (rect, response) = match is_open {
        Some(_) => place(ui, step.title(), size, Sense::click()),
        // The focus comes here when the control that had it is gone.
        None => place_title(ui, step.title(), size),
    };
    let role = match is_open {
        Some(_) => Role::Button,
        None => Role::Heading,
    };
    response.widget_info(|| WidgetInfo::labeled(role, true, step.title()));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_value(format!("{word}. {}", step.line));
        if let Some(is_open) = is_open {
            node.set_expanded(is_open);
        }
    });
    let around = rect.expand2(vec2(metrics::SPACE_8, 0.0));
    if is_open.is_some() && response.hovered() {
        let radius = CornerRadius::same(metrics::RADIUS);
        let ground = match response.is_pointer_button_down_on() {
            true => p.tint_pressed(),
            false => p.tint,
        };
        ui.painter().rect_filled(around, radius, ground);
    }
    focus_ring(ui, &response, around, metrics::RADIUS);

    let on_tint = is_open.is_some() && response.hovered();
    let quiet = if on_tint { p.second_on_tint() } else { p.muted };
    let mut at = rect.min + vec2(0.0, pad);
    let title_height = title.size().y;
    ui.painter().galley(at, title, ink);
    at.y += title_height + metrics::SPACE_4;
    let below = Rect::from_min_max(at, rect.max);
    // Its words are in the title for VoiceOver, so nothing here is a text of its own.
    let mut marks = ui.new_child(UiBuilder::new().max_rect(below));
    state_mark(&mut marks, state(mark));
    at.x += metrics::DOT + metrics::SPACE_8;
    ui.painter()
        .galley_with_override_text_color(at, line, quiet);

    let first = Rect::from_min_size(rect.min + vec2(0.0, pad), vec2(width, title_height));
    let word = lay_out(ui, word, metrics::secondary(), quiet, f32::INFINITY);
    let end = first.right() - arrow - word.size().x;
    let top = first.center().y - word.size().y * 0.5;
    ui.painter().galley(egui::pos2(end, top), word, quiet);
    if let Some(is_open) = is_open {
        let icon = match is_open {
            true => Icon::ChevronDown,
            false => Icon::ChevronRight,
        };
        let middle = egui::pos2(first.right() - metrics::ICON_SMALL * 0.5, first.center().y);
        icons::paint(ui, icon, middle, metrics::ICON_SMALL, quiet);
    }
    response
}
