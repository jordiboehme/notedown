//! Sizes and the time of a change in words.

use crate::text::count;
use crate::time::{Clock, DAY, HOUR, LocalTime, MINUTE, Said};

/// A size as the Finder says it, in powers of 1000: "999 bytes", "4.2 MB", "367 MB". The number and
/// the unit stay in one line.
pub fn size(bytes: u64) -> String {
    if bytes < 1_000 {
        return count(bytes, "byte", "bytes");
    }
    let bytes = u128::from(bytes);
    let mut unit = 1_000;
    let mut names = ["KB", "MB", "GB", "TB"].into_iter().peekable();
    loop {
        let name = names.next().unwrap_or("TB");
        let tenths = (bytes * 10 + unit / 2) / unit;
        let whole = (bytes + unit / 2) / unit;
        if tenths < 100 {
            return format!("{}.{}\u{a0}{name}", tenths / 10, tenths % 10);
        }
        // 999,500 bytes are 1.0 MB and not 1000 KB.
        if whole < 1_000 || names.peek().is_none() {
            return format!("{whole}\u{a0}{name}");
        }
        unit *= 1_000;
    }
}

/// Without a year a day is one of the last 300: the same day and month never means two years.
const WITHOUT_YEAR: u64 = 300 * DAY;

/// When a file changed, by the days of the calendar: "14:02" today, "Yesterday, 16:05",
/// "3 Dec, 09:12", and with the year when it is long ago or in the future.
pub fn moment(at_ms: u64, now_ms: u64, local: &dyn LocalTime) -> Said {
    let clock = local.clock(at_ms);
    let tomorrow = local.midnight(now_ms, 1);
    let (text, until_ms) = if at_ms >= tomorrow {
        // Some clock is wrong.
        let date = local.short_date(at_ms, true);
        (format!("{date}, {clock}"), Some(local.midnight(at_ms, 0)))
    } else if at_ms >= local.midnight(now_ms, 0) {
        (clock, Some(tomorrow))
    } else if at_ms >= local.midnight(now_ms, -1) {
        (format!("Yesterday, {clock}"), Some(tomorrow))
    } else {
        let until = at_ms.saturating_add(WITHOUT_YEAR);
        let year = now_ms >= until;
        let date = local.short_date(at_ms, year);
        (format!("{date}, {clock}"), (!year).then_some(until))
    };
    Said { text, until_ms }
}

/// A time as a whole: "30 December 2026, 14:02".
pub fn in_full(ms: u64, clock: Clock, local: &dyn LocalTime) -> String {
    let time = match clock {
        Clock::Mac => local.clock(ms),
        Clock::Supernote => format!("{:02}:{:02}", ms / HOUR % 24, ms / MINUTE % 60),
    };
    format!("{}, {time}", local.long_date(ms, clock))
}
