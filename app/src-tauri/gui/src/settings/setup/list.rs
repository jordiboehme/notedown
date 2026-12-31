//! What an import would do, and what a backup could not copy: a line for each. There can be thousands.

use egui::accesskit::Role;
use egui::{
    CornerRadius, EventFilter, Frame, Key, Margin, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, WidgetInfo, vec2,
};
use notedown_app_model::settings::Tone;
use notedown_app_model::settings::import_flow::Lines;

use crate::bidi::{self, one_line};
use crate::widgets::{self, State, focus_ring, place, state_line, state_mark, whole_text};
use crate::{metrics, theme};

/// A few lines stand on the page with all of their words. More of them get a box called `name`, which
/// scrolls and has one row for each.
pub(super) fn show(ui: &mut Ui, name: &str, lines: &Lines) {
    if lines.len() > metrics::LIST_LINES {
        return long(ui, name, lines);
    }
    Frame::new()
        .inner_margin(Margin {
            bottom: metrics::SPACE_16 as i8,
            ..Margin::ZERO
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = metrics::SPACE_4;
            let muted = theme::palette(ui).muted;
            for (text, tone) in lines.iter() {
                match tone {
                    Tone::Bad => state_line(ui, State::Problem, text),
                    _ => {
                        bidi::sentence(ui, text, metrics::secondary(), muted);
                    }
                }
            }
        });
}

fn long(ui: &mut Ui, name: &str, lines: &Lines) {
    let p = theme::palette(ui);
    let row = metrics::READING_LINE;
    let size = vec2(ui.available_width(), metrics::LIST_MAX_H);
    let (rect, response) = place(ui, name, size, Sense::focusable_noninteractive());
    response.widget_info(|| WidgetInfo::labeled(Role::Group, true, name));
    let radius = CornerRadius::same(metrics::RADIUS);
    let edge = Stroke::new(metrics::LINE, p.rule);
    ui.painter()
        .rect(rect, radius, p.field, edge, StrokeKind::Inside);
    focus_ring(ui, &response, rect, metrics::RADIUS);

    let page = metrics::LIST_MAX_H - row;
    let by = match response.has_focus() {
        true => moves(ui, response.id, page, row * lines.len() as f32),
        false => 0.0,
    };
    let seen = rect.shrink2(vec2(metrics::FIELD_PAD, metrics::SPACE_4));
    let mut inside = ui.new_child(UiBuilder::new().id_salt(name).max_rect(seen));
    theme::fade_nothing(&mut inside);
    inside.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical()
        .id_salt("lines")
        .auto_shrink(false)
        .max_height(seen.height())
        .min_scrolled_height(seen.height())
        .show_rows(&mut inside, row, lines.len(), |ui, seen| {
            for (text, tone) in &lines[seen] {
                line(ui, text, *tone, row);
            }
            if by != 0.0 {
                let none = egui::style::ScrollAnimation::none();
                ui.scroll_with_delta_animation(vec2(0.0, -by), none);
            }
        });
    ui.add_space(metrics::SPACE_16);
}

/// One line that is cut when it is too long. The tooltip has all of it.
fn line(ui: &mut Ui, text: &str, tone: Tone, height: f32) {
    let p = theme::palette(ui);
    let size = vec2(ui.available_width(), height);
    let centre = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size, centre, |ui| {
        ui.set_min_size(size);
        ui.spacing_mut().item_spacing.x = metrics::SPACE_8;
        let colour = match tone {
            Tone::Bad => {
                state_mark(ui, State::Problem);
                p.ink
            }
            _ => p.muted,
        };
        let line = one_line(ui, text, metrics::secondary(), colour, ui.available_width());
        let shown = bidi::label(ui, line.clone(), text);
        whole_text(shown, &line, text);
    });
}

/// How far the keys scroll now.
fn moves(ui: &Ui, id: egui::Id, page: f32, all: f32) -> f32 {
    let filter = EventFilter {
        vertical_arrows: true,
        ..Default::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    let wanted = [
        Key::ArrowUp,
        Key::ArrowDown,
        Key::PageUp,
        Key::PageDown,
        Key::Home,
        Key::End,
    ];
    let keys = widgets::keys(ui.ctx(), &wanted);
    let steps = keys.into_iter().map(|key| match key {
        Key::ArrowUp => -metrics::READING_LINE,
        Key::ArrowDown => metrics::READING_LINE,
        Key::PageUp => -page,
        Key::PageDown => page,
        Key::Home => -all,
        _ => all,
    });
    steps.sum()
}
