//! Dates and days as macOS knows them: the time zone, the calendar and the region of the user.

use std::fmt;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};

use block2::RcBlock;
use notedown_app_core::pause::local_clock;
use notedown_app_model::time::{Clock, LocalTime};
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{
    NSCalendar, NSCalendarOptions, NSCalendarUnit, NSCurrentLocaleDidChangeNotification, NSDate,
    NSDateFormatter, NSDateFormatterStyle, NSNotification, NSNotificationCenter,
    NSSystemClockDidChangeNotification, NSSystemTimeZoneDidChangeNotification, NSTimeZone,
    ns_string,
};

/// The time of this Mac. It follows the settings of macOS while the app runs, and any thread can ask.
/// All clones are the same.
#[derive(Clone)]
pub struct MacTime {
    /// Kept, because a new one takes longer than everything else in a row of the list.
    formats: Arc<Mutex<Option<Formats>>>,
}

/// The formats of the region and the time zone in which they were made.
#[derive(Clone)]
struct Formats {
    date: Retained<NSDateFormatter>,
    short: Retained<NSDateFormatter>,
    short_with_year: Retained<NSDateFormatter>,
    long: Retained<NSDateFormatter>,
    long_of_supernote: Retained<NSDateFormatter>,
}

impl Formats {
    fn new() -> Self {
        let date = NSDateFormatter::new();
        date.setDateStyle(NSDateFormatterStyle::ShortStyle);
        date.setTimeStyle(NSDateFormatterStyle::NoStyle);
        // The parts that show. macOS puts them in the order of the region: "3 Dec" or "Dec 3".
        let of = |parts| {
            let format = NSDateFormatter::new();
            format.setLocalizedDateFormatFromTemplate(parts);
            format
        };
        let long = || of(ns_string!("dMMMMy"));
        let long_of_supernote = long();
        long_of_supernote.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
        Self {
            date,
            short: of(ns_string!("dMMM")),
            short_with_year: of(ns_string!("dMMMy")),
            long: long(),
            long_of_supernote,
        }
    }
}

impl MacTime {
    /// Follows macOS from now on and calls `changed` after each change of the region, the time zone
    /// or the clock: then all words with a time are others. Make one for the app, because it is told
    /// for as long as the app runs. `changed` can run on any thread.
    pub fn follow(changed: impl Fn() + Send + Sync + 'static) -> Self {
        let time = Self {
            formats: Arc::default(),
        };
        let formats = time.formats.clone();
        let told = RcBlock::new(move |_: NonNull<NSNotification>| {
            *formats.lock().unwrap_or_else(PoisonError::into_inner) = None;
            changed();
        });
        // SAFETY: the names are those of Foundation.
        let names = unsafe {
            [
                NSCurrentLocaleDidChangeNotification,
                NSSystemTimeZoneDidChangeNotification,
                NSSystemClockDidChangeNotification,
            ]
        };
        for name in names {
            // SAFETY: there is no object and no queue, and the block may run on any thread, because
            // what it holds is Send and Sync. The center keeps the block.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    None,
                    &told,
                );
            }
        }
        time
    }

    fn say(&self, ms: u64, format: impl Fn(&Formats) -> &NSDateFormatter) -> String {
        autoreleasepool(|_| {
            let mut formats = self.formats.lock().unwrap_or_else(PoisonError::into_inner);
            let formats = formats.get_or_insert_with(Formats::new);
            format(formats).stringFromDate(&date_of(ms)).to_string()
        })
    }
}

impl fmt::Debug for MacTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MacTime")
    }
}

impl LocalTime for MacTime {
    fn clock(&self, ms: u64) -> String {
        local_clock(ms)
    }

    fn date(&self, ms: u64) -> String {
        self.say(ms, |formats| &formats.date)
    }

    fn short_date(&self, ms: u64, year: bool) -> String {
        self.say(ms, |formats| {
            if year {
                &formats.short_with_year
            } else {
                &formats.short
            }
        })
    }

    fn long_date(&self, ms: u64, clock: Clock) -> String {
        self.say(ms, |formats| match clock {
            Clock::Mac => &formats.long,
            Clock::Supernote => &formats.long_of_supernote,
        })
    }

    fn midnight(&self, ms: u64, days: i32) -> u64 {
        autoreleasepool(|_| midnight_in(&NSCalendar::currentCalendar(), ms, days))
    }
}

fn midnight_in(calendar: &NSCalendar, ms: u64, days: i32) -> u64 {
    let today = calendar.startOfDayForDate(&date_of(ms));
    let there = calendar.dateByAddingUnit_value_toDate_options(
        NSCalendarUnit::Day,
        days as isize,
        &today,
        NSCalendarOptions::empty(),
    );
    // From a day that starts at one it leads to one o'clock.
    let start = calendar.startOfDayForDate(&there.unwrap_or(today));
    (start.timeIntervalSince1970() * SECOND).max(0.0) as u64
}

/// A second in ms.
const SECOND: f64 = 1000.0;

fn date_of(ms: u64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(ms as f64 / SECOND)
}

#[cfg(test)]
mod tests {
    use objc2_foundation::{NSCalendarIdentifierGregorian, NSString};

    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    const HOUR: u64 = 3_600_000;
    /// 16 November 2025, 13:33:20 UTC, and half a year before it: summer and winter time.
    const TIMES: [u64; 2] = [1_763_300_000_000, 1_747_500_000_000];

    #[test]
    fn a_day_starts_at_midnight() {
        let mac = MacTime::follow(|| ());
        for now in TIMES {
            let today = mac.midnight(now, 0);
            assert!(today <= now && now - today < 25 * HOUR);
            for days in [-1, 0, 1, 40] {
                let start = mac.midnight(now, days);
                assert_eq!(mac.clock(start), "00:00", "{days}");
                // An hour more or less when the clocks change.
                let far = i128::from(start) - i128::from(today);
                let day = i128::from(24 * HOUR) * i128::from(days);
                assert!((far - day).abs() <= i128::from(HOUR), "{days}");
            }
            assert_eq!(mac.midnight(today, 0), today);
            assert_eq!(mac.midnight(today - 1, 1), today);
        }
    }

    /// The calendar of a place, so that the test is the same on every Mac.
    fn calendar_in(zone: &str) -> Retained<NSCalendar> {
        let calendar = NSCalendar::calendarWithIdentifier(unsafe { NSCalendarIdentifierGregorian });
        let calendar = calendar.unwrap();
        let zone = NSTimeZone::timeZoneWithName(&NSString::from_str(zone));
        calendar.setTimeZone(&zone.unwrap());
        calendar
    }

    #[test]
    fn a_day_with_another_length_starts_at_midnight_too() {
        // The clocks go forward in the night to 30 March 2025, at two.
        let berlin = calendar_in("Europe/Berlin");
        let noon = 1_743_246_000_000;
        let start = 1_743_202_800_000;
        for (days, wanted) in [
            (-1, start - 24 * HOUR),
            (0, start),
            (1, start + 24 * HOUR),
            // The 30th has 23 hours.
            (2, start + 47 * HOUR),
        ] {
            assert_eq!(midnight_in(&berlin, noon, days), wanted, "{days}");
        }
    }

    /// In Sao Paulo the clocks went forward at midnight: 4 November 2018 begins at one.
    #[test]
    fn a_day_can_begin_at_one() {
        let sao_paulo = calendar_in("America/Sao_Paulo");
        let noon_before = 1_541_257_200_000;
        let one = 1_541_300_400_000;
        assert_eq!(midnight_in(&sao_paulo, noon_before, 1), one);
        assert_eq!(midnight_in(&sao_paulo, one + HOUR, 0), one);
        // The next day begins at midnight again, and that is 23 hours later.
        assert_eq!(midnight_in(&sao_paulo, one + HOUR, 1), one + 23 * HOUR);
        assert_eq!(midnight_in(&sao_paulo, noon_before, 2), one + 23 * HOUR);
    }

    #[test]
    fn a_date_names_the_day_and_not_the_time() {
        let mac = MacTime::follow(|| ());
        let today = mac.midnight(TIMES[0], 0);
        let date = mac.date(today);
        assert!(date.chars().any(char::is_numeric), "{date}");
        assert!(!date.contains(':'), "{date}");
        assert_eq!(mac.date(today + 23 * HOUR), date);
        assert_ne!(mac.date(today - 1), date);
        // A time far off does not stop the app.
        mac.date(u64::MAX);
        mac.midnight(u64::MAX, 1);
    }

    #[test]
    fn a_short_date_has_a_year_only_when_asked() {
        let mac = MacTime::follow(|| ());
        let noon = mac.midnight(TIMES[0], 0) + 12 * HOUR;
        let (short, long) = (mac.short_date(noon, false), mac.short_date(noon, true));
        assert_ne!(short, long);
        assert!(short.chars().any(char::is_numeric), "{short}");
        assert!(
            !short.contains(':') && !long.contains(':'),
            "{short}, {long}"
        );
        assert!(
            short.chars().count() < long.chars().count(),
            "{short}, {long}"
        );
        // Another day has another date, and half a year is another month.
        assert_ne!(mac.short_date(noon + 24 * HOUR, false), short);
        assert_ne!(mac.short_date(noon - 184 * 24 * HOUR, false), short);
        mac.short_date(u64::MAX, true);
    }

    #[test]
    fn a_long_date_of_the_supernote_does_not_move_with_the_time_zone() {
        let mac = MacTime::follow(|| ());
        let day = 24 * HOUR;
        // The first and the last ms of a day in UTC. No time zone but UTC has both on one day.
        let start = TIMES[0] / day * day;
        let first = mac.long_date(start, Clock::Supernote);
        assert_eq!(mac.long_date(start + day - 1, Clock::Supernote), first);
        assert_ne!(mac.long_date(start + day, Clock::Supernote), first);
        // And here the day is the one of this Mac.
        let today = mac.midnight(TIMES[0], 0);
        let here = mac.long_date(today, Clock::Mac);
        assert_eq!(mac.long_date(today + 22 * HOUR, Clock::Mac), here);
        assert_ne!(mac.long_date(today - 1, Clock::Mac), here);
        assert!(!here.contains(':'), "{here}");
        assert!(here.chars().count() >= mac.short_date(today, true).chars().count());
        mac.long_date(u64::MAX, Clock::Mac);
    }

    /// The messages are those of macOS, only nothing changed.
    #[test]
    fn a_change_of_the_mac_makes_the_formats_anew() {
        let told = Arc::new(AtomicU32::new(0));
        let count = told.clone();
        let mac = MacTime::follow(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        let kept = |mac: &MacTime| {
            let formats = mac.formats.lock().unwrap();
            formats.as_ref().map(|formats| formats.short.clone())
        };
        assert!(kept(&mac).is_none());
        let short = mac.short_date(TIMES[0], false);
        let first = kept(&mac);
        assert!(first.is_some());
        mac.clone().date(TIMES[1]);
        mac.short_date(TIMES[1], true);
        assert_eq!(kept(&mac), first, "kept from call to call");
        // SAFETY: the names are those of Foundation.
        let names = unsafe {
            [
                NSCurrentLocaleDidChangeNotification,
                NSSystemTimeZoneDidChangeNotification,
                NSSystemClockDidChangeNotification,
            ]
        };
        for name in names {
            mac.date(TIMES[0]);
            let before = told.load(Ordering::SeqCst);
            assert!(kept(&mac).is_some());
            // SAFETY: the message carries no object.
            unsafe {
                NSNotificationCenter::defaultCenter().postNotificationName_object(name, None)
            };
            assert_eq!(told.load(Ordering::SeqCst), before + 1, "{name}");
            assert!(kept(&mac).is_none(), "{name}");
        }
        assert_eq!(mac.short_date(TIMES[0], false), short);
    }

    /// The rows that come into view when a table with 10,000 files is scrolled by a page.
    ///
    /// `cargo test --release -p notedown-gui --lib local_time -- --ignored --nocapture`
    #[test]
    #[ignore = "measures"]
    fn how_long_the_words_of_a_page_take() {
        let mac = MacTime::follow(|| ());
        let now = TIMES[0];
        let words = |from: u64, rows: u64| {
            let start = std::time::Instant::now();
            for row in from..from + rows {
                let at = now - row * 7 * HOUR;
                std::hint::black_box(notedown_app_model::format::moment(at, now, &mac));
            }
            start.elapsed()
        };
        println!("the first row: {:?}", words(100, 1));
        for round in 1..4 {
            println!("46 rows: {:?}", words(round * 1_000, 46));
        }
        let start = std::time::Instant::now();
        for days in 0..1_000 {
            std::hint::black_box(mac.midnight(now, days % 3 - 1));
        }
        println!("midnight: {:?}", start.elapsed() / 1_000);
    }
}
