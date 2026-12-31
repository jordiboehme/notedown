//! What has to be true in the repository around the tool.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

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

/// `name` or `name version` of every crate in Cargo.lock, with what it depends on.
fn lock() -> HashMap<String, Vec<String>> {
    let text = fs::read_to_string(app().join("src-tauri/Cargo.lock")).unwrap();
    let mut crates = HashMap::new();
    for block in text.split("[[package]]").skip(1) {
        let field = |name: &str| {
            let line = block
                .lines()
                .find_map(|l| l.strip_prefix(&format!("{name} = \"")))
                .unwrap();
            line.trim_end_matches('"').to_owned()
        };
        let needs: Vec<String> = block
            .lines()
            .filter_map(|l| l.strip_prefix(" \"")?.strip_suffix("\","))
            .map(str::to_owned)
            .collect();
        crates.insert(
            format!("{} {}", field("name"), field("version")),
            needs.clone(),
        );
        crates.insert(field("name"), needs);
    }
    crates
}

fn tree(lock: &HashMap<String, Vec<String>>, root: &str) -> HashSet<String> {
    let (mut seen, mut next) = (HashSet::new(), vec![root.to_owned()]);
    while let Some(name) = next.pop() {
        let needs = lock
            .get(&name)
            .unwrap_or_else(|| panic!("{name} is not in Cargo.lock"));
        if seen.insert(name) {
            next.extend(needs.iter().cloned());
        }
    }
    seen.iter()
        .map(|name| name.split(' ').next().unwrap().to_owned())
        .collect()
}

/// The notices of the app name the crates in its tree. The tool and what only it needs are not
/// in the app, so they must not be in there.
#[test]
fn the_tool_is_not_in_the_app() {
    let lock = lock();
    let tool = tree(&lock, "notedown-sign-update");
    for name in ["minisign", "minisign-verify", "scrypt", "rpassword"] {
        assert!(
            tool.contains(name),
            "{name} is not in the tree of the tool, so this test looks at the wrong names"
        );
    }
    for app in ["notedown-app", "notedown-gui"] {
        let tree = tree(&lock, app);
        assert!(
            tree.len() > 100,
            "the tree of {app} has only {} crates",
            tree.len()
        );
        for name in ["notedown-sign-update", "minisign", "scrypt", "rpassword"] {
            assert!(!tree.contains(name), "{name} is in the tree of {app}");
        }
    }
}
