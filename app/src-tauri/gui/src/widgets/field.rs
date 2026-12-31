use egui::text::{CCursor, CCursorRange};
use egui::{
    Align2, CornerRadius, Frame, Id, Key, Margin, Response, Sense, Stroke, TextBuffer, TextEdit,
    Ui, UiBuilder, pos2, text_edit::TextEditOutput, text_edit::TextEditState, vec2,
};

use super::focus::id_of;
use super::{focus_ring, key_goes_down, one_line, room, text_menu, whole_text};
use crate::bidi::{Start, tooltip};
use crate::icons::{self, Icon};
use crate::{metrics, theme};

/// A field for one line of text, see [`text_field`] for the short form.
pub struct TextField<'a> {
    name: &'a str,
    text: &'a mut String,
    hint: &'a str,
    icon: Option<Icon>,
    longest: usize,
    width: f32,
    locked: bool,
}

impl<'a> TextField<'a> {
    pub fn new(name: &'a str, text: &'a mut String) -> Self {
        Self {
            name,
            text,
            hint: "",
            icon: None,
            longest: usize::MAX,
            width: metrics::FIELD_W,
            locked: false,
        }
    }

    /// An example of what goes in, shown while the field is empty. It is not the name of the field.
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    /// A picture at the start of the field, a magnifying glass for a search.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// How many characters go in.
    pub fn longest(mut self, characters: usize) -> Self {
        self.longest = characters;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// While `locked` the text can be marked and copied but not changed, and the field keeps the focus. One
    /// that is turned off would lose it.
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let look = Look {
            name: self.name,
            hint: self.hint,
            icon: self.icon,
            width: self.width,
            longest: self.longest,
            access: if self.locked {
                text_menu::Access::Read
            } else {
                text_menu::Access::Edit
            },
        };
        let id = id_of(ui, self.name);
        let (output, response) = if self.locked {
            look.show(ui, id, &mut self.text.as_str())
        } else {
            look.show(ui, id, self.text)
        };
        let cut = output.galley.size().x > output.text_clip_rect.width();
        if cut && !response.has_focus() {
            tooltip(response, self.text.as_str(), Start::AsWritten)
        } else {
            response
        }
    }
}

/// A field for one line of text. The text next to it is no name for VoiceOver, so `name` is.
pub fn text_field(ui: &mut Ui, name: &str, text: &mut String) -> Response {
    TextField::new(name, text).show(ui)
}

/// A field with its name above it. `field` draws it and gets the name:
/// `labelled(ui, "E-mail", |ui, name| text_field(ui, name, &mut email))`. A click on the name goes
/// into the field.
pub fn labelled(
    ui: &mut Ui,
    name: &str,
    field: impl FnOnce(&mut Ui, &str) -> Response,
) -> Response {
    let builder = UiBuilder::new().id_salt(("labelled", name));
    ui.scope_builder(builder, |ui| {
        ui.spacing_mut().item_spacing.y = metrics::SPACE_6;
        let p = theme::palette(ui);
        let colour = if ui.is_enabled() { p.ink } else { p.muted };
        let font = metrics::secondary();
        let line = one_line(ui, name, font, colour, room(ui));
        let (_, rect) = ui.allocate_space(line.size());
        // Not a stop for Tab and nothing for VoiceOver: the field has the same name.
        let label = ui.interact(rect, ui.scope_id().with("name"), Sense::CLICK);
        ui.painter().galley(rect.min, line.clone(), colour);
        let label = whole_text(label, &line, name);
        let field = field(ui, name);
        if label.clicked() && ui.is_enabled() {
            field.request_focus();
        }
        field
    })
    .inner
}

/// Whether Return was pressed in the field. The field keeps the focus, so whoever made a mistake can
/// go on typing. A held key counts once, and Return with Cmd, Ctrl or Option does not count.
///
/// This is for a field without a button, a new name for a folder for example. A form uses
/// [`Button::on_return`](super::Button::on_return), which does nothing while the button is busy.
pub fn entered(field: &Response) -> bool {
    field.has_focus() && field.ctx.input(|input| key_goes_down(input, Key::Enter))
}

/// What a text field and a password field have in common.
pub(super) struct Look<'a> {
    pub name: &'a str,
    pub hint: &'a str,
    pub icon: Option<Icon>,
    pub width: f32,
    pub longest: usize,
    pub access: text_menu::Access,
}

impl Look<'_> {
    pub fn show(
        self,
        ui: &mut Ui,
        id: Id,
        text: &mut dyn TextBuffer,
    ) -> (TextEditOutput, Response) {
        let menu = text_menu::before(ui, id, text, self.access);

        let p = theme::palette(ui);
        let enabled = ui.is_enabled();
        let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
        let (ground, edge, colour) = if !enabled {
            (egui::Color32::TRANSPARENT, p.rule, p.muted)
        } else if hovered && !ui.memory(|memory| memory.has_focus(id)) {
            (p.field, p.ink, p.ink)
        } else {
            (p.field, theme::edge(ui), p.ink)
        };
        let pad = metrics::FIELD_PAD - metrics::LINE;
        let left = match self.icon {
            Some(_) => pad + metrics::ICON + metrics::SPACE_6,
            None => pad,
        };
        let frame = Frame::new()
            .fill(ground)
            .stroke(Stroke::new(metrics::LINE, edge))
            .corner_radius(CornerRadius::same(metrics::RADIUS))
            .inner_margin(Margin {
                left: left as i8,
                right: pad as i8,
                top: 0,
                bottom: 0,
            });
        let size = vec2(self.width.min(room(ui)), metrics::CONTROL);
        let output = TextEdit::singleline(&mut *text)
            .id(id)
            .password(self.access == text_menu::Access::Secret)
            .hint_text(self.hint)
            .char_limit(self.longest)
            .font(metrics::secondary())
            .text_color(colour)
            .align(Align2::LEFT_CENTER)
            .frame(frame)
            .desired_width(size.x)
            .min_size(size)
            // Return is for the form, see `entered`.
            .return_key(None)
            .show(ui);
        let mut response = output.response.response.clone().accessible_name(self.name);
        if let Some(icon) = self.icon {
            let x = response.rect.left() + metrics::FIELD_PAD + metrics::ICON * 0.5;
            let at = pos2(x, response.rect.center().y);
            icons::paint(ui, icon, at, metrics::ICON, p.muted);
        }
        focus_ring(ui, &response, response.rect, metrics::RADIUS);
        if menu.changed {
            response.mark_changed();
        }
        text_menu::after(ui, &response, text.as_str(), menu);
        (output, response)
    }
}

/// The place of the cursor and the selection of the field `id`.
pub(super) fn selection(ui: &Ui, id: Id) -> Option<CCursorRange> {
    TextEdit::load_state(ui.ctx(), id)?.cursor.char_range()
}

/// Selects a part of the text in the field `id`.
pub(crate) fn select(ui: &Ui, id: Id, range: CCursorRange) {
    let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(range));
    state.store(ui.ctx(), id);
}

/// Forgets the cursor of the field `id` and what an undo would bring back.
pub(crate) fn forget_typing(ctx: &egui::Context, id: Id) {
    TextEditState::default().store(ctx, id);
}

/// Gives the field `id` the focus with all its `text` selected.
pub(crate) fn select_all(ui: &Ui, id: Id, text: &str) {
    let end = CCursor::new(text.chars().count());
    ui.memory_mut(|memory| memory.request_focus(id));
    select(ui, id, CCursorRange::two(CCursor::default(), end));
}
