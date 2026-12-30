//! The field for a name: in a row of the list or of the tree, or above the first row for a new folder.

use egui::text::{CCursor, CCursorRange};
use egui::{Id, Rect, Ui, vec2};
use notedown_app_model::library::NameAt;
use notedown_app_model::names::{End, NameField};

use super::{Frame, Part};
use crate::{metrics, widgets};

/// What the user did with a field.
pub(super) struct Typed {
    pub id: Id,
    pub is_entered: bool,
    pub is_left: bool,
}

/// Draws `field` in the middle of `place`. When it shows for the first time and with `takes_focus` it has
/// the focus.
pub(super) fn name_field(
    ui: &mut Ui,
    place: Rect,
    name: &str,
    field: &mut NameField,
    takes_focus: bool,
) -> Typed {
    let selected = field.take_selection();
    let size = vec2(place.width(), metrics::CONTROL);
    let place = Rect::from_center_size(place.center(), size);
    let mut part = ui.new_child(egui::UiBuilder::new().max_rect(place));
    // The ring of the focus is around the field, for the first row and the last one outside of what
    // scrolls.
    let seen = ui.clip_rect().expand(metrics::SPACE_4);
    part.set_clip_rect(place.expand(metrics::SPACE_6).intersect(seen));
    let edit = widgets::TextField::new(name, &mut field.text).width(place.width());
    let response = edit.show(&mut part);
    let id = response.id;
    let typed = Typed {
        id,
        is_entered: widgets::entered(&response),
        is_left: response.lost_focus() && selected.is_none(),
    };
    if let Some(selected) = selected {
        widgets::forget_typing(ui.ctx(), id);
        let (from, to) = (CCursor::new(selected.start), CCursor::new(selected.end));
        widgets::select(ui, id, CCursorRange::two(from, to));
        if takes_focus {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        ui.ctx().request_repaint();
    }
    typed
}

impl Frame<'_> {
    /// Where a name is typed now.
    pub(super) fn name_at(&mut self) -> Option<NameAt> {
        self.library.name_field().map(|(at, _)| at)
    }

    /// The room above the first row for the name of a new folder.
    pub(super) fn new_folder_room(&mut self) -> f32 {
        if matches!(self.name_at(), Some(NameAt::NewFolder)) {
            metrics::TABLE_ROW + metrics::ROW_GAP
        } else {
            0.0
        }
    }

    /// Draws the field of the name that is typed.
    pub(super) fn typed_name(&mut self, ui: &mut Ui, place: Rect) {
        let id = self.root.with("name");
        let Some((at, field)) = self.library.name_field() else {
            return;
        };
        let mut part = ui.new_child(egui::UiBuilder::new().scope_id(id).max_rect(place));
        let (name, back) = match at {
            NameAt::NewFolder => ("Name of the new folder", Part::List),
            NameAt::Row(_) => ("New name", Part::List),
            NameAt::TreeRow(_) => ("New name", Part::Tree),
        };
        let typed = name_field(&mut part, place, name, field, true);
        self.window.name_id = Some(typed.id);
        if typed.is_entered {
            self.end_name(End::Return, back);
        } else if typed.is_left {
            self.library.end_name(End::Left);
            self.acted = true;
        } else {
            // The field has the focus now, not what a menu went back to.
            self.window.wants = None;
        }
    }

    /// Ends the name with a key, and the focus goes back to where it was typed.
    pub(super) fn end_name(&mut self, how: End, back: Part) {
        self.library.end_name(how);
        self.window.wants = Some(back);
        self.acted = true;
    }
}
