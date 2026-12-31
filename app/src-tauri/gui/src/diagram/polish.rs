//! What the renderer draws in another way than the rest of the window: words that stand too low for IBM
//! Plex, and words of a sequence that other lines go through.

use egui::{Color32, Pos2, Rect, vec2};

use super::hex;
use crate::metrics;

/// The groups of a sequence in the SVG that are changed.
const GROUND: &str = "<g data-scene-role=\"depth\"";
const WORDS: &str = "<g data-scene-role=\"edge-label\"";
const GROUP_ENDS: &str = "</g>";
/// The circle behind the number of a message. It covers the words above it.
const NUMBER: &str = "r=\"12\"";
const SMALLER_NUMBER: &str = "r=\"10\"";

/// Puts the words into the middle of their line. There are two ways in which the renderer writes them.
pub(super) fn words_in_the_middle(svg: &str) -> String {
    let size = metrics::DIAGRAM_TEXT;
    let low = metrics::DIAGRAM_TEXT_LOW;
    let ways = [
        (format!("dy=\"{size}\""), size - low),
        (
            format!("dy=\"{}em\"", metrics::DIAGRAM_LINE),
            size * metrics::DIAGRAM_LINE - low,
        ),
    ];
    let ways = ways.map(|(way, right)| (way, format!("dy=\"{right}\"")));
    changed(svg, |tag| {
        if !tag.starts_with("<text") && !tag.starts_with("<tspan") {
            return None;
        }
        let (way, right) = ways.iter().find(|(way, _)| tag.contains(way.as_str()))?;
        Some(tag.replace(way.as_str(), right))
    })
}

/// Puts the words of the messages above all lines, on the ground that is behind them.
pub(super) fn words_above_lines(svg: &str, ground: Color32) -> String {
    let svg = changed(svg, |tag| {
        let is_number = tag.starts_with("<circle") && tag.contains(NUMBER);
        if is_number {
            return Some(tag.replace(NUMBER, SMALLER_NUMBER));
        }
        // "critical" is wider than its corner with these letters.
        tag.contains("IBM Plex Mono")
            .then(|| tag.replace("IBM Plex Mono", "IBM Plex Sans"))
    });
    let Some(end) = svg.rfind("</svg>") else {
        return svg;
    };
    let mut grounds = Vec::new();
    let mut words = String::new();
    let mut out = String::with_capacity(svg.len());
    let mut rest = &svg[..end];
    while let Some(start) = rest.find("<g data-scene-role=") {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(len) = rest.find(GROUP_ENDS).map(|at| at + GROUP_ENDS.len()) else {
            break;
        };
        let (group, after) = rest.split_at(len);
        rest = after;
        if group.starts_with(WORDS) {
            words.push_str(group);
            continue;
        }
        if group.starts_with(GROUND) {
            grounds.extend(tags(group).filter_map(|(_, tag)| place_with_colour(tag)));
        }
        out.push_str(group);
    }
    out.push_str(rest);
    let ground = hex(ground);
    let words = changed(&words, |tag| {
        let after = tag.strip_prefix("<text")?;
        let at = Pos2::new(number(tag, "x")?, number(tag, "y")?);
        let behind = grounds.iter().rfind(|(place, _)| place.contains(at));
        let colour = behind.map_or(ground.as_str(), |(_, colour)| *colour);
        let width = metrics::DIAGRAM_GROUND;
        Some(format!(
            "<text stroke=\"{colour}\" stroke-width=\"{width}\" stroke-linejoin=\"round\" \
             paint-order=\"stroke\"{after}"
        ))
    });
    out.push_str(&words);
    out.push_str(&svg[end..]);
    out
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
fn changed(svg: &str, change: impl Fn(&str) -> Option<String>) -> String {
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

fn place_with_colour(tag: &str) -> Option<(Rect, &str)> {
    let at = Pos2::new(number(tag, "x")?, number(tag, "y")?);
    let size = vec2(number(tag, "width")?, number(tag, "height")?);
    let colour = value(tag, "fill").filter(|colour| colour.starts_with('#'))?;
    Some((Rect::from_min_size(at, size), colour))
}
