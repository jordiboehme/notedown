//! The library: the files of the account on the server, as the library window shows them.
//!
//! A [`Library`] is bound to one server address, one account and one token. The token is read
//! from the Keychain once, when the library binds, and kept here; it is dropped on a 401. When
//! the address, the account or the token changes (a login, a log out, a new place of the
//! server, a new address of the app's own server), the library binds again: the jobs and the
//! follower of the old binding are cancelled, the cache is dropped, and the window gets a
//! `state` event followed by `relist`.
//!
//! A refused token stays in the Keychain until the next login. So after the key changes back
//! (the same server and account again) or after a restart of the app, the library shows Ready
//! until the next call answers 401.
//!
//! Every event of the library is a [`LibraryEvent`]; none of them holds the token.
//!
//! The listed folders and how they follow the server's changes: `library/cache.rs` (the rules)
//! and `library/listing.rs` (the calls and the follower).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::config::AppConfig;
use crate::poller::rest_base;
use crate::rest::{self, Rest, RestError, Sleeper};
use crate::serve_info::ServeInfo;
use crate::supervisor::Clock;
use crate::token::{TokenStore, token_key};

/// The event that carries every [`LibraryEvent`] to the library window.
pub const LIBRARY_EVENT: &str = "library";

/// What the library window can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryState {
    /// No login for the account in the config, or no account.
    LoggedOut,
    /// No mode, or Remote mode without an address.
    NotSetUp,
    /// The server does not answer.
    Unreachable,
    /// 423 `not_imported`: the Supernote has not been imported yet.
    NotImported,
    /// 401: the server refused the stored login.
    Refused,
    /// The library can be listed.
    Ready,
}

impl LibraryState {
    /// What the window says in this state; nothing when it is ready.
    pub fn text(self) -> Option<&'static str> {
        match self {
            Self::NotSetUp => Some("Choose where the server runs in Settings."),
            Self::LoggedOut => Some("Log in to see your library."),
            Self::Unreachable => Some("The server does not answer."),
            Self::NotImported => Some("The Supernote has not been imported yet."),
            Self::Refused => Some("The server refused the login. Log in again."),
            Self::Ready => None,
        }
    }

    /// The Settings page the window's button opens in this state (a page of
    /// `app/src/settings/pages.ts`); none when it is ready.
    pub fn settings_page(self) -> Option<&'static str> {
        match self {
            Self::NotSetUp | Self::Unreachable => Some("server"),
            Self::LoggedOut | Self::Refused => Some("account"),
            // The import is step 5 of the setup checklist.
            Self::NotImported => Some("setup"),
            Self::Ready => None,
        }
    }
}

/// The text of a binding whose Keychain read failed (state `loggedOut`, page "account").
pub const KEYCHAIN_UNREADABLE: &str = "The Keychain could not be read.";
/// The text of a binding whose client could not be made (state `unreachable`, page "server").
pub const NO_CLIENT: &str = "Notedown could not set up the connection.";

/// The state with its text and the Settings page its button opens: the `state` event and the
/// answer of `library_state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateView {
    pub state: LibraryState,
    pub text: Option<String>,
    pub page: Option<String>,
}

impl StateView {
    pub fn of(state: LibraryState) -> Self {
        Self {
            state,
            text: state.text().map(str::to_owned),
            page: state.settings_page().map(str::to_owned),
        }
    }

    /// `state` with another text than its own.
    pub fn with_text(state: LibraryState, text: &str) -> Self {
        Self {
            text: Some(text.to_owned()),
            ..Self::of(state)
        }
    }
}

/// A file or a folder of the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: u64,
    pub path: String,
    pub name: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub md5: Option<String>,
    pub mtime_ms: i64,
    pub writable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    File,
    Folder,
}

/// A listed folder: the entries loaded so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderState {
    pub path: String,
    pub entries: Vec<Entry>,
    pub complete: bool,
    pub loading: bool,
    pub error: Option<String>,
    /// The binding that listed it, see [`Binding`]. Not in the JSON.
    #[serde(skip)]
    pub generation: u64,
}

/// An upload, a download or a change, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: u64,
    pub kind: JobKind,
    pub label: String,
    pub done: u64,
    pub total: Option<u64>,
    pub state: JobState,
    pub text: Option<String>,
    pub question: Option<Clash>,
    pub result: Option<String>,
    /// The drop an upload came from (Cancel all of the drop); none for other jobs.
    pub drop_id: Option<u64>,
    /// The binding it runs in, see [`Binding`]. Not in the JSON.
    #[serde(skip)]
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    Upload,
    Download,
    Change,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    Queued,
    Running,
    Waiting,
    Asking,
    Done,
    Failed,
    Cancelled,
}

/// A name that is taken where a job wants to put something.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clash {
    pub name: String,
    pub existing: String,
    pub can_replace: bool,
}

/// Every event the library sends to its window, as `{ "type": ..., ... }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LibraryEvent {
    /// The state, its text or its Settings page changed. A binding sends it, then `Relist`; a
    /// call's answer (unreachable, not imported, refused, ready again) sends it alone.
    State(StateView),
    /// A folder was listed or changed. `folders_only` names the listing: the tree's (only the
    /// child folders) or the list's (everything); the window may show the same path in both.
    /// `next` is the cursor of its next page (`None` once complete): a folder listed again from
    /// page 1 by the library itself (a gap, a long pause, a retry) pages on from it.
    /// `revision` grows with every change of any listing; the window keeps the folder of the
    /// higher one of an event and a `library_list` answer.
    #[serde(rename_all = "camelCase")]
    Folder {
        folder: FolderState,
        folders_only: bool,
        next: Option<String>,
        revision: u64,
    },
    /// A job moved on.
    Job { job: Job },
    /// The library bound again (or must list again): the window drops what it shows and lists
    /// its folders again. `leave` says the account changed (a login, a log out, another
    /// server): the window leaves the review and Rust closes it. The first binding, one after a
    /// failed binding and one for the same account at a new address keep the review.
    Relist {
        leave: bool,
        /// The binding that begins. Not in the JSON.
        #[serde(skip)]
        binding: Binding,
    },
    /// The recycle bin may have changed (the app's own delete, restore or Empty, a replace by
    /// an upload, or a `file.deleted` or `folder.deleted` the follower read): the window lists
    /// the bin again when it shows it, and ignores this otherwise.
    Recycle,
    /// Files or folders were dropped on the window. Rust keeps their paths under `drop_id`; the
    /// window finds the folder at `position` (physical pixels in the web view) and calls
    /// `library_upload(dropId, folder)`. `count` is the number of dropped paths.
    #[serde(rename_all = "camelCase")]
    Drop {
        drop_id: u64,
        position: Position,
        count: usize,
    },
}

/// One binding of the library. What a window shows belongs to one, and [`Library::within`] does
/// something with it only while the library still has that one.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Binding {
    /// It grows with each binding. 0 before the first one.
    pub generation: u64,
    /// Whose library it is, as [`token_key`] makes it. `None` without an account.
    pub account: Option<String>,
}

/// Without the account.
impl fmt::Debug for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Binding")
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

/// A point in the web view, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Position {
    pub x: i64,
    pub y: i64,
}

/// Where the library's events go. It must not block: the app only puts them into a channel.
pub type Emit = Arc<dyn Fn(LibraryEvent) + Send + Sync>;

/// The config and the start lines of the app's own server, as they are now.
pub type PlaceFn = Arc<dyn Fn() -> (AppConfig, ServeInfo) + Send + Sync>;

/// Why a library call did not run or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryError {
    /// The library has no login to call with: not set up, logged out or refused.
    NotReady(LibraryState),
    /// The server answered with an error, or did not answer.
    Rest(RestError),
    /// The library bound again while the call ran: its answer belongs to the old binding.
    Changed,
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // Ready without a client: a call that met a binding half way.
            Self::NotReady(state) => f.write_str(
                state
                    .text()
                    .unwrap_or("The library is starting again. Try again in a moment."),
            ),
            Self::Rest(e) => e.fmt(f),
            Self::Changed => f.write_str("The library changed. List again."),
        }
    }
}

impl std::error::Error for LibraryError {}

impl LibraryError {
    /// Whether the server says that there is no folder at the path of a listing.
    pub fn is_no_folder(&self) -> bool {
        matches!(self, Self::Rest(e) if listing::not_there(e))
    }
}

/// One binding's client, for calls made outside the library's lock. Cancelled when the library
/// binds again or the token is dropped: a job or the follower that holds it then ends.
#[derive(Clone)]
pub struct Session {
    generation: u64,
    rest: Arc<Rest>,
    cancelled: Arc<AtomicBool>,
}

impl Session {
    pub fn rest(&self) -> &Rest {
        &self.rest
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The library bound again, or dropped its token, since this session began.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// The library of the account in the config. Cheap to clone; every clone is the same library.
#[derive(Clone)]
pub struct Library {
    inner: Arc<Inner>,
}

struct Inner {
    store: Arc<dyn TokenStore>,
    place: PlaceFn,
    emit: Emit,
    clock: Clock,
    sleeper: Sleeper,
    /// How long a delete waits for the bin before it goes on without it.
    look_limit: Duration,
    /// One binding at a time, held across the Keychain read; the place is read under it, so
    /// the newest place always wins.
    rebinding: Mutex<()>,
    /// Held only for short reads and swaps, never across a Keychain read or a call.
    bound: Mutex<Bound>,
    /// The cache worker: the listed folders. A page merge or a batch of events runs whole under
    /// this lock, in the order they take it; no call is made under it. Never taken together
    /// with `bound`.
    cache: Mutex<cache::Cache>,
    /// Whether the window is visible and when the follower last read the events.
    follow: Mutex<listing::Follow>,
    /// One follow step at a time.
    stepping: Mutex<()>,
    /// Wakes the follower's thread, once it runs.
    waker: Mutex<Option<Sender<()>>>,
    /// The id of the last job.
    next_job: AtomicU64,
    /// The number of the last name search (`Library::find`): a newer one stops an older walk.
    finds: AtomicU64,
    /// Restores that ask for another name, by the key of their bin item.
    asking: Mutex<HashMap<String, Job>>,
    /// The change jobs that wait for a sync, with no request out. Who takes a job out decides:
    /// its wait, and the change is sent, or [`Library::cancel`], and it never is.
    waiting: Mutex<HashSet<u64>>,
    /// The drops and the upload queue. Held only for short changes and the events they send,
    /// never across a call or a file read.
    uploads: Mutex<uploads::Uploads>,
    /// The Downloads folder, the download queue and the files downloaded in this run.
    downloads: downloads::Shared,
}

/// What the library is bound to.
struct Bound {
    /// The REST base and the Keychain key it was bound for; `None` before the first binding.
    place: Option<(Option<String>, Option<String>)>,
    /// The Keychain key of the last binding, also of one that failed.
    account: Option<String>,
    generation: u64,
    /// The client with the token; `None` without a token.
    rest: Option<Arc<Rest>>,
    cancelled: Arc<AtomicBool>,
    state: LibraryState,
    /// What the window is told; `None` before the first binding.
    view: Option<StateView>,
    /// The server refused the token of this binding; it was dropped.
    refused: bool,
}

impl Bound {
    fn binding(&self) -> Binding {
        Binding {
            generation: self.generation,
            account: self.account.clone(),
        }
    }

    fn session(&self) -> Result<Session, LibraryError> {
        match &self.rest {
            Some(rest) => Ok(Session {
                generation: self.generation,
                rest: rest.clone(),
                cancelled: self.cancelled.clone(),
            }),
            None => Err(LibraryError::NotReady(self.state)),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Library {
    /// A library with the monotonic clock and real sleeps. It binds at the first
    /// [`refresh`](Self::refresh).
    pub fn new(store: Arc<dyn TokenStore>, place: PlaceFn, emit: Emit) -> Self {
        Self::with_timing(
            store,
            place,
            emit,
            rest::monotonic_clock(),
            rest::real_sleeper(),
        )
    }

    /// [`new`](Self::new) with another clock and sleeper for the client.
    pub fn with_timing(
        store: Arc<dyn TokenStore>,
        place: PlaceFn,
        emit: Emit,
        clock: Clock,
        sleeper: Sleeper,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                place,
                emit,
                clock,
                sleeper,
                look_limit: within::LOOK_LIMIT,
                rebinding: Mutex::new(()),
                bound: Mutex::new(Bound {
                    place: None,
                    account: None,
                    generation: 0,
                    rest: None,
                    cancelled: Arc::new(AtomicBool::new(false)),
                    state: LibraryState::NotSetUp,
                    view: None,
                    refused: false,
                }),
                cache: Mutex::new(cache::Cache::default()),
                follow: Mutex::new(listing::Follow::default()),
                stepping: Mutex::new(()),
                waker: Mutex::new(None),
                next_job: AtomicU64::new(0),
                finds: AtomicU64::new(0),
                asking: Mutex::new(HashMap::new()),
                waiting: Mutex::default(),
                uploads: Mutex::new(uploads::Uploads::default()),
                downloads: downloads::Shared::default(),
            }),
        }
    }

    /// The state as it is now; `None` before the first binding. It waits for no call and no
    /// Keychain read.
    pub fn state(&self) -> Option<StateView> {
        lock(&self.inner.bound).view.clone()
    }

    /// Binds again when the REST base or the account's Keychain key changed since the last
    /// binding (a new place, a new address of the app's own server). A login the server
    /// refused stays refused for the same key. Blocking: run it off the main thread.
    pub fn refresh(&self) {
        self.bind(false);
    }

    /// Binds again and reads the token again, also for the same base and key: after a login
    /// and a log out. Blocking: run it off the main thread.
    pub fn relogin(&self) {
        self.bind(true);
    }

    fn bind(&self, again: bool) {
        let inner = &*self.inner;
        let _one_at_a_time = lock(&inner.rebinding);
        let (config, serve_info) = (inner.place)();
        let base = rest_base(&config, &serve_info);
        let key = token_key(&config);
        let place = Some((base.clone(), key.clone()));
        // Stop what the old binding does before the Keychain is read.
        let (old, still_refused, generation, leave) = {
            let mut bound = lock(&inner.bound);
            if !again && bound.place == place {
                return;
            }
            let same_key = bound.place.as_ref().is_some_and(|(_, k)| *k == key);
            // Only a binding that had a place, for another key: the account changed.
            let leave = bound.place.is_some() && !same_key;
            let still_refused = !again && bound.refused && same_key;
            bound.cancelled.store(true, Ordering::SeqCst);
            bound.cancelled = Arc::new(AtomicBool::new(false));
            bound.generation += 1;
            bound.place = place;
            bound.account = key.clone();
            (bound.rest.take(), still_refused, bound.generation, leave)
        };
        // The client goes outside the lock: its end waits for its thread.
        drop(old);
        // The follower of the old binding stops (its session is cancelled) and the cache goes.
        self.reset_listing(generation);
        self.cancel_asking();
        self.cancel_uploads();
        self.cancel_downloads();
        // A binding that failed on this Mac (the Keychain, the client) records no place: the
        // next nudge tries again.
        let (view, rest, failed) = match (base, key) {
            (None, _) => (StateView::of(LibraryState::NotSetUp), None, false),
            (Some(_), None) => (StateView::of(LibraryState::LoggedOut), None, false),
            (Some(_), Some(_)) if still_refused => {
                (StateView::of(LibraryState::Refused), None, false)
            }
            (Some(base), Some(key)) => match inner.store.get(&key) {
                Ok(Some(token)) => match Rest::with_timing(
                    &base,
                    Some(token),
                    inner.clock.clone(),
                    inner.sleeper.clone(),
                ) {
                    Ok(rest) => (
                        StateView::of(LibraryState::Ready),
                        Some(Arc::new(rest)),
                        false,
                    ),
                    Err(_) => (
                        StateView::with_text(LibraryState::Unreachable, NO_CLIENT),
                        None,
                        true,
                    ),
                },
                Ok(None) => (StateView::of(LibraryState::LoggedOut), None, false),
                Err(_) => (
                    StateView::with_text(LibraryState::LoggedOut, KEYCHAIN_UNREADABLE),
                    None,
                    true,
                ),
            },
        };
        let mut bound = lock(&inner.bound);
        if failed {
            bound.place = None;
        }
        bound.rest = rest;
        bound.state = view.state;
        bound.refused = view.state == LibraryState::Refused;
        bound.view = Some(view.clone());
        // Under the same guard: no settled state comes between the two.
        (inner.emit)(LibraryEvent::State(view));
        let binding = bound.binding();
        (inner.emit)(LibraryEvent::Relist { leave, binding });
    }

    /// The binding as it is now, for a window that opens. It waits for no call and no Keychain
    /// read.
    pub fn binding(&self) -> Binding {
        lock(&self.inner.bound).binding()
    }

    /// The client of the binding, for a call made outside the library.
    pub fn session(&self) -> Result<Session, LibraryError> {
        lock(&self.inner.bound).session()
    }

    /// Takes the outcome of a call made with `session` into the state: a 401 drops the token,
    /// no answer is unreachable, 423 `not_imported` says so, and a success is ready again. An
    /// outcome of an earlier binding changes nothing.
    pub fn settle<T>(&self, session: &Session, result: &Result<T, RestError>) {
        let mut bound = lock(&self.inner.bound);
        if bound.generation != session.generation || bound.rest.is_none() {
            return;
        }
        let next = match result {
            Ok(_) => LibraryState::Ready,
            Err(RestError::TokenRefused) => LibraryState::Refused,
            Err(RestError::Unreachable) => LibraryState::Unreachable,
            Err(RestError::NotImported) => LibraryState::NotImported,
            Err(_) => return,
        };
        let dropped = if next == LibraryState::Refused {
            bound.refused = true;
            bound.cancelled.store(true, Ordering::SeqCst);
            bound.rest.take()
        } else {
            None
        };
        let changed = bound.state != next;
        bound.state = next;
        bound.view = Some(StateView::of(next));
        if changed {
            (self.inner.emit)(LibraryEvent::State(StateView::of(next)));
        }
        drop(bound);
        drop(dropped);
    }

    /// One call with the binding's client, settled. Blocking: run it off the main thread.
    pub fn call<T>(
        &self,
        call: impl FnOnce(&Rest) -> Result<T, RestError>,
    ) -> Result<T, LibraryError> {
        let session = self.session()?;
        let result = call(session.rest());
        self.settle(&session, &result);
        result.map_err(LibraryError::Rest)
    }

    /// The file or folder at `path` as the server has it now. Blocking.
    pub fn entry_at(&self, path: &str) -> Result<Entry, LibraryError> {
        self.call(|rest| rest.get_json("/entries", &[("path", path)]))
    }

    /// The JSON that the server has at `path`. Blocking.
    pub(crate) fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, LibraryError> {
        self.call(|rest| rest.get_json(path, &[]))
    }
}

mod cache;
mod changes;
mod downloads;
mod find;
mod listing;
mod roots;
mod uploads;
mod within;

pub use cache::{Key, Listed};
pub use find::{Found, Plain, name_matches};
pub use listing::{FOLLOW_EVERY, RecycleItem, RecyclePage};
pub use roots::{ROOTS, root_of};
pub(crate) use uploads::is_md5;
pub use uploads::{Ask, Choice, UploadAsk};
pub use within::{CHANGED, Look, Which, Within};

/// A library that is never set up, for tests of other parts that need one.
#[cfg(test)]
pub(crate) fn idle() -> Library {
    Library::new(
        Arc::new(crate::token::MemoryStore::new()),
        Arc::new(|| (AppConfig::default(), ServeInfo::default())),
        Arc::new(|_| {}),
    )
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod listing_tests;

#[cfg(test)]
mod find_tests;

#[cfg(test)]
mod changes_tests;

#[cfg(test)]
mod uploads_tests;

#[cfg(test)]
mod within_tests;

#[cfg(test)]
mod downloads_tests;
