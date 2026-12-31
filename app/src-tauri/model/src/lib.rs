//! What the windows of Notedown show, as plain data: which lines, which buttons and which words.
//!
//! No UI, no threads and no clock. The time comes in as `now_ms`, and what macOS says about dates
//! comes in as [`time::LocalTime`]. So a test can ask for every state.

pub mod actions;
pub mod bin;
pub mod command;
pub mod diagram;
pub mod drag;
pub mod escape;
pub mod file_command;
pub mod first_lines;
pub mod format;
mod here;
pub mod info;
pub mod jobs;
pub mod library;
pub mod listings;
pub mod markdown;
mod marks;
pub mod names;
pub mod note;
pub mod note_scroll;
pub mod notes_lists;
pub mod page_images;
pub mod panel;
pub mod paths;
pub mod pdfs;
pub mod place;
pub mod rows;
pub mod search;
pub mod seen;
pub mod selection;
pub mod sort;
pub mod text;
pub mod time;
pub mod tree;
pub mod work;

/// The place of each name among the given ones, in the order of the Finder; the same names have the
/// same place. In the app this is `notedown_app_core::name_order::places`. It takes tens of
/// milliseconds for a large folder, so what needs it is made on a worker.
pub type NameOrder<'a> = &'a dyn Fn(&[&str]) -> Vec<u32>;

/// A page of the settings, in the order of their sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    General,
    Notifications,
    Supernote,
    Agents,
    Ocr,
    Handwriting,
    Server,
    Account,
    Setup,
    About,
}
