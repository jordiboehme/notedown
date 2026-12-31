use egui::Ui;
use notedown_app_model::SettingsPage;
use notedown_app_model::settings::supernote::ADDRESS_NOTE;

use super::{Page, part, row, rows};
use crate::widgets::{Kind, button, footer, rule, settings_row};

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    let words = page.words;
    rows(ui, &words.supernote, row);
    rule(ui);
    let opens = settings_row(ui, "Import", words.import, |ui| {
        button(ui, "Open Setup", Kind::Plain).clicked()
    });

    part(ui, "Connect the Supernote");
    rows(ui, &words.connect, row);

    if !words.device_urls.is_empty() {
        part(ui, "Address for the Supernote");
        rows(ui, &words.device_urls, |ui, url| {
            settings_row(ui, url, "", |_| {});
        });
        footer(ui, ADDRESS_NOTE);
    }
    if opens {
        let asks = page.settings.show(SettingsPage::Setup);
        page.asks(asks);
    }
}
