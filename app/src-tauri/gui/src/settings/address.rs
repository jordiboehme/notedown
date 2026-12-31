//! The part "Address for the Supernote". The pages Server and Supernote fold its steps, and the setup shows
//! them all with [`show`].

use egui::style::ScrollAnimation;
use egui::{Align, Ui};
use notedown_app_model::settings::Link;
use notedown_app_model::settings::address::{Copy, KEEP, OTHERS, Part, Step, TITLE};

use super::{Page, failed, part, rows, state};
use crate::widgets::{
    Button, Kind, Line, address_box, banner, button, copy_button, footer, live_text_unseen, rule,
    settings_row, state_line,
};
use crate::{bidi, metrics, theme};

/// What became of the address that the Supernote uses, on top of a page.
pub fn alert(ui: &mut Ui, address: &Part) {
    let text = address.alert.as_ref().map_or("", |alert| &alert.text);
    live_text_unseen(ui, "Address, news", text);
    if let Some(alert) = &address.alert {
        banner(ui, state(alert.mark), &alert.text);
    }
}

/// The part with its steps closed at first.
pub(super) fn folded(ui: &mut Ui, page: &mut Page<'_>) {
    if !page.settings.has_place() {
        return;
    }
    let mut is_open = page.settings.address.is_open;
    let top = ui.cursor().top();
    let link = show(
        ui,
        page.settings.address.part(),
        Some(&mut is_open),
        page.settings.failed_link(),
    );
    page.settings.address.is_open = is_open;
    if std::mem::take(&mut page.settings.address.comes_into_view) {
        let place = ui.min_rect().with_min_y(top);
        ui.scroll_to_rect_animation(place, Some(Align::TOP), ScrollAnimation::none());
    }
    if let Some(link) = link {
        page.open_link(link);
    }
}

/// The part. Without `is_open` its steps are always there. `not_opened` is the last link that did not open,
/// and why. Gives the link that somebody pressed.
pub fn show(
    ui: &mut Ui,
    address: &Part,
    is_open: Option<&mut bool>,
    not_opened: Option<(Link, &str)>,
) -> Option<Link> {
    part(ui, TITLE);
    ui.add_space(metrics::SPACE_8);
    if let Some(url) = &address.url {
        address_box(ui, TITLE, "Copy address", url);
    }
    let muted = theme::palette(ui).muted;
    bidi::sentence(ui, &address.about, metrics::secondary(), muted);
    footer(ui, &address.awake);
    if !address.others.is_empty() {
        part(ui, OTHERS);
        rows(
            ui,
            address.others.iter().enumerate(),
            |ui, (n, (url, kind))| {
                ui.push_id(n, |ui| {
                    settings_row(ui, url, kind.as_str(), |ui| {
                        copy_button(ui, &format!("Copy {url}"), url);
                    });
                });
            },
        );
    }
    keep(ui, address, is_open, not_opened)
}

fn keep(
    ui: &mut Ui,
    address: &Part,
    is_open: Option<&mut bool>,
    not_opened: Option<(Link, &str)>,
) -> Option<Link> {
    let is_open = match is_open {
        None => {
            part(ui, KEEP);
            true
        }
        Some(is_open) => {
            ui.add_space(metrics::SPACE_8);
            rule(ui);
            let line = match address.keep_mark {
                Some(mark) => Line::State(state(mark), &address.keep),
                None => address.keep.as_str().into(),
            };
            let (text, was_open) = match *is_open {
                true => ("Hide Steps", true),
                false => ("Show Steps", false),
            };
            *is_open ^= settings_row(ui, KEEP, line, |ui| {
                let button = Button::new(text, Kind::Plain).id("Steps").show(ui);
                ui.ctx()
                    .accesskit_node_builder(button.id, |node| node.set_expanded(was_open));
                button.clicked()
            });
            if was_open {
                rule(ui);
            }
            was_open
        }
    };
    let mut pressed = None;
    if is_open {
        if let Some(before) = address.before {
            let ink = theme::palette(ui).ink;
            ui.add_space(metrics::SPACE_8);
            bidi::sentence(ui, before, metrics::secondary(), ink);
        }
        rows(ui, &address.steps, |ui, one| {
            pressed = step(ui, one, not_opened).or(pressed)
        });
    }
    pressed
}

fn step(ui: &mut Ui, step: &Step, not_opened: Option<(Link, &str)>) -> Option<Link> {
    let pressed = settings_row(ui, &step.title, step.note.as_str(), |ui| {
        if let Some((mark, word)) = step.state {
            ui.vertical(|ui| {
                if step.link.is_some() {
                    // Level with the text of the button.
                    let line = ui.fonts_mut(|fonts| fonts.row_height(&metrics::secondary()));
                    ui.add_space((metrics::CONTROL - line) * 0.5);
                }
                state_line(ui, state(mark), word);
            });
        }
        let link = step.link?;
        button(ui, link.title(), Kind::Plain)
            .clicked()
            .then_some(link)
    });
    if let Some(link) = step.link {
        let why = not_opened.filter(|(of, _)| *of == link).map(|(_, why)| why);
        failed(ui, link.title(), why);
        if why.is_some() {
            ui.add_space(metrics::SPACE_8);
        }
    }
    copies(ui, step);
    pressed
}

/// What somebody types into the router, close together under its step.
fn copies(ui: &mut Ui, step: &Step) {
    if step.copies.is_empty() {
        return;
    }
    let p = theme::palette(ui);
    let font = metrics::secondary();
    let wide = |Copy { name, .. }: &Copy| {
        let line = ui
            .painter()
            .layout_no_wrap((*name).to_owned(), font.clone(), p.muted);
        line.size().x
    };
    let names = step.copies.iter().map(wide).fold(0.0, f32::max);
    for Copy { name, text, note } in &step.copies {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = metrics::SPACE_16;
            let start = ui.cursor().left();
            bidi::sentence(ui, name, font.clone(), p.muted);
            ui.add_space(start + names + metrics::SPACE_16 - ui.cursor().left());
            let room = ui.available_width() - metrics::CONTROL - metrics::SPACE_16;
            ui.scope(|ui| {
                ui.set_max_width(room);
                bidi::sentence(ui, text, font.clone(), p.ink);
            });
            copy_button(ui, &format!("Copy {name}"), text);
            if let Some(note) = note {
                bidi::sentence(ui, note, font.clone(), p.muted);
            }
        });
    }
    ui.add_space(metrics::SPACE_8);
}
