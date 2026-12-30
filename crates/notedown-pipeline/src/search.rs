//! The word search of `search_notes` (spec 6): over the current block texts of the notes that
//! are not deleted.
//!
//! A query and a block text are split into words at every character that is not a letter or
//! a digit, so punctuation does not count, and compared case-insensitive. A block matches when
//! every query word is one of its words (`meet` does not find `Meeting`, `flow` finds `Flow:`).
//! The two Unicode forms of an umlaut are the same letter.
//! A hit is the anchor of the block plus one line of context: the first line of the block that
//! holds a query word.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;

use serde::Serialize;
use unicode_normalization::{IsNormalized, UnicodeNormalization as _, is_nfc_quick};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::store::TextStore;
use crate::{Error, Result};

/// The number of hits when the caller gives no limit.
pub const DEFAULT_LIMIT: usize = 20;

/// The longest context line in characters. A longer line is cut.
const CONTEXT_CHARS: usize = 200;

/// What stands where a context line is cut.
const CUT: &str = "...";

/// How many words stand before the found one when the start of its line is cut.
const WORDS_BEFORE: usize = 3;

/// One block that holds every word of the query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// `notedown://<slug>/<key>/<pageId>#<blockId>`.
    pub anchor: String,
    /// The title of the note.
    pub note: String,
    /// The page number, from 1.
    pub page: usize,
    /// The first line of the block that holds a query word, with that word in view.
    pub context: String,
}

/// The lowercase words of `text`: the runs of letters and digits. The text is composed first (NFC):
/// a lone accent is no letter, so it would end the word.
fn words(text: &str) -> impl Iterator<Item = String> {
    // Nearly all texts are composed, and looking costs less than composing.
    let is_composed = text.is_ascii() || is_nfc_quick(text.chars()) == IsNormalized::Yes;
    let text: Cow<'_, str> = if is_composed {
        text.into()
    } else {
        text.nfc().collect()
    };
    let words = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase);
    words.collect::<Vec<_>>().into_iter()
}

/// The blocks of `store` (account `slug`) that hold every word of `query`, in note and page
/// order, at most `limit`.
pub fn search(store: &TextStore, slug: &str, query: &str, limit: usize) -> Result<Vec<Hit>> {
    let query: BTreeSet<String> = words(query).collect();
    if query.is_empty() {
        return Err(Error::Invalid {
            what: "query",
            message: "give at least one word".into(),
        });
    }
    if limit == 0 {
        return Err(Error::Invalid {
            what: "limit",
            message: "give 1 or more".into(),
        });
    }
    let mut hits = Vec::new();
    for note in store.notes()? {
        if note.deleted {
            continue;
        }
        for (i, page) in note.pages.iter().enumerate() {
            for block in &page.blocks {
                let have: BTreeSet<String> = words(&block.text).collect();
                if !query.is_subset(&have) {
                    continue;
                }
                hits.push(Hit {
                    anchor: format!(
                        "notedown://{slug}/{}/{}#{}",
                        note.key, page.page_id, block.id
                    ),
                    note: note.title.clone(),
                    page: i + 1,
                    context: context(&block.text, &query),
                });
                if hits.len() == limit {
                    return Ok(hits);
                }
            }
        }
    }
    Ok(hits)
}

/// The first line of `text` that holds one of the words of `query`, trimmed and cut to
/// [`CONTEXT_CHARS`]. When that would cut its first found word away, the line begins a few words
/// before it.
fn context(text: &str, query: &BTreeSet<String>) -> String {
    let line = text
        .lines()
        .find(|l| words(l).any(|w| query.contains(&w)))
        .or_else(|| text.lines().next())
        .unwrap_or_default()
        .trim();
    let end = fitting(line);
    if end == line.len() {
        return line.to_string();
    }
    let start = first_found(line, query)
        .filter(|word| word.end > end)
        .map_or(0, |word| start_before(line, &word));
    let front = if start > 0 { CUT } else { "" };
    let rest = &line[start..];
    let end = fitting(rest);
    let back = if end < rest.len() { CUT } else { "" };
    format!("{front}{}{back}", rest[..end].trim_end())
}

/// How many bytes of `text` are in its first [`CONTEXT_CHARS`] characters, without a part of a sign:
/// a letter keeps its accents.
fn fitting(text: &str) -> usize {
    let Some((most, _)) = text.char_indices().nth(CONTEXT_CHARS) else {
        return text.len();
    };
    let ends = text
        .grapheme_indices(true)
        .map(|(at, sign)| at + sign.len());
    ends.take_while(|end| *end <= most).last().unwrap_or(0)
}

/// Where the first word of `query` stands in `line`.
fn first_found(line: &str, query: &BTreeSet<String>) -> Option<Range<usize>> {
    let is_letter = |sign: &str| sign.nfc().any(char::is_alphanumeric);
    let mut start = None;
    // One more sign ends the last word.
    let signs = line.grapheme_indices(true).chain([(line.len(), "")]);
    for (at, sign) in signs {
        if is_letter(sign) {
            start.get_or_insert(at);
        } else if let Some(start) = start.take()
            && words(&line[start..at]).any(|word| query.contains(&word))
        {
            return Some(start..at);
        }
    }
    None
}

/// Where a line begins that has `word` in view: up to [`WORDS_BEFORE`] words before it, as many as
/// there is room for.
fn start_before(line: &str, word: &Range<usize>) -> usize {
    let before = &line[..word.start];
    let spaces = before.char_indices().filter(|(_, c)| c.is_whitespace());
    let starts = spaces.map(|(at, c)| at + c.len_utf8());
    let is_word = |at: &usize| before[*at..].starts_with(|c: char| !c.is_whitespace());
    let starts: Vec<usize> = starts.filter(is_word).collect();
    let near = &starts[starts.len().saturating_sub(WORDS_BEFORE)..];
    let has_room = |at: &usize| line[*at..word.end].chars().count() <= CONTEXT_CHARS;
    near.iter().copied().find(has_room).unwrap_or(word.start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str) -> BTreeSet<String> {
        words(text).collect()
    }

    #[test]
    fn the_context_is_the_first_line_with_a_word() {
        let text = "Plant tomatoes\n  and BEANS in June  \nbeans again";
        assert_eq!(context(text, &q("beans")), "and BEANS in June");
        // A word spread over two lines still gives the first line that holds one of them.
        assert_eq!(context(text, &q("june plant")), "Plant tomatoes");
    }

    #[test]
    fn words_drop_punctuation_and_case() {
        assert_eq!(
            words("Flow: A-then (B), Über!").collect::<Vec<_>>(),
            ["flow", "a", "then", "b", "über"]
        );
        // A whole word only: `meet` is no word of this line.
        assert!(!q("Meeting with Anne").contains("meet"));
    }

    /// An umlaut is one character or a letter with two dots behind it.
    #[test]
    fn both_forms_of_an_umlaut_are_the_same_word() {
        let (one, two) = ("Gem\u{fc}se", "Gemu\u{308}se");
        for text in [one, two] {
            assert_eq!(words(text).collect::<Vec<_>>(), ["gem\u{fc}se"]);
            for query in [one, two] {
                let block = format!("Two beds\n {text} in June");
                // The line is as it was written.
                assert_eq!(context(&block, &q(query)), format!("{text} in June"));
            }
        }
        assert!(!q(two).contains("gemuse"));
    }

    #[test]
    fn a_long_line_is_cut() {
        let text = "word ".repeat(100);
        let c = context(&text, &q("word"));
        assert!(c.ends_with("..."), "{c}");
        assert!(c.chars().count() <= CONTEXT_CHARS + 3, "{c}");
    }

    /// A letter keeps its accent, and a sign of many characters stays whole or goes.
    #[test]
    fn a_long_line_is_cut_between_two_signs() {
        for (sign, chars) in [("u\u{308}", 2), ("👨\u{200d}👩\u{200d}👧", 5)] {
            for over in 1..chars {
                let before = format!("a plan {}", "x".repeat(CONTEXT_CHARS - 7 - over));
                let line = format!("{before}{sign} and more");
                assert_eq!(context(&line, &q("plan")), format!("{before}..."));
            }
            let before = format!("a plan {}", "x".repeat(CONTEXT_CHARS - 7 - chars));
            let line = format!("{before}{sign} and more");
            assert_eq!(context(&line, &q("plan")), format!("{before}{sign}..."));
        }
    }

    #[test]
    fn a_word_far_in_a_long_line_is_in_the_context() {
        let long = "word ".repeat(60);
        let line = format!("  {long}then we need a plan for it ");
        assert_eq!(context(&line, &q("plan")), "...we need a plan for it");
        // What comes after it is cut as before.
        let line = format!("{long}we need a Plan {long}");
        let c = context(&line, &q("plan"));
        assert!(c.starts_with("...we need a Plan word "), "{c}");
        assert!(c.ends_with(" word..."), "{c}");
        assert!(c.chars().count() <= CONTEXT_CHARS + 6, "{c}");
        // A word at the cut counts as cut away, and one before it does not.
        let before = "x".repeat(CONTEXT_CHARS - 5);
        let line = format!("{before} plan and more");
        assert_eq!(context(&line, &q("plan")), format!("{before} plan..."));
        let line = format!("{before}x plan and more");
        assert_eq!(context(&line, &q("plan")), "...plan and more");
        // The first found word counts.
        let line = format!("a plan {long} plan B");
        assert!(context(&line, &q("plan")).starts_with("a plan word"));
        // Both forms of an umlaut, and one word that is longer than the context.
        let line = format!("{long}one Gemu\u{308}se");
        let c = context(&line, &q("gem\u{fc}se"));
        assert_eq!(c, "...word word one Gemu\u{308}se");
        let huge = "y".repeat(300);
        let c = context(&format!("{long}{huge}"), &q(&huge));
        assert_eq!(c, format!("...{}...", "y".repeat(CONTEXT_CHARS)));
    }
}
