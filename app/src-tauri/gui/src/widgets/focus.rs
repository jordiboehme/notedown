//! What the controls of a window have to know of each other: which names are taken, where the focus
//! is and was, and which sheets and questions are open.

use std::collections::{HashMap, HashSet};

use egui::{
    Align2, Context, CornerRadius, Id, Key, LayerId, Plugin, Rect, Response, Stroke, StrokeKind,
    Ui, ViewportId,
};

use super::{key_goes_down, picker::take_key};
use crate::{metrics, theme};

/// Registers what the controls share. [`theme::install`] calls it.
pub(crate) fn install(ctx: &Context) {
    ctx.add_plugin(Windows::default());
}

#[derive(Default)]
struct Windows(HashMap<ViewportId, Window>);

#[derive(Default)]
struct Window {
    /// How often each id was asked for in this pass.
    asked: HashMap<Id, usize>,
    /// The names that two controls of one scope had, for [`name_clashes`].
    clashes: HashSet<String>,
    /// What had the focus at the end of the last pass.
    last: Option<Id>,
    /// What has the focus and was brought into view.
    in_view: Option<Id>,
    /// What was scrolled to in this pass.
    scrolled_to: Option<Id>,
    /// See [`keep_view`].
    keep_view: bool,
    /// What had the focus is gone or off, and nothing has it since.
    lost: bool,
    /// [`Self::lost`], and not because somebody clicked beside all controls.
    gone: bool,
    /// What had the focus in a pass that was thrown away and did not draw it.
    left_out: Option<Id>,
    /// The open sheets and questions, the last one opened at the end.
    dialogs: Vec<Dialog>,
}

struct Dialog {
    id: Id,
    layer: LayerId,
    modal: bool,
    /// The last pass that drew it.
    pass: u64,
    /// What had the focus before it, then what had it before the dialogs that were open then.
    before: Vec<Id>,
    /// egui only measured it so far. Nothing in it could take the focus yet.
    measured: bool,
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut Window) -> R) -> R {
    let window = ctx.viewport_id();
    let plugin = ctx.plugin_or_default::<Windows>();
    let mut windows = plugin.lock();
    f(windows.0.entry(window).or_default())
}

// Names

/// The id of the control `name`. It comes from the place where the control is and from its name, so
/// nothing that comes or goes around it changes it.
///
/// A second control with the same name in the same place gets another id, so that both work. That id
/// changes when the first one goes away, so this is a mistake, and a debug build shows it.
pub(super) fn id_of(ui: &Ui, name: &str) -> Id {
    let (id, before) = ask(ui, name);
    if before > 0 && cfg!(debug_assertions) {
        clash(ui, name);
    }
    id
}

/// Like [`id_of`], for what may have the name of another one: two accounts can be called the same.
pub(super) fn id_of_row(ui: &Ui, name: &str) -> Id {
    ask(ui, name).0
}

fn ask(ui: &Ui, name: &str) -> (Id, usize) {
    let id = ui.scope_id().with(("control", name));
    let before = with(ui.ctx(), |window| {
        let count = window.asked.entry(id).or_default();
        *count += 1;
        *count - 1
    });
    let id = if before == 0 { id } else { id.with(before) };
    (id, before)
}

fn clash(ui: &Ui, name: &str) {
    let new = with(ui.ctx(), |window| window.clashes.insert(name.to_owned()));
    if new {
        eprintln!("two controls are called {name:?} here, put one of them into ui.push_id");
    }
    let bad = theme::palette(ui).bad;
    let at = ui.cursor().min;
    let painter = ui.ctx().debug_painter();
    let text = format!("a second {name:?}");
    let text = painter.text(at, Align2::LEFT_TOP, text, metrics::small(), bad);
    let line = Stroke::new(metrics::FOCUS_LINE, bad);
    painter.rect_stroke(text, CornerRadius::ZERO, line, StrokeKind::Outside);
}

/// The names that two controls in the same place have had since the window opened. Only a debug
/// build looks for them. The test of a page wants this to be empty.
pub fn name_clashes(ctx: &Context) -> Vec<String> {
    with(ctx, |window| window.clashes.iter().cloned().collect())
}

// The focus

/// Draws the mark of the focus around `rect` while `response` has it, and scrolls to it when the
/// focus is new there. Every control calls this, also when it is not in view.
pub(crate) fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: u8) {
    if !response.has_focus() {
        return;
    }
    let ring = rect.expand(metrics::FOCUS_GAP + metrics::FOCUS_LINE);
    // Who clicks sees the control already. A page that moves under the pointer is a surprise.
    let mouse = ui.input(|input| {
        let pointer = &input.pointer;
        pointer.any_pressed() || pointer.any_down() || pointer.any_released()
    });
    bring_into_view(ui, response.id, ring, !mouse);
    paint_ring(ui, rect, radius);
}

/// The mark alone, for a row of a list that has the focus as a whole and scrolls by itself.
pub(crate) fn paint_ring(ui: &Ui, rect: Rect, radius: u8) {
    ui.painter().rect_stroke(
        rect.expand(metrics::FOCUS_GAP),
        CornerRadius::same(radius + metrics::FOCUS_GAP as u8),
        Stroke::new(metrics::FOCUS_LINE, theme::palette(ui).ink),
        StrokeKind::Outside,
    );
}

/// Call it in every pass for what has the focus. Scrolls to `rect` once, when `id` is new there and
/// `scroll` is set.
pub(super) fn bring_into_view(ui: &Ui, id: Id, rect: Rect, scroll: bool) {
    if ui.is_sizing_pass() {
        return;
    }
    let scroll = with(ui.ctx(), |window| {
        let is_new = window.in_view.replace(id) != Some(id);
        let scroll = is_new && scroll && !window.keep_view;
        if scroll {
            window.scrolled_to = Some(id);
        }
        scroll
    });
    if scroll {
        ui.scroll_to_rect(rect, None);
    }
}

/// Whether this pass scrolls to the control `id` because the focus is new there. Who draws words
/// that belong to the control can show them too.
pub(crate) fn scrolls_to(ctx: &Context, id: Id) -> bool {
    with(ctx, |window| window.scrolled_to == Some(id))
}

/// While `keep` is set nothing scrolls to the focus: the caller says what is in view.
pub(crate) fn keep_view(ctx: &Context, keep: bool) {
    with(ctx, |window| window.keep_view = keep);
}

/// Scrolls to what has the focus once more, because another part of the window scrolls now.
pub(crate) fn look_again(ctx: &Context) {
    with(ctx, |window| window.in_view = None);
}

/// Whether what had the focus is gone or was turned off, and nothing else has the focus since. A
/// window that knows a good place gives it the focus.
pub(crate) fn focus_is_lost(ctx: &Context) -> bool {
    with(ctx, |window| window.lost)
}

/// The same, only when the control itself is gone or off. Who clicks beside all controls wants no focus.
pub(crate) fn focus_is_gone(ctx: &Context) -> bool {
    with(ctx, |window| window.gone)
}

/// Whether what has the focus was drawn inside of `place` in this pass. Asking egui for its response
/// instead would take the focus away in the frame of a click.
pub(crate) fn focus_is_in(ctx: &Context, place: Rect) -> bool {
    focus_place(ctx).is_some_and(|at| place.contains(at.center()))
}

/// Where the control stands that has the focus. `None` when this pass did not draw it.
pub(crate) fn focus_place(ctx: &Context) -> Option<Rect> {
    let id = ctx.memory(|memory| memory.focused())?;
    ctx.viewport(|window| Some(window.this_pass.widgets.get(id)?.rect))
}

/// Forgets the focus and the open questions of this window, for one that was closed and opens again.
/// Nothing was drawn meanwhile, so nobody noticed that they were gone.
pub(crate) fn forget_focus(ctx: &Context) {
    with(ctx, |window| {
        window.last = None;
        window.in_view = None;
        window.left_out = None;
        window.lost = false;
        window.gone = false;
        window.dialogs.clear();
    });
    ctx.memory_mut(|memory| {
        if let Some(focused) = memory.focused() {
            memory.surrender_focus(focused);
        }
    });
}

// Sheets and questions

/// Says that the dialog `id` is drawn in this pass. True when it has to give the focus to its first
/// control.
///
/// When it is not drawn any more, whoever closed it, what had the focus before gets it back.
pub(super) fn dialog_drawn(ctx: &Context, id: Id, layer: LayerId, modal: bool) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let focused = ctx.memory(|memory| memory.focused());
    let (is_new, first) = with(ctx, |window| {
        if let Some(dialog) = window.dialogs.iter_mut().find(|dialog| dialog.id == id) {
            dialog.pass = pass;
            return (false, std::mem::take(&mut dialog.measured));
        }
        let below = window
            .dialogs
            .iter()
            .rev()
            .flat_map(|dialog| &dialog.before);
        let before = focused.iter().chain(below).copied().collect();
        window.dialogs.push(Dialog {
            id,
            layer,
            modal,
            pass,
            before,
            measured: false,
        });
        (true, true)
    });
    if is_new {
        if let Some(focused) = focused {
            ctx.memory_mut(|memory| memory.surrender_focus(focused));
        }
        // The key that opened it must not press its first control too.
        take_key(ctx, Key::Enter);
        take_key(ctx, Key::Space);
    }
    first
}

/// Call it in the content of the dialog. The pass after one that only measured opens it again.
pub(super) fn dialog_measured(ui: &Ui, id: Id) {
    if ui.is_sizing_pass() {
        with(ui.ctx(), |window| {
            if let Some(dialog) = window.dialogs.iter_mut().find(|dialog| dialog.id == id) {
                dialog.measured = true;
            }
        });
    }
}

/// Takes Escape for a question in a page. It is not for it while something lies above the page, and
/// of two questions the last one gets it.
pub(super) fn escape_in_page(ui: &Ui, id: Id) -> bool {
    let mine = with(ui.ctx(), |window| {
        let on_top = window.dialogs.iter().rfind(|dialog| dialog.modal);
        let last = window
            .dialogs
            .iter()
            .rfind(|dialog| !dialog.modal && dialog.layer == ui.layer_id());
        on_top.is_none_or(|dialog| dialog.layer == ui.layer_id())
            && last.is_some_and(|dialog| dialog.id == id)
    });
    mine && escape(ui.ctx())
}

/// Takes Escape. egui takes the focus away for that key. It stays where it was here, because the
/// caller may keep the dialog and ask first. A held key closes one thing, not all of them.
pub(crate) fn escape(ctx: &Context) -> bool {
    let pressed = ctx.input(|input| key_goes_down(input, Key::Escape));
    if take_key(ctx, Key::Escape)
        && let Some(last) = with(ctx, |window| window.last)
    {
        ctx.memory_mut(|memory| memory.request_focus(last));
    }
    pressed
}

impl Plugin for Windows {
    fn debug_name(&self) -> &'static str {
        "focus and names of the controls"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let window = self.0.entry(ui.ctx().viewport_id()).or_default();
        window.asked.clear();
        window.scrolled_to = None;
        // egui took the focus away, because its control was not there.
        if let Some(id) = window.left_out.take() {
            ui.ctx().memory_mut(|memory| {
                if memory.focused().is_none() {
                    memory.request_focus(id);
                }
            });
        }
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let window = self.0.entry(ctx.viewport_id()).or_default();
        let pass = ctx.cumulative_pass_nr();
        let mut focused = ctx.memory(|memory| memory.focused());
        if ctx.will_discard() {
            // Nobody sees this pass. The next one says what is there and what is gone.
            window.left_out = focused.filter(|id| !is_there(ctx, *id));
            return;
        }
        // The lowest dialog that is gone knows what is still there.
        let gone = window.dialogs.iter().find(|dialog| dialog.pass != pass);
        if let Some(gone) = gone
            && !focused.is_some_and(|id| is_there(ctx, id))
        {
            focused = gone.before.iter().copied().find(|id| is_there(ctx, *id));
            if let Some(id) = focused {
                ctx.memory_mut(|memory| memory.request_focus(id));
                ctx.request_repaint();
            }
        }
        window.dialogs.retain(|dialog| dialog.pass == pass);
        let had_focus = window.lost || window.last.is_some();
        let lost = had_focus && !focused.is_some_and(|id| is_there(ctx, id));
        if lost && !window.lost {
            // Once, for the window that gives the focus to something else.
            ctx.request_repaint();
        }
        let was_there = window.last.is_none_or(|id| is_there(ctx, id));
        window.gone = lost && (window.gone || !was_there);
        window.lost = lost;
        window.last = focused;
        if focused.is_none() {
            window.in_view = None;
        }
    }
}

/// Whether this pass drew the control `id`, and it is not turned off.
fn is_there(ctx: &Context, id: Id) -> bool {
    ctx.viewport(|window| {
        let widget = window.this_pass.widgets.get(id);
        widget.is_some_and(|widget| widget.enabled)
    })
}
