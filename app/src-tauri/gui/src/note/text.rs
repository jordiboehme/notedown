//! The side with the text of the pages: what is drawn of it, and what the pointer and the keys do in it.
//!
//! The text comes from the OCR, so nothing in it is trusted: no picture is loaded, and a link opens
//! only through [`Action::OpenLink`], which takes nothing but an address of the web.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::accesskit::{Action as NodeAction, Role};
use egui::emath::GuiRounding as _;
use egui::text::{CCursor, LayoutJob};
use egui::text_selection::text_cursor_state::{
    byte_index_from_char_index, char_index_from_byte_index,
};
use egui::text_selection::{CCursorRange, visuals::paint_text_selection};
use egui::{
    Align, Align2, CornerRadius, CursorIcon, Event, Id, Key, Modifiers, Popup, Pos2, Rect,
    Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use notedown_app_model::markdown::{Address, Doc, Kind, Level, Mark, Of, Piece, Sign};
use notedown_app_model::note::{Found, Marked, Note, NoteRead};
use notedown_app_model::selection::{Selection, paragraph_at, word_at};

use super::diagrams::{Diagrams, State};
use super::large_diagram::{Ask, Back};
use super::layout::{self, Heights, Look, Shown};
use crate::bidi::{self, Rich, Start};
use crate::icons::{self, Icon};
use crate::library::{Action, Frame};
use crate::theme::Palette;
use crate::widgets::MenuStep;
use crate::{metrics, theme, widgets};

const NAME: &str = "Text of the note";
const FOUND: &str = "Found by the search";
const SHOW_LARGE: &str = "Show Large";
const COPY_SOURCE: &str = "Copy Source";
const COPY: &str = "Copy";
const SELECT_ALL: &str = "Select All";

/// The width of the lines in a side.
pub(super) fn width(side: f32) -> f32 {
    let inner = side - metrics::SPACE_24 - metrics::SPACE_24;
    inner.clamp(metrics::CONTROL, metrics::READING_W)
}

/// Where the lines begin: they stand in the middle of a side that is wider than they need.
fn left(side: f32) -> f32 {
    ((side - width(side)) * 0.5).max(metrics::SPACE_24).round()
}

/// A table or a block of code: its page, and which one of [`Doc::groups`] it is.
pub(super) type PieceOf = (usize, usize);

/// Where what is wider than the text is scrolled to.
#[derive(Clone, Copy, Debug, Default)]
struct Sideways {
    at: f32,
    most: f32,
    /// The place was set here, so the scroll area takes it.
    is_set: bool,
}

/// What the user does in the text.
#[derive(Default)]
pub(super) struct Marking {
    /// What is marked. It can be empty: where the last click was.
    selection: Option<Selection>,
    /// The part of a page where the button of the mouse went down.
    pressed: Option<(usize, Range<usize>)>,
    sideways: HashMap<PieceOf, Sideways>,
    /// The first one in view that the arrows move.
    first_wide: Option<PieceOf>,
    /// Whether the last press closed a menu, and did nothing else.
    closed_menu: bool,
    /// The diagram that the open menu is about.
    menu_of: Option<Ask>,
}

impl Marking {
    /// The text is another one.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    /// The arrows to the left and to the right.
    pub(super) fn keys(&mut self, keys: &[Key]) {
        let wide = self.first_wide.and_then(|key| self.sideways.get_mut(&key));
        let Some(wide) = wide else {
            return;
        };
        for key in keys {
            let by = match key {
                Key::ArrowLeft => -metrics::SCROLL_STEP,
                Key::ArrowRight => metrics::SCROLL_STEP,
                _ => continue,
            };
            wide.at = (wide.at + by).clamp(0.0, wide.most);
            wide.is_set = true;
        }
    }
}

/// A link that can be seen, with the places of its words.
struct LinkAt {
    places: Vec<Rect>,
    address: Address,
}

/// A diagram whose picture can be seen.
struct PictureAt {
    id: Id,
    /// The part that is in view.
    place: Rect,
    source: Arc<str>,
}

/// What one frame draws of the text.
struct Side<'a> {
    id: Id,
    read: &'a NoteRead,
    raw: bool,
    width: f32,
    palette: &'static Palette,
    found: Option<&'a Found>,
    heights: &'a mut Heights,
    diagrams: &'a Diagrams,
    marking: &'a mut Marking,
    shown: Vec<Shown>,
    links: Vec<LinkAt>,
    pictures: Vec<PictureAt>,
    /// The link that the keyboard or VoiceOver pressed.
    opened: Option<Address>,
    /// The diagram that they pressed, and the one whose menu they asked for, with its place.
    large: Option<Ask>,
    menu: Option<(Ask, Pos2)>,
}

/// What can be seen of the text.
struct Seen {
    shown: Vec<Shown>,
    links: Vec<LinkAt>,
    pictures: Vec<PictureAt>,
}

/// Where the sign of a picture stands: in its upper right corner, over it.
fn sign_of(picture: Rect) -> Rect {
    let size = Vec2::splat(metrics::DIAGRAM_SIGN);
    let inner = picture.shrink(metrics::SPACE_4);
    let place = Align2::RIGHT_TOP.align_size_within_rect(size, inner);
    place.translate(vec2(0.0, (inner.top() - place.top()).max(0.0)))
}

/// Says that a diagram gets large.
fn paint_sign(ui: &Ui, clip: Rect, picture: Rect) {
    let (p, place) = (theme::palette(ui), sign_of(picture));
    let painter = ui.painter_at(clip);
    let radius = CornerRadius::same(metrics::RADIUS_INNER);
    let line = Stroke::new(metrics::LINE, p.edge);
    painter.rect(place, radius, p.field, line, StrokeKind::Inside);
    let size = metrics::ICON_SMALL;
    icons::paint_on(&painter, Icon::ZoomIn, place.center(), size, p.ink);
}

impl Side<'_> {
    fn marked(&self, page: usize) -> Option<&Marked> {
        let found = self.found.filter(|found| found.page == page)?;
        Some(found.marked(self.raw))
    }

    /// Draws what of a page is between two places of the screen. `at` is its left top corner.
    fn page(&mut self, ui: &mut Ui, page: usize, at: Pos2, view: Rect) {
        let read = self.read;
        let Some(one) = read.pages().get(page) else {
            return;
        };
        let doc = one.doc(self.raw);
        let name = format!("Page {}", page + 1);
        let (font, muted) = (metrics::small_medium(), self.palette.muted);
        let lines = bidi::one_line(ui, &name, font, muted, self.width);
        self.line(ui, (page, "name"), at, lines, &name);

        let pieces = self
            .heights
            .between(page, view.top() - at.y, view.bottom() - at.y);
        let mut next = pieces.start;
        while next < pieces.end {
            let piece = &doc.pieces()[next];
            let Some(group) = piece.group else {
                self.piece(ui, doc, (page, next), at);
                next += 1;
                continue;
            };
            let end = doc.groups()[group].pieces.end.min(pieces.end);
            if let Some(State::Waits | State::Drawn(_)) = self.heights.diagram(page, group) {
                self.diagram(ui, doc, (page, group), at, view);
                next = end;
                continue;
            }
            self.group(ui, doc, (page, group), next..end, at, view);
            next = end;
        }

        if let Some(line) = one.line() {
            let at = at + vec2(0.0, self.heights.line(page));
            let lines = layout::below(ui, line, self.width, muted);
            self.line(ui, (page, "line"), at, lines, line);
        }
    }

    /// A text of ours around the one of the page.
    fn line(
        &self,
        ui: &Ui,
        key: impl egui::AsIdSalt,
        at: Pos2,
        lines: Arc<egui::Galley>,
        text: &str,
    ) {
        let place = Rect::from_min_size(at, lines.size());
        if ui.is_rect_visible(place) {
            ui.painter().galley(at, lines, self.palette.muted);
            self.say(ui, self.id.with(key), place, Role::Label, text);
        }
    }

    fn say(&self, ui: &Ui, id: Id, place: Rect, role: Role, text: &str) -> Response {
        let response = ui.interact(place, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(role, true, text));
        response
    }

    /// The lines of a table or of code that are in view. When they are too wide they scroll sideways in
    /// their own place.
    fn group(
        &mut self,
        ui: &mut Ui,
        doc: &Doc,
        key: PieceOf,
        pieces: Range<usize>,
        at: Pos2,
        view: Rect,
    ) {
        let page = key.0;
        let first = &doc.pieces()[pieces.start];
        let inset = self.heights.inset(doc, first, self.width);
        let wide = self.heights.wide(ui, doc, page, first).all;
        let (top, _) = self.heights.place(page, pieces.start);
        let (last, height) = self.heights.place(page, pieces.end - 1);
        let gap = self.heights.room(doc, page, pieces.start).gap;
        let group = &doc.groups()[key.1];
        let is_code = matches!(group.of, Of::Code { .. });
        let there = self.width - inset;
        let place = Rect::from_min_max(
            at + vec2(inset, top + gap),
            pos2(at.x + self.width, at.y + last + height),
        );
        if is_code {
            let radius = CornerRadius::same(metrics::RADIUS);
            ui.painter().rect_filled(place, radius, self.palette.side);
        }
        self.beside(ui, doc, first, at, place.with_min_y(at.y + top));
        if self.heights.diagram(page, key.1) == Some(State::Fails)
            && pieces.start == group.pieces.start
        {
            let (font, muted) = (metrics::small_medium(), self.palette.muted);
            let words = layout::NOT_DRAWN;
            let line = bidi::one_line(ui, words, font, muted, there);
            let at = place.min - vec2(0.0, line.size().y + metrics::SPACE_4);
            self.line(ui, (page, ("no diagram", key.1)), at, line, words);
        }
        for number in pieces.clone() {
            self.ground(ui, doc, (page, number), at);
        }
        if !layout::is_too_wide(wide, there) {
            for number in pieces {
                self.cells(ui, doc, (page, number), at + vec2(inset, 0.0), wide);
            }
            return;
        }
        let seen = place.intersect(view);
        // In code it begins where the words begin, inside the round corners.
        let pad = if is_code { metrics::SPACE_12 } else { 0.0 };
        let bar = seen.shrink2(vec2(pad, 0.0));
        self.sideways(ui, key, (seen, bar), wide, |side, ui, left| {
            for number in pieces {
                side.cells(ui, doc, (page, number), pos2(left, at.y), wide);
            }
        });
    }

    /// Scrolls what is wider than its place, which is `seen` of it, with its bar at the lower edge of
    /// `bar`. `draw` begins at a left edge.
    fn sideways(
        &mut self,
        ui: &mut Ui,
        key: PieceOf,
        (seen, bar): (Rect, Rect),
        wide: f32,
        draw: impl FnOnce(&mut Self, &mut Ui, f32),
    ) {
        if !seen.is_positive() {
            return;
        }
        let mut side = self.marking.sideways.get(&key).copied().unwrap_or_default();
        let builder = UiBuilder::new().id_salt(("wide", key)).max_rect(seen);
        let mut inner = ui.new_child(builder);
        inner.shrink_clip_rect(seen);
        // The bar is always there: a cut line alone does not say that there is more.
        inner.spacing_mut().scroll.dormant_handle_opacity = metrics::SIDEWAYS_BAR;
        let mut area = ScrollArea::horizontal()
            .id_salt("sideways")
            .auto_shrink(false)
            .max_width(seen.width())
            .max_height(seen.height())
            .scroll_bar_rect(bar);
        if side.is_set {
            inner.spacing_mut().scroll.kinetic.rubber_band = false;
            area = area.horizontal_scroll_offset(side.at);
        }
        let output = area.show(&mut inner, |ui| {
            let left = ui.max_rect().left();
            let whole = Rect::from_min_size(pos2(left, seen.top()), vec2(wide, seen.height()));
            ui.expand_to_include_rect(whole);
            draw(self, ui, left);
        });
        side = Sideways {
            at: output.state.clamped_offset().x,
            most: (wide - seen.width()).max(0.0),
            is_set: false,
        };
        self.marking.sideways.insert(key, side);
        self.marking.first_wide.get_or_insert(key);
    }

    /// The picture of a diagram, or its empty place until it is there.
    fn diagram(&mut self, ui: &mut Ui, doc: &Doc, key: PieceOf, at: Pos2, view: Rect) {
        let (page, group) = key;
        let Some(source) = doc.diagram(group) else {
            return;
        };
        let pieces = doc.groups()[group].pieces.clone();
        let first = &doc.pieces()[pieces.start];
        let part = first.text.start..first.text.start + source.len();
        let inset = self.heights.inset(doc, first, self.width);
        let (top, height) = self.heights.place(page, pieces.start);
        let gap = self.heights.room(doc, page, pieces.start).gap;
        let place = Rect::from_min_size(
            at + vec2(inset, top + gap),
            vec2(self.width - inset, height - gap),
        );
        let seen = place.intersect(view);
        if !seen.is_positive() {
            return;
        }
        self.beside(ui, doc, first, at, place.with_min_y(at.y + top));

        let is_found = pieces.clone().any(|piece| self.is_marked((page, piece)));
        let picture = self.diagrams.texture(source).is_some();
        let sense = if picture {
            Sense::focusable_noninteractive()
        } else {
            Sense::hover()
        };
        let back = Back::Diagram(self.id, (page, pieces.start));
        let words = self.diagrams.said(source);
        let response = ui.interact(place, back.id(), sense);
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &words));
        if is_found {
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_description(FOUND));
        }

        let selection = self.marking.selection.as_ref();
        let marked = selection.filter(|marked| !marked.is_empty());
        let is_marked = marked.is_some_and(|marked| marked.part(page, &part).is_some());
        let size = match self.heights.diagram(page, group) {
            Some(State::Drawn(size)) => size,
            _ => place.size(),
        };
        let (texture, palette) = (
            self.diagrams.texture(source).map(|it| it.id()),
            self.palette,
        );
        let paint = |ui: &Ui, at: Pos2| {
            let at = at.round_to_pixels(ui.pixels_per_point());
            let picture = Rect::from_min_size(at, size);
            if let Some(texture) = texture {
                egui::Image::from_texture((texture, size)).paint_at(ui, picture);
            }
            if is_marked {
                let radius = CornerRadius::ZERO;
                ui.painter()
                    .rect_filled(picture, radius, palette.over_marked());
            }
        };
        if layout::is_too_wide(size.x, place.width()) {
            self.sideways(ui, key, (seen, seen), size.x, |_, ui, left| {
                paint(ui, pos2(left, place.top()));
            });
        } else {
            paint(ui, place.min);
        }
        let whole = Rect::from_min_size(place.min, size);
        if picture {
            self.is_control(ui, &response, whole.intersect(seen), (source, back));
        }
        if is_found {
            let place = place.with_max_x(place.right().min(place.left() + size.x));
            let frame = place.expand(metrics::SPACE_4);
            let line = Stroke::new(metrics::LINE, self.palette.ink);
            let radius = CornerRadius::ZERO;
            ui.painter()
                .rect_stroke(frame, radius, line, StrokeKind::Outside);
            // Much stronger than the frame, or nobody sees that it is there.
            let bar = frame.with_max_x(frame.left() + metrics::SPACE_4);
            let bar = bar.translate(vec2(-metrics::SPACE_4, 0.0));
            ui.painter().rect_filled(bar, radius, self.palette.ink);
        }
        self.shown.push(Shown {
            page,
            piece: pieces.start,
            part,
            at: place.min,
            seen: seen.with_max_x(seen.right().min(place.left() + size.x)),
            text: None,
        });
    }

    /// A picture for the keyboard and for VoiceOver. The pointer goes through it to the text, so that it
    /// can be marked.
    fn is_control(
        &mut self,
        ui: &Ui,
        response: &Response,
        place: Rect,
        (source, back): (&str, Back),
    ) {
        if !place.is_positive() {
            return;
        }
        let id = response.id;
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_tooltip(SHOW_LARGE);
            node.add_action(NodeAction::Click);
        });
        let source: Arc<str> = source.into();
        let ask = || Ask {
            source: Arc::clone(&source),
            back,
            by_pointer: false,
        };
        let has_focus = response.has_focus();
        if has_focus {
            paint_sign(ui, ui.clip_rect(), place);
            if crate::library::menu_key(ui.ctx()) {
                self.menu = Some((ask(), place.center()));
            }
        }
        let is_pressed = ui.input(|input| {
            input.has_accesskit_action_request(id, NodeAction::Click)
                || has_focus
                    && (widgets::key_goes_down(input, Key::Enter)
                        || widgets::key_goes_down(input, Key::Space))
        });
        if is_pressed {
            self.large = Some(ask());
        }
        widgets::focus_ring(ui, response, place, metrics::RADIUS_INNER);
        self.pictures.push(PictureAt { id, place, source });
    }

    /// A line of code or a row of a table, from `at.x` on.
    fn cells(&mut self, ui: &mut Ui, doc: &Doc, key: PieceOf, at: Pos2, wide: f32) {
        let (page, number) = key;
        let piece = &doc.pieces()[number];
        let (top, height) = self.heights.place(page, number);
        let room = self.heights.room(doc, page, number);
        let from = at + vec2(0.0, top + room.gap);
        let height = height - room.gap - self.heights.bar(doc, page, number);
        let place = Rect::from_min_size(from, vec2(wide, height));
        if !ui.is_rect_visible(place) {
            return;
        }
        self.tell(ui, doc, key, place.intersect(ui.clip_rect()));
        let y = from.y + room.above;
        let Kind::Row { is_head } = piece.kind else {
            let at = pos2(from.x + metrics::SPACE_12, y);
            let end = self.words(ui, doc, key, &piece.text, at, f32::INFINITY, Align::Min);
            let wide = end + metrics::SPACE_12 + metrics::SPACE_12;
            self.heights
                .is_at_least(page, piece.group.unwrap_or_default(), wide);
            return;
        };
        let line = if is_head {
            self.palette.edge
        } else {
            self.palette.rule
        };
        let below = place.bottom() - metrics::LINE * 0.5;
        ui.painter()
            .hline(place.x_range(), below, Stroke::new(metrics::LINE, line));
        let widths = self.heights.wide(ui, doc, page, piece).columns.clone();
        let Some(Of::Table(columns)) = piece.group.map(|group| &doc.groups()[group].of) else {
            return;
        };
        let mut left = from.x;
        // The text of a row leaves out empty cells at its end.
        let end = piece.text.end..piece.text.end;
        let cells = doc.cells(piece).iter().chain(std::iter::repeat(&end));
        for ((cell, width), column) in cells.zip(widths).zip(columns) {
            let at = pos2(left + metrics::CELL_PAD.x, y);
            let column_place = Rect::from_min_size(at, vec2(width, place.height()));
            if ui.is_rect_visible(column_place) {
                self.words(ui, doc, key, cell, at, width, layout::side(column.align));
                // The pointer means the cell and not only its words.
                let pads = metrics::CELL_PAD.x + metrics::CELL_PAD.x;
                let whole =
                    Rect::from_min_size(pos2(left, place.top()), vec2(width + pads, height));
                if let Some(shown) = self.shown.last_mut() {
                    shown.seen = whole.intersect(ui.clip_rect());
                }
            }
            left += width + metrics::CELL_PAD.x + metrics::CELL_PAD.x;
        }
    }

    /// A paragraph, a heading, a rule or a line of the Markdown.
    fn piece(&mut self, ui: &mut Ui, doc: &Doc, key: PieceOf, at: Pos2) {
        let (page, number) = key;
        let piece = &doc.pieces()[number];
        let (top, height) = self.heights.place(page, number);
        let gap = self.heights.room(doc, page, number).gap;
        let inset = self.heights.inset(doc, piece, self.width);
        let from = at + vec2(inset, top + gap);
        let place = Rect::from_min_size(from, vec2(self.width - inset, height - gap));
        self.ground(ui, doc, key, at);
        self.beside(ui, doc, piece, at, place.with_min_y(at.y + top));
        if piece.kind == Kind::Rule {
            let line = Stroke::new(metrics::LINE, self.palette.edge);
            ui.painter().hline(place.x_range(), place.center().y, line);
            return;
        }
        if !piece.text.is_empty() || !doc.marks(piece).is_empty() {
            self.tell(ui, doc, key, place);
        }
        self.words(ui, doc, key, &piece.text, from, place.width(), Align::Min);
    }

    /// What VoiceOver knows of a piece.
    fn tell(&self, ui: &Ui, doc: &Doc, key: PieceOf, place: Rect) {
        let piece = &doc.pieces()[key.1];
        let text = layout::spoken(doc, piece);
        // An empty line of code says nothing.
        if text.is_empty() && doc.marks(piece).is_empty() {
            return;
        }
        let level = match piece.kind {
            Kind::Heading(level) => Some(level),
            _ => None,
        };
        let role = level.map_or(Role::Label, |_| Role::Heading);
        let response = self.say(ui, self.id.with(key), place, role, &text);
        let is_marked = self.is_marked(key);
        if level.is_some() || is_marked {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                if let Some(level) = level {
                    node.set_level(level.into());
                }
                if is_marked {
                    node.set_description(FOUND);
                }
            });
        }
    }

    fn is_marked(&self, (page, piece): PieceOf) -> bool {
        let marked = self.marked(page);
        marked.is_some_and(|marked| marked.pieces.binary_search(&piece).is_ok())
    }

    /// The mark of the search behind a piece: a ground, and a bar on its left.
    fn ground(&self, ui: &Ui, doc: &Doc, key: PieceOf, at: Pos2) {
        if !self.is_marked(key) {
            return;
        }
        let (top, height) = self.heights.place(key.0, key.1);
        let gap = self.heights.room(doc, key.0, key.1).gap;
        let height = height - gap - self.heights.bar(doc, key.0, key.1);
        let size = vec2(self.width, height);
        let place = Rect::from_min_size(at + vec2(0.0, top + gap), size);
        // The lines of a table and of code stand close to each other.
        let is_close = doc.pieces()[key.1].group.is_some() || self.raw;
        let more = if is_close { 0.0 } else { metrics::SPACE_4 };
        let place = place.expand2(vec2(metrics::SPACE_12, more));
        ui.painter()
            .rect_filled(place, CornerRadius::ZERO, self.palette.tint);
        let bar = place.with_max_x(place.left() + metrics::FOCUS_LINE);
        ui.painter()
            .rect_filled(bar, CornerRadius::ZERO, self.palette.ink);
    }

    /// The bars of the quotes and the marks of the lists that a piece stands in. `place` has the gap
    /// above the piece too.
    fn beside(&self, ui: &Ui, doc: &Doc, piece: &Piece, at: Pos2, place: Rect) {
        let levels = doc.levels(piece);
        let left = |level: usize| at.x + self.heights.inset_of(doc, levels, level, self.width);
        let number = doc
            .pieces()
            .partition_point(|one| one.text.start < piece.text.start);
        for (index, _) in levels
            .iter()
            .enumerate()
            .filter(|(_, level)| **level == Level::Quote)
        {
            // Two paragraphs of a quote have one bar.
            let before = number.checked_sub(1).map(|before| &doc.pieces()[before]);
            let goes_on = before
                .is_some_and(|before| doc.levels(before).get(..=index) == Some(&levels[..=index]));
            let top = if goes_on {
                place.top()
            } else {
                place.top() + layout::room(doc, number).gap
            };
            let bar = Rect::from_min_max(
                pos2(left(index), top),
                pos2(left(index) + metrics::FOCUS_LINE, place.bottom()),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::ZERO, self.palette.edge);
        }
        let room = layout::room(doc, number);
        let line = place.top() + room.gap + room.above + layout::line_height(piece.kind) * 0.5;
        for mark in doc.marks(piece) {
            let right = left(mark.level + 1) - metrics::SPACE_8;
            self.mark(ui, mark, pos2(right, line));
        }
    }

    /// The mark of an item, whose right edge is at `at`.
    fn mark(&self, ui: &Ui, mark: &Mark, at: Pos2) {
        let ink = self.palette.ink;
        match mark.sign {
            Sign::Dot => {
                let middle = at - vec2(metrics::LIST_DOT, 0.0);
                ui.painter()
                    .circle_filled(middle, metrics::LIST_DOT * 0.5, ink);
            }
            Sign::Number(number) => {
                // On the line of the words beside it.
                let look = layout::plain(Kind::Paragraph, ink);
                let mut job = LayoutJob::simple_format(format!("{number}."), look);
                job.halign = Align::Max;
                let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
                let top = at - vec2(0.0, text.size().y * 0.5);
                ui.painter().galley(top, text, ink);
            }
            Sign::Box(is_ticked) => {
                let size = Vec2::splat(metrics::TICK);
                let place = Align2::RIGHT_CENTER.anchor_size(at, size);
                let ground = if is_ticked { ink } else { self.palette.field };
                let edge = if is_ticked { ink } else { self.palette.muted };
                ui.painter().rect(
                    place,
                    CornerRadius::same(metrics::RADIUS_INNER),
                    ground,
                    Stroke::new(metrics::LINE, edge),
                    egui::StrokeKind::Inside,
                );
                if is_ticked {
                    let at = place.center();
                    let size = metrics::ICON_SMALL;
                    icons::paint(ui, Icon::Check, at, size, self.palette.background);
                }
            }
        }
    }

    /// Draws a part of the text in lines of `width`. Gives how wide it is.
    #[expect(clippy::too_many_arguments, reason = "a part of a text and its place")]
    fn words(
        &mut self,
        ui: &Ui,
        doc: &Doc,
        (page, piece): PieceOf,
        part: &Range<usize>,
        at: Pos2,
        width: f32,
        align: Align,
    ) -> f32 {
        let found: &[_] = if self.is_marked((page, piece)) {
            self.marked(page).map_or(&[], |marked| &marked.words)
        } else {
            &[]
        };
        let look = Look {
            doc,
            palette: self.palette,
            found,
        };
        let mut job = look.job(doc.pieces()[piece].kind, part, width);
        job.halign = align;
        let text = self.heights.texts.lay_out(ui, job);
        let at = at
            + match align {
                Align::Min => Vec2::ZERO,
                Align::Center => vec2(width * 0.5, 0.0),
                Align::Max => vec2(width, 0.0),
            };
        let mut lines = text.lines.clone();
        let selection = self.marking.selection.as_ref();
        let marked = selection.filter(|marked| !marked.is_empty());
        if let Some(marked) = marked.and_then(|marked| marked.part(page, part)) {
            let all = CCursorRange::two(CCursor::default(), lines.end());
            let range = if text.is_turned() {
                all
            } else {
                let cursor = |at: usize| {
                    let at = egui::text::ByteIndex(at - part.start);
                    CCursor::new(char_index_from_byte_index(&lines.job.text, at))
                };
                CCursorRange::two(cursor(marked.start), cursor(marked.end))
            };
            paint_text_selection(&mut lines, ui.visuals(), &range, None);
        }
        ui.painter().galley(at, lines, self.palette.ink);
        let place = text.lines.rect.translate(at.to_vec2());
        let shown = Shown {
            page,
            piece,
            part: part.clone(),
            at,
            seen: place.intersect(ui.clip_rect()),
            text: Some(text),
        };
        self.links_of(ui, doc, &shown);
        self.shown.push(shown);
        place.width()
    }

    /// The links of a text that can be seen.
    fn links_of(&mut self, ui: &Ui, doc: &Doc, shown: &Shown) {
        if !shown.seen.is_positive() {
            return;
        }
        // A link with a strong word in it is still one.
        let mut links: Vec<(Range<usize>, usize)> = Vec::new();
        for (range, style) in doc.styles(&shown.part) {
            let Some(link) = style.link else {
                continue;
            };
            match links.last_mut() {
                Some((before, one)) if *one == link && before.end == range.start => {
                    before.end = range.end;
                }
                _ => links.push((range, link)),
            }
        }
        if links.is_empty() {
            return;
        }
        let clip = ui.clip_rect();
        let ranges: Vec<_> = links.iter().map(|(range, _)| range.clone()).collect();
        let places = places_of(shown, &ranges, clip);
        for ((range, link), places) in links.into_iter().zip(places) {
            if let Some(address) = doc.link(link) {
                self.link(ui, doc, shown.page, range, address, (places, clip));
            }
        }
    }

    /// A link for the keyboard and for VoiceOver. The pointer goes through it to the text, so that its
    /// words can be marked.
    fn link(
        &mut self,
        ui: &Ui,
        doc: &Doc,
        page: usize,
        range: Range<usize>,
        address: &Address,
        (places, clip): (Vec<Rect>, Rect),
    ) {
        let places = places.into_iter().map(|place| place.intersect(clip));
        let places: Vec<_> = places.filter(Rect::is_positive).collect();
        let Some(place) = places.iter().copied().reduce(Rect::union) else {
            return;
        };
        let id = self.id.with(("link", page, range.start));
        let response = ui.interact(place, id, Sense::focusable_noninteractive());
        let words = &doc.text()[range];
        response.widget_info(|| WidgetInfo::labeled(Role::Link, true, words));
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_description(address.as_str());
            node.add_action(NodeAction::Click);
        });
        let has_focus = response.has_focus();
        let is_pressed = ui.input(|input| {
            input.has_accesskit_action_request(id, NodeAction::Click)
                || has_focus
                    && (widgets::key_goes_down(input, Key::Enter)
                        || widgets::key_goes_down(input, Key::Space))
        });
        if is_pressed {
            self.opened = Some(address.clone());
        }
        widgets::focus_ring(ui, &response, place, metrics::RADIUS_INNER);
        self.links.push(LinkAt {
            places,
            address: address.clone(),
        });
    }
}

/// The places on the screen of parts of the text, for each one a place in each line. The parts are in
/// the order of the text, and only lines in `clip` count. The letters are walked once for all of them:
/// a page can be nothing but links.
fn places_of(shown: &Shown, parts: &[Range<usize>], clip: Rect) -> Vec<Vec<Rect>> {
    let mut places: Vec<Vec<Rect>> = vec![Vec::new(); parts.len()];
    // The line of the last place of each part.
    let mut rows = vec![usize::MAX; parts.len()];
    let Some(text) = &shown.text else {
        return places;
    };
    let lines = &text.lines;
    let mut letters = lines.job.text.char_indices();
    for (number, row) in lines.rows.iter().enumerate() {
        let y = shown.at.y + row.pos.y;
        if y > clip.bottom() {
            break;
        }
        if y + row.size.y < clip.top() {
            let count = row.glyphs.len() + usize::from(row.ends_with_newline);
            if count > 0 {
                letters.nth(count - 1);
            }
            continue;
        }
        for glyph in &row.glyphs {
            let Some((at, _)) = letters.next() else {
                break;
            };
            let at = shown.part.start + text.place(at);
            let part = parts.partition_point(|part| part.end <= at);
            if parts.get(part).is_none_or(|part| part.start > at) {
                continue;
            }
            let left = shown.at.x + row.pos.x + glyph.pos.x;
            let size = vec2(glyph.advance_width, row.size.y);
            let one = Rect::from_min_size(pos2(left, y), size);
            match places[part].last_mut() {
                Some(place) if rows[part] == number => *place = place.union(one),
                _ => places[part].push(one),
            }
            rows[part] = number;
        }
        if row.ends_with_newline {
            letters.next();
        }
    }
    places
}

/// The part of a page that a place on the screen means: a place between two letters, or all of a text
/// from right to left.
fn part_at(shown: &[Shown], at: Pos2) -> Option<&Shown> {
    let far = |place: Rect| {
        let y = (place.top() - at.y).max(at.y - place.bottom()).max(0.0);
        let x = (place.left() - at.x).max(at.x - place.right()).max(0.0);
        (y, x)
    };
    let there = shown.iter().filter(|shown| shown.seen.height() > 0.0);
    there.min_by(|a, b| {
        let (a, b) = (far(a.seen), far(b.seen));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    })
}

impl Shown {
    /// Whether it is only marked as a whole.
    fn is_one(&self) -> bool {
        self.text.as_ref().is_none_or(Rich::is_turned)
    }

    fn part_at(&self, at: Pos2) -> Range<usize> {
        let text = self.text.as_ref().filter(|text| !text.is_turned());
        let Some(text) = text else {
            return self.part.clone();
        };
        let lines = &text.lines;
        let cursor = lines.cursor_from_pos(at - self.at);
        let at = byte_index_from_char_index(&lines.job.text, cursor.index).0;
        let at = self.part.start + at;
        at..at
    }
}

impl Frame<'_> {
    pub(super) fn text_side(&mut self, ui: &mut Ui, place: Rect) {
        let id = self.text_id();
        let response = ui.interact(place, id, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::ScrollView, true, NAME));
        let raw = self.window.columns.markdown;
        let it = &mut self.window.note;
        let Some(note) = self.library.note() else {
            return;
        };
        let Some(read) = note.text().cloned() else {
            return;
        };
        let builder = UiBuilder::new()
            .scope_id(id.with("text"))
            .accessibility_parent(id)
            .max_rect(place);
        let mut inner = ui.new_child(builder);
        inner.shrink_clip_rect(place);
        theme::fade_nothing(&mut inner);
        let mut area = ScrollArea::vertical()
            .id_salt("scroll")
            .auto_shrink(false)
            .max_height(place.height());
        if std::mem::take(&mut it.text.is_set) {
            area = super::scrolled_to(&mut inner, area, it.text.at);
        }
        let (sheets, content) = (&it.text.sheets, it.text.content);
        it.marking.first_wide = None;
        let mut side = Side {
            id,
            read: &read,
            raw,
            width: width(place.width()),
            palette: theme::palette(ui),
            found: note.found(),
            heights: &mut it.heights,
            diagrams: &it.diagrams,
            marking: &mut it.marking,
            shown: Vec::new(),
            links: Vec::new(),
            pictures: Vec::new(),
            opened: None,
            large: None,
            menu: None,
        };
        let output = area.show_viewport(&mut inner, |ui, viewport| {
            let whole = Rect::from_min_size(ui.max_rect().min, vec2(place.width(), content.y));
            ui.expand_to_include_rect(whole);
            let seen = sheets.in_view(viewport.top(), viewport.height());
            for page in seen.into_iter().flatten() {
                let top = whole.top() + sheets.top(page);
                side.page(
                    ui,
                    page,
                    pos2(whole.left() + left(place.width()), top),
                    place,
                );
            }
        });
        let (opened, mut large, menu) = (side.opened, side.large, side.menu);
        let seen = Seen {
            shown: side.shown,
            links: side.links,
            pictures: side.pictures,
        };
        it.text.at.y = output.state.clamped_offset().y;
        if let Some(address) = opened {
            self.open_link(address);
        }
        large = large.or(self.point_at_text(ui, &response, &read, &seen));
        large = large.or(self.text_keys(ui, &response, &read, menu));
        if let Some(large) = large {
            self.show_large(ui.ctx(), large);
        }
        if response.has_focus() && self.window.by_key {
            widgets::paint_ring(ui, place.shrink(metrics::SPACE_4), metrics::RADIUS);
        }
    }

    fn open_link(&mut self, address: Address) {
        self.commands.app.push(Action::OpenLink(address));
    }

    /// What the pointer does in the text. Gives the diagram that was clicked.
    fn point_at_text(
        &mut self,
        ui: &Ui,
        response: &Response,
        read: &NoteRead,
        seen: &Seen,
    ) -> Option<Ask> {
        let ctx = ui.ctx();
        let shown = &seen.shown[..];
        let raw = self.window.columns.markdown;
        let doc = |shown: &Shown| read.pages()[shown.page].doc(raw);
        let (pointer, modifiers) = ui.input(|input| (input.pointer.clone(), input.modifiers));
        let at = pointer.latest_pos().unwrap_or_default();
        let picture = seen.pictures.iter().find(|one| one.place.contains(at));
        let ask = picture.map(|one| Ask {
            source: Arc::clone(&one.source),
            back: Back::Text(response.id),
            by_pointer: true,
        });
        let marking = &mut self.window.note.marking;
        if pointer.any_pressed() {
            marking.closed_menu = Popup::is_any_open(ctx);
        }
        if widgets::right_clicked(response) {
            marking.menu_of.clone_from(&ask);
        }

        // With Ctrl it is a right click.
        let is_press = pointer.primary_pressed() && !modifiers.ctrl;
        if is_press && response.is_pointer_button_down_on() {
            if let Some(there) = part_at(shown, at) {
                let part = there.part_at(at);
                let selection = marking.selection.take();
                marking.pressed = Some((there.page, part.clone()));
                marking.selection = Some(match selection.filter(|_| modifiers.shift) {
                    Some(mut selection) => {
                        selection.extend(there.page, part);
                        marking.pressed = None;
                        selection
                    }
                    // A click alone does not mark a text from right to left.
                    None => Selection::new(there.page, part.start..part.start),
                });
            }
            self.library.forget_found();
            response.request_focus();
            ctx.request_repaint();
        } else if pointer.any_pressed() && !response.rect.contains(at) && !Popup::is_any_open(ctx) {
            marking.selection = None;
        }

        if response.dragged_by(egui::PointerButton::Primary) && !pointer.primary_pressed() {
            if let Some((page, part)) = marking.pressed.take() {
                marking.selection = Some(Selection::new(page, part));
            }
            let there = part_at(shown, at);
            if let Some((selection, there)) = marking.selection.as_mut().zip(there) {
                selection.extend(there.page, there.part_at(at));
            }
            self.pull(ui, response.rect, at);
        }

        let marking = &mut self.window.note.marking;
        let place = response
            .rect
            .contains(at)
            .then(|| part_at(shown, at))
            .flatten();
        // A click in a diagram shows it, and only a drag marks it.
        if let Some(there) = place.filter(|there| there.text.is_some()) {
            let doc = doc(there);
            let mark = |part| Some(Selection::new(there.page, part));
            if response.triple_clicked() {
                marking.selection = mark(paragraph_at(doc, there.piece));
            } else if response.double_clicked() {
                let one = there.part_at(at);
                // An empty cell is no word of its neighbour.
                let part = if there.is_one() || there.part.is_empty() {
                    one
                } else {
                    word_at(doc, &doc.pieces()[there.piece], one.start)
                };
                marking.selection = mark(part);
            }
        }

        let is_over = |link: &&LinkAt| link.places.iter().any(|place| place.contains(at));
        let link = seen
            .links
            .iter()
            .find(is_over)
            .filter(|_| response.contains_pointer());
        let is_click = response.clicked()
            && !response.double_clicked()
            && !response.triple_clicked()
            && !modifiers.shift
            && !modifiers.ctrl;
        if let Some(link) = link {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
            bidi::tooltip(response.clone(), &link.address.short(), Start::Left);
            if is_click {
                self.open_link(link.address.clone());
            }
        } else if let Some(one) = picture.filter(|_| response.contains_pointer()) {
            if !response.dragged() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
                paint_sign(ui, response.rect, one.place);
                let sign = sign_of(one.place).intersect(response.rect);
                let sign = ui.interact(sign, one.id.with("sign"), Sense::hover());
                sign.on_hover_text(SHOW_LARGE);
            }
            if is_click && !self.window.note.marking.closed_menu {
                return ask;
            }
        } else if response.hovered()
            && let mut words = shown.iter().filter(|shown| shown.text.is_some())
            && words.any(|shown| shown.seen.contains(at))
        {
            ctx.set_cursor_icon(CursorIcon::Text);
        }
        None
    }

    /// The text scrolls while the pointer pulls above or below it, faster when it is farther away.
    fn pull(&mut self, ui: &Ui, place: Rect, at: Pos2) {
        let far = (at.y - place.bottom()).max(0.0) - (place.top() - at.y).max(0.0);
        if far == 0.0 {
            return;
        }
        let seconds = ui.input(|input| input.stable_dt);
        let text = &mut self.window.note.text;
        let before = text.at.y;
        text.go_down_to(before + far * seconds * metrics::PULL);
        // At the end there is nothing more to draw.
        if text.at.y != before {
            ui.ctx().request_repaint();
        }
    }

    /// Cmd+A, Cmd+C and the menu of the text. `by_key` is the diagram whose menu was asked for with a key.
    /// Gives the one that is to be shown large.
    fn text_keys(
        &mut self,
        ui: &Ui,
        response: &Response,
        read: &NoteRead,
        by_key: Option<(Ask, Pos2)>,
    ) -> Option<Ask> {
        let ctx = ui.ctx();
        let raw = self.window.columns.markdown;
        let marking = &mut self.window.note.marking;
        let has_mark = marking
            .selection
            .as_ref()
            .is_some_and(|marked| !marked.is_empty());
        let by_key = by_key.map(|(ask, at)| {
            marking.menu_of = Some(ask);
            at
        });
        let mut entries = Vec::new();
        if marking.menu_of.is_some() {
            entries.extend([SHOW_LARGE, COPY_SOURCE]);
        }
        if has_mark {
            entries.push(COPY);
        }
        entries.push(SELECT_ALL);
        let step = widgets::right_click_menu_at(response, NAME, &entries, by_key);
        let chosen = match step {
            Some(MenuStep::Chosen(entry)) => entries.get(entry).copied(),
            _ => None,
        };
        let of = match step {
            Some(MenuStep::Chosen(_) | MenuStep::Closed) => marking.menu_of.take(),
            _ => None,
        };
        if let Some(of) = of.as_ref().filter(|of| !of.by_pointer) {
            // It had the focus before.
            ctx.memory_mut(|memory| memory.request_focus(of.back.id()));
        }
        if let Some(of) = of.as_ref().filter(|_| chosen == Some(COPY_SOURCE)) {
            ctx.copy_text(of.source.to_string());
        }

        let is_in = widgets::focus_is_in(ctx, response.rect);
        let all = || ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::A));
        if chosen == Some(SELECT_ALL) || is_in && all() {
            marking.selection = Selection::all(read, raw);
            ctx.request_repaint();
        }
        let copies = || ui.input(|input| input.events.contains(&Event::Copy));
        let copy = chosen == Some(COPY) || has_mark && !ctx.text_edit_focused() && copies();
        if let Some(marked) = marking.selection.as_ref().filter(|_| copy) {
            ctx.copy_text(marked.text(read, raw));
        }
        let of = of.filter(|_| chosen == Some(SHOW_LARGE))?;
        // The second click of a menu is no danger.
        Some(Ask {
            by_pointer: false,
            ..of
        })
    }
}

impl super::NoteUi {
    /// Where a word stands below the top of its page. Scrolls the table or the code that it is in sideways
    /// to it.
    pub(super) fn show_word(
        &mut self,
        ui: &Ui,
        doc: &Doc,
        page: usize,
        word: &Range<usize>,
        width: f32,
    ) -> Option<f32> {
        let pieces = doc.pieces();
        let number = pieces.partition_point(|piece| piece.text.end <= word.start);
        let piece = pieces.get(number)?;
        // A diagram is one picture. Its top is the place.
        let state = piece
            .group
            .and_then(|group| self.heights.diagram(page, group));
        if let Some(State::Waits | State::Drawn(_)) = state {
            return None;
        }
        let inset = self.heights.inset(doc, piece, width);
        let wide = self.heights.wide_of(ui, doc, page, piece);
        let mut left = 0.0;
        let mut part = (piece.text.clone(), width - inset);
        if let Kind::Row { .. } = piece.kind {
            let pads = metrics::CELL_PAD.x + metrics::CELL_PAD.x;
            for (cell, width) in doc.cells(piece).iter().zip(&wide.columns) {
                part = (cell.clone(), *width);
                if cell.end > word.start {
                    break;
                }
                left += width + pads;
            }
        } else if piece.group.is_some() {
            part.1 = f32::INFINITY;
        }
        let look = Look {
            doc,
            palette: theme::palette(ui),
            found: &[],
        };
        let job = look.job(piece.kind, &part.0, part.1);
        let text = self.heights.texts.lay_out(ui, job);
        let shown = Shown {
            page,
            piece: number,
            part: part.0,
            at: Pos2::ZERO,
            seen: Rect::NOTHING,
            text: Some(text),
        };
        let places = places_of(&shown, std::slice::from_ref(word), Rect::EVERYTHING);
        let place = *places.first()?.first()?;
        if let Some(group) = piece.group {
            let there = width - inset;
            let most = (wide.all - there).max(0.0);
            let right = left + place.right() + metrics::SPACE_24;
            if most > 0.0 && right > there {
                let side = Sideways {
                    at: (left + place.left() - there * 0.5).clamp(0.0, most),
                    most,
                    is_set: true,
                };
                self.marking.sideways.insert((page, group), side);
            }
        }
        let room = self.heights.room(doc, page, number);
        let (top, _) = self.heights.place(page, number);
        Some(top + room.gap + room.above + place.top())
    }
}

/// The text of the open note as it shows, for the parts of the window that are not the text itself.
pub(super) fn found_in(note: &Note, page: usize, raw: bool) -> Option<&Marked> {
    let found = note.found().filter(|found| found.page == page)?;
    Some(found.marked(raw))
}
