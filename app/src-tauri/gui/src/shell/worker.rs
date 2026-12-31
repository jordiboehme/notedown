//! The calls of the shell that can block, each on a thread of its own.

use std::sync::Arc;

use super::engine::Engine;
use super::inbox::{Inbox, Message};
use crate::worker::{attempt, quiet_panics, spawn};

#[derive(Clone)]
pub struct Worker {
    engine: Arc<dyn Engine>,
    inbox: Inbox,
}

impl Worker {
    pub fn new(engine: Arc<dyn Engine>, inbox: Inbox) -> Self {
        quiet_panics();
        Self { engine, inbox }
    }

    /// Runs `call` and sends what it gives. `lost` comes when it panics, or when the system has no thread:
    /// whoever waits for an answer gets one.
    pub fn run(
        &self,
        lost: impl FnOnce() -> Message + Send + 'static,
        call: impl FnOnce(&dyn Engine) -> Message + Send + 'static,
    ) {
        self.run_or_not(lost, |engine| Some(call(engine)));
    }

    /// As [`run`](Self::run) for a call that has nothing to say when all is well.
    pub fn run_or_not(
        &self,
        lost: impl FnOnce() -> Message + Send + 'static,
        call: impl FnOnce(&dyn Engine) -> Option<Message> + Send + 'static,
    ) {
        // Shared, because a thread that does not start gives nothing back.
        let lost = Arc::new(std::sync::Mutex::new(Some(lost)));
        let (engine, inbox, own) = (self.engine.clone(), self.inbox.clone(), lost.clone());
        let failed = move |inbox: &Inbox| {
            let lost = own.lock().ok().and_then(|mut lost| lost.take());
            if let Some(lost) = lost {
                inbox.send(lost());
            }
        };
        let on_panic = failed.clone();
        let started = spawn("shell", move || match attempt(|| call(&*engine)) {
            Some(Some(message)) => inbox.send(message),
            Some(None) => {}
            None => on_panic(&inbox),
        });
        if started.is_err() {
            failed(&self.inbox);
        }
    }

    /// Runs `call`, and nobody waits for its end.
    pub fn go(&self, call: impl FnOnce(&dyn Engine) + Send + 'static) {
        let engine = self.engine.clone();
        // Without a thread there is nothing to be done and nobody to tell.
        let _ = spawn("shell", move || {
            attempt(|| call(&*engine));
        });
    }
}
