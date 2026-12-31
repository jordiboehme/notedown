use egui::Ui;
use notedown_app_model::settings::Tone;
use notedown_app_model::settings::server::{
    FIXED_ADDRESS, NO_ADDRESS, NO_ADDRESS_NOTE, QUESTION, QUESTION_LINE, RUN_NOTE, Run,
};
use notedown_app_model::settings::supernote::ADDRESS_NOTE;

use super::{Page, line, part, row, rows, says, server_form};
use crate::metrics;
use crate::widgets::{Answer, Button, Kind, code_box, footer, question_in, rule, settings_row};

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    place(ui, page);
    if !page.words.programs.is_empty() {
        part(ui, "State");
        rows(ui, &page.words.programs, row);
        rule(ui);
        run(ui, page);
    }
    if page.settings.is_local() {
        part(ui, "Address for the Supernote");
        let urls = &page.words.device_urls;
        if urls.is_empty() {
            settings_row(ui, NO_ADDRESS, NO_ADDRESS_NOTE, |_| {});
        }
        rows(ui, urls, |ui, url| {
            settings_row(ui, url, ADDRESS_NOTE, |_| {});
        });
        footer(ui, FIXED_ADDRESS);
    }
    let logs = ["Server", "OCR"]
        .into_iter()
        .zip(page.settings.server.logs());
    let logs: Vec<_> = logs.filter(|(_, text)| !text.is_empty()).collect();
    if !logs.is_empty() {
        part(ui, "Last output");
        for (name, text) in logs {
            ui.add_space(metrics::SPACE_8);
            footer(ui, name);
            code_box(ui, &format!("Last output, {name}"), text);
        }
    }
}

fn place(ui: &mut Ui, page: &mut Page<'_>) {
    let shown = server_form::show(ui, &mut page.settings.server.form);
    if shown.picks_folder {
        let asks = page.settings.choose_folder();
        page.asks(asks);
    }
    rule(ui);
    let saves = page.settings.server.saves();
    let can_save = page.settings.can_save();
    let note = page.settings.server.save_note();
    says(ui, "Save, result", note);
    let pressed = settings_row(ui, "Save", line(note), |ui| {
        ui.add_enabled_ui(can_save || saves, |ui| {
            let text = if saves { "Saving..." } else { "Save" };
            let mut save = Button::new(text, Kind::Main).id("Save").busy(saves);
            for field in &shown.fields {
                save = save.on_return(field);
            }
            save.show(ui).clicked()
        })
        .inner
    });
    if pressed {
        let asks = page.settings.save_place();
        page.asks(asks);
    }
    if page.settings.server.asks() {
        let answers = [
            Answer::safe("Cancel"),
            Answer::new("Use This Server", Kind::Danger),
        ];
        match question_in(ui, QUESTION, QUESTION_LINE, &answers) {
            Some(0) => page.settings.keep_place(),
            Some(_) => {
                let asks = page.settings.leave_server();
                page.asks(asks);
            }
            None => {}
        }
    }
}

fn run(ui: &mut Ui, page: &mut Page<'_>) {
    let why = page.settings.server.run_note();
    let note = why.map_or((RUN_NOTE, Tone::Plain), |why| (why, Tone::Bad));
    says(ui, "Start or stop, result", note);
    let runs = page.settings.server.runs();
    let can_run = page.settings.server.can_run();
    let mut pressed = None;
    settings_row(ui, "Start or stop", line(note), |ui| {
        for (run, name, busy, can) in [
            (Run::Stop, "Stop", "Stopping...", page.words.something_runs),
            (Run::Start, "Start", "Starting...", true),
        ] {
            let is_busy = runs == Some(run);
            ui.add_enabled_ui(is_busy || (can_run && can), |ui| {
                let text = if is_busy { busy } else { name };
                let button = Button::new(text, Kind::Plain).id(name).busy(is_busy);
                if button.show(ui).clicked() {
                    pressed = Some(run);
                }
            });
        }
    });
    if let Some(run) = pressed {
        let asks = page.settings.run(run);
        page.asks(asks);
    }
}
