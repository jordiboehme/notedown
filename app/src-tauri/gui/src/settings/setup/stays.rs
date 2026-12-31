//! Which place of the page stays at the top edge of the view while the steps get longer and shorter.

use crate::metrics;

/// What is not further than this is the same place.
const NEAR: f32 = metrics::LINE * 0.5;

#[derive(Default)]
pub(super) struct Stays {
    /// Where each step began and ended below the top of the page, two for each. Empty before the first pass.
    edges: Vec<f32>,
    /// The step at the top edge, and how far below its title the view began. `None` at the top of the page:
    /// all that is new there belongs into the view.
    held: Option<(usize, f32)>,
    /// How far the page was scrolled, and what it was asked for last.
    scrolled: f32,
    asked: f32,
    /// The page moved by itself, because it changed.
    moved: bool,
}

impl Stays {
    /// How far the page has to be scrolled, when that is not so already. It can be scrolled as far as `most`.
    /// `first` is the step at which the page opens.
    pub fn next(
        &mut self,
        edges: Vec<f32>,
        scrolled: f32,
        most: f32,
        first: Option<usize>,
    ) -> Option<f32> {
        let before = std::mem::replace(&mut self.edges, edges);
        if before.is_empty() {
            self.held = first.map(|first| (first, 0.0));
        } else if !self.moved && (scrolled - self.scrolled).abs() > NEAR {
            self.hold(&before, scrolled);
        }
        self.scrolled = scrolled;
        let is_other = before != self.edges;
        self.moved = is_other;
        let (step, below) = self.held?;
        let (top, end) = (self.edges[step * 2], self.edges[step * 2 + 1]);
        // It closed, so what somebody saw of it is gone.
        let to = match top + below + metrics::CONTROL > end {
            true => top,
            false => top + below,
        };
        let to = to.min(most);
        // It never asks for the same in each frame.
        let is_asked = !is_other && (to - self.asked).abs() < NEAR;
        if is_asked || (to - scrolled).abs() < NEAR {
            return None;
        }
        self.asked = to;
        self.moved = true;
        Some(to)
    }

    /// Somebody scrolled.
    fn hold(&mut self, edges: &[f32], scrolled: f32) {
        let tops = || edges.iter().step_by(2);
        let at = tops().rposition(|top| *top <= scrolled + NEAR);
        let at = at.filter(|_| scrolled > NEAR);
        self.held = at.map(|at| (at, scrolled - edges[at * 2]));
    }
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
        stays.next(page([50.0; 3]), 0.0, FAR, first);
        stays.next(page([50.0; 3]), scrolled, FAR, first);
        stays
    }

    #[test]
    fn it_opens_at_the_first_step() {
        let mut stays = Stays::default();
        assert_eq!(stays.next(page([50.0; 3]), 0.0, FAR, Some(1)), Some(150.0));
        // The heights are right only in the second pass.
        assert_eq!(
            stays.next(page([60.0; 3]), 150.0, FAR, Some(1)),
            Some(160.0)
        );
        assert_eq!(stays.next(page([60.0; 3]), 160.0, FAR, Some(1)), None);
        assert_eq!(Stays::default().next(page([50.0; 3]), 0.0, FAR, None), None);
    }

    /// A page that is too short gets to its place later. It never asks for the same in each frame.
    #[test]
    fn a_short_page_gets_to_its_place_later() {
        let mut stays = Stays::default();
        let short = || page([50.0; 3]);
        assert_eq!(stays.next(short(), 0.0, 120.0, Some(2)), Some(120.0));
        assert_eq!(stays.next(short(), 119.0, 120.0, None), None);
        assert_eq!(stays.next(short(), 119.0, 120.0, None), None);
        let long = || page([50.0, 50.0, 900.0]);
        assert_eq!(stays.next(long(), 119.0, FAR, None), Some(200.0));
        assert_eq!(stays.next(long(), 200.0, FAR, None), None);
    }

    #[test]
    fn what_somebody_scrolled_to_stays() {
        let mut stays = opened_at(Some(0), 100.0);
        let tall = |first| page([first, 400.0, 400.0]);
        stays.next(tall(50.0), 100.0, FAR, None);
        stays.next(tall(50.0), 100.0, FAR, None);
        // Somebody scrolls into the second step.
        assert_eq!(stays.next(tall(50.0), 250.0, FAR, None), None);
        assert_eq!(stays.next(tall(90.0), 250.0, FAR, None), Some(290.0));
        assert_eq!(stays.next(tall(90.0), 290.0, FAR, None), None);
        // It is done and closes: its title is in view then.
        let closed = || page([90.0, 60.0, 400.0]);
        assert_eq!(stays.next(closed(), 290.0, FAR, None), Some(190.0));
        // At the top of the page nothing is hidden above.
        stays.next(closed(), 190.0, FAR, None);
        assert_eq!(stays.next(closed(), 0.0, FAR, None), None);
        assert_eq!(stays.next(tall(90.0), 0.0, FAR, None), None);
    }
}
