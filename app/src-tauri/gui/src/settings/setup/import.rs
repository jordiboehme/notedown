//! Step 5, the backup and the import: the rows of its stage, as the model says them.

use egui::{Response, Ui};
use notedown_app_model::settings::checklist::StepId;
use notedown_app_model::settings::import_flow::{Control, Line, Press, View};
use notedown_app_model::text::grouped;

use super::super::{Page, line, says};
use super::list;
use crate::widgets::{Button, Kind, State, TextField, banner_of, rule, settings_row, tick_box};
use crate::{bidi, metrics, theme};

/// An example of the address that the Supernote shows.
const ADDRESS_HINT: &str = "http://192.168.1.20:8089";

/// Gives the controls that can take the focus when another one is gone. None of them begins something.
pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>, view: &View) -> Vec<Response> {
    if !view.warnings.is_empty() {
        banner_of(ui, State::Waits, &view.warnings);
    }
    let mut step = Step {
        stops: Vec::new(),
        address: None,
    };
    for (n, row) in view.rows.iter().enumerate() {
        // One without a title goes on with what is above it.
        if row.title.is_empty() {
            ui.add_space(-metrics::SPACE_4);
            let ink = theme::palette(ui).ink;
            bidi::sentence(ui, &row.note, metrics::secondary(), ink);
            ui.add_space(metrics::SPACE_12);
            continue;
        }
        if n > 0 {
            rule(ui);
        }
        step.row(ui, page, row);
    }
    step.stops
}

struct Step {
    stops: Vec<Response>,
    /// Return in it begins the backup.
    address: Option<Response>,
}

impl Step {
    fn row(&mut self, ui: &mut Ui, page: &mut Page<'_>, row: &Line) {
        let note = (row.note.as_str(), row.tone);
        says(ui, &format!("{}, result", row.title), note);
        settings_row(ui, &row.title, line(note), |ui| {
            // Three long buttons do not stand side by side in the smallest window.
            let whole = ui.available_width();
            ui.vertical(|ui| {
                let mut rest = &row.controls[..];
                while !rest.is_empty() {
                    let (now, later) = rest.split_at(fits(ui, rest, whole));
                    ui.horizontal(|ui| {
                        for control in now {
                            self.control(ui, page, row, control);
                        }
                    });
                    rest = later;
                }
            });
        });
        if !row.list.is_empty() {
            let name = match row.title.as_str() {
                "Backup" => "What was not copied",
                "Digests" => "What the import of the digests does",
                _ => "What the import does",
            };
            // VoiceOver cannot see how long it is.
            let name = format!("{name}, {} lines", grouped(row.list.len() as u64));
            list::show(ui, &name, &row.list);
        }
    }

    fn control(&mut self, ui: &mut Ui, page: &mut Page<'_>, row: &Line, control: &Control) {
        match control {
            Control::Button {
                text,
                press,
                is_main,
                off,
            } => {
                let kind = if *is_main { page.main } else { Kind::Plain };
                let mut button = Button::new(text, kind);
                if let Some(address) = self.address.as_ref().filter(|_| *is_main) {
                    button = button.on_return(address);
                }
                let shown = ui.add_enabled_ui(off.is_none(), |ui| button.show(ui)).inner;
                if let Some(why) = off {
                    ui.ctx()
                        .accesskit_node_builder(shown.id, |node| node.set_description(*why));
                }
                if shown.clicked() {
                    self.press(page, *press);
                }
                if press.is_harmless() {
                    self.stops.push(shown);
                }
            }
            Control::Tick(text, tick, on) => {
                let mut on = *on;
                let shown = tick_box(ui, &mut on, text);
                if shown.changed() {
                    self.press(page, Press::Tick(*tick, on));
                }
                self.stops.push(shown);
            }
            Control::Address => {
                let mut address = page.settings.import().address().to_owned();
                let field = TextField::new(&row.title, &mut address).hint(ADDRESS_HINT);
                let shown = field.show(ui);
                if shown.changed() {
                    page.settings.type_backup_address(address);
                }
                self.address = Some(shown.clone());
                self.stops.push(shown);
            }
            Control::Link(text, link) => {
                self.stops
                    .push(super::link(ui, page, StepId::Import, text, *link));
            }
        }
    }

    fn press(&self, page: &mut Page<'_>, press: Press) {
        let asks = page.settings.press_import(press, page.now_ms);
        page.asks(asks);
        // Its rows can be below the view, because the button is at the end of the step.
        if press == Press::Again {
            page.window.setup.stays.go_to(StepId::Import.number() - 1);
        }
    }
}

/// How many of the controls stand side by side in `width`.
fn fits(ui: &Ui, controls: &[Control], width: f32) -> usize {
    let mut end = 0.0;
    let fit = controls.iter().take_while(|control| {
        let own = match control {
            Control::Button { text, .. } | Control::Link(text, _) => {
                Button::new(text, Kind::Plain).width(ui)
            }
            Control::Tick(..) => metrics::SHORT_FIELD_W,
            Control::Address => metrics::FIELD_W,
        };
        let is_in = end + own <= width;
        end += own + ui.spacing().item_spacing.x;
        is_in
    });
    fit.count().max(1)
}
