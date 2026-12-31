//! What happened, in its order: from macOS, from the core and from the threads of the shell.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Instant;

use egui::Pos2;
use notedown_app_core::device_address::Addresses;
use notedown_app_core::import_job::JobEvent;
use notedown_app_core::model::ModelEvent;
use notedown_app_core::notes::NoteSummary;
use notedown_app_core::notify::Target;
use notedown_app_core::status::Status;
use notedown_app_core::update::UpdateState;
use notedown_app_core::update::install::InstallError;
use notedown_app_model::panel::{self, NewNotes, PanelView};
use notedown_app_model::settings::hand::HandNews;
use notedown_app_model::settings::{Answer, Words};

use crate::panel::Height;
use crate::{library, settings};

/// The windows with a title. The small window is none of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Library,
    Settings,
}

/// The entries of the Edit menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

pub enum Message {
    // The core.
    Status(Box<Status>),
    /// Somebody else can be logged in now.
    Bound,
    NotesChanged,
    PauseChanged,
    /// Another address of this Mac, or of the Supernote's.
    Address(Box<Addresses>),
    /// The core saved something in its config.
    ConfigChanged,
    /// The download of the OCR model goes on, or it ended.
    Model(Box<ModelEvent>),
    /// How far a backup or an import is, or how it ended.
    Job(Box<JobEvent>),
    /// A program of this Mac began or ended.
    Process,
    /// The same for a step of the handwriting.
    Hand(Box<HandNews>),

    // macOS.
    /// The mouse button went down on the icon.
    IconDown(Instant),
    IconUp,
    /// The menu of the icon opens.
    IconMenu,
    /// The small window is not in front any more.
    LostFocus(Instant),
    /// The mouse went down in another app.
    ClickedElsewhere(Instant),
    /// An entry of one of the menus.
    Menu(String),
    /// Somebody clicked a notice.
    Notice(Target),
    /// The app was started again, or somebody clicked its icon in the Dock.
    SecondStart,
    Reopen,
    Woke,
    /// The clock, the time zone or the region is another one.
    TimeChanged,
    /// Which of the two is in front now.
    InFront(Option<Window>),
    /// Whether somebody can see it. A window that is covered or in the Dock is still open.
    Seen(Window, bool),
    /// The files that somebody picked, for the dialog with this number. None after Cancel.
    Picked(u64, Vec<PathBuf>),
    /// The clipboard or the share menu did not take the page.
    Failed(String),

    // Our windows.
    Panel(panel::Action, Pos2),
    PanelHeight(Height),
    /// The small window is painted as it is to be seen, with the view of this number.
    PanelPainted(u64),
    Library(library::Action),
    Settings(settings::Action),
    /// Whether the note that is open has a text to save.
    CanSave(bool),
    /// The first frame of the window is painted.
    Painted(Window),
    Closed(Window),

    // The threads of the shell.
    /// The jobs with files have answers or news.
    Files,
    /// `None` when it could not be made.
    View(u64, Option<Box<PanelView>>),
    Notes(u64, Result<NewNotes, String>),
    /// The words of the settings. `None` when they could not be made.
    Words(u64, Option<Box<Words>>),
    /// What came of something that a page of the settings asked for. `None` when there is nothing to say.
    Answer(Option<Box<Answer>>),
    /// What the search for a new version is at.
    Update(UpdateState),
    /// The search ended, with the version that it found. `None` stands for a search without an answer.
    Checked(Option<Option<String>>),
    /// The new version is loaded and checked. `None` when nobody knows how that ended.
    Prepared(Option<Result<(), InstallError>>),
    /// It is in the place of this one.
    Installed(Option<Result<(), InstallError>>),
    Did(panel::Action, Result<(), String>),
    NoteToSave(u64, Result<(NoteSummary, PathBuf), String>),
    /// Where the dialog with this number opens.
    SaveFolder(u64, PathBuf),
    /// The model of the handwriting goes into a file. Its dialog opens in this folder, and what somebody
    /// picks goes to the thread that waits for it. It gets nothing when this is dropped.
    Export(PathBuf, mpsc::Sender<PathBuf>),
    /// How a save ended, and whether somebody asked for it in the File menu.
    Saved(Result<(), String>, bool),
    Share(Result<PathBuf, String>, Pos2),
    FirstStart,
    /// All has ended. Now the app may go.
    Stopped,
    /// The place of this app is free, for the new one after an update.
    StartAgain,
    /// The same after an update. The error says why the new version did not start.
    StartedAgain(Result<(), String>),
}

/// Without what is in it: names of notes and folders.
impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Message")
    }
}

/// Takes messages from any thread. It asks once for somebody to read them, however many there are.
#[derive(Clone)]
pub struct Inbox {
    messages: Arc<Mutex<VecDeque<Message>>>,
    /// Somebody was asked and did not come yet.
    asked: Arc<AtomicBool>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Inbox {
    /// `wake` makes somebody call [`take`](Self::take) soon. It must not wait.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            messages: Arc::default(),
            asked: Arc::default(),
            wake: Arc::new(wake),
        }
    }

    pub fn send(&self, message: Message) {
        self.put(message);
        if !self.asked.swap(true, Ordering::SeqCst) {
            (self.wake)();
        }
    }

    /// For a sender that reads the messages itself right after this.
    pub fn put(&self, message: Message) {
        let mut messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
        messages.push_back(message);
    }

    /// Gives back what [`take`](Self::take) gave, before all that came since.
    pub fn put_back(&self, mut old: VecDeque<Message>) {
        let mut messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
        old.append(&mut messages);
        *messages = old;
    }

    /// All that came since the last time.
    pub fn take(&self) -> VecDeque<Message> {
        // Before the messages: one that comes now wakes again.
        self.asked.store(false, Ordering::SeqCst);
        std::mem::take(&mut *self.messages.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[test]
    fn ten_thousand_messages_wake_once() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        let inbox = Inbox::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| (0..2_500).for_each(|_| inbox.send(Message::NotesChanged)));
            }
        });
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert_eq!(inbox.take().len(), 10_000);
        inbox.send(Message::Woke);
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        assert_eq!(inbox.take().len(), 1);
        assert_eq!(inbox.take().len(), 0);
    }
}
