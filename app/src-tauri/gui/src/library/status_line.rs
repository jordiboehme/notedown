//! What stands at the edges: how Notedown is, what went wrong, and the errors of the list.

use egui::accesskit::Role;
use egui::{
    Align, Align2, CornerRadius, Layout, Rect, Response, Sense, Stroke, Ui, UiBuilder, WidgetInfo,
    pos2, vec2,
};
use notedown_app_model::library::Library;
use notedown_app_model::panel::Mark;

use super::{Action, Frame, put};
use crate::bidi::{self, Start};
use crate::icons::Icon;
use crate::widgets::{self, Button, Kind, State, state_mark};
use crate::{metrics, theme};

/// The most lines of an error. The tooltip has all of it.
pub(super) const LINES: usize = 3;
/// The same in the line at the foot.
const NOTICE_LINES: usize = 2;

fn state_of(mark: Mark) -> State {
    match mark {
        Mark::Fine => State::Fine,
        Mark::Waits => State::Waits,
        Mark::Problem => State::Problem,
        Mark::Off => State::Off,
    }
}

impl Frame<'_> {
    /// How high the foot of the sidebar is.
    pub(super) fn status_height(&self) -> f32 {
        let status = self.around.status;
        let more = status.agents.len() + usize::from(status.more_agents.is_some());
        metrics::FOOT_BAR + more as f32 * metrics::SPACE_20
    }

    /// The first line of the small window and the way to it, the agents that are behind, and the way to
    /// the settings.
    pub(super) fn status(&mut self, ui: &mut Ui, place: Rect) {
        let p = theme::palette(ui);
        let status = self.around.status;
        let left = place.left() + metrics::SPACE_16 + metrics::SPACE_2;
        let text_x = left + metrics::DOT + metrics::FIELD_PAD;
        let painter = ui.painter_at(place);
        let quiet = |ui: &Ui, text: &str, line: Rect, key: usize| {
            let align = Align2::LEFT_CENTER;
            let (at, shown) = put(ui, &painter, text, metrics::small(), p.muted, line, align);
            let id = self.root.with(("status", key));
            let response = ui.interact(at, id, Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
            (response, shown.elided)
        };
        let mut top = place.top();
        for (i, text) in status.agents.iter().chain(&status.more_agents).enumerate() {
            let line = Rect::from_min_max(
                pos2(text_x, top),
                pos2(place.right() - metrics::SPACE_12, top + metrics::SPACE_20),
            );
            let (response, is_cut) = quiet(ui, text, line, i + 1);
            if is_cut {
                bidi::tooltip(response, text, Start::Left);
            }
            top = line.bottom();
        }

        let bar = place.with_min_y(place.bottom() - metrics::FOOT_BAR);
        let size = vec2(metrics::CONTROL, metrics::CONTROL);
        let gear = Align2::RIGHT_CENTER
            .anchor_size(pos2(bar.right() - metrics::SPACE_8, bar.center().y), size);
        if let Some(entry) = status.entries.first() {
            let text = match &entry.when {
                Some(when) => format!("{}, {when}", entry.title),
                None => entry.title.clone(),
            };
            let button = Rect::from_min_max(
                pos2(place.left() + metrics::SPACE_8, gear.top()),
                pos2(gear.left() - metrics::SPACE_4, gear.bottom()),
            );
            let response = self.small_window_button(ui, button, &text, entry.text.as_deref());
            let mark = Rect::from_min_size(pos2(left, bar.top()), vec2(metrics::DOT, bar.height()));
            let layout = Layout::left_to_right(Align::Center);
            let builder = UiBuilder::new().max_rect(mark).layout(layout);
            state_mark(&mut ui.new_child(builder), state_of(entry.mark));
            let words = button
                .with_min_x(text_x)
                .with_max_x(button.right() - metrics::SPACE_4);
            let is_used = response.hovered() || response.is_pointer_button_down_on();
            let colour = if is_used { p.ink } else { p.muted };
            let left = Align2::LEFT_CENTER;
            let (_, line) = put(ui, &painter, &text, metrics::small(), colour, words, left);
            // A problem has a second line with the reason. The buttons for it are in the small window.
            let whole = match &entry.text {
                Some(more) => Some(format!("{text}\n{more}")),
                None => line.elided.then_some(text),
            };
            if let Some(whole) = whole {
                bidi::tooltip(response, &whole, Start::Left);
            }
        }
        let mut part = self.part(ui, "gear", gear);
        part.set_clip_rect(gear.expand(metrics::SPACE_6));
        let button = Button::new("Settings", Kind::Quiet).icon(Icon::Settings);
        if button.show(&mut part).clicked() {
            self.commands.app.push(Action::OpenSettings(None));
        }
    }

    /// The ground of the state at the foot, which opens the small window. That one has all of the text
    /// and what helps.
    fn small_window_button(
        &mut self,
        ui: &mut Ui,
        place: Rect,
        text: &str,
        more: Option<&str>,
    ) -> Response {
        let mut part = self.part(ui, "state", place);
        part.set_clip_rect(place.expand(metrics::SPACE_6));
        let (rect, response) =
            widgets::place(&mut part, "small window", place.size(), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
        let opens = "Opens the small window.";
        let says = more.map_or_else(|| opens.to_owned(), |more| format!("{more} {opens}"));
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_description(says));
        let p = theme::palette(ui);
        let ground = if response.is_pointer_button_down_on() {
            Some(p.tint_pressed())
        } else {
            response.hovered().then_some(p.tint)
        };
        if let Some(ground) = ground {
            let radius = CornerRadius::same(metrics::RADIUS);
            part.painter().rect_filled(rect, radius, ground);
        }
        widgets::focus_ring(&part, &response, rect, metrics::RADIUS);
        if response.clicked() {
            self.commands.app.push(Action::OpenSmallWindow);
        }
        response
    }

    /// What went wrong, in one line below the list and the note. It stays until somebody says OK.
    pub(crate) fn notice(&mut self, ui: &mut Ui, place: Rect) {
        let Some(text) = self.library.notice().map(str::to_owned) else {
            return;
        };
        let line = Stroke::new(metrics::LINE, theme::palette(ui).rule);
        let y = place.top() + metrics::LINE * 0.5;
        ui.painter().hline(place.x_range(), y, line);
        let inner = place.shrink2(vec2(metrics::SPACE_20, 0.0));
        let mut part = self.part(ui, "notice", inner);
        part.set_clip_rect(place);
        if self.problem(&mut part, &text, "OK", NOTICE_LINES) {
            self.library.dismiss_notice();
            self.acted = true;
        }
    }

    /// The error of the list above its rows. Gives where the rows begin.
    pub(super) fn list_error(&mut self, ui: &mut Ui, place: Rect) -> f32 {
        let Some(text) = self.library.list().error else {
            return place.top();
        };
        let bar = place.with_max_y(place.top() + metrics::SETTING_ROW);
        let mut part = self.part(ui, "error", bar.shrink2(vec2(metrics::SPACE_20, 0.0)));
        part.set_clip_rect(bar);
        if self.problem(&mut part, &text, "Try Again", LINES) {
            self.act(Library::try_again);
        }
        self.under(ui, bar);
        bar.bottom()
    }

    /// A problem with its button in a bar of one line. Gives whether the button was pressed.
    pub(super) fn problem(&self, ui: &mut Ui, text: &str, button: &str, most: usize) -> bool {
        let bar = ui.max_rect();
        let layout = Layout::right_to_left(Align::Center);
        let mut right = ui.new_child(UiBuilder::new().max_rect(bar).layout(layout));
        let pressed = widgets::button(&mut right, button, Kind::Plain).clicked();
        let words = bar.with_max_x(right.min_rect().left() - metrics::SPACE_12);
        let mark = Rect::from_min_size(words.min, vec2(metrics::DOT, words.height()));
        let builder = UiBuilder::new()
            .max_rect(mark)
            .layout(Layout::left_to_right(Align::Center));
        state_mark(&mut ui.new_child(builder), State::Problem);
        let words = words.with_min_x(mark.right() + metrics::SPACE_8);
        let colour = theme::palette(ui).ink;
        let font = metrics::secondary();
        let lines = bidi::some_lines(ui, text, Start::Left, font, colour, words.width(), most);
        let is_cut = lines.elided;
        let at = Align2::LEFT_CENTER.align_size_within_rect(lines.size(), words);
        let mut place = ui.new_child(UiBuilder::new().max_rect(at));
        let label = bidi::label(&mut place, lines, text);
        if is_cut {
            bidi::tooltip(label, text, Start::Left);
        }
        pressed
    }
}
