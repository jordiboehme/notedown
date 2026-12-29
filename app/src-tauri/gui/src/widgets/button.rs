use egui::accesskit::Role;
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Response, Sense, Stroke, StrokeKind, Tooltip, Ui,
    Vec2, WidgetInfo, vec2,
};

use super::{focus_ring, one_line, room, whole_text, width_of};
use crate::icons::{self, Icon};
use crate::{metrics, theme};

/// What a button is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// What most people want to do here. At most one in a window.
    Main,
    Plain,
    /// Something is gone after it. It has a red edge and gets red under the pointer.
    Danger,
}

/// A button with a word, see [`button`] for the short form.
pub struct Button<'a> {
    text: &'a str,
    kind: Kind,
    busy: bool,
}

impl<'a> Button<'a> {
    pub fn new(text: &'a str, kind: Kind) -> Self {
        Self {
            text,
            kind,
            busy: false,
        }
    }

    /// While `busy` the button keeps the focus, but a press does nothing. The text should say what
    /// goes on, "Logging in" for example. A button that is only turned off would lose the focus.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    /// The width the button takes when it has the room.
    pub(super) fn width(&self, ui: &Ui) -> f32 {
        width_of(ui, self.text, metrics::button()) + metrics::BUTTON_PAD + metrics::BUTTON_PAD
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let width = self.width(ui).min(room(ui)).max(metrics::CONTROL);
        self.show_wide(ui, width)
    }

    /// The button with a set width.
    pub(super) fn show_wide(self, ui: &mut Ui, width: f32) -> Response {
        let sense = if self.busy {
            Sense::focusable_noninteractive()
        } else {
            Sense::click()
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, metrics::CONTROL), sense);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), self.text));
        if self.busy {
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_busy());
        }
        if !ui.is_rect_visible(rect) {
            return response;
        }

        let (ground, edge, colour) = self.look(ui, &response);
        let radius = CornerRadius::same(metrics::RADIUS);
        ui.painter().rect(
            rect,
            radius,
            ground,
            Stroke::new(metrics::LINE, edge),
            StrokeKind::Inside,
        );
        focus_ring(ui, &response, rect, metrics::RADIUS);
        // A narrow button gives up its padding before it cuts its text.
        let space = rect.width() - metrics::SPACE_8;
        let line = one_line(ui, self.text, metrics::button(), colour, space);
        let at = Align2::CENTER_CENTER.align_size_within_rect(line.size(), rect);
        ui.painter().galley(at.min, line.clone(), colour);
        whole_text(response, &line, self.text)
    }

    /// The colours of the ground, the edge and the text.
    fn look(&self, ui: &Ui, response: &Response) -> (Color32, Color32, Color32) {
        let p = theme::palette(ui);
        let none = Color32::TRANSPARENT;
        if !ui.is_enabled() {
            return (none, p.rule, p.muted);
        }
        if self.busy {
            return (p.tint, none, p.second_on_tint());
        }
        let pressed = response.is_pointer_button_down_on();
        let hovered = response.hovered();
        match self.kind {
            Kind::Main if pressed => (p.ink_pressed(), none, p.background),
            Kind::Main if hovered => (p.ink_hover(), none, p.background),
            Kind::Main => (p.ink, none, p.background),
            Kind::Plain if pressed => (p.tint_pressed(), p.ink, p.ink),
            Kind::Plain if hovered => (p.tint, p.edge_on(p.tint), p.ink),
            Kind::Plain => (p.field, theme::edge(ui), p.ink),
            Kind::Danger if pressed => (p.bad, p.ink, p.background),
            Kind::Danger if hovered => (p.bad, p.bad, p.background),
            Kind::Danger => (p.field, p.bad, p.ink),
        }
    }
}

/// A button with a word. It says what it does: "Try Again", not "OK".
pub fn button(ui: &mut Ui, text: &str, kind: Kind) -> Response {
    Button::new(text, kind).show(ui)
}

/// A button with only an icon. `name` is its tooltip and its name for VoiceOver.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(metrics::CONTROL), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    let p = theme::palette(ui);
    let ground = if response.is_pointer_button_down_on() {
        p.tint_pressed()
    } else if response.hovered() {
        p.tint
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(metrics::RADIUS), ground);
    let colour = if ui.is_enabled() {
        p.ink
    } else {
        theme::edge(ui)
    };
    icons::paint(ui, icon, rect.center(), metrics::ICON, colour);
    focus_ring(ui, &response, rect, metrics::RADIUS);
    // While the button is off, whoever turned it off says why in a tooltip of its own.
    Tooltip::for_enabled(&response).show(|ui| ui.label(name));
    response
}

/// A link: underlined text that opens something. The caller opens it.
pub fn link(ui: &mut Ui, text: &str) -> Response {
    let p = theme::palette(ui);
    let colour = if ui.is_enabled() { p.ink } else { p.muted };
    let line = one_line(ui, text, metrics::secondary(), colour, room(ui));
    let size = vec2(line.size().x, metrics::SPACE_24);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Link, ui.is_enabled(), text));
    let at = Align2::LEFT_CENTER.align_size_within_rect(line.size(), rect);
    ui.painter().galley(at.min, line.clone(), colour);
    let width = if response.hovered() || response.is_pointer_button_down_on() {
        metrics::FOCUS_LINE
    } else {
        metrics::LINE
    };
    ui.painter()
        .hline(at.x_range(), at.bottom(), Stroke::new(width, colour));
    focus_ring(ui, &response, rect, metrics::RADIUS_INNER);
    whole_text(response, &line, text).on_hover_cursor(CursorIcon::PointingHand)
}
