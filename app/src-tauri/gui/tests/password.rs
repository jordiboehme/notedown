//! Where a typed password ends up: nowhere but in the field.
//!
//! An allocator of our own looks at every piece of memory that is given back while a password is
//! typed, pasted, changed, taken and dropped. Overwritten memory does not have it any more.

use std::alloc::{GlobalAlloc, Layout, System};
use std::backtrace::Backtrace;
use std::cell::{Cell, RefCell};

use egui::accesskit::{Action, ActionData, ActionRequest, TreeId};
use egui::{Event, FullOutput, ImeEvent, Key, Modifiers, OutputCommand, RawInput, TextEdit};
use notedown_gui::theme;
use notedown_gui::widgets::{Secret, password_field, text_field};

/// The password starts with these letters, and no other text in here has them. Typed letter by
/// letter, all of them are there after four keys.
const START: &str = "z9Q#";
const PASSWORD: &str = "z9Q#müde Katze";

struct Watch;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    /// What was given back with the password in it, and where.
    static FOUND: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Where the start of the password is in `memory`, and in which form.
fn find_start(memory: &[u8]) -> Option<(usize, &'static str)> {
    let letters: Vec<u8> = START
        .chars()
        .flat_map(|c| (c as u32).to_le_bytes())
        .collect();
    let place = |part: &[u8]| memory.windows(part.len()).position(|window| window == part);
    let text = place(START.as_bytes()).map(|place| (place, "text"));
    text.or_else(|| place(&letters).map(|place| (place, "row of characters")))
}

/// Tells about a find as much as a failure on another machine needs. The bytes are those around
/// the start of the test password: a copy goes on with the rest of it. The hash tables of egui have
/// random keys, and about once in a million runs four bytes of them are the start by chance.
fn describe(memory: &[u8], layout: Layout, place: usize, form: &str) -> String {
    let around = &memory[place.saturating_sub(32)..memory.len().min(place + 64)];
    format!(
        "{form} at byte {place} of {layout:?}, the bytes from {}: {around:02x?}\n{}",
        place.saturating_sub(32),
        Backtrace::force_capture(),
    )
}

/// Runs `part` in a thread of its own. Old bytes of the stack come into the heap in the unused parts
/// of the enums that egui stores, and the tests leave the password on their stack when they compare
/// or copy it. A new thread has an empty stack and empty registers. So whatever gives something to
/// egui or takes something from it runs in here.
fn fresh<T: Send>(part: impl FnOnce() -> T + Send) -> T {
    let done = std::thread::scope(|scope| scope.spawn(part).join());
    done.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Runs `part` in a thread of its own and tells what it gave back with the password in it.
/// `prepare` runs before it in the same thread and is not watched.
fn watched<P, T: Send>(
    prepare: impl FnOnce() -> P + Send,
    part: impl FnOnce(P) -> T + Send,
) -> (T, Vec<String>) {
    fresh(|| {
        let prepared = prepare();
        WATCHING.set(true);
        let done = part(prepared);
        WATCHING.set(false);
        (done, FOUND.take())
    })
}

#[track_caller]
fn nothing_found(found: &[String], what: &str) {
    assert!(found.is_empty(), "{what}:\n{}", found.join("\n"));
}

// SAFETY: everything goes to the allocator of the system. The memory is only read before it is
// given back, while it still belongs to us.
unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // Zeroed, so that every byte can be read later.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        if WATCHING.try_with(|watching| watching.replace(false)) == Ok(true) {
            let bytes = unsafe { std::slice::from_raw_parts(memory, layout.size()) };
            if let Some((place, form)) = find_start(bytes) {
                // A panic holds the lock of the backtraces while it prints its own.
                let found = if std::thread::panicking() {
                    form.to_owned()
                } else {
                    describe(bytes, layout, place, form)
                };
                let _ = FOUND.try_with(|all| all.borrow_mut().push(found));
            }
            WATCHING.with(|watching| watching.set(true));
        }
        unsafe { System.dealloc(memory, layout) }
    }
}

#[global_allocator]
static WATCH: Watch = Watch;

/// Leaves the password on the stack, as a comparison or a copy in a test can do.
#[inline(never)]
fn dirty_stack() {
    let mut old = [[0; 16]; 16 * 1024];
    for part in &mut old {
        part[..PASSWORD.len()].copy_from_slice(PASSWORD.as_bytes());
    }
    std::hint::black_box(&mut old);
}

struct Window {
    ctx: egui::Context,
    secret: Secret,
    email: String,
    id: egui::Id,
}

impl Window {
    fn new() -> Self {
        fresh(|| {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            let mut window = Self {
                ctx,
                secret: Secret::default(),
                email: String::new(),
                id: egui::Id::NULL,
            };
            window.frame(vec![]);
            window.frame(vec![]);
            window
                .ctx
                .memory_mut(|memory| memory.request_focus(window.id));
            window.frame(vec![]);
            window
        })
    }

    /// One frame with these events, watched. Checks everything egui gives out and keeps.
    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let input = || {
            let empty = RawInput::default();
            // A copy, because the unused parts of `events` come from the stack of the test.
            RawInput {
                events: events.clone(),
                ..empty
            }
        };
        let (mut output, found) = watched(input, |input| {
            self.ctx.run_ui(input, |ui| {
                text_field(ui, "E-mail", &mut self.email);
                self.id = password_field(ui, "Password", &mut self.secret).id;
            })
        });
        // Nobody draws here. This comes before the checks: egui panics when it is dropped with
        // something in it, and a second panic ends the program with all its tests.
        output.textures_delta.clear();
        nothing_found(&found, &format!("given back in the frame with {events:?}"));
        fresh(|| self.nothing_kept(&output));
        output
    }

    fn nothing_kept(&self, output: &FullOutput) {
        let state = TextEdit::load_state(&self.ctx, self.id);
        let kept = state.map(|state| {
            let now = (state.cursor.char_range().unwrap_or_default(), String::new());
            let mut history = state.undoer();
            history.undo(&now).cloned()
        });
        let given = &output.platform_output;
        let seen = format!(
            "{:?} {:?} {:?} {:?} {kept:?} {:?}",
            given.commands,
            given.events,
            given.accesskit_update,
            self.ctx.input(Clone::clone),
            self.secret,
        );
        assert_eq!(find_start(seen.as_bytes()), None, "{seen}");
    }

    fn text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.to_owned())]);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    /// Takes the password, which is watched too, and gives it as text.
    fn take(&mut self) -> String {
        let (password, found) = watched(|| (), |()| self.secret.take());
        nothing_found(&found, "given back when it was taken");
        assert!(self.secret.is_empty());
        password.one_line().unwrap_or_default().to_owned()
    }
}

#[test]
fn the_watch_finds_what_was_not_overwritten() {
    let ((), found) = watched(
        || (PASSWORD.to_owned(), PASSWORD.chars().collect::<Vec<char>>()),
        drop,
    );
    assert!(found.len() >= 2, "{found:?}");
}

#[test]
fn a_typed_password_leaves_no_copy_behind() {
    let mut window = Window::new();
    for letter in PASSWORD.chars() {
        window.text(&letter.to_string());
    }
    // Some frames later nothing is there either.
    window.frame(vec![]);
    assert_eq!(window.take(), PASSWORD);
    assert!(window.email.is_empty());
}

#[test]
fn all_ways_into_the_field_are_closed() {
    let ways = [
        Event::Paste(format!("{PASSWORD}\r\n")),
        Event::Ime(ImeEvent::Commit(PASSWORD.to_owned())),
        Event::Text(PASSWORD.to_owned()),
    ];
    for way in ways {
        dirty_stack();
        let mut window = Window::new();
        dirty_stack();
        window.frame(vec![way.clone()]);
        dirty_stack();
        window.frame(vec![]);
        assert_eq!(window.take(), PASSWORD, "{way:?}");
    }

    dirty_stack();
    let mut window = Window::new();
    fresh(|| {
        window.ctx.memory_mut(|memory| memory.stop_text_input());
    });
    window.frame(vec![]);
    window.frame(vec![Event::AccessKitActionRequest(ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: window.id.accesskit_id(),
        data: Some(ActionData::Value(PASSWORD.into())),
    })]);
    window.frame(vec![]);
    assert_eq!(window.take(), PASSWORD, "VoiceOver");
}

#[test]
fn an_input_method_can_change_its_mind() {
    let mut window = Window::new();
    window.text(START);
    for text in ["´", "é"] {
        window.frame(vec![Event::Ime(ImeEvent::Preedit {
            text: text.to_owned(),
            active_range_chars: None,
        })]);
    }
    window.frame(vec![Event::Ime(ImeEvent::Commit("è".to_owned()))]);
    assert_eq!(window.take(), format!("{START}è"));
}

#[test]
fn the_text_can_be_changed_like_any_other() {
    let mut window = Window::new();
    // Letters and keys in one frame keep their order.
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    window.frame(vec![
        Event::Text("z9".to_owned()),
        Event::Text("X".to_owned()),
        key(Key::Backspace),
        Event::Text("Q#ü".to_owned()),
        key(Key::ArrowLeft),
        Event::Text("日".to_owned()),
    ]);
    window.key(Key::Home, Modifiers::NONE);
    window.key(Key::ArrowRight, Modifiers::SHIFT);
    window.text("Z");
    assert_eq!(window.take(), "Z9Q#日ü");
    window.text("new");
    assert_eq!(window.take(), "new");
}

#[test]
fn nothing_can_be_copied_and_undo_brings_nothing_back() {
    let mut window = Window::new();
    window.text(PASSWORD);
    window.key(Key::A, Modifiers::COMMAND);
    for event in [Event::Copy, Event::Cut] {
        let output = window.frame(vec![event]);
        let commands = &output.platform_output.commands;
        let copies = commands
            .iter()
            .any(|command| matches!(command, OutputCommand::CopyText(_)));
        assert!(!copies);
    }
    assert!(window.secret.is_empty(), "Cut deletes");
    window.key(Key::Z, Modifiers::COMMAND);
    assert!(window.secret.is_empty());
    window.text(PASSWORD);
    window.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(window.take(), PASSWORD);
}

#[test]
fn a_field_that_goes_away_or_is_emptied_is_overwritten() {
    for empty in [Secret::clear, |secret: &mut Secret| {
        *secret = Secret::default()
    }] {
        let mut window = Window::new();
        window.text(PASSWORD);
        let ((), found) = watched(|| (), |()| empty(&mut window.secret));
        nothing_found(&found, "given back when it was emptied");
        assert!(window.secret.is_empty());
    }
}

#[test]
fn the_accessibility_tree_has_only_dots() {
    let mut window = Window::new();
    window.text(PASSWORD);
    let output = window.frame(vec![]);
    let update = output.platform_output.accesskit_update.unwrap();
    let id = window.id.accesskit_id();
    let (_, node) = update.nodes.iter().find(|(node, _)| *node == id).unwrap();
    assert_eq!(node.role(), egui::accesskit::Role::PasswordInput);
    assert_eq!(node.label(), Some("Password"));
    let dots = "\u{2022}".repeat(PASSWORD.chars().count());
    assert_eq!(node.value(), Some(dots.as_str()));
}

fn real_key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    }
}

#[test]
fn the_keys_of_the_letters_are_kept_nowhere() {
    let mut window = Window::new();
    // As winit sends them: the key, its letter, and the key again when it goes up.
    for (key, letter, modifiers) in [
        (Key::Q, "Q", Modifiers::SHIFT),
        (Key::Num9, "9", Modifiers::NONE),
        (Key::Minus, "-", Modifiers::NONE),
        // Option and a letter write a sign, @ on a German keyboard.
        (Key::L, "@", Modifiers::ALT),
    ] {
        window.frame(vec![
            real_key(key, true, modifiers),
            Event::Text(letter.to_owned()),
        ]);
        window.ctx.input(|input| {
            assert!(input.events.is_empty(), "{:?}", input.events);
            assert!(input.raw.events.is_empty(), "{:?}", input.raw.events);
            assert!(!input.keys_down.contains(&key), "{key:?}");
        });
        window.frame(vec![real_key(key, false, modifiers)]);
        window
            .ctx
            .input(|input| assert!(input.raw.events.is_empty(), "{:?}", input.raw.events));
    }
    // Keys that write nothing still arrive.
    window.frame(vec![real_key(Key::Escape, true, Modifiers::NONE)]);
    window
        .ctx
        .input(|input| assert!(input.key_pressed(Key::Escape)));
    assert_eq!(window.take(), "Q9-@");
}

#[test]
fn option_deletes_all_and_shows_no_word() {
    for (key, left) in [(Key::Backspace, " Katze"), (Key::Delete, "müde")] {
        let mut window = Window::new();
        window.text("müde Katze");
        for _ in 0..6 {
            window.key(Key::ArrowLeft, Modifiers::NONE);
        }
        window.key(key, Modifiers::ALT);
        assert_eq!(window.take(), left, "{key:?}");
    }
    let mut window = Window::new();
    window.text("müde Katze");
    window.key(Key::ArrowLeft, Modifiers::ALT);
    window.text("x");
    assert_eq!(window.take(), "xmüde Katze");
}

#[test]
fn undo_moves_no_cursor() {
    for (key, modifiers) in [
        (Key::Z, Modifiers::COMMAND),
        (Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
        (Key::Y, Modifiers::COMMAND),
    ] {
        let mut window = Window::new();
        window.text("abc");
        window.frame(vec![
            Event::Text("d".to_owned()),
            real_key(key, true, modifiers),
            Event::Text("e".to_owned()),
        ]);
        assert_eq!(window.take(), "abcde", "{key:?}");
    }
}

#[test]
fn a_field_that_takes_the_focus_later_gets_no_stand_ins() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let (mut secret, mut email) = (Secret::default(), String::new());
    for (frame, events) in [vec![], vec![], vec![], vec![Event::Text("q".to_owned())]]
        .into_iter()
        .enumerate()
    {
        let input = RawInput {
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let password = password_field(ui, "Password", &mut secret);
            if frame == 1 {
                password.request_focus();
            }
            let id = ui.scope_id().with(("control", "E-mail"));
            if frame == 3 {
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            let email = text_field(ui, "E-mail", &mut email);
            assert_eq!(email.id, id);
        });
        output.textures_delta.clear();
    }
    assert_eq!(email, "");
    assert_eq!(secret.take().one_line().unwrap(), "q");
}
