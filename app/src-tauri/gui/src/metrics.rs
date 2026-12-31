//! Every size of the app: spacing, rows, columns, corners, icons and text. All in points.
//!
//! No other module writes such a number, `tests/design_rules.rs` sees to it. The sizes come from
//! the approved pictures; `DESIGN.md` says what each text style is for.

use egui::{FontId, Pos2, Vec2, pos2, vec2};

use crate::fonts;

// Spacing

pub const SPACE_2: f32 = 2.0;
pub const SPACE_4: f32 = 4.0;
pub const SPACE_6: f32 = 6.0;
pub const SPACE_8: f32 = 8.0;
pub const SPACE_12: f32 = 12.0;
pub const SPACE_16: f32 = 16.0;
pub const SPACE_20: f32 = 20.0;
pub const SPACE_24: f32 = 24.0;

// Rows and controls

/// A row of the sidebar.
pub const ROW: f32 = 30.0;
/// The room between two rows.
pub const ROW_GAP: f32 = SPACE_2;
/// A row of the wide table: a file, a folder, a note.
pub const TABLE_ROW: f32 = 34.0;
/// The heads of the wide table.
pub const TABLE_HEAD: f32 = 36.0;
/// The bar above the results of a search, with the switch for where it looks.
pub const SCOPE_BAR: f32 = 44.0;
/// A row with two lines: a new note in the small window, a result of a search.
pub const DOUBLE_ROW: f32 = 42.0;
/// The same for a note found by its text in the wide table. The room around its two lines says which
/// ones belong together.
pub const HIT_ROW: f32 = 60.0;
/// Why a part of a search failed, in the narrow list: up to three lines beside a button.
pub const PROBLEM_ROW: f32 = 72.0;
/// The button of a row in the recycle bin, wide enough for "Restoring...".
pub const RESTORE_W: f32 = 84.0;
/// A job in the open list at the foot of the library, with two lines, and the closed line.
pub const JOB_ROW: f32 = 48.0;
pub const JOB_LINE: f32 = 58.0;
/// From the middle of the first line of a job to the middle of the second one.
pub const JOB_LINE_GAP: f32 = 18.0;
/// The most height of the list of all jobs. More of it scrolls.
pub const JOBS_MAX_H: f32 = 220.0;
/// The card of a note in the narrow list.
pub const CARD: f32 = 96.0;
/// The row of a setting.
pub const SETTING_ROW: f32 = 76.0;
/// The same for one without a line below its title.
pub const SETTING_LINE: f32 = 56.0;
/// A button, a field, a drop-down.
pub const CONTROL: f32 = 28.0;
/// The room left and right of the text on a button.
pub const BUTTON_PAD: f32 = 18.0;
/// The room left and right of the text in a field, a drop-down and a menu.
pub const FIELD_PAD: f32 = 10.0;
/// A text field.
pub const FIELD_W: f32 = 240.0;
/// As narrow as a field for a name gets.
pub const SHORT_FIELD_W: f32 = 140.0;
/// A switch, and the radius of its knob.
pub const SWITCH: Vec2 = vec2(40.0, 22.0);
pub const SWITCH_KNOB: f32 = 8.0;
/// The box of a tick box.
pub const TICK: f32 = 15.0;
/// The bar of a progress.
pub const PROGRESS: Vec2 = vec2(120.0, 6.0);
/// The most height of a menu and of a box with code or a log. More of it scrolls.
pub const MENU_MAX_H: f32 = 320.0;
pub const CODE_MAX_H: f32 = 240.0;
/// The most height of a box with notes, without its edge.
pub const NOTES_MAX_H: f32 = 114.0;
/// The most lines of a list that stands on a page of the settings with all of its words. A longer one gets
/// a box with this height, where each line is as high as [`READING_LINE`].
pub const LIST_LINES: usize = 8;
pub const LIST_MAX_H: f32 = 168.0;
/// The least width of the text of a row. With less, the control goes below the text.
pub const ROW_TEXT_MIN: f32 = 200.0;
/// The width of a question or a form on top of a window, when the window has the room.
pub const SHEET_W: f32 = 420.0;
/// How far a folder is moved to the right for each folder above it.
pub const INDENT: f32 = SPACE_16;

// Windows and columns

/// The width of the small window under the menu bar icon.
pub const PANEL_W: f32 = 340.0;
/// Between the menu bar and the small window, and at least this much below it. Beside it is
/// [`SPACE_8`].
pub const PANEL_GAP: f32 = 6.0;
/// How far the mouse can be beside the menu bar icon that it clicked.
pub const ICON_NEAR: f32 = 2.0;
/// The least height of the small window.
pub const PANEL_MIN_H: f32 = 60.0;
/// From the left edge of the small window to its words. The mark of a state stands before them.
pub const PANEL_TEXT_X: f32 = 34.0;
/// The part at the foot of the small window.
pub const PANEL_FOOT: f32 = 52.0;
/// What stays of the part of the new notes when it has one note or none. With less room all above the
/// foot scrolls. More notes measure it themselves.
pub const PANEL_NOTES_MIN: f32 = 120.0;
/// A height in whole points can be less than what it was made for, but by no more than this.
pub const PANEL_ROUNDING: f32 = 1.0;
/// The library when it opens for the first time, and its smallest size.
pub const LIBRARY_SIZE: Vec2 = vec2(1180.0, 760.0);
pub const LIBRARY_MIN: Vec2 = vec2(880.0, 560.0);
/// The sidebar and the narrow list of the library.
pub const SIDEBAR_W: f32 = 220.0;
pub const LIST_W: f32 = 300.0;
/// How narrow and how wide a drag makes them.
pub const SIDEBAR_MIN: f32 = 180.0;
pub const SIDEBAR_MAX: f32 = 340.0;
pub const LIST_MIN: f32 = 260.0;
pub const LIST_MAX: f32 = 440.0;
/// What an open note keeps, however wide the others are.
pub const NOTE_MIN: f32 = 320.0;
/// Beside an open note the sidebar folds in a window that is narrower than this, and the list in one
/// that is narrower than the second.
pub const SIDEBAR_FOLDS: f32 = 1100.0;
pub const LIST_FOLDS: f32 = 900.0;
/// In a window that is at least this wide the open note shows its pages beside their text, else one of
/// them.
pub const NOTE_SPLITS: f32 = 1000.0;
/// The title of the open note keeps this much, as long as a button can go into a menu for it.
pub const NOTE_TITLE_MIN: f32 = 120.0;
/// The words and the values of the panel "Info", without the room around them.
pub const INFO_W: f32 = 260.0;
/// The line at the foot of the open note.
pub const NOTE_FOOT: f32 = 36.0;
/// The room around the pages, and the one below each of them for its number.
pub const PAGE_PAD: f32 = SPACE_16;
pub const PAGE_BELOW: f32 = 36.0;
/// The lines of the text of a note are not longer than this, which is about 72 letters.
pub const READING_W: f32 = 456.0;
/// About the size of a letter and of a line of it, for a text that was not laid out yet.
pub const READING_LETTER: Vec2 = vec2(6.5, READING_LINE);
/// How strong the bar below a wide table or a long line of code is while nobody points at it.
pub const BAR_AT_REST: f32 = 0.6;
/// From one line of the text of a note to the next one, of its biggest heading and of code.
pub const READING_LINE: f32 = 21.0;
pub const DISPLAY_LINE: f32 = 26.0;
pub const CODE_LINE: f32 = 18.0;
/// How far the words of a list stand to the right. Its marks are in this room.
pub const LIST_INDENT: f32 = SPACE_24;
/// The words in a diagram, and as small as they get so that all of it is in view. With less room it
/// scrolls, and then they are as small as [`DIAGRAM_TEXT_SCROLLS`].
pub const DIAGRAM_TEXT: f32 = 13.5;
pub const DIAGRAM_TEXT_WHOLE: f32 = 9.5;
pub const DIAGRAM_TEXT_SCROLLS: f32 = 11.0;
/// How far the renderer puts the words below the middle of their box in IBM Plex.
pub const DIAGRAM_TEXT_LOW: f32 = SPACE_2;
/// How high the renderer makes some of its lines, for each point of their words.
pub const DIAGRAM_LINE: f32 = 1.1;
/// The ground around the words of a message, over the lines that go through them.
pub const DIAGRAM_GROUND: f32 = SPACE_6;
/// The line of an arrow in a diagram.
pub const DIAGRAM_ARROW: f32 = 1.25;
/// A second try for a diagram that is too wide: many are drawn from top to bottom then.
pub const DIAGRAM_NARROW: f32 = 340.0;
/// A smaller picture has nothing in it.
pub const DIAGRAM_MIN: f32 = 20.0;
/// How many times as large a diagram is in the large view at most, before anybody zooms.
pub const DIAGRAM_LARGEST: f32 = 2.0;
/// How many times as large as in the text its zoom makes it there at least.
pub const DIAGRAM_ZOOM: f32 = 2.0;
/// The sign that a diagram gets large.
pub const DIAGRAM_SIGN: f32 = SPACE_20;
/// The room below a diagram for the bar that scrolls it.
pub const DIAGRAM_BAR: f32 = SPACE_12;
/// The dot before an item of a list.
pub const LIST_DOT: f32 = SPACE_4;
/// The room around the words of a cell.
pub const CELL_PAD: Vec2 = vec2(SPACE_8, SPACE_6);
/// In a table that scrolls sideways a cell with many words is not wider than this.
pub const CELL_MAX: f32 = 200.0;
/// The line below a word that a search found in the text of a note.
pub const FOUND_LINE: f32 = 1.5;
/// How fast a text scrolls while the pointer marks above or below it: so many times in a second as far
/// as it is away.
pub const PULL: f32 = 12.0;
/// How far an arrow scrolls the open note.
pub const SCROLL_STEP: f32 = 48.0;
/// The part of the line between two columns that can be dragged.
pub const GRAB: f32 = SPACE_8;
/// The buttons of macOS stand in the left top corner of the library. This is the first place right
/// of them, and the first one below them in the sidebar.
pub const WINDOW_BUTTONS_W: f32 = 78.0;
pub const SIDEBAR_TOP: f32 = 57.0;
/// The search field of the library.
pub const SEARCH_W: f32 = 190.0;
/// The path beside it keeps two thirds of a narrow bar.
pub fn search_width(bar: f32) -> f32 {
    (bar / 3.0).clamp(SEARCH_MIN, SEARCH_W)
}
const SEARCH_MIN: f32 = 110.0;
/// The least of a folder of the path that is cut. With less room it is left out.
pub const PATH_PART_MIN: f32 = 48.0;
/// The columns of the wide table. The names take what is left.
pub const TIME_W: f32 = 160.0;
pub const SIZE_W: f32 = 128.0;
pub const PAGES_W: f32 = 64.0;
/// The bin has more columns and a button, so its times and sizes are narrower.
pub const BIN_TIME_W: f32 = 112.0;
pub const BIN_SIZE_W: f32 = 72.0;
/// Where the lines of a card start, below its top edge.
pub const CARD_TEXT_Y: f32 = 30.0;
/// The folder of a card whose text is still to come. With two lines of text it stands at the same height.
pub const CARD_FOLDER_Y: f32 = 68.0;
/// The mark of a new note, which stands before its name.
pub const NEW_DOT: f32 = SPACE_6;
/// The width of a text that stands alone in an empty list.
pub const EMPTY_W: f32 = 320.0;
/// The red dot of the menu bar icon, in its 18 points: its middle, and a radius in the empty ring around it.
pub const TRAY_DOT: Pos2 = pos2(14.2, 3.8);
pub const TRAY_DOT_RADIUS: f32 = 3.5;
/// The pixels of its pictures for each point.
pub const TRAY_SCALE: f64 = 2.0;
/// The settings when they open for the first time, their smallest size and their sidebar.
pub const SETTINGS_SIZE: Vec2 = vec2(780.0, 500.0);
pub const SETTINGS_MIN: Vec2 = vec2(640.0, 480.0);
pub const SETTINGS_SIDEBAR_W: f32 = 200.0;
/// The room around a page of the settings. In a wide window its rows are not wider than the second.
pub const SETTINGS_PAD: Vec2 = vec2(32.0, SPACE_24);
pub const SETTINGS_ROW_W: f32 = 640.0;
/// The paper below the ink of a line, and the higher one with a bar to scroll it. The room around the ink
/// is inside of it.
pub const INK_H: f32 = 70.0;
pub const INK_SCROLLS_H: f32 = 86.0;
pub const INK_PAD: Vec2 = vec2(10.0, SPACE_8);
/// The pen, however large the ink is drawn.
pub const PEN: f32 = 1.75;
/// How high a capital letter is at least that the model wrote. A long line of them scrolls.
pub const INK_LETTER: f32 = 20.0;
/// The field for an own line. It leaves the room for "Write" beside the words of its row.
pub const OWN_LINE_W: f32 = 200.0;
/// The icon of the app on the page About.
pub const APP_ICON: f32 = 96.0;
/// The bar on top of a column: the path, the search field.
pub const TOP_BAR: f32 = 50.0;
/// The bar at the foot of a column.
pub const FOOT_BAR: f32 = 48.0;

// Lines and corners

/// A line between two parts, and the edge of a control.
pub const LINE: f32 = 1.0;
/// The mark around what has the keyboard focus.
pub const FOCUS_LINE: f32 = 2.0;
/// The room between a control and the mark of the focus around it.
pub const FOCUS_GAP: f32 = SPACE_2;
/// The bar that shows where the next letter goes.
pub const TEXT_CURSOR: f32 = 1.5;
/// The corners of a control and of a row.
pub const RADIUS: u8 = 6;
/// The corners of what stands inside a control: the chosen part of a choice, a tick box.
pub const RADIUS_INNER: u8 = 4;
/// The corners of a window and of a menu that Notedown draws itself.
pub const RADIUS_WINDOW: u8 = 12;
/// The corners of a page.
pub const RADIUS_PAGE: u8 = 3;
/// The shadow of a menu.
pub const SHADOW_OFFSET: [i8; 2] = [0, 4];
pub const SHADOW_BLUR: u8 = 16;

// Icons and marks

/// An icon in a row or in a field.
pub const ICON: f32 = 16.0;
/// The arrow of a drop-down, of a folder in the tree and between the parts of a path.
pub const ICON_SMALL: f32 = 12.0;
/// The dot of a state.
pub const DOT: f32 = 8.0;
/// The line of a mark that is not filled.
pub const MARK_LINE: f32 = 1.5;

// Motion

/// How long a change of a control takes, in seconds.
pub const MOTION: f32 = 0.1;
/// How long a copy button says that the text was copied, in seconds.
pub const COPIED: f64 = 1.5;

// Text

/// The names and the text of the app.
pub fn body() -> FontId {
    fonts::regular(13.5)
}

/// Body text of a selected row, and a name that stands above a second line.
pub fn body_medium() -> FontId {
    fonts::medium(13.5)
}

/// The name on a card and the last part of a path.
pub fn body_strong() -> FontId {
    fonts::semibold(13.5)
}

/// What explains or belongs to a line above or beside it: dates, sizes, the lines of a card.
pub fn secondary() -> FontId {
    fonts::regular(13.0)
}

/// The text on a button.
pub fn button() -> FontId {
    fonts::medium(13.0)
}

/// The smallest text: times and states.
pub fn small() -> FontId {
    fonts::regular(12.0)
}

/// The name of a group of rows, and the heads of a table.
pub fn small_medium() -> FontId {
    fonts::medium(12.0)
}

/// The name of a list or a window, and the state in the small window.
pub fn title() -> FontId {
    fonts::semibold(15.0)
}

/// The name of a page of the settings, and the biggest heading in a note.
pub fn display() -> FontId {
    fonts::semibold(20.0)
}

/// The text of a note.
pub fn reading() -> FontId {
    fonts::regular(14.0)
}

/// Strong words, a small heading and the head of a table in the text of a note.
pub fn reading_strong() -> FontId {
    fonts::semibold(14.0)
}

/// A letter above or below its line in the text of a note.
pub fn raised() -> FontId {
    fonts::regular(10.0)
}

/// A heading in the text of a note.
pub fn heading() -> FontId {
    fonts::semibold(16.0)
}

/// Code, commands and paths to copy.
pub fn mono() -> FontId {
    fonts::mono(13.0)
}

/// An address that somebody types off the screen.
pub fn mono_large() -> FontId {
    fonts::mono(20.0)
}

/// Every text style, for the tests and for [`crate::fonts`].
pub fn text_styles() -> [FontId; 15] {
    [
        body(),
        body_medium(),
        body_strong(),
        secondary(),
        button(),
        small(),
        small_medium(),
        title(),
        display(),
        reading(),
        reading_strong(),
        raised(),
        heading(),
        mono(),
        mono_large(),
    ]
}
