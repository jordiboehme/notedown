//! Start at login: a file that tells macOS to start the app.
//!
//! The file is the one of 0.3.1, byte for byte, because an old and a new app can meet on a Mac, and the
//! Homebrew cask names it. On means that the file is there. Nobody calls `launchctl`: macOS reads the
//! folder at the next login.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use notedown_app_core::save_markdown::write_atomically;

/// The name of the file and of the entry in it.
const NAME: &str = "Notedown";

/// The file, and the program that it starts.
#[derive(Clone, Debug)]
pub struct AtLogin {
    file: PathBuf,
    program: PathBuf,
}

impl AtLogin {
    /// `agents` is the folder that macOS reads at the login, and `program` the app's own program.
    pub fn new(agents: &Path, program: PathBuf) -> Self {
        Self {
            file: agents.join(format!("{NAME}.plist")),
            program,
        }
    }

    pub fn is_on(&self) -> bool {
        self.file.exists()
    }

    /// It can block. The error is for the user.
    pub fn set(&self, on: bool) -> Result<(), String> {
        if on {
            let program = self.lasting_program()?;
            if let Some(folder) = self.file.parent() {
                std::fs::create_dir_all(folder).map_err(refused)?;
            }
            return write_atomically(&self.file, text(&program)).map_err(refused);
        }
        match std::fs::remove_file(&self.file) {
            Err(why) if why.kind() != ErrorKind::NotFound => Err(refused(why)),
            _ => Ok(()),
        }
    }

    /// Writes the file again when the program in it is gone, because the app was moved. True when it did.
    /// One that names another copy of the app stays: the user chose that copy.
    pub fn repair(&self) -> Result<bool, String> {
        let Ok(before) = std::fs::read_to_string(&self.file) else {
            return Ok(false);
        };
        // Not when macOS cannot say it, for example without the right to look there.
        let is_gone = |program: String| matches!(Path::new(&program).try_exists(), Ok(false));
        if !program_in(&before).is_some_and(is_gone) || self.lasting_program().is_err() {
            return Ok(false);
        }
        self.set(true).map(|()| true)
    }

    /// The whole path of the program, when it is still there at the next login.
    fn lasting_program(&self) -> Result<String, String> {
        const NOT_HERE: &str = "Move Notedown to the Applications folder first.";
        let program = self.program.canonicalize().map_err(|_| NOT_HERE)?;
        let program = program.to_str().ok_or(NOT_HERE)?;
        let is_away = program.starts_with("/Volumes/") || program.contains("/AppTranslocation/");
        if is_away || !program.contains(".app/Contents/MacOS/") {
            return Err(NOT_HERE.to_owned());
        }
        Ok(program.to_owned())
    }
}

/// What the user reads. The error of the system is for the log.
fn refused(why: impl std::fmt::Display) -> String {
    eprintln!("notedown: the file for the start at login was not changed: {why}");
    "macOS did not let Notedown change the start at login.".to_owned()
}

/// The program that the file starts.
fn program_in(text: &str) -> Option<String> {
    let (_, rest) = text.split_once("<key>ProgramArguments</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    let (program, _) = rest.split_once("</string>")?;
    let plain = program
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    Some(plain)
}

fn text(program: &str) -> String {
    let program = escaped(program);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
  <dict>
  <key>Label</key>
  <string>{NAME}</string>
  <key>AssociatedBundleIdentifiers</key>
  <array></array>
  <key>ProgramArguments</key>
  <array><string>{program}</string></array>
  <key>RunAtLoad</key>
  <true/>
  </dict>
</plist>"#
    )
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
