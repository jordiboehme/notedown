use egui::Ui;
use notedown_app_model::settings::account::{QUESTION, QUESTION_LINE, WRITE_NOTE};

use super::{Page, line, part, rows, says};
use crate::widgets::{
    Answer, Button, Kind, password_field, question_in, rule, settings_row, text_field,
};
use crate::{bidi, metrics, theme};

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    rows(ui, page.settings.account_rows(), |ui, (title, text)| {
        settings_row(ui, title, "", |ui| value(ui, text));
    });
    if page.settings.may_write() {
        rule(ui);
        settings_row(ui, "Write access", WRITE_NOTE, |ui| value(ui, "Yes"));
    }
    part(ui, "Log in");
    log_in(ui, page);
    ui.add_space(metrics::SPACE_20);
    log_out(ui, page);
}

fn value(ui: &mut Ui, text: &str) {
    let ink = theme::palette(ui).ink;
    bidi::sentence(ui, text, metrics::secondary(), ink);
}

fn log_in(ui: &mut Ui, page: &mut Page<'_>) {
    let email = settings_row(ui, "E-mail", "", |ui| {
        text_field(ui, "E-mail", &mut page.settings.account.email)
    });
    rule(ui);
    let password = settings_row(ui, "Password", "", |ui| {
        password_field(ui, "Password", &mut page.window.password)
    });
    if std::mem::take(&mut page.window.to_password) {
        password.request_focus();
    }
    rule(ui);
    let is_busy = page.settings.account.logs_in();
    let can = page.settings.can_log_in(!page.window.password.is_empty());
    let (note, tone) = page.settings.login_note();
    says(ui, "Log in, result", (&note, tone));
    let pressed = settings_row(ui, "Log in", line((&note, tone)), |ui| {
        ui.add_enabled_ui(is_busy || can, |ui| {
            let text = if is_busy { "Logging in..." } else { "Log in" };
            Button::new(text, Kind::Main)
                .id("Log in")
                .busy(is_busy)
                .on_return(&email)
                .on_return(&password)
                .show(ui)
                .clicked()
        })
        .inner
    });
    if pressed {
        // The field is empty from now on, whatever comes of it. After a mistake it can be typed again at
        // once.
        let asks = page.settings.log_in(page.window.password.take());
        page.window.to_password = true;
        page.asks(asks);
    }
}

fn log_out(ui: &mut Ui, page: &mut Page<'_>) {
    let is_busy = page.settings.account.logs_out();
    let can = page.settings.can_log_out();
    let (note, tone) = page.settings.logout_note();
    says(ui, "Log out, result", (&note, tone));
    let pressed = settings_row(ui, "Log out", line((&note, tone)), |ui| {
        ui.add_enabled_ui(is_busy || can, |ui| {
            let text = if is_busy { "Logging out..." } else { "Log out" };
            let button = Button::new(text, Kind::Danger).id("Log out").busy(is_busy);
            button.show(ui).clicked()
        })
        .inner
    });
    if pressed {
        page.settings.log_out();
    }
    if page.settings.account.asks() {
        let answers = [Answer::safe("Cancel"), Answer::new("Log out", Kind::Danger)];
        match question_in(ui, QUESTION, QUESTION_LINE, &answers) {
            Some(0) => page.settings.stay(),
            Some(_) => {
                let asks = page.settings.leave_account();
                page.asks(asks);
            }
            None => {}
        }
    }
}
