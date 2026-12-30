//! The first lines of the notes whose cards are in view.

use std::collections::{HashMap, HashSet};

use crate::command::{Command, LinesAsk, Run};
use crate::text::Handwriting;

/// How many notes are read at once. A fast scroll asks for the rest where it ends.
pub const ASKED_AT_ONCE: usize = 16;

/// How many texts are kept.
const KEPT: usize = 300;

/// The texts, by the path of their note.
#[derive(Clone, Debug, Default)]
pub struct FirstLines {
    notes: HashMap<String, Lines>,
    /// The calls without an answer, also those whose answer does not count any more.
    running: HashSet<Run>,
    /// Counts the looks, to know which text was not needed for the longest time.
    looks: u64,
}

#[derive(Clone, Debug, Default)]
struct Lines {
    text: Option<Handwriting>,
    /// The time of change of the note that the text belongs to.
    read_at: Option<i64>,
    /// There was an answer, so without a text the note has none. It can be older than the note.
    is_known: bool,
    /// The newest call and the time of change it was made for.
    asked: Option<(Run, i64)>,
    looked: u64,
}

impl FirstLines {
    /// The cards in view, each with the path of its note and the time it changed. The commands read
    /// what is missing or older than the note.
    pub fn want<'a>(&mut self, cards: impl Iterator<Item = (&'a str, i64)>) -> Vec<Command> {
        self.looks += 1;
        let mut commands = Vec::new();
        for (path, changed) in cards {
            if let Some(lines) = self.notes.get_mut(path) {
                // Two notes can have the same path until the lists know better. With their two times
                // each would ask again after the other.
                if lines.looked == self.looks {
                    continue;
                }
                lines.looked = self.looks;
                let asked = lines.asked.map(|(_, at)| at);
                if asked.or(lines.read_at) == Some(changed) {
                    continue;
                }
            }
            if self.running.len() >= ASKED_AT_ONCE {
                continue;
            }
            let run = Run::next();
            self.running.insert(run);
            let lines = self.notes.entry(path.to_owned()).or_default();
            lines.asked = Some((run, changed));
            lines.looked = self.looks;
            commands.push(Command::FirstLines(LinesAsk {
                path: path.to_owned(),
                run,
            }));
        }
        self.forget_old();
        commands
    }

    fn forget_old(&mut self) {
        if self.notes.len() <= KEPT {
            return;
        }
        let mut looked: Vec<u64> = self.notes.values().map(|lines| lines.looked).collect();
        looked.sort_unstable();
        // Half of them, so that this is not done for each new card.
        let from = looked[looked.len() - KEPT / 2].min(self.looks);
        self.notes.retain(|_, lines| lines.looked >= from);
    }

    /// The answer of the core. True when it is the newest for its note, so the card can change.
    pub fn answered(&mut self, ask: LinesAsk, text: Option<&str>) -> bool {
        if !self.running.remove(&ask.run) {
            return false;
        }
        let Some(lines) = self.notes.get_mut(&ask.path) else {
            return false;
        };
        let Some((_, changed)) = lines.asked.filter(|(run, _)| *run == ask.run) else {
            return false;
        };
        let text = text.map(Handwriting::of_lines);
        lines.text = text.filter(|text| !text.as_str().is_empty());
        lines.read_at = Some(changed);
        lines.is_known = true;
        lines.asked = None;
        true
    }

    /// The core read these notes anew. Their old text stays until the new one is there.
    pub fn changed(&mut self, paths: &[String]) {
        for path in paths {
            if let Some(lines) = self.notes.get_mut(path) {
                lines.outdated();
            }
        }
    }

    /// All notes can have changed.
    pub fn all_changed(&mut self) {
        self.notes.values_mut().for_each(Lines::outdated);
    }

    /// Another account: no text of the old one stays.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    pub fn get(&self, path: &str) -> Option<&Handwriting> {
        self.notes.get(path)?.text.as_ref()
    }

    /// For the card of a note: its text, or `Some(None)` when it has none. `None` while nobody knows.
    pub fn known(&self, path: &str) -> Option<Option<Handwriting>> {
        let lines = self.notes.get(path).filter(|lines| lines.is_known)?;
        Some(lines.text.clone())
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }
}

impl Lines {
    fn outdated(&mut self) {
        self.read_at = None;
        self.asked = None;
    }
}
