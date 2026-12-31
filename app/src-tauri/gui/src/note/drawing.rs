//! The thread that draws the diagrams of all notes, one after the other. It is there only as long as
//! something is left to draw.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use egui::{Context, ViewportId};

use crate::diagram::{self, Drawn, Look, Stop, Why};
use crate::worker;

type Ended = Result<Drawn, Why>;
/// Where the thread puts what it has made.
type Slot = Mutex<Option<Ended>>;

/// A diagram that is drawn, or waits for it. Without this the work ends.
pub(super) struct Drawing {
    pub source: Arc<str>,
    pub look: Look,
    stop: Stop,
    slot: Arc<Slot>,
}

impl Drop for Drawing {
    fn drop(&mut self) {
        self.stop.now();
    }
}

impl Drawing {
    pub fn start(ctx: &Context, source: Arc<str>, look: Look) -> Self {
        static ALL: Line = Line::new();
        let (drawing, job) = Self::new(ctx, source, look);
        worker::quiet_panics();
        ALL.add(job, draw);
        drawing
    }

    fn new(ctx: &Context, source: Arc<str>, look: Look) -> (Self, Job) {
        let drawing = Self {
            source: Arc::clone(&source),
            look,
            stop: Stop::default(),
            slot: Arc::default(),
        };
        let job = Job {
            ctx: ctx.clone(),
            viewport: ctx.viewport_id(),
            source,
            look,
            stop: drawing.stop.clone(),
            slot: Arc::downgrade(&drawing.slot),
        };
        (drawing, job)
    }

    /// Nobody needs it any more. It still ends, so that [`Self::take`] gives something.
    pub fn stop(&self) {
        self.stop.now();
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.is_stopped()
    }

    /// What was made, once.
    pub fn take(&self) -> Option<Ended> {
        lock(&self.slot).take()
    }

    #[cfg(test)]
    pub fn of_a_test(source: &str, look: Look) -> Self {
        Self::new(&Context::default(), source.into(), look).0
    }

    #[cfg(test)]
    pub fn end(&self, ended: Ended) {
        *lock(&self.slot) = Some(ended);
    }
}

fn lock<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Job {
    ctx: Context,
    viewport: ViewportId,
    source: Arc<str>,
    look: Look,
    stop: Stop,
    slot: Weak<Slot>,
}

impl Job {
    /// Without the note nobody waits for it.
    fn end(&self, ended: Ended) {
        if let Some(slot) = self.slot.upgrade() {
            *lock(&slot) = Some(ended);
            self.ctx.request_repaint_of(self.viewport);
        }
    }
}

fn draw(job: &Job) -> Ended {
    diagram::draw(&job.ctx, &job.source, &job.look, &job.stop)
}

/// What waits for the thread.
struct Line(Mutex<Waiting>);

struct Waiting {
    jobs: Vec<Job>,
    /// Whether the thread is there.
    runs: bool,
}

impl Line {
    const fn new() -> Self {
        Self(Mutex::new(Waiting {
            jobs: Vec::new(),
            runs: false,
        }))
    }

    fn add(&'static self, job: Job, draw: fn(&Job) -> Ended) {
        let mut waiting = lock(&self.0);
        waiting.jobs.push(job);
        if waiting.runs {
            return;
        }
        waiting.runs = worker::spawn("diagram", move || self.work(draw)).is_ok();
        if !waiting.runs {
            for job in waiting.jobs.drain(..) {
                job.end(Err(Why::Late));
            }
        }
    }

    /// The newest first: it is what somebody looks at.
    fn next(&self) -> Option<Job> {
        let mut waiting = lock(&self.0);
        let stopped = waiting.jobs.extract_if(.., |job| job.stop.is_stopped());
        for job in stopped {
            job.end(Err(Why::Late));
        }
        let next = waiting.jobs.pop();
        waiting.runs = next.is_some();
        next
    }

    fn work(&self, draw: fn(&Job) -> Ended) {
        while let Some(job) = self.next() {
            job.end(draw(&job));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;
    use crate::theme::LIGHT;

    const LOOK: Look = Look {
        palette: &LIGHT,
        width: 100.0,
        pixels: 1.0,
        limit: 2_048,
        large: None,
    };

    /// The thread is the only one that knows when a picture is there.
    #[test]
    fn the_window_wakes_for_each_end() {
        static WOKEN: Mutex<Vec<ViewportId>> = Mutex::new(Vec::new());
        let ctx = Context::default();
        ctx.set_request_repaint_callback(|asked| lock(&WOKEN).push(asked.viewport_id));
        let (drawing, job) = Drawing::new(&ctx, "graph TD".into(), LOOK);
        lock(&WOKEN).clear();
        job.end(Err(Why::Late));
        assert_eq!(*lock(&WOKEN), [ViewportId::ROOT]);
        // Nobody waits for this one.
        let (closed, job) = Drawing::new(&ctx, "graph TD".into(), LOOK);
        drop(closed);
        job.end(Err(Why::Late));
        assert_eq!(lock(&WOKEN).len(), 1);
        assert!(drawing.take().is_some());
    }

    fn job(source: &str) -> (Drawing, Job) {
        Drawing::new(&Context::default(), source.into(), LOOK)
    }

    fn wait_for(is_so: impl Fn() -> bool) {
        for _ in 0..2_000 {
            if is_so() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("it takes too long");
    }

    /// Notes that were opened and closed leave nothing, and what is asked for last is next.
    #[test]
    fn one_thread_draws_for_all_notes() {
        static LINE: Line = Line::new();
        static DRAWN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        static AT_ONCE: AtomicUsize = AtomicUsize::new(0);
        static MOST: AtomicUsize = AtomicUsize::new(0);
        static GO: AtomicUsize = AtomicUsize::new(0);
        fn slow(job: &Job) -> Ended {
            let now = AT_ONCE.fetch_add(1, Ordering::SeqCst) + 1;
            MOST.fetch_max(now, Ordering::SeqCst);
            lock(&DRAWN).push(job.source.to_string());
            while GO.load(Ordering::SeqCst) == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
            AT_ONCE.fetch_sub(1, Ordering::SeqCst);
            Err(Why::Refused)
        }
        let mut all = Vec::new();
        let mut add = |name: &str| {
            let (drawing, job) = job(name);
            LINE.add(job, slow);
            all.push(drawing);
        };
        add("first");
        wait_for(|| lock(&DRAWN).len() == 1);
        for name in ["closed 1", "closed 2", "older", "newer"] {
            add(name);
        }
        all.drain(1..3);
        GO.store(1, Ordering::SeqCst);
        wait_for(|| !lock(&LINE.0).runs);
        assert_eq!(*lock(&DRAWN), ["first", "newer", "older"]);
        assert_eq!(MOST.load(Ordering::SeqCst), 1);
        assert!(lock(&LINE.0).jobs.is_empty());
        for drawing in &all {
            assert!(matches!(drawing.take(), Some(Err(Why::Refused))));
        }
        // The thread comes back for the next one.
        let (last, job) = job("last");
        LINE.add(job, slow);
        wait_for(|| last.take().is_some());
    }
}
