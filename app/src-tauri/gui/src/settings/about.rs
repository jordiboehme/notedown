use egui::{Align, Color32, ColorImage, FontId, Image, Layout, Sense, TextureOptions, Ui, Vec2};
use notedown_app_model::settings::Link;
use notedown_app_model::settings::about::{FOOTER, MOTTO, NAME};

use super::{Page, not_opened};
use crate::widgets::{Button, Kind, State, banner, button, live_text_unseen, notes_box};
use crate::{bidi, metrics, theme};

/// The icon of the app, 256 pixels wide.
const ICON: &[u8] = include_bytes!("../../../icons/128x128@2x.png");

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    icon(ui, page);
    let p = theme::palette(ui);
    let line = |ui: &mut Ui, text: &str, font: FontId, colour: Color32| {
        ui.vertical_centered(|ui| {
            bidi::sentence(ui, text, font, colour);
        });
    };
    ui.vertical_centered(|ui| crate::widgets::page_title(ui, NAME));
    let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
    line(ui, &version, metrics::small(), p.muted);
    ui.add_space(metrics::SPACE_4);
    line(ui, MOTTO, metrics::body(), p.ink);
    ui.add_space(metrics::SPACE_8);
    let mut opens = None;
    centred(ui, "links", |ui| {
        for link in [Link::Support, Link::GitHub] {
            if button(ui, link.title(), Kind::Plain).clicked() {
                opens = Some(link);
            }
        }
    });
    ui.add_space(metrics::SPACE_16);

    let about = &page.settings.about;
    let update = about.update_line().unwrap_or_default();
    live_text_unseen(ui, "Update", &update);
    if about.has_failed() {
        banner(ui, State::Problem, &update);
    } else if !update.is_empty() {
        line(ui, &update, metrics::secondary(), p.ink);
    }
    if let Some(notes) = about.notes() {
        notes_box(ui, "What is new", notes);
    }
    let mut checks = false;
    centred(ui, "update", |ui| {
        if about.offers_update() && button(ui, Link::Download.title(), Kind::Main).clicked() {
            opens = Some(Link::Download);
        }
        let is_checking = about.is_checking();
        ui.add_enabled_ui(is_checking || about.can_check(), |ui| {
            let button = Button::new("Check for Updates", Kind::Plain).busy(is_checking);
            checks = button.show(ui).clicked();
        });
    });
    not_opened(ui, page);
    ui.add_space(metrics::SPACE_16);
    for text in FOOTER {
        line(ui, text, metrics::small(), p.muted);
    }
    if checks {
        let asks = page.settings.check_update();
        page.asks(asks);
    }
    if let Some(link) = opens {
        page.open_link(link);
    }
}

/// Buttons side by side in the middle of the page. Their width is known after they were drawn once.
fn centred(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with(name);
    let known: f32 = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let shown = ui.horizontal(|ui| {
        let free = ui.available_width() - known;
        ui.add_space((free * 0.5).max(0.0).round());
        ui.with_layout(Layout::left_to_right(Align::Center), add)
            .response
            .rect
            .width()
    });
    if (shown.inner - known).abs() > metrics::LINE {
        ui.data_mut(|data| data.insert_temp(id, shown.inner));
        ui.ctx().request_discard("the buttons have another width");
    }
}

fn icon(ui: &mut Ui, page: &mut Page<'_>) {
    let load = || {
        let picture = picture().unwrap_or_else(|| ColorImage::filled([1, 1], Color32::TRANSPARENT));
        ui.ctx()
            .load_texture("app icon", picture, TextureOptions::LINEAR)
    };
    let texture = page.window.icon.get_or_insert_with(load).id();
    let size = Vec2::splat(metrics::APP_ICON);
    ui.vertical_centered(|ui| {
        let (place, _) = ui.allocate_exact_size(size, Sense::empty());
        Image::new((texture, size)).paint_at(ui, place);
    });
}

fn picture() -> Option<ColorImage> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(ICON))
        .read_info()
        .ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let size = [info.width as usize, info.height as usize];
    (info.color_type == png::ColorType::Rgba)
        .then(|| ColorImage::from_rgba_unmultiplied(size, &pixels))
}
