//! Practice sentences: a person copies them into any note. A line that was
//! read as nearly one of them gets the exact sentence as its text.

use std::sync::OnceLock;

use gargot::train::Sample;

/// Up to `count` sentences to copy by hand, the most useful for the letters
/// that `have` holds too few times first.
pub fn sentences(have: &[Sample], count: usize) -> Vec<&'static str> {
    gargot::train::practice(have, count)
}

/// The practice sentence that `text` is nearly, if there is one. At most 15 %
/// of the sentence's characters may be wrong, upper and lower case do not
/// count, and of two equally near sentences none is taken.
pub fn known(text: &str) -> Option<&'static str> {
    static POOL: OnceLock<Vec<Entry>> = OnceLock::new();
    let pool = POOL.get_or_init(|| sentences(&[], usize::MAX).into_iter().map(entry).collect());
    nearest(text, pool)
}

/// A sentence and its lower-case characters.
type Entry = (&'static str, Vec<char>);

fn entry(sentence: &'static str) -> Entry {
    (sentence, lower(sentence))
}

fn lower(text: &str) -> Vec<char> {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// As [`known`], with the sentences of `pool`.
fn nearest(text: &str, pool: &[Entry]) -> Option<&'static str> {
    let text = lower(text.trim());
    let mut best = None;
    let mut least = usize::MAX;
    for (sentence, letters) in pool {
        let limit = letters.len() * 15 / 100;
        // The distance is at least the difference of the two lengths.
        if text.len().abs_diff(letters.len()) > limit {
            continue;
        }
        let distance = distance(&text, letters);
        if distance > limit || distance > least {
            continue;
        }
        best = (distance < least).then_some(*sentence);
        least = distance;
    }
    best
}

/// How many characters must be added, removed or changed to turn `a` into `b`.
fn distance(a: &[char], b: &[char]) -> usize {
    // One row of the table for the characters of `a` so far, and the next one.
    let mut row: Vec<usize> = (0..=b.len()).collect();
    let mut next = row.clone();
    for (i, x) in a.iter().enumerate() {
        next[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let changed = row[j] + usize::from(x != y);
            next[j + 1] = changed.min(row[j + 1] + 1).min(next[j] + 1);
        }
        std::mem::swap(&mut row, &mut next);
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<&'static str> {
        gargot::train::practice(&[], usize::MAX)
    }

    /// `sentence` with other letters at these places of its letters.
    fn with_wrong(sentence: &str, wrong: impl Fn(usize) -> bool) -> String {
        let mut letter = 0;
        sentence
            .chars()
            .map(|c| {
                if !c.is_alphabetic() {
                    return c;
                }
                letter += 1;
                match (wrong(letter - 1), c.eq_ignore_ascii_case(&'z')) {
                    (false, _) => c,
                    (true, false) => 'z',
                    (true, true) => 'q',
                }
            })
            .collect()
    }

    #[test]
    fn every_sentence_finds_itself() {
        let all = all();
        assert_eq!(all.len(), 150);
        for sentence in all {
            assert_eq!(known(sentence), Some(sentence));
        }
    }

    #[test]
    fn no_sentence_is_within_reach_of_another() {
        let pool: Vec<Entry> = all().into_iter().map(entry).collect();
        for (i, (sentence, _)) in pool.iter().enumerate() {
            let mut others = pool.clone();
            others.remove(i);
            assert_eq!(nearest(sentence, &others), None);
        }
    }

    #[test]
    fn a_nearly_right_line_is_found() {
        let first = all()[0];
        let two = with_wrong(first, |i| i == 1 || i == 7);
        assert_ne!(two, first);
        assert_eq!(known(&two), Some(first));
        assert_eq!(known(&first.to_uppercase()), Some(first));
        assert_eq!(known(&first.to_lowercase()), Some(first));
        assert_eq!(known(&format!("  {two} ")), Some(first));
    }

    #[test]
    fn other_lines_are_not_found() {
        assert_eq!(known(""), None);
        assert_eq!(known("Milk and eggs"), None);
        assert_eq!(known(&with_wrong(all()[0], |i| i % 2 == 0)), None);
    }

    #[test]
    fn up_to_15_percent_of_the_sentence_may_be_wrong() {
        // 20 characters: 3 may be wrong.
        let pool = [entry("abcdefghijklmnopqrst")];
        let found = Some(pool[0].0);
        assert_eq!(nearest("abcdefghijklmnopq", &pool), found);
        assert_eq!(nearest("abcdefghijklmnopqrstuvw", &pool), found);
        assert_eq!(nearest("xbcdefghijxlmnopqrsx", &pool), found);
        assert_eq!(nearest("abcdefghijklmnop", &pool), None);
        assert_eq!(nearest("abcdefghijklmnopqrstuvwx", &pool), None);
        assert_eq!(nearest("xbcdxfghijxlmnopqrsx", &pool), None);
    }

    #[test]
    fn of_two_equally_near_sentences_none_is_taken() {
        let pool = [entry("abcdefghij klm"), entry("abcdefghij kln")];
        assert_eq!(nearest("abcdefghij klx", &pool), None);
        assert_eq!(nearest("abcdefghij klm", &pool), Some(pool[0].0));
        assert_eq!(nearest("abcdefghij kln", &pool), Some(pool[1].0));
    }

    #[test]
    fn the_distance_counts_added_removed_and_changed_characters() {
        let d = |a, b| distance(&lower(a), &lower(b));
        assert_eq!(d("kitten", "sitting"), 3);
        assert_eq!(d("sitting", "kitten"), 3);
        assert_eq!(d("", "abc"), 3);
        assert_eq!(d("abc", ""), 3);
        assert_eq!(d("abc", "abc"), 0);
    }

    #[test]
    fn sentences_are_different_ones() {
        let mut ten = sentences(&[], 10);
        ten.sort_unstable();
        ten.dedup();
        assert_eq!(ten.len(), 10);
    }
}
