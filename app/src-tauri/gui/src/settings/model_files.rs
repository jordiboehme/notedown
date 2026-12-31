//! The files of the OCR model: their licences, the download, and what deletes them. The page OCR and the setup
//! have the same rows.

use egui::{Response, Ui};
use notedown_app_model::settings::Tone;
use notedown_app_model::settings::model_files::{Licences, NOTE, Question, Step, size_line};

use super::{Page, line, not_opened, says, state_beside, value};
use crate::metrics;
use crate::widgets::{
    Answer, Button, Kind, Line, State, button, linked_text, progress, question_in, rule,
    settings_row, state_line,
};

/// Gives the controls that can take the focus when another one is gone. None of them deletes something.
pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) -> Vec<Response> {
    let mut stops = Vec::new();
    settings_row(ui, "Model", NOTE, |ui| value(ui, &size_line()));
    stops.extend(licences(ui, page));
    rule(ui);
    stops.extend(status(ui, page));
    question(ui, page, Question::Remove);
    let model = &page.settings.model;
    if let Some(size) = model.size() {
        rule(ui);
        settings_row(ui, "Size on disk", "", |ui| value(ui, &size));
    }
    if let Some(folder) = model.folder() {
        rule(ui);
        settings_row(ui, "Folder", Line::Path(folder), |_| {});
    }
    if let Some(files) = model.files() {
        rule(ui);
        settings_row(ui, "Files", files.as_str(), |_| {});
    }
    old_files(ui, page);
    stops
}

/// The paragraph belongs to the row above it.
fn licences(ui: &mut Ui, page: &mut Page<'_>) -> Option<Response> {
    let mut asks = Vec::new();
    let mut retry = None;
    let licences = page.settings.model.licences();
    let failed = match licences {
        Licences::Failed(why) => (why, Tone::Bad),
        _ => ("", Tone::Plain),
    };
    says(ui, "Licences, result", failed);
    match licences {
        Licences::Reading(text) => {
            linked_text(ui, [(text, false)]);
        }
        Licences::Known(parts) => {
            let words = parts
                .iter()
                .map(|part| (part.text.as_str(), part.page.is_some()));
            let pressed = linked_text(ui, words).and_then(|n| parts[n].page.clone());
            if let Some(address) = pressed {
                asks = page.settings.open_model_page(&address);
            }
        }
        Licences::Failed(why) => {
            state_line(ui, State::Problem, why);
            let button = button(ui, "Retry", Kind::Plain);
            if button.clicked() {
                asks = page.settings.retry_licences();
            }
            retry = Some(button);
        }
    }
    page.asks(asks);
    // Another link of the page has its own place for that.
    if page.settings.failed_link().is_none() {
        not_opened(ui, page);
    }
    ui.add_space(metrics::SPACE_16);
    retry
}

fn status(ui: &mut Ui, page: &mut Page<'_>) -> Option<Response> {
    let model = &page.settings.model;
    let step = model.step();
    let note = match (model.problem(), &step) {
        (Some(why), _) => (why, Tone::Bad),
        // Beside the bar it would have too little room.
        (None, Step::Loads { text, .. }) => (text.as_str(), Tone::Plain),
        _ => ("", Tone::Plain),
    };
    says(ui, "Model, result", note);
    let is_pausing = model.is_pausing();
    let can_download = model.can_download();
    let removes = model.is_busy_with() == Some(Question::Remove);
    let can_remove = model.can_delete(Question::Remove);
    let mut pressed = None;
    let main = page.main;
    // The button that starts and the one that pauses take turns, so they are one control for the focus.
    const ID: &str = "Download";
    let shown = settings_row(ui, "Status", line(note), |ui| {
        let mut download = |ui: &mut Ui| {
            let start = |ui: &mut Ui| Button::new("Download", main).id(ID).show(ui);
            let button = ui.add_enabled_ui(can_download, start).inner;
            if button.clicked() {
                pressed = Some(Press::Download);
            }
            Some(button)
        };
        match &step {
            Step::Checking => {
                value(ui, "Checking...");
                None
            }
            Step::Loads { share, .. } => {
                progress(ui, "Download of the model", *share, "");
                let button = Button::new("Pause", Kind::Plain).id(ID).busy(is_pausing);
                let button = button.show(ui);
                if button.clicked() {
                    pressed = Some(Press::Pause);
                }
                Some(button)
            }
            Step::Installed => {
                state_beside(ui, State::Fine, "Downloaded");
                ui.add_enabled_ui(can_remove || removes, |ui| {
                    let button = Button::new("Remove...", Kind::Danger).busy(removes);
                    if button.show(ui).clicked() {
                        pressed = Some(Press::Remove);
                    }
                });
                None
            }
            Step::Partly => {
                state_beside(ui, State::Waits, "Partly downloaded");
                download(ui)
            }
            Step::Missing => {
                state_beside(ui, State::Problem, "Not downloaded");
                download(ui)
            }
        }
    });
    let asks = match pressed {
        Some(Press::Download) => page.settings.download_model(),
        Some(Press::Pause) => page.settings.pause_download(),
        Some(Press::Remove) => {
            page.settings.ask_model(Question::Remove);
            Vec::new()
        }
        None => Vec::new(),
    };
    page.asks(asks);
    shown
}

enum Press {
    Download,
    Pause,
    Remove,
}

/// The model of Notedown 0.1.
fn old_files(ui: &mut Ui, page: &mut Page<'_>) {
    let model = &page.settings.model;
    let Some(text) = model.old_files() else {
        return;
    };
    let is_busy = model.is_busy_with() == Some(Question::CleanOld);
    let can = model.can_delete(Question::CleanOld);
    rule(ui);
    ui.add_space(metrics::SPACE_16);
    let button = ui.add_enabled_ui(can || is_busy, |ui| {
        let button = Button::new(&text, Kind::Danger).id("Old files");
        button.busy(is_busy).show(ui)
    });
    if button.inner.clicked() {
        page.settings.ask_model(Question::CleanOld);
    }
    ui.add_space(metrics::SPACE_16);
    question(ui, page, Question::CleanOld);
}

/// The question about `what`, when it is open.
fn question(ui: &mut Ui, page: &mut Page<'_>, what: Question) {
    let model = &page.settings.model;
    let words = model.question().filter(|_| model.asks() == Some(what));
    let Some(words) = words else { return };
    let answers = [Answer::safe("Cancel"), Answer::new(words.yes, Kind::Danger)];
    match question_in(ui, words.text, &words.line, &answers) {
        Some(0) => page.settings.keep_model(),
        Some(_) => {
            let asks = page.settings.do_with_model();
            page.asks(asks);
        }
        None => {}
    }
    ui.add_space(metrics::SPACE_16);
}
