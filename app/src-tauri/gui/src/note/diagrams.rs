//! The pictures of the diagrams of the open note: which ones there are, and the thread that draws them.
//!
//! One is drawn at a time, and only what is in view or near it. The place of a diagram keeps its height
//! until its picture is there, and one that cannot be drawn is not tried again. All of it goes with the
//! note.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use egui::{Context, TextureHandle, TextureOptions, Vec2, ViewportId};
use notedown_app_model::diagram::can_be_drawn;

use crate::diagram::{self, Drawn, Look, Stop};
use crate::{metrics, worker};

/// What stands in the place of a diagram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum State {
    /// Nothing yet.
    Waits,
    /// A picture with this size.
    Drawn(Vec2),
    /// Its source.
    Fails,
}

/// A picture that was made for a look.
struct Shown {
    look: Look,
    texture: TextureHandle,
}

struct One {
    state: State,
    /// What VoiceOver says of it.
    words: String,
    /// Not when it is far out of view.
    shown: Option<Shown>,
    /// The room that it has. The same diagram can stand in two places, then it is the smaller one.
    room: f32,
}

/// Where a thread puts its picture.
type Slot = Mutex<Option<Option<Drawn>>>;

struct Drawing {
    source: Arc<str>,
    look: Look,
    stop: Stop,
    slot: Arc<Slot>,
}

impl Drop for Drawing {
    fn drop(&mut self) {
        self.stop.now();
    }
}

/// See the module.
#[derive(Default)]
pub(super) struct Diagrams {
    /// By their source.
    known: HashMap<Arc<str>, One>,
    drawing: Option<Drawing>,
}

/// How far a diagram is from the view, for [`Diagrams::draw`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Far {
    InView,
    /// Its picture is made.
    Beside,
    /// Its picture is kept.
    Near,
}

impl Diagrams {
    /// Before the text is laid out anew: a diagram that [`Self::add`] does not name then is gone.
    pub fn begin(&mut self) {
        for one in self.known.values_mut() {
            one.room = f32::INFINITY;
        }
    }

    /// A diagram of the text that is laid out.
    pub fn add(&mut self, source: &str, room: f32) -> State {
        if let Some(one) = self.known.get_mut(source) {
            one.room = one.room.min(room);
            return one.state;
        }
        let state = if can_be_drawn(source) {
            State::Waits
        } else {
            State::Fails
        };
        let one = One {
            state,
            words: String::new(),
            shown: None,
            room,
        };
        self.known.insert(source.into(), one);
        state
    }

    pub fn end(&mut self) {
        self.known.retain(|_, one| one.room.is_finite());
    }

    pub fn state(&self, source: &str) -> State {
        self.known.get(source).map_or(State::Waits, |one| one.state)
    }

    pub fn texture(&self, source: &str) -> Option<&TextureHandle> {
        let shown = self.known.get(source)?.shown.as_ref();
        shown.map(|shown| &shown.texture)
    }

    /// The words in its boxes.
    pub fn words(&self, source: &str) -> &str {
        self.known.get(source).map_or("", |one| &one.words)
    }

    pub fn is_drawing(&self) -> bool {
        self.drawing.is_some()
    }

    /// Takes what the thread has made. Gives the source when something else stands in its place now.
    pub fn take(&mut self, ctx: &Context) -> Option<Arc<str>> {
        let drawing = self.drawing.as_ref()?;
        let drawn = drawing
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        let drawing = self.drawing.take()?;
        let source = drawing.source.clone();
        // It can be gone, or stopped because it went out of view.
        let one = self.known.get_mut(&source)?;
        let state = match drawn {
            Some(drawn) => {
                let options = TextureOptions::LINEAR;
                one.words = drawn.words;
                one.shown = Some(Shown {
                    look: drawing.look,
                    texture: ctx.load_texture("diagram", drawn.image, options),
                });
                State::Drawn(drawn.size)
            }
            None if drawing.stop.is_stopped() => return None,
            None => {
                one.shown = None;
                State::Fails
            }
        };
        let is_other = std::mem::replace(&mut one.state, state) != state;
        is_other.then_some(source)
    }

    /// Lets the pictures go that are not among `near`, and draws the next one of the others.
    pub fn draw(&mut self, ctx: &Context, near: &[(&str, Far)], look: Look) {
        let is_near = |source: &str, most: Far| {
            let mut all = near.iter();
            all.any(|(one, far)| *one == source && *far <= most)
        };
        for (source, one) in &mut self.known {
            if one.shown.is_some() && !is_near(source, Far::Near) {
                one.shown = None;
            }
        }
        if let Some(drawing) = &self.drawing {
            // The thread says when it has ended, and then the next one begins.
            if !is_near(&drawing.source, Far::Beside) {
                drawing.stop.now();
            }
            return;
        }
        let next = near.iter().filter(|(source, far)| {
            let look = self.look(source, look);
            *far <= Far::Beside && look.is_some()
        });
        let Some((source, _)) = next.min_by_key(|(_, far)| *far) else {
            return;
        };
        if let Some(look) = self.look(source, look) {
            self.start(ctx, (*source).into(), look);
        }
    }

    /// The look that a diagram has to be drawn with, when it has to be.
    fn look(&self, source: &str, look: Look) -> Option<Look> {
        let one = self.known.get(source)?;
        // Not each point of a side that is made wider gives a new picture.
        let steps = (one.room / metrics::DIAGRAM_STEP).floor();
        let look = Look {
            width: (steps * metrics::DIAGRAM_STEP).max(metrics::DIAGRAM_STEP),
            ..look
        };
        let is_there = one.shown.as_ref().is_some_and(|shown| shown.look == look);
        (one.state != State::Fails && !is_there).then_some(look)
    }

    fn start(&mut self, ctx: &Context, source: Arc<str>, look: Look) {
        let drawing = Drawing {
            source: source.clone(),
            look,
            stop: Stop::default(),
            slot: Arc::default(),
        };
        let (stop, slot) = (drawing.stop.clone(), Arc::downgrade(&drawing.slot));
        let (it, viewport) = (ctx.clone(), ctx.viewport_id());
        let work = move || draw(&it, viewport, &source, &look, &stop, &slot);
        worker::quiet_panics();
        if worker::spawn("diagram", work).is_err() {
            // As if it had ended without a picture.
            *drawing.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(None);
            ctx.request_repaint();
        }
        self.drawing = Some(drawing);
    }
}

/// The work of the thread. Another note can still have one, which was told to stop.
fn draw(
    ctx: &Context,
    viewport: ViewportId,
    source: &str,
    look: &Look,
    stop: &Stop,
    slot: &Weak<Slot>,
) {
    static ONE: Mutex<()> = Mutex::new(());
    let drawn = {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        if stop.is_stopped() {
            None
        } else {
            diagram::draw(ctx, source, look, stop)
        }
    };
    // Without the note nobody waits for it.
    if let Some(slot) = slot.upgrade() {
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(drawn);
        ctx.request_repaint_of(viewport);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT};

    const SOURCE: &str = "graph TD\nA --> B";
    const LOOK: Look = Look {
        palette: &LIGHT,
        width: 0.0,
        pixels: 2.0,
        limit: 2_048,
    };

    /// One that a thread draws, which the test is.
    fn drawing(diagrams: &mut Diagrams) -> (Stop, Arc<Slot>) {
        diagrams.add(SOURCE, 456.0);
        let (stop, slot) = (Stop::default(), Arc::default());
        diagrams.drawing = Some(Drawing {
            source: SOURCE.into(),
            look: LOOK,
            stop: stop.clone(),
            slot: Arc::clone(&slot),
        });
        (stop, slot)
    }

    #[test]
    fn the_work_ends_with_the_note_and_out_of_view() {
        let mut diagrams = Diagrams::default();
        let (stop, _slot) = drawing(&mut diagrams);
        assert!(!stop.is_stopped());
        drop(diagrams);
        assert!(stop.is_stopped());

        let (ctx, mut diagrams) = (Context::default(), Diagrams::default());
        let (stop, slot) = drawing(&mut diagrams);
        diagrams.draw(&ctx, &[(SOURCE, Far::Beside)], LOOK);
        assert!(!stop.is_stopped());
        diagrams.draw(&ctx, &[(SOURCE, Far::Near)], LOOK);
        assert!(stop.is_stopped());
        // It was only stopped, so it is drawn when it comes back.
        *slot.lock().unwrap() = Some(None);
        assert_eq!(diagrams.take(&ctx), None);
        assert!(!diagrams.is_drawing());
        assert_eq!(diagrams.state(SOURCE), State::Waits);
        assert!(diagrams.look(SOURCE, LOOK).is_some());
    }

    #[test]
    fn one_that_failed_is_not_drawn_again() {
        let (ctx, mut diagrams) = (Context::default(), Diagrams::default());
        let (_, slot) = drawing(&mut diagrams);
        assert_eq!(diagrams.take(&ctx), None);
        *slot.lock().unwrap() = Some(None);
        assert_eq!(diagrams.take(&ctx).as_deref(), Some(SOURCE));
        assert_eq!(diagrams.state(SOURCE), State::Fails);
        let dark = Look {
            palette: &DARK,
            ..LOOK
        };
        assert_eq!(diagrams.look(SOURCE, dark), None);
    }

    #[test]
    fn what_the_text_does_not_have_any_more_is_gone() {
        let mut diagrams = Diagrams::default();
        diagrams.add(SOURCE, 456.0);
        diagrams.add("graph TD\nold", 456.0);
        diagrams.begin();
        diagrams.add(SOURCE, 456.0);
        diagrams.end();
        assert_eq!(diagrams.known.len(), 1);
    }

    /// A side that is dragged does not give a picture for each point.
    #[test]
    fn the_width_goes_in_steps() {
        let width = |rooms: &[f32]| {
            let mut diagrams = Diagrams::default();
            for room in rooms {
                diagrams.add(SOURCE, *room);
            }
            diagrams.look(SOURCE, LOOK).unwrap().width
        };
        assert_eq!(width(&[456.0]), 456.0);
        assert_eq!(width(&[455.0]), 444.0);
        assert_eq!(width(&[445.0]), 444.0);
        // The side with the text of a usual window loses almost nothing.
        assert_eq!(width(&[292.0]), 288.0);
        // The narrower place of two counts, and there is always some room.
        assert_eq!(width(&[456.0, 300.0, 440.0]), 300.0);
        assert_eq!(width(&[9.0]), 12.0);
    }
}
