//! Where the found words stand in a text.
//!
//! The search compares texts in their composed form (NFC) and without case. What shows is the text as
//! it was written, so each place is one of that: whole signs, a letter with its accents.

use std::ops::Range;

use notedown_app_core::library::Plain;
use unicode_normalization::UnicodeNormalization as _;
use unicode_segmentation::UnicodeSegmentation as _;

/// The words of a text with their places, as the search of the pipeline takes them: the letters and
/// digits between other signs, without case.
pub(crate) fn words(text: &str) -> Vec<(Range<usize>, String)> {
    let mut words = Vec::new();
    let mut word: Option<(Range<usize>, String)> = None;
    for (at, sign) in text.grapheme_indices(true) {
        let end = at + sign.len();
        for c in sign.nfc() {
            if c.is_alphanumeric() {
                let (place, letters) = word.get_or_insert_with(|| (at..end, String::new()));
                place.end = end;
                letters.push(c);
            } else {
                words.extend(word.take());
            }
        }
    }
    words.extend(word);
    for (_, letters) in &mut words {
        *letters = letters.to_lowercase();
    }
    words
}

/// Where `name` holds `text`, as the search for names finds it.
pub(crate) fn in_name(name: &str, text: &Plain) -> Vec<Range<usize>> {
    let plain = Plain::new(name);
    if !plain.holds(text) {
        return Vec::new();
    }
    // Each sign with the end of its plain form.
    let mut end = 0;
    let signs = name.grapheme_indices(true).map(|(at, sign)| {
        end += Plain::new(sign).as_str().len();
        (end, at..at + sign.len())
    });
    let signs: Vec<_> = signs.collect();
    if end != plain.as_str().len() {
        return Vec::new();
    }
    let found = plain.as_str().match_indices(text.as_str());
    let places = found.filter_map(|(at, part)| {
        let first = signs.partition_point(|(end, _)| *end <= at);
        let last = signs.partition_point(|(end, _)| *end < at + part.len());
        Some(signs.get(first)?.1.start..signs.get(last)?.1.end)
    });
    places.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "Gem\u{fc}se";
    const TWO: &str = "Gemu\u{308}se";

    #[test]
    fn a_word_has_both_forms_of_an_umlaut() {
        for umlaut in [ONE, TWO] {
            let text = format!("Zwei {umlaut}, 7e\u{301}!");
            let words = words(&text);
            let plain: Vec<_> = words.iter().map(|(_, word)| word.as_str()).collect();
            assert_eq!(plain, ["zwei", "gem\u{fc}se", "7\u{e9}"]);
            let seen: Vec<_> = words.iter().map(|(at, _)| &text[at.clone()]).collect();
            assert_eq!(seen, ["Zwei", umlaut, "7e\u{301}"]);
        }
        assert!(words(" -- ").is_empty());
    }

    #[test]
    fn the_places_in_a_name_are_whole_signs() {
        let seen = |name: &str, text: &str| -> Vec<String> {
            let places = in_name(name, &Plain::new(text)).into_iter();
            places.map(|at| name[at].to_owned()).collect()
        };
        assert_eq!(seen("Plan of a PLANt", "plan"), ["Plan", "PLAN"]);
        for name in [ONE, TWO] {
            assert_eq!(seen(name, "M\u{fc}"), [&name[2..name.len() - 2]]);
            assert_eq!(seen(name, "mu\u{308}s"), [&name[2..name.len() - 1]]);
            assert!(seen(name, "mu").is_empty());
        }
        // One capital letter that has two small ones, and one that is another one at the end.
        assert_eq!(seen("\u{130}st", "st"), ["st"]);
        assert_eq!(seen("\u{39f}\u{394}\u{39f}\u{3a3} 1", "1"), ["1"]);
        assert_eq!(seen("\u{5ea}\u{5d5}\u{5db} plan", "\u{5d5}"), ["\u{5d5}"]);
        assert!(seen("Plan", "").is_empty());
    }
}
