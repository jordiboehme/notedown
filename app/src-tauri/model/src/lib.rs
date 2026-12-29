//! What the windows of Notedown show, as plain data: which lines, which buttons and which words.
//!
//! No UI, no threads and no clock. The time comes in as `now_ms`, and what macOS says about dates
//! comes in as [`time::LocalTime`]. So a test can ask for every state.

pub mod panel;
pub mod text;
pub mod time;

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
