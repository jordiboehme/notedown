use egui::Ui;
use notedown_app_model::SettingsPage;

use super::{Page, address, part, row, rows};
use crate::widgets::{Kind, button, rule, settings_row};

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    address::alert(ui, page.settings.address.part());
    let words = page.words;
    rows(ui, &words.supernote, row);
    rule(ui);
    let opens = settings_row(ui, "Import", words.import, |ui| {
        button(ui, "Open Setup", Kind::Plain).clicked()
    });

    // First the address, then the steps that need it.
    address::folded(ui, page);
    part(ui, "Connect the Supernote");
    rows(ui, &words.connect, row);
    if opens {
        let asks = page.settings.show(SettingsPage::Setup);
        page.asks(asks);
    }
}
