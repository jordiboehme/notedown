//! The keys of the whole window, and what has the focus after a frame.

use std::time::Duration;

use egui::{Key, Modifiers, Popup, Ui};
use notedown_app_model::escape::{Ends, On, escape};
use notedown_app_model::library::{Focus, Library, NameAt};
use notedown_app_model::names::End;

use super::columns::Places;
use super::{Frame, Part};
use crate::widgets;

impl Frame<'_> {
    /// The keys that work wherever the focus is, and Escape.
    pub(super) fn keys(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::F)) {
            self.window.wants = Some(Part::Search);
            if self.has_large_view() {
                self.end_alone();
            }
        }
        let restores = self.window.restores.take();
        let is_dragging = self.window.dragged.is_some() || self.window.drop.drag.is_on();
        // An open menu takes Escape itself, and so does a question that has the focus.
        let is_taken = Popup::is_any_open(ctx) || (self.was_in_question.is_some() && !is_dragging);
        if is_taken || !widgets::escape(ctx) {
            return;
        }
        if let Some((key, since)) = restores.filter(|_| !is_dragging) {
            if self.is_meant(ctx, since) {
                self.cancel_restore(&key);
            }
            return;
        }
        let focused = ctx.memory(|memory| memory.focused());
        let list_is_there = self.places(ui.max_rect()).list.is_some();
        let on = On {
            dragging: is_dragging,
            naming: self.name_at().is_some(),
            typed: focused.is_some()
                && focused == self.window.search_id
                && !self.library.search().text.is_empty(),
            large_view: self.has_large_view(),
            in_note: focused.is_some() && self.window.note.in_body() && list_is_there,
            note: self.library.place().note().is_some(),
            searching: self.is_searching(),
            ..On::default()
        };
        match escape(&on) {
            Some(Ends::Drag) => {
                if let Some((column, before)) = self.window.dragged.take() {
                    *self.width(column) = before;
                }
                self.window.drop.drag.stop();
                ctx.stop_dragging();
            }
            Some(Ends::NameField) => {
                let back = match self.name_at() {
                    Some(NameAt::TreeRow(_)) => Part::Tree,
                    _ => Part::List,
                };
                self.end_name(End::Escape, back);
            }
            Some(Ends::LargeView) => self.end_alone(),
            Some(Ends::SearchText | Ends::Search) => self.act(Library::end_search),
            Some(Ends::NoteFocus) => self.window.wants = Some(Part::List),
            Some(Ends::Note) => self.act(Library::close_note),
            _ => {}
        }
    }

    pub(super) fn end(&mut self, ui: &Ui, places: Places) {
        let ctx = ui.ctx();
        match self.library.take_focus() {
            Some(Focus::List) => self.window.wants = Some(Part::List),
            Some(Focus::Note) => self.window.wants = Some(Part::Note),
            None => {}
        }
        // After the last control Tab leaves nothing focused for a frame, and then the first one is.
        let nothing = ctx.memory(|memory| memory.focused().is_none());
        let window = &mut *self.window;
        // Something has the focus again. When that is lost later, the click has nothing to do with it.
        if !nothing && !ctx.input(|input| input.pointer.any_down()) {
            window.clicked = None;
        }
        // In the frame after a question what had the focus before it gets it back by itself.
        let mut questions = window.questions.iter().chain(&window.were_questions);
        if !questions.any(|(name, _)| window.clicked == Some(name)) {
            window.clicked = None;
        }
        if self.lost && nothing && window.clicked.is_none() && window.wants.is_none() {
            // A button of the note that is off now, or gone, leaves the focus near it.
            let in_note = window.note.has_focus() && places.note.is_some();
            window.wants = Some(if in_note { Part::Note } else { Part::List });
        }
        // What was asked for in this frame can change which parts are there. Then the next one knows.
        // The large view has a focus of its own.
        if !self.acted && !self.has_large_view() {
            let to = match self.window.wants.take() {
                // The list is folded, so the note is the next best place.
                Some(Part::List) if places.list.is_none() => Some(self.side_id()),
                Some(Part::List) => Some(self.list_id()),
                Some(Part::Tree) if places.sidebar.is_none() => Some(self.list_id()),
                Some(Part::Tree) => Some(self.tree_id()),
                Some(Part::Note) if places.note.is_none() => Some(self.list_id()),
                Some(Part::Note) => {
                    let back = self.window.note.back.take();
                    Some(back.unwrap_or_else(|| self.side_id()))
                }
                Some(Part::Search) => {
                    if let Some(id) = self.window.search_id {
                        widgets::select_all(ui, id, self.library.search().text);
                        ctx.request_repaint();
                    }
                    None
                }
                None => None,
            };
            if let Some(id) = to {
                ctx.memory_mut(|memory| memory.request_focus(id));
                ctx.request_repaint();
            }
        }
        self.window.note.look_for_focus(ctx);
        if self.acted {
            ctx.request_repaint();
            return;
        }
        let dues = [
            self.library.next_change_ms(),
            self.work.next_change_ms(),
            self.window.drop.drag.next_change_ms(),
        ];
        if let Some(due) = dues.into_iter().flatten().min() {
            let rest = due.saturating_sub(self.around.now_ms);
            ctx.request_repaint_after(Duration::from_millis(rest));
        }
    }
}

/// Whether the user pressed a key that is no shortcut.
pub(super) fn is_key(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::Key { pressed: true, modifiers, .. } if !modifiers.command
    )
}
