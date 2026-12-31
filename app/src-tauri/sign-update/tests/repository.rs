//! What has to be true in the repository around the tool.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn app() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The updater of the released app has its key in tauri.conf.json. As long as both files are
/// there, they are the same, byte for byte: the updater takes no line end at the end of the key.
#[test]
fn the_public_key_is_the_one_of_the_released_app() {
    let key = fs::read_to_string(app().join("updater.pub")).unwrap();
    assert_eq!(key.trim(), key, "app/updater.pub has a line end or a blank");
    // Who has a released app can only update with this key.
    assert!(key.starts_with(
        "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEYwNDE0N0EwNEY5QzM0REEK"
    ));
    if let Ok(conf) = fs::read_to_string(app().join("src-tauri/tauri.conf.json")) {
        assert!(
            conf.contains(&format!("\"pubkey\": \"{key}\"")),
            "app/updater.pub is not the key of tauri.conf.json"
        );
    }
}

/// The names of the crates that a build of `root` has in it. What only the tests of a crate need is
/// not there. Cargo.lock does not tell the two apart, so cargo has to say it.
fn tree(root: &str) -> HashSet<String> {
    let mut cargo = Command::new(env!("CARGO"));
    cargo.current_dir(app().join("src-tauri")).args([
        "tree",
        "--locked",
        "--offline",
        "--edges=normal,build",
        "--target=aarch64-apple-darwin",
        "--prefix=none",
        "--format={p}",
        "--package",
        root,
    ]);
    let out = cargo.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "no tree of {root}: {said}");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split(' ').next())
        .map(str::to_owned)
        .collect()
}

/// The notices of the app name the crates in its tree. The tool and what only it needs are not
/// in the app, so they must not be in there. The core of the app has `minisign` for its tests.
#[test]
fn the_tool_is_not_in_the_app() {
    let tool = tree("notedown-sign-update");
    for name in ["minisign", "minisign-verify", "scrypt", "rpassword"] {
        assert!(
            tool.contains(name),
            "{name} is not in the tree of the tool, so this test looks at the wrong names"
        );
    }
    for app in ["notedown-app", "notedown-gui"] {
        let tree = tree(app);
        assert!(
            tree.len() > 100 && tree.contains("notedown-app-core"),
            "the tree of {app} has only {} crates",
            tree.len()
        );
        for name in ["notedown-sign-update", "minisign", "scrypt", "rpassword"] {
            assert!(!tree.contains(name), "{name} is in the tree of {app}");
        }
    }
}
