//! The order of names in the Finder, by the language and the region of the user.

use std::cmp::Ordering;
use std::collections::HashMap;

use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{NSComparisonResult, NSString};
use unicode_normalization::UnicodeNormalization;

/// How many characters of a name count for its place. No real name is longer, and names come from
/// outside.
const LOOKED_AT: usize = 500;

/// The place of each name among `names`, as the Finder sorts them: "Note 2" before "Note 10",
/// letters of any case and with any accent beside each other. The two Unicode forms of one umlaut are
/// the same name, and the same names have the same place.
///
/// Any thread can ask. 10,000 names take tens of milliseconds, so ask on a worker.
pub fn places(names: &[&str]) -> Vec<u32> {
    let mut numbers: HashMap<String, usize> = HashMap::new();
    let mut different: Vec<Retained<NSString>> = Vec::new();
    let of: Vec<usize> = names
        .iter()
        .map(|name| {
            // macOS would tell the two forms of an umlaut apart.
            let name: String = name.chars().take(LOOKED_AT).nfc().collect();
            if let Some(number) = numbers.get(&name) {
                return *number;
            }
            different.push(NSString::from_str(&name));
            numbers.insert(name, different.len() - 1);
            different.len() - 1
        })
        .collect();
    let compare = |a: usize, b: usize| match different[a].localizedStandardCompare(&different[b]) {
        NSComparisonResult::Ascending => Ordering::Less,
        NSComparisonResult::Descending => Ordering::Greater,
        _ => Ordering::Equal,
    };
    let mut place = vec![0; different.len()];
    autoreleasepool(|_| {
        let mut order: Vec<usize> = (0..different.len()).collect();
        merge_sort(&mut order, &mut Vec::new(), &compare);
        let mut last = 0;
        for (i, pair) in order.windows(2).enumerate() {
            if compare(pair[0], pair[1]) != Ordering::Equal {
                last = u32::try_from(i + 1).unwrap_or(u32::MAX);
            }
            place[pair[1]] = last;
        }
    });
    of.into_iter().map(|number| place[number]).collect()
}

/// A stable sort. The one of the standard library may panic when a comparison contradicts itself,
/// and nobody promises that the one of macOS never does.
fn merge_sort<T: Copy>(items: &mut [T], spare: &mut Vec<T>, compare: &impl Fn(T, T) -> Ordering) {
    let middle = items.len() / 2;
    if middle == 0 {
        return;
    }
    merge_sort(&mut items[..middle], spare, compare);
    merge_sort(&mut items[middle..], spare, compare);
    if compare(items[middle - 1], items[middle]) != Ordering::Greater {
        return;
    }
    spare.clear();
    spare.extend_from_slice(&items[..middle]);
    let (mut left, mut right) = (0, middle);
    for at in 0..items.len() {
        if left == spare.len() {
            break;
        }
        if right < items.len() && compare(spare[left], items[right]) == Ordering::Greater {
            items[at] = items[right];
            right += 1;
        } else {
            items[at] = spare[left];
            left += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `names` as the Finder shows them.
    fn sorted<'a>(names: &[&'a str]) -> Vec<&'a str> {
        let mut with_place: Vec<_> = places(names)
            .into_iter()
            .zip(names.iter().copied())
            .collect();
        with_place.sort_by_key(|(place, _)| *place);
        with_place.into_iter().map(|(_, name)| name).collect()
    }

    #[test]
    fn names_are_sorted_as_in_the_finder() {
        assert_eq!(
            sorted(&[
                "Note 10", "zebra", "note 2", "Ärger", "Zoo", "alpha", "Arm", "file 1"
            ]),
            [
                "alpha", "Ärger", "Arm", "file 1", "note 2", "Note 10", "zebra", "Zoo"
            ]
        );
        assert!(places(&[]).is_empty());
        assert_eq!(places(&["a"]), [0]);
    }

    #[test]
    fn equal_names_have_the_same_place() {
        let composed = "Gartenm\u{f6}bel";
        let apart = "Gartenmo\u{308}bel";
        let got = places(&["b", composed, "a", apart, "b"]);
        assert_eq!(got[0], got[4]);
        assert_eq!(got[1], got[3]);
        assert!(got[2] < got[0] && got[0] < got[1], "{got:?}");
    }

    #[test]
    fn strange_names_do_no_harm() {
        let long = "x".repeat(1_000_000);
        let names = [
            "\0",
            "",
            "\u{202e}gnp",
            "日本語",
            "שלום",
            "👩\u{200d}🔬",
            "\u{308}",
            &long,
            "a\nb",
        ];
        let got = places(&names);
        assert_eq!(got.len(), names.len());
        assert!(got.iter().all(|place| (*place as usize) < names.len()));
    }

    #[test]
    fn a_comparison_that_contradicts_itself_ends() {
        for n in 0..70_usize {
            let mut items: Vec<usize> = (0..n).collect();
            merge_sort(&mut items, &mut Vec::new(), &|a, b| {
                if (a * 7 + b * 13) % 3 == 0 {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
            });
            items.sort_unstable();
            assert_eq!(items, (0..n).collect::<Vec<_>>());
        }
    }

    #[test]
    fn the_sort_is_stable() {
        let mut items: Vec<(u32, u32)> = (0..200).map(|i| (i * 7 % 5, i)).collect();
        let mut wanted = items.clone();
        wanted.sort_by_key(|(key, _)| *key);
        merge_sort(&mut items, &mut Vec::new(), &|a, b| a.0.cmp(&b.0));
        assert_eq!(items, wanted);
    }

    /// `cargo test --release -p notedown-app-core name_order -- --ignored --nocapture`
    #[test]
    #[ignore = "measures"]
    fn ten_thousand_names() {
        let words = [
            "Garden plan",
            "meeting",
            "Übersicht",
            "Reading list",
            "日記",
            "Budget",
        ];
        for (what, all) in [("ASCII", false), ("mixed", true)] {
            let names: Vec<String> = (0..10_000_usize)
                .map(|i| {
                    let i = i * 7_919 % 10_000;
                    let word = if all { words[i % 6] } else { words[i % 2] };
                    format!("{word} {i}")
                })
                .collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let start = std::time::Instant::now();
            let got = places(&names);
            println!("{what}: {:?} for {} names", start.elapsed(), got.len());
        }
    }
}
