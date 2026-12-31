//! Where the pages of an open note stand, how its two sides follow each other, and the zoom. Only
//! sums, in points.

use std::ops::RangeInclusive;

/// The steps of the zoom. 1 is the width of the side, or all of the page when it is shown alone.
pub const ZOOMS: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];
const ACTUAL: f32 = ZOOMS[0];
pub const MOST: f32 = ZOOMS[ZOOMS.len() - 1];
/// How often the steps behind [`MOST`] get twice as large.
const DOUBLINGS: u16 = 12;

/// What a button or a key does with the zoom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    In,
    Out,
    Actual,
}

/// All steps: behind the ones of the pages there are 4, 6, 8, 12 and so on.
fn steps() -> impl Iterator<Item = f32> {
    let more = (0..DOUBLINGS).flat_map(|n| [4.0, 6.0].map(|step| step * f32::from(1_u16 << n)));
    ZOOMS.into_iter().chain(more)
}

/// The first step where something is `times` as large, for what is small when all of it is in view. It is
/// never less than the most of the pages.
pub fn most_for(times: f32) -> f32 {
    let mut enough = steps().filter(|step| *step >= MOST);
    enough.find(|step| *step >= times).unwrap_or(MOST)
}

/// The next step from `now`, which can be between two of them after a pinch. `most` is the last one.
pub fn zoomed(now: f32, by: Zoom, most: f32) -> f32 {
    let next = match by {
        Zoom::In => steps().find(|step| *step > now),
        Zoom::Out => steps().take_while(|step| *step < now).last(),
        Zoom::Actual => None,
    };
    let end = if by == Zoom::In { most } else { ACTUAL };
    next.unwrap_or(end).min(most)
}

/// The zoom after a pinch, or after the wheel with Cmd.
pub fn by_hand(now: f32, factor: f32, most: f32) -> f32 {
    if factor.is_finite() && factor > 0.0 {
        (now * factor).clamp(ACTUAL, most)
    } else {
        now
    }
}

/// The page at `top`: the last one that begins at or above it.
pub fn page_at(top: f32, tops: &[f32]) -> usize {
    tops.partition_point(|page| *page <= top).saturating_sub(1)
}

/// Where the pages of one side stand, one below the other. Below each of them is some room, for its
/// name for example.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheets {
    tops: Vec<f32>,
    heights: Vec<f32>,
    end: f32,
}

impl Sheets {
    /// The first page begins at `above`, and `below` is the room under each.
    pub fn new(above: f32, heights: impl IntoIterator<Item = f32>, below: f32) -> Self {
        let heights: Vec<f32> = heights.into_iter().collect();
        let mut end = above;
        let tops = heights.iter().map(|height| {
            let top = end;
            end += height + below;
            top
        });
        Self {
            tops: tops.collect(),
            heights,
            end,
        }
    }

    pub fn len(&self) -> usize {
        self.tops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tops.is_empty()
    }

    pub fn top(&self, page: usize) -> f32 {
        self.tops.get(page).copied().unwrap_or(self.end)
    }

    /// The height of a page without the room below it.
    pub fn height(&self, page: usize) -> f32 {
        self.heights.get(page).copied().unwrap_or(0.0)
    }

    /// Where the room below the last page ends.
    pub fn end(&self) -> f32 {
        self.end
    }

    /// Where the other side `to` scrolls to when this one is at `top`: the same page, at the same
    /// share of it and of the room below it.
    pub fn same_share(&self, top: f32, to: &Self) -> f32 {
        if self.is_empty() || to.is_empty() {
            return 0.0;
        }
        if top < self.top(0) {
            return top.clamp(0.0, to.top(0));
        }
        let page = page_at(top, &self.tops).min(to.len() - 1);
        let (from, whole) = (self.top(page), self.top(page + 1) - self.top(page));
        let share = if whole > 0.0 {
            ((top - from) / whole).clamp(0.0, 1.0)
        } else {
            0.0
        };
        to.top(page) + share * (to.top(page + 1) - to.top(page))
    }

    /// Where the point at `at` is when the pages have the sizes of `to`. The room between the pages
    /// does not grow with them.
    pub fn same_point(&self, at: f32, to: &Self) -> f32 {
        if self.is_empty() {
            return 0.0;
        }
        if at < self.top(0) {
            return at;
        }
        let page = page_at(at, &self.tops);
        let (inside, height) = (at - self.top(page), self.height(page));
        let place = if inside < height {
            to.top(page) + inside / height * to.height(page)
        } else {
            to.top(page) + to.height(page) + inside - height
        };
        place.min(to.top(page + 1))
    }

    /// The pages of which something is between `top` and `height` below it.
    pub fn in_view(&self, top: f32, height: f32) -> Option<RangeInclusive<usize>> {
        if height <= 0.0 {
            return None;
        }
        let last = self.tops.partition_point(|page| *page < top + height);
        let is_seen = |page: &usize| self.top(*page) + self.height(*page) > top;
        let first = (page_at(top, &self.tops)..last).find(is_seen)?;
        Some(first..=last - 1)
    }

    /// The page with the most height in view, the first one of two.
    pub fn most_in_view(&self, top: f32, height: f32) -> Option<usize> {
        let seen = |page: usize| {
            let (start, end) = (self.top(page), self.top(page) + self.height(page));
            end.min(top + height) - start.max(top)
        };
        self.in_view(top, height)?
            .reduce(|best, page| if seen(page) > seen(best) { page } else { best })
    }
}

/// Which side scrolls, and to where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goes {
    Pages(f32),
    Text(f32),
}

/// Keeps the two sides, the pages and the text, from following each other back. It knows where both
/// were when they fit together last. Only a side that is somewhere else since then was scrolled by the
/// user.
#[derive(Clone, Copy, Debug, Default)]
pub struct TwoSides([f32; 2]);

/// A side that moved by less did not move.
const MOVED: f32 = 1.0;

impl TwoSides {
    /// The window scrolled the sides itself, and they fit together.
    pub fn are_at(&mut self, at: [f32; 2]) {
        self.0 = at;
    }

    /// The pages and the text are scrolled to `at`, can be scrolled to `most`, and stand as `sheets`
    /// says. Gives what the other side has to do.
    pub fn follow(&mut self, at: [f32; 2], most: [f32; 2], sheets: [&Sheets; 2]) -> Option<Goes> {
        let [pages, text] = sheets;
        let [of_pages, of_text] = self.0;
        if (at[0] - of_pages).abs() >= MOVED {
            let to = pages.same_share(at[0], text).clamp(0.0, most[1].max(0.0));
            self.0 = [at[0], to];
            return ((to - at[1]).abs() >= MOVED).then_some(Goes::Text(to));
        }
        if (at[1] - of_text).abs() >= MOVED {
            let to = text.same_share(at[1], pages).clamp(0.0, most[0].max(0.0));
            self.0 = [to, at[1]];
            return ((to - at[0]).abs() >= MOVED).then_some(Goes::Pages(to));
        }
        None
    }
}

/// The share of the pages when nobody moved the divider.
pub const HALF: f32 = 0.5;
const SHARES: RangeInclusive<f32> = 0.2..=0.8;

/// The share of the width that the pages have, as the divider allows it.
pub fn share(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(*SHARES.start(), *SHARES.end())
    } else {
        HALF
    }
}

/// To the page before or after the one that is shown alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Previous,
    Next,
}

/// The page after a step from `index` in a note of `count` pages. It stays at both ends.
pub fn step(index: usize, count: usize, step: Step) -> usize {
    let to = match step {
        Step::Previous => index.saturating_sub(1),
        Step::Next => index.saturating_add(1),
    };
    to.min(count.saturating_sub(1))
}
