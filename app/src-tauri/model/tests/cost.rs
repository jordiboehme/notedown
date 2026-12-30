//! What the search costs on the thread that draws, with 10,000 notes. Run it in release:
//! `cargo test --release -p notedown-app-model --test cost -- --ignored --nocapture`

mod common;

use std::hint::black_box;
use std::time::{Duration, Instant};

use common::search::*;
use common::window::*;
use common::{NOW, Utc, note};
use notedown_app_core::notes::NotesChanged;
use notedown_app_model::place::At;
use notedown_app_model::search::Scope;

const NOTES: u64 = 10_000;
/// A frame of a fast screen has 8 ms for all it does.
const A_KEY: Duration = Duration::from_millis(2);

/// The middle of some runs, so that one slow run of the machine does not count.
fn middle(mut run: impl FnMut() -> Duration) -> Duration {
    let mut times: Vec<_> = (0..15).map(|_| run()).collect();
    times.sort_unstable();
    times[7]
}

#[test]
#[ignore = "it measures, and only in release"]
fn what_a_search_costs_with_many_notes() {
    let mut w = Window::ready();
    let all = (0..NOTES).map(|n| {
        let title = format!("Meeting {n}");
        note(&title, &format!("NOTE/Note/Work/{title}.note"), NOW - n)
    });
    w.notes = all.collect();
    w.new = w.notes.iter().map(|note| note.key.clone()).collect();
    w.hits = (0..1_000)
        .map(|n| {
            let title = format!("Meeting {n}");
            hit(&title, &format!("NOTE/Note/Work/{title}.note"), "a plan")
        })
        .collect();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    for (at, name) in [(At::New, "New"), (At::All, "All notes")] {
        w.act(|l| l.show(at));
        w.act(|l| l.set_scope(Scope::Here));
        for is_on in [false, true] {
            if is_on {
                search(&mut w, "meeting");
            }
            // As often as a frame asks for it.
            let start = Instant::now();
            for _ in 0..1_000 {
                black_box(w.library.search().is_on);
                black_box(w.library.is_searching());
                black_box(w.library.list());
            }
            let each = start.elapsed() / 1_000;
            println!("{name}, searching {is_on}: search() and list() {each:?}");
            assert!(each < Duration::from_micros(200), "{each:?}");
        }
        for text in ["m", "me", "meeting", "meeting 99"] {
            let key = middle(|| {
                w.act(|l| l.search_for("n"));
                w.library.rows_in_view(NOW, &Utc);
                let start = Instant::now();
                w.act(|l| l.search_for(text));
                black_box(w.library.rows_in_view(NOW, &Utc).len());
                start.elapsed()
            });
            println!("{name}, key {text:?}: {key:?}");
            assert!(key < A_KEY, "{key:?}");
        }
        let answer = middle(|| {
            w.act(|l| l.search_for("n"));
            w.act(|l| l.search_for("meeting"));
            w.act(|l| l.tick(NOW));
            let start = Instant::now();
            // The answer of the core is made here, too.
            w.act(|l| l.tick(NOW + notedown_app_model::search::WAIT_MS));
            start.elapsed()
        });
        println!("{name}, 1,000 hits with their answer: {answer:?}");
        w.act(|l| l.end_search());
    }
}
