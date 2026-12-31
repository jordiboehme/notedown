use std::os::unix::fs::PermissionsExt;

use super::*;

fn app_in(folder: &Path) -> PathBuf {
    let program = folder.join("Garden.app/Contents/MacOS/notedown-app");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, "").unwrap();
    program
}

fn folder() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let real = folder.path().canonicalize().unwrap();
    (folder, real)
}

#[test]
fn the_app_is_around_its_program_whatever_its_name_is() {
    let (_folder, root) = folder();
    let place = AppPlace::of(&app_in(&root)).unwrap();
    assert_eq!(place.app, root.join("Garden.app"));
    // A link to the app: the app itself is the one to change.
    std::os::unix::fs::symlink(root.join("Garden.app"), root.join("Link.app")).unwrap();
    let through = AppPlace::of(&root.join("Link.app/Contents/MacOS/notedown-app"));
    assert_eq!(through.unwrap().app, root.join("Garden.app"));
}

#[test]
fn a_program_without_an_app_and_one_that_is_gone_have_no_place() {
    let (_folder, root) = folder();
    let bare = root.join("notedown-app");
    std::fs::write(&bare, "").unwrap();
    assert_eq!(AppPlace::of(&bare), Err(NotWritable::NoApp));
    let folder = root.join("Garden/Contents/MacOS");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("notedown-app"), "").unwrap();
    let no_app = AppPlace::of(&folder.join("notedown-app"));
    assert_eq!(no_app, Err(NotWritable::NoApp));
    let gone = AppPlace::of(&root.join("Gone.app/Contents/MacOS/notedown-app"));
    assert_eq!(gone, Err(NotWritable::Moved));
}

#[test]
fn a_copy_that_macos_made_is_no_place() {
    let (_folder, root) = folder();
    let made = root.join("AppTranslocation/9F2C/d");
    assert_eq!(AppPlace::of(&app_in(&made)), Err(NotWritable::Copy));
}

/// The system volume is one, as a disk image is.
#[test]
fn a_volume_that_is_only_for_reading_is_no_place() {
    let program = Path::new("/System/Applications/Calculator.app/Contents/MacOS/Calculator");
    assert_eq!(AppPlace::of(program), Err(NotWritable::ReadOnly));
}

#[test]
fn a_folder_or_an_app_of_somebody_else_is_no_place() {
    let (_folder, root) = folder();
    let program = app_in(&root.join("apps"));
    let app = root.join("apps/Garden.app");
    let parts = [root.join("apps"), app.clone(), app.join("Contents")];
    for closed in &parts {
        let mode = |mode| {
            std::fs::set_permissions(closed, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o555);
        let place = AppPlace::of(&program);
        mode(0o755);
        assert_eq!(place, Err(NotWritable::NoRight), "{closed:?}");
    }
    assert!(AppPlace::of(&program).is_ok());
}

#[test]
fn each_reason_ends_a_sentence() {
    let all = [
        NotWritable::Moved,
        NotWritable::NoApp,
        NotWritable::Copy,
        NotWritable::ReadOnly,
        NotWritable::NoRight,
        NotWritable::Refused,
    ];
    for why in all.map(|why| why.to_string()) {
        assert!(why.len() > 20 && !why.ends_with('.'), "{why}");
        assert!(!why.contains(['\u{2013}', '\u{2014}', '/']), "{why}");
    }
}
