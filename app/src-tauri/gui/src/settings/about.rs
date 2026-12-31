use egui::{Align, Color32, ColorImage, FontId, Image, Layout, Sense, TextureOptions, Ui, Vec2};
use notedown_app_model::settings::Link;
use notedown_app_model::settings::about::{FOOTER, MOTTO, NAME, QUESTION_LINE};

use super::{Page, not_opened};
use crate::widgets::{
    Answer, Button, Kind, State, banner, button, live_text_unseen, notes_box, progress, question_in,
};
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

    let mut answer = None;
    let mut installs = false;
    let about = &page.settings.about;
    let update = about.update_line().unwrap_or_default();
    live_text_unseen(ui, "Update", &about.said());
    if about.has_failed() {
        banner(ui, State::Problem, &update);
    } else if !update.is_empty() {
        line(ui, &update, metrics::secondary(), p.ink);
    }
    if let Some(share) = about.progress() {
        centred(ui, "progress", |ui| {
            progress(ui, "Download of the update", share, "");
        });
    }
    if let Some(question) = about.question() {
        let answers = [Answer::safe("Not Now"), Answer::new("Install", Kind::Main)];
        answer = question_in(ui, &question, QUESTION_LINE, &answers).map(|one| one > 0);
    }
    if let Some(notes) = about.notes() {
        notes_box(ui, "What is new", notes);
    }
    let mut checks = false;
    if about.question().is_none() {
        centred(ui, "update", |ui| {
            // One place with one name, so that the focus stays there.
            let main = |name: &'static str| Button::new(name, Kind::Main).id("the way on");
            let page = Link::Download.title();
            if about.is_installing() {
                main(about.install_button()).busy(true).show(ui);
            } else if about.can_install() {
                installs = main(about.install_button()).show(ui).clicked();
                if about.offers_page() && button(ui, page, Kind::Plain).clicked() {
                    opens = Some(Link::Download);
                }
            } else if about.offers_page() && main(page).show(ui).clicked() {
                opens = Some(Link::Download);
            }
            let is_checking = about.is_checking();
            ui.add_enabled_ui(is_checking || about.can_check(), |ui| {
                let button = Button::new("Check for Updates", Kind::Plain).busy(is_checking);
                checks = button.show(ui).clicked();
            });
        });
    }
    not_opened(ui, page);
    ui.add_space(metrics::SPACE_16);
    for text in FOOTER {
        line(ui, text, metrics::small(), p.muted);
    }
    if checks {
        let asks = page.settings.check_update();
        page.asks(asks);
    }
    if installs {
        let asks = page.settings.install_update();
        page.asks(asks);
    }
    if let Some(yes) = answer {
        let asks = page.settings.answer_update(yes);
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
