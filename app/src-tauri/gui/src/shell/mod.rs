//! What is around the windows: the menu bar icon, the menus, the Dock, start and quit.
//!
//! [`inbox::Message`] says what happened, [`state`] what follows from it, and [`state::Effect`] what macOS
//! has to do.

pub mod app;
mod app_menu;
pub mod autostart;
mod dialogs;
pub mod engine;
pub mod inbox;
mod listen;
mod mac;
pub mod panel_place;
#[cfg(not(feature = "fake"))]
mod real;
#[cfg(feature = "fake")]
mod script;
pub mod single;
#[cfg(feature = "fake")]
mod spoken;
pub mod start;
pub mod state;
pub mod told;
mod tray;
mod turns;
pub mod voice_over;
pub mod windows;
pub mod worker;
