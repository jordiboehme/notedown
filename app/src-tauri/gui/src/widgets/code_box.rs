use std::time::Duration;

use egui::accesskit::Live;
use egui::{
    CornerRadius, Frame, Margin, Response, ScrollArea, Stroke, TextEdit, Ui, UiBuilder, pos2,
};

use super::{focus_ring, icon_button, text_menu};
use crate::icons::Icon;
use crate::{metrics, theme};

/// A command, a path or a log: text to select and to copy, with a button that copies all of it.
///
/// Long lines go on in the next line. Copied, they are one line again. A long text scrolls.
pub fn code_box(ui: &mut Ui, name: &str, text: &str) -> Response {
    let p = theme::palette(ui);
    let id = ui.scope_id().with(("code", name));
    let frame = Frame::new()
        .fill(p.side)
        .stroke(Stroke::new(metrics::LINE, p.rule))
        .corner_radius(CornerRadius::same(metrics::RADIUS))
        .inner_margin(Margin::same(metrics::SPACE_2 as i8))
        .show(ui, |ui| {
            theme::set_ground(ui, p.side);
            let all = ui.available_width();
            let button = metrics::CONTROL + metrics::SPACE_4;
            let area = ScrollArea::vertical()
                .id_salt(id)
                .max_width(all - button)
                .max_height(metrics::CODE_MAX_H)
                .auto_shrink([false, true])
                .show(ui, |ui| read(ui, id, name, text));
            // The button stays in its corner while the text scrolls.
            let corner = pos2(
                ui.max_rect().right() - metrics::CONTROL,
                ui.min_rect().top(),
            );
            let place = egui::Rect::from_min_size(corner, egui::Vec2::splat(metrics::CONTROL));
            ui.scope_builder(UiBuilder::new().max_rect(place), |ui| copy(ui, id, text));
            area.inner
        });
    focus_ring(ui, &frame.inner, frame.response.rect, metrics::RADIUS);
    frame.inner
}

fn read(ui: &mut Ui, id: egui::Id, name: &str, text: &str) -> Response {
    let mut buffer = text;
    let menu = text_menu::before(ui, id, &mut buffer, text_menu::Access::Read);
    let line = ui.fonts_mut(|fonts| fonts.row_height(&metrics::mono()));
    // One line is as high as the button beside it.
    let above = (metrics::CONTROL - line) * 0.5;
    let output = TextEdit::multiline(&mut buffer)
        .id(id)
        .font(metrics::mono())
        .text_color(theme::palette(ui).ink)
        .frame(Frame::new().inner_margin(Margin::symmetric(
            metrics::SPACE_8 as i8,
            above.floor() as i8,
        )))
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        .show(ui);
    let response = output.response.response.accessible_name(name);
    text_menu::after(ui, &response, menu);
    response
}

/// The button says for a moment that it worked. That is the only frame it asks for.
fn copy(ui: &mut Ui, code: egui::Id, text: &str) {
    let id = code.with("copied");
    let now = ui.input(|input| input.time);
    let until: f64 = ui.data(|data| data.get_temp(id)).unwrap_or(0.0);
    let copied = now < until;
    let (icon, name) = if copied {
        (Icon::Check, "Copied")
    } else {
        (Icon::Copy, "Copy")
    };
    let response = icon_button(ui, icon, name);
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    if response.clicked() {
        ui.copy_text(text.to_owned());
        ui.data_mut(|data| data.insert_temp(id, now + metrics::COPIED));
        ui.request_repaint();
    } else if copied {
        let left = Duration::try_from_secs_f64(until - now).unwrap_or_default();
        ui.request_repaint_after(left);
    }
}
