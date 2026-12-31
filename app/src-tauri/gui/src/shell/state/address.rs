//! The address of this Mac for the Supernote: when somebody looks for it, and who shows it.

use notedown_app_core::device_address::Addresses;
use notedown_app_core::supervisor::ChildState;

use super::{Arc, State, settings_id};

impl State {
    /// Lets the core look when a page with the address comes into view, and once when the server of this
    /// Mac runs for a Supernote that it knows. From then on the core looks by itself when something
    /// changes. Without one of the two nobody asks the network anything.
    pub(super) fn needs_address(&mut self) {
        let shows = self.settings_are_seen() && self.pages.needs_address();
        let comes = shows && !std::mem::replace(&mut self.shows_address, shows);
        self.shows_address = shows;
        if comes || (!self.follows_address && self.serves_a_supernote()) {
            self.follows_address = true;
            self.engine.look_at_address();
        }
    }

    fn serves_a_supernote(&self) -> bool {
        let Some(status) = &self.status else {
            return false;
        };
        let runs = matches!(status.server.state, Some(ChildState::Running { .. }));
        let device = &status.device;
        runs && (device.name.is_some() || device.last_sync_ms.is_some())
    }

    pub(super) fn has_address(&mut self, address: Addresses) {
        self.pages.know_address(address.clone());
        self.address = Some(Arc::new(address));
        self.look_if_seen();
        self.look_at_settings();
        if self.settings_are_seen() {
            self.ctx.request_repaint_of(settings_id());
        }
    }
}
