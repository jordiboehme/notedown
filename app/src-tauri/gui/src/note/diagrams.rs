//! The pictures of the diagrams of the open note: which ones there are, and when they are drawn.
//!
//! One is drawn at a time, and only what is in view or near it. The place of a diagram keeps its height
//! until its picture is there. When it gets another room, its picture is stretched until the room has
//! rested. One that cannot be drawn is not tried again, but one that only came too late is, and so is one
//! that was too large for its room. All of it goes with the note.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use egui::{Context, TextureHandle, TextureOptions, Vec2};
use notedown_app_model::diagram::can_be_drawn;

use super::drawing::Drawing;
use crate::diagram::{Fit, Look, Why};
use crate::metrics;

/// How long a room stays the same before a picture is made for it, in seconds.
pub(super) const RESTS: f64 = 0.2;
/// How long one that came too late is left alone, in seconds.
const LEFT_ALONE: f64 = 30.0;

const NAME: &str = "Diagram";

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

/// A picture that is there.
pub(super) struct Picture {
    pub texture: TextureHandle,
    pub fit: Fit,
    pub words: String,
    /// The room that it was laid out for.
    pub room: f32,
}

/// The last time that it was not drawn.
struct Failed {
    why: Why,
    look: Look,
    at: f64,
    /// Whether it was out of view since then.
    was_away: bool,
}

struct One {
    state: State,
    /// The words in its boxes.
    words: String,
    /// How large it is in another room. `None` without a picture.
    fit: Option<Fit>,
    /// Not when it is far out of view.
    shown: Option<Shown>,
    failed: Option<Failed>,
    /// The room that it has. The same diagram can stand in two places, then it is the smaller one.
    room: f32,
    /// The room of the text before, and since when it has this one.
    old_room: f32,
    since: f64,
}

/// See the module.
#[derive(Default)]
pub(super) struct Diagrams {
    /// By their source.
    known: HashMap<Arc<str>, One>,
    drawing: Option<Drawing>,
    /// Whether one waits until its room has rested.
    rests: bool,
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

/// What to do for a diagram now.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    Nothing,
    /// In this many seconds.
    Later(f64),
    Draw(Look),
}

impl One {
    /// `look` is without the room.
    fn next(&self, look: Look, far: Far, now: f64) -> Next {
        let width = self.room.max(metrics::DIAGRAM_MIN);
        let look = Look { width, ..look };
        let is_needed = match &self.failed {
            Some(failed) => match failed.why {
                Why::Refused => false,
                Why::Late => {
                    let is_back = failed.was_away && far == Far::InView;
                    is_back && now - failed.at >= LEFT_ALONE
                }
                Why::TooLarge => {
                    let of = |look: &Look| (look.width, look.pixels, look.limit);
                    of(&failed.look) != of(&look)
                }
            },
            None => self.shown.as_ref().is_none_or(|shown| shown.look != look),
        };
        let left = self.since + RESTS - now;
        // Nobody has to wait for the first picture.
        let is_first = self.failed.is_none() && self.shown.is_none();
        match (is_needed, left > 0.0 && !is_first) {
            (false, _) => Next::Nothing,
            (true, true) => Next::Later(left),
            (true, false) => Next::Draw(look),
        }
    }
}

impl Diagrams {
    /// Before the text is laid out anew: a diagram that [`Self::add`] does not name then is gone.
    pub fn begin(&mut self) {
        for one in self.known.values_mut() {
            one.old_room = one.room;
            one.room = f32::INFINITY;
        }
    }

    /// A diagram of the text that is laid out.
    pub fn add(&mut self, source: &str, room: f32) {
        if let Some(one) = self.known.get_mut(source) {
            one.room = one.room.min(room);
            return;
        }
        let state = if can_be_drawn(source) {
            State::Waits
        } else {
            State::Fails
        };
        let failed = (state == State::Fails).then_some(Failed {
            why: Why::Refused,
            look: NO_LOOK,
            at: 0.0,
            was_away: false,
        });
        let one = One {
            state,
            words: String::new(),
            fit: None,
            shown: None,
            failed,
            room,
            old_room: room,
            since: 0.0,
        };
        self.known.insert(source.into(), one);
    }

    /// Now each has its room, and [`Self::state`] is the one for it.
    pub fn end(&mut self, now: f64) {
        self.known.retain(|_, one| one.room.is_finite());
        for one in self.known.values_mut() {
            if one.room == one.old_room {
                continue;
            }
            one.since = now;
            if let Some(fit) = one.fit {
                one.state = State::Drawn(fit.size(one.room));
            }
        }
    }

    pub fn state(&self, source: &str) -> State {
        self.known.get(source).map_or(State::Waits, |one| one.state)
    }

    /// What the large view begins with.
    pub fn picture(&self, source: &str) -> Option<Picture> {
        let one = self.known.get(source)?;
        let (shown, fit) = one.shown.as_ref().zip(one.fit)?;
        Some(Picture {
            texture: shown.texture.clone(),
            fit,
            words: self.said(source),
            room: shown.look.width,
        })
    }

    /// What VoiceOver says of it.
    pub fn said(&self, source: &str) -> String {
        match self.known.get(source).map_or("", |one| &one.words) {
            "" => NAME.to_owned(),
            words => format!("{NAME}: {words}"),
        }
    }

    pub fn texture(&self, source: &str) -> Option<&TextureHandle> {
        let shown = self.known.get(source)?.shown.as_ref();
        shown.map(|shown| &shown.texture)
    }

    /// Whether one is drawn, or will be without anything that the user does.
    pub fn is_drawing(&self) -> bool {
        self.drawing.is_some() || self.rests
    }

    /// Takes what the thread has made. Gives the source when something else stands in its place now.
    pub fn take(&mut self, ctx: &Context, now: f64) -> Option<Arc<str>> {
        let ended = self.drawing.as_ref()?.take()?;
        let drawing = self.drawing.take()?;
        // It can be gone, or stopped because it went out of view.
        let one = self.known.get_mut(&drawing.source)?;
        let state = match ended {
            Ok(drawn) => {
                let options = TextureOptions::LINEAR;
                one.words = drawn.words;
                one.fit = Some(drawn.fit);
                one.failed = None;
                one.shown = Some(Shown {
                    look: drawing.look,
                    texture: ctx.load_texture("diagram", drawn.image, options),
                });
                // The room can be another one since it began.
                State::Drawn(if drawing.look.width == one.room {
                    drawn.size
                } else {
                    drawn.fit.size(one.room)
                })
            }
            Err(_) if drawing.is_stopped() => return None,
            Err(why) => {
                (one.shown, one.fit) = (None, None);
                one.failed = Some(Failed {
                    why,
                    look: drawing.look,
                    at: now,
                    was_away: false,
                });
                State::Fails
            }
        };
        let is_other = std::mem::replace(&mut one.state, state) != state;
        is_other.then(|| Arc::clone(&drawing.source))
    }

    /// Lets the pictures go that are not among `near`, and draws the next one of the others.
    pub fn draw(&mut self, ctx: &Context, near: &[(&str, Far)], look: Look, now: f64) {
        let far = |source: &str| {
            let all = near.iter().filter(|(one, _)| *one == source);
            all.map(|(_, far)| *far).min()
        };
        for (source, one) in &mut self.known {
            let far = far(source);
            if far.is_none() {
                one.shown = None;
            }
            if let Some(failed) = &mut one.failed {
                failed.was_away |= far != Some(Far::InView);
            }
        }
        self.rests = false;
        if let Some(drawing) = &self.drawing {
            // The thread says when it has ended, and then the next one begins.
            if far(&drawing.source).is_none_or(|far| far > Far::Beside) {
                drawing.stop();
            }
            return;
        }
        let mut next: Option<(Far, &str, Look)> = None;
        let mut later = f64::INFINITY;
        for (source, far) in near.iter().filter(|(_, far)| *far <= Far::Beside) {
            let Some(one) = self.known.get(*source) else {
                continue;
            };
            match one.next(look, *far, now) {
                Next::Draw(look) if next.is_none_or(|next| *far < next.0) => {
                    next = Some((*far, source, look));
                }
                Next::Later(left) => later = later.min(left),
                _ => {}
            }
        }
        if let Some((_, source, look)) = next {
            self.drawing = Some(Drawing::start(ctx, source.into(), look));
        } else if later.is_finite() {
            self.rests = true;
            ctx.request_repaint_after(Duration::from_secs_f64(later));
        }
    }
}

/// For one that was never drawn.
const NO_LOOK: Look = Look {
    palette: &crate::theme::LIGHT,
    width: 0.0,
    pixels: 0.0,
    limit: 0,
    large: None,
};

#[cfg(test)]
mod tests {
    use egui::{ColorImage, vec2};

    use super::*;
    use crate::diagram::Drawn;
    use crate::theme::DARK;

    const SOURCE: &str = "graph TD\nA --> B";
    const LOOK: Look = Look {
        pixels: 2.0,
        limit: 2_048,
        ..NO_LOOK
    };
    const ROOM: f32 = 456.0;

    /// One that a thread draws, which the test is.
    fn drawing(diagrams: &mut Diagrams) {
        diagrams.add(SOURCE, ROOM);
        let look = Look {
            width: ROOM,
            ..LOOK
        };
        diagrams.drawing = Some(Drawing::of_a_test(SOURCE, look));
    }

    fn end(diagrams: &mut Diagrams, ended: Result<Drawn, Why>, now: f64) -> Option<Arc<str>> {
        diagrams.drawing.as_ref().unwrap().end(ended);
        diagrams.take(&Context::default(), now)
    }

    fn drawn() -> Drawn {
        let fit = Fit::of_a_test(vec2(400.0, 100.0));
        Drawn {
            image: ColorImage::filled([4, 1], DARK.ink),
            size: fit.whole,
            fit,
            laid: ROOM,
            words: String::new(),
        }
    }

    fn has_room(diagrams: &mut Diagrams, rooms: &[f32], now: f64) {
        diagrams.begin();
        for room in rooms {
            diagrams.add(SOURCE, *room);
        }
        diagrams.end(now);
    }

    fn next(diagrams: &Diagrams, far: Far, now: f64) -> Next {
        diagrams.known[SOURCE].next(LOOK, far, now)
    }

    fn width(next: Next) -> Option<f32> {
        match next {
            Next::Draw(look) => Some(look.width),
            _ => None,
        }
    }

    #[test]
    fn the_work_ends_out_of_view() {
        let (ctx, mut diagrams) = (Context::default(), Diagrams::default());
        drawing(&mut diagrams);
        let is_stopped = |diagrams: &Diagrams| diagrams.drawing.as_ref().unwrap().is_stopped();
        diagrams.draw(&ctx, &[(SOURCE, Far::Beside)], LOOK, 0.0);
        assert!(!is_stopped(&diagrams));
        diagrams.draw(&ctx, &[(SOURCE, Far::Near)], LOOK, 0.0);
        assert!(is_stopped(&diagrams));
        // It was only stopped, so it is drawn when it comes back.
        assert_eq!(end(&mut diagrams, Err(Why::Late), 0.0), None);
        assert!(!diagrams.is_drawing());
        assert_eq!(diagrams.state(SOURCE), State::Waits);
        assert_eq!(width(next(&diagrams, Far::Beside, 0.0)), Some(ROOM));
    }

    #[test]
    fn one_that_cannot_be_drawn_is_not_tried_again() {
        let mut diagrams = Diagrams::default();
        drawing(&mut diagrams);
        assert_eq!(diagrams.take(&Context::default(), 0.0), None);
        let failed = end(&mut diagrams, Err(Why::Refused), 0.0);
        assert_eq!(failed.as_deref(), Some(SOURCE));
        assert_eq!(diagrams.state(SOURCE), State::Fails);
        let dark = Look {
            palette: &DARK,
            ..LOOK
        };
        diagrams.draw(&Context::default(), &[], LOOK, 1.0);
        has_room(&mut diagrams, &[300.0], 1.0);
        let one = &diagrams.known[SOURCE];
        assert_eq!(one.next(dark, Far::InView, 1_000.0), Next::Nothing);
    }

    /// A busy Mac can be the reason.
    #[test]
    fn one_that_was_late_is_tried_when_it_comes_back() {
        let (ctx, mut diagrams) = (Context::default(), Diagrams::default());
        drawing(&mut diagrams);
        end(&mut diagrams, Err(Why::Late), 10.0);
        assert_eq!(diagrams.state(SOURCE), State::Fails);
        // Not while somebody looks at it.
        diagrams.draw(&ctx, &[(SOURCE, Far::InView)], LOOK, 100.0);
        assert!(!diagrams.is_drawing());
        diagrams.draw(&ctx, &[(SOURCE, Far::Beside)], LOOK, 100.0);
        assert!(!diagrams.is_drawing());
        assert_eq!(next(&diagrams, Far::InView, 39.0), Next::Nothing);
        assert_eq!(width(next(&diagrams, Far::InView, 41.0)), Some(ROOM));
        // Its source stays until the picture is there.
        drawing(&mut diagrams);
        assert_eq!(diagrams.state(SOURCE), State::Fails);
        assert!(end(&mut diagrams, Ok(drawn()), 41.0).is_some());
        assert_eq!(diagrams.state(SOURCE), State::Drawn(vec2(400.0, 100.0)));
        assert_eq!(next(&diagrams, Far::InView, 100.0), Next::Nothing);
    }

    #[test]
    fn one_that_was_too_large_is_tried_with_another_room() {
        let mut diagrams = Diagrams::default();
        drawing(&mut diagrams);
        end(&mut diagrams, Err(Why::TooLarge), 0.0);
        has_room(&mut diagrams, &[ROOM], 1.0);
        assert_eq!(next(&diagrams, Far::InView, 100.0), Next::Nothing);
        has_room(&mut diagrams, &[600.0], 100.0);
        assert!(matches!(
            next(&diagrams, Far::InView, 100.1),
            Next::Later(_)
        ));
        assert_eq!(width(next(&diagrams, Far::InView, 100.3)), Some(600.0));
    }

    #[test]
    fn after_a_failure_no_old_picture_stays() {
        let mut diagrams = Diagrams::default();
        for ended in [Ok(drawn()), Err(Why::Refused)] {
            let is_there = ended.is_ok();
            drawing(&mut diagrams);
            end(&mut diagrams, ended, 0.0);
            assert_eq!(diagrams.texture(SOURCE).is_some(), is_there);
        }
        // Another room does not bring it back.
        has_room(&mut diagrams, &[300.0], 1.0);
        assert_eq!(diagrams.state(SOURCE), State::Fails);
    }

    #[test]
    fn what_the_text_does_not_have_any_more_is_gone() {
        let mut diagrams = Diagrams::default();
        diagrams.add(SOURCE, ROOM);
        diagrams.add("graph TD\nold", ROOM);
        has_room(&mut diagrams, &[ROOM], 0.0);
        assert_eq!(diagrams.known.len(), 1);
    }

    #[test]
    fn what_is_in_view_is_next() {
        let (ctx, mut diagrams) = (Context::default(), Diagrams::default());
        let other = "graph TD\nother";
        diagrams.add(SOURCE, ROOM);
        diagrams.add(other, ROOM);
        let near = [(SOURCE, Far::Beside), (other, Far::InView)];
        diagrams.draw(&ctx, &near, LOOK, 0.0);
        assert_eq!(&*diagrams.drawing.as_ref().unwrap().source, other);
    }

    /// A side that is dragged stretches the picture, and gives a new one when it rests.
    #[test]
    fn a_new_picture_waits_until_the_room_rests() {
        let (ctx, mut diagrams) = (Context::default(), Diagrams::default());
        drawing(&mut diagrams);
        // The first one is needed at once.
        has_room(&mut diagrams, &[457.0], 5.0);
        assert_eq!(width(next(&diagrams, Far::InView, 5.0)), Some(457.0));
        // It was begun for another room, so it is stretched from the beginning.
        has_room(&mut diagrams, &[360.0], 5.0);
        end(&mut diagrams, Ok(drawn()), 5.0);
        assert_eq!(diagrams.state(SOURCE), State::Drawn(vec2(360.0, 90.0)));
        for (now, room) in [(6.0, 350.0), (6.1, 340.0), (6.2, 320.0)] {
            has_room(&mut diagrams, &[room], now);
            assert_eq!(diagrams.state(SOURCE), State::Drawn(vec2(room, room / 4.0)));
            diagrams.draw(&ctx, &[(SOURCE, Far::InView)], LOOK, now);
            assert!(diagrams.is_drawing() && diagrams.drawing.is_none());
        }
        // The text can be laid out again without another room.
        has_room(&mut diagrams, &[320.0], 6.3);
        assert!(matches!(next(&diagrams, Far::InView, 6.39), Next::Later(_)));
        assert_eq!(width(next(&diagrams, Far::InView, 6.41)), Some(320.0));
        // Other colours do not wait.
        let mut one = diagrams.known.remove(SOURCE).unwrap();
        one.since = 0.0;
        assert!(matches!(one.next(LOOK, Far::InView, 6.3), Next::Draw(_)));
    }

    /// The narrower place of two counts, and there is always some room.
    #[test]
    fn it_is_drawn_for_the_smallest_room() {
        let mut diagrams = Diagrams::default();
        for (rooms, right) in [
            (&[456.0, 300.5, 440.0][..], 300.5),
            (&[291.3], 291.3),
            (&[9.0], 20.0),
        ] {
            has_room(&mut diagrams, rooms, 0.0);
            assert_eq!(width(next(&diagrams, Far::InView, 1.0)), Some(right));
        }
    }
}
