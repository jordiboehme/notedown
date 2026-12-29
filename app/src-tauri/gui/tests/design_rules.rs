//! Colours, fonts and sizes have one place each: `theme`, `fonts` and `metrics`. These tests read
//! the source of the crate and find the ones that are written anywhere else.

use std::path::{Path, PathBuf};

/// Places that may break a rule: file, a part of the line, and why. An entry that is not needed
/// any more fails the test.
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "theme.rs",
        "const SECOND: f32 = 0.82",
        "a share of a colour, not a size",
    ),
    (
        "icons.rs",
        "pos2(1.0, 1.0)",
        "the corner of a texture, not a place in a window",
    ),
    (
        "icons.rs",
        "Vec2::splat(pixels / 2.0)",
        "half of the icon, from its middle to its edge",
    ),
];

/// Functions that take sizes in points.
const LAYOUT: &[&str] = &[
    "add_space",
    "allocate_exact_size",
    "allocate_space",
    "column_width",
    "corner_radius",
    "default_width",
    "desired_width",
    "expand",
    "expand2",
    "inner_margin",
    "max_height",
    "max_width",
    "min_size",
    "outer_margin",
    "pos2",
    "rounding",
    "set_height",
    "set_max_width",
    "set_min_height",
    "set_min_size",
    "set_min_width",
    "set_width",
    "shrink",
    "shrink2",
    "translate",
    "vec2",
    "with_inner_size",
    "with_min_inner_size",
];

/// Types that are made of sizes in points.
const SIZES: &[&str] = &["CornerRadius", "Margin", "Shadow", "Stroke", "Vec2"];

#[derive(Clone, Debug, PartialEq)]
struct Token {
    text: String,
    line: usize,
}

impl Token {
    /// A number that is not 0.
    fn is_size(&self) -> bool {
        self.text.starts_with(|c: char| c.is_ascii_digit())
            && self.text.contains(|c: char| ('1'..='9').contains(&c))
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
            let number = c.is_ascii_digit();
            while at(i).is_alphanumeric()
                || at(i) == '_'
                || (number && at(i) == '.' && at(i + 1).is_ascii_digit())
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
    let mut found = Vec::new();
    for i in 0..tokens.len() {
        let line = tokens[i].line;
        let path = text(i + 1) == "::";

        if file != "theme.rs" {
            let made = text(i + 2).starts_with("from");
            let named = text(i + 2).starts_with(|c: char| c.is_ascii_uppercase())
                && !["TRANSPARENT", "PLACEHOLDER"].contains(&text(i + 2));
            if (text(i) == "Color32" && path && (made || named))
                || (text(i) == "Rgba" && path && made)
                || (text(i) == "hex_color" && text(i + 1) == "!")
            {
                found.push((line, "a colour outside theme"));
            }
        }

        if file != "fonts.rs" && file != "metrics.rs" {
            let font = ["FontId", "FontFamily"].contains(&text(i)) && (path || text(i + 1) == "{");
            let size = text(i) == "."
                && text(i + 1) == "size"
                && text(i + 2) == "("
                && tokens.get(i + 3).is_some_and(Token::is_size);
            if font || size {
                found.push((line, "a font or its size outside fonts and metrics"));
            }
        }

        if file != "metrics.rs" {
            let arguments = if LAYOUT.contains(&text(i)) && text(i + 1) == "(" {
                Some(i + 1..close(&tokens, i + 1))
            } else if SIZES.contains(&text(i)) && path && text(i + 3) == "(" {
                Some(i + 3..close(&tokens, i + 3))
            } else if SIZES.contains(&text(i)) && text(i + 1) == "{" && text(i + 3) == ":" {
                Some(i + 1..close(&tokens, i + 1))
            } else if ["const", "static"].contains(&text(i))
                && ["f32", "Vec2"].contains(&text(i + 3))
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
            for token in arguments.into_iter().flatten().map(|i| &tokens[i]) {
                if token.is_size() {
                    found.push((token.line, "a size outside metrics"));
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

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn colours_fonts_and_sizes_have_one_place() {
    let src = root().join("src");
    let mut used = vec![false; ALLOWED.len()];
    let mut problems = Vec::new();
    for path in files(&src, "rs") {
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
        "let f = FontId::proportional(12.0);",
        "let f = FontId { size, family };",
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
        assert_eq!(breaks("window.rs", code).len(), 1, "{code}");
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
        "for i in 0..12 { page(i); }",
        "const PAGES: usize = 5;",
        "if spacing == 5.0 {}",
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
