//! Where the small window stands: under the menu bar icon, whole on the screen of the click.
//!
//! All places are in the points of AppKit: they start at the lower left corner of the first screen, `y`
//! goes up, and a screen of another scale has the same points. Pixels of two screens cannot be compared,
//! so nothing here knows them.

use crate::metrics;

/// A rectangle, by its lower left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    pub fn top(self) -> f64 {
        self.y + self.height
    }

    pub fn right(self) -> f64 {
        self.x + self.width
    }

    /// Whether `other` is whole in it.
    pub fn contains(self, other: Self) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.top() <= self.top()
    }

    /// The mouse at the edge of a screen is on it.
    fn has(self, (x, y): (f64, f64)) -> bool {
        (self.x..=self.right()).contains(&x) && (self.y..=self.top()).contains(&y)
    }

    fn middle(self) -> (f64, f64) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }
}

/// A screen, and the part of it that the menu bar and the Dock leave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub frame: Area,
    pub visible: Area,
}

/// Why the window opens, with the place of the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// Somebody clicked the icon.
    Click((f64, f64)),
    /// Something else: a second start, or the question before Quit.
    Asked((f64, f64)),
}

/// What the window hangs from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// The place of its screen in the list.
    pub screen: usize,
    visible: Area,
    /// Where the middle of the window wants to be.
    x: f64,
    /// The lower edge of the menu bar.
    y: f64,
}

/// The place for a window under `icon`. `None` when there is no screen.
///
/// The place that macOS says for the icon can be old or on another screen. So it counts only when it fits
/// the mouse that clicked, and without a click only when it is in a menu bar.
pub fn spot(screens: &[Screen], icon: Option<Area>, why: Why) -> Option<Spot> {
    let screen_at = |place| screens.iter().position(|screen| screen.frame.has(place));
    let icon = icon.filter(|icon| icon.width > 0.0 && icon.height > 0.0);
    let on = icon.and_then(|icon| Some((icon, screen_at(icon.middle())?)));
    let under = |(icon, at): (Area, usize)| {
        let visible = screens[at].visible;
        let (x, y) = (icon.middle().0, icon.y.min(visible.top()));
        Spot {
            screen: at,
            visible,
            x,
            y,
        }
    };
    let at_bar = |at: usize, x: f64| {
        let visible = screens[at].visible;
        let y = visible.top();
        Spot {
            screen: at,
            visible,
            x,
            y,
        }
    };
    match why {
        Why::Click(mouse) => {
            let at = screen_at(mouse).unwrap_or(0);
            screens.get(at)?;
            let near = f64::from(metrics::ICON_NEAR);
            let fits = |(icon, on): &(Area, usize)| {
                *on == at && (icon.x - near..=icon.right() + near).contains(&mouse.0)
            };
            Some(on.filter(fits).map_or_else(|| at_bar(at, mouse.0), under))
        }
        Why::Asked(mouse) => {
            let is_in_bar = |(icon, on): &(Area, usize)| {
                let screen = screens[*on];
                // A bar that hides itself has no room of its own.
                let bar = screen.visible.top().min(screen.frame.top() - icon.height);
                icon.y >= bar
            };
            if let Some(on) = on.filter(is_in_bar) {
                return Some(under(on));
            }
            let at = screen_at(mouse).unwrap_or(0);
            Some(at_bar(at, screens.get(at)?.visible.right()))
        }
    }
}

impl Spot {
    /// The window `width` wide and as high as `height` says for the room that there is. It is whole in the
    /// visible part of the screen, whatever is asked for, and stands on whole points.
    pub fn window(self, width: f64, height: impl FnOnce(f64) -> f64) -> Area {
        let all = self.visible;
        let gap = f64::from(metrics::PANEL_GAP);
        let width = width.min(all.width);
        // On a screen without room for the edges the window has them nowhere.
        let beside = f64::from(metrics::SPACE_8).min((all.width - width) * 0.5);
        let (left, right) = (all.x + beside, all.right() - width - beside);
        let x = (self.x - width * 0.5).round().min(right).max(left);
        let top = (self.y - gap).max(all.y).floor();
        let room = (top - all.y - gap).max(0.0);
        let height = height(room).min(room);
        Area {
            x,
            y: top - height,
            width,
            height,
        }
    }
}
