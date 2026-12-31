//! Where the core tells what happens, and what of it the shell hears.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui::Context;
use notedown_app_core::app::Event;
use notedown_app_core::library::LibraryEvent;
use notedown_app_core::model::ModelEvent;
use notedown_app_model::settings::hand::HandNews;
use notedown_app_model::settings::model_files::event_texts;

use super::inbox::{Inbox, Message};
use crate::fonts;
use crate::worker::Events;

/// A step says how far it is many times a second. A window needs it this often.
const EVERY: Duration = Duration::from_millis(100);

pub struct Told {
    ctx: Context,
    events: Events,
    pub inbox: Inbox,
    /// The download of the OCR model, and the steps of the handwriting.
    model: Pace,
    hand: Pace,
}

impl Told {
    pub fn new(ctx: Context, events: Events, inbox: Inbox) -> Self {
        Self {
            ctx,
            events,
            inbox,
            model: Pace::default(),
            hand: Pace::default(),
        }
    }

    pub fn tell(&self, event: Event) {
        let message = match event {
            Event::Status(status) => Message::Status(status),
            Event::Library(event) => {
                let is_bound = matches!(event, LibraryEvent::Relist { .. });
                self.events.library(event);
                if !is_bound {
                    return;
                }
                Message::Bound
            }
            Event::Notes(changed) => {
                self.events.notes(changed);
                Message::NotesChanged
            }
            Event::PauseChanged => Message::PauseChanged,
            Event::Address(address) => Message::Address(address),
            Event::SetupRecord => Message::ConfigChanged,
            Event::Model(event) => {
                if let ModelEvent::Progress(progress) = &event
                    && !self.model.lets(progress.done >= progress.total)
                {
                    return;
                }
                self.look_up(event_texts(&event));
                Message::Model(Box::new(event))
            }
            Event::Hand(event) => {
                let news = HandNews::from(event);
                if let HandNews::Progress { value, .. } = &news
                    && !self.hand.lets(*value >= 1.0)
                {
                    return;
                }
                self.look_up(news.texts());
                Message::Hand(Box::new(news))
            }
            // The status that follows says it for the pages Server and OCR.
            Event::Process { .. } => return,
            // Of the setup, which is not made yet.
            Event::Job(_) => return,
        };
        self.inbox.send(message);
    }

    /// Before a window draws them.
    fn look_up(&self, texts: Vec<&str>) {
        for text in texts {
            fonts::ensure(&self.ctx, text);
        }
    }
}

/// Lets something through once in [`EVERY`].
#[derive(Default)]
struct Pace(Mutex<Option<Instant>>);

impl Pace {
    /// The last word always gets through.
    fn lets(&self, is_last: bool) -> bool {
        self.lets_at(is_last, Instant::now())
    }

    fn lets_at(&self, is_last: bool, now: Instant) -> bool {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_soon = last.is_some_and(|last| now.duration_since(last) < EVERY);
        if is_soon && !is_last {
            return false;
        }
        *last = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use notedown_app_core::device_address::Addresses;
    use notedown_app_core::hand::{HandEvent, HandJob, HandState};
    use notedown_app_core::library::Binding;
    use notedown_app_core::model::{ModelState, Progress};

    use super::*;

    fn told() -> (Told, Arc<AtomicU32>) {
        let wakes = Arc::new(AtomicU32::new(0));
        let count = wakes.clone();
        let inbox = Inbox::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        (
            Told::new(Context::default(), Events::default(), inbox),
            wakes,
        )
    }

    fn came(told: &Told) -> Vec<Message> {
        told.inbox.take().into()
    }

    #[test]
    fn the_shell_hears_of_another_account() {
        let (told, wakes) = told();
        told.tell(Event::Library(LibraryEvent::Relist {
            leave: true,
            binding: Binding::default(),
        }));
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert!(matches!(came(&told)[..], [Message::Bound]));
        // All else about the library goes to its window and to the jobs.
        told.tell(Event::Library(LibraryEvent::Recycle));
        assert!(told.inbox.take().is_empty());
        let address = Addresses {
            host_name: Some("garden-mac".to_owned()),
            ..Addresses::default()
        };
        told.tell(Event::Address(Box::new(address.clone())));
        assert!(matches!(&came(&told)[..], [Message::Address(a)] if **a == address));
        told.tell(Event::SetupRecord);
        assert!(matches!(came(&told)[..], [Message::ConfigChanged]));
    }

    fn download(done: u64) -> Event {
        Event::Model(ModelEvent::Progress(Progress {
            file: "a.gguf".to_owned(),
            done,
            total: 5_000,
        }))
    }

    fn step(value: f64) -> Event {
        let job = HandJob::Look;
        Event::Hand(HandEvent::Progress { job, value })
    }

    /// A download says it with each piece that it loads.
    #[test]
    fn a_thousand_lines_of_progress_are_a_few_messages() {
        let (told, _) = told();
        let begins = Instant::now();
        for n in 1..=1_000 {
            told.tell(download(n));
            told.tell(step(n as f64 / 5_000.0));
        }
        let most = 2 * (1 + begins.elapsed().as_millis() / EVERY.as_millis()) as usize;
        let came = came(&told);
        assert!((2..=most).contains(&came.len()), "{} of {most}", came.len());
        assert!(matches!(&came[0], Message::Model(_)));
        assert!(matches!(&came[1], Message::Hand(_)));
    }

    #[test]
    fn the_last_progress_and_the_end_always_come() {
        let (told, _) = told();
        told.tell(download(1));
        told.tell(download(5_000));
        told.tell(step(0.5));
        told.tell(step(1.0));
        assert_eq!(came(&told).len(), 4);
        let failed = |text: &str| ModelEvent::Failed {
            text: text.to_owned(),
        };
        told.tell(Event::Model(failed("No.")));
        told.tell(Event::Model(failed("No.")));
        assert_eq!(came(&told).len(), 2);
    }

    #[test]
    fn it_lets_one_through_in_a_tenth_of_a_second() {
        let (pace, begins) = (Pace::default(), Instant::now());
        let at = |ms| begins + Duration::from_millis(ms);
        let lets: Vec<_> = [0, 50, 99, 100, 150, 200]
            .map(|ms| pace.lets_at(false, at(ms)))
            .into();
        assert_eq!(lets, [true, false, false, true, false, true]);
        assert!(pace.lets_at(true, at(201)));
    }

    /// Letters that IBM Plex does not have are looked up before a page draws them.
    #[test]
    fn the_letters_of_an_event_are_there_before_it() {
        let (told, _) = told();
        crate::theme::install(&told.ctx);
        let loaded = |told: &Told| fonts::loaded(&told.ctx).len();
        let before = loaded(&told);
        told.tell(Event::Model(ModelEvent::Ready(ModelState {
            installed: true,
            size_bytes: 1,
            folder: Some("/Users/mia/\u{0531}\u{0532}".to_owned()),
            files: Vec::new(),
            pulling: false,
            progress: None,
            problem: None,
            old_files: false,
            old_bytes: 0,
        })));
        let model = loaded(&told);
        assert!(model > before);
        told.tell(Event::Hand(HandEvent::Failed {
            job: HandJob::Look,
            done: false,
            text: "\u{0e01}\u{0e02}".to_owned(),
        }));
        assert!(loaded(&told) > model);
    }

    /// The step is done, only nobody can read what it says.
    #[test]
    fn an_answer_that_is_not_known_is_an_error_of_a_step_that_is_done() {
        let (told, _) = told();
        told.tell(Event::Hand(HandEvent::Done {
            job: HandJob::Learn,
            status: HandState::for_test(Default::default()),
            learned: None,
        }));
        let Some(Message::Hand(news)) = came(&told).pop() else {
            panic!()
        };
        assert!(matches!(*news, HandNews::Failed { done: true, .. }));
    }
}
