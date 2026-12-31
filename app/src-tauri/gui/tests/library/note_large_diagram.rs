//! A diagram over the whole window: the ways into it and out of it, its zoom and its sharp picture, and
//! the menu of a diagram in the text.

use egui::CursorIcon;

use super::note_diagrams::*;
use super::note_text::page_of;
use super::notes::*;
use super::*;

const SAID: &str = "Diagram: Order seeds (new), Fill the beds";
const SHOW_LARGE: &str = "Show Large";

/// Higher than the window.
fn tall() -> String {
    let lines = (0..18).map(|n| format!("a{n}[Bed {n}] --> a{}\n", n + 1));
    format!("graph TD\n{}", lines.collect::<String>().trim_end())
}

fn app(source: &str) -> App {
    let mut app = App::noted(WIDE, noted(page_of(source)));
    app.settle();
    app
}

/// With the focus on the diagram.
fn focused(source: &str) -> App {
    let mut app = app(source);
    let before = app.painted("Before it")[0];
    app.click_text(before.center());
    app.key(Key::Tab);
    assert!(app.focused().starts_with("Diagram"), "{}", app.focused());
    app
}

impl App {
    fn is_large(&self) -> bool {
        let title = self
            .window
            .query_by_role_and_label(Role::Heading, "Diagram");
        title.is_some()
    }

    fn click_diagram(&mut self) {
        let at = self.pictures()[0].center();
        self.click_text(at);
    }

    /// Where the large picture stands.
    fn large(&self) -> Rect {
        assert!(self.is_large());
        let pictures = self.pictures();
        assert_eq!(pictures.len(), 1);
        pictures[0]
    }

    fn has_sign(&mut self, at: Pos2) -> bool {
        let texts = self.texts_after_a_rest_at(at);
        texts.iter().any(|text| text == SHOW_LARGE)
    }
}

// The ways into it and out of it

#[test]
fn a_click_shows_a_diagram_large() {
    let mut app = app(&with(SEEDS));
    let small = app.pictures()[0];
    app.window.hover_at(small.center());
    app.window.run();
    let cursor = |app: &App| app.window.output().platform_output.cursor_icon;
    assert_eq!(cursor(&app), CursorIcon::PointingHand);
    app.click_diagram();
    assert_eq!(app.focused(), "Close");
    let nodes: Vec<_> = app.nodes().filter_map(|(_, node)| node.label()).collect();
    for gone in [TEXT, "Search", "Next Page", "Previous Page"] {
        assert!(!nodes.contains(&gone), "{gone}");
    }
    assert!(nodes.contains(&SAID));
    // All of it is in view, in the middle, and not larger than twice its size.
    let large = app.large();
    assert!(app.window.ctx.content_rect().contains_rect(large));
    assert!(close_to(large.center().x, 600.0), "{large}");
    assert!(large.width() > small.width() * 1.5 && large.width() <= small.width() * 2.01);
    // Escape ends only this.
    app.key(Key::Escape);
    assert!(!app.is_large() && app.note().is_some());
    assert_eq!(app.pictures(), [small]);
    assert_eq!(app.focused(), TEXT);
    app.click_diagram();
    // Until then it can be a second click.
    app.window.run_steps(20);
    app.press("Close");
    assert!(!app.is_large());
    // Cmd+F goes to the search.
    app.click_diagram();
    cmd(&mut app.window, Key::F);
    assert!(!app.is_large());
    assert_eq!(app.focused(), "Search");
}

#[test]
fn the_keys_and_voiceover_show_it_large() {
    let mut app = focused(&with(SEEDS));
    for key in [Key::Enter, Key::Space] {
        for repeat in [false, true, true] {
            app.window.event(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers: Modifiers::NONE,
            });
            app.window.run();
        }
        assert!(app.is_large(), "{key:?}");
        assert_eq!(app.focused(), "Close");
        app.key(Key::Escape);
        // The focus comes back to it.
        assert!(!app.is_large());
        assert_eq!(app.focused(), SAID);
    }
    let node = app.window.get_by_role_and_label(Role::Image, SAID);
    node.click_accesskit();
    app.window.run();
    assert!(app.is_large());
}

#[test]
fn a_click_that_means_something_else_shows_nothing_large() {
    let mut app = app(&with(SEEDS));
    let picture = app.pictures()[0];
    let before = app.painted("Before it")[0];
    // A drag marks, also one that begins and ends in it.
    app.mark(picture.left_center(), picture.center());
    assert!(!app.is_large());
    assert_eq!(app.copy().as_deref(), Some(SEEDS));
    // With Shift it goes on from the last click.
    app.click_text(before.left_center());
    app.click_with(picture.center(), Modifiers::SHIFT);
    assert!(!app.is_large());
    assert!(app.copy().unwrap().contains(SEEDS));
    // A right click, also the one with Ctrl, opens the menu. The click beside it closes it.
    app.click_with(picture.center(), Modifiers::CTRL);
    assert!(!app.is_large() && !app.menu().is_empty());
    app.click_text(picture.left_top() + vec2(3.0, 3.0));
    assert!(!app.is_large() && app.menu().is_empty());
    app.window.run_steps(20);
    app.click_diagram();
    assert!(app.is_large());
}

#[test]
fn the_bar_below_a_wide_one_only_scrolls() {
    let wide = "sequenceDiagram\nAnna->>Ben: a\nBen->>Carl: b\nCarl->>Dora: c\nDora->>Emil: d";
    let mut app = app(&with(wide));
    let place = app.diagrams()[0].1;
    let bar = place.left_bottom() + vec2(30.0, -2.0);
    let before = app.pictures()[0];
    app.mark(bar, bar + vec2(60.0, 0.0));
    assert!(!app.is_large());
    assert!(app.pictures()[0].left() < before.left() - 20.0);
    // Nor does the empty part right of a small one, or above.
    let mut app = self::app(&with(SEEDS));
    let picture = app.pictures()[0];
    app.click_text(picture.right_center() + vec2(40.0, 0.0));
    app.click_text(picture.center_top() - vec2(0.0, 6.0));
    assert!(!app.is_large());
}

/// The first click opens it, and the second one is not for what stands there then.
#[test]
fn the_second_click_does_nothing() {
    let mut app = app(&with(SEEDS));
    app.click_diagram();
    let close = app
        .window
        .get_by_role_and_label(Role::Button, "Close")
        .rect()
        .center();
    app.key(Key::Escape);
    app.window.run_steps(20);
    // As if the button came below the pointer.
    let at = app.pictures()[0].center();
    app.window.event(Event::PointerMoved(at));
    for (at, pressed) in [(at, true), (at, false), (close, true), (close, false)] {
        app.window.event(Event::PointerMoved(at));
        app.window.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        app.window.step();
    }
    app.window.run_steps(20);
    assert!(app.is_large());
    app.click_at(close, PointerButton::Primary);
    assert!(!app.is_large());
    // Nor does the second click on the button open it again.
    app.window.run_steps(20);
    app.double_click_at(at);
    assert!(app.is_large());
    app.key(Key::Escape);
    assert_eq!(app.copy(), None);
}

#[test]
fn a_click_takes_the_marks_away() {
    let mut app = App::noted(
        WIDE,
        super::note_text::found(&with(SEEDS), "beds", "Fill the beds"),
    );
    app.settle();
    assert_eq!(app.found_parts().len(), 1);
    app.click_diagram();
    app.key(Key::Escape);
    assert!(app.found_parts().is_empty());
    let before = app.painted("Before it")[0];
    app.mark(before.left_center(), before.right_center());
    assert!(app.copy().is_some());
    app.click_diagram();
    app.key(Key::Escape);
    assert_eq!(app.copy(), None);
}

/// Without a picture there is nothing to show.
#[test]
fn one_without_a_picture_has_no_large_view() {
    let mut app = just_opened(&with(&slow()));
    let place = app.diagrams()[0].1;
    app.double_click_at(place.center_top() + vec2(0.0, 20.0));
    assert!(!app.is_large());
    assert_eq!(app.copy(), None);
    let mut app = self::app(&with("mindmap\n  Garden"));
    let line = app.painted("mindmap")[0];
    app.click_text(line.center());
    assert!(!app.is_large());
    app.click_at(line.center(), PointerButton::Secondary);
    assert_eq!(app.menu(), ["Select All"]);
}

/// Another text around it is no reason to lose the place in it.
#[test]
fn it_stays_when_the_note_changes_around_it() {
    let mut app = focused(&with(&tall()));
    app.key(Key::Enter);
    app.settle();
    for _ in 0..6 {
        cmd(&mut app.window, Key::Plus);
    }
    app.wheel(Pos2::new(600.0, 400.0), vec2(0.0, -700.0), Modifiers::NONE);
    app.settle();
    let (before, cards) = (app.large(), app.on_the_card());
    let changed = format!("Now\n\n- one\n- two\n\n{}", with(&tall()));
    app.changed(Ok(page_of(&changed)));
    app.window.run_steps(3);
    assert_eq!(app.large(), before);
    app.settle();
    assert_eq!(app.large(), before);
    assert_eq!(app.on_the_card(), cards);
    assert_eq!(app.focused(), "Close");
    // The keys go on from the diagram, which is another part of the text now.
    app.key(Key::Escape);
    assert!(!app.is_large());
    assert!(app.focused().starts_with("Diagram"), "{}", app.focused());
    assert!(!app.painted("Now").is_empty());
}

/// The same diagram can stand in two places.
#[test]
fn the_focus_comes_back_to_the_right_one() {
    let twice = format!("{}\n\n{}", with(SEEDS), with(SEEDS));
    let mut app = focused(&twice);
    app.key(Key::Tab);
    let id = |app: &App| app.window.ctx.memory(|memory| memory.focused());
    let second = id(&app);
    assert_eq!(app.focused(), SAID);
    app.key(Key::Enter);
    app.changed(Ok(page_of(&format!("{twice}\n\nMore"))));
    app.settle();
    app.key(Key::Escape);
    assert_eq!(app.focused(), SAID);
    assert_eq!(id(&app), second);
}

#[test]
fn it_closes_when_the_diagram_changes_or_goes() {
    let other = SEEDS.replace("Fill", "Water");
    for text in [with(&other), "Before it\n\nAfter it".to_owned()] {
        let mut app = app(&with(SEEDS));
        app.click_diagram();
        app.settle();
        // Also when the text around it changed before.
        app.changed(Ok(page_of(&format!("Now\n\n{}", with(SEEDS)))));
        app.settle();
        assert!(app.is_large());
        app.changed(Ok(page_of(&text)));
        app.settle();
        assert!(!app.is_large() && app.note().is_some());
        assert!(!app.focused().is_empty());
        assert_eq!(app.on_the_card().len(), usize::from(text.contains("Water")));
    }
}

#[test]
fn it_closes_with_the_note() {
    let mut app = app(&with(SEEDS));
    app.click_diagram();
    assert!(app.is_large());
    app.change(|state| state.model.act(|library| library.close_note()));
    app.window.run_steps(3);
    assert!(!app.is_large());
    assert!(app.on_the_card().is_empty() && !app.draws());
}

// Its picture and its zoom

#[test]
fn it_gets_a_sharp_picture_and_leaves_none() {
    let mut app = app(&with(SEEDS));
    let small = app.on_the_card();
    app.click_diagram();
    // The one of the text is there until then.
    assert_eq!(app.pictures().len(), 1);
    app.settle();
    let is_sharp = |app: &App| {
        let wide = (app.large().width() * 2.0).round() as usize;
        let mut all = app.on_the_card().into_iter();
        all.any(|size| size[0].abs_diff(wide) <= 1)
    };
    assert!(is_sharp(&app), "{:?} {}", app.on_the_card(), app.large());
    let whole = app.large();
    app.press("Zoom In");
    app.settle();
    assert!(close_to(app.large().width(), whole.width() * 1.25));
    assert!(is_sharp(&app), "{:?}", app.on_the_card());
    // Never more than two: the one of the text and this one.
    assert_eq!(app.on_the_card().len(), 2);
    assert!(!app.asks_again());
    app.key(Key::Escape);
    app.window.run_steps(3);
    assert_eq!(app.on_the_card(), small);
    assert!(!app.draws());
}

/// The largest zoom has not more pixels than a picture can have.
#[test]
fn a_large_picture_has_its_limits() {
    let mut app = app(&with(
        "sequenceDiagram\nMia->>Door: open\nDoor-->>Mia: light on\nMia->>Mia: look",
    ));
    app.click_diagram();
    app.settle();
    let mut most = 0;
    for _ in 0..5 {
        cmd(&mut app.window, Key::Plus);
        app.settle();
        let sizes = app.on_the_card();
        assert!(sizes.iter().flatten().all(|side| *side <= 2_048));
        most = sizes.iter().map(|[wide, high]| wide * high).max().unwrap();
        assert!(most <= 4_000_000, "{sizes:?}");
    }
    assert!(most > 1_000_000, "{most}");
}

#[test]
fn it_has_the_zoom_of_the_pages() {
    let mut app = focused(&with(SEEDS));
    app.key(Key::Enter);
    let whole = app.large();
    for (key, step) in [
        (Key::Plus, 1.25),
        (Key::Equals, 1.5),
        (Key::Minus, 1.25),
        (Key::Num0, 1.0),
        (Key::Minus, 1.0),
    ] {
        cmd(&mut app.window, key);
        assert!(
            close_to(app.large().width(), whole.width() * step),
            "{key:?}"
        );
    }
    for _ in 0..5 {
        cmd(&mut app.window, Key::Plus);
    }
    // What is wider or higher than the window scrolls, with the wheel and the keys.
    let top = app.large().top();
    app.key(Key::ArrowDown);
    app.window.run_steps(10);
    let lower = app.large().top();
    assert!(lower < top, "{top} {lower}");
    app.key(Key::End);
    app.window.run_steps(10);
    let end = app.large();
    assert!(end.bottom() < 760.0 && end.top() < lower, "{end}");
    app.key(Key::Home);
    app.window.run_steps(10);
    let first = app.large();
    assert!(
        first.top() > metrics::TOP_BAR && first.top() < 90.0,
        "{first}"
    );
    app.wheel(Pos2::new(600.0, 400.0), vec2(0.0, -200.0), Modifiers::NONE);
    assert!(app.large().top() < first.top() - 100.0);
    assert_eq!(app.focused(), "Close");
    // What is below the pointer stays there.
    app.press("Whole Diagram");
    let at = app.large().left_top() + vec2(30.0, 30.0);
    app.pinch(at, 3.0);
    assert!(app.large().contains(at));
    // The next one starts anew.
    app.key(Key::Escape);
    app.key(Key::Enter);
    assert_eq!(app.large(), whole);
}

/// A long or a wide one is small when all of it is in view.
#[test]
fn it_gets_larger_than_in_the_text() {
    let names = |n: usize| format!("P{n}->>P{}: go\n", n + 1);
    let wide = (0..9).map(names).collect::<String>();
    let wide = format!("sequenceDiagram\n{}", wide.trim_end());
    for (source, least) in [(tall(), 400), (wide, 300)] {
        let mut app = app(&with(&source));
        let small = app.pictures()[0];
        // Its middle is out of view.
        app.click_text(small.left_top() + vec2(20.0, 20.0));
        let small = small.size();
        app.settle();
        let whole = app.large().size();
        assert!(whole.max_elem() < small.max_elem() * 0.8, "{whole} {small}");
        let mut before = whole.x;
        for step in 0..20 {
            cmd(&mut app.window, Key::Plus);
            let now = app.large().width();
            // As with the pages no step is a jump.
            assert!(now <= before * 1.51, "{step}: {before} {now}");
            before = now;
        }
        let size = app.large().size();
        assert!(
            size.x >= small.x * 2.0 && size.x < small.x * 3.1,
            "{size} {small}"
        );
        // The keys and the buttons have the same end, and it is a round one.
        let node = app.node(Role::Button, "Zoom In");
        assert!(node.is_disabled());
        let shown = app.node(Role::Button, "Whole Diagram").value().unwrap();
        let shown: u32 = shown.trim_end_matches('%').parse().unwrap();
        assert!(shown >= least && shown.is_multiple_of(100), "{shown}");
        assert!(close_to(size.x / whole.x, shown as f32 / 100.0));
        app.pinch(Pos2::new(600.0, 400.0), 1.5);
        assert!(close_to(app.large().width(), size.x));
        cmd(&mut app.window, Key::Minus);
        assert!(app.large().width() < size.x);
        assert!(!app.node(Role::Button, "Zoom In").is_disabled());
        // A larger window shows more of it, so the end comes earlier.
        cmd(&mut app.window, Key::Plus);
        app.window.set_size(WIDE * 2.0);
        app.window.run_steps(3);
        let most = (whole.x * 6.3).max(small.x * 3.1);
        assert!(app.large().width() < most);
        assert!(app.node(Role::Button, "Zoom In").is_disabled());
    }
}

/// Also when it has another arrangement there, whose own size in the text would be a smaller one.
#[test]
fn its_words_get_larger_than_in_the_text() {
    let one = app(&with("graph LR\na1[Bed 1]")).pictures()[0].height();
    let row = |count: usize| {
        (2..count)
            .map(|n| format!(" --> a{n}[Bed {n}]"))
            .collect::<String>()
    };
    for count in 8..16 {
        let mut app = app(&with(&format!("graph LR\na1[Bed 1]{}", row(count))));
        let small = app.pictures()[0];
        app.click_text(small.left_top() + vec2(20.0, 20.0));
        app.settle();
        for _ in 0..20 {
            cmd(&mut app.window, Key::Plus);
        }
        let large = app.large().size();
        println!("{count}: {small} {large} {one}");
        if large.x > large.y * 8.0 {
            assert!(large.y >= one * 1.98, "{count}: {large} {one}");
        }
    }
}

/// What it was laid out for is no reason to draw it once more.
#[test]
fn it_is_drawn_once() {
    let mut app = app(&with(LITTLE));
    app.click_diagram();
    // Until the thread that draws it has answered, however busy the Mac is. A second picture would come
    // after that.
    let start = std::time::Instant::now();
    while app.on_the_card().len() < 2 {
        assert!(start.elapsed().as_secs() < 60, "a diagram does not end");
        std::thread::sleep(std::time::Duration::from_millis(1));
        app.window.step();
    }
    app.window.step();
    assert_eq!(app.on_the_card().len(), 2);
    assert!(!app.draws());
    // Nor is another zoom, when there are no more pixels for it.
    let mut app = self::app(&with(&tall()));
    let top = app.pictures()[0].left_top();
    app.click_text(top + vec2(20.0, 20.0));
    for _ in 0..6 {
        cmd(&mut app.window, Key::Plus);
    }
    app.settle();
    cmd(&mut app.window, Key::Minus);
    app.window.step();
    assert!(!app.draws());
}

#[test]
fn it_is_drawn_again_in_the_colours_of_another_look() {
    let mut app = app(&with(SEEDS));
    app.click_diagram();
    app.settle();
    let before = app.large();
    assert!(!app.draws());
    app.window.ctx.set_theme(Theme::Dark);
    app.window.run_steps(2);
    assert!(app.draws());
    app.settle();
    assert!(!app.draws());
    assert_eq!(app.large(), before);
}

/// It has the whole window, so it is laid out for that and not for the side with the text.
#[test]
fn it_is_laid_out_for_the_window() {
    let mut app = app(&with(LITTLE));
    let small = app.pictures()[0].size();
    app.click_diagram();
    app.settle();
    let large = app.large().size();
    assert!(
        large.x / large.y > small.x / small.y * 1.2,
        "{small} {large}"
    );
    // Its zoom has the same arrangement.
    cmd(&mut app.window, Key::Plus);
    app.settle();
    let zoomed = app.large().size();
    assert!(close_to(zoomed.x, large.x * 1.25) && close_to(zoomed.y, large.y * 1.25));
    // A window that is high has another one.
    app.window.set_size(vec2(500.0, 900.0));
    app.settle();
    let high = app.large().size();
    assert!(high.x / high.y < large.x / large.y / 1.2, "{large} {high}");
    app.window.set_size(WIDE);
    app.settle();
    // The one in the text stays as it is.
    app.key(Key::Escape);
    app.settle();
    assert_eq!(app.pictures()[0].size(), small);
}

/// What the user saw is still there after it.
#[test]
fn the_text_keeps_its_place() {
    let source = format!(
        "{}{}\n\n{}",
        lines(40, "Top"),
        with(SEEDS),
        lines(40, "Row")
    );
    let mut app = app(&source);
    app.wheel(
        app.side(TEXT).center(),
        vec2(0.0, -1_300.0),
        Modifiers::NONE,
    );
    app.settle();
    let before = app.pictures()[0];
    let pages = app.side(PAGES);
    app.click_diagram();
    app.settle();
    app.key(Key::Escape);
    app.window.run_steps(5);
    assert_eq!(app.pictures(), [before]);
    assert_eq!(app.side(PAGES), pages);
    // Also when the window had another size meanwhile.
    app.click_diagram();
    app.window.set_size(WIDE - vec2(0.0, 200.0));
    app.window.run_steps(3);
    app.window.set_size(WIDE);
    app.window.run_steps(3);
    app.key(Key::Escape);
    app.settle();
    assert_eq!(app.pictures(), [before]);
}

// The sign and the menu

#[test]
fn a_sign_says_that_it_gets_large() {
    let mut app = app(&with(SEEDS));
    let picture = app.pictures()[0];
    // The tooltip is for the sign, which stands in the upper right corner.
    assert!(!app.has_sign(picture.center()));
    let sign = picture.right_top() + vec2(-14.0, 14.0);
    assert!(app.has_sign(sign));
    app.click_text(sign);
    assert!(app.is_large());
    let mut app = self::app(&with(SEEDS));
    let node = app.node(Role::Image, SAID);
    assert_eq!(node.tooltip(), Some(SHOW_LARGE));
    assert!(!app.has_sign(app.painted("After it")[0].center()));
}

#[test]
fn the_menu_of_a_diagram() {
    let mut app = app(&with(SEEDS));
    let at = app.pictures()[0].center();
    let entries = ["Show Large", "Copy Source", "Select All"];
    app.click_at(at, PointerButton::Secondary);
    assert_eq!(app.menu(), entries);
    app.window
        .get_by_role_and_label(Role::MenuItem, "Copy Source")
        .click();
    let mut copied = None;
    for _ in 0..4 {
        app.window.step();
        copied = copied.or(app.copied());
    }
    assert_eq!(copied.as_deref(), Some(SEEDS));
    assert!(!app.is_large());
    app.click_at(at, PointerButton::Secondary);
    app.choose_entry("Show Large");
    assert!(app.is_large());
    app.key(Key::Escape);
    // The one of the text has not changed.
    let line = app.painted("Before it")[0];
    app.click_at(line.center(), PointerButton::Secondary);
    assert_eq!(app.menu(), ["Select All"]);
    app.key(Key::Escape);
    // With something marked it can be copied here too.
    app.mark(line.left_center(), line.right_center());
    app.click_at(at, PointerButton::Secondary);
    assert_eq!(
        app.menu(),
        ["Show Large", "Copy Source", "Copy", "Select All"]
    );
}

#[test]
fn the_menu_of_a_diagram_with_the_keys() {
    let mut app = focused(&with(SEEDS));
    app.keys(Modifiers::SHIFT, Key::F10);
    assert_eq!(app.menu(), ["Show Large", "Copy Source", "Select All"]);
    app.key(Key::Escape);
    assert!(app.menu().is_empty() && app.note().is_some());
    assert_eq!(app.focused(), SAID);
    app.keys(Modifiers::SHIFT, Key::F10);
    app.key(Key::Enter);
    app.window.run_steps(4);
    assert!(app.is_large());
    app.key(Key::Escape);
    assert_eq!(app.focused(), SAID);
}

// Pictures

const LITTLE: &str = "graph TD\nA[Sow] --> B{Warm?}\nB -->|yes| C[Water]\nB -->|no| D[Wait]";

#[test]
fn picture_of_a_large_diagram() {
    let model = || noted(page_of(&with(LITTLE)));
    take("note-diagram-large", WIDE, model, |app| {
        app.settle();
        app.click_diagram();
        app.settle();
        app.window.remove_cursor();
        app.window.run_steps(10);
    });
}

#[test]
fn picture_of_the_sign_on_a_diagram() {
    let model = || noted(page_of(&with(LITTLE)));
    let mut results = SnapshotResults::new();
    take_all(&mut results, "note-diagram-sign", WIDE, model, |app| {
        app.settle();
        let at = app.pictures()[0].right_top() + vec2(-14.0, 14.0);
        assert!(app.has_sign(at));
    });
    take_all(&mut results, "note-diagram-focus", WIDE, model, |app| {
        app.settle();
        let before = app.painted("Before it")[0];
        app.click_text(before.center());
        app.key(Key::Tab);
        app.window.remove_cursor();
        app.window.run_steps(10);
    });
}
