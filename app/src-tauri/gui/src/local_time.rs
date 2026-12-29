//! Dates and days as macOS knows them: the time zone, the calendar and the region of the user.

use notedown_app_core::pause::local_clock;
use notedown_app_model::time::LocalTime;
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{
    NSCalendar, NSCalendarOptions, NSCalendarUnit, NSDate, NSDateFormatter, NSDateFormatterStyle,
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

    fn midnight(&self, ms: u64, days: i32) -> u64 {
        autoreleasepool(|_| {
            let calendar = NSCalendar::currentCalendar();
            let today = calendar.startOfDayForDate(&date_of(ms));
            let there = calendar.dateByAddingUnit_value_toDate_options(
                NSCalendarUnit::Day,
                days as isize,
                &today,
                NSCalendarOptions::empty(),
            );
            // On a day whose clock changes at midnight, the day starts at one.
            let start = calendar.startOfDayForDate(&there.unwrap_or(today));
            (start.timeIntervalSince1970() * SECOND).max(0.0) as u64
        })
    }
}

/// A second in ms.
const SECOND: f64 = 1000.0;

fn date_of(ms: u64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(ms as f64 / SECOND)
}

#[cfg(test)]
mod tests {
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
}
