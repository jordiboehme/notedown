//! A question in the page: its words, the box for all files of a drop and the answers. They stand beside
//! the words when there is room, else below.

use egui::accesskit::Role;
use egui::{
    Align, Align2, Context, Layout, Popup, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use notedown_app_model::jobs::{FOR_ALL, Tone};

use super::Frame;
use super::jobs_line::{WORDS_X, words};
use crate::bidi::{self, Start};
use crate::widgets::{self, Button, Kind};
use crate::{metrics, theme};

/// The buttons of something new take no press for so long: the click can be for what was there before.
const REST_MS: u64 = 400;

/// The most lines of a question.
const LINES: usize = 3;

pub(super) struct Ask<'a> {
    pub name: &'static str,
    /// Another one for each question with this name.
    pub number: u64,
    /// The name of a file. Empty when the text says it all.
    pub label: &'a str,
    pub text: &'a str,
    pub answers: Vec<(&'a str, Kind)>,
    /// What has the focus first.
    pub default: usize,
    /// The box [`FOR_ALL`] and whether it has a tick.
    pub for_all: Option<bool>,
    pub came: Came,
}

/// When a question came, and how.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Came {
    pub at_ms: u64,
    /// Nobody typed or dragged something, so it has the focus.
    pub takes_focus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Said {
    Answer(usize),
    /// Escape while the focus was in it.
    Escape,
    Tick(bool),
}

/// Where the parts stand.
#[derive(Clone, Copy, Debug)]
struct Form {
    is_beside: bool,
    /// The box has a line of its own too.
    has_box_line: bool,
    /// The height of the words.
    words: f32,
}

impl Ask<'_> {
    fn form(&self, ui: &Ui, width: f32) -> Form {
        let buttons = self.buttons_width(ui);
        let tick = self.for_all.map_or(0.0, |_| {
            let text = widgets::width_of(ui, FOR_ALL, metrics::body());
            metrics::TICK + metrics::SPACE_8 + text + metrics::SPACE_16
        });
        let free = width - WORDS_X;
        let is_beside = words_width(ui, self.label, self.text) + buttons + tick <= free;
        let lines = if self.label.is_empty() && !is_beside {
            let height = self.lines(ui, free).size().y;
            height + metrics::SPACE_8 + metrics::SPACE_8
        } else {
            0.0
        };
        Form {
            is_beside,
            has_box_line: tick > 0.0 && buttons + tick > free,
            words: lines.max(metrics::JOB_ROW),
        }
    }

    pub(super) fn height(&self, ui: &Ui, width: f32) -> f32 {
        let form = self.form(ui, width);
        let line = metrics::CONTROL + metrics::SPACE_8;
        let own = if form.is_beside { 0.0 } else { line };
        let tick = if form.has_box_line { line } else { 0.0 };
        form.words + own + tick
    }

    fn buttons_width(&self, ui: &Ui) -> f32 {
        let all = self.answers.iter();
        let wide = all.map(|(text, kind)| Button::new(text, *kind).width(ui) + metrics::SPACE_8);
        wide.sum::<f32>() - metrics::SPACE_8
    }

    fn lines(&self, ui: &Ui, width: f32) -> std::sync::Arc<egui::Galley> {
        let (font, colour) = (metrics::body_medium(), theme::palette(ui).ink);
        bidi::some_lines(ui, self.text, Start::Left, font, colour, width, LINES)
    }

    fn draw(&self, ui: &mut Ui, place: Rect, opening: bool) -> Option<Said> {
        let form = self.form(ui, place.width());
        let above = place.with_max_y(place.top() + form.words);
        let mut line = above;
        if !form.is_beside {
            line = Rect::from_min_size(
                pos2(place.left() + WORDS_X, above.bottom()),
                vec2(place.width() - WORDS_X, metrics::CONTROL),
            );
        }
        let left = line.right() - self.buttons_width(ui);
        let free = if form.is_beside {
            above.with_max_x(left)
        } else {
            above
        };
        if self.label.is_empty() && !form.is_beside {
            words(ui, free, Tone::Question, "", "", None);
            let lines = self.lines(ui, free.width() - WORDS_X);
            let is_cut = lines.elided;
            let at = Align2::LEFT_CENTER
                .align_size_within_rect(lines.size(), free.with_min_x(free.left() + WORDS_X));
            let mut part = ui.new_child(UiBuilder::new().max_rect(at));
            let label = bidi::label(&mut part, lines, self.text);
            if is_cut {
                bidi::tooltip(label, self.text, Start::Left);
            }
        } else {
            words(ui, free, Tone::Question, self.label, self.text, None);
        }

        let mut said = None;
        // Before the answers, for Tab and for who hears it.
        if let Some(mut on) = self.for_all {
            let size = vec2(line.width(), metrics::CONTROL);
            let mut at = Align2::LEFT_CENTER.align_size_within_rect(size, line);
            if form.is_beside {
                let tick = metrics::TICK + metrics::SPACE_8 + metrics::SPACE_16;
                let wide = widgets::width_of(ui, FOR_ALL, metrics::body()) + tick;
                at.min.x = left - wide;
            }
            let mut part = ui.new_child(UiBuilder::new().max_rect(at));
            if widgets::tick_box(&mut part, &mut on, FOR_ALL).changed() {
                said = Some(Said::Tick(on));
            }
        }
        if form.has_box_line {
            line = line.translate(vec2(0.0, metrics::CONTROL + metrics::SPACE_8));
        }
        let layout = Layout::left_to_right(Align::Center);
        let builder = UiBuilder::new()
            .max_rect(line.with_min_x(left))
            .layout(layout);
        let mut row = ui.new_child(builder);
        row.spacing_mut().item_spacing.x = metrics::SPACE_8;
        let about = if self.label.is_empty() {
            self.text
        } else {
            self.label
        };
        for (at, (text, kind)) in self.answers.iter().enumerate() {
            let button = Button::new(text, *kind).show(&mut row);
            ui.ctx()
                .accesskit_node_builder(button.id, |node| node.set_description(about));
            if opening && at == self.default {
                button.request_focus();
                // Its ring shows with the next frame.
                ui.ctx().request_repaint();
            }
            if button.clicked() {
                said = Some(Said::Answer(at));
            }
        }
        said
    }
}

/// The room that the words need to be read as a whole.
fn words_width(ui: &Ui, label: &str, text: &str) -> f32 {
    let wide = if label.is_empty() {
        widgets::width_of(ui, text, metrics::body_medium())
    } else {
        let label = widgets::width_of(ui, label, metrics::body_strong());
        label.max(widgets::width_of(ui, text, metrics::secondary()))
    };
    wide + metrics::SPACE_16
}

impl Frame<'_> {
    /// Draws a question at the top of `place`, which is as wide as the question is. Gives what the user
    /// said.
    pub(super) fn ask(&mut self, ui: &mut Ui, place: Rect, ask: &Ask<'_>) -> Option<Said> {
        let id = self.root.with((ask.name, ask.number));
        let came = ask.came;
        let comes_back = self.focus_comes_back(ui.ctx(), ask.name, place);
        let said = widgets::asks_in_page(ui, id, ask.text, came.takes_focus, |ui, opening| {
            ask.draw(ui, place, opening || comes_back)
        });
        let ctx = ui.ctx();
        if widgets::focus_is_in(ctx, place) {
            self.window.in_question = Some(ask.name);
        }
        let said = said.or_else(|| {
            let is_its = self.was_in_question == Some(ask.name) && !Popup::is_any_open(ctx);
            (is_its && widgets::escape(ctx)).then_some(Said::Escape)
        });
        said.filter(|_| self.is_meant(ctx, came.at_ms))
    }

    /// Says that the question `name` is drawn at `place`. Gives whether its marked answer takes the focus
    /// again that a click in the question took, by the rules for a new one.
    pub(super) fn focus_comes_back(
        &mut self,
        ctx: &Context,
        name: &'static str,
        place: Rect,
    ) -> bool {
        self.window.questions.push((name, place));
        let is_free = ctx.memory(|memory| memory.focused().is_none())
            && !ctx.input(|input| input.pointer.any_down());
        let comes_back = is_free
            && self.window.clicked == Some(name)
            && self.window.wants.is_none()
            && self.comes(ctx).takes_focus;
        if comes_back {
            self.window.clicked = None;
        }
        comes_back
    }

    /// Whether the press of this frame is for what is there since `since_ms`, and not for what was at its
    /// place before. A press counts from the time when the button of the mouse went down.
    pub(super) fn is_meant(&self, ctx: &Context, since_ms: u64) -> bool {
        let by_pointer = ctx.input(|input| input.pointer.primary_released());
        let began = if by_pointer {
            self.window.pressed_ms
        } else {
            self.around.now_ms
        };
        // A clock that was set back says nothing.
        began
            .checked_sub(since_ms)
            .is_none_or(|since| since >= REST_MS)
    }

    /// How a question that shows for the first time comes. Who types or drags something goes on with it.
    pub(super) fn comes(&mut self, ctx: &Context) -> Came {
        let is_busy = ctx.text_edit_focused()
            || self.name_at().is_some()
            || Popup::is_any_open(ctx)
            || self.window.menu.is_open()
            || self.window.dragged.is_some()
            || self.window.drop.drag.is_on()
            || self.pointed.are_files();
        Came {
            at_ms: self.around.now_ms,
            takes_focus: !is_busy,
        }
    }
}

/// A muted text that is only there to be read.
pub(super) fn quiet(ui: &Ui, place: Rect, text: &str) -> Rect {
    let colour = theme::palette(ui).muted;
    let (font, left) = (metrics::small_medium(), Align2::LEFT_CENTER);
    let (at, _) = super::put(ui, ui.painter(), text, font, colour, place, left);
    let response = ui.interact(at, ui.scope_id().with(text), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    at
}
