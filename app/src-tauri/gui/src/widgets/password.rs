//! A field for a password, made so that the typed text stays in one place.
//!
//! egui keeps what a text field holds: the undo history, a copy of the text before each frame, the
//! laid out text, the tree for VoiceOver. So egui never gets the password. The field edits a row of
//! dots, and [`Secret`] makes the same change to the real text. The keys and the clipboard bring
//! letters in events. Before the field reads the events, each letter goes to [`Secret`] and a
//! stand-in takes its place, a character without a meaning that says which letter it was.
//!
//! What cannot be reached from here, because macOS, winit and eframe own it: the key events and the
//! text of an input method before egui gets them, and the clipboard. Those copies are given back to
//! the system without being overwritten.

use std::fmt;
use std::ops::Range;

use egui::accesskit::ActionData;
use egui::text::CharIndex;
use egui::{Event, Id, ImeEvent, Response, TextBuffer, Ui};
use notedown_app_core::login::Password;
use zeroize::Zeroize;

use super::field::Look;
use crate::metrics;

/// The text of a password field. It is not in `Debug`, and it is overwritten when it changes, when
/// it is taken and when it goes away.
#[derive(Default)]
pub struct Secret(Hidden);

impl Secret {
    pub fn is_empty(&self) -> bool {
        self.0.text.is_empty()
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
/// Line breaks do not go in, a password that is pasted often ends with one.
pub fn password_field(ui: &mut Ui, name: &str, secret: &mut Secret) -> Response {
    let look = Look {
        name,
        hint: "",
        icon: None,
        width: metrics::FIELD_W,
        longest: usize::MAX,
        secret: true,
    };
    let id = look.id(ui);
    let hidden = &mut secret.0;
    hidden.take_letters(ui, id);
    let (output, response) = look.show(ui, hidden);
    hidden.arriving.zeroize();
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
    fn take_letters(&mut self, ui: &Ui, id: Id) {
        let focused = ui.memory(|memory| memory.has_focus(id));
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
