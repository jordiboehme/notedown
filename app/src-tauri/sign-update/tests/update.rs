//! What the scripts of a release make goes into the app of today by its own installer, so that the two
//! sides cannot drift apart. With made-up programs, a throwaway key and signatures without a
//! certificate, all in a temporary folder.
#![cfg(target_os = "macos")]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use notedown_app_core::update::install::{Installer, Trust};
use notedown_app_core::update::latest::Download;

const ID: &str = "io.github.jordiboehme.notedown";
const NEW: &str = env!("CARGO_PKG_VERSION");

fn run(command: &mut Command) -> String {
    let out = command.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    let program = command.get_program().display();
    assert!(out.status.success(), "{program}: {said}");
    String::from_utf8(out.stdout).unwrap()
}

/// `scripts/macos-app.sh`, which itself refuses the folders of installed apps.
fn script(args: &[&Path]) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/macos-app.sh");
    run(Command::new("/bin/bash")
        .arg(script)
        .args(args)
        .env("CODESIGN_IDENTITY", "-")
        .env_remove("CODESIGN_KEYCHAIN"));
}

fn sign_update() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sign-update"));
    command.env("TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "made up");
    command
}

/// A program that says `word`, as the ones of a release are built.
fn program(folder: &Path, name: &str, word: &str) -> PathBuf {
    let code = folder.join(format!("{name}.c"));
    let text = format!("#include <stdio.h>\nint main(void) {{ return puts(\"{word}\") < 0; }}\n");
    fs::write(&code, text).unwrap();
    let to = folder.join(name);
    let mut cc = Command::new("/usr/bin/cc");
    cc.args(["-arch", "arm64", "-mmacosx-version-min=13.0", "-o"]);
    run(cc.arg(&to).arg(&code));
    to
}

/// Makes `Notedown.app` in `out`. Its programs say `word`.
fn make(folder: &Path, word: &str, out: &Path) -> PathBuf {
    let built = folder.join(word);
    fs::create_dir(&built).unwrap();
    let gui = program(&built, "notedown-gui", word);
    let cli = program(&built, "notedown", word);
    let notices = built.join("notices.txt");
    fs::write(&notices, "made up").unwrap();
    script(&[Path::new("app"), &gui, &cli, &notices, out]);
    out.join("Notedown.app")
}

/// Gives `file` once.
fn serve(file: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let (mut head, mut byte) = (Vec::new(), [0]);
        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
            head.push(byte[0]);
        }
        let length = file.len();
        let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(&file).unwrap();
    });
    format!("http://127.0.0.1:{port}/Notedown.app.tar.gz")
}

/// Each file below `folder`, with its rights and its bytes.
fn files(folder: &Path) -> Vec<(PathBuf, u32, Vec<u8>)> {
    let (mut all, mut open) = (Vec::new(), vec![folder.to_owned()]);
    while let Some(next) = open.pop() {
        let about = fs::symlink_metadata(&next).unwrap();
        let mut bytes = Vec::new();
        if about.is_dir() {
            open.extend(fs::read_dir(&next).unwrap().map(|one| one.unwrap().path()));
        } else {
            bytes = fs::read(&next).unwrap();
        }
        let name = next.strip_prefix(folder).unwrap().to_owned();
        all.push((name, about.permissions().mode(), bytes));
    }
    all.sort();
    all
}

#[test]
fn the_app_installs_what_the_release_makes() {
    let folder = tempfile::tempdir().unwrap();
    // The real path: the script says it too.
    let folder = folder.path().canonicalize().unwrap();
    let (apps, made, temp) = (folder.join("apps"), folder.join("made"), folder.join("tmp"));
    for one in [&apps, &made, &temp] {
        fs::create_dir(one).unwrap();
    }

    // The app that runs: an older version.
    let old = make(&folder, "old", &apps);
    let info = old.join("Contents/Info.plist");
    let mut plutil = Command::new("/usr/bin/plutil");
    plutil.args(["-replace", "CFBundleShortVersionString", "-string", "0.0.1"]);
    run(plutil.arg(&info));
    run(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-", "--options", "runtime"])
        .arg(&old));

    // The release.
    let new = make(&folder, "new", &made);
    let archive = made.join("Notedown.app.tar.gz");
    script(&[Path::new("pack"), &new, &archive]);
    let (key, public) = (folder.join("key"), folder.join("key.pub"));
    run(sign_update().arg("throwaway").args([&key, &public]));
    run(sign_update()
        .env(
            "TAURI_SIGNING_PRIVATE_KEY",
            fs::read_to_string(&key).unwrap(),
        )
        .arg("sign")
        .args([&archive, &public]));
    let signature = fs::read_to_string(made.join("Notedown.app.tar.gz.sig")).unwrap();

    // The update.
    let trust = Trust {
        key: fs::read_to_string(&public).unwrap(),
        id: ID.to_owned(),
        running: "0.0.1".to_owned(),
        https_only: false,
    };
    let program = old.join("Contents/MacOS/notedown-app");
    assert_eq!(run(&mut Command::new(&program)), "old\n");
    let installer = Installer::new(program.clone(), temp, trust);
    let download = Download {
        url: serve(fs::read(&archive).unwrap()),
        signature,
    };
    let told = Mutex::new(0);
    let progress = |done, _| *told.lock().unwrap() = done;
    installer.prepare(NEW, &download, &progress).unwrap();
    assert_eq!(*told.lock().unwrap(), fs::metadata(&archive).unwrap().len());
    assert_eq!(run(&mut Command::new(&program)), "old\n", "not yet");
    installer.install().unwrap();

    assert_eq!(files(&old), files(&new));
    assert_eq!(run(&mut Command::new(&program)), "new\n");
    script(&[Path::new("check"), &old]);
}
