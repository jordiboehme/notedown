//! The menu of a right click in a text: Cut, Copy, Paste and Select All, as far as they apply.
//!
//! The text keeps the focus while the menu is open, so what is selected stays visible. The menu
//! therefore takes its keys before the text is drawn, and typing does nothing until it is closed.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use egui::accesskit::Role;
use egui::text::{CCursor, CCursorRange};
use egui::{
    Event, Id, Key, PointerButton, Popup, PopupCloseBehavior, PopupKind, Pos2, Response, Sense,
    TextBuffer, Ui, Vec2, ViewportCommand, WidgetInfo, vec2,
};

use super::field::{select, selection};
use super::picker::{entry, menu_width, take_key};
use crate::metrics;

/// What may be done with a text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Edit,
    /// Only to be read: a command, a log.
    Read,
    /// A password: nothing in it can be copied.
    Secret,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl Action {
    fn text(self) -> &'static str {
        match self {
            Self::Cut => "Cut",
            Self::Copy => "Copy",
            Self::Paste => "Paste",
            Self::SelectAll => "Select All",
        }
    }
}

fn actions(access: Access, empty: bool, selected: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    if selected && access == Access::Edit {
        actions.push(Action::Cut);
    }
    if selected && access != Access::Secret {
        actions.push(Action::Copy);
    }
    if access != Access::Read {
        actions.push(Action::Paste);
    }
    if !empty {
        actions.push(Action::SelectAll);
    }
    actions
}

/// What [`before`] found out for [`after`].
pub(super) struct Before {
    /// Cut changed the text.
    pub changed: bool,
    range: Option<CCursorRange>,
    focused: bool,
    /// What has to be selected after this frame. egui takes the focus and the selection from the
    /// text when somebody clicks in the menu.
    keep: Option<CCursorRange>,
}

#[derive(Clone, Copy)]
struct Open {
    at: Pos2,
    range: CCursorRange,
    /// The [`print`] of the text that `range` belongs to.
    text: u64,
    marked: Option<usize>,
}

/// Tells whether a text is still the same one, without keeping it.
fn print(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn menu_id(field: Id) -> Id {
    field.with("text menu")
}

/// Draws the open menu and does what was chosen. Call it before the text `id` is drawn.
pub(super) fn before(ui: &Ui, id: Id, text: &mut dyn TextBuffer, access: Access) -> Before {
    let menu = menu_id(id);
    let mut before = Before {
        changed: false,
        range: selection(ui, id),
        focused: ui.memory(|memory| memory.has_focus(id)),
        keep: None,
    };
    let ctx = ui.ctx();
    if !Popup::is_id_open(ctx, menu) {
        return before;
    }
    let Some(mut open) = ctx.data(|data| data.get_temp::<Open>(menu)) else {
        return before;
    };
    if open.text != print(text.as_str()) {
        // Somebody else changed the text, so nobody knows what is selected now.
        Popup::close_id(ctx, menu);
        ctx.request_repaint();
        return before;
    }
    let actions = actions(access, text.as_str().is_empty(), !open.range.is_empty());
    let texts: Vec<&str> = actions.iter().map(|action| action.text()).collect();

    let last = texts.len().saturating_sub(1);
    if take_key(ctx, Key::ArrowDown) {
        open.marked = Some(open.marked.map_or(0, |marked| (marked + 1).min(last)));
    }
    if take_key(ctx, Key::ArrowUp) {
        open.marked = Some(open.marked.map_or(last, |marked| marked.saturating_sub(1)));
    }
    let leave = take_key(ctx, Key::Escape);
    // Return and Space belong to the menu, also when no entry is marked.
    let mut chosen = None;
    let press = take_key(ctx, Key::Enter) | take_key(ctx, Key::Space);
    if press {
        chosen = open.marked;
    }
    take_typing(ctx);

    let shown = Popup::new(menu, ctx.clone(), open.at, ui.layer_id())
        .kind(PopupKind::Popup)
        .open_memory(None)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .accessible_name("Text")
        .show(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let width = menu_width(ui, &texts, false);
            for (i, text) in texts.iter().enumerate() {
                let (_, rect) = ui.allocate_space(vec2(width, metrics::CONTROL));
                // No stop for Tab: the focus stays in the text.
                let response = ui.interact(rect, menu.with(i), Sense::CLICK);
                response.widget_info(|| WidgetInfo::labeled(Role::MenuItem, true, text));
                if response.hovered() && ui.input(|input| input.pointer.delta() != Vec2::ZERO) {
                    open.marked = Some(i);
                }
                if response.clicked() {
                    chosen = Some(i);
                }
                entry(ui, rect, text, None, open.marked == Some(i), true);
            }
        });
    if shown.is_some_and(|shown| shown.response.contains_pointer()) {
        before.keep = Some(open.range);
    }
    ctx.data_mut(|data| data.insert_temp(menu, open));

    if chosen.is_some() || leave || press {
        Popup::close_id(ctx, menu);
        before.keep = Some(open.range);
    }
    match chosen.and_then(|chosen| actions.get(chosen)) {
        Some(Action::Cut) => {
            ctx.copy_text(open.range.slice_str(text.as_str()).to_owned());
            let cursor = text.delete_selected(&open.range);
            before.keep = Some(CCursorRange::one(cursor));
            before.changed = true;
        }
        Some(Action::Copy) => ctx.copy_text(open.range.slice_str(text.as_str()).to_owned()),
        Some(Action::Paste) => {
            // eframe reads the clipboard and sends the text to what has the focus.
            ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
            ctx.request_repaint();
        }
        Some(Action::SelectAll) => {
            let end = CCursor::new(text.as_str().chars().count());
            before.keep = Some(CCursorRange::two(CCursor::default(), end));
        }
        None => {}
    }
    before
}

/// Takes what would change the text or its selection.
fn take_typing(ctx: &egui::Context) {
    ctx.input_mut(|input| {
        input.events.retain(|event| {
            !matches!(
                event,
                Event::Key { .. }
                    | Event::Text(_)
                    | Event::Paste(_)
                    | Event::Cut
                    | Event::Copy
                    | Event::Ime(_)
            )
        });
    });
}

/// Whether the menu of the text `id` is open.
pub(super) fn is_open(ui: &Ui, id: Id) -> bool {
    Popup::is_id_open(ui.ctx(), menu_id(id))
}

/// Whether the main button went down, or up, with Ctrl in this frame.
fn button_with_ctrl(ui: &Ui, down: bool) -> bool {
    let with_ctrl = |event: &Event| {
        matches!(
            event,
            Event::PointerButton { button: PointerButton::Primary, pressed, modifiers, .. }
                if *pressed == down && modifiers.ctrl
        )
    };
    ui.input(|input| input.events.iter().any(with_ctrl))
}

/// Opens the menu on a right click, or on a click with Ctrl. Call it after `text` was drawn.
pub(super) fn after(ui: &Ui, field: &Response, text: &str, before: Before) {
    let ctx = ui.ctx();
    let menu = menu_id(field.id);
    let kept = menu.with("kept");
    // egui puts the cursor under the pointer on every press, also with the right button. What was
    // selected has to stay then.
    let pressed = ui.input(|input| input.pointer.secondary_pressed()) || button_with_ctrl(ui, true);
    if pressed && field.contains_pointer() {
        let range = before
            .range
            .filter(|range| before.focused && !range.is_empty());
        ctx.data_mut(|data| data.insert_temp(kept, range.map(|range| (range, print(text)))));
        if let Some(range) = range {
            select(ui, field.id, range);
        }
    }
    if (field.secondary_clicked() || field.clicked() && button_with_ctrl(ui, false))
        && ui.is_enabled()
    {
        let range = ctx
            .data(|data| data.get_temp::<Option<(CCursorRange, u64)>>(kept))
            .flatten()
            .filter(|(_, of)| *of == print(text))
            .map(|(range, _)| range)
            .or_else(|| selection(ui, field.id))
            .unwrap_or_default();
        select(ui, field.id, range);
        let at = ui
            .input(|input| input.pointer.interact_pos())
            .unwrap_or(field.rect.center());
        let open = Open {
            at,
            range,
            text: print(text),
            marked: None,
        };
        ctx.data_mut(|data| data.insert_temp(menu, open));
        Popup::open_id(ctx, menu);
        ctx.request_repaint();
    } else if let Some(range) = before.keep {
        ctx.memory_mut(|memory| memory.request_focus(field.id));
        select(ui, field.id, range);
        if !Popup::is_id_open(ctx, menu) {
            // The text was drawn with the old selection.
            ctx.request_repaint();
        }
    }
}
