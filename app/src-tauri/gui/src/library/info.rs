//! "Info": the small panel with the facts about a note, a file or a folder. It opens where it was asked
//! for: at a row, or below its button in the head of the note.
//!
//! [`Info`] says its lines. The first frame can have some that wait. The place of the others does not
//! depend on them.

use egui::accesskit::{HasPopup, Role};
use egui::{
    Context, Id, Key, Margin, Popup, PopupCloseBehavior, PopupKind, Pos2, Rect, RectAlign,
    Response, Sense, Ui, WidgetInfo, vec2,
};
use notedown_app_model::actions::Item;
use notedown_app_model::info::Info;
use notedown_app_model::place::Opening;
use notedown_app_model::time::LocalTime;

use super::{Frame, Part};
use crate::bidi::{self, Start};
use crate::icons::Icon;
use crate::widgets::{self, ALL_KEYS, icon_button};
use crate::{metrics, theme};

pub(crate) const INFO: &str = "Info";
/// All words that can stand on the left. The values begin right of the widest one.
const WORDS: [&str; 6] = ["Created", "Changed", "Size", "Pages", "Contents", "Folder"];
/// The part of the panel that has the focus.
const ITSELF: &str = "itself";
/// So many lines a long name or a long path gets.
const LINES: usize = 4;

/// Where it was asked for. The focus goes back there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    Menu(Part),
    /// In the head of this opening of a note.
    Button {
        id: Id,
        opening: Opening,
        by_key: bool,
    },
}

struct Open {
    /// Below it the panel stands. From a menu it is the upper left corner once `is_placed`.
    at: Pos2,
    /// It has its place and keeps it, also when it gets shorter.
    is_placed: bool,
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
            is_placed: false,
            from,
            is_new: true,
        });
    }

    /// The button in the head of the open note. A second click closes the panel.
    pub(super) fn info_button(&mut self, ui: &mut Ui, place: Rect) {
        let mut part = self.part(ui, "info button", place);
        part.set_clip_rect(place.expand(metrics::SPACE_6));
        let button = icon_button(&mut part, Icon::Info, INFO);
        self.info_stays_below(&button);
        let is_open = self.window.info.is_from_button();
        part.ctx().accesskit_node_builder(button.id, |node| {
            node.set_has_popup(HasPopup::Dialog);
            node.set_expanded(is_open);
        });
        if !button.clicked() {
            return;
        }
        if is_open {
            self.end_info(ui);
        } else {
            self.info_below(&button);
        }
    }

    /// Opens it for the open note, below the button that was pressed for it.
    pub(crate) fn info_below(&mut self, button: &Response) {
        let Some(opening) = self.library.place().note().map(|note| note.opening) else {
            return;
        };
        let now_ms = self.around.now_ms;
        self.act(|library| library.show_note_info(now_ms));
        let from = From::Button {
            id: button.id,
            opening,
            by_key: self.window.by_key,
        };
        self.open_info(below(button), from);
    }

    /// The open panel goes along with its button. In a window of another width that can be the other
    /// one: "Info" itself, or the menu that has it.
    pub(crate) fn info_stays_below(&mut self, button: &Response) {
        if let Some(open) = &mut self.window.info.0
            && let From::Button { id, .. } = &mut open.from
        {
            *id = button.id;
            open.at = below(button);
        }
    }

    fn end_info(&mut self, ui: &Ui) {
        let Some(Open { from, .. }) = self.window.info.0.take() else {
            return;
        };
        Popup::close_id(ui.ctx(), self.info_id());
        self.act(|library| {
            library.end_info();
            Vec::new()
        });
        match from {
            From::Menu(part) => self.window.wants = Some(part),
            From::Button {
                id, by_key: true, ..
            } => {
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
        if let From::Button {
            opening, by_key, ..
        } = &mut open.from
        {
            let now = self.library.place().note().map(|note| note.opening);
            if now != Some(*opening) {
                // The keys are for the other note, not for its button.
                *by_key = false;
                let itself = self.info_id().with(ITSELF);
                let is_taken = is_elsewhere(ui.ctx(), itself);
                self.end_info(ui);
                if is_taken {
                    self.window.wants = None;
                }
                return;
            }
        }
        let (at, is_placed) = (open.at, open.is_placed);
        let is_new = std::mem::take(&mut open.is_new);
        let align = match open.from {
            From::Menu(_) => RectAlign::BOTTOM_START,
            From::Button { .. } => RectAlign::BOTTOM_END,
        };
        let Some(info) = self.library.info() else {
            return self.end_info(ui);
        };
        let (ctx, id) = (ui.ctx(), self.info_id());
        if is_new {
            Popup::open_id(ctx, id);
        }
        let itself = id.with(ITSELF);
        let local = self.around.local;
        let mut popup = Popup::new(id, ctx.clone(), at, ui.layer_id()).align(align);
        if is_placed {
            popup = popup.align_alternatives(&[]);
        }
        let shown = popup
            .kind(PopupKind::Popup)
            .open_memory(None)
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
                egui::Frame::new()
                    .inner_margin(Margin::same(metrics::SPACE_8 as i8))
                    .show(ui, |ui| facts(ui, info, local));
            });
        // At the lower edge egui puts it above the pointer and would hold its lower edge. In the first
        // frame it does not know how high it is.
        if let (Some(shown), Some(open)) = (shown, &mut self.window.info.0)
            && matches!(open.from, From::Menu(_))
            && !is_new
            && !is_placed
        {
            open.at = shown.response.rect.min;
            open.is_placed = true;
        }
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
        let is_taken = !by_key && is_elsewhere(ctx, itself);
        self.end_info(ui);
        if wants_search {
            self.window.wants = Some(Part::Search);
        } else if is_taken {
            self.window.wants = None;
        }
    }
}

/// Something that is not the panel `itself` has the focus.
fn is_elsewhere(ctx: &Context, itself: Id) -> bool {
    let focused = ctx.memory(|memory| memory.focused());
    focused.is_some_and(|focused| focused != itself)
}

/// The upper right corner of a panel below its button.
fn below(button: &Response) -> Pos2 {
    button.rect.right_bottom() + vec2(0.0, metrics::SPACE_4)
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
