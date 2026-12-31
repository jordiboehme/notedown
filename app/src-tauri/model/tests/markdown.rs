//! The Markdown of a page: what each element becomes, what a copy gives, and texts that want to harm.

use std::ops::Range;
use std::time::{Duration, Instant};

use notedown_app_model::markdown::{
    Address, Align, COLUMNS, DEEPEST, Doc, Kind, LONGEST, Level, Of, Piece, Shift, Sign, Style,
    parse, raw,
};

const GARDEN: &str = include_str!("../../gui/tests/data/garden.md");

fn text<'a>(doc: &'a Doc, piece: &Piece) -> &'a str {
    &doc.text()[piece.text.clone()]
}

/// Each piece with its kind.
fn pieces(source: &str) -> Vec<(Kind, String)> {
    let doc = parse(source);
    let pieces = doc.pieces().iter();
    pieces
        .map(|piece| (piece.kind, text(&doc, piece).to_owned()))
        .collect()
}

fn paragraph(text: &str) -> (Kind, String) {
    (Kind::Paragraph, text.to_owned())
}

/// The parts of the text with a style.
fn styled(doc: &Doc) -> Vec<(&str, Style)> {
    let all = doc.styles(&(0..doc.text().len()));
    all.map(|(at, style)| (&doc.text()[at], style)).collect()
}

fn signs(doc: &Doc) -> Vec<Vec<(usize, Sign)>> {
    let of = |piece: &Piece| {
        let marks = doc.marks(piece).iter();
        marks.map(|mark| (mark.level, mark.sign)).collect()
    };
    doc.pieces().iter().map(of).collect()
}

// What each element becomes

#[test]
fn headings_and_paragraphs() {
    assert_eq!(
        pieces("# One\n\nTwo\nthree\\\nfour  \nfive\n\n### Six\n---"),
        [
            (Kind::Heading(1), "One".to_owned()),
            paragraph("Two three\nfour\nfive"),
            (Kind::Heading(3), "Six".to_owned()),
            (Kind::Rule, String::new()),
        ]
    );
    assert!(pieces("").is_empty() && pieces(" \n\n ").is_empty());
}

#[test]
fn the_styles_of_words() {
    let doc = parse("a **b *c*** ~~d~~ `e **f**` g<sup>h</sup><sub>i</sub> &amp; \\*j\\*");
    assert_eq!(doc.text(), "a b c d e **f** ghi & *j*");
    let plain = Style::default();
    let bold = Style {
        is_bold: true,
        ..plain
    };
    assert_eq!(
        styled(&doc),
        [
            ("b ", bold),
            (
                "c",
                Style {
                    is_italic: true,
                    ..bold
                }
            ),
            (
                "d",
                Style {
                    is_struck: true,
                    ..plain
                }
            ),
            (
                "e **f**",
                Style {
                    is_code: true,
                    ..plain
                }
            ),
            (
                "h",
                Style {
                    shift: Shift::Up,
                    ..plain
                }
            ),
            (
                "i",
                Style {
                    shift: Shift::Down,
                    ..plain
                }
            ),
        ]
    );
    // Only a part of a style.
    let at = doc.text().find("**f").unwrap();
    let part: Vec<_> = doc.styles(&(at..at + 3)).collect();
    assert_eq!(part.len(), 1);
    assert_eq!(part[0].0, at..at + 3);
    assert_eq!(doc.styles(&(0..1)).count(), 0);
}

#[test]
fn a_br_is_a_line_break() {
    assert_eq!(pieces("a<br>b<BR/> c <br /> d"), [paragraph("a\nb\nc \nd")]);
    // The line end behind it is the same one.
    assert_eq!(pieces("a<br>\nb\n<br>\nc"), [paragraph("a\nb \nc")]);
    assert_eq!(pieces("a<br><br>b"), [paragraph("a\n\nb")]);
    assert_eq!(pieces("- a<br>b\n- c"), [paragraph("a\nb"), paragraph("c")]);
    // On a line of its own Markdown calls it a block of HTML.
    assert_eq!(
        pieces("<br>\na<br/>b\n\nc"),
        [paragraph("a\nb"), paragraph("c")]
    );
    assert_eq!(pieces("a\n\n<br>\n\nb"), [paragraph("a"), paragraph("b")]);
    // At the ends there is nothing to break.
    assert_eq!(
        pieces("<br>a<br><br>\n\nb"),
        [paragraph("a"), paragraph("b")]
    );
    // In code it stays, and what only looks like it too.
    assert_eq!(pieces("`a<br>b`"), [paragraph("a<br>b")]);
    assert_eq!(pieces("    a<br>b"), [(Kind::Code, "a<br>b".to_owned())]);
    let other = "a<br class=\"x\">b<brx>c<br";
    assert_eq!(pieces(other), [paragraph(other)]);
    assert_eq!(raw("a<br>b").text(), "a<br>b");
}

#[test]
fn a_br_in_a_cell_keeps_the_table() {
    let doc = parse("|a|b|\n|-|-|\n|<br>one<br>twenty<br><br>|x<br/>y|\n|~~c<br><br>~~|d|");
    let row = &doc.pieces()[1];
    let cells: Vec<_> = doc
        .cells(row)
        .iter()
        .map(|cell| &doc.text()[cell.clone()])
        .collect();
    assert_eq!(cells, ["one\ntwenty", "x\ny"]);
    assert_eq!(doc.pieces().len(), 3);
    // A style ends with its cell.
    let struck: Vec<_> = styled(&doc).into_iter().map(|(text, _)| text).collect();
    assert_eq!(struck, ["c"]);
    // The column is as wide as the widest line of it.
    let source = "|a|\n|-|\n|one<br>two<br>three<br>four|\n|fifteen letters|";
    let doc = parse(source);
    let Of::Table(columns) = &doc.groups()[0].of else {
        panic!("a table");
    };
    assert_eq!(&doc.text()[columns[0].widest[0].clone()], "fifteen letters");
}

#[test]
fn lists_with_numbers_boxes_and_lists_in_them() {
    let doc = parse("9. a\n10. b\n    - c\n\n      d\n    - [x] e\n\nf\n\n- [ ] g\n-\n- - h");
    let texts: Vec<_> = doc.pieces().iter().map(|one| text(&doc, one)).collect();
    assert_eq!(texts, ["a", "b", "c", "d", "e", "f", "g", "", "h"]);
    let one = |level, sign| vec![(level, sign)];
    assert_eq!(
        signs(&doc),
        [
            one(0, Sign::Number(9)),
            one(0, Sign::Number(10)),
            one(1, Sign::Dot),
            vec![],
            one(1, Sign::Box(true)),
            vec![],
            one(0, Sign::Box(false)),
            one(0, Sign::Dot),
            vec![(0, Sign::Dot), (1, Sign::Dot)],
        ]
    );
    let levels = |piece: usize| doc.levels(&doc.pieces()[piece]);
    let [Level::List(outer), Level::List(inner)] = levels(3) else {
        panic!("{:?}", levels(3));
    };
    assert_eq!([*outer, *inner].map(|list| doc.highest(list)), [10, 0]);
    assert_eq!(levels(0), [Level::List(*outer)]);
    assert_eq!(levels(5), []);
}

#[test]
fn quotes_in_quotes() {
    let doc = parse("> a\n> > b\n>\n> - c\n\nd");
    let levels: Vec<_> = doc
        .pieces()
        .iter()
        .map(|one| doc.levels(one).len())
        .collect();
    assert_eq!(levels, [1, 2, 2, 0]);
    assert_eq!(doc.levels(&doc.pieces()[1]), [Level::Quote, Level::Quote]);
}

#[test]
fn a_table_with_its_columns() {
    let doc =
        parse("Before\n\n|A|B|C|D|\n|--|:-:|--:|:--|\n|one|two words||x|\n|a **b**|\t|\n\nAfter");
    let rows = &doc.pieces()[1..4];
    let is_head: Vec<_> = rows.iter().map(|row| row.kind).collect();
    let row = |is_head| Kind::Row { is_head };
    assert_eq!(is_head, [row(true), row(false), row(false)]);
    assert_eq!(text(&doc, &rows[1]), "one\ttwo words\t\tx");
    let cells = |row: &Piece| -> Vec<&str> {
        let cells = doc.cells(row).iter();
        cells.map(|cell| &doc.text()[cell.clone()]).collect()
    };
    assert_eq!(cells(&rows[1]), ["one", "two words", "", "x"]);
    // Empty ones at the end take no memory.
    assert_eq!(cells(&rows[2]), ["a b"]);
    let group = &doc.groups()[rows[0].group.unwrap()];
    assert_eq!(group.pieces, 1..4);
    let Of::Table(columns) = &group.of else {
        panic!("a table");
    };
    let aligns: Vec<_> = columns.iter().map(|column| column.align).collect();
    assert_eq!(
        aligns,
        [Align::Left, Align::Middle, Align::Right, Align::Left]
    );
    let widest = |column: usize| &doc.text()[columns[column].widest[0].clone()];
    assert_eq!([widest(0), widest(1)], ["one", "two words"]);
    assert_eq!(&doc.text()[columns[1].word.clone()], "words");
    assert_eq!(doc.pieces()[4].group, None);
}

#[test]
fn code_has_a_piece_for_each_line() {
    let doc = parse("```mermaid\ngraph TD;\n\n  A --> B;\n```\n\n    indented <b>\n");
    let lines: Vec<_> = doc.pieces().iter().map(|one| text(&doc, one)).collect();
    assert_eq!(lines, ["graph TD;", "", "  A --> B;", "indented <b>"]);
    assert!(doc.pieces().iter().all(|piece| piece.kind == Kind::Code));
    let groups: Vec<_> = doc
        .groups()
        .iter()
        .map(|group| (&group.of, group.pieces.clone()))
        .collect();
    let code = |language: &str, widest: &str| Of::Code {
        language: language.to_owned(),
        widest: {
            let at = doc.text().find(widest).unwrap();
            at..at + widest.len()
        },
    };
    assert_eq!(
        groups,
        [
            (&code("mermaid", "  A --> B;"), 0..3),
            (&code("", "indented <b>"), 3..4)
        ]
    );
    // One without a line has its place too.
    assert_eq!(pieces("```\n```"), [(Kind::Code, String::new())]);
    // The fence never ends.
    assert_eq!(parse("```rust\nfn a() {}\nb").pieces().len(), 2);
}

// What is not trusted

#[test]
fn other_html_is_text() {
    for source in [
        "a <b>c</b> <script>alert(1)</script>",
        "a <img src=\"https://example.org/x.png\">",
        "a <!-- b --> c",
        "a <sup>b",
        "a b</sub>",
        "a <sup class=\"b\">c</sup >",
    ] {
        assert_eq!(pieces(source), [paragraph(source)], "{source}");
    }
    let block = "<div onclick=\"x()\">\n  <p>Two **beds**</p>\n</div>";
    assert_eq!(pieces(block), [paragraph(block)]);
    // One in the other has no effect of its own.
    let doc = parse("a<sup>b<sup>c</sup>d");
    assert_eq!(doc.text(), "ab<sup>cd");
}

#[test]
fn only_an_address_of_the_web_is_a_link() {
    let doc =
        parse("[a](https://example.org/x) <http://b.example> [c][1]\n\n[1]: HTTPS://c.example 'T'");
    assert_eq!(doc.text(), "a http://b.example c");
    let links: Vec<_> = styled(&doc)
        .into_iter()
        .map(|(text, style)| (text, doc.link(style.link.unwrap()).unwrap().as_str()))
        .collect();
    assert_eq!(
        links,
        [
            ("a", "https://example.org/x"),
            ("http://b.example", "http://b.example"),
            ("c", "HTTPS://c.example"),
        ]
    );
    // The others show where they lead to, as text.
    for (source, seen) in [
        ("[a](javascript:alert(1))", "a (javascript:alert(1))"),
        ("[a](file:///etc/hosts)", "a (file:///etc/hosts)"),
        ("[Plan](plan.md)", "Plan (plan.md)"),
        ("<mia@example.org>", "mia@example.org"),
        ("[a]()", "a"),
        (
            "![a bed](https://example.org/x.png)",
            "a bed (https://example.org/x.png)",
        ),
        ("![](x.png)", "x.png"),
        // A picture in a link.
        ("[![a](b.png)](c)", "a (b.png) (c)"),
    ] {
        let doc = parse(source);
        assert_eq!(doc.text(), seen, "{source}");
        assert!(styled(&doc).is_empty(), "{source}");
    }
}

#[test]
fn an_address_is_one_of_the_web() {
    for good in [
        "http://a",
        "https://a.example/b?c#d",
        "HtTpS://a",
        "http://\u{e4}.example",
    ] {
        assert_eq!(Address::new(good).unwrap().as_str(), good);
    }
    for bad in [
        "",
        "a",
        "//a",
        "http:",
        "http://",
        "https:///a",
        "httpx://a",
        " http://a",
        "ftp://a",
        "mailto:a@b",
        "javascript:http://a",
        "http://a\nb",
        "http://a b",
        "http://a\u{202e}b",
        "http://a\u{200b}b",
        "http://\"a",
        // In front of the @ is not where it leads to.
        "https://bank.example:a@evil.example/",
        "https://bank.example@evil.example",
        "http://@a",
        "http://\\a",
    ] {
        assert!(Address::new(bad).is_none(), "{bad:?}");
    }
    // Behind the host an @ is only a sign.
    for good in [
        "https://a.example/@mia",
        "https://a.example?to=a@b",
        "https://a.example#a@b",
        "https://a.example\\@b",
    ] {
        assert!(Address::new(good).is_some(), "{good}");
    }
    // A sign that nobody sees.
    let hidden = "\u{34f}\u{115f}\u{1160}\u{17b4}\u{180b}\u{180f}\u{2800}\u{3164}\u{fe00}\u{fe0f}\
        \u{ffa0}\u{fff9}\u{fffb}\u{1d173}\u{1d17a}\u{e0001}\u{e0041}\u{e01ef}";
    for sign in hidden.chars() {
        let bad = format!("https://a.example/b{sign}c");
        assert!(Address::new(&bad).is_none(), "{}", sign.escape_unicode());
    }
    // It is not in a log.
    let shown = format!("{:?}", Address::new("https://secret.example"));
    assert!(!shown.contains("secret"));
}

#[test]
fn signs_that_steer_do_not_show() {
    let doc = parse("a\u{7}b\u{0}c\u{1b}[31md");
    assert_eq!(doc.text(), "ab\u{fffd}c[31md");
}

/// The source of what is too deep shows, and what follows it is as usual.
#[test]
fn what_is_too_deep_shows_as_it_was_written() {
    let deep = format!("{}end\n\nAfter", "> ".repeat(DEEPEST + 2));
    let doc = parse(&deep);
    let texts: Vec<_> = doc.pieces().iter().map(|one| text(&doc, one)).collect();
    assert_eq!(texts, ["> > end", "After"]);
    assert_eq!(doc.levels(&doc.pieces()[0]).len(), DEEPEST);
    assert_eq!(doc.levels(&doc.pieces()[1]).len(), 0);

    let row = |cell: &str| format!("|{}\n", format!("{cell}|").repeat(COLUMNS + 1));
    let wide = format!("{}{}{}", row("a"), row("-"), row("b"));
    let doc = parse(&format!("{wide}\nAfter"));
    let [table, after] = doc.pieces() else {
        panic!("{}", doc.pieces().len());
    };
    assert_eq!(text(&doc, table), wide.trim_end());
    assert_eq!(text(&doc, after), "After");
}

/// A table is laid out row by row, so a cell of a whole page would cost too much.
#[test]
fn a_table_with_a_very_long_cell_shows_as_it_was_written() {
    let table = format!(
        "|a|b|\n|-|-|\n|[c](https://d.example)|{}|",
        "word ".repeat(1_000)
    );
    let doc = check(&format!("- {}\n\nAfter", table.replace('\n', "\n  ")));
    assert!(doc.groups().is_empty() && doc.styles(&(0..doc.text().len())).count() == 0);
    assert!(doc.text().starts_with("- |a|b|\n"));
    assert!(doc.text().ends_with("word |\n\nAfter"));
    assert_eq!(signs(&doc)[0], [(0, Sign::Dot)]);
}

#[test]
fn a_page_shows_something_when_there_is_something() {
    let only_addresses = "[1]: https://a.example";
    assert_eq!(pieces(only_addresses), [paragraph(only_addresses)]);
    assert_eq!(pieces("1. [x] a"), [paragraph("[x] a")]);
    assert_eq!(
        pieces("[](https://a.example)"),
        [paragraph("https://a.example")]
    );
}

// Long texts

#[test]
fn a_long_line_is_cut_into_pieces_between_words() {
    let long = "Zwei H\u{fc}gelbeete am Zaun. ".repeat(1_000);
    let long = long.trim_end();
    for source in [
        long.to_owned(),
        format!("- {long}"),
        format!("```\n{long}\n```"),
    ] {
        let doc = parse(&source);
        let pieces = doc.pieces();
        assert!(pieces.len() > 5, "{}", pieces.len());
        assert_eq!(doc.text().trim_start_matches("- "), long);
        for (at, piece) in pieces.iter().enumerate() {
            assert!(piece.text.len() <= 4_000);
            assert_eq!(piece.goes_on, at > 0);
            assert!(at == 0 || text(&doc, &pieces[at - 1]).ends_with(' '));
            assert_eq!(
                doc.marks(piece).is_empty(),
                at > 0 || !source.starts_with('-')
            );
            // Each knows its own part of the Markdown.
            assert!(piece.source.len().abs_diff(piece.text.len()) <= 8, "{at}");
        }
        assert_eq!(pieces[0].levels_len(&doc), pieces[3].levels_len(&doc));
    }
    // Without a space it is between two signs.
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
    let doc = parse(&family.repeat(900));
    for piece in doc.pieces() {
        assert!(text(&doc, piece).starts_with('\u{1f468}'));
    }
}

trait Levels {
    fn levels_len(&self, doc: &Doc) -> usize;
}

impl Levels for Piece {
    fn levels_len(&self, doc: &Doc) -> usize {
        doc.levels(self).len()
    }
}

/// What holds for each page, whatever is in it.
fn check(source: &str) -> Doc {
    let doc = parse(source);
    let len = doc.text().len();
    let (mut at, mut from) = (0, 0);
    for piece in doc.pieces() {
        assert!(piece.text.start >= at && piece.text.end <= len);
        assert!(piece.source.start >= from && piece.source.end <= source.len());
        at = piece.text.end;
        from = piece.source.end;
        let _ = text(&doc, piece);
        let _ = &source[piece.source.clone()];
        assert!(doc.levels(piece).len() <= DEEPEST);
        for (part, style) in doc.styles(&piece.text) {
            assert!(!doc.text()[part].is_empty());
            assert!(style.link.is_none_or(|link| doc.link(link).is_some()));
        }
        for cell in doc.cells(piece) {
            assert!(cell.start >= piece.text.start && cell.end <= piece.text.end);
        }
    }
    for (at, group) in doc.groups().iter().enumerate() {
        let pieces = &doc.pieces()[group.pieces.clone()];
        assert!(!pieces.is_empty() && pieces.iter().all(|piece| piece.group == Some(at)));
    }
    doc
}

fn hostile() -> Vec<(&'static str, String)> {
    let table = |rows: usize| {
        let mut table = "|a|b|\n|-|-|\n".to_owned();
        table.push_str(&"|one two|3|\n".repeat(rows));
        table
    };
    let fill = |text: &str| text.repeat(LONGEST / text.len());
    vec![
        ("one line", fill("word ")),
        ("no space", fill("x")),
        ("fence", format!("```\n{}", fill("a\n"))),
        ("fences", fill("```\n")),
        ("table", table(5_000)),
        ("long table", table(80_000)),
        (
            "wide table",
            format!(
                "|{}\n|{}\n{}",
                "a|".repeat(1_000),
                "-|".repeat(1_000),
                "|\n".repeat(20_000)
            ),
        ),
        ("quotes", "> ".repeat(10_000) + "a"),
        (
            "quotes in lines",
            (0..700).map(|n| "> ".repeat(n) + "a\n").collect(),
        ),
        (
            "lists",
            (0..1_000).map(|n| " ".repeat(2 * n) + "- a\n").collect(),
        ),
        ("lists in one line", "- ".repeat(10_000) + "a"),
        ("html", fill("<div><b>")),
        ("open tags", fill("a <sup>")),
        ("closed tags", fill("</sup> a")),
        ("stars", fill("*a **b ")),
        ("brackets", fill("[")),
        ("links", fill("[a](https://b.example) ")),
        ("open links", fill("[a](")),
        ("ticks", fill("`a``")),
        ("quoted ends", fill("a\n\n")),
        ("signs", fill("\u{0}\u{7}\u{202e}")),
        ("accents", format!("a{}", fill("\u{301}"))),
        ("hebrew", fill("\u{5e2}\u{5d5}\u{5d3} ")),
        ("entities", fill("&#x65e5;&amp;&x;")),
        ("returns", fill("a\r\n\r")),
        (
            "references",
            (0..20_000)
                .map(|n| format!("[{n}]: https://a.example/{n}\n"))
                .collect(),
        ),
    ]
}

#[test]
fn hostile_texts_end_and_harm_nothing() {
    for (name, source) in hostile() {
        let start = Instant::now();
        let doc = check(&source);
        let took = start.elapsed();
        println!("{name}: {took:.0?}, {} pieces", doc.pieces().len());
        assert!(took < Duration::from_secs(8), "{name}: {took:?}");
        assert!(!doc.pieces().is_empty(), "{name}");
    }
}

/// Run it with `--release`. A megabyte of nothing but brackets takes the longest: the parser looks at
/// each of them more than once. This is on a worker, and nobody writes such a page.
#[test]
#[ignore = "a measurement, by hand"]
fn what_hostile_texts_cost() {
    let mut slow = Vec::new();
    for (name, source) in hostile() {
        let start = Instant::now();
        let doc = parse(&source);
        let took = start.elapsed();
        println!("{name}: {took:.1?}, {} pieces", doc.pieces().len());
        if took > Duration::from_millis(500) {
            slow.push(name);
        }
    }
    assert!(slow.is_empty(), "{slow:?}");
}

/// Parts of Markdown one after the other in many orders.
#[test]
fn whatever_stands_in_a_page_its_parts_fit() {
    let parts = [
        "# ",
        "> ",
        "- ",
        "1. ",
        "[x] ",
        "\n",
        "\n\n",
        "    ",
        "```\n",
        "|",
        "|-|-|\n",
        "a",
        "**",
        "*",
        "~~",
        "`",
        "<sup>",
        "</sup>",
        "<sub>",
        "[a](",
        "https://b.example)",
        "![",
        "](c)",
        "\\",
        "&amp;",
        "\u{fc}",
        "\u{65e5}",
        "\r\n",
        "\t",
        "---\n",
        "<div>\n",
        "<!--",
        "\u{0}",
        "\u{5e2}",
    ];
    let mut seed = 7_u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize
    };
    for _ in 0..4_000 {
        let source: String = (0..next() % 30)
            .map(|_| parts[next() % parts.len()])
            .collect();
        check(&source);
    }
}

// Where it came from

fn at(source: &str, part: &str) -> Range<usize> {
    let start = source.find(part).unwrap();
    start..start + part.len()
}

#[test]
fn a_part_of_the_markdown_has_its_pieces() {
    let doc = check(GARDEN);
    let touched = |part: &str| -> Vec<&str> {
        let pieces = doc.pieces_from(&at(GARDEN, part));
        doc.pieces()[pieces]
            .iter()
            .map(|one| text(&doc, one))
            .collect()
    };
    assert_eq!(touched("## Buy"), ["Buy"]);
    assert_eq!(touched("- [x]"), ["Basil and thyme"]);
    assert_eq!(touched("or with old"), ["or with old leaves"]);
    assert_eq!(touched("| South"), ["South\tTomatoes, Sungold\t12"]);
    assert_eq!(touched("area * 4"), ["    return area * 4 * days"]);
    assert_eq!(touched("noon.\n>\n> > Said").len(), 2);
    let all = doc.pieces_from(&(0..GARDEN.len()));
    assert_eq!(all, 0..doc.pieces().len());
    let south = doc.piece_of(at(GARDEN, "Sungold").start);
    assert!(text(&doc, &doc.pieces()[south]).starts_with("South"));
}

// What a copy gives

#[test]
fn the_text_is_easy_to_read() {
    let doc = parse(GARDEN);
    let wanted = "Garden plan

Two raised beds by the fence
Tomatoes need the sunny side, herbs stand close to the kitchen. The old gate goes. Water with 20 m3 of rain, and look at the CO2 of the soil.

Buy

[ ] Soil, twelve bags
[x] Basil and thyme
[ ] A longer hose, because the short one does not reach the last bed behind the shed

Before the frost

9. Dig up the dahlias
10. Cover the roses
  - with straw
  - or with old leaves
11. Drain the barrel

Never water at noon.

Said grandmother, and she was right.

Bed\tPlant\tRows
North\tLettuce and spinach\t4
South\tTomatoes, Sungold\t12
Fence\tBeans\t3

See the seed list or ask Mia.

def litres(area, days):
    return area * 4 * days



Ask Mia about the old gate.";
    assert_eq!(doc.text(), wanted);
}

#[test]
fn the_markdown_itself_is_the_same_text() {
    let doc = raw(GARDEN);
    assert_eq!(doc.text(), GARDEN);
    let lines: Vec<_> = doc.pieces().iter().map(|one| text(&doc, one)).collect();
    assert_eq!(lines, GARDEN.lines().collect::<Vec<_>>());
    assert!(
        doc.pieces()
            .iter()
            .all(|one| one.kind == Kind::Raw && one.text == one.source)
    );
    assert_eq!(styled(&doc), []);
    assert!(raw("").pieces().is_empty());
}

/// Each change of the look costs time to lay out, so a piece has only some of them.
#[test]
fn a_piece_has_not_too_many_looks() {
    let link = "[some words](https://b.example/x) and ";
    let doc = parse(&link.repeat(100));
    assert_eq!(doc.pieces().len(), 1);
    let doc = parse(&link.repeat(1_000));
    let looks = |piece: &Piece| doc.styles(&piece.text).count();
    assert!(doc.pieces().iter().all(|piece| looks(piece) <= 100));
    let ends = |piece: &Piece| text(&doc, piece).ends_with(' ');
    let (_, others) = doc.pieces().split_last().unwrap();
    assert!((9..15).contains(&others.len()) && others.iter().all(ends));
    let all: String = doc.pieces().iter().map(|piece| text(&doc, piece)).collect();
    assert_eq!(all, "some words and ".repeat(1_000).trim_end());
    // Links that touch look like one.
    assert_eq!(parse(&"[a](http://b)".repeat(3_000)).pieces().len(), 1);
}

/// A long address is no link, and the host of a long one is never cut away.
#[test]
fn a_long_address_shows_its_host() {
    let of = |length: usize| {
        let start = "https://a.example/";
        format!("{start}{}", "b".repeat(length - start.len()))
    };
    assert!(Address::new(&of(2_000)).is_some());
    assert!(Address::new(&of(2_001)).is_none());
    let long = of(2_001);
    let doc = parse(&format!("[a]({long})"));
    assert_eq!(doc.text(), format!("a ({long})"));
    // No host of the web is that long.
    let host = format!("https://{}.example", "a".repeat(300));
    assert!(Address::new(&host).is_none());

    let short = |address: &str| Address::new(address).unwrap().short().into_owned();
    assert_eq!(short("https://a.example/b?c"), "https://a.example/b?c");
    let seen = short(&format!("{}end", of(1_900)));
    assert!(seen.chars().count() <= 210, "{seen}");
    assert!(seen.starts_with("https://a.example/bb") && seen.ends_with("bbend"));
    assert!(seen.contains("..."));
    let host = format!("https://{}.example", "\u{e4}b.".repeat(60));
    let seen = short(&format!("{host}/{}", "\u{65e5}".repeat(400)));
    assert!(
        seen.starts_with(&format!("{host}/")) && seen.contains("..."),
        "{seen}"
    );
}

/// Each line of code is as wide as its text, so a long one is cut shorter than a paragraph. The
/// letters of a whole screen of them have to be cheap to draw.
#[test]
fn a_long_line_of_code_is_cut_short() {
    let line = "let word = 1; ".repeat(5_000);
    let doc = parse(&format!("```\n{line}\n```"));
    assert!(doc.pieces().iter().all(|piece| piece.text.len() <= 1_000));
    assert!(doc.pieces().iter().skip(1).all(|piece| piece.goes_on));
    assert_eq!(doc.text(), line);
    let Of::Code { widest, .. } = &doc.groups()[0].of else {
        panic!("no code");
    };
    assert!((900..=1_000).contains(&widest.len()), "{widest:?}");
}

/// The indent of the list belongs to the list, and what is more than that to the code.
#[test]
fn code_in_a_list_has_no_indent_of_the_list() {
    let code = "graph TD\n  A --> B\n\nC --> D";
    let inside = |first: &str, others: &str| {
        let lines = format!("```mermaid\n{code}\n```");
        let mut all = format!("{first}{}", lines.replace('\n', &format!("\n{others}")));
        all.push('\n');
        all
    };
    for source in [
        inside("- ", "  "),
        inside("1. ", "   "),
        inside("10. ", "    "),
        inside("- one\n\n  ", "  "),
        inside("- one\n  - two\n\n    ", "    "),
        inside("- > ", "  > "),
        inside("> - ", ">   "),
        inside("- [ ] one\n\n  ", "  "),
        inside("- ", "  ").replace('\n', "\r\n"),
        // An empty line without the spaces.
        inside("- ", "  ").replace("\n  \n", "\n\n"),
    ] {
        let doc = parse(&source);
        // The copy is a part of this too.
        assert_eq!(doc.diagram(0), Some(code), "{source:?}");
    }
}
