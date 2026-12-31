use egui::Ui;
use notedown_app_model::settings::Tone;
use notedown_app_model::settings::agents::COPY;

use super::{Page, part, row, rows};
use crate::metrics;
use crate::widgets::{Kind, State, banner, button, live_text_unseen, settings_row};

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    let words = page.words;
    rows(ui, words.agents.iter().enumerate(), |ui, (n, agent)| {
        // Two agents can have one name.
        ui.push_id(n, |ui| row(ui, agent));
    });

    part(ui, "Connect an agent");
    if let Some(warning) = page.settings.path_warning() {
        ui.add_space(metrics::SPACE_8);
        banner(ui, State::Waits, warning);
    }
    let (note, tone) = page.settings.agents.note();
    let says = if tone == Tone::Fine { note } else { "" };
    live_text_unseen(ui, "MCP config, result", says);
    let line = super::line((note, tone));
    if settings_row(ui, "MCP config", line, |ui| {
        button(ui, COPY, Kind::Plain).clicked()
    }) {
        ui.copy_text(page.settings.copy_mcp());
    }
}
