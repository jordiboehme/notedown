//! A name that is typed in place: a new name for a row, the name of a new folder, or another name
//! for something from the recycle bin.
//!
//! This refuses only what makes no sense to send. Which names are allowed is the word of the core.

use std::ops::Range;

use unicode_normalization::UnicodeNormalization;

use crate::paths::parent_of;

/// What a new folder is called until something is typed.
pub const UNTITLED: &str = "untitled folder";
/// What a restore says to an empty name and to the one that is taken.
pub const ANOTHER: &str = "Type another name.";
/// What a restore says to a name with a slash: the server would make folders of it.
pub const OWN_FOLDER: &str = "Restore keeps the item in its folder. Type a name without /.";

/// How a field ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Return,
    /// The focus went somewhere else.
    Left,
    Escape,
}

/// A field with a name in it.
#[derive(Clone, PartialEq, Eq)]
pub struct NameField {
    /// What stands in it. The window writes here.
    pub text: String,
    old: String,
    /// In characters.
    select: Option<Range<usize>>,
    ended: bool,
}

/// Without the name.
impl std::fmt::Debug for NameField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NameField(..)")
    }
}

impl NameField {
    /// Another name for something. The part before the ending is selected, as in the Finder.
    pub fn rename(name: &str) -> Self {
        let end = name.rfind('.').filter(|dot| *dot > 0);
        let end = end.unwrap_or(name.len());
        Self {
            text: name.to_owned(),
            old: name.to_owned(),
            select: Some(0..name[..end].chars().count()),
            ended: false,
        }
    }

    /// The name of a new folder. The one that stands there can stay.
    pub fn new_folder() -> Self {
        Self {
            old: String::new(),
            ..Self::rename(UNTITLED)
        }
    }

    /// What to select when the field shows for the first time, in characters. It takes the focus
    /// then, and only then.
    pub fn take_selection(&mut self) -> Option<Range<usize>> {
        self.select.take()
    }

    /// The field ends: `Some` once, with the name that was typed or without one. The loss of the
    /// focus that follows Return gives `None`.
    pub fn end(&mut self, how: End) -> Option<Option<String>> {
        if std::mem::replace(&mut self.ended, true) {
            return None;
        }
        let is_new = how != End::Escape && self.text != self.old;
        Some(is_new.then(|| new_name(&self.text, &self.old)).flatten())
    }
}

/// `typed` without the spaces around it and in the form that the core sends. `None` when it is empty
/// or the name of before.
fn new_name(typed: &str, old: &str) -> Option<String> {
    let name: String = typed.trim().nfc().collect();
    let is_new = !name.is_empty() && !name.chars().eq(old.nfc());
    is_new.then_some(name)
}

/// Where something goes that was at `path` and comes back as `typed`, because `taken` is there
/// already. The error is for the row.
pub fn restore_target(path: &str, typed: &str, taken: &str) -> Result<String, &'static str> {
    let name = new_name(typed, taken).ok_or(ANOTHER)?;
    if name.contains('/') {
        return Err(OWN_FOLDER);
    }
    Ok(match parent_of(path) {
        Some(folder) => format!("{folder}/{name}"),
        None => name,
    })
}
