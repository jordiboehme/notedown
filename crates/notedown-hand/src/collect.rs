//! The written lines of an account: the text of its pages with the strokes that wrote it.

use std::collections::HashSet;

use gargot_learn::{Area, Line, Stroke, line_id, pair};
use notedown_note::{Notebook, RecordKind, StrokeRecord, StrokeStatus, VersionPolicy};
use notedown_pipeline::model::{NoteState, PageOcrState, PageState};
use notedown_pipeline::page::{page_index, stroke_entries};
use notedown_pipeline::region::block_rect;
use notedown_pipeline::source::{NoteBytes, ServerData};
use notedown_pipeline::store::TextStore;

use crate::{Error, text_lines};

/// The labels of blocks that hold written lines.
const LABELS: [&str; 3] = ["Text", "List-Group", "Section-Header"];

/// The colours of the marker and white (docs/note-format.md 9.3).
const NOT_PEN: [u32; 6] = [1, 157, 158, 201, 202, 254];

/// The most characters of a line. A longer text is most often several lines in one.
const MAX_CHARS: usize = 130;

/// What [`collect`] found.
#[derive(Debug, Default)]
pub struct Collected {
    /// By note path, page, block and line. Each ink is in it once.
    pub lines: Vec<Line>,
    /// The pages that are up to date: read to the end, from just the strokes they have now.
    /// Also those that give no line, for example ink without a block. Pages in `landscape`
    /// and pages with neither ink nor text are not in it.
    pub pages: usize,
    /// The pages with ink that are up to date but landscape. They give no lines: the points
    /// of their strokes are in the frame of the portrait page, the boxes of their blocks in
    /// that of the landscape page. There is no sample yet to check how the two fit.
    pub landscape: usize,
    /// The pages with ink that wait for OCR, because they were never read or their strokes
    /// changed since, and the pages with a text that cannot be used: the strokes changed or
    /// cannot be read, the page is not in the note file, or its OCR failed or was cut off.
    pub waiting: usize,
    /// The notes without a readable file: a missing file, a broken note, or one that the server
    /// cannot read. A note without pages in the store is not opened
    /// and does not count: it has no text to pair.
    pub unreadable: usize,
}

/// The written lines of account `slug`. `progress` gets the notes done and all notes, after
/// each note. A note file that is missing or broken does not stop the others. A corrupt file of
/// the text store is an error, and so is a server that does not answer, refuses the token or has
/// no folder: it stops at the first note, as each other one would fail too.
pub fn collect(
    source: &dyn ServerData,
    store: &TextStore,
    slug: &str,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<Collected, Error> {
    let mut notes = store.notes()?;
    notes.sort_by(|a, b| a.path.cmp(&b.path));
    let mut found = Collected::default();
    for (i, note) in notes.iter().enumerate() {
        if !note.deleted && !note.unscoped && !note.pages.is_empty() {
            match open(source, slug, &note.path)? {
                Some(nb) => add_note(&nb, note, &mut found),
                None => found.unreadable += 1,
            }
        }
        progress(i + 1, notes.len());
    }
    let mut seen = HashSet::new();
    found.lines.retain(|line| seen.insert(line.id.clone()));
    Ok(found)
}

/// `None` for a file that is missing or broken.
fn open(source: &dyn ServerData, slug: &str, path: &str) -> Result<Option<Notebook>, Error> {
    use notedown_pipeline::Error as Failed;
    match source.note(slug, path) {
        Ok(NoteBytes::Found(bytes)) => {
            Ok(Notebook::from_bytes(bytes, VersionPolicy::AllowUnknown).ok())
        }
        Err(
            e @ (Failed::NoAnswer(_)
            | Failed::TokenRefused(_)
            | Failed::NotConnected(_)
            | Failed::NoFolder(_)),
        ) => Err(e.into()),
        _ => Ok(None),
    }
}

fn add_note(nb: &Notebook, note: &NoteState, found: &mut Collected) {
    let mut pages: Vec<_> = note
        .pages
        .iter()
        .map(|page| (page_index(nb, &page.page_id), page))
        .collect();
    pages.sort_by_key(|(index, _)| *index);
    for (index, page) in pages {
        // A page that is gone or broken has no ink to pair.
        let ink = index.and_then(|i| Some((i, nb.strokes(i).ok()?)));
        let has_ink = ink
            .as_ref()
            .is_some_and(|(_, records)| records.iter().any(StrokeRecord::is_live_ink));
        if !has_ink && page.blocks.is_empty() {
            continue;
        }
        match ink {
            Some((i, records)) if is_current(page, &records, i) => {
                if has_ink && nb.pages[i].landscape {
                    found.landscape += 1;
                    continue;
                }
                found.pages += 1;
                add_page(nb, i, &records, note, page, &mut found.lines);
            }
            // Without a text it only waits when it will be read.
            _ if page.blocks.is_empty()
                && matches!(page.state, PageOcrState::Failed | PageOcrState::Truncated) => {}
            _ => found.waiting += 1,
        }
    }
}

/// Whether the stored text of a page was read to the end from just these strokes.
fn is_current(page: &PageState, records: &[StrokeRecord], index: usize) -> bool {
    page.state == PageOcrState::Done
        && stroke_entries(records, index).is_ok_and(|list| list == page.stroke_list)
}

fn add_page(
    nb: &Notebook,
    index: usize,
    records: &[StrokeRecord],
    note: &NoteState,
    page: &PageState,
    lines: &mut Vec<Line>,
) {
    let strokes = written(records);
    let size = &nb.pages[index];
    for block in &page.blocks {
        if !LABELS.contains(&block.label.as_str()) {
            continue;
        }
        let rect = block_rect(block.bbox, size.width, size.height, size.landscape);
        let area = Area {
            x0: rect.x0.into(),
            y0: rect.y0.into(),
            x1: rect.x1.into(),
            y1: rect.y1.into(),
        };
        for pair in pair(text_lines(&block.text), area, &strokes) {
            if pair.text.chars().count() <= MAX_CHARS {
                lines.push(Line {
                    id: line_id(&pair.strokes),
                    text: pair.text,
                    strokes: pair.strokes,
                    note: note.title.clone(),
                    page: index + 1,
                });
            }
        }
    }
}

/// The strokes that a pen wrote and that are still there. The tool is not checked.
fn written(records: &[StrokeRecord]) -> Vec<Stroke> {
    records
        .iter()
        .filter(|r| {
            r.status == StrokeStatus::Live
                && r.kind() == RecordKind::Ink
                && !NOT_PEN.contains(&r.color)
        })
        .map(|r| {
            r.points_px
                .iter()
                .map(|&(x, y)| [f64::from(x), f64::from(y)])
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_live_ink_of_a_pen_is_written() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/notes/test1.note");
        let nb = Notebook::open(&path, VersionPolicy::AllowUnknown).unwrap();
        let records = nb.strokes(0).unwrap();
        let pen = records.iter().find(|r| r.is_live_ink()).unwrap();
        let kept = |change: &dyn Fn(&mut StrokeRecord)| {
            let mut record = pen.clone();
            change(&mut record);
            written(&[record]).len()
        };
        assert_eq!(kept(&|_| {}), 1);
        // The grays of a pen, and another tool.
        for color in [0, 48, 80] {
            assert_eq!(kept(&|r| r.color = color), 1, "{color}");
        }
        assert_eq!(kept(&|r| r.tool = 11), 1);
        for color in [1, 157, 158, 201, 202, 254, 255] {
            assert_eq!(kept(&|r| r.color = color), 0, "{color}");
        }
        assert_eq!(kept(&|r| r.status = StrokeStatus::Erased), 0);
        assert_eq!(kept(&|r| r.kind_name = "straightLine".into()), 0);
    }
}
