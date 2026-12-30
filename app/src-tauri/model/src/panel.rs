//! The small window under the menu bar icon: one look tells whether all is well, what needs the
//! user and what is new.
//!
//! [`view`] turns what the app knows into a [`PanelView`]. Its texts are short and in one line each,
//! whatever came from outside.

use notedown_app_core::config::Mode;
use notedown_app_core::notes::{NOTES_NOT_READ, ReadNew};
use notedown_app_core::process::ChildKind;
use notedown_app_core::status::{Attention, Connection, Status};
use notedown_app_core::supervisor::ChildState;
use notedown_app_core::update::UpdateState;

use crate::SettingsPage;
use crate::text::{Handwriting, count, grouped, one_line};
use crate::time::{DAY, LocalTime, Said, ago, day};

pub const QUIT_QUESTION: &str =
    "The Supernote cannot sync while Notedown is not running. Quit anyway?";

/// How many new notes are shown; the rest is "N more".
pub const NOTES_SHOWN: usize = 5;
/// How many agents that are behind are shown.
pub const AGENTS_SHOWN: usize = 3;

/// The most characters of what comes from outside: a name that gets one line of the window, and an
/// error that gets a few.
const NAME: usize = 200;
const AGENT: usize = 60;
const ERROR: usize = 400;

const LOOKING: &str = "Looking at the status...";

/// What a person asked for in the small window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// The question before Quit was answered with Cancel, or with Escape.
    CancelQuit,
    /// Quit, without asking again.
    Quit,
    /// The note about the reset settings file was read.
    DismissReset,
    /// Settings at a page, or as they were with `None`.
    OpenSettings(Option<SettingsPage>),
    /// Start this child now and do not touch the other one.
    TryAgain(ChildKind),
    /// Ask the server again now.
    CheckAgain,
    /// Show the menu with the times of a pause.
    PauseMenu,
    ResumeOcr,
    /// Read the new notes again.
    ReadNotes,
    /// The note at this wire path, with New as its list.
    OpenNote(String),
    /// The library at New.
    OpenNewNotes,
    /// The library as it was.
    OpenLibrary,
    /// Close the small window.
    Close,
}

/// An action that did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub action: Action,
    pub reason: String,
}

/// One new note as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewNote {
    /// The name of the note that stays when it is moved.
    pub key: String,
    pub path: String,
    pub title: String,
    /// "Work / 2026". The folder of all notes is left out, so it is empty for a note right in it.
    pub folder: String,
    /// The whole path for people: "Note / Work / Plan".
    pub place: String,
    /// The first words of its text.
    pub text: Option<Handwriting>,
    pub changed_ms: u64,
}

/// The new notes, as far as the window needs them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewNotes {
    pub first: Vec<NewNote>,
    /// How many there are after `first`.
    pub more: usize,
    /// Why notes are missing or old: the last read left some out, or it failed and the notes are the
    /// ones from before.
    pub not_read: Option<String>,
}

impl NewNotes {
    /// The new notes `all`, newest first as the core gives them. `first_lines` reads the first lines
    /// of the note at a path and is asked only for the notes that show. It reads files: call this on
    /// a worker.
    pub fn read(read: &ReadNew, mut first_lines: impl FnMut(&str) -> Option<String>) -> Self {
        let all = &read.notes;
        let first = all.iter().take(NOTES_SHOWN).map(|note| {
            let text = first_lines(&note.path).map(|text| beside(&text));
            let title = one_line(&note.title, NAME);
            let folders = folders_of(&note.path);
            let known = folders.strip_prefix(&[HOME]).unwrap_or(&folders);
            let mut place = one_line(&folders.join(" / "), NAME);
            if !place.is_empty() {
                place += " / ";
            }
            place += &title;
            NewNote {
                key: note.key.clone(),
                path: note.path.clone(),
                title,
                folder: one_line(&known.join(" / "), NAME),
                place,
                text: text.filter(|text| !text.is_empty()).map(Handwriting::new),
                changed_ms: note.changed_ms.try_into().unwrap_or(0),
            }
        });
        Self {
            first: first.collect(),
            more: all.len().saturating_sub(NOTES_SHOWN),
            not_read: read.not_read.as_deref().map(reason_of),
        }
    }

    /// The same notes after a read that failed as a whole, with the `reason` the core gave. After a
    /// change of the account start with `NewNotes::default()` instead, so that no note of the old one
    /// stays.
    #[must_use]
    pub fn read_failed(self, reason: &str) -> Self {
        Self {
            not_read: Some(reason_of(reason)),
            ..self
        }
    }
}

/// Why notes could not be read, never without words.
fn reason_of(reason: &str) -> String {
    let reason = one_line(reason, ERROR);
    if reason.is_empty() {
        NOTES_NOT_READ.to_owned()
    } else {
        reason
    }
}

/// The lines of a text in one line, with a dot between them.
fn beside(text: &str) -> String {
    let lines = text.lines().map(|line| one_line(line, NAME));
    // More lines than letters do not fit anyway.
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).take(NAME).collect();
    one_line(&lines.join(" \u{b7} "), NAME)
}

/// The folder of all notes, as the library names it.
const HOME: &str = "Note";

/// The folders of the device as the library names them. The rest of a path keeps its names.
const ROOTS: [(&str, &str); 6] = [
    ("NOTE/Note", HOME),
    ("DOCUMENT/Document", "Document"),
    ("INBOX", "Inbox"),
    ("EXPORT", "Export"),
    ("SCREENSHOT", "Screenshot"),
    ("NOTE/MyStyle", "MyStyle"),
];

/// The folders of the note at a wire path: "Note", "Work". Empty without one.
fn folders_of(path: &str) -> Vec<&str> {
    let Some((folder, _)) = path.rsplit_once('/') else {
        return Vec::new();
    };
    let root = ROOTS.iter().find_map(|(root, name)| {
        let rest = folder.strip_prefix(root)?;
        (rest.is_empty() || rest.starts_with('/')).then_some((*name, rest))
    });
    let (name, rest) = root.unwrap_or(("", folder));
    let parts = std::iter::once(name).chain(rest.split('/'));
    parts.filter(|part| !part.is_empty()).collect()
}

/// Everything the window depends on.
///
/// Make a new view when one of these changes, at [`PanelView::next_change_ms`], and also when the Mac
/// woke, its clock was set, or the user chose another time zone or region: the words of the times
/// come from these, and nobody tells the view. A window that is hidden needs no view.
#[derive(Clone, Copy, Debug)]
pub struct Known<'a> {
    /// `None` until the first status is there.
    pub status: Option<&'a Status>,
    /// The version of [`ready_version`].
    pub update: Option<&'a str>,
    /// The answer of the newest read for the account of now. Reads run on a worker and can overtake
    /// each other: drop an answer when a later one is there already, or when the account changed
    /// since it was asked for.
    pub notes: &'a NewNotes,
    /// The app was asked to quit and has to ask first.
    pub quit_asked: bool,
    /// What the user asked for and what is still going on. Keep an action in here until its answer
    /// is there, and for [`Action::ReadNotes`] until the new `notes` are: its button is busy for so
    /// long and cannot be pressed again.
    pub running: &'a [Action],
    /// The last action that failed. It stays in the window until the caller forgets it: when the
    /// window closes, and when the next action starts.
    pub failed: Option<&'a Failed>,
}

/// How a line stands: fine, waits or works, a problem, or off and not there yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Fine,
    Waits,
    Problem,
    Off,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub text: &'static str,
    /// What it says while its action runs.
    pub busy_text: &'static str,
    pub busy: bool,
    pub action: Action,
}

/// One thing the window says about the state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// A name that stays while the words change.
    pub id: &'static str,
    pub mark: Mark,
    pub title: String,
    /// On the right of the title: when it was.
    pub when: Option<String>,
    pub text: Option<String>,
    pub buttons: Vec<Button>,
    /// Why the last press of one of its buttons did not work.
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRow {
    pub key: String,
    pub path: String,
    pub title: String,
    pub folder: String,
    /// Where the note is, with its title, for the tooltip.
    pub place: String,
    pub text: Option<Handwriting>,
    pub when: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotesPart {
    pub rows: Vec<NoteRow>,
    /// "7 more", opens New.
    pub more: Option<String>,
}

/// The small window, from top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelView {
    pub quit_asked: bool,
    /// The note about the settings, the problems by rank, the notes that could not be read, then
    /// what works or is not there yet, or "All in sync".
    pub entries: Vec<Entry>,
    /// The last sync in one quiet line, when something else stands on top.
    pub synced: Option<String>,
    /// The agents with notes to read: "Claude: 3 notes behind".
    pub agents: Vec<String>,
    /// "2 more agents are behind", opens Settings at Agents.
    pub more_agents: Option<String>,
    /// "Notedown 0.5.0 is ready", opens About.
    pub update: Option<String>,
    pub notes: Option<NotesPart>,
    pub library: bool,
    pub pause: Pause,
    /// What VoiceOver reads out when it changes: the title on top and the last failure. It has no
    /// times and no counts, so it changes only when something happened.
    pub live: String,
    /// When the next word changes only because time passes. Make the view again then, and not
    /// before.
    pub next_change_ms: Option<u64>,
}

/// The pause icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    /// Not there: paused already, or not set up.
    Hidden,
    Offered,
    /// Turned off, with the reason for its tooltip.
    Off(&'static str),
}

impl PanelView {
    /// Every text that came from outside or can have letters of any script. Give them to
    /// `fonts::ensure` on the worker before the window draws them.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let entries = self.entries.iter().flat_map(|entry| {
            let more = [&entry.when, &entry.text, &entry.failed];
            std::iter::once(&entry.title).chain(more.into_iter().flatten())
        });
        let lines = [&self.synced, &self.more_agents, &self.update];
        let notes = self.notes.iter().flat_map(|notes| {
            let rows = notes.rows.iter().flat_map(|row| {
                let text = row.text.as_ref().map(Handwriting::as_str);
                [row.title.as_str(), &row.folder, &row.place, &row.when]
                    .into_iter()
                    .chain(text)
            });
            rows.chain(notes.more.as_deref())
        });
        entries
            .chain(lines.into_iter().flatten())
            .chain(&self.agents)
            .map(String::as_str)
            .chain(notes)
    }
}

/// The version that waits to be installed. `remembered` is the one that was found in an earlier run
/// or before the check that runs now; the caller forgets it once it is installed.
pub fn ready_version<'a>(state: &'a UpdateState, remembered: Option<&'a str>) -> Option<&'a str> {
    match state {
        UpdateState::Found { version, .. } | UpdateState::InstallFailed { version, .. } => {
            Some(version)
        }
        UpdateState::Installing { .. } | UpdateState::UpToDate => None,
        // A check that runs or got no answer says nothing new.
        UpdateState::Idle | UpdateState::Checking | UpdateState::Failed { .. } => remembered,
    }
}

/// What the small window shows at `now_ms`.
pub fn view(known: &Known<'_>, now_ms: u64, local: &dyn LocalTime) -> PanelView {
    let mut times = Times {
        now_ms,
        local,
        next_ms: None,
    };
    let mut view = PanelView {
        quit_asked: known.quit_asked,
        entries: Vec::new(),
        synced: None,
        agents: Vec::new(),
        more_agents: None,
        update: None,
        notes: None,
        library: true,
        pause: Pause::Off(LOOKING),
        live: String::new(),
        next_change_ms: None,
    };
    if let Some(status) = known.status {
        view.entries.extend(reset_note(status));
        if status.setup.mode == Mode::NotSet || !status.setup.ready {
            view.entries.push(set_up(status));
            view.library = false;
            view.pause = Pause::Hidden;
            presses(&mut view.entries, known);
            view.live = live(&view.entries);
            return view;
        }
        view.entries.extend(problems(status, &mut times));
        view.entries.extend(notes_not_read(known.notes));
        view.entries.extend(lines(status));
        presses(&mut view.entries, known);
        last_sync(&mut view, status, &mut times);
        (view.agents, view.more_agents) = agents(status);
        view.pause = pause(status);
    } else {
        view.entries.extend(notes_not_read(known.notes));
        view.entries.push(Entry::new("looking", Mark::Off, LOOKING));
        presses(&mut view.entries, known);
    }
    view.update = known
        .update
        .map(|version| format!("Notedown {} is ready", one_line(version, AGENT)));
    view.notes = notes_part(known, &mut times);
    view.live = live(&view.entries);
    view.next_change_ms = times.next_ms;
    view
}

/// Says times and keeps the first moment at which one of them changes.
struct Times<'a> {
    now_ms: u64,
    local: &'a dyn LocalTime,
    next_ms: Option<u64>,
}

impl Times<'_> {
    fn say(&mut self, said: Said) -> String {
        self.next_ms = self.next_ms.into_iter().chain(said.until_ms).min();
        said.text
    }

    fn ago(&mut self, at_ms: u64) -> String {
        self.say(ago(at_ms, self.now_ms, self.local))
    }

    fn day(&mut self, at_ms: u64) -> String {
        self.say(day(at_ms, self.now_ms, self.local))
    }

    /// The whole days since a sync that the core calls old. It does so only after [`OLD_SYNC`], so
    /// with fewer days the clock was set back.
    fn days_of_old_sync(&mut self, at_ms: u64) -> u64 {
        let days = (self.now_ms.saturating_sub(at_ms) / DAY).max(OLD_SYNC);
        let until_ms = at_ms.saturating_add((days + 1) * DAY);
        self.next_ms = self.next_ms.into_iter().chain([until_ms]).min();
        days
    }
}

/// The days after which the core calls the last sync old.
const OLD_SYNC: u64 = 7;

impl Entry {
    fn new(id: &'static str, mark: Mark, title: impl Into<String>) -> Self {
        Self {
            id,
            mark,
            title: title.into(),
            when: None,
            text: None,
            buttons: Vec::new(),
            failed: None,
        }
    }

    fn text(mut self, text: &str) -> Self {
        self.text = Some(one_line(text, ERROR)).filter(|text| !text.is_empty());
        self
    }

    /// The first sentence of `words` as the title, and the rest below it.
    fn of_words(id: &'static str, mark: Mark, words: &str) -> Self {
        let words = one_line(words, ERROR);
        match words.split_once(". ") {
            Some((title, rest)) => Self::new(id, mark, title).text(rest),
            None => Self::new(id, mark, words.trim_end_matches('.')),
        }
    }

    fn button(self, text: &'static str, action: Action) -> Self {
        self.slow_button(text, text, action)
    }

    /// A button whose action takes a while.
    fn slow_button(mut self, text: &'static str, busy_text: &'static str, action: Action) -> Self {
        self.buttons.push(Button {
            text,
            busy_text,
            busy: false,
            action,
        });
        self
    }
}

fn reset_note(status: &Status) -> Option<Entry> {
    let note = status.setup.note.as_deref()?;
    let entry = Entry::of_words("reset", Mark::Waits, note);
    Some(entry.button("OK", Action::DismissReset))
}

/// The title says it all, unless only the account is missing.
fn set_up(status: &Status) -> Entry {
    let line = match status.setup.mode {
        Mode::NotSet => "",
        _ => status.setup.line.as_deref().unwrap_or_default(),
    };
    Entry::new("set up", Mark::Off, "Set up Notedown")
        .text(line)
        .button("Set up", Action::OpenSettings(Some(SettingsPage::Setup)))
}

/// The problems in the order in which they help each other: without the login or the server nothing
/// else works.
const RANKS: [Attention; 6] = [
    Attention::TokenRefused,
    Attention::ServerBackoff,
    Attention::ServerUnreachable,
    Attention::PipelineBackoff,
    Attention::OcrError,
    Attention::OldSync,
];

fn problems(status: &Status, times: &mut Times<'_>) -> Vec<Entry> {
    let there = |problem: &&Attention| status.attention.contains(*problem);
    let ranked = RANKS.iter().filter(there);
    ranked.map(|p| problem(*p, status, times)).collect()
}

fn problem(problem: Attention, status: &Status, times: &mut Times<'_>) -> Entry {
    let new = |id, title| Entry::new(id, Mark::Problem, title);
    let show = |page| Action::OpenSettings(Some(page));
    let try_again =
        |entry: Entry, child| entry.slow_button("Try Again", "Starting", Action::TryAgain(child));
    match problem {
        Attention::TokenRefused => new("token refused", "The server refused the login")
            .button("Log In", show(SettingsPage::Account)),
        Attention::ServerBackoff => {
            let entry = new("server stopped", "The server has stopped").text(&status.server.line);
            try_again(entry, ChildKind::Server)
        }
        Attention::ServerUnreachable => new("server silent", "The server does not answer")
            // On another machine the line has its address. On this Mac it says the same again.
            .text(match status.server.state {
                None => &status.server.line,
                Some(_) => "",
            })
            .slow_button("Check Again", "Checking", Action::CheckAgain)
            .button("Show Server", show(SettingsPage::Server)),
        Attention::PipelineBackoff => {
            let entry = new("ocr stopped", "The OCR has stopped").text(&status.pipeline.line);
            try_again(entry, ChildKind::Pipeline)
        }
        Attention::OcrError => {
            let (mut entry, button) = if status.ocr.token_refused {
                let entry = Entry::of_words("ocr failed", Mark::Problem, &status.ocr.line);
                (entry, "Connect Again")
            } else {
                let why = status.ocr.last_error.as_ref().map_or("", |e| &e.text);
                let entry = new("ocr failed", "The last OCR pass failed").text(why);
                (entry, "Show OCR")
            };
            entry.when = status.ocr.last_error.as_ref().map(|e| times.ago(e.at_ms));
            entry.button(button, show(SettingsPage::Ocr))
        }
        Attention::OldSync => {
            let at_ms = status.device.last_sync_ms.unwrap_or(times.now_ms);
            let days = times.days_of_old_sync(at_ms);
            Entry::new(
                "old sync",
                Mark::Problem,
                format!("No sync for {}", count(days, "day", "days")),
            )
            .button("Show Supernote", show(SettingsPage::Supernote))
        }
    }
}

/// The new notes could not be read. Nobody can say then that all is well.
fn notes_not_read(notes: &NewNotes) -> Option<Entry> {
    let why = notes.not_read.as_deref()?;
    let entry = Entry::of_words("notes not read", Mark::Problem, why);
    Some(entry.slow_button("Try Again", "Reading", Action::ReadNotes))
}

/// What VoiceOver reads out, see [`PanelView::live`].
fn live(entries: &[Entry]) -> String {
    let Some(first) = entries.first() else {
        return String::new();
    };
    let title = match first.id {
        // Each page and each day would be read out.
        "reading" => "Reading pages",
        "waiting" => "Pages are waiting",
        "old sync" => "No sync for days",
        "paused" => "OCR paused",
        _ => &first.title,
    };
    let mut said = vec![title];
    for entry in entries {
        if entry.id == "failed" {
            if first.id != entry.id {
                said.push(&entry.title);
            }
            said.extend(entry.text.as_deref());
        }
        said.extend(entry.failed.as_deref());
    }
    format!("Notedown: {}", said.join(". "))
}

fn has(status: &Status, problems: &[Attention]) -> bool {
    problems.iter().any(|p| status.attention.contains(p))
}

/// What works now or is not there yet, without the problems. Empty when all is well. What says the
/// same as a line above it is left out: Stop stops the server and the OCR.
fn lines(status: &Status) -> Vec<Entry> {
    let mut lines: Vec<Entry> = Vec::new();
    let all = [server_line(status), device_line(status), ocr_line(status)];
    for line in all.into_iter().flatten() {
        let said = line.text.is_some() && lines.iter().any(|above| above.text == line.text);
        if !said {
            lines.push(line);
        }
    }
    lines
}

/// The line of a child that does not run. The core's words about another Notedown name a button
/// that is not in this window.
fn child_entry(id: &'static str, label: &str, state: Option<&ChildState>, line: &str) -> Entry {
    if matches!(state, Some(ChildState::Outside { .. })) {
        return Entry::new(id, Mark::Off, "Notedown runs outside the app")
            .text("Stop it there, then press Start in Settings > Server.")
            .button(
                "Show Server",
                Action::OpenSettings(Some(SettingsPage::Server)),
            );
    }
    Entry::new(id, state.map_or(Mark::Off, child_mark), label).text(line)
}

fn child_mark(state: &ChildState) -> Mark {
    match state {
        ChildState::Starting | ChildState::Stopping => Mark::Waits,
        _ => Mark::Off,
    }
}

/// Whether the server says something of its own. While it runs it does not.
fn server_talks(status: &Status) -> bool {
    match &status.server.state {
        Some(state) => !matches!(state, ChildState::Running { .. }),
        // On another machine only the words tell it.
        None => !status.server.line.starts_with("Runs on "),
    }
}

fn server_line(status: &Status) -> Option<Entry> {
    let problems = [Attention::ServerBackoff, Attention::ServerUnreachable];
    if has(status, &problems) || !server_talks(status) {
        return None;
    }
    let state = status.server.state.as_ref();
    Some(child_entry("server", "Server", state, &status.server.line))
}

fn device_line(status: &Status) -> Option<Entry> {
    let Some(line) = &status.device.line else {
        let syncing = Entry::new("syncing", Mark::Waits, "Syncing now");
        return status.device.syncing.then_some(syncing);
    };
    // Without the server nobody knows about the Supernote, and the line of the server is enough.
    let waits = !matches!(
        status.server.state,
        None | Some(ChildState::Running { .. } | ChildState::Outside { .. })
    );
    let unknown = matches!(
        status.connection,
        Connection::Unknown | Connection::Unreachable
    );
    let server = server_talks(status) || has(status, &[Attention::ServerUnreachable]);
    if (server && (waits || unknown)) || has(status, &[Attention::TokenRefused]) {
        return None;
    }
    Some(Entry::new("supernote", Mark::Off, "Supernote").text(line))
}

fn ocr_line(status: &Status) -> Option<Entry> {
    let ocr = &status.ocr;
    if ocr.paused {
        let entry = Entry::new("paused", Mark::Off, one_line(&ocr.line, NAME));
        return Some(entry.slow_button("Resume", "Resuming", Action::ResumeOcr));
    }
    if has(status, &[Attention::PipelineBackoff]) {
        return None;
    }
    let state = &status.pipeline.state;
    if !matches!(state, ChildState::Running { .. } | ChildState::NotConnected) {
        let line = &status.pipeline.line;
        return Some(child_entry("ocr", "OCR", Some(state), line));
    }
    let left = ocr.queued + ocr.pending;
    if let Some(work) = &ocr.in_work {
        // The page in work is not always among the ones that are left.
        let title = format!("Reading {}", count(left.max(1), "page", "pages"));
        let note = one_line(&work.note, NAME);
        let page = format!(
            "{note}, page {} of {}",
            grouped(work.page),
            grouped(work.pages)
        );
        return Some(Entry::new("reading", Mark::Waits, title).text(&page));
    }
    if has(status, &[Attention::OcrError]) {
        return None;
    }
    let title = if left > 0 {
        format!("{} waiting", count(left, "page", "pages"))
    } else if ocr.waiting > 0 {
        let pages = count(ocr.waiting, "page waits", "pages wait");
        format!("{pages} for the note to settle")
    } else {
        return (!ocr.facts).then(|| Entry::new("ocr", Mark::Off, "OCR").text(&ocr.line));
    };
    Some(Entry::new("waiting", Mark::Waits, title))
}

/// "All in sync", or the last sync in small below what stands above it. Nothing when a line or a
/// problem says something about the Supernote already.
fn last_sync(view: &mut PanelView, status: &Status, times: &mut Times<'_>) {
    let device = &status.device;
    let said = device.line.is_some() || device.syncing || has(status, &[Attention::OldSync]);
    let Some(at_ms) = device.last_sync_ms.filter(|_| !said) else {
        return;
    };
    let when = times.ago(at_ms);
    if view.entries.is_empty() {
        let mut entry = Entry::new("in sync", Mark::Fine, "All in sync");
        entry.when = Some(when);
        view.entries.push(entry);
    } else {
        view.synced = Some(format!("Supernote synced {when}"));
    }
}

/// Marks the buttons whose action runs, and puts the last failure where it belongs.
fn presses(entries: &mut Vec<Entry>, known: &Known<'_>) {
    for button in entries.iter_mut().flat_map(|entry| &mut entry.buttons) {
        button.busy = known.running.contains(&button.action);
    }
    let Some(failed) = known.failed else {
        return;
    };
    let reason = one_line(&failed.reason, ERROR);
    let pressed = |entry: &&mut Entry| entry.buttons.iter().any(|b| b.action == failed.action);
    let line = entries.iter_mut().find(pressed);
    let has_line = line.is_some();
    // Without a reason there is nothing to put below the button, but it did not work.
    if let Some(entry) = line
        && !reason.is_empty()
    {
        entry.failed = Some(reason);
        return;
    }
    let title = match failed.action {
        // Their line is gone, so what they were for is over.
        Action::TryAgain(_)
        | Action::CheckAgain
        | Action::ResumeOcr
        | Action::DismissReset
        | Action::ReadNotes
            if !has_line =>
        {
            return;
        }
        Action::PauseMenu => "The OCR was not paused",
        _ => "That did not work",
    };
    let entry = Entry::new("failed", Mark::Problem, title).text(&reason);
    let above = |entry: &Entry| matches!(entry.id, "reset") || entry.mark == Mark::Problem;
    let at = entries.iter().take_while(|entry| above(entry)).count();
    entries.insert(at, entry);
}

fn agents(status: &Status) -> (Vec<String>, Option<String>) {
    let behind = status
        .agents
        .iter()
        .filter(|a| a.notes_behind > 0 || a.more);
    let mut lines: Vec<_> = behind
        .map(|agent| {
            let behind = match (agent.notes_behind, agent.more) {
                (0, _) => "More notes behind".to_owned(),
                (n, true) => format!("{}+\u{a0}notes behind", grouped(n)),
                (n, false) => format!("{} behind", count(n, "note", "notes")),
            };
            format!("{}: {behind}", one_line(&agent.name, AGENT))
        })
        .collect();
    let more = lines.len().saturating_sub(AGENTS_SHOWN) as u64;
    let more = (more > 0).then(|| {
        let agents = count(more, "more agent is", "more agents are");
        format!("{agents} behind")
    });
    lines.truncate(AGENTS_SHOWN);
    (lines, more)
}

fn pause(status: &Status) -> Pause {
    match status.pipeline.state {
        _ if status.ocr.paused => Pause::Hidden,
        ChildState::NotConnected => Pause::Off("The OCR is not connected yet"),
        ChildState::Outside { .. } => Pause::Off("Notedown runs outside the app"),
        _ => Pause::Offered,
    }
}

fn notes_part(known: &Known<'_>, times: &mut Times<'_>) -> Option<NotesPart> {
    let notes = known.notes;
    if notes.first.is_empty() {
        return None;
    }
    let rows = notes.first.iter().map(|note| NoteRow {
        key: note.key.clone(),
        path: note.path.clone(),
        title: note.title.clone(),
        folder: note.folder.clone(),
        place: note.place.clone(),
        text: note.text.clone(),
        when: times.day(note.changed_ms),
    });
    Some(NotesPart {
        rows: rows.collect(),
        more: (notes.more > 0).then(|| count(notes.more as u64, "more", "more")),
    })
}
