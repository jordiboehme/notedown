use egui::accesskit::Role;
use egui::{CornerRadius, Label, Rect, Response, RichText, Sense, Ui, WidgetInfo, pos2};

use crate::{metrics, theme};

/// How far something is. `share` goes from 0 to 1, `None` means that nobody knows. `text` says what
/// is going on, the percent stand in front of it.
///
/// The bar moves for a moment when `share` changes. It never moves on its own: while nobody knows
/// the share, it shows three still dots.
pub fn progress(ui: &mut Ui, name: &str, share: Option<f32>, text: &str) -> Response {
    let share = share
        .filter(|share| share.is_finite())
        .map(|share| share.clamp(0.0, WHOLE));
    let words = match share {
        // 99.6 percent are not all of it.
        Some(share) => format!("{} % {text}", (share * PERCENT).floor()),
        None => text.to_owned(),
    };
    let row = ui.horizontal_wrapped(|ui| {
        let (rect, response) = ui.allocate_exact_size(metrics::PROGRESS, Sense::hover());
        paint(ui, &response, rect, share);
        let text = RichText::new(words.trim())
            .font(metrics::secondary())
            .color(theme::palette(ui).muted);
        ui.add(Label::new(text).selectable(false));
        response
    });
    let response = row.inner;
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ProgressIndicator, true, name);
        info.value = share.map(|share| f64::from((share * PERCENT).floor()));
        info
    });
    response
        .ctx
        .accesskit_node_builder(response.id, |node| match share {
            Some(_) => {
                node.set_min_numeric_value(0.0);
                node.set_max_numeric_value(f64::from(PERCENT));
            }
            None => node.set_busy(),
        });
    response
}

const WHOLE: f32 = 1.0;
const PERCENT: f32 = 100.0;

fn paint(ui: &Ui, response: &Response, rect: Rect, share: Option<f32>) {
    let p = theme::palette(ui);
    let radius = CornerRadius::same((rect.height() * 0.5) as u8);
    ui.painter().rect_filled(rect, radius, p.tint);
    let Some(share) = share else {
        // One in the middle and one between it and each end.
        let step = rect.width() * 0.5 * 0.5;
        for x in [-step, 0.0, step] {
            let at = pos2(rect.center().x + x, rect.center().y);
            ui.painter()
                .circle_filled(at, metrics::PROGRESS.y * 0.5, p.ink);
        }
        return;
    };
    let time = ui.style().animation_time;
    let share = ui.ctx().animate_value_with_time(response.id, share, time);
    if share > 0.0 {
        // The ends are round, so less than one circle cannot be drawn.
        let width = (rect.width() * share).max(rect.height());
        let done = rect.with_max_x(rect.left() + width);
        ui.painter().rect_filled(done, radius, p.ink);
    }
}
