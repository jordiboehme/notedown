//! Which place of the page stays at the top edge of the view while the steps get longer and shorter.

use egui::Id;

use crate::metrics;

/// What is not further than this is the same place.
const NEAR: f32 = metrics::LINE * 0.5;

#[derive(Default)]
pub(super) struct Stays {
    /// Where each step began and ended below the top of the page, two for each. Empty before the first pass.
    edges: Vec<f32>,
    /// The step at the top edge, and how far below its title the view began, less than 0 above it. `None` at the
    /// top of the page: all that is new there belongs into the view.
    held: Option<(usize, f32)>,
    /// How far the page was scrolled, and what it was asked for last.
    scrolled: f32,
    asked: f32,
    /// The page moved by itself, because it changed.
    moved: bool,
    /// Somebody scrolled since the last [`Stays::begin`].
    is_by_hand: bool,
    /// The field where somebody types, and how far below the top of the view it stood when the page was still.
    field: Option<(Id, f32)>,
}

impl Stays {
    /// How far the page has to be scrolled, when that is not so already. It can be scrolled as far as `most`.
    /// `first` is the step at which the page opens, `field` the field where somebody types with its
    /// place below the top of the page, when it is in view. It stays where it is.
    pub fn next(
        &mut self,
        edges: Vec<f32>,
        scrolled: f32,
        most: f32,
        first: Option<usize>,
        field: Option<(Id, f32)>,
    ) -> Option<f32> {
        let before = std::mem::replace(&mut self.edges, edges);
        if before.is_empty() {
            self.held = first.map(|first| (first, 0.0));
        } else if !self.moved && (scrolled - self.scrolled).abs() > NEAR {
            self.hold(&before, scrolled);
        }
        self.scrolled = scrolled;
        let is_other = before != self.edges;
        let changes = is_other || self.moved;
        match (self.field, field) {
            (Some(was), Some(is)) if was.0 == is.0 && changes => {
                // By its own step, whose title can be a little below the top of the view.
                let at = step_at(&self.edges, is.1).unwrap_or_default();
                self.held = Some((at, is.1 - was.1 - self.edges[at * 2]));
            }
            _ => {
                let below = field.map(|(id, place)| (id, place - scrolled));
                // One above the view does not hold the page.
                self.field = below.filter(|(_, below)| *below >= 0.0);
            }
        }
        self.moved = is_other;
        if !changes {
            // Whoever scrolls gets where they want.
            return None;
        }
        let (step, below) = self.held?;
        let (top, end) = (self.edges[step * 2], self.edges[step * 2 + 1]);
        let was_longer = before
            .get(step * 2..=step * 2 + 1)
            .is_some_and(|was| was[1] - was[0] > end - top);
        // It closed, so what somebody saw of it is gone.
        let is_gone = was_longer && top + below + metrics::CONTROL > end;
        let below = if is_gone { 0.0 } else { below };
        self.held = Some((step, below));
        let to = (top + below).min(most).max(0.0);
        // It never asks for the same in each frame.
        let is_asked = !is_other && (to - self.asked).abs() < NEAR;
        if is_asked || (to - scrolled).abs() < NEAR {
            return None;
        }
        self.asked = to;
        self.moved = true;
        Some(to)
    }

    /// A form was sent. From now on it counts whether somebody scrolls.
    pub fn begin(&mut self) {
        self.is_by_hand = false;
    }

    pub fn was_scrolled(&self) -> bool {
        self.is_by_hand
    }

    /// The view is on its way to its place.
    pub fn is_moving(&self) -> bool {
        self.moved
    }

    /// The page changes now, and the step has to be at the top of the view.
    pub fn go_to(&mut self, step: usize) {
        self.held = Some((step, 0.0));
        self.moved = true;
    }

    /// Somebody scrolled.
    fn hold(&mut self, edges: &[f32], scrolled: f32) {
        self.is_by_hand = true;
        let at = step_at(edges, scrolled);
        self.held = at.map(|at| (at, scrolled - edges[at * 2]));
    }
}

/// The step at this place. The name of the page is above the first one.
fn step_at(edges: &[f32], place: f32) -> Option<usize> {
    let mut tops = edges.iter().step_by(2);
    tops.rposition(|top| *top <= place + NEAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAR: f32 = 10_000.0;

    /// Three steps with these heights.
    fn page(heights: [f32; 3]) -> Vec<f32> {
        let mut top = 100.0;
        let both = heights.map(|height| {
            top += height;
            [top - height, top]
        });
        both.concat()
    }

    fn opened_at(first: Option<usize>, scrolled: f32) -> Stays {
        let mut stays = Stays::default();
        stays.next(page([50.0; 3]), 0.0, FAR, first, None);
        stays.next(page([50.0; 3]), scrolled, FAR, first, None);
        stays
    }

    #[test]
    fn it_opens_at_the_first_step() {
        let mut stays = Stays::default();
        assert_eq!(
            stays.next(page([50.0; 3]), 0.0, FAR, Some(1), None),
            Some(150.0)
        );
        // The heights are right only in the second pass.
        assert_eq!(
            stays.next(page([60.0; 3]), 150.0, FAR, Some(1), None),
            Some(160.0)
        );
        assert_eq!(stays.next(page([60.0; 3]), 160.0, FAR, Some(1), None), None);
        assert_eq!(
            Stays::default().next(page([50.0; 3]), 0.0, FAR, None, None),
            None
        );
    }

    /// A page that is too short gets to its place later. It never asks for the same in each frame.
    #[test]
    fn a_short_page_gets_to_its_place_later() {
        let mut stays = Stays::default();
        let short = || page([50.0; 3]);
        assert_eq!(stays.next(short(), 0.0, 120.0, Some(2), None), Some(120.0));
        assert_eq!(stays.next(short(), 119.0, 120.0, None, None), None);
        assert_eq!(stays.next(short(), 119.0, 120.0, None, None), None);
        let long = || page([50.0, 50.0, 900.0]);
        assert_eq!(stays.next(long(), 119.0, FAR, None, None), Some(200.0));
        assert_eq!(stays.next(long(), 200.0, FAR, None, None), None);
    }

    #[test]
    fn what_somebody_scrolled_to_stays() {
        let mut stays = opened_at(Some(0), 100.0);
        let tall = |first| page([first, 400.0, 400.0]);
        stays.next(tall(50.0), 100.0, FAR, None, None);
        stays.next(tall(50.0), 100.0, FAR, None, None);
        // Somebody scrolls into the second step.
        assert_eq!(stays.next(tall(50.0), 250.0, FAR, None, None), None);
        assert_eq!(stays.next(tall(90.0), 250.0, FAR, None, None), Some(290.0));
        assert_eq!(stays.next(tall(90.0), 290.0, FAR, None, None), None);
        // It is done and closes: its title is in view then.
        let closed = || page([90.0, 60.0, 400.0]);
        assert_eq!(stays.next(closed(), 290.0, FAR, None, None), Some(190.0));
        // At the top of the page nothing is hidden above.
        stays.next(closed(), 190.0, FAR, None, None);
        assert_eq!(stays.next(closed(), 0.0, FAR, None, None), None);
        assert_eq!(stays.next(tall(90.0), 0.0, FAR, None, None), None);
    }

    /// Something above the field where somebody types gets longer, also when the page is at its top.
    #[test]
    fn a_field_stays_where_it_is() {
        let at = |place: f32| Some((Id::unique("field"), place));
        let mut stays = Stays::default();
        stays.next(page([50.0; 3]), 0.0, FAR, None, at(170.0));
        let longer = || page([90.0, 50.0, 50.0]);
        let field = at(210.0);
        assert_eq!(stays.next(longer(), 0.0, FAR, None, field), Some(40.0));
        assert_eq!(stays.next(longer(), 40.0, FAR, None, field), None);
        assert_eq!(stays.next(longer(), 40.0, FAR, None, field), None);
        let short = page([50.0; 3]);
        assert_eq!(stays.next(short, 40.0, FAR, None, at(170.0)), Some(0.0));
        // The focus went to another one, and that is no reason to scroll.
        let mut stays = Stays::default();
        stays.next(page([50.0; 3]), 0.0, FAR, None, at(170.0));
        let other = Some((Id::unique("other"), 230.0));
        assert_eq!(stays.next(longer(), 0.0, FAR, None, other), None);
    }

    /// Only a change of the page moves it, not the way of somebody who scrolls over the end of a step.
    #[test]
    fn scrolling_is_never_pulled_back() {
        let mut stays = Stays::default();
        let field = Some((Id::unique("field"), 170.0));
        stays.next(page([50.0; 3]), 0.0, FAR, None, field);
        for scrolled in [140.0, 190.0, 249.0, 120.0, 0.0] {
            let to = stays.next(page([50.0; 3]), scrolled, FAR, None, field);
            assert_eq!(to, None, "{scrolled}");
        }
        // The field is out of view, so what is in view stays.
        let mut stays = Stays::default();
        let tall = |first| page([first, 50.0, 900.0]);
        stays.next(tall(50.0), 0.0, FAR, None, field);
        stays.next(tall(50.0), 0.0, FAR, None, field);
        stays.next(tall(50.0), 400.0, FAR, None, field);
        let to = stays.next(
            tall(90.0),
            400.0,
            FAR,
            None,
            field.map(|(id, _)| (id, 210.0)),
        );
        assert_eq!(to, Some(440.0));
    }

    /// Only its last lines are in view, and another step gets shorter.
    #[test]
    fn the_end_of_a_step_stays_too() {
        let mut stays = opened_at(Some(0), 100.0);
        stays.next(page([50.0; 3]), 100.0, FAR, None, None);
        stays.next(page([50.0; 3]), 190.0, FAR, None, None);
        let short = || page([20.0, 50.0, 50.0]);
        assert_eq!(stays.next(short(), 190.0, FAR, None, None), Some(160.0));
        assert_eq!(stays.next(short(), 160.0, FAR, None, None), None);
    }

    #[test]
    fn a_step_comes_to_the_top_when_it_is_asked_for() {
        let mut stays = Stays::default();
        stays.next(page([50.0; 3]), 0.0, FAR, None, None);
        stays.go_to(2);
        let longer = || page([50.0, 50.0, 400.0]);
        assert_eq!(stays.next(longer(), 0.0, FAR, None, None), Some(200.0));
        assert_eq!(stays.next(longer(), 200.0, FAR, None, None), None);
    }
}
