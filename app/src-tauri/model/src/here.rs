//! Where the notes are after a rename, a move or a delete here.
//!
//! The lists come from the files of the pipeline. It writes them after a sync, and with a paused OCR
//! after hours. Until then the lists give the path of before. So the path from here counts until the
//! lists give a path that is new to both sides: then something happened on the Supernote after it.

use std::collections::{HashMap, HashSet};

use crate::paths::moved;

/// The notes whose path from here is not the one that the lists gave last, by their key.
#[derive(Clone, Debug, Default)]
pub(crate) struct Here(HashMap<String, Moved>);

#[derive(Clone, Debug)]
struct Moved {
    /// The path that the lists gave last.
    given: String,
    /// The paths before `path`, oldest first. The lists can still give them.
    left: Vec<String>,
    /// Where it is. `None` when it was deleted.
    path: Option<String>,
}

/// What counts for a note that the lists give.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Now {
    AsGiven,
    At(String),
    Deleted,
}

impl Here {
    /// The note with this key was at `from` until now, and is at `to`, or deleted without it.
    pub fn put(&mut self, key: &str, from: &str, to: Option<String>) {
        let note = self.0.entry(key.to_owned()).or_insert_with(|| Moved {
            given: from.to_owned(),
            left: Vec::new(),
            path: Some(from.to_owned()),
        });
        if to.as_deref() == Some(note.given.as_str()) {
            // Back to where the lists have it, so there is nothing to wait for.
            self.0.remove(key);
            return;
        }
        let old = std::mem::replace(&mut note.path, to);
        note.left.extend(old);
        note.left.retain(|left| note.path.as_ref() != Some(left));
    }

    /// A read of the lists gives the note at `path`.
    pub fn given(&mut self, key: &str, path: &str) -> Now {
        let Some(note) = self.0.get_mut(key) else {
            return Now::AsGiven;
        };
        if note.given != path {
            let Some(at) = note.left.iter().position(|left| left == path) else {
                // They know it now, or it was moved there.
                self.0.remove(key);
                return Now::AsGiven;
            };
            note.left.drain(..=at);
            path.clone_into(&mut note.given);
        }
        note.path.clone().map_or(Now::Deleted, Now::At)
    }

    /// The lists have only the notes with these keys, so the others are gone for both sides.
    pub fn retain(&mut self, keys: &HashSet<String>) {
        self.0.retain(|key, _| keys.contains(key));
    }

    /// Something that was deleted at `from` came back at `to`. True when a note was in it.
    pub fn restore(&mut self, from: &str, to: &str) -> bool {
        let back = self.0.iter().filter_map(|(key, note)| {
            let was = note.left.last().unwrap_or(&note.given);
            let to = moved(was, from, to).filter(|_| note.path.is_none())?;
            Some((key.clone(), to))
        });
        let back: Vec<_> = back.collect();
        for (key, to) in &back {
            self.put(key, from, Some(to.clone()));
        }
        !back.is_empty()
    }

    /// The paths from here.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.0.values().filter_map(|note| note.path.as_deref())
    }

    /// The path in the lists of the note that is at `path`.
    pub fn stored<'a>(&'a self, path: &'a str) -> &'a str {
        let mut notes = self.0.values();
        let note = notes.find(|note| note.path.as_deref() == Some(path));
        note.map_or(path, |note| &note.given)
    }

    /// Where the note is that the lists have at `stored`.
    pub fn shown<'a>(&'a self, stored: &'a str) -> &'a str {
        let mut notes = self.0.values();
        let note = notes.find(|note| note.given == stored);
        note.and_then(|note| note.path.as_deref()).unwrap_or(stored)
    }
}
