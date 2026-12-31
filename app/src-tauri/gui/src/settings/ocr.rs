use egui::accesskit::HasPopup;
use egui::{Response, Ui};
use notedown_app_model::panel::Pause;
use notedown_app_model::settings::Tone;
use notedown_app_model::settings::model_files::Licences;
use notedown_app_model::settings::ocr::{idle_options, pauses};

use super::{Page, line, model_files, next_focus, part, row, says};
use crate::widgets::{
    Button, Kind, Line, button, drop_down, menu_button, password_field, rule, settings_row,
};

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    let mut stops = Vec::new();
    part(ui, "Queue");
    stops.extend(queue(ui, page));
    connect(ui, page);
    part(ui, "Markdown");
    stops.push(markdown(ui, page));
    part(ui, "Model");
    stops.extend(model_files::show(ui, page));
    rule(ui);
    stops.push(memory(ui, page));
    // The licences come soon, and with them the button to download.
    if !matches!(page.settings.model.licences(), Licences::Reading(_)) {
        next_focus(ui, page, &stops);
    }
}

fn queue(ui: &mut Ui, page: &mut Page<'_>) -> Option<Response> {
    let queue = page.words.ocr.as_ref();
    let note = page.settings.ocr_status(queue);
    says(ui, "Status, result", note);
    let is_busy = page.settings.ocr.is_pausing();
    let (mut resumes, mut pauses_for) = (false, None);
    // The menu and the button that ends the pause take turns, so they are one control for the focus.
    const ID: &str = "Pause OCR";
    let shown = settings_row(ui, "Status", line(note), |ui| {
        let queue = queue?;
        let busy = |text| Button::new(text, Kind::Plain).id(ID).busy(is_busy);
        if queue.is_paused {
            let button = busy("Resume OCR Now").show(ui);
            resumes = button.clicked();
            return Some(button);
        }
        let why = match queue.pause {
            Pause::Hidden => return None,
            Pause::Offered => None,
            Pause::Off(why) => Some(why),
        };
        if is_busy {
            return Some(busy(ID).show(ui));
        }
        if let Some(why) = why {
            let off = |ui: &mut Ui| Button::new(ID, Kind::Plain).show(ui);
            let button = ui.add_enabled_ui(false, off).inner;
            ui.ctx().accesskit_node_builder(button.id, |node| {
                node.set_has_popup(HasPopup::Menu);
                node.set_description(why);
            });
            return Some(button.on_disabled_hover_text(why));
        }
        let all = pauses();
        let names: Vec<&str> = all.iter().map(|(name, _)| name.as_str()).collect();
        pauses_for = menu_button(ui, ID, ID, &names).map(|chosen| all[chosen].1);
        None
    });
    let asks = match pauses_for {
        Some(choice) => page.settings.pause_ocr(choice),
        None if resumes => page.settings.resume_ocr(),
        None => Vec::new(),
    };
    page.asks(asks);
    let Some(queue) = queue else { return shown };
    for one in queue.in_work.iter().chain(&queue.last_error) {
        rule(ui);
        row(ui, one);
    }
    shown
}

/// The login of an OCR whose server is another machine, after that refused it.
fn connect(ui: &mut Ui, page: &mut Page<'_>) {
    let queue = page.words.ocr.as_ref();
    let note = page.settings.connect_note(queue);
    says(ui, "Connect, result", note.unwrap_or(("", Tone::Plain)));
    let Some(note) = note else { return };
    let is_needed = queue.is_some_and(|queue| queue.reconnects);
    page.window.to_password &= is_needed;
    let is_busy = page.settings.ocr.connects();
    rule(ui);
    let password = is_needed.then(|| {
        let password = settings_row(ui, "Password", "", |ui| {
            password_field(ui, "Password", &mut page.window.password)
        });
        rule(ui);
        password
    });
    if let Some(password) = &password
        && std::mem::take(&mut page.window.to_password)
    {
        password.request_focus();
    }
    let pressed = settings_row(ui, "Connect the OCR", line(note), |ui| {
        let Some(password) = &password else {
            return false;
        };
        let can = !page.window.password.is_empty();
        ui.add_enabled_ui(is_busy || can, |ui| {
            let text = if is_busy {
                "Connecting..."
            } else {
                "Connect again"
            };
            Button::new(text, Kind::Main)
                .id("Connect again")
                .busy(is_busy)
                .on_return(password)
                .show(ui)
                .clicked()
        })
        .inner
    });
    if pressed {
        // As with the login: the field is empty from now on, and the next one can be typed at once.
        let asks = page.settings.connect_ocr(page.window.password.take());
        page.window.to_password = true;
        page.asks(asks);
    }
}

fn markdown(ui: &mut Ui, page: &mut Page<'_>) -> Response {
    let folder = page.settings.markdown(page.words.ocr.as_ref());
    let note = (folder.note.0.as_str(), folder.note.1);
    says(ui, "Markdown folder, result", note);
    let saves = page.settings.ocr.saves_folder();
    let mut asks = Vec::new();
    let shown = settings_row(ui, "Markdown folder", line(note), |ui| {
        let choose = |ui: &mut Ui| {
            let button = Button::new("Choose...", Kind::Plain).busy(saves);
            button.show(ui)
        };
        let choose = ui.add_enabled_ui(folder.is_on || saves, choose).inner;
        if choose.clicked() {
            asks = page.settings.choose_markdown();
        }
        let show = |ui: &mut Ui| button(ui, "Show in Finder", Kind::Plain);
        if ui.add_enabled_ui(folder.is_on, show).inner.clicked() {
            asks = page.settings.show_markdown();
        }
        choose
    });
    page.asks(asks);
    if let Some(path) = &folder.path {
        rule(ui);
        settings_row(ui, "Folder", Line::Path(path), |_| {});
    }
    shown
}

fn memory(ui: &mut Ui, page: &mut Page<'_>) -> Response {
    let note = page.settings.ocr.idle_note();
    says(ui, "Free memory after, result", note);
    let mut chosen = page.settings.idle();
    let shown = settings_row(ui, "Free memory after", line(note), |ui| {
        drop_down(ui, "Free memory after", &mut chosen, &idle_options())
    });
    if shown.changed() {
        let asks = page.settings.set_idle(chosen);
        page.asks(asks);
    }
    shown
}
