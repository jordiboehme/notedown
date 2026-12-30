//! Save as PDF: the pages of a note as pictures in one PDF, in a file the user picks.
//!
//! The bytes of the note come as they do for the picture of a page (step 1 of [`review`](super)).
//! `notedown render <note> --pdf --allow-unknown-version --out <dir>` then makes the PDF in a temp
//! folder of the cache, without the template of a page, as the pictures are. It takes no place of a
//! picture: the pages of an open note are drawn while a long PDF is made. Of PDFs one is made at a
//! time.
//!
//! A save belongs to an account and not to the review of its note: it goes on when the note or the
//! window closes, and ends when another account comes or at Quit.

use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use super::{
    Inner, NO_CACHE, NO_MD5, NOT_READ, NotRun, QUITTING, Review, Slot, WeakReview, lock, no_start,
    open_regular, printed_file, stop,
};
use crate::library::{CHANGED, Entry, Which, is_md5};
use crate::save_markdown::{fill_atomically, safe_title};

/// The text of the entry in the menus.
pub const MENU_TEXT: &str = "Save as PDF...";
/// How long one PDF may take before it is killed. A note of 200 pages takes well below a minute.
pub const PDF_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// A note without a page.
pub const NO_PAGES: &str = "This note has no pages.";
/// The program made no PDF.
pub const NO_PDF: &str = "The PDF could not be made.";
/// The program did not end in time.
pub const PDF_TOO_LONG: &str = "The PDF took too long to make.";
/// The disk of the target or of the cache is full.
pub const NO_SPACE: &str = "There is not enough free space.";
/// The user may not write there.
pub const NOT_ALLOWED: &str = "Notedown is not allowed to write there.";
/// The folder went away after it was picked.
pub const NO_TARGET: &str = "The folder is not there anymore.";
/// Every other failure of the target.
pub const NOT_WRITTEN: &str = "The file could not be written.";

/// The first bytes of every PDF.
const PDF_SIGNATURE: [u8; 5] = *b"%PDF-";
/// How the program ends its error when the disk of the cache has no room (`ENOSPC`).
const DISK_IS_FULL: &str = "(os error 28)";
/// How much of a PDF is copied between two looks at a stop.
const PIECE: u64 = 1 << 20;

/// The file name that the dialog proposes for a note titled `title`.
pub fn file_name(title: &str) -> String {
    format!("{}.pdf", safe_title(title))
}

/// One save that runs or waits.
pub(super) struct Save {
    /// Of the bytes of the note.
    pub(super) md5: String,
    /// Whose note it is, as [`Binding`](crate::library::Binding) has it.
    account: Option<String>,
    slot: Arc<Slot>,
}

impl Save {
    pub(super) fn stop(&self, why: &'static str) {
        stop(&mut lock(&self.slot.state), why);
    }
}

/// Takes the save out of the table when its call ends.
struct Saving<'a> {
    inner: &'a Inner,
    slot: Arc<Slot>,
}

impl Drop for Saving<'_> {
    fn drop(&mut self) {
        let mut table = lock(&self.inner.table);
        table
            .saves
            .retain(|one| !Arc::ptr_eq(&one.slot, &self.slot));
    }
}

impl WeakReview {
    /// The library bound for `account`: the saves of another one end. It waits for nothing and never
    /// calls the library, as [`Review::close_all`].
    pub fn bound_for(&self, account: Option<&str>) {
        let Some(inner) = self.0.upgrade() else {
            return;
        };
        let table = lock(&inner.table);
        let others = table
            .saves
            .iter()
            .filter(|one| one.account.as_deref() != account);
        others.for_each(|one| one.stop(CHANGED));
    }
}

impl Review {
    /// Saves the note `which` as a PDF at `target`, in the binding `of` of the library: in another
    /// one nothing is done. Blocking: it asks the server, may download the note and waits for the
    /// PDF.
    ///
    /// The PDF is at `target` as a whole or not at all, and what was there before stays when it
    /// fails. The error is a reason in simple words, without the name of the note.
    pub fn save_pdf(&self, of: u64, which: &Which, target: &Path) -> Result<(), String> {
        self.save_pdf_within(PDF_TIMEOUT, of, which, target)
    }

    pub(super) fn save_pdf_within(
        &self,
        limit: Duration,
        of: u64,
        which: &Which,
        target: &Path,
    ) -> Result<(), String> {
        let inner = &self.inner;
        if lock(&inner.table).quitting {
            return Err(QUITTING.to_owned());
        }
        let binding = inner.library.binding();
        let entry = inner.library.within(of).entry(which)?;
        // Checked before it is part of any path.
        let md5 = entry.md5.clone().filter(|md5| is_md5(md5));
        let md5 = md5.ok_or_else(|| NO_MD5.to_owned())?;
        let saving = inner.begin_save(&md5, binding.account.clone())?;
        // Another account that came before the save was in the table did not end it.
        if binding.generation != of || inner.library.binding().account != binding.account {
            return Err(CHANGED.to_owned());
        }
        let saved = inner.save_pdf(&entry, &md5, &saving.slot, limit, target);
        // While the save is still in the table, so its own note stays.
        inner.trim();
        // The reason of the stop, whatever failed because of it.
        let stopped = lock(&saving.slot.state).stopped;
        match stopped {
            Some(why) if saved.is_err() => Err(why.to_owned()),
            _ => saved,
        }
    }

    /// How many saves run or wait.
    #[cfg(test)]
    pub(super) fn saves(&self) -> usize {
        lock(&self.inner.table).saves.len()
    }
}

impl Inner {
    fn begin_save(&self, md5: &str, account: Option<String>) -> Result<Saving<'_>, String> {
        let slot = Arc::new(Slot::default());
        let mut table = lock(&self.table);
        if table.quitting {
            return Err(QUITTING.to_owned());
        }
        table.saves.push(Save {
            md5: md5.to_owned(),
            account,
            slot: slot.clone(),
        });
        Ok(Saving { inner: self, slot })
    }

    fn save_pdf(
        &self,
        entry: &Entry,
        md5: &str,
        slot: &Arc<Slot>,
        limit: Duration,
        target: &Path,
    ) -> Result<(), String> {
        if !self.cache.is_absolute() {
            return Err(NO_CACHE.to_owned());
        }
        self.sweep_once();
        let note = self.note_file(entry, md5, slot)?;
        // The program says more, with the paths of the cache in it.
        let pages = self.count_pages(&note, md5.to_owned(), slot);
        if pages.map_err(|_| NOT_READ.to_owned())?.is_empty() {
            return Err(NO_PAGES.to_owned());
        }
        let (tmp, _tmp) = self.temp_folder(md5)?;
        let args = [
            "render",
            &note.display().to_string(),
            "--pdf",
            "--allow-unknown-version",
            "--out",
            &tmp.display().to_string(),
        ]
        .map(str::to_owned);
        let lines = {
            let _turn = lock(&self.pdf_turn);
            self.run_program(&args, slot, limit)
        };
        let lines = lines.map_err(|why| match why {
            NotRun::Stopped(why) => why.to_owned(),
            NotRun::NoStart(e) => no_start(&e),
            NotRun::Late => PDF_TOO_LONG.to_owned(),
            NotRun::Failed(said) if said.contains(DISK_IS_FULL) => NO_SPACE.to_owned(),
            NotRun::Failed(_) | NotRun::Lost => NO_PDF.to_owned(),
        })?;
        let made = printed_file(&tmp, &lines).and_then(|file| open_pdf(&file).ok());
        let mut made = made.ok_or_else(|| NO_PDF.to_owned())?;
        fill_atomically(target, 0o666, |file| copy(&mut made, file, slot))
            .map_err(|e| why_not_written(&e).to_owned())
    }
}

/// The file when it is a PDF, at its start.
pub(super) fn open_pdf(path: &Path) -> io::Result<File> {
    let mut file = open_regular(path)?;
    let mut start = [0; PDF_SIGNATURE.len()];
    file.read_exact(&mut start)?;
    if start != PDF_SIGNATURE {
        return Err(io::Error::other("not a PDF"));
    }
    file.rewind()?;
    Ok(file)
}

/// Copies in pieces, so that a long PDF is never in memory as a whole and a stop comes in between.
pub(super) fn copy(from: &mut File, to: &mut File, slot: &Slot) -> io::Result<()> {
    loop {
        if lock(&slot.state).stopped.is_some() {
            return Err(io::Error::other("stopped"));
        }
        if io::copy(&mut from.by_ref().take(PIECE), to)? == 0 {
            return Ok(());
        }
    }
}

/// Why the target did not take the file, in simple words.
pub(super) fn why_not_written(why: &io::Error) -> &'static str {
    match why.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => NO_SPACE,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => NOT_ALLOWED,
        io::ErrorKind::NotFound => NO_TARGET,
        _ => NOT_WRITTEN,
    }
}
