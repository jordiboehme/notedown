//! Made-up apps and a made-up server for the tests of the update. The programs in the apps are a few lines
//! of C, signed without a certificate.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use flate2::Compression;
use flate2::write::GzEncoder;
use tar::{Builder, EntryType, Header};

pub const ID: &str = "io.github.example.garden";

/// Says beside its app that it started, in which process group, whether the file "socket" was there, how many
/// arguments it got, and whether it works in the folder "/".
/// It ends with the number in the file "ends", if there is one.
const STUB: &str = r#"
#include <libgen.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
int main(int argc, char **argv) {
  char folder[4096], path[4200];
  snprintf(folder, sizeof folder, "%s", argv[0]);
  for (int i = 0; i < 4; i++) {
    char *cut = strrchr(folder, '/');
    if (!cut) return 9;
    *cut = 0;
  }
  snprintf(path, sizeof path, "%s/socket", folder);
  int socket = access(path, F_OK) == 0;
  snprintf(path, sizeof path, "%s/starting", folder);
  FILE *out = fopen(path, "w");
  if (!out) return 8;
  char here[4096];
  int is_root = getcwd(here, sizeof here) && strcmp(here, "/") == 0;
  fprintf(out, "%d %d %d %d %d", getpid(), getpgrp(), socket, argc, is_root);
  fclose(out);
  char done[4200];
  snprintf(done, sizeof done, "%s/started", folder);
  rename(path, done);
  snprintf(path, sizeof path, "%s/ends", folder);
  FILE *in = fopen(path, "r");
  int code = 0;
  if (in) { if (fscanf(in, "%d", &code) != 1) code = 7; fclose(in); return code; }
  sleep(4);
  return 0;
}
"#;

fn run(command: &mut Command) {
    let out = command.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{command:?}: {said}");
}

/// The program, for this kind of Mac or for the other one.
fn stub(arch: &str) -> PathBuf {
    static BUILT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let folder = BUILT.get_or_init(|| {
        let folder = tempfile::tempdir().unwrap();
        let code = folder.path().join("stub.c");
        std::fs::write(&code, STUB).unwrap();
        for arch in ["arm64", "x86_64"] {
            let to = folder.path().join(arch);
            let mut cc = Command::new("/usr/bin/cc");
            run(cc.args(["-arch", arch, "-o"]).arg(to).arg(&code));
        }
        folder
    });
    folder.path().join(arch)
}

/// What a made-up app is like.
#[derive(Clone)]
pub struct Made {
    pub id: &'static str,
    pub version: &'static str,
    pub arch: &'static str,
    pub needs: &'static str,
    pub program: &'static str,
    /// The arguments for its signature, `None` for no whole one.
    pub sign: Option<&'static [&'static str]>,
}

impl Default for Made {
    fn default() -> Self {
        Self {
            id: ID,
            version: "0.5.0",
            arch: "arm64",
            needs: "13.0",
            program: "notedown-app",
            sign: Some(&[]),
        }
    }
}

pub const TICKET: &[u8] = b"a stapled ticket";

impl Made {
    pub fn version(version: &'static str) -> Self {
        Self {
            version,
            ..Self::default()
        }
    }

    /// Makes the app at `app`.
    pub fn at(&self, app: &Path) {
        let programs = app.join("Contents/MacOS");
        std::fs::create_dir_all(&programs).unwrap();
        std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        let info = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{}</string>
<key>CFBundleShortVersionString</key><string>{}</string>
<key>CFBundleExecutable</key><string>{}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSMinimumSystemVersion</key><string>{}</string>
<key>LSUIElement</key><true/>
</dict></plist>"#,
            self.id, self.version, self.program, self.needs
        );
        std::fs::write(app.join("Contents/Info.plist"), info).unwrap();
        std::fs::write(app.join("Contents/Resources/words.txt"), self.version).unwrap();
        for name in ["notedown-app", "notedown"] {
            std::fs::copy(stub(self.arch), programs.join(name)).unwrap();
        }
        if let Some(more) = self.sign {
            for part in [programs.join("notedown"), app.to_owned()] {
                let mut sign = Command::new("/usr/bin/codesign");
                run(sign.args(["--force", "-s", "-"]).args(more).arg(part));
            }
        }
        // As the stapler puts it there, after the signature.
        std::fs::write(app.join("Contents/CodeResources"), TICKET).unwrap();
    }

    /// The app as the file of a release.
    pub fn archive(&self) -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("Notedown.app");
        self.at(&app);
        let mut tar = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        tar.append_dir_all("Notedown.app", &app).unwrap();
        tar.into_inner().unwrap().finish().unwrap()
    }
}

/// An archive of these entries, whatever their paths say.
pub fn archive_of(entries: &[(&str, EntryType, &str)]) -> Vec<u8> {
    let mut tar = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (path, kind, text) in entries {
        let mut header = Header::new_gnu();
        header.set_entry_type(*kind);
        header.set_mode(0o755);
        // `set_path` refuses what these tests need.
        header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
        let is_link = matches!(kind, EntryType::Symlink | EntryType::Link);
        let data = if is_link {
            header.as_mut_bytes()[157..157 + text.len()].copy_from_slice(text.as_bytes());
            ""
        } else {
            text
        };
        header.set_size(data.len() as u64);
        header.set_cksum();
        tar.append(&header, data.as_bytes()).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

/// All files below `folder` with their bytes and rights, to see whether anything changed.
pub fn everything(folder: &Path) -> Vec<(PathBuf, u32, Vec<u8>)> {
    use std::os::unix::fs::PermissionsExt;
    fn walk(folder: &Path, out: &mut Vec<(PathBuf, u32, Vec<u8>)>, root: &Path) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let about = std::fs::symlink_metadata(&path).unwrap();
            let bytes = if about.is_dir() {
                walk(&path, out, root);
                Vec::new()
            } else {
                std::fs::read(&path).unwrap()
            };
            let name = path.strip_prefix(root).unwrap().to_owned();
            out.push((name, about.permissions().mode() & 0o7777, bytes));
        }
    }
    let mut out = Vec::new();
    walk(folder, &mut out, folder);
    out.sort();
    out
}

/// How the server gives the file.
#[derive(Clone, Copy, PartialEq)]
pub enum Gives {
    Whole,
    /// Without saying how long it is.
    NoLength,
    /// Says this length, whatever comes.
    Says(u64),
    /// Half of it, and then nothing more.
    HalfThenWaits,
    /// Half of it, and then the end.
    HalfThenEnds,
    /// In ten pieces, with a tenth of a second between them.
    Slowly,
    /// Another status.
    Status(u16),
}

pub struct Server {
    pub url: String,
    pub calls: Arc<AtomicUsize>,
}

/// Gives `file` to each one that asks, as long as the test runs.
pub fn serve(file: Vec<u8>, gives: Gives) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/Notedown.app.tar.gz",
        listener.local_addr().unwrap().port()
    );
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            count.fetch_add(1, Ordering::SeqCst);
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            let status = match gives {
                Gives::Status(status) => status,
                _ => 200,
            };
            let length = match gives {
                Gives::NoLength => String::new(),
                Gives::Says(length) => format!("content-length: {length}\r\n"),
                _ => format!("content-length: {}\r\n", file.len()),
            };
            let half = matches!(gives, Gives::HalfThenWaits | Gives::HalfThenEnds);
            let part = &file[..if half { file.len() / 2 } else { file.len() }];
            let head = format!("HTTP/1.1 {status} X\r\n{length}connection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            if gives == Gives::Slowly {
                for piece in part.chunks(part.len().div_ceil(10)) {
                    let _ = stream.write_all(piece);
                    std::thread::sleep(Duration::from_millis(100));
                }
            } else {
                let _ = stream.write_all(part);
            }
            let _ = stream.flush();
            if gives == Gives::HalfThenWaits {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(20));
                    drop(stream);
                });
            }
        }
    });
    Server { url, calls }
}

/// Signatures that are no single line of base64, made of a right one.
pub fn odd_signatures(good: &str) -> Vec<String> {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    let (start, end) = good.split_at(76);
    let text = String::from_utf8(STANDARD.decode(good).unwrap()).unwrap();
    vec![
        format!("{good}\n"),
        format!("{good}\r\n"),
        format!("{start}\r\n{end}"),
        format!(" {good}"),
        format!("{good} "),
        format!("\t{good}"),
        // The file of minisign as it is.
        text,
        "no base64!".to_owned(),
        String::new(),
    ]
}
