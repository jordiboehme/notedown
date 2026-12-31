use egui::Ui;
use notedown_app_model::settings::Link;
use notedown_app_model::settings::Tone;
use notedown_app_model::settings::notifications::{Choice, FOOTER};

use super::{Page, line, not_opened, rows, says};
use crate::widgets::{Kind, State, banner, button, footer, settings_row, switch};

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    let problem = page.settings.notifications.problem();
    let result = problem.map_or(("", Tone::Plain), |why| (why, Tone::Bad));
    says(ui, "Notifications, result", result);
    if let Some(why) = problem {
        banner(ui, State::Problem, why);
    }
    let mut changed = None;
    let mut opens = false;
    rows(ui, Choice::ALL, |ui, choice| {
        let (mut on, is_enabled) = page.settings.notification(choice);
        let permission = page.settings.notifications.permission();
        let permission = permission.filter(|_| choice == Choice::Show);
        let note = permission.map_or((choice.note(), Tone::Plain), |one| (one.text, one.tone));
        settings_row(ui, choice.title(), line(note), |ui| {
            if permission.is_some_and(|one| one.opens_settings) {
                let name = Link::NotificationSettings.title();
                opens = button(ui, name, Kind::Plain).clicked();
            }
            ui.add_enabled_ui(is_enabled, |ui| {
                if switch(ui, &mut on, choice.title()).clicked() {
                    changed = Some((choice, on));
                }
            });
        });
    });
    not_opened(ui, page);
    footer(ui, FOOTER);
    if opens {
        page.open_link(Link::NotificationSettings);
    }
    if let Some((choice, on)) = changed {
        let asks = page.settings.set_notification(choice, on);
        page.asks(asks);
    }
}
