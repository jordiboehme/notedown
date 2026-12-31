//! A diagram over the whole window. It has a sharp picture of its own, which is drawn on the thread of the
//! others and goes with it.

use std::sync::Arc;
use std::time::Duration;

use egui::accesskit::Role;
use egui::emath::GuiRounding as _;
use egui::{Context, Id, Popup, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo};

use notedown_app_model::markdown::Doc;
use notedown_app_model::note::NoteRead;
use notedown_app_model::note_scroll;

use super::diagrams::{Picture, RESTS};
use super::drawing::Drawing;
use super::large_view::{Zoomed, hold_focus, room, sheet};
use super::text::PieceOf;
use super::{SCROLL_KEYS, pinched, scroll_step, zoom_keys};
use crate::diagram::{self, Fit, Look};
use crate::library::{Frame, Part};
use crate::{metrics, theme, widgets};

const TITLE: &str = "Diagram";

/// What asks for the large view of a diagram.
#[derive(Clone)]
pub(super) struct Ask {
    pub source: Arc<str>,
    pub back: Back,
    pub by_pointer: bool,
}

/// What has the focus after the large view.
#[derive(Clone, Copy)]
pub(super) enum Back {
    /// The text, for a click.
    Text(Id),
    /// The diagram, for the keys: the text and the place in it.
    Diagram(Id, PieceOf),
}

impl Back {
    pub fn id(self) -> Id {
        match self {
            Self::Text(id) => id,
            Self::Diagram(text, place) => text.with(place),
        }
    }
}

/// The large view of a diagram while it is open.
pub(super) struct Large {
    source: Arc<str>,
    words: String,
    fit: Fit,
    /// The room that it has in the text, and its scale there.
    room: f32,
    in_text: f32,
    /// The room for all of it, and the width that it was laid out for then.
    laid: Option<(Vec2, f32)>,
    /// The text that it is in.
    revision: u64,
    view: Zoomed,
    /// The one of the text, until there is a sharp one.
    texture: TextureHandle,
    drawing: Option<Drawing>,
    /// The last one that was drawn, whether there is a picture of it or not.
    drawn: Option<Look>,
    /// What is needed, and since when.
    needed: Option<(Look, f64)>,
    back: Back,
    /// A second click until then is one of the click that opened it.
    deaf_until: f64,
}

impl Large {
    /// Whether it gets another picture without anything that the user does.
    pub fn is_drawing(&self) -> bool {
        let needed = self.needed.map(|(look, _)| look);
        self.drawing.is_some() || self.drawn != needed
    }

    /// Takes a picture that is ready. It can be arranged in another way than the one before.
    fn take(&mut self, ctx: &Context) {
        let Some(ended) = self.drawing.as_ref().and_then(Drawing::take) else {
            return;
        };
        self.drawn = self.drawing.take().map(|drawing| drawing.look);
        // Without one the old one stays: it is the same diagram.
        let Ok(drawn) = ended else {
            return;
        };
        let options = TextureOptions::LINEAR;
        self.texture = ctx.load_texture("diagram", drawn.image, options);
        self.fit = drawn.fit;
        if let Some(large) = self.drawn.as_mut().and_then(|look| look.large.as_mut()) {
            // The next look has it too, and it is no reason for another picture.
            large.laid = Some(drawn.laid);
            self.laid = Some((large.view, drawn.laid));
        }
    }

    /// Has a picture made for `look`.
    fn draw(&mut self, ctx: &Context, look: Look, now: f64) {
        let since = match self.needed {
            Some((needed, since)) if needed == look => since,
            _ => now,
        };
        let is_first = self.needed.is_none();
        self.needed = Some((look, since));
        if self.drawn == Some(look) {
            self.drawing = None;
            return;
        }
        if self.drawing.as_ref().is_some_and(|one| one.look == look) {
            return;
        }
        self.drawing = None;
        let left = since + RESTS - now;
        if is_first || left <= 0.0 {
            let source = Arc::clone(&self.source);
            self.drawing = Some(Drawing::start(ctx, source, look));
        } else {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
    }
}

/// The page and the first piece of each diagram with this source.
fn places_of(source: &str, read: &NoteRead) -> Vec<PieceOf> {
    let pages = read.pages().iter().map(|page| page.doc(false));
    let of_page = |(page, doc): (usize, &Doc)| {
        let all = doc.groups().iter().enumerate();
        let all = all.filter(|(group, _)| doc.diagram(*group) == Some(source));
        all.map(|(_, group)| (page, group.pieces.start))
            .collect::<Vec<_>>()
    };
    pages.enumerate().flat_map(of_page).collect()
}

impl Frame<'_> {
    /// Whether a page or a diagram covers the window.
    pub(crate) fn has_large_view(&self) -> bool {
        self.window.note.large.is_some() || self.page_alone().is_some()
    }

    /// Opens the large view when the diagram has a picture.
    pub(super) fn show_large(&mut self, ctx: &Context, ask: Ask) {
        let revision = self.library.note().map(|note| note.revision());
        let it = &mut self.window.note;
        let Some((picture, revision)) = it.diagrams.picture(&ask.source).zip(revision) else {
            return;
        };
        let Picture {
            texture,
            fit,
            words,
            room,
        } = picture;
        let now = ctx.input(|input| input.time);
        let twice = ctx.options(|options| options.input_options.max_double_click_delay);
        it.large = Some(Large {
            source: ask.source,
            words,
            fit,
            room,
            in_text: fit.scale(room),
            laid: None,
            revision,
            view: Zoomed::new(self.root),
            texture,
            drawing: None,
            drawn: None,
            needed: None,
            back: ask.back,
            deaf_until: if ask.by_pointer { now + twice } else { now },
        });
        self.acted = true;
    }

    /// A diagram that the text does not have any more has no large view. Another text around it changes
    /// nothing.
    pub(super) fn check_large(&mut self) {
        let Some(large) = &mut self.window.note.large else {
            return;
        };
        let note = self.library.note();
        let text = note.and_then(|note| Some((note.revision(), note.text()?)));
        if text.is_some_and(|(revision, _)| revision == large.revision) {
            return;
        }
        let places = text.map(|(_, read)| places_of(&large.source, read));
        let places = places.unwrap_or_default();
        if let Some((first, (revision, _))) = places.first().zip(text) {
            large.revision = revision;
            if let Back::Diagram(_, old) = &mut large.back
                && !places.contains(old)
            {
                *old = *first;
            }
        } else {
            self.end_large_diagram();
        }
    }

    /// Gives whether there was one.
    pub(super) fn end_large_diagram(&mut self) -> bool {
        let it = &mut self.window.note;
        let Some(large) = it.large.take() else {
            return false;
        };
        if self.window.wants != Some(Part::Search) {
            self.window.wants = Some(Part::Note);
            it.back = Some(large.back.id());
        }
        self.acted = true;
        true
    }

    pub(super) fn large_diagram(&mut self, ui: &mut Ui, all: Rect) {
        let ctx = ui.ctx().clone();
        let [bar, body, foot] = self.large_parts(all);
        let Some(large) = &mut self.window.note.large else {
            return;
        };
        large.take(&ctx);
        // It has never to be smaller than in the text.
        let view = room(body.size());
        let in_text = large.in_text / large.fit.in_view(view);
        let most = note_scroll::most_for(in_text * metrics::DIAGRAM_ZOOM);
        large.view.goes_to(most);
        if !Popup::is_any_open(&ctx) {
            for by in zoom_keys(&ctx) {
                large.view.zoom_by(by);
                self.acted = true;
            }
            for key in widgets::keys(&ctx, &SCROLL_KEYS) {
                large.view.scroll(scroll_step(key, body.size()));
            }
        }
        let is_new = large.needed.is_none();
        let (zoom, words) = (large.view.zooms(), large.words.clone());
        let pressed = self.large_bar(ui, bar, (TITLE, "Whole Diagram"), zoom, None);
        self.under(ui, bar);
        let hand = pinched(ui, body);
        let id = self.root.with("large diagram");
        if let Some(large) = &mut self.window.note.large {
            large.view.close = pressed.close;
            large.view.pinch(hand);
            let whole = large.fit.whole;
            let shape = whole.x / whole.y;
            let most = whole.x * metrics::DIAGRAM_LARGEST;
            let places = sheet(body.size(), shape, large.view.zoom, most);
            let texture = large.texture.id();
            large
                .view
                .show(ui, id, body, places, hand, false, |ui, _, at| {
                    let response = ui.interact(at, ui.scope_id().with("diagram"), Sense::hover());
                    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &words));
                    let at = Rect::from_min_size(
                        at.min.round_to_pixels(ui.pixels_per_point()),
                        at.size(),
                    );
                    egui::Image::from_texture((texture, at.size())).paint_at(ui, at);
                });
            let (pixels, limit) = (ui.pixels_per_point(), ui.input(|it| it.max_texture_side));
            let look = Look {
                palette: theme::palette(ui),
                width: large.room,
                pixels,
                limit,
                large: Some(diagram::Large {
                    view,
                    zoom: large.fit.sharp_zoom(view, large.view.zoom, pixels, limit),
                    laid: large.laid.filter(|one| one.0 == view).map(|one| one.1),
                }),
            };
            let now = ui.input(|input| input.time);
            large.draw(&ctx, look, now);
            let left = large.deaf_until - now;
            if left > 0.0 {
                // Over all of it.
                ui.interact(all, id.with("second click"), Sense::CLICK);
                ctx.request_repaint_after(Duration::from_secs_f64(left));
            }
        }
        self.notice(ui, foot);
        if let Some(by) = pressed.zoom
            && let Some(large) = &mut self.window.note.large
        {
            large.view.zoom_by(by);
            self.acted = true;
        }
        hold_focus(&ctx, pressed.close, is_new);
        // It was read there.
        self.on_screen(ui, None, true);
        if pressed.is_closed {
            self.end_alone();
        }
    }
}
