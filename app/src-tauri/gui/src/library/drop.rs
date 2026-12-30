//! Dragging a row onto a folder, and files that come from the Finder.
//!
//! While files hover, macOS tells egui neither that the pointer moves nor where it is. So the window
//! asks macOS itself in each frame. egui draws one after the other as long as they hover, and then no
//! more.

use std::path::PathBuf;

use egui::{Context, CursorIcon, Id, LayerId, Order, Popup, Pos2, Rect, Ui, pos2, vec2};
use notedown_app_model::actions::FolderAt;
use notedown_app_model::drag::{
    self, Button, Drag, Hover, LABEL_WIDTH, Point, Released, file_target,
};
use notedown_app_model::rows::RowId;
use notedown_app_model::tree::TreeRow;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSScreen};

use super::Frame;
use crate::{bidi, metrics, theme, widgets};

/// Where the pointer is in the window that `ctx` draws now, also while files hover. `None` when macOS
/// does not say where the window is.
pub fn pointer_in_window(ctx: &Context) -> Option<Pos2> {
    // Both calls are safe in objc2: the first needs only the main thread, which the marker proves, and
    // the second gives two numbers.
    let screens = NSScreen::screens(MainThreadMarker::new()?);
    let main_height = screens.firstObject()?.frame().size.height;
    let mouse = NSEvent::mouseLocation();
    ctx.input(|input| {
        let window = input.viewport();
        Some(in_window(
            pos2(mouse.x as f32, mouse.y as f32),
            main_height as f32,
            window.inner_rect?,
            window.native_pixels_per_point?,
            input.pixels_per_point,
        ))
    })
}

/// `mouse` counts from the left bottom corner of the main screen and upwards, for all screens. `window`
/// counts from its left top corner and downwards, in points of egui. These are the ones of macOS until
/// somebody zooms.
fn in_window(mouse: Pos2, main_height: f32, window: Rect, native: f32, pixels: f32) -> Pos2 {
    let on_screens = pos2(mouse.x, main_height - mouse.y);
    (on_screens * (native / pixels) - window.min).to_pos2()
}

/// What is below the pointer.
#[derive(Clone)]
enum Spot {
    Row(RowId),
    /// The list around the rows of folders.
    List,
    Tree {
        path: String,
        is_closed: bool,
    },
}

#[derive(Debug, Default)]
pub(super) struct DropUi {
    pub(super) drag: Drag,
    /// For files. The drag has its own.
    hover: Hover,
    /// The folder below files in the last frame, `None` when they were not there. The inner `None` is a
    /// place that is no folder.
    below: Option<Option<FolderAt>>,
    /// The binding of the library that the last frame showed.
    drawn: Option<u64>,
}

impl DropUi {
    pub(super) fn leave_account(&mut self) {
        self.drag.stop();
        // What files were over stays until the next frame. It is of the account of before, so files that
        // come just now go nowhere, and not into a folder that nobody saw.
        self.hover = Hover::default();
    }
}

/// What this frame knows of the pointer and of what is below it.
#[derive(Default)]
pub(super) struct Pointed {
    /// Where the pointer is, while something is dragged or could be. Else nobody has to look.
    at: Option<Pos2>,
    /// The topmost of what was drawn at that place.
    over: Option<(Spot, Rect)>,
    are_files: bool,
    dropped: Vec<PathBuf>,
}

impl Pointed {
    pub(super) fn new(ctx: &Context, find: &dyn Fn(&Context) -> Option<Pos2>) -> Self {
        let (hover, dropped) = ctx.input(|input| {
            let dropped = input.raw.dropped_files.iter();
            let dropped: Vec<_> = dropped.map(|file| file.path().to_owned()).collect();
            (!input.raw.hovered_files.is_empty(), dropped)
        });
        let are_files = hover || !dropped.is_empty();
        let at = if are_files {
            find(ctx)
        } else {
            ctx.input(|input| {
                let pointer = &input.pointer;
                let is_used = pointer.primary_down() || pointer.primary_released();
                pointer.latest_pos().filter(|_| is_used)
            })
        };
        Self {
            at,
            over: None,
            are_files,
            dropped,
        }
    }

    /// Files from the Finder are over the window, or came now.
    pub(super) fn are_files(&self) -> bool {
        self.are_files
    }

    fn is_in(&self, place: Rect) -> bool {
        self.at.is_some_and(|at| place.contains(at))
    }

    pub(super) fn list(&mut self, place: Rect) {
        if self.is_in(place) {
            self.over = Some((Spot::List, place.shrink(metrics::SPACE_4)));
        }
    }

    /// A folder of the list. `view` is what can be seen of the list.
    pub(super) fn row(&mut self, id: &RowId, place: Rect, view: Rect) {
        let place = place.intersect(view);
        if self.is_in(place) {
            self.over = Some((Spot::Row(id.clone()), place));
        }
    }

    /// A folder of the tree. It is the place down to `end`, where the next one begins.
    pub(super) fn tree(&mut self, row: &TreeRow, place: Rect, end: f32, view: Rect) {
        if self.is_in(place.with_max_y(end).intersect(view)) {
            let place = place.intersect(view);
            let path = row.path.clone();
            let is_closed = !row.open && !row.empty;
            self.over = Some((Spot::Tree { path, is_closed }, place));
        }
    }
}

impl Frame<'_> {
    /// A press on a row that is drawn now. It can become a drag.
    pub(super) fn press_row(&mut self, ui: &Ui, id: Option<&RowId>) {
        let (at, plain) = ui.input(|input| {
            let modifiers = input.modifiers;
            (
                input.pointer.interact_pos(),
                !(modifiers.ctrl || modifiers.command),
            )
        });
        let item = id.and_then(|id| self.library.drag_item(id));
        self.window
            .drop
            .drag
            .press(item, point(at.unwrap_or_default()), plain);
    }

    /// What is dragged, after all was drawn that can be below it. Gives whether a click of this frame
    /// counts.
    pub(super) fn drags(&mut self, ui: &Ui) -> bool {
        let over = self.pointed.over.take();
        let (folder, is_closed) = match &over {
            Some((Spot::Row(id), _)) => (self.library.folder_at(Some(id)), false),
            Some((Spot::List, _)) => (self.library.folder_at(None), false),
            Some((Spot::Tree { path, is_closed }, _)) => {
                (Some(self.library.folder(path)), *is_closed)
            }
            None => (None, false),
        };
        let place = over.map(|(_, place)| place);
        self.files(ui, folder.as_ref(), is_closed, place);
        self.window.drop.drawn = Some(self.library.generation());
        let counts = self.dragged_row(ui, folder.as_ref(), is_closed, place);
        if self.pointed.are_files || self.window.drop.drag.is_on() {
            self.scroll_at_edges(ui);
        }
        counts
    }

    fn files(&mut self, ui: &Ui, folder: Option<&FolderAt>, is_closed: bool, place: Option<Rect>) {
        let path = folder.map(|folder| folder.path.as_str());
        if !self.pointed.dropped.is_empty() {
            let dropped = std::mem::take(&mut self.pointed.dropped);
            // They go to what was marked. The pointer can be somewhere else by the time of this frame.
            // Without a mark they go to what is below them, when the user saw that folder.
            let below = self.window.drop.below.take();
            let was_drawn = self.window.drop.drawn == Some(self.library.generation());
            let seen = folder.filter(|_| was_drawn);
            let folder = below.as_ref().map_or(seen, Option::as_ref);
            // Then the menu of a row goes too.
            Popup::close_all(ui.ctx());
            self.commands
                .files
                .extend(self.work.add_files(dropped, folder));
            self.window.drop.hover = Hover::default();
            self.pointed.are_files = false;
            self.acted = true;
            return;
        }
        if !self.pointed.are_files {
            self.window.drop.hover = Hover::default();
            self.window.drop.below = None;
            return;
        }
        self.window.drop.below = Some(folder.cloned());
        let now_ms = self.around.now_ms;
        let hover = &mut self.window.drop.hover;
        hover.over(path.filter(|_| is_closed), now_ms);
        if let Some(open) = hover.take_open(now_ms) {
            self.act(|library| library.open_in_tree(&open));
        }
        if file_target(path).is_ok()
            && let Some(place) = place
        {
            mark(ui, place);
        }
    }

    fn dragged_row(
        &mut self,
        ui: &Ui,
        folder: Option<&FolderAt>,
        is_closed: bool,
        place: Option<Rect>,
    ) -> bool {
        let (button, is_in_front) = ui.input(|input| {
            let button = if input.pointer.primary_released() {
                Button::Released
            } else if input.pointer.primary_down() {
                Button::Down
            } else {
                Button::Up
            };
            (button, input.focused)
        });
        let now_ms = self.around.now_ms;
        let drag = &mut self.window.drop.drag;
        if !is_in_front {
            drag.stop();
        }
        let at = self
            .pointed
            .at
            .or_else(|| ui.input(|input| input.pointer.latest_pos()));
        if at.is_none() && button == Button::Down {
            drag.outside();
            return true;
        }
        let folder = folder.map(|folder| folder.path.as_str());
        let released = drag.frame(
            point(at.unwrap_or_default()),
            drag::Over { folder, is_closed },
            button,
            now_ms,
        );
        let opens = drag.take_open(now_ms);
        if drag.is_on() {
            let is_target = drag.target().is_some();
            if let Some(place) = place.filter(|_| is_target) {
                mark(ui, place);
            }
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if let Some((name, at)) = drag.label() {
                label(ui, self.root.with("dragged"), &name, pos2(at.x, at.y));
            }
        }
        if let Some(open) = opens {
            self.act(|library| library.open_in_tree(&open));
        }
        match released {
            // Until it ends nothing else is clicked, also not with the other button.
            None => !self.window.drop.drag.is_on(),
            Some(Released::Click) => true,
            Some(Released::Nothing) => false,
            Some(Released::Move { item, to }) => {
                self.commands.files.extend(self.work.move_to(&item, &to));
                self.acted = true;
                false
            }
        }
    }

    /// Scrolls the list or the tree while the pointer is at its edge, until there is no more.
    fn scroll_at_edges(&mut self, ui: &Ui) {
        let Some(at) = self.pointed.at else {
            return;
        };
        // After a rest the first frame would be a long one.
        let seconds = ui.input(|input| input.stable_dt).min(metrics::MOTION);
        let (list, tree) = (&mut self.window.list, &mut self.window.tree);
        let moved = list.view.pulled(at, seconds) | tree.view.pulled(at, seconds);
        if moved {
            ui.ctx().request_repaint();
        }
    }
}

/// What was seen of something that scrolls, and where a drag pulls it.
#[derive(Clone, Copy, Debug)]
pub(super) struct View {
    pub place: Rect,
    pub top: f32,
    /// The height of all of it.
    pub whole: f32,
    /// Where the next frame has to begin.
    pub pull: Option<f32>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            place: Rect::NOTHING,
            top: 0.0,
            whole: 0.0,
            pull: None,
        }
    }
}

impl View {
    /// Whether it moves.
    fn pulled(&mut self, at: Pos2, seconds: f32) -> bool {
        if !self.place.x_range().contains(at.x) {
            return false;
        }
        let speed = drag::edge_scroll(at.y, self.place.top(), self.place.bottom());
        let most = (self.whole - self.place.height()).max(0.0);
        let to = (self.top + speed * seconds).clamp(0.0, most);
        let moves = to != self.top;
        self.pull = moves.then_some(to);
        moves
    }
}

/// Marks a folder that takes what is over it. A fill tells it from the ring of the focus.
fn mark(ui: &Ui, place: Rect) {
    let fill = theme::palette(ui).drop_mark();
    ui.painter().rect_filled(place, metrics::RADIUS, fill);
    widgets::paint_ring(ui, place, metrics::RADIUS);
}

fn point(at: Pos2) -> Point {
    Point { x: at.x, y: at.y }
}

/// The name of what is dragged, on top of everything. It stays inside the window.
fn label(ui: &Ui, id: Id, name: &str, at: Pos2) {
    let p = theme::palette(ui);
    let pad = vec2(metrics::SPACE_8, metrics::SPACE_4);
    let width = LABEL_WIDTH - pad.x - pad.x;
    let line = bidi::one_line(ui, name, metrics::body_medium(), p.background, width);
    let all = ui.ctx().content_rect();
    let size = line.size() + pad + pad;
    let place = Rect::from_min_size(at.min(all.max - size), size);
    let painter = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, id));
    painter.rect_filled(place, metrics::RADIUS, p.ink);
    painter.galley(place.min + pad, line, p.background);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A point 30 right of and 40 below the corner of a window at `corner`, on a main screen that is
    /// 900 high. The corner counts from the left top of the main screen.
    fn found(corner: Pos2, native: f32, zoom: f32) -> Pos2 {
        let mouse = pos2(corner.x + 30.0, 900.0 - (corner.y + 40.0));
        // As winit and egui-winit do: pixels of the scale of the window, then points of egui.
        let pixels = native * zoom;
        let window = Rect::from_min_size(corner * native / pixels, vec2(800.0, 600.0));
        in_window(mouse, 900.0, window, native, pixels)
    }

    #[test]
    fn the_pointer_is_found_on_every_screen_and_with_every_scale() {
        for corner in [
            pos2(0.0, 0.0),
            pos2(210.0, 95.0),
            // A second screen on the right, on the left, above, below, and left above.
            pos2(1500.0, 20.0),
            pos2(-1300.0, 140.0),
            pos2(100.0, -1000.0),
            pos2(100.0, 950.0),
            pos2(-1920.0, -1080.0),
        ] {
            for native in [1.0, 2.0] {
                let at = found(corner, native, 1.0);
                assert!(
                    at.distance(pos2(30.0, 40.0)) < 0.01,
                    "{corner} {native} {at}"
                );
                // The points of egui are twice as large as those of macOS.
                let at = found(corner, native, 2.0);
                assert!(
                    at.distance(pos2(15.0, 20.0)) < 0.01,
                    "{corner} {native} {at}"
                );
            }
        }
    }
}
