//! The side with the pages, and how a page looks. The large view draws its page here too.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use egui::accesskit::{Action as NodeAction, Role};
use egui::epaint::RectShape;
use egui::{
    Align2, ColorImage, Context, CornerRadius, Pos2, Rect, Response, ScrollArea, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use notedown_app_model::note::page_name;
use notedown_app_model::page_images::{Look, PageImages, Picture, PictureId, Sight, Size};

use super::{scrolled_to, sight_of};
use crate::bidi::{self, Start};
use crate::library::{Frame, put};
use crate::widgets::{self, Kind, OpenedBy};
use crate::{metrics, theme};

const NAME: &str = "Pages";
const WAITS: &str = "Drawing the page...";
const HINT: &str = "Double-click to show the page alone";

/// The pictures of the pages on the graphics card.
#[derive(Default)]
pub(super) struct Textures(HashMap<usize, (PictureId, TextureHandle)>);

impl Textures {
    /// Takes the next picture, and lets go of what `images` does not have any more.
    pub(super) fn take(
        &mut self,
        ctx: &Context,
        fresh: Option<(usize, PictureId, Picture)>,
        images: Option<&PageImages>,
    ) {
        if let Some((page, id, picture)) = fresh {
            // The worker made it for here, so nothing is copied.
            if let Ok(image) = picture.pixels.downcast::<ColorImage>() {
                let texture = ctx.load_texture("page", image, TextureOptions::LINEAR);
                self.0.insert(page, (id, texture));
            }
        }
        self.0.retain(|page, (id, _)| {
            let look = images.map(|images| images.look(*page));
            matches!(look, Some(Look::Shown(shown)) if shown.id == *id)
        });
    }

    /// Whether the picture of one of these pages can be drawn.
    pub(super) fn has_one_of(&self, mut pages: RangeInclusive<usize>) -> bool {
        pages.any(|page| self.0.contains_key(&page))
    }
}

/// What the user did with a page.
enum Did {
    Click,
    ShowAlone,
    Menu(Pos2),
}

impl Frame<'_> {
    /// Draws the pages. Gives which ones can be seen.
    pub(super) fn pages_side(&mut self, ui: &mut Ui, place: Rect) -> Option<Sight> {
        let id = self.note_id();
        let response = ui.interact(place, id, Sense::click());
        if response.clicked() {
            response.request_focus();
        }
        response.widget_info(|| WidgetInfo::labeled(Role::ListBox, true, NAME));
        let it = &mut self.window.note;
        let count = it.pages.sheets.len();
        ui.ctx()
            .accesskit_node_builder(id, |node| node.set_size_of_set(count));

        let builder = UiBuilder::new()
            .scope_id(id.with("pages"))
            .accessibility_parent(id)
            .max_rect(place);
        let mut inner = ui.new_child(builder);
        inner.shrink_clip_rect(place);
        theme::fade_nothing(&mut inner);
        // Beside the divider and not on it.
        inner.spacing_mut().scroll.bar_outer_margin = metrics::SPACE_4;
        let mut area = ScrollArea::both()
            .id_salt("scroll")
            .auto_shrink(false)
            .max_width(place.width())
            .max_height(place.height());
        if std::mem::take(&mut it.pages.is_set) {
            area = scrolled_to(&mut inner, area, it.pages.at);
        }
        let marked = it.page();
        let ring = response.has_focus() && self.window.by_key;
        let note = self.library.note()?;
        let it = &self.window.note;
        let (sheets, content) = (&it.pages.sheets, it.pages.content);
        let wide = content.x - metrics::PAGE_PAD - metrics::PAGE_PAD;
        let output = area.show_viewport(&mut inner, |ui, viewport| {
            let whole = Rect::from_min_size(ui.max_rect().min, content);
            ui.expand_to_include_rect(whole);
            let seen = sheets.in_view(viewport.top(), viewport.height());
            let mut did = None;
            let mut again = None;
            for page in seen.clone().into_iter().flatten() {
                let at = whole.min + vec2(metrics::PAGE_PAD, sheets.top(page));
                let at = Rect::from_min_size(at, vec2(wide, sheets.height(page)));
                let response = ui.interact(at, id.with(("page", page)), Sense::CLICK);
                let look = note.images().look(page);
                let is_shown = matches!(look, Look::Shown(_));
                tell_page(&response, Role::ListBoxOption, page, count, look, true);
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_selected(page == marked);
                    node.set_position_in_set(page);
                });
                if page == marked {
                    let page = response.id.accesskit_id();
                    ui.ctx()
                        .accesskit_node_builder(id, |node| node.set_active_descendant(page));
                }
                if draw(ui, at, page, look, &it.textures) {
                    again = Some(page);
                }
                if ring && page == marked {
                    widgets::paint_ring(ui, at, metrics::RADIUS_PAGE);
                }
                let below = Rect::from_min_size(
                    pos2(at.left(), at.bottom()),
                    vec2(at.width(), metrics::PAGE_BELOW),
                );
                let colour = theme::palette(ui).muted;
                let middle = Align2::CENTER_CENTER;
                let name = format!("Page {}", page + 1);
                let painter = ui.painter().clone();
                put(ui, &painter, &name, metrics::small(), colour, below, middle);
                if let Some(now) = did_with(ui, &response) {
                    did = Some((page, now));
                }
                if is_shown {
                    bidi::tooltip(response, HINT, Start::Left);
                }
            }
            (seen, did, again)
        });
        let (seen, did, again) = output.inner;
        self.window.note.pages.at = output.state.clamped_offset();
        if let Some(page) = again {
            self.library.try_page_again(page);
            self.acted = true;
        }
        if let Some((page, did)) = did {
            response.request_focus();
            self.window.note.marked = Some(page);
            match did {
                Did::Click => {}
                Did::ShowAlone => {
                    self.library.show_alone(page);
                    self.acted = true;
                }
                Did::Menu(at) => self.open_page_menu(page, at, OpenedBy::Pointer),
            }
            ui.ctx().request_repaint();
        }
        let size = |scale: f32| Size::Wide((wide * scale).round() as u32);
        seen.map(|pages| sight_of(ui, pages, size))
    }

    /// The menu for the page that Return would show alone.
    pub(super) fn open_page_menu_by_key(&mut self) {
        let it = &self.window.note;
        let page = it.page();
        let Some(body) = it.body_of_pages(self.window.columns.pages) else {
            return;
        };
        let top = body.top() + it.pages.sheets.top(page) - it.pages.at.y;
        let at = pos2(
            body.left() + metrics::PAGE_PAD + metrics::SPACE_16,
            top.max(body.top()) + metrics::SPACE_16,
        );
        self.open_page_menu(page, at, OpenedBy::Keys);
    }
}

/// What VoiceOver knows of a page.
pub(super) fn tell_page(
    response: &Response,
    role: Role,
    page: usize,
    count: usize,
    look: Look<'_>,
    can_be_alone: bool,
) {
    response.widget_info(|| WidgetInfo::labeled(role, true, page_name(page, count)));
    let (text, is_shown) = match look {
        Look::Empty => ("", false),
        Look::Waits => (WAITS, false),
        Look::Shown(_) => (if can_be_alone { HINT } else { "" }, true),
        Look::Failed(reason) => (reason, false),
    };
    response.ctx.accesskit_node_builder(response.id, |node| {
        if !text.is_empty() {
            node.set_description(text);
        }
        if is_shown {
            node.add_action(NodeAction::ShowContextMenu);
        }
    });
}

fn did_with(ui: &Ui, page: &Response) -> Option<Did> {
    let asked = |action| ui.input(|input| input.has_accesskit_action_request(page.id, action));
    if page.double_clicked() || asked(NodeAction::Click) {
        return Some(Did::ShowAlone);
    }
    menu_at(ui, page)
        .map(Did::Menu)
        .or(page.clicked().then_some(Did::Click))
}

/// Where the menu of a page opens, when the pointer or VoiceOver asks for it.
pub(super) fn menu_at(ui: &Ui, page: &Response) -> Option<Pos2> {
    let middle = page.rect.intersect(ui.clip_rect()).center();
    if widgets::right_clicked(page) {
        return Some(page.interact_pointer_pos().unwrap_or(middle));
    }
    let action = NodeAction::ShowContextMenu;
    let asked = ui.input(|input| input.has_accesskit_action_request(page.id, action));
    asked.then_some(middle)
}

/// Draws a page, or what stands in its place. Gives whether "Try Again" was pressed.
pub(super) fn draw(
    ui: &mut Ui,
    at: Rect,
    page: usize,
    look: Look<'_>,
    textures: &Textures,
) -> bool {
    let p = theme::palette(ui);
    let radius = CornerRadius::same(metrics::RADIUS_PAGE);
    let edge = Stroke::new(metrics::LINE, p.rule);
    let texture = textures
        .0
        .get(&page)
        .filter(|_| matches!(look, Look::Shown(_)));
    if let Some((_, texture)) = texture {
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::ZERO + egui::Vec2::splat(super::WHOLE));
        let sheet = RectShape::filled(at, radius, p.sheet).with_texture(texture.id(), whole);
        ui.painter().add(sheet);
        ui.painter()
            .rect_stroke(at, radius, edge, StrokeKind::Outside);
        return false;
    }
    ui.painter()
        .rect(at, radius, p.field, edge, StrokeKind::Outside);
    let (text, is_failed) = match look {
        Look::Empty => return false,
        Look::Failed(reason) => (reason, true),
        Look::Waits | Look::Shown(_) => (WAITS, false),
    };
    // In the middle of what can be seen of it.
    let seen = at.intersect(ui.clip_rect());
    if !seen.is_positive() {
        return false;
    }
    let pad = metrics::SPACE_12;
    let width = metrics::EMPTY_W
        .min(seen.width() - pad - pad)
        .max(metrics::CONTROL);
    let (font, most) = (metrics::secondary(), usize::MAX);
    let lines = bidi::some_lines(ui, text, Start::Left, font, p.muted, width, most);
    let button = if is_failed {
        metrics::SPACE_12 + metrics::CONTROL
    } else {
        0.0
    };
    let size = vec2(width, lines.size().y + button);
    let words = Rect::from_center_size(seen.center(), size);
    let mut inner = ui.new_child(UiBuilder::new().id_salt(("page", page)).max_rect(words));
    inner.shrink_clip_rect(seen);
    let place = Align2::CENTER_TOP.align_size_within_rect(lines.size(), words);
    inner.painter().galley(place.min, lines, p.muted);
    if !is_failed {
        return false;
    }
    let below = words.with_min_y(words.bottom() - metrics::CONTROL);
    let mut row = inner.new_child(UiBuilder::new().max_rect(below));
    row.set_clip_rect(ui.clip_rect());
    row.vertical_centered(|ui| widgets::button(ui, "Try Again", Kind::Plain))
        .inner
        .clicked()
}
