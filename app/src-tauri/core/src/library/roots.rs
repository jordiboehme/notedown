//! The folders of the device, and what they are called.

use super::cache::name_of;

/// The folders of the device with the names the library gives them. The rest of a path keeps its
/// names.
pub const ROOTS: [(&str, &str); 6] = [
    ("NOTE/Note", "Note"),
    ("DOCUMENT/Document", "Document"),
    ("INBOX", "Inbox"),
    ("EXPORT", "Export"),
    ("SCREENSHOT", "Screenshot"),
    ("NOTE/MyStyle", "MyStyle"),
];

/// The folder of the device that holds `path` or is it: its path, its name, and the rest of `path`
/// without a slash.
pub fn root_of(path: &str) -> Option<(&'static str, &'static str, &str)> {
    ROOTS.iter().find_map(|(root, name)| {
        let rest = path.strip_prefix(root)?;
        let below = rest.strip_prefix('/');
        (rest.is_empty() || below.is_some()).then_some((*root, *name, below.unwrap_or("")))
    })
}

/// The name of the folder `path`, as the window shows it.
pub(super) fn shown_name(path: &str) -> &str {
    match root_of(path) {
        Some((_, name, "")) => name,
        _ => name_of(path),
    }
}
