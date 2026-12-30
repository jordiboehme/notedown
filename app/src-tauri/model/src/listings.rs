//! The folders that the window shows, as the core listed them.
//!
//! The core puts pages and changes together. Each answer and each event carries the whole folder as
//! far as it is loaded, the cursor of its next page and a revision that only grows. So this never
//! joins anything: it takes the newest and drops the rest.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use notedown_app_core::actions::ShownListing;
use notedown_app_core::library::{Entry, FolderState, Key, LibraryError, Listed};

use crate::NameOrder;
use crate::command::{Command, ListAsk, Run};
use crate::text::{ERROR, one_line};

/// A listed folder with the places of its names. Make it on a worker: the places take time.
#[derive(Clone, Debug)]
pub struct FolderRead {
    folder: FolderState,
    next: Option<String>,
    revision: u64,
    /// By the index of the entry. Empty while the folder is not complete, because nobody sorts it
    /// then.
    places: Vec<u32>,
}

impl FolderRead {
    pub fn new(listed: Listed, order: NameOrder<'_>) -> Self {
        let Listed {
            mut folder,
            next,
            revision,
        } = listed;
        folder.error = folder.error.map(|error| one_line(&error, ERROR));
        let places = if folder.complete {
            let names: Vec<_> = folder.entries.iter().map(|e| e.name.as_str()).collect();
            order(&names)
        } else {
            Vec::new()
        };
        Self {
            folder,
            next,
            revision,
            places,
        }
    }

    pub fn folder(&self) -> &FolderState {
        &self.folder
    }

    /// All texts that can show, for the fonts.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.folder.entries.iter().map(|entry| entry.name.as_str())
    }

    pub(crate) fn entry(&self, index: u32) -> Option<&Entry> {
        self.folder.entries.get(index as usize)
    }

    /// The place of an entry among the names. All are the same when the order gave too few.
    pub(crate) fn place(&self, index: u32) -> u32 {
        self.places.get(index as usize).copied().unwrap_or(0)
    }
}

/// One listing that is shown.
#[derive(Clone, Debug, Default)]
struct Slot {
    read: Option<Arc<FolderRead>>,
    run: Option<Run>,
    /// Why the last call failed.
    failed: Option<String>,
    /// The error that came with the folder. The core tells a page that failed twice: with an event
    /// and with the answer.
    core_error: Option<String>,
    /// The first page is asked for although a folder is there.
    again: bool,
    /// The library bound again while a call ran. A new binding comes, so nothing asks until then.
    crossed: bool,
}

impl Slot {
    /// Takes `read` unless a newer one is there.
    fn take(&mut self, read: FolderRead) -> bool {
        let kept = self.read.as_ref();
        if kept.is_some_and(|kept| read.revision < kept.revision) {
            return false;
        }
        // An answer with an error can overtake the event that says that its page loads. That one
        // has nothing new.
        let is_same = |kept: &Arc<FolderRead>| {
            read.next.is_some()
                && read.next == kept.next
                && read.folder.entries == kept.folder.entries
        };
        if self.failed.is_some() && !kept.is_some_and(is_same) {
            self.failed = None;
        }
        self.core_error.clone_from(&read.folder.error);
        self.again = false;
        self.read = Some(Arc::new(read));
        true
    }

    fn error(&self) -> Option<&str> {
        self.failed.as_deref().or(self.core_error.as_deref())
    }

    /// Forgets the errors, so that the page is asked for again. A whole folder that the core could
    /// not list anew is left to it, because it tries by itself, unless someone clicked.
    fn try_again(&mut self, clicked: bool) -> bool {
        let read = self.read.as_ref();
        let has_more = read.is_some_and(|read| read.next.is_some());
        let is_whole = read.is_some_and(|read| read.folder.complete);
        let had_failed = self.failed.take().is_some();
        let had_error = (clicked || !is_whole) && self.core_error.take().is_some();
        if had_failed || had_error {
            self.again = !has_more;
        }
        had_failed || had_error
    }
}

/// The listings of the shown folders. The tree and the list have their own of the same path: a
/// [`Key`] says which.
#[derive(Clone, Debug, Default)]
pub struct Listings {
    slots: BTreeMap<Key, Slot>,
    /// What the core heard last, `None` when it has to hear it again.
    told: Option<(BTreeSet<Key>, bool)>,
}

impl Listings {
    /// Shows these listings and maybe the bin, and forgets all others with their calls, because the
    /// core forgets them too. The command tells the core; `None` when it knows already.
    pub fn show(&mut self, keys: BTreeSet<Key>, bin: bool) -> Option<Command> {
        let now = (keys, bin);
        if self.told.as_ref() == Some(&now) {
            return None;
        }
        let keys = &now.0;
        self.slots.retain(|key, _| keys.contains(key));
        for key in keys {
            self.slots.entry(key.clone()).or_default();
        }
        let mut listings: Vec<_> = keys
            .iter()
            .map(|key| ShownListing {
                path: key.path.clone(),
                folders_only: key.folders_only,
            })
            .collect();
        // The listing of the tree first.
        listings.sort_by(|a, b| (&a.path, !a.folders_only).cmp(&(&b.path, !b.folders_only)));
        self.told = Some(now);
        Some(Command::Shown { listings, bin })
    }

    /// The library bound anew: nothing of before counts. Call [`Listings::show`] after it.
    pub fn relist(&mut self) {
        *self = Self::default();
    }

    /// Asks for the first page. `None` while a call runs and for a folder that is not shown.
    pub fn list(&mut self, key: &Key) -> Option<Command> {
        self.ask(key, |_| Some(None))
    }

    /// Asks for the next page. `None` also when there is none.
    pub fn next(&mut self, key: &Key) -> Option<Command> {
        self.ask(key, |slot| {
            Some(slot.read.as_ref()?.next.clone()).filter(Option::is_some)
        })
    }

    fn ask(&mut self, key: &Key, at: impl Fn(&Slot) -> Option<Option<String>>) -> Option<Command> {
        let slot = self.slots.get_mut(key)?;
        if slot.run.is_some() || slot.crossed {
            return None;
        }
        let cursor = at(slot)?;
        let run = Run::next();
        slot.run = Some(run);
        slot.failed = None;
        slot.core_error = None;
        slot.again = false;
        Some(Command::List(ListAsk {
            key: key.clone(),
            cursor,
            run,
        }))
    }

    /// The answer of the core. True when the folder or its error changed.
    pub fn listed(&mut self, ask: ListAsk, answer: Result<FolderRead, LibraryError>) -> bool {
        let Some(slot) = self.slots.get_mut(&ask.key) else {
            return false;
        };
        if slot.run != Some(ask.run) {
            return false;
        }
        slot.run = None;
        match answer {
            Ok(read) => slot.take(read),
            Err(LibraryError::Changed) => {
                slot.crossed = true;
                false
            }
            Err(error) => {
                slot.failed = Some(one_line(&error.to_string(), ERROR));
                true
            }
        }
    }

    /// An event of the core with a folder. True when the folder changed.
    pub fn changed(&mut self, folders_only: bool, read: FolderRead) -> bool {
        let key = Key::new(&read.folder.path, folders_only);
        self.slots.get_mut(&key).is_some_and(|slot| slot.take(read))
    }

    pub fn folder(&self, key: &Key) -> Option<&Arc<FolderRead>> {
        self.slots.get(key)?.read.as_ref()
    }

    pub fn is_busy(&self, key: &Key) -> bool {
        self.slots.get(key).is_some_and(|slot| slot.run.is_some())
    }

    /// Whether the first page must be asked for: nothing is known of the folder, not even why it
    /// cannot be listed, or it is tried again.
    pub fn is_missing(&self, key: &Key) -> bool {
        let slot = self.slots.get(key);
        slot.is_none_or(|slot| slot.again || (slot.read.is_none() && slot.error().is_none()))
    }

    /// Whether the core said that there is no such folder: a listing without a next page that is
    /// not complete either.
    pub fn is_gone(&self, key: &Key) -> bool {
        self.folder(key)
            .is_some_and(|read| read.next.is_none() && !read.folder.complete)
    }

    pub fn has_more(&self, key: &Key) -> bool {
        self.folder(key).is_some_and(|read| read.next.is_some())
    }

    /// Why the last call for the folder failed, in one line. Its rows stay.
    pub fn error(&self, key: &Key) -> Option<&str> {
        self.slots.get(key)?.error()
    }

    /// After a click: forgets that this folder failed, so that it is asked for again.
    pub fn try_again(&mut self, key: &Key) -> bool {
        let slot = self.slots.get_mut(key);
        slot.is_some_and(|slot| slot.try_again(true))
    }

    /// The same for all folders when the server or the window is back. True when there was one.
    pub fn try_failed_again(&mut self) -> bool {
        let tried = self.slots.values_mut().map(|slot| slot.try_again(false));
        tried.fold(false, |any, one| any | one)
    }
}
