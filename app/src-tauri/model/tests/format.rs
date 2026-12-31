//! Sizes and the time of a change in words.

mod common;

use common::{DAY, HOUR, MINUTE, NOW, Utc};
use notedown_app_model::format::{in_full, moment, size};
use notedown_app_model::time::{Clock, LocalTime};

#[test]
fn sizes_are_as_in_the_finder() {
    for (bytes, text) in [
        (0, "0 bytes"),
        (1, "1 byte"),
        (999, "999 bytes"),
        (1_500, "1.5 KB"),
        (4_200_000, "4.2 MB"),
        (366_894_368, "367 MB"),
        (3_433_279_360, "3.4 GB"),
        // Not "10.0 KB" and not "1000 KB".
        (9_960, "10 KB"),
        (999_499, "999 KB"),
        (999_500, "1.0 MB"),
        (u64::MAX, "18446744 TB"),
    ] {
        assert_eq!(size(bytes).replace('\u{a0}', " "), text, "{bytes}");
    }
    assert_eq!(size(1_500), "1.5\u{a0}KB");
}

#[test]
fn the_time_of_a_change() {
    let midnight = 20_800 * DAY;
    for (at, text) in [
        (NOW - 4 * MINUTE, "14:02"),
        (midnight, "00:00"),
        (midnight - 1, "Yesterday, 23:59"),
        (midnight - DAY, "Yesterday, 00:00"),
        (midnight - DAY - 1, "the 20798th, 23:59"),
        (NOW - 299 * DAY, "the 20501th, 14:06"),
        // The same day and month would name two years soon.
        (NOW - 300 * DAY, "20500 in 56, 14:06"),
        // Some clock is wrong.
        (NOW + HOUR, "15:06"),
        (NOW + 3 * DAY, "20803 in 56, 14:06"),
    ] {
        let said = moment(at, NOW, &Utc);
        assert_eq!(said.text, text, "{at}");
        let Some(until) = said.until_ms else {
            assert_eq!(moment(at, NOW + 1000 * DAY, &Utc).text, text);
            continue;
        };
        assert!(until > NOW);
        assert_eq!(moment(at, until - 1, &Utc).text, text, "too late");
        assert_ne!(moment(at, until, &Utc).text, text, "too early");
    }
}

#[test]
fn a_whole_time_has_the_clock_that_showed_it() {
    let at = NOW + DAY;
    assert_eq!(in_full(at, Clock::Mac, &Utc), "the whole day 20801, 14:06");
    let shown = "the whole day 20801 of the Supernote, 14:06";
    assert_eq!(in_full(at, Clock::Supernote, &Utc), shown);
}

/// This Mac is in another time zone than the Supernote was.
#[test]
fn the_clock_of_the_supernote_is_not_moved() {
    struct Elsewhere;
    impl LocalTime for Elsewhere {
        fn clock(&self, ms: u64) -> String {
            Utc.clock(ms + 9 * HOUR)
        }
        fn date(&self, ms: u64) -> String {
            Utc.date(ms)
        }
        fn short_date(&self, ms: u64, year: bool) -> String {
            Utc.short_date(ms, year)
        }
        fn long_date(&self, ms: u64, clock: Clock) -> String {
            Utc.long_date(ms, clock)
        }
        fn midnight(&self, ms: u64, days: i32) -> u64 {
            Utc.midnight(ms, days)
        }
    }
    let said = |clock| in_full(NOW, clock, &Elsewhere);
    assert!(said(Clock::Supernote).ends_with(", 14:06"));
    assert!(said(Clock::Mac).ends_with(", 23:06"));
}
