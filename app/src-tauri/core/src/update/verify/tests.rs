use std::io::Write;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::*;
use crate::update::codesign::CODESIGN;
use crate::update::latest::KEY;
use crate::update::made_up::{ID, Made};
use crate::update::test_key::TestKey;

fn says(bytes: &[u8], signature: &str, key: &str) -> Result<(), String> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    is_signed(&mut file, signature, key)
}

#[test]
fn only_the_whole_file_with_its_own_signature_is_ours() {
    let (ours, other) = (TestKey::new(1), TestKey::new(2));
    let key = ours.public();
    // More than one piece of the reader, and not a whole number of them.
    let file: Vec<u8> = (0..200_001u32).map(|n| (n % 251) as u8).collect();
    let signature = ours.sign(&file);
    assert_eq!(says(&file, &signature, &key), Ok(()));
    assert!(
        says(&file, &other.sign(&file), &key).is_err(),
        "another key"
    );
    for at in [0, 70_000, file.len() - 1] {
        let mut changed = file.clone();
        changed[at] ^= 1;
        assert!(says(&changed, &signature, &key).is_err(), "byte {at}");
    }
    assert!(
        says(&file[..file.len() - 1], &signature, &key).is_err(),
        "cut"
    );
    assert!(
        says(&[&file[..], b"x"].concat(), &signature, &key).is_err(),
        "longer"
    );
    assert!(says(b"", &signature, &key).is_err());
    for broken in ["", "x", "c2ln", &signature[..signature.len() / 2]] {
        assert!(says(&file, broken, &key).is_err(), "{broken}");
    }
    // The key of the release says no to the one of the tests.
    assert!(says(&file, &signature, KEY).is_err());
}

/// Broken signatures of a release, each made of a right one: line ends, blanks at the edges, no base64.
/// The updater of 0.3.1 refuses them too, so no release may have one.
#[test]
fn a_signature_is_exactly_one_line_of_base64() {
    let key = TestKey::new(1);
    let good = key.sign(b"file");
    assert_eq!(says(b"file", &good, &key.public()), Ok(()));
    for odd in crate::update::made_up::odd_signatures(&good) {
        let said = says(b"file", &odd, &key.public()).unwrap_err();
        assert!(said.contains("signature"), "{odd:?}: {said}");
    }
}

/// A key file ends with a line end. The constant must not.
#[test]
fn the_key_has_no_line_end() {
    assert_eq!(KEY, KEY.trim());
    let key = TestKey::new(1);
    let signature = key.sign(b"file");
    let odd = format!("{}\n", key.public());
    assert!(says(b"file", &signature, &odd).is_err());
}

/// The words after a signature are signed too.
#[test]
fn a_changed_comment_is_not_ours() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    let key = TestKey::new(1);
    let text = String::from_utf8(STANDARD.decode(key.sign(b"file")).unwrap()).unwrap();
    let changed = STANDARD.encode(text.replace("timestamp:1", "timestamp:2"));
    assert!(says(b"file", &changed, &key.public()).is_err());
}

/// The one that 0.3.1 has, so that both take the same releases.
#[test]
fn the_key_is_the_one_of_the_released_app() {
    let old = include_str!("../../../../tauri.conf.json");
    assert!(old.contains(&format!("\"pubkey\": \"{KEY}\"")));
    assert!(says(b"x", "x", KEY).is_err());
}

fn asks<T>(act: impl FnOnce(&Codesign<'_>) -> T) -> T {
    act(&Codesign {
        program: Path::new(CODESIGN),
        limit: Duration::from_secs(30),
        stops: &AtomicBool::new(false),
    })
}

fn sealed(app: &Path, team: Option<&str>) -> Result<(), String> {
    asks(|codesign| seal(app, team, codesign))
}

fn team_of(app: &Path) -> Result<Option<String>, String> {
    asks(|codesign| team(app, codesign))
}

fn made(made: &Made) -> (tempfile::TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let app = folder.path().join("Notedown.app");
    made.at(&app);
    (folder, app)
}

#[test]
fn an_app_says_what_it_is() {
    let (_folder, app) = made(&Made::default());
    let found = about(&app).unwrap();
    assert_eq!(found.id, ID);
    assert_eq!(found.version, Version::new(0, 5, 0));
    assert_eq!(found.program, "notedown-app");
    assert_eq!(found.needs.as_deref(), Some("13.0"));
    let list = app.join("Contents/Info.plist");
    let text = std::fs::read_to_string(&list).unwrap();
    for (old, new) in [
        ("<string>0.5.0</string>", "<string>five</string>"),
        ("<string>notedown-app</string>", "<string>../../x</string>"),
        ("<string>notedown-app</string>", "<string></string>"),
        ("<string>notedown-app</string>", "<true/>"),
        ("CFBundleIdentifier", "Else"),
        ("<dict>", "<array>"),
    ] {
        std::fs::write(&list, text.replace(old, new)).unwrap();
        assert!(about(&app).is_err(), "{new}");
    }
    std::fs::remove_file(&list).unwrap();
    assert!(about(&app).is_err());
}

#[test]
fn a_seal_is_whole_or_it_is_none() {
    let (_folder, app) = made(&Made::default());
    assert_eq!(sealed(&app, None), Ok(()));
    let words = app.join("Contents/Resources/words.txt");
    let before = std::fs::read(&words).unwrap();
    std::fs::write(&words, "else").unwrap();
    assert!(sealed(&app, None).is_err(), "a changed file");
    std::fs::write(&words, before).unwrap();
    assert_eq!(sealed(&app, None), Ok(()));
    std::fs::write(app.join("Contents/Resources/more"), "x").unwrap();
    assert!(sealed(&app, None).is_err(), "one more file");
    std::fs::remove_file(app.join("Contents/Resources/more")).unwrap();
    // The program inside is looked at too.
    let inner = app.join("Contents/MacOS/notedown");
    let mut bytes = std::fs::read(&inner).unwrap();
    bytes[0x400] ^= 1;
    std::fs::write(&inner, bytes).unwrap();
    assert!(sealed(&app, None).is_err(), "a changed program");
    // Only the strict look sees something that somebody hung onto a file.
    let (_folder, app) = made(&Made::default());
    let mut xattr = Command::new("/usr/bin/xattr");
    let mark = format!("{:0<64}", "00000000000000000400");
    xattr.args(["-wx", "com.apple.FinderInfo", &mark]);
    let done = xattr.arg(app.join("Contents/MacOS/notedown-app")).status();
    assert!(done.unwrap().success());
    assert!(sealed(&app, None).is_err(), "a mark on a program");
    let unsigned = Made {
        sign: None,
        ..Made::default()
    };
    assert!(sealed(&made(&unsigned).1, None).is_err(), "no signature");
}

/// Everybody can write a team into a signature. Only one of Apple's certificates proves it.
#[test]
fn a_team_needs_a_certificate_of_apple() {
    let faked = Made {
        sign: Some(&["--team-identifier", "GARDEN1234"]),
        ..Made::default()
    };
    let (_folder, app) = made(&faked);
    assert_eq!(team_of(&app), Ok(Some("GARDEN1234".to_owned())));
    assert_eq!(sealed(&app, None), Ok(()));
    assert!(sealed(&app, Some("GARDEN1234")).is_err());
    let (_folder, plain) = made(&Made::default());
    assert_eq!(team_of(&plain), Ok(None));
    assert!(team_of(Path::new("/nowhere.app")).is_err());
}

/// Without Apple in it, a certificate that somebody made at home would do. That needs a Keychain to try.
#[test]
fn the_rule_for_a_certificate_names_apple_and_the_team() {
    let wanted = "=anchor apple generic and certificate leaf[subject.OU] = \"77PA95K95V\"";
    assert_eq!(rule("77PA95K95V"), wanted);
}

#[test]
fn the_team_is_read_from_its_line() {
    let said = |team: &str| format!("Identifier=TeamIdentifier=X\nTeamIdentifier={team}\nSealed=2");
    assert_eq!(
        team_in(&said("77PA95K95V")),
        Some(Some("77PA95K95V".to_owned()))
    );
    assert_eq!(team_in(&said("not set")), Some(None));
    // It goes into a rule for codesign, so nothing else may stand there.
    for odd in ["", "A\" or true", "77PA95K95V or anchor apple", "a b"] {
        assert_eq!(team_in(&said(odd)), None, "{odd}");
    }
    assert_eq!(team_in("no such line"), None);
}

#[test]
fn an_app_for_another_mac_is_refused() {
    let here = |made: &Made| {
        let (_folder, app) = self::made(made);
        let about = about(&app).unwrap();
        runs_here(&app, &about)
    };
    assert_eq!(here(&Made::default()), Ok(()));
    let intel = Made {
        arch: "x86_64",
        ..Made::default()
    };
    assert!(here(&intel).unwrap_err().contains("another kind of Mac"));
    let later = Made {
        needs: "99.1",
        ..Made::default()
    };
    assert!(here(&later).unwrap_err().contains("macOS 99.1"));
    // Each user of the Mac may start it.
    let (_folder, app) = made(&Made::default());
    let own = std::fs::Permissions::from_mode(0o700);
    std::fs::set_permissions(app.join("Contents/MacOS/notedown"), own).unwrap();
    assert!(runs_here(&app, &about(&app).unwrap()).is_err());
    // One of the two programs is missing, or is none.
    for name in ["notedown-app", "notedown"] {
        let (_folder, app) = made(&Made::default());
        let about = about(&app).unwrap();
        let program = app.join("Contents/MacOS").join(name);
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        assert!(runs_here(&app, &about).is_err(), "{name}");
        std::fs::remove_file(&program).unwrap();
        assert!(runs_here(&app, &about).is_err(), "{name}");
    }
}

/// A program for both kinds of Mac runs here too.
#[test]
fn a_program_for_two_kinds_of_mac_is_fine() {
    let (_folder, app) = made(&Made::default());
    let (_other, intel) = made(&Made {
        arch: "x86_64",
        ..Made::default()
    });
    let name = "Contents/MacOS/notedown";
    let both = app.join("both");
    let mut lipo = Command::new("/usr/bin/lipo");
    lipo.args(["-create", "-output"]).arg(&both);
    assert!(
        lipo.args([app.join(name), intel.join(name)])
            .status()
            .unwrap()
            .success()
    );
    std::fs::rename(&both, app.join(name)).unwrap();
    assert_eq!(runs_here(&app, &about(&app).unwrap()), Ok(()));
}

#[test]
fn versions_of_macos_are_numbers() {
    for (needs, has, enough) in [
        ("13.0", "13.0", true),
        ("13.0", "13", true),
        ("13", "13.0.1", true),
        ("13.0", "27.3", true),
        ("9.0", "13.0", true),
        ("13.4", "13.3.9", false),
        ("14.0", "13.9", false),
        ("13.0.1", "13.0", false),
        ("x", "13.0", false),
    ] {
        assert_eq!(is_enough(needs, has), enough, "{needs} on {has}");
    }
}
