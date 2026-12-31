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

use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::{
    Inner, NO_CACHE, NO_MD5, NOT_READ, NotRun, QUITTING, Review, Slot, WeakReview, lock, no_start,
    open_regular, printed_file, stop,
};
use unicode_normalization::UnicodeNormalization;

use crate::library::{CHANGED, Entry, LibraryEvent, Which, is_md5};
use crate::save_markdown::{behind_link, fill_atomically, safe_title, sync, sync_folder_of};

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
/// Two notes with one name in two folders: the second would take the place of the first.
pub const SAME_PLACE: &str = "Another note is being saved to this file. Try again in a moment.";
/// Every other failure of the target.
pub const NOT_WRITTEN: &str = "The file could not be written.";

/// So long Quit waits for the saves, so that none of them leaves a file where it should not be.
pub const QUIT_WAIT: Duration = Duration::from_secs(2);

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
    /// Of the bytes of the note. `None` until the server said it: until then the save has no file.
    pub(super) md5: Option<String>,
    /// Whose note it is, as [`Binding`](crate::library::Binding) has it.
    account: Option<String>,
    place: Place,
    slot: Arc<Slot>,
}

impl Save {
    pub(super) fn stop(&self, why: &'static str) {
        stop(&mut lock(&self.slot.state), why);
    }

    /// Whether it can still write to its place. A stopped one without its note cannot, because
    /// [`Saving::has_note`] refuses it. Its call to the server can take long to end.
    fn holds_place(&self) -> bool {
        self.md5.is_some() || lock(&self.slot.state).stopped.is_none()
    }
}

/// Where a PDF goes. Two are the same when they mean one file, also through a link or in upper and
/// lower case. A volume that keeps the two cases apart only lets the second save wait for nothing.
pub(super) struct Place {
    /// Never a link that leads to a file.
    pub(super) path: PathBuf,
    /// The volume and the number of the folder.
    folder: (u64, u64),
    name: String,
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        self.folder == other.folder && self.name == other.name
    }
}

impl Place {
    pub(super) fn of(target: &Path) -> Result<Self, String> {
        let path = behind_link(target);
        let folder = path.parent().ok_or_else(|| NOT_WRITTEN.to_owned())?;
        let folder = fs::metadata(folder).map_err(|e| why_not_written(&e).to_owned())?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        Ok(Self {
            folder: (folder.dev(), folder.ino()),
            name: name.nfc().collect::<String>().to_lowercase(),
            path,
        })
    }
}

/// How a save ended. Its reason is the one of the stop, whatever failed because of it: the copy only
/// knows that it broke off. A stop that comes after the file has its place changes nothing.
pub(super) fn outcome(
    saved: Result<(), String>,
    stopped: Option<&'static str>,
) -> Result<(), String> {
    match stopped {
        Some(why) if saved.is_err() => Err(why.to_owned()),
        _ => saved,
    }
}

/// Takes the save out of the table when its call ends.
pub(super) struct Saving<'a> {
    inner: &'a Inner,
    slot: Arc<Slot>,
}

impl Saving<'_> {
    /// The server said which bytes the note has, so the save has files from now on. An error when it was
    /// stopped before.
    pub(super) fn has_note(&self, md5: &str) -> Result<(), String> {
        let mut table = lock(&self.inner.table);
        if let Some(why) = lock(&self.slot.state).stopped {
            return Err(why.to_owned());
        }
        let mut saves = table.saves.iter_mut();
        if let Some(save) = saves.find(|one| Arc::ptr_eq(&one.slot, &self.slot)) {
            save.md5 = Some(md5.to_owned());
        }
        Ok(())
    }
}

impl Drop for Saving<'_> {
    fn drop(&mut self) {
        let mut table = lock(&self.inner.table);
        table
            .saves
            .retain(|one| !Arc::ptr_eq(&one.slot, &self.slot));
        self.inner.save_ended.notify_all();
    }
}

impl WeakReview {
    /// The library told something: another account ends what was done for the one before. As
    /// [`Review::close_all`] it waits for nothing.
    pub fn heard(&self, event: &LibraryEvent) {
        if let LibraryEvent::Relist { leave, binding } = event {
            if *leave {
                self.close_all();
            }
            // Also without `leave`: after a binding that failed the library does not know that the
            // account is another one.
            self.bound_for(binding.account.as_deref());
        }
    }

    /// The library bound for `account`: the saves of another one end. It waits for nothing and never
    /// calls the library, as [`Review::close_all`].
    pub(super) fn bound_for(&self, account: Option<&str>) {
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
        let look = || self.inner.library.within(of).entry(which);
        self.save_pdf_of(limit, of, look, target)
    }

    /// `look` asks the server for the note.
    pub(super) fn save_pdf_of(
        &self,
        limit: Duration,
        of: u64,
        look: impl FnOnce() -> Result<Entry, String>,
        target: &Path,
    ) -> Result<(), String> {
        let inner = &self.inner;
        let binding = inner.library.binding();
        let place = Place::of(target)?;
        let target = place.path.clone();
        // Before the server is asked: another save to this place must not end meanwhile unseen.
        let saving = inner.begin_save(binding.account.clone(), place)?;
        // Another account that came before the save was in the table did not end it.
        if binding.generation != of || inner.library.binding().account != binding.account {
            return Err(CHANGED.to_owned());
        }
        let saved = look().and_then(|entry| {
            // Checked before it is part of any path.
            let md5 = entry.md5.clone().filter(|md5| is_md5(md5));
            let md5 = md5.ok_or_else(|| NO_MD5.to_owned())?;
            saving.has_note(&md5)?;
            let saved = inner.save_pdf(of, &entry, &md5, &saving.slot, limit, &target);
            // While the save is still in the table, so its own note stays.
            inner.trim();
            saved
        });
        let stopped = lock(&saving.slot.state).stopped;
        outcome(saved, stopped)
    }

    /// A save that never ends, for the tests of Quit.
    #[cfg(test)]
    pub(crate) fn hang_a_save(&self, target: &Path) {
        let place = Place::of(target).unwrap();
        let saving = self.inner.begin_save(None, place).unwrap();
        saving.has_note("a hanging one").unwrap();
        std::mem::forget(saving);
    }

    /// How many saves run or wait.
    #[cfg(test)]
    pub(super) fn saves(&self) -> usize {
        lock(&self.inner.table).saves.len()
    }
}

impl Inner {
    pub(super) fn begin_save(
        &self,
        account: Option<String>,
        place: Place,
    ) -> Result<Saving<'_>, String> {
        let slot = Arc::new(Slot::default());
        let mut table = lock(&self.table);
        if table.quitting {
            return Err(QUITTING.to_owned());
        }
        let is_taken = |one: &Save| one.place == place && one.holds_place();
        if table.saves.iter().any(is_taken) {
            return Err(SAME_PLACE.to_owned());
        }
        table.saves.push(Save {
            md5: None,
            account,
            place,
            slot: slot.clone(),
        });
        Ok(Saving { inner: self, slot })
    }

    fn save_pdf(
        &self,
        of: u64,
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
        // A new binding ends the download, and its text is about a list.
        let is_new = || self.library.binding().generation != of;
        let note = self
            .note_file(entry, md5, slot)
            .map_err(|why| if is_new() { CHANGED.to_owned() } else { why })?;
        // The program says more, with the paths of the cache in it.
        let pages = self
            .known_pages(md5)
            .map_or_else(|| self.count_pages(&note, md5.to_owned(), slot), Ok);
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
        let made = printed_file(&tmp, &lines).filter(|file| open_pdf(file).is_ok());
        let made = made.ok_or_else(|| NO_PDF.to_owned())?;
        put(&made, target, slot, |from, to| fs::rename(from, to))
            .map_err(|e| why_not_written(&e).to_owned())
    }
}

/// Puts the PDF at `target`, whole or not at all. On the volume of the cache it moves there at once, so
/// nothing of it is ever beside the target. To another volume it is copied.
pub(super) fn put(
    made: &Path,
    target: &Path,
    slot: &Slot,
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut from = open_pdf(made)?;
    sync(&from)?;
    look(slot)?;
    match rename(made, target) {
        Err(why) if why.kind() == io::ErrorKind::CrossesDevices => {}
        Ok(()) => {
            sync_folder_of(target);
            return Ok(());
        }
        failed => return failed,
    }
    fill_atomically(target, 0o666, |file| copy(&mut from, file, slot))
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

/// An error when `slot` was stopped. Nobody sees its text, see [`outcome`].
fn look(slot: &Slot) -> io::Result<()> {
    match lock(&slot.state).stopped {
        Some(_) => Err(io::Error::other("stopped")),
        None => Ok(()),
    }
}

/// Copies in pieces, so that a long PDF is never in memory as a whole and a stop comes in between.
pub(super) fn copy(from: &mut File, to: &mut File, slot: &Slot) -> io::Result<()> {
    loop {
        look(slot)?;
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
