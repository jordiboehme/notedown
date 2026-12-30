//! What the paths of the library are called. A path is a wire path, as the core has it:
//! "NOTE/Note/Work/Plan.note".

use crate::text::{NAME, one_line};

/// The folder of the notes. Where only notes show, its name says nothing.
const HOME: &str = "Note";

/// The folders of the device with the names the library gives them. The rest of a path keeps its
/// names.
pub const ROOTS: [(&str, &str); 6] = [
    ("NOTE/Note", HOME),
    ("DOCUMENT/Document", "Document"),
    ("INBOX", "Inbox"),
    ("EXPORT", "Export"),
    ("SCREENSHOT", "Screenshot"),
    ("NOTE/MyStyle", "MyStyle"),
];

/// Between the parts of a path.
const BETWEEN: &str = " / ";

/// The folder of the device that holds `path` or is it, and the rest of the path without a slash.
fn root_of(path: &str) -> Option<(&'static str, &'static str, &str)> {
    ROOTS.iter().find_map(|(root, name)| {
        let rest = path.strip_prefix(root)?;
        let below = rest.strip_prefix('/');
        (rest.is_empty() || below.is_some()).then_some((*root, *name, below.unwrap_or("")))
    })
}

/// One step of a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// In one line.
    pub label: String,
    /// The folder that a click shows. `None` for what is only text.
    pub path: Option<String>,
}

/// The most steps of a path that are shown. No folder is so deep, but each step holds its whole path,
/// and paths come from outside.
const STEPS: usize = 100;

/// The steps down to the folder `path`. A folder of the device is one step, also "NOTE/Note". Of a
/// path that is too deep only the end is there.
pub fn parts(path: &str) -> Vec<Part> {
    let (start, name, rest) = match root_of(path) {
        Some((root, name, rest)) => (root.len(), Some((root, name)), rest),
        None => (0, None, path),
    };
    let first = name.map(|(root, name)| Part {
        label: name.to_owned(),
        path: Some(root.to_owned()),
    });
    let mut parts = Vec::new();
    let mut end = path.len();
    for name in rest.rsplit('/') {
        if !name.is_empty() {
            parts.push(Part {
                label: one_line(name, NAME),
                path: Some(path[..end].to_owned()),
            });
        }
        if parts.len() == STEPS {
            break;
        }
        // The slash before the name.
        end = end.saturating_sub(name.len() + 1).max(start);
    }
    parts.extend(first);
    parts.reverse();
    parts
}

/// The labels of `parts` in one line: "Note / Work".
pub fn joined(parts: &[Part]) -> String {
    join(parts.iter().map(|part| part.label.as_str()))
}

fn join<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
    one_line(&names.join(BETWEEN), NAME)
}

/// The folder of the file at `path` in words: "Note / Work". Empty without one.
pub fn folder_label(path: &str) -> String {
    let folder = parent_of(path).unwrap_or("");
    match root_of(folder) {
        Some((_, name, rest)) => join(std::iter::once(name).chain(rest.split('/'))),
        None => join(folder.split('/')),
    }
}

/// As [`folder_label`], without the folder of all notes in front: "Work".
pub fn short_folder_label(path: &str) -> String {
    match parent_of(path).and_then(root_of) {
        Some((_, HOME, rest)) => join(rest.split('/')),
        _ => folder_label(path),
    }
}

/// The folder that holds `path`. `None` for a path of one name.
pub fn parent_of(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(folder, _)| folder)
}

/// The last name of a path.
pub fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether `path` is `folder` or below it.
pub fn is_in(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `path` after `from` became `to`. `None` when it is neither `from` nor below it.
pub fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    is_in(path, from).then(|| format!("{to}{}", &path[from.len()..]))
}

const NOTE_ENDING: &str = ".note";

/// `name` without its ending when it is a note. The ending counts in any case.
fn stem(name: &str) -> Option<&str> {
    let at = name.len().checked_sub(NOTE_ENDING.len())?;
    let ending = name.get(at..)?;
    ending
        .eq_ignore_ascii_case(NOTE_ENDING)
        .then(|| &name[..at])
}

/// Whether the file with this name or path is a note.
pub fn is_note(name: &str) -> bool {
    stem(name).is_some()
}

/// The name of a note as a title, in one line and without its ending.
pub fn note_title(name: &str) -> String {
    let name = name_of(name);
    one_line(stem(name).unwrap_or(name), NAME)
}

/// Whether files and new folders may go into the folder `path`: one of the device or below it,
/// without a hidden one on the way.
pub fn takes_files(path: &str) -> bool {
    root_of(path).is_some_and(|(_, _, rest)| {
        rest.is_empty()
            || rest
                .split('/')
                .all(|name| !name.is_empty() && !name.starts_with('.'))
    })
}

/// Whether `path` is one of the six folders of the device.
pub fn is_root(path: &str) -> bool {
    ROOTS.iter().any(|(root, _)| *root == path)
}

/// Whether `path` is a folder that the tree can show: one of the device or below it.
pub fn is_in_tree(path: &str) -> bool {
    root_of(path)
        .is_some_and(|(_, _, rest)| rest.is_empty() || rest.split('/').all(|n| !n.is_empty()))
}
