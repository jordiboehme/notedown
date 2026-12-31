//! What the renderer draws in another way than the rest of the window: words that stand too low for IBM
//! Plex, and words of a sequence that other lines go through.

use egui::{Color32, Pos2, Rect, vec2};

use super::hex;
use crate::metrics;

// The renderer writes a sequence in two ways. With `actor`, `box` or `create` it has classes, else groups
// with a role.

/// The parts of a sequence that have another ground: a group of them, or each one.
const GROUNDS: &str = "<g data-scene-role=\"depth\"";
const GROUND: &str = "merman-sequence-frame-surface";
/// The words of a message: a group with them, or a text.
const WORDS: &str = "<g data-scene-role=\"edge-label\"";
const WORDS_CLASS: &str = "messageText";
/// The words beside somebody.
const NOTES: &str = "<g data-scene-role=\"note\"";
const NOTE_CLASS: &str = "noteText";
/// The title of a part, in the same two ways. What names the kind of it has the other font.
const TITLES: &str = "<g data-scene-role=\"cluster\"";
const TITLE_CLASS: &str = "loopText";
/// The circle behind the number of a message, as it is and as it gets. It covers the words above it.
const NUMBERS: [(&str, &str); 2] = [
    ("r=\"12\"", "r=\"10\""),
    ("cx=\"15\" cy=\"15\" r=\"6\"", "cx=\"15\" cy=\"15\" r=\"5\""),
];

/// Signs that IBM Plex puts on the letter before them, as if they were its accent.
const ACCENTS: [char; 15] = [
    '`', '\u{a8}', '\u{af}', '\u{b4}', '\u{b8}', '\u{2bb}', '\u{2bc}', '\u{2c6}', '\u{2c7}',
    '\u{2d8}', '\u{2d9}', '\u{2da}', '\u{2db}', '\u{2dc}', '\u{2dd}',
];
/// A space that nobody sees.
const HAIR_SPACE: char = '\u{200a}';

/// Puts these signs beside the letter.
pub(super) fn signs_beside_letters(svg: &str) -> String {
    if !svg.contains(ACCENTS) {
        return svg.to_owned();
    }
    let mut out = String::with_capacity(svg.len());
    let mut done = 0;
    for (at, tag) in tags(svg) {
        for sign in svg[done..at].chars() {
            if ACCENTS.contains(&sign) {
                out.push(HAIR_SPACE);
            }
            out.push(sign);
        }
        out.push_str(tag);
        done = at + tag.len();
    }
    out.push_str(&svg[done..]);
    out
}

/// Puts the words into the middle of their line. The renderer writes them in three ways. The words of a
/// note are right in each of them.
pub(super) fn words_in_the_middle(svg: &str) -> String {
    let size = metrics::DIAGRAM_TEXT;
    let low = metrics::DIAGRAM_TEXT_LOW;
    let line = metrics::DIAGRAM_LINE;
    let ways = [
        (format!("dy=\"{size}\""), size - low),
        ("dy=\"1em\"".to_owned(), size - low),
        (format!("dy=\"{line}em\""), size * line - low),
    ];
    let ways = ways.map(|(way, right)| (way, format!("dy=\"{right}\"")));
    let mut is_note = false;
    changed(svg, |tag| {
        if tag.starts_with("<g") || tag == "</g>" {
            is_note = tag.starts_with(NOTES);
        }
        let is_words = tag.starts_with("<text") || tag.starts_with("<tspan");
        if !is_words || is_note || value(tag, "class") == Some(NOTE_CLASS) {
            return None;
        }
        let (way, right) = ways.iter().find(|(way, _)| tag.contains(way.as_str()))?;
        Some(tag.replace(way.as_str(), right))
    })
}

/// Puts the words of the messages above all lines, on the ground that is behind them. A title only gets
/// its ground.
pub(super) fn words_above_lines(svg: &str, ground: Color32) -> String {
    let svg = changed(svg, |tag| {
        if tag.starts_with("<circle") {
            let (large, small) = NUMBERS.iter().find(|(large, _)| tag.contains(large))?;
            return Some(tag.replace(large, small));
        }
        // "critical" is wider than its corner with these letters.
        tag.contains("IBM Plex Mono")
            .then(|| tag.replace("IBM Plex Mono", "IBM Plex Sans"))
    });
    let ground = hex(ground);
    let grounds = grounds(&svg);
    let end = svg.rfind("</svg>").unwrap_or(svg.len());
    let mut out = String::with_capacity(svg.len() + svg.len() / 2);
    let mut above = String::new();
    // How that ends which goes above the lines, and whether these are titles.
    let mut ends: Option<&str> = None;
    let mut is_title = false;
    // The ground of the text.
    let mut colour = None;
    let mut done = 0;
    for (at, tag) in tags(&svg[..end]) {
        let to = if ends.is_some() { &mut above } else { &mut out };
        to.push_str(&svg[done..at]);
        done = at + tag.len();
        let class = value(tag, "class");
        if tag.starts_with(WORDS) {
            ends = Some("</g>");
        } else if tag.starts_with("<text") {
            if class == Some(WORDS_CLASS) {
                ends = Some("</text>");
            }
            let is_kind = tag.contains("monospace");
            if ends.is_some() || class == Some(TITLE_CLASS) || is_title && !is_kind {
                let at = Option::zip(number(tag, "x"), number(tag, "y"));
                let at = at.map_or(Pos2::ZERO, Pos2::from);
                let behind = grounds.iter().rfind(|(place, _)| place.contains(at));
                colour = Some(behind.map_or(ground.as_str(), |(_, colour)| *colour));
            }
        } else if tag.starts_with("<g") || tag == "</g>" {
            is_title = tag.starts_with(TITLES);
        }
        let to = if ends.is_some() { &mut above } else { &mut out };
        match colour {
            Some(colour) if tag.starts_with("<t") => to.push_str(&on_ground(tag, colour)),
            _ => to.push_str(tag),
        }
        if tag == "</text>" {
            colour = None;
        }
        if ends == Some(tag) {
            ends = None;
        }
    }
    out.push_str(&svg[done..end]);
    out.push_str(&above);
    out.push_str(&svg[end..]);
    out
}

/// The tag of a text that has this colour around its letters.
fn on_ground(tag: &str, colour: &str) -> String {
    let width = metrics::DIAGRAM_GROUND;
    let style = format!(
        " style=\"paint-order:stroke;stroke:{colour};stroke-width:{width}px;stroke-linejoin:round;"
    );
    if tag.contains(" style=\"") {
        return tag.replacen(" style=\"", &style, 1);
    }
    let name = tag.find([' ', '>']).unwrap_or(tag.len());
    format!("{}{style}\"{}", &tag[..name], &tag[name..])
}

/// The parts with another ground, and its colour. The one of a group can stand at the group.
fn grounds(svg: &str) -> Vec<(Rect, &str)> {
    let mut all = Vec::new();
    let mut of_group = None;
    for (_, tag) in tags(svg) {
        if tag.starts_with("<g") || tag == "</g>" {
            of_group = tag.starts_with(GROUNDS).then(|| value(tag, "fill"));
        } else if tag.starts_with("<rect") && (of_group.is_some() || tag.contains(GROUND)) {
            let colour = value(tag, "fill").or(of_group.flatten());
            let colour = colour.filter(|colour| colour.starts_with('#'));
            all.extend(place(tag).zip(colour));
        }
    }
    all
}

/// The tags of an SVG. The words between them can look like anything, so they are never searched.
fn tags(svg: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut done = 0;
    std::iter::from_fn(move || {
        let start = done + svg[done..].find('<')?;
        done = start + tag_len(&svg[start..]);
        Some((start, &svg[start..done]))
    })
}

/// How long the tag is that a text begins with. A `>` can stand in quotes.
fn tag_len(text: &str) -> usize {
    let mut in_quotes = false;
    let end = text.find(|sign| {
        in_quotes ^= sign == '"';
        sign == '>' && !in_quotes
    });
    end.map_or(text.len(), |end| end + 1)
}

/// The SVG with other tags.
fn changed(svg: &str, mut change: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut done = 0;
    for (at, tag) in tags(svg) {
        if let Some(new) = change(tag) {
            out.push_str(&svg[done..at]);
            out.push_str(&new);
            done = at + tag.len();
        }
    }
    out.push_str(&svg[done..]);
    out
}

fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut all = tag.match_indices(name);
    all.find_map(|(at, _)| {
        let inside = tag[at + name.len()..].strip_prefix("=\"")?;
        tag[..at].ends_with(' ').then_some(())?;
        inside.split('"').next()
    })
}

fn number(tag: &str, name: &str) -> Option<f32> {
    value(tag, name)?.parse().ok()
}

fn place(tag: &str) -> Option<Rect> {
    let at = Pos2::new(number(tag, "x")?, number(tag, "y")?);
    let size = vec2(number(tag, "width")?, number(tag, "height")?);
    Some(Rect::from_min_size(at, size))
}
