//! The model stays plain: no UI, no threads and no clock of its own.

#[test]
fn the_model_names_no_ui_no_thread_and_no_clock() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![folder.join("Cargo.toml")];
    let mut folders = vec![folder.join("src")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let to = if path.is_dir() {
                &mut folders
            } else {
                &mut files
            };
            to.push(path);
        }
    }
    assert!(files.iter().any(|file| file.ends_with("library/view.rs")));
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for word in [
            "egui",
            "eframe",
            "tauri::",
            "objc2",
            "thread::",
            "SystemTime",
            "Instant",
        ] {
            assert!(!text.contains(word), "{word} in {}", file.display());
        }
    }
}
