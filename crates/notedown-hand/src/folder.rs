//! What the own hand keeps on disk for one account: `<data>/hand/<slug>`.
//!
//! This is the most private data of notedown: a model can imitate a handwriting. The folders
//! have mode 0700 and the files 0600. Texts and strokes never get into an error or a `Debug`
//! output.
//!
//! Two processes can work on the folder at the same time and each can be killed at any moment.
//! Every file changes with a rename, so a reader needs no lock and sees the old or the new
//! file. Every change holds the write lock `<data>/hand/.lock` for a moment. It is outside of
//! the account folders, so that [`HandFolder::delete`] never removes a lock that another
//! process waits for.
//!
//! The folder can be removed at any time, with its account or by another process, and the next
//! account can have the same name. So the first write of a [`HandFolder`], or
//! [`HandFolder::claim`], keeps the lock file of the folder open. Each later write checks under
//! the write lock that the folder still has this very file, else it is [`Error::Gone`].

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{File, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use notedown_cloud::auth::validate_slug;
use notedown_cloud::fsutil::{create_dirs_below, is_same_file, rename_durable, write_atomic_in};
use notedown_cloud::hand::{self, HAND_DIR, LOCK_FILE as LOCK, WriteLock};
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Error, Stroke};

const ANSWERS: &str = "answers.json";
const DRAWN: &str = "drawn.json";
const LOOK: &str = "look.json";
const MINE: &str = "mine.fchw";
const BEFORE: &str = "before.fchw";
/// A new model before it gets the name [`MINE`].
const NEW: &str = ".new.fchw";
/// The model in use while [`HandFolder::swap_models`] works.
const ASIDE: &str = ".aside.fchw";
const VERSION: u32 = 1;

/// What the person said about a line that was read: the right text, or not to learn from it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    Text(String),
    /// `{"leaveOut": true}`
    #[serde(serialize_with = "write_true", deserialize_with = "read_true")]
    LeaveOut,
}

fn write_true<S: Serializer>(s: S) -> Result<S::Ok, S::Error> {
    s.serialize_bool(true)
}

fn read_true<'de, D: Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    if bool::deserialize(d)? {
        Ok(())
    } else {
        Err(D::Error::custom("leaveOut is always true"))
    }
}

impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Answer::Text(text) => write!(f, "Text({} characters)", text.chars().count()),
            Answer::LeaveOut => f.write_str("LeaveOut"),
        }
    }
}

/// A line that the person wrote for the learning, with its text.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Drawn {
    pub text: String,
    pub strokes: Vec<Stroke>,
}

impl fmt::Debug for Drawn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (chars, strokes) = (self.text.chars().count(), self.strokes.len());
        write!(f, "Drawn({chars} characters, {strokes} strokes)")
    }
}

/// Read before the rest of a file: another version can have another shape.
#[derive(Deserialize)]
struct Head {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct AnswersFile {
    version: u32,
    answers: BTreeMap<String, Answer>,
}

#[derive(Serialize, Deserialize)]
struct DrawnFile {
    version: u32,
    lines: Vec<Drawn>,
}

#[derive(Serialize, Deserialize)]
struct LookFile {
    version: u32,
    look: serde_json::Value,
}

/// The private folder of one account. A clone writes into the same folder as the first.
#[derive(Debug, Clone)]
pub struct HandFolder {
    data: PathBuf,
    slug: String,
    /// `<data>/hand`
    root: PathBuf,
    /// `<data>/hand/<slug>`
    dir: PathBuf,
    /// The lock file of the folder that the first write found or made.
    claimed: Arc<OnceLock<File>>,
}

/// Held by the one learning of an account. It is free again when this is dropped or the
/// process dies.
#[derive(Debug)]
#[must_use = "the lock is free again when this is dropped"]
pub struct HandLock {
    _file: File,
}

impl HandFolder {
    /// The folder of the account `slug`. Creates nothing: without a folder there are no
    /// answers, no lines, no look and no model.
    pub fn at(data: &Path, slug: &str) -> Result<HandFolder, Error> {
        validate_slug(slug).map_err(|_| Error::Slug)?;
        let root = data.join(HAND_DIR);
        Ok(HandFolder {
            data: data.to_path_buf(),
            slug: slug.to_string(),
            dir: root.join(slug),
            root,
            claimed: Arc::default(),
        })
    }

    /// From now on this writes only into the folder that is there now; a missing one is made.
    /// Call it before anything is read that a later write depends on.
    pub fn claim(&self) -> Result<(), Error> {
        self.start_write().map(drop)
    }

    /// The answers by line id.
    pub fn answers(&self) -> Result<BTreeMap<String, Answer>, Error> {
        let file: Option<AnswersFile> = self.read_json(ANSWERS)?;
        Ok(file.map(|f| f.answers).unwrap_or_default())
    }

    /// Keep the answer for the line `id`. `None` takes it back.
    pub fn answer(&self, id: &str, answer: Option<Answer>) -> Result<(), Error> {
        let _lock = self.start_write()?;
        let mut answers = self.answers()?;
        match answer {
            Some(answer) => {
                answers.insert(id.to_string(), answer);
            }
            None => {
                if answers.remove(id).is_none() {
                    return Ok(());
                }
            }
        }
        self.write_json(
            ANSWERS,
            &AnswersFile {
                version: VERSION,
                answers,
            },
        )
    }

    /// The drawn lines in the order they were added.
    pub fn drawn(&self) -> Result<Vec<Drawn>, Error> {
        let file: Option<DrawnFile> = self.read_json(DRAWN)?;
        Ok(file.map(|f| f.lines).unwrap_or_default())
    }

    pub fn add_drawn(&self, line: Drawn) -> Result<(), Error> {
        // JSON has no NaN: it would be written as null and the file could never be read again.
        if !line
            .strokes
            .iter()
            .flatten()
            .flatten()
            .all(|v| v.is_finite())
        {
            return Err(Error::Point);
        }
        let _lock = self.start_write()?;
        let mut lines = self.drawn()?;
        lines.push(line);
        self.write_json(
            DRAWN,
            &DrawnFile {
                version: VERSION,
                lines,
            },
        )
    }

    /// Replace the look. A file of a newer version is refused and stays as it is. A damaged one
    /// is replaced: it is only the result of the last look and can be made again.
    pub fn save_look(&self, look: &serde_json::Value) -> Result<(), Error> {
        let _lock = self.start_write()?;
        match self.look() {
            Ok(_) | Err(Error::Damaged { .. }) => {}
            Err(e) => return Err(e),
        }
        self.write_json(
            LOOK,
            &LookFile {
                version: VERSION,
                look: look.clone(),
            },
        )
    }

    pub fn look(&self) -> Result<Option<serde_json::Value>, Error> {
        let file: Option<LookFile> = self.read_json(LOOK)?;
        Ok(file.map(|f| f.look))
    }

    /// The model in use.
    pub fn model(&self) -> Result<Option<Vec<u8>>, Error> {
        self.read(MINE)
    }

    /// Whether there is a [`model`](Self::model), without reading it.
    pub fn has_model(&self) -> bool {
        matches!(self.exists(), Ok(true)) && self.path(MINE).is_file()
    }

    /// Use a new model. The old one becomes the one before.
    pub fn keep_model(&self, bytes: &[u8]) -> Result<(), Error> {
        let _lock = self.start_write()?;
        // The new model is complete on disk before anything else changes. The old one is
        // copied, not moved: there is a model in use at every moment.
        self.write(NEW, bytes)?;
        if let Some(old) = self.model()? {
            self.write(BEFORE, &old)?;
        }
        self.rename(NEW, MINE)
    }

    /// Use the model before again. The one in use becomes the one before.
    pub fn swap_models(&self) -> Result<(), Error> {
        let _lock = self.start_write()?;
        let Some(mine) = self.model()? else {
            return Err(Error::NoModelBefore);
        };
        if !self.has_before() {
            return Err(Error::NoModelBefore);
        }
        self.write(ASIDE, &mine)?;
        self.rename(BEFORE, MINE)?;
        // After a kill here `clean` does the last step.
        self.rename(ASIDE, BEFORE)
    }

    /// Whether [`swap_models`](Self::swap_models) has a model to go back to.
    pub fn has_before(&self) -> bool {
        // The second file is a swap that was killed before its last step.
        matches!(self.exists(), Ok(true))
            && (self.path(BEFORE).is_file() || self.path(ASIDE).is_file())
    }

    /// Take the lock for a learning. Fails at once when another learning of this account has it.
    pub fn lock(&self) -> Result<HandLock, Error> {
        // The write lock keeps `delete` away until the learning lock is held.
        let _lock = self.start_write()?;
        self.try_learning_lock()
    }

    /// Whether there is anything that [`delete`](Self::delete) removes, also a damaged file and
    /// what a failed delete left. Creates nothing.
    pub fn has_stored(&self) -> Result<bool, Error> {
        if hand::has_leftover(&self.data, &self.slug).map_err(|e| cloud_err(e, &self.root))? {
            return Ok(true);
        }
        if !self.exists()? {
            return Ok(false);
        }
        let files = match std::fs::read_dir(&self.dir) {
            // Deleted meanwhile.
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            files => files.map_err(io_err(&self.dir))?,
        };
        for file in files {
            if file.map_err(io_err(&self.dir))?.file_name() != LOCK {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether a learning of this account runs now. Creates nothing.
    pub fn is_learning(&self) -> Result<bool, Error> {
        if !self.exists()? {
            return Ok(false);
        }
        // `lock` holds the write lock while it takes the learning lock. So this probe never
        // stands in its way.
        let path = self.root.join(LOCK);
        let Some(write) = open_existing(&path)? else {
            return Ok(false);
        };
        write.lock_shared().map_err(io_err(&path))?;
        let path = self.path(LOCK);
        let Some(learning) = open_existing(&path)? else {
            return Ok(false);
        };
        match learning.try_lock_shared() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(e)) => Err(io_err(&path)(e)),
        }
    }

    /// Remove the folder of this account with everything in it. Refused while a learning runs.
    pub fn delete(&self) -> Result<(), Error> {
        if !self.exists()? && !self.has_stored()? {
            return Ok(());
        }
        let lock = self.write_lock()?;
        if self.exists()? {
            // No learning can start after this check: it needs the write lock.
            drop(self.try_learning_lock()?);
        }
        hand::remove_locked(&self.data, &self.slug, &lock)
            .map(drop)
            .map_err(|e| cloud_err(e, &self.dir))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Whether the account has a folder. A symlink in place of `<data>/hand` or of the account
    /// folder is an error: what it points to is not ours. Links above are fine, the data folder
    /// can be kept elsewhere.
    fn exists(&self) -> Result<bool, Error> {
        hand::exists(&self.data, &self.slug).map_err(|e| cloud_err(e, &self.dir))
    }

    /// Before every change: the write lock, the private folder, no leftovers. [`Error::Gone`]
    /// when the folder is not the claimed one any more; then nothing is created.
    fn start_write(&self) -> Result<WriteLock, Error> {
        if !self.exists()? && self.claimed.get().is_some() {
            return Err(Error::Gone);
        }
        let lock = self.write_lock()?;
        self.exists()?;
        let path = self.path(LOCK);
        match self.claimed.get() {
            Some(file) => match is_same_file(file, &path).map_err(io_err(&path))? {
                Some(true) => self.private_dir(&self.dir)?,
                _ => return Err(Error::Gone),
            },
            None => {
                self.private_dir(&self.dir)?;
                // Clones start one after the other here: this one holds the write lock.
                let _ = self.claimed.set(open_lock(&path)?);
            }
        }
        self.clean()?;
        Ok(lock)
    }

    /// Waits for its turn. The other side holds it only for one change.
    fn write_lock(&self) -> Result<WriteLock, Error> {
        self.private_dir(&self.root)?;
        hand::write_lock(&self.data).map_err(|e| cloud_err(e, &self.root))
    }

    fn try_learning_lock(&self) -> Result<HandLock, Error> {
        let path = self.path(LOCK);
        let file = open_lock(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(HandLock { _file: file }),
            Err(TryLockError::WouldBlock) => Err(Error::Learning),
            Err(TryLockError::Error(e)) => Err(io_err(&path)(e)),
        }
    }

    /// Create `dir` when it is missing (never the data folder itself) and close it for others.
    fn private_dir(&self, dir: &Path) -> Result<(), Error> {
        create_dirs_below(&self.data, dir).map_err(io_err(dir))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                .map_err(io_err(dir))?;
        }
        Ok(())
    }

    /// Clear up after a killed run. The caller holds the write lock, so no temp file is in use.
    fn clean(&self) -> Result<(), Error> {
        // Only a swap that was killed before its last step leaves no model before.
        if self.path(ASIDE).is_file() && !self.path(BEFORE).exists() {
            self.rename(ASIDE, BEFORE)?;
        }
        for entry in std::fs::read_dir(&self.dir).map_err(io_err(&self.dir))? {
            let entry = entry.map_err(io_err(&self.dir))?;
            if entry.file_name().to_str().is_some_and(is_temp) {
                let path = entry.path();
                std::fs::remove_file(&path).map_err(io_err(&path))?;
            }
        }
        Ok(())
    }

    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        if !self.exists()? {
            return Ok(None);
        }
        let path = self.path(name);
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err(&path)(e)),
        }
    }

    fn read_json<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, Error> {
        let Some(bytes) = self.read(name)? else {
            return Ok(None);
        };
        // The messages of serde are dropped: they can quote the file.
        let damaged = |_| Error::Damaged {
            path: self.path(name),
        };
        let head: Head = serde_json::from_slice(&bytes).map_err(damaged)?;
        if head.version != VERSION {
            return Err(Error::Version {
                path: self.path(name),
            });
        }
        serde_json::from_slice(&bytes).map(Some).map_err(damaged)
    }

    fn write_json<T: Serialize>(&self, name: &str, value: &T) -> Result<(), Error> {
        let bytes = serde_json::to_vec(value).expect("plain structs serialize");
        self.write(name, &bytes)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        let path = self.path(name);
        write_atomic_in(&path, bytes, true).map_err(|e| cloud_err(e, &path))
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        let to = self.path(to);
        rename_durable(&self.path(from), &to).map_err(|e| cloud_err(e, &to))
    }
}

/// Whether `name` is a temp file of this module: [`NEW`], [`ASIDE`], or
/// `.<name>.<pid>.<counter>.tmp` of `write_atomic_in` for a file that is written here.
fn is_temp(name: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    name == NEW
        || name == ASIDE
        || [ANSWERS, DRAWN, LOOK, BEFORE, NEW, ASIDE]
            .iter()
            .any(|file| {
                name.strip_prefix('.')
                    .and_then(|n| n.strip_prefix(file))
                    .and_then(|n| n.strip_prefix('.'))
                    .and_then(|n| n.strip_suffix(".tmp"))
                    .and_then(|n| n.split_once('.'))
                    .is_some_and(|(pid, counter)| number(pid) && number(counter))
            })
}

fn open_lock(path: &Path) -> Result<File, Error> {
    hand::open_lock(path).map_err(|e| cloud_err(e, path))
}

/// A lock file to read, `None` when there is none.
fn open_existing(path: &Path) -> Result<Option<File>, Error> {
    match File::open(path) {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_err(path)(e)),
    }
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The functions of notedown-cloud that are used here fail only with an I/O error or a link.
fn cloud_err(e: notedown_cloud::Error, path: &Path) -> Error {
    match e {
        notedown_cloud::Error::Io { path, source } => Error::Io { path, source },
        notedown_cloud::Error::HandLink(path) => Error::Symlink { path },
        other => io_err(path)(std::io::Error::other(other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::{PermissionsExt, symlink};

    const SECRET: &str = "purple walrus";

    fn setup() -> (tempfile::TempDir, HandFolder) {
        let data = tempfile::tempdir().unwrap();
        let hand = HandFolder::at(data.path(), "anna").unwrap();
        (data, hand)
    }

    fn text(s: &str) -> Option<Answer> {
        Some(Answer::Text(s.into()))
    }

    fn line(s: &str) -> Drawn {
        Drawn {
            text: s.into(),
            strokes: vec![vec![[1.5, 2.0], [3.0, 4.25]], vec![[7.0, 8.0]]],
        }
    }

    fn names(hand: &HandFolder) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&hand.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn before(hand: &HandFolder) -> Option<Vec<u8>> {
        hand.read(BEFORE).unwrap()
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn an_account_without_a_folder_is_empty_and_reading_creates_nothing() {
        let (data, hand) = setup();
        assert!(hand.answers().unwrap().is_empty());
        assert!(hand.drawn().unwrap().is_empty());
        assert!(hand.look().unwrap().is_none());
        assert!(hand.model().unwrap().is_none());
        assert!(!hand.has_model());
        assert!(!hand.has_before());
        assert!(!hand.is_learning().unwrap());
        assert!(!hand.has_stored().unwrap());
        hand.delete().unwrap();
        assert!(!data.path().join("hand").exists());
    }

    #[test]
    fn every_file_but_the_lock_is_something_to_delete() {
        let (_data, hand) = setup();
        drop(hand.lock().unwrap());
        assert_eq!(names(&hand), [LOCK]);
        assert!(!hand.has_stored().unwrap());
        // A temp file that a kill left behind holds a line too.
        for name in [ANSWERS, DRAWN, LOOK, MINE, BEFORE, ".drawn.json.1.2.tmp"] {
            fs::write(hand.path(name), "damaged").unwrap();
            assert!(hand.has_stored().unwrap(), "{name}");
            fs::remove_file(hand.path(name)).unwrap();
        }
        assert!(!hand.has_stored().unwrap());
    }

    #[test]
    fn a_missing_data_folder_is_not_created() {
        let (data, _) = setup();
        let gone = data.path().join("gone");
        let hand = HandFolder::at(&gone, "anna").unwrap();
        assert!(hand.keep_model(b"one").is_err());
        assert!(!gone.exists());
    }

    #[cfg(unix)]
    #[test]
    fn folders_are_0700_and_files_0600() {
        let (data, hand) = setup();
        let root = data.path().join("hand");
        fs::create_dir_all(&hand.dir).unwrap();
        for dir in [&root, &hand.dir] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
        }
        hand.answer("a", text("b")).unwrap();
        hand.add_drawn(line("c")).unwrap();
        hand.save_look(&json!({"slant": 1})).unwrap();
        hand.keep_model(b"one").unwrap();
        hand.keep_model(b"two").unwrap();
        let _lock = hand.lock().unwrap();
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(&hand.dir), 0o700);
        assert_eq!(mode(&root.join(LOCK)), 0o600);
        assert_eq!(
            names(&hand),
            [LOCK, ANSWERS, BEFORE, DRAWN, LOOK, MINE].map(String::from)
        );
        for name in names(&hand) {
            assert_eq!(mode(&hand.path(&name)), 0o600, "{name}");
        }
    }

    #[test]
    fn an_invalid_slug_is_refused() {
        for slug in ["..", "a/b", "", ".lock"] {
            assert!(matches!(
                HandFolder::at(Path::new("data"), slug),
                Err(Error::Slug)
            ));
        }
    }

    #[test]
    fn everything_survives_a_reopen() {
        let (data, hand) = setup();
        hand.answer("one", text("hello")).unwrap();
        hand.answer("two", Some(Answer::LeaveOut)).unwrap();
        hand.answer("three", text("gone")).unwrap();
        hand.answer("three", None).unwrap();
        hand.add_drawn(line("first")).unwrap();
        hand.add_drawn(line("second")).unwrap();
        hand.save_look(&json!({"slant": 1})).unwrap();

        let again = HandFolder::at(data.path(), "anna").unwrap();
        let answers = again.answers().unwrap();
        assert_eq!(answers.len(), 2);
        assert_eq!(answers["one"], Answer::Text("hello".into()));
        assert_eq!(answers["two"], Answer::LeaveOut);
        assert_eq!(again.drawn().unwrap(), [line("first"), line("second")]);
        assert_eq!(again.look().unwrap(), Some(json!({"slant": 1})));

        let on_disk: serde_json::Value =
            serde_json::from_slice(&fs::read(hand.path(ANSWERS)).unwrap()).unwrap();
        assert_eq!(
            on_disk,
            json!({"version": 1, "answers": {"one": {"text": "hello"}, "two": {"leaveOut": true}}})
        );
    }

    #[test]
    fn a_damaged_or_newer_file_is_an_error_and_stays() {
        let (_data, hand) = setup();
        hand.save_look(&json!(1)).unwrap();
        let broken = format!(r#"{{"version": 1, "answers": {{"a": "{SECRET}"}}}}"#);
        let newer = format!(r#"{{"version": 2, "{SECRET}": []}}"#);
        let leave_out = r#"{"version": 1, "answers": {"a": {"leaveOut": false}}}"#.to_string();
        for (bytes, is_version) in [
            (SECRET.to_string(), false),
            (broken, false),
            (leave_out, false),
            (newer, true),
        ] {
            fs::write(hand.path(ANSWERS), &bytes).unwrap();
            fs::write(hand.path(DRAWN), &bytes).unwrap();
            for e in [
                hand.answers().unwrap_err(),
                hand.answer("b", text("c")).unwrap_err(),
                hand.answer("b", None).unwrap_err(),
                hand.drawn().unwrap_err(),
                hand.add_drawn(line("c")).unwrap_err(),
            ] {
                assert_eq!(matches!(e, Error::Version { .. }), is_version);
                assert_eq!(matches!(e, Error::Damaged { .. }), !is_version);
                let shown = format!("{e} {e:?}");
                assert!(shown.contains(".json") && shown.contains("Notedown") == is_version);
                assert!(!shown.contains("walrus"));
            }
            assert_eq!(fs::read(hand.path(ANSWERS)).unwrap(), bytes.as_bytes());
            assert_eq!(fs::read(hand.path(DRAWN)).unwrap(), bytes.as_bytes());
        }
    }

    #[test]
    fn a_point_that_is_no_number_is_refused() {
        let (_data, hand) = setup();
        hand.add_drawn(line("good")).unwrap();
        let mut bad = line("bad");
        bad.strokes[1][0][1] = f64::NAN;
        assert!(matches!(hand.add_drawn(bad), Err(Error::Point)));
        assert_eq!(hand.drawn().unwrap(), [line("good")]);
    }

    #[test]
    fn debug_output_shows_only_counts() {
        assert_eq!(
            format!("{:?} {:?}", Answer::Text(SECRET.into()), line(SECRET)),
            "Text(13 characters) Drawn(13 characters, 2 strokes)"
        );
    }

    #[test]
    fn accounts_do_not_see_each_other_and_delete_removes_only_one() {
        let (data, anna) = setup();
        let ben = HandFolder::at(data.path(), "ben").unwrap();
        anna.answer("a", text("from anna")).unwrap();
        anna.keep_model(b"anna").unwrap();
        assert!(ben.answers().unwrap().is_empty());
        assert!(ben.model().unwrap().is_none());
        ben.keep_model(b"ben").unwrap();
        anna.delete().unwrap();
        assert!(!anna.dir.exists());
        assert!(anna.answers().unwrap().is_empty());
        assert_eq!(ben.model().unwrap().unwrap(), b"ben");
        assert!(data.path().exists());
    }

    /// The error must name `link`.
    #[cfg(unix)]
    fn assert_symlink<T>(result: Result<T, Error>, link: &Path) {
        match result {
            Err(Error::Symlink { path }) => assert_eq!(path, link),
            Err(e) => panic!("another error: {e}"),
            Ok(_) => panic!("the link was followed"),
        }
    }

    /// A folder of somebody else with the files of an account in it, mode 0755.
    #[cfg(unix)]
    fn foreign(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(ANSWERS), r#"{"version":1,"answers":{}}"#).unwrap();
        fs::write(dir.join(DRAWN), r#"{"version":1,"lines":[]}"#).unwrap();
        fs::write(dir.join(LOOK), r#"{"version":1,"look":1}"#).unwrap();
        fs::write(dir.join(MINE), b"not ours").unwrap();
        fs::write(dir.join(BEFORE), b"not ours before").unwrap();
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Every path below `dir` with its mode and its bytes.
    #[cfg(unix)]
    fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (u32, Vec<u8>)> {
        let mut all = BTreeMap::from([(dir.to_path_buf(), (mode(dir), Vec::new()))]);
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                all.extend(snapshot(&path));
            } else {
                all.insert(path.clone(), (mode(&path), fs::read(&path).unwrap()));
            }
        }
        all
    }

    /// `<data>/hand` or the account folder is a link to a foreign folder.
    #[cfg(unix)]
    fn linked(root_is_link: bool) -> (tempfile::TempDir, HandFolder, PathBuf, PathBuf) {
        let (data, hand) = setup();
        let target = data.path().join("elsewhere");
        let link = if root_is_link {
            foreign(&target.join("anna"));
            fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
            hand.root.clone()
        } else {
            foreign(&target);
            fs::create_dir(&hand.root).unwrap();
            hand.dir.clone()
        };
        symlink(&target, &link).unwrap();
        (data, hand, target, link)
    }

    #[cfg(unix)]
    #[test]
    fn delete_never_follows_a_link() {
        for root_is_link in [true, false] {
            let (_data, hand, target, link) = linked(root_is_link);
            let start = snapshot(&target);
            assert_symlink(hand.delete(), &link);
            assert!(link.is_symlink());
            assert_eq!(snapshot(&target), start);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_write_never_follows_a_link() {
        for root_is_link in [true, false] {
            let (_data, hand, target, link) = linked(root_is_link);
            let start = snapshot(&target);
            assert_symlink(hand.answer("a", text("b")), &link);
            assert_symlink(hand.add_drawn(line("a")), &link);
            assert_symlink(hand.save_look(&json!(2)), &link);
            assert_symlink(hand.keep_model(b"new"), &link);
            assert_symlink(hand.swap_models(), &link);
            assert_eq!(snapshot(&target), start);
        }
    }

    #[cfg(unix)]
    #[test]
    fn lock_never_follows_a_link() {
        for root_is_link in [true, false] {
            let (_data, hand, target, link) = linked(root_is_link);
            let start = snapshot(&target);
            assert_symlink(hand.lock(), &link);
            assert_eq!(snapshot(&target), start);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_read_never_follows_a_link() {
        for root_is_link in [true, false] {
            let (_data, hand, _target, link) = linked(root_is_link);
            assert_symlink(hand.answers(), &link);
            assert_symlink(hand.drawn(), &link);
            assert_symlink(hand.look(), &link);
            assert_symlink(hand.model(), &link);
            assert!(!hand.has_model());
            assert!(!hand.has_before());
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_data_folder_can_be_a_link() {
        let (data, _) = setup();
        let real = data.path().join("real");
        fs::create_dir(&real).unwrap();
        let link = data.path().join("link");
        symlink(&real, &link).unwrap();
        let hand = HandFolder::at(&link, "anna").unwrap();
        hand.keep_model(b"one").unwrap();
        assert_eq!(hand.model().unwrap().unwrap(), b"one");
        hand.delete().unwrap();
        assert!(!real.join("hand/anna").exists());
    }

    #[test]
    fn a_newer_look_is_refused_and_stays() {
        let (_data, hand) = setup();
        hand.save_look(&json!(1)).unwrap();
        let newer = format!(r#"{{"version": 2, "{SECRET}": 1}}"#);
        fs::write(hand.path(LOOK), &newer).unwrap();
        assert!(matches!(hand.look(), Err(Error::Version { .. })));
        assert!(matches!(
            hand.save_look(&json!(2)),
            Err(Error::Version { .. })
        ));
        assert_eq!(fs::read(hand.path(LOOK)).unwrap(), newer.as_bytes());
    }

    #[test]
    fn a_damaged_look_is_an_error_until_it_is_replaced() {
        let (_data, hand) = setup();
        hand.save_look(&json!(1)).unwrap();
        for damaged in [SECRET, r#"{"version": 1}"#] {
            fs::write(hand.path(LOOK), damaged).unwrap();
            assert!(matches!(hand.look(), Err(Error::Damaged { .. })));
            hand.save_look(&json!(2)).unwrap();
            assert_eq!(hand.look().unwrap(), Some(json!(2)));
        }
    }

    #[test]
    fn keep_model_keeps_the_one_before() {
        let (_data, hand) = setup();
        hand.keep_model(b"one").unwrap();
        assert!(!hand.has_before());
        assert!(hand.has_model());
        hand.keep_model(b"two").unwrap();
        assert!(hand.has_before());
        assert_eq!(hand.model().unwrap().unwrap(), b"two");
        assert_eq!(before(&hand).unwrap(), b"one");
    }

    #[test]
    fn swap_models_twice_is_the_start_again() {
        let (_data, hand) = setup();
        assert!(matches!(hand.swap_models(), Err(Error::NoModelBefore)));
        hand.keep_model(b"one").unwrap();
        assert!(matches!(hand.swap_models(), Err(Error::NoModelBefore)));
        assert_eq!(hand.model().unwrap().unwrap(), b"one");
        hand.keep_model(b"two").unwrap();
        hand.swap_models().unwrap();
        assert_eq!(hand.model().unwrap().unwrap(), b"one");
        assert_eq!(before(&hand).unwrap(), b"two");
        hand.swap_models().unwrap();
        assert_eq!(hand.model().unwrap().unwrap(), b"two");
        assert_eq!(before(&hand).unwrap(), b"one");
    }

    #[test]
    fn a_swap_killed_in_the_middle_loses_no_model() {
        // Killed after the first step: the swap did not happen.
        let (_data, hand) = setup();
        hand.keep_model(b"one").unwrap();
        hand.keep_model(b"two").unwrap();
        fs::write(hand.path(ASIDE), b"two").unwrap();
        hand.save_look(&json!(1)).unwrap();
        assert_eq!(hand.model().unwrap().unwrap(), b"two");
        assert_eq!(before(&hand).unwrap(), b"one");
        assert!(!hand.path(ASIDE).exists());

        // Killed after the second step: the next write finishes the swap.
        fs::write(hand.path(ASIDE), b"two").unwrap();
        fs::rename(hand.path(BEFORE), hand.path(MINE)).unwrap();
        assert!(hand.has_before());
        hand.save_look(&json!(2)).unwrap();
        assert_eq!(hand.model().unwrap().unwrap(), b"one");
        assert_eq!(before(&hand).unwrap(), b"two");
        assert!(!hand.path(ASIDE).exists());
    }

    #[test]
    fn a_failed_write_leaves_the_old_model() {
        let (_data, hand) = setup();
        hand.keep_model(b"one").unwrap();
        // A folder in the way: the old model cannot be copied there.
        fs::create_dir_all(hand.path(BEFORE).join("full")).unwrap();
        assert!(matches!(hand.keep_model(b"two"), Err(Error::Io { .. })));
        assert_eq!(hand.model().unwrap().unwrap(), b"one");
    }

    #[test]
    fn a_failed_write_leaves_the_old_answers() {
        let (_data, hand) = setup();
        hand.answer("a", text("old")).unwrap();
        // A folder with the name of a leftover: the write stops before it changes a file.
        fs::create_dir(hand.path(NEW)).unwrap();
        assert!(hand.answer("a", text("new")).is_err());
        assert_eq!(hand.answers().unwrap()["a"], Answer::Text("old".into()));
    }

    #[test]
    fn the_next_write_removes_only_our_leftovers() {
        let (_data, hand) = setup();
        hand.keep_model(b"one").unwrap();
        let ours = [NEW, ".answers.json.12.0.tmp", "..new.fchw.12.3.tmp"];
        let others = [".answers.json.x.0.tmp", ".notes.12.0.tmp", "own.tmp"];
        for name in ours.iter().chain(&others) {
            fs::write(hand.path(name), b"part").unwrap();
        }
        hand.save_look(&json!(1)).unwrap();
        for name in ours {
            assert!(!hand.path(name).exists(), "{name}");
        }
        for name in others {
            assert!(hand.path(name).exists(), "{name}");
        }
        assert_eq!(hand.model().unwrap().unwrap(), b"one");
    }

    #[test]
    fn overlapping_writes_lose_nothing() {
        let (data, hand) = setup();
        std::thread::scope(|s| {
            for t in 0..4 {
                let data = data.path();
                s.spawn(move || {
                    let hand = HandFolder::at(data, "anna").unwrap();
                    for i in 0..5 {
                        hand.answer(&format!("{t}-{i}"), text("x")).unwrap();
                        hand.add_drawn(line("y")).unwrap();
                    }
                });
            }
        });
        assert_eq!(hand.answers().unwrap().len(), 20);
        assert_eq!(hand.drawn().unwrap().len(), 20);
    }

    #[test]
    fn one_learning_at_a_time_and_no_delete_meanwhile() {
        let (data, hand) = setup();
        let again = HandFolder::at(data.path(), "anna").unwrap();
        let ben = HandFolder::at(data.path(), "ben").unwrap();
        let lock = hand.lock().unwrap();
        assert!(matches!(again.lock(), Err(Error::Learning)));
        let _other_account = ben.lock().unwrap();
        // The learning itself and an answer still write.
        hand.keep_model(b"one").unwrap();
        again.answer("a", text("b")).unwrap();
        assert!(matches!(again.delete(), Err(Error::Learning)));
        assert_eq!(hand.model().unwrap().unwrap(), b"one");
        assert_eq!(hand.answers().unwrap().len(), 1);
        drop(lock);
        drop(again.lock().unwrap());
        again.delete().unwrap();
        assert!(!hand.dir.exists());
    }

    /// All writes of a process, by name.
    fn writes(hand: &HandFolder) -> [(&'static str, Result<(), Error>); 7] {
        [
            ("answer", hand.answer("a", text("b"))),
            ("take back", hand.answer("a", None)),
            ("draw", hand.add_drawn(line("c"))),
            ("look", hand.save_look(&json!(1))),
            ("model", hand.keep_model(b"old")),
            ("swap", hand.swap_models()),
            ("lock", hand.lock().map(drop)),
        ]
    }

    #[test]
    fn a_process_from_before_a_removal_never_brings_the_folder_back() {
        let (data, hand) = setup();
        let _learning = hand.lock().unwrap();
        // The account is removed while it learns.
        assert!(hand::remove(data.path(), "anna").unwrap());
        for (name, result) in writes(&hand) {
            assert!(matches!(result, Err(Error::Gone)), "{name}");
            assert!(!hand.dir.exists(), "{name}");
        }
        // The next account of that name has its own.
        let next = HandFolder::at(data.path(), "anna").unwrap();
        next.keep_model(b"new").unwrap();
        let before = names(&next);
        for (name, result) in writes(&hand) {
            assert!(matches!(result, Err(Error::Gone)), "{name}");
            assert_eq!(names(&next), before, "{name}");
        }
        assert_eq!(next.model().unwrap().unwrap(), b"new");
        // It learns while the old one still runs.
        drop(next.lock().unwrap());
    }

    #[test]
    fn a_process_from_before_a_delete_never_brings_the_folder_back() {
        let (data, look) = setup();
        look.save_look(&json!(1)).unwrap();
        HandFolder::at(data.path(), "anna")
            .unwrap()
            .delete()
            .unwrap();
        assert!(matches!(look.save_look(&json!(2)), Err(Error::Gone)));
        assert!(!look.dir.exists());
    }

    #[test]
    fn a_learning_is_seen_without_a_change() {
        let (data, hand) = setup();
        let other = HandFolder::at(data.path(), "anna").unwrap();
        hand.answer("a", text("b")).unwrap();
        let before = names(&hand);
        assert!(!other.is_learning().unwrap());
        assert_eq!(names(&hand), before);
        let lock = hand.lock().unwrap();
        assert!(other.is_learning().unwrap());
        drop(lock);
        assert!(!other.is_learning().unwrap());
    }

    /// A probe takes the learning lock for a moment. A learning that starts then must not fail.
    #[test]
    fn asking_never_stops_a_learning_from_starting() {
        let (data, hand) = setup();
        drop(hand.lock().unwrap());
        let other = HandFolder::at(data.path(), "anna").unwrap();
        std::thread::scope(|s| {
            s.spawn(|| (0..300).for_each(|_| assert!(other.is_learning().is_ok())));
            for _ in 0..100 {
                drop(hand.lock().unwrap());
            }
        });
    }
}
