//! The turns of the shell: what came goes into the state, and what follows from it goes to macOS.
//!
//! macOS can call back while it does something, and it can call while a frame is drawn. The order in which
//! that happens is all that is here, so that a made-up macOS can test it.

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::inbox::Inbox;
use super::state::{Effect, State, World, lock};

/// What a turn needs of macOS.
pub trait Macos {
    fn world(&self) -> World;
    /// Does it now. The state is free meanwhile, and whatever comes back goes into the inbox.
    fn does(&self, effect: Effect);
    /// Calls [`Turns::turn`] after what runs now.
    fn turn_soon(&self);
    /// Calls [`Turns::rings`] with `at` at that time.
    fn ring_at(&self, at: Instant);
}

pub struct Turns {
    state: Arc<Mutex<State>>,
    inbox: Inbox,
    is_busy: Cell<bool>,
    /// The time for which a timer is ordered.
    rings_at: Cell<Option<Instant>>,
}

impl Turns {
    pub fn new(state: Arc<Mutex<State>>, inbox: Inbox) -> Self {
        Self {
            state,
            inbox,
            is_busy: Cell::default(),
            rings_at: Cell::default(),
        }
    }

    /// Reads what came, and does what follows from it, until nothing does any more.
    pub fn turn(&self, macos: &impl Macos) {
        // Something that is done here called back. The turn that runs reads it.
        if self.is_busy.replace(true) {
            return;
        }
        let wake = self.run(macos);
        self.is_busy.set(false);
        if let Some(at) = wake {
            self.order(at, macos);
        }
    }

    /// Gives when the next turn has to be, when nothing comes before.
    fn run(&self, macos: &impl Macos) -> Option<Instant> {
        loop {
            let messages = self.inbox.take();
            let is_last = messages.is_empty();
            let world = macos.world();
            let mut effects = Vec::new();
            let wake = {
                // A frame is being drawn.
                let Some(mut state) = lock(&self.state) else {
                    self.inbox.put_back(messages);
                    macos.turn_soon();
                    return None;
                };
                for message in messages {
                    state.handle(message, &world, &mut effects);
                }
                state.tick(&world, &mut effects);
                state.next_wake(&world).map(|after| world.now + after)
            };
            if is_last && effects.is_empty() {
                return wake;
            }
            for effect in effects {
                macos.does(effect);
            }
        }
    }

    fn order(&self, at: Instant, macos: &impl Macos) {
        if self.rings_at.get().is_none_or(|other| other > at) {
            self.rings_at.set(Some(at));
            macos.ring_at(at);
        }
    }

    /// The timer for `at` rang.
    pub fn rings(&self, at: Instant, macos: &impl Macos) {
        // Another one was ordered since, for a time before this one.
        if self.rings_at.get() == Some(at) {
            self.rings_at.set(None);
            self.turn(macos);
        }
    }
}

#[cfg(test)]
mod tests;
