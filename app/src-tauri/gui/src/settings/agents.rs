use egui::{Response, Ui};
use notedown_app_model::settings::agents::COPY;

use super::{Page, line, part, row, rows, says};
use crate::metrics;
use crate::widgets::{Kind, State, banner, button, code_box, keyed_row, settings_row};

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    let words = page.words;
    rows(ui, words.agents.iter().enumerate(), |ui, (n, agent)| {
        // Two agents can have one name.
        keyed_row(ui, n, |ui| row(ui, agent));
    });

    part(ui, "Connect an agent");
    config(ui, page);
}

/// What an agent needs to read the notes. The setup has it too.
pub(super) fn config(ui: &mut Ui, page: &mut Page<'_>) -> Response {
    let note = page.settings.agents.note();
    says(ui, "MCP config, result", note);
    let copies = settings_row(ui, "MCP config", line(note), |ui| {
        button(ui, COPY, Kind::Plain)
    });
    code_box(ui, "Text of the MCP config", &page.settings.mcp_config());
    if let Some(warning) = page.settings.path_warning() {
        ui.add_space(metrics::SPACE_8);
        banner(ui, State::Waits, warning);
    }
    if copies.clicked() {
        ui.copy_text(page.settings.copy_mcp());
    }
    copies
}
