//! Colours, fonts and sizes have one place each: `theme`, `fonts` and `metrics`. These tests read
//! the source of the crate and find the ones that are written anywhere else.

use std::path::{Path, PathBuf};

/// Places that may break a rule: file, a part of the line, and why. An entry that is not needed
/// any more fails the test.
const ALLOWED: &[(&str, &str, &str)] = &[
    ("shell/mac.rs", "setAlphaValue(1.0)", "all of the colour"),
    ("shell/told.rs", "*value >= 1.0", "a share, all is done"),
    (
        "fake.rs",
        "handwriting::written(",
        "how high made-up ink is",
    ),
    (
        "settings/ink.rs",
        "const SAME_PLACE: f32 = 0.01",
        "nothing that is seen",
    ),
    ("shell/script.rs", "const MOST_CPU: f64 = 1.0", "percent"),
    ("shell/script.rs", "const KEPT: f64 = 0.6", "memory"),
    ("shell/script.rs", "const MB: f64 = 1_000_000.0", "memory"),
    ("shell/script.rs", "* 100.0", "percent"),
    (
        "shell/script.rs",
        "window.alphaValue() > 0.9",
        "nearly all of the colour",
    ),
    (
        "note/diagrams.rs",
        "const RESTS: f64 = 0.2",
        "seconds, not a size",
    ),
    (
        "note/diagrams.rs",
        "const LEFT_ALONE: f64 = 30.0",
        "seconds, not a size",
    ),
    (
        "page_picture.rs",
        "self.pixels.push(Color32::from_rgb(r, g, b));",
        "a pixel of the page",
    ),
    (
        "local_time.rs",
        "const SECOND: f64 = 1000.0",
        "milliseconds, not a size",
    ),
    (
        "theme.rs",
        "const SECOND: f32 = 0.82",
        "a share of a colour, not a size",
    ),
    ("theme.rs", "const HOVER: f32 = 0.14", "a share of a colour"),
    (
        "theme.rs",
        "const PRESSED: f32 = 0.24",
        "a share of a colour",
    ),
    (
        "theme.rs",
        "const HOVER_CHOSEN: f32 = 0.06",
        "a share of a colour",
    ),
    (
        "theme.rs",
        "disabled_alpha = 1.0",
        "a share, all of the colour",
    ),
    (
        "widgets/progress.rs",
        "const WHOLE: f32 = 1.0",
        "a share, not a size",
    ),
    (
        "widgets/progress.rs",
        "const PERCENT: f32 = 100.0",
        "a share, not a size",
    ),
    (
        "icons.rs",
        "pos2(1.0, 1.0)",
        "the corner of a texture, not a place in a window",
    ),
    ("icons.rs", ".max(1.0)", "a picture has at least one pixel"),
    (
        "diagram.rs",
        "const MOST_PIXELS: f32 = 4_000_000.0",
        "pixels of a picture, not a size",
    ),
    (
        "diagram.rs",
        "const NARROWER: f32 = 0.8",
        "a share, not a size",
    ),
    (
        "diagram.rs",
        "const WHOLE: f32 = 1.0",
        "a share, not a size",
    ),
    (
        "diagram.rs",
        "const ABOVE: f64 = 0.84",
        "a share of the size of a font",
    ),
    (
        "diagram.rs",
        "const BELOW: f64 = 0.2",
        "a share of the size of a font",
    ),
    (
        "diagram.rs",
        "usvg::FontFamily::Monospace",
        "the word of an SVG, whose font comes from fonts",
    ),
    (
        "diagram.rs",
        "usvg::FontFamily::Named(name)",
        "the word of an SVG, whose font comes from fonts",
    ),
    ("fonts.rs", "Size::new(1.0)", "widths as shares of the size"),
    (
        "note/mod.rs",
        "const KEPT: f32 = 3.0",
        "how many views, not a size",
    ),
    ("theme.rs", "const MARKED: f32 = 0.2", "a share of a colour"),
    (
        "note/mod.rs",
        "const SHARE_STEP: f32 = 0.05",
        "a share of the width of the note",
    ),
    (
        "note/mod.rs",
        "const PERCENT: f32 = 100.0",
        "a share, not a size",
    ),
    (
        "note/mod.rs",
        "const WHOLE: f32 = 1.0",
        "a share, not a size",
    ),
];

/// Functions that take sizes in points. A number with a point is found everywhere, these are for
/// whole numbers, which can also be counts and places in a list.
const LAYOUT: &[&str] = &[
    "add_sized",
    "add_space",
    "allocate_exact_size",
    "allocate_space",
    "circle",
    "circle_filled",
    "circle_stroke",
    "column_width",
    "corner_radius",
    "default_height",
    "default_size",
    "default_width",
    "desired_width",
    "exact_height",
    "exact_size",
    "exact_width",
    "expand",
    "expand2",
    "hline",
    "inner_margin",
    "line_segment",
    "max_height",
    "max_width",
    "min_height",
    "min_size",
    "min_width",
    "outer_margin",
    "pos2",
    "rect_filled",
    "rect_stroke",
    "rounding",
    "set_height",
    "set_max_height",
    "set_max_size",
    "set_max_width",
    "set_min_height",
    "set_min_size",
    "set_min_width",
    "set_width",
    "shrink",
    "shrink2",
    "size",
    "spacing",
    "stroke",
    "translate",
    "vec2",
    "vline",
    "with_inner_size",
    "with_max_inner_size",
    "with_min_inner_size",
];

/// The types of colours.
const COLOURS: &[&str] = &["Color32", "Hsva", "HsvaGamma", "Rgba"];

/// Types that are made of sizes in points.
const SIZES: &[&str] = &["CornerRadius", "Margin", "Shadow", "Stroke", "Vec2"];

#[derive(Clone, Debug, PartialEq)]
struct Token {
    text: String,
    line: usize,
}

impl Token {
    /// The digits of a number and what stands behind them: `e3`, `f32`, `usize` or nothing.
    fn number(&self) -> Option<(&str, &str)> {
        if !self.text.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let no_digit = |c: char| !(c.is_ascii_digit() || c == '_' || c == '.');
        let end = self.text.find(no_digit).unwrap_or(self.text.len());
        Some(self.text.split_at(end))
    }

    /// A number that is not 0.
    fn is_size(&self) -> bool {
        self.number().is_some_and(|(digits, ending)| {
            digits.contains(|c: char| ('1'..='9').contains(&c)) || ending.starts_with('x')
        })
    }

    /// A number with a point that is not 0, however it is written.
    fn is_float_size(&self) -> bool {
        self.is_size()
            && self.number().is_some_and(|(digits, ending)| {
                digits.contains('.') || ending.starts_with(['e', 'E', 'f'])
            })
    }
}

/// The words, numbers and signs of Rust code. Comments, strings and letters in quotes are left out.
fn tokens(code: &str) -> Vec<Token> {
    let chars: Vec<char> = code.chars().collect();
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    let mut tokens = Vec::new();
    let (mut i, mut line) = (0, 1);
    while i < chars.len() {
        let start = i;
        let c = chars[i];
        if c == '/' && at(i + 1) == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            loop {
                match (at(i), at(i + 1)) {
                    ('/', '*') => (depth, i) = (depth + 1, i + 2),
                    ('*', '/') => (depth, i) = (depth - 1, i + 2),
                    _ => i += 1,
                }
                if depth == 0 || i >= chars.len() {
                    break;
                }
            }
        } else if c == 'r' && (at(i + 1) == '"' || (at(i + 1) == '#' && "#\"".contains(at(i + 2))))
        {
            i += 1;
            let mut marks = 0;
            while at(i) == '#' {
                (marks, i) = (marks + 1, i + 1);
            }
            i += 1;
            while i < chars.len() && !(at(i) == '"' && (1..=marks).all(|n| at(i + n) == '#')) {
                i += 1;
            }
            i += 1 + marks;
        } else if c == '"' || (c == '\'' && (at(i + 1) == '\\' || at(i + 2) == '\'')) {
            i += 1;
            while i < chars.len() && chars[i] != c {
                i += if chars[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
        } else if c.is_alphanumeric() || c == '_' {
            // In `pair.0.1` the digits are places, in `0..1.5` they are a number.
            let mut before = tokens.iter().rev().map(|token: &Token| token.text == ".");
            let place = before.next() == Some(true) && before.next() != Some(true);
            let number = c.is_ascii_digit() && !place;
            while at(i).is_alphanumeric()
                || at(i) == '_'
                || (number
                    && at(i) == '.'
                    && !(at(i + 1).is_alphabetic() || at(i + 1) == '_' || at(i + 1) == '.'))
            {
                i += 1;
            }
            let text = chars[start..i].iter().collect();
            tokens.push(Token { text, line });
        } else {
            i += if c == ':' && at(i + 1) == ':' { 2 } else { 1 };
            if !c.is_whitespace() {
                let text = chars[start..i].iter().collect();
                tokens.push(Token { text, line });
            }
        }
        let end = i.min(chars.len());
        line += chars[start..end].iter().filter(|c| **c == '\n').count();
    }
    tokens
}

/// The index after the bracket that closes the one at `open`.
fn close(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0;
    for (i, token) in tokens.iter().enumerate().skip(open) {
        match token.text.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return i + 1;
        }
    }
    tokens.len()
}

/// Takes out every item below `#[cfg(test)]`.
fn without_tests(mut tokens: Vec<Token>) -> Vec<Token> {
    let is = |tokens: &[Token], i: usize, words: &[&str]| {
        words
            .iter()
            .enumerate()
            .all(|(n, word)| tokens.get(i + n).is_some_and(|t| t.text == *word))
    };
    let mut i = 0;
    while i < tokens.len() {
        if is(&tokens, i, &["#", "[", "cfg", "(", "test", ")", "]"]) {
            let mut end = i + 7;
            while end < tokens.len() && tokens[end].text != ";" && tokens[end].text != "{" {
                end += 1;
            }
            let end = match tokens.get(end) {
                Some(token) if token.text == "{" => close(&tokens, end),
                _ => (end + 1).min(tokens.len()),
            };
            tokens.drain(i..end);
        } else {
            i += 1;
        }
    }
    tokens
}

/// The lines of `code` that break a rule, with the rule.
fn breaks(file: &str, code: &str) -> Vec<(usize, &'static str)> {
    let tokens = without_tests(tokens(code));
    let text = |i: usize| tokens.get(i).map_or("", |t| t.text.as_str());
    // Half of something is no size: `width * 0.5`.
    let is_half = |i: usize| text(i) == "0.5" && i > 0 && text(i - 1) == "*";
    let mut found = Vec::new();
    for i in 0..tokens.len() {
        let line = tokens[i].line;
        let path = text(i + 1) == "::";

        if file != "theme.rs" {
            let is_colour = COLOURS.contains(&text(i));
            let made = text(i + 2).starts_with("from") || text(i).starts_with("Hsva");
            let named = text(i + 2).starts_with(|c: char| c.is_ascii_uppercase() || c == '*')
                && !["TRANSPARENT", "PLACEHOLDER"].contains(&text(i + 2));
            // Under another name the other rules would not see it.
            let renamed =
                text(i + 1) == "as" || (text(i + 1) == ";" && i > 2 && text(i - 3) == "type");
            if (is_colour && ((path && (made || named)) || renamed))
                || (text(i).starts_with("Hsva") && text(i + 1) == "{")
                || (text(i) == "hex_color" && text(i + 1) == "!")
            {
                found.push((line, "a colour outside theme"));
            }
        }

        if file != "fonts.rs" && file != "metrics.rs" {
            // What a function gives back is a type, and the brace behind it begins the function.
            let mut start = i;
            while start > 1 && text(start - 1) == "::" {
                start -= 2;
            }
            let is_given = start > 1 && text(start - 1) == ">" && text(start - 2) == "-";
            let font = ["FontId", "FontFamily"].contains(&text(i))
                && (path || (text(i + 1) == "{" && !is_given));
            let size = text(i) == "."
                && text(i + 1) == "size"
                && text(i + 2) == "("
                && tokens.get(i + 3).is_some_and(Token::is_size);
            if font || size {
                found.push((line, "a font or its size outside fonts and metrics"));
            }
        }

        if file != "metrics.rs" {
            let cast = tokens[i].is_size() && text(i + 1) == "as" && text(i + 2) == "f32";
            if (tokens[i].is_float_size() && !is_half(i)) || cast {
                found.push((line, "a size outside metrics"));
            }
            let arguments = if LAYOUT.contains(&text(i)) && text(i + 1) == "(" {
                Some(i + 1..close(&tokens, i + 1))
            } else if SIZES.contains(&text(i)) && path && text(i + 3) == "(" {
                Some(i + 3..close(&tokens, i + 3))
            } else if SIZES.contains(&text(i)) && text(i + 1) == "{" && text(i + 3) == ":" {
                Some(i + 1..close(&tokens, i + 1))
            } else if text(i) == "f32" && path && text(i + 2) == "from" {
                Some(i + 3..close(&tokens, i + 3))
            } else if ["const", "static"].contains(&text(i))
                && ["f32", "Vec2", "i8", "u8"].contains(&text(i + 3))
            {
                Some(i + 4..statement_end(&tokens, i))
            } else if text(i) == "="
                && !["=", "!", "<", ">"].contains(&text(i - 1))
                && text(i + 1) != "="
                && statement(&tokens, i).any(|t| t.text.contains("spacing"))
            {
                Some(i + 1..statement_end(&tokens, i))
            } else {
                None
            };
            for i in arguments.into_iter().flatten() {
                if tokens[i].is_size() && !is_half(i) {
                    found.push((tokens[i].line, "a size outside metrics"));
                }
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// The part of the statement before the token `i`.
fn statement(tokens: &[Token], i: usize) -> impl Iterator<Item = &Token> {
    tokens[..i]
        .iter()
        .rev()
        .take_while(|t| ![";", "{", "}"].contains(&t.text.as_str()))
}

fn statement_end(tokens: &[Token], i: usize) -> usize {
    (i..tokens.len())
        .find(|i| tokens[*i].text == ";")
        .unwrap_or(tokens.len())
}

fn files(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(self::files(&path, ending));
        } else if path.extension().is_some_and(|e| e == ending) {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// Whether the file is the tests of the module that its folder is for, or a part of such tests.
fn is_tests(path: &Path) -> bool {
    let part_of = path.parent().filter(|folder| folder.ends_with("tests"));
    if part_of.is_some_and(|folder| is_tests(&folder.with_extension("rs"))) {
        return true;
    }
    path.ends_with("tests.rs")
        && path.parent().is_some_and(|folder| {
            let module = std::fs::read_to_string(folder.with_extension("rs"));
            module.is_ok_and(|code| code.contains("#[cfg(test)]\nmod tests;"))
        })
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn colours_fonts_and_sizes_have_one_place() {
    let src = root().join("src");
    let mut used = vec![false; ALLOWED.len()];
    let mut problems = Vec::new();
    for path in files(&src, "rs") {
        if is_tests(&path) {
            continue;
        }
        let file = path.strip_prefix(&src).unwrap().to_str().unwrap();
        let code = std::fs::read_to_string(&path).unwrap();
        for (line, rule) in breaks(file, &code) {
            let text = code.lines().nth(line - 1).unwrap_or_default().trim();
            let entry = ALLOWED
                .iter()
                .position(|(of, part, _)| *of == file && text.contains(part));
            match entry {
                Some(entry) => used[entry] = true,
                None => problems.push(format!("src/{file}:{line}: {rule}: {text}")),
            }
        }
    }
    for ((file, part, _), used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!("not needed any more in ALLOWED: {file}, {part}"));
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn the_rules_find_what_they_are_for() {
    for code in [
        "let c = Color32::from_rgb(1, 2, 3);",
        "let c = egui::Color32::RED;",
        "let c = Rgba::from_rgb(0.1, 0.2, 0.3);",
        "let c = hex_color!(\"#fff\");",
        "ui.add_sized([120.0, 28.0], b);",
        "p.rect_filled(r, 4.0, c);",
        "p.circle_filled(c, 4.0, k);",
        "p.line_segment(l, (1.5, k));",
        "f.stroke((2.0, k));",
        "ui.set_max_height(5.0);",
        "b.min_width(80.0);",
        "panel.exact_width(220.0);",
        "panel.exact_size(220.0);",
        "Grid::new(1).spacing([8.0, 4.0]);",
        "let x = rect.min.x + 7.0;",
        "let gap = 7.0; ui.add_space(gap);",
        "let s: f32 = 12.0; t.size(s);",
        "let c = Hsva::new(h, s, v, a);",
        "let c = HsvaGamma { h, s, v, a };",
        "let c = Rgba::RED;",
        "use egui::Color32 as C; let c = C::RED;",
        "use egui::{Color32 as C, Ui};",
        "use egui::Color32::*;",
        "type C = Color32;",
        "p.rect_filled(r, 4, c);",
        "let x = 7f32;",
        "let x = 7.;",
        "let x = 7 as f32;",
        "let x = f32::from(7u8);",
        "let x = 1e-3;",
        "let x = y + 0.5;",
        "const R: u8 = 6;",
        "let f = FontId::proportional(12.0);",
        "let f = FontId { size, family };",
        "let f = egui::FontId { size, family };",
        "fn f() -> FontId { FontId { size, family } }",
        "let f = FontFamily::Monospace;",
        "RichText::new(\"a\").size(12.0);",
        "ui.add_space(7.0);",
        "ui.add_space(\n    7.0,\n);",
        "ui.add_space(metrics::SPACE_8 + 1.0);",
        "frame.inner_margin(Margin::same(3));",
        "let m = Margin { left: 3, ..m };",
        "let s = Stroke::new(1.5, p.ink);",
        "let s = Vec2::splat(9.0);",
        "let s = egui::vec2(0.0, 9.0);",
        "ui.spacing_mut().item_spacing.x = 5.0;",
        "const GAP: f32 = 5.0;",
        "/* a /* b */ c */ ui.add_space(7.0);",
        "let a = ('\"', '\\'', r#\"\"\"#); ui.add_space(7.0);",
        "#[cfg(test)] mod tests { fn a() {} } fn b() { ui.add_space(7.0); }",
    ] {
        assert!(!breaks("window.rs", code).is_empty(), "{code}");
    }
}

#[test]
fn the_rules_leave_other_code_alone() {
    for code in [
        "let c = Color32::TRANSPARENT;",
        "let c: Color32 = theme::palette(ui).ink;",
        "ui.add_space(metrics::SPACE_8);",
        "ui.add_space(0.0);",
        "// ui.add_space(7.0);",
        "let text = \"Color32::RED \\\" ui.add_space(7.0)\";",
        "let text = r#\"\"ui.add_space(7.0)\"#;",
        "let size = row.size();",
        "let x = pair.0.1;",
        "let x = 0.0;",
        "let middle = width * 0.5;",
        "let middle = vec2(width * 0.5, 0.0);",
        "let x = 0xE1;",
        "let n = 1usize;",
        "fn c(c: Color32) {}",
        "fn f() -> FontId { metrics::body() }",
        "fn f() -> egui::FontId { metrics::body() }",
        "for i in 0..12 { page(i); }",
        "const PAGES: usize = 5;",
        "if spacing == 5 {}",
        "fn a<'a>(b: &'a str) {}",
        "#[cfg(test)]\nmod tests { fn a() { ui.add_space(7.0); } }",
        "#[cfg(test)] use egui::Color32::RED;",
    ] {
        assert_eq!(breaks("window.rs", code), [], "{code}");
    }
}

#[test]
fn the_line_of_a_break_is_right() {
    let code = "/* one\ntwo */\nlet a = \"x\ny\";\nui.add_space(7.0);\n";
    assert_eq!(breaks("window.rs", code), [(5, "a size outside metrics")]);
}

/// The texts of the app and of its design have no em dash and no en dash.
#[test]
fn no_text_has_a_long_dash() {
    let mut texts = files(&root().join("src"), "rs");
    texts.extend(files(&root().join("assets"), "md"));
    for name in ["DESIGN.md", "PRODUCT.md"] {
        texts.push(root().join("../../..").join(name));
    }
    for path in texts {
        let text = std::fs::read_to_string(&path).unwrap();
        for (i, line) in text.lines().enumerate() {
            let dash = line.contains(['\u{2013}', '\u{2014}']);
            assert!(!dash, "{}:{}: {line}", path.display(), i + 1);
        }
    }
}
