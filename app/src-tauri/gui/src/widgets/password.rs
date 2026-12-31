//! A field for a password, made so that the typed text stays in one place.
//!
//! egui keeps what a text field holds: the undo history, a copy of the text before each frame, the
//! laid out text, the tree for VoiceOver. So egui never gets the password. The field edits a row of
//! dots, and [`Secret`] makes the same change to the real text. The keys and the clipboard bring
//! letters in events. Before the field reads the events, each letter goes to [`Secret`] and a
//! stand-in takes its place, a character without a meaning that says which letter it was. The events
//! of the keys that write these letters are taken away, too.
//!
//! What cannot be reached from here, because macOS, winit and eframe own it: the key events and the
//! text of an input method before egui gets them, and the clipboard. Those copies are given back to
//! the system without being overwritten.
//!
//! The promise is about the heap: every copy there that the field can reach is overwritten before it
//! is given back. It is not about traces on the stack and in registers. Copying a letter leaves some,
//! and they stay until something else is written there. Such a trace can also get into the heap, in
//! the unused part of a value that is moved there.

use std::fmt;
use std::ops::Range;

use egui::accesskit::ActionData;
use egui::text::CharIndex;
use egui::{Event, Id, ImeEvent, Key, Modifiers, Response, TextBuffer, Ui};
use notedown_app_core::login::Password;
use zeroize::Zeroize;

use super::field::Look;
use super::{focus::id_of, text_menu};
use crate::metrics;

/// The text of a password field. It is not in `Debug`, and it is overwritten when it changes, when
/// it is taken and when it goes away.
#[derive(Default)]
pub struct Secret(Hidden);

impl Secret {
    pub fn is_empty(&self) -> bool {
        self.0.text.is_empty()
    }

    /// Whether both fields have the same.
    pub fn is_same(&self, other: &Self) -> bool {
        self.0.text == other.0.text
    }

    /// Gives the password to the core and leaves an empty field. The text itself moves, no copy
    /// stays here.
    pub fn take(&mut self) -> Password {
        self.0.dots.clear();
        Password::new(std::mem::take(&mut self.0.text))
    }

    /// Empties the field.
    pub fn clear(&mut self) {
        self.0.wipe();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// A field for a password. It shows dots, nothing in it can be copied and there is no undo.
///
/// Words are not to be seen from outside, so Option deletes and moves as Cmd does: up to the start or
/// the end.
///
/// Line breaks do not go in, a password that is pasted often ends with one.
pub fn password_field(ui: &mut Ui, name: &str, secret: &mut Secret) -> Response {
    let look = Look {
        name,
        hint: "",
        icon: None,
        width: metrics::FIELD_W,
        longest: usize::MAX,
        access: super::text_menu::Access::Secret,
    };
    let id = id_of(ui, name);
    let hidden = &mut secret.0;
    let focused = ui.memory(|memory| memory.has_focus(id));
    if focused {
        clean_keys(ui, id);
    }
    hidden.take_letters(ui, id, focused);
    let (output, response) = look.show(ui, id, hidden);
    hidden.arriving.zeroize();
    if focused {
        // A field drawn later can take the focus in this frame. The stand-ins are nothing for it.
        ui.input_mut(|input| input.events.retain(|event| !brings_text(event)));
    }
    // The history has only dots, and going back in it could not bring the letters back.
    // The state shares its history with the one that egui stored.
    let mut state = output.state;
    state.clear_undoer();
    response
}

#[derive(Default)]
struct Hidden {
    text: String,
    /// One dot for each character of `text`. This is all egui sees.
    dots: String,
    /// The letters of this frame, in the order of their stand-ins.
    arriving: Vec<char>,
}

const DOT: char = '\u{2022}';

/// The first stand-in. A whole plane for private use follows, no keyboard types it.
const FIRST: u32 = 0xF_0000;
const STAND_INS: usize = 0xFFFE;

/// Room for a usual password, so that typing does not move it again and again.
const ROOM: usize = 128;

impl Hidden {
    /// Takes the letters for the field `id` out of the events of this frame.
    fn take_letters(&mut self, ui: &Ui, id: Id, focused: bool) {
        ui.input_mut(|input| {
            let mut count = 0;
            for event in &mut input.events {
                each_text(event, id, focused, |text| count += text.chars().count());
            }
            if count == 0 {
                return;
            }
            // All room at once: a growing list would leave its old letters behind.
            self.arriving = Vec::with_capacity(count);
            for event in &mut input.events {
                each_text(event, id, focused, |text| self.replace(text));
            }
            // egui keeps the events a second time, as they came.
            for event in &mut input.raw.events {
                each_text(event, id, focused, Zeroize::zeroize);
            }
            if focused {
                input.raw.events.retain(|event| !brings_text(event));
            }
        });
    }

    /// Puts stand-ins into `text` and keeps its letters.
    fn replace(&mut self, text: &mut String) {
        let mut stand_ins = String::new();
        for letter in text.chars().filter(|letter| !letter.is_control()) {
            if self.arriving.len() == STAND_INS {
                break;
            }
            let number = self.arriving.len() as u32;
            stand_ins.extend(char::from_u32(FIRST + number));
            self.arriving.push(letter);
        }
        text.zeroize();
        *text = stand_ins;
    }

    fn letter(&self, stand_in: char) -> char {
        (stand_in as u32)
            .checked_sub(FIRST)
            .and_then(|number| self.arriving.get(number as usize))
            .copied()
            .unwrap_or(stand_in)
    }

    /// Puts `new` in the place of the characters `range`. The old text is overwritten.
    fn change(&mut self, range: Range<usize>, new: &str) {
        let place = |character: usize| {
            self.text
                .char_indices()
                .nth(character)
                .map_or(self.text.len(), |(place, _)| place)
        };
        let (start, end) = (place(range.start), place(range.end));
        // No letter has more than 4 bytes, so the new text never has to grow.
        let bytes = self.text.len() + new.chars().count() * char::MAX.len_utf8();
        let mut text = String::with_capacity(bytes.next_multiple_of(ROOM));
        text.push_str(&self.text[..start]);
        text.extend(new.chars().map(|stand_in| self.letter(stand_in)));
        text.push_str(&self.text[end..]);
        self.text.zeroize();
        self.text = text;
        self.dots = self.text.chars().map(|_| DOT).collect();
    }

    fn wipe(&mut self) {
        self.text.zeroize();
        self.arriving.zeroize();
        self.dots.clear();
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// Takes the keys that write letters out of the events of this frame, and those of undo: the history
/// has only dots. The letters themselves come in events of their own.
fn clean_keys(ui: &Ui, id: Id) {
    // While the menu is open, Space chooses in it.
    let menu = text_menu::is_open(ui, id);
    let writes = |key: Key| writes(key) && !(menu && key == Key::Space);
    let keep = |event: &mut Event| {
        let Event::Key {
            key,
            pressed,
            modifiers,
            ..
        } = event
        else {
            return true;
        };
        let shortcut = modifiers.command || modifiers.ctrl;
        if writes(*key) && !(shortcut && *pressed) {
            return false;
        }
        if modifiers.command && matches!(key, Key::Z | Key::Y) {
            return false;
        }
        if modifiers.ctrl && *key == Key::W {
            // Deletes a word, and U deletes up to the start.
            *key = Key::U;
        }
        let by_word = matches!(
            key,
            Key::Backspace | Key::Delete | Key::ArrowLeft | Key::ArrowRight
        );
        if by_word && modifiers.alt {
            modifiers.alt = false;
            *modifiers |= Modifiers::MAC_CMD | Modifiers::COMMAND;
        }
        true
    };
    ui.input_mut(|input| {
        input.events.retain_mut(keep);
        input.raw.events.retain_mut(keep);
        // Space stays there. Else a held Space counts as pressed again, and presses what has the
        // focus next.
        input
            .keys_down
            .retain(|key| *key == Key::Space || !writes(*key));
    });
}

/// Whether the key writes a letter, a digit or a sign.
fn writes(key: Key) -> bool {
    // The names of letters and digits are the only ones with one character.
    key.name().len() == 1
        || matches!(
            key,
            Key::Space
                | Key::Colon
                | Key::Comma
                | Key::Backslash
                | Key::Slash
                | Key::Pipe
                | Key::Questionmark
                | Key::Exclamationmark
                | Key::OpenBracket
                | Key::CloseBracket
                | Key::OpenCurlyBracket
                | Key::CloseCurlyBracket
                | Key::Backtick
                | Key::Minus
                | Key::Period
                | Key::Plus
                | Key::Equals
                | Key::Semicolon
                | Key::Quote
        )
}

fn brings_text(event: &Event) -> bool {
    matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(_))
}

/// Calls `f` with every text in `event` that would go into the field `id`.
fn each_text(event: &mut Event, id: Id, focused: bool, mut f: impl FnMut(&mut String)) {
    match event {
        Event::Text(text)
        | Event::Paste(text)
        | Event::Ime(ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text))
            if focused =>
        {
            f(text);
        }
        // VoiceOver and other helpers put a text in without the focus.
        Event::AccessKitActionRequest(request) if request.target_node == id.accesskit_id() => {
            if let Some(ActionData::Value(value)) = &mut request.data {
                let mut text = String::from(std::mem::take(value));
                f(&mut text);
                *value = text.into_boxed_str();
            }
        }
        _ => {}
    }
}

/// What egui edits: it reads dots and changes the letters behind them.
impl TextBuffer for Hidden {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        &self.dots
    }

    fn insert_text(&mut self, text: &str, at: CharIndex) -> usize {
        self.change(at.0..at.0, text);
        text.chars().count()
    }

    fn delete_char_range(&mut self, range: Range<CharIndex>) {
        self.change(range.start.0..range.end.0, "");
    }

    /// Only undo calls this, with dots.
    fn replace_with(&mut self, _: &str) {}

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Self>()
    }
}
