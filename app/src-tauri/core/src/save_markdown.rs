//! Save Markdown (spec 4): the open note's Markdown into a file the user picks. The text is the
//! one the library serves to agents, made by the bundled sidecar (`notedown pipeline note`).
//! The review's button, the File menu item and a note's context menu all run [`save_with`].

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::config::AppConfig;
use crate::notes::{NoteSummary, Notes};
use crate::process::{self, SpawnFn};

/// How long the sidecar may take for one note.
pub const NOTE_TIMEOUT: Duration = Duration::from_secs(30);

/// What a save says for a note without text.
pub const NO_TEXT: &str = "This note has no text yet.";

/// The text of the File menu item and of the context menu item.
pub const MENU_TEXT: &str = "Save Markdown...";

/// The title of the dialog that shows a failed save.
pub const ERROR_TITLE: &str = "Save Markdown";

/// What the File menu item saves: the note the review shows (its wire path), whether it has
/// text, and whether the library window is in front. Only all three enable the item, so
/// Cmd+Shift+S in Settings never saves the note of a hidden library.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SaveState {
    pub path: Option<String>,
    pub can_save: bool,
    pub library_front: bool,
}

impl SaveState {
    /// The note the File menu item saves now, if any.
    pub fn target(&self) -> Option<&str> {
        self.path
            .as_deref()
            .filter(|_| self.can_save && self.library_front)
    }
}

/// The [`SaveState`] of the app, and whether a save panel is open.
#[derive(Default)]
pub struct SaveTarget {
    state: Mutex<SaveState>,
    saving: AtomicBool,
}

/// The one save that runs; dropped, the next may start.
pub struct SaveTurn<'a>(&'a AtomicBool);

impl SaveTarget {
    /// The turn of a save (of Markdown or of an image), `None` while a save panel is open.
    pub fn turn(&self) -> Option<SaveTurn<'_>> {
        SaveTurn::take(&self.saving)
    }

    /// The note the File menu item saves now, if any (see [`SaveState::target`]).
    pub fn note(&self) -> Option<String> {
        self.lock().target().map(str::to_owned)
    }

    /// Changes the [`SaveState`] and answers whether the File menu item has a note to save now.
    pub fn change(&self, change: impl FnOnce(&mut SaveState)) -> bool {
        let mut state = self.lock();
        change(&mut state);
        state.target().is_some()
    }

    fn lock(&self) -> MutexGuard<'_, SaveState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<'a> SaveTurn<'a> {
    /// The turn, `None` while another save runs (its panel is open).
    pub fn take(saving: &'a AtomicBool) -> Option<Self> {
        (!saving.swap(true, Ordering::SeqCst)).then_some(SaveTurn(saving))
    }
}

impl Drop for SaveTurn<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// The file name a save proposes for a note titled `title`: `<title>.md` (see [`safe_title`]).
pub fn file_name(title: &str) -> String {
    format!("{}.md", safe_title(title))
}

/// A note's title as the start of a file name: "/" and ":" (which a Mac file name cannot hold)
/// as "-" and no leading dot. A note without a title is "Note".
pub fn safe_title(title: &str) -> String {
    // A leading dot would make a hidden file.
    let title = title.trim().trim_start_matches('.').trim();
    if title.is_empty() {
        return "Note".to_owned();
    }
    title
        .chars()
        .map(|c| if c == '/' || c == ':' { '-' } else { c })
        .collect()
}

/// The folder the save dialog opens in: the folder of the last save while it is a folder,
/// else Downloads.
pub fn start_folder(last: Option<&Path>, downloads: &Path) -> PathBuf {
    match last {
        Some(dir) if dir.is_dir() => dir.to_path_buf(),
        _ => downloads.to_path_buf(),
    }
}

/// The arguments of `pipeline note`: `--account` only when the config names one, and the key
/// in one argument, so a key that starts with `-` is never read as an option.
fn note_args(config: &AppConfig, key: &str) -> Vec<String> {
    let mut args = vec![
        "pipeline".to_owned(),
        "note".to_owned(),
        "--data".to_owned(),
        config.data_dir.to_string_lossy().into_owned(),
    ];
    if let Some(account) = config.account_slug() {
        args.extend(["--account".to_owned(), account.to_owned()]);
    }
    args.push(format!("--key={key}"));
    args
}

/// The Markdown of note `key`: what `notedown pipeline note` prints, the same text as the
/// note's file in the Markdown folder. Blocking, at most [`NOTE_TIMEOUT`].
pub fn markdown_of(spawn: &SpawnFn, config: &AppConfig, key: &str) -> Result<String, String> {
    let not_read = "Notedown could not read the text of the note.";
    let output = process::run_bounded(spawn, &note_args(config, key), NOTE_TIMEOUT)
        .map_err(|why| format!("{not_read} {why}"))?;
    if !output.status.success() {
        return Err(format!(
            "{not_read} {}",
            process::error_text(&output.stderr, output.status)
        ));
    }
    String::from_utf8(output.stdout).map_err(|_| not_read.to_owned())
}

/// Writes `text` to `path`: into a temp file in the same folder, then renamed over `path`, so
/// the file is never half written. The temp file is removed when that fails. The folder is
/// synced after the rename, so the new name survives a crash too. A link at `path` stays, and the
/// file behind it is written.
pub fn write_atomically(path: &Path, text: impl AsRef<[u8]>) -> Result<(), String> {
    write_with_mode(&behind_link(path), text.as_ref(), 0o666)
}

/// [`write_atomically`] for a file that only its owner may read (mode 0600). Nobody picked its place, so
/// a link there is not followed: it is replaced, and what it leads to stays as it is.
pub fn write_private_atomically(path: &Path, bytes: impl AsRef<[u8]>) -> Result<(), String> {
    write_with_mode(path, bytes.as_ref(), 0o600)
}

fn write_with_mode(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    fill_atomically(path, mode, |file| file.write_all(bytes))
        .map_err(|e| format!("The file {} was not saved: {e}", path.display()))
}

/// Puts what `fill` writes at `path`, whole or not at all: see [`write_atomically`]. `mode` is the
/// mode of a new file before the umask.
pub(crate) fn fill_atomically(
    path: &Path,
    mode: u32,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let next = || NEXT.fetch_add(1, Ordering::Relaxed);
    let (temp, mut file) = hidden_file(folder_of(path), mode, next)?;
    let written = fill(&mut file)
        .and_then(|()| sync(&file))
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
        return written;
    }
    sync_folder_of(path);
    Ok(())
}

/// Brings a file to the disk.
pub(crate) fn sync(file: &File) -> io::Result<()> {
    let less = || loop {
        // SAFETY: the descriptor is open as long as `file` is.
        if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
            return Ok(());
        }
        let why = io::Error::last_os_error();
        if why.kind() != io::ErrorKind::Interrupted {
            return Err(why);
        }
    };
    sync_with(|| file.sync_all(), less)
}

/// `full` also empties the cache of the drive. Some volumes, such as those of some network servers, do
/// not have it, and some have no sync at all: then the file is written all the same.
fn sync_with(
    full: impl FnOnce() -> io::Result<()>,
    less: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let is_unknown = |why: &io::Error| {
        let codes = [libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOTTY, libc::EINVAL];
        why.raw_os_error().is_some_and(|code| codes.contains(&code))
    };
    match full() {
        Err(why) if is_unknown(&why) => less().or_else(|why| match is_unknown(&why) {
            true => Ok(()),
            false => Err(why),
        }),
        done => done,
    }
}

/// The new name in `dir` survives a crash too. The file is saved: a folder that cannot be synced does not
/// undo that.
pub(crate) fn sync_folder_of(path: &Path) {
    if let Ok(folder) = File::open(folder_of(path)) {
        let _ = folder.sync_all();
    }
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new("."))
}

/// Where a file that the user picked is written: a link stays, and the file behind it is the one. A link
/// that leads nowhere is replaced.
pub(crate) fn behind_link(path: &Path) -> PathBuf {
    let behind = path.is_symlink().then(|| path.canonicalize().ok());
    behind.flatten().unwrap_or_else(|| path.to_owned())
}

/// A new hidden file in `dir`, with its path. A name that a process of before left is not taken.
fn hidden_file(
    dir: &Path,
    mode: u32,
    mut next: impl FnMut() -> u64,
) -> io::Result<(PathBuf, File)> {
    loop {
        // A fixed name: the user's name may be near the 255 bytes a name can have, and the temp file
        // must fit as well.
        let path = dir.join(format!(
            ".notedown-save.{}.{}.tmp",
            std::process::id(),
            next()
        ));
        let mut options = File::options();
        match options.write(true).create_new(true).mode(mode).open(&path) {
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made.map(|file| (path, file)),
        }
    }
}

/// Where a save comes from, which says what a path the index does not know means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFrom {
    /// The review (its button, the File menu): it keeps its path while it is open, so an
    /// unknown path is a note moved or renamed meanwhile.
    Review,
    /// A row of a list (a context menu): it names the note where it is now, so an unknown path
    /// is a note the OCR has not read yet.
    List,
}

/// A save of the note at `path` with its steps given: `ask` is the save dialog (`None` for
/// Cancel), `markdown` reads the text and `remember` keeps the folder of the saved file. A
/// note without text is refused with [`NO_TEXT`]. A note the index does not know at `path` is
/// refused with [`NOTE_GONE`](crate::notes::NOTE_GONE) from the review (moved or renamed while
/// it was open), and with [`NO_TEXT`] from a list (not read yet).
pub fn save_with(
    notes: &Notes,
    path: &str,
    from: SaveFrom,
    ask: impl FnOnce(&NoteSummary) -> Option<PathBuf>,
    markdown: impl FnOnce(&NoteSummary) -> Result<String, String>,
    remember: impl FnOnce(&Path),
) -> Result<Option<PathBuf>, String> {
    let Some(note) = notes.at_path(path) else {
        return Err(match from {
            SaveFrom::Review => crate::notes::NOTE_GONE,
            SaveFrom::List => NO_TEXT,
        }
        .to_owned());
    };
    if note.pages_with_text == 0 {
        return Err(NO_TEXT.to_owned());
    }
    let Some(target) = ask(&note) else {
        return Ok(None);
    };
    let text = markdown(&note)?;
    write_atomically(&target, &text)?;
    if let Some(dir) = target.parent() {
        remember(dir);
    }
    Ok(Some(target))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::config::Mode;

    #[test]
    fn the_file_name_is_the_title_with_safe_characters() {
        for (title, name) in [
            ("Plan", "Plan.md"),
            ("a/b:c", "a-b-c.md"),
            ("", "Note.md"),
            ("Meeting 2026", "Meeting 2026.md"),
            // No hidden file: leading dots go.
            (".plan", "plan.md"),
            ("...", "Note.md"),
        ] {
            assert_eq!(file_name(title), name, "{title:?}");
        }
    }

    #[test]
    fn the_file_item_saves_only_a_note_with_text_in_the_library_in_front() {
        let state = |path: Option<&str>, can_save, library_front| SaveState {
            path: path.map(str::to_owned),
            can_save,
            library_front,
        };
        assert_eq!(
            state(Some("N/a.note"), true, true).target(),
            Some("N/a.note")
        );
        // Settings in front of a hidden or unfocused library: nothing to save.
        assert_eq!(state(Some("N/a.note"), true, false).target(), None);
        assert_eq!(state(Some("N/a.note"), false, true).target(), None);
        assert_eq!(state(None, true, true).target(), None);
    }

    #[test]
    fn one_save_at_a_time() {
        let saving = AtomicBool::new(false);
        let first = SaveTurn::take(&saving).expect("the first save");
        assert!(SaveTurn::take(&saving).is_none(), "a second panel");
        drop(first);
        assert!(SaveTurn::take(&saving).is_some(), "free again");
    }

    #[test]
    fn the_start_folder_is_the_last_one_while_it_is_a_folder() {
        let last = tempfile::tempdir().unwrap();
        let downloads = Path::new("/Users/someone/Downloads");
        assert_eq!(start_folder(Some(last.path()), downloads), last.path());
        assert_eq!(start_folder(None, downloads), downloads);
        let gone = last.path().join("gone");
        assert_eq!(start_folder(Some(&gone), downloads), downloads);
        // A file where the folder was is no folder.
        let file = last.path().join("file");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(start_folder(Some(&file), downloads), downloads);
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_write_leaves_only_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Plan.md");
        write_atomically(&path, "# Plan\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Plan\n");
        // A second write replaces the file.
        write_atomically(&path, "# Plan 2\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Plan 2\n");
        assert_eq!(entries(dir.path()), ["Plan.md"]);
    }

    /// Some network servers do not know the sync of macOS, and some know none.
    #[test]
    fn a_volume_without_a_sync_still_gets_its_file() {
        let fails = |code| move || Err(io::Error::from_raw_os_error(code));
        let less = std::cell::Cell::new(0);
        let works = || {
            less.set(less.get() + 1);
            Ok(())
        };
        for unknown in [libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOTTY, libc::EINVAL] {
            less.set(0);
            sync_with(fails(unknown), works).unwrap();
            assert_eq!(less.get(), 1, "{unknown}");
            sync_with(fails(unknown), fails(libc::EINVAL)).unwrap();
            // The less one can find a real fault too.
            let full = sync_with(fails(unknown), fails(libc::ENOSPC)).unwrap_err();
            assert_eq!(full.raw_os_error(), Some(libc::ENOSPC));
        }
        less.set(0);
        let broken = sync_with(fails(libc::EIO), works).unwrap_err();
        assert_eq!((broken.raw_os_error(), less.get()), (Some(libc::EIO), 0));
        sync_with(|| Ok(()), works).unwrap();
        assert_eq!(less.get(), 0);
    }

    /// Another process with the same number left it.
    #[test]
    fn a_leftover_does_not_end_the_next_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut left = Vec::new();
        for wanted in 0..3 {
            let mut numbers = 0..;
            let (path, _) = hidden_file(dir.path(), 0o600, || numbers.next().unwrap()).unwrap();
            let name = format!(".notedown-save.{}.{wanted}.tmp", std::process::id());
            assert_eq!(path, dir.path().join(&name));
            left.push(name);
        }
        assert_eq!(entries(dir.path()), left);
        let gone = dir.path().join("gone");
        let why = hidden_file(&gone, 0o600, || 0).unwrap_err();
        assert_eq!(why.kind(), io::ErrorKind::NotFound);
    }

    /// The file behind it is the one that the user means.
    #[test]
    fn a_link_stays_and_its_file_is_written() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("Plan.md"), "old").unwrap();
        let link = dir.path().join("Plan.md");
        symlink("real/Plan.md", &link).unwrap();
        write_atomically(&link, "new").unwrap();
        assert!(link.is_symlink());
        assert_eq!(
            std::fs::read_to_string(real.join("Plan.md")).unwrap(),
            "new"
        );
        assert_eq!(entries(&real), ["Plan.md"]);
        // One that leads nowhere is replaced.
        std::fs::remove_file(real.join("Plan.md")).unwrap();
        write_atomically(&link, "again").unwrap();
        assert!(!link.is_symlink());
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "again");
    }

    #[test]
    fn a_private_file_does_not_go_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other");
        std::fs::write(&other, "old").unwrap();
        let link = dir.path().join("private");
        std::os::unix::fs::symlink(&other, &link).unwrap();
        write_private_atomically(&link, "new").unwrap();
        assert!(!link.is_symlink());
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "old");
    }

    #[test]
    fn a_failed_write_removes_its_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        // The target is a folder that is not empty: the temp file is written, the rename fails.
        let path = dir.path().join("Plan.md");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("inside"), "x").unwrap();
        assert!(write_atomically(&path, "# Plan\n").is_err());
        assert_eq!(entries(dir.path()), ["Plan.md"]);
        assert_eq!(entries(&path), ["inside"]);
    }

    fn config(account: Option<&str>) -> AppConfig {
        AppConfig {
            mode: Mode::Local,
            data_dir: PathBuf::from("/nowhere/data"),
            account: account.map(str::to_owned),
            ..AppConfig::default()
        }
    }

    /// A fake `notedown` that saves its arguments, one per line, prints `stdout` and ends
    /// with `code` (printing `error: failed` to stderr when that is not 0).
    fn sidecar(dir: &Path, stdout: &str, code: i32) -> SpawnFn {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(dir.join("out.md"), stdout).unwrap();
        let path = dir.join("notedown");
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done > '{}'\ncat '{}'\n\
                 [ {code} -ne 0 ] && echo 'error: failed' >&2\nexit {code}\n",
                dir.join("args").display(),
                dir.join("out.md").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        crate::process::spawn_program(path)
    }

    fn args(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("args"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn markdown_of_runs_pipeline_note_and_reads_its_output() {
        let dir = tempfile::tempdir().unwrap();
        let spawn = sidecar(dir.path(), "# Plan\n\n## Page 1\n", 0);
        assert_eq!(
            markdown_of(&spawn, &config(Some("someone")), "F1").unwrap(),
            "# Plan\n\n## Page 1\n"
        );
        assert_eq!(
            args(dir.path()),
            [
                "pipeline",
                "note",
                "--data",
                "/nowhere/data",
                "--account",
                "someone",
                "--key=F1"
            ]
        );
        // Without an account in the config the sidecar picks the only one.
        markdown_of(&spawn, &config(None), "-k").unwrap();
        assert_eq!(
            args(dir.path()),
            ["pipeline", "note", "--data", "/nowhere/data", "--key=-k"]
        );
    }

    #[test]
    fn a_failed_pipeline_note_gives_its_error() {
        let dir = tempfile::tempdir().unwrap();
        let spawn = sidecar(dir.path(), "", 1);
        let error = markdown_of(&spawn, &config(None), "F1").unwrap_err();
        assert!(error.contains("failed"), "{error}");
    }

    /// A notes index over a store with note `A` (`NOTE/Note/Plan.note`): with text on its
    /// first page when `text`, else with its pages still waiting.
    fn notes_with(text: bool) -> (Notes, tempfile::TempDir, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let dir = data.path().join("pipeline").join("someone").join("notes");
        std::fs::create_dir_all(&dir).unwrap();
        let page = if text {
            serde_json::json!({"pageId": "P1", "seq": 4, "blocks": [{"id": "b1", "text": "Hi"}]})
        } else {
            serde_json::json!({"pageId": "P1", "blocks": []})
        };
        let note = serde_json::json!({
            "key": "A",
            "path": "NOTE/Note/Plan.note",
            "title": "Plan",
            "pages": [page],
        });
        std::fs::write(dir.join("A.json"), note.to_string()).unwrap();
        let root = data.path().to_path_buf();
        let notes = Notes::new(
            Arc::new(move || (root.clone(), Some("someone".to_owned()))),
            config.path().to_path_buf(),
            Arc::new(|_| {}),
        );
        notes.all();
        (notes, data, config)
    }

    #[test]
    fn a_note_without_text_is_not_saved() {
        let (notes, _data, _config) = notes_with(false);
        let result = save_with(
            &notes,
            "NOTE/Note/Plan.note",
            SaveFrom::Review,
            |_| panic!("no dialog"),
            |_| panic!("no sidecar"),
            |_| panic!("nothing to remember"),
        );
        assert_eq!(result, Err(NO_TEXT.to_owned()));
    }

    #[test]
    fn a_note_moved_away_while_open_is_not_there_anymore() {
        // The review keeps the old path after a move or rename: the index knows no note there.
        let (notes, _data, _config) = notes_with(true);
        let result = save_with(
            &notes,
            "NOTE/Note/Other.note",
            SaveFrom::Review,
            |_| panic!("no dialog"),
            |_| panic!("no sidecar"),
            |_| panic!("nothing to remember"),
        );
        assert_eq!(result, Err(crate::notes::NOTE_GONE.to_owned()));
    }

    #[test]
    fn an_unread_note_from_a_list_has_no_text_yet() {
        // A list row names the note where it is now. The index does not know a note the OCR
        // has not read yet (or the menu was enabled while a scan held the index).
        let (notes, _data, _config) = notes_with(true);
        let result = save_with(
            &notes,
            "NOTE/Note/Unread.note",
            SaveFrom::List,
            |_| panic!("no dialog"),
            |_| panic!("no sidecar"),
            |_| panic!("nothing to remember"),
        );
        assert_eq!(result, Err(NO_TEXT.to_owned()));
    }

    #[test]
    fn a_long_file_name_saves() {
        // A name near the 255 bytes a file name may have: the temp file must fit too.
        let dir = tempfile::tempdir().unwrap();
        let name = format!("{}.md", "n".repeat(250));
        assert_eq!(name.len(), 253);
        let path = dir.path().join(&name);
        write_atomically(&path, "# Long\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Long\n");
        assert_eq!(entries(dir.path()), [name]);
    }

    #[test]
    fn a_cancelled_dialog_saves_nothing() {
        let (notes, _data, _config) = notes_with(true);
        let result = save_with(
            &notes,
            "NOTE/Note/Plan.note",
            SaveFrom::Review,
            |note| {
                assert_eq!(note.title, "Plan");
                None
            },
            |_| panic!("no sidecar"),
            |_| panic!("nothing to remember"),
        );
        assert_eq!(result, Ok(None));
    }

    #[test]
    fn a_save_writes_the_file_and_remembers_its_folder() {
        let (notes, _data, _config) = notes_with(true);
        let out = tempfile::tempdir().unwrap();
        let target = out.path().join("Plan.md");
        let mut remembered = None;
        let result = save_with(
            &notes,
            "NOTE/Note/Plan.note",
            SaveFrom::Review,
            |_| Some(target.clone()),
            |note| {
                assert_eq!(note.key, "A");
                Ok("# Plan\n".to_owned())
            },
            |dir| remembered = Some(dir.to_path_buf()),
        );
        assert_eq!(result, Ok(Some(target.clone())));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "# Plan\n");
        assert_eq!(remembered.as_deref(), Some(out.path()));
    }
}
