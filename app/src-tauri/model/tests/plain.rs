//! The model stays plain: no UI, no threads and no clock of its own.

#[test]
fn the_model_names_no_ui_no_thread_and_no_clock() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![folder.join("Cargo.toml")];
    for entry in std::fs::read_dir(folder.join("src")).unwrap() {
        files.push(entry.unwrap().path());
    }
    assert!(files.len() > 4);
    for file in files {
        assert!(file.is_file(), "look into {} too", file.display());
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
