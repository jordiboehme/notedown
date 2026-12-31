//! The pictures of diagrams: all that people usually write is drawn, and what wants to harm ends.
//! `DIAGRAMS=<folder>` with `--ignored` writes them all there, for somebody to look at.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{Color32, Context, vec2};
use notedown_app_model::diagram::LONGEST as LONGEST_SOURCE;
use notedown_app_model::markdown::parse;
use notedown_gui::diagram::{self, Drawn, LONGEST, Large, Look, MOST_PIXELS, Stop, Why};
use notedown_gui::metrics;
use notedown_gui::theme::{self, DARK, LIGHT, Palette};

const USUAL: &str = include_str!("data/diagrams-usual.md");
const FORMS: &str = include_str!("data/diagrams-forms.md");
const LIMIT: usize = 16_384;

fn context() -> Context {
    let ctx = Context::default();
    theme::install(&ctx);
    // The fonts are there after the first frame.
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    ctx
}

fn look(palette: &'static Palette, width: f32) -> Look {
    Look {
        palette,
        width,
        pixels: 2.0,
        limit: LIMIT,
        large: None,
    }
}

fn usual() -> Look {
    look(&LIGHT, metrics::READING_W)
}

fn draw(ctx: &Context, source: &str, look: &Look) -> Option<Drawn> {
    diagram::draw(ctx, source, look, &Stop::default()).ok()
}

/// The diagrams of a page with their names.
fn diagrams(page: &str) -> Vec<(String, String)> {
    let doc = parse(page);
    let text = |piece: usize| doc.text()[doc.pieces()[piece].text.clone()].to_owned();
    let groups = doc.groups().iter().enumerate();
    groups
        .map(|(at, group)| {
            let source = doc.diagram(at).expect("a diagram").to_owned();
            (text(group.pieces.start - 1), source)
        })
        .collect()
}

fn find(name: &str) -> String {
    let all = diagrams(USUAL).into_iter().chain(diagrams(FORMS));
    let mut all = all.filter(|(one, _)| one.contains(name));
    all.next().expect("a diagram with this name").1
}

fn count(drawn: &Drawn, colour: Color32) -> usize {
    let pixels = drawn.image.pixels().iter();
    pixels.filter(|pixel| **pixel == colour).count()
}

#[test]
fn usual_diagrams_are_drawn_in_both_looks() {
    let ctx = context();
    for (at, (name, source)) in diagrams(USUAL).into_iter().enumerate() {
        // Both looks and both widths, but not all four for each.
        let (one, other) = if at % 2 == 0 {
            (&LIGHT, &DARK)
        } else {
            (&DARK, &LIGHT)
        };
        for look in [look(one, metrics::READING_W), look(other, 300.0)] {
            let drawn = draw(&ctx, &source, &look);
            let drawn = drawn.unwrap_or_else(|| panic!("{name} at {}", look.width));
            let p = look.palette;
            assert_eq!(drawn.image.pixels()[0], p.background, "{name}");
            for colour in [p.ink, p.muted] {
                assert!(count(&drawn, colour) > 20, "{name}: {colour:?}");
            }
            // The points are the ones of the picture.
            let [width, height] = drawn.image.resolution().map(|side| side as f32);
            let pixels = width / drawn.size.x;
            assert!((height / drawn.size.y - pixels).abs() < 0.02, "{name}");
            assert!(pixels > 1.9, "{name}: {pixels}");
        }
    }
}

#[test]
fn what_the_reader_writes_is_drawn() {
    let ctx = context();
    let mut refused = Vec::new();
    for (name, source) in diagrams(FORMS) {
        if draw(&ctx, &source, &usual()).is_none() {
            refused.push(name);
        }
    }
    // A name with a space is no name in Mermaid.
    assert_eq!(refused, ["strict 25-space-id"]);
}

#[test]
fn the_words_are_large_enough_and_never_enlarged() {
    let ctx = context();
    let small = draw(&ctx, "graph TD\nA", &usual()).unwrap();
    assert!(
        small.size.x < 220.0 && small.size.y < 80.0,
        "{}",
        small.size
    );
    // A wide one gets smaller first. In less room it is wider than that.
    let source = find("26-sequence");
    let [wide, narrow] = [2_000.0, 300.0].map(|width| {
        let look = look(&LIGHT, width);
        draw(&ctx, &source, &look).unwrap().size
    });
    assert!(narrow.x > 300.0 && narrow.x < wide.x, "{narrow} {wide}");
    let scale = narrow.x / wide.x;
    let least = metrics::DIAGRAM_TEXT_SCROLLS / metrics::DIAGRAM_TEXT;
    assert!(scale >= least - 0.01, "{scale}");
}

/// The width of a picture and the size of its words.
fn points(ctx: &Context, source: &str, width: f32) -> (f32, f32) {
    let drawn = draw(ctx, source, &look(&LIGHT, width)).unwrap();
    let scale = drawn.size.x / drawn.fit.whole.x;
    (drawn.size.x, scale * metrics::DIAGRAM_TEXT)
}

/// In the large view it gets the arrangement whose words are the largest there.
#[test]
fn a_large_one_is_laid_out_for_its_view() {
    let ctx = context();
    let (mut others, mut all) = (0, 0);
    for view in [vec2(1_100.0, 640.0), vec2(500.0, 900.0)] {
        for (name, source) in diagrams(FORMS) {
            let look = look(&LIGHT, 456.0);
            let Some(text) = draw(&ctx, &source, &look) else {
                continue;
            };
            let in_large = |zoom: f32, laid: Option<f32>| Look {
                large: Some(Large { view, zoom, laid }),
                ..look
            };
            let large = draw(&ctx, &source, &in_large(1.0, None)).unwrap();
            // All words have one size, so the scale is the size of them.
            let [small, wide] = [text.fit, large.fit].map(|fit| fit.in_view(view));
            assert!(wide >= small - 0.001, "{name}: {small} {wide}");
            let size = large.size;
            assert!(size.x <= view.x + 1.0 && size.y <= view.y + 1.0, "{name}");
            all += 1;
            others += usize::from(wide > small * 1.05);
            // Another zoom keeps it.
            let zoomed = draw(&ctx, &source, &in_large(1.25, Some(large.laid))).unwrap();
            assert_eq!(zoomed.fit, large.fit, "{name}");
        }
    }
    // Whatever was chosen before.
    let source = find("20-lr12");
    let [narrow, wide] = [metrics::DIAGRAM_NARROW, 3_000.0].map(|width| {
        let large = Large {
            view: vec2(1_100.0, 640.0),
            zoom: 1.0,
            laid: Some(width),
        };
        let look = Look {
            large: Some(large),
            ..usual()
        };
        draw(&ctx, &source, &look).unwrap().fit.whole.x
    });
    assert!(narrow < wide * 0.5, "{narrow} {wide}");
    println!("{others} of {all} have larger words than in the arrangement of the text");
    assert!(others > 0);
}

#[test]
fn it_is_whole_as_long_as_its_words_can_be_read() {
    let ctx = context();
    let source = "sequenceDiagram\nMia->>Door: open\nDoor->>Lamp: on";
    let (all, _) = points(&ctx, source, 4_000.0);
    let at = |size: f32| points(&ctx, source, all * size / metrics::DIAGRAM_TEXT);
    let (width, size) = at(9.7);
    assert!(width <= all * 9.7 / metrics::DIAGRAM_TEXT + 0.5, "{width}");
    assert!((9.4..9.8).contains(&size), "{size}");
    // With less it scrolls, and then the words need not be as small as that.
    let (width, size) = at(9.3);
    assert!(width > all * 9.3 / metrics::DIAGRAM_TEXT + 20.0, "{width}");
    assert!((10.9..11.1).contains(&size), "{size}");
}

/// The side with the text of a usual window has 292 points.
#[test]
fn a_usual_small_one_fits_beside_the_pages() {
    let ctx = context();
    let source = "graph TD\nA([Morning]) --> B{Rain today?}\nB -->|yes| C[Read a book]\nB -->|no| D[Water the beds]";
    let (width, size) = points(&ctx, source, 292.0);
    assert!(width <= 292.0 && size >= 9.4, "{width} {size}");
}

#[test]
fn there_is_no_empty_edge() {
    let ctx = context();
    for name in ["01-", "26-sequence", "20-lr12"] {
        let drawn = draw(&ctx, &find(name), &usual()).unwrap();
        let [width, height] = drawn.image.resolution();
        let pixels = drawn.image.pixels();
        let is_drawn = |x: usize, y: usize| pixels[y * width + x] != LIGHT.background;
        let column = |x: usize| (0..height).any(|y| is_drawn(x, y));
        let row = |y: usize| (0..width).any(|x| is_drawn(x, y));
        // Two points at most.
        let edges = [
            (0..4).any(column),
            (width - 4..width).any(column),
            (0..4).any(row),
            (height - 4..height).any(row),
        ];
        assert_eq!(edges, [true; 4], "{name}");
        // And nothing is cut: a box has the round corners of its line.
        assert_eq!(pixels[0], LIGHT.background, "{name}");
    }
}

/// Boxes from left to right get a second try from top to bottom.
#[test]
fn a_long_line_of_boxes_fits() {
    let ctx = context();
    let drawn = draw(&ctx, &find("20-lr12"), &usual()).unwrap();
    assert!(drawn.size.x <= metrics::READING_W + 0.5, "{}", drawn.size);
    assert!(drawn.size.y > drawn.size.x, "{}", drawn.size);
}

/// The same boxes from left to right are wider than there is room, and the words would be too small.
#[test]
fn one_that_is_too_wide_is_laid_out_for_a_narrow_place() {
    let ctx = context();
    let source = find("23-ampersand");
    let drawn = draw(&ctx, &source, &usual()).unwrap();
    assert!(drawn.size.x <= metrics::READING_W, "{}", drawn.size);
}

/// The words stand in the middle of their box, as they do in the rest of the window.
#[test]
fn the_words_are_in_the_middle_of_their_box() {
    let ctx = context();
    for label in ["HHHHHH", "H & H", "H < H", "H \\ H", "\"H#quot;\""] {
        let (words, all) = middles(&ctx, &format!("graph TD\nA[{label}]"));
        // Two pixels are one point.
        assert!((words - all).abs() <= 2.0, "{label}: {words} {all}");
    }
}

/// Whether the renderer writes a sequence in the one way or in the other.
#[test]
fn the_words_of_a_sequence_are_at_their_height() {
    let ctx = context();
    let gaps = ["participant", "actor"].map(|who| {
        let source = format!("sequenceDiagram\n{who} A\nA->>B: HH");
        let drawn = draw(&ctx, &source, &usual()).unwrap();
        let [width, height] = drawn.image.resolution();
        // Between the two who take part there is only the message.
        let row = |y: usize| &drawn.image.pixels()[y * width..][width / 2 - 80..width / 2 + 80];
        let words = (0..height).rfind(|y| row(*y).contains(&LIGHT.ink));
        let is_line = |y: &usize| row(*y).iter().all(|pixel| pixel.r() < 128);
        let (words, line) = (words.unwrap(), (0..height).find(is_line).unwrap());
        line - words
    });
    assert!(gaps[0].abs_diff(gaps[1]) <= 1, "{gaps:?}");
    for who in ["participant", "actor"] {
        let source = format!("sequenceDiagram\n{who} A\nnote over A: HH");
        let drawn = draw(&ctx, &source, &usual()).unwrap();
        let [width, _] = drawn.image.resolution();
        let rows: Vec<_> = drawn.image.pixels().chunks(width).collect();
        let rows = rows.iter().filter(|row| row.contains(&LIGHT.tint));
        let has_words: Vec<_> = rows.map(|row| row.contains(&LIGHT.ink)).collect();
        let above = has_words.iter().position(|has| *has).unwrap();
        let below = has_words.iter().rev().position(|has| *has).unwrap();
        assert!(above.abs_diff(below) <= 4, "{who}: {above} {below}");
    }
}

/// Where the middle of the words is and the one of the box, in rows of pixels.
fn middles(ctx: &Context, source: &str) -> (f32, f32) {
    let drawn = draw(ctx, source, &usual()).unwrap();
    let [width, height] = drawn.image.resolution();
    let rows = |is_one: &dyn Fn(Color32) -> bool| {
        let row = |row: usize| &drawn.image.pixels()[row * width..(row + 1) * width];
        let mut rows = (0..height).filter(|at| row(*at).iter().any(|pixel| is_one(*pixel)));
        let first = rows.next().unwrap();
        (first + rows.next_back().unwrap()) as f32 / 2.0
    };
    let words = rows(&|pixel| pixel == LIGHT.ink);
    let all = rows(&|pixel| pixel == LIGHT.field);
    (words, all)
}

/// Also when the room gives it a size that is no whole number of pixels.
#[test]
fn no_line_at_its_edge_is_cut() {
    let ctx = context();
    for width in [281.0, 287.3, 292.0, 299.9] {
        let look = Look { width, ..usual() };
        let drawn = draw(&ctx, "sequenceDiagram\nMia->>Door: open", &look).unwrap();
        assert!(drawn.size.x <= width);
        let [wide, high] = drawn.image.resolution();
        let pixels = drawn.image.pixels();
        // How much of the line is there. It can stand between two pixels.
        let ink = |line: [Color32; 4]| -> i32 {
            line.map(|pixel| 255 - i32::from(pixel.r())).iter().sum()
        };
        let column = |x: usize| pixels[(high - 40) * wide + x];
        let row = |y: usize| pixels[y * wide + 60];
        let edges = [
            ink([0, 1, 2, 3].map(column)),
            ink([0, 1, 2, 3].map(|x| column(wide - 1 - x))),
            ink([0, 1, 2, 3].map(row)),
            ink([0, 1, 2, 3].map(|y| row(high - 1 - y))),
        ];
        println!("{width}: {edges:?}");
        let (least, most) = (edges.iter().min().unwrap(), edges.iter().max().unwrap());
        assert!(*least > 100 && most - least < 40, "{width}: {edges:?}");
    }
}

/// Each emoji is a picture of its own, and nothing can stop them once they are drawn.
#[test]
fn it_has_not_too_many_emoji() {
    let ctx = context();
    let with = |count: usize| {
        let boxes = (0..count / 50).map(|n| format!("a{n}[\"{}\"]\n", "\u{1F33B}".repeat(50)));
        format!("graph TD\n{}", boxes.collect::<String>())
    };
    assert!(draw(&ctx, &with(50), &usual()).is_some());
    let start = Instant::now();
    let ended = diagram::draw(&ctx, &with(4_000), &usual(), &Stop::default());
    println!("{:?}", start.elapsed());
    assert!(ended.is_err());
}

/// The words of a message stand on the line of somebody, and near a number.
#[test]
fn no_line_goes_through_the_words_of_a_message() {
    let ctx = context();
    for source in [
        "sequenceDiagram\nA->>A: HH HH",
        "sequenceDiagram\nautonumber\nA->>A: HH HH",
        "sequenceDiagram\nloop H\nA->>A: HH HH\nend",
        "sequenceDiagram\nloop H\nA->>A: HH HH\nend\nopt H\nA->>A: HH HH\nend",
        // With one of these the renderer writes a sequence in another way.
        "sequenceDiagram\nactor A\nA->>A: HH HH",
        "sequenceDiagram\nautonumber\nactor A\nA->>A: HH HH",
        "sequenceDiagram\nactor A\nloop H\nA->>A: HH HH\nend\nopt H\nA->>A: HH HH\nend",
        "sequenceDiagram\nbox Home\nparticipant A\nend\nA->>A: HH HH",
        // The title of a block too.
        "sequenceDiagram\nloop HH HH HH HH HH\nA->>A: HH HH\nend",
        "sequenceDiagram\nactor A\nloop HH HH HH HH HH\nA->>A: HH HH\nend",
    ] {
        let drawn = draw(&ctx, source, &usual()).unwrap();
        let [width, height] = drawn.image.resolution();
        let rows = drawn.image.pixels().chunks(width);
        // Between the boxes at both ends.
        let rows = rows.skip(170).take(height - 340);
        // From the first letter to the last.
        let has = |row: &[Color32], colour: Color32| {
            let is_ink = |pixel: &Color32| *pixel == LIGHT.ink;
            let ends = row
                .iter()
                .position(is_ink)
                .zip(row.iter().rposition(is_ink));
            ends.is_some_and(|(from, to)| row[from..=to].contains(&colour))
        };
        // Without the corner that names a part.
        let rows = rows.filter(|row| has(row, LIGHT.ink) && !has(row, LIGHT.tint));
        let with_words: Vec<_> = rows.collect();
        assert!(with_words.len() > 10, "{source}");
        // Their ground is the one of the part that they are in.
        let (ground, other) = if source.contains("loop") {
            (LIGHT.side, LIGHT.background)
        } else {
            (LIGHT.background, LIGHT.side)
        };
        assert!(with_words.iter().any(|row| has(row, ground)), "{source}");
        for row in with_words {
            assert!(!has(row, LIGHT.edge) && !has(row, LIGHT.muted), "{source}");
            assert!(!has(row, other), "{source}");
        }
    }
}

/// The title of a block stands beside the corner that names its kind, over the lines of the others.
#[test]
fn no_line_goes_through_the_title_of_a_block() {
    let ctx = context();
    let titles = ["HH HH HH HH HH HH", "HH HH HH HH H H H"];
    for (who, title) in ["participant", "actor"]
        .into_iter()
        .flat_map(|who| titles.map(|one| (who, one)))
    {
        let lines = format!("{who} A\nparticipant B\nloop {title}\nA->>C: x\nend");
        let source = format!("sequenceDiagram\n{lines}");
        // It is not made smaller, so the colours are whole.
        let drawn = draw(&ctx, &source, &look(&LIGHT, 2_000.0)).unwrap();
        let [width, _] = drawn.image.resolution();
        let mut with_title = 0;
        for row in drawn.image.pixels().chunks(width) {
            let Some(corner) = row.iter().rposition(|pixel| *pixel == LIGHT.tint) else {
                continue;
            };
            let beside = &row[corner + 1..];
            let is_ink = |pixel: &Color32| *pixel == LIGHT.ink;
            let ends = beside.iter().position(is_ink);
            let Some((from, to)) = ends.zip(beside.iter().rposition(is_ink)) else {
                continue;
            };
            with_title += 1;
            assert!(!beside[from..to].contains(&LIGHT.edge), "{who}");
        }
        assert!(with_title > 10, "{who}: {with_title}");
    }
}

#[test]
fn voiceover_hears_the_boxes() {
    let ctx = context();
    let drawn = draw(
        &ctx,
        "graph LR\nA[Seeds] -->|soon| B[Garden (new)]",
        &usual(),
    );
    assert_eq!(drawn.unwrap().words, "Seeds, Garden (new)");
}

#[test]
fn voiceover_gets_the_boxes_in_their_order() {
    let ctx = context();
    for (source, right) in [
        (
            "graph TD\nA[a] -->|no| B(b (c))\nB --> D",
            &["a", "b (c)", "D"][..],
        ),
        // A label that comes later, and a line end in it.
        (
            "graph TD\nA --> B\nB[\"two<br/>lines\"]\nA[one]",
            &["one", "two lines"],
        ),
        (
            "graph TD\nsubgraph x[Home]\nA[say \"no\"]\nend",
            &["Home", "say \"no\""],
        ),
        ("graph TD\nA -- word --> B & C", &["A", "B", "C"]),
        ("graph TD\nA --> end", &["A", "end"]),
        ("graph TD\nA[5 #lt; 7 &amp; 8]", &["5 < 7 & 8"]),
        (
            "graph TD\nsubgraph S\nA[a]\nend\nS --> B[b]",
            &["S", "a", "b"],
        ),
        (
            "sequenceDiagram\nparticipant U as User (old)\nactor M\nU->>M: a\nM-->>Web-Server: b\nU-xM: c",
            &["User (old)", "M", "Web-Server"],
        ),
        (
            "sequenceDiagram\nA->>+B: a\nB-->>-A: b\nNote over A,B: c",
            &["A", "B"],
        ),
    ] {
        assert_eq!(words(&ctx, source), right.join(", "), "{source}");
    }
}

// What a source says

fn words(ctx: &Context, source: &str) -> String {
    let drawn = draw(ctx, source, &usual());
    drawn.unwrap_or_else(|| panic!("{source}")).words
}

/// Each source once as it is, and once beside a box that only a repair can draw.
fn is_said(cases: &[(&str, &str)]) {
    let ctx = context();
    for (source, right) in cases {
        assert_eq!(words(&ctx, source), *right, "{source}");
        let is_flow = source.starts_with("graph");
        let source = if is_flow {
            format!("{source}\nZ[x (y)]")
        } else {
            format!("{source}\nZ->>Z: x; y")
        };
        let more = if is_flow { "x (y)" } else { "Z" };
        assert_eq!(words(&ctx, &source), format!("{right}, {more}"), "{source}");
    }
}

/// Two ways to write the same.
fn are_same(cases: &[(&str, &str)]) {
    let ctx = context();
    for (one, other) in cases {
        for more in ["", "\nZ[x (y)]"] {
            let [one, other] = [one, other].map(|source| {
                let source = format!("graph TD\n{source}{more}");
                let drawn = draw(&ctx, &source, &usual());
                drawn.unwrap_or_else(|| panic!("{source}")).image
            });
            assert!(one == other, "{other:?}");
        }
    }
}

#[test]
fn a_name_can_have_a_hyphen() {
    is_said(&[
        ("graph TD\nfront-end --> back-end", "front-end, back-end"),
        ("graph TD\nnode-1[One] --> front-end[Web]", "One, Web"),
        ("graph TD\nweek-end-->a", "week-end, a"),
    ]);
}

#[test]
fn a_group_keeps_its_name() {
    is_said(&[
        (
            "graph TD\nsubgraph back-end[Back End]\nA\nend\nB --> back-end",
            "Back End, A, B",
        ),
        (
            "graph TD\nsubgraph my-group\nA\nend\nB --> my-group",
            "my-group, A, B",
        ),
        (
            "graph TD\nsubgraph one[Outer]\nsubgraph two[Inner]\nA\nend\nend",
            "Outer, Inner, A",
        ),
    ]);
}

#[test]
fn a_label_in_quotes_can_have_lines_that_look_like_others() {
    for line in [
        "style guide check",
        "class A one",
        "click here",
        "classDef b fill",
        "linkStyle 0 x",
        "end",
    ] {
        let source = format!("graph TD\nA[\"Step one\n{line}\nlast line\"] --> B");
        is_said(&[(&source, &format!("Step one {line} last line, B"))]);
    }
}

#[test]
fn round_brackets_at_both_ends_are_words() {
    is_said(&[
        ("graph TD\nB[(a) and (b)]", "(a) and (b)"),
        ("graph TD\nB[(old) plan (new)] --> C", "(old) plan (new), C"),
        ("graph TD\nB((a) or (b))", "(a) or (b)"),
        ("graph TD\nB[[a] or [b]]", "[a] or [b]"),
        ("graph TD\nB[(all (of) it)]", "all (of) it"),
    ]);
    are_same(&[("B[(a) and (b)]", "B[\"(a) and (b)\"]")]);
}

#[test]
fn words_on_an_arrow_can_have_a_semicolon() {
    are_same(&[
        (
            "A -- wait; then go --> B",
            "A -- \"wait#59; then go\" --> B",
        ),
        ("A == ? ; ==> B", "A == \"? #59;\" ==> B"),
        ("A --end--> B", "A -- end --> B"),
    ]);
}

#[test]
fn a_word_for_links_can_be_a_name() {
    is_said(&[
        ("sequenceDiagram\nlinks ->> B: hi", "links, B"),
        (
            "sequenceDiagram\nlink ->> properties: hi",
            "link, properties",
        ),
        (
            "sequenceDiagram\nA->>B: a\nlinks A: {\"x\": \"y:z\"}",
            "A, B",
        ),
    ]);
}

#[test]
fn what_nobody_sees_does_not_stop_a_picture() {
    is_said(&[
        ("graph TD\naccDescr {\ntwo (a\nlines\n}\nA --> B", "A, B"),
        (
            "graph TD\naccTitle: a (title\naccDescr: a [b\nA --> B",
            "A, B",
        ),
        ("graph TD\nA --> B %% why (not", "A, B"),
        (
            "sequenceDiagram\naccTitle: x\naccDescr: y\nA->>B: hi",
            "A, B",
        ),
    ]);
}

#[test]
fn a_tag_in_a_label_is_said_as_it_is_drawn() {
    is_said(&[
        ("graph TD\nA[if a<b then c>d]", "if a<b then c>d"),
        ("graph TD\nA[<b>x</b> &amp; y]", "<b>x</b> & y"),
        ("graph TD\nsubgraph a[\"<i>x</i>\"]\nA\nend", "<i>x</i>, A"),
        ("graph TD\nA[\"one<br>two<br/>three\"]", "one two three"),
    ]);
    // Those who take part have it with marks of the renderer.
    let who = |name: &str| format!("sequenceDiagram\nparticipant A as {name}\nA->>B: x");
    is_said(&[
        (&who("Al; Bo"), "Al; Bo, B"),
        (&who("Al #35; Bo"), "Al # Bo, B"),
        (&who("a #lt; b"), "a < b, B"),
    ]);
    are_same(&[("A[`d`]", "A[\"#96;d#96;\"]")]);
}

/// A `%%` in something open is no comment, and what it would take away is a part of the diagram.
#[test]
fn a_comment_ends_no_label_and_no_arrow() {
    let ctx = context();
    for source in [
        "graph TD\nA[Text [a] %% note] --> B[Next (x)]\nB --> C[End]",
        "graph TD\nA -. %% .-> B[b (c)]",
        "graph TD\nA[a (b)] -- 5 %% off --> B",
        "graph TD\nA[a (b)] -->|5 %% off| B",
        "graph TD\nA[a (b)] --> %% note\nB",
        "graph TD\nA[Rabatt 50 %%{x (neu)] --> B\nB --> C",
        "graph TD\nA[a (b)]\naccDescr {\nA --> B",
    ] {
        let drawn = draw(&ctx, source, &usual());
        let words = drawn.map(|drawn| drawn.words);
        assert_eq!(words, None, "{source}");
    }
    is_said(&[
        ("graph TD\nA[a (b)] --> B %% note\nB --> C", "a (b), B, C"),
        // A quote in a line of its own begins no label.
        (
            "graph TD\nA[a (b)] --> B\n%% it says [\"x\nB --> C\nC --> D[\"y\"]",
            "a (b), B, C, y",
        ),
    ]);
}

/// Settings go with everything in them, and nothing else goes. Without an end they are a comment.
#[test]
fn settings_take_nothing_with_them() {
    let sequence = "sequenceDiagram\nparticipant A\n%%{ later\nparticipant B\nA->B: x";
    is_said(&[
        ("graph TD\nA[Start]\n%%{ TODO: more\nB", "Start, B"),
        ("graph TD\n%%{ A --> B }%%\nC --> D", "C, D"),
    ]);
    let ctx = context();
    let same = |one: &str, other: &str| {
        let [one, other] = [one, other].map(|source| {
            let drawn = draw(&ctx, source, &usual());
            drawn.unwrap_or_else(|| panic!("{source}")).image
        });
        assert!(one == other);
    };
    same(
        sequence,
        "sequenceDiagram\nparticipant A\nparticipant B\nA->B: x",
    );
    same("graph TD\nA\n%%{ a %%{b}%% B\nC", "graph TD\nA\nB\nC");
    let stray = "graph TD\nA\n%%{ a\nB\n%%{b}%%\nC[\"}%%\"]";
    same(stray, "graph TD\nA\nB\nC[\"}%%\"]");
    for settings in [
        "%%{init: {\"themeCSS\": \".x::after{content:'-->'}\"}}%%",
        "%%{init: {\"theme\": \"forest\"}}",
        "%%{init: {\"theme\": \"forest\"} %%{x}%%",
    ] {
        same(
            &format!("{settings}\ngraph TD\nA --> B"),
            "graph TD\nA --> B",
        );
        // Also when it has to be put right.
        same(
            &format!("graph TD\n{settings}\nA[a (b)] --> B"),
            "graph TD\nA[\"a (b)\"] --> B",
        );
    }
    same(
        "graph TD\nA(Text (a))\n%%{ x\nB[x]\nC\n%%{y}%%\nD",
        "graph TD\nA(\"Text (a)\")\nB[x]\nC\nD",
    );
}

/// What the app leaves out ends where the renderer ends it, and a box can have such a name.
#[test]
fn what_is_left_out_takes_nothing_with_it() {
    is_said(&[
        (
            "graph TD\nA[a (b)]; click A \"https://x.de\"; B --> C",
            "a (b), B, C",
        ),
        ("graph TD\nA[a (b)]:::red---B", "a (b), B"),
        ("graph TD\nA[a (b)]:::red-->B", "a (b), B"),
        ("graph TD\naccTitle[a (b)] --> B", "a (b), B"),
        ("graph TD\naccDescr[a (b)] --> B", "a (b), B"),
    ]);
    let ctx = context();
    for source in [
        "graph TD\nA[a (b)]; accDescr { x }; B --> C",
        // Is it the address, or a statement behind it?
        "graph TD\nA[a (b)]\nclick A href https://example.com/a;B --> C",
    ] {
        assert!(draw(&ctx, source, &usual()).is_none(), "{source}");
    }
}

/// A repair that gives something else is none.
#[test]
fn a_repair_that_changes_the_diagram_is_refused() {
    let ctx = context();
    for source in [
        // The name that is needed for `end` is taken, and the one for the group.
        "graph TD\nend_[a] --> end[b (c)]",
        "graph TD\nsubgraph My home (old)\nA\nend\ngroup_1 --> A",
        // The renderer finds a box that is none.
        "graph TD\n&\nZ[p (q)]",
    ] {
        assert!(draw(&ctx, source, &usual()).is_none(), "{source}");
    }
}

#[test]
fn the_colours_of_the_source_and_its_settings_are_not_used() {
    let ctx = context();
    let plain = "graph TD\nA[Now] --> B[Next]";
    let own = "%%{init: {\"theme\": \"forest\", \"themeVariables\": {\"fontSize\": \"90px\"}}}%%\ngraph TD\nA[Now]:::red --> B[Next]\nstyle A fill:#f9f,stroke:#333\nclassDef red fill:#ff0000\nclick A \"https://example.com\"";
    let [plain, own] = [plain, own].map(|source| draw(&ctx, source, &usual()).unwrap());
    assert!(plain.image == own.image);
}

#[test]
fn letters_of_other_scripts_and_emoji_are_drawn() {
    let ctx = context();
    let picture = |label: &str| {
        let source = format!("graph TD\nA[{label}]");
        draw(&ctx, &source, &usual()).unwrap()
    };
    // Two letters without a font would be the same box.
    assert!(picture("朝").image != picture("昼").image);
    let is_colour = |pixel: &&Color32| pixel.g() > pixel.r().saturating_add(40);
    let emoji = picture("🌱");
    let green = emoji.image.pixels().iter().filter(is_colour).count();
    assert!(green > 50, "{green}");
    // The box is wide enough for its words.
    let long = picture("朝ごはんを食べる前に種を植える").size;
    let short = picture("朝").size;
    assert!(
        long.x > short.x + 20.0 || long.y > short.y + 10.0,
        "{long} {short}"
    );
}

#[test]
fn nothing_in_a_source_loads_a_picture() {
    let ctx = context();
    // One red pixel. With a picture in the box there would be red.
    const RED: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    for source in [
        format!("graph TD\nA@{{ img: \"{RED}\", label: \"a\", w: 90, h: 90 }}"),
        format!("graph TD\nA[\"<img src='{RED}' width='90'/> a\"]"),
        format!("graph TD\nA[\"</text></svg><image href='{RED}' width='90' height='90'/>\"]"),
        format!("sequenceDiagram\nA->>B: <img src='{RED}'/>"),
    ] {
        let Some(drawn) = draw(&ctx, &source, &usual()) else {
            continue;
        };
        let is_red = |pixel: &&Color32| pixel.r() > 200 && pixel.g() < 60;
        assert_eq!(drawn.image.pixels().iter().filter(is_red).count(), 0);
    }
}

#[test]
fn what_has_no_picture_is_refused() {
    let ctx = context();
    let word = format!("graph TD\nA[{}]", "a".repeat(9_000));
    for (what, source) in [
        ("nothing", ""),
        ("an empty one", "graph TD"),
        ("another kind", "mindmap\n  a\n    b"),
        ("broken", "graph TD\nA[a --> B{b"),
        ("prose", "graph TD\nBuy bread and milk, then go home."),
        ("a word that is too wide", word.as_str()),
    ] {
        assert!(draw(&ctx, source, &usual()).is_none(), "{what}");
    }
}

#[test]
fn a_picture_has_a_limit() {
    let ctx = context();
    let boxes = |count: usize| {
        let lines = (0..count).map(|i| format!("a{i}[Box {i}] --> a{}\n", i + 1));
        format!("graph TD\n{}", lines.collect::<String>())
    };
    // It is less sharp then, but complete.
    let drawn = draw(&ctx, &boxes(60), &usual()).unwrap();
    let [width, height] = drawn.image.resolution().map(|side| side as f32);
    assert!(drawn.size.y > 3_000.0 && width * height <= MOST_PIXELS);
    let small = Look {
        limit: 2_048,
        ..usual()
    };
    let drawn = draw(&ctx, &boxes(20), &small).unwrap();
    assert!(drawn.image.resolution()[1] <= 2_048);
    // Without a pixel for each point nobody could read it.
    assert!(draw(&ctx, &boxes(200), &small).is_none());
}

#[test]
fn a_stopped_one_ends_at_once() {
    let ctx = context();
    let stop = Stop::default();
    stop.now();
    let start = Instant::now();
    let ended = diagram::draw(&ctx, &find("19-process25"), &usual(), &stop);
    assert_eq!(ended.err(), Some(Why::Late));
    assert!(start.elapsed() < Duration::from_millis(500));
}

fn hostile() -> Vec<(&'static str, String)> {
    let flow = |lines: String| format!("graph TD\n{lines}");
    let numbers =
        |count: usize, line: &dyn Fn(usize) -> String| -> String { (0..count).map(line).collect() };
    let mut seed = 1_usize;
    let mut next = |most: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % most
    };
    let random = |count: usize, next: &mut dyn FnMut(usize) -> usize| {
        let lines = (0..count * 2).map(|_| format!("a{} --> a{}\n", next(count), next(count)));
        lines.collect::<String>()
    };
    let all = [
        (
            "a long label",
            flow(format!("A[{}]", "word ".repeat(4_000))),
        ),
        (
            "a long chain",
            flow(numbers(900, &|i| format!("a{i} --> a{}\n", i + 1))),
        ),
        (
            "a circle",
            flow(numbers(900, &|i| format!("a{i} --> a{}\n", (i + 1) % 900))),
        ),
        ("random arrows", flow(random(500, &mut next))),
        (
            "each to each",
            flow(numbers(1_600, &|i| format!("a{}-->a{}\n", i / 40, i % 40))),
        ),
        ("many with &", {
            let side = |name: &str| numbers(150, &|i| format!("{name}{i} & "));
            flow(format!("{}x --> {}y", side("a"), side("b")))
        }),
        ("groups in groups", {
            flow(format!(
                "{}A\n{}",
                numbers(900, &|i| format!("subgraph s{i}\n")),
                "end\n".repeat(900)
            ))
        }),
        ("messages", {
            format!("sequenceDiagram\n{}", "A->>B: hello\n".repeat(1_500))
        }),
        ("blocks in blocks", {
            format!(
                "sequenceDiagram\n{}A->>B: a\n{}",
                "loop x\n".repeat(1_500),
                "end\n".repeat(1_500)
            )
        }),
        ("many who take part", {
            let lines = numbers(600, &|i| format!("participant p{i} as Someone {i}\n"));
            format!("sequenceDiagram\n{lines}")
        }),
        (
            "marks on a letter",
            flow(format!("A[a{}]", "\u{301}".repeat(9_000))),
        ),
        ("letters of all fonts", {
            let signs = ('\u{4e00}'..).take(6_000).collect::<String>();
            flow(format!("A[{signs}]"))
        }),
        ("brackets", flow("[".repeat(19_000))),
    ];
    all.into()
}

/// In a thread as the window has it.
#[test]
fn hostile_sources_end() {
    let ctx = context();
    for (what, source) in hostile() {
        assert!(source.len() <= LONGEST_SOURCE, "{what}: {}", source.len());
        let start = Instant::now();
        let ctx = ctx.clone();
        let one = std::thread::spawn(move || draw(&ctx, &source, &usual()).map(|one| one.size));
        let size = one.join().unwrap_or_else(|_| panic!("{what}"));
        let took = start.elapsed();
        println!("{what}: {size:?} in {took:?}");
        // The last step cannot be stopped, and a test build is slow.
        assert!(took < LONGEST * 3, "{what}: {took:?}");
    }
}

#[test]
#[ignore = "to look at them, or to measure with --release"]
fn all_pictures() {
    let ctx = context();
    let folder = std::env::var("DIAGRAMS").expect("DIAGRAMS says where to");
    for (name, source) in diagrams(USUAL).into_iter().chain(diagrams(FORMS)) {
        for (palette, ending) in [(&LIGHT, "light"), (&DARK, "dark")] {
            let start = Instant::now();
            let Some(drawn) = draw(&ctx, &source, &look(palette, metrics::READING_W)) else {
                println!("{name}: refused");
                continue;
            };
            println!("{name} {ending}: {} in {:.1?}", drawn.size, start.elapsed());
            let [width, height] = drawn.image.resolution().map(|side| side as u32);
            let bytes = drawn
                .image
                .pixels()
                .iter()
                .flat_map(|pixel| pixel.to_array());
            let picture = image::RgbaImage::from_raw(width, height, bytes.collect()).unwrap();
            let file = format!("{}-{ending}.png", name.replace(' ', "-"));
            picture.save(Path::new(&folder).join(file)).unwrap();
        }
    }
}

/// The notices are for the code of one version.
#[test]
fn the_notices_are_for_the_version_that_is_built_in() {
    let notices = include_str!("../../../../licenses/bundled-code-gui.txt");
    let crates = include_str!("../Cargo.toml");
    let (_, version) = crates.split_once("merman = { version = \"=").unwrap();
    let (version, _) = version.split_once('"').unwrap();
    let head = notices.lines().take_while(|line| line.starts_with('#'));
    let head: Vec<_> = head.collect();
    assert!(head.join(" ").contains(&format!("merman {version} ")));
    for name in ["Mermaid", "d3-shape", "DOMPurify", "unicode-linebreak"] {
        assert!(notices.contains(name), "{name}");
    }
}
