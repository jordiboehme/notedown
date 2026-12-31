//! What a state of the handwriting costs in memory, from the output of the program to the lines
//! that a page keeps.
//!
//! An allocator of our own counts what is there. All is in one test at a time, because the
//! allocator is there for the whole program. The lines are made up.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use notedown_app_core::config::AppConfig;
use notedown_app_core::hand::{HandEvent, HandInfo, HandJob, HandJobs, Sink};
use notedown_app_core::process::SpawnFn;

static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

struct Count;

fn more(size: usize) {
    let now = NOW.fetch_add(size, Ordering::SeqCst) + size;
    MOST.fetch_max(now, Ordering::SeqCst);
}

// SAFETY: all work is done by the allocator of the system. `realloc` is the one of the trait: the
// old and the new piece are there together, which is the most that it can cost.
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        more(layout.size());
        // SAFETY: the caller keeps the rules of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), Ordering::SeqCst);
        // SAFETY: as the caller says.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static COUNT: Count = Count;

/// One at a time: the numbers are of the whole program.
static ONE: Mutex<()> = Mutex::new(());

/// What `read` gives, the bytes that it keeps and the most that were there meanwhile.
fn cost<T>(read: impl FnOnce() -> T) -> (T, usize, usize) {
    let before = NOW.load(Ordering::SeqCst);
    MOST.store(before, Ordering::SeqCst);
    let got = read();
    let kept = NOW.load(Ordering::SeqCst).saturating_sub(before);
    (got, kept, MOST.load(Ordering::SeqCst) - before)
}

/// The answer of `notedown hand status`, and its size.
fn write_status(file: &Path, lines: usize, points: usize) -> usize {
    let mut out = String::from(
        r#"{"base":true,"model":true,"before":false,"learning":false,"stored":true,"problem":null,
        "look":{"good":64,"leftOut":3,"waiting":0,"unreadable":0,"landscape":0,"rare":"JQ","ask":["#,
    );
    for n in 0..lines {
        let comma = if n == 0 { "" } else { "," };
        let _ = write!(
            out,
            r#"{comma}{{"id":"{n:032x}","text":"A line that nobody wrote, number {n}","#
        );
        let _ = write!(out, r#""note":"NOTE/Note/Plan {}.note","page":1,"#, n / 20);
        out.push_str(r#""strokes":[["#);
        for point in 0..points {
            let comma = if point == 0 { "" } else { "," };
            let _ = write!(out, "{comma}[{}.25,{}.5]", point + 100, n % 90 + 10);
        }
        out.push_str("]]}");
    }
    out.push_str("]}}");
    std::fs::write(file, &out).unwrap();
    out.len()
}

/// The jobs of a program that prints `file` as the state, and whose steps do nothing.
fn jobs(file: PathBuf, sink: Sink) -> HandJobs {
    let spawn: SpawnFn = Arc::new(move |args: &[String]| match args[1].as_str() {
        "status" => {
            let mut cat = Command::new("/bin/cat");
            cat.arg(&file);
            cat
        }
        _ => Command::new("/usr/bin/true"),
    });
    let config = || AppConfig {
        account: Some("anna".to_owned()),
        ..AppConfig::default()
    };
    HandJobs::new(spawn, Duration::from_secs(2), Arc::new(config), sink)
}

struct Costs {
    json: usize,
    /// Of a state that a page asked for: what it keeps, and the most meanwhile.
    read: (usize, usize),
    /// Of the state at the end of a step.
    end: (usize, usize),
}

fn costs(lines: usize, points: usize) -> Costs {
    let _one = ONE.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("status.json");
    let json = write_status(&file, lines, points);
    let (to, ended) = mpsc::channel();
    // As the app does it: the event is sent on as a copy.
    let to = Mutex::new(to);
    let sink: Sink = Arc::new(move |event| {
        let _ = to.lock().unwrap().send(event.clone());
    });
    let jobs = jobs(file, sink);

    let is_whole = |info: &HandInfo| {
        let look = info.look.as_ref().unwrap();
        assert_eq!(look.ask.len(), lines);
        assert_eq!(look.ask[0].strokes[0].0.len(), points);
    };
    let (info, kept, most) = cost(|| jobs.status().unwrap().info(None).unwrap());
    is_whole(&info);
    drop(info);
    let (info, end_kept, end_most) = cost(|| {
        jobs.start(HandJob::Look).unwrap();
        match ended.recv_timeout(Duration::from_secs(100)).unwrap() {
            HandEvent::Done { status, .. } => status.info(None).unwrap(),
            event => panic!("{event:?}"),
        }
    });
    is_whole(&info);
    Costs {
        json,
        read: (kept, most),
        end: (end_kept, end_most),
    }
}

/// The most is below three times the output, and what is kept does not grow with the ink.
#[test]
fn a_state_with_many_lines_is_small() {
    let costs = costs(1_000, 480);
    for (kept, most) in [costs.read, costs.end] {
        assert!(kept < 700_000, "{kept} bytes are kept");
        assert!(most < 3 * costs.json, "{most} for {}", costs.json);
    }
}

/// The numbers for a report: `cargo test --release --test hand_memory -- --ignored --nocapture`.
#[test]
#[ignore = "only measures"]
fn how_much_memory_a_state_needs() {
    println!("lines points json | read: kept most | end: kept most (MB)");
    for (lines, points) in [
        (200, 480),
        (2_000, 480),
        (10_000, 480),
        (200, 2_400),
        (2_000, 2_400),
        (10_000, 2_400),
    ] {
        let costs = costs(lines, points);
        let mb = |bytes: usize| bytes as f64 / 1e6;
        println!(
            "{lines:6} {points:6} {:6.1} | {:6.2} {:6.1} | {:6.2} {:6.1}",
            mb(costs.json),
            mb(costs.read.0),
            mb(costs.read.1),
            mb(costs.end.0),
            mb(costs.end.1),
        );
    }
}
