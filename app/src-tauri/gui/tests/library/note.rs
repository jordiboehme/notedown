//! The open note: its two sides, the zoom, the large view and the menu of a page.

use std::ops::RangeInclusive;
use std::sync::Arc;

use egui::{ColorImage, MouseWheelUnit};
use facts::window::{note_view, pending};
use notedown_app_core::notes::NotesChanged;
use notedown_app_core::page_image::{PageAction, SAVE_OPEN};
use notedown_app_core::review::{BlockView, NoteView, PageState};
use notedown_app_model::file_command::FileCommand;
use notedown_app_model::page_images::Pixels;
use notedown_app_model::pdfs::SAVES;
use notedown_app_model::place::{Block, Change};
use notedown_gui::library::PageDo;

use super::*;

pub(super) const PLAN: &str = "NOTE/Note/Home/Garden plan.note";
const CUT: &str = "The connection to the server was cut.";
pub(super) const PAGES: &str = "Pages";
pub(super) const TEXT: &str = "Text of the note";
const DIVIDER: &str = "Divider between pages and text";

pub(super) const WORDS: [&str; 4] = [
    "Two raised beds. Tomatoes, beans and basil on the south side, lettuce where the wall gives shade in the afternoon.",
    "Order seeds before the fair on Sunday.",
    "Water early. The rain barrel is enough for ten days without rain.",
    "Ask Kim for the long ladder.",
];

/// A note with `count` pages, and their text.
pub(super) fn pages(count: usize) -> NoteView {
    let texts: Vec<_> = (0..count).map(|page| WORDS[page % WORDS.len()]).collect();
    note_view(PLAN, &texts)
}

/// The same with so much text that it scrolls.
pub(super) fn long(count: usize) -> NoteView {
    let mut view = pages(count);
    for page in &mut view.pages {
        let more: Vec<_> = (0..6)
            .map(|at| BlockView {
                id: format!("more {at}"),
                text: format!("{at}. {}", WORDS[2]),
            })
            .collect();
        page.blocks.extend(more);
    }
    view
}

/// The garden with a note that has these pages, not opened yet.
pub(super) fn garden_with(view: Result<NoteView, &str>) -> Model {
    let mut model = garden();
    let view = view.map_err(str::to_owned);
    model.views.insert(PLAN.to_owned(), view);
    model
}

pub(super) fn noted(view: NoteView) -> Model {
    let mut model = garden_with(Ok(view));
    model.click("Garden plan.note");
    model
}

/// White paper with a few lines like handwriting. They are drawn, nobody wrote them.
pub(super) fn strokes(page: usize, [width, height]: [u32; 2]) -> Pixels {
    let mut grey = vec![255_u8; (width * height) as usize];
    let (wide, high) = (width as f32, height as f32);
    let mut dot = |x: f32, y: f32, radius: f32| {
        let range = |at: f32, most: u32| {
            let from = (at - radius).max(0.0) as u32;
            from..((at + radius).ceil().max(0.0) as u32 + 1).min(most)
        };
        for row in range(y, height) {
            for column in range(x, width) {
                let far = (column as f32 - x).hypot(row as f32 - y) - radius;
                let ink = ((far + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                let pixel = &mut grey[(row * width + column) as usize];
                *pixel = (*pixel).min(ink);
            }
        }
    };
    let pen = (wide * 0.002).max(0.6);
    for line in 0..9 {
        let y = high * (0.1 + 0.085 * line as f32);
        let end = 0.35 + 0.1 * ((line * 3 + page * 2) % 6) as f32;
        let steps = (wide * end) as usize;
        for step in 0..steps * 2 {
            let x = step as f32 / wide / 2.0;
            // Loops with a gap after each word.
            let word = (x * 9.0 + (line + page) as f32 * 0.37).fract();
            if word > 0.84 {
                continue;
            }
            let turn = x * 260.0 + (line * page) as f32;
            let up = turn.sin() * (0.6 + 0.4 * (x * 41.0 + line as f32).cos());
            dot(
                wide * (0.09 + x) + turn.cos() * wide * 0.004,
                y + up * high * 0.011,
                pen,
            );
        }
    }
    let size = [width, height].map(|side| side as usize);
    Arc::new(ColorImage::from_gray(size, &grey))
}

impl App {
    /// The clock runs, so that what waits for a rest comes.
    pub(super) fn noted(size: Vec2, model: Model) -> Self {
        let mut app = Self::with_frames_of(0.05, Theme::Light, size, model);
        app.state.borrow_mut().ticks_ms = 50;
        app.window.run();
        app
    }

    /// Until no diagram is drawn any more. The clock stands still, because how many frames it takes is up
    /// to the machine.
    pub(super) fn settle(&mut self) {
        let start = std::time::Instant::now();
        let ticks = std::mem::take(&mut self.state.borrow_mut().ticks_ms);
        self.window.run_steps(2);
        while self.state.borrow().ui.draws_a_diagram() {
            assert!(start.elapsed().as_secs() < 60, "a diagram does not end");
            std::thread::sleep(std::time::Duration::from_millis(3));
            self.window.step();
        }
        self.window.run();
        self.state.borrow_mut().ticks_ms = ticks;
    }

    fn page<'a>(&'a self, name: &'a str) -> Option<Node<'a>> {
        self.window
            .query_by_role_and_label(Role::ListBoxOption, name)
    }

    fn page_at(&self, name: &str) -> Rect {
        self.page(name).expect("the page").rect()
    }

    pub(super) fn side(&self, name: &str) -> Rect {
        self.window
            .get_by(|node| {
                let is_side = [Role::ListBox, Role::ScrollView].contains(&node.role());
                is_side && node.label().as_deref() == Some(name)
            })
            .rect()
    }

    pub(super) fn wheel(&mut self, at: Pos2, by: Vec2, modifiers: Modifiers) {
        self.window.event(Event::PointerMoved(at));
        self.window.event_modifiers(
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: by,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers,
            },
            modifiers,
        );
        self.window.run_steps(30);
    }

    pub(super) fn pinch(&mut self, at: Pos2, factor: f32) {
        self.window.event(Event::PointerMoved(at));
        self.window.event(Event::Zoom(factor));
        self.window.run();
    }

    /// The focus goes to the pages.
    fn focus_pages(&mut self) {
        self.change(|state| {
            state.model.act(|library| library.enter());
        });
        assert_eq!(self.focused(), PAGES);
    }

    fn is_on(&self, button: &str) -> bool {
        !self.node(Role::Button, button).is_disabled()
    }

    /// What was asked for the note, without the pages.
    fn reads(&self) -> Vec<String> {
        let log = std::mem::take(&mut self.state.borrow_mut().log);
        let is_read = |line: &String| line.starts_with("open ") || line.starts_with("close ");
        log.into_iter().filter(is_read).collect()
    }

    pub(super) fn changed(&mut self, view: Result<NoteView, &str>) {
        let view = view.map_err(str::to_owned);
        self.change(|state| {
            state.model.views.insert(PLAN.to_owned(), view);
            let paths = vec![PLAN.to_owned()];
            state
                .model
                .act(|library| library.notes_changed(&NotesChanged { paths }));
        });
    }

    pub(super) fn asked(&self) -> Vec<Action> {
        std::mem::take(&mut self.state.borrow_mut().asked)
    }

    /// The pictures on the graphics card, with their size.
    fn textures(&self) -> Vec<[usize; 2]> {
        let textures = self.window.ctx.tex_manager();
        let textures = textures.read();
        let pages = textures.allocated().filter(|(_, meta)| meta.name == "page");
        pages.map(|(_, meta)| meta.resolution).collect()
    }
}

/// The part of the window that a page fills, over its height.
pub(super) fn close_to(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.5
}

// What stands in the note

#[test]
fn a_note_shows_its_pages_and_their_text() {
    let mut view = pages(5);
    view.pages[1].state = PageState::Truncated;
    view.pages[2].blocks.clear();
    view.pages[3].state = PageState::Pending;
    view.pages[3].blocks.clear();
    view.pages[4].state = PageState::Failed;
    view.pages[4].blocks.clear();
    let mut app = App::noted(WIDE, noted(view));
    let page = app.page_at("Page 1 of 5");
    let (left, right) = (app.side(PAGES), app.side(TEXT));
    assert!(left.contains_rect(page.with_max_y(left.bottom())));
    assert!(left.right() <= right.left());
    assert!(close_to(page.width() / page.height(), 0.75), "{page}");
    for text in [
        WORDS[0],
        WORDS[1],
        "Page 1",
        "The text of this page was cut short.",
    ] {
        assert!(app.has(text), "{text}");
    }
    assert!(app.has("Page 1 of 5"), "at the foot");
    // The end of both. The text is so short that it does not scroll.
    app.wheel(left.center(), vec2(0.0, -9_000.0), Modifiers::NONE);
    for text in [
        "No text on this page.",
        "Waiting for the OCR.",
        "Notedown could not read this page.",
        "Page 5 of 5",
    ] {
        assert!(app.has(text), "{text}");
    }
    assert!(name_clashes(&app.window.ctx).is_empty());
}

#[test]
fn what_stands_in_place_of_a_note() {
    let slow = || {
        let mut model = garden();
        model.holding_note = true;
        model.click("Garden plan.note");
        model
    };
    let app = App::noted(WIDE, slow());
    assert!(app.has("Opening the note..."));
    let without = |app: &App| {
        for name in ["Zoom In", "Zoom Out", "Fit Width"] {
            let button = app.window.query_by_role_and_label(Role::Button, name);
            assert!(button.is_none(), "{name}");
        }
        assert!(app.page("Page 1 of 1").is_none());
    };
    without(&app);
    let app = App::noted(WIDE, noted(pages(0)));
    assert!(app.has("This note has no pages."));
    without(&app);

    let mut model = garden_with(Err(CUT));
    model.click("Garden plan.note");
    let mut app = App::noted(WIDE, model);
    assert!(app.has(CUT));
    without(&app);
    // VoiceOver reads it out by itself.
    let mut nodes = app.nodes().map(|(_, node)| node);
    assert!(nodes.any(|node| node.live().is_some() && node.value() == Some(CUT)));
    drop(nodes);
    app.reads();
    app.state.borrow_mut().model.views.clear();
    app.press("Try Again");
    assert_eq!(app.reads(), [format!("open {PLAN}")]);
    assert!(app.page("Page 1 of 2").is_some());
}

/// A click for one button must not meet another one.
#[test]
fn the_buttons_keep_their_place_while_the_note_opens() {
    for wide in [WIDE.x, 1_300.0, 1_400.0, metrics::LIBRARY_MIN.x] {
        let mut model = garden_with(Ok(pages(2)));
        model.holding_note = true;
        model.click("Garden plan.note");
        let mut app = App::noted(vec2(wide, WIDE.y), model);
        assert!(app.has("Opening the note..."));
        let places = |app: &App| {
            ["Save Markdown...", "More", "Info", "Close"].map(|name| {
                let button = app.window.query_by_role_and_label(Role::Button, name);
                button.map(|button| button.rect())
            })
        };
        let before = places(&app);
        app.change(|state| state.model.reads(Ok(pages(2))));
        app.window.run_steps(4);
        assert!(app.has("Page 1 of 2"));
        assert_eq!(places(&app), before, "{wide}");
    }
}

/// Try Again must not move what is beside it.
#[test]
fn the_buttons_keep_their_place_when_a_note_fails() {
    for wide in [WIDE.x, 1_300.0, 1_400.0, metrics::LIBRARY_MIN.x] {
        let mut model = garden_with(Err(CUT));
        model.holding_note = true;
        model.click("Garden plan.note");
        let mut app = App::noted(vec2(wide, WIDE.y), model);
        let places = |app: &App| {
            ["Save Markdown...", "More", "Info", "Close"].map(|name| {
                let button = app.window.query_by_role_and_label(Role::Button, name);
                button.map(|button| button.rect())
            })
        };
        let before = places(&app);
        app.change(|state| state.model.reads(Err(CUT)));
        app.window.run_steps(4);
        assert!(app.has(CUT));
        assert_eq!(places(&app), before, "{wide}");
        app.press("Try Again");
        assert!(app.has("Opening the note..."));
        assert_eq!(places(&app), before, "{wide}");
    }
}

/// Where all has its room only the PDF is in the menu, and there is nothing to make it of.
#[test]
fn a_note_without_pages_has_no_zoom_and_no_pdf() {
    let mut app = App::noted(vec2(1_400.0, WIDE.y), noted(pages(0)));
    let has = |name| {
        let button = app.window.query_by_role_and_label(Role::Button, name);
        button.is_some()
    };
    assert_eq!(
        ["Save Markdown...", "Info", "More", "Zoom In"].map(has),
        [true, true, true, false]
    );
    app.press("More");
    assert_eq!(app.menu(), ["(Save as PDF...)"]);
    let node = app.node(Role::MenuItem, "Save as PDF...");
    assert_eq!(node.description(), Some("This note has no pages."));
}

/// Beside a text of before a page is not asked for, so the button reads the note.
#[test]
fn a_failed_page_beside_an_old_text_reads_the_note_again() {
    for is_large in [false, true] {
        let mut model = garden_with(Ok(pages(1)));
        model.page = |_| Some(Err(CUT));
        model.click("Garden plan.note");
        let mut app = App::noted(WIDE, model);
        if is_large {
            app.focus_pages();
            app.key(Key::Enter);
            assert!(in_large(&app));
        }
        app.changed(Err(CUT));
        app.reads();
        app.press("Try Again");
        assert_eq!(app.reads(), [format!("open {PLAN}")], "large: {is_large}");
    }
}

#[test]
fn a_line_above_the_pages_says_what_is_not_there_yet() {
    let mut app = App::noted(WIDE, noted(pending(pages(2))));
    assert!(app.has("Notedown is still reading this note."));
    app.change(|state| {
        state.status = status(|status| facts::paused(status, "OCR paused until 14:32"))
    });
    // The foot of the sidebar says it too.
    let is_paused = |app: &App| {
        let mut places = app.painted("OCR paused until 14:32").into_iter();
        places.any(|at| at.left() > metrics::SIDEBAR_W + metrics::LIST_W)
    };
    assert!(is_paused(&app));
    assert!(!app.has("Notedown is still reading this note."));
    let page = app.page_at("Page 1 of 2");
    app.changed(Err(CUT));
    let stale = format!("This view is not up to date. {CUT}");
    assert!(app.has(&stale));
    // VoiceOver reads it out by itself.
    let is_told = |app: &App| {
        let mut nodes = app.nodes().map(|(_, node)| node);
        nodes.any(|node| node.live().is_some() && node.value() == Some(&*stale))
    };
    assert!(is_told(&app));
    assert_eq!(app.page_at("Page 1 of 2"), page);
    app.changed(Ok(pages(2)));
    assert!(!app.has(&stale) && !is_paused(&app) && !is_told(&app));
}

/// No page is asked for beside a text that can be of another file, so nothing is drawn.
#[test]
fn a_page_that_is_not_on_its_way_says_nothing() {
    let mut app = App::noted(WIDE, noted(pages(20)));
    app.changed(Err("This note is not there anymore."));
    app.focus_pages();
    app.key(Key::End);
    let last = app.node(Role::ListBoxOption, "Page 20 of 20");
    assert_eq!(last.description(), None);
    assert!(!app.has("Drawing the page..."));
    app.key(Key::Enter);
    assert!(in_large(&app));
    assert!(!app.has("Drawing the page..."));
    // It is there again.
    app.key(Key::Escape);
    app.state.borrow_mut().model.page = |_| None;
    app.changed(Ok(pages(20)));
    assert!(app.has("Drawing the page..."));
}

/// Another version of the file, with the same text: nothing else asks for a frame.
#[test]
fn a_page_says_by_itself_that_it_is_drawn() {
    let mut app = App::noted(WIDE, noted(pages(20)));
    app.window.run_steps(40);
    {
        let state = &mut *app.state.borrow_mut();
        state.is_slow = true;
        let model = &mut state.model;
        let view = NoteView {
            md5: Some("m2".to_owned()),
            ..pages(20)
        };
        model.views.insert(PLAN.to_owned(), Ok(view));
        let paths = vec![PLAN.to_owned()];
        model.act(|library| library.notes_changed(&NotesChanged { paths }));
    }
    app.window.step();
    let output = &app.window.output().viewport_output[&egui::ViewportId::ROOT];
    assert!(output.repaint_delay.is_zero());
    app.window.step();
    assert!(app.has("Drawing the page..."));
}

/// The text of the page is the same, but the line below it is new.
#[test]
fn a_line_below_a_text_has_its_room() {
    let mut app = App::noted(WIDE, noted(pages(3)));
    let next = |app: &App| {
        let names = app.painted("Page 2").into_iter();
        let mut names = names.filter(|at| at.left() >= app.side(TEXT).left());
        names.next().unwrap().top()
    };
    let before = next(&app);
    let mut view = pages(3);
    view.pages[0].state = PageState::Truncated;
    app.changed(Ok(view));
    app.window.run();
    let line = app.painted("The text of this page was cut short.")[0];
    assert!(line.bottom() < next(&app) && next(&app) > before);
}

#[test]
fn a_page_that_waits_and_one_that_failed() {
    let mut model = noted(note_view(PLAN, &["a", "b", "c"]));
    model.page = |page| match page {
        0 => None,
        1 => Some(Err(CUT)),
        _ => Some(Ok(())),
    };
    model.page_size = |_| [1872, 700];
    // As it opens, before anything came.
    let mut view = note_view(PLAN, &["a", "b", "c"]);
    for page in &mut view.pages {
        page.landscape = true;
    }
    model.views.insert(PLAN.to_owned(), Ok(view));
    model.act(|library| library.open_note(PLAN, None));
    let mut app = App::noted(WIDE, model);
    assert!(app.has("Drawing the page..."));
    let failed = app.painted(CUT);
    assert!(app.page_at("Page 2 of 3").contains_rect(failed[0]));
    let value = |app: &App, page: &str| {
        let node = app.node(Role::ListBoxOption, page);
        node.description().map(str::to_owned)
    };
    assert_eq!(
        value(&app, "Page 1 of 3").as_deref(),
        Some("Drawing the page...")
    );
    assert_eq!(value(&app, "Page 2 of 3").as_deref(), Some(CUT));
    // Only a page with its picture has a menu, also for VoiceOver.
    let has_menu = |page: usize| {
        let name = format!("Page {page} of 3");
        let node = app.node(Role::ListBoxOption, &name);
        node.supports_action(NodeAction::ShowContextMenu)
    };
    assert_eq!([1, 2, 3].map(has_menu), [false, false, true]);
    app.change(|state| state.model.page = |_| Some(Ok(())));
    assert!(app.has(CUT), "it is not tried by itself");
    app.press("Try Again");
    assert!(!app.has(CUT));
    let hint = "Double-click to show the page alone";
    assert_eq!(value(&app, "Page 2 of 3").as_deref(), Some(hint));
}

#[test]
fn the_text_can_be_copied() {
    let mut app = App::noted(WIDE, noted(pages(2)));
    let words = app.painted(WORDS[1])[0];
    app.window.drag_at(words.left_center());
    app.window.run();
    app.window.hover_at(words.right_center() + vec2(20.0, 0.0));
    app.window.run();
    app.window.drop_at(words.right_center() + vec2(20.0, 0.0));
    app.window.step();
    app.window.event(Event::Copy);
    app.window.step();
    let copied = app.window.output().platform_output.commands.iter();
    let copied: Vec<_> = copied
        .filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(copied, [WORDS[1]]);
}

// The head

#[test]
fn the_head_has_its_buttons() {
    let mut app = App::noted(vec2(1400.0, 700.0), noted(pages(3)));
    assert!(!app.is_on("Zoom Out") && !app.is_on("Fit Width"));
    assert!(app.is_on("Zoom In") && app.is_on("Save Markdown..."));
    app.press("Save Markdown...");
    let asked = app.asked();
    assert!(
        matches!(&asked[..], [Action::SaveMarkdown(item)] if item.path == PLAN),
        "{asked:?}"
    );
    app.change(|state| state.model.library.saves(true));
    assert!(!app.is_on("Save Markdown..."));
    app.press("Close");
    assert_eq!(app.note(), None);
    // Without a text there is nothing to save.
    let mut app = App::noted(vec2(1400.0, 700.0), noted(pending(pages(2))));
    assert!(!app.is_on("Save Markdown..."));
    let save = app
        .window
        .get_by_role_and_label(Role::Button, "Save Markdown...");
    let at = save.rect().center();
    let texts = app.texts_after_a_rest_at(at);
    assert!(
        texts.contains(&"This note has no text yet.".to_owned()),
        "{texts:?}"
    );
}

/// The button says it, so the entry of the menu does too.
#[test]
fn an_entry_that_is_off_says_why() {
    let why = "This note has no text yet.";
    let mut app = App::noted(WIDE, noted(pending(pages(2))));
    app.press("More");
    let node = app.node(Role::MenuItem, "Save Markdown...");
    assert!(node.is_disabled() && node.description() == Some(why));
    let entry = app
        .window
        .get_by_role_and_label(Role::MenuItem, "Save Markdown...");
    let at = entry.rect().center();
    assert!(app.texts_after_a_rest_at(at).contains(&why.to_owned()));
    // One that is on has nothing to explain.
    let mut app = App::noted(WIDE, noted(pages(2)));
    app.press("More");
    let node = app.node(Role::MenuItem, "Save Markdown...");
    assert!(!node.is_disabled() && node.description().is_none());
}

#[test]
fn more_says_why_the_text_of_a_note_that_opens_cannot_be_saved() {
    let mut model = garden_with(Err(CUT));
    model.holding_note = true;
    model.click("Garden plan.note");
    let mut app = App::noted(WIDE, model);
    let why = |app: &mut App| {
        app.press("More");
        let node = app.node(Role::MenuItem, "Save Markdown...");
        let why = node.description().map(str::to_owned);
        assert!(node.is_disabled());
        app.key(Key::Escape);
        why
    };
    assert_eq!(why(&mut app).as_deref(), Some("The note is not open yet."));
    app.change(|state| state.model.reads(Err(CUT)));
    let failed = "This note could not be opened.";
    assert_eq!(why(&mut app).as_deref(), Some(failed));
}

#[test]
fn more_saves_a_note_as_a_pdf() {
    // It needs no text.
    let mut app = App::noted(WIDE, noted(pending(pages(2))));
    app.files();
    app.press("More");
    app.choose_entry("Save as PDF...");
    let mut asked = app.asked();
    let Some(Action::SavePdf(place)) = asked.pop() else {
        panic!("{asked:?}");
    };
    assert!(asked.is_empty());
    assert_eq!(place.file_name(), "Garden plan.pdf");
    // The dialog can take long, and another note can come to this path.
    assert_eq!(app.files(), [format!("look up {PLAN}")]);
    app.press("More");
    let node = app.node(Role::MenuItem, "Save as PDF...");
    assert!(node.is_disabled() && node.description() == Some(SAVE_OPEN));
    app.key(Key::Escape);
    // As long as it runs the entry says so, and the other one is as it was.
    let mut save = None;
    app.change(|state| {
        let work = &mut state.office.work;
        save = work.save_pdf(place, "/x/Garden plan.pdf".into()).pop();
    });
    let Some(FileCommand::SavePdf(save)) = save else {
        panic!("{save:?}");
    };
    app.press("More");
    let node = app.node(Role::MenuItem, "Save as PDF...");
    assert!(node.is_disabled() && node.description() == Some(SAVES));
    app.key(Key::Escape);
    app.change(|state| {
        let work = &mut state.office.work;
        let _ = work.pdf_saved(save, Err("There is not enough free space.".to_owned()));
    });
    let said = "\"Garden plan\" was not saved as a PDF. There is not enough free space.";
    assert!(app.has(said));
    app.press("More");
    assert!(!app.node(Role::MenuItem, "Save as PDF...").is_disabled());
}

/// The title keeps 120 points as long as something can go into a menu, and its folder can be read as long
/// as the button to save can go there. A narrower window never has more buttons.
#[test]
fn a_narrow_head_puts_its_buttons_into_a_menu() {
    for unfolded in [false, true] {
        let mut before = 0;
        for wide in (880..1700).step_by(20) {
            let mut app = App::noted(vec2(wide as f32, 700.0), noted(pages(3)));
            if unfolded {
                let button = app
                    .window
                    .query_by_role_and_label(Role::Button, "Show Sidebar");
                if button.is_none() {
                    continue;
                }
                app.press("Show Sidebar");
            }
            let heading = app.window.get_by(|node| {
                node.role() == Role::Heading && node.label().as_deref() == Some("Garden plan")
            });
            let title = heading.rect().width();
            assert!(title >= 76.0, "{wide} {unfolded} {title}");
            let has = |name| {
                let button = app.window.query_by_role_and_label(Role::Button, name);
                button.is_some()
            };
            let (zoom, save) = (has("Zoom In"), has("Save Markdown..."));
            assert!(has("More"), "{wide} {unfolded}");
            assert!(has("Close"), "{wide} {unfolded}");
            assert!(has("Info") || !zoom, "it stays longer");
            let folder = has("Home");
            assert!(folder || !save, "{wide} {unfolded}");
            assert!(folder || wide < 1200, "{wide} {unfolded}");
            // The columns take their room back at these widths.
            let is_step = [metrics::SIDEBAR_FOLDS, metrics::LIST_FOLDS].contains(&(wide as f32));
            let now = [zoom, save, has("Info")].map(usize::from).iter().sum();
            assert!(now >= before || is_step, "{wide} {unfolded}");
            before = now;
        }
    }
    // All has its room.
    let mut app = App::noted(vec2(1400.0, 700.0), noted(pages(3)));
    app.press("More");
    assert_eq!(app.menu(), ["Save as PDF..."]);
    app.key(Key::Escape);
    // Only the button to save is in the menu beside it.
    let mut app = App::noted(vec2(1200.0, 700.0), noted(pages(3)));
    app.press("More");
    assert_eq!(app.menu(), ["Save Markdown...", "Save as PDF..."]);
    app.key(Key::Escape);
    let size = metrics::LIBRARY_MIN;
    let mut app = App::noted(size, noted(pages(3)));
    app.press("Show Sidebar");
    app.press("More");
    let entries = app.menu();
    let zoom = ["Zoom In", "(Zoom Out)", "(Fit Width)"];
    assert_eq!(entries[..3], zoom);
    assert_eq!(entries[3..], ["Save Markdown...", "Save as PDF...", "Info"]);
    let before = app.page_at("Page 1 of 3").width();
    let zoom = app.window.get_by_role_and_label(Role::MenuItem, "Zoom In");
    zoom.click();
    app.window.run();
    let now = app.page_at("Page 1 of 3").width();
    assert!(close_to(now, before * 1.25), "{before} {now}");
    // The last one in the menu.
    app.press("More");
    app.choose_entry("Save Markdown...");
    assert!(matches!(&app.asked()[..], [Action::SaveMarkdown(item)] if item.path == PLAN));
}

/// It can be cut, so it does not keep the button to save away from a wide window.
#[test]
fn a_long_folder_needs_only_a_part_of_the_head() {
    let mut app = App::noted(vec2(1450.0, 700.0), scripts());
    app.click("Müller und Söhne");
    assert!(app.is_on("Save Markdown..."));
    let folder = "A folder with a name that is too long for the sidebar";
    let folder = app.window.get_by_role_and_label(Role::Button, folder);
    assert!(folder.rect().width() >= 100.0, "{}", folder.rect());
}

/// Landscape and portrait pages in a window that is as narrow or as wide as it can be, with the divider
/// at both ends.
#[test]
fn pages_of_each_shape_fit_their_side() {
    let shape = |page: usize| [[1404, 1872], [1872, 1404], [40, 4000], [4000, 40]][page % 4];
    for wide in [880.0, 1000.0, 1100.0, 3000.0] {
        for share in [0.0, 0.5, 1.0] {
            let mut model = garden_with(Ok(pages(4)));
            model.page_size = shape;
            model.click("Garden plan.note");
            let mut app = App::noted(vec2(wide, 700.0), model);
            app.change(|state| {
                state.ui = LibraryUi::new(Columns {
                    pages: share,
                    ..Columns::default()
                });
            });
            app.window.run_steps(10);
            let side = app.side(PAGES);
            for page in 0..4 {
                let name = format!("Page {} of 4", page + 1);
                let Some(at) = app.page(&name).map(|page| page.rect()) else {
                    continue;
                };
                assert!(
                    side.left() <= at.left() && at.right() <= side.right(),
                    "{wide} {at}"
                );
                let [across, down] = shape(page).map(|side| side as f32);
                assert!(close_to(at.width() / across * down, at.height()), "{at}");
            }
            if wide >= metrics::NOTE_SPLITS {
                let text = app.side(TEXT);
                assert!(text.left() >= side.right() - 1.0 && text.width() > 60.0);
            }
        }
    }
}

/// A button that turns off must not take the focus with it.
#[test]
fn the_keys_work_after_a_button_turned_off() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    app.window
        .get_by_role_and_label(Role::Button, "Zoom In")
        .focus();
    for _ in 0..6 {
        app.key(Key::Enter);
    }
    assert!(!app.is_on("Zoom In") && app.is_on("Zoom Out"));
    assert!(!in_large(&app));
    app.key(Key::Tab);
    assert!(!app.focused().is_empty());
    app.key(Key::Escape);
    app.key(Key::Escape);
    assert_eq!(app.note(), None);
}

#[test]
fn the_keys_of_the_note_wait_while_somebody_types() {
    let mut app = App::noted(WIDE, noted(long(5)));
    let look = |app: &App| {
        let page = app.page_at("Page 1 of 5");
        let words = app.painted("Page 1")[0];
        (page, words)
    };
    let before = look(&app);
    let keys = [
        Key::PageDown,
        Key::ArrowDown,
        Key::End,
        Key::Home,
        Key::Space,
    ];
    let zoom = [Key::Plus, Key::Equals, Key::Minus];
    // The name of a row beside the note, and then the search.
    app.click("Workshop ideas");
    app.click("Garden plan");
    app.key(Key::F2);
    assert_eq!(app.focused(), "New name");
    let before_name = look(&app);
    for key in keys {
        app.key(key);
    }
    for key in zoom {
        app.keys(Modifiers::COMMAND, key);
    }
    assert_eq!(look(&app), before_name);
    assert_eq!(app.focused(), "New name");
    app.key(Key::Escape);
    cmd(&mut app.window, Key::F);
    for key in keys {
        app.key(key);
    }
    for key in zoom {
        app.keys(Modifiers::COMMAND, key);
    }
    assert_eq!(app.focused(), "Search");
    assert!(!in_large(&app));
    assert_eq!(look(&app), before);
}

/// Words that begin on the right are read as they are written, and stay in their side.
#[test]
fn a_text_from_the_right_to_the_left() {
    let line = "\u{5e2}\u{5d5}\u{5d3} \u{5e9}\u{5d5}\u{5e8}\u{5d4}";
    let app = App::noted(WIDE, noted(note_view(PLAN, &[line, "Two"])));
    let read = app.nodes().any(|(_, node)| {
        let texts = [node.label(), node.value()];
        texts.into_iter().flatten().any(|text| text.contains(line))
    });
    assert!(read);
    let side = app.side(TEXT);
    let texts = app.window.output().shapes.iter().filter_map(|shape| {
        let egui::Shape::Text(text) = &shape.shape else {
            return None;
        };
        let has = text.galley.text().contains('\u{5e9}');
        has.then(|| text.visual_bounding_rect())
    });
    let texts: Vec<_> = texts.filter(|at| side.intersects(*at)).collect();
    assert!(!texts.is_empty());
    assert!(texts.iter().all(|at| side.contains_rect(*at)), "{texts:?}");
}

// Scrolling

#[test]
fn both_sides_scroll_together() {
    let mut app = App::noted(WIDE, noted(long(12)));
    let (left, right) = (app.side(PAGES).center(), app.side(TEXT).center());
    app.wheel(left, vec2(0.0, -2_400.0), Modifiers::NONE);
    let foot = |app: &App| {
        let is_there = |page: &usize| app.has(&format!("Page {page} of 12"));
        (1..=12).find(is_there).unwrap()
    };
    let page = foot(&app);
    assert!(page > 2, "{page}");
    let heading = |app: &App, page: usize| {
        let name = format!("Page {page}");
        let mut there = app.painted(&name).into_iter();
        there
            .find(|at| at.left() > app.side(TEXT).left())
            .unwrap()
            .top()
    };
    let top = app.side(TEXT).top();
    assert!(app.side(TEXT).y_range().contains(heading(&app, page)));
    // And from the text to the pages.
    app.wheel(right, vec2(0.0, -900.0), Modifiers::NONE);
    let next = foot(&app);
    assert!(next > page, "{page} {next}");
    let sheet = app.page_at(&format!("Page {next} of 12"));
    assert!(sheet.top() < app.side(PAGES).center().y && sheet.bottom() > app.side(PAGES).top());
    // Up to the start again: both are there.
    app.wheel(right, vec2(0.0, 20_000.0), Modifiers::NONE);
    assert_eq!(foot(&app), 1);
    assert!(app.page_at("Page 1 of 12").top() > top);
    assert!(heading(&app, 1) > top);
}

#[test]
fn the_keys_scroll_the_side_with_the_focus() {
    let mut app = App::noted(WIDE, noted(pages(12)));
    let top = |app: &App| app.page_at("Page 1 of 12").top();
    let start = top(&app);
    // They are for the list here.
    let picked = app.picked();
    app.key(Key::ArrowDown);
    assert_ne!(app.picked(), picked);
    let mut app = App::noted(WIDE, noted(long(12)));
    app.focus_pages();
    app.key(Key::ArrowDown);
    let one = top(&app);
    assert!(one < start);
    assert_eq!(app.picked().as_deref(), Some("Garden plan.note"));
    app.key(Key::ArrowUp);
    assert!(close_to(top(&app), start));
    app.key(Key::PageDown);
    assert!(
        app.page("Page 1 of 12")
            .is_none_or(|page| page.rect().top() < one)
    );
    assert!(app.page("Page 2 of 12").is_some());
    app.key(Key::End);
    assert!(app.page("Page 12 of 12").is_some());
    assert_eq!(
        app.focus(),
        (PAGES.to_owned(), Some("Page 12 of 12".to_owned()))
    );
    app.key(Key::Home);
    assert!(close_to(top(&app), start));
    // The text is the next stop, and its keys are the same.
    app.key(Key::Tab);
    while app.focused() != TEXT {
        assert_ne!(app.focused(), PAGES);
        app.key(Key::Tab);
    }
    app.key(Key::End);
    assert!(app.page("Page 12 of 12").is_some());
    app.key(Key::Escape);
    assert_eq!(app.focused(), "New notes");
    assert!(app.note().is_some());
}

/// A text that is in view as a whole has nothing to scroll itself.
#[test]
fn a_short_text_moves_the_pages() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    let start = app.page_at("Page 1 of 5");
    let text = app.side(TEXT).center();
    let words = app.painted(WORDS[1]);
    app.wheel(text, vec2(0.0, -300.0), Modifiers::NONE);
    assert!(close_to(
        app.page_at("Page 1 of 5").top(),
        start.top() - 300.0
    ));
    assert_eq!(app.painted(WORDS[1]), words);
    app.wheel(text, vec2(0.0, 9_000.0), Modifiers::NONE);
    assert_eq!(app.page_at("Page 1 of 5"), start);
    // An open menu holds the wheel.
    let edge = app.side(PAGES).right_center() - vec2(20.0, 0.0);
    app.click_at(edge, PointerButton::Secondary);
    let menu = app.window.get_by_role(Role::Menu).rect().right_center() - vec2(8.0, 0.0);
    assert!(app.side(TEXT).contains(menu));
    app.wheel(menu, vec2(0.0, -300.0), Modifiers::NONE);
    assert_eq!(app.page_at("Page 1 of 5"), start);
    app.key(Key::Escape);

    app.click_at(text, PointerButton::Primary);
    assert_eq!(app.focused(), TEXT);
    app.key(Key::End);
    let last = app.page_at("Page 5 of 5");
    app.window.run_steps(5);
    assert_eq!(app.page_at("Page 5 of 5"), last);
    app.focus_pages();
    app.key(Key::End);
    assert_eq!(app.page_at("Page 5 of 5"), last, "it is the end");
    app.click_at(text, PointerButton::Primary);
    app.key(Key::Home);
    assert_eq!(app.page_at("Page 1 of 5"), start);
}

#[test]
fn the_ends_of_a_long_text_are_the_ends_of_the_pages() {
    let mut app = App::noted(WIDE, noted(long(12)));
    let start = app.page_at("Page 1 of 12");
    app.focus_pages();
    app.key(Key::End);
    let last = app.page_at("Page 12 of 12");
    app.key(Key::Home);
    let text = app.side(TEXT).center();
    app.click_at(text, PointerButton::Primary);
    app.key(Key::End);
    assert_eq!(app.page_at("Page 12 of 12"), last);
    app.key(Key::Home);
    assert_eq!(app.page_at("Page 1 of 12"), start);
    // Over a text that scrolls the wheel is for the text.
    app.wheel(text, vec2(0.0, -40.0), Modifiers::NONE);
    let moved = start.top() - app.page_at("Page 1 of 12").top();
    assert!(moved > 0.0 && !close_to(moved, 80.0), "{moved}");
}

/// The ring shows which page Return is for.
#[test]
fn the_page_that_is_meant_has_the_ring() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    let has_ring = |app: &App, page: &str| {
        let page = app.page_at(page);
        let mut shapes = app.window.output().shapes.iter();
        shapes.any(|shape| {
            matches!(&shape.shape, egui::Shape::Rect(ring)
            if ring.stroke.width == metrics::FOCUS_LINE
                && ring.rect == page.expand(metrics::FOCUS_GAP))
        })
    };
    app.click_at(
        app.page_at("Page 1 of 5").center_top() + vec2(0.0, 40.0),
        PointerButton::Primary,
    );
    assert_eq!(app.focused(), PAGES);
    assert!(!has_ring(&app, "Page 1 of 5"), "only after a key");
    app.key(Key::ArrowDown);
    assert!(has_ring(&app, "Page 1 of 5"));
    app.key(Key::PageDown);
    let (_, meant) = app.focus();
    let meant = meant.unwrap();
    assert_ne!(meant, "Page 1 of 5");
    assert!(has_ring(&app, &meant));
}

/// The room for the pages grows and shrinks, with the window and with the line above them.
#[test]
fn the_ends_stay_when_there_is_another_room() {
    let mut app = App::noted(WIDE, noted(pages(20)));
    app.changed(Err(CUT));
    app.focus_pages();
    app.key(Key::End);
    let is_at_end = |app: &App| {
        let last = app.page("Page 20 of 20").map(|page| page.rect());
        last.is_some_and(|last| last.bottom() < app.side(PAGES).bottom())
    };
    assert!(is_at_end(&app));
    app.changed(Ok(pages(20)));
    assert!(is_at_end(&app));
    for size in [vec2(1200.0, 1000.0), WIDE] {
        app.window.set_size(size);
        app.window.run();
        assert!(app.page("Page 20 of 20").is_some(), "{size}");
    }
}

/// A clicked page is the one that the foot, VoiceOver and Return mean, until the pages are scrolled.
#[test]
fn a_clicked_page_is_meant_until_the_pages_scroll() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    let meant = |app: &App| app.focus().1;
    let second = app.page_at("Page 2 of 5").intersect(app.side(PAGES));
    app.click_at(second.center(), PointerButton::Primary);
    assert_eq!(meant(&app).as_deref(), Some("Page 2 of 5"));
    assert!(app.has("Page 2 of 5") && !app.has("Page 1 of 5"));
    app.key(Key::Enter);
    assert!(in_large(&app) && app.has("Page 2 of 5"));

    let mut app = App::noted(WIDE, noted(pages(5)));
    app.click_at(second.center(), PointerButton::Secondary);
    assert_eq!(app.menu().len(), 3);
    app.key(Key::Escape);
    assert_eq!(meant(&app).as_deref(), Some("Page 2 of 5"));
    // Both are in view all the time.
    let middle = app.side(PAGES).center();
    app.wheel(middle, vec2(0.0, -30.0), Modifiers::NONE);
    assert!(app.page("Page 2 of 5").is_some());
    assert_eq!(meant(&app).as_deref(), Some("Page 1 of 5"));
}

#[test]
fn the_end_of_the_text_does_not_hold_it() {
    let mut app = App::noted(WIDE, noted(long(12)));
    let text = app.side(TEXT).center();
    app.click_at(text, PointerButton::Primary);
    assert_eq!(app.focused(), TEXT);
    let is_at_end = |app: &App| {
        let side = app.side(TEXT);
        let names = app.painted("Page 12");
        names.into_iter().any(|name| side.contains_rect(name))
    };
    app.key(Key::End);
    assert!(is_at_end(&app));
    app.wheel(text, vec2(0.0, 1_500.0), Modifiers::NONE);
    assert!(!is_at_end(&app));
}

/// The arrows are for the menu, also when it was opened with the pointer.
#[test]
fn an_open_menu_has_the_keys() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    app.right_click_page("Page 1 of 5");
    let before = app.page_at("Page 1 of 5");
    for key in [Key::ArrowDown, Key::PageDown, Key::End, Key::ArrowDown] {
        app.key(key);
    }
    app.keys(Modifiers::COMMAND, Key::Plus);
    assert_eq!(app.page_at("Page 1 of 5"), before);
    assert_eq!(app.menu().len(), 3);
    app.key(Key::Escape);
    app.key(Key::Enter);
    assert!(in_large(&app));
    app.keys(Modifiers::SHIFT, Key::F10);
    for key in [Key::ArrowDown, Key::ArrowRight, Key::PageDown] {
        app.key(key);
    }
    app.key(Key::Escape);
    assert!(in_large(&app) && app.has("Page 1 of 5"));
}

/// The height of a long text is found out in small parts, and then nothing asks for a frame.
#[test]
fn a_long_text_is_laid_out_over_some_frames() {
    let mut model = garden_with(Ok(long(200)));
    model.page = |_| None;
    let mut app = App::noted(WIDE, model);
    app.state.borrow_mut().model.click("Garden plan.note");
    assert!(app.window.run() > 10);
    assert!(app.window.run() <= 3);
}

#[test]
fn a_note_starts_at_its_top_without_a_zoom() {
    let mut model = noted(pages(12));
    let other = "NOTE/Note/Home/Reading list.note";
    model
        .views
        .insert(other.to_owned(), Ok(note_view(other, &WORDS)));
    let mut app = App::noted(WIDE, model);
    let first = app.page_at("Page 1 of 12");
    app.press("Zoom In");
    app.wheel(
        app.side(PAGES).center(),
        vec2(-50.0, -3_000.0),
        Modifiers::NONE,
    );
    app.change(|state| state.model.act(|library| library.open_note(other, None)));
    assert_eq!(app.page_at("Page 1 of 4").min, first.min);
    assert_eq!(app.page_at("Page 1 of 4").width(), first.width());
    assert!(!app.is_on("Zoom Out"));
}

#[test]
fn a_note_of_200_pages_draws_what_is_near() {
    let mut app = App::noted(WIDE, noted(pages(200)));
    let near = |app: &App| {
        let options = app.window.query_all(by().role(Role::ListBoxOption));
        let names = options.filter_map(|node| node.accesskit_node().label());
        names.filter(|name| name.ends_with(" of 200")).count()
    };
    assert!(near(&app) <= 4);
    app.focus_pages();
    app.key(Key::End);
    assert!(app.page("Page 200 of 200").is_some() && near(&app) <= 4);
    assert!(app.textures().len() <= 4, "{:?}", app.textures());
    // The heights of all texts are known by now, and nothing goes on.
    app.window.run();
    let held = app.model(|model| model.library.note().unwrap().images().held());
    assert!(held.files <= 9 && held.pictures <= 4, "{held:?}");
}

// The zoom

#[test]
fn the_buttons_and_the_keys_zoom_in_steps() {
    let mut app = App::noted(WIDE, noted(pages(3)));
    let wide = |app: &App| app.page_at("Page 1 of 3").width();
    let whole = wide(&app);
    for step in [1.25, 1.5, 2.0, 3.0] {
        app.press("Zoom In");
        assert!(close_to(wide(&app), whole * step), "{step}");
    }
    assert!(!app.is_on("Zoom In"));
    app.press("Zoom Out");
    assert!(close_to(wide(&app), whole * 2.0));
    app.press("Fit Width");
    assert!(close_to(wide(&app), whole));
    for (key, step) in [
        (Key::Plus, 1.25),
        (Key::Equals, 1.5),
        (Key::Minus, 1.25),
        (Key::Num0, 1.0),
        (Key::Minus, 1.0),
    ] {
        cmd(&mut app.window, key);
        assert!(close_to(wide(&app), whole * step), "{key:?}");
    }
    // Somebody types.
    cmd(&mut app.window, Key::F);
    assert_eq!(app.focused(), "Search");
    cmd(&mut app.window, Key::Plus);
    assert!(close_to(wide(&app), whole));
}

/// The place in a page below the pointer, as shares of it.
fn below(app: &App, at: Pos2, count: usize) -> (usize, Vec2) {
    for page in 1..=count {
        if let Some(node) = app.page(&format!("Page {page} of {count}")) {
            let rect = node.rect();
            if rect.contains(at) {
                return (page, (at - rect.min) / rect.size());
            }
        }
    }
    panic!("no page at {at}");
}

#[test]
fn a_pinch_keeps_what_is_below_the_pointer() {
    let mut app = App::noted(WIDE, noted(pages(8)));
    app.wheel(app.side(PAGES).center(), vec2(0.0, -900.0), Modifiers::NONE);
    let at = app.side(PAGES).center() + vec2(90.0, -60.0);
    let (page, place) = below(&app, at, 8);
    for factor in [1.3, 1.2, 0.9] {
        app.pinch(at, factor);
        let (now_page, now) = below(&app, at, 8);
        assert_eq!(now_page, page);
        assert!((now - place).length() < 0.01, "{place} {now}");
    }
    // The wheel with Cmd does the same, and it does not scroll.
    app.wheel(at, vec2(0.0, 40.0), Modifiers::COMMAND);
    let (now_page, now) = below(&app, at, 8);
    assert_eq!(now_page, page);
    assert!((now - place).length() < 0.01, "{place} {now}");
    // Over the text nothing zooms.
    let wide = app.page_at(&format!("Page {page} of 8")).width();
    app.pinch(app.side(TEXT).center(), 1.4);
    assert_eq!(app.page_at(&format!("Page {page} of 8")).width(), wide);
    // Never beyond 3, and the button goes to the step before.
    app.pinch(at, 90.0);
    assert!(!app.is_on("Zoom In"));
    app.pinch(at, 0.0001);
    assert!(!app.is_on("Zoom Out"));
}

/// The same page at the same share of its height, and the middle from left to right.
#[test]
fn a_step_of_the_zoom_keeps_the_place() {
    let mut app = App::noted(WIDE, noted(pages(8)));
    app.wheel(
        app.side(PAGES).center(),
        vec2(0.0, -1_900.0),
        Modifiers::NONE,
    );
    let place = |app: &App| {
        let side = app.side(PAGES);
        below(app, pos2(side.center().x, side.top() + 1.0), 8)
    };
    let (page, before) = place(&app);
    for _ in 0..3 {
        app.press("Zoom In");
        let (now_page, now) = place(&app);
        assert_eq!(now_page, page);
        assert!((now - before).length() < 0.01, "{before} {now}");
    }
    // It scrolls to the side now.
    let left = app.page_at(&format!("Page {page} of 8")).left();
    app.wheel(app.side(PAGES).center(), vec2(-60.0, 0.0), Modifiers::NONE);
    assert!(app.page_at(&format!("Page {page} of 8")).left() < left - 30.0);
}

use egui::pos2;

#[test]
fn the_picture_is_sharp_after_a_rest_and_never_too_large() {
    let mut model = noted(pages(2));
    model.page_size = |_| [900, 1200];
    let mut app = App::noted(WIDE, model);
    let wide = |app: &App| (app.page_at("Page 1 of 2").width() * 2.0).round() as usize;
    let sizes = app.textures();
    assert!(sizes.iter().all(|size| size[0] == wide(&app)), "{sizes:?}");
    app.window
        .event(Event::PointerMoved(app.side(PAGES).center()));
    app.window.event(Event::Zoom(1.05));
    app.window.step();
    app.window.step();
    // It is stretched at first.
    assert_eq!(app.textures(), sizes);
    app.window.run();
    let sizes = app.textures();
    assert!(sizes.iter().all(|size| size[0] == wide(&app)), "{sizes:?}");
    app.press("Zoom In");
    app.press("Zoom In");
    app.press("Zoom In");
    let sizes = app.textures();
    assert!(sizes.iter().all(|size| *size == [900, 1200]), "{sizes:?}");
}

// The divider and the narrow window

#[test]
fn the_divider_gives_each_side_its_share() {
    let mut app = App::noted(WIDE, noted(pages(4)));
    let share = |app: &App| app.state.borrow().ui.columns().pages;
    let of_window = |app: &App| {
        let (left, right) = (app.side(PAGES), app.side(TEXT));
        left.width() / (left.width() + right.width())
    };
    assert_eq!(share(&app), 0.5);
    assert!((of_window(&app) - 0.5).abs() < 0.01);
    let x = app.side(PAGES).right();
    let y = app.side(PAGES).center().y;
    app.window.drag_at(pos2(x, y));
    app.window.run();
    app.window.hover_at(pos2(x - 60.0, y));
    app.window.run();
    let dragged = share(&app);
    assert!(dragged < 0.45);
    assert!((of_window(&app) - dragged).abs() < 0.01);
    // Escape brings it back.
    app.key(Key::Escape);
    assert_eq!(share(&app), 0.5);
    app.window.drop_at(pos2(x - 60.0, y));
    app.window.run();
    assert_eq!(share(&app), 0.5);
    assert!(app.note().is_some());

    let line = app.window.get_by_role_and_label(Role::Splitter, DIVIDER);
    line.focus();
    app.window.run();
    app.key(Key::ArrowLeft);
    assert!((share(&app) - 0.45).abs() < 0.001);
    for _ in 0..20 {
        app.key(Key::ArrowRight);
    }
    assert!((share(&app) - 0.8).abs() < 0.001);
    let node = app.node(Role::Splitter, DIVIDER);
    assert_eq!(node.numeric_value(), Some(80.0));
    assert_eq!(node.min_numeric_value(), Some(20.0));
    assert_eq!(node.max_numeric_value(), Some(80.0));
    app.window.run_steps(20);
    app.double_click_at(pos2(app.side(PAGES).right(), y));
    assert_eq!(share(&app), 0.5);
}

pub(super) fn choose_side(app: &mut App, side: &str) {
    let part = app.window.get_by_role_and_label(Role::RadioButton, side);
    part.click();
    app.window.run();
}

#[test]
fn a_narrow_window_shows_the_chosen_side_of_the_next_note() {
    let mut app = App::noted(vec2(960.0, 700.0), noted(pages(6)));
    let other = "NOTE/Note/Home/Reading list.note";
    let open = |app: &mut App, path: &str, block: Option<Block>| {
        app.change(|state| state.model.act(|library| library.open_note(path, block)));
    };
    let shows_text = |app: &App| app.page("Page 1 of 2").is_none();
    choose_side(&mut app, "Text");
    open(&mut app, other, None);
    assert!(shows_text(&app) && app.has("Page 1 of 2"));
    choose_side(&mut app, "Pages");
    // What a search found shows the text, but nobody chose it.
    let hit = Block {
        page: "P1".to_owned(),
        block: "b1".to_owned(),
    };
    open(&mut app, other, Some(hit));
    assert!(shows_text(&app));
    open(&mut app, other, None);
    assert!(!shows_text(&app));
}

/// The bar of the pages and the divider are taken with the same pointer.
#[test]
fn the_scroll_bar_of_the_pages_is_not_on_the_divider() {
    let app = App::noted(WIDE, noted(long(12)));
    let side = app.side(PAGES);
    let bars = app.window.query_all(by().role(Role::ScrollBar));
    let bars = bars.map(|bar| bar.rect());
    let bar = bars.filter(|bar| bar.height() > bar.width() && side.contains_rect(*bar));
    let bar = bar.max_by(|a, b| a.right().total_cmp(&b.right()));
    let bar = bar.expect("the bar of the pages");
    let gap = side.right() - bar.right();
    assert!((3.0..=6.0).contains(&gap), "{gap}");
}

/// The lines of a text are other ones then.
#[test]
fn the_texts_have_room_after_the_divider_moved() {
    let mut app = App::noted(WIDE, noted(pages(4)));
    let line = app.window.get_by_role_and_label(Role::Splitter, DIVIDER);
    line.focus();
    app.window.run();
    let look = |app: &App| {
        let text = app.painted(WORDS[0])[0];
        let next = app.painted("Page 2").into_iter();
        let next = next.filter(|at| at.left() >= app.side(TEXT).left()).last();
        (text, next.expect("the next page").top())
    };
    let (wide, before) = look(&app);
    for _ in 0..5 {
        app.key(Key::ArrowRight);
    }
    let (narrow, next) = look(&app);
    assert!(narrow.height() > wide.height());
    let gap = before - wide.bottom();
    assert!(
        close_to(next - narrow.bottom(), gap),
        "{gap} {next} {narrow}"
    );
}

#[test]
fn a_narrow_window_shows_one_side() {
    let size = vec2(960.0, 700.0);
    let mut app = App::noted(size, noted(pages(6)));
    let has = |app: &App, name: &str| app.window.query_by_label(name).is_some();
    let sides = |app: &App| {
        let is_part = |node: &&NodeData| node.role() != Role::RadioButton;
        let nodes = app.nodes().map(|(_, node)| node).filter(is_part);
        let nodes: Vec<_> = nodes.map(|node| node.label()).collect();
        [PAGES, TEXT].map(|side| nodes.contains(&Some(side)))
    };
    assert_eq!(sides(&app), [true, false]);
    assert!(!has(&app, DIVIDER));
    app.wheel(
        app.side(PAGES).center(),
        vec2(0.0, -2_000.0),
        Modifiers::NONE,
    );
    let foot = |app: &App| (1..=6).find(|page| app.has(&format!("Page {page} of 6")));
    let page = foot(&app);
    assert!(page > Some(1));
    choose_side(&mut app, "Text");
    assert_eq!(sides(&app), [false, true]);
    // At the same page.
    assert_eq!(foot(&app), page);
    assert!(!app.is_on("Zoom In"), "no page is there to zoom");
    choose_side(&mut app, "Pages");
    assert_eq!((sides(&app), foot(&app)), ([true, false], page));
    // What a search found is in the text.
    let hit = Block {
        page: "P4".to_owned(),
        block: "b4".to_owned(),
    };
    app.change(|state| {
        state
            .model
            .act(|library| library.open_note(PLAN, Some(hit)))
    });
    assert_eq!(sides(&app), [false, true]);
    assert_eq!(foot(&app), Some(5));
    // In a wide window there is no choice.
    let app = App::noted(vec2(1000.0, 700.0), noted(pages(6)));
    assert_eq!(sides(&app), [true, true]);
    assert!(
        app.window
            .query_by_role_and_label(Role::RadioButton, "Text")
            .is_none()
    );
}

#[test]
fn a_found_place_is_shown_in_both_sides() {
    let mut model = garden_with(Ok(pages(120)));
    let hit = Block {
        page: "P90".to_owned(),
        block: "b90".to_owned(),
    };
    model.act(|library| library.open_note(PLAN, Some(hit)));
    let app = App::noted(WIDE, model);
    assert!(app.has("Page 91 of 120"));
    let top = app.side(TEXT).top();
    let words = app.painted(WORDS[90 % 4]).into_iter();
    let block = words.min_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    assert!(
        (block.top() - top - 12.0).abs() < 2.0,
        "{} {top}",
        block.top()
    );
}

// Changes from outside

#[test]
fn a_renamed_note_keeps_its_place() {
    let mut app = App::noted(WIDE, noted(pages(8)));
    app.press("Zoom In");
    app.wheel(
        app.side(PAGES).center(),
        vec2(0.0, -1_500.0),
        Modifiers::NONE,
    );
    let page = |app: &App, of: RangeInclusive<usize>| {
        let there =
            of.filter_map(|page| Some((page, app.page(&format!("Page {page} of 8"))?.rect())));
        there.collect::<Vec<_>>()
    };
    let before = page(&app, 1..=8);
    app.reads();
    app.change(|state| {
        let change = Change {
            from: PLAN.to_owned(),
            to: Some("NOTE/Note/Work/Beds.note".to_owned()),
        };
        state.model.act(|library| library.follow(&change));
    });
    assert_eq!(page(&app, 1..=8), before);
    assert_eq!(app.reads(), [""; 0]);
    let title = app
        .window
        .get_by(|node| node.role() == Role::Heading && node.label().as_deref() == Some("Beds"));
    assert!(title.rect().is_positive());
}

#[test]
fn more_text_keeps_the_place_and_the_pictures() {
    let mut app = App::noted(WIDE, noted(pages(8)));
    app.wheel(
        app.side(PAGES).center(),
        vec2(0.0, -1_500.0),
        Modifiers::NONE,
    );
    let shown = |app: &App| {
        let is_there = |page: &usize| app.has(&format!("Page {page} of 8"));
        let page = (1..=8).find(is_there).unwrap();
        (page, app.page_at(&format!("Page {page} of 8")))
    };
    let before = shown(&app);
    app.state.borrow_mut().log.clear();
    let mut view = pages(8);
    view.pages[0].blocks[0].text = WORDS[0].repeat(9);
    view.pages[0].blocks.push(BlockView {
        id: "more".to_owned(),
        text: "More of it".to_owned(),
    });
    app.changed(Ok(view));
    assert_eq!(shown(&app), before);
    let log = std::mem::take(&mut app.state.borrow_mut().log);
    assert!(!log.iter().any(|line| line.starts_with("page ")), "{log:?}");
}

#[test]
fn nothing_of_a_closed_note_stays() {
    for how in 0..3 {
        let mut app = App::noted(WIDE, noted(pages(4)));
        assert!(!app.textures().is_empty());
        app.right_click_page("Page 1 of 4");
        assert_eq!(app.menu().len(), 3);
        app.change(|state| match how {
            0 => state.model.act(|library| library.close_note()),
            1 => state.model.leave_for("somebody else"),
            _ => {
                state.model.holding_note = true;
                state
                    .model
                    .act(|library| library.open_note("INBOX/Other.note", None));
            }
        });
        assert_eq!(app.textures(), [[0; 2]; 0], "{how}");
        assert!(app.menu().is_empty(), "{how}");
        for text in WORDS {
            assert!(!app.has(text), "{how}");
        }
    }
}

/// Whether the note counts as seen after so many frames.
fn seen_after(app: &mut App, frames: usize) -> bool {
    app.window.run_steps(frames);
    let log = &app.state.borrow().log;
    log.iter().any(|line| line.starts_with("seen "))
}

/// The text, or the page itself: both can be read.
#[test]
fn a_note_is_seen_when_it_was_on_the_screen() {
    let narrow = vec2(960.0, 700.0);
    for size in [WIDE, narrow] {
        let mut app = App::noted(size, noted(pages(2)));
        assert!(!seen_after(&mut app, 10));
        assert!(seen_after(&mut app, 20));
    }
    let large = |model: Model| {
        let mut app = App::noted(WIDE, model);
        app.change(|state| {
            state.model.click("Garden plan.note");
            state.model.library.show_alone(0);
        });
        app
    };
    let mut app = large(garden_with(Ok(pages(2))));
    assert!(seen_after(&mut app, 40) && in_large(&app));
    // A page that is still drawn is nothing to read.
    let slow = || {
        let mut model = garden_with(Ok(pages(2)));
        model.page = |_| None;
        model
    };
    let mut app = large(slow());
    assert!(app.has("Drawing the page..."));
    assert!(!seen_after(&mut app, 40));
    let mut model = slow();
    model.click("Garden plan.note");
    let mut app = App::noted(narrow, model);
    assert!(app.has("Drawing the page..."));
    assert!(!seen_after(&mut app, 40));
    choose_side(&mut app, "Text");
    assert!(seen_after(&mut app, 40));
    // That it has no pages is all there is.
    let mut app = App::noted(WIDE, noted(pages(0)));
    assert!(seen_after(&mut app, 40));
    let mut model = garden_with(Err(CUT));
    model.click("Garden plan.note");
    let mut app = App::noted(WIDE, model);
    assert!(!seen_after(&mut app, 40));
}

/// A note that is open and rests asks for no frame.
#[test]
fn nothing_ticks_at_rest() {
    for size in [WIDE, vec2(960.0, 700.0)] {
        let mut app = App::noted(size, noted(pages(40)));
        app.window.run_steps(60);
        let output = &app.window.output().viewport_output[&egui::ViewportId::ROOT];
        assert!(output.repaint_delay > std::time::Duration::from_secs(60));
        app.focus_pages();
        app.key(Key::Enter);
        app.window.run_steps(60);
        let output = &app.window.output().viewport_output[&egui::ViewportId::ROOT];
        assert!(output.repaint_delay > std::time::Duration::from_secs(60));
    }
}

// The large view

fn in_large(app: &App) -> bool {
    let button = app
        .window
        .query_by_role_and_label(Role::Button, "Next Page");
    button.is_some()
}

#[test]
fn a_page_fills_the_window() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    app.wheel(app.side(PAGES).center(), vec2(0.0, -450.0), Modifiers::NONE);
    app.focus_pages();
    let (_, marked) = app.focus();
    assert_eq!(marked.as_deref(), Some("Page 2 of 5"));
    app.key(Key::Enter);
    assert!(in_large(&app));
    assert!(app.has("Page 2 of 5"));
    assert_eq!(app.focused(), "Close");
    // Nothing else is there.
    let nodes: Vec<_> = app.nodes().filter_map(|(_, node)| node.label()).collect();
    for gone in [PAGES, TEXT, "Search", "Notes", DIVIDER, "Save Markdown..."] {
        assert!(!nodes.contains(&gone), "{gone}");
    }
    // All of it is in view.
    let page = app
        .window
        .get_by_role_and_label(Role::Image, "Page 2 of 5")
        .rect();
    assert!(page.height() > 600.0 && page.bottom() <= 760.0, "{page}");
    assert!(close_to(page.center().x, 600.0));
    for (key, text) in [
        (Key::ArrowRight, "Page 3 of 5"),
        (Key::ArrowDown, "Page 4 of 5"),
        (Key::PageDown, "Page 5 of 5"),
        (Key::ArrowRight, "Page 5 of 5"),
        (Key::ArrowLeft, "Page 4 of 5"),
        (Key::ArrowUp, "Page 3 of 5"),
        (Key::PageUp, "Page 2 of 5"),
        (Key::PageUp, "Page 1 of 5"),
        (Key::PageUp, "Page 1 of 5"),
    ] {
        app.key(key);
        assert!(app.has(text), "{key:?} {text}");
        assert_eq!(app.focused(), "Close");
    }
    assert!(!app.is_on("Previous Page"));
    app.keys(Modifiers::COMMAND, Key::ArrowRight);
    app.keys(Modifiers::ALT, Key::ArrowRight);
    app.keys(Modifiers::CTRL, Key::ArrowRight);
    assert!(app.has("Page 1 of 5"));
    for page in 2..=5 {
        app.press("Next Page");
        assert!(app.has(&format!("Page {page} of 5")));
    }
    // The button that had the focus is off now, and the keys still work.
    assert!(!app.is_on("Next Page"));
    assert_eq!(app.focused(), "Close");
    app.key(Key::ArrowLeft);
    assert!(app.has("Page 4 of 5"));
    // Escape ends the large view and nothing else, and the pages are where it was.
    app.key(Key::Escape);
    assert!(!in_large(&app) && app.note().is_some());
    assert_eq!(
        app.focus(),
        (PAGES.to_owned(), Some("Page 4 of 5".to_owned()))
    );
    assert!(app.has("Page 4 of 5"), "the foot");
    let page = app.page_at("Page 4 of 5");
    assert!(app.side(PAGES).contains(pos2(page.center().x, page.top())));
    app.key(Key::Escape);
    assert_eq!(app.focused(), "New notes");
    app.key(Key::Escape);
    assert_eq!(app.note(), None);
}

#[test]
fn the_ways_into_the_large_view_and_out_of_it() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    let page = app
        .page_at("Page 1 of 5")
        .intersect(app.side(PAGES))
        .center();
    app.click_at(page, PointerButton::Primary);
    assert!(!in_large(&app));
    assert_eq!(app.focused(), PAGES);
    app.window.run_steps(20);
    app.double_click_at(page);
    assert!(in_large(&app));
    app.press("Close");
    assert!(!in_large(&app));
    assert_eq!(app.focused(), PAGES);
    app.key(Key::Space);
    assert!(in_large(&app));
    // A held key opens it once, and Return on a button is for the button.
    app.key(Key::Enter);
    assert!(!in_large(&app));
    app.key(Key::Space);
    cmd(&mut app.window, Key::F);
    assert!(!in_large(&app));
    assert_eq!(app.focused(), "Search");
    // VoiceOver.
    let node = app.page("Page 1 of 5").unwrap();
    node.click_accesskit();
    app.window.run();
    assert!(in_large(&app));
}

/// A key that is held goes down once, and the arrows go on.
#[test]
fn a_held_key_opens_the_large_view_once() {
    let held = |app: &mut App, key: Key| {
        for repeat in [false, true, true, true] {
            app.window.event(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers: Modifiers::NONE,
            });
            app.window.run();
        }
        app.window.event(Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        app.window.run();
    };
    for key in [Key::Enter, Key::Space] {
        let mut app = App::noted(WIDE, noted(pages(5)));
        app.focus_pages();
        held(&mut app, key);
        assert!(in_large(&app), "{key:?}");
        held(&mut app, Key::ArrowRight);
        assert!(app.has("Page 5 of 5"));
        // Of a held Escape only the first press counts.
        held(&mut app, Key::Escape);
        assert!(!in_large(&app) && app.note().is_some(), "{key:?}");
    }
}

#[test]
fn what_went_wrong_is_said_in_the_large_view_too() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    app.focus_pages();
    app.key(Key::Enter);
    let image = |app: &App| {
        app.window
            .get_by_role_and_label(Role::Image, "Page 1 of 5")
            .rect()
    };
    let before = image(&app);
    let why = "The picture could not be saved.";
    app.change(|state| state.model.library.say(why.to_owned()));
    assert!(app.has(why) && in_large(&app));
    assert!(image(&app).bottom() < app.painted(why)[0].top());
    let live = |node: &NodeData| node.live().is_some() && node.value() == Some(why);
    assert!(app.nodes().any(|(_, node)| live(node)));
    app.press("OK");
    assert!(!app.has(why) && in_large(&app));
    assert_eq!(image(&app), before);
    app.key(Key::ArrowRight);
    assert!(app.has("Page 2 of 5"), "{}", app.focused());
    app.key(Key::Escape);
    assert!(!in_large(&app) && app.note().is_some());
}

#[test]
fn the_large_view_has_a_zoom_of_its_own() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    let small = app.page_at("Page 1 of 5").width();
    app.focus_pages();
    app.key(Key::Enter);
    let page = |app: &App, page: usize| {
        let name = format!("Page {page} of 5");
        app.window.get_by_role_and_label(Role::Image, &name).rect()
    };
    let whole = page(&app, 1);
    assert!(!app.is_on("Zoom Out"));
    app.press("Zoom In");
    assert!(close_to(page(&app, 1).width(), whole.width() * 1.25));
    // It stays for the next page.
    app.key(Key::ArrowRight);
    assert!(close_to(page(&app, 2).width(), whole.width() * 1.25));
    let at = page(&app, 2).center() + vec2(60.0, 0.0);
    // From the left to the right it stays in the middle, as long as it is narrower than the window.
    let place = |app: &App| (at.y - page(app, 2).top()) / page(app, 2).height();
    let before = place(&app);
    app.pinch(at, 1.5);
    assert!(page(&app, 2).width() > whole.width() * 1.8);
    assert!((place(&app) - before).abs() < 0.01);
    app.press("Whole Page");
    assert!(close_to(page(&app, 2).width(), whole.width()));
    // The next page begins at its top, and so does the next large view.
    for _ in 0..3 {
        app.press("Zoom In");
    }
    let top = page(&app, 2).top();
    app.wheel(at, vec2(0.0, -400.0), Modifiers::NONE);
    assert!(page(&app, 2).top() < top - 300.0);
    app.key(Key::ArrowRight);
    assert!(page(&app, 3).top() > metrics::TOP_BAR);
    app.wheel(at, vec2(0.0, -400.0), Modifiers::NONE);
    app.key(Key::Escape);
    assert_eq!(app.page_at("Page 3 of 5").width(), small);
    app.key(Key::Enter);
    assert_eq!(page(&app, 3).size(), whole.size(), "it starts anew");
    for _ in 0..3 {
        app.press("Zoom In");
    }
    assert!(close_to(page(&app, 3).center().x, whole.center().x));
}

fn large_page(app: &App, page: usize) -> Rect {
    let name = format!("Page {page} of 5");
    app.window.get_by_role_and_label(Role::Image, &name).rect()
}

#[test]
fn the_keys_zoom_in_the_large_view() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    let small = app.page_at("Page 1 of 5").width();
    app.focus_pages();
    app.key(Key::Enter);
    let whole = large_page(&app, 1).width();
    for (key, step) in [
        (Key::Plus, 1.25),
        (Key::Equals, 1.5),
        (Key::Minus, 1.25),
        (Key::Num0, 1.0),
        (Key::Minus, 1.0),
    ] {
        cmd(&mut app.window, key);
        assert!(
            close_to(large_page(&app, 1).width(), whole * step),
            "{key:?}"
        );
    }
    // They are for the menu while it is open, and never for the note below.
    app.keys(Modifiers::SHIFT, Key::F10);
    cmd(&mut app.window, Key::Plus);
    assert!(close_to(large_page(&app, 1).width(), whole));
    app.key(Key::Escape);
    cmd(&mut app.window, Key::Plus);
    app.key(Key::Escape);
    assert_eq!(app.page_at("Page 1 of 5").width(), small);
}

#[test]
fn a_large_page_is_sharp_after_its_zoom() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    app.focus_pages();
    app.key(Key::Enter);
    let is_sharp = |app: &mut App| {
        // The zoom rests first.
        app.window.run_steps(8);
        let wide = (large_page(app, 1).width() * 2.0).round() as usize;
        assert!(wide < 1404, "it has more pixels than that");
        let mut sizes = app.textures().into_iter();
        sizes.any(|size| size[0].abs_diff(wide) <= 1)
    };
    assert!(is_sharp(&mut app), "{:?}", app.textures());
    app.press("Zoom In");
    assert!(is_sharp(&mut app), "{:?}", app.textures());
    // Two clicks do nothing here, so nothing says that they do.
    let page = app.node(Role::Image, "Page 1 of 5");
    assert_eq!(page.description(), None);
}

/// 100 percent is not the size of the paper.
#[test]
fn the_tooltip_of_the_zoom_says_what_100_percent_is() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    // VoiceOver says the same as the tooltip.
    let hint = |app: &mut App, name: &str| {
        app.press("Zoom In");
        assert_eq!(app.node(Role::Button, name).value(), Some("125%"));
        let button = app.window.get_by_role_and_label(Role::Button, name);
        let at = button.rect().center();
        let texts = app.texts_after_a_rest_at(at);
        ["Fit Width", "Whole Page", "Actual Size"].map(|text| texts.iter().any(|one| one == text))
    };
    assert_eq!(hint(&mut app, "Fit Width"), [true, false, false]);
    app.focus_pages();
    app.key(Key::Enter);
    assert_eq!(hint(&mut app, "Whole Page"), [false, true, false]);
}

#[test]
fn a_large_page_that_goes_or_failed() {
    let mut model = noted(pages(5));
    model.page = |page| (page != 3).then_some(Ok(())).or(Some(Err(CUT)));
    let mut app = App::noted(WIDE, model);
    app.change(|state| state.model.library.show_alone(3));
    assert!(app.has("Page 4 of 5") && app.has(CUT));
    app.change(|state| state.model.page = |_| Some(Ok(())));
    app.press("Try Again");
    assert!(!app.has(CUT));
    app.changed(Ok(pages(2)));
    assert!(in_large(&app) && app.has("Page 2 of 2"));
    app.changed(Ok(pages(0)));
    assert!(!in_large(&app) && app.has("This note has no pages."));
    assert!(!app.focused().is_empty());
    app.key(Key::Escape);
    app.key(Key::Escape);
    assert_eq!(app.note(), None);
}

// The menu of a page

impl App {
    fn right_click_page(&mut self, page: &str) {
        let at = self.page_at(page).intersect(self.side(PAGES)).center();
        self.click_at(at, PointerButton::Secondary);
    }
}

#[test]
fn the_menu_of_a_page() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    app.wheel(app.side(PAGES).center(), vec2(0.0, -450.0), Modifiers::NONE);
    let wanted = [
        ("Copy Image", PageAction::Copy),
        ("Save Image...", PageAction::Save),
        ("Share...", PageAction::Share),
    ];
    for (entry, action) in wanted {
        app.right_click_page("Page 2 of 5");
        assert_eq!(app.menu(), wanted.map(|(entry, _)| entry));
        app.choose_entry(entry);
        let asked = app.asked();
        let [Action::Page(page)] = &asked[..] else {
            panic!("{asked:?}");
        };
        assert_eq!(page.action, action);
        // The file as the core has it, not the picture on the screen.
        assert_eq!(page.png.bytes(), [1]);
        assert_eq!(page.name, "Garden plan page 2.png");
        assert!(app.side(PAGES).contains(page.at));
        assert_eq!(app.focused(), PAGES);
        assert!(!format!("{page:?}").contains("Garden"), "{page:?}");
    }
    // With the keys, and from VoiceOver.
    app.keys(Modifiers::SHIFT, Key::F10);
    assert_eq!(app.menu().len(), 3);
    app.key(Key::Escape);
    assert!(app.menu().is_empty());
    assert_eq!(app.focused(), PAGES);
    let node = app.page("Page 3 of 5").unwrap();
    let id = node.accesskit_node().locate().0;
    app.window
        .event(Event::AccessKitActionRequest(ActionRequest {
            action: NodeAction::ShowContextMenu,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None,
        }));
    app.window.run();
    app.choose_entry("Copy Image");
    assert!(
        matches!(&app.asked()[..], [Action::Page(PageDo { name, .. })] if name.ends_with("page 3.png"))
    );
}

#[test]
fn the_menu_in_the_large_view_and_without_a_picture() {
    let mut model = noted(pages(5));
    model.page = |page| match page {
        1 => Some(Err(CUT)),
        2 => None,
        _ => Some(Ok(())),
    };
    let mut app = App::noted(WIDE, model);
    app.focus_pages();
    app.key(Key::Enter);
    app.click_at(Pos2::new(600.0, 400.0), PointerButton::Secondary);
    assert_eq!(app.menu().len(), 3);
    // It is about the page that shows, not about the one in the note below.
    app.key(Key::Escape);
    for _ in 0..3 {
        app.key(Key::ArrowRight);
    }
    app.keys(Modifiers::SHIFT, Key::F10);
    app.choose_entry("Copy Image");
    let asked = app.asked();
    let [Action::Page(page)] = &asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!(
        (page.png.bytes(), &*page.name),
        ([3].as_slice(), "Garden plan page 4.png")
    );
    assert_eq!(app.focused(), "Close");
    for _ in 0..3 {
        app.key(Key::ArrowLeft);
    }
    app.click_at(Pos2::new(600.0, 400.0), PointerButton::Secondary);
    // Escape is for the menu first.
    app.key(Key::Escape);
    assert!(app.menu().is_empty() && in_large(&app));
    app.keys(Modifiers::SHIFT, Key::F10);
    app.choose_entry("Share...");
    assert!(matches!(&app.asked()[..], [Action::Page(_)]));
    assert!(in_large(&app));
    for _ in 0..2 {
        app.key(Key::ArrowRight);
        app.click_at(Pos2::new(600.0, 600.0), PointerButton::Secondary);
        app.keys(Modifiers::SHIFT, Key::F10);
        assert!(app.menu().is_empty());
    }
}

/// The note goes on while the menu is open.
#[test]
fn a_menu_is_about_the_page_that_it_was_opened_for() {
    let mut app = App::noted(WIDE, noted(pages(5)));
    app.right_click_page("Page 1 of 5");
    app.wheel(
        app.side(PAGES).center(),
        vec2(0.0, -4_000.0),
        Modifiers::NONE,
    );
    app.change(|state| {
        let change = Change {
            from: PLAN.to_owned(),
            to: Some("NOTE/Note/Work/Beds.note".to_owned()),
        };
        state.model.act(|library| library.follow(&change));
    });
    app.choose_entry("Save Image...");
    let asked = app.asked();
    let [Action::Page(page)] = &asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!(
        (page.png.bytes(), &*page.name),
        ([0].as_slice(), "Garden plan page 1.png")
    );
}

/// Ink on the toned paper of the dark look.
#[test]
fn a_page_can_be_read_in_the_dark() {
    let mut app = App::new(Theme::Dark, WIDE, noted(pages(2)));
    app.window.run();
    let sheet = notedown_gui::theme::palette_for(Theme::Dark).sheet;
    let shapes = &app.window.output().shapes;
    let tints = shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Rect(shape) if shape.brush.is_some() => Some(shape.fill),
        _ => None,
    });
    let tints: Vec<_> = tints.collect();
    assert!(!tints.is_empty() && tints.iter().all(|tint| *tint == sheet));
    assert!(common::contrast(sheet, egui::Color32::BLACK) >= 7.0);
    assert!(sheet != egui::Color32::WHITE);
}

// The pictures

pub(super) fn take(name: &str, size: Vec2, model: fn() -> Model, change: impl Fn(&mut App)) {
    take_all(&mut SnapshotResults::new(), name, size, model, change);
}

pub(super) fn take_all(
    results: &mut SnapshotResults,
    name: &str,
    size: Vec2,
    model: fn() -> Model,
    change: impl Fn(&mut App),
) {
    for (theme, ending) in THEMES {
        let mut model = model();
        model.draws = strokes;
        let mut app = App::with_frames_of(0.05, theme, size, model);
        app.state.borrow_mut().ticks_ms = 50;
        change(&mut app);
        if app.state.borrow().ui.draws_a_diagram() {
            app.settle();
        }
        app.window.snapshot(format!("{name}-{ending}"));
        results.extend_harness(&mut app.window);
    }
}

fn short() -> Model {
    noted(pages(5))
}

/// The first page failed, and the second one is still drawn.
fn failed() -> Model {
    let mut view = pages(4);
    for page in &mut view.pages {
        page.landscape = true;
    }
    let mut model = garden_with(Ok(view));
    model.page_size = |_| [1872, 1404];
    model.page = |page| match page {
        0 => Some(Err(CUT)),
        1 => None,
        _ => Some(Ok(())),
    };
    model.click("Garden plan.note");
    model
}

#[test]
fn picture_of_an_open_note() {
    take("note-open", WIDE, short, |_| {});
}

#[test]
fn picture_of_a_zoomed_note() {
    take("note-zoomed", WIDE, short, |app| {
        app.press("Zoom In");
        app.press("Zoom In");
    });
}

#[test]
fn picture_of_the_large_view() {
    take("note-large", WIDE, short, |app| {
        app.focus_pages();
        app.key(Key::Enter);
    });
}

#[test]
fn picture_of_a_failed_page() {
    take("note-failed", WIDE, failed, |_| {});
}

#[test]
fn picture_of_the_menu_of_a_page() {
    take("note-menu", WIDE, short, |app| {
        app.right_click_page("Page 1 of 5")
    });
}

/// Without a text only the pages can be saved.
#[test]
fn picture_of_the_menu_of_the_head() {
    let without_text = || noted(pending(pages(5)));
    take("note-more", WIDE, without_text, |app| app.press("More"));
}

#[test]
fn picture_of_a_narrow_window() {
    let results = &mut SnapshotResults::new();
    let size = metrics::LIBRARY_MIN;
    take_all(results, "note-narrow", size, short, |_| {});
    take_all(results, "note-narrow-text", size, short, |app| {
        app.window
            .get_by_role_and_label(Role::RadioButton, "Text")
            .click();
        app.window.run();
    });
}

#[test]
fn picture_of_a_wide_window() {
    take("note-widest", vec2(1900.0, 1000.0), short, |_| {});
}

#[test]
fn picture_of_a_note_that_is_still_read() {
    take("note-waits", WIDE, || noted(pending(pages(2))), |_| {});
}
