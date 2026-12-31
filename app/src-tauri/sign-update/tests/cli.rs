//! The program from the outside, with throwaway keys that it makes itself.

use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use minisign::{SecretKey, SecretKeyBox};

const KEY: &str = "TAURI_SIGNING_PRIVATE_KEY";
const PASSWORD: &str = "TAURI_SIGNING_PRIVATE_KEY_PASSWORD";
const SECRET: &str = "a pass word 1234";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn program() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sign-update"));
    command.env_remove(KEY).env_remove(PASSWORD);
    command
}

fn run(command: &mut Command) -> (i32, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().expect("the program starts");
    let text = [stdout, stderr].concat();
    (
        status.code().expect("no signal"),
        String::from_utf8_lossy(&text).into_owned(),
    )
}

struct Pair {
    key: String,
    public: PathBuf,
}

/// Making a key takes about a second, so all tests share two.
struct Shared {
    _dir: tempfile::TempDir,
    ours: Pair,
    other: Pair,
    /// What must never be in an output.
    secrets: Vec<String>,
}

static SHARED: LazyLock<Shared> = LazyLock::new(|| {
    let dir = tempfile::tempdir().unwrap();
    let pair = |name: &str, password: &str| {
        let (key, public) = (
            dir.path().join(name),
            dir.path().join(format!("{name}.pub")),
        );
        let (code, text) = run(program()
            .env(PASSWORD, password)
            .arg("throwaway")
            .args([&key, &public]));
        assert_eq!(code, 0, "{text}");
        assert_eq!(
            fs::metadata(&key).unwrap().permissions().mode() & 0o777,
            0o600
        );
        Pair {
            key: fs::read_to_string(&key).unwrap(),
            public,
        }
    };
    let (ours, other) = (pair("ours", SECRET), pair("other", ""));
    let secrets = secrets(&ours.key, SECRET);
    Shared {
        ours,
        other,
        secrets,
        _dir: dir,
    }
});

fn opened(key: &str, password: &str) -> SecretKey {
    SecretKeyBox::from(decoded(key))
        .into_secret_key(Some(password.to_owned()))
        .unwrap()
}

/// The forms in which a key could get into a message. Of the long ones the beginning, so that a
/// part of the key is found too.
fn secrets(key: &str, password: &str) -> Vec<String> {
    let opened = opened(key, password);
    // `Debug` of the crate prints the key as hex and leaves out zeros.
    let debug = format!("{opened:?}");
    // The key without what is not secret before it: kinds, salt, cost and key id.
    let bytes = opened.to_bytes()[62..126].to_vec();
    let short: String = bytes.iter().map(|b| format!("{b:x}")).collect();
    assert_eq!(short, debug, "the test looks at the wrong bytes");
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let list = format!("{:?}", &bytes[..8]);
    let mut secrets = vec![
        key.trim().to_owned(),
        decoded(key).lines().nth(1).unwrap().to_owned(),
        STANDARD.encode(&bytes)[..20].to_owned(),
        debug[..16].to_owned(),
        debug[..16].to_uppercase(),
        hex[..16].to_owned(),
        hex[..16].to_uppercase(),
        list.trim_matches(['[', ']']).to_owned(),
    ];
    if !password.is_empty() {
        secrets.push(password.to_owned());
    }
    secrets
}

/// A folder with an archive in it.
fn archive() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Notedown test.app.tar.gz");
    fs::write(&file, b"the archive").unwrap();
    (dir, file)
}

fn sig_of(file: &Path) -> PathBuf {
    PathBuf::from(format!("{}.sig", file.display()))
}

fn sign(file: &Path, key: &str, password: &str, public: &Path) -> (i32, String) {
    run(program()
        .env(KEY, key)
        .env(PASSWORD, password)
        .arg("sign")
        .args([file, public]))
}

fn verify(file: &Path, sig: &Path, public: &Path) -> (i32, String) {
    verify_for(file, sig, public, VERSION)
}

fn verify_for(file: &Path, sig: &Path, public: &Path, version: &str) -> (i32, String) {
    run(program()
        .arg("verify")
        .args([file, sig, public])
        .arg(version))
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn decoded(base64: &str) -> String {
    String::from_utf8(STANDARD.decode(base64.trim()).unwrap()).unwrap()
}

/// Fails, says `text`, leaves only the archive and says nothing of the key or the password.
fn refused(dir: &Path, (code, output): (i32, String), text: &str) {
    assert_eq!(code, 1, "{output}");
    assert!(output.contains(text), "{output}");
    assert_eq!(names(dir), ["Notedown test.app.tar.gz"]);
    silent(&output);
}

fn silent(output: &str) {
    for (n, secret) in SHARED.secrets.iter().enumerate() {
        assert!(
            !output.contains(secret),
            "form {n} of a secret is in the output"
        );
    }
}

/// The layout of the .sig of the released 0.3.1.
#[test]
fn the_signature_looks_like_the_released_one() {
    let (dir, file) = archive();
    let ours = &SHARED.ours;
    let (code, output) = sign(&file, &ours.key, SECRET, &ours.public);
    assert_eq!(code, 0, "{output}");
    silent(&output);
    assert_eq!(
        names(dir.path()),
        ["Notedown test.app.tar.gz", "Notedown test.app.tar.gz.sig"]
    );
    assert_eq!(
        fs::metadata(sig_of(&file)).unwrap().permissions().mode() & 0o777,
        0o644
    );

    let sig = fs::read_to_string(sig_of(&file)).unwrap();
    assert_eq!(sig.trim(), sig, "base64 in one line, without a line end");
    let text = decoded(&sig);
    assert!(text.ends_with('\n'));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert_eq!(
        lines[0],
        "untrusted comment: signature from tauri secret key"
    );
    let signature = STANDARD.decode(lines[1]).unwrap();
    assert_eq!(
        (signature.len(), &signature[..2]),
        (74, &b"ED"[..]),
        "the kind of 0.3.1"
    );
    let fields: Vec<&str> = lines[2]
        .strip_prefix("trusted comment: ")
        .unwrap()
        .split('\t')
        .collect();
    let time: u64 = fields[0]
        .strip_prefix("timestamp:")
        .unwrap()
        .parse()
        .unwrap();
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    assert!((now - 600..=now).contains(&time), "{time}");
    assert_eq!(
        fields[1..],
        [
            "file:Notedown test.app.tar.gz",
            concat!("version:", env!("CARGO_PKG_VERSION"))
        ]
    );
    assert_eq!(STANDARD.decode(lines[3]).unwrap().len(), 64);
}

#[test]
fn verify_takes_only_the_signed_file_and_the_right_key() {
    let (dir, file) = archive();
    let Shared { ours, other, .. } = &*SHARED;
    assert_eq!(sign(&file, &ours.key, SECRET, &ours.public).0, 0);
    let sig = sig_of(&file);
    let (code, output) = verify(&file, &sig, &ours.public);
    assert_eq!(code, 0, "{output}");
    assert!(
        output.contains(concat!("version:", env!("CARGO_PKG_VERSION"))),
        "{output}"
    );

    let (code, output) = verify(&file, &sig, &other.public);
    assert_eq!(code, 1);
    assert!(output.contains("another key"), "{output}");

    // The comment is signed too: another version is refused.
    let text = decoded(&fs::read_to_string(&sig).unwrap());
    let forged = dir.path().join("forged");
    fs::write(
        &forged,
        STANDARD.encode(text.replace("version:", "version:9")),
    )
    .unwrap();
    let (code, output) = verify(&file, &forged, &ours.public);
    assert_eq!(code, 1);
    assert!(output.contains("does not fit"), "{output}");

    fs::write(&file, b"another archive").unwrap();
    let (code, output) = verify(&file, &sig, &ours.public);
    assert_eq!(code, 1);
    assert!(output.contains("does not fit"), "{output}");

    fs::write(&sig, "no signature").unwrap();
    let (code, output) = verify(&file, &sig, &ours.public);
    assert_eq!(code, 1);
    assert!(output.contains("is not a signature"), "{output}");
}

/// The updater decodes the text of both as it is, so what it refuses is refused here too.
#[test]
fn verify_is_as_strict_as_the_updater() {
    let (dir, file) = archive();
    let ours = &SHARED.ours;
    assert_eq!(sign(&file, &ours.key, SECRET, &ours.public).0, 0);
    let good_sig = fs::read_to_string(sig_of(&file)).unwrap();
    let good_public = fs::read_to_string(&ours.public).unwrap();
    let changed = |good: &str| {
        let (start, end) = good.split_at(40);
        [
            ("no base64 around it", decoded(good)),
            ("a line end", format!("{good}\n")),
            ("CRLF", format!("{good}\r\n")),
            ("a blank before", format!(" {good}")),
            ("a blank after", format!("{good} ")),
            ("a tab after", format!("{good}\t")),
            ("two lines", format!("{start}\n{end}")),
            ("a mark at the start", format!("\u{feff}{good}")),
            ("nothing", String::new()),
        ]
    };
    let (sig, public) = (dir.path().join("sig"), dir.path().join("pub"));
    fs::write(&public, &good_public).unwrap();
    for (what, text) in changed(&good_sig) {
        fs::write(&sig, text).unwrap();
        let (code, output) = verify(&file, &sig, &public);
        assert_eq!(code, 1, "signature with {what}: {output}");
        assert!(output.contains("is not a signature"), "{what}: {output}");
    }
    fs::write(&sig, &good_sig).unwrap();
    assert_eq!(verify(&file, &sig, &public).0, 0);
    fs::remove_file(sig_of(&file)).unwrap();
    for (what, text) in changed(&good_public) {
        fs::write(&public, text).unwrap();
        for (code, output) in [
            verify(&file, &sig, &public),
            sign(&file, &ours.key, SECRET, &public),
        ] {
            assert_eq!(code, 1, "public key with {what}: {output}");
            assert!(output.contains("is not a public key"), "{what}: {output}");
        }
        assert!(!sig_of(&file).exists());
    }
}

/// The updater compares the first version in the signed comment with the one in latest.json.
#[test]
fn verify_wants_the_version_of_the_release() {
    let (dir, file) = archive();
    let ours = &SHARED.ours;
    assert_eq!(sign(&file, &ours.key, SECRET, &ours.public).0, 0);
    for version in [
        "9.9.9",
        "",
        "version",
        &VERSION[1..],
        &format!("{VERSION}-rc.1"),
        &format!("v{VERSION}"),
    ] {
        let (code, output) = verify_for(&file, &sig_of(&file), &ours.public, version);
        assert_eq!(code, 1, "{version}: {output}");
        assert!(
            output.contains(&format!("is for version {VERSION}, not for {version}")),
            "{output}"
        );
    }

    let sig = dir.path().join("sig");
    let key = opened(&ours.key, SECRET);
    for (comment, text) in [
        ("timestamp:1\tfile:x".to_owned(), "names no version"),
        (
            format!("version:9.9.9\tversion:{VERSION}"),
            "is for version 9.9.9",
        ),
    ] {
        let made = minisign::sign(None, &key, &b"the archive"[..], Some(&comment), None).unwrap();
        fs::write(&sig, STANDARD.encode(made.into_string())).unwrap();
        let (code, output) = verify(&file, &sig, &ours.public);
        assert_eq!(code, 1, "{output}");
        assert!(output.contains(text), "{output}");
    }
}

/// A public example of minisign-verify. The updater would take this kind, but no release has it.
#[test]
fn the_old_kind_of_signature_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let [file, sig, public] = ["file", "sig", "pub"].map(|name| dir.path().join(name));
    fs::write(&file, "test").unwrap();
    let key = "untrusted comment: minisign public key E7620F1842B4E81F
RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3
";
    let signature = "untrusted comment: signature from minisign secret key
RWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=
trusted comment: timestamp:1555779966\tfile:test
QtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==
";
    fs::write(&public, STANDARD.encode(key)).unwrap();
    fs::write(&sig, STANDARD.encode(signature)).unwrap();
    let (code, output) = verify(&file, &sig, &public);
    assert_eq!(code, 1, "{output}");
    assert!(output.contains("old kind"), "{output}");
}

/// The secret of the release can be the text of a minisign file or Tauri's base64 around it, with
/// or without a line end.
#[test]
fn both_forms_of_the_key_work() {
    let (_dir, file) = archive();
    let ours = &SHARED.ours;
    for key in [decoded(&ours.key), format!("{}\r\n", ours.key.trim())] {
        let (code, output) = sign(&file, &key, SECRET, &ours.public);
        assert_eq!(code, 0, "{output}");
        assert_eq!(verify(&file, &sig_of(&file), &ours.public).0, 0);
        fs::remove_file(sig_of(&file)).unwrap();
    }
}

#[test]
fn an_empty_password_works() {
    let (_dir, file) = archive();
    let other = &SHARED.other;
    let (code, output) = sign(&file, &other.key, "", &other.public);
    assert_eq!(code, 0, "{output}");
}

#[test]
fn blanks_at_the_edges_of_a_password_belong_to_it() {
    let (dir, file) = archive();
    let (key, public) = (dir.path().join("key"), dir.path().join("key.pub"));
    let password = format!(" {SECRET}\t ");
    let (code, output) = run(program()
        .env(PASSWORD, &password)
        .arg("throwaway")
        .args([&key, &public]));
    assert_eq!(code, 0, "{output}");
    let key = fs::read_to_string(key).unwrap();
    let (code, output) = sign(&file, &key, &password, &public);
    assert_eq!(code, 0, "{output}");
    let (code, output) = sign(&file, &key, SECRET, &public);
    assert_eq!(code, 1, "{output}");
    assert!(output.contains("wrong password"), "{output}");
}

#[test]
fn a_wrong_password_or_key_leaves_nothing() {
    let (dir, file) = archive();
    let Shared { ours, other, .. } = &*SHARED;
    // A wrong password is often the right one with a slip, so it is a secret too.
    let slip = "a pass wrod 1234";
    let (code, output) = sign(&file, &ours.key, slip, &ours.public);
    assert!(
        !output.contains(slip),
        "the wrong password is in the output"
    );
    refused(dir.path(), (code, output), "wrong password");
    refused(
        dir.path(),
        sign(&file, &ours.key, "", &ours.public),
        "wrong password",
    );
    refused(
        dir.path(),
        sign(&file, &ours.key, SECRET, &other.public),
        "another key",
    );
    refused(
        dir.path(),
        sign(&file, "", SECRET, &ours.public),
        "TAURI_SIGNING_PRIVATE_KEY is empty",
    );
    // Broken secrets: the message says so and does not show them. Cut off in the base64 of Tauri,
    // and cut off in the key itself.
    let inner = decoded(&ours.key);
    for cut in [&ours.key[..ours.key.len() / 2], &inner[..inner.len() - 40]] {
        let (code, output) = sign(&file, cut, SECRET, &ours.public);
        for line in cut
            .lines()
            .filter(|line| !line.starts_with("untrusted comment"))
        {
            assert!(
                !output.contains(&line[..20]),
                "a part of the key is in the output"
            );
        }
        refused(dir.path(), (code, output), "cannot be read");
    }
    let public = fs::read_to_string(&ours.public).unwrap();
    refused(
        dir.path(),
        sign(&file, &public, SECRET, &ours.public),
        "cannot be read",
    );
}

#[test]
fn a_missing_or_strange_environment_is_named_but_not_shown() {
    let (dir, file) = archive();
    let ours = &SHARED.ours;
    let mut command = program();
    refused(
        dir.path(),
        run(command
            .env(PASSWORD, SECRET)
            .arg("sign")
            .args([&file, &ours.public])),
        "TAURI_SIGNING_PRIVATE_KEY is not set",
    );
    let mut command = program();
    refused(
        dir.path(),
        run(command
            .env(KEY, &ours.key)
            .arg("sign")
            .args([&file, &ours.public])),
        "PASSWORD is not set",
    );
    // Rust's own message for such a value shows all of it.
    let strange = std::ffi::OsStr::from_bytes(b"secret-part\xff");
    let mut command = program();
    let (code, output) = run(command
        .env(KEY, &ours.key)
        .env(PASSWORD, strange)
        .arg("sign")
        .args([&file, &ours.public]));
    assert!(!output.contains("secret-part"), "{output}");
    refused(dir.path(), (code, output), "is not text");
}

#[test]
fn a_failed_signature_keeps_the_old_file() {
    let (dir, file) = archive();
    let Shared { ours, other, .. } = &*SHARED;
    fs::write(sig_of(&file), "old").unwrap();
    assert_eq!(sign(&file, &ours.key, SECRET, &other.public).0, 1);
    assert_eq!(fs::read_to_string(sig_of(&file)).unwrap(), "old");
    assert_eq!(names(dir.path()).len(), 2);
    assert_eq!(sign(&file, &ours.key, SECRET, &ours.public).0, 0);
    assert_eq!(verify(&file, &sig_of(&file), &ours.public).0, 0);
}

#[test]
fn a_name_that_breaks_the_comment_is_refused() {
    let (dir, _) = archive();
    let file = dir.path().join("x\tversion:9.9.9");
    fs::write(&file, b"x").unwrap();
    let ours = &SHARED.ours;
    let (code, output) = sign(&file, &ours.key, SECRET, &ours.public);
    assert_eq!(code, 1);
    assert!(output.contains("name"), "{output}");
    assert_eq!(names(dir.path()).len(), 2);
}

#[test]
fn throwaway_replaces_no_file_and_shows_no_key() {
    let dir = tempfile::tempdir().unwrap();
    let (key, public) = (dir.path().join("key"), dir.path().join("key.pub"));
    for there in [&key, &public] {
        fs::write(there, "a real key").unwrap();
        let (code, output) = run(program().arg("throwaway").args([&key, &public]));
        assert_eq!(code, 1, "{output}");
        assert!(output.contains("is there already"), "{output}");
        assert_eq!(names(dir.path()).len(), 1, "nothing half-made stays");
        assert_eq!(fs::read_to_string(there).unwrap(), "a real key");
        fs::remove_file(there).unwrap();
    }
    let (code, output) = run(program().arg("throwaway").args([&key, &public]));
    assert_eq!(code, 0, "{output}");
    let text = fs::read_to_string(&key).unwrap();
    for secret in secrets(&text, "") {
        assert!(!output.contains(&secret), "the key is in the output");
    }
}

#[test]
fn wrong_use_shows_the_help() {
    for args in [
        &[][..],
        &["sign"],
        &["sign", "a"],
        &["sign", "a", "b", "c"],
        &["verify", "a", "b", "c"],
        &["verify", "a", "b", "c", "1.2.3", "d"],
        &["throwaway", "a"],
        &["other", "a", "b"],
    ] {
        let (code, output) = run(program().args(args));
        assert_eq!(code, 2, "{args:?}: {output}");
        assert!(output.contains("usage:"), "{output}");
    }
}
