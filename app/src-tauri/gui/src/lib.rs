//! The windows of Notedown in egui. This crate only draws and asks. What the app knows and does
//! belongs to `notedown-app-core`, and which words and buttons a window has to
//! `notedown-app-model`.

mod bidi;
pub mod diagram;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod files;
pub mod fonts;
pub mod icons;
pub mod library;
pub mod local_time;
pub mod metrics;
mod motion;
mod note;
pub mod page_picture;
pub mod panel;
pub mod settings;
pub mod shell;
pub mod theme;
pub mod widgets;
pub mod worker;
