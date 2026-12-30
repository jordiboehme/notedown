//! What runs, asks or went wrong with files: one quiet line at the foot, which opens to all jobs.

use std::collections::BTreeSet;

use egui::accesskit::Role;
use egui::{Align, Align2, Layout, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use egui::{Response, WidgetInfo};
use notedown_app_model::jobs::{
    AskChoice, FOR_ALL, JobAction, JobLine, JobRow, Jobs, Summary, Tone,
};

use super::{Frame, put};
use crate::icons::{self, Icon};
use crate::widgets::{self, Answer, Button, Kind, State};
use crate::{metrics, theme};

#[derive(Debug, Default)]
pub(super) struct JobsUi {
    /// The uploads whose box [`FOR_ALL`] has a tick.
    for_all: BTreeSet<u64>,
    /// How high the question of a drop was in the last frame.
    question: f32,
    /// The drop whose question shows, and whether it took the focus.
    asked: Option<(u64, bool)>,
    ends: Ends,
}

/// Where each line of the open list ends. They are kept, because a drop can have thousands.
#[derive(Debug, Default)]
struct Ends {
    all: Vec<f32>,
    /// The number of the jobs, and whether the bin shows.
    made_for: Option<(u64, bool)>,
}

impl Ends {
    fn fit(&mut self, jobs: &mut Jobs, in_bin: bool) {
        let now = Some((jobs.version(), in_bin));
        if std::mem::replace(&mut self.made_for, now) == now {
            return;
        }
        self.all.clear();
        let mut end = 0.0;
        self.all.extend(jobs.lines().iter().map(|line| {
            end += height(line, in_bin);
            end
        }));
    }

    fn height(&self) -> f32 {
        self.all.last().copied().unwrap_or_default()
    }
}

/// Its question has a line of its own for the answers. In the bin the row of the item has the field for
/// another name.
fn asks(row: &JobRow, in_bin: bool) -> bool {
    row.default.is_some() || (row.asks_name && !in_bin)
}

fn height(line: &JobLine, in_bin: bool) -> f32 {
    match line {
        JobLine::Job(row) if asks(row, in_bin) => {
            metrics::JOB_ROW + metrics::CONTROL + metrics::SPACE_8
        }
        JobLine::Job(_) => metrics::JOB_ROW,
        JobLine::Drop { .. } | JobLine::More(_) => metrics::TABLE_HEAD,
    }
}

/// What a button in the list does, after all of it is drawn.
enum Did {
    Press(u64, JobAction),
    RetryAll(u64),
    CancelAll(u64),
}

impl Frame<'_> {
    /// How high the line or the open list is in a window that is `window` high.
    pub(super) fn jobs_height(&mut self, window: f32) -> f32 {
        if self.work.jobs.line().is_none() {
            let question = self.window.jobs.question;
            // The next drop has another question.
            self.window.jobs = JobsUi {
                question,
                ..JobsUi::default()
            };
            return 0.0;
        }
        if !self.work.jobs.is_open() {
            return metrics::JOB_LINE;
        }
        let in_bin = self.shows_bin();
        let asks = self.drop_asks().is_some();
        let jobs = &mut self.window.jobs;
        jobs.ends.fit(&mut self.work.jobs, in_bin);
        let question = if asks {
            jobs.question.max(metrics::JOB_ROW)
        } else {
            0.0
        };
        let list = jobs.ends.height().min(metrics::JOBS_MAX_H);
        let whole = metrics::TABLE_HEAD + question + list + metrics::SPACE_8;
        // Else a question could take all of a low window.
        whole.min(window * 0.5)
    }

    /// Draws them into the foot of the window.
    pub(super) fn jobs(&mut self, ui: &mut Ui, place: Rect) {
        let Some(line) = self.work.jobs.line().cloned() else {
            return;
        };
        let rule = Stroke::new(metrics::LINE, theme::palette(ui).rule);
        let y = place.top() + metrics::LINE * 0.5;
        ui.painter().hline(place.x_range(), y, rule);
        if self.work.jobs.is_open() {
            self.open_jobs(ui, place);
        } else {
            self.closed_jobs(ui, place, &line);
        }
    }

    fn closed_jobs(&mut self, ui: &mut Ui, place: Rect, line: &Summary) {
        let mut part = self.part(ui, "jobs", place.shrink2(vec2(metrics::SPACE_20, 0.0)));
        part.set_clip_rect(place);
        let opens = self.work.jobs.lines().len() > 1 || line.tone == Tone::Question;
        let mut right = at_right(&mut part);
        let end = right.max_rect();
        if opens {
            right.add_space(metrics::CONTROL + metrics::SPACE_8);
        }
        if !line.more.is_empty() {
            let colour = theme::palette(&right).muted;
            let font = metrics::secondary();
            crate::bidi::sentence(&mut right, &line.more, font, colour);
        }
        let did = buttons(&mut right, line.job, &line.label, &line.actions, None);
        if opens {
            let size = vec2(metrics::CONTROL, metrics::CONTROL);
            let place = Align2::RIGHT_CENTER.align_size_within_rect(size, end);
            let mut last = part.new_child(UiBuilder::new().max_rect(place));
            self.toggle(&mut last, "Show All", Icon::ChevronUp);
        }
        let end = right.min_rect().left();
        words(
            &mut part,
            place.shrink2(vec2(metrics::SPACE_20, 0.0)).with_max_x(end),
            line.tone,
            &line.label,
            &line.text,
            line.progress,
        );
        self.job_did(did);
    }

    fn toggle(&mut self, ui: &mut Ui, text: &str, icon: Icon) {
        let button = Button::new(text, Kind::Quiet).id("toggle").icon(icon);
        if button.show(ui).clicked() {
            self.work.jobs.toggle();
            self.acted = true;
        }
    }

    fn open_jobs(&mut self, ui: &mut Ui, place: Rect) {
        let inner = place.shrink2(vec2(metrics::SPACE_20, 0.0));
        let head = inner.with_max_y(place.top() + metrics::TABLE_HEAD);
        let mut part = self.part(ui, "jobs", head);
        part.set_clip_rect(head.expand(metrics::SPACE_6).intersect(place));
        self.toggle(&mut at_right(&mut part), "Show Less", Icon::ChevronDown);
        let colour = theme::palette(ui).muted;
        let (font, left) = (metrics::small_medium(), Align2::LEFT_CENTER);
        let (at, _) = put(&part, part.painter(), "Jobs", font, colour, head, left);
        let title = part.interact(at, self.root.with("jobs title"), Sense::hover());
        title.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "Jobs"));

        let mut below = place.with_min_y(head.bottom());
        below.min.y = self.drop_question(ui, below);
        self.job_list(ui, below);
    }

    fn drop_asks(&mut self) -> Option<notedown_app_model::jobs::Question> {
        match &self.work.jobs.asking()?.asks {
            notedown_app_model::jobs::Asks::Drop(question) => Some(question.clone()),
            notedown_app_model::jobs::Asks::Job(_) => None,
        }
    }

    /// The question before an upload. Gives where it ends.
    fn drop_question(&mut self, ui: &mut Ui, place: Rect) -> f32 {
        let Some(question) = self.drop_asks() else {
            self.window.jobs.asked = None;
            return place.top();
        };
        // Who types goes on typing.
        let asked = self
            .window
            .jobs
            .asked
            .filter(|(drop, _)| *drop == question.drop);
        let (_, takes_focus) = *self
            .window
            .jobs
            .asked
            .insert(asked.unwrap_or_else(|| (question.drop, !ui.ctx().text_edit_focused())));
        let buttons = question.buttons.iter();
        let answers: Vec<_> = buttons
            .map(|(choice, text)| match choice {
                choice if *choice == question.default => Answer::safe(text),
                _ => Answer::new(text, Kind::Plain),
            })
            .collect();
        let name = format!("drop {}", question.drop);
        let (answer, bottom) =
            self.question(ui, &name, place, &question.text, &answers, takes_focus);
        let height = bottom - place.top();
        if std::mem::replace(&mut self.window.jobs.question, height) != height {
            ui.ctx().request_repaint();
        }
        if let Some(answer) = answer {
            let (choice, _): (AskChoice, _) = question.buttons[answer];
            let asked = self.work.answer_upload(question.drop, choice);
            self.commands.files.extend(asked);
            self.acted = true;
        }
        bottom
    }

    fn job_list(&mut self, ui: &mut Ui, place: Rect) {
        let in_bin = self.shows_bin();
        self.window.jobs.ends.fit(&mut self.work.jobs, in_bin);
        let ends = std::mem::take(&mut self.window.jobs.ends);
        let mut part = self.part(ui, "job list", place);
        theme::fade_nothing(&mut part);
        let mut dids = Vec::new();
        ScrollArea::vertical()
            .id_salt("scroll")
            .auto_shrink(false)
            .max_height(place.height())
            .show_viewport(&mut part, |ui, viewport| {
                let origin = ui.max_rect().min;
                let width = ui.available_width();
                let all = Rect::from_min_size(origin, vec2(width, ends.height()));
                ui.expand_to_include_rect(all);
                let first = ends.all.partition_point(|end| *end < viewport.min.y);
                let mut top = first.checked_sub(1).map_or(0.0, |above| ends.all[above]);
                let lines = self.work.jobs.lines().iter().skip(first);
                let ends = ends.all[first..].iter();
                let in_view: Vec<_> = lines
                    .zip(ends)
                    .map_while(|(line, end)| {
                        let from = std::mem::replace(&mut top, *end);
                        (from <= viewport.max.y).then(|| (from, *end, line.clone()))
                    })
                    .collect();
                for (from, to, line) in in_view {
                    let slot = Rect::from_min_max(
                        pos2(origin.x + metrics::SPACE_20, origin.y + from),
                        pos2(origin.x + width - metrics::SPACE_20, origin.y + to),
                    );
                    dids.extend(self.job_line(ui, slot, &line));
                }
            });
        self.window.jobs.ends = ends;
        for did in dids {
            self.job_did(Some(did));
        }
    }

    fn job_line(&mut self, ui: &mut Ui, slot: Rect, line: &JobLine) -> Option<Did> {
        let row = match line {
            JobLine::Job(row) => row,
            JobLine::More(text) => {
                quiet(ui, slot, text);
                return None;
            }
            JobLine::Drop {
                drop,
                title,
                retry_all,
                cancel_all,
            } => {
                let id = self.root.with(("jobs of drop", drop));
                let mut part = ui.new_child(UiBuilder::new().scope_id(id).max_rect(slot));
                quiet(&mut part, slot, title);
                let mut right = at_right(&mut part);
                let mut did = None;
                let mut one = |on: bool, text: &str, does: Did| {
                    if on && widgets::button(&mut right, text, Kind::Plain).clicked() {
                        did = Some(does);
                    }
                };
                one(*cancel_all, "Cancel all", Did::CancelAll(*drop));
                one(*retry_all, "Retry all", Did::RetryAll(*drop));
                return did;
            }
        };
        let id = self.root.with(("job", row.id));
        let mut part = ui.new_child(UiBuilder::new().scope_id(id).max_rect(slot));
        let first = slot.with_max_y(slot.top() + metrics::JOB_ROW);
        if !asks(row, self.shows_bin()) {
            let mut right = at_right(&mut part);
            let did = buttons(&mut right, Some(row.id), &row.label, &row.actions, None);
            let text = first.with_max_x(right.min_rect().left());
            words(
                &mut part,
                text,
                row.tone,
                &row.label,
                &row.text,
                row.progress,
            );
            return did;
        }
        words(&mut part, first, row.tone, &row.label, &row.text, None);
        let left = slot.left() + WORDS_X;
        let answers = Rect::from_min_size(
            pos2(left, first.bottom()),
            vec2(slot.right() - left, metrics::CONTROL),
        );
        if row.asks_name {
            let key = self.work.bin.asked_by(row.id).map(str::to_owned);
            if let Some(key) = key {
                self.restore_field(&mut part, &key, answers, false);
                return None;
            }
        }
        let mut line = part.new_child(UiBuilder::new().max_rect(answers));
        let mut right = at_right(&mut line);
        let did = buttons(
            &mut right,
            Some(row.id),
            &row.label,
            &row.actions,
            row.default,
        );
        if row.for_all {
            let end = right.min_rect().left() - metrics::SPACE_12;
            let place = answers.with_max_x(end);
            let mut box_place = part.new_child(UiBuilder::new().max_rect(place));
            let ticked = &mut self.window.jobs.for_all;
            let mut on = ticked.contains(&row.id);
            if widgets::tick_box(&mut box_place, &mut on, FOR_ALL).changed() {
                if on {
                    ticked.insert(row.id);
                } else {
                    ticked.remove(&row.id);
                }
            }
        }
        did
    }

    fn job_did(&mut self, did: Option<Did>) {
        let commands = match did {
            None => return,
            Some(Did::Press(job, action)) => {
                let for_all = self.window.jobs.for_all.remove(&job);
                self.work.press(job, action, for_all)
            }
            Some(Did::RetryAll(drop)) => self.work.retry_all(drop),
            Some(Did::CancelAll(drop)) => self.work.cancel_all(drop),
        };
        self.commands.files.extend(commands);
        self.acted = true;
    }

    /// What VoiceOver reads out by itself of the jobs: a question, what went wrong and what is done. How
    /// far something is would never end.
    pub(super) fn jobs_spoken(&mut self) -> String {
        match self.work.jobs.line() {
            Some(line) if line.tone != Tone::Running => {
                let parts = [line.label.as_str(), line.text.as_str()];
                let parts = parts.into_iter().filter(|part| !part.is_empty());
                parts.collect::<Vec<_>>().join(": ")
            }
            _ => String::new(),
        }
    }
}

/// From the left edge of a job to its words. The icon stands before them.
const WORDS_X: f32 = metrics::SPACE_2 + metrics::ICON + metrics::FIELD_PAD;

/// What stands in `ui` from its right edge on, in the middle of its height.
fn at_right(ui: &mut Ui) -> Ui {
    let layout = Layout::right_to_left(Align::Center);
    let mut right = ui.new_child(UiBuilder::new().max_rect(ui.max_rect()).layout(layout));
    right.spacing_mut().item_spacing.x = metrics::SPACE_8;
    right
}

/// The buttons of a job, the first one on the left.
fn buttons(
    ui: &mut Ui,
    job: Option<u64>,
    label: &str,
    actions: &[JobAction],
    default: Option<JobAction>,
) -> Option<Did> {
    let job = job?;
    if actions.is_empty() {
        return None;
    }
    let all = actions.iter().map(|action| {
        let kind = match action {
            JobAction::Replace => Kind::Danger,
            action if Some(*action) == default => Kind::Main,
            _ => Kind::Plain,
        };
        (*action, Button::new(action.text(), kind))
    });
    let all: Vec<_> = all.collect();
    let gaps = (all.len() - 1) as f32 * metrics::SPACE_8;
    let width = all.iter().map(|(_, button)| button.width(ui)).sum::<f32>() + gaps;
    let layout = Layout::left_to_right(Align::Center);
    let size = vec2(width, metrics::CONTROL);
    ui.allocate_ui_with_layout(size, layout, |ui| pressed(ui, job, label, all))
        .inner
}

fn pressed(
    ui: &mut Ui,
    job: u64,
    label: &str,
    buttons: Vec<(JobAction, Button<'_>)>,
) -> Option<Did> {
    let mut did = None;
    for (action, button) in buttons {
        let button = button.show(ui);
        // Several jobs have a button with the same word.
        ui.ctx()
            .accesskit_node_builder(button.id, |node| node.set_description(label));
        if button.clicked() {
            did = Some(Did::Press(job, action));
        }
    }
    did
}

/// A muted line, for the title of a drop and for what has no row.
fn quiet(ui: &mut Ui, place: Rect, text: &str) {
    let colour = theme::palette(ui).muted;
    let (font, left) = (metrics::small_medium(), Align2::LEFT_CENTER);
    let (at, _) = put(ui, ui.painter(), text, font, colour, place, left);
    let response = ui.interact(at, ui.scope_id().with(text), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
}

/// The icon of a job, its name and below it how far it is.
fn words(ui: &mut Ui, place: Rect, tone: Tone, label: &str, text: &str, progress: Option<f32>) {
    let p = theme::palette(ui);
    let middle = place.center().y;
    let x = place.left() + metrics::SPACE_2 + metrics::ICON * 0.5;
    let icon = match tone {
        Tone::Question => Some(Icon::Info),
        Tone::Running => Some(Icon::File),
        Tone::Done => Some(Icon::Check),
        Tone::Failed => None,
    };
    if let Some(icon) = icon {
        icons::paint(ui, icon, pos2(x, middle), metrics::ICON, p.muted);
    } else {
        let mark = Rect::from_center_size(pos2(x, middle), vec2(metrics::DOT, metrics::CONTROL));
        let layout = Layout::left_to_right(Align::Center);
        let mut mark = ui.new_child(UiBuilder::new().max_rect(mark).layout(layout));
        widgets::state_mark(&mut mark, State::Problem);
    }
    let free = place
        .with_min_x(place.left() + WORDS_X)
        .with_max_x(place.right() - metrics::SPACE_12);
    if label.is_empty() {
        one(ui, free, text, metrics::body_medium(), p.ink);
        return;
    }
    let line = vec2(0.0, metrics::JOB_LINE_GAP * 0.5);
    one(
        ui,
        free.translate(-line),
        label,
        metrics::body_strong(),
        p.ink,
    );
    let second = free.translate(line);
    if let Some(share) = progress {
        let layout = Layout::left_to_right(Align::Center);
        let mut bar = ui.new_child(UiBuilder::new().max_rect(second).layout(layout));
        // Behind the percent.
        let text = format!("({text})");
        widgets::progress(&mut bar, label, Some(share), &text);
    } else {
        one(ui, second, text, metrics::secondary(), p.muted);
    }
}

/// One line of text, with all of it in its tooltip when it is cut.
fn one(ui: &Ui, place: Rect, text: &str, font: egui::FontId, colour: egui::Color32) -> Response {
    let painter = ui.painter_at(place);
    let left = Align2::LEFT_CENTER;
    let (at, line) = put(ui, &painter, text, font, colour, place, left);
    let response = ui.interact(at, ui.scope_id().with(("words", text)), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    widgets::whole_text(response, &line, text)
}
