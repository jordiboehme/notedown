use std::time::Duration;

use egui::accesskit::Live;
use egui::{
    CornerRadius, FontId, Frame, Margin, Response, ScrollArea, Stroke, TextEdit, Ui, UiBuilder,
    pos2,
};

use super::focus::id_of;
use super::{Button, Kind, focus_ring, text_menu};
use crate::icons::Icon;
use crate::{metrics, theme};

/// A command, a path or a log: text to select and to copy, with a button that copies all of it.
///
/// Long lines go on in the next line. Copied, they are one line again. A long text scrolls.
pub fn code_box(ui: &mut Ui, name: &str, text: &str) -> Response {
    copy_box(ui, name, "Copy", text, metrics::mono())
}

/// One address in large letters, to type it off the screen. `copy` is the name of its button.
pub fn address_box(ui: &mut Ui, name: &str, copy: &str, text: &str) -> Response {
    copy_box(ui, name, copy, text, metrics::mono_large())
}

fn copy_box(ui: &mut Ui, name: &str, copies: &str, text: &str, font: FontId) -> Response {
    let p = theme::palette(ui);
    let id = id_of(ui, name);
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
                // Also at the lower edge of a page that scrolls itself.
                .min_scrolled_height(metrics::CODE_MAX_H)
                .auto_shrink([false, true])
                .show(ui, |ui| read(ui, id, name, text, font));
            // The button stays in its corner while the text scrolls.
            let corner = pos2(
                ui.max_rect().right() - metrics::CONTROL,
                ui.min_rect().top(),
            );
            let place = egui::Rect::from_min_size(corner, egui::Vec2::splat(metrics::CONTROL));
            // Of this box: a window can have two.
            let builder = UiBuilder::new().id_salt(id).max_rect(place);
            ui.scope_builder(builder, |ui| copy(ui, id, copies, text));
            area.inner
        });
    focus_ring(ui, &frame.inner, frame.response.rect, metrics::RADIUS);
    frame.inner
}

/// Text as somebody wrote it, the notes of a version for example: to read, to select and to copy. A
/// long text scrolls.
pub fn notes_box(ui: &mut Ui, name: &str, text: &str) -> Response {
    let p = theme::palette(ui);
    let id = id_of(ui, name);
    let frame = Frame::new()
        .fill(p.field)
        .stroke(Stroke::new(metrics::LINE, p.rule))
        .corner_radius(CornerRadius::same(metrics::RADIUS))
        .inner_margin(Margin::same(metrics::SPACE_2 as i8))
        .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt(id)
                .max_height(metrics::NOTES_MAX_H)
                .min_scrolled_height(metrics::NOTES_MAX_H)
                .auto_shrink([false, true])
                .show(ui, |ui| read(ui, id, name, text, metrics::secondary()))
                .inner
        });
    focus_ring(ui, &frame.inner, frame.response.rect, metrics::RADIUS);
    frame.inner
}

/// A short text to read, to select and to copy, always with all of its lines.
pub fn text_box(ui: &mut Ui, name: &str, text: &str) -> Response {
    let p = theme::palette(ui);
    let id = id_of(ui, name);
    let frame = Frame::new()
        .fill(p.field)
        .stroke(Stroke::new(metrics::LINE, p.rule))
        .corner_radius(CornerRadius::same(metrics::RADIUS))
        .inner_margin(Margin::same(metrics::SPACE_2 as i8))
        .show(ui, |ui| read(ui, id, name, text, metrics::secondary()));
    focus_ring(ui, &frame.inner, frame.response.rect, metrics::RADIUS);
    frame.inner
}

fn read(ui: &mut Ui, id: egui::Id, name: &str, text: &str, font: FontId) -> Response {
    let mut buffer = text;
    let menu = text_menu::before(ui, id, &mut buffer, text_menu::Access::Read);
    let line = ui.fonts_mut(|fonts| fonts.row_height(&font));
    // One line is as high as the button beside it.
    let above = (metrics::CONTROL - line) * 0.5;
    let output = TextEdit::multiline(&mut buffer)
        .id(id)
        .font(font)
        .text_color(theme::palette(ui).ink)
        .frame(Frame::new().inner_margin(Margin::symmetric(
            metrics::SPACE_8 as i8,
            above.floor() as i8,
        )))
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        .show(ui);
    let response = output.response.response.accessible_name(name);
    text_menu::after(ui, &response, text, menu);
    response
}

/// A button that copies `text`. `name` says what it is.
pub fn copy_button(ui: &mut Ui, name: &str, text: &str) {
    let id = id_of(ui, name);
    ui.push_id(id, |ui| copy(ui, id, name, text));
}

/// The button says for a moment that it worked. That is the only frame it asks for.
fn copy(ui: &mut Ui, code: egui::Id, name: &str, text: &str) {
    let id = code.with("copied");
    let now = ui.input(|input| input.time);
    let until: f64 = ui.data(|data| data.get_temp(id)).unwrap_or(0.0);
    let copied = now < until;
    let (icon, name) = if copied {
        (Icon::Check, "Copied")
    } else {
        (Icon::Copy, name)
    };
    let response = Button::new(name, Kind::Plain)
        .id("copy")
        .icon(icon)
        .show(ui);
    if copied {
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    }
    if response.clicked() {
        ui.copy_text(text.to_owned());
        ui.data_mut(|data| data.insert_temp(id, now + metrics::COPIED));
        ui.request_repaint();
    } else if copied {
        let left = Duration::try_from_secs_f64(until - now).unwrap_or_default();
        ui.request_repaint_after(left);
    }
}
