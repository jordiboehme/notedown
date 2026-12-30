//! The name search of the library (spec 3): the files whose name holds a text, below a folder
//! or in the whole library. The server has no name search, so the library walks
//! `GET /tree?recursive=true` page by page and filters here. Folders are not results: the
//! search lists notes and files.

use std::sync::atomic::Ordering;

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use super::cache::TreePage;
use super::{Entry, EntryKind, Library, LibraryError};

/// The page size of the walk: the largest the server gives.
const PAGE: &str = "1000";

/// What [`Library::find`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub entries: Vec<Entry>,
    /// There were more matches than the limit.
    pub more: bool,
}

/// A name, or what is searched for in it, as the search compares them: without case, and with the two
/// Unicode forms of an umlaut as the same letter. A file name from a Mac can have the other one than
/// the keyboard. Make it once for many names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Plain(String);

impl Plain {
    pub fn new(text: &str) -> Self {
        Self(text.nfc().collect::<String>().to_lowercase())
    }

    /// An empty text is in no name.
    pub fn holds(&self, text: &Self) -> bool {
        !text.0.is_empty() && self.0.contains(&text.0)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Without the text: it is private.
impl std::fmt::Debug for Plain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Plain(..)")
    }
}

/// True when `name` holds `text`, as [`Plain`] compares them.
pub fn name_matches(name: &str, text: &str) -> bool {
    Plain::new(name).holds(&Plain::new(text))
}

impl Library {
    /// Begins a find and answers its number. A walk stops when a newer find began: the window
    /// only takes the newest answer, so an older walk would only load the server.
    pub(crate) fn begin_find(&self) -> u64 {
        self.inner.finds.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The first `limit` files below the folder `under` ("" is the whole library) whose name
    /// holds `text`, in tree order, and whether there were more. A binding that changes during
    /// the walk, or a newer find, ends it with [`LibraryError::Changed`]. Blocking: run it off
    /// the main thread.
    pub fn find(&self, text: &str, under: &str, limit: usize) -> Result<Found, LibraryError> {
        let mine = self.begin_find();
        let is_newest = || self.inner.finds.load(Ordering::SeqCst) == mine;
        self.find_while(text, under, limit, &is_newest)
    }

    /// As [`find`](Self::find), for a caller that numbers its searches itself: the walk goes on only
    /// while it is `wanted`, and another find does not end it.
    pub fn find_while(
        &self,
        text: &str,
        under: &str,
        limit: usize,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Found, LibraryError> {
        let mut found = Found::default();
        if text.is_empty() {
            return Ok(found);
        }
        if !wanted() {
            return Err(LibraryError::Changed);
        }
        let session = self.session()?;
        let text = Plain::new(text);
        let mut cursor: Option<String> = None;
        loop {
            let mut query = vec![("path", under), ("recursive", "true"), ("limit", PAGE)];
            if let Some(cursor) = cursor.as_deref() {
                query.push(("cursor", cursor));
            }
            let result = session.rest().get_json::<TreePage>("/tree", &query);
            self.settle(&session, &result);
            let page = result.map_err(LibraryError::Rest)?;
            let stale = self
                .session()
                .map_or(true, |now| now.generation() != session.generation());
            if stale || session.is_cancelled() || !wanted() {
                return Err(LibraryError::Changed);
            }
            for entry in page.entries {
                if entry.kind != EntryKind::File || !Plain::new(&entry.name).holds(&text) {
                    continue;
                }
                if found.entries.len() == limit {
                    found.more = true;
                    return Ok(found);
                }
                found.entries.push(entry);
            }
            match page.next {
                Some(next) => cursor = Some(next),
                None => return Ok(found),
            }
        }
    }
}
