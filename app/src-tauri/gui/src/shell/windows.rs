//! Where the library and the settings open.

use egui::Vec2;
use notedown_app_model::memory::Frame;

use super::panel_place::Screen;

/// Where a window wants to be.
#[derive(Clone, Copy, Debug)]
pub struct Wanted {
    /// Where it was last.
    pub saved: Option<Frame>,
    /// How large it opens the first time.
    pub first: Vec2,
    /// It is not smaller, as long as the screen has the room.
    pub least: Vec2,
    /// The height of the bar of macOS above its content.
    pub title: f32,
}

impl Wanted {
    /// The place of the window with its bar, and the size of its content: what `egui` asks for. The window
    /// is whole on one of `screens`: the one that has the most of it, else the one at `here`, where the
    /// user is. `None` when there is no screen.
    pub fn place(self, screens: &[Screen], here: usize) -> Option<Frame> {
        let first = screens.first()?;
        let bottom = first.frame.top();
        let rooms: Vec<Frame> = screens
            .iter()
            .map(|screen| Frame {
                x: screen.visible.x as f32,
                y: (bottom - screen.visible.top()) as f32,
                width: screen.visible.width as f32,
                height: screen.visible.height as f32,
            })
            .collect();
        let had = self
            .saved
            .into_iter()
            .flat_map(|saved| rooms.iter().map(move |room| (shared(saved, *room), *room)))
            .filter(|(shared, _)| *shared > 0.0)
            .max_by(|(one, _), (other, _)| one.total_cmp(other))
            .map(|(_, room)| room);
        let room = had.or_else(|| rooms.get(here).copied()).unwrap_or(rooms[0]);
        let size = self
            .saved
            .map_or(self.first, |saved| Vec2::new(saved.width, saved.height))
            .max(self.least)
            .min(Vec2::new(room.width, room.height - self.title));
        // How far its left top corner can go.
        let free = Vec2::new(room.width, room.height - self.title) - size;
        let (x, y) = match self.saved.filter(|_| had.is_some()) {
            Some(saved) => (saved.x, saved.y),
            None => (
                (room.x + free.x * 0.5).round(),
                (room.y + free.y * 0.5).round(),
            ),
        };
        Some(Frame {
            x: x.clamp(room.x, room.x + free.x),
            y: y.clamp(room.y, room.y + free.y),
            width: size.x,
            height: size.y,
        })
    }
}

/// How much of two frames is in both.
fn shared(one: Frame, other: Frame) -> f32 {
    let along = |a: f32, a_size: f32, b: f32, b_size: f32| {
        ((a + a_size).min(b + b_size) - a.max(b)).max(0.0)
    };
    along(one.x, one.width, other.x, other.width) * along(one.y, one.height, other.y, other.height)
}
