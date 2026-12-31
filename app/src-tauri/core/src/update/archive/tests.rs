use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use tar::EntryType::{self, Directory, Link, Regular, Symlink};

use super::*;
use crate::update::made_up::{Made, archive_of, everything};

const USUAL: Most = Most {
    bytes: MOST_BYTES,
    entries: MOST_ENTRIES,
};

fn file(bytes: &[u8]) -> File {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    file
}

/// Unpacks it, as the update does: only after a look. Nothing may be there after a no.
fn unpacked(bytes: &[u8], most: Most) -> Result<(tempfile::TempDir, PathBuf), String> {
    let folder = tempfile::tempdir().unwrap();
    let to = folder.path().join("inner/new.app");
    std::fs::create_dir(folder.path().join("inner")).unwrap();
    let mut file = file(bytes);
    let looked = look(&mut file, most);
    // Also alone it writes nothing outside, when something changed since the look.
    let done = unpack(&mut file, &to, most, &|| Ok(()));
    let outside: Vec<_> = std::fs::read_dir(folder.path()).unwrap().collect();
    assert_eq!(outside.len(), 1, "something is outside");
    let beside = std::fs::read_dir(folder.path().join("inner")).unwrap();
    assert!(beside.count() <= 1, "something is beside");
    looked?;
    done.map_err(|why| why.to_string())?;
    Ok((folder, to))
}

const APP: (&str, EntryType, &str) = ("Notedown.app/", Directory, "");
const PLIST: (&str, EntryType, &str) = ("Notedown.app/Contents/Info.plist", Regular, "x");

#[test]
fn an_app_comes_out_as_it_went_in() {
    let made = tempfile::tempdir().unwrap();
    let app = made.path().join("Notedown.app");
    let wanted = Made::default();
    wanted.at(&app);
    let archive = wanted.archive();
    let (_folder, new) = unpacked(&archive, USUAL).unwrap();
    let names = |all: Vec<(PathBuf, u32, Vec<u8>)>| -> Vec<(PathBuf, u32)> {
        all.into_iter()
            .map(|(name, mode, _)| (name, mode))
            .collect()
    };
    assert_eq!(names(everything(&new)), names(everything(&app)));
    let mode = std::fs::metadata(&new).unwrap().permissions().mode();
    assert_eq!(mode & 0o7777, 0o755, "each user of the Mac can start it");
    let bytes: u64 = everything(&app).iter().map(|one| one.2.len() as u64).sum();
    assert_eq!(look(&mut file(&archive), USUAL), Ok(bytes));
}

#[test]
fn a_file_has_no_rights_that_an_app_does_not_need() {
    let folder = tempfile::tempdir().unwrap();
    let plain = folder.path().join("plain");
    std::fs::write(&plain, "x").unwrap();
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (name, mode) in [("a", 0o6777), ("b", 0o600), ("c", 0o666), ("d", 0o700)] {
        let mut header = tar::Header::new_gnu();
        header.set_mode(mode);
        header.set_size(1);
        let path = format!("Notedown.app/{name}");
        tar.append_data(&mut header, path, &b"x"[..]).unwrap();
    }
    let archive = tar.into_inner().unwrap().finish().unwrap();
    let (_folder, new) = unpacked(&archive, USUAL).unwrap();
    let modes: Vec<u32> = everything(&new).iter().map(|one| one.1).collect();
    assert_eq!(modes, [0o755, 0o644, 0o644, 0o755]);
}

/// The rule of a user for new files must not go into the app. It counts for a whole program, so this test
/// runs itself again in one with a strict rule.
#[test]
fn the_rights_do_not_come_from_the_user() {
    use std::os::unix::process::CommandExt;
    const INNER: &str = "NOTEDOWN_TEST_STRICT_RIGHTS";
    if std::env::var_os(INNER).is_none() {
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.env(INNER, "1").args([
            "--exact",
            "update::archive::tests::the_rights_do_not_come_from_the_user",
        ]);
        // SAFETY: umask can be called between fork and exec.
        unsafe {
            again.pre_exec(|| {
                libc::umask(0o077);
                Ok(())
            });
        }
        let out = again.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{said}");
        assert!(said.contains("1 passed"), "{said}");
        return;
    }
    let deep = ("Notedown.app/Contents/MacOS/x", Regular, "x");
    let (_folder, new) = unpacked(&archive_of(&[APP, PLIST, deep]), USUAL).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    for folder in ["", "Contents", "Contents/MacOS"] {
        assert_eq!(mode(&new.join(folder)), 0o755, "{folder}");
    }
    assert_eq!(mode(&new.join("Contents/MacOS/x")), 0o755);
}

#[test]
fn an_archive_that_leads_outside_is_refused() {
    let long = "/tmp/notedown-update-test-outside";
    for bad in [
        ("Notedown.app/../outside", Regular, "x"),
        ("Notedown.app/Contents/../../../outside", Regular, "x"),
        ("../outside", Regular, "x"),
        (long, Regular, "x"),
        ("/Notedown.app/Contents/x", Regular, "x"),
        ("Notedown.app/Contents/link", Symlink, "../../.."),
        ("Notedown.app/Contents/link", Symlink, "/etc"),
        ("Notedown.app/Contents/link", Symlink, "Info.plist"),
        (
            "Notedown.app/Contents/link",
            Link,
            "Notedown.app/Contents/Info.plist",
        ),
        ("Notedown.app/Contents/pipe", EntryType::Fifo, ""),
        ("Notedown.app/Contents/device", EntryType::Char, ""),
    ] {
        let said = unpacked(&archive_of(&[APP, PLIST, bad]), USUAL);
        assert!(said.is_err(), "{bad:?}");
        assert!(!Path::new(long).exists());
    }
}

/// The second entry would write through the link of the first one.
#[test]
fn nothing_goes_through_a_link() {
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().to_str().unwrap();
    let archive = archive_of(&[APP, ("Notedown.app/Contents", Symlink, target), PLIST]);
    assert!(unpacked(&archive, USUAL).is_err());
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn there_is_one_app_and_nothing_else() {
    for (what, entries) in [
        ("nothing", &[][..]),
        ("only a file", &[("readme.txt", Regular, "x")]),
        ("a file with the name", &[("Notedown.app", Regular, "x")]),
        (
            "a folder",
            &[("Notedown/", Directory, ""), ("Notedown/x", Regular, "x")],
        ),
        (
            "two apps",
            &[APP, PLIST, ("Other.app/Contents/other", Regular, "x")],
        ),
        (
            "a file beside it",
            &[APP, PLIST, ("readme.txt", Regular, "x")],
        ),
        ("a file twice", &[APP, PLIST, PLIST]),
        (
            "the name .app",
            &[(".app/Contents/Info.plist", Regular, "x")],
        ),
    ] {
        assert!(unpacked(&archive_of(entries), USUAL).is_err(), "{what}");
    }
    // As some programs write it.
    let dots = [("./Notedown.app/Contents/Info.plist", Regular, "x")];
    let (_folder, new) = unpacked(&archive_of(&dots), USUAL).unwrap();
    assert!(new.join("Contents/Info.plist").is_file());
}

#[test]
fn it_has_an_end() {
    let entries = [
        APP,
        PLIST,
        ("Notedown.app/Contents/b", Regular, "0123456789"),
    ];
    let archive = archive_of(&entries);
    let most = |bytes, entries| Most { bytes, entries };
    assert!(unpacked(&archive, most(11, 3)).is_ok());
    assert!(unpacked(&archive, most(10, 3)).is_err());
    assert!(unpacked(&archive, most(11, 2)).is_err());
    assert_eq!(MOST_BYTES, 1024 * 1024 * 1024);
}

#[test]
fn a_file_that_is_cut_or_no_archive_is_refused() {
    let archive = Made::default().archive();
    assert!(unpacked(&archive[..archive.len() / 2], USUAL).is_err());
    assert!(unpacked(&archive[..archive.len() - 4], USUAL).is_err());
    assert!(unpacked(b"not an archive", USUAL).is_err());
    assert!(unpacked(b"", USUAL).is_err());
}

#[test]
fn it_stops_when_somebody_says_so() {
    let mut archive = file(&Made::default().archive());
    let folder = tempfile::tempdir().unwrap();
    let count = std::cell::Cell::new(0);
    let done = unpack(&mut archive, &folder.path().join("new.app"), USUAL, &|| {
        count.set(count.get() + 1);
        if count.get() < 3 {
            Ok(())
        } else {
            Err(std::io::Error::other("stop"))
        }
    });
    assert_eq!(done.unwrap_err().to_string(), "stop");
    assert_eq!(count.get(), 3);
}
