use egui::accesskit::Role;
use egui::{
    Align2, Color32, CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};

use super::{focus_ring, one_line, place, room, whole_text};
use crate::icons::{self, Icon};
use crate::{metrics, theme};

/// Turns something on or off at once. The place of the knob tells the state, not only the colour.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let size = vec2(metrics::SWITCH.x, metrics::CONTROL);
    let (rect, mut response) = place(ui, name, size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), *on, name));

    let p = theme::palette(ui);
    let track = Rect::from_center_size(rect.center(), metrics::SWITCH);
    let radius = (track.height() * 0.5) as u8;
    let share = ui.ctx().animate_bool_responsive(response.id, *on);
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let (ground, edge, knob) = match (ui.is_enabled(), *on) {
        (true, true) if pressed => (p.ink_pressed(), Color32::TRANSPARENT, p.background),
        (true, false) if pressed => (p.tint_pressed(), p.ink, p.ink),
        (true, true) if hovered => (p.ink_hover(), Color32::TRANSPARENT, p.background),
        (true, true) => (p.ink, Color32::TRANSPARENT, p.background),
        (true, false) if hovered => (p.tint, p.edge_on(p.tint), p.ink),
        (true, false) => (p.field, theme::edge(ui), p.muted),
        (false, true) => (p.tint, Color32::TRANSPARENT, p.muted),
        (false, false) => (Color32::TRANSPARENT, p.rule, theme::edge(ui)),
    };
    ui.painter().rect(
        track,
        CornerRadius::same(radius),
        ground,
        Stroke::new(metrics::LINE, edge),
        StrokeKind::Inside,
    );
    let half = track.height() * 0.5;
    let x = egui::lerp(track.left() + half..=track.right() - half, share);
    ui.painter()
        .circle_filled(pos2(x, track.center().y), metrics::SWITCH_KNOB, knob);
    focus_ring(ui, &response, track, radius);
    response
}

/// A box to tick, with its text beside it. The text is part of the control.
pub fn tick_box(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let p = theme::palette(ui);
    let enabled = ui.is_enabled();
    let colour = if enabled { p.ink } else { p.muted };
    let gap = metrics::TICK + metrics::SPACE_8;
    let line = one_line(ui, text, metrics::body(), colour, room(ui) - gap);
    let size = vec2(gap + line.size().x, metrics::CONTROL);
    let (rect, mut response) = place(ui, text, size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, *on, text));

    let tick_place = Align2::LEFT_CENTER.align_size_within_rect(Vec2::splat(metrics::TICK), rect);
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let (ground, edge) = match (enabled, *on) {
        (true, true) if pressed => (p.ink_pressed(), Color32::TRANSPARENT),
        (true, false) if pressed => (p.tint_pressed(), p.ink),
        (true, true) if hovered => (p.ink_hover(), Color32::TRANSPARENT),
        (true, true) => (p.ink, Color32::TRANSPARENT),
        (true, false) if hovered => (p.tint, p.ink),
        (true, false) => (p.field, theme::edge(ui)),
        (false, true) => (p.tint, Color32::TRANSPARENT),
        (false, false) => (Color32::TRANSPARENT, p.rule),
    };
    ui.painter().rect(
        tick_place,
        CornerRadius::same(metrics::RADIUS_INNER),
        ground,
        Stroke::new(metrics::LINE, edge),
        StrokeKind::Inside,
    );
    if *on {
        let tick = if enabled { p.background } else { p.muted };
        icons::paint(
            ui,
            Icon::Check,
            tick_place.center(),
            metrics::ICON_SMALL,
            tick,
        );
    }
    let free = Rect::from_min_max(pos2(rect.left() + gap, rect.top()), rect.max);
    let at = Align2::LEFT_CENTER.align_size_within_rect(line.size(), free);
    ui.painter().galley(at.min, line.clone(), colour);
    focus_ring(ui, &response, tick_place, metrics::RADIUS_INNER);
    whole_text(response, &line, text)
}
