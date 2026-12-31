//! The library as a window knows it: in one binding (see [`Binding`](super::Binding)).
//!
//! What the user picks in a window is of the account that the window shows. The library can bind
//! again at any moment, and the same number or path is another file then. So a window gives the
//! number of the binding back with each call, and [`Within`] makes the call there or not at all.
//! The number is compared and the session taken in one step, and each call has one session: no
//! request of it reaches a later binding.

use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use super::{
    Entry, EntryKind, Job, Library, LibraryError, RecycleItem, RecyclePage, Session, UploadAsk,
    cache, downloads,
};
use crate::rest::RestError;

/// The answer to a call for a binding that is over.
pub const CHANGED: &str = "The library changed. Try again.";
/// See [`super::Inner::look_limit`].
pub(super) const LOOK_LIMIT: Duration = Duration::from_secs(2);

/// A file or a folder that something is done with.
#[derive(Clone, PartialEq, Eq)]
pub enum Which {
    Id(u64),
    /// Without an id: what is at `path`, when it is of this kind.
    At {
        path: String,
        kind: EntryKind,
    },
    /// What [`Within::look_up`] found at `path`. It counts only as long as it is there.
    Found {
        id: u64,
        path: String,
        kind: EntryKind,
    },
}

/// Without the path.
impl fmt::Debug for Which {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Id(_) => "Id(..)",
            Self::At { .. } => "At(..)",
            Self::Found { .. } => "Found(..)",
        })
    }
}

/// The library in the binding `generation`, from [`Library::within`]. All of it blocks: run it off
/// the main thread.
///
/// A change for a binding that is over is answered as cancelled, with the text [`CHANGED`] and
/// without an event.
pub struct Within<'a> {
    library: &'a Library,
    generation: u64,
}

impl Within<'_> {
    /// As [`Library::new_folder`].
    pub fn new_folder(&self, parent: &str, name: &str) -> Job {
        let of = Some(self.generation);
        self.library.new_folder_in(of, parent, name)
    }

    /// As [`Library::rename`].
    pub fn rename(&self, which: &Which, name: &str) -> Job {
        self.library.rename_in(Some(self.generation), which, name)
    }

    /// As [`Library::move_to`].
    pub fn move_to(&self, which: &Which, to_folder: &str) -> Job {
        let of = Some(self.generation);
        self.library.move_in(of, which, to_folder)
    }

    /// As [`Library::delete`]. The result of the job is the path that was deleted, and the [`Look`]
    /// finds it in the bin.
    pub fn delete(&self, which: &Which) -> (Job, Option<Look>) {
        self.library.delete_in(self.generation, which)
    }

    /// As [`Library::restore`]. When the binding is over, a restore that asks goes on asking.
    pub fn restore(&self, key: &str, path: Option<&str>) -> Job {
        self.library.restore_in(Some(self.generation), key, path)
    }

    /// As [`Library::empty_bin`].
    pub fn empty_bin(&self) -> Job {
        self.library.empty_bin_in(Some(self.generation))
    }

    /// As [`Library::recycle`].
    pub fn recycle(&self, cursor: Option<&str>) -> Result<RecyclePage, LibraryError> {
        self.library.recycle_with(&self.session()?, cursor)
    }

    /// The id of what is at `path`. `None` when nothing of this kind is there. An error says nothing
    /// about it.
    pub fn look_up(&self, path: &str, kind: EntryKind) -> Result<Option<u64>, String> {
        let session = self.session().map_err(said)?;
        self.library.look_up_with(&session, path, kind)
    }

    /// The file or folder as the server has it now.
    pub fn entry(&self, which: &Which) -> Result<Entry, String> {
        let session = self.session().map_err(said)?;
        self.library.find_entry(&session, which)
    }

    /// As [`Library::download`].
    pub fn download(&self, which: &Which) -> Result<Job, String> {
        let session = self.session().map_err(said)?;
        self.library.download_with(&session, which)
    }

    /// As [`Library::add_files`].
    pub fn add_files(&self, paths: Vec<PathBuf>) -> Result<u64, String> {
        self.library.add_files_in(self.generation, paths)
    }

    /// As [`Library::upload`].
    pub fn upload(
        &self,
        drop: u64,
        folder: &str,
        many: bool,
        packages: Option<bool>,
    ) -> Result<Option<UploadAsk>, String> {
        let session = match self.session() {
            // The drop went with its binding, and this is why.
            Err(LibraryError::Changed) => return Err(CHANGED.to_owned()),
            session => session.map_err(said),
        };
        self.library
            .upload_with(session, drop, folder, many, packages)
    }

    fn session(&self) -> Result<Session, LibraryError> {
        let bound = super::lock(&self.library.inner.bound);
        if bound.generation != self.generation {
            return Err(LibraryError::Changed);
        }
        bound.session()
    }
}

fn said(why: LibraryError) -> String {
    match why {
        LibraryError::Changed => CHANGED.to_owned(),
        why => why.to_string(),
    }
}

impl Library {
    /// The library as long as it has the binding `generation`.
    pub fn within(&self, generation: u64) -> Within<'_> {
        Within {
            library: self,
            generation,
        }
    }

    fn look_up_with(
        &self,
        session: &Session,
        path: &str,
        kind: EntryKind,
    ) -> Result<Option<u64>, String> {
        let result = entry_at(session, path);
        self.settle(session, &result);
        match result {
            Ok(entry) if entry.kind != kind => Ok(None),
            // In another spelling it would never be at this path.
            Ok(entry) if entry.path != path => Err("The path has another spelling.".to_owned()),
            Ok(entry) => Ok(Some(entry.id)),
            Err(RestError::NotFound) => Ok(None),
            Err(why) => Err(why.to_string()),
        }
    }

    /// The entry of `which` as the server has it now.
    pub(super) fn find_entry(&self, session: &Session, which: &Which) -> Result<Entry, String> {
        let result = match which {
            Which::Id(id) | Which::Found { id, .. } => {
                session.rest().get_json(&format!("/entries/{id}"), &[])
            }
            Which::At { path, .. } => entry_at(session, path),
        };
        self.settle(session, &result);
        let is_it = |entry: &Entry| match which {
            Which::Id(_) => true,
            Which::At { kind, .. } => entry.kind == *kind,
            Which::Found { path, kind, .. } => entry.kind == *kind && entry.path == *path,
        };
        match (which, result) {
            (_, Ok(entry)) if is_it(&entry) => Ok(entry),
            (
                Which::At { kind, .. } | Which::Found { kind, .. },
                Ok(_) | Err(RestError::NotFound),
            ) => Err(gone(*kind)),
            (_, result) => result.map_err(|e| e.to_string()),
        }
    }
}

fn entry_at(session: &Session, path: &str) -> Result<Entry, RestError> {
    session.rest().get_json("/entries", &[("path", path)])
}

/// What is said of something that is not at its path.
fn gone(kind: EntryKind) -> String {
    match kind {
        EntryKind::File => downloads::GONE,
        EntryKind::Folder => cache::GONE,
    }
    .to_owned()
}

/// Finds something in the bin that was just deleted: the answer of the server does not say its key.
#[must_use = "without it there is no way back"]
pub struct Look {
    session: Session,
    /// The first page of the bin before the delete.
    before: Vec<RecycleItem>,
    path: String,
}

/// Without the path.
impl fmt::Debug for Look {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Look(..)")
    }
}

impl Look {
    pub(super) fn new(session: Session, before: Vec<RecycleItem>, path: String) -> Self {
        Self {
            session,
            before,
            path,
        }
    }

    /// What is in the bin before a delete.
    /// An answer that comes after `limit` says nothing about the server, so it does not change the
    /// state.
    pub(super) fn before(session: &Session, limit: Duration) -> Option<Vec<RecycleItem>> {
        let rest = session.rest();
        let page = rest.get_json_within::<RecyclePage>("/recycle", &[], limit);
        page.ok().map(|page| page.items)
    }

    /// The key of what was deleted, when it is sure. Blocking.
    pub fn key(&self) -> Option<String> {
        if self.session.is_cancelled() {
            return None;
        }
        let after: RecyclePage = self.session.rest().get_json("/recycle", &[]).ok()?;
        found_in_bin(&self.before, &after.items, &self.path)
    }
}

/// The key of what was deleted at `path` just now. `before` and `after` are the first pages of the
/// bin before and after the delete.
///
/// It is sure only when one item with this path is new. A file that was deleted twice in between, or
/// that the Supernote wrote anew, gives two. One that is older than all before is not new: it came in
/// from the next page.
pub(super) fn found_in_bin(
    before: &[RecycleItem],
    after: &[RecycleItem],
    path: &str,
) -> Option<String> {
    let known: HashSet<&str> = before.iter().map(|item| item.key.as_str()).collect();
    let newest = before.iter().map(|item| item.deleted_at).max();
    let mut new = after.iter().filter(|item| {
        item.path == path
            && !known.contains(item.key.as_str())
            && newest.is_none_or(|newest| item.deleted_at >= newest)
    });
    let found = new.next()?;
    new.next().is_none().then(|| found.key.clone())
}
