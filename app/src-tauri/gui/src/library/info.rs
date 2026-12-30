//! "Info": the small panel with the facts about a note, a file or a folder. It opens where it was asked
//! for: at a row, or below its button in the head of the note.
//!
//! [`Info`] says its lines. The first frame can have some that wait. The place of the others does not
//! depend on them.

use egui::accesskit::{HasPopup, Role};
use egui::{
    Id, Key, Margin, Popup, PopupCloseBehavior, PopupKind, Pos2, Rect, RectAlign, Response, Sense,
    Ui, WidgetInfo, vec2,
};
use notedown_app_model::actions::Item;
use notedown_app_model::info::Info;
use notedown_app_model::time::LocalTime;

use super::{Frame, Part};
use crate::bidi::{self, Start};
use crate::icons::Icon;
use crate::widgets::{self, ALL_KEYS, icon_button};
use crate::{metrics, theme};

pub(crate) const INFO: &str = "Info";
/// All words that can stand on the left. The values begin right of the widest one.
const WORDS: [&str; 6] = ["Created", "Changed", "Size", "Pages", "Contents", "Folder"];
/// So many lines a long name or a long path gets.
const LINES: usize = 4;

/// Where it was asked for. The focus goes back there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    Menu(Part),
    Button { id: Id, by_key: bool },
}

struct Open {
    at: Pos2,
    from: From,
    /// In the frame that opens it.
    is_new: bool,
}

#[derive(Default)]
pub(super) struct InfoUi(Option<Open>);

impl InfoUi {
    pub(super) fn leave_account(&mut self) {
        self.0 = None;
    }

    fn is_from_button(&self) -> bool {
        let from = self.0.as_ref().map(|open| open.from);
        matches!(from, Some(From::Button { .. }))
    }
}

impl Frame<'_> {
    fn info_id(&self) -> Id {
        self.root.with("info")
    }

    /// Opens it for what a menu is about, at the place of the menu.
    pub(super) fn info_of(&mut self, item: &Item, at: Pos2, window: Rect, back: Part) {
        let now_ms = self.around.now_ms;
        self.act(|library| library.show_info(item, now_ms));
        // Not at the edge of the window. It has some room around its lines, too.
        let most = window.right() - metrics::INFO_W - metrics::SPACE_24 - metrics::SPACE_16;
        let at = Pos2::new(at.x.min(most), at.y);
        self.open_info(at, From::Menu(back));
    }

    fn open_info(&mut self, at: Pos2, from: From) {
        self.window.info.0 = Some(Open {
            at,
            from,
            is_new: true,
        });
    }

    /// The button in the head of the open note. A second click closes the panel.
    pub(super) fn info_button(&mut self, ui: &mut Ui, place: Rect) {
        let mut part = self.part(ui, "info button", place);
        part.set_clip_rect(place.expand(metrics::SPACE_6));
        let button = icon_button(&mut part, Icon::Info, INFO);
        let is_open = self.window.info.is_from_button();
        part.ctx().accesskit_node_builder(button.id, |node| {
            node.set_has_popup(HasPopup::Dialog);
            node.set_expanded(is_open);
        });
        if !button.clicked() {
            return;
        }
        if is_open {
            self.end_info(ui, self.button_with(&button));
        } else {
            self.info_below(&button);
        }
    }

    /// Opens it for the open note, below the button that was pressed for it.
    pub(crate) fn info_below(&mut self, button: &Response) {
        let now_ms = self.around.now_ms;
        self.act(|library| library.show_note_info(now_ms));
        let at = button.rect.right_bottom() + vec2(0.0, metrics::SPACE_4);
        self.open_info(at, self.button_with(button));
    }

    fn button_with(&self, button: &Response) -> From {
        From::Button {
            id: button.id,
            by_key: self.window.by_key,
        }
    }

    fn end_info(&mut self, ui: &Ui, from: From) {
        self.window.info.0 = None;
        Popup::close_id(ui.ctx(), self.info_id());
        self.act(|library| {
            library.end_info();
            Vec::new()
        });
        match from {
            From::Menu(part) => self.window.wants = Some(part),
            From::Button { id, by_key: true } => {
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            From::Button { .. } => self.window.wants = Some(Part::Note),
        }
    }

    /// Draws the open panel. Call it after all that it lies on.
    pub(super) fn info(&mut self, ui: &Ui) {
        let Some(open) = &mut self.window.info.0 else {
            return;
        };
        let (at, from) = (open.at, open.from);
        let is_new = std::mem::take(&mut open.is_new);
        let is_there = match from {
            From::Menu(_) => true,
            From::Button { .. } => self.library.place().note().is_some(),
        };
        let Some(info) = self.library.info().filter(|_| is_there) else {
            return self.end_info(ui, from);
        };
        let (ctx, id) = (ui.ctx(), self.info_id());
        if is_new {
            Popup::open_id(ctx, id);
        }
        let align = match from {
            From::Menu(_) => RectAlign::BOTTOM_START,
            From::Button { .. } => RectAlign::BOTTOM_END,
        };
        let itself = id.with("itself");
        let local = self.around.local;
        Popup::new(id, ctx.clone(), at, ui.layer_id())
            .kind(PopupKind::Popup)
            .open_memory(None)
            .align(align)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .accessible_name(INFO)
            .show(|ui| {
                let response =
                    ui.interact(ui.max_rect(), itself, Sense::focusable_noninteractive());
                let name = format!("{INFO}: {}", info.title());
                response.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, name.as_str()));
                if response.has_focus() {
                    ui.memory_mut(|memory| memory.set_focus_lock_filter(itself, ALL_KEYS));
                }
                // An id of its own for each panel, so that no mark of the last one stays in it.
                ui.push_id(info.number(), |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin::same(metrics::SPACE_8 as i8))
                        .show(ui, |ui| facts(ui, info, local));
                });
            });
        let wants_search = self.window.wants == Some(Part::Search);
        let by_key = !widgets::keys(ctx, &[Key::Escape, Key::Tab]).is_empty();
        if !by_key && !wants_search && Popup::is_id_open(ctx, id) {
            // All keys are for it. A click into it takes the focus away.
            ctx.memory_mut(|memory| {
                if is_new || memory.focused().is_none() {
                    memory.request_focus(itself);
                }
            });
            self.window.wants = None;
            return;
        }
        // A click beside it can have given the focus to something else.
        let focused = ctx.memory(|memory| memory.focused());
        let is_taken = !by_key && focused.is_some_and(|focused| focused != itself);
        self.end_info(ui, from);
        if wants_search {
            self.window.wants = Some(Part::Search);
        } else if is_taken {
            self.window.wants = None;
        }
    }
}

/// The name, and below it a line for each fact: the word on the left and the value right of it.
fn facts(ui: &mut Ui, info: &Info, local: &dyn LocalTime) {
    let p = theme::palette(ui);
    ui.set_width(metrics::INFO_W);
    ui.spacing_mut().item_spacing.y = 0.0;
    let title = info.title();
    let font = metrics::body_strong();
    let lines = bidi::some_lines(ui, title, Start::Left, font, p.ink, metrics::INFO_W, LINES);
    let (_, at) = ui.allocate_space(vec2(metrics::INFO_W, lines.size().y));
    let response = bidi::to_mark(ui, "title", at.min, lines.clone(), title);
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_role(Role::Heading));
    widgets::whole_text(response, &lines, title);
    ui.add_space(metrics::SPACE_4);
    let widths = WORDS.map(|word| widgets::width_of(ui, word, metrics::secondary()));
    let words = widths.into_iter().fold(0.0, f32::max) + metrics::SPACE_16;
    for line in info.lines(local) {
        let value = line.value.as_deref().unwrap_or("...");
        let font = metrics::secondary();
        let room = metrics::INFO_W - words;
        let lines = bidi::some_lines(ui, value, Start::Left, font.clone(), p.ink, room, LINES);
        ui.add_space(metrics::SPACE_6);
        let (_, at) = ui.allocate_space(vec2(metrics::INFO_W, lines.size().y));
        let top = at.min;
        let word = bidi::one_line(ui, line.word, font, p.muted, words);
        ui.painter().galley(top, word, p.muted);
        let response = bidi::to_mark(ui, line.word, top + vec2(words, 0.0), lines.clone(), value);
        let value = line.value.as_deref().unwrap_or("Loading...");
        let spoken = format!("{}: {value}", line.word);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_value(spoken));
        widgets::whole_text(response, &lines, value);
    }
}
