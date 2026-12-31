//! Times in words, each with the moment at which the words change. A window sleeps until then.

/// Which clock showed a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    /// The one of this Mac.
    Mac,
    /// The one of the Supernote. Nobody knows its time zone, so the time is said as it was shown: it is
    /// given as if that clock was in UTC.
    Supernote,
}

/// What macOS knows about the time zone and the region of the user. All times are in ms since 1970.
pub trait LocalTime {
    /// A 24 hour clock: "14:02".
    fn clock(&self, ms: u64) -> String;
    /// The date in the short form of the user's region.
    fn date(&self, ms: u64) -> String;
    /// The day and the month in a short form, "3 Dec", with the year when `year` is set.
    fn short_date(&self, ms: u64, year: bool) -> String;
    /// The date with the whole name of the month: "30 December 2026".
    fn long_date(&self, ms: u64, clock: Clock) -> String;
    /// The start of the day that is `days` after the day of `ms`; before it with a minus.
    fn midnight(&self, ms: u64, days: i32) -> u64;
}

/// Words that hold until a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    /// The first ms at which the words are others. `None` when they stay.
    pub until_ms: Option<u64>,
}

pub(crate) const MINUTE: u64 = 60_000;
pub(crate) const HOUR: u64 = 60 * MINUTE;
pub(crate) const DAY: u64 = 24 * HOUR;

/// Two clocks that do not agree are no more apart than this.
const CLOCKS: u64 = 5 * MINUTE;

/// When something was, seen from `now_ms`: "just now", "4 min ago", "2 h ago", "yesterday",
/// "3 days ago", then the date. Yesterday counts hours, not days of the calendar. What is far in the
/// future has its date: some clock is wrong.
pub fn ago(at_ms: u64, now_ms: u64, local: &dyn LocalTime) -> Said {
    if at_ms > now_ms.saturating_add(CLOCKS) {
        return Said {
            text: local.date(at_ms),
            until_ms: Some(at_ms - CLOCKS),
        };
    }
    let ago = now_ms.saturating_sub(at_ms);
    let days = ago / DAY;
    let (text, holds) = if ago < MINUTE {
        ("just now".to_owned(), MINUTE)
    } else if ago < HOUR {
        let n = ago / MINUTE;
        (format!("{n}\u{a0}min ago"), (n + 1) * MINUTE)
    } else if ago < DAY {
        let n = ago / HOUR;
        (format!("{n}\u{a0}h ago"), (n + 1) * HOUR)
    } else if days == 1 {
        ("yesterday".to_owned(), 2 * DAY)
    } else if days < 7 {
        (format!("{days}\u{a0}days ago"), (days + 1) * DAY)
    } else {
        return Said {
            text: local.date(at_ms),
            until_ms: None,
        };
    };
    Said {
        text,
        until_ms: Some(at_ms.saturating_add(holds)),
    }
}

/// What [`ago`] says where it stands alone, and not in a sentence: "Just now".
pub fn alone(said: &str) -> String {
    let mut letters = said.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// When a note got its text: "14:02" today, then "Yesterday", then the date. These are days of the
/// calendar.
pub fn day(at_ms: u64, now_ms: u64, local: &dyn LocalTime) -> Said {
    let tomorrow = local.midnight(now_ms, 1);
    let (text, until_ms) = if at_ms >= tomorrow {
        // The clock of the Mac or of the file is wrong.
        (local.date(at_ms), Some(local.midnight(at_ms, 0)))
    } else if at_ms >= local.midnight(now_ms, 0) {
        (local.clock(at_ms), Some(tomorrow))
    } else if at_ms >= local.midnight(now_ms, -1) {
        ("Yesterday".to_owned(), Some(tomorrow))
    } else {
        (local.date(at_ms), None)
    };
    Said { text, until_ms }
}

/// Says times and keeps the first moment at which one of them changes.
pub(crate) struct Times<'a> {
    now_ms: u64,
    local: &'a dyn LocalTime,
    next_ms: Option<u64>,
}

impl<'a> Times<'a> {
    pub fn new(now_ms: u64, local: &'a dyn LocalTime) -> Self {
        Self {
            now_ms,
            local,
            next_ms: None,
        }
    }

    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// The first moment at which something that was said is not right any more.
    pub fn next_ms(&self) -> Option<u64> {
        self.next_ms
    }

    /// Something that was said holds only until `at_ms`.
    pub fn ends_at(&mut self, at_ms: u64) {
        self.next_ms = self.next_ms.into_iter().chain([at_ms]).min();
    }

    fn say(&mut self, said: Said) -> String {
        if let Some(until_ms) = said.until_ms {
            self.ends_at(until_ms);
        }
        said.text
    }

    pub fn ago(&mut self, at_ms: u64) -> String {
        self.say(ago(at_ms, self.now_ms, self.local))
    }

    pub fn day(&mut self, at_ms: u64) -> String {
        self.say(day(at_ms, self.now_ms, self.local))
    }
}
