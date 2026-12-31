//! The form for the place of the server. The page Server and the setup have the same one.

use egui::{Response, Ui};
use notedown_app_model::settings::server::{
    ADDRESS_HINT, ADDRESS_NOTE, SERVER_NOTE, ServerForm, Where,
};

use crate::widgets::{Kind, TextField, button, rule, segmented, settings_row, text_field};

pub(super) struct Shown {
    /// Somebody wants to pick the folder.
    pub picks_folder: bool,
    /// Return in one of them saves.
    pub fields: Vec<Response>,
}

pub(super) fn show(ui: &mut Ui, form: &mut ServerForm) -> Shown {
    let mut fields = Vec::new();
    let place = |runs: Where| Where::ALL.iter().position(|one| *one == runs);
    let mut chosen = place(form.runs).unwrap_or_default();
    settings_row(ui, "Server", SERVER_NOTE, |ui| {
        let titles = Where::ALL.map(Where::title);
        segmented(ui, "Where the server runs", &mut chosen, &titles);
    });
    form.runs = Where::ALL[chosen];
    if form.runs == Where::Elsewhere {
        rule(ui);
        settings_row(ui, "Address", ADDRESS_NOTE, |ui| {
            let field = TextField::new("Address", &mut form.address).hint(ADDRESS_HINT);
            fields.push(field.show(ui));
        });
    }
    rule(ui);
    let picks_folder = settings_row(ui, "Data folder", form.runs.folder_note(), |ui| {
        fields.push(text_field(ui, "Data folder", &mut form.folder));
        button(ui, "Choose...", Kind::Plain).clicked()
    });
    Shown {
        picks_folder,
        fields,
    }
}
