use egui::accesskit::Role;
use egui::{
    Align, Context, CornerRadius, FocusDirection, Frame, Id, Key, Label, Layout, Margin, Modal,
    Plugin, Popup, Rect, Response, RichText, ScrollArea, Stroke, Ui, UiBuilder, ViewportId, vec2,
};

use super::picker::take_key;
use super::{Button, Kind};
use crate::{metrics, theme};

/// What a [`sheet`] gives back.
pub struct SheetResponse<R> {
    pub inner: R,
    /// Escape was pressed or the content called `ui.close()`. The caller stops drawing the sheet.
    /// What had the focus before has it again.
    pub closed: bool,
}

/// One answer to a [`question`].
#[derive(Clone, Copy, Debug)]
pub struct Answer<'a> {
    text: &'a str,
    kind: Kind,
    safe: bool,
}

impl<'a> Answer<'a> {
    /// The answer after which nothing is lost. It has the focus first, and Escape gives it. Every
    /// question has one.
    pub const fn safe(text: &'a str) -> Self {
        Self {
            text,
            kind: Kind::Plain,
            safe: true,
        }
    }

    /// `kind` is [`Kind::Danger`] when something is gone after this answer.
    pub const fn new(text: &'a str, kind: Kind) -> Self {
        Self {
            text,
            kind,
            safe: false,
        }
    }
}

/// A form or a list on top of the window. While it is there nothing below it can be reached, and
/// the first control in it has the focus.
///
/// A click beside it does nothing, so what was typed is not lost by accident.
pub fn sheet<R>(ctx: &Context, title: &str, add: impl FnOnce(&mut Ui) -> R) -> SheetResponse<R> {
    let id = Id::unique(("sheet", title));
    let opening = Opening::at(ctx, id);
    dialog(ctx, id, Role::Dialog, title, opening, |ui, width| {
        if opening.now {
            // As if somebody had pressed Tab with no focus: the first control takes it.
            ui.memory_mut(|memory| memory.move_focus(FocusDirection::Next));
        }
        let heading = RichText::new(title)
            .font(metrics::title())
            .color(theme::palette(ui).ink);
        ui.add(Label::new(heading).wrap().selectable(false));
        ui.add_space(metrics::SPACE_8);
        let inner = scroll(ui, width, 0.0, add);
        if opening.now {
            ui.memory_mut(|memory| memory.move_focus(FocusDirection::None));
        }
        inner
    })
}

/// Asks on top of the window. Gives the place of the answer in `answers`.
///
/// The safe answer has the focus first. Escape gives the safe answer too.
pub fn question(ctx: &Context, text: &str, line: &str, answers: &[Answer<'_>]) -> Option<usize> {
    let id = Id::unique(("question", text));
    let opening = Opening::at(ctx, id);
    let shown = dialog(ctx, id, Role::AlertDialog, text, opening, |ui, width| {
        let buttons = buttons_height(ui, answers, width) + metrics::SPACE_16;
        scroll(ui, width, buttons, |ui| question_words(ui, text, line));
        ui.add_space(metrics::SPACE_16);
        let answer = question_buttons(ui, answers, opening.now, width);
        if answer.is_some() {
            ui.close();
        }
        answer
    });
    shown.inner.or_else(|| {
        let safe = answers.iter().position(|answer| answer.safe);
        safe.filter(|_| shown.closed)
    })
}

/// The same question as a part of a page, where it belongs to what is around it. The rest of the
/// window can still be used.
pub fn question_in(ui: &mut Ui, text: &str, line: &str, answers: &[Answer<'_>]) -> Option<usize> {
    let id = ui.scope_id().with(("question", text));
    let opening = Opening::at(ui.ctx(), id);
    let builder = UiBuilder::new().id_salt(id);
    let shown = ui.scope_builder(builder, |ui| {
        let width = ui.available_width();
        question_words(ui, text, line);
        ui.add_space(metrics::SPACE_4);
        question_buttons(ui, answers, opening.now, width)
    });
    name_dialog(ui.ctx(), shown.response.id, Role::AlertDialog, text, false);
    let escape = !Popup::is_any_open(ui.ctx()) && take_key(ui.ctx(), Key::Escape);
    let safe = answers.iter().position(|answer| answer.safe);
    let answer = shown.inner.or(safe.filter(|_| escape));
    if answer.is_some() {
        opening.give_back(ui.ctx());
    }
    answer
}

/// Whether a sheet or a question comes up in this frame, and what had the focus before it.
#[derive(Clone, Copy)]
struct Opening {
    now: bool,
    before: Option<Id>,
}

/// What is known from the last frame of a sheet.
#[derive(Clone, Copy)]
struct Kept {
    frame: u64,
    before: Option<Id>,
    /// egui only measured it. Nothing in it could take the focus yet.
    measured: bool,
}

impl Opening {
    fn at(ctx: &Context, id: Id) -> Self {
        let frame = ctx.cumulative_pass_nr();
        let last: Option<Kept> = ctx.data(|data| data.get_temp(id));
        let last = last.filter(|last| last.frame + 1 >= frame);
        let before = match last {
            Some(last) => last.before,
            None => ctx.memory(|memory| memory.focused()),
        };
        if last.is_none() {
            if let Some(before) = before {
                ctx.memory_mut(|memory| memory.surrender_focus(before));
            }
            // The key that opened it must not press its first control too.
            take_key(ctx, Key::Enter);
            take_key(ctx, Key::Space);
        }
        let kept = Kept {
            frame,
            before,
            measured: false,
        };
        ctx.data_mut(|data| data.insert_temp(id, kept));
        Self {
            now: last.is_none_or(|last| last.measured),
            before,
        }
    }

    /// Call it with the content. The frame after one that only measured opens the sheet again.
    fn drawn(ui: &Ui, id: Id) {
        if ui.is_sizing_pass() {
            ui.data_mut(|data| {
                if let Some(mut kept) = data.get_temp::<Kept>(id) {
                    kept.measured = true;
                    data.insert_temp(id, kept);
                }
            });
        }
    }

    fn give_back(self, ctx: &Context) {
        if let Some(before) = self.before {
            ctx.memory_mut(|memory| memory.request_focus(before));
        }
    }
}

/// Gives the focus back after a sheet. In the first frame without the sheet egui still takes the
/// focus from everything that was below it, so this happens one frame later.
#[derive(Default)]
struct FocusBack(Option<Waiting>);

struct Waiting {
    window: ViewportId,
    to: Id,
    first_frame: bool,
}

impl Plugin for FocusBack {
    fn debug_name(&self) -> &'static str {
        "focus after a sheet"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let Some(waiting) = &mut self.0 else { return };
        if waiting.window != ui.ctx().viewport_id() {
            return;
        }
        if waiting.first_frame {
            waiting.first_frame = false;
            ui.ctx().request_repaint();
            return;
        }
        let to = waiting.to;
        self.0 = None;
        ui.memory_mut(|memory| {
            if memory.focused().is_none() {
                memory.request_focus(to);
            }
        });
    }
}

fn name_dialog(ctx: &Context, id: Id, role: Role, name: &str, modal: bool) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(role);
        node.set_label(name);
        if modal {
            node.set_modal();
        }
    });
}

/// The frame of a sheet in the middle of the window. `add` gets the width for its content.
fn dialog<R>(
    ctx: &Context,
    id: Id,
    role: Role,
    name: &str,
    opening: Opening,
    add: impl FnOnce(&mut Ui, f32) -> R,
) -> SheetResponse<R> {
    let window = ctx.content_rect().width() - metrics::SPACE_16 - metrics::SPACE_16;
    let width = window.min(metrics::SHEET_W) - metrics::SPACE_24 - metrics::SPACE_24;
    let p = theme::palette_for(ctx.theme());
    let frame = Frame::new()
        .fill(p.background)
        .stroke(Stroke::new(metrics::LINE, p.rule))
        .corner_radius(CornerRadius::same(metrics::RADIUS_WINDOW))
        .inner_margin(Margin::same(metrics::SPACE_24 as i8));
    let shown = Modal::new(id)
        .backdrop_color(theme::veil())
        .frame(frame)
        .show(ctx, |ui| {
            Opening::drawn(ui, id);
            ui.set_width(width);
            add(ui, width)
        });
    name_dialog(ctx, shown.response.id, role, name, true);
    // An open list in the sheet has taken Escape already.
    let escape = shown.is_top_modal && take_key(ctx, Key::Escape);
    let closed = escape || shown.response.should_close();
    if closed && let Some(to) = opening.before {
        ctx.plugin_or_default::<FocusBack>().lock().0 = Some(Waiting {
            window: ctx.viewport_id(),
            to,
            first_frame: true,
        });
        ctx.request_repaint();
    }
    // Tab on the last control: the first one takes the focus in the next frame.
    if ctx.memory(|memory| memory.focused().is_none())
        && ctx.input(|input| input.key_pressed(Key::Tab))
    {
        ctx.request_repaint();
    }
    SheetResponse {
        inner: shown.inner,
        closed,
    }
}

/// Scrolls what is too high for the window. `below` is the height of what follows.
fn scroll<R>(ui: &mut Ui, width: f32, below: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let used = ui.min_rect().height();
    let edges = metrics::SPACE_24 + metrics::SPACE_24 + metrics::SPACE_16 + metrics::SPACE_16;
    let most = ui.ctx().content_rect().height() - edges - used - below;
    // The mark of the focus is drawn outside of a control, and the area cuts what is outside.
    let ring = metrics::FOCUS_GAP + metrics::FOCUS_LINE;
    let area = Rect::from_min_size(ui.cursor().min, vec2(width, 0.0)).expand2(vec2(ring, 0.0));
    let builder = UiBuilder::new().max_rect(area.with_max_y(f32::INFINITY));
    ui.scope_builder(builder, |ui| {
        ScrollArea::vertical()
            .max_height(most.max(metrics::CONTROL))
            .show(ui, |ui| {
                let margin = Margin::symmetric(ring as i8, 0);
                Frame::new().inner_margin(margin).show(ui, add).inner
            })
            .inner
    })
    .inner
}

fn question_words(ui: &mut Ui, text: &str, line: &str) {
    let p = theme::palette(ui);
    let text = RichText::new(text).font(metrics::title()).color(p.ink);
    ui.add(Label::new(text).wrap().selectable(false));
    if !line.is_empty() {
        let line = RichText::new(line)
            .font(metrics::secondary())
            .color(p.muted);
        ui.add(Label::new(line).wrap().selectable(false));
    }
}

/// The width of all answers side by side.
fn side_by_side(ui: &Ui, answers: &[Answer<'_>]) -> f32 {
    let gaps = answers.len().saturating_sub(1) as f32 * metrics::SPACE_8;
    let buttons = answers
        .iter()
        .map(|answer| Button::new(answer.text, answer.kind).width(ui));
    buttons.sum::<f32>() + gaps
}

fn buttons_height(ui: &Ui, answers: &[Answer<'_>], width: f32) -> f32 {
    if side_by_side(ui, answers) <= width {
        metrics::CONTROL
    } else {
        answers.len() as f32 * (metrics::CONTROL + metrics::SPACE_8) - metrics::SPACE_8
    }
}

/// The answers at the right edge, or below each other when they are too wide for one line.
fn question_buttons(
    ui: &mut Ui,
    answers: &[Answer<'_>],
    opening: bool,
    width: f32,
) -> Option<usize> {
    debug_assert_eq!(
        answers.iter().filter(|answer| answer.safe).count(),
        1,
        "a question needs one safe answer"
    );
    let mut given = None;
    let mut one = |i: usize, response: Response| {
        if opening && answers[i].safe {
            response.request_focus();
        }
        if response.clicked() {
            given = Some(i);
        }
    };
    let needed = side_by_side(ui, answers);
    if needed <= width {
        let size = vec2(width, metrics::CONTROL);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(width - needed);
            for (i, answer) in answers.iter().enumerate() {
                if i > 0 {
                    ui.add_space(metrics::SPACE_8);
                }
                one(i, Button::new(answer.text, answer.kind).show(ui));
            }
        });
    } else {
        ui.spacing_mut().item_spacing.y = metrics::SPACE_8;
        for (i, answer) in answers.iter().enumerate() {
            let button = Button::new(answer.text, answer.kind);
            one(i, button.show_wide(ui, width));
        }
    }
    given
}
