//! "Info": a small panel with the facts about a note, a file or a folder.
//!
//! It opens at once with what the window knows. What the core still has to find has its line already, so
//! that no line above it moves when it comes. A line that is not known in the end is left out.

use notedown_app_core::info as core;

use crate::command::Run;
use crate::format::{in_full, size};
use crate::place::Opening;
use crate::rows::RowKind;
use crate::text::{count, silent};
use crate::time::{Clock, LocalTime};

#[derive(Clone, Copy, Default)]
pub(crate) enum Known<T> {
    /// It has no such fact, or nobody knows it.
    #[default]
    No,
    /// The core looks for it.
    Waits,
    Is(T),
}

impl<T> Known<T> {
    pub(crate) fn of(known: Option<T>) -> Self {
        known.map_or(Self::No, Self::Is)
    }

    fn is_waiting(&self) -> bool {
        matches!(self, Self::Waits)
    }

    /// Takes what the core found, if it was asked for it.
    fn take(&mut self, found: Option<T>) {
        if self.is_waiting() {
            *self = Self::of(found);
        }
    }

    fn say(self, say: impl FnOnce(T) -> String) -> Option<Option<String>> {
        match self {
            Self::No => None,
            Self::Waits => Some(None),
            Self::Is(it) => Some(Some(say(it))),
        }
    }
}

/// A line of the panel.
#[derive(Clone, PartialEq, Eq)]
pub struct InfoLine {
    pub word: &'static str,
    /// `None` while the core looks for it.
    pub value: Option<String>,
}

/// What the open panel is about, as it was when it opened.
#[derive(Clone)]
pub struct Info {
    pub(crate) run: Run,
    /// Where it is now.
    pub(crate) path: String,
    pub(crate) kind: RowKind,
    /// The open note that it is about, when it was asked for in its head.
    pub(crate) opening: Option<Opening>,
    pub(crate) title: String,
    /// What the clock of the Supernote showed, see [`core::created_ms`].
    pub(crate) created: Known<u64>,
    pub(crate) changed: Known<u64>,
    pub(crate) size: Known<u64>,
    pub(crate) pages: Known<usize>,
    /// How many files and folders are in a folder.
    pub(crate) contents: Option<usize>,
    /// Empty without one.
    pub(crate) folder: String,
    pub(crate) opened_ms: u64,
}

silent!(Info, InfoLine);

impl Info {
    /// The name of what it is about, in one line.
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn lines(&self, local: &dyn LocalTime) -> Vec<InfoLine> {
        let time = |clock| move |ms| in_full(ms, clock, local);
        let folder = Some(self.folder.clone()).filter(|folder| !folder.is_empty());
        let items = |items: usize| count(items as u64, "item", "items");
        let all = [
            ("Created", self.created.say(time(Clock::Supernote))),
            ("Changed", self.changed.say(time(Clock::Mac))),
            ("Size", self.size.say(size)),
            // Its word is in front of it, so it needs none behind it.
            (
                "Pages",
                self.pages.say(|pages| crate::text::grouped(pages as u64)),
            ),
            ("Contents", Known::of(self.contents).say(items)),
            ("Folder", folder.map(Some)),
        ];
        let line = |(word, value): (_, Option<_>)| {
            Some(InfoLine {
                word,
                value: value?,
            })
        };
        all.into_iter().filter_map(line).collect()
    }

    pub(crate) fn found(&mut self, found: core::Info) {
        let id = found.file_id.as_deref();
        self.created
            .take(id.and_then(|id| core::created_ms(id, self.opened_ms)));
        self.changed.take(found.changed_ms.filter(|ms| *ms > 0));
        self.size.take(found.size);
        self.pages.take(found.pages);
    }
}
