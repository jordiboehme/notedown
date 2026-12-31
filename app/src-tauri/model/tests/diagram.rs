//! The source of a diagram: which ones are drawn, what is put right in them, what is dropped, and what
//! VoiceOver says of them.

use std::time::Duration;

use notedown_app_model::diagram::{Diagram, LONGEST, can_be_drawn};
use notedown_app_model::markdown::{parse, raw};

const USUAL: &str = include_str!("../../gui/tests/data/diagrams-usual.md");
const FORMS: &str = include_str!("../../gui/tests/data/diagrams-forms.md");

/// Too short to say how it grows.
const SHORT: Duration = Duration::from_millis(1);

/// The source as it goes to the renderer, without the line of the kind.
fn put_right(lines: &str) -> String {
    let one = Diagram::put_right(&format!("graph TD\n{lines}")).expect("a flowchart");
    let rest = one.source().strip_prefix("graph TD\n").expect("its kind");
    rest.trim_end().to_owned()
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
        ("A %%{x --> B[y]}%% C", "A   C"),
        // One without an end is a comment.
        ("A\n%%{ TODO: more\nB", "A\nB"),
        ("A[a (b)] --> B %%{ later\nC", "A[\"a (b)\"] --> B\nC"),
        (
            "A[a]\n%%{ later\nB[b]\nC\n%%{x}%%\nD",
            "A[\"a\"]\nB[\"b\"]\nC\nD",
        ),
        ("%%{ a %%{b}%% B[c]", "B[\"c\"]"),
        // Taking one out makes no other one.
        ("A %%%{x}%%%{init: 1}%% B", "A"),
        // What stands behind one of them stays.
        (
            "A\nclick A \"https://example.com/a;b\"; B --> C",
            "A\nB --> C",
        ),
        ("A\nclick A callback;B --> C", "A\nB --> C"),
        ("A:::red-->B", "A-->B"),
        ("A:::red---B", "A---B"),
        ("A:::big-one-.->B", "A-.->B"),
        ("accTitle: a\nA\naccDescr : b", "A"),
        ("accDescr {a}\nA\naccDescr {\nb\n}\nB", "A\nB"),
        // The same words as names.
        (
            "accTitle[a (b)] --> accDescr[c]",
            "accTitle[\"a (b)\"] --> accDescr[\"c\"]",
        ),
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
        let one = Diagram::put_right(&format!("sequenceDiagram\n{lines}")).expect("a sequence");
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

/// `%%` is only a comment where nothing else can be meant.
#[test]
fn a_comment_that_can_be_something_else_is_refused() {
    let right = |lines: &str| Diagram::put_right(&format!("graph TD\n{lines}"));
    for doubtful in [
        // Something is open before it.
        "A[Text [a] %% note",
        "A>Text %% note",
        "A -->|yes %% no",
        "A -- yes %% no",
        "A -. yes %% no",
        "A --> %% no",
        "A & %% no",
        "A --x %% no",
        // Something ends behind it.
        "A --> B %% see [x]",
        "A --> B %% a --> b",
        "A --> B %% a \" b",
        // These are no settings.
        "A[50 %%{x]\nB",
        "A[50%%{x]\nB",
        "A --> B %%{ see [x]",
        // What stands behind the second one is no part of the first.
        "A %%{ a %%{b}%% B",
        "A[\"a\n%%{ b\"] %%{c}%%\nB[d]\nC[\"e\"]",
        "A\naccDescr {\nB",
    ] {
        assert!(right(doubtful).is_none(), "{doubtful}");
    }
    for (written, kept) in [
        ("A[a [b]] --> B %% note", "A[\"a [b]\"] --> B"),
        ("A -- yes --> B>c] %% note", "A -- \"yes\" --> B>\"c\"]"),
        ("A -->|yes| back-end; %% note", "A -->|\"yes\"| back-end"),
        ("A -. yes .-> B %% note", "A -. \"yes\" .-> B"),
        ("A[\"50 %% [x\"] %% note (", "A[\"50 %% [x\"]"),
        ("A[\"b\naccDescr {c}\"]", "A[\"b\naccDescr {c}\"]"),
    ] {
        assert_eq!(put_right(written), kept, "{written}");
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

/// The time of the processor for this thread alone, so that other work on the Mac does not count.
fn time_of_this_thread() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the clock is one that each system has, and `time` lives until the call ends.
    let done = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    assert_eq!(done, 0);
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// Brackets that do not fit together are looked at from each box: that has no limit, only a quick way.
#[test]
fn a_long_source_with_odd_brackets_is_put_right_too() {
    for (part, right) in [
        ("A[(a)b];", "A[\"(a)b\"]"),
        ("A[[a] b];", "A[\"[a] b\"]"),
        ("A[(a) b (c)];", "A[\"(a) b (c)\"]"),
    ] {
        let source = format!("graph TD\n{}", part.repeat((LONGEST - 20) / part.len()));
        let diagram = Diagram::put_right(&source).expect(part);
        let lines: Vec<&str> = diagram.source().lines().skip(1).collect();
        assert!(lines.len() > 1_000, "{part}");
        assert!(
            lines.iter().all(|line| *line == right),
            "{part}: {}",
            lines[0]
        );
    }
}

/// What is remembered of a line is right for each kind of arrow, each bracket and only for this line.
#[test]
fn what_is_known_of_a_line_changes_no_result() {
    for (source, right) in [
        ("A -- b; C == d ==> E", "A -- b\nC == \"d\" ==> E"),
        (
            "A -- b and more words\nC -- d --> E",
            "A -- b and more words\nC -- \"d\" --> E",
        ),
        ("A[x [y] --> z] --> B", "A[\"x [y] --> z\"] --> B"),
        ("A[x [y] --> B", "A[\"x [y\"] --> B"),
        ("A([a) b]) --> B", "A([\"a) b\"]) --> B"),
        ("A([a [x] b]) --> B", "A([\"a [x] b\"]) --> B"),
        ("A[\"x] --> y\"] --> B", "A[\"x] --> y\"] --> B"),
        (
            "subgraph g\nA\nend ; B[(c) d]",
            "subgraph g\nA\nend\nB[\"(c) d\"]",
        ),
    ] {
        let diagram = Diagram::put_right(&format!("graph TD\n{source}")).expect(source);
        assert_eq!(
            diagram.source().trim_end(),
            format!("graph TD\n{right}"),
            "{source}"
        );
    }
}

/// Sources of two lengths, the second one four times the first: it takes about four times as long, and
/// not sixteen times. Gives what does not.
fn grows_too_fast(part: &str, lengths: [usize; 2]) -> Option<String> {
    type Way = fn(&str) -> Option<Diagram>;
    let ways: [(&str, Way); 4] = [
        ("graph TD", Diagram::read),
        ("graph TD", Diagram::put_right),
        ("sequenceDiagram", Diagram::read),
        ("sequenceDiagram", Diagram::put_right),
    ];
    let slow = ways.iter().position(|(kind, read)| {
        let sources = lengths.map(|length| {
            let count = (length - 20) / part.len();
            format!("{kind}\n{}", part.repeat(count))
        });
        // A busy Mac can disturb one try, and what grows too fast fails in each.
        !(0..5).any(|_| {
            let [short, long] = sources.each_ref().map(|source| {
                let start = time_of_this_thread();
                std::hint::black_box(read(source));
                time_of_this_thread() - start
            });
            long < short * 8 + SHORT
        })
    });
    slow.map(|way| format!("{} {}", ways[way].0, ["read", "put right"][way % 2]))
}

/// Repeats what can be made of two and three of these, and takes each `step`th of the three. Gives how many
/// there were.
fn try_parts(step: usize) -> usize {
    let bits = [
        "A",
        "é",
        "x",
        " ",
        "\n",
        "\r",
        ";",
        ":",
        "\"",
        "`",
        "[",
        "]",
        "(",
        ")",
        "{",
        "}",
        "|",
        "/",
        "<",
        ">",
        "-",
        "=",
        ".",
        "--",
        "-.",
        "==",
        "-->",
        "->>",
        "&",
        "#",
        "@{",
        "&lt;",
        "%%",
        "%%{",
        "}%%",
        ":::",
        "A[",
        "A[\"",
        "http://a",
        "style ",
        "class ",
        "click ",
        "subgraph ",
        "end",
        "direction ",
        "accDescr",
        "box ",
    ];
    let twos = bits
        .iter()
        .flat_map(|one| bits.map(|two| format!("{one}{two}")));
    let threes = twos
        .clone()
        .flat_map(|two| bits.map(|three| format!("{two}{three}")));
    let mut count = 0;
    for part in twos.chain(threes.step_by(step)) {
        // Short ones first. What looks slow there can still come to its limit.
        let short = [LONGEST / 32, LONGEST / 8];
        let slow = grows_too_fast(&part, short)
            .and_then(|_| grows_too_fast(&part, [LONGEST / 4, LONGEST]));
        assert_eq!(slow, None, "{part:?}");
        count += 1;
    }
    count
}

/// Nobody can name all places that look through the rest of a source again and again, so they are searched.
#[test]
fn no_part_makes_a_long_source_slow() {
    let count = try_parts(97);
    println!("{count} parts");
    assert!(count > 3_000);
}

/// All of them, for a release build: `cargo test --release -- --ignored all_parts`.
#[test]
#[ignore = "takes minutes"]
fn all_parts_are_quick() {
    println!("{} parts", try_parts(1));
}

#[test]
fn hostile_sources_end() {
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
        "\n%%{x%%{y}%%",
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
        "[\"\n",
        "[\"a\"\n",
        "[\"a\n",
        "\"\n",
        " \"",
        "[\"\"\"\n",
        "accDescr {\n",
        "\naccDescr {}",
        "a-",
        "a-b",
        " ",
        "\t",
        "\n",
        "\n ",
        "A \n",
        "style ",
        "style A;",
        "click ",
        "click A \"",
        "click A;",
        "%% a\n",
        "%% \"\n",
        " %%",
        "A %%{y\n",
        "\n%%{x\"%%{y}%%",
        "subgraph ",
        "accDescr ",
        "accTitle: a\n",
        "A@{",
        "rect ",
        "link A: ",
        "--A;",
        "-.A;",
        "== a;",
        "\n\"A[\"xstyle ",
        "A[\"x];",
        "A[(a)b];",
        "style o&lt;",
        "style A;",
    ];
    for part in parts {
        assert_eq!(
            grows_too_fast(part, [LONGEST / 4, LONGEST]),
            None,
            "{part:?}"
        );
        // A refusal would be quick too.
        for kind in ["graph TD", "sequenceDiagram"] {
            let source = format!("{kind}\n{}", part.repeat((LONGEST - 20) / part.len()));
            assert!(Diagram::written(&source).is_some(), "{part:?} {kind}");
            assert!(Diagram::read(&source).is_some(), "{part:?} {kind}");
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
        for read in [Diagram::written, Diagram::read, Diagram::put_right] {
            if let Some(one) = read(&source) {
                assert!(!one.source().contains("%%{"), "{source}");
            }
        }
    }
}
