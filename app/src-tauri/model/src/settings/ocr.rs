//! The page OCR: its queue and the pause, the login of the OCR, the Markdown folder and how long the model
//! stays in memory. The files of the model are in [`super::model_files`].

use std::path::PathBuf;

use notedown_app_core::config::{AppConfig, Mode};
use notedown_app_core::login::Password;
use notedown_app_core::menu_model::{TrayEntry, pause_choice, pause_items};
use notedown_app_core::pause::PauseChoice;
use notedown_app_core::state::NEEDS_ACCOUNT;
use notedown_app_core::status::Status;
use notedown_app_core::supervisor::ChildState;

use super::{Ask, DID_NOT_WORK, Row, Settings, Tone};
use crate::panel::{self, Mark, Pause};
use crate::text::{ERROR, NAME, one_line, silent};
use crate::time::{Times, alone};

const LOOKING: &str = "Looking at the status...";
/// Instead of the text of the pipeline, which names a command of the terminal: the page can connect again.
pub(super) const REFUSED: &str = "The server no longer accepts the OCR's login.";
pub(super) const RECONNECT: &str = "The server no longer accepts the OCR's login. This happens after a password \
                         change. Enter the password to connect again.";
const CONNECTED: &str = "The OCR on this Mac is connected to the server.";

const FOLDER_NOTE: &str = "Notedown writes the Markdown of your notes here.";

pub const IDLE_NOTE: &str = "Notedown unloads the OCR model after this long without new pages. It \
                             loads again for the next page.";
/// The times after which the memory can be free, in minutes.
const IDLE: [(u32, &str); 4] = [(1, "1 min"), (5, "5 min"), (15, "15 min"), (60, "1 hour")];

pub fn idle_options() -> [&'static str; 4] {
    IDLE.map(|(_, name)| name)
}

/// The entries of the menu "Pause OCR", as in the menu bar.
pub fn pauses() -> Vec<(String, PauseChoice)> {
    let entries = pause_items().into_iter();
    let choices = entries.filter_map(|entry| match entry {
        TrayEntry::Item { id, text, .. } => Some((text, pause_choice(&id)?)),
        TrayEntry::Submenu { .. } | TrayEntry::Separator => None,
    });
    choices.collect()
}

pub enum OcrAsk {
    Pause(PauseChoice),
    Resume,
    /// Connects the OCR again, which lost its login.
    Connect(Password),
    /// The Markdown goes here from now on.
    SetFolder(PathBuf),
    ShowFolder,
    /// The minutes until the memory is free.
    SetIdle(u32),
}

/// What came of an [`OcrAsk`]. The errors are for the user.
pub enum OcrAnswer {
    Paused(Result<(), String>),
    Resumed(Result<(), String>),
    Connected(Result<(), String>),
    FolderSet(Result<(), String>),
    FolderShown(Result<(), String>),
    Idle(Result<(), String>),
}

impl OcrAsk {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Pause(_) => "Pause",
            Self::Resume => "Resume",
            Self::Connect(_) => "Connect",
            Self::SetFolder(_) => "SetFolder",
            Self::ShowFolder => "ShowFolder",
            Self::SetIdle(_) => "SetIdle",
        }
    }

    pub(super) fn lost(&self) -> OcrAnswer {
        let answer = match self {
            Self::Pause(_) => OcrAnswer::Paused,
            Self::Resume => OcrAnswer::Resumed,
            Self::Connect(_) => OcrAnswer::Connected,
            Self::SetFolder(_) => OcrAnswer::FolderSet,
            Self::ShowFolder => OcrAnswer::FolderShown,
            Self::SetIdle(_) => OcrAnswer::Idle,
        };
        answer(Err(DID_NOT_WORK.to_owned()))
    }
}

impl OcrAnswer {
    pub(super) fn texts(&self) -> Vec<&str> {
        let (Self::Paused(answer)
        | Self::Resumed(answer)
        | Self::Connected(answer)
        | Self::FolderSet(answer)
        | Self::FolderShown(answer)
        | Self::Idle(answer)) = self;
        answer
            .as_ref()
            .err()
            .map(String::as_str)
            .into_iter()
            .collect()
    }
}

/// What the page says of the status.
#[derive(Clone, PartialEq, Eq)]
pub struct Queue {
    line: String,
    pub is_paused: bool,
    /// Whether a pause can begin.
    pub pause: Pause,
    pub in_work: Option<Row>,
    pub last_error: Option<Row>,
    /// The OCR lost its login to the server on another machine.
    pub reconnects: bool,
    /// Why the pipeline does not write into the Markdown folder.
    folder_refused: Option<String>,
}

silent!(Queue, Ocr);

impl Queue {
    pub(super) fn new(status: &Status, config: &AppConfig, times: &mut Times<'_>) -> Self {
        let ocr = &status.ocr;
        let in_work = ocr.in_work.as_ref().map(|work| {
            let place = format!("Page {} of {}", work.page, work.pages);
            let row = Row::new("Page in work").value(&place);
            row.note(&one_line(&work.path, NAME))
        });
        let last_error = ocr.last_error.as_ref().map(|error| {
            let text = match ocr.token_refused {
                true => REFUSED.to_owned(),
                false => one_line(&error.text, ERROR),
            };
            let when = alone(&times.ago(error.at_ms));
            let row = Row::new("Last error").note(&text).value(&when);
            row.mark(Mark::Problem)
        });
        let refused = ocr.token_refused && status.existing.pipeline;
        Self {
            line: one_line(&ocr.line, ERROR),
            is_paused: ocr.paused,
            pause: panel::pause(status),
            in_work,
            last_error,
            reconnects: refused && config.mode == Mode::Remote,
            folder_refused: folder_refused(&status.pipeline.state),
        }
    }

    pub(super) fn texts(&self) -> impl Iterator<Item = &String> {
        let rows = self.in_work.iter().chain(&self.last_error);
        rows.flat_map(Row::texts)
            .chain([&self.line])
            .chain(&self.folder_refused)
    }
}

/// What the pipeline says of its Markdown folder, or of one in its own config: it looks at those too.
/// `None` for any other error.
fn folder_refused(state: &ChildState) -> Option<String> {
    let ChildState::Backoff { last_error, .. } = state else {
        return None;
    };
    let text = one_line(last_error, ERROR);
    let text = text.strip_prefix("error:").unwrap_or(&text).trim_start();
    let without = |start: &str| text.strip_prefix(start).unwrap_or(text).trim_start();
    if text.contains("--markdown-dir") {
        let why = without("invalid --markdown-dir:");
        return Some(format!("The pipeline refused this folder: {why}"));
    }
    text.contains("markdown_dirs").then(|| {
        let why = without("invalid markdown_dirs:");
        format!("The pipeline refused a Markdown folder of its own config: {why}")
    })
}

/// The row of the Markdown folder.
pub struct Markdown {
    /// `None` without an account.
    pub path: Option<String>,
    pub note: (String, Tone),
    /// Whether another one can be chosen and this one shown.
    pub is_on: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Switch {
    Pause,
    Resume,
}

#[derive(Default)]
pub struct Ocr {
    /// The pause or its end that runs.
    switches: Option<Switch>,
    /// Why the last one did not work.
    not_switched: Option<(Switch, String)>,
    connects: bool,
    connected: Option<(String, Tone)>,
    /// What connects now is for a server from before, so its answer says nothing here.
    is_for_another: bool,
    saves_folder: bool,
    /// Why the folder was not saved or not shown.
    folder_problem: Option<String>,
    /// The minutes that are being saved.
    idle: Option<u32>,
    idle_problem: Option<String>,
}

impl Ocr {
    /// What runs goes on.
    pub(super) fn opened(&mut self) {
        self.not_switched = None;
        self.connected = None;
        self.folder_problem = None;
        self.idle_problem = None;
    }

    /// Another account has another folder.
    pub(super) fn another_account(&mut self) {
        self.folder_problem = None;
        self.connected = None;
    }

    /// Another server knows nothing of the last try to connect.
    pub(super) fn another_place(&mut self) {
        self.connected = None;
        self.is_for_another = self.connects;
    }

    /// A pause begins or ends.
    pub fn is_pausing(&self) -> bool {
        self.switches.is_some()
    }

    pub fn connects(&self) -> bool {
        self.connects
    }

    /// What the last try to connect did.
    pub(super) fn connected(&self) -> Option<(&str, Tone)> {
        let last = self.connected.as_ref();
        last.map(|(text, tone)| (text.as_str(), *tone))
    }

    pub fn saves_folder(&self) -> bool {
        self.saves_folder
    }

    pub fn idle_note(&self) -> (&str, Tone) {
        match &self.idle_problem {
            Some(why) => (why, Tone::Bad),
            None => (IDLE_NOTE, Tone::Plain),
        }
    }

    fn switched(&mut self, switch: Switch, answer: Result<(), String>) {
        self.switches = None;
        self.not_switched = answer.err().map(|why| (switch, why));
    }

    pub(super) fn answer(&mut self, answer: OcrAnswer) {
        match answer {
            OcrAnswer::Paused(answer) => self.switched(Switch::Pause, answer),
            OcrAnswer::Resumed(answer) => self.switched(Switch::Resume, answer),
            OcrAnswer::Connected(answer) => {
                self.connects = false;
                let is_own = !std::mem::take(&mut self.is_for_another);
                self.connected = is_own.then(|| match answer {
                    Ok(()) => (CONNECTED.to_owned(), Tone::Fine),
                    Err(why) => (why, Tone::Bad),
                });
            }
            OcrAnswer::FolderSet(answer) => {
                self.saves_folder = false;
                self.folder_problem = answer.err();
            }
            OcrAnswer::FolderShown(answer) => self.folder_problem = answer.err(),
            OcrAnswer::Idle(answer) => {
                self.idle = None;
                self.idle_problem = answer.err();
            }
        }
    }
}

impl Settings {
    /// What the OCR does, or why its pause did not begin or end. `queue` is `None` until the first status.
    pub fn ocr_status<'a>(&'a self, queue: Option<&'a Queue>) -> (&'a str, Tone) {
        let Some(queue) = queue else {
            return (LOOKING, Tone::Plain);
        };
        match &self.ocr.not_switched {
            // The menu bar can have done it meanwhile.
            Some((switch, why)) if (*switch == Switch::Resume) == queue.is_paused => {
                (why, Tone::Bad)
            }
            _ => (&queue.line, Tone::Plain),
        }
    }

    pub fn pause_ocr(&mut self, choice: PauseChoice) -> Vec<Ask> {
        self.switch_ocr(Switch::Pause, OcrAsk::Pause(choice))
    }

    pub fn resume_ocr(&mut self) -> Vec<Ask> {
        self.switch_ocr(Switch::Resume, OcrAsk::Resume)
    }

    fn switch_ocr(&mut self, switch: Switch, ask: OcrAsk) -> Vec<Ask> {
        if self.ocr.is_pausing() {
            return Vec::new();
        }
        self.ocr.switches = Some(switch);
        self.ocr.not_switched = None;
        vec![Ask::Ocr(ask)]
    }

    /// What the row "Connect the OCR" says. `None` when there is no such row. That it worked stays after
    /// there is nothing to connect any more.
    pub fn connect_note(&self, queue: Option<&Queue>) -> Option<(&str, Tone)> {
        let is_needed = queue.is_some_and(|queue| queue.reconnects);
        match &self.ocr.connected {
            Some((text, tone)) if is_needed || *tone == Tone::Fine => Some((text, *tone)),
            _ => is_needed.then_some((RECONNECT, Tone::Plain)),
        }
    }

    pub fn connect_ocr(&mut self, password: Password) -> Vec<Ask> {
        if self.ocr.connects {
            return Vec::new();
        }
        self.ocr.connects = true;
        self.ocr.connected = None;
        vec![Ask::Ocr(OcrAsk::Connect(password))]
    }

    pub fn markdown(&self, queue: Option<&Queue>) -> Markdown {
        let path = self.config.markdown_dir();
        let refused = queue.and_then(|queue| queue.folder_refused.as_ref());
        let note = match (&self.ocr.folder_problem, &path, refused) {
            (Some(why), ..) => (why.clone(), Tone::Bad),
            (None, None, _) => (NEEDS_ACCOUNT.to_owned(), Tone::Plain),
            (None, _, Some(why)) => (why.clone(), Tone::Bad),
            (None, _, None) => (FOLDER_NOTE.to_owned(), Tone::Plain),
        };
        Markdown {
            is_on: path.is_some() && !self.ocr.saves_folder,
            path: path.map(|path| path.display().to_string()),
            note,
        }
    }

    pub fn choose_markdown(&mut self) -> Vec<Ask> {
        self.with_markdown(Ask::ChooseMarkdown)
    }

    pub fn show_markdown(&mut self) -> Vec<Ask> {
        self.with_markdown(|_| Ask::Ocr(OcrAsk::ShowFolder))
    }

    fn with_markdown(&mut self, ask: impl FnOnce(String) -> Ask) -> Vec<Ask> {
        let folder = self.markdown(None);
        let Some(path) = folder.path.filter(|_| folder.is_on) else {
            return Vec::new();
        };
        self.ocr.folder_problem = None;
        vec![ask(path)]
    }

    /// Somebody picked this folder in the dialog.
    pub(super) fn save_markdown(&mut self, folder: PathBuf) -> Vec<Ask> {
        self.ocr.saves_folder = true;
        self.ocr.folder_problem = None;
        vec![Ask::Ocr(OcrAsk::SetFolder(folder))]
    }

    /// Which of [`idle_options`] holds. Beyond them for a time that this version does not know.
    pub fn idle(&self) -> usize {
        let minutes = self.ocr.idle.unwrap_or(self.config.model_idle_minutes);
        let place = IDLE.iter().position(|(of, _)| *of == minutes);
        place.unwrap_or(IDLE.len())
    }

    pub fn set_idle(&mut self, option: usize) -> Vec<Ask> {
        let Some((minutes, _)) = IDLE.get(option) else {
            return Vec::new();
        };
        if self.ocr.idle.is_some() || option == self.idle() {
            return Vec::new();
        }
        self.ocr.idle = Some(*minutes);
        self.ocr.idle_problem = None;
        vec![Ask::Ocr(OcrAsk::SetIdle(*minutes))]
    }
}
