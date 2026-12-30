//! What runs, asks or went wrong with files: one quiet line at the foot, which opens to all jobs.

use egui::accesskit::Role;
use egui::{Align, Align2, Id, Layout, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use egui::{Response, WidgetInfo};
use notedown_app_model::jobs::{
    AskChoice, Asking, Asks, JobAction, JobLine, JobRow, Jobs, Summary, Tone,
};

use super::question::{Ask, Came, Said, quiet};
use super::{Frame, Part, put};
use crate::icons::{self, Icon};
use crate::widgets::{self, Button, Kind, State};
use crate::{metrics, theme};

#[derive(Debug, Default)]
pub(super) struct JobsUi {
    /// The question that shows in the open list.
    asked: Option<Asked>,
    /// The job of the closed line, and since when.
    line: Option<(Option<u64>, u64)>,
    /// The job whose button was pressed last, and when.
    pressed: Option<(u64, u64)>,
    ends: Ends,
}

/// A question as long as it shows. Nothing of it is there for the next one.
#[derive(Clone, Copy, Debug)]
struct Asked {
    number: u64,
    came: Came,
    /// The box for all files of the drop has a tick.
    for_all: bool,
}

/// Where each line of the open list ends. They are kept, because a drop can have thousands.
#[derive(Debug, Default)]
struct Ends {
    all: Vec<f32>,
    /// The number of the jobs.
    made_for: Option<u64>,
}

impl Ends {
    fn fit(&mut self, jobs: &mut Jobs) {
        let now = Some(jobs.version());
        if std::mem::replace(&mut self.made_for, now) == now {
            return;
        }
        // It stands above the list as the question.
        let asked = match jobs.asking().map(|asking| &asking.asks) {
            Some(Asks::Job(row)) => Some(row.id),
            _ => None,
        };
        self.all.clear();
        let mut end = 0.0;
        self.all.extend(jobs.lines().iter().map(|line| {
            end += match line {
                JobLine::Job(row) if Some(row.id) == asked => 0.0,
                JobLine::Job(_) => metrics::JOB_ROW,
                JobLine::Drop { .. } | JobLine::More(_) => metrics::TABLE_HEAD,
            };
            end
        }));
    }

    fn height(&self) -> f32 {
        self.all.last().copied().unwrap_or_default()
    }
}

/// What a button in the list does, after all of it is drawn.
enum Did {
    Press(u64, JobAction),
    RetryAll(u64),
    CancelAll(u64),
}

/// The answers that a question has.
enum Reply {
    Drop(u64, Vec<AskChoice>, AskChoice),
    Job(u64, Vec<JobAction>),
}

/// The words and the answers of a question.
fn form(asks: &Asks) -> (Reply, Ask<'_>) {
    let ask = |label, text, answers, default, for_all| Ask {
        name: QUESTION,
        number: 0,
        label,
        text,
        answers,
        default,
        for_all,
        came: Came::default(),
    };
    match asks {
        Asks::Drop(question) => {
            let choices: Vec<_> = question.buttons.iter().map(|(choice, _)| *choice).collect();
            let default = choices.iter().position(|it| *it == question.default);
            let texts = question
                .buttons
                .iter()
                .map(|(_, text)| (*text, Kind::Plain));
            let default = default.unwrap_or_default();
            let ask = ask("", &question.text, texts.collect(), default, None);
            (Reply::Drop(question.drop, choices, question.default), ask)
        }
        Asks::Job(row) => {
            let default = row.actions.iter().position(|it| Some(*it) == row.default);
            let texts = row.actions.iter().map(|action| {
                let kind = match action {
                    JobAction::Replace => Kind::Danger,
                    action if Some(*action) == row.default => Kind::Main,
                    _ => Kind::Plain,
                };
                (action.text(), kind)
            });
            let for_all = row.for_all.then_some(false);
            let (texts, default) = (texts.collect(), default.unwrap_or_default());
            let ask = ask(&row.label, &row.text, texts, default, for_all);
            (Reply::Job(row.id, row.actions.clone()), ask)
        }
    }
}

/// The question about a job or a drop, whatever it asks.
const QUESTION: &str = "question";

/// The part of `place` for the jobs. Their right edge is the one of the search field and of the rows.
fn inset(place: Rect) -> Rect {
    let inner = place.with_min_x(place.left() + metrics::SPACE_20);
    inner.with_max_x(place.right() - metrics::SPACE_16)
}

impl Frame<'_> {
    /// How high the line or the open list is in the window `all`.
    pub(super) fn jobs_height(&mut self, ui: &Ui, all: Rect) -> f32 {
        let in_bin = self.shows_bin();
        self.work.shows_bin(in_bin);
        let Some(job) = self.work.jobs.line().map(|line| line.job) else {
            self.window.jobs = JobsUi::default();
            return 0.0;
        };
        let now_ms = self.around.now_ms;
        let is_open = self.work.jobs.is_open();
        let jobs = &mut self.window.jobs;
        if !is_open {
            jobs.asked = None;
            if jobs.line.is_none_or(|(before, _)| before != job) {
                jobs.line = Some((job, now_ms));
            }
            return metrics::JOB_LINE;
        }
        jobs.line = None;
        jobs.ends.fit(&mut self.work.jobs);
        let list = jobs.ends.height().min(metrics::JOBS_MAX_H);
        let places = self.places(all);
        let foot = match (places.list, places.note) {
            (Some(list), Some(note)) => list.union(note),
            (one, other) => one.or(other).unwrap_or(all),
        };
        let question = self.question_height(ui, inset(foot).width());
        let whole = metrics::TABLE_HEAD + question + list + metrics::SPACE_8;
        // Else the jobs could take all of a low window.
        whole.min(all.height() * 0.5)
    }

    /// The key of the item in the bin when a restore asks for its name.
    fn asks_name(&self, asks: &Asks) -> Option<String> {
        let Asks::Job(row) = asks else { return None };
        let key = self.work.bin.asked_by(row.id).filter(|_| row.asks_name);
        key.map(str::to_owned)
    }

    fn question_height(&mut self, ui: &Ui, width: f32) -> f32 {
        let Some(asking) = self.work.jobs.asking().cloned() else {
            self.window.jobs.asked = None;
            return 0.0;
        };
        let asked = self.window.jobs.asked;
        if asked.is_none_or(|asked| asked.number != asking.number) {
            self.window.jobs.asked = Some(Asked {
                number: asking.number,
                came: self.comes(ui.ctx()),
                for_all: false,
            });
        }
        if self.asks_name(&asking.asks).is_some() {
            return metrics::JOB_ROW + metrics::CONTROL + metrics::SPACE_8;
        }
        form(&asking.asks).1.height(ui, width)
    }

    /// Draws them into the foot of the window.
    pub(super) fn jobs(&mut self, ui: &mut Ui, place: Rect) {
        // The bin can show or be gone since the start of this frame.
        let in_bin = self.shows_bin();
        self.work.shows_bin(in_bin);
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

    /// One line. It never answers a question: who opens it reads all of it first.
    fn closed_jobs(&mut self, ui: &mut Ui, place: Rect, line: &Summary) {
        let inner = inset(place);
        let mut part = self.part(ui, "jobs", inner);
        part.set_clip_rect(place);
        let asks = line.tone == Tone::Question;
        let opens = !asks && self.work.jobs.lines().len() > 1;
        // The buttons belong to the job, so nothing of them is there for the next one.
        let id = self.root.with(("line of job", line.job));
        let mut right = at_right(&mut part, inner, id);
        if opens {
            right.add_space(metrics::CONTROL + metrics::SPACE_8);
        }
        if asks && widgets::button(&mut right, "Show", Kind::Plain).clicked() {
            self.toggle_jobs();
        }
        if !line.more.is_empty() {
            let colour = theme::palette(&right).muted;
            let font = metrics::secondary();
            crate::bidi::sentence(&mut right, &line.more, font, colour);
        }
        let since = self.window.jobs.line.map(|(_, since)| since);
        let did = line
            .job
            .and_then(|job| self.buttons(&mut right, job, &line.label, &line.actions, since));
        if opens {
            self.toggle(&mut part, inner, "Show All", Icon::ChevronUp);
        }
        let end = right.min_rect().left();
        words(
            &mut part,
            inner.with_max_x(end),
            line.tone,
            &line.label,
            &line.text,
            line.progress,
        );
        self.job_did(did);
    }

    fn toggle_jobs(&mut self) {
        self.work.jobs.toggle();
        self.acted = true;
    }

    /// The arrow at the right end of `line`. It ends where the buttons end.
    fn toggle(&mut self, ui: &mut Ui, line: Rect, text: &str, icon: Icon) {
        let size = vec2(metrics::CONTROL, metrics::CONTROL);
        // The arrow has room around it in its button.
        let beside = metrics::CONTROL * 0.5 - metrics::SPACE_4;
        let place = Align2::RIGHT_CENTER.align_size_within_rect(size, line);
        let place = place.translate(vec2(beside, 0.0));
        let mut part = ui.new_child(UiBuilder::new().max_rect(place));
        let button = Button::new(text, Kind::Quiet).id("toggle").icon(icon);
        if button.show(&mut part).clicked() {
            self.toggle_jobs();
        }
    }

    fn open_jobs(&mut self, ui: &mut Ui, place: Rect) {
        let head = inset(place).with_max_y(place.top() + metrics::TABLE_HEAD);
        let mut part = self.part(ui, "jobs", head);
        part.set_clip_rect(place);
        self.toggle(&mut part, head, "Show Less", Icon::ChevronDown);
        let colour = theme::palette(ui).muted;
        let (font, left) = (metrics::small_medium(), Align2::LEFT_CENTER);
        let (at, _) = put(&part, part.painter(), "Jobs", font, colour, head, left);
        let title = part.interact(at, self.root.with("jobs title"), Sense::hover());
        title.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "Jobs"));

        let mut below = place.with_min_y(head.bottom());
        if let Some(asking) = self.work.jobs.asking().cloned() {
            if asking.count > 1 {
                let count = format!("Question 1 of {}", asking.count);
                quiet(
                    &part,
                    head.with_min_x(at.right() + metrics::SPACE_16),
                    &count,
                );
            }
            below.min.y = self.question(ui, below, &asking);
        }
        self.job_list(ui, below);
    }

    /// The question that waits for its answer. Gives where it ends.
    fn question(&mut self, ui: &mut Ui, place: Rect, asking: &Asking) -> f32 {
        let Some(asked) = self.window.jobs.asked else {
            return place.top();
        };
        let mut inner = inset(place);
        let height = self.question_height(ui, inner.width());
        inner.max.y = inner.top() + height;
        let mut part = self.part(ui, "question", inner);
        part.set_clip_rect(place.intersect(ui.clip_rect()));
        if let (Some(key), Asks::Job(row)) = (self.asks_name(&asking.asks), &asking.asks) {
            self.name_question(&mut part, inner, &key, row, asked);
        } else {
            let (reply, ask) = form(&asking.asks);
            // The tick goes with its box.
            let for_all = ask.for_all.map(|_| asked.for_all);
            let asked = Asked {
                for_all: for_all == Some(true),
                ..asked
            };
            self.window.jobs.asked = Some(asked);
            let ask = Ask {
                number: asking.number,
                came: asked.came,
                for_all,
                ..ask
            };
            let said = self.ask(&mut part, inner, &ask);
            self.replied(said, reply, asked);
        }
        inner.bottom()
    }

    fn replied(&mut self, said: Option<Said>, reply: Reply, asked: Asked) {
        let commands = match (said, reply) {
            (None, _) => return,
            (Some(Said::Tick(for_all)), _) => {
                self.window.jobs.asked = Some(Asked { for_all, ..asked });
                self.acted = true;
                return;
            }
            (Some(Said::Answer(at)), Reply::Drop(drop, choices, _)) => {
                self.work.answer_upload(drop, choices[at])
            }
            (Some(Said::Escape), Reply::Drop(drop, _, safe)) => self.work.answer_upload(drop, safe),
            (Some(Said::Answer(at)), Reply::Job(job, actions)) => {
                self.window.jobs.pressed = Some((job, self.around.now_ms));
                self.work.press(job, actions[at], asked.for_all)
            }
            // No answer is one that nothing is lost with, so it waits.
            (Some(Said::Escape), Reply::Job(..)) => {
                self.window.wants = Some(Part::List);
                return;
            }
        };
        self.commands.files.extend(commands);
        self.acted = true;
    }

    /// A restore whose place is taken. Its answer is another name.
    fn name_question(&mut self, ui: &mut Ui, place: Rect, key: &str, row: &JobRow, asked: Asked) {
        let first = place.with_max_y(place.top() + metrics::JOB_ROW);
        let answers = Rect::from_min_size(
            pos2(place.left() + WORDS_X, first.bottom()),
            vec2(place.width() - WORDS_X, metrics::CONTROL),
        );
        let id = self.root.with((QUESTION, asked.number));
        let comes_back = self.focus_comes_back(ui.ctx(), QUESTION, place);
        let takes_focus = asked.came.takes_focus;
        widgets::asks_in_page(ui, id, &row.text, takes_focus, |ui, opening| {
            words(ui, first, row.tone, &row.label, &row.text, None);
            self.restore_field(ui, key, answers, Some((asked.came, opening || comes_back)));
        });
    }

    fn job_list(&mut self, ui: &mut Ui, place: Rect) {
        self.window.jobs.ends.fit(&mut self.work.jobs);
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
                // The one without a height stands above the list.
                for (from, to, line) in in_view.iter().filter(|(from, to, _)| from < to) {
                    let slot = Rect::from_min_max(
                        pos2(origin.x, origin.y + from),
                        pos2(origin.x + width, origin.y + to),
                    );
                    dids.extend(self.job_line(ui, inset(slot), line));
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
                let part = ui.new_child(UiBuilder::new().scope_id(id).max_rect(slot));
                let title = quiet(&part, slot, title);
                // Beside the title: below the right end stand the buttons of one job.
                let layout = Layout::left_to_right(Align::Center);
                let rest = slot.with_min_x(title.right() + metrics::SPACE_12);
                let builder = UiBuilder::new().scope_id(id).max_rect(rest).layout(layout);
                let mut rest = ui.new_child(builder);
                rest.spacing_mut().item_spacing.x = metrics::SPACE_4;
                let mut did = None;
                let mut one = |on: bool, text: &str, does: Did| {
                    if on && widgets::button(&mut rest, text, Kind::Quiet).clicked() {
                        did = Some(does);
                    }
                };
                one(*retry_all, "Retry all", Did::RetryAll(*drop));
                one(*cancel_all, "Cancel all", Did::CancelAll(*drop));
                return did;
            }
        };
        let id = self.root.with(("job", row.id));
        let mut part = ui.new_child(UiBuilder::new().max_rect(slot));
        let mut right = at_right(&mut part, slot, id);
        // What asks is answered when it is its turn.
        let actions = match row.tone {
            Tone::Question => &[][..],
            _ => &row.actions,
        };
        let did = self.buttons(&mut right, row.id, &row.label, actions, None);
        let text = slot.with_max_x(right.min_rect().left());
        words(
            &mut right,
            text,
            row.tone,
            &row.label,
            &row.text,
            row.progress,
        );
        did
    }

    /// The buttons of a job, the first one on the left. They are there since `since`.
    fn buttons(
        &self,
        ui: &mut Ui,
        job: u64,
        label: &str,
        actions: &[JobAction],
        since: Option<u64>,
    ) -> Option<Did> {
        if actions.is_empty() {
            return None;
        }
        // The second click of two is not for the job that came to this place after the first one.
        let pressed = self.window.jobs.pressed;
        let other = pressed.filter(|(before, _)| *before != job);
        let since = since.max(other.map(|(_, at)| at));
        let all = actions.iter();
        let all: Vec<_> = all
            .map(|it| (*it, Button::new(it.text(), Kind::Plain)))
            .collect();
        let gaps = (all.len() - 1) as f32 * metrics::SPACE_8;
        let width = all.iter().map(|(_, button)| button.width(ui)).sum::<f32>() + gaps;
        let layout = Layout::left_to_right(Align::Center);
        let size = vec2(width, metrics::CONTROL);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            let mut did = None;
            for (action, button) in all {
                let button = button.show(ui);
                // Several jobs have a button with the same word.
                ui.ctx()
                    .accesskit_node_builder(button.id, |node| node.set_description(label));
                if button.clicked() && since.is_none_or(|at| self.is_meant(ui.ctx(), at)) {
                    did = Some(Did::Press(job, action));
                }
            }
            did
        })
        .inner
    }

    fn job_did(&mut self, did: Option<Did>) {
        let commands = match did {
            None => return,
            Some(Did::Press(job, action)) => {
                self.window.jobs.pressed = Some((job, self.around.now_ms));
                self.work.press(job, action, false)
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
        // The jobs say nothing of a restore that asks in its row.
        let why = self.work.bin.why().filter(|_| self.shows_bin());
        if let Some(why) = why {
            return why.to_owned();
        }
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
pub(super) const WORDS_X: f32 = metrics::SPACE_2 + metrics::ICON + metrics::FIELD_PAD;

/// What stands in `place` from its right edge on, in the middle of its height.
fn at_right(ui: &mut Ui, place: Rect, id: Id) -> Ui {
    let layout = Layout::right_to_left(Align::Center);
    let builder = UiBuilder::new().scope_id(id).max_rect(place).layout(layout);
    let mut right = ui.new_child(builder);
    right.spacing_mut().item_spacing.x = metrics::SPACE_8;
    right
}

/// The icon of a job, its name and below it how far it is.
pub(super) fn words(
    ui: &mut Ui,
    place: Rect,
    tone: Tone,
    label: &str,
    text: &str,
    progress: Option<f32>,
) {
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
