//! The open note beside the list: its head, the line above its pages, and its two sides, which scroll
//! together. Both sides are drawn from the places that [`NoteUi`] keeps, and what the user scrolled in
//! one frame moves the other side in the next one, before anything of it is drawn.

mod diagrams;
mod drawing;
mod head;
mod large_diagram;
mod large_view;
mod layout;
mod page_menu;
mod pages;
mod text;

use egui::accesskit::Role;
use egui::{Align2, Context, EventFilter, Id, Key, Modifiers, Popup, Rect, Sense, Ui, WidgetInfo};
use egui::{ScrollArea, Vec2, vec2};
use notedown_app_model::library::Library;
use notedown_app_model::note::{Note, NoteRead, Target, page_name};
use notedown_app_model::note_scroll::{self, Goes, HALF, MOST, Sheets, TwoSides, Zoom};
use notedown_app_model::page_images::{Sight, Size};
use notedown_app_model::place::Opening;

pub use page_menu::PageDo;

use crate::bidi::{self, Start};
use crate::library::{Column, Divider, Frame, Part, Places, alone, put};
use crate::widgets::{self, Kind};
use crate::{metrics, theme};

/// The names of the two sides in the choice of a narrow window.
const SIDES: [&str; 2] = ["Pages", "Text"];
const DIVIDER: &str = "Divider between pages and text";
/// What an arrow does to the share of the pages, and how VoiceOver says a share.
const SHARE_STEP: f32 = 0.05;
const PERCENT: f32 = 100.0;
const WHOLE: f32 = 1.0;

/// How often in a frame the text is laid out again, because something else came into view by it.
const MOST_LAYOUTS: usize = 20;
/// How many views away the picture of a diagram is kept.
const KEPT: f32 = 3.0;
/// The switch for the text as it was written, and what VoiceOver and the tooltip say.
const MARKDOWN: &str = "Markdown";
const SHOW_MARKDOWN: &str = "Show Markdown";

/// The keys that scroll a side.
const SCROLL_KEYS: [Key; 8] = [
    Key::ArrowUp,
    Key::ArrowDown,
    Key::PageUp,
    Key::PageDown,
    Key::Home,
    Key::End,
    Key::ArrowLeft,
    Key::ArrowRight,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Side {
    #[default]
    Pages,
    Text,
}

/// Whether the text shows, and whether as its Markdown.
#[derive(Clone, Copy, Debug)]
struct Shows {
    text: bool,
    raw: bool,
}

/// Where a side is scrolled to.
#[derive(Clone, Debug, Default)]
struct Scroll {
    at: Vec2,
    /// The size of the side, and of all that is in it.
    view: Vec2,
    content: Vec2,
    sheets: Sheets,
    /// The place was set here, so the scroll area takes it.
    is_set: bool,
    /// To the end, however long the text turns out to be.
    to_end: bool,
}

impl Scroll {
    fn most(&self) -> Vec2 {
        (self.content - self.view).max(Vec2::ZERO)
    }

    fn go_to(&mut self, at: Vec2) {
        self.at = at.clamp(Vec2::ZERO, self.most());
        self.is_set = true;
    }

    fn go_down_to(&mut self, top: f32) {
        self.go_to(vec2(self.at.x, top));
    }

    fn keys(&mut self, keys: &[Key]) {
        for key in keys {
            self.to_end = *key == Key::End;
            self.go_to(self.at + scroll_step(*key, self.view));
        }
    }
}

/// How far one of [`SCROLL_KEYS`] scrolls. The caller stops at the ends.
fn scroll_step(key: Key, view: Vec2) -> Vec2 {
    let page = (view.y - metrics::SPACE_24).max(metrics::SCROLL_STEP);
    match key {
        Key::ArrowUp => vec2(0.0, -metrics::SCROLL_STEP),
        Key::ArrowDown => vec2(0.0, metrics::SCROLL_STEP),
        Key::ArrowLeft => vec2(-metrics::SCROLL_STEP, 0.0),
        Key::ArrowRight => vec2(metrics::SCROLL_STEP, 0.0),
        Key::PageUp => vec2(0.0, -page),
        Key::PageDown => vec2(0.0, page),
        Key::Home => vec2(0.0, f32::NEG_INFINITY),
        _ => vec2(0.0, f32::INFINITY),
    }
}

/// What belongs only to the drawing of the open note. It begins anew with each opening.
#[derive(Default)]
pub(crate) struct NoteUi {
    opening: Option<Opening>,
    textures: pages::Textures,
    zoom: Option<f32>,
    pages: Scroll,
    text: Scroll,
    sides: TwoSides,
    heights: layout::Heights,
    diagrams: diagrams::Diagrams,
    /// What is at the top of the text, and the number of the text.
    anchor: Option<layout::Anchor>,
    revision: u64,
    marking: text::Marking,
    /// The page that the user clicked or that the window went to, until they scroll.
    marked: Option<usize>,
    /// What a narrow window shows, and what the user chose there last.
    shows: Side,
    chosen: Side,
    alone: Option<large_view::Alone>,
    /// The diagram that covers the window.
    large: Option<large_diagram::Large>,
    /// What gets the focus instead of a side when the note gets it next.
    pub(crate) back: Option<Id>,
    menu: Option<page_menu::Open>,
    more: Option<head::More>,
    is_split: bool,
    /// Where the note stands, and its part below the head and the line.
    place: Option<Rect>,
    body: Option<Rect>,
    /// Whether the focus was in them when something had it last.
    has_focus: bool,
    in_body: bool,
}

/// Without what the note says.
impl std::fmt::Debug for NoteUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NoteUi")
            .field("is_split", &self.is_split)
            .finish_non_exhaustive()
    }
}

impl NoteUi {
    /// The next frame begins with the note that is open then.
    pub(crate) fn leave_account(&mut self) {
        self.begin(None, false);
    }

    fn begin(&mut self, opening: Option<Opening>, at_hit: bool) {
        *self = Self {
            opening,
            shows: if at_hit { Side::Text } else { self.chosen },
            chosen: self.chosen,
            has_focus: self.has_focus,
            in_body: self.in_body,
            ..Self::default()
        };
    }

    /// Whether the pages stand beside the text.
    pub(crate) fn is_split(&self) -> bool {
        self.is_split
    }

    /// Whether a diagram is being drawn.
    pub(crate) fn is_drawing(&self) -> bool {
        // Nothing of the text is drawn below the large view.
        let large = self.large.as_ref();
        large.map_or_else(|| self.diagrams.is_drawing(), |large| large.is_drawing())
    }

    pub(crate) fn in_body(&self) -> bool {
        self.in_body
    }

    pub(crate) fn has_focus(&self) -> bool {
        self.has_focus
    }

    /// Remembers whether the focus is in the note. What has the focus can be gone in the next frame.
    pub(crate) fn look_for_focus(&mut self, ctx: &Context) {
        if let Some(at) = widgets::focus_place(ctx) {
            let is_in =
                |place: Option<Rect>| place.is_some_and(|place| place.contains(at.center()));
            self.has_focus = is_in(self.place);
            self.in_body = is_in(self.body);
        }
        (self.place, self.body) = (None, None);
    }

    /// Where the pages stand, when they are drawn.
    fn body_of_pages(&self, share: f32) -> Option<Rect> {
        let body = self.body?;
        let body = body.with_max_y(body.bottom() - metrics::NOTE_FOOT);
        let (left, _) = body.split_left_right_at_fraction(note_scroll::share(share));
        Some(if self.is_split { left } else { body })
    }

    fn zoom(&self) -> f32 {
        self.zoom.unwrap_or(WHOLE)
    }

    /// The page that the foot names, that VoiceOver reads and that Return shows alone.
    fn page(&self) -> usize {
        let (at, view) = (self.pages.at.y, self.pages.view.y);
        let sheets = &self.pages.sheets;
        let in_view = sheets.in_view(at, view);
        let marked = self.marked.filter(|page| {
            let is_in = |pages: &std::ops::RangeInclusive<usize>| pages.contains(page);
            in_view.as_ref().is_some_and(is_in)
        });
        let page = marked.or_else(|| sheets.most_in_view(at, view));
        page.unwrap_or(0).min(sheets.len().saturating_sub(1))
    }

    /// Says how large the two sides are, and keeps in place what the user sees. `anchor` is a place in
    /// the side of the pages that stays where it is.
    fn lay_out(&mut self, ui: &Ui, note: &Note, views: [Vec2; 2], shows: Shows, anchor: Vec2) {
        let [view, text_view] = views;
        let old_wide = page_width(self.pages.view.x, self.pages.content.x);
        let wide =
            (view.x - metrics::PAGE_PAD - metrics::PAGE_PAD).max(metrics::CONTROL) * self.zoom();
        let heights = (0..note.count()).map(|page| wide / note.shape(page));
        let sheets = Sheets::new(metrics::PAGE_PAD, heights, metrics::PAGE_BELOW);
        let content = vec2(
            wide + metrics::PAGE_PAD + metrics::PAGE_PAD,
            sheets.end().ceil(),
        );
        let old = &self.pages;
        let is_other = old.sheets != sheets || old.view != view;
        let y = old.sheets.same_point(old.at.y + anchor.y, &sheets) - anchor.y;
        let x = match old_wide {
            Some(old_wide) => {
                let share = (old.at.x + anchor.x - metrics::PAGE_PAD) / old_wide;
                metrics::PAGE_PAD + share * wide - anchor.x
            }
            None => 0.0,
        };
        self.pages.view = view;
        self.pages.content = content;
        self.pages.sheets = sheets;
        if is_other {
            self.pages.go_to(vec2(x, y));
        }

        let Some(read) = note.text() else {
            return;
        };
        let of = layout::For {
            layout: note.layout(),
            width: text::width(text_view.x),
            pixels: ui.pixels_per_point(),
            raw: shows.raw,
        };
        if std::mem::replace(&mut self.revision, note.revision()) != note.revision() {
            self.marking.forget();
        }
        // The place comes from the frame before when the text of that one is not there any more.
        let mut top = self.anchor;
        let now = ui.input(|input| input.time);
        let drawn = self.diagrams.take(ui.ctx(), now);
        let are_new = self.heights.are_of(ui, of, read, &mut self.diagrams);
        if !are_new {
            top = self.top(read);
        }
        let is_other_view = std::mem::replace(&mut self.text.view, text_view) != text_view;
        self.lay_out_text(read, top);
        if let Some(source) = drawn.filter(|_| !are_new) {
            self.change_diagram(read, &source);
        }
        if shows.text {
            self.measure_view(ui, read);
            let top = self.top(read);
            if self.heights.measure_some(ui, read) {
                self.lay_out_text(read, top);
            }
            if !self.heights.are_known() {
                ui.ctx().request_repaint();
            }
        }
        self.text.to_end = false;
        // The Markdown has none.
        self.draw_diagrams(ui, read, shows.text);
        if is_other_view {
            // A higher view can end behind the text. Else the scroll area moves it, and that looks as if
            // the user had scrolled.
            self.text.go_down_to(self.text.at.y);
        }
        if is_other || is_other_view {
            self.sides.are_at([self.pages.at.y, self.text.at.y]);
        }
    }

    /// A picture came, or it is known that there is none.
    fn change_diagram(&mut self, read: &NoteRead, source: &str) {
        let state = self.diagrams.state(source);
        for place in self.heights.places_of(read, source) {
            let (sheets, view) = (&self.text.sheets, (self.text.at.y, self.text.view.y));
            let stays = self
                .heights
                .change_diagram(sheets, read, place, state, view);
            self.lay_out_text(read, stays);
        }
    }

    /// Has the pictures made for what is in view and beside it.
    fn draw_diagrams(&mut self, ui: &Ui, read: &NoteRead, shows: bool) {
        let mut near = Vec::new();
        let (at, view) = (self.text.at.y, self.text.view.y);
        let sheets = &self.text.sheets;
        let kept = KEPT * view;
        let pages = sheets.in_view((at - kept).max(0.0), view + kept + kept);
        for page in pages.into_iter().flatten().filter(|_| shows) {
            let doc = read.pages()[page].doc(false);
            for (group, top, bottom) in self.heights.diagrams(doc, page) {
                let (top, bottom) = (sheets.top(page) + top, sheets.top(page) + bottom);
                let far = (top - at - view).max(at - bottom);
                let far = match far {
                    ..0.0 => diagrams::Far::InView,
                    _ if far < view => diagrams::Far::Beside,
                    _ if far < kept => diagrams::Far::Near,
                    _ => continue,
                };
                near.extend(doc.diagram(group).map(|source| (source, far)));
            }
        }
        let look = crate::diagram::Look {
            palette: theme::palette(ui),
            width: 0.0,
            pixels: ui.pixels_per_point(),
            limit: ui.input(|input| input.max_texture_side),
            large: None,
        };
        let now = ui.input(|input| input.time);
        self.diagrams.draw(ui.ctx(), &near, look, now);
    }

    /// What is at the top of the text now.
    fn top(&self, read: &NoteRead) -> Option<layout::Anchor> {
        self.heights.anchor(&self.text.sheets, read, self.text.at.y)
    }

    /// Lays out what is in view of the text, and what comes into view by that.
    fn measure_view(&mut self, ui: &Ui, read: &NoteRead) {
        for _ in 0..MOST_LAYOUTS {
            let (at, view) = (self.text.at.y, self.text.view.y);
            let top = self.heights.still(&self.text.sheets, read, at, view);
            let mut is_new = false;
            for page in self.text.sheets.in_view(at, view).into_iter().flatten() {
                let above = at - self.text.sheets.top(page);
                let pieces = self.heights.between(page, above, above + view);
                is_new |= self.heights.measure(ui, read, page, pieces);
            }
            if !is_new {
                return;
            }
            self.lay_out_text(read, top);
        }
    }

    /// Takes the heights as they are now. `top` stays at the top.
    fn lay_out_text(&mut self, read: &NoteRead, top: Option<layout::Anchor>) {
        let sheets = self.heights.sheets();
        let text = &mut self.text;
        let is_other = text.sheets != sheets;
        let at = top.map_or(text.at.y, |top| self.heights.find(&sheets, read, top));
        text.content = vec2(text.view.x, sheets.end().ceil());
        text.sheets = sheets;
        if text.to_end {
            text.go_down_to(text.content.y);
        } else if is_other || at != text.at.y {
            text.go_down_to(at);
        }
        if is_other || text.to_end {
            self.sides.are_at([self.pages.at.y, self.text.at.y]);
        }
    }

    /// Goes to a page, and the text with it.
    fn go_to_page(&mut self, page: usize) {
        let top = self.pages.sheets.top(page) - metrics::SPACE_12;
        self.pages.go_down_to(top);
        let text = self.pages.sheets.same_share(top, &self.text.sheets);
        self.text.go_down_to(text);
        self.sides.are_at([self.pages.at.y, self.text.at.y]);
        self.marked = Some(page);
    }

    /// Goes to a place in the text, and the pages with it. `inside` is where it is in the text of
    /// `page`.
    fn go_to_text(&mut self, page: usize, inside: f32) {
        let top = self.text.sheets.top(page) + inside - metrics::SPACE_12;
        self.text.go_down_to(top);
        // Not from where the text is: a short one is in view as a whole, and does not scroll.
        let pages = self.text.sheets.same_share(top, &self.pages.sheets);
        self.pages.go_down_to(pages);
        self.sides.are_at([self.pages.at.y, self.text.at.y]);
        self.marked = Some(page);
    }

    /// What the text left of the wheel over it scrolls the pages: all of it when the text is in view as
    /// a whole.
    fn scroll_past_text(&mut self, ui: &Ui, place: Rect) {
        let by = ui.input(|input| input.smooth_scroll_delta().y);
        if by != 0.0 && ui.rect_contains_pointer(place) {
            self.pages.go_down_to(self.pages.at.y - by);
        }
    }

    /// The other side follows the one that was scrolled.
    fn follow(&mut self, ctx: &Context, drawn: [f32; 2]) {
        let at = [self.pages.at.y, self.text.at.y];
        if at != drawn {
            self.marked = None;
            ctx.request_repaint();
        }
        let most = [self.pages.most().y, self.text.most().y];
        let sheets = [&self.pages.sheets, &self.text.sheets];
        match self.sides.follow(at, most, sheets) {
            Some(Goes::Pages(to)) => self.pages.go_down_to(to),
            Some(Goes::Text(to)) => self.text.go_down_to(to),
            None => return,
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
impl NoteUi {
    /// As if the user had zoomed in and clicked a page.
    pub(crate) fn show_as_open(&mut self) {
        self.marked = Some(3);
        self.zoom = Some(2.0);
    }

    pub(crate) fn knows_a_note(&self) -> bool {
        self.marked.is_some() || self.zoom.is_some()
    }
}

/// The width of a page in what was laid out before, when there was something.
fn page_width(view: f32, content: f32) -> Option<f32> {
    (view > 0.0).then_some(content - metrics::PAGE_PAD - metrics::PAGE_PAD)
}

impl Frame<'_> {
    /// The page that covers the window.
    pub(crate) fn page_alone(&self) -> Option<usize> {
        self.library.note().and_then(Note::alone)
    }

    /// The side that has the focus as a whole when the note gets it.
    pub(crate) fn side_id(&self) -> Id {
        let note = &self.window.note;
        let is_text = !note.is_split && note.shows == Side::Text;
        if is_text && self.library.note().is_some_and(|note| note.count() > 0) {
            self.text_id()
        } else {
            self.note_id()
        }
    }

    fn text_id(&self) -> Id {
        self.root.with("note text")
    }

    /// Before anything of the note is drawn, also when it is in the large view: what belongs to
    /// another opening goes, and the next picture goes to the graphics card.
    pub(crate) fn start_note(&mut self, ui: &Ui) {
        let open = self.library.place().note();
        let opening = open.map(|note| note.opening);
        if opening != self.window.note.opening {
            let at_hit = open.is_some_and(|note| note.block.is_some());
            self.window.note.begin(opening, at_hit);
        }
        let fresh = self.library.take_picture();
        let images = self.library.note().map(Note::images);
        self.window.note.textures.take(ui.ctx(), fresh, images);
        self.check_large();
    }

    /// The open note in `place`.
    pub(crate) fn note(&mut self, ui: &mut Ui, place: Rect, places: Places) {
        let count = self.library.note().map_or(0, Note::count);
        let is_split = ui.max_rect().width() >= metrics::NOTE_SPLITS;
        let note = &mut self.window.note;
        note.is_split = is_split && count > 0;
        let shows = |side: Side| count > 0 && (is_split || note.shows == side);
        let (shows_pages, shows_text) = (shows(Side::Pages), shows(Side::Text));

        if shows_pages {
            for by in zoom_keys(ui.ctx()) {
                self.zoom_note(by);
            }
        }
        let bar = place.with_max_y(place.top() + metrics::TOP_BAR);
        self.note_bar(ui, bar, places);
        self.under(ui, bar);
        let body = self.note_line(ui, place.with_min_y(bar.bottom()));
        self.window.note.place = Some(place);
        self.window.note.body = Some(body);

        let mut sight = None;
        if count == 0 {
            self.no_pages(ui, body);
        } else {
            let foot = body.with_min_y(body.bottom() - metrics::NOTE_FOOT);
            let sides = body.with_max_y(foot.top());
            sight = self.sides(ui, sides, shows_pages, shows_text);
            self.note_foot(ui, foot);
        }
        // That there are no pages is all that such a note says.
        let is_empty = count == 0
            && self
                .library
                .note()
                .is_some_and(|note| note.text().is_some());
        self.on_screen(ui, sight, shows_text || is_empty);
    }

    /// Says which pages can be seen, and whether something of the note can be read: `text`, or a page
    /// that is drawn.
    fn on_screen(&mut self, ui: &Ui, sight: Option<Sight>, text: bool) {
        let textures = &self.window.note.textures;
        let pages = sight.as_ref().map(|sight| sight.pages.clone());
        let is_there = text || pages.is_some_and(|pages| textures.has_one_of(pages));
        let now = self.around.now_ms;
        let asked = self.library.pages_in_view(sight, now);
        if !asked.is_empty() {
            // The places of these pages say so.
            ui.ctx().request_repaint();
        }
        self.commands.core.extend(asked);
        let seen = self.library.note_on_screen(is_there, now);
        self.commands.core.extend(seen);
    }

    /// The line above the pages: what is not there yet, or not the one of now. Gives what is below it.
    fn note_line(&mut self, ui: &mut Ui, place: Rect) -> Rect {
        let pause = self.around.status.paused();
        let Some(text) = self.library.note().and_then(|note| note.line(pause)) else {
            return place;
        };
        let bar = place.with_max_y(place.top() + metrics::TABLE_ROW);
        let words = bar.shrink2(vec2(metrics::SPACE_20, 0.0));
        let colour = theme::palette(ui).muted;
        let painter = ui.painter_at(bar);
        let (at, line) = put(
            ui,
            &painter,
            &text,
            metrics::secondary(),
            colour,
            words,
            Align2::LEFT_CENTER,
        );
        let id = self.root.with("line of the note");
        let response = ui.interact(at, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.as_str()));
        if line.elided {
            bidi::tooltip(response, &text, Start::Left);
        }
        self.under(ui, bar);
        place.with_min_y(bar.bottom())
    }

    /// What stands in place of the pages.
    fn no_pages(&mut self, ui: &mut Ui, place: Rect) {
        let id = self.note_id();
        let response = ui.interact(place, id, Sense::click());
        if response.clicked() {
            response.request_focus();
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Group, true, "Open note"));
        let note = self.library.note();
        let error = note.and_then(Note::error).map(str::to_owned);
        let text = match &error {
            Some(error) => error.as_str(),
            None if note.is_none_or(Note::is_opening) => "Opening the note...",
            None => "This note has no pages.",
        };
        let bottom = alone(ui, place, text);
        if error.is_some() {
            let below = place.with_min_y((bottom + metrics::SPACE_16).min(place.bottom()));
            let mut part = self.part(ui, "help of the note", below);
            let button = |ui: &mut Ui| widgets::button(ui, "Try Again", Kind::Plain);
            if part.vertical_centered(button).inner.clicked() {
                self.act(Library::read_note_again);
            }
        }
        if response.has_focus() && self.window.by_key {
            widgets::paint_ring(ui, place.shrink(metrics::SPACE_4), metrics::RADIUS);
        }
    }

    /// Draws one side or both. Gives which pages can be seen, and how large.
    fn sides(&mut self, ui: &mut Ui, place: Rect, pages: bool, text: bool) -> Option<Sight> {
        let share = note_scroll::share(self.window.columns.pages);
        let is_split = pages && text;
        let (left, right) = if is_split {
            let (left, right) = place.split_left_right_at_fraction(share);
            (left, right)
        } else {
            (place, place)
        };
        let mut open_alone = false;
        if pages {
            open_alone = self.side_keys(ui, Side::Pages);
        }
        if text {
            self.side_keys(ui, Side::Text);
        }
        let hand = pages.then(|| pinched(ui, left)).flatten();
        let mut anchor = vec2(left.width() * 0.5, 0.0);
        let it = &mut self.window.note;
        if let Some((factor, at)) = hand {
            it.zoom = Some(note_scroll::by_hand(it.zoom(), factor, MOST));
            anchor = at - left.min;
        }
        let views = [left.size(), right.size()];
        if let Some(note) = self.library.note() {
            let shows = Shows {
                text,
                raw: self.window.columns.markdown,
            };
            it.lay_out(ui, note, views, shows, anchor);
        }
        if let Some(target) = self.library.take_target() {
            self.go_to_target(ui, target);
        }
        let it = &mut self.window.note;
        if let Some(alone) = it.alone.take() {
            it.go_to_page(alone.page);
        }
        if open_alone {
            let page = it.page();
            self.library.show_alone(page);
            self.acted = true;
        }

        let drawn = [it.pages.at.y, it.text.at.y];
        let mut sight = None;
        if pages {
            sight = self.pages_side(ui, left);
        } else {
            // It takes its place when it is drawn again.
            self.window.note.pages.is_set = true;
        }
        if text {
            self.text_side(ui, right);
        } else {
            self.window.note.text.is_set = true;
        }
        // After both sides, because it lies over the edges of them.
        if is_split {
            self.window.note.scroll_past_text(ui, right);
            let line = Divider {
                name: DIVIDER,
                least: note_scroll::share(0.0),
                most: note_scroll::share(WHOLE),
                step: SHARE_STEP,
                shown: share,
                one: place.width(),
                spoken: PERCENT,
                usual: Some(HALF),
            };
            self.divide(ui, Column::Pages, left, &line);
        }
        let it = &mut self.window.note;
        it.follow(ui.ctx(), drawn);
        if let Some(read) = self.library.note().and_then(Note::text) {
            it.anchor = it.top(read);
        }
        sight
    }

    /// What a search found, near the top of the text.
    fn go_to_target(&mut self, ui: &Ui, target: Target) {
        let raw = self.window.columns.markdown;
        let Some(note) = self.library.note() else {
            return;
        };
        let Some(read) = note.text() else {
            return;
        };
        let page = target.page;
        let Some(doc) = read.pages().get(page).map(|page| page.doc(raw)) else {
            return;
        };
        // Without its block it is the page.
        let marked = target.block.and_then(|_| text::found_in(note, page, raw));
        let first = marked.and_then(|marked| marked.pieces.first().copied());
        let word = marked.and_then(|marked| marked.words.first());
        let it = &mut self.window.note;
        let width = text::width(it.text.view.x);
        // What is in view then was only guessed so far.
        for _ in 0..MOST_LAYOUTS {
            let mut inside = 0.0;
            if let Some(first) = first {
                let first = it.heights.block(doc, page, first);
                it.heights.measure(ui, read, page, first..first + 1);
                inside = it.heights.place(page, first).0 + it.heights.room(doc, page, first).gap;
                let word = word.and_then(|word| it.show_word(ui, doc, page, word, width));
                // In a long paragraph the word itself can be far below.
                let end = inside + it.text.view.y - metrics::NOTE_FOOT;
                if let Some(word) = word.filter(|word| *word > end) {
                    inside = word;
                }
            }
            let bottom = inside + it.text.view.y;
            let pieces = it.heights.between(page, inside, bottom);
            let is_new = it.heights.measure(ui, read, page, pieces);
            it.lay_out_text(read, None);
            it.go_to_text(page, inside);
            if !is_new {
                break;
            }
        }
        it.measure_view(ui, read);
    }

    /// Scrolls a side with the keys while it has the focus. Gives whether a page is to be shown alone.
    fn side_keys(&mut self, ui: &Ui, side: Side) -> bool {
        let ctx = ui.ctx();
        let id = match side {
            Side::Pages => self.note_id(),
            Side::Text => self.text_id(),
        };
        if !ctx.memory(|memory| memory.has_focus(id)) {
            return false;
        }
        let filter = EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
        let keys = widgets::keys(ctx, &SCROLL_KEYS);
        let it = &mut self.window.note;
        let before = [it.pages.at.y, it.text.at.y];
        match side {
            Side::Pages => it.pages.keys(&keys),
            Side::Text => {
                it.text.keys(&keys);
                it.marking.keys(&keys);
                // A short text is at both of its ends, so it cannot take the pages with it.
                if let Some(end) = keys
                    .last()
                    .filter(|key| [Key::Home, Key::End].contains(key))
                {
                    it.pages.keys(&[*end]);
                }
            }
        }
        if !keys.is_empty() {
            it.follow(ctx, before);
        }
        if side == Side::Text {
            return false;
        }
        if crate::library::menu_key(ctx) {
            self.open_page_menu_by_key();
            return false;
        }
        ctx.input(|input| {
            widgets::key_goes_down(input, Key::Enter) || widgets::key_goes_down(input, Key::Space)
        })
    }

    fn zoom_note(&mut self, by: Zoom) {
        let it = &mut self.window.note;
        it.zoom = Some(note_scroll::zoomed(it.zoom(), by, MOST));
        self.acted = true;
    }

    /// Which page it is, and in a narrow window the choice of what is shown.
    fn note_foot(&mut self, ui: &mut Ui, foot: Rect) {
        let it = &self.window.note;
        let (count, is_split) = (it.pages.sheets.len(), it.is_split);
        let text = page_name(it.page(), count);
        let mut chosen = it.shows as usize;
        let p = theme::palette(ui);
        let y = foot.top() + metrics::LINE * 0.5;
        let line = egui::Stroke::new(metrics::LINE, p.rule);
        ui.painter().hline(foot.x_range(), y, line);
        let inner = foot.shrink2(vec2(metrics::SPACE_20, 0.0));
        let painter = ui.painter_at(foot);
        let left = Align2::LEFT_CENTER;
        let (at, _) = put(ui, &painter, &text, metrics::small(), p.muted, inner, left);
        let id = self.root.with("page of the note");
        let response = ui.interact(at, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.as_str()));
        let mut free = inner;
        if !is_split {
            let size = vec2(widgets::segmented_width(ui, &SIDES), metrics::CONTROL);
            let place = Align2::RIGHT_CENTER.align_size_within_rect(size, inner);
            let mut part = self.part(ui, "sides", place);
            part.set_clip_rect(place.expand(metrics::SPACE_6));
            if widgets::segmented(&mut part, "Side of the note", &mut chosen, &SIDES).changed() {
                let side = if chosen == 0 { Side::Pages } else { Side::Text };
                let it = &mut self.window.note;
                (it.shows, it.chosen) = (side, side);
                self.acted = true;
            }
            free.set_right(place.left() - metrics::SPACE_16);
        }
        if is_split || chosen == Side::Text as usize {
            self.markdown_switch(ui, free);
        }
    }

    /// The switch at the right end of `place` that shows the text as it was written.
    fn markdown_switch(&mut self, ui: &mut Ui, place: Rect) {
        let size = vec2(metrics::SWITCH.x, metrics::CONTROL);
        let at = Align2::RIGHT_CENTER.align_size_within_rect(size, place);
        let mut part = self.part(ui, "markdown", at);
        part.set_clip_rect(at.expand(metrics::SPACE_6));
        let mut is_on = self.window.columns.markdown;
        let switch = widgets::switch(&mut part, &mut is_on, SHOW_MARKDOWN);
        if switch.changed() {
            self.window.columns.markdown = is_on;
            // What is marked is a part of the other text.
            self.window.note.marking.forget();
            self.acted = true;
        }
        switch.on_hover_text(SHOW_MARKDOWN);
        let words = place.with_max_x(at.left() - metrics::SPACE_8);
        let (font, muted) = (metrics::small(), theme::palette(ui).muted);
        let painter = ui.painter_at(words);
        let right = Align2::RIGHT_CENTER;
        put(ui, &painter, MARKDOWN, font, muted, words, right);
    }

    /// Closes the large view. The page that it showed last is the one that the note goes to.
    pub(crate) fn end_alone(&mut self) {
        if self.end_large_diagram() {
            return;
        }
        self.library.end_alone();
        self.acted = true;
        if self.window.wants != Some(Part::Search) {
            self.window.wants = Some(Part::Note);
        }
    }
}

/// Cmd with +, - and 0. They are not for the pages while somebody types.
fn zoom_keys(ctx: &Context) -> Vec<Zoom> {
    if ctx.text_edit_focused() || Popup::is_any_open(ctx) {
        return Vec::new();
    }
    let all = [
        (Key::Plus, Zoom::In),
        (Key::Equals, Zoom::In),
        (Key::Minus, Zoom::Out),
        (Key::Num0, Zoom::Actual),
    ];
    let pressed = |key| ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, key));
    let all = all.into_iter().filter(|(key, _)| pressed(*key));
    all.map(|(_, by)| by).collect()
}

/// Puts what scrolls in `ui` at `at`. egui knows only the size that it had in the frame before, and it
/// would pull a place that is behind that end back like a rubber band.
fn scrolled_to(ui: &mut Ui, area: ScrollArea, at: Vec2) -> ScrollArea {
    ui.spacing_mut().scroll.kinetic.rubber_band = false;
    area.scroll_offset(at)
}

/// How much a pinch, or the wheel with Cmd, zooms in this frame, and where the pointer is.
fn pinched(ui: &Ui, place: Rect) -> Option<(f32, egui::Pos2)> {
    let (factor, at) = ui.input(|input| (input.zoom_delta(), input.pointer.hover_pos()));
    let at = at.filter(|at| place.contains(*at))?;
    (factor != WHOLE && !Popup::is_any_open(ui.ctx())).then_some((factor, at))
}

/// The longest side of a picture that the graphics card takes, and the size in its pixels.
fn sight_of(ui: &Ui, pages: std::ops::RangeInclusive<usize>, size: impl Fn(f32) -> Size) -> Sight {
    let limit = ui.input(|input| input.max_texture_side);
    Sight {
        pages,
        size: size(ui.pixels_per_point()),
        limit: u32::try_from(limit).unwrap_or(u32::MAX),
    }
}
