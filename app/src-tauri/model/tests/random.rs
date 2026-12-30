//! The library against a small core in random orders: answers, events, failures, new bindings and
//! clicks. In the end everything must be loaded.

mod common;

use std::collections::VecDeque;

use common::window::{ACCOUNT, Window, binding, folder};
use common::{dir, file, folder_read, listed, places};
use notedown_app_core::library::{Entry, EntryKind, LibraryError, LibraryState, StateView};
use notedown_app_core::notes::NotesChanged;
use notedown_app_model::command::{Command, ListAsk};
use notedown_app_model::library::News;
use notedown_app_model::listings::FolderRead;
use notedown_app_model::place::Change;
use notedown_app_model::rows::RowId;
use notedown_app_model::sort::Column;

struct Random(u64);

impl Random {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as usize
    }
}

type Answer = Result<FolderRead, LibraryError>;

/// The core with the one folder INBOX, as its cache does it.
struct Core {
    files: Vec<Entry>,
    /// How many entries of the listing of the list and of the tree are loaded, and its error.
    loaded: [Option<(usize, bool)>; 2],
    revision: u64,
    binding: u64,
    events: VecDeque<News>,
    /// Finished calls whose answer is on its way, with the binding they ran for.
    done: Vec<(ListAsk, Answer, u64)>,
}

impl Core {
    fn new() -> Self {
        let mut core = Self {
            files: (0..230).map(|i| file(&format!("INBOX/{i}.pdf"))).collect(),
            loaded: [None, None],
            revision: 0,
            binding: 0,
            events: VecDeque::new(),
            done: Vec::new(),
        };
        core.files
            .extend((0..130).map(|i| dir(&format!("INBOX/d{i}"))));
        core.sort();
        core
    }

    fn sort(&mut self) {
        self.files.sort_by(|a, b| a.name.cmp(&b.name));
    }

    /// The listing as it is now, with a new revision.
    fn read(&mut self, in_tree: bool) -> Option<FolderRead> {
        let (count, failed) = self.loaded[usize::from(in_tree)]?;
        let shown = |entry: &&Entry| !in_tree || entry.kind == EntryKind::Folder;
        let all: Vec<_> = self.files.iter().filter(shown).cloned().collect();
        let count = count.min(all.len());
        let next = (count < all.len()).then(|| count.to_string());
        self.revision += 1;
        let entries = all[..count].to_vec();
        let mut listed = listed("INBOX", entries, next.as_deref(), self.revision);
        listed.folder.error = failed.then(|| "It failed.".to_owned());
        Some(FolderRead::new(listed, &places))
    }

    fn tell(&mut self, in_tree: bool) {
        if let Some(read) = self.read(in_tree) {
            self.events.push_back(News::Folder {
                folders_only: in_tree,
                read,
            });
        }
    }

    fn list(&mut self, ask: ListAsk, fails: bool) {
        let in_tree = ask.key().folders_only;
        let silent = LibraryError::NotReady(LibraryState::Unreachable);
        let binding = self.binding;
        if ask.key().path != "INBOX" {
            self.revision += 1;
            let read = folder_read(&ask.key().path, Vec::new(), None, self.revision);
            self.done.push((ask, Ok(read), binding));
            return;
        }
        let loaded = &mut self.loaded[usize::from(in_tree)];
        match (loaded.as_mut(), ask.cursor()) {
            (Some((count, failed)), Some(cursor)) => {
                if *count == cursor.parse::<usize>().unwrap() {
                    *failed = false;
                    self.tell(in_tree);
                    let loaded = self.loaded[usize::from(in_tree)].as_mut().unwrap();
                    if fails {
                        loaded.1 = true;
                        self.tell(in_tree);
                        self.done.push((ask, Err(silent), binding));
                        return;
                    }
                    loaded.0 += 100;
                }
            }
            _ if fails => {
                self.done.push((ask, Err(silent), binding));
                return;
            }
            _ => *loaded = Some((100, false)),
        }
        self.tell(in_tree);
        let read = self.read(in_tree).unwrap();
        self.done.push((ask, Ok(read), binding));
    }

    fn answer(&mut self, w: &mut Window, index: usize) {
        let (ask, answer, binding) = self.done.remove(index);
        let answer = if binding == self.binding {
            answer
        } else {
            Err(LibraryError::Changed)
        };
        w.act(|l| l.listed(ask, answer));
    }

    /// A file came or went.
    fn change(&mut self, random: &mut Random, number: usize) {
        if random.below(3) == 0 {
            let index = random.below(self.files.len());
            self.files.remove(index);
        } else {
            self.files.push(file(&format!("INBOX/new {number}.pdf")));
            self.sort();
        }
        self.tell(false);
        self.tell(true);
    }

    fn bind(&mut self, leave: bool) {
        self.binding += 1;
        self.loaded = [None, None];
        let ready = StateView::of(LibraryState::Ready);
        self.events.push_back(News::State(ready));
        self.events.push_back(News::Relist {
            leave,
            binding: binding(self.binding, ACCOUNT),
        });
    }
}

/// Everything but the listings is answered at once.
fn listings_of(w: &mut Window) -> Vec<ListAsk> {
    let mut asks = Vec::new();
    while !w.held.is_empty() {
        for command in std::mem::take(&mut w.held) {
            match command {
                Command::List(ask) => asks.push(ask),
                other => {
                    let next = w.answer(other);
                    w.run(next);
                }
            }
        }
    }
    asks
}

fn run(seed: u64) {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut core = Core::new();
    let mut w = Window::new();
    w.holding = true;
    core.bind(false);
    let mut asks = Vec::new();
    for step in 0..120 {
        asks.extend(listings_of(&mut w));
        w.log.clear();
        match random.below(12) {
            0 | 1 if !asks.is_empty() => {
                let ask = asks.remove(random.below(asks.len()));
                let fails = random.below(4) == 0;
                core.list(ask, fails);
            }
            2 if !core.done.is_empty() => {
                let index = random.below(core.done.len());
                core.answer(&mut w, index);
            }
            3 => {
                if let Some(event) = core.events.pop_front() {
                    w.act(|l| l.news(event));
                }
            }
            4 => core.change(&mut random, step),
            5 if random.below(3) == 0 => core.bind(random.below(2) == 0),
            6 => w.show("INBOX"),
            7 => w.act(|l| l.toggle("INBOX")),
            8 if random.below(2) == 0 => w.act(|l| l.sort_by(Column::Size)),
            8 => w.scroll(random.below(6_000) as f32),
            9 if !w.library.rows().is_empty() => {
                let row = random.below(w.library.rows().len());
                let id = w.library.rows().id(row).unwrap();
                w.act(|l| l.click(&id));
            }
            10 => w.act(|l| l.search_for(["1", "new", "7."][step % 3])),
            11 => w.act(|l| l.tick(step as u64 * 150)),
            _ => {}
        }
    }
    w.act(|l| l.end_search());
    // The server works again and the window gets the focus. After that no call fails.
    for _ in 0..3 {
        w.act(|l| l.window_focused());
        for turn in 0.. {
            assert!(turn < 200, "seed {seed}: it asks and asks");
            w.log.clear();
            while let Some(event) = core.events.pop_front() {
                w.act(|l| l.news(event));
            }
            while !core.done.is_empty() {
                core.answer(&mut w, 0);
            }
            asks.extend(listings_of(&mut w));
            if asks.is_empty() && core.events.is_empty() {
                break;
            }
            for ask in asks.drain(..) {
                core.list(ask, false);
            }
        }
    }
    for row in w.library.tree().rows() {
        assert!(!row.loading && row.error.is_none(), "seed {seed}: {row:?}");
    }
    if w.library.place().at() == &folder("INBOX") {
        let list = w.library.list();
        let rows = w.library.rows().len();
        let whole = list.below.is_some() || rows == core.files.len();
        let fine = whole && rows >= 100 && list.instead.is_none() && list.error.is_none();
        assert!(fine, "seed {seed}: {list:?} with {rows} rows");
    }
}

/// A note gets new names here and on the Supernote, and the pipeline writes some of them later.
#[test]
fn the_row_of_a_note_ends_where_the_note_is() {
    for seed in 1..300 {
        let mut random = Random(seed * 0x9E37_79B9 + 1);
        let mut w = Window::ready();
        let row = RowId::Note("key of b".to_owned());
        let shown = |w: &Window| {
            let rows = w.library.rows();
            rows.path(rows.index_of(&row).unwrap()).unwrap().to_owned()
        };
        let mut note = shown(&w);
        // What the pipeline has still to write.
        let mut to_write = VecDeque::new();
        // Nothing happened on the Supernote since the last change here.
        let mut is_ours = true;
        for step in 0..30 {
            match random.below(6) {
                0 | 1 => {
                    let from = shown(&w);
                    // A click in the window needs the path of now.
                    if from == note {
                        note = format!("INBOX/{step}.note");
                        let to = Some(note.clone());
                        w.act(|l| l.follow(&Change { from, to }));
                        to_write.push_back(note.clone());
                        is_ours = true;
                    }
                }
                2 => {
                    note = format!("INBOX/{step}.note");
                    to_write.push_back(note.clone());
                    is_ours = false;
                }
                3 => to_write.truncate(1),
                _ => {
                    if let Some(path) = to_write.pop_front() {
                        w.notes[1].path = path;
                    }
                }
            }
            if to_write.is_empty() && w.notes[1].path != note {
                to_write.push_back(note.clone());
            }
            w.act(|l| l.notes_changed(&NotesChanged::default()));
            if is_ours || w.notes[1].path == note {
                assert_eq!(shown(&w), note, "seed {seed}, step {step}");
            }
        }
    }
}

#[test]
fn any_order_ends_with_everything_loaded() {
    for seed in 1..400 {
        run(seed);
    }
}

/// `cargo test --release -p notedown-app-model --test random -- --ignored`
#[test]
#[ignore = "takes a while"]
fn many_more_orders() {
    for seed in 400..20_000 {
        run(seed);
    }
}
