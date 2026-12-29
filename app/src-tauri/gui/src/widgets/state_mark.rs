use egui::{Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

use crate::{metrics, theme};

/// How something is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// A full dot.
    Fine,
    /// A ring that is half full.
    Waits,
    /// A triangle.
    Problem,
    /// An empty ring: not there yet, turned off or not known.
    Off,
}

impl State {
    pub const ALL: [Self; 4] = [Self::Fine, Self::Waits, Self::Problem, Self::Off];
}

/// The mark of a state. Each state has a shape of its own, so the colour is not needed to tell them
/// apart. VoiceOver does not see it: there is always a word beside it that says the same.
pub fn state_mark(ui: &mut Ui, state: State) {
    let height = ui.fonts_mut(|fonts| fonts.row_height(&metrics::secondary()));
    let (rect, _) = ui.allocate_exact_size(vec2(metrics::DOT, height), Sense::empty());
    paint(ui, state, rect);
}

fn paint(ui: &Ui, state: State, rect: Rect) {
    let p = theme::palette(ui);
    let middle = rect.center();
    let radius = metrics::DOT * 0.5;
    let line = |colour| Stroke::new(metrics::MARK_LINE, colour);
    // egui draws the line of a circle outside of its radius.
    let ring = radius - metrics::MARK_LINE;
    match state {
        State::Fine => {
            ui.painter().circle_filled(middle, radius, p.ok);
        }
        State::Waits => {
            ui.painter().circle_stroke(middle, ring, line(p.wait));
            let left = Rect::from_center_size(middle, Vec2::splat(metrics::DOT));
            let left = left.with_max_x(middle.x).intersect(ui.clip_rect());
            ui.painter()
                .with_clip_rect(left)
                .circle_filled(middle, radius, p.wait);
        }
        State::Problem => {
            // As wide as the dot, so that all marks stand in one column.
            let place = Rect::from_center_size(middle, Vec2::splat(metrics::DOT));
            let corners = vec![
                pos2(middle.x, place.top()),
                place.right_bottom(),
                place.left_bottom(),
            ];
            ui.painter()
                .add(Shape::convex_polygon(corners, p.bad, Stroke::NONE));
        }
        State::Off => {
            ui.painter().circle_stroke(middle, ring, line(p.muted));
        }
    }
}

/// A state with the words that say what is going on. Long words take more lines.
pub fn state_line(ui: &mut Ui, state: State, text: &str) {
    let colour = theme::palette(ui).ink;
    let text = egui::RichText::new(text)
        .font(metrics::secondary())
        .color(colour);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = metrics::SPACE_8;
        state_mark(ui, state);
        ui.add(egui::Label::new(text).wrap().selectable(false));
    });
}
