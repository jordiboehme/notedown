//! Everything of the Notedown menu bar app that is not UI: the children (server and pipeline),
//! the config, the login, the library, the notes, the notifications and more. It knows no UI
//! toolkit; the app crate (`notedown-app`) is the shell around it.

pub mod config;
pub mod hand;
pub mod import_job;
pub mod library;
pub mod links;
pub mod login;
pub mod menu_model;
pub mod model;
pub mod notes;
pub mod notify;
pub mod page_image;
pub mod pause;
pub mod pause_control;
pub mod pidfile;
pub mod place;
pub mod poller;
pub mod probe;
pub mod process;
pub mod processes;
pub mod quit;
pub mod rest;
pub mod review;
pub mod save_markdown;
pub mod search;
pub mod serve_info;
pub mod setup;
pub mod state;
pub mod status;
pub mod supervisor;
#[cfg(any(test, feature = "testing"))]
pub mod test_procs;
pub mod token;
pub mod transfer;
pub mod update;

/// The bundle identifier of the app, as `tauri.conf.json` names it. The app's config, data and
/// Keychain entries are filed under it.
pub fn identifier() -> &'static str {
    "io.github.jordiboehme.notedown"
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// Every `.rs` file below `folder`.
    fn rust_files(folder: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(rust_files(&path));
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
        files
    }

    /// The core may not name a UI toolkit.
    #[test]
    fn the_core_modules_know_no_ui() {
        // In two parts each, so this file does not name them itself.
        let toolkits = [
            concat!("tau", "ri::"),
            concat!("tau", "ri_"),
            concat!("eg", "ui"),
            concat!("ef", "rame"),
        ];
        let files = rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
        assert!(files.iter().any(|f| f.ends_with("src/notify/macos.rs")));
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for (n, line) in text.lines().enumerate() {
                let code = line.trim_start();
                if code.starts_with("//") {
                    continue;
                }
                for toolkit in toolkits {
                    assert!(!code.contains(toolkit), "{file:?}:{}", n + 1);
                }
            }
        }
    }
}
