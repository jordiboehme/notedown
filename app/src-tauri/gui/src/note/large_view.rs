//! One page over the whole window, with a zoom of its own.

use egui::accesskit::Role;
use egui::{
    Align, Align2, EventFilter, Id, Key, Layout, Popup, Rect, ScrollArea, Sense, Ui, UiBuilder,
    Vec2, WidgetInfo, vec2,
};
use notedown_app_model::note::{Note, page_name};
use notedown_app_model::note_scroll::{self, Step};
use notedown_app_model::page_images::Size;

use super::pages::{draw, menu_at, tell_page};
use super::{head, pinched, scrolled_to, sight_of};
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

/// The large view while it is open.
pub(super) struct Alone {
    pub page: usize,
    zoom: f32,
    at: Vec2,
    /// The place of the page in what scrolls, as it was drawn last.
    sheet: Option<Rect>,
    /// The button that closes it.
    pub close: Id,
}

/// Where a page stands in what scrolls, and how large all of that is. With a zoom of 1 all of the page
/// is in view.
fn sheet(view: Vec2, shape: f32, zoom: f32) -> (Rect, Vec2) {
    let pad = Vec2::splat(metrics::PAGE_PAD);
    let room = (view - pad - pad).max(Vec2::splat(metrics::CONTROL));
    let wide = room.x.min(room.y * shape) * zoom;
    let size = vec2(wide, wide / shape);
    let content = (size + pad + pad).max(view);
    let at = (content * 0.5).to_pos2();
    (Rect::from_center_size(at, size), content)
}

impl Frame<'_> {
    pub(crate) fn large_view(&mut self, ui: &mut Ui, all: Rect, page: usize) {
        let ctx = ui.ctx().clone();
        let root = self.root.with("large view");
        let is_new = self.window.note.alone.is_none();
        let zoom = super::WHOLE;
        self.window.note.alone.get_or_insert(Alone {
            page,
            zoom,
            at: Vec2::ZERO,
            sheet: None,
            close: root,
        });
        let page = self.step_keys(&ctx, page);
        let (bar, below) = all.split_top_bottom_at_y(all.top() + metrics::TOP_BAR);
        let foot = self.library.notice().map_or(0.0, |_| metrics::FOOT_BAR);
        let (body, foot) = below.split_top_bottom_at_y(below.bottom() - foot);
        self.large_head(ui, bar, page);
        self.under(ui, bar);
        self.large_page(ui, body, page);
        self.notice(ui, foot);

        let now = self.around.now_ms;
        let seen = self.library.note_text_on_screen(false, now);
        self.commands.core.extend(seen);
        // The arrows are for the pages, whatever has the focus.
        let close = self.window.note.alone.as_ref().map(|alone| alone.close);
        ctx.memory_mut(|memory| {
            if let Some(close) = close
                && (is_new || memory.focused().is_none())
            {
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

    /// Goes to other pages with the keys. Gives the page that is shown now.
    fn step_keys(&mut self, ctx: &egui::Context, page: usize) -> usize {
        if Popup::is_any_open(ctx) {
            return page;
        }
        for key in keys(ctx, &KEYS.map(|(key, _)| key)) {
            if let Some((_, step)) = KEYS.iter().find(|(one, _)| *one == key) {
                self.library.step_alone(*step);
            }
        }
        if crate::library::menu_key(ctx) {
            let at = ctx.content_rect().center();
            self.open_page_menu(page, at, OpenedBy::Keys);
        }
        self.page_alone().unwrap_or(page)
    }

    fn large_head(&mut self, ui: &mut Ui, bar: Rect, page: usize) {
        let count = self.library.note().map_or(0, Note::count);
        let zoom = self
            .window
            .note
            .alone
            .as_ref()
            .map_or(super::WHOLE, |alone| alone.zoom);
        let title = page_name(page, count);
        let left = bar.left() + metrics::WINDOW_BUTTONS_W;
        let words = bar.with_min_x(left);
        let colour = theme::palette(ui).ink;
        let painter = ui.painter_at(bar);
        let (font, align) = (metrics::body_strong(), Align2::LEFT_CENTER);
        let (at, _) = put(ui, &painter, &title, font, colour, words, align);
        let id = self.root.with("title of the page");
        let response = ui.interact(at, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title.as_str()));

        let inner = bar.shrink2(vec2(metrics::SPACE_16, 0.0));
        let mut part = self.part(ui, "large view", inner);
        part.set_clip_rect(bar);
        // From the left to the right, also for Tab.
        let icon = metrics::CONTROL + metrics::SPACE_8;
        let steps = icon + icon;
        let wide = steps + head::zoom_width(&part, zoom) + icon;
        let row = inner.with_min_x(inner.right() - wide);
        let layout = Layout::left_to_right(Align::Center);
        let mut row = part.new_child(UiBuilder::new().max_rect(row).layout(layout));
        row.spacing_mut().item_spacing.x = metrics::SPACE_8;
        let mut step = None;
        for (name, icon, is_on, by) in [
            ("Previous Page", Icon::ChevronLeft, page > 0, Step::Previous),
            (
                "Next Page",
                Icon::ChevronRight,
                page + 1 < count,
                Step::Next,
            ),
        ] {
            let button = Button::new(name, Kind::Plain).icon(icon);
            let button = row.add_enabled_ui(is_on, |ui| button.show(ui)).inner;
            if button.clicked() {
                step = Some(by);
            }
        }
        let by = head::zoom_buttons(&mut row, zoom, true);
        let close = Button::new("Close", Kind::Plain)
            .icon(Icon::Close)
            .show(&mut row);
        if let Some(alone) = &mut self.window.note.alone {
            alone.close = close.id;
            if let Some(by) = by {
                alone.zoom = note_scroll::zoomed(alone.zoom, by);
                self.acted = true;
            }
        }
        if let Some(step) = step {
            self.library.step_alone(step);
            self.acted = true;
        }
        if close.clicked() {
            self.end_alone();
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
        if let Some((factor, _)) = hand {
            alone.zoom = note_scroll::by_hand(alone.zoom, factor);
        }
        let is_other_page = std::mem::replace(&mut alone.page, page) != page;
        let (at, content) = sheet(place.size(), note.shape(page), alone.zoom);
        let set = match alone.sheet.replace(at) {
            // The scroll area can still know the place of a page that was shown alone before.
            None => Some(Vec2::ZERO),
            Some(old) if old == at && !is_other_page => None,
            Some(old) => {
                // What is below the pointer stays there, else what is in the middle.
                let point = hand.map_or(place.size() * 0.5, |(_, pointer)| pointer - place.min);
                let share = (alone.at + point - old.min.to_vec2()) / old.size();
                let mut to = at.min.to_vec2() + share * at.size() - point;
                if is_other_page {
                    to.y = 0.0;
                }
                Some(to.clamp(Vec2::ZERO, (content - place.size()).max(Vec2::ZERO)))
            }
        };

        let builder = UiBuilder::new()
            .scope_id(self.root.with("large page"))
            .max_rect(place);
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
        let (look, count) = (note.images().look(page), note.count());
        let textures = &it.textures;
        let output = area.show(&mut inner, |ui| {
            let whole = Rect::from_min_size(ui.max_rect().min, content);
            ui.expand_to_include_rect(whole);
            let at = at.translate(whole.min.to_vec2());
            // The menu opens beside the page too.
            let response = ui.interact(whole, ui.scope_id().with("around"), Sense::CLICK);
            let mut menu = menu_at(ui, &response);
            let response = ui.interact(at, ui.scope_id().with("page"), Sense::CLICK);
            tell_page(&response, Role::Image, page, count, look, false);
            menu = menu_at(ui, &response).or(menu);
            (menu, draw(ui, at, page, look, textures))
        });
        alone.at = output.state.clamped_offset();
        let (menu, again) = output.inner;
        let scaled = at.size();
        let size = |scale: f32| {
            let [wide, high] = [scaled.x, scaled.y].map(|side| (side * scale).round() as u32);
            Size::Within([wide, high])
        };
        let sight = sight_of(ui, page..=page, size);
        let asked = self.library.pages_in_view(Some(sight), self.around.now_ms);
        self.commands.core.extend(asked);
        if again {
            self.library.try_page_again(page);
            self.acted = true;
        }
        if let Some(at) = menu {
            self.open_page_menu(page, at, OpenedBy::Pointer);
        }
    }
}
