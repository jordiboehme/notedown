//! The diagrams in the text of the open note: their pictures, what stands there without one, marking and
//! copying, what a search found, and that their thread ends.

use std::time::Instant;

use notedown_app_model::library::Library;
use notedown_app_model::place::Block;

use super::note_text::{found, page_of};
use super::notes::*;
use super::*;

const NOT_DRAWN: &str = "This diagram cannot be drawn.";
pub(super) const SEEDS: &str = "graph TD\nA[Order seeds (new)] --> B[Fill the beds]";

/// A diagram between two lines.
pub(super) fn with(source: &str) -> String {
    format!("Before it\n\n```mermaid\n{source}\n```\n\nAfter it")
}

/// A paragraph for each number.
pub(super) fn lines(count: usize, name: &str) -> String {
    (0..count).map(|n| format!("{name} {n}\n\n")).collect()
}

/// It takes some time: it is almost as long as it may be.
pub(super) fn slow() -> String {
    format!("sequenceDiagram\n{}", "A->>B: hello\n".repeat(1_500))
}

/// Its picture is higher than its source, and takes a moment.
fn tall() -> String {
    let lines = (0..60).map(|n| format!("a{n}[Bed {n}] --> a{}\n", n + 1));
    format!("graph TD\n{}", lines.collect::<String>().trim_end())
}

fn app(source: &str) -> App {
    let mut app = App::noted(WIDE, noted(page_of(source)));
    app.settle();
    app
}

/// Before any thread can have ended.
pub(super) fn just_opened(source: &str) -> App {
    let model = garden_with(Ok(page_of(source)));
    let mut app = App::with_frames_of(0.05, Theme::Light, WIDE, model);
    app.state.borrow_mut().ticks_ms = 50;
    app.state.borrow_mut().model.click("Garden plan.note");
    app.window.step();
    app
}

impl App {
    /// What VoiceOver says of the diagrams that are in view, and where they are.
    pub(super) fn diagrams(&self) -> Vec<(String, Rect)> {
        let images = self
            .window
            .query_all(by().predicate(|node| node.role() == Role::Image));
        let images = images.map(|node| {
            let name = node.accesskit_node().label().unwrap_or_default();
            (name, node.rect())
        });
        images
            .filter(|(name, _)| name.starts_with("Diagram"))
            .collect()
    }

    /// Where their pictures are painted.
    pub(super) fn pictures(&self) -> Vec<Rect> {
        let textures = self.window.ctx.tex_manager();
        let shapes = &self.window.output().shapes;
        let places = shapes.iter().filter_map(|shape| {
            let textures = textures.read();
            let meta = textures.meta(shape.shape.texture_id())?;
            (meta.name == "diagram").then(|| shape.shape.visual_bounding_rect())
        });
        places.collect()
    }

    /// How many pixels their pictures have on the graphics card.
    pub(super) fn on_the_card(&self) -> Vec<[usize; 2]> {
        let textures = self.window.ctx.tex_manager();
        let textures = textures.read();
        let all = textures.allocated();
        let all = all.filter(|(_, meta)| meta.name == "diagram");
        all.map(|(_, meta)| meta.resolution).collect()
    }

    pub(super) fn draws(&self) -> bool {
        self.state.borrow().ui.draws_a_diagram()
    }

    fn top_of(&self, text: &str) -> f32 {
        self.painted(text)[0].top()
    }
}

// How it looks

#[test]
fn a_diagram_is_a_picture() {
    let app = app(&with(SEEDS));
    let pictures = app.pictures();
    let [picture] = pictures[..] else {
        panic!("{pictures:?}");
    };
    // In the place between the two lines, and as far to the left as they.
    let (before, after) = (app.painted("Before it")[0], app.painted("After it")[0]);
    assert!((picture.left() - before.left()).abs() < 0.5);
    let gaps = [
        picture.top() - before.bottom(),
        after.top() - picture.bottom(),
    ];
    assert!(gaps.iter().all(|gap| (8.0..20.0).contains(gap)), "{gaps:?}");
    // As large as it was drawn.
    assert!(
        picture.width() > 150.0 && picture.width() < 456.0,
        "{picture}"
    );
    assert!(!app.has("graph TD") && !app.has(NOT_DRAWN));
    assert!(!app.asks_again());
    let said = app.diagrams();
    assert_eq!(said[0].0, "Diagram: Order seeds (new), Fill the beds");
}

#[test]
fn until_it_is_there_its_place_is_empty() {
    let mut app = just_opened(&with(&slow()));
    assert!(app.draws());
    assert!(app.pictures().is_empty() && !app.has("sequenceDiagram") && !app.has(NOT_DRAWN));
    assert_eq!(app.diagrams()[0].0, "Diagram");
    // Nothing is drawn for nothing while the thread works.
    app.window.run();
    if app.draws() {
        assert!(!app.asks_again());
    }
}

#[test]
fn one_that_cannot_be_drawn_shows_its_source() {
    for source in [
        "graph TD\nBuy bread and milk, then go home.",
        "mindmap\n  Garden",
    ] {
        let mut app = app(&with(source));
        let first = source.lines().next().unwrap();
        let (line, code) = (app.painted(NOT_DRAWN)[0], app.painted(first)[0]);
        let before = app.painted("Before it")[0];
        assert!(
            line.top() > before.bottom() && line.bottom() < code.top(),
            "{line} {code}"
        );
        assert!(app.painted("After it")[0].top() > code.bottom());
        assert!(app.pictures().is_empty() && app.diagrams().is_empty());
        {
            let mut labels = app.nodes().filter(|(_, node)| node.role() == Role::Label);
            assert!(labels.any(|(_, node)| node.value() == Some(NOT_DRAWN)));
        }
        // It is not tried again, also not in other colours.
        for _ in 0..20 {
            app.window.step();
            assert!(!app.draws());
        }
        app.window.run();
        assert!(!app.asks_again());
        app.window.ctx.set_theme(Theme::Dark);
        app.window.run_steps(3);
        assert!(!app.draws());
    }
}

#[test]
fn a_block_of_code_stays_code() {
    let app = app("```\ngraph TD\nA --> B\n```\n\n```rust\ngraph TD\n```");
    assert_eq!(app.painted("graph TD").len(), 2);
    assert!(app.pictures().is_empty() && !app.has(NOT_DRAWN));
}

#[test]
fn the_markdown_shows_the_source() {
    let mut app = app(&with(SEEDS));
    let place = app.pictures()[0];
    app.toggle_markdown();
    app.settle();
    assert!(app.has("graph TD") && app.pictures().is_empty());
    assert!(app.on_the_card().is_empty() && !app.draws());
    app.toggle_markdown();
    // Its height is still known.
    let after = app.top_of("After it");
    app.settle();
    assert_eq!(app.top_of("After it"), after);
    assert_eq!(app.pictures(), [place]);
}

#[test]
fn a_wide_one_scrolls_in_its_own_place() {
    let source =
        &with("sequenceDiagram\nAnna->>Ben: a\nBen->>Carl: b\nCarl->>Dora: c\nDora->>Emil: d");
    let mut app = app(source);
    let (picture, side) = (app.pictures()[0], app.side(TEXT));
    assert!(picture.right() > side.right(), "{picture} {side}");
    let place = app.diagrams()[0].1;
    assert!(side.contains_rect(place));
    // There is room for the bar below it.
    assert!(place.bottom() - picture.bottom() > 8.0);
    let after = app.painted("After it");
    app.wheel(place.center(), vec2(-5_000.0, 0.0), Modifiers::NONE);
    let end = app.pictures()[0];
    assert!((end.right() - place.right()).abs() < 1.0, "{end} {place}");
    assert_eq!(app.painted("After it"), after);
    // The arrows scroll it too.
    app.click_text(after[0].center());
    app.key(Key::ArrowLeft);
    assert!(app.pictures()[0].left() > end.left() + 20.0);
}

#[test]
fn it_is_drawn_again_for_another_look_and_width() {
    let mut app = app(&with(SEEDS));
    let light = app.on_the_card();
    app.window.ctx.set_theme(Theme::Dark);
    // The old one stays until the new one is there.
    let mut was_drawn = false;
    for _ in 0..300 {
        app.window.step();
        assert_eq!(app.pictures().len(), 1);
        was_drawn |= app.draws();
        if was_drawn && !app.draws() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(was_drawn);
    assert_eq!(app.on_the_card(), light);
    // And on a screen with other pixels.
    assert_eq!(app.window.ctx.pixels_per_point(), 2.0);
    app.window.ctx.set_pixels_per_point(1.0);
    app.window.run_steps(2);
    app.settle();
    assert_eq!(app.on_the_card(), [light[0].map(|side| side / 2)]);
}

/// In a narrow window it has less room.
#[test]
fn it_is_laid_out_for_its_room() {
    let source = with("graph LR\nA[Sow the seeds] --> B[Water them] --> C[Wait]");
    let wide = app(&source).pictures()[0];
    let mut app = App::noted(vec2(420.0, 600.0), noted(page_of(&source)));
    choose_side(&mut app, "Text");
    app.settle();
    let narrow = app.pictures()[0];
    assert!(narrow != wide, "{narrow} {wide}");
}

#[test]
fn the_same_one_twice_is_drawn_once() {
    let app = app(&format!(
        "{}\n\n> ```mermaid\n> {}\n> ```",
        with(SEEDS),
        SEEDS.replace('\n', "\n> ")
    ));
    assert_eq!(app.pictures().len(), 2);
    assert_eq!(app.on_the_card().len(), 1);
}

/// Each place gets the height of the picture.
#[test]
fn the_same_one_twice_has_its_room_twice() {
    let source = "graph TD\na[Sow] --> b[Water] --> c[Wait]";
    let mut app = just_opened(&format!("{}\n\n{}", with(source), with(source)));
    app.settle();
    let (pictures, after) = (app.pictures(), app.painted("After it"));
    assert_eq!((pictures.len(), after.len()), (2, 2));
    assert_eq!(pictures[0].size(), pictures[1].size());
    for (picture, after) in pictures.iter().zip(after) {
        let gap = after.top() - picture.bottom();
        assert!((8.0..20.0).contains(&gap), "{picture} {after}");
    }
}

/// The line of a quote takes a part of the room.
#[test]
fn one_in_a_quote_has_less_room() {
    let source = "sequenceDiagram\nMia->>Door: open";
    let alone = app(&with(source)).pictures()[0];
    let quote = app(&format!(
        "> ```mermaid\n> {}\n> ```",
        source.replace('\n', "\n> ")
    ));
    let in_quote = quote.pictures()[0];
    assert!(in_quote.left() > alone.left() + 8.0, "{in_quote} {alone}");
    // Both end where the lines of the text end.
    assert!(
        (in_quote.right() - alone.right()).abs() < 1.0,
        "{in_quote} {alone}"
    );
    assert_eq!(quote.diagrams()[0].1.right(), in_quote.right());
}

#[test]
fn nothing_is_drawn_while_the_pages_are_shown() {
    let mut app = App::noted(vec2(420.0, 600.0), noted(page_of(&with(SEEDS))));
    for _ in 0..10 {
        app.window.step();
        assert!(!app.draws());
    }
    assert!(app.on_the_card().is_empty());
    choose_side(&mut app, "Text");
    app.settle();
    assert_eq!(app.on_the_card().len(), 1);
}

/// While a side is dragged the picture is stretched, and it gets sharp when that ends.
#[test]
fn it_is_stretched_until_the_width_rests() {
    let source = "sequenceDiagram\nMia->>Door: open";
    let model = garden_with(Ok(page_of(&with(source))));
    let mut app = App::with_frames_of(0.02, Theme::Light, WIDE, model);
    app.state.borrow_mut().model.click("Garden plan.note");
    app.settle();
    let (first, card) = (app.pictures()[0], app.on_the_card());
    let mut last = first.width();
    for step in 1..20 {
        app.window.set_size(WIDE - vec2(4.0 * step as f32, 0.0));
        app.window.step();
        assert_eq!(app.on_the_card(), card);
        let picture = app.pictures()[0];
        assert!(picture.width() < last, "{picture}");
        let shape = first.width() / first.height() * picture.height() / picture.width();
        assert!((shape - 1.0).abs() < 0.02, "{first} {picture}");
        let gap = app.top_of("After it") - picture.bottom();
        assert!((8.0..20.0).contains(&gap), "{gap}");
        last = picture.width();
    }
    // It has not begun before 200 ms are over, and it asks for that frame only.
    app.window.run_steps(5);
    assert!(app.on_the_card() == card && !app.asks_again());
    app.settle();
    let wide = app.pictures()[0].width();
    assert_eq!(app.on_the_card()[0][0] as f32, wide * 2.0);
    assert!((wide - last).abs() < 1.0);
    assert!(!app.asks_again() && !app.draws());
}

// Nothing jumps

#[test]
fn a_picture_above_the_view_moves_nothing() {
    let source = format!("{}\n\n{}", with(&tall()), lines(80, "Row"));
    let view = page_of(&source);
    let mut blocks = view.pages[0].blocks.iter();
    let hit = Block {
        page: view.pages[0].page_id.clone(),
        block: blocks.find(|one| one.text == "Row 12").unwrap().id.clone(),
    };
    let model = garden_with(Ok(view));
    let mut app = App::with_frames_of(0.05, Theme::Light, WIDE, model);
    app.window.input_mut().max_texture_side = Some(16_384);
    let open = |library: &mut Library| library.open_note(PLAN, Some(hit));
    app.state.borrow_mut().model.act(open);

    app.window.step();
    assert!(app.draws(), "too slow to see it");
    let before = app.top_of("Row 20");
    while app.draws() {
        app.window.step();
        assert!((app.top_of("Row 20") - before).abs() < 1.0);
    }
    app.settle();
    assert!((app.top_of("Row 20") - before).abs() < 1.0);

    app.wheel(app.side(TEXT).center(), vec2(0.0, 600.0), Modifiers::NONE);
    assert!(app.pictures()[0].height() > 5_000.0);
}

/// Its end is in view and its beginning is not: what is below it stays.
#[test]
fn a_picture_that_is_cut_moves_nothing_below_it() {
    let source = format!(
        "{}{}\n\n{}",
        lines(9, "Top"),
        with(&tall()),
        lines(80, "Row")
    );
    let model = garden_with(Ok(page_of(&source)));
    let mut app = App::with_frames_of(0.05, Theme::Light, WIDE, model);
    app.window.input_mut().max_texture_side = Some(16_384);
    app.state.borrow_mut().model.click("Garden plan.note");
    app.window.step();
    app.window
        .event(Event::PointerMoved(app.side(TEXT).center()));
    let lines = 61.0 * 20.0;
    app.window.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -lines),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    app.window.run_steps(12);
    assert!(app.draws(), "too slow to see it");
    let (before, side) = (app.top_of("After it"), app.side(TEXT));
    assert!(
        (side.top() + 20.0..side.bottom()).contains(&before),
        "{before}"
    );
    app.settle();
    assert!((app.top_of("After it") - before).abs() < 1.0);
    assert!(app.pictures()[0].height() > 5_000.0);
}

/// Where the text begins, the picture has nothing to stay behind for.
#[test]
fn a_picture_in_view_leaves_what_is_above_it() {
    let source = with(&format!(
        "graph TD\n{}",
        lines(9, "a --> b").replace("\n\n", "\n")
    ));
    let mut app = just_opened(&source);
    let before = app.top_of("Before it");
    app.settle();
    assert_eq!(app.top_of("Before it"), before);
}

// The thread and the memory

#[test]
fn closing_the_note_ends_the_work() {
    let mut app = just_opened(&with(&slow()));
    assert!(app.draws());
    app.change(|state| state.model.act(|library| library.close_note()));
    assert_eq!(app.note(), None);
    assert!(!app.draws() && !app.asks_again());
    // The next one does not wait for the end of the first.
    let start = Instant::now();
    assert_eq!(self::app(&with(SEEDS)).pictures().len(), 1);
    assert!(start.elapsed().as_secs_f32() < 8.0);
    assert!(app.on_the_card().is_empty());
}

#[test]
fn a_changed_note_drops_what_is_drawn() {
    let mut app = just_opened(&with(&slow()));
    app.changed(Ok(page_of(&with(SEEDS))));
    app.settle();
    assert_eq!(app.pictures().len(), 1);
    assert_eq!(app.on_the_card().len(), 1);
}

#[test]
fn only_pictures_near_the_view_are_kept() {
    let many: String = (0..50)
        .map(|n| {
            format!(
                "{}\n\n{}",
                with(&format!("graph TD\nA[Box {n}] --> B")),
                lines(9, "Row")
            )
        })
        .collect();
    let mut app = app(&many);
    let mut most = 0;
    for _ in 0..25 {
        assert!(!app.pictures().is_empty());
        app.wheel(app.side(TEXT).center(), vec2(0.0, -900.0), Modifiers::NONE);
        app.settle();
        most = most.max(app.on_the_card().len());
    }
    assert!((2..16).contains(&most), "{most}");
    for _ in 0..3 {
        app.change(|state| state.model.act(|library| library.close_note()));
        app.window.run_steps(2);
        assert!(app.on_the_card().is_empty());
        app.change(|state| state.model.click("Garden plan.note"));
        app.settle();
        assert!((1..16).contains(&app.on_the_card().len()));
    }
}

/// So that it is there when the text is scrolled.
#[test]
fn one_right_below_the_view_is_drawn_and_one_far_below_is_not() {
    let near = format!("{}{}", lines(25, "Row"), with(SEEDS));
    let app = app(&near);
    assert!(app.pictures().is_empty());
    assert_eq!(app.on_the_card().len(), 1);
    let far = format!("{}{}", lines(80, "Row"), with(SEEDS));
    assert!(self::app(&far).on_the_card().is_empty());
}

// Marking and what was found

#[test]
fn a_mark_takes_the_source_of_a_diagram() {
    let mut app = app(&with(SEEDS));
    let (picture, before) = (app.pictures()[0], app.painted("Before it")[0]);
    // Down to its upper half already.
    app.mark(before.left_center(), picture.center_top() + vec2(0.0, 9.0));
    let copied = app.copy().unwrap();
    assert!(
        copied.contains("Before it") && copied.contains(SEEDS),
        "{copied}"
    );
    assert!(!copied.contains("After it"));
    // Cmd+A marks it too, and clicks do not.
    app.cmd_a();
    assert!(app.copy().unwrap().contains(SEEDS));
}

#[test]
fn a_hit_in_a_diagram_marks_it() {
    let source = format!(
        "{}{}\n\n{}",
        lines(40, "Top"),
        with(SEEDS),
        lines(40, "Row")
    );
    let mut app = App::noted(WIDE, found(&source, "beds", "Fill the beds"));
    app.settle();
    let place = app.pictures()[0];
    let below = place.top() - app.side(TEXT).top();
    assert!((8.0..20.0).contains(&below), "{below}");
    assert_eq!(
        app.found_parts(),
        ["Diagram: Order seeds (new), Fill the beds"]
    );
}

/// The frame does not touch the words of the heading, and its left line is clearly the strong one.
#[test]
fn the_frame_of_a_hit_has_room() {
    for heading in ["#", "##", "###"] {
        let source = with(SEEDS).replace("Before it", &format!("{heading} Before it"));
        let mut app = App::noted(WIDE, found(&source, "beds", "Fill the beds"));
        app.settle();
        let (words, picture) = (app.painted("Before it")[0], app.pictures()[0]);
        let shapes = app.window.output().shapes.iter();
        let shapes = shapes.filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(it) => Some((it.rect, it.stroke.width)),
            _ => None,
        });
        let shapes: Vec<_> = shapes.collect();
        let around = |place: &Rect| place.contains_rect(picture) && place.height() < 400.0;
        let frame = shapes
            .iter()
            .find(|(place, line)| *line > 0.0 && around(place));
        let (frame, line) = *frame.expect("the frame");
        assert!(
            frame.top() - words.bottom() >= 6.0,
            "{heading}: {words} {frame}"
        );
        let is_bar =
            |place: &Rect| place.right() <= frame.left() && place.height() >= frame.height();
        let bar = shapes
            .iter()
            .map(|(place, _)| place)
            .rfind(|place| is_bar(place) && place.width() < 9.0);
        let bar = bar.expect("the line on its left");
        assert!(bar.width() >= line * 4.0, "{bar}");
    }
}

// Pictures

const WIDE_ONE: &str = "sequenceDiagram\n    actor Mia\n    participant Shed\n    participant Can as Watering can\n    participant Beds as Tomato beds\n    participant Barrel\n    Mia->>Shed: open\n    Shed-->>Mia: a can (old)\n    Mia->>Barrel: fill it\n    alt it is empty\n        Barrel-->>Mia: wait for rain\n    else\n        Mia->>Beds: water them\n    end";

fn all() -> Model {
    noted(page_of(include_str!("../data/diagrams.md")))
}

fn the_wide_one() -> Model {
    noted(page_of(&with(WIDE_ONE)))
}

#[test]
fn picture_of_diagrams() {
    take("note-diagrams", vec2(1200.0, 1300.0), all, |_| {});
}

#[test]
fn picture_of_diagrams_in_a_narrow_window() {
    take(
        "note-diagrams-narrow",
        metrics::LIBRARY_MIN,
        the_wide_one,
        |app| {
            choose_side(app, "Text");
            app.window.remove_cursor();
        },
    );
}

#[test]
fn picture_of_a_wide_diagram() {
    take("note-diagram-wide", WIDE, the_wide_one, |app| {
        app.settle();
        let at = app.diagrams()[0].1.center();
        app.wheel(at, vec2(-60.0, 0.0), Modifiers::NONE);
        app.window.remove_cursor();
        app.window.run_steps(10);
    });
}

#[test]
fn picture_of_one_that_cannot_be_drawn() {
    let model = || noted(page_of(&with("graph TD\n    A[Order seeds --> B{Fill")));
    take("note-diagram-fails", WIDE, model, |_| {});
}

#[test]
fn picture_of_a_hit_in_a_diagram() {
    let model = || found(include_str!("../data/diagrams.md"), "barrel", "Rain barrel");
    take("note-hit-diagram", WIDE, model, |_| {});
}

#[test]
fn picture_of_a_marked_diagram() {
    take("note-diagram-marked", vec2(1200.0, 1300.0), all, |app| {
        app.settle();
        let from = app.painted("Watering")[0].left_center();
        let to = app.painted("The lamp in the shed:")[0].center();
        app.mark(from, to);
        app.window.remove_cursor();
    });
}

// Measuring

/// Run it with `--release --ignored --nocapture`, alone. The graphics card has no part in it.
#[test]
#[ignore = "measures frame times and memory"]
fn cost_of_fifty_diagrams() {
    let usual = include_str!("../data/diagrams-usual.md");
    let sources: Vec<&str> = usual.split("```mermaid\n").skip(1).collect();
    let sources = sources.iter().filter_map(|one| one.split("```").next());
    let text: String = sources
        .cycle()
        .take(50)
        .enumerate()
        .map(|(n, source)| {
            let kind = source.lines().next().unwrap();
            // Each is another one.
            let source = source.replacen(kind, &format!("{kind}\n%% {n}"), 1);
            format!("{}\n\n", with(source.trim_end()))
        })
        .collect();
    let memory = || {
        let id = std::process::id().to_string();
        let mut ps = std::process::Command::new("ps");
        let said = ps.args(["-o", "rss=", "-p", &id]).output().unwrap().stdout;
        let kilobytes: f32 = String::from_utf8(said).unwrap().trim().parse().unwrap();
        kilobytes / 1024.0
    };
    let mut app = App::noted(WIDE, noted(page_of("Nothing")));
    app.settle();
    println!("before: {:.0} MB", memory());
    let model = garden_with(Ok(page_of(&text)));
    let mut app = App::with_frames_of(0.05, Theme::Light, WIDE, model);
    app.window.input_mut().max_texture_side = Some(16_384);
    app.state.borrow_mut().ticks_ms = 50;
    for round in 0..12 {
        app.change(|state| state.model.click("Garden plan.note"));
        app.settle();
        let side = app.side(TEXT).center();
        let mut times = Vec::new();
        let mut most = 0.0_f32;
        let mut pixels = 0;
        for step in 0..900 {
            app.window.event(Event::PointerMoved(side));
            app.window.event(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -40.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            });
            let start = Instant::now();
            app.window.step();
            times.push(start.elapsed().as_secs_f32() * 1_000.0);
            std::thread::sleep(std::time::Duration::from_millis(2));
            if step % 50 == 0 {
                most = most.max(memory());
                let all = app.on_the_card();
                pixels = pixels.max(all.iter().map(|[wide, high]| wide * high).sum());
            }
        }
        app.settle();
        let mut rest = Vec::new();
        for _ in 0..100 {
            let start = Instant::now();
            app.window.step();
            rest.push(start.elapsed().as_secs_f32() * 1_000.0);
        }
        for all in [&mut times, &mut rest] {
            all.sort_by(f32::total_cmp);
        }
        let of = |all: &[f32]| format!("{:.2} / {:.2}", all[all.len() / 2], all[all.len() - 1]);
        app.change(|state| state.model.act(|library| library.close_note()));
        app.window.run_steps(5);
        println!(
            "{round}: scrolling {} ms, at rest {} ms, most {most:.0} MB, {:.1} megapixels, closed {:.0} MB, {} left",
            of(&times),
            of(&rest),
            pixels as f32 / 1e6,
            memory(),
            app.on_the_card().len(),
        );
    }
}
