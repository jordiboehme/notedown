//! The recycle bin: its pages, what is restored from it, and Empty with its question.
//!
//! The first page replaces all, and a next page comes to what is there. So each first page makes the
//! answers to older calls worthless. The rows themselves are those of the window, see
//! [`crate::rows::BinRead`].

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use notedown_app_core::library::{Job, LibraryError, RecyclePage};

use crate::NameOrder;
use crate::command::Run;
use crate::file_command::BinAsk;
use crate::jobs::AskChoice;
use crate::names::{NameField, restore_target};
use crate::rows::BinRead;
use crate::text::{ERROR, count, one_line, silent};

/// The bin with one more page. Make it on a worker: it sorts names.
pub struct BinPage {
    read: BinRead,
    next: Option<String>,
}

impl BinPage {
    /// `page` is the answer to `ask`.
    pub fn new(ask: &BinAsk, page: RecyclePage, order: NameOrder<'_>) -> Self {
        let mut items = match &ask.before {
            Some(before) => before.items().to_vec(),
            None => Vec::new(),
        };
        let mut known: HashSet<String> = items.iter().map(|item| item.key.clone()).collect();
        let new = page.items.into_iter();
        items.extend(new.filter(|item| known.insert(item.key.clone())));
        Self {
            read: BinRead::new(items, page.next.is_none(), order),
            next: page.next,
        }
    }

    /// All texts that can show, for the fonts.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.read.texts()
    }
}

/// Something that is restored.
pub struct Restoring {
    /// Where it was.
    path: String,
    /// The name that is taken there.
    taken: String,
    /// The job that asks. `None` while the call runs.
    job: Option<u64>,
    /// Why it asks for another name.
    pub text: String,
    /// The other name, once it was asked for. It keeps what was typed when its row scrolls away.
    /// Leaving the field does nothing: say `Work::name_restored` or `Work::cancel_restore`.
    pub field: Option<NameField>,
}

impl Restoring {
    /// The call runs: the button says "Restoring..." and is off.
    pub fn is_busy(&self) -> bool {
        self.job.is_none()
    }
}

/// What the window shows of the bin.
#[derive(Clone, Default)]
pub struct BinNow {
    /// `None` while nothing is loaded.
    pub(crate) read: Option<Arc<BinRead>>,
    pub(crate) error: Option<String>,
    /// The keys of what is restored now.
    pub(crate) restoring: BTreeSet<String>,
    pub(crate) is_emptying: bool,
}

impl From<BinRead> for BinNow {
    fn from(read: BinRead) -> Self {
        Self {
            read: Some(Arc::new(read)),
            ..Self::default()
        }
    }
}

/// The question before Empty, with its buttons.
#[derive(Clone, PartialEq, Eq)]
pub struct Question {
    run: Run,
    pub text: String,
    pub buttons: [(AskChoice, &'static str); 2],
    /// The answer that Return and Escape give.
    pub default: AskChoice,
}

/// The bin of the app. What the user does with it goes through [`crate::work::Work`].
#[derive(Default)]
pub struct Bin {
    now: BinNow,
    next: Option<String>,
    /// The call that counts.
    run: Option<Run>,
    /// The binding of the library whose bin it is.
    generation: u64,
    /// The first page was asked for since the bin is shown and since it changed.
    is_fresh: bool,
    /// And it came. Only then the user sees what Empty deletes.
    is_current: bool,
    /// Something is deleted, restored or emptied now, or waits for that.
    is_moving: bool,
    restores: BTreeMap<String, Restoring>,
    question: Option<Question>,
    /// Another number when something of [`BinNow`] is another.
    version: u64,
}

silent!(BinPage, Restoring, BinNow, Bin, Question);

/// Says while a restore runs.
pub const RESTORING: &str = "Restoring...";
/// The button above the list.
pub const EMPTY_BIN: &str = "Empty Recycle Bin";
/// The button that empties the bin.
pub const EMPTY: &str = "Empty";

impl Bin {
    // The list.

    pub fn read(&self) -> Option<&Arc<BinRead>> {
        self.now.read.as_ref()
    }

    /// Why the last page did not come. The rows stay.
    pub fn error(&self) -> Option<&str> {
        self.now.error.as_deref()
    }

    pub(crate) fn version(&self) -> u64 {
        self.version
    }

    pub(crate) fn now(&self) -> BinNow {
        BinNow {
            restoring: self.restores.keys().cloned().collect(),
            ..self.now.clone()
        }
    }

    fn changed(&mut self) {
        self.version += 1;
    }

    /// The bin changed, or nobody looks at it any more. It is listed anew when somebody does. What is
    /// asked ends: the user saw another bin.
    pub(crate) fn is_old(&mut self) {
        self.is_fresh = false;
        self.is_current = false;
        self.question = None;
    }

    /// Whether a change of the app moves something into the bin or out of it. The user saw the bin
    /// before it, so what is asked ends.
    pub(crate) fn moves(&mut self, is_moving: bool) {
        self.is_moving = is_moving;
        if is_moving {
            self.question = None;
        }
    }

    /// The first page, when the one that is there is old. Ask only while the bin is shown.
    pub(crate) fn first(&mut self) -> Option<BinAsk> {
        if std::mem::replace(&mut self.is_fresh, true) {
            return None;
        }
        if self.now.error.take().is_some() {
            self.changed();
        }
        Some(self.ask(None, None))
    }

    /// The next page. `None` while a call runs, and after an error until somebody tries again.
    pub(crate) fn more(&mut self) -> Option<BinAsk> {
        if self.run.is_some() || self.now.error.is_some() {
            return None;
        }
        let cursor = self.next.clone()?;
        Some(self.ask(Some(cursor), self.now.read.clone()))
    }

    fn ask(&mut self, cursor: Option<String>, before: Option<Arc<BinRead>>) -> BinAsk {
        let run = Run::next();
        self.run = Some(run);
        BinAsk {
            generation: self.generation,
            run,
            cursor,
            before,
        }
    }

    pub(crate) fn listed(&mut self, ask: &BinAsk, answer: Result<BinPage, LibraryError>) {
        self.run = match self.run {
            Some(run) if run == ask.run => None,
            _ => return,
        };
        match answer {
            Ok(page) => {
                // It changed again since this page was asked for.
                self.is_current = self.is_fresh;
                self.now.read = Some(Arc::new(page.read));
                self.next = page.next;
            }
            // The library bound again. That is told too, and then the bin is listed anew.
            Err(LibraryError::Changed) => {}
            Err(why) => {
                self.now.error = Some(one_line(&why.to_string(), ERROR));
                self.question = None;
            }
        }
        self.changed();
    }

    /// The library bound again.
    pub(crate) fn relist(&mut self, generation: u64) {
        self.generation = generation;
        self.is_old();
        self.now.read = None;
        self.now.error = None;
        self.next = None;
        self.run = None;
        self.changed();
    }

    /// Another account.
    pub(crate) fn leave(&mut self, generation: u64) {
        *self = Self {
            generation,
            version: self.version + 1,
            ..Self::default()
        };
    }

    // Restore.

    /// The restore of this item, with its field when it asks for a name.
    pub fn restoring(&mut self, key: &str) -> Option<&mut Restoring> {
        self.restores.get_mut(key)
    }

    /// The item for which a job asks for another name. The row of the job can have the field too.
    pub fn asked_by(&self, job: u64) -> Option<&str> {
        let mut all = self.restores.iter();
        let found = all.find(|(_, restoring)| restoring.job == Some(job));
        found.map(|(key, _)| key.as_str())
    }

    /// Why a restore asks for another name, to be read out. Of several it is one.
    pub fn why(&self) -> Option<&str> {
        let mut all = self.restores.values();
        let asks = all.find(|restoring| restoring.job.is_some())?;
        Some(&asks.text)
    }

    pub(crate) fn path_of(&self, key: &str) -> Option<&str> {
        let mut items = self.read()?.items().iter();
        let item = items.find(|item| item.key == key)?;
        Some(&item.path)
    }

    /// A restore begins. False when one of this item runs or asks.
    pub(crate) fn begin(&mut self, key: &str, path: &str) -> bool {
        if self.restores.contains_key(key) {
            return false;
        }
        let restoring = Restoring {
            path: path.to_owned(),
            taken: String::new(),
            job: None,
            text: String::new(),
            field: None,
        };
        self.restores.insert(key.to_owned(), restoring);
        self.changed();
        true
    }

    /// It goes on under the typed name. Gives where it was and where it goes. A name that cannot be is
    /// refused in the row.
    pub(crate) fn named(&mut self, key: &str) -> Option<(String, String)> {
        let restoring = self.restores.get_mut(key)?;
        let field = restoring.field.as_ref().filter(|_| restoring.job.is_some());
        match restore_target(&restoring.path, &field?.text, &restoring.taken) {
            Ok(to) => {
                restoring.job = None;
                Some((restoring.path.clone(), to))
            }
            Err(why) => {
                why.clone_into(&mut restoring.text);
                None
            }
        }
    }

    /// The place is taken, and `job` asks for another name.
    pub(crate) fn asks(&mut self, key: &str, job: &Job) {
        let Some(restoring) = self.restores.get_mut(key) else {
            return;
        };
        restoring.job = Some(job.id);
        restoring.text = one_line(job.text.as_deref().unwrap_or_default(), ERROR);
        if let Some(clash) = &job.question {
            restoring.taken.clone_from(&clash.name);
        }
        let taken = &restoring.taken;
        let field = restoring.field.take();
        restoring.field = Some(field.unwrap_or_else(|| NameField::rename(taken)));
    }

    /// The restore of this item ended. Gives the job that asked.
    pub(crate) fn end(&mut self, key: &str) -> Option<u64> {
        let restoring = self.restores.remove(key)?;
        self.changed();
        restoring.job
    }

    // Empty.

    /// Whether the button is on: the list is the bin as it is now, it has something in it, and no
    /// change of the app is about to make it another one.
    pub fn can_empty(&self) -> bool {
        let is_empty = |read: &Arc<BinRead>| read.items().is_empty() && self.next.is_none();
        self.is_current
            && !self.is_moving
            && self.now.error.is_none()
            && !self.now.is_emptying
            && self.read().is_some_and(|read| !is_empty(read))
    }

    pub fn is_emptying(&self) -> bool {
        self.now.is_emptying
    }

    pub(crate) fn ask_empty(&mut self) {
        let Some(read) = self.read().filter(|_| self.can_empty()) else {
            return;
        };
        let what = if self.next.is_none() {
            count(read.items().len() as u64, "item", "items")
        } else {
            "all items".to_owned()
        };
        self.question = Some(Question {
            run: Run::next(),
            text: format!("Delete {what} for good? This cannot be undone."),
            buttons: [(AskChoice::Yes, EMPTY), (AskChoice::Cancel, "Cancel")],
            default: AskChoice::Cancel,
        });
    }

    /// The question before Empty. It ends when the bin changes, and then the button is there again.
    pub fn question(&self) -> Option<&Question> {
        self.question.as_ref()
    }

    /// The answer to this question. True when the bin must be emptied now: never for a question that
    /// ended, also when there is another one.
    pub(crate) fn answer_empty(&mut self, question: &Question, choice: AskChoice) -> bool {
        if self.question.as_ref().map(|asked| asked.run) != Some(question.run) {
            return false;
        }
        self.question = None;
        let is_yes = choice == AskChoice::Yes && self.can_empty();
        if is_yes {
            self.now.is_emptying = true;
            self.changed();
        }
        is_yes
    }

    pub(crate) fn emptied(&mut self) {
        self.now.is_emptying = false;
        self.changed();
    }
}
