//! The handwriting of a line: ink on paper, in light and dark.

use std::hash::{DefaultHasher, Hash, Hasher};

use egui::accesskit::Role;
use egui::{
    Align2, CornerRadius, EventFilter, Id, Key, Painter, Pos2, Rect, Response, ScrollArea, Sense,
    Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, vec2,
};
use notedown_app_core::hand;
use notedown_app_model::settings::hand::ink_box;

use crate::widgets::{self, focus_ring};
use crate::{bidi, metrics, theme};

/// Two points that are nearer than this are one: they would have no direction.
const SAME_PLACE: f32 = 0.01;

/// Draws all of the ink on a paper as wide as the page. One unit of it is at least `least` points: a line
/// that is wider then scrolls, also with the arrows while it has the focus. `id` stays the same when the
/// ink changes, `name` is what VoiceOver reads, if there is something to read.
pub(super) fn ink(ui: &mut Ui, id: &str, name: &str, strokes: &[hand::Stroke], least: f32) {
    let [left, top, width, height] = ink_box(strokes);
    let pad = metrics::INK_PAD;
    let all = ui.available_width();
    let free = vec2(all, metrics::INK_H) - pad - pad;
    let wide = (width * least).ceil().max(free.x);
    let scrolls = wide > free.x;
    let scale = (wide / width).min(free.y / height);

    let (paper, sense) = match scrolls {
        true => (metrics::INK_SCROLLS_H, Sense::focusable_noninteractive()),
        false => (metrics::INK_H, Sense::hover()),
    };
    let (rect, response) = sheet(ui, id, vec2(all, paper), sense);
    if !name.is_empty() {
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
    }
    let p = theme::palette(ui);
    focus_ring(ui, &response, rect, metrics::RADIUS);

    // At the left of the paper and in the middle of its height.
    let inner = pad + vec2(0.0, (free.y - height * scale) * 0.5);
    let draw = |painter: &Painter, corner: Pos2| {
        let place = |[x, y]: &[f32; 2]| corner + inner + vec2(x - left, y - top) * scale;
        for stroke in strokes {
            paint(painter, stroke.0.iter().map(place), p.pen());
        }
    };
    if !scrolls {
        draw(&ui.painter_at(rect), rect.min);
        return;
    }
    let is_new = is_new(ui, response.id, strokes);
    let by = if response.has_focus() {
        arrows(ui, response.id)
    } else {
        0.0
    };
    // The bar has a room of its own below the ink, and stands inside of the paper.
    let seen = rect.with_max_y(rect.bottom() - metrics::SPACE_4);
    let mut inside = ui.new_child(UiBuilder::new().id_salt(id).max_rect(seen));
    theme::bar_on_sheet(&mut inside);
    let mut area = ScrollArea::horizontal()
        .id_salt("ink")
        .auto_shrink(false)
        .scroll_bar_rect(seen.shrink2(vec2(pad.x, 0.0)));
    if is_new {
        area = area.horizontal_scroll_offset(0.0);
    }
    area.show(&mut inside, |ui| {
        let size = vec2(wide + pad.x + pad.x, seen.height());
        let place = Rect::from_min_size(ui.max_rect().min, size);
        ui.expand_to_include_rect(place);
        draw(ui.painter(), place.min);
        if by != 0.0 {
            ui.scroll_with_delta_animation(vec2(-by, 0.0), egui::style::ScrollAnimation::none());
        }
    });
}

/// The paper of a line whose ink is not there yet, with a quiet `text`.
pub(super) fn no_ink(ui: &mut Ui, id: &str, text: &str) {
    let size = vec2(ui.available_width(), metrics::INK_H);
    let (rect, response) = sheet(ui, id, size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let inner = rect.shrink2(metrics::INK_PAD);
    let colour = theme::palette(ui).muted_on_sheet();
    let line = bidi::one_line(ui, text, metrics::secondary(), colour, inner.width());
    let at = Align2::LEFT_CENTER.align_size_within_rect(line.size(), inner);
    ui.painter().galley(at.min, line, colour);
}

fn sheet(ui: &mut Ui, id: &str, size: Vec2, sense: Sense) -> (Rect, Response) {
    let (rect, response) = widgets::place(ui, id, size, sense);
    let p = theme::palette(ui);
    let radius = CornerRadius::same(metrics::RADIUS);
    let edge = Stroke::new(metrics::LINE, p.rule);
    ui.painter()
        .rect(rect, radius, p.sheet, edge, StrokeKind::Inside);
    (rect, response)
}

/// Whether this is other ink than the last time.
fn is_new(ui: &Ui, id: Id, strokes: &[hand::Stroke]) -> bool {
    let mut hasher = DefaultHasher::new();
    for stroke in strokes {
        stroke.0.len().hash(&mut hasher);
        for point in &stroke.0 {
            point.map(f32::to_bits).hash(&mut hasher);
        }
    }
    let print = hasher.finish();
    let before = ui.data_mut(|data| {
        let before = data.get_temp(id);
        data.insert_temp(id, print);
        before
    });
    before != Some(print)
}

/// How far the arrows scroll now.
fn arrows(ui: &Ui, id: Id) -> f32 {
    let filter = EventFilter {
        horizontal_arrows: true,
        ..Default::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    let keys = widgets::keys(ui.ctx(), &[Key::ArrowLeft, Key::ArrowRight]);
    let steps = keys.into_iter().map(|key| match key {
        Key::ArrowLeft => -metrics::SCROLL_STEP,
        _ => metrics::SCROLL_STEP,
    });
    steps.sum()
}

/// One stroke of the pen, with round ends and corners. A single point is a dot.
fn paint(painter: &Painter, points: impl Iterator<Item = Pos2>, colour: egui::Color32) {
    let mut points: Vec<Pos2> = points.collect();
    points.dedup_by(|one, before| one.distance(*before) < SAME_PLACE);
    let round = metrics::PEN * 0.5;
    // egui cuts the line off at its ends and at a sharp corner.
    let ends = points.first().into_iter().chain(points.last());
    let corners = points.windows(3).filter_map(|three| {
        let is_sharp = (three[1] - three[0]).dot(three[2] - three[1]) < 0.0;
        is_sharp.then_some(&three[1])
    });
    for at in ends.chain(corners) {
        painter.circle_filled(*at, round, colour);
    }
    if points.len() > 1 {
        painter.add(Shape::line(points, Stroke::new(metrics::PEN, colour)));
    }
}
