//! The source of a diagram: which ones are drawn, what is put right in them, what is dropped, and what
//! VoiceOver says of them.

use std::time::{Duration, Instant};

use notedown_app_model::diagram::{Diagram, LONGEST, can_be_drawn};
use notedown_app_model::markdown::{parse, raw};

const USUAL: &str = include_str!("../../gui/tests/data/diagrams-usual.md");
const FORMS: &str = include_str!("../../gui/tests/data/diagrams-forms.md");

/// The source as it goes to the renderer, without the line of the kind.
fn put_right(lines: &str) -> String {
    let one = Diagram::read(&format!("graph TD\n{lines}")).expect("a flowchart");
    let rest = one.source().strip_prefix("graph TD\n").expect("its kind");
    rest.trim_end().to_owned()
}

fn labels(source: &str) -> Vec<String> {
    Diagram::read(source).expect("a diagram").labels().to_vec()
}

/// The diagrams of a page.
fn diagrams(page: &str) -> Vec<String> {
    let doc = parse(page);
    let all = (0..doc.groups().len()).filter_map(|group| doc.diagram(group));
    all.map(str::to_owned).collect()
}

#[test]
fn a_page_knows_its_diagrams() {
    assert_eq!(diagrams(USUAL).len(), 30);
    assert_eq!(diagrams(FORMS).len(), 53);
    let page = "```mermaid\ngraph TD\n\n  A --> B\n```\n\n```rust\ngraph TD\n```\n\n|a|\n|-|\n|b|\n\n~~~ Mermaid x\npie\n~~~";
    assert_eq!(diagrams(page), ["graph TD\n\n  A --> B", "pie"]);
    assert_eq!(raw(page).groups().len(), 0);
    // A line that is cut into pieces is whole here.
    let long = format!("graph TD\nA[{}]", "word ".repeat(900));
    assert_eq!(diagrams(&format!("```mermaid\n{long}\n```")), [long]);
}

#[test]
fn only_two_kinds_are_drawn() {
    for source in [
        "graph TD\nA",
        "\n\n  flowchart LR; A",
        "%% note\n%%{init: {}}%%\ngraph TD\nA",
        "sequenceDiagram\nA->>B: c",
        "graph",
    ] {
        assert!(can_be_drawn(source), "{source}");
        assert!(Diagram::read(source).is_some(), "{source}");
    }
    for source in [
        "",
        " \n ",
        "%% graph TD",
        "mindmap\n  a",
        "pie\n\"a\": 1",
        "timeline",
        "stateDiagram-v2",
        // It would ask for another layout, whose licence is not ours.
        "flowchart-elk TD\nA",
        "graphs TD",
        "Buy bread",
        "---\nconfig:\n  theme: dark\n---\ngraph TD\nA",
    ] {
        assert!(!can_be_drawn(source), "{source}");
        assert!(Diagram::read(source).is_none(), "{source}");
    }
    let long = |len: usize| format!("graph TD\n{}", "A".repeat(len - 9));
    assert!(can_be_drawn(&long(LONGEST)));
    assert!(!can_be_drawn(&long(LONGEST + 1)));
    assert!(Diagram::read(&long(LONGEST + 1)).is_none());
}

#[test]
fn labels_get_their_quotes() {
    for (written, right) in [
        ("A[a] --> B[b]", "A[\"a\"] --> B[\"b\"]"),
        ("A[OCR model (qwen)]", "A[\"OCR model (qwen)\"]"),
        ("A(call (Tom)) --> B", "A(\"call (Tom)\") --> B"),
        ("A[(old) plan]", "A[\"(old) plan\"]"),
        ("A[list [1]] --> B[x]", "A[\"list [1]\"] --> B[\"x\"]"),
        ("A[one [1] - two] --> B", "A[\"one [1] - two\"] --> B"),
        ("A[a] b] --> B", "A[\"a] b\"] --> B"),
        ("A{a {b}?}", "A{\"a {b}?\"}"),
        ("A[a|b] -->|c (d)| B", "A[\"a|b\"] -->|\"c (d)\"| B"),
        // Quotes that are there stay, and one alone is a letter.
        ("A[\"a [b]\"] --> B", "A[\"a [b]\"] --> B"),
        ("A[5\" pipe] --> B", "A[\"5#quot; pipe\"] --> B"),
        ("A[say \"no\" to it]", "A[\"say #quot;no#quot; to it\"]"),
        ("A[]", "A[\" \"]"),
        // The shapes.
        ("A([a]) --> B[(b)]", "A([\"a\"]) --> B[(\"b\")]"),
        ("A((a)) --> B(((b)))", "A((\"a\")) --> B(((\"b\")))"),
        ("A[[a]] --> B{{b}}", "A[[\"a\"]] --> B{{\"b\"}}"),
        ("A>a b]", "A>\"a b\"]"),
        ("A[/a b/] --> B[\\c\\]", "A[/\"a b\"/] --> B[\\\"c\"\\]"),
        ("A[/a b\\] --> B[/home]", "A[/\"a b\"\\] --> B[\"/home\"]"),
        // The words on an arrow.
        ("A -- a (b) --> B", "A -- \"a (b)\" --> B"),
        ("A -- e-mail --- B", "A -- \"e-mail\" --- B"),
        ("A -. a .-> B", "A -. \"a\" .-> B"),
        ("A == a ==> B", "A == \"a\" ==> B"),
        ("A <-- a --> B", "A <-- \"a\" --> B"),
        ("A -- a --x B", "A -- \"a\" --x B"),
        ("A -->|\"a\"| B", "A -->|\"a\"| B"),
        // Arrows without words.
        ("A --> B --- C <--> D", "A --> B --- C <--> D"),
        ("A -.-> B ==> C", "A -.-> B ==> C"),
        ("A --x B --o C ~~~ D", "A --x B --o C ~~~ D"),
        ("A-->B[b]-->C", "A-->B[\"b\"]-->C"),
        ("A[a] & B[b] --> C", "A[\"a\"] & B[\"b\"] --> C"),
        ("Größe[a] --> 朝[b]", "Größe[\"a\"] --> 朝[\"b\"]"),
        // Statements in one line.
        ("A --> B; B --> C[a; b];", "A --> B\nB --> C[\"a; b\"]"),
        ("A -->|a &lt; b| B; C", "A -->|\"a &lt; b\"| B\nC"),
        // A word of the language is no name.
        ("A --> end[x]", "A --> end_[\"x\"]"),
        ("A --> end", "A --> end_[\"end\"]"),
        ("A --> end\nend[x]", "A --> end_\nend_[\"x\"]"),
        ("A --> bend", "A --> bend"),
        // Groups.
        ("subgraph one\nend", "subgraph one\nend"),
        ("subgraph one[a (b)]\nend", "subgraph one[\"a (b)\"]\nend"),
        (
            "subgraph My home (old)\nend",
            "subgraph group_1[\"My home (old)\"]\nend",
        ),
        ("subgraph \"a b\"\nend", "subgraph group_1[\"a b\"]\nend"),
        (
            "subgraph a [1] b\nend",
            "subgraph group_1[\"a [1] b\"]\nend",
        ),
        ("  direction LR", "direction LR"),
        // What nobody can put right is as it was.
        ("A[open --> B", "A[open --> B"),
    ] {
        assert_eq!(put_right(written), right, "{written}");
    }
}

#[test]
fn colours_links_and_settings_are_dropped() {
    for (written, right) in [
        ("A\nstyle A fill:#f9f", "A"),
        (
            "A\nclassDef red fill:#f00\nclass A red\nlinkStyle 0 stroke:#f00",
            "A",
        ),
        ("A:::red --> B[b]:::big-one", "A --> B[\"b\"]"),
        ("A\nclick A \"https://example.com\"\nclick A callback", "A"),
        ("A\nclick A href https://example.com/a;b", "A"),
        ("A %%{init: {\"theme\": \"dark\"}}%% --> B", "A   --> B"),
        ("%% note\nA\n  %% note", "A"),
        ("%%{init: {\n\"theme\": \"dark\"\n}}%%\nA", "A"),
        ("A\n%%{init: {\"theme\": \"dark\"", "A"),
        // Taking one out makes no other one.
        ("A %%%{x}%%%{init: 1}%% B", "A"),
        // The same words as names.
        ("style --> class[a]", "style --> class[\"a\"]"),
        ("click -- a --> B", "click -- \"a\" --> B"),
    ] {
        let right_now = put_right(written);
        assert!(!right_now.contains("%%{"), "{right_now}");
        if written.contains("%%%") {
            continue;
        }
        assert_eq!(right_now, right, "{written}");
    }
    let sequence = |lines: &str| {
        let one = Diagram::read(&format!("sequenceDiagram\n{lines}")).expect("a sequence");
        let rest = one
            .source()
            .strip_prefix("sequenceDiagram\n")
            .expect("its kind");
        rest.trim_end().to_owned()
    };
    for (written, right) in [
        ("A->>B: a (b) [c]", "A->>B: a (b) [c]"),
        ("link A: Home @ https://example.com\nA->>B: a", "A->>B: a"),
        (
            "links A: {\"Home\": \"https://example.com\"}\nA->>B: a",
            "A->>B: a",
        ),
        ("properties A: {\"class\": \"x\"}\nA->>B: a", "A->>B: a"),
        ("link->>B: a", "link->>B: a"),
        (
            "rect rgb(1, 2, 3)\nA->>B: a\nend",
            "rect transparent\nA->>B: a\nend",
        ),
        ("box rgb(1,2,3) Home\nend", "box transparent Home\nend"),
        ("box Aqua Home\nend", "box transparent Home\nend"),
        ("box Our home\nend", "box transparent Our home\nend"),
        ("A->>B: a; B->>A: b", "A->>B: a\nB->>A: b"),
        ("A->>B: a; then b", "A->>B: a#59; then b"),
        ("A->>B: 5 #lt; 7", "A->>B: 5 #lt; 7"),
        ("A->>B: a %%{init: 1}%%", "A->>B: a"),
    ] {
        assert_eq!(sequence(written), right, "{written}");
    }
}

#[test]
fn voiceover_gets_the_boxes_in_their_order() {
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
        ("graph TD", &[]),
    ] {
        assert_eq!(labels(source), right, "{source}");
    }
}

#[test]
fn only_a_flowchart_can_be_narrower() {
    let can = |source: &str| Diagram::read(source).unwrap().can_be_narrower();
    assert!(can("graph LR\nA --> B") && can("%% one\nflowchart TD\nA"));
    assert!(!can("sequenceDiagram\nA->>B: c"));
}

#[test]
fn a_source_stays_out_of_debug() {
    let one = Diagram::read("graph TD\nA[secret]").unwrap();
    assert!(!format!("{one:?}").contains("secret"));
}

#[test]
fn hostile_sources_end() {
    let long = |part: &str| {
        let count = (LONGEST - 20) / part.len();
        format!("graph TD\n{}", part.repeat(count))
    };
    let parts = [
        "[",
        "(",
        "{",
        "|",
        "\"",
        "A[",
        "A[a",
        "A[\"",
        "A|",
        "A -- ",
        "A -- a",
        "; ",
        "%%{",
        "%%{x}%%",
        "%",
        ":::",
        "A[a]",
        "A[a] --> ",
        "subgraph a b\n",
        "end\n",
        "A & ",
        "é",
        "A[a] b",
        "A[(",
        "&lt;",
        "A[a]]",
        "A[[a] - ",
        "\";",
        ";\"a",
        "A[a;",
        "x--",
        "A -- \"",
        "<br>",
        "a:b;",
        "<",
        "\\",
        "/",
        "#",
        "\u{0}",
        "\u{202e}",
    ];
    for part in parts {
        for source in [
            long(part),
            long(part).replace("graph TD", "sequenceDiagram"),
        ] {
            let start = Instant::now();
            let one = Diagram::read(&source);
            let took = start.elapsed();
            assert!(one.is_some(), "{part}");
            // A slow machine and a build without optimization.
            assert!(took < Duration::from_secs(1), "{part}: {took:?}");
        }
    }
    let lines = "A->>B: a; b\n".repeat(1_500);
    assert!(Diagram::read(&format!("sequenceDiagram\n{lines}")).is_some());
}

/// Cuts and swaps parts of real sources. Nothing panics, and nothing that was dropped comes back.
#[test]
fn changed_sources_end_too() {
    let all: Vec<Vec<char>> = diagrams(USUAL)
        .iter()
        .chain(&diagrams(FORMS))
        .map(|one| one.chars().collect())
        .collect();
    let bits = [
        "[",
        "]",
        "\"",
        "|",
        ";",
        "%%{",
        "}%%",
        "-->",
        "--",
        "end",
        "é",
        "\n",
        ":::",
        "subgraph ",
    ];
    let mut seed = 7_u64;
    let mut next = |most: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % most.max(1)
    };
    for _ in 0..4_000 {
        let mut one = all[next(all.len())].clone();
        for _ in 0..1 + next(8) {
            let at = next(one.len());
            match next(3) {
                0 => {
                    let end = (at + next(20)).min(one.len());
                    one.drain(at..end);
                }
                1 => {
                    one.splice(at..at, bits[next(bits.len())].chars());
                }
                _ => {
                    let end = (at + next(40)).min(one.len());
                    let part: Vec<_> = one[at..end].to_vec();
                    one.splice(at..at, part);
                }
            }
        }
        let source: String = one.into_iter().collect();
        if let Some(one) = Diagram::read(&source) {
            assert!(!one.source().contains("%%{"), "{source}");
        }
    }
}
