//! The open note: its text, the files of its pages and their pictures.

use std::ops::RangeInclusive;
use std::sync::Arc;

use notedown_app_model::command::Command;
use notedown_app_model::library::Library;
use notedown_app_model::page_images::{Look, Sight, Size};
use notedown_app_model::place::Change;
use notedown_gui::worker::{OPENS, PAGES};

use super::{Call, Rig, SECRET, facts};

const PLAN: &str = "INBOX/Plan.note";
const LIST: &str = "INBOX/List.note";

/// A white page with a black corner.
pub fn png(size: [u32; 2]) -> Arc<[u8]> {
    let mut data = vec![255; (size[0] * size[1]) as usize];
    data[0] = 0;
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size[0], size[1]);
    encoder.set_color(png::ColorType::Grayscale);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    bytes.into()
}

pub fn sight(pages: RangeInclusive<usize>) -> Option<Sight> {
    Some(Sight {
        pages,
        size: Size::Wide(3),
        limit: 16_384,
    })
}

impl Rig {
    fn open(&mut self, path: &str) {
        self.act(|library| library.open_note(path, None));
    }

    fn see(&mut self, pages: RangeInclusive<usize>) {
        self.act(|library| library.pages_in_view(sight(pages), facts::NOW));
    }

    /// The next call, and it is this one.
    fn asks(&self, name: &str) -> Call {
        let call = self.call();
        assert_eq!(call.name, name);
        call
    }

    /// The next calls end pages, one after the other.
    fn drops(&self, count: usize) {
        for _ in 0..count {
            let call = self.call();
            assert!(call.name.starts_with("drop "), "{}", call.name);
            call.go();
        }
    }

    /// The next calls, by their names.
    fn all(&self, count: usize) -> Vec<Call> {
        let mut calls: Vec<_> = (0..count).map(|_| self.call()).collect();
        calls.sort_by(|a, b| a.name.cmp(&b.name));
        calls
    }

    /// With an open note of 40 pages.
    fn with_note() -> Self {
        let mut rig = Self::ready();
        rig.open(PLAN);
        rig.asks(&format!("open {PLAN} stored {PLAN}")).go();
        rig.until(is_open);
        rig
    }
}

fn is_open(library: &Library) -> bool {
    library.note().is_some_and(|note| note.count() == 40)
}

fn names(calls: &[Call]) -> Vec<&str> {
    calls.iter().map(|call| call.name.as_str()).collect()
}

#[test]
fn a_note_opens_with_its_pages() {
    let mut rig = Rig::with_note();
    rig.see(0..=0);
    let pages = rig.all(3);
    let wanted = [0, 1, 2].map(|page| format!("page {page} of {PLAN}"));
    assert_eq!(names(&pages), wanted);
    pages.into_iter().for_each(Call::go);
    let mut taken = Vec::new();
    while taken.len() < 2 {
        rig.step();
        rig.see(0..=0);
        taken.extend(rig.library.take_picture());
        rig.see(0..=0);
    }
    for (page, _, picture) in &taken {
        assert!(*page < 2);
        assert_eq!((picture.original, picture.size), ([6, 8], [3, 4]));
        // Ready for the graphics card, so the thread that draws copies nothing.
        assert!(picture.pixels.is::<egui::ColorImage>());
    }
    let note = rig.library.note().unwrap();
    assert!(matches!(note.images().look(0), Look::Shown(_)));
}

/// The core ends what was opened before a close, so nothing may start before it that comes after it.
#[test]
fn a_note_is_closed_before_it_opens_again() {
    let mut rig = Rig::with_note();
    rig.see(0..=0);
    let _pages = rig.all(3);
    rig.open(PLAN);
    let close = rig.asks(&format!("close {PLAN}"));
    assert!(rig.calls.try_recv().is_err());
    close.go();
    rig.asks(&format!("open {PLAN} stored {PLAN}")).go();
    rig.until(is_open);
}

/// A server that is silent holds the calls of the notes of before.
#[test]
fn the_next_note_does_not_wait_for_the_one_before() {
    let mut rig = Rig::ready();
    rig.open(PLAN);
    let _silent = rig.asks(&format!("open {PLAN} stored {PLAN}"));
    let mut path = PLAN;
    for _ in 1..OPENS {
        rig.act(|library| library.open_note(LIST, None));
        rig.asks(&format!("close {path}")).go();
        path = LIST;
        let open = rig.asks(&format!("open {LIST} stored {LIST}"));
        rig.keep.push(open);
    }
    // No thread is free. Of those that wait only the last one is still wanted.
    for path in [PLAN, LIST, PLAN] {
        rig.open(path);
        rig.call().go();
    }
    rig.keep.pop().unwrap().go();
    rig.asks(&format!("open {PLAN} stored {PLAN}")).go();
    rig.until(is_open);
    assert!(rig.calls.try_recv().is_err());
}

/// Pages that were scrolled past are not asked for at all, and what is seen now goes first.
#[test]
fn a_page_that_waits_for_a_thread_can_be_dropped() {
    let mut rig = Rig::with_note();
    rig.see(0..=1);
    let mut held = rig.all(PAGES);
    rig.see(10..=11);
    // The four that run are ended in the core.
    rig.drops(PAGES);
    // These wait: 9 to 13. The ones in view go first.
    let mut seen = Vec::new();
    for call in held.drain(..) {
        call.go();
        let next = rig.call();
        seen.push(next.name.clone());
        rig.keep.push(next);
    }
    let page = |page: usize| format!("page {page} of {PLAN}");
    assert_eq!(seen[..2], [page(10), page(11)]);
    let last = if seen.contains(&page(9)) { 13 } else { 9 };
    rig.see(30..=30);
    rig.drops(5);
    rig.keep.pop().unwrap().go();
    let next = rig.call();
    assert_ne!(next.name, page(last));
    assert_eq!(next.name, page(30));
}

/// The next note must not wait for the pages of the one before.
#[test]
fn the_pages_that_wait_go_with_their_note() {
    let mut rig = Rig::with_note();
    rig.see(0..=1);
    let mut held = rig.all(PAGES);
    // One more page, and no thread is free for it.
    rig.see(2..=2);
    rig.act(|library| library.close_note());
    rig.asks(&format!("close {PLAN}")).go();
    // Only the page that did not run yet has its answer now.
    let answers = rig.frames.answers(&rig.worker);
    assert_eq!(format!("{answers:?}"), "[Answer(Page)]");
    held.pop().unwrap().go();
    rig.open(LIST);
    rig.asks(&format!("open {LIST} stored {LIST}")).go();
    assert!(rig.calls.try_recv().is_err());
    rig.keep.extend(held);
}

/// The core counts a review for each path, so the pages at the new one need their end too.
#[test]
fn a_renamed_note_ends_its_pages_at_both_paths() {
    let mut rig = Rig::with_note();
    rig.act(|library| {
        library.follow(&Change {
            from: PLAN.to_owned(),
            to: Some(LIST.to_owned()),
        })
    });
    let notes = rig.asks("notes");
    rig.keep.push(notes);
    rig.see(0..=0);
    // It is said before a thread asks for a page.
    let renamed = rig.asks(&format!("renamed {PLAN} to {LIST}"));
    assert!(rig.calls.try_recv().is_err());
    renamed.go();
    let pages = rig.all(3);
    assert_eq!(names(&pages)[0], format!("page 0 of {LIST}"));
    rig.act(|library| library.close_note());
    let mut closed = [0, 1].map(|_| {
        let call = rig.call();
        let name = call.name.clone();
        call.go();
        name
    });
    closed.sort();
    assert_eq!(closed, [LIST, PLAN].map(|path| format!("close {path}")));
}

#[test]
fn a_page_that_is_no_picture_and_calls_that_end_say_so() {
    let mut rig = Rig::with_note();
    *rig.core.png.lock().unwrap() = b"<html>".as_slice().into();
    rig.see(0..=0);
    let mut pages = rig.all(3);
    pages.remove(1).panic();
    pages.into_iter().for_each(Call::go);
    let failed = |library: &Library, page: usize| {
        let note = library.note().unwrap();
        matches!(
            note.images().look(page),
            Look::Failed("The page could not be shown.")
        )
    };
    while !(failed(&rig.library, 0) && failed(&rig.library, 1)) {
        rig.step();
        rig.see(0..=0);
    }
    // And the note itself.
    rig.open(LIST);
    loop {
        let call = rig.call();
        if call.name.starts_with("open") {
            call.panic();
            break;
        }
        call.go();
    }
    rig.until(|library| library.note().is_some_and(|note| note.error().is_some()));
    let error = rig.library.note().unwrap().error().unwrap().to_owned();
    assert_eq!(error, "Notedown could not read this note.");
    assert!(!error.contains(SECRET));
}

/// The commands that the window gives when it closes are the last ones.
#[test]
fn a_window_that_closes_ends_the_calls_of_its_note() {
    let mut rig = Rig::with_note();
    rig.see(0..=0);
    let _pages = rig.all(3);
    let Rig {
        library,
        worker,
        calls,
        ..
    } = rig;
    let (_, commands) = library.close();
    assert!(
        commands
            .iter()
            .any(|one| matches!(one, Command::CloseNote { .. }))
    );
    worker.run(commands);
    drop(worker);
    let close = calls.recv_timeout(super::GUARD).unwrap();
    assert_eq!(close.name, format!("close {PLAN}"));
    close.go();
}
