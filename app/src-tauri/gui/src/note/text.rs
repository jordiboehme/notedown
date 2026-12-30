//! The side with the text of the pages. It is plain text, and never drawn as anything else.

use std::borrow::Cow;
use std::sync::Arc;

use egui::accesskit::Role;
use egui::{Galley, Label, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2};
use notedown_app_model::note::{Note, NoteRead, PageText};
use notedown_app_model::note_scroll::Sheets;

use crate::bidi::{self, Start};
use crate::library::Frame;
use crate::{metrics, theme, widgets};

const NAME: &str = "Text of the note";
/// How many letters are laid out in a frame for the pages that are not in view.
const LETTERS: usize = 6_000;

/// The width of the lines in a side.
pub(super) fn width(side: f32) -> f32 {
    let inner = side - metrics::SPACE_24 - metrics::SPACE_24;
    inner.clamp(metrics::CONTROL, metrics::READING_W)
}

/// A text of a page as it is laid out. The first one is "Page N".
pub(super) struct Block<'a> {
    pub top: f32,
    lines: Arc<Galley>,
    text: Cow<'a, str>,
}

/// The blocks of a page, and how high all of them are.
pub(super) fn blocks<'a>(
    ui: &Ui,
    read: &'a NoteRead,
    page: usize,
    width: f32,
) -> (Vec<Block<'a>>, f32) {
    let p = theme::palette(ui);
    let mut all = Vec::new();
    let mut end = 0.0;
    let mut add = |text: Cow<'a, str>, font, colour, gap| {
        let lines = bidi::some_lines(ui, &text, Start::AsWritten, font, colour, width, usize::MAX);
        let top = end;
        end += lines.size().y + gap;
        all.push(Block { top, lines, text });
    };
    let Some(one) = read.pages().get(page) else {
        return (all, end);
    };
    let name = Cow::Owned(format!("Page {}", page + 1));
    add(name, metrics::small_medium(), p.muted, metrics::SPACE_8);
    for (_, text) in one.blocks() {
        add(text.into(), metrics::reading(), p.ink, metrics::SPACE_12);
    }
    if let Some(line) = one.line() {
        add(line.into(), metrics::body(), p.muted, metrics::SPACE_12);
    }
    (all, end)
}

/// How high the text of each page is. Those that were not in view yet are guessed, and laid out a few
/// in each frame until all are known.
#[derive(Default)]
pub(super) struct Heights {
    /// The layout of the note, the width and the pixels of a point that they are for.
    of: Option<(u64, f32, f32)>,
    /// With whether it is known.
    all: Vec<(f32, bool)>,
}

impl Heights {
    pub(super) fn are_of(&mut self, of: (u64, f32, f32), read: &NoteRead) {
        if self.of.replace(of) != Some(of) {
            let guess = |page| (guessed(page, of.1), false);
            self.all = read.pages().iter().map(guess).collect();
        }
    }

    pub(super) fn sheets(&self) -> Sheets {
        let heights = self.all.iter().map(|(height, _)| *height);
        Sheets::new(metrics::SPACE_16, heights, metrics::SPACE_16)
    }

    pub(super) fn are_known(&self) -> bool {
        self.all.iter().all(|(_, is_known)| *is_known)
    }

    /// Lays out these pages. Gives whether something was not known.
    pub(super) fn measure(
        &mut self,
        ui: &Ui,
        read: &NoteRead,
        pages: impl IntoIterator<Item = usize>,
    ) -> bool {
        let Some((_, width, _)) = self.of else {
            return false;
        };
        let mut is_new = false;
        for page in pages {
            if let Some(height) = self.all.get_mut(page).filter(|(_, is_known)| !is_known) {
                *height = (blocks(ui, read, page, width).1, true);
                is_new = true;
            }
        }
        is_new
    }

    /// Lays out the next few pages.
    pub(super) fn measure_some(&mut self, ui: &Ui, read: &NoteRead) -> bool {
        let mut letters = 0;
        let unknown = self.all.iter().zip(read.pages()).enumerate();
        let unknown = unknown.filter(|(_, ((_, is_known), _))| !is_known);
        let next = unknown.take_while(|(_, (_, page))| {
            let is_next = letters < LETTERS;
            letters += page.blocks().map(|(_, text)| text.len()).sum::<usize>();
            is_next
        });
        let next: Vec<_> = next.map(|(page, _)| page).collect();
        self.measure(ui, read, next)
    }
}

fn guessed(page: &PageText, width: f32) -> f32 {
    let letter = metrics::READING_LETTER;
    let blocks = page.blocks().map(|(_, text)| {
        let lines = text.lines().map(|line| {
            let wide = line.chars().count() as f32 * letter.x;
            (wide / width).ceil() * letter.y
        });
        lines.sum::<f32>() + metrics::SPACE_12
    });
    letter.y + metrics::SPACE_8 + blocks.sum::<f32>()
}

impl Frame<'_> {
    pub(super) fn text_side(&mut self, ui: &mut Ui, place: Rect) {
        let id = self.text_id();
        let response = ui.interact(place, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::ScrollView, true, NAME));
        let mut is_clicked = response.clicked();
        let it = &mut self.window.note;
        let Some(read) = self.library.note().and_then(Note::text) else {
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
        let output = area.show_viewport(&mut inner, |ui, viewport| {
            let whole = Rect::from_min_size(ui.max_rect().min, vec2(place.width(), content.y));
            ui.expand_to_include_rect(whole);
            let left = whole.left() + metrics::SPACE_24;
            let seen = sheets.in_view(viewport.top(), viewport.height());
            for page in seen.into_iter().flatten() {
                let top = whole.top() + sheets.top(page);
                let (blocks, _) = blocks(ui, read, page, width(place.width()));
                for (index, block) in blocks.into_iter().enumerate() {
                    let at = pos2(left, top + block.top);
                    let at = Rect::from_min_size(at, block.lines.size());
                    if ui.is_rect_visible(at) {
                        is_clicked |= draw(ui, (page, index), at, block);
                    }
                }
            }
        });
        it.text.at.y = output.state.clamped_offset().y;
        if is_clicked {
            response.request_focus();
        }
        if response.has_focus() && self.window.by_key {
            widgets::paint_ring(ui, place.shrink(metrics::SPACE_4), metrics::RADIUS);
        }
    }
}

/// Draws a block that can be marked and copied. Gives whether it was clicked.
fn draw(ui: &mut Ui, key: (usize, usize), at: Rect, block: Block<'_>) -> bool {
    // Lines from right to left are laid out in the order that they are seen in, so a part of them
    // would be copied in the wrong order.
    let as_it_is = block.lines.text() == block.text;
    // A line can be a little longer than it says.
    let builder = UiBuilder::new()
        .id_salt(key)
        .max_rect(at.expand2(Vec2::X * metrics::LINE));
    let mut one = ui.new_child(builder);
    one.set_clip_rect(ui.clip_rect());
    let label = Label::new(block.lines).selectable(as_it_is);
    let response = one.put(at, label);
    if !as_it_is {
        let text = block.text.as_ref();
        one.ctx()
            .accesskit_node_builder(response.id, |node| node.set_value(text));
    }
    response.clicked()
}
