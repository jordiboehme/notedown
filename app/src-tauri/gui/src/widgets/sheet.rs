use egui::accesskit::Role;
use egui::{
    Align, Context, CornerRadius, FocusDirection, Frame, Id, Key, Layout, Margin, Modal, Popup,
    Response, ScrollArea, Stroke, Ui, UiBuilder, vec2,
};

use super::focus::{dialog_drawn, dialog_measured, escape, escape_in_page, id_of};
use super::{Button, Kind};
use crate::{bidi, metrics, theme};

/// What a [`sheet`] gives back.
#[must_use = "the caller closes the sheet"]
pub struct SheetResponse<R> {
    pub inner: R,
    /// Escape was pressed or the content called `ui.close()`. The caller stops drawing the sheet, or
    /// asks a [`question`] first and draws it on.
    pub closed: bool,
}

/// One answer to a [`question`].
#[derive(Clone, Copy, Debug)]
pub struct Answer<'a> {
    text: &'a str,
    kind: Kind,
    pub(crate) safe: bool,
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
///
/// The caller closes it by not drawing it any more, at any time and for any reason. What had the
/// focus before then has it again. When that is gone, what had it before the sheet below gets it,
/// and without one nothing has the focus and Tab starts at the first control of the window. A page
/// that knows a better place calls `request_focus` there.
pub fn sheet<R>(ctx: &Context, title: &str, add: impl FnOnce(&mut Ui) -> R) -> SheetResponse<R> {
    let id = Id::unique(("sheet", title));
    dialog(ctx, id, Role::Dialog, title, |ui, opening, width| {
        if opening {
            // As if somebody had pressed Tab with no focus: the first control takes it.
            ui.memory_mut(|memory| memory.move_focus(FocusDirection::Next));
        }
        let ink = theme::palette(ui).ink;
        beside_scroll(ui, |ui| {
            bidi::sentence(ui, title, metrics::title(), ink);
        });
        let inner = scroll(ui, width, 0.0, add);
        if opening {
            ui.memory_mut(|memory| memory.move_focus(FocusDirection::None));
        }
        inner
    })
}

/// Asks on top of the window. Gives the place of the answer in `answers`.
///
/// The safe answer has the focus first. Escape gives the safe answer too. Where the focus goes after
/// it is as with a [`sheet`].
#[must_use = "the answer"]
pub fn question(ctx: &Context, text: &str, line: &str, answers: &[Answer<'_>]) -> Option<usize> {
    let id = Id::unique(("question", text));
    let shown = dialog(ctx, id, Role::AlertDialog, text, |ui, opening, width| {
        let buttons = buttons_height(ui, answers, width) + metrics::SPACE_16;
        scroll(ui, width, buttons, |ui| question_words(ui, text, line));
        ui.add_space(metrics::SPACE_16 - RING - RING);
        let answer = beside_scroll(ui, |ui| question_buttons(ui, answers, opening, width));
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
///
/// A page asks one question at a time. If there are two after all, Escape is for the one that came
/// last.
#[must_use = "the answer"]
pub fn question_in(ui: &mut Ui, text: &str, line: &str, answers: &[Answer<'_>]) -> Option<usize> {
    let id = id_of(ui, text);
    let opening = dialog_drawn(ui.ctx(), id, ui.layer_id(), false);
    let answer = page_question(ui, id, text, line, answers, opening);
    let escape = !Popup::is_any_open(ui.ctx()) && escape_in_page(ui, id);
    let safe = answers.iter().position(|answer| answer.safe);
    answer.or(safe.filter(|_| escape))
}

/// A question of a page that `add` draws. It gets whether the default takes the focus now. With
/// `takes_focus` the focus goes back after the question to where it was. Escape is for the caller.
pub(crate) fn asks_in_page<R>(
    ui: &mut Ui,
    id: Id,
    text: &str,
    takes_focus: bool,
    add: impl FnOnce(&mut Ui, bool) -> R,
) -> R {
    let opening = takes_focus && dialog_drawn(ui.ctx(), id, ui.layer_id(), false);
    let builder = UiBuilder::new().scope_id(id);
    let shown = ui.scope_builder(builder, |ui| add(ui, opening));
    name_dialog(ui.ctx(), shown.response.id, Role::AlertDialog, text, false);
    shown.inner
}

fn page_question(
    ui: &mut Ui,
    id: Id,
    text: &str,
    line: &str,
    answers: &[Answer<'_>],
    opening: bool,
) -> Option<usize> {
    let builder = UiBuilder::new().id_salt(id);
    let shown = ui.scope_builder(builder, |ui| {
        let width = ui.available_width();
        question_words(ui, text, line);
        ui.add_space(metrics::SPACE_4);
        question_buttons(ui, answers, opening, width)
    });
    name_dialog(ui.ctx(), shown.response.id, Role::AlertDialog, text, false);
    shown.inner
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

/// The room that the mark of the focus needs around a control. What scrolls cuts off all that is
/// outside of it, so this room is inside.
const RING: f32 = metrics::FOCUS_GAP + metrics::FOCUS_LINE;

/// The frame of a sheet in the middle of the window. `add` gets whether the sheet has to give the
/// focus to its first control, and the width for its content.
fn dialog<R>(
    ctx: &Context,
    id: Id,
    role: Role,
    name: &str,
    add: impl FnOnce(&mut Ui, bool, f32) -> R,
) -> SheetResponse<R> {
    let window = ctx.content_rect().width() - metrics::SPACE_16 - metrics::SPACE_16;
    let width = window.min(metrics::SHEET_W) - metrics::SPACE_24 - metrics::SPACE_24;
    let width = width - metrics::LINE - metrics::LINE;
    let p = theme::palette_for(ctx.theme());
    let frame = Frame::new()
        .fill(p.background)
        .stroke(Stroke::new(metrics::LINE, p.rule))
        .corner_radius(CornerRadius::same(metrics::RADIUS_WINDOW))
        .inner_margin(Margin::same((metrics::SPACE_24 - RING) as i8));
    let modal = Modal::new(id);
    let opening = dialog_drawn(ctx, id, modal.area.layer(), true);
    let shown = modal
        .backdrop_color(theme::veil())
        .frame(frame)
        .show(ctx, |ui| {
            dialog_measured(ui, id);
            ui.set_width(width + RING + RING);
            add(ui, opening, width)
        });
    name_dialog(ctx, shown.response.id, role, name, true);
    // An open list in the sheet has taken Escape already.
    let escape = shown.is_top_modal && escape(ctx);
    let closed = escape || shown.response.should_close();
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

/// Puts what does not scroll above or below what does, at the same edges.
fn beside_scroll<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .inner_margin(Margin::same(RING as i8))
        .show(ui, add)
        .inner
}

/// Scrolls what is too high for the window. `below` is the height of what follows.
fn scroll<R>(ui: &mut Ui, width: f32, below: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let used = ui.min_rect().height();
    let edges = metrics::SPACE_24 + metrics::SPACE_24 + metrics::SPACE_16 + metrics::SPACE_16;
    let most = ui.ctx().content_rect().height() - edges - used - below;
    ScrollArea::vertical()
        .max_height(most.max(metrics::CONTROL))
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::same(RING as i8))
                .show(ui, |ui| {
                    ui.set_width(width);
                    add(ui)
                })
                .inner
        })
        .inner
}

fn question_words(ui: &mut Ui, text: &str, line: &str) {
    let p = theme::palette(ui);
    bidi::sentence(ui, text, metrics::title(), p.ink);
    if !line.is_empty() {
        bidi::sentence(ui, line, metrics::secondary(), p.muted);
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
