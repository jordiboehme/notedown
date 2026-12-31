//! Whole updates in a folder of the test: made-up apps, a key of the test and a server on this Mac.

use std::fs;
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tar::EntryType::{Directory, Regular};

use super::*;
use crate::update::made_up::{
    Gives, ID, Made, Server, TICKET, archive_of, everything, odd_signatures, serve,
};
use crate::update::test_key::TestKey;

const OLD: &str = "0.4.0";
const NEW: &str = "0.5.0";

struct Rig {
    _folder: tempfile::TempDir,
    apps: PathBuf,
    temp: PathBuf,
    installer: Installer,
}

type Bytes = Vec<(PathBuf, u32, Vec<u8>)>;

impl Rig {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let (apps, temp) = (root.join("apps"), root.join("temp"));
        fs::create_dir(&apps).unwrap();
        fs::create_dir(&temp).unwrap();
        Made::version(OLD).at(&apps.join("Notedown.app"));
        let trust = Trust {
            key: TestKey::new(1).public(),
            id: ID.to_owned(),
            running: OLD.to_owned(),
            https_only: false,
        };
        let program = apps.join("Notedown.app/Contents/MacOS/notedown-app");
        Self {
            installer: Installer::new(program, temp.clone(), trust),
            _folder: folder,
            apps,
            temp,
        }
    }

    fn app(&self) -> PathBuf {
        self.apps.join("Notedown.app")
    }

    fn everything(&self) -> Bytes {
        everything(&self.app())
    }

    fn prepare(&self, download: &Download) -> Result<(), InstallError> {
        self.installer.prepare(NEW, download, &|_, _| ())
    }

    /// The whole way, as somebody who presses Install goes it.
    fn update(&self, download: &Download) -> Result<(), InstallError> {
        self.prepare(download)?;
        self.installer.install()
    }

    /// The names in the two folders where an update may put its own ones.
    fn beside(&self) -> Vec<String> {
        let mut names = Vec::new();
        for folder in [&self.apps, &self.temp] {
            for entry in fs::read_dir(folder).unwrap() {
                names.push(entry.unwrap().file_name().into_string().unwrap());
            }
        }
        names.sort();
        names
    }
}

fn signed(archive: Vec<u8>, gives: Gives) -> (Download, Server) {
    let signature = TestKey::new(1).sign(&archive);
    let server = serve(archive, gives);
    let url = server.url.clone();
    (Download { url, signature }, server)
}

fn good() -> (Download, Server) {
    signed(Made::version(NEW).archive(), Gives::Whole)
}

fn failed(said: Result<(), InstallError>) -> String {
    match said {
        Err(InstallError::Failed(why)) => why,
        other => panic!("{other:?}"),
    }
}

/// The version of the app at `app`, when all of it is there.
fn whole(app: &Path) -> String {
    assert_eq!(verify::seal(app, None), Ok(()), "{app:?} is not whole");
    let about = verify::about(app).unwrap();
    assert_eq!(verify::runs_here(app, &about), Ok(()));
    about.version.to_string()
}

#[test]
fn a_good_update_takes_the_place_of_the_app() {
    let rig = Rig::new();
    let (download, _server) = good();
    let told = Mutex::new(Vec::new());
    let progress = |done, total| told.lock().unwrap().push((done, total));
    rig.installer.prepare(NEW, &download, &progress).unwrap();
    assert_eq!(whole(&rig.app()), OLD, "not yet");
    rig.installer.install().unwrap();
    assert_eq!(whole(&rig.app()), NEW);
    // The ticket of Apple is still in it.
    let ticket = fs::read(rig.app().join("Contents/CodeResources")).unwrap();
    assert_eq!(ticket, TICKET);
    assert_eq!(rig.beside(), ["Notedown.app"], "nothing is left behind");
    let told = told.into_inner().unwrap();
    let (last, total) = *told.last().unwrap();
    assert_eq!(Some(last), total);
    assert!(told.is_sorted() && told.iter().all(|one| one.1 == total));
}

#[test]
fn no_file_of_the_new_app_has_the_mark_of_a_download() {
    let rig = Rig::new();
    rig.update(&good().0).unwrap();
    let mut xattr = std::process::Command::new("/usr/bin/xattr");
    let out = xattr.arg("-r").arg(rig.app()).output().unwrap();
    assert!(out.status.success());
    let marks = String::from_utf8(out.stdout).unwrap();
    assert!(!marks.contains("quarantine"), "{marks}");
}

/// The name that somebody gave the app stays.
#[test]
fn an_app_with_another_name_keeps_it() {
    let mut rig = Rig::new();
    let own = rig.apps.join("My Notes.app");
    fs::rename(rig.app(), &own).unwrap();
    rig.installer.program = own.join("Contents/MacOS/notedown-app");
    rig.update(&good().0).unwrap();
    assert_eq!(whole(&own), NEW);
    assert_eq!(rig.beside(), ["My Notes.app"]);
}

#[test]
fn what_is_not_ours_is_not_even_unpacked() {
    let archive = Made::version(NEW).archive();
    let ours = TestKey::new(1).sign(&archive);
    let mut changed = archive.clone();
    let middle = changed.len() / 2;
    changed[middle] ^= 1;
    for (what, file, signature) in [
        (
            "another key",
            archive.clone(),
            TestKey::new(2).sign(&archive),
        ),
        ("a changed byte", changed, ours.clone()),
        ("a cut file", archive[..archive.len() - 1].to_vec(), ours),
        ("no signature", archive, String::new()),
    ] {
        let mut rig = Rig::new();
        let before = rig.everything();
        rig.installer.hook = Box::new(|step| {
            assert!(!matches!(step, Step::Look | Step::Unpack | Step::Entry));
            Ok(())
        });
        let server = serve(file, Gives::Whole);
        let url = server.url.clone();
        let said = failed(rig.update(&Download { url, signature }));
        assert!(said.contains("signature"), "{what}: {said}");
        assert_eq!(rig.everything(), before, "{what}");
        assert_eq!(rig.beside(), ["Notedown.app"], "{what}");
    }
}

#[test]
fn an_odd_signature_is_refused_with_words_and_changes_nothing() {
    let archive = Made::version(NEW).archive();
    let good = TestKey::new(1).sign(&archive);
    let mut rig = Rig::new();
    let before = rig.everything();
    rig.installer.hook = Box::new(|step| {
        assert!(!matches!(step, Step::Look | Step::Unpack | Step::Swap));
        Ok(())
    });
    let server = serve(archive, Gives::Whole);
    for signature in odd_signatures(&good) {
        let url = server.url.clone();
        let name = format!("{signature:?}");
        let said = failed(rig.update(&Download { url, signature }));
        assert!(said.contains("signature"), "{name}: {said}");
        assert_eq!(rig.everything(), before, "{name}");
        assert_eq!(rig.beside(), ["Notedown.app"], "{name}");
    }
}

/// All of these have a right signature, so only a look at the app finds them.
#[test]
fn an_app_that_is_not_the_promised_one_is_refused() {
    let made = |change: fn(&mut Made)| {
        let mut made = Made::version(NEW);
        change(&mut made);
        made.archive()
    };
    let app = ("Notedown.app/", Directory, "");
    for (words, archive) in [
        (
            "another app",
            made(|one| one.id = "io.github.example.other"),
        ),
        ("another version", made(|one| one.version = "0.5.1")),
        ("another version", made(|one| one.version = "0.3.0")),
        ("another kind of Mac", made(|one| one.arch = "x86_64")),
        ("macOS 99.0", made(|one| one.needs = "99.0")),
        ("signature", made(|one| one.sign = None)),
        ("broken", b"no archive".to_vec()),
        (
            "broken",
            archive_of(&[app, ("Notedown.app/../x", Regular, "x")]),
        ),
        ("broken", archive_of(&[app, ("Else.app/x", Regular, "x")])),
        ("broken", archive_of(&[app])),
    ] {
        let rig = Rig::new();
        let before = rig.everything();
        let said = failed(rig.update(&signed(archive, Gives::Whole).0));
        assert!(said.contains(words), "{words}: {said}");
        assert!(!said.ends_with('.') && !said.contains('/'), "{said}");
        assert_eq!(rig.everything(), before, "{words}");
        // The one that was downloaded may wait. The unpacked one may not.
        rig.installer.stop();
        assert_eq!(rig.beside(), ["Notedown.app"], "{words}");
    }
}

/// A `latest.json` of an attacker can promise what it wants. The app says what it is.
#[test]
fn an_older_version_never_comes() {
    let rig = Rig::new();
    for version in ["0.3.0", OLD] {
        let (download, server) = signed(Made::version(version).archive(), Gives::Whole);
        let said = rig.installer.prepare(version, &download, &|_, _| ());
        assert!(failed(said).contains("not newer"));
        assert_eq!(server.calls.load(Ordering::SeqCst), 0);
    }
    assert_eq!(whole(&rig.app()), OLD);
}

/// Somebody put a newer app there by hand while the old one still ran.
#[test]
fn an_app_that_is_newer_already_stays() {
    let rig = Rig::new();
    let (download, server) = good();
    let put = |made: Made| {
        fs::remove_dir_all(rig.app()).unwrap();
        made.at(&rig.app());
    };
    put(Made::version("0.6.0"));
    assert!(failed(rig.update(&download)).contains("already"));
    put(Made {
        id: "io.github.example.other",
        ..Made::version("0.1.0")
    });
    assert!(failed(rig.update(&download)).contains("another app"));
    assert_eq!(server.calls.load(Ordering::SeqCst), 0);
    // Also when it came after the download.
    put(Made::version(OLD));
    rig.prepare(&download).unwrap();
    put(Made::version("0.6.0"));
    assert!(failed(rig.installer.install()).contains("already"));
    assert_eq!(whole(&rig.app()), "0.6.0");
}

/// A signature with a team in it that no certificate proves. A real one needs a certificate, which a test
/// must not have.
#[test]
fn an_app_with_a_team_takes_only_its_own_team() {
    let rig = Rig::new();
    fs::remove_dir_all(rig.app()).unwrap();
    let team = |version| Made {
        sign: Some(&["--team-identifier", "GARDEN1234"]),
        ..Made::version(version)
    };
    team(OLD).at(&rig.app());
    for made in [Made::version(NEW), team(NEW)] {
        let said = failed(rig.update(&signed(made.archive(), Gives::Whole).0));
        assert!(said.contains("signature"), "{said}");
        assert_eq!(whole(&rig.app()), OLD);
    }
}

// The download.

#[test]
fn a_download_has_an_end() {
    assert_eq!(Limits::USUAL.download, 300_000_000);
    assert_eq!(Limits::USUAL.quiet, Duration::from_secs(30));
    let mut rig = Rig::new();
    let archive = Made::version(NEW).archive();
    let long = Limits::USUAL.download + 1;
    let (download, _server) = signed(archive.clone(), Gives::Says(long));
    assert!(failed(rig.update(&download)).contains("too large"));
    // A server that does not say it.
    rig.installer.limits.download = archive.len() as u64 - 1;
    let (download, _server) = signed(archive.clone(), Gives::NoLength);
    assert!(failed(rig.update(&download)).contains("too large"));
    assert_eq!(rig.beside(), ["Notedown.app"]);
    rig.installer.limits.download += 1;
    rig.update(&download).unwrap();
}

#[test]
fn a_server_that_says_nothing_more_is_left() {
    let mut rig = Rig::new();
    rig.installer.limits.quiet = Duration::from_millis(400);
    let archive = Made::version(NEW).archive();
    let begins = Instant::now();
    let said = failed(rig.update(&signed(archive.clone(), Gives::HalfThenWaits).0));
    assert!(said.contains("in time"), "{said}");
    assert!(begins.elapsed() < Duration::from_secs(10));
    // One that takes longer than that, but always goes on, is fine.
    rig.update(&signed(archive, Gives::Slowly).0).unwrap();
    assert_eq!(whole(&rig.app()), NEW);
}

#[test]
fn a_download_that_fails_leaves_nothing() {
    let archive = Made::version(NEW).archive();
    for gives in [Gives::HalfThenEnds, Gives::Status(404), Gives::Status(500)] {
        let rig = Rig::new();
        let before = rig.everything();
        failed(rig.update(&signed(archive.clone(), gives).0));
        assert_eq!(rig.everything(), before);
        assert_eq!(rig.beside(), ["Notedown.app"]);
    }
    let nobody = Download {
        url: "http://127.0.0.1:1/x".to_owned(),
        signature: String::new(),
    };
    failed(Rig::new().update(&nobody));
}

/// The app of the release says yes only to https.
#[test]
fn a_download_without_https_is_refused() {
    let mut rig = Rig::new();
    let (download, server) = good();
    rig.installer.trust.https_only = true;
    failed(rig.update(&download));
    let file = Download {
        url: "file:///etc/hosts".to_owned(),
        ..download
    };
    failed(rig.update(&file));
    assert_eq!(server.calls.load(Ordering::SeqCst), 0);
    let release = Trust::release("0.4.0");
    assert!(release.https_only);
    assert_eq!(release.key, crate::update::latest::KEY);
    assert_eq!(release.id, "io.github.jordiboehme.notedown");
}

#[test]
fn a_full_disk_is_known_before_anything_is_written() {
    let mut rig = Rig::new();
    let (download, server) = good();
    rig.installer.limits.free = |_| Ok(1_000);
    assert!(failed(rig.update(&download)).contains("space"));
    assert_eq!(rig.beside(), ["Notedown.app"]);
    // Enough for the download, and not for the app.
    let app: u64 = rig.everything().iter().map(|one| one.2.len() as u64).sum();
    static ROOM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    ROOM.store(app + SPARE - 1, Ordering::SeqCst);
    rig.installer.limits.free = |_| Ok(ROOM.load(Ordering::SeqCst));
    rig.installer.hook = Box::new(|step| {
        assert_ne!(step, Step::Entry);
        Ok(())
    });
    assert!(failed(rig.update(&download)).contains("space"));
    // The first time it said how long the file is, the second time it gave it.
    assert_eq!(server.calls.load(Ordering::SeqCst), 2);
    assert_eq!(whole(&rig.app()), OLD);
    // The real number of this Mac.
    assert!((Limits::USUAL.free)(&rig.temp).unwrap() > 1_000_000);
}

#[test]
fn a_place_that_cannot_be_changed_is_known_before_the_download() {
    use std::os::unix::fs::PermissionsExt;
    let mut rig = Rig::new();
    let (download, server) = good();
    let mode = |mode| fs::set_permissions(&rig.apps, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o555);
    let said = rig.update(&download);
    mode(0o755);
    assert_eq!(said, Err(InstallError::NotWritable(NotWritable::NoRight)));
    let copy = rig.temp.join("AppTranslocation/1/d/Notedown.app");
    Made::version(OLD).at(&copy);
    rig.installer.program = copy.join("Contents/MacOS/notedown-app");
    let said = rig.update(&download);
    assert_eq!(said, Err(InstallError::NotWritable(NotWritable::Copy)));
    rig.installer.program = "/System/Applications/Calculator.app/Contents/MacOS/Calculator".into();
    let said = rig.update(&download);
    assert_eq!(said, Err(InstallError::NotWritable(NotWritable::ReadOnly)));
    assert_eq!(server.calls.load(Ordering::SeqCst), 0);
}

/// "Not now", and later the button again.
#[test]
fn a_file_that_is_there_is_not_loaded_again() {
    let rig = Rig::new();
    let (download, server) = good();
    rig.prepare(&download).unwrap();
    rig.prepare(&download).unwrap();
    assert_eq!(server.calls.load(Ordering::SeqCst), 1);
    assert_eq!(whole(&rig.app()), OLD);
    rig.installer.install().unwrap();
    assert_eq!(whole(&rig.app()), NEW);
}

/// It is looked at each time, and another release is another file.
#[test]
fn a_kept_file_that_changed_is_thrown_away() {
    let rig = Rig::new();
    let (download, server) = good();
    rig.prepare(&download).unwrap();
    let own = rig.beside().into_iter().find(|name| name != "Notedown.app");
    let file = rig.temp.join(own.unwrap()).join(ARCHIVE);
    let mut bytes = fs::read(&file).unwrap();
    bytes[100] ^= 1;
    fs::write(&file, bytes).unwrap();
    assert!(failed(rig.prepare(&download)).contains("signature"));
    // Not the one that was unpacked before.
    failed(rig.installer.install());
    assert_eq!(whole(&rig.app()), OLD);
    rig.prepare(&download).unwrap();
    assert_eq!(server.calls.load(Ordering::SeqCst), 2);
    let (next, next_server) = signed(Made::version("0.5.1").archive(), Gives::Whole);
    rig.installer.prepare("0.5.1", &next, &|_, _| ()).unwrap();
    assert_eq!(next_server.calls.load(Ordering::SeqCst), 1);
    rig.installer.install().unwrap();
    assert_eq!(whole(&rig.app()), "0.5.1");
}

// The swap.

fn no_swap() -> io::Error {
    io::Error::from_raw_os_error(libc::ENOTSUP)
}

#[test]
fn a_volume_that_cannot_swap_moves_one_after_the_other() {
    let mut rig = Rig::new();
    let steps: Arc<Mutex<Vec<Step>>> = Arc::default();
    let seen = steps.clone();
    rig.installer.hook = Box::new(move |step| {
        seen.lock().unwrap().push(step);
        if step == Step::Swap {
            Err(no_swap())
        } else {
            Ok(())
        }
    });
    rig.update(&good().0).unwrap();
    assert_eq!(whole(&rig.app()), NEW);
    assert_eq!(rig.beside(), ["Notedown.app"]);
    let steps = steps.lock().unwrap();
    assert!(steps.contains(&Step::MoveOld) && steps.contains(&Step::MoveNew));
}

#[test]
fn the_old_app_comes_back_when_the_new_one_does_not_move() {
    let mut rig = Rig::new();
    let before = rig.everything();
    rig.installer.hook = Box::new(|step| match step {
        Step::Swap => Err(no_swap()),
        Step::MoveNew => Err(io::Error::other("no")),
        _ => Ok(()),
    });
    failed(rig.update(&good().0));
    assert_eq!(rig.everything(), before);
}

/// The worst that can happen: the old one is away and cannot come back. It is never deleted.
#[test]
fn an_old_app_that_cannot_come_back_is_kept_and_named() {
    let mut rig = Rig::new();
    let before = rig.everything();
    rig.installer.hook = Box::new(|step| match step {
        Step::Swap => Err(no_swap()),
        Step::MoveNew | Step::MoveBack => Err(io::Error::other("no")),
        _ => Ok(()),
    });
    let said = failed(rig.update(&good().0));
    assert!(said.contains("Notedown (old).app"), "{said}");
    rig.installer.stop();
    rig.installer.clean();
    assert_eq!(everything(&rig.apps.join("Notedown (old).app")), before);
}

/// The new one is in place, and something is wrong with it there.
#[test]
fn a_new_app_that_is_broken_in_its_place_goes_away_again() {
    for swaps in [true, false] {
        let mut rig = Rig::new();
        let before = rig.everything();
        let words = rig.app().join("Contents/Resources/words.txt");
        rig.installer.hook = Box::new(move |step| match step {
            Step::Swap | Step::SwapBack if !swaps => Err(no_swap()),
            Step::InPlace => fs::write(&words, "broken"),
            _ => Ok(()),
        });
        failed(rig.update(&good().0));
        assert_eq!(rig.everything(), before, "{swaps}");
    }
}

const STEPS: [Step; 15] = [
    Step::Folder,
    Step::Download,
    Step::Piece,
    Step::Verify,
    Step::Look,
    Step::Unpack,
    Step::Entry,
    Step::Check,
    Step::Swap,
    Step::MoveOld,
    Step::MoveNew,
    Step::InPlace,
    Step::SwapBack,
    Step::MoveBack,
    Step::Delete,
];

/// Stops the install at each step, and looks at each step what somebody would find who starts the app right
/// then, for example after a power cut. An app is always there and whole. It is the old one until the
/// swap. Only a volume that cannot swap has one moment without an app.
#[test]
fn an_install_that_stops_anywhere_leaves_a_whole_app() {
    let archive = Made::version(NEW).archive();
    let (download, _server) = signed(archive, Gives::Whole);
    for can_swap in [true, false] {
        for stops_at in STEPS {
            let case = format!("{stops_at:?}, swaps: {can_swap}");
            let mut rig = Rig::new();
            let before = rig.everything();
            let app = rig.app();
            let (reached, name) = (Arc::new(AtomicBool::new(false)), case.clone());
            let was_reached = reached.clone();
            rig.installer.hook = Box::new(move |step| {
                let is_there = match step {
                    Step::MoveNew | Step::MoveBack => false,
                    Step::InPlace | Step::SwapBack | Step::Delete => whole(&app) == NEW,
                    // They come often, and nothing changed since the last look.
                    Step::Piece | Step::Entry => true,
                    _ => whole(&app) == OLD,
                };
                assert!(is_there || !app.exists(), "{name}: at {step:?}");
                if step == stops_at {
                    was_reached.store(true, Ordering::SeqCst);
                    return Err(io::Error::other("stopped by the test"));
                }
                if matches!(step, Step::Swap | Step::SwapBack) && !can_swap {
                    return Err(no_swap());
                }
                Ok(())
            });
            let said = rig.update(&download);
            let only_without_swap = matches!(stops_at, Step::MoveOld | Step::MoveNew);
            let is_reached = match stops_at {
                Step::MoveBack | Step::SwapBack => false,
                _ => !can_swap || !only_without_swap,
            };
            assert_eq!(reached.load(Ordering::SeqCst), is_reached, "{case}");
            if is_reached && stops_at != Step::Delete {
                failed(said);
                assert_eq!(rig.everything(), before, "{case}");
            } else {
                // An old app that could not be deleted is no reason to say that it failed.
                assert_eq!(said, Ok(()), "{case}");
                assert_eq!(whole(&rig.app()), NEW, "{case}");
            }
            // The next start of the app finds nothing of it, or takes it away.
            rig.installer.stop();
            drop(std::mem::replace(
                &mut rig.installer.hook,
                Box::new(|_| Ok(())),
            ));
            rig.installer.clean();
            assert_eq!(rig.beside(), ["Notedown.app"], "{case}");
        }
    }
}

#[test]
fn after_a_failure_the_next_try_works() {
    let mut rig = Rig::new();
    let (download, server) = good();
    for step in [Step::Download, Step::Entry, Step::Check, Step::Swap] {
        rig.installer.hook = Box::new(move |at| {
            if at == step {
                Err(io::Error::other("no"))
            } else {
                Ok(())
            }
        });
        failed(rig.update(&download));
    }
    rig.installer.hook = Box::new(|_| Ok(()));
    rig.update(&download).unwrap();
    assert_eq!(whole(&rig.app()), NEW);
    assert_eq!(
        server.calls.load(Ordering::SeqCst),
        1,
        "it was there already"
    );
}

#[test]
fn without_an_update_there_is_nothing_to_install() {
    let rig = Rig::new();
    failed(rig.installer.install());
    assert!(rig.installer.start_again().is_err());
    assert_eq!(whole(&rig.app()), OLD);
}

// Quit.

#[test]
fn quit_stops_a_download_at_once() {
    let rig = Rig::new();
    let (download, server) = signed(Made::version(NEW).archive(), Gives::HalfThenWaits);
    std::thread::scope(|scope| {
        let runs = scope.spawn(|| rig.update(&download));
        let until = Instant::now() + Duration::from_secs(20);
        while server.calls.load(Ordering::SeqCst) == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let begins = Instant::now();
        rig.installer.stop();
        assert!(begins.elapsed() < Duration::from_secs(5));
        assert_eq!(runs.join().unwrap(), Err(InstallError::Stopped));
    });
    assert_eq!(rig.beside(), ["Notedown.app"]);
}

/// Without that the app could end between two moves.
#[test]
fn quit_waits_for_a_swap_that_runs() {
    let mut rig = Rig::new();
    let (to, moves) = std::sync::mpsc::channel();
    let to = Mutex::new(to);
    rig.installer.hook = Box::new(move |step| match step {
        Step::Swap => Err(no_swap()),
        Step::MoveNew => {
            to.lock().unwrap().send(()).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            Ok(())
        }
        _ => Ok(()),
    });
    let (download, _server) = good();
    std::thread::scope(|scope| {
        let runs = scope.spawn(|| rig.update(&download));
        moves.recv_timeout(Duration::from_secs(60)).unwrap();
        assert!(!rig.app().exists());
        rig.installer.stop();
        assert_eq!(whole(&rig.app()), NEW);
        runs.join().unwrap().unwrap();
    });
}

#[test]
fn after_quit_nothing_is_swapped() {
    let rig = Rig::new();
    let (download, server) = good();
    rig.prepare(&download).unwrap();
    rig.installer.stop();
    assert_eq!(
        rig.beside(),
        ["Notedown.app"],
        "the file that waited is gone"
    );
    assert_eq!(rig.installer.install(), Err(InstallError::Stopped));
    assert_eq!(rig.prepare(&download), Err(InstallError::Stopped));
    assert_eq!(server.calls.load(Ordering::SeqCst), 1);
    assert_eq!(whole(&rig.app()), OLD);
}

// What an earlier run left behind.

#[test]
fn only_our_own_leftovers_are_removed() {
    let rig = Rig::new();
    let own = ".notedown-update-aB3dE6gH9jK2";
    for folder in [&rig.apps, &rig.temp] {
        Made::version(OLD).at(&folder.join(own).join("new.app"));
    }
    let keep = [
        ".notedown-update-",
        ".notedown-update-short",
        ".notedown-update-aB3dE6gH9jK2x",
        ".notedown-update-aB3dE6gH9jK-",
        "notedown-update-aB3dE6gH9jK2",
        "x.notedown-update-aB3dE6gH9jK2",
        ".notedown-update-aB3dE6gH9jK2.app",
        "Notedown (old).app",
        "other_current_appAbCdEf",
    ];
    for name in keep {
        fs::create_dir(rig.temp.join(name)).unwrap();
        fs::write(rig.temp.join(name).join("x"), "x").unwrap();
    }
    // The right name, and no folder.
    fs::write(rig.temp.join(".notedown-update-fileFile1234"), "x").unwrap();
    let elsewhere = rig.temp.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("x"), "x").unwrap();
    symlink(&elsewhere, rig.temp.join(".notedown-update-linkLink1234")).unwrap();
    rig.installer.clean();
    let mut wanted: Vec<String> = keep.map(str::to_owned).into();
    wanted.extend(
        [
            "Notedown.app",
            "elsewhere",
            ".notedown-update-fileFile1234",
            ".notedown-update-linkLink1234",
        ]
        .map(str::to_owned),
    );
    wanted.sort();
    assert_eq!(rig.beside(), wanted);
    assert!(elsewhere.join("x").exists());
    assert_eq!(whole(&rig.app()), OLD);
}

/// Two people can be logged in to one Mac, and the app of one starts while the other one updates it.
#[test]
fn an_update_that_runs_is_no_leftover() {
    let rig = Rig::new();
    let (download, _server) = good();
    rig.prepare(&download).unwrap();
    let trust = Trust::release("0.4.0");
    let program = rig.installer.program.clone();
    Installer::new(program, rig.temp.clone(), trust).clean();
    rig.installer.install().unwrap();
    assert_eq!(whole(&rig.app()), NEW);
}

// The new start.

/// What the new program wrote: its process, its group, whether the socket was there, its arguments.
fn started(rig: &Rig) -> Vec<i32> {
    let file = rig.apps.join("started");
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(text) = fs::read_to_string(&file) {
            return text.split(' ').map(|one| one.parse().unwrap()).collect();
        }
        assert!(Instant::now() < until, "it did not start");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// launchd ends all of the group of an app that it started at the login when that app ends.
#[test]
fn the_new_app_starts_from_the_same_place_in_a_group_of_its_own() {
    let rig = Rig::new();
    rig.update(&good().0).unwrap();
    rig.installer.stop();
    rig.installer.start_again().unwrap();
    let said = started(&rig);
    let [process, group, socket, arguments] = said[..] else {
        panic!("{said:?}")
    };
    assert_eq!(process, group);
    assert_eq!((socket, arguments), (0, 1));
    // SAFETY: the process is the one that this test started.
    unsafe { libc::kill(process, libc::SIGKILL) };
}

#[test]
fn a_new_app_that_does_not_start_says_so() {
    let rig = Rig::new();
    rig.update(&good().0).unwrap();
    fs::write(rig.apps.join("ends"), "3").unwrap();
    let said = rig.installer.start_again().unwrap_err();
    assert!(said.contains('3') && !said.ends_with('.'), "{said}");
    // It found another one that runs, and told it to come to the front.
    fs::write(rig.apps.join("ends"), "0").unwrap();
    assert_eq!(rig.installer.start_again(), Ok(()));
    fs::remove_file(rig.app().join("Contents/MacOS/notedown-app")).unwrap();
    assert!(rig.installer.start_again().is_err());
}
