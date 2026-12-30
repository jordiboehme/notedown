//! Dragging: rows onto a folder, and files from the Finder.
//!
//! All of it follows from points and times that the window gives. Points count from the top left.

use crate::actions::Item;
use crate::paths::{is_in, name_of, parent_of, takes_files};
use crate::text::{NAME, one_line};

/// What a drop says that is not on a folder.
pub const NO_FOLDER: &str = "Drop the files on a folder.";
/// What a drop says on a folder that takes no files.
pub const NOT_WRITABLE: &str = "This folder cannot be changed.";

/// How far the pointer moves before a press becomes a drag.
pub const SLOP: f32 = 4.0;
/// How long the pointer rests on a closed folder before it opens.
pub const OPEN_AFTER_MS: u64 = 700;
/// How near to the edge of a list the pointer scrolls it.
pub const EDGE: f32 = 24.0;
/// The most that a list scrolls in a second.
pub const FASTEST: f32 = 600.0;
/// The most that the name next to the pointer is wide.
pub const LABEL_WIDTH: f32 = 240.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// What is below the pointer.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Over<'a> {
    /// The folder that would take something here.
    pub folder: Option<&'a str>,
    /// It is a closed row of the tree.
    pub is_closed: bool,
}

/// The main button in this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Down,
    /// It was let go in this frame.
    Released,
    /// It is up since before.
    Up,
}

/// What the button did when it was let go.
#[derive(Clone, PartialEq, Eq)]
pub enum Released {
    /// Nothing was dragged. A click counts, and a card opens its note.
    Click,
    Move {
        item: Item,
        to: String,
    },
    /// A drag that ended or was stopped. The click that comes with it must do nothing.
    Nothing,
}

/// Without a path.
impl std::fmt::Debug for Over<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Over")
            .field("is_closed", &self.is_closed)
            .finish_non_exhaustive()
    }
}

/// Without a path.
impl std::fmt::Debug for Released {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Click => "Click",
            Self::Move { .. } => "Move(..)",
            Self::Nothing => "Nothing",
        })
    }
}

/// The closed folder of the tree that the pointer rests on. [`Drag`] has its own; files from the
/// Finder use one too.
#[derive(Clone, Default)]
pub struct Hover {
    folder: Option<String>,
    since_ms: u64,
    /// It was opened, or tried to.
    is_done: bool,
}

/// Without its path.
impl std::fmt::Debug for Hover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hover(..)")
    }
}

impl Hover {
    /// Says in each frame which closed folder is below the pointer.
    pub fn over(&mut self, closed: Option<&str>, now_ms: u64) {
        if self.folder.as_deref() != closed {
            self.folder = closed.map(str::to_owned);
            self.since_ms = now_ms;
            self.is_done = false;
        }
        // The clock was set back.
        self.since_ms = self.since_ms.min(now_ms);
    }

    /// When the folder opens.
    pub fn due_ms(&self) -> Option<u64> {
        let waits = self.folder.is_some() && !self.is_done;
        waits.then(|| self.since_ms.saturating_add(OPEN_AFTER_MS))
    }

    /// The folder to open now, once.
    pub fn take_open(&mut self, now_ms: u64) -> Option<String> {
        if self.due_ms().is_none_or(|due| now_ms < due) {
            return None;
        }
        self.is_done = true;
        self.folder.clone()
    }
}

#[derive(Clone, Default)]
enum State {
    #[default]
    Idle,
    Pressed {
        item: Item,
        from: Point,
    },
    Dragged {
        item: Item,
        at: Point,
        target: Option<String>,
    },
    /// The button can still be down.
    Stopped,
}

/// A row that is dragged onto a folder.
///
/// The window says [`Drag::press`] for each press in the list, and then once in each frame
/// [`Drag::frame`]. It says [`Drag::stop`] on Escape, when it loses the focus and when macOS takes the
/// pointer.
#[derive(Clone, Default)]
pub struct Drag {
    state: State,
    hover: Hover,
}

/// Without its paths.
impl std::fmt::Debug for Drag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Drag")
            .field("is_on", &self.is_on())
            .finish_non_exhaustive()
    }
}

impl Drag {
    /// The main button went down. `item` is what `Library::drag_item` gives for the row, `plain` is
    /// false with Ctrl or Cmd.
    pub fn press(&mut self, item: Option<Item>, at: Point, plain: bool) {
        self.hover = Hover::default();
        self.state = match item.filter(|item| plain && item.writable) {
            Some(item) => State::Pressed { item, from: at },
            None => State::Idle,
        };
    }

    /// Where the pointer is in this frame, what is below it now, and the button. Gives what the
    /// button did in the frame in which it is let go. When it is up without that, the row was let
    /// go outside of the window.
    pub fn frame(
        &mut self,
        at: Point,
        over: Over<'_>,
        button: Button,
        now_ms: u64,
    ) -> Option<Released> {
        match button {
            Button::Down => self.moved(at, over, now_ms),
            Button::Released => {
                self.moved(at, over, now_ms);
                return Some(self.release());
            }
            Button::Up => self.stop(),
        }
        None
    }

    fn moved(&mut self, at: Point, over: Over<'_>, now_ms: u64) {
        let item = match std::mem::take(&mut self.state) {
            State::Pressed { item, from } => {
                let way = (at.x - from.x).hypot(at.y - from.y);
                // Also when a point is no number.
                if way.is_nan() || way < SLOP {
                    self.state = State::Pressed { item, from };
                    return;
                }
                item
            }
            State::Dragged { item, .. } => item,
            other => {
                self.state = other;
                return;
            }
        };
        let closed = over.folder.filter(|_| over.is_closed);
        self.hover
            .over(closed.filter(|folder| !is_in(folder, &item.path)), now_ms);
        let target = move_target(&item, over.folder).map(str::to_owned);
        self.state = State::Dragged { item, at, target };
    }

    /// The pointer left the window with the button down. It can come back. Until then no folder opens, so
    /// there is nothing to wait for.
    pub fn outside(&mut self) {
        self.hover = Hover::default();
        if let State::Dragged { target, .. } = &mut self.state {
            *target = None;
        }
    }

    /// Whether a row is dragged. For [`crate::escape::On::dragging`] too.
    pub fn is_on(&self) -> bool {
        matches!(self.state, State::Dragged { .. })
    }

    /// The folder that gets a frame, because the row can go there.
    pub fn target(&self) -> Option<&str> {
        match &self.state {
            State::Dragged { target, .. } => target.as_deref(),
            _ => None,
        }
    }

    /// The name that floats next to the pointer, with its top left corner.
    pub fn label(&self) -> Option<(String, Point)> {
        let State::Dragged { item, at, .. } = &self.state else {
            return None;
        };
        let at = Point {
            x: at.x + 12.0,
            y: at.y + 8.0,
        };
        Some((one_line(name_of(&item.path), NAME), at))
    }

    pub fn stop(&mut self) {
        self.hover = Hover::default();
        if !matches!(self.state, State::Idle) {
            self.state = State::Stopped;
        }
    }

    fn release(&mut self) -> Released {
        self.hover = Hover::default();
        match std::mem::take(&mut self.state) {
            State::Idle | State::Pressed { .. } => Released::Click,
            State::Dragged {
                item,
                target: Some(to),
                ..
            } => Released::Move { item, to },
            State::Dragged { .. } | State::Stopped => Released::Nothing,
        }
    }

    /// When a closed folder opens.
    pub fn next_change_ms(&self) -> Option<u64> {
        self.hover.due_ms()
    }

    /// The folder of the tree to open now: give it to `Library::open_in_tree`.
    pub fn take_open(&mut self, now_ms: u64) -> Option<String> {
        self.hover.take_open(now_ms)
    }
}

/// How fast a list from `top` to `bottom` scrolls while something is dragged at `y`, in points per
/// second and up with a minus. A pointer that is a little outside counts as at the edge.
pub fn edge_scroll(y: f32, top: f32, bottom: f32) -> f32 {
    let speed = |inside: f32| {
        if (-EDGE..EDGE).contains(&inside) {
            FASTEST * (EDGE - inside.max(0.0)) / EDGE
        } else {
            0.0
        }
    };
    let (above, below) = (y - top, bottom - y);
    if above < below {
        -speed(above)
    } else {
        speed(below)
    }
}

/// The folder that `item` moves into over `over`.
pub fn move_target<'a>(item: &Item, over: Option<&'a str>) -> Option<&'a str> {
    over.filter(|folder| {
        item.writable
            && takes_files(folder)
            && parent_of(&item.path) != Some(folder)
            && !is_in(folder, &item.path)
    })
}

/// The folder that files go into which are dropped over `over`, or why they cannot.
pub fn file_target(over: Option<&str>) -> Result<&str, &'static str> {
    let folder = over.ok_or(NO_FOLDER)?;
    if takes_files(folder) {
        Ok(folder)
    } else {
        Err(NOT_WRITABLE)
    }
}
