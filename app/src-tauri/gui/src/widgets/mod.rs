//! The controls of the app. Every window is built from these.
//!
//! What holds for all of them:
//! - A control has a name for VoiceOver. Where no word on the screen names it, the caller gives one.
//! - Tab reaches it, Space and Return press it, once however long they are held, and a ring of ink
//!   shows the focus. A page scrolls to what Tab reaches, never to what was clicked.
//! - `ui.add_enabled_ui(false, ..)` turns it off. It then has a weak edge and muted text.
//! - Its id comes from its name and from the `Ui` it stands in, so nothing that comes or goes around
//!   it takes its focus. Two with one name in one `Ui` need `ui.push_id`: a list of accounts gives
//!   each row the key of its account. A debug build marks a name that is there twice, both controls
//!   work anyway. A button whose text changes keeps its id with [`Button::id`].
//! - It is at least 24 points high and wide. A text that does not fit ends in "..." and shows as a
//!   whole in a tooltip.
//! - It asks for no frame while nothing changes.

mod button;
mod code_box;
mod field;
mod focus;
mod linked_text;
mod note_rows;
mod password;
mod picker;
mod progress;
mod row;
mod sheet;
mod state_mark;
mod switch;
mod text_menu;

use egui::{
    Color32, Event, FontId, Galley, Id, InputState, Key, Rect, Response, Sense, Ui, Vec2,
    accesskit::Action, response::Flags,
};

pub use button::{Button, Kind, button, icon_button, link};
pub use code_box::{address_box, code_box, copy_button, notes_box, text_box};
pub use field::{TextField, entered, labelled, text_field};
pub(crate) use field::{forget_typing, select, select_all};
pub use focus::name_clashes;
pub(crate) use focus::{
    escape, focus_is_gone, focus_is_in, focus_is_lost, focus_place, forget_focus, install,
    keep_view, look_again, paint_ring, scrolls_to,
};
pub(crate) use linked_text::linked_text;
pub use note_rows::{NoteLine, note_rows};
pub use password::{Secret, password_field};
pub(crate) use picker::{
    ALL_KEYS, ContextMenu, MenuEntry, MenuStep, OpenedBy, keys, quiet_menu, right_click_menu,
    right_click_menu_at, right_clicked,
};
pub use picker::{
    drop_down, icon_menu_button, menu_button, segmented, segmented_width, segmented_without,
};
pub use progress::progress;
pub use row::{
    Line, banner, banner_of, footer, group_name, keyed_row, live_text, live_text_unseen, nav_row,
    page_title, rule, settings_row,
};
pub(crate) use sheet::asks_in_page;
pub use sheet::{Answer, SheetResponse, question, question_in, sheet};
pub use state_mark::{State, state_line, state_mark};
pub use switch::{switch, tick_box};

use crate::bidi::{Start, one_line, tooltip};
pub(crate) use focus::focus_ring;

/// Takes `size` for the control `name` and gives it the id of that name, see [`focus::id_of`].
pub(crate) fn place(ui: &mut Ui, name: &str, size: Vec2, sense: Sense) -> (Rect, Response) {
    let id = focus::id_of(ui, name);
    let (_, rect) = ui.allocate_space(size);
    (rect, press_area(ui, rect, id, sense))
}

/// The same for a title that is no stop of Tab. It keeps the focus when somebody gave it to it.
pub(crate) fn place_title(ui: &mut Ui, name: &str, size: Vec2) -> (Rect, Response) {
    let id = focus::id_of(ui, name);
    let sense = match ui.memory(|memory| memory.has_focus(id)) {
        true => Sense::focusable_noninteractive(),
        false => Sense::hover(),
    };
    let (_, rect) = ui.allocate_space(size);
    (rect, ui.interact(rect, id, sense))
}

/// What the keyboard and the mouse can press. egui counts every repeat of a held key as a press, and
/// a key together with Cmd, too. Here Return and Space press once until they are released.
fn press_area(ui: &Ui, rect: Rect, id: Id, sense: Sense) -> Response {
    let mut response = ui.interact(rect, id, sense);
    let pressed = ui.input(|input| {
        a_button_key_goes_down(input) || input.has_accesskit_action_request(id, Action::Click)
    });
    if !pressed {
        response.flags.remove(Flags::FAKE_PRIMARY_CLICKED);
    }
    response
}

/// Whether `key` went down in this frame, without Cmd, Ctrl or Option. The repeats of a held key do
/// not count.
pub(crate) fn key_goes_down(input: &InputState, key: Key) -> bool {
    input.events.iter().any(|event| {
        matches!(
            event,
            Event::Key { key: other, pressed: true, repeat: false, modifiers, .. }
                if *other == key && !(modifiers.command || modifiers.ctrl || modifiers.alt)
        )
    })
}

fn a_button_key_goes_down(input: &InputState) -> bool {
    key_goes_down(input, Key::Enter) || key_goes_down(input, Key::Space)
}

/// Whether somebody begins to press something in this frame: with the mouse, with Return or the space
/// bar, or with VoiceOver.
pub(crate) fn press_begins(input: &InputState) -> bool {
    let by_voice = input.events.iter().any(
        |event| matches!(event, Event::AccessKitActionRequest(ask) if ask.action == Action::Click),
    );
    input.pointer.any_pressed() || a_button_key_goes_down(input) || by_voice
}

/// The width of `text` in one line.
pub(crate) fn width_of(ui: &Ui, text: &str, font: FontId) -> f32 {
    // The colour does not change the width, and the galley is kept by egui until the next frame.
    let line = one_line(ui, text, font, Color32::PLACEHOLDER, f32::INFINITY);
    line.size().x.ceil()
}

/// The whole text as a tooltip, when it was cut.
pub(crate) fn whole_text(response: Response, line: &Galley, text: &str) -> Response {
    if line.elided {
        tooltip(response, text, Start::AsWritten)
    } else {
        response
    }
}

/// The width a control can take: the rest of the line, or a line of its own when `ui` wraps.
fn room(ui: &Ui) -> f32 {
    if ui.layout().main_wrap() {
        ui.max_rect().width()
    } else {
        ui.available_width()
    }
}
