//! What "Info" shows of a file, a folder or a note, where the lists of the window do not have it.
//!
//! When a note was made stands only in its `FILE_ID`: "F", the date and the time with 14 digits, and
//! more. The store of the pipeline on this Mac has it as the key of the note. A copy has the
//! `FILE_ID` of its original, so the pipeline keeps it by its path, and the server's record of it says
//! the id. Nothing here loads the note itself.

use serde::Deserialize;

use crate::import_job::rfc3339_ms;
use crate::library::Library;
use crate::notes::Notes;

/// The first year that a Supernote can have made a note in.
const FIRST_YEAR: u32 = 2015;
/// The clock of the Supernote can be ahead of this one by its time zone, but not by more.
const DAY_MS: u64 = 86_400_000;

/// What is asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Wanted<'a> {
    /// Where it is on the server.
    pub path: &'a str,
    /// The size and the time of the last change, which only the server knows.
    pub entry: bool,
    /// Where the store has the note. `None` for what is no note, and for one that it does not have.
    pub stored: Option<&'a str>,
}

/// What was found. What is not known is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub size: Option<u64>,
    pub changed_ms: Option<u64>,
    pub pages: Option<usize>,
    pub file_id: Option<String>,
}

/// The part of the server's record that is read here. A server before it leaves the id out.
#[derive(Deserialize)]
struct Answer {
    record: Record,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(default)]
    note_id: Option<String>,
}

/// Blocking: it can wait for the server.
pub fn read(library: &Library, notes: &Notes, wanted: Wanted<'_>) -> Info {
    let entry = wanted.entry.then(|| library.entry_at(wanted.path).ok());
    let entry = entry.flatten();
    let note = wanted.stored.and_then(|path| notes.live_at(path));
    Info {
        size: entry.as_ref().and_then(|entry| entry.size),
        changed_ms: entry.and_then(|entry| u64::try_from(entry.mtime_ms).ok()),
        pages: note.as_ref().map(|note| note.pages),
        file_id: note.and_then(|note| file_id(library, note.key)),
    }
}

/// The `FILE_ID` of the note that the store keeps as `key`.
fn file_id(library: &Library, key: String) -> Option<String> {
    if !is_of_path(&key) {
        return Some(key);
    }
    let answer: Answer = library.get(&format!("/records/{key}")).ok()?;
    answer.record.note_id
}

/// Whether a note is kept by its path, because its `FILE_ID` is the one of another note or none.
pub fn is_of_path(key: &str) -> bool {
    key.starts_with("path:")
}

/// What the clock of the Supernote showed when it made the note, in ms as if that clock was in UTC.
/// `None` when the id has no date that can be true at `now_ms`.
pub fn created_ms(file_id: &str, now_ms: u64) -> Option<u64> {
    let digits = file_id.strip_prefix('F')?.get(..14)?;
    if !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    let part = |from: usize, to: usize| digits[from..to].parse::<u32>().ok();
    let (year, month, day) = (part(0, 4)?, part(4, 6)?, part(6, 8)?);
    if year < FIRST_YEAR || day > days_in(year, month) || part(12, 14)? > 59 {
        return None;
    }
    let (date, time) = digits.split_at(8);
    let at = rfc3339_ms(&format!(
        "{}-{}-{}T{}:{}:{}Z",
        &date[..4],
        &date[4..6],
        &date[6..],
        &time[..2],
        &time[2..4],
        &time[4..],
    ))?;
    (at <= now_ms.saturating_add(DAY_MS)).then_some(at)
}

fn days_in(year: u32, month: u32) -> u32 {
    let is_long = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    match month {
        2 if is_long => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod tests;
