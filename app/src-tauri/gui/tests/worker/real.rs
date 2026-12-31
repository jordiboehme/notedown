//! The whole core in a temp folder: a server on loopback, a login in memory, a sidecar that is a
//! small shell script, and notes as the pipeline writes them. The config names all its folders, so
//! nothing in the home of the user is ever looked at.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use egui::ViewportId;
use notedown_app_core::app::{AppCore, Event, Outside, Paths};
use notedown_app_core::config::{self, AppConfig, Mode};
use notedown_app_core::library::{Choice, EntryKind, Job, JobState, LibraryError, Which};
use notedown_app_core::notes::{NOTE_GONE, NotesChanged};
use notedown_app_core::notify::deliver::FakeDeliver;
use notedown_app_core::supervisor::system_clock;
use notedown_app_core::test_procs::{kill_in, tagged_sleep};
use notedown_app_core::token::{MemoryStore, Token, TokenStore, token_key};
use notedown_app_model::file_command::CHANGED;
use notedown_app_model::jobs::{JobLine, Tone};
use notedown_app_model::library::{Library, Memory, News};
use notedown_app_model::page_images::Look;
use notedown_app_model::place::{At, Change};
use notedown_app_model::rows::Heights;
use notedown_app_model::search::WAIT_MS;
use notedown_app_model::work::Work;
use notedown_gui::files::{FileCore, FileWorker};
use notedown_gui::worker::{Events, Worker};

use super::{Frames, GUARD, context};

const SIDECAR: &str = r#"#!/bin/sh
case "$1 $2" in
  "serve --data" | "pipeline --data") exec "${0%/*}/sleep" 333 ;;
  "pipeline search")
    echo '[{"anchor":"notedown://ada/key-ada-4/P1#b1","note":"x","page":1,"context":"Two raised beds"}]'
    exit 0 ;;
esac
if [ "$1" = render ]; then
  while [ $# -gt 0 ]; do
    case "$1" in
      --info) echo '{"pages":[{"id":"P1","landscape":false},{"id":"P2","landscape":true}]}'; exit 0 ;;
      --page) page="$2"; shift ;;
      --out) out="$2"; shift ;;
    esac
    shift
  done
  if [ -e "${0%/*}/slow" ]; then
    echo "$$ ." > "${0%/*}/drawing"
    exec "${0%/*}/sleep" 333
  fi
  cp "${0%/*}/page.png" "$out/x-page-00$page.png" && echo "$out/x-page-00$page.png"
  exit
fi
echo "error: not in this test" >&2
exit 1
"#;

/// Lists every folder with what `folders` says. A folder that is not there gets an error.
struct Server {
    at: SocketAddr,
    folders: Arc<Mutex<Vec<(&'static str, String)>>>,
    /// Where the note is that can be read, as it stands in a request.
    note: Arc<Mutex<&'static str>>,
    /// What came for the files and the bin, as method, target and body.
    requests: Receiver<String>,
    ends: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let at = listener.local_addr().unwrap();
        let folders: Arc<Mutex<Vec<(&'static str, String)>>> = Arc::default();
        let ends = Arc::new(AtomicBool::new(false));
        let note = Arc::new(Mutex::new("Garden+plan+of+ada.note"));
        let (known, end, of) = (folders.clone(), ends.clone(), note.clone());
        let (send, requests) = channel();
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if end.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = stream {
                    let _ = serve(stream, &known.lock().unwrap(), *of.lock().unwrap(), &send);
                }
            }
        });
        Self {
            at,
            folders,
            note,
            requests,
            ends,
            thread: Some(thread),
        }
    }

    fn folder(&self, path: &'static str, names: &[&str]) {
        let entry = |(id, name): (usize, &&str)| {
            let kind = if name.contains('.') { "file" } else { "folder" };
            format!(
                r#"{{"id":{},"path":"{path}/{name}","name":"{name}","kind":"{kind}","size":5,"md5":null,"mtimeMs":1000,"writable":true}}"#,
                id + 1
            )
        };
        let entries: Vec<_> = names.iter().enumerate().map(entry).collect();
        let page = format!(
            r#"{{"seq":1,"entries":[{}],"next":null}}"#,
            entries.join(",")
        );
        self.folders.lock().unwrap().push((path, page));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.at);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The answer about the files and the bin. Nothing can be loaded.
fn office(method: &str, target: &str) -> Option<String> {
    let at = |path: &str| {
        format!(
            r#"{{"id":5,"path":"{path}","name":"b.pdf","kind":"file","size":5,"md5":"5d41402abc4b2a76b9719d911017c592","mtimeMs":1000,"writable":true,"seqs":[],"removed":[]}}"#
        )
    };
    Some(match (method, target) {
        ("GET", "/entries/5" | "/entries?path=INBOX%2Fb.pdf") => at("INBOX/b.pdf"),
        ("GET", "/recycle") => r#"{"items":[{"key":"9/INBOX/b.pdf","path":"INBOX/b.pdf","name":"b.pdf","kind":"file","deletedAt":9,"size":5,"files":null}],"next":null}"#.to_owned(),
        ("GET", target) if target.starts_with("/recycle") => {
            r#"{"items":[],"next":null}"#.to_owned()
        }
        ("DELETE" | "POST", "/entries/5" | "/folders" | "/move" | "/recycle/restore") => {
            at("INBOX/b.pdf")
        }
        ("POST", "/recycle/empty") => "{}".to_owned(),
        _ => return None,
    })
}

fn serve(
    mut stream: TcpStream,
    folders: &[(&'static str, String)],
    note: &str,
    requests: &Sender<String>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(GUARD))?;
    let mut request = Vec::new();
    let mut byte = [0];
    while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte)? == 1 {
        request.push(byte[0]);
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let target = request.split(' ').nth(1).unwrap_or_default();
    let (status, body) = if target.contains("/events") {
        ("200 OK", r#"{"events":[],"next":1,"end":1}"#.to_owned())
    } else if let Some((_, query)) = target.split_once("/tree?path=") {
        let path = query
            .split('&')
            .next()
            .unwrap_or_default()
            .replace("%2F", "/");
        match folders.iter().rev().find(|(known, _)| *known == path) {
            Some((_, page)) => ("200 OK", page.clone()),
            None => (
                "500 Internal Server Error",
                r#"{"error":"failed","message":"broken"}"#.to_owned(),
            ),
        }
    } else {
        let mut words = request.split(' ');
        let method = words.next().unwrap_or_default();
        let target = target.trim_start_matches("/rest/v1");
        let length = request.lines().find_map(|line| {
            let (name, value) = line.split_once(": ")?;
            let is_length = name.eq_ignore_ascii_case("content-length");
            value.parse().ok().filter(|_| is_length)
        });
        let mut body = vec![0; length.unwrap_or(0)];
        stream.read_exact(&mut body)?;
        let body = String::from_utf8_lossy(&body);
        if target != "/account" {
            let _ = requests.send(format!("{method} {target} {body}").trim_end().to_owned());
        }
        let of_note = target.strip_prefix("/entries?path=INBOX%2F");
        if of_note == Some(note) {
            let entry = office("GET", "/entries/5").unwrap_or_default();
            let entry = entry.replace(r#""id":5"#, r#""id":7"#);
            return answer(stream, "200 OK", &entry);
        }
        match office(method, target) {
            None if target.starts_with("/files/7") => ("200 OK", "hello".to_owned()),
            Some(answer) => ("200 OK", answer),
            None if method == "PUT" && target.ends_with("there.txt") => {
                ("409 Conflict", r#"{"error":"is_a_folder"}"#.to_owned())
            }
            None => ("404 Not Found", r#"{"error":"not_found"}"#.to_owned()),
        }
    };
    answer(stream, status, &body)
}

/// The tag is the md5 of the only file.
fn answer(mut stream: TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\netag: \"5d41402abc4b2a76b9719d911017c592\"\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

struct Real {
    library: Library,
    worker: Worker,
    core: Arc<AppCore>,
    events: Events,
    server: Server,
    tokens: Arc<MemoryStore>,
    frames: Frames,
    dir: tempfile::TempDir,
}

impl Drop for Real {
    fn drop(&mut self) {
        self.core.stop_for_good();
        kill_in(self.dir.path());
    }
}

impl Real {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        tagged_sleep(dir.path());
        std::fs::create_dir(path("downloads")).unwrap();
        std::fs::write(path("notedown"), SIDECAR).unwrap();
        std::fs::write(path("page.png"), super::pages::png([6, 8])).unwrap();
        std::fs::set_permissions(path("notedown"), std::fs::Permissions::from_mode(0o755)).unwrap();
        for account in ["ada", "bob"] {
            store_note(&path("data"), account, "Garden plan", 4);
        }
        let server = Server::start();
        server.folder("INBOX", &["Manuals", "Note 10.note", "Note 2.note"]);
        let first = AppConfig {
            mode: Mode::Remote,
            data_dir: path("data"),
            server_url: Some(format!("http://{}", server.at)),
            account: Some("ada".to_owned()),
            markdown_dirs: [
                ("ada".to_owned(), path("md")),
                ("bob".to_owned(), path("md")),
            ]
            .into(),
            ..AppConfig::default()
        };
        config::save(&path("config"), &first).unwrap();
        let tokens = Arc::new(MemoryStore::new());
        let key = token_key(&first).unwrap();
        tokens.set(&key, &Token::new("t")).unwrap();

        let events = Events::default();
        let ear = events.clone();
        let core = AppCore::start(
            Paths {
                config_dir: path("config"),
                data_dir: path("support"),
                cache_dir: path("cache"),
                downloads: Some(path("downloads")),
                sidecar: path("notedown"),
            },
            Outside {
                deliver: Arc::new(FakeDeliver::default()),
                tokens: tokens.clone(),
                clock: system_clock(),
            },
            Box::new(move |event| match event {
                Event::Library(event) => ear.library(event),
                Event::Notes(changed) => ear.notes(changed),
                _ => {}
            }),
        )
        .unwrap();
        let (ctx, frames) = context();
        let worker = Worker::start(core.clone(), &events, ctx, ViewportId::ROOT).unwrap();
        let (mut library, commands) = Library::new(Memory::default(), Some(&key), true);
        library.set_heights(Heights {
            row: 36.0,
            card: 100.0,
            line: 32.0,
            double: 44.0,
            hit: 56.0,
            problem: 76.0,
        });
        worker.run(commands);
        Self {
            library,
            worker,
            core,
            events,
            server,
            tokens,
            frames,
            dir,
        }
    }

    /// Another account. Gives its key.
    fn log_in_bob(&self) -> String {
        let bob = |config: &mut AppConfig| {
            config.account = Some("bob".to_owned());
            Ok::<_, ()>(())
        };
        let mut other = self.core.config.current();
        bob(&mut other).unwrap();
        let key = token_key(&other).unwrap();
        self.tokens.set(&key, &Token::new("t2")).unwrap();
        assert!(self.core.config.try_update(bob).is_ok());
        let core = self.core.clone();
        std::thread::spawn(move || core.library.refresh())
            .join()
            .unwrap();
        key
    }

    fn act(&mut self, act: impl FnOnce(&mut Library) -> Vec<notedown_app_model::command::Command>) {
        let commands = act(&mut self.library);
        self.worker.run(commands);
    }

    /// Types a text and waits until it is searched for.
    fn search(&mut self, text: &str) {
        self.act(|library| library.search_for(text));
        self.wait();
    }

    /// The time goes on until a search that waits begins.
    fn wait(&mut self) {
        self.act(|library| library.tick(super::facts::NOW));
        self.act(|library| library.tick(super::facts::NOW + WAIT_MS));
    }

    fn until(&mut self, done: impl Fn(&Library) -> bool) {
        while !done(&self.library) {
            self.step();
        }
    }

    /// The next frame with answers. One of them can be a binding that ends the search, and then the
    /// search waits for its time again. The window draws until then, so it is so here too.
    fn step(&mut self) {
        for answer in self.frames.answers(&self.worker) {
            self.act(|library| answer.tell(library));
        }
        if self.library.search().is_busy {
            self.wait();
        }
    }

    fn names(&self) -> Vec<&str> {
        let rows = self.library.rows();
        let paths = (0..rows.len()).filter_map(|row| rows.path(row));
        paths.filter_map(|path| path.rsplit('/').next()).collect()
    }
}

/// A note with text, as the pipeline writes it.
fn store_note(data: &std::path::Path, account: &str, title: &str, seq: u32) {
    let folder: PathBuf = data.join("pipeline").join(account).join("notes");
    std::fs::create_dir_all(&folder).unwrap();
    let key = format!("key-{account}-{seq}");
    let note = format!(
        r##"{{"key":"{key}","path":"INBOX/{title} of {account}.note","title":"{title} of {account}","size":1,"md5":"0",
        "model":"m","meta":{{"keywords":[],"titles":[],"links":[],"stars":[],"recognition":{{}},"digests":[]}},
        "pages":[{{"pageId":"P1","position":0,"pageHash":"p","strokesHash":"s","layersHash":"l","seq":{seq},"state":"done",
        "blocks":[{{"id":"b1","label":"text","bbox":[1,2,3,4],"text":"# Two raised beds\nTomatoes"}}]}}],
        "deleted":false,"successors":{{}},"nextBlock":2,"logSeq":1}}"##
    );
    std::fs::write(folder.join(format!("{key}.json")), note).unwrap();
}

#[test]
fn the_library_shows_what_the_real_core_has() {
    let mut real = Real::start();
    real.act(|library| library.show(At::All));
    real.until(|library| library.sidebar().tree.is_some() && library.rows().len() == 1);
    assert_eq!(real.names(), ["Garden plan of ada.note"]);

    // The core drops a listing that it does not know as shown: `Shown` came first.
    real.act(|library| library.show(At::Folder("INBOX".to_owned())));
    real.until(|library| library.rows().len() == 3);
    assert_eq!(real.names(), ["Manuals", "Note 2.note", "Note 10.note"]);

    // An error of the server, and the way out of it.
    real.act(|library| library.show(At::Folder("EXPORT".to_owned())));
    real.until(|library| library.list().error.is_some());
    real.server.folder("EXPORT", &["Star chart.pdf"]);
    real.act(Library::try_again);
    real.until(|library| library.rows().len() == 1 && library.list().error.is_none());

    // The card of an open note has its first lines.
    real.act(|library| library.show(At::All));
    let id = real.library.rows().id(0).unwrap();
    real.act(|library| library.click(&id));
    real.act(|library| library.scrolled(0.0, 700.0));
    let text = |library: &mut Library| {
        let rows = library.rows_in_view(super::facts::NOW, &super::facts::Utc);
        rows[0].text.as_ref().map(|text| text.as_str().to_owned())
    };
    while text(&mut real.library).is_none() {
        real.step();
    }
    assert_eq!(
        text(&mut real.library).as_deref(),
        Some("Two raised beds\nTomatoes")
    );

    // The first read of all took what was there as seen. A note that comes now is new, the core says
    // so with an event, and marks it.
    real.act(|library| library.show(At::New));
    store_note(&real.dir.path().join("data"), "ada", "Bread basics", 9);
    let _ = real.core.notes.read_lists();
    real.until(|library| library.sidebar().new.count.as_deref() == Some("1"));
    assert_eq!(real.names(), ["Bread basics of ada.note"]);
    real.act(Library::mark_all_seen);
    real.until(|library| library.sidebar().new.count.is_none() && library.rows().is_empty());
}

/// The names come from the server and the text from the program, both with one number.
#[test]
fn a_search_in_the_real_core() {
    let mut real = Real::start();
    real.until(|library| library.sidebar().tree.is_some());
    // What the server says of the whole library.
    real.server.folder("", &["Raised beds.pdf", "Other.pdf"]);
    // Nobody waits for the first one.
    real.search("other");
    real.search("raised");
    real.until(|library| !library.search().is_busy);
    assert_eq!(real.library.list().error, None);
    assert_eq!(real.names(), ["Raised beds.pdf", "Garden plan of ada.note"]);
    let id = real.library.rows().id(1).unwrap();
    real.act(|library| library.click(&id));
    let note = real.library.place().note().unwrap();
    assert_eq!(note.block.as_ref().unwrap().block, "b1");
    assert_eq!(real.names().len(), 2);
    real.act(Library::end_search);
    assert!(!real.library.search().is_on);
}

/// The first binding of the library can come after the tree is there. It ends the search that runs,
/// and the window starts it again.
#[test]
fn a_late_binding_in_the_real_core_ends_no_search() {
    let mut real = Real::start();
    real.until(|library| library.sidebar().tree.is_some());
    real.server.folder("", &["Raised beds.pdf", "Other.pdf"]);
    real.search("raised");
    let binding = real.core.library.binding();
    let late = News::Relist {
        leave: false,
        binding,
    };
    real.act(|library| library.news(late));
    real.until(|library| !library.search().is_busy);
    assert_eq!(real.names(), ["Raised beds.pdf", "Garden plan of ada.note"]);
}

#[test]
fn another_account_in_the_real_core_takes_everything_with_it() {
    let mut real = Real::start();
    real.act(|library| library.show(At::All));
    real.until(|library| library.sidebar().tree.is_some() && library.rows().len() == 1);
    let id = real.library.rows().id(0).unwrap();
    real.act(|library| library.click(&id));
    assert!(real.library.place().note().is_some());

    let key = real.log_in_bob();
    real.until(|library| library.place().note().is_none());
    real.act(|library| library.show(At::All));
    real.until(|library| library.rows().len() == 1);
    assert_eq!(real.names(), ["Garden plan of bob.note"]);
    assert_eq!(real.library.memory().account, Some(key));
}

const NOTE: &str = "INBOX/Garden plan of ada.note";
const RENAMED: &str = "INBOX/Seeds.note";

/// The blocks of each page.
fn texts(library: &Library) -> Vec<Vec<String>> {
    let read = library.note().and_then(|note| note.text());
    let pages = read.iter().flat_map(|read| read.pages());
    let blocks = pages.map(|page| page.blocks().map(|(_, text)| text.to_owned()).collect());
    blocks.collect()
}

/// Draws the first page until it shows.
fn until_page(real: &mut Real, page: usize) {
    let shows = |library: &Library| {
        let note = library.note().unwrap();
        matches!(note.images().look(page), Look::Shown(_))
    };
    while !shows(&real.library) {
        let sight = super::pages::sight(page..=page);
        real.act(|library| library.pages_in_view(sight, super::facts::NOW));
        if real.library.take_picture().is_none() && !shows(&real.library) {
            real.step();
        }
    }
}

/// The rename is on the server at once, and in the store only after the next sync.
#[test]
fn a_note_in_the_real_core_that_is_renamed_while_it_is_open() {
    let mut real = Real::start();
    real.until(|library| library.sidebar().tree.is_some());
    real.act(|library| library.open_note(NOTE, None));
    real.until(|library| texts(library).len() == 2);
    let text = [vec!["# Two raised beds\nTomatoes".to_owned()], vec![]];
    assert_eq!(texts(&real.library), text);
    until_page(&mut real, 0);

    let change = Change {
        from: NOTE.to_owned(),
        to: Some(RENAMED.to_owned()),
    };
    *real.server.note.lock().unwrap() = "Seeds.note";
    real.act(|library| library.follow(&change));
    assert_eq!(texts(&real.library), text);
    until_page(&mut real, 1);
    // The OCR read more of it. The store still has it at the old path.
    let stored = real
        .dir
        .path()
        .join("data/pipeline/ada/notes/key-ada-4.json");
    let more = std::fs::read_to_string(&stored).unwrap();
    // In one step, as the pipeline does it: without its note in the lists the rename would end.
    let next = real.dir.path().join("next.json");
    std::fs::write(&next, more.replace("Tomatoes", "Beans")).unwrap();
    std::fs::rename(&next, &stored).unwrap();
    let changed = NotesChanged {
        paths: vec![NOTE.to_owned()],
    };
    real.act(|library| library.notes_changed(&changed));
    real.until(|library| texts(library)[0] == ["# Two raised beds\nBeans"]);
    assert_eq!(real.library.note_title().as_deref(), Some("Seeds"));
}

/// It is closed directly after its pages were asked for at the new path, and never read there.
#[test]
fn the_pages_of_a_renamed_note_end_in_the_real_core() {
    let mut real = Real::start();
    real.until(|library| library.sidebar().tree.is_some());
    real.act(|library| library.open_note(NOTE, None));
    real.until(|library| texts(library).len() == 2);
    std::fs::write(real.dir.path().join("slow"), "").unwrap();
    *real.server.note.lock().unwrap() = "Seeds.note";
    let change = Change {
        from: NOTE.to_owned(),
        to: Some(RENAMED.to_owned()),
    };
    real.act(|library| library.follow(&change));
    real.act(|library| library.pages_in_view(super::pages::sight(0..=0), super::facts::NOW));
    let start = std::time::Instant::now();
    let until = |done: &dyn Fn() -> bool| {
        while !done() {
            assert!(start.elapsed() < GUARD, "it does not come");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let drawing = || {
        let said = std::fs::read_to_string(real.dir.path().join("drawing")).ok()?;
        Some(said.strip_suffix(" .\n")?.to_owned())
    };
    // Read once: the program for the next page writes the file anew, and it is empty for a moment.
    let process = std::cell::OnceCell::new();
    until(&|| drawing().is_some_and(|said| process.set(said).is_ok()));
    let process = process.into_inner().unwrap();
    let runs = || {
        let mut asks = std::process::Command::new("ps");
        asks.args(["-o", "stat=", "-p", &process]);
        let said = asks.output().unwrap().stdout;
        !said.is_empty() && !said.starts_with(b"Z")
    };
    assert!(runs());
    let commands = real.library.close_note();
    real.worker.run(commands);
    until(&|| !runs());
}

#[test]
fn a_note_in_the_real_core_that_is_renamed_while_it_is_read() {
    let mut real = Real::start();
    real.until(|library| library.sidebar().tree.is_some());
    *real.server.note.lock().unwrap() = "Seeds.note";
    real.act(|library| library.open_note(NOTE, None));
    real.until(|library| library.note().unwrap().error().is_some());
    assert_eq!(real.library.note().unwrap().error(), Some(NOTE_GONE));
    let change = Change {
        from: NOTE.to_owned(),
        to: Some(RENAMED.to_owned()),
    };
    real.act(|library| library.follow(&change));
    real.until(|library| !texts(library).is_empty());
    assert_eq!(texts(&real.library)[0], ["# Two raised beds\nTomatoes"]);
    until_page(&mut real, 0);
}

/// The jobs hear the same core as the window, and each of them all of it.
#[test]
fn the_jobs_of_the_real_core_go_with_its_account() {
    let mut real = Real::start();
    real.until(|library| library.sidebar().tree.is_some());
    let ctx = real.frames.0.clone();
    let own = ctx.clone();
    let wake = move || own.request_repaint_of(ViewportId::ROOT);
    let files = FileWorker::start(real.core.clone(), &real.events, ctx, wake).unwrap();
    let mut work = Work::new(real.library.memory().account.as_deref());
    files.run(work.new_folder(&real.library.folder("INBOX"), "Manuals"));
    let mut until_rows = |real: &Real, wanted: usize| loop {
        for answer in files.answers() {
            files.run(answer.tell(&mut work, 0));
        }
        let lines = work.jobs.lines().iter();
        let failed =
            |line: &&JobLine| matches!(line, JobLine::Job(row) if row.tone == Tone::Failed);
        if lines.filter(failed).count() == wanted {
            break;
        }
        real.frames.next();
    };
    // This server makes no folders.
    until_rows(&real, 1);
    let bob = real.log_in_bob();
    until_rows(&real, 0);
    // The window hears it too.
    real.act(|library| library.show(At::All));
    real.until(|library| {
        library.memory().account.as_ref() == Some(&bob) && library.rows().len() == 1
    });
    assert_eq!(real.names(), ["Garden plan of bob.note"]);
}

/// The number of the binding goes on to the core with each call: in another one nothing is done.
#[test]
fn the_real_core_does_nothing_in_another_binding() {
    let mut real = Real::start();
    real.until(|library| library.sidebar().tree.is_some());
    let core: &dyn FileCore = &*real.core;
    let now = core.binding().generation;
    let of = now + 1;
    let b = Which::Id(5);
    let key = "9/INBOX/b.pdf";
    let jobs: [(&str, &dyn Fn() -> Job); 6] = [
        ("new folder", &|| core.new_folder(of, "INBOX", "n")),
        ("rename", &|| core.rename(of, &b, "c.pdf")),
        ("move", &|| core.move_to(of, &b, "EXPORT")),
        ("delete", &|| {
            let (job, find) = core.delete(of, &b);
            assert!(find.is_none());
            job
        }),
        ("restore", &|| core.restore(of, key, None)),
        ("empty", &|| core.empty_bin(of)),
    ];
    let quiet = |name: &str| {
        let request = real.server.requests.try_recv();
        assert!(request.is_err(), "{name}: {request:?}");
    };
    for (name, call) in jobs {
        let job = call();
        assert_eq!(job.state, JobState::Cancelled, "{name}");
        assert_eq!(job.text.as_deref(), Some(CHANGED), "{name}");
        quiet(name);
    }
    let path = real.dir.path().join("up.txt");
    std::fs::write(&path, "text").unwrap();
    // The files are there, so only the binding can be the reason.
    let drop = core.add_files(now, vec![path.clone()]).unwrap();
    let changed = || Some(CHANGED.to_owned());
    let calls: [(&str, &dyn Fn() -> Option<String>); 4] = [
        ("look up", &|| {
            core.look_up(of, "INBOX/b.pdf", EntryKind::File).err()
        }),
        ("download", &|| core.download(of, &b).err()),
        ("add files", &|| {
            core.add_files(of, vec![path.clone()]).err()
        }),
        ("upload", &|| {
            core.upload(of, drop, "INBOX", false, None).err()
        }),
    ];
    for (name, call) in calls {
        assert_eq!(call(), changed(), "{name}");
        quiet(name);
    }
    assert_eq!(core.recycle(of, None), Err(LibraryError::Changed));
    quiet("recycle");
}

/// Each call of the jobs asks the server for what its name says, with all that it was given.
#[test]
fn the_real_core_does_what_the_jobs_ask_for() {
    let mut real = Real::start();
    real.until(|library| library.sidebar().tree.is_some());
    let core: &dyn FileCore = &*real.core;
    let of = core.binding().generation;
    assert_eq!(of, real.library.folder("INBOX").generation);
    let asked = |wanted: &[&str]| {
        for line in wanted {
            let request = real.server.requests.recv_timeout(GUARD).unwrap();
            assert_eq!(&request, line);
        }
    };
    let b = Which::Id(5);
    let (read, bin) = ("GET /entries/5", "GET /recycle");

    core.new_folder(of, "INBOX", "n");
    asked(&[r#"POST /folders {"path":"INBOX/n"}"#]);
    core.rename(of, &b, "c.pdf");
    asked(&[read, r#"POST /move {"id":5,"to":"INBOX/c.pdf"}"#]);
    core.move_to(of, &b, "EXPORT");
    asked(&[read, r#"POST /move {"id":5,"to":"EXPORT/b.pdf"}"#]);
    // The bin had it before, so it is not clear which one it is.
    let (job, find) = core.delete(of, &b);
    asked(&[read, bin, "DELETE /entries/5"]);
    assert_eq!(job.result.as_deref(), Some("INBOX/b.pdf"));
    assert_eq!(find.unwrap()(), None);
    asked(&[bin]);
    let key = "9/INBOX/b.pdf";
    core.restore(of, key, None);
    asked(&[r#"POST /recycle/restore {"key":"9/INBOX/b.pdf"}"#]);
    core.restore(of, key, Some("INBOX/d.pdf"));
    asked(&[r#"POST /recycle/restore {"key":"9/INBOX/b.pdf","path":"INBOX/d.pdf"}"#]);
    core.empty_bin(of);
    asked(&["POST /recycle/empty"]);
    assert_eq!(core.recycle(of, None).unwrap().items.len(), 1);
    asked(&[bin]);
    assert_eq!(core.recycle(of, Some("n1")).unwrap().items.len(), 0);
    asked(&["GET /recycle?cursor=n1"]);

    let look = |path: &str, kind| core.look_up(of, path, kind).unwrap();
    assert_eq!(look("INBOX/b.pdf", EntryKind::File), Some(5));
    asked(&["GET /entries?path=INBOX%2Fb.pdf"]);
    assert_eq!(look("INBOX/b.pdf", EntryKind::Folder), None);
    asked(&["GET /entries?path=INBOX%2Fb.pdf"]);

    // A load that fails, once more, and given up.
    let load = core.download(of, &b).unwrap();
    asked(&[read]);
    let until = |done: &dyn Fn() -> bool| {
        let start = std::time::Instant::now();
        while !done() {
            assert!(start.elapsed() < GUARD, "it does not come");
            std::thread::yield_now();
        }
    };
    let loads = |wanted: usize| {
        let mut left = wanted;
        while left > 0 {
            let request = real.server.requests.recv_timeout(GUARD).unwrap();
            left -= usize::from(request.starts_with("GET /files/5"));
        }
    };
    loads(1);
    until(&|| core.retry(load).is_ok());
    loads(1);
    core.cancel(load);
    until(&|| core.retry(load).is_err());

    // Uploads: one is new, and one is there already.
    let file = |name: &str| {
        let path = real.dir.path().join(name);
        std::fs::write(&path, "text").unwrap();
        vec![path]
    };
    let drop = core.add_files(of, file("up.txt")).unwrap();
    assert!(
        core.upload(of, drop, "INBOX", false, None)
            .unwrap()
            .is_none()
    );
    let comes = |wanted: &str| {
        let start = real.server.requests.recv_timeout(GUARD).unwrap();
        assert!(start.starts_with(wanted), "{start}");
    };
    comes("GET /entries?path=INBOX%2Fup.txt");
    comes("PUT /files?path=INBOX%2Fup.txt");
    core.cancel_drop(drop);
    let drop = core.add_files(of, file("there.txt")).unwrap();
    let _ = core.upload(of, drop, "INBOX", false, None);
    comes("GET /entries?path=INBOX%2Fthere.txt");
    comes("PUT /files?path=INBOX%2Fthere.txt");
    // The numbers of the jobs only grow.
    let next = (load..load + 20).collect::<Vec<_>>();
    until(&|| {
        next.iter()
            .any(|job| core.answer(*job, Choice::Skip).is_ok())
    });
    assert!(
        next.iter()
            .all(|job| core.answer(*job, Choice::Skip).is_err())
    );
    // A drop that was cancelled is gone.
    let drop = core.add_files(of, file("no.txt")).unwrap();
    core.cancel_drop(drop);
    assert!(core.upload(of, drop, "INBOX", false, None).is_err());
    // Something else than the user saw.
    let folder = Which::At {
        path: "INBOX/b.pdf".to_owned(),
        kind: EntryKind::Folder,
    };
    let why = core.download(of, &folder).unwrap_err();
    assert_eq!(why, "This folder is not there anymore.");
    assert!(core.reveal("/not/ours.pdf").is_err());
}
