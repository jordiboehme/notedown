//! The recycle bin: its buttons, the question before it is emptied, and the row of something that needs
//! another name to come back.

use egui::{Align, Align2, Layout, Popup, Rect, Stroke, Ui, UiBuilder, pos2, vec2};
use notedown_app_model::actions::Action as Do;
use notedown_app_model::bin::{EMPTY_BIN, Question};
use notedown_app_model::place::At;
use notedown_app_model::rows::RowId;

use super::naming::name_field;
use super::toolbar::button_row;
use super::{Frame, Part};
use crate::bidi::{self, Start};
use crate::widgets::{self, Answer, Button, Kind};
use crate::{metrics, theme};

impl Frame<'_> {
    /// Whether the rows of the bin are on the screen.
    pub(super) fn shows_bin(&self) -> bool {
        *self.library.place().at() == At::Bin && !self.is_searching()
    }

    /// "Restore" for the picked item and "Empty Recycle Bin", at the right end of `place`. Gives where
    /// they begin.
    pub(super) fn bin_buttons(&mut self, ui: &mut Ui, place: Rect) -> f32 {
        let buttons = [
            (
                Do::Restore.text(),
                self.library.can().contains(&Do::Restore),
            ),
            (EMPTY_BIN, self.work.bin.can_empty()),
        ];
        let (left, pressed) = button_row(ui, place, &buttons);
        match pressed {
            Some(0) => {
                let rows = self.library.rows();
                if let Some(RowId::Bin(key)) = rows.picked().and_then(|row| rows.id(row)) {
                    self.commands.files.extend(self.work.restore(&key));
                }
                self.acted = true;
            }
            Some(_) => {
                self.work.ask_empty();
                self.acted = true;
            }
            None => {}
        }
        left
    }

    /// The question before the bin is emptied, above its rows. Gives where the rows begin.
    pub(super) fn empty_question(&mut self, ui: &mut Ui, place: Rect) -> f32 {
        let Some(question) = self.work.bin.question().cloned() else {
            return place.top();
        };
        let Question { text, buttons, .. } = &question;
        let answers = buttons.map(|(choice, text)| match choice {
            choice if choice == question.default => Answer::safe(text),
            _ => Answer::new(text, Kind::Danger),
        });
        let (answer, bottom) = self.question(ui, "empty", place, text, &answers, true);
        if let Some(answer) = answer {
            let (choice, _) = question.buttons[answer];
            let asked = self.work.answer_empty(&question, choice);
            self.commands.files.extend(asked);
            self.acted = true;
        }
        let y = bottom - metrics::LINE * 0.5;
        let line = Stroke::new(metrics::LINE, theme::palette(ui).rule);
        ui.painter().hline(place.x_range(), y, line);
        bottom
    }

    /// A question over the whole width at the top of `place`. Gives the answer and where it ends. It
    /// does not take the focus when somebody types elsewhere, see `takes_focus`.
    pub(super) fn question(
        &mut self,
        ui: &mut Ui,
        name: &str,
        place: Rect,
        text: &str,
        answers: &[Answer<'_>],
        takes_focus: bool,
    ) -> (Option<usize>, f32) {
        let inner = place.shrink2(vec2(metrics::SPACE_20, metrics::SPACE_12));
        let mut part = self.part(ui, name, inner);
        part.set_clip_rect(place.intersect(ui.clip_rect()));
        part.spacing_mut().item_spacing.y = metrics::SPACE_4;
        let safe = answers.iter().position(|answer| answer.safe);
        let escapes = !takes_focus && self.was_in_question && !Popup::is_any_open(part.ctx());
        let answer = if takes_focus {
            widgets::question_in(&mut part, text, "", answers)
        } else {
            widgets::quiet_question_in(&mut part, text, "", answers)
        };
        let ctx = part.ctx();
        let answer = answer.or(safe.filter(|_| escapes && widgets::escape(ctx)));
        self.window.in_question |= widgets::focus_is_in(ctx, part.min_rect());
        (answer, part.min_rect().bottom() + metrics::SPACE_12)
    }

    /// The field of a restore whose place is taken, with its buttons, in one line. `says_why` shows the
    /// reason beside it.
    pub(super) fn restore_field(&mut self, ui: &mut Ui, key: &str, place: Rect, says_why: bool) {
        let Some(restoring) = self.work.bin.restoring(key) else {
            return;
        };
        let Some(field) = &mut restoring.field else {
            return;
        };
        let id = self.root.with(("restore", key));
        let builder = UiBuilder::new().scope_id(id).max_rect(place);
        let mut part = ui.new_child(builder);
        part.set_clip_rect(place.expand(metrics::SPACE_6).intersect(ui.clip_rect()));
        let button = |text| Button::new(text, Kind::Plain);
        let wide = |text| button(text).width(&part);
        let buttons = wide(RESTORE) + metrics::SPACE_8 + wide(CANCEL);
        let left = place.right() - buttons;
        let mut words = place.with_max_x(left - metrics::SPACE_12);
        // The reason is read as a whole when the field can give it the room.
        let mut width = metrics::FIELD_W.min(words.width());
        if says_why {
            let why = widgets::width_of(&part, &restoring.text, metrics::secondary());
            let free = words.width() - metrics::SPACE_12 - why.ceil() - metrics::LINE;
            width = free.clamp(width.min(metrics::SHORT_FIELD_W), width);
        }
        let typed = words.with_max_x(words.left() + width);
        let typed = name_field(&mut part, typed, "Another name", field);
        let why = restoring.text.clone();

        let row = UiBuilder::new()
            .max_rect(place.with_min_x(left))
            .layout(Layout::left_to_right(Align::Center));
        let mut row = part.new_child(row);
        row.spacing_mut().item_spacing.x = metrics::SPACE_8;
        let restore = button(RESTORE).show(&mut row).clicked() || typed.is_entered;
        let cancel = button(CANCEL).show(&mut row).clicked();
        if says_why {
            words.min.x += width + metrics::SPACE_12;
            sentence(&mut part, words, &why);
        }
        if part.memory(|memory| memory.has_focus(typed.id)) {
            self.window.restores = Some(key.to_owned());
        }
        if restore {
            self.commands.files.extend(self.work.name_restored(key));
            self.acted = true;
        } else if cancel {
            self.cancel_restore(key);
        }
    }

    pub(super) fn cancel_restore(&mut self, key: &str) {
        self.commands.files.extend(self.work.cancel_restore(key));
        self.window.wants = Some(Part::List);
        self.acted = true;
    }
}

const RESTORE: &str = "Restore";
const CANCEL: &str = "Cancel";

/// One line of quiet text in the middle of `place`, with all of it in its tooltip when it is cut.
fn sentence(ui: &mut Ui, place: Rect, text: &str) {
    if place.width() < metrics::CONTROL {
        return;
    }
    let colour = theme::palette(ui).ink;
    let line = bidi::one_line(ui, text, metrics::secondary(), colour, place.width());
    let is_cut = line.elided;
    let at = Align2::LEFT_CENTER.align_size_within_rect(line.size(), place);
    let at = Rect::from_min_size(pos2(at.left(), at.top()), at.size());
    let label = bidi::label(&mut ui.new_child(UiBuilder::new().max_rect(at)), line, text);
    if is_cut {
        bidi::tooltip(label, text, Start::Left);
    }
}
