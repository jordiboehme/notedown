//! The library window with a small core that answers at once, unless a test holds an answer back.

use std::collections::BTreeMap;
use std::sync::Arc;

use notedown_app_core::info::Info;
use notedown_app_core::library::{
    Binding, Entry, EntryKind, Found, Key, LibraryError, LibraryState, StateView, name_matches,
};
use notedown_app_core::notes::{NoteSummary, NotesChanged};
use notedown_app_core::review::{BlockView, NoteView, PageState, PageView, title_of};
use notedown_app_core::search::ContentHit;
use notedown_app_model::command::{Command, ListAsk, OpenAsk};
use notedown_app_model::library::{Library, Memory, NameAt, Named, News};
use notedown_app_model::listings::FolderRead;
use notedown_app_model::names::End;
use notedown_app_model::note::NoteRead;
use notedown_app_model::page_images::{Picture, Pixels, Png, fitted};
use notedown_app_model::place::At;
use notedown_app_model::rows::{Heights, RowId};
use notedown_app_model::search::{NamesRead, TextRead};

use super::{MINUTE, NOW, dir, file, listed, note, notes_read_with, places};

pub const PAGE: usize = 100;

pub const ACCOUNT: &str = "the server and me";

/// The window with a core that answers at once, unless a test holds an answer back.
pub struct Window {
    pub library: Library,
    /// Folders with their files. A folder that is not in here cannot be listed.
    pub folders: BTreeMap<String, Vec<Entry>>,
    pub notes: Vec<NoteSummary>,
    pub new: Vec<String>,
    /// What was asked, for the tests.
    pub log: Vec<String>,
    pub revision: u64,
    /// The number of the binding that the core has now.
    pub generation: u64,
    pub held: Vec<Command>,
    pub holding: bool,
    /// What the core has of each listing: its entries and the cursor of the next page.
    pub loaded: BTreeMap<Key, (Vec<Entry>, Option<String>)>,
    /// The answer of a call overtakes its events.
    pub answers_first: bool,
    /// Why a folder that is not there cannot be listed.
    pub failure: LibraryError,
    /// The first lines of the notes by their path. The others say which note they are of.
    pub texts: BTreeMap<String, String>,
    /// What a search of the text finds, whatever its query is.
    pub hits: Vec<ContentHit>,
    /// Whether the server has more names than it gives.
    pub more_names: bool,
    /// What the core reads of a note, by the path that it is asked for. The others have two pages.
    pub views: BTreeMap<String, Result<NoteView, String>>,
    /// What was asked for the open note, and what waits for its answer while `holding_note`.
    pub note_log: Vec<String>,
    pub held_note: Vec<Command>,
    pub holding_note: bool,
    /// What the core finds for "Info", by the path that it is asked for. Of the others it finds nothing.
    pub infos: BTreeMap<String, Info>,
    /// The size of a page in its file.
    pub page_size: fn(usize) -> [u32; 2],
    /// What the core says when it is asked for a page. `None` is no answer.
    pub page: fn(usize) -> Option<Result<(), &'static str>>,
    /// The pixels of a page at a size, as the window needs them.
    pub draws: fn(usize, [u32; 2]) -> Pixels,
}

impl Window {
    pub fn with(mut memory: Memory) -> Self {
        memory.account = Some(ACCOUNT.to_owned());
        let (library, first) = Library::new(memory, Some(ACCOUNT), true);
        let mut w = Self {
            library,
            folders: BTreeMap::new(),
            notes: Vec::new(),
            new: Vec::new(),
            log: Vec::new(),
            revision: 0,
            generation: 0,
            held: Vec::new(),
            holding: false,
            loaded: BTreeMap::new(),
            answers_first: false,
            failure: LibraryError::NotReady(LibraryState::Unreachable),
            texts: BTreeMap::new(),
            hits: Vec::new(),
            more_names: false,
            views: BTreeMap::new(),
            note_log: Vec::new(),
            held_note: Vec::new(),
            holding_note: false,
            infos: BTreeMap::new(),
            page_size: |_| [1404, 1872],
            page: |_| Some(Ok(())),
            draws: |_, _| Arc::new(()),
        };
        w.folder(
            "INBOX",
            vec![dir("INBOX/a"), file("INBOX/b.note"), file("INBOX/c.pdf")],
        );
        w.folder("INBOX/a", vec![file("INBOX/a/x.note")]);
        w.folder("NOTE/Note", vec![dir("NOTE/Note/Work")]);
        w.folder("NOTE/Note/Work", vec![file("NOTE/Note/Work/Plan.note")]);
        w.notes = vec![
            note("Plan", "NOTE/Note/Work/Plan.note", NOW - MINUTE),
            note("b", "INBOX/b.note", NOW - 2 * MINUTE),
            note("List", "NOTE/Note/List.note", NOW - 3 * MINUTE),
        ];
        w.new = vec!["key of Plan".to_owned(), "key of b".to_owned()];
        w.library.set_heights(Heights {
            row: 24.0,
            card: 96.0,
            line: 36.0,
            double: 44.0,
            hit: 56.0,
            problem: 76.0,
        });
        w.run(first);
        w.act(|l| l.scrolled(0.0, 480.0));
        w
    }

    pub fn new() -> Self {
        Self::with(Memory::default())
    }

    /// With the library ready.
    pub fn ready() -> Self {
        let mut w = Self::new();
        w.bind(false);
        w
    }

    /// Ready, at `path`.
    pub fn at(path: &str) -> Self {
        let mut w = Self::ready();
        w.show(path);
        w
    }

    pub fn folder(&mut self, path: &str, entries: Vec<Entry>) {
        self.folders.insert(path.to_owned(), entries);
    }

    /// What the core sends when it binds.
    pub fn bind(&mut self, leave: bool) {
        self.state(LibraryState::Ready);
        self.relist(leave);
    }

    pub fn relist(&mut self, leave: bool) {
        self.generation += 1;
        self.hears(self.generation, leave, ACCOUNT);
    }

    /// The core bound for another account.
    pub fn leave_for(&mut self, account: &str) {
        self.generation += 1;
        self.hears(self.generation, true, account);
    }

    /// This binding of the core.
    pub fn hears(&mut self, generation: u64, leave: bool, account: &str) {
        let binding = binding(generation, account);
        self.act(|l| l.news(News::Relist { leave, binding }));
    }

    pub fn state(&mut self, state: LibraryState) {
        self.act(|l| l.news(News::State(StateView::of(state))));
    }

    pub fn show(&mut self, path: &str) {
        self.act(|l| l.show(At::Folder(path.to_owned())));
    }

    pub fn act(&mut self, act: impl FnOnce(&mut Library) -> Vec<Command>) {
        let commands = act(&mut self.library);
        self.run(commands);
    }

    /// A frame of the window after the user scrolled.
    pub fn scroll(&mut self, top: f32) {
        self.library.take_jump();
        self.act(|l| l.scrolled(top, 480.0));
    }

    pub fn run(&mut self, commands: Vec<Command>) {
        let mut waiting = commands;
        waiting.reverse();
        while let Some(command) = waiting.pop() {
            if is_of_note(&command) {
                self.note_log.push(said(&command));
                assert!(self.note_log.len() < 5_000, "it asks and asks");
                if self.holding_note {
                    self.held_note.push(command);
                } else {
                    waiting.extend(self.answer(command));
                }
                continue;
            }
            self.log.push(said(&command));
            assert!(
                self.log.len() < 5_000,
                "it asks and asks: {:?}",
                &self.log[..20]
            );
            if self.holding && !matches!(command, Command::Shown { .. }) {
                self.held.push(command);
                continue;
            }
            waiting.extend(self.answer(command));
        }
    }

    pub fn release(&mut self) {
        self.holding = false;
        let held = std::mem::take(&mut self.held);
        self.log.clear();
        for command in held {
            let next = self.answer(command);
            self.run(next);
        }
    }

    pub fn answer(&mut self, command: Command) -> Vec<Command> {
        match command {
            Command::Shown { .. } | Command::Seen { .. } | Command::EndSearch => Vec::new(),
            Command::FindNames(ask) => {
                let found = self.find(ask.text(), ask.under().unwrap_or_default());
                self.library.found_names(ask, Ok(NamesRead::new(found)))
            }
            Command::FindText(ask) => {
                let read = TextRead::new(self.hits.clone(), ask.text());
                self.library.found_text(ask, Ok(read))
            }
            Command::List(ask) => self.list(ask),
            Command::ReadNotes(ask) => {
                let new: Vec<_> = self
                    .notes
                    .iter()
                    .filter(|n| self.new.contains(&n.key))
                    .collect();
                let read = notes_read_with(&self.notes, &new, ask.paths());
                self.library.notes_read(ask, Ok(read))
            }
            Command::SeenAll(ask) => {
                self.new.clear();
                self.library.seen_all(ask, Ok(()))
            }
            Command::FirstLines(ask) => {
                let known = self.texts.get(ask.path()).cloned();
                let text = known.unwrap_or_else(|| format!("text of {}", ask.path()));
                self.library.first_lines(ask, Some(&text))
            }
            Command::CloseNote { .. } | Command::NoteRenamed { .. } | Command::DropPage { .. } => {
                Vec::new()
            }
            Command::OpenNote(ask) => {
                let known = self.views.get(ask.path()).cloned();
                let view = known.unwrap_or_else(|| Ok(self.view_of(&ask)));
                self.library.note_read(ask, view.map(NoteRead::new))
            }
            Command::ReadInfo(ask) => {
                let found = self.infos.get(ask.wanted().path).cloned();
                self.library.info_read(ask, found.unwrap_or_default())
            }
            Command::PageFile(ask) => match (self.page)(ask.index()) {
                Some(answer) => {
                    let png = Png::new([ask.index() as u8].as_slice().into());
                    let answer = answer.map(|()| png).map_err(str::to_owned);
                    self.library.page_file(ask, answer)
                }
                None => Vec::new(),
            },
            Command::DrawPage(ask) => {
                let page = usize::from(ask.png().bytes()[0]);
                let original = (self.page_size)(page);
                let size = fitted(original, ask.size(), ask.limit());
                let picture = Picture {
                    original,
                    size,
                    pixels: (self.draws)(page, size),
                };
                self.library.page_drawn(ask, Ok(picture))
            }
        }
    }

    /// The note as the store has it. One that the store does not know has no key and no text.
    fn view_of(&self, ask: &OpenAsk) -> NoteView {
        let mut stored = self.notes.iter();
        let stored = stored.find(|note| ask.stored() == Some(&note.path));
        let mut view = note_view(ask.path(), &["# One", "Two"]);
        view.key = stored.map(|note| note.key.clone());
        if stored.is_none() {
            view = pending(view);
        }
        view
    }

    /// The oldest thing that was asked for the note and waits.
    pub fn take_held(&mut self, start: &str) -> Command {
        let mut held = self.held_note.iter();
        let at = held.position(|command| said(command).starts_with(start));
        self.held_note.remove(at.expect("it waits"))
    }

    /// Answers one read of the note that waits.
    pub fn reads(&mut self, answer: Result<NoteView, &str>) {
        let Command::OpenNote(ask) = self.take_held("open") else {
            unreachable!()
        };
        let answer = answer.map(NoteRead::new).map_err(str::to_owned);
        self.act(|l| l.note_read(ask, answer));
    }

    /// What was asked for the note since the last look.
    pub fn of_note(&mut self) -> Vec<String> {
        std::mem::take(&mut self.note_log)
    }

    fn find(&self, text: &str, under: &str) -> Found {
        let folders = self.folders.iter();
        let folders = folders.filter(|(path, _)| path.starts_with(under));
        let entries = folders.flat_map(|(_, entries)| entries);
        let is_found =
            |entry: &&Entry| entry.kind == EntryKind::File && name_matches(&entry.name, text);
        Found {
            entries: entries.filter(is_found).cloned().collect(),
            more: self.more_names,
        }
    }

    /// Lists as the core does: it tells each step with an event and then answers. A page that fails
    /// is told twice.
    fn list(&mut self, ask: ListAsk) -> Vec<Command> {
        let key = ask.key().clone();
        let before = self.loaded.get(&key).cloned();
        let from = ask.cursor().map(|cursor| cursor.parse::<usize>().unwrap());
        let mut events = Vec::new();
        if let (Some(_), Some((entries, next))) = (from, &before) {
            events.push(self.event(&key, entries, next.as_deref(), None));
        }
        let answer = match self.folders.get(&key.path) {
            None => {
                if let (Some(_), Some((entries, next))) = (from, &before) {
                    events.push(self.event(&key, entries, next.as_deref(), Some(SILENT)));
                }
                Err(self.failure.clone())
            }
            Some(all) => {
                let kind = |e: &&Entry| !key.folders_only || e.kind == EntryKind::Folder;
                let all: Vec<_> = all.iter().filter(kind).cloned().collect();
                let to = (from.unwrap_or(0) + PAGE).min(all.len());
                let next = (to < all.len()).then(|| to.to_string());
                let entries = all[..to].to_vec();
                events.push(self.event(&key, &entries, next.as_deref(), None));
                let read = self.read(&key.path, &entries, next.as_deref(), None);
                self.loaded.insert(key, (entries, next));
                Ok(read)
            }
        };
        let mut commands = Vec::new();
        if self.answers_first {
            commands.extend(self.library.listed(ask, answer));
            for event in events {
                commands.extend(self.library.news(event));
            }
        } else {
            for event in events {
                commands.extend(self.library.news(event));
            }
            commands.extend(self.library.listed(ask, answer));
        }
        commands
    }

    fn event(&mut self, key: &Key, entries: &[Entry], next: Option<&str>, e: Option<&str>) -> News {
        self.revision += 1;
        News::Folder {
            folders_only: key.folders_only,
            read: self.read(&key.path, entries, next, e),
        }
    }

    fn read(
        &self,
        path: &str,
        entries: &[Entry],
        next: Option<&str>,
        e: Option<&str>,
    ) -> FolderRead {
        let mut listed = listed(path, entries.to_vec(), next, self.revision);
        listed.folder.error = e.map(str::to_owned);
        listed.folder.generation = self.generation;
        FolderRead::new(listed, &places)
    }

    /// The core tells the folder anew, for the list and for the tree.
    pub fn show_again(&mut self, path: &str) {
        for folders_only in [false, true] {
            let key = Key::new(path, folders_only);
            let entries = self.folders[path].clone();
            let entries = entries
                .into_iter()
                .filter(|e| !folders_only || e.kind == EntryKind::Folder);
            let entries: Vec<_> = entries.collect();
            self.revision += 100;
            let event = self.event(&key, &entries, None, None);
            self.act(|l| l.news(event));
        }
    }

    // Names.

    pub fn name_at(&mut self) -> Option<NameAt> {
        self.library.name_field().map(|(at, _)| at)
    }

    pub fn types(&mut self, name: &str) {
        let (_, field) = self.library.name_field().expect("a field");
        name.clone_into(&mut field.text);
    }

    /// What is in the field.
    pub fn typed(&mut self) -> Option<String> {
        let (_, field) = self.library.name_field()?;
        Some(field.text.clone())
    }

    /// The field ends so, and this is the name that goes to the jobs.
    pub fn ends(&mut self, how: End) -> Option<Named> {
        self.library.end_name(how);
        self.named()
    }

    pub fn named(&mut self) -> Option<Named> {
        let mut named = self.library.take_named();
        assert!(named.len() < 2, "one at a time");
        named.pop()
    }

    /// The core marked `key` and tells it.
    pub fn saw(&mut self, key: &str) {
        self.new.retain(|new| new != key);
        self.act(|l| l.notes_changed(&NotesChanged::default()));
    }

    pub fn names(&self) -> Vec<String> {
        let rows = self.library.rows();
        (0..rows.len())
            .map(|i| rows.path(i).unwrap().rsplit('/').next().unwrap().to_owned())
            .collect()
    }

    pub fn id(&self, name: &str) -> RowId {
        let names = self.names();
        let index = names.iter().position(|n| n == name);
        self.library
            .rows()
            .id(index.unwrap_or_else(|| panic!("{name} in {names:?}")))
            .unwrap()
    }

    pub fn click(&mut self, name: &str) {
        let id = self.id(name);
        self.act(|l| l.click(&id));
    }

    pub fn picked(&self) -> Option<&str> {
        let rows = self.library.rows();
        rows.path(rows.picked()?)
            .and_then(|path| path.rsplit('/').next())
    }

    pub fn note(&self) -> Option<&str> {
        self.library.place().note().map(|note| note.path.as_str())
    }

    pub fn instead(&self) -> Option<String> {
        self.library.list().instead.map(|instead| instead.text)
    }

    /// What was asked since the last look, without the listings that are told.
    pub fn asked(&mut self) -> Vec<String> {
        let log = std::mem::take(&mut self.log);
        log.into_iter()
            .filter(|line| !line.starts_with("shown"))
            .collect()
    }

    pub fn told(&mut self) -> Vec<String> {
        let log = std::mem::take(&mut self.log);
        log.into_iter()
            .filter(|line| line.starts_with("shown"))
            .collect()
    }
}

pub fn binding(generation: u64, account: &str) -> Binding {
    Binding {
        generation,
        account: Some(account.to_owned()),
    }
}

pub fn said(command: &Command) -> String {
    match command {
        Command::Shown { listings, bin } => {
            let mut line = "shown".to_owned();
            for l in listings {
                line += if l.folders_only { " tree:" } else { " list:" };
                line += &l.path;
            }
            if *bin { line + " bin" } else { line }
        }
        Command::List(ask) => {
            let kind = if ask.key().folders_only {
                "tree"
            } else {
                "list"
            };
            let cursor = ask
                .cursor()
                .map(|c| format!(" from {c}"))
                .unwrap_or_default();
            format!("{kind}:{}{cursor}", ask.key().path)
        }
        Command::ReadNotes(_) => "notes".to_owned(),
        Command::SeenAll(_) => "seen all".to_owned(),
        Command::Seen { key } => format!("seen {key}"),
        Command::FirstLines(ask) => format!("lines {}", ask.path()),
        Command::FindNames(ask) => format!("names {}{}", ask.text(), below(ask.under())),
        Command::FindText(ask) => format!("text {}{}", ask.text(), below(ask.under())),
        Command::EndSearch => "end".to_owned(),
        Command::OpenNote(ask) => {
            let stored = match ask.stored() {
                Some(stored) if stored == ask.path() => String::new(),
                Some(stored) => format!(" stored at {stored}"),
                None => " not stored".to_owned(),
            };
            format!("open {}{stored}", ask.path())
        }
        Command::CloseNote { path } => format!("close {path}"),
        Command::NoteRenamed { from, to } => format!("renamed {from} to {to}"),
        Command::PageFile(ask) => format!("page {} of {}", ask.index(), ask.path()),
        Command::DropPage { path, index } => format!("drop {index} of {path}"),
        Command::DrawPage(_) => "draw".to_owned(),
        Command::ReadInfo(ask) => {
            let wanted = ask.wanted();
            let entry = if wanted.entry { " on the server" } else { "" };
            let stored = wanted.stored.map(|path| format!(" stored at {path}"));
            format!("info {}{entry}{}", wanted.path, stored.unwrap_or_default())
        }
    }
}

/// Whether it is about the pages of the open note.
pub fn is_of_note(command: &Command) -> bool {
    matches!(
        command,
        Command::OpenNote(_)
            | Command::CloseNote { .. }
            | Command::NoteRenamed { .. }
            | Command::PageFile(_)
            | Command::DropPage { .. }
            | Command::DrawPage(_)
    )
}

/// A note as the core reads it, with one page for each text.
pub fn note_view(path: &str, texts: &[&str]) -> NoteView {
    let pages = texts.iter().enumerate().map(|(index, text)| PageView {
        index,
        page_id: format!("P{index}"),
        state: PageState::Done,
        markdown: (*text).to_owned(),
        blocks: vec![BlockView {
            id: format!("b{index}"),
            text: (*text).to_owned(),
        }],
        landscape: false,
    });
    NoteView {
        key: Some("k1".to_owned()),
        md5: Some("m1".to_owned()),
        path: path.to_owned(),
        title: title_of(path),
        catching_up: false,
        pages: pages.collect(),
    }
}

/// The same before the OCR read it.
pub fn pending(mut view: NoteView) -> NoteView {
    view.catching_up = true;
    for page in &mut view.pages {
        page.state = PageState::Pending;
        page.markdown.clear();
        page.blocks.clear();
    }
    view
}

fn below(under: Option<&str>) -> String {
    under
        .map(|path| format!(" below {path}"))
        .unwrap_or_default()
}

pub fn folder(path: &str) -> At {
    At::Folder(path.to_owned())
}

pub const SILENT: &str = "The server does not answer.";
