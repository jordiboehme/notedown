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
                std::fs::create_dir_all(folder).map_err(|why| why.to_string())?;
            }
            return write_atomically(&self.file, text(&program));
        }
        match std::fs::remove_file(&self.file) {
            Err(why) if why.kind() != ErrorKind::NotFound => Err(why.to_string()),
            _ => Ok(()),
        }
    }

    /// Writes the file again when it starts another program, because the app was moved. True when it did.
    /// A file with the right program stays as it is.
    pub fn repair(&self) -> Result<bool, String> {
        let Ok(before) = std::fs::read_to_string(&self.file) else {
            return Ok(false);
        };
        let Ok(program) = self.lasting_program() else {
            return Ok(false);
        };
        if before.contains(&entry(&program)) {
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

fn entry(program: &str) -> String {
    format!("<string>{}</string>", escaped(program))
}

fn text(program: &str) -> String {
    let program = entry(program);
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
  <array>{program}</array>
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
