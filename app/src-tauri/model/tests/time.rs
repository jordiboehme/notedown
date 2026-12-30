mod common;

use common::{DAY, HOUR, MINUTE, NOW, Utc};
use notedown_app_model::time::{Said, ago, alone, day};

#[test]
fn how_long_ago_in_words() {
    for (before, text) in [
        (0, "just now"),
        (MINUTE - 1, "just now"),
        (MINUTE, "1 min ago"),
        (4 * MINUTE, "4 min ago"),
        (HOUR - 1, "59 min ago"),
        (HOUR, "1 h ago"),
        (2 * HOUR + 59 * MINUTE, "2 h ago"),
        (DAY - 1, "23 h ago"),
        (DAY, "yesterday"),
        (2 * DAY - 1, "yesterday"),
        (2 * DAY, "2 days ago"),
        (7 * DAY - 1, "6 days ago"),
        (7 * DAY, "day 20793"),
        (400 * DAY, "day 20400"),
    ] {
        let said = ago(NOW - before, NOW, &Utc).text;
        assert_eq!(said.replace('\u{a0}', " "), text, "{before}");
    }
    assert_eq!(ago(NOW - 4 * MINUTE, NOW, &Utc).text, "4\u{a0}min ago");
    // A clock that is a little off, and one that is far off.
    assert_eq!(ago(NOW + 5 * MINUTE, NOW, &Utc).text, "just now");
    assert_eq!(ago(NOW + 5 * MINUTE + 1, NOW, &Utc).text, "day 20800");
    assert_eq!(ago(NOW + DAY, NOW, &Utc).text, "day 20801");
    let texts = ["just now", "yesterday", "4 min ago", ""].map(alone);
    assert_eq!(texts, ["Just now", "Yesterday", "4 min ago", ""]);
}

/// `until_ms` is the first ms with other words, never one too early or too late.
fn holds(said: impl Fn(u64) -> Said, now_ms: u64) {
    let here = said(now_ms);
    let Some(until) = here.until_ms else {
        assert_eq!(said(now_ms + 1000 * DAY).text, here.text);
        return;
    };
    assert!(until > now_ms, "{here:?}");
    assert_eq!(said(until - 1).text, here.text, "too late");
    assert_ne!(said(until).text, here.text, "too early");
}

#[test]
fn ago_knows_when_it_changes() {
    for before in [
        0,
        1,
        MINUTE - 1,
        MINUTE,
        59 * MINUTE + 7,
        HOUR,
        23 * HOUR + 1,
        DAY,
        2 * DAY - 1,
        6 * DAY + HOUR,
        7 * DAY,
        90 * DAY,
    ] {
        holds(|now| ago(NOW - before, now, &Utc), NOW);
    }
    for after in [5_000, 5 * MINUTE, 5 * MINUTE + 1, 3 * DAY] {
        assert!(ago(NOW + after, NOW, &Utc).until_ms.is_some());
        holds(|now| ago(NOW + after, now, &Utc), NOW);
    }
}

#[test]
fn the_day_of_a_note() {
    let midnight = 20_800 * DAY;
    for (at, text) in [
        (NOW - 4 * MINUTE, "14:02"),
        (midnight, "00:00"),
        (midnight - 1, "Yesterday"),
        (midnight - DAY, "Yesterday"),
        (midnight - DAY - 1, "day 20798"),
        // A clock that is a little off, and one that is far off.
        (NOW + MINUTE, "14:07"),
        (midnight + 3 * DAY, "day 20803"),
    ] {
        assert_eq!(day(at, NOW, &Utc).text, text, "{at}");
        holds(|now| day(at, now, &Utc), NOW);
    }
}
