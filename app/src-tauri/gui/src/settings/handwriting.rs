use std::time::Duration;

use egui::{Id, Rect, Response, Ui};
use notedown_app_core::hand::HandJob;
use notedown_app_model::SettingsPage;
use notedown_app_model::settings::hand::{
    ALL_SEEN, COPY, FLATCRAFT_NOTE, HARD_TO_READ, HandPlace, HandView, KEPT, LOADING, OWN_TEXT,
    QUESTION, SIZE, TERMS, WARNING, ink_name, sample_name,
};
use notedown_app_model::settings::{Ask, Link, Tone};

use super::ink::{ink, no_ink};
use super::{Page, line, not_opened, part, state_beside, value};
use crate::widgets::{
    self, Answer, Button, Kind, Line, State, TextField, banner, button, footer, live_text_unseen,
    progress, question_in, rule, settings_row, state_line, text_box,
};
use crate::{bidi, metrics, theme};

/// The longest text that somebody can type to see it in their handwriting.
const LONGEST: usize = 200;
/// After this time VoiceOver says that the ink still comes. Mostly it is there before.
const LONG: Duration = Duration::from_secs(1);

/// What the page knows of the last frame.
#[derive(Default)]
pub(super) struct Seen {
    /// The focus was on the line to look at or its answers.
    was_at_line: bool,
    /// The sentences take the focus when they come, because somebody pressed the button for them.
    to_sentences: bool,
    /// The line that the page shows, once it was there.
    line: Option<Shown>,
    /// Since when a line waits for its ink.
    loads: Option<f64>,
    /// When the last press of a button began.
    pressed: f64,
    /// The fields. What was typed is in the memory of egui too.
    fields: Vec<Id>,
    /// Whose handwriting it is, see [`Hand::place`](notedown_app_model::settings::hand::Hand::place).
    place: u64,
}

/// The line to look at, or that there is none.
struct Shown {
    id: Option<String>,
    /// Its ink is there.
    is_whole: bool,
    /// When it came in place of another one, or its ink came.
    since: f64,
}

impl Seen {
    /// The page is gone: egui forgets what its fields had, also for an undo.
    pub fn forget(&mut self, ctx: &egui::Context) {
        std::mem::take(self).forget_typing(ctx);
    }

    fn forget_typing(&self, ctx: &egui::Context) {
        for field in &self.fields {
            widgets::forget_typing(ctx, *field);
        }
    }

    /// The page shows the line `id` in this frame. `is_whole`: with its ink.
    fn shows(&mut self, ui: &Ui, id: Option<&str>, is_whole: bool) {
        let now = ui.input(|input| input.time);
        if ui.input(widgets::press_begins) {
            self.pressed = now;
        }
        if let Some(line) = self.line.as_mut().filter(|line| line.id.as_deref() == id) {
            if is_whole && !line.is_whole {
                line.since = now;
            }
            line.is_whole = is_whole;
            return;
        }
        // An undo must not bring back the text of the line before.
        self.forget_typing(ui.ctx());
        let since = match self.line {
            Some(_) => now,
            None => f64::NEG_INFINITY,
        };
        let id = id.map(str::to_owned);
        self.line = Some(Shown {
            id,
            is_whole,
            since,
        });
    }

    /// What VoiceOver says of a line that waits for its ink.
    fn waits(&mut self, ui: &Ui, is_loading: bool) -> &'static str {
        if !is_loading {
            self.loads = None;
            return "";
        }
        let now = ui.input(|input| input.time);
        let rest = *self.loads.get_or_insert(now) + LONG.as_secs_f64() - now;
        if rest <= 0.0 {
            return LOADING;
        }
        ui.request_repaint_after(Duration::from_secs_f64(rest));
        ""
    }

    /// Whether the press was meant for the line that shows. It was not when the line came after it, or
    /// so shortly before it that this is the second click of a double click.
    fn is_meant(&self, ui: &Ui) -> bool {
        let delay = ui.options(|all| all.input_options.max_double_click_delay);
        let line = self.line.as_ref();
        line.is_some_and(|line| self.pressed >= line.since + delay)
    }

    #[cfg(test)]
    pub fn fields(&self) -> &[Id] {
        &self.fields
    }

    fn has_field(&mut self, field: &Response) {
        if !self.fields.contains(&field.id) {
            self.fields.push(field.id);
        }
    }
}

/// The controls that can be the next one when another one is gone.
#[derive(Default)]
struct Next {
    /// The field of the line, and "Undo" when there is no line.
    line: Option<Response>,
    /// The notice, the base model, the look and the learning, as far as they are there.
    steps: Vec<Response>,
}

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    let view = page.settings.hand_view();
    let place = page.settings.hand.place();
    if page.window.hand.place != place {
        // What was typed for the handwriting before is not for this one.
        page.window.hand.forget_typing(ui.ctx());
        page.window.hand.place = place;
    }
    live_text_unseen(ui, "Handwriting, result", &page.settings.hand_said());
    let mut next = Next::default();
    notice(ui, page, &view, &mut next);
    let is_on = !page.settings.hand.is_deleting();
    ui.add_enabled_ui(is_on, |ui| steps(ui, page, &view, &mut next));
    if view.remove {
        remove(ui, page);
    }
    give_focus(ui, page, &next);
}

fn steps(ui: &mut Ui, page: &mut Page<'_>, view: &HandView, next: &mut Next) {
    if view.base {
        part(ui, "Base model");
        base(ui, page, view, next);
    }
    if view.lines {
        part(ui, "Your lines");
        lines(ui, page, view, next);
    }
    if view.ask {
        part(ui, "Lines to look at");
        ui.add_space(metrics::SPACE_12);
        look_at_line(ui, page, next);
    }
    if view.practice {
        part(ui, "Practice");
        practice(ui, page);
    }
    if view.learn {
        part(ui, "Learn");
        learn(ui, page, view, next);
    }
    if view.result {
        part(ui, "Result");
        ui.add_space(metrics::SPACE_12);
        result(ui, page, view);
    }
}

/// Gives the focus to the next step when its control is gone, because a step has ended for example.
fn give_focus(ui: &Ui, page: &mut Page<'_>, next: &Next) {
    if !widgets::focus_is_gone(ui.ctx()) {
        return;
    }
    let line = next.line.iter().filter(|_| page.window.hand.was_at_line);
    let mut all = line.chain(&next.steps);
    if let Some(next) = all.find(|control| control.enabled()) {
        next.request_focus();
    }
}

/// What is wrong, or that the state comes soon.
fn notice(ui: &mut Ui, page: &mut Page<'_>, view: &HandView, next: &mut Next) {
    let Some(notice) = &view.notice else { return };
    part(ui, "Handwriting");
    let tone = if notice.is_bad {
        Tone::Bad
    } else {
        Tone::Plain
    };
    let pressed = settings_row(ui, "Status", line((&notice.text, tone)), |ui| {
        let text = match (notice.retries, notice.logs_in) {
            (true, _) => "Retry",
            (_, true) => "Open Account",
            _ => return false,
        };
        let button = button(ui, text, Kind::Plain);
        let pressed = button.clicked();
        // After a try the steps come first, as soon as they are there.
        if !view.lines && !view.base {
            next.steps.push(button);
        }
        pressed
    });
    if pressed {
        let asks = match notice.retries {
            true => page.settings.hand.open(),
            false => page.settings.show(SettingsPage::Account),
        };
        page.asks(asks);
    }
}

/// A step with the button that starts it, or how far it is and "Stop". Both are one control for the focus.
struct Step<'a> {
    job: HandJob,
    title: &'a str,
    /// The text of the button that starts it.
    start: &'a str,
    /// What the progress is called.
    name: &'a str,
    /// What stands before the button that starts it.
    state: &'a str,
    kind: Kind,
    can_start: bool,
}

impl Step<'_> {
    fn show(
        self,
        ui: &mut Ui,
        page: &mut Page<'_>,
        view: &HandView,
        note: (&str, Tone),
    ) -> Response {
        let share = view
            .running
            .filter(|(job, _)| *job == self.job)
            .map(|(_, share)| share as f32);
        let stops = page.settings.hand.busy_with() == Some(self.job.into());
        let button = settings_row(ui, self.title, line(note), |ui| {
            let text = match share {
                Some(share) => {
                    progress(ui, self.name, Some(share), "");
                    "Stop"
                }
                None => {
                    if !self.state.is_empty() {
                        state_beside(ui, State::Problem, self.state);
                    }
                    self.start
                }
            };
            let kind = if share.is_some() {
                Kind::Plain
            } else {
                self.kind
            };
            let button = Button::new(text, kind).id(self.start).busy(stops);
            let is_on = match share {
                Some(_) => stops || page.settings.hand.can_stop(),
                None => self.can_start,
            };
            ui.add_enabled_ui(is_on, |ui| button.show(ui)).inner
        });
        if button.clicked() {
            let asks = match share {
                Some(_) => page.settings.hand.stop(),
                None => page.settings.hand.start(self.job),
            };
            page.asks(asks);
        }
        button
    }
}

fn base(ui: &mut Ui, page: &mut Page<'_>, view: &HandView, next: &mut Next) {
    settings_row(ui, "Model", TERMS, |ui| value(ui, SIZE));
    rule(ui);
    let problem = page.settings.hand.base_problem().map(str::to_owned);
    let note = match &problem {
        Some(why) => (why.as_str(), Tone::Bad),
        None => ("", Tone::Plain),
    };
    let step = Step {
        job: HandJob::Pull,
        title: "Status",
        start: "Download",
        name: "Download",
        state: "Not downloaded",
        kind: Kind::Main,
        can_start: view.can_start,
    };
    next.steps.push(step.show(ui, page, view, note));
}

fn lines(ui: &mut Ui, page: &mut Page<'_>, view: &HandView, next: &mut Next) {
    let hand = &page.settings.hand;
    let (note, tone) = hand.look_note(view);
    let note = (&*note.into_owned(), tone);
    let failed = hand.look_problem(view).map(str::to_owned);
    let step = Step {
        job: HandJob::Look,
        title: "Lines",
        start: "Look for Lines",
        name: "Look for lines",
        state: "",
        kind: Kind::Plain,
        can_start: view.can_start,
    };
    next.steps.push(step.show(ui, page, view, note));
    if let Some(why) = &failed {
        rule(ui);
        settings_row(ui, "Last look", Line::State(State::Problem, why), |_| {});
    }
    if let Some(missing) = &view.missing {
        rule(ui);
        settings_row(ui, "More lines", missing.as_str(), |_| {});
    }
    if let Some(below) = &view.below_lines {
        footer(ui, below);
    }
}

/// The line, its text and the answers. They are one block that is lower than the smallest window, and all of
/// it comes into view when one of its controls gets the focus.
fn look_at_line(ui: &mut Ui, page: &mut Page<'_>, next: &mut Next) {
    let top = ui.cursor().min;
    let mut controls = Vec::new();
    head(ui, page);
    let hand = &mut page.settings.hand;
    let mut field = None;
    let line = hand.line();
    let is_loading = hand.is_loading();
    let is_whole = line.is_none_or(|line| !line.strokes.is_empty());
    let seen = &mut page.window.hand;
    seen.shows(ui, line.map(|line| line.id.as_str()), is_whole);
    live_text_unseen(ui, "Line, state", seen.waits(ui, is_loading));
    if let Some(line) = line {
        match is_loading {
            true => no_ink(ui, "Line", LOADING),
            false => ink(ui, "Line", &ink_name(&line.text), &line.strokes, 0.0),
        }
        let is_saving = hand.is_saving();
        let text = TextField::new("Text of the line", &mut hand.draft)
            .width(ui.available_width())
            .locked(is_saving)
            .show(ui);
        page.window.hand.has_field(&text);
        controls.push(text.clone());
        field = Some(text);
    }
    answers(ui, page, field.as_ref(), &mut controls);
    let (note, tone) = page.settings.hand.ask_note();
    match tone {
        Tone::Bad => state_line(ui, State::Problem, &note),
        _ if note.is_empty() => {}
        _ => footer(ui, &note),
    }

    let block = Rect::from_min_max(top, ui.min_rect().max).expand(metrics::SPACE_8);
    if controls
        .iter()
        .any(|control| widgets::scrolls_to(ui.ctx(), control.id))
    {
        ui.scroll_to_rect(block, None);
    }
    if let Some(place) = widgets::focus_place(ui.ctx()) {
        page.window.hand.was_at_line = block.contains(place.center());
    }
    next.line = field.or_else(|| controls.into_iter().next());
}

/// Where the line is from, and its place in the lines.
fn head(ui: &mut Ui, page: &Page<'_>) {
    let p = theme::palette(ui);
    let Some((from, place)) = page.settings.hand.head() else {
        bidi::sentence(ui, ALL_SEEN, metrics::body_medium(), p.ink);
        return;
    };
    ui.horizontal(|ui| {
        let font = metrics::secondary();
        let wide = ui.available_width();
        let place = bidi::one_line(ui, &place, font.clone(), p.muted, wide);
        let free = wide - place.size().x - metrics::SPACE_16;
        let lines = bidi::one_line(ui, &from, font, p.ink, free);
        let width = lines.size().x;
        let label = bidi::label(ui, lines.clone(), &from);
        widgets::whole_text(label, &lines, &from);
        ui.add_space((free - width).max(0.0) + metrics::SPACE_8);
        let text = place.text().to_owned();
        bidi::label(ui, place, &text);
    });
}

fn answers(
    ui: &mut Ui,
    page: &mut Page<'_>,
    field: Option<&Response>,
    controls: &mut Vec<Response>,
) {
    let hand = &mut page.settings.hand;
    let is_saving = hand.is_saving();
    let is_meant = page.window.hand.is_meant(ui);
    let mut asks = Vec::new();
    ui.horizontal(|ui| {
        let mut answer = |ui: &mut Ui, button: Button<'_>, can: bool| {
            let button = button.busy(is_saving);
            let button = ui.add_enabled_ui(can, |ui| button.show(ui)).inner;
            controls.push(button.clone());
            button.clicked() && is_meant
        };
        if answer(ui, Button::new("Undo", Kind::Plain), hand.can_undo()) {
            asks = hand.undo();
        }
        let Some(field) = field else { return };
        let others = [
            Button::new("Skip", Kind::Plain),
            Button::new("Leave Out", Kind::Plain),
            Button::new("Right", Kind::Main).on_return(field),
        ];
        let width: f32 = others.iter().map(|button| button.width(ui)).sum();
        let gaps = metrics::SPACE_8 * (others.len() - 1) as f32;
        ui.add_space((ui.available_width() - width - gaps).max(0.0));
        let [skip, leave_out, right] = others;
        if answer(ui, skip, hand.can_skip()) {
            asks = hand.skip();
        }
        if answer(ui, leave_out, hand.can_leave_out()) {
            asks = hand.leave_out();
        }
        if answer(ui, right, hand.can_say_right()) {
            asks = hand.right();
        }
    });
    page.asks(asks);
}

fn practice(ui: &mut Ui, page: &mut Page<'_>) {
    let hand = &page.settings.hand;
    let (note, tone) = hand.practice_note();
    let is_busy = hand.is_finding();
    let button = settings_row(ui, "Practice sentences", line((&note, tone)), |ui| {
        let button = Button::new("Show Sentences", Kind::Plain).busy(is_busy);
        button.show(ui)
    });
    if button.clicked() {
        page.window.hand.to_sentences = true;
        let asks = page.settings.hand.practise();
        page.asks(asks);
        return;
    }
    let Some(sentences) = page.settings.hand.sentences() else {
        // It can have failed.
        page.window.hand.to_sentences &= is_busy;
        return;
    };
    let lines = sentences.iter().zip(1..);
    let lines: Vec<_> = lines.map(|(text, n)| format!("{n}. {text}")).collect();
    footer(ui, COPY);
    let all = text_box(ui, "Sentences to copy", &lines.join("\n"));
    if !is_busy && std::mem::take(&mut page.window.hand.to_sentences) && button.has_focus() {
        all.request_focus();
    }
}

fn learn(ui: &mut Ui, page: &mut Page<'_>, view: &HandView, next: &mut Next) {
    if view.is_first_time {
        ui.add_space(metrics::SPACE_12);
        banner(ui, State::Waits, WARNING);
    }
    let (note, tone) = page.settings.hand.learn_note(view);
    let note = (&*note.into_owned(), tone);
    let step = Step {
        job: HandJob::Learn,
        title: "Your handwriting",
        start: "Learn My Handwriting",
        name: "Learn your handwriting",
        state: "",
        kind: Kind::Plain,
        can_start: view.can_learn,
    };
    next.steps.push(step.show(ui, page, view, note));
    if view.is_kept {
        rule(ui);
        settings_row(ui, "Model", KEPT, |_| {});
    }
}

fn result(ui: &mut Ui, page: &mut Page<'_>, view: &HandView) {
    let is_hard = match page.settings.hand.sample() {
        Some((written, text)) => {
            let name = sample_name(text);
            ink(ui, "Sample", &name, &written.strokes, metrics::INK_LETTER);
            written.hard_to_read
        }
        // Its paper keeps the place.
        None => {
            ink(ui, "Sample", "", &[], 0.0);
            false
        }
    };
    if is_hard {
        footer(ui, HARD_TO_READ);
    }
    try_line(ui, page);
    if let Some(readable) = &view.readable {
        rule(ui);
        settings_row(ui, "Model in use", readable.as_str(), |_| {});
    }

    let busy = page.settings.hand.busy_with();
    let (exports, swaps) = (
        busy == Some(HandPlace::Export),
        busy == Some(HandPlace::Swap),
    );
    rule(ui);
    let (note, tone) = page.settings.hand.export_note();
    let pressed = settings_row(ui, "Export", line((&note, tone)), |ui| {
        let button = Button::new("Export...", Kind::Plain).busy(exports);
        ui.add_enabled_ui(!swaps, |ui| button.show(ui).clicked())
            .inner
    });
    if pressed {
        let asks = page.settings.hand.export();
        page.asks(asks);
    }

    rule(ui);
    let get = Link::FlatCraft;
    let pressed = settings_row(ui, "Write with a plotter", FLATCRAFT_NOTE, |ui| {
        button(ui, get.title(), Kind::Plain).clicked()
    });
    if pressed {
        page.open_link(get);
    }
    not_opened(ui, page);

    if view.before {
        rule(ui);
        let (note, tone) = page.settings.hand.swap_note();
        let pressed = settings_row(ui, "Model before", line((&note, tone)), |ui| {
            let button = Button::new("Use the One Before", Kind::Plain).busy(swaps);
            ui.add_enabled_ui(swaps || (view.can_swap && !exports), |ui| {
                button.show(ui).clicked()
            })
            .inner
        });
        if pressed {
            let asks = page.settings.hand.swap();
            page.asks(asks);
        }
    }
}

fn try_line(ui: &mut Ui, page: &mut Page<'_>) {
    let hand = &mut page.settings.hand;
    let is_busy = hand.is_writing();
    let mut text = std::mem::take(&mut hand.own_text);
    let (note, tone) = hand.write_note();
    let (field, pressed) = settings_row(ui, "Try a line", line((&note, tone)), |ui| {
        let field = TextField::new("Text to write in your handwriting", &mut text)
            .hint(OWN_TEXT)
            .longest(LONGEST)
            .width(metrics::OWN_LINE_W)
            .show(ui);
        let write = Button::new("Write", Kind::Plain).busy(is_busy);
        let write = write.on_return(&field).show(ui);
        (field, write.clicked())
    });
    let asks: Vec<Ask> = match pressed {
        true => hand.write(&text),
        false => Vec::new(),
    };
    hand.own_text = text;
    page.window.hand.has_field(&field);
    page.asks(asks);
}

fn remove(ui: &mut Ui, page: &mut Page<'_>) {
    ui.add_space(metrics::SPACE_20);
    let hand = &mut page.settings.hand;
    let is_busy = hand.is_deleting();
    let (note, tone) = hand.delete_note();
    let pressed = settings_row(ui, "Delete", line((&note, tone)), |ui| {
        let button = Button::new("Delete...", Kind::Danger).busy(is_busy);
        button.show(ui).clicked()
    });
    if pressed {
        hand.ask_delete();
    }
    if !hand.asks() {
        return;
    }
    let answers = [Answer::safe("Cancel"), Answer::new("Delete", Kind::Danger)];
    match question_in(ui, QUESTION.0, QUESTION.1, &answers) {
        Some(0) => hand.keep(),
        Some(_) => {
            let asks = hand.delete();
            page.asks(asks);
        }
        None => {}
    }
}
