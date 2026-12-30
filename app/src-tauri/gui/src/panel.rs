//! The small window under the menu bar icon.
//!
//! It draws a [`PanelView`] and says what the person asked for. It asks nobody and waits for nothing:
//! whoever owns the window does what the [`Action`] says and makes a new view.

use egui::accesskit::HasPopup;
use egui::{
    CornerRadius, Event, FontId, Frame, Id, InputState, Label, Margin, Pos2, Rangef, Rect,
    Response, RichText, ScrollArea, Stroke, StrokeKind, Ui, UiBuilder, scroll_area,
    scroll_area::ScrollAreaOutput, vec2,
};
use notedown_app_model::SettingsPage;
use notedown_app_model::panel::{
    Action, Button, Entry, Mark, NoteRow, NotesPart, PanelView, Pause, QUIT_QUESTION,
};
use notedown_app_model::text::Handwriting;

use crate::bidi::{self, Start};
use crate::icons::Icon;
use crate::widgets::{
    self, Answer, Kind, NoteLine, State, group_name, icon_button, link, note_rows, question_in,
    rule, state_line, state_mark,
};
use crate::{metrics, theme};

/// The most lines of an error. The tooltip has all of it.
const TEXT_LINES: usize = 4;
/// The same for a line that asks for nothing. An agent can have a long name.
const QUIET_LINES: usize = 2;

/// The small window. It keeps only what belongs to the drawing.
#[derive(Debug, Default)]
pub struct Panel {
    opening: bool,
    /// Nobody pressed a key or clicked since it opened. So long the window says what is in view.
    untouched: bool,
    /// The main button gets the focus as soon as it is there.
    wants_focus: bool,
    /// Where the entry of the main button is in what scrolls, from the last frame.
    helps_at: Option<Rangef>,
    /// Only the notes scrolled in the last frame, not the whole window.
    notes_scroll: bool,
    /// The scroll areas of the last frames.
    scrolls: [Option<Id>; 2],
    /// The height of what stands above the notes, from the last frame.
    above_notes: f32,
    /// The notes in the last frame, from the top of their part.
    rows: Option<Rows>,
    /// What was asked for in a pass that egui draws again.
    asked: Option<Action>,
}

/// How high the small window wants to be, in whole points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Height {
    whole: f32,
    /// The new notes, when there are some.
    rows: Option<Rows>,
}

impl Height {
    /// The height at which nothing has to scroll.
    pub fn whole(self) -> f32 {
        self.whole
    }

    /// The height on a screen that has room for `most`. Never more than that. When some of the notes
    /// have no room, the last one in view is cut at its middle, so that everybody sees that more
    /// follows.
    pub fn within(self, most: f32) -> f32 {
        if self.whole <= most {
            return self.whole;
        }
        let cut = self.rows.and_then(|rows| rows.cut(most - FOOT));
        cut.map_or(most, |cut| (cut + FOOT).floor())
    }
}

/// What stands below everything else and never scrolls: the line and the buttons.
const FOOT: f32 = metrics::LINE + metrics::PANEL_FOOT;
/// From one note to the next.
const NOTE: f32 = metrics::DOUBLE_ROW + metrics::ROW_GAP;

/// Where the new notes stand when nothing is scrolled, from the top of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rows {
    top: f32,
    count: usize,
    /// Where the last thing below them ends.
    end: f32,
}

impl Rows {
    fn middle(self, row: usize) -> f32 {
        self.top + row as f32 * NOTE + metrics::DOUBLE_ROW * 0.5
    }

    /// The middle of the last note that has half of its room above `bottom`. `None` when that is above
    /// the first one, and when nothing is hidden.
    fn cut(self, bottom: f32) -> Option<f32> {
        if self.end <= bottom {
            return None;
        }
        let mut middles = (0..self.count).rev().map(|row| self.middle(row));
        middles.find(|middle| *middle <= bottom)
    }
}

/// What a frame of the small window gives back.
#[derive(Debug)]
#[must_use = "the action"]
pub struct Shown {
    /// What was asked for, each time once.
    ///
    /// egui can draw a frame in two passes, and only the first one sees the key or the click. The
    /// window keeps the action until the pass that shows. So it is right to look at every pass, and
    /// also to look at the last one only.
    ///
    /// That holds as long as nothing after [`Panel::show`] in the same frame calls
    /// `request_discard`: this pass is then drawn again too, and the window cannot know it. Look at
    /// every pass in that case.
    pub action: Option<Action>,
    /// The window takes [`Height::within`] of the room that the screen has.
    pub height: Height,
    /// The left top corner of the menu that [`Action::PauseMenu`] opens, in points of the window.
    pub pause_menu_at: Pos2,
}

impl Panel {
    /// The window opens. In the next frame it stands at the top, and the focus goes to the first
    /// button of a problem, or to Open Library. With the question about Quit it goes to Cancel.
    ///
    /// Call it each time the window opens, also when it opens to ask that question. Without it
    /// Return could answer a question of the last time.
    pub fn opened(&mut self) {
        self.opening = true;
    }

    /// Starts anew after [`opened`](Self::opened). Gives whether the main button gets the focus.
    fn start(&mut self, ui: &Ui, view: &PanelView) -> bool {
        let ctx = ui.ctx();
        let opening = std::mem::take(&mut self.opening);
        if opening {
            widgets::forget_focus(ctx);
            for id in self.scrolls.into_iter().flatten() {
                scroll_area::State::default().store(ctx, id);
            }
            self.untouched = true;
            self.wants_focus = true;
            self.helps_at = None;
        } else if ui.input(touched) {
            self.untouched = false;
        }
        widgets::keep_view(ctx, self.untouched);
        let lost = widgets::focus_is_lost(ctx);
        if view.quit_asked {
            if lost {
                // The question gives the focus to its safe answer when it is new.
                widgets::forget_focus(ctx);
            }
            return false;
        }
        let nothing = ctx.memory(|memory| memory.focused().is_none());
        lost || self.wants_focus && nothing
    }

    /// Draws the window into all of `ui`.
    pub fn show(&mut self, ui: &mut Ui, view: &PanelView) -> Shown {
        let window = ui.max_rect();
        let p = theme::palette(ui);
        ui.painter().rect(
            window,
            CornerRadius::same(metrics::RADIUS_WINDOW),
            p.background,
            Stroke::new(metrics::LINE, p.rule),
            StrokeKind::Inside,
        );
        ui.spacing_mut().item_spacing = vec2(metrics::SPACE_8, 0.0);
        theme::fade_nothing(ui);
        let focus = self.start(ui, view);
        widgets::live_text_unseen(ui, "state of Notedown", &view.live);

        let helps = view
            .entries
            .iter()
            .position(|entry| !entry.buttons.is_empty() && first_thing_to_do(entry));
        let mut draw = Draw {
            action: None,
            // The question has the focus and the main button while it is there.
            main: !view.quit_asked,
            focus,
            focus_given: false,
            helps,
            helps_at: None,
            pause_menu_at: window.left_bottom(),
            rows: None,
            above_id: ui.scope_id().with("above the notes"),
            notes_id: ui.scope_id().with("notes"),
        };

        let room = (window.height() - FOOT).max(0.0);
        let notes_scroll = self.above_notes + least(self.rows) <= room;
        if std::mem::replace(&mut self.notes_scroll, notes_scroll) != notes_scroll {
            widgets::look_again(ui.ctx());
        }
        // What stands above the notes and the notes themselves, both without scrolling.
        let (above, notes) = if notes_scroll {
            let above = draw.above_notes(ui, view);
            let left = room - above;
            let top = self.untouched.then_some(0.0);
            let shown = scroll(ui, "notes", left, top, |ui| draw.notes(ui, view));
            self.scrolls[0] = Some(shown.id);
            (above, shown.content_size.y)
        } else {
            let first = |helps_at| first_offset(helps_at, room);
            let offset = first(self.helps_at);
            let forced = self.untouched.then_some(offset);
            let shown = scroll(ui, "all", room, forced, |ui| {
                let above = draw.above_notes(ui, view);
                draw.notes(ui, view);
                above
            });
            self.scrolls[1] = Some(shown.id);
            if self.untouched && first(draw.helps_at) != offset {
                ui.ctx().request_discard("the main button is elsewhere");
            }
            (shown.inner, shown.content_size.y - shown.inner)
        };
        self.helps_at = draw.helps_at;
        self.above_notes = above;
        self.rows = draw.rows;
        if (above + least(self.rows) <= room) != notes_scroll {
            // egui draws this frame again before anybody sees it.
            ui.ctx()
                .request_discard("another part of the window scrolls");
        }
        // The height is in whole points, so the foot stands at the bottom and not at the content.
        let bottom = Rect::from_min_max(window.left_bottom() - vec2(0.0, FOOT), window.max);
        ui.scope_builder(UiBuilder::new().max_rect(bottom), |ui| draw.foot(ui, view));

        if draw.focus_given {
            self.wants_focus = false;
        }
        if draw.action.is_none() && widgets::escape(ui.ctx()) {
            draw.action = Some(Action::Close);
        }
        let mut action = draw.action.or(self.asked.take());
        if ui.ctx().will_discard() {
            self.asked = action.take();
        }
        Shown {
            action,
            height: Height {
                whole: (above + notes + FOOT).ceil().max(metrics::PANEL_MIN_H),
                rows: self.rows.map(|rows| Rows {
                    top: above + rows.top,
                    end: above + rows.end,
                    ..rows
                }),
            },
            pause_menu_at: draw.pause_menu_at,
        }
    }
}

/// What stays of the new notes while they scroll: one of them and the half of the next one.
fn least(rows: Option<Rows>) -> f32 {
    match rows {
        Some(rows) if rows.count > 1 => rows.middle(1) - metrics::PANEL_ROUNDING,
        _ => metrics::PANEL_NOTES_MIN,
    }
}

/// Whether the first button of `entry` is what most people want to do now.
fn first_thing_to_do(entry: &Entry) -> bool {
    entry.mark == Mark::Problem
        || matches!(
            entry.buttons.first().map(|button| &button.action),
            Some(Action::OpenSettings(Some(SettingsPage::Setup)))
        )
}

/// Draws `add` as a part of the window with its own id, and gives its height.
fn part(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui)) -> f32 {
    let builder = UiBuilder::new().scope_id(id);
    ui.scope_builder(builder, add).response.rect.height()
}

/// Shows `add` in at most `room` points. With `offset` it is scrolled to there.
fn scroll<R>(
    ui: &mut Ui,
    name: &str,
    room: f32,
    offset: Option<f32>,
    add: impl FnOnce(&mut Ui) -> R,
) -> ScrollAreaOutput<R> {
    let mut area = ScrollArea::vertical()
        .id_salt(name)
        .max_height(room)
        .min_scrolled_height(0.0);
    if let Some(offset) = offset {
        area = area.vertical_scroll_offset(offset);
    }
    area.show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    })
}

/// How far the window is scrolled when it opens: not at all, or so far that the whole entry of the
/// main button is in view. Its title is more important than its button.
fn first_offset(helps_at: Option<Rangef>, room: f32) -> f32 {
    helps_at.map_or(0.0, |at| (at.max - room).clamp(0.0, at.min.max(0.0)))
}

/// Whether somebody did something in this frame. A pointer that only moves does not count.
fn touched(input: &InputState) -> bool {
    input.events.iter().any(|event| {
        matches!(
            event,
            Event::Key { .. }
                | Event::PointerButton { .. }
                | Event::MouseWheel { .. }
                | Event::Touch { .. }
                | Event::AccessKitActionRequest(_)
        )
    })
}

fn state_of(mark: Mark) -> State {
    match mark {
        Mark::Fine => State::Fine,
        Mark::Waits => State::Waits,
        Mark::Problem => State::Problem,
        Mark::Off => State::Off,
    }
}

/// One frame: what is still to be done in it, and what was asked for.
struct Draw {
    action: Option<Action>,
    /// The window has a main button. While the question is there it is the one in the question.
    main: bool,
    /// It has to get the focus.
    focus: bool,
    focus_given: bool,
    /// The entry whose first button is the main one.
    helps: Option<usize>,
    /// Where that entry is, from the top of what stands above the notes.
    helps_at: Option<Rangef>,
    pause_menu_at: Pos2,
    /// Where the notes are, from the top of their part.
    rows: Option<Rows>,
    /// The parts keep their ids, and so the focus, when another part of the window scrolls.
    above_id: Id,
    notes_id: Id,
}

impl Draw {
    fn ask(&mut self, response: &Response, action: &Action) {
        if response.clicked() {
            self.action = Some(action.clone());
        }
    }

    /// The main button, once in a window. It has the focus when the window opens.
    fn main_button(&mut self, ui: &mut Ui, button: widgets::Button<'_>) -> Response {
        let response = button.show(ui);
        if std::mem::take(&mut self.focus) {
            self.focus_given = true;
            response.request_focus();
        }
        response
    }

    /// Gives its height, as [`notes`](Self::notes) does.
    fn above_notes(&mut self, ui: &mut Ui, view: &PanelView) -> f32 {
        part(ui, self.above_id, |ui| self.states(ui, view))
    }

    fn states(&mut self, ui: &mut Ui, view: &PanelView) {
        let top = ui.max_rect().top();
        if view.quit_asked {
            self.quit_question(ui);
        }
        let words = Margin {
            left: metrics::PANEL_TEXT_X as i8,
            right: metrics::SPACE_16 as i8,
            top: metrics::SPACE_16 as i8,
            bottom: metrics::SPACE_16 as i8,
        };
        Frame::new().inner_margin(words).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (i, entry) in view.entries.iter().enumerate() {
                if i > 0 {
                    ui.add_space(metrics::SPACE_16);
                }
                let helps = self.helps == Some(i);
                let shown = ui.push_id(entry.id, |ui| self.entry(ui, entry, helps));
                let around = shown.response.rect.expand(metrics::SPACE_8);
                if helps && !view.quit_asked {
                    self.helps_at = Some(Rangef::new(around.top() - top, around.bottom() - top));
                }
                // The words around the button in focus say what it is for.
                if shown.inner && around.height() <= ui.clip_rect().height() {
                    ui.scroll_to_rect(around, None);
                }
            }
            self.quiet_lines(ui, view);
        });
    }

    fn quit_question(&mut self, ui: &mut Ui) {
        const ANSWERS: [Answer<'_>; 2] = [Answer::safe("Cancel"), Answer::new("Quit", Kind::Main)];
        let margin = Margin::same(metrics::SPACE_16 as i8);
        Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = metrics::SPACE_8;
            match question_in(ui, QUIT_QUESTION, "", &ANSWERS) {
                Some(0) => self.action = Some(Action::CancelQuit),
                Some(_) => self.action = Some(Action::Quit),
                None => {}
            }
        });
        rule(ui);
    }

    /// A state: its mark, its words, and the buttons that help. Gives whether the window scrolls to
    /// one of them.
    fn entry(&mut self, ui: &mut Ui, entry: &Entry, helps: bool) -> bool {
        let p = theme::palette(ui);
        let width = ui.available_width();
        let when = entry.when.as_ref().map(|when| {
            let font = metrics::small();
            bidi::one_line(ui, when, font, p.muted, f32::INFINITY)
        });
        let beside = when
            .as_ref()
            .map_or(0.0, |when| when.size().x + metrics::SPACE_12);
        let (font, room) = (metrics::title(), width - beside);
        let title = bidi::some_lines(ui, &entry.title, Start::Left, font, p.ink, room, usize::MAX);
        let first = title.rows.first().map_or(0.0, |row| row.height());
        let title = bidi::label(ui, title, &entry.title);

        // The mark and the time stand beside the first line of the title.
        let line = title.rect.with_max_y(title.rect.top() + first);
        let mark = Rect::from_min_size(
            line.min - vec2(metrics::PANEL_TEXT_X - metrics::SPACE_16, 0.0),
            vec2(metrics::DOT, line.height()),
        );
        let builder = UiBuilder::new()
            .max_rect(mark)
            .layout(egui::Layout::left_to_right(egui::Align::Center));
        state_mark(&mut ui.new_child(builder), state_of(entry.mark));
        if let Some((when, text)) = when.zip(entry.when.as_ref()) {
            let right = Pos2::new(ui.max_rect().right(), line.center().y);
            let at = egui::Align2::RIGHT_CENTER.anchor_size(right, when.size());
            let builder = UiBuilder::new().max_rect(at);
            bidi::label(&mut ui.new_child(builder), when, text);
        }

        if let Some(text) = &entry.text {
            ui.add_space(metrics::SPACE_4);
            some_lines(ui, text, metrics::secondary(), TEXT_LINES);
        }
        let mut scrolls = false;
        if !entry.buttons.is_empty() {
            ui.add_space(metrics::SPACE_12);
            ui.horizontal_wrapped(|ui| {
                for (i, button) in entry.buttons.iter().enumerate() {
                    let id = self.button(ui, button, helps && i == 0);
                    scrolls |= widgets::scrolls_to(ui.ctx(), id);
                }
            });
        }
        if let Some(reason) = &entry.failed {
            ui.add_space(metrics::SPACE_8);
            state_line(ui, State::Problem, reason);
        }
        scrolls
    }

    fn button(&mut self, ui: &mut Ui, button: &Button, helps: bool) -> Id {
        let kind = if helps && self.main {
            Kind::Main
        } else {
            Kind::Plain
        };
        let text = if button.busy {
            button.busy_text
        } else {
            button.text
        };
        let shown = widgets::Button::new(text, kind)
            .id(button.text)
            .busy(button.busy);
        let response = if helps {
            self.main_button(ui, shown)
        } else {
            shown.show(ui)
        };
        self.ask(&response, &button.action);
        response.id
    }

    /// What nobody has to do anything about.
    fn quiet_lines(&mut self, ui: &mut Ui, view: &PanelView) {
        for (i, text) in view.synced.iter().chain(&view.agents).enumerate() {
            let first = i == 0;
            ui.add_space(if first {
                metrics::SPACE_12
            } else {
                metrics::SPACE_4
            });
            some_lines(ui, text, metrics::small(), QUIET_LINES);
        }
        if let Some(more) = &view.more_agents {
            ui.add_space(metrics::SPACE_4);
            let agents = Action::OpenSettings(Some(SettingsPage::Agents));
            self.ask(&link(ui, more), &agents);
        }
        if let Some(update) = &view.update {
            ui.add_space(metrics::SPACE_12);
            ui.horizontal(|ui| {
                // The button first, so that a long version does not push it out.
                let right = egui::Layout::right_to_left(egui::Align::Center);
                ui.with_layout(right, |ui| {
                    let about = Action::OpenSettings(Some(SettingsPage::About));
                    self.ask(&widgets::button(ui, "Show", Kind::Plain), &about);
                    let left = egui::Layout::left_to_right(egui::Align::Center);
                    ui.with_layout(left, |ui| {
                        let text = RichText::new(update).font(metrics::secondary());
                        ui.add(Label::new(text).truncate().selectable(false));
                    });
                });
            });
        }
    }

    fn notes(&mut self, ui: &mut Ui, view: &PanelView) -> f32 {
        let Some(notes) = &view.notes else { return 0.0 };
        part(ui, self.notes_id, |ui| self.new_notes(ui, notes))
    }

    fn new_notes(&mut self, ui: &mut Ui, notes: &NotesPart) {
        let start = ui.cursor().top();
        rule(ui);
        ui.add_space(metrics::SPACE_12);
        let sides = |space: f32| Frame::new().inner_margin(Margin::symmetric(space as i8, 0));
        sides(metrics::SPACE_16).show(ui, |ui| {
            group_name(ui, "New notes");
        });
        ui.add_space(metrics::SPACE_8);
        let top = ui.cursor().top() - start;
        sides(metrics::SPACE_8).show(ui, |ui| self.rows(ui, notes));
        if let Some(more) = &notes.more {
            sides(metrics::SPACE_16).show(ui, |ui| {
                ui.add_space(metrics::SPACE_4);
                self.ask(&link(ui, more), &Action::OpenNewNotes);
            });
        }
        let count = notes.rows.len();
        self.rows = (count > 0).then(|| Rows {
            top,
            count,
            end: ui.cursor().top() - start,
        });
        ui.add_space(metrics::SPACE_16);
    }

    fn rows(&mut self, ui: &mut Ui, notes: &NotesPart) {
        fn line(row: &NoteRow) -> NoteLine<'_> {
            NoteLine {
                key: &row.key,
                title: &row.title,
                folder: &row.folder,
                place: &row.place,
                text: row.text.as_ref().map_or("", Handwriting::as_str),
                when: &row.when,
            }
        }
        let lines: Vec<_> = notes.rows.iter().map(line).collect();
        if let Some(row) = note_rows(ui, &lines) {
            self.action = Some(Action::OpenNote(notes.rows[row].path.clone()));
        }
    }

    fn foot(&mut self, ui: &mut Ui, view: &PanelView) {
        rule(ui);
        let margin = Margin {
            left: metrics::SPACE_16 as i8,
            right: metrics::SPACE_12 as i8,
            top: metrics::SPACE_12 as i8,
            bottom: metrics::SPACE_12 as i8,
        };
        Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.horizontal(|ui| {
                if view.library {
                    let helps = self.main && self.helps.is_none();
                    let kind = if helps { Kind::Main } else { Kind::Plain };
                    let button = widgets::Button::new("Open Library", kind);
                    let response = self.main_button(ui, button);
                    self.ask(&response, &Action::OpenLibrary);
                }
                let gap = metrics::SPACE_6;
                let mut icons = metrics::CONTROL;
                if view.pause != Pause::Hidden {
                    icons += gap + metrics::CONTROL;
                }
                ui.add_space(ui.available_width() - icons);
                ui.spacing_mut().item_spacing.x = gap;
                self.pause(ui, view.pause);
                let settings = icon_button(ui, Icon::Settings, "Settings");
                self.ask(&settings, &Action::OpenSettings(None));
            });
        });
    }

    fn pause(&mut self, ui: &mut Ui, pause: Pause) {
        let why = match pause {
            Pause::Hidden => return,
            Pause::Offered => None,
            Pause::Off(why) => Some(why),
        };
        let icon = |ui: &mut Ui| icon_button(ui, Icon::Pause, "Pause OCR");
        let response = ui.add_enabled_ui(why.is_none(), icon).inner;
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_has_popup(HasPopup::Menu);
            if let Some(why) = why {
                node.set_description(why);
            }
        });
        self.pause_menu_at = response.rect.left_bottom() + vec2(0.0, metrics::SPACE_2);
        self.ask(&response, &Action::PauseMenu);
        if let Some(why) = why {
            response.on_disabled_hover_text(why);
        }
    }
}

/// A text of a few lines at most. When it is longer, the tooltip has all of it.
fn some_lines(ui: &mut Ui, text: &str, font: FontId, most: usize) {
    let colour = theme::palette(ui).muted;
    let width = ui.available_width();
    let lines = bidi::some_lines(ui, text, Start::Left, font, colour, width, most);
    let cut = lines.elided;
    let response = bidi::label(ui, lines, text);
    if cut {
        bidi::tooltip(response, text, Start::Left);
    }
}
