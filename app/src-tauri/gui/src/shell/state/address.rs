//! The address of this Mac for the Supernote: when somebody looks for it, and who shows it.

use notedown_app_core::device_address::Addresses;
use notedown_app_core::menu_model::{TrayIconKind, tray_icon_for};
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::settings::address::lost_at_home;

use super::{Arc, Effect, State, settings_id};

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

    pub(super) fn has_address(&mut self, address: Addresses, out: &mut Vec<Effect>) {
        self.pages.know_address(address.clone());
        self.address = Some(Arc::new(address));
        self.dot(out);
        self.look_if_seen();
        self.look_at_settings();
        if self.settings_are_seen() {
            self.ctx.request_repaint_of(settings_id());
        }
    }

    /// The dot of the menu bar icon: something needs a look.
    pub(super) fn dot(&mut self, out: &mut Vec<Effect>) {
        let Some(status) = &self.status else { return };
        let runs = matches!(status.server.state, Some(ChildState::Running { .. }));
        let is_lost = || self.address.as_deref().and_then(lost_at_home).is_some();
        let has_dot =
            tray_icon_for(&status.attention) == TrayIconKind::Attention || (runs && is_lost());
        if std::mem::replace(&mut self.has_dot, has_dot) != has_dot {
            out.push(Effect::Icon(has_dot));
        }
    }
}
