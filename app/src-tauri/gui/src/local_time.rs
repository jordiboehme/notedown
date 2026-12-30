//! Dates and days as macOS knows them: the time zone, the calendar and the region of the user.

use notedown_app_core::pause::local_clock;
use notedown_app_model::time::LocalTime;
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{
    NSCalendar, NSCalendarOptions, NSCalendarUnit, NSDate, NSDateFormatter, NSDateFormatterStyle,
    ns_string,
};

/// The time of this Mac. It follows the settings of macOS while the app runs, and any thread can ask.
#[derive(Clone, Copy, Debug)]
pub struct MacTime;

impl LocalTime for MacTime {
    fn clock(&self, ms: u64) -> String {
        local_clock(ms)
    }

    fn date(&self, ms: u64) -> String {
        autoreleasepool(|_| {
            NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(
                &date_of(ms),
                NSDateFormatterStyle::ShortStyle,
                NSDateFormatterStyle::NoStyle,
            )
            .to_string()
        })
    }

    fn short_date(&self, ms: u64, year: bool) -> String {
        autoreleasepool(|_| {
            let formatter = NSDateFormatter::new();
            // The parts that show. macOS puts them in the order of the region: "3 Dec" or "Dec 3".
            let parts = if year {
                ns_string!("dMMMy")
            } else {
                ns_string!("dMMM")
            };
            formatter.setLocalizedDateFormatFromTemplate(parts);
            formatter.stringFromDate(&date_of(ms)).to_string()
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
    use objc2_foundation::{NSCalendarIdentifierGregorian, NSString, NSTimeZone};

    use super::*;

    const HOUR: u64 = 3_600_000;
    /// 16 November 2025, 13:33:20 UTC, and half a year before it: summer and winter time.
    const TIMES: [u64; 2] = [1_763_300_000_000, 1_747_500_000_000];

    #[test]
    fn a_day_starts_at_midnight() {
        for now in TIMES {
            let today = MacTime.midnight(now, 0);
            assert!(today <= now && now - today < 25 * HOUR);
            for days in [-1, 0, 1, 40] {
                let start = MacTime.midnight(now, days);
                assert_eq!(MacTime.clock(start), "00:00", "{days}");
                // An hour more or less when the clocks change.
                let far = i128::from(start) - i128::from(today);
                let day = i128::from(24 * HOUR) * i128::from(days);
                assert!((far - day).abs() <= i128::from(HOUR), "{days}");
            }
            assert_eq!(MacTime.midnight(today, 0), today);
            assert_eq!(MacTime.midnight(today - 1, 1), today);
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
        let today = MacTime.midnight(TIMES[0], 0);
        let date = MacTime.date(today);
        assert!(date.chars().any(char::is_numeric), "{date}");
        assert!(!date.contains(':'), "{date}");
        assert_eq!(MacTime.date(today + 23 * HOUR), date);
        assert_ne!(MacTime.date(today - 1), date);
        // A time far off does not stop the app.
        MacTime.date(u64::MAX);
        MacTime.midnight(u64::MAX, 1);
    }

    #[test]
    fn a_short_date_has_a_year_only_when_asked() {
        let noon = MacTime.midnight(TIMES[0], 0) + 12 * HOUR;
        let (short, long) = (
            MacTime.short_date(noon, false),
            MacTime.short_date(noon, true),
        );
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
        assert_ne!(MacTime.short_date(noon + 24 * HOUR, false), short);
        assert_ne!(MacTime.short_date(noon - 184 * 24 * HOUR, false), short);
        MacTime.short_date(u64::MAX, true);
    }
}
