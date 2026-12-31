//! One page over the whole window, with a zoom of its own, and what a diagram there has in common with it.

use egui::accesskit::Role;
use egui::{
    Align, Align2, EventFilter, Id, Key, Layout, Popup, Pos2, Rect, ScrollArea, Sense, Ui,
    UiBuilder, Vec2, WidgetInfo, vec2,
};
use notedown_app_model::note::{Note, page_name};
use notedown_app_model::note_scroll::{self, MOST, Step, Zoom};
use notedown_app_model::page_images::Size;

use super::pages::{draw, menu_at, tell_page};
use super::{head, pinched, scrolled_to, sight_of, zoom_keys};
use crate::icons::Icon;
use crate::library::{Frame, put};
use crate::widgets::{Button, Kind, OpenedBy, keys};
use crate::{metrics, theme};

const KEYS: [(Key, Step); 6] = [
    (Key::ArrowLeft, Step::Previous),
    (Key::ArrowUp, Step::Previous),
    (Key::PageUp, Step::Previous),
    (Key::ArrowRight, Step::Next),
    (Key::ArrowDown, Step::Next),
    (Key::PageDown, Step::Next),
];

/// The page in the large view while it is open.
pub(super) struct Alone {
    pub page: usize,
    view: Zoomed,
}

/// What covers the window, with its own zoom, and where it is scrolled to.
pub(super) struct Zoomed {
    pub zoom: f32,
    /// How far it goes.
    most: f32,
    at: Vec2,
    /// The keys scrolled it.
    is_set: bool,
    /// Its place in what scrolls, as it was drawn last.
    sheet: Option<Rect>,
    /// The button that closes it.
    pub close: Id,
}

impl Zoomed {
    /// `close` is something else until the button is there.
    pub fn new(close: Id) -> Self {
        Self {
            zoom: super::WHOLE,
            most: MOST,
            at: Vec2::ZERO,
            is_set: false,
            sheet: None,
            close,
        }
    }

    /// How far its zoom goes from now on.
    pub fn goes_to(&mut self, most: f32) {
        self.most = most;
        self.zoom = self.zoom.min(most);
    }

    /// The zoom and how far it goes, for the buttons.
    pub fn zooms(&self) -> [f32; 2] {
        [self.zoom, self.most]
    }

    pub fn zoom_by(&mut self, by: Zoom) {
        self.zoom = note_scroll::zoomed(self.zoom, by, self.most);
    }

    pub fn pinch(&mut self, hand: Option<(f32, Pos2)>) {
        if let Some((factor, _)) = hand {
            self.zoom = note_scroll::by_hand(self.zoom, factor, self.most);
        }
    }

    pub fn scroll(&mut self, by: Vec2) {
        self.at += by;
        self.is_set = true;
    }

    /// Draws what is `at` its place in `content`, and scrolls it when it is larger than `place`. `draw`
    /// gets all of what scrolls and the place on the screen.
    #[expect(
        clippy::too_many_arguments,
        reason = "two places and what the user does"
    )]
    pub fn show<R>(
        &mut self,
        ui: &mut Ui,
        id: Id,
        place: Rect,
        (at, content): (Rect, Vec2),
        hand: Option<(f32, Pos2)>,
        is_other: bool,
        draw: impl FnOnce(&mut Ui, Rect, Rect) -> R,
    ) -> R {
        let before = self.sheet.replace(at);
        let is_set = std::mem::take(&mut self.is_set);
        let set = before.filter(|old| *old != at || is_other || is_set);
        let set = set.map(|old| {
            // What is below the pointer stays there, else what is in the middle.
            let point = hand.map_or(place.size() * 0.5, |(_, pointer)| pointer - place.min);
            let share = (self.at + point - old.min.to_vec2()) / old.size();
            let mut to = if old == at {
                self.at
            } else {
                at.min.to_vec2() + share * at.size() - point
            };
            if is_other {
                to.y = 0.0;
            }
            to.clamp(Vec2::ZERO, (content - place.size()).max(Vec2::ZERO))
        });
        let builder = UiBuilder::new().scope_id(id).max_rect(place);
        let mut inner = ui.new_child(builder);
        inner.shrink_clip_rect(place);
        theme::fade_nothing(&mut inner);
        let mut area = ScrollArea::both()
            .id_salt("scroll")
            .auto_shrink(false)
            .max_width(place.width())
            .max_height(place.height());
        if let Some(set) = set {
            area = scrolled_to(&mut inner, area, set);
        }
        let output = area.show(&mut inner, |ui| {
            let whole = Rect::from_min_size(ui.max_rect().min, content);
            ui.expand_to_include_rect(whole);
            draw(ui, whole, at.translate(whole.min.to_vec2()))
        });
        self.at = output.state.clamped_offset();
        output.inner
    }
}

/// What was pressed in the bar of the large view.
pub(super) struct Pressed {
    step: Option<Step>,
    pub zoom: Option<Zoom>,
    pub close: Id,
    pub is_closed: bool,
}

/// The room for all of a page or a diagram.
pub(super) fn room(view: Vec2) -> Vec2 {
    let pad = Vec2::splat(metrics::PAGE_PAD);
    (view - pad - pad).max(Vec2::splat(metrics::CONTROL))
}

/// Where a page or a diagram stands in what scrolls, and how large all of that is. With a zoom of 1 all of
/// it is in view, and it is not wider than `most`.
pub(super) fn sheet(view: Vec2, shape: f32, zoom: f32, most: f32) -> (Rect, Vec2) {
    let pad = Vec2::splat(metrics::PAGE_PAD);
    let room = room(view);
    let wide = room.x.min(room.y * shape).min(most) * zoom;
    let size = vec2(wide, wide / shape);
    let content = (size + pad + pad).max(view);
    let at = (content * 0.5).to_pos2();
    (Rect::from_center_size(at, size), content)
}

/// Keeps the focus in the large view, and the arrows for what it shows, whatever has the focus.
pub(super) fn hold_focus(ctx: &egui::Context, close: Id, is_new: bool) {
    ctx.memory_mut(|memory| {
        if is_new || memory.focused().is_none() {
            memory.request_focus(close);
        }
        if let Some(focused) = memory.focused() {
            let filter = EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            };
            memory.set_focus_lock_filter(focused, filter);
        }
    });
}

impl Frame<'_> {
    /// The bar, the body and the foot of the large view.
    pub(super) fn large_parts(&self, all: Rect) -> [Rect; 3] {
        let (bar, below) = all.split_top_bottom_at_y(all.top() + metrics::TOP_BAR);
        let foot = self.library.notice().map_or(0.0, |_| metrics::FOOT_BAR);
        let (body, foot) = below.split_top_bottom_at_y(below.bottom() - foot);
        [bar, body, foot]
    }

    /// Call it while there is one: see [`Self::has_large_view`].
    pub(crate) fn large_view(&mut self, ui: &mut Ui, all: Rect) {
        if self.window.note.large.is_some() {
            self.large_diagram(ui, all);
        } else if let Some(page) = self.page_alone() {
            self.large_pages(ui, all, page);
        }
    }

    fn large_pages(&mut self, ui: &mut Ui, all: Rect, page: usize) {
        let ctx = ui.ctx().clone();
        let is_new = self.window.note.alone.is_none();
        let view = Zoomed::new(self.root.with("large view"));
        self.window.note.alone.get_or_insert(Alone { page, view });
        let page = self.step_keys(&ctx, page);
        let [bar, body, foot] = self.large_parts(all);
        self.large_head(ui, bar, page);
        self.under(ui, bar);
        self.large_page(ui, body, page);
        self.notice(ui, foot);
        if let Some(alone) = &self.window.note.alone {
            hold_focus(&ctx, alone.view.close, is_new);
        }
    }

    /// Goes to other pages and zooms with the keys. Gives the page that is shown now.
    fn step_keys(&mut self, ctx: &egui::Context, page: usize) -> usize {
        if Popup::is_any_open(ctx) {
            return page;
        }
        for key in keys(ctx, &KEYS.map(|(key, _)| key)) {
            if let Some((_, step)) = KEYS.iter().find(|(one, _)| *one == key) {
                self.library.step_alone(*step);
            }
        }
        for by in zoom_keys(ctx) {
            self.zoom_alone(by);
        }
        if crate::library::menu_key(ctx) {
            let at = ctx.content_rect().center();
            self.open_page_menu(page, at, OpenedBy::Keys);
        }
        self.page_alone().unwrap_or(page)
    }

    fn zoom_alone(&mut self, by: Zoom) {
        if let Some(alone) = &mut self.window.note.alone {
            alone.view.zoom_by(by);
            self.acted = true;
        }
    }

    fn large_head(&mut self, ui: &mut Ui, bar: Rect, page: usize) {
        let count = self.library.note().map_or(0, Note::count);
        let alone = self.window.note.alone.as_ref();
        let zoom = alone.map_or([super::WHOLE, MOST], |alone| alone.view.zooms());
        let title = page_name(page, count);
        let steps = Some([page > 0, page + 1 < count]);
        let pressed = self.large_bar(ui, bar, (&title, "Whole Page"), zoom, steps);
        if let Some(alone) = &mut self.window.note.alone {
            alone.view.close = pressed.close;
        }
        if let Some(by) = pressed.zoom {
            self.zoom_alone(by);
        }
        if let Some(step) = pressed.step {
            self.library.step_alone(step);
            self.acted = true;
        }
        if pressed.is_closed {
            self.end_alone();
        }
    }

    /// The title and the buttons. `whole` is what a zoom of 1 is called, and `steps` whether there is a page
    /// before and one after.
    pub(super) fn large_bar(
        &self,
        ui: &mut Ui,
        bar: Rect,
        (title, whole): (&str, &str),
        zoom: [f32; 2],
        steps: Option<[bool; 2]>,
    ) -> Pressed {
        let left = bar.left() + metrics::WINDOW_BUTTONS_W;
        let words = bar.with_min_x(left);
        let colour = theme::palette(ui).ink;
        let painter = ui.painter_at(bar);
        let (font, align) = (metrics::body_strong(), Align2::LEFT_CENTER);
        let (at, _) = put(ui, &painter, title, font, colour, words, align);
        let id = self.root.with("title of the page");
        let response = ui.interact(at, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));

        let inner = bar.shrink2(vec2(metrics::SPACE_16, 0.0));
        let mut part = self.part(ui, "large view", inner);
        part.set_clip_rect(bar);
        // From the left to the right, also for Tab.
        let icon = metrics::CONTROL + metrics::SPACE_8;
        let before = if steps.is_some() { icon + icon } else { 0.0 };
        let wide = before + head::zoom_width(&part, zoom[0]) + icon;
        let row = inner.with_min_x(inner.right() - wide);
        let layout = Layout::left_to_right(Align::Center);
        let mut row = part.new_child(UiBuilder::new().max_rect(row).layout(layout));
        row.spacing_mut().item_spacing.x = metrics::SPACE_8;
        let mut step = None;
        let ways = [
            ("Previous Page", Icon::ChevronLeft, Step::Previous),
            ("Next Page", Icon::ChevronRight, Step::Next),
        ];
        for ((name, icon, by), is_on) in ways.into_iter().zip(steps.into_iter().flatten()) {
            let button = Button::new(name, Kind::Plain).icon(icon);
            let button = row.add_enabled_ui(is_on, |ui| button.show(ui)).inner;
            if button.clicked() {
                step = Some(by);
            }
        }
        let by = head::zoom_buttons(&mut row, zoom, true, whole);
        let close = Button::new("Close", Kind::Plain)
            .icon(Icon::Close)
            .show(&mut row);
        Pressed {
            step,
            zoom: by,
            close: close.id,
            is_closed: close.clicked(),
        }
    }

    fn large_page(&mut self, ui: &mut Ui, place: Rect, page: usize) {
        let hand = pinched(ui, place);
        let Some(note) = self.library.note() else {
            return;
        };
        let it = &mut self.window.note;
        let Some(alone) = &mut it.alone else {
            return;
        };
        alone.view.pinch(hand);
        let is_other_page = std::mem::replace(&mut alone.page, page) != page;
        let shape = note.shape(page);
        let places = sheet(place.size(), shape, alone.view.zoom, f32::INFINITY);
        let at = places.0;
        let (look, count) = (note.images().look(page), note.count());
        let textures = &it.textures;
        let id = self.root.with("large page");
        let page_of = |ui: &mut Ui, whole: Rect, at: Rect| {
            // The menu opens beside the page too.
            let response = ui.interact(whole, ui.scope_id().with("around"), Sense::CLICK);
            let mut menu = menu_at(ui, &response);
            let response = ui.interact(at, ui.scope_id().with("page"), Sense::CLICK);
            tell_page(&response, Role::Image, page, count, look, false);
            menu = menu_at(ui, &response).or(menu);
            (menu, draw(ui, at, page, look, textures))
        };
        let view = &mut alone.view;
        let (menu, again) = view.show(ui, id, place, places, hand, is_other_page, page_of);
        let scaled = at.size();
        let size = |scale: f32| {
            let [wide, high] = [scaled.x, scaled.y].map(|side| (side * scale).round() as u32);
            Size::Within([wide, high])
        };
        let sight = sight_of(ui, page..=page, size);
        self.on_screen(ui, Some(sight), false);
        if again {
            self.act(|library| library.try_page_again(page));
        }
        if let Some(at) = menu {
            self.open_page_menu(page, at, OpenedBy::Pointer);
        }
    }
}
