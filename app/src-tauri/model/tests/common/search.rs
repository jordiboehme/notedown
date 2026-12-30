//! What the tests of the search have in common.

use notedown_app_core::library::{Found, LibraryError};
use notedown_app_core::search::ContentHit;
use notedown_app_model::command::{Command, FindAsk, TextAsk};
use notedown_app_model::rows::RowId;
use notedown_app_model::search::{Line, NamesRead, TextRead, WAIT_MS};

use super::window::Window;
use super::{NOW, file};

pub fn hit(title: &str, path: &str, line: &str) -> ContentHit {
    ContentHit {
        key: format!("key of {title}"),
        path: path.to_owned(),
        title: title.to_owned(),
        page: 2,
        page_id: "P2".to_owned(),
        block_id: "B7".to_owned(),
        context: line.to_owned(),
    }
}

/// In the folder NOTE/Note/Work, with one name and two notes to find.
pub fn window() -> Window {
    let mut w = Window::ready();
    w.hits = vec![
        hit("b", "INBOX/b.note", "the plan for today"),
        hit("List", "NOTE/Note/List.note", "a plan"),
    ];
    w.show("NOTE/Note/Work");
    w.asked();
    w
}

pub fn type_text(w: &mut Window, text: &str) {
    w.act(|l| l.search_for(text));
}

/// Two frames: the first one starts the wait and the second one ends it.
pub fn wait(w: &mut Window) {
    w.act(|l| l.tick(NOW));
    w.act(|l| l.tick(NOW + WAIT_MS));
}

pub fn search(w: &mut Window, text: &str) {
    type_text(w, text);
    wait(w);
}

/// The rows and the lines between them, from top to bottom.
pub fn shown(w: &Window) -> Vec<String> {
    let rows = w.library.rows();
    let mut all: Vec<(f32, String)> = (0..rows.len())
        .map(|row| {
            let kind = match rows.id(row).unwrap() {
                RowId::Name(_) => "name",
                RowId::Text(_) => "text",
                other => panic!("{other:?}"),
            };
            (
                rows.offset(row),
                format!("{kind} {}", rows.path(row).unwrap()),
            )
        })
        .collect();
    all.extend(rows.lines().iter().map(|(top, line)| {
        let text = match line {
            Line::Heading(text) | Line::Text(text) => (*text).to_owned(),
            Line::Error(text) => format!("! {text}"),
        };
        (*top, text)
    }));
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|(_, text)| text).collect()
}

/// Why the names or the text could not be searched. The first one of them.
pub fn error(w: &Window) -> Option<String> {
    errors(w).into_iter().next()
}

pub fn errors(w: &Window) -> Vec<String> {
    assert_eq!(w.library.list().error, None, "it stands in its part");
    let lines = w.library.rows().lines().iter();
    lines
        .filter_map(|(_, line)| match line {
            Line::Error(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

pub fn is_busy(w: &Window) -> bool {
    w.library.search().is_busy
}

/// The asks of the run that was started last.
pub fn held(w: &mut Window) -> (Option<FindAsk>, Option<TextAsk>) {
    let (mut names, mut text) = (None, None);
    for command in std::mem::take(&mut w.held) {
        match command {
            Command::FindNames(ask) => names = Some(ask),
            Command::FindText(ask) => text = Some(ask),
            _ => {}
        }
    }
    (names, text)
}

pub fn names(paths: &[&str]) -> Result<NamesRead, LibraryError> {
    Ok(NamesRead::new(Found {
        entries: paths.iter().map(|path| file(path)).collect(),
        more: false,
    }))
}

pub fn texts(hits: &[ContentHit]) -> Result<TextRead, String> {
    Ok(TextRead::new(hits.to_vec(), "plan"))
}
