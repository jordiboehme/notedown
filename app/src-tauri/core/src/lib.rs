//! Everything of the Notedown menu bar app that is not UI: the children (server and pipeline),
//! the config, the login, the library, the notes, the notifications and more. It knows no UI
//! toolkit; the app crate (`notedown-app`) is the shell around it.

pub mod actions;
pub mod app;
pub mod config;
pub mod device_address;
pub mod hand;
pub mod import_job;
pub mod info;
pub mod library;
pub mod links;
pub mod login;
pub mod menu_model;
pub mod model;
pub mod name_order;
pub mod notes;
pub mod notify;
pub mod page_image;
pub mod pause;
pub mod pause_control;
mod pidfile;
pub mod place;
pub mod poller;
mod probe;
pub mod process;
pub mod processes;
pub mod quit;
pub mod rest;
pub mod review;
pub mod save_markdown;
pub mod search;
mod serve_info;
pub mod setup;
pub mod starts;
pub mod state;
pub mod status;
pub mod supervisor;
#[cfg(any(test, feature = "testing"))]
pub mod test_procs;
pub mod token;
mod transfer;
pub mod update;
mod wake;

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

    /// The UI toolkits among the dependencies that `manifest` (a `Cargo.toml`) names, in any of
    /// its tables, also under another name (`package = "..."`).
    fn ui_dependencies(manifest: &str) -> Vec<String> {
        fn walk(table: &toml::Table, found: &mut Vec<String>) {
            for (key, value) in table {
                let Some(inner) = value.as_table() else {
                    continue;
                };
                if !key.ends_with("dependencies") {
                    walk(inner, found);
                    continue;
                }
                for (name, dependency) in inner {
                    let package = dependency
                        .get("package")
                        .and_then(toml::Value::as_str)
                        .unwrap_or(name);
                    let toolkit = package.starts_with(concat!("tau", "ri"))
                        || package.starts_with(concat!("eg", "ui"))
                        || package == concat!("ef", "rame");
                    if toolkit {
                        found.push(package.to_owned());
                    }
                }
            }
        }
        let mut found = Vec::new();
        walk(&manifest.parse().unwrap(), &mut found);
        found
    }

    /// The core may not depend on a UI toolkit either.
    #[test]
    fn the_core_depends_on_no_ui() {
        let manifest = include_str!("../Cargo.toml");
        assert!(manifest.contains("[dependencies]"));
        assert_eq!(ui_dependencies(manifest), Vec::<String>::new());
        // The check sees each of them, in every table.
        let (plain, renamed, targeted) = (
            concat!("tau", "ri-plugin-x"),
            concat!("eg", "ui_extras"),
            concat!("ef", "rame"),
        );
        let bad = format!(
            "[dependencies]\n{plain} = \"=1.0.0\"\nserde = \"=1.0.0\"\n\
             [dev-dependencies]\nother = {{ package = \"{renamed}\", version = \"=1.0.0\" }}\n\
             [target.'cfg(unix)'.build-dependencies]\n{targeted} = \"=1.0.0\"\n"
        );
        let mut found = ui_dependencies(&bad);
        found.sort();
        let mut want = [plain, renamed, targeted];
        want.sort_unstable();
        assert_eq!(found, want);
    }
}
