//! That the repair of a source never changes one that needs none.

use super::*;
use crate::theme::LIGHT;

const PAGES: [&str; 2] = [
    include_str!("../../tests/data/diagrams-usual.md"),
    include_str!("../../tests/data/diagrams-forms.md"),
];
const SOURCES: usize = 1_200;

/// The SVG of a source, or `None` when the renderer refuses it.
fn drawn(ctx: &Context, diagram: &Diagram) -> Option<String> {
    let work = Work {
        faces: Faces::of(ctx)?,
        control: OperationControl::default(),
        end: Instant::now() + LONGEST,
    };
    svg(diagram, &LIGHT, metrics::READING_W, &work)
}

/// The same numbers in each run.
fn numbers(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |most| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % most
    }
}

/// Sources with everything in them that a repair could misread. Most of them are right.
fn random(next: &mut impl FnMut(usize) -> usize) -> String {
    let names = [
        "A",
        "b1",
        "front-end",
        "back-end",
        "my_box",
        "week-end",
        "x",
        "style",
        "未",
    ];
    let labels = [
        "a (b)",
        "(a) and (b)",
        "[a] b",
        "a; b",
        "5 #lt; 7",
        "class A one",
        "one\nstyle A fill",
        "one\n%% two\nthree",
        "a -- b",
        "-->",
        "end",
        "a|b",
        "<b>x</b>",
    ];
    let words = [
        "a",
        "wait; then go",
        "e-mail",
        "end",
        "? ;",
        "a.b",
        "a = b",
        "#1 ;",
    ];
    let boxes = [
        ("[", "]"),
        ("(", ")"),
        ("([", "])"),
        ("[[", "]]"),
        ("[(", ")]"),
        ("((", "))"),
        ("{", "}"),
        ("{{", "}}"),
        (">", "]"),
    ];
    let arrows = ["-->", "---", "-.->", "==>", "--x", "<-->", "~~~"];
    let around = [("--", "-->"), ("--", "---"), ("-.", ".->"), ("==", "==>")];
    let mut out = String::from("graph TD\n");
    let mut open = 0;
    let mut groups = vec!["G", "my-group", "the-end"];
    for _ in 0..2 + next(6) {
        if next(6) == 0
            && let Some(name) = groups.pop()
        {
            let title = ["", "[Back End]", "[\"a (b)\"]"][next(3)];
            out.push_str(&format!("subgraph {name}{title}\n"));
            open += 1;
        }
        for at in 0..1 + next(3) {
            if at > 0 {
                let (from, to) = around[next(around.len())];
                let arrow = arrows[next(arrows.len())];
                let between = match next(4) {
                    0 => format!("{from} {} {to}", words[next(words.len())]),
                    1 => format!("-->|\"{}\"|", labels[next(labels.len())]),
                    2 => "&".to_owned(),
                    _ => arrow.to_owned(),
                };
                out.push_str(&format!(" {between} "));
            }
            out.push_str(names[next(names.len())]);
            if next(2) == 0 {
                let (from, to) = boxes[next(boxes.len())];
                let label = labels[next(labels.len())];
                out.push_str(&format!("{from}\"{label}\"{to}"));
            }
        }
        out.push_str([";", "\n", "\n", " ; "][next(4)]);
        if open > 0 && next(3) == 0 {
            out.push_str("\nend\n");
            open -= 1;
        }
    }
    out.push_str(&"\nend".repeat(open));
    out
}

/// Whatever the renderer takes is drawn as it was written.
#[test]
fn a_right_source_is_not_changed() {
    let ctx = Context::default();
    crate::theme::install(&ctx);
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    let mut all = Vec::new();
    for page in PAGES {
        let doc = notedown_app_model::markdown::parse(page);
        let sources = (0..doc.groups().len()).filter_map(|group| doc.diagram(group));
        all.extend(sources.map(str::to_owned));
    }
    let mut next = numbers(11);
    all.extend((0..SOURCES).map(|_| random(&mut next)));
    let control = OperationControl::default();
    let (mut right, mut put_right) = (0, 0);
    for source in &all {
        let written = Diagram::written(source).expect("a diagram");
        let ours = accepted(source, &control);
        let Some(meaning) = Meaning::of(written.source(), &control) else {
            put_right += usize::from(ours.is_some());
            continue;
        };
        right += 1;
        let (ours, words) = ours.expect("one that needs no repair");
        assert_eq!(words, meaning.words());
        // Its colours can be other ones.
        if ours.source() != written.source() && !source.contains("fill:") {
            let [ours, written] = [ours, written].map(|one| drawn(&ctx, &one));
            assert!(ours == written, "{source}");
        }
    }
    println!(
        "{} sources, {right} right, {put_right} put right",
        all.len()
    );
    assert!(right > SOURCES / 3 && put_right > 20, "{right} {put_right}");
}

/// And with the repair it would say the same.
#[test]
fn a_repair_keeps_what_a_source_says() {
    let mut next = numbers(5);
    let control = OperationControl::default();
    let (mut same, mut refused) = (0, 0);
    for _ in 0..SOURCES {
        let source = random(&mut next);
        let Some(meaning) = Meaning::of(&source, &control) else {
            continue;
        };
        let right = Diagram::put_right(&source).and_then(|right| {
            let read = Meaning::of(right.source(), &control)?;
            (right.parts() == Some(read.parts)).then_some((read, right))
        });
        let Some((read, right)) = right else {
            println!("refused: {source}\n");
            refused += 1;
            continue;
        };
        let written = right.source();
        assert_eq!(read.words(), meaning.words(), "{source}\n\n{written}");
        let arrows = |of: &Meaning| -> Vec<_> {
            let all = of.arrows.iter();
            all.map(|[from, to, words, arrow]| {
                (from.clone(), to.clone(), spoken(words), arrow.clone())
            })
            .collect()
        };
        assert_eq!(arrows(&read), arrows(&meaning), "{source}\n\n{written}");
        same += 1;
    }
    println!("{same} the same, {refused} refused");
    assert!(refused * 20 < same, "{refused} {same}");
}

/// The renderer ends by itself when the time is over, and does not go on for nobody.
#[test]
fn the_time_ends_in_each_step() {
    let ctx = Context::default();
    crate::theme::install(&ctx);
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    let look = Look {
        palette: &LIGHT,
        width: metrics::READING_W,
        pixels: WHOLE,
        limit: 16_384,
        large: None,
    };
    let source = format!("sequenceDiagram\n{}", "A->>B: hello\n".repeat(1_500));
    let time = |longest| {
        let start = Instant::now();
        let ended = draw_within(&ctx, &source, &look, &Stop::default(), longest);
        (start.elapsed(), ended.err())
    };
    // The letters are known after this one.
    let (all, _) = time(Duration::from_secs(60));
    let (short, why) = time(all / 20);
    println!("{all:?} {short:?}");
    assert_eq!(why, Some(Why::Late));
    assert!(short < all / 3, "{short:?} of {all:?}");
}

/// The places of the signs of a text, from left to right.
fn signs(ctx: &Context, source: &str) -> Vec<(String, f32)> {
    let work = Work {
        faces: Faces::of(ctx).unwrap(),
        control: OperationControl::default(),
        end: Instant::now() + LONGEST,
    };
    let (diagram, _) = accepted(source, &work.control).expect("a diagram");
    let tree = tree(&drawn(ctx, &diagram).unwrap(), &work).unwrap();
    let mut all = Vec::new();
    let mut groups = vec![tree.root()];
    while let Some(group) = groups.pop() {
        for node in group.children() {
            match node {
                usvg::Node::Group(group) => groups.push(group),
                usvg::Node::Text(text) => {
                    let glyphs = text
                        .layouted()
                        .iter()
                        .flat_map(|one| &one.positioned_glyphs);
                    all.extend(glyphs.map(|one| (one.text.clone(), one.transform().tx)));
                }
                _ => {}
            }
        }
    }
    all
}

/// The font puts some signs on the letter before them, as if `e` and "`" were an accent.
#[test]
fn a_sign_stands_beside_its_letter() {
    let ctx = Context::default();
    crate::theme::install(&ctx);
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    for sign in "`\u{b4}\u{a8}\u{af}\u{b8}\u{2c6}\u{2da}\u{2dc}^~".chars() {
        for source in [
            format!("graph TD\nA[use {sign}code{sign} now]"),
            format!("graph TD\nA[\"one{sign}\"]"),
            format!("sequenceDiagram\nA->>B: use one{sign} now"),
            format!("sequenceDiagram\nactor A\nA->>B: use one{sign} now"),
        ] {
            let signs = signs(&ctx, &source);
            let is_it = |pair: &&[(String, f32)]| pair[0].0 == "e";
            let at = signs.iter().rposition(|one| one.0 == sign.to_string());
            let at = at.unwrap_or_else(|| panic!("{source}"));
            let letter = signs[..at].windows(1).rfind(is_it).unwrap()[0].1;
            assert!(
                signs[at].1 > letter + metrics::SPACE_4,
                "{source}: {signs:?}"
            );
        }
    }
}

/// A source with bare labels and many `%%`, and the same one with its labels in quotes and without its
/// comments.
fn with_comments(next: &mut impl FnMut(usize) -> usize) -> [String; 2] {
    let labels = [
        "a",
        "Text [a] %% note",
        "Text [a]",
        "50 %% off",
        "Next (x)",
        "x %% (y)",
        "a %%",
        "one {b} %% c",
        "%% [a]",
        "50 %%{ off",
    ];
    let words = ["yes", "5 %% off", "%%", "a %% b", "no (b)"];
    let comments = [
        "",
        "",
        "",
        "",
        "",
        "",
        " %% note",
        " %% why (not",
        " %% see [x]",
        " %% a --> b",
        "\n%% A[x] --> [\"y",
        " %%{ later",
        "\n%%{ later: x",
        " %%{x --> [y]}%%",
        "\n%%{init: {\n\"a\": 1}}%%",
        "\n%%{ a %%{b}%%",
    ];
    let boxes = [("[", "]"), ("(", ")"), ("{", "}"), ("([", "])"), (">", "]")];
    let around = [("--", "-->"), ("-.", ".->"), ("==", "==>"), ("--", "---")];
    let mut both = ["graph TD\n"; 2].map(str::to_owned);
    let mut add = |bare: &str, quoted: &str| {
        both[0].push_str(bare);
        both[1].push_str(quoted);
    };
    for line in 0..1 + next(3) {
        for at in 0..1 + next(2) {
            if at > 0 {
                let (from, to) = around[next(around.len())];
                let said = words[next(words.len())];
                match next(3) {
                    0 => add(
                        &format!(" {from} {said} {to} "),
                        &format!(" {from} \"{said}\" {to} "),
                    ),
                    1 => add(&format!(" -->|{said}| "), &format!(" -->|\"{said}\"| ")),
                    _ => add(" --> ", " --> "),
                }
            }
            let name = format!("n{line}{at}");
            add(&name, &name);
            if next(3) > 0 {
                let (open, close) = boxes[next(boxes.len())];
                let label = labels[next(labels.len())];
                add(
                    &format!("{open}{label}{close}"),
                    // In quotes the renderer would cut it.
                    &format!("{open}\"{}\"{close}", label.replace("%%{", "%#37;{")),
                );
            }
        }
        add(comments[next(comments.len())], "");
        add("\n", "\n");
    }
    both
}

/// What a `%%` takes away is never a box, an arrow or a word of them.
#[test]
fn a_comment_takes_nothing_with_it() {
    let mut next = numbers(23);
    let control = OperationControl::default();
    let say = |of: &Meaning| -> Vec<_> {
        let arrows = of.arrows.iter();
        let arrows = arrows.map(|[from, to, words, _]| format!("{from} {to} {}", spoken(words)));
        let boxes = of.boxes.iter();
        let boxes = boxes.map(|[name, label, _]| format!("{name} {}", spoken(label)));
        boxes.chain(arrows).collect()
    };
    let (mut same, mut refused, mut with_one, mut taken) = (0, 0, 0, 0);
    for _ in 0..SOURCES * 2 {
        let [bare, quoted] = with_comments(&mut next);
        let ours = accepted(&bare, &control);
        let ours = ours.map(|(ours, _)| Meaning::of(ours.source(), &control).unwrap());
        if let Some(right) = Meaning::of(&bare, &control) {
            assert_eq!(ours.as_ref().map(say), Some(say(&right)), "{bare}");
            taken += 1;
            continue;
        }
        let Some(ours) = ours else {
            refused += 1;
            continue;
        };
        let right = Meaning::of(&quoted, &control).expect("quotes are right");
        assert_eq!(say(&ours), say(&right), "{bare}");
        same += 1;
        with_one += usize::from(bare.contains("%% note\n") || bare.contains("(not\n"));
    }
    println!("{same} the same, {refused} refused, {with_one} with a comment, {taken} taken");
    assert!(
        same > SOURCES / 12 && with_one > 40 && taken > 200,
        "{same} {with_one} {taken}"
    );
}

/// The circle of a number has the same size in both ways of the renderer: 10 points.
#[test]
fn a_number_leaves_room_for_the_words() {
    let ctx = Context::default();
    crate::theme::install(&ctx);
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    // The second one is drawn twice as large.
    for (who, right, large) in [("participant", 10, 12), ("actor", 5, 6)] {
        let source = format!("sequenceDiagram\nautonumber\n{who} A\nA->>B: x");
        let svg = drawn(&ctx, &Diagram::read(&source).unwrap()).unwrap();
        let has = |radius: i32| svg.contains(&format!(" r=\"{radius}\""));
        assert!(has(right) && !has(large), "{who}");
    }
}
