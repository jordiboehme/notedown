//! A password and what is made of it are overwritten before their memory is given back.
//!
//! An allocator of our own looks at every piece of memory that is given back, on every thread. All
//! is in one test, because the allocator is there for the whole program.

use std::alloc::{GlobalAlloc, Layout, System};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use notedown_app_core::login::{Password, password_hash};
use notedown_app_core::process::{SpawnFn, run_with_password, spawn_program};
use notedown_app_core::setup::create_account;

const PASSWORD: &str = "z9Q#müde Katze im Garten";
/// The start of the password, and the start of its MD5 as text.
const TRACES: [&[u8]; 2] = [b"z9Q#m", b"cc89bdf0"];

static WATCHING: AtomicBool = AtomicBool::new(false);
static FOUND: AtomicUsize = AtomicUsize::new(0);

struct Watch;

// SAFETY: all work is done by the allocator of the system.
unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller keeps the rules of `alloc`. Zeroed, so that reading it later is fine.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if WATCHING.load(Ordering::SeqCst) {
            // SAFETY: the memory is still ours, and it was zeroed when it was given out.
            let memory = unsafe { std::slice::from_raw_parts(at, layout.size()) };
            let holds = |trace: &[u8]| memory.windows(trace.len()).any(|part| part == trace);
            if TRACES.iter().any(|trace| holds(trace)) {
                FOUND.fetch_add(1, Ordering::SeqCst);
            }
        }
        // SAFETY: as the caller says.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static WATCH: Watch = Watch;

/// How many pieces of memory with a trace of the password `f` gives back.
fn left_behind(f: impl FnOnce()) -> usize {
    FOUND.store(0, Ordering::SeqCst);
    WATCHING.store(true, Ordering::SeqCst);
    f();
    WATCHING.store(false, Ordering::SeqCst);
    FOUND.load(Ordering::SeqCst)
}

#[test]
fn a_password_leaves_nothing_in_memory() {
    // The watch works.
    assert_eq!(left_behind(|| drop(PASSWORD.to_owned())), 1);

    let password = Password::new(PASSWORD);
    assert_eq!(left_behind(|| drop(password)), 0, "the password");

    let password = Password::new(PASSWORD);
    let hash = left_behind(|| drop(password_hash(&password, "code")));
    assert_eq!(hash, 0, "the hash for the login");

    let spawn = spawn_program(PathBuf::from("/usr/bin/true"));
    let line = left_behind(|| {
        let output = run_with_password(&spawn, &[], &password, Duration::from_secs(60));
        assert!(output.is_ok_and(|output| output.status.success()));
    });
    assert_eq!(line, 0, "the line for the sidecar");

    // A sidecar that writes the password into its error.
    let program = "read p; echo \"error: bad password $p\" >&2; exit 1";
    let spawn: SpawnFn = Arc::new(move |_| {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", program]);
        shell
    });
    let folder = tempfile::tempdir().unwrap();
    let error = left_behind(|| {
        let mail = "mia@example.org";
        let answer = create_account(&spawn, folder.path(), "mia", mail, &password);
        assert_eq!(answer.unwrap_err(), "The command failed.");
    });
    // The standard library reads the error into a buffer that grows and leaves two old ones.
    assert!(error <= 2, "the error of the sidecar: {error}");
}
