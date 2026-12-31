use egui::Ui;
use notedown_app_model::memory::OpensWith;

use super::{Action, Page, line, says};
use crate::widgets::{rule, segmented, settings_row, switch};

const START: &str = "Start at login";
const OPENS: &str = "Opens with";

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    let (mut on, is_known) = page.settings.general.at_login();
    let note = page.settings.general.note();
    says(ui, "Start at login, result", note);
    let clicked = settings_row(ui, START, line(note), |ui| {
        ui.add_enabled_ui(is_known, |ui| switch(ui, &mut on, START).clicked())
            .inner
    });
    if clicked {
        let asks = page.settings.set_at_login(on);
        page.asks(asks);
    }
    rule(ui);

    let titles = OpensWith::ALL.map(OpensWith::title);
    let place = |one: OpensWith| OpensWith::ALL.iter().position(|other| *other == one);
    let mut chosen = place(page.opens_with).unwrap_or_default();
    let before = chosen;
    let note = "What the library shows first after a start of Notedown.";
    settings_row(ui, OPENS, note, |ui| {
        segmented(ui, OPENS, &mut chosen, &titles);
    });
    if chosen != before {
        page.actions.push(Action::OpensWith(OpensWith::ALL[chosen]));
    }
}
