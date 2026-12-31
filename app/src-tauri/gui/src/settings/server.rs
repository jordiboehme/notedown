use egui::{Response, Ui};
use notedown_app_model::settings::server::{QUESTION_LINE, RUN_NOTE, Run, Where};
use notedown_app_model::settings::{Settings, Tone};

use super::{Page, address, line, part, row, rows, says, server_form};
use crate::metrics;
use crate::widgets::{Answer, Button, Kind, code_box, footer, question_in, rule, settings_row};

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    address::alert(ui, page.settings.address.part());
    place(ui, page, |settings, runs| settings.server.form.runs = runs);
    if !page.words.programs.is_empty() {
        part(ui, "State");
        rows(ui, &page.words.programs, row);
        rule(ui);
        run(ui, page);
    }
    address::folded(ui, page);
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

/// The form for the place with its button and its question. `chooses` takes another choice of where the server
/// runs. Gives the fields.
pub(super) fn place(
    ui: &mut Ui,
    page: &mut Page<'_>,
    chooses: impl FnOnce(&mut Settings, Where),
) -> Vec<Response> {
    let shown = server_form::show(ui, &mut page.settings.server.form);
    if let Some(runs) = shown.chosen {
        chooses(page.settings, runs);
    }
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
            let mut save = Button::new(text, page.main).id("Save").busy(saves);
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
    if let Some((question, yes)) = page.settings.server.question() {
        let answers = [Answer::safe("Cancel"), Answer::new(yes, Kind::Danger)];
        match question_in(ui, question, QUESTION_LINE, &answers) {
            Some(0) => page.settings.keep_place(),
            Some(_) => {
                let asks = page.settings.leave_server();
                page.asks(asks);
            }
            None => {}
        }
    }
    shown.fields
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
