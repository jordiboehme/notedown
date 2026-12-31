//! The pages: their names and the groups of the sidebar.

use crate::SettingsPage::{
    self, About, Account, Agents, General, Handwriting, Notifications, Ocr, Server, Setup,
    Supernote,
};

/// The parts of the sidebar from top to bottom, with the name of the ones that have one.
pub const GROUPS: [(Option<&str>, &[SettingsPage]); 4] = [
    (None, &[General, Notifications]),
    (Some("Your notes"), &[Supernote, Agents, Ocr, Handwriting]),
    (Some("Connection"), &[Server, Account]),
    (None, &[Setup, About]),
];

impl SettingsPage {
    pub fn title(self) -> &'static str {
        match self {
            General => "General",
            Notifications => "Notifications",
            Supernote => "Supernote",
            Agents => "Agents",
            Ocr => "OCR",
            Handwriting => "Handwriting",
            Server => "Server",
            Account => "Account",
            Setup => "Setup",
            About => "About",
        }
    }
}
