//! What is around the windows: the menu bar icon, the menus, the Dock, start and quit.
//!
//! [`inbox::Message`] says what happened, [`state`] what follows from it, and [`state::Effect`] what macOS
//! has to do.

pub mod autostart;
pub mod engine;
pub mod inbox;
pub mod panel_place;
pub mod single;
pub mod start;
pub mod state;
pub mod windows;
pub mod worker;
