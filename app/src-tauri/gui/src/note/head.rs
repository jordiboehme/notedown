//! The buttons in the head of the note: the zoom, "Save Markdown..." and the menu "More" with "Save as
//! PDF...". In a narrow window they go into that menu, one after the other, so that the title and its
//! folder keep their room. "Info" stands behind them and is the last one that goes.

use egui::{Align, Layout, Pos2, Rect, Ui, UiBuilder};
use notedown_app_core::review::pdf;
use notedown_app_core::save_markdown;
use notedown_app_model::actions::Item;
use notedown_app_model::note_scroll::{ZOOMS, Zoom};

use super::PERCENT;
use crate::icons::Icon;
use crate::library::{Action, Frame, INFO, Part};
use crate::widgets::{Button, ContextMenu, Kind, MenuEntry, MenuStep, OpenedBy};
use crate::{metrics, widgets};

const SAVE: &str = save_markdown::MENU_TEXT;
const MORE: &str = "More";
const IN: &str = "Zoom In";
const OUT: &str = "Zoom Out";
const FIT_WIDTH: &str = "Fit Width";

/// Which buttons stand in the head, beside the menu. The others are in it.
pub(crate) struct Head {
    zoom: bool,
    save: bool,
    pub(crate) info: bool,
    zoom_now: f32,
}

/// What an entry of the menu does.
#[derive(Clone, Copy)]
enum Does {
    Zoom(Zoom),
    Save,
    Pdf,
    Info,
}

/// The open menu.
pub(super) struct More {
    at: Pos2,
    opened: Option<OpenedBy>,
}

impl Head {
    pub(crate) fn width(&self, ui: &Ui) -> f32 {
        let gap = metrics::SPACE_8;
        let zoom = self.zoom.then(|| zoom_width(ui, self.zoom_now));
        let more = Some(Button::new(MORE, Kind::Quiet).width(ui));
        let save = self.save.then(|| Button::new(SAVE, Kind::Plain).width(ui));
        // The button that closes the note is as near to it as the buttons of the zoom are to each other.
        let nearer = metrics::SPACE_8 - metrics::SPACE_4;
        let info = self.info.then_some(metrics::CONTROL - nearer);
        let all = [zoom, more, save, info].into_iter().flatten();
        all.reduce(|before, width| before + gap + width)
            .unwrap_or_default()
    }
}

/// Whether the zoom can go on in both ways: out and in.
fn ways(zoom: f32) -> (bool, bool) {
    (zoom > ZOOMS[0], zoom < ZOOMS[ZOOMS.len() - 1])
}

fn percent(zoom: f32) -> String {
    format!("{:.0}%", zoom * PERCENT)
}

/// How wide the three buttons of the zoom are.
pub(super) fn zoom_width(ui: &Ui, zoom: f32) -> f32 {
    let icon = metrics::CONTROL + metrics::SPACE_4;
    icon + Button::new(&percent(zoom), Kind::Quiet).width(ui) + icon
}

/// The three buttons of the zoom in the row `ui`. They stand close together. `whole` says what 100
/// percent is there, because it is not the size of the paper.
pub(super) fn zoom_buttons(ui: &mut Ui, zoom: f32, is_there: bool, whole: &str) -> Option<Zoom> {
    let (out, further) = ways(zoom);
    let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, metrics::SPACE_4);
    let mut pressed = None;
    let mut one = |ui: &mut Ui, button: Button<'_>, is_on: bool, by: Zoom| {
        let button = ui.add_enabled_ui(is_there && is_on, |ui| button.show(ui));
        if button.inner.clicked() {
            pressed = Some(by);
        }
        button.inner
    };
    let icon = |name, icon| Button::new(name, Kind::Plain).icon(icon);
    one(ui, icon(OUT, Icon::ZoomOut), out, Zoom::Out);
    let text = percent(zoom);
    let button = Button::new(&text, Kind::Quiet).id("percent");
    let actual = one(ui, button, out, Zoom::Actual);
    ui.ctx().accesskit_node_builder(actual.id, |node| {
        node.set_label(whole);
        node.set_value(text.as_str());
    });
    actual.on_hover_text(whole);
    ui.spacing_mut().item_spacing.x = gap;
    one(ui, icon(IN, Icon::ZoomIn), further, Zoom::In);
    pressed
}

impl Frame<'_> {
    /// What of the buttons has room in `width`, beside a title that is `title` wide. The last folder of
    /// the path needs `folder`.
    pub(crate) fn note_head(&self, ui: &Ui, width: f32, title: f32, folder: Option<f32>) -> Head {
        // While the note opens the zoom has its room already, so that no button changes its place when
        // the pages come. After an error it keeps it: the user can try again.
        let note = self.library.note();
        let has_zoom = note.is_none_or(|note| note.text().is_none() || note.count() > 0);
        let head = |zoom, save, info| Head {
            zoom: zoom && has_zoom,
            save,
            info,
            zoom_now: self.window.note.zoom(),
        };
        let short = title.min(metrics::NOTE_TITLE_MIN);
        let fits = |head: &Head, words: f32| words + metrics::SPACE_12 + head.width(ui) <= width;
        // To save is also in the menu of the row, so it goes first. The folder is nowhere else.
        let all = head(true, true, true);
        if fits(&all, folder.map_or(short, |folder| title + folder)) {
            return all;
        }
        let mut fewer = [head(true, false, true), head(false, false, true)].into_iter();
        let fewer = fewer.find(|head| fits(head, short));
        fewer.unwrap_or_else(|| head(false, false, false))
    }

    pub(crate) fn note_buttons(&mut self, ui: &mut Ui, place: Rect, head: &Head) {
        let mut part = self.part(ui, "note buttons", place);
        part.set_clip_rect(place.expand(metrics::SPACE_6));
        let layout = Layout::left_to_right(Align::Center);
        let mut row = part.new_child(UiBuilder::new().max_rect(place).layout(layout));
        row.spacing_mut().item_spacing.x = metrics::SPACE_8;
        let zoom = self.window.note.zoom();
        let has_pages = self.library.note().is_some_and(|note| note.count() > 0);
        if head.zoom && !has_pages {
            row.add_space(zoom_width(&row, zoom) + metrics::SPACE_8);
        } else if head.zoom
            && let Some(by) = zoom_buttons(&mut row, zoom, self.shows_pages(), FIT_WIDTH)
        {
            self.zoom_note(by);
        }
        self.more(&mut row, head);
        if head.save {
            let is_on = self.library.note_to_save().is_some();
            let button = Button::new(SAVE, Kind::Plain);
            let save = row.add_enabled_ui(is_on, |ui| button.show(ui)).inner;
            if save.clicked() {
                self.save_markdown();
            }
            if let Some(why) = self.library.why_not_saved() {
                save.on_disabled_hover_text(why);
            }
        }
    }

    /// Whether a page is there that can be zoomed.
    fn shows_pages(&self) -> bool {
        let it = &self.window.note;
        let has_pages = self.library.note().is_some_and(|note| note.count() > 0);
        has_pages && (it.is_split || it.shows == super::Side::Pages)
    }

    fn save_markdown(&mut self) {
        self.save(self.library.note_to_save(), Action::SaveMarkdown);
    }

    fn save_pdf(&mut self) {
        self.save(self.library.note_for_pdf(), Action::SavePdf);
    }

    fn save(&mut self, note: Option<Item>, action: fn(Item) -> Action) {
        if let Some(mut item) = note {
            self.commands.files.extend(self.work.look_up(&mut item));
            self.commands.app.push(action(item));
            self.acted = true;
        }
    }

    /// The menu with what has no room in the head.
    fn more(&mut self, ui: &mut Ui, head: &Head) {
        let button = Button::new(MORE, Kind::Quiet).show(ui);
        let id = button.id.with("menu");
        let is_open = self.window.note.more.is_some();
        ui.ctx().accesskit_node_builder(button.id, |node| {
            node.set_has_popup(egui::accesskit::HasPopup::Menu);
            node.set_expanded(is_open);
        });
        if button.clicked() && !is_open {
            let by_key = button.has_focus() && self.window.by_key;
            self.window.note.more = Some(More {
                at: button.rect.left_bottom() + egui::vec2(0.0, metrics::SPACE_4),
                opened: Some(if by_key {
                    OpenedBy::Keys
                } else {
                    OpenedBy::Pointer
                }),
            });
        }
        let has_pages = self.library.note().is_some_and(|note| note.count() > 0);
        let has_zoom = has_pages && !head.zoom;
        let is_there = self.shows_pages();
        let (out, further) = ways(self.window.note.zoom());
        let can_save = self.library.note_to_save().is_some();
        let no_text = self.library.why_not_saved();
        let no_pdf = self.library.why_no_pdf();
        if !head.info {
            self.info_stays_below(&button);
        }
        let Some(more) = &mut self.window.note.more else {
            return;
        };
        let entry = |text, is_on: bool, keys| MenuEntry {
            keys: is_on.then_some(keys),
            is_on,
            ..MenuEntry::new(text)
        };
        let mut entries = Vec::new();
        let mut does = Vec::new();
        if has_zoom {
            entries.push(entry(IN, is_there && further, "Cmd+Plus"));
            entries.push(entry(OUT, is_there && out, "Cmd+Minus"));
            entries.push(entry(FIT_WIDTH, is_there && out, "Cmd+0"));
            does.extend([Zoom::In, Zoom::Out, Zoom::Actual].map(Does::Zoom));
        }
        if !head.save {
            entries.push(MenuEntry {
                is_on: can_save,
                why_off: no_text,
                is_apart: has_zoom,
                ..MenuEntry::new(SAVE)
            });
            does.push(Does::Save);
        }
        entries.push(MenuEntry {
            is_on: no_pdf.is_none(),
            why_off: no_pdf,
            ..MenuEntry::new(pdf::MENU_TEXT)
        });
        does.push(Does::Pdf);
        if !head.info {
            entries.push(MenuEntry::new(INFO));
            does.push(Does::Info);
        }
        let menu = ContextMenu {
            id,
            layer: ui.layer_id(),
            at: more.at,
            name: MORE,
            entries: &entries,
        };
        let step = menu.show(ui.ctx(), more.opened.take());
        if step == MenuStep::Stays {
            return;
        }
        self.window.note.more = None;
        let is_click = ui.input(|input| input.pointer.any_click());
        if step != MenuStep::Closed || !is_click {
            if self.window.by_key {
                ui.memory_mut(|memory| memory.request_focus(button.id));
            } else {
                self.window.wants = Some(Part::Note);
            }
        }
        match step {
            MenuStep::Chosen(entry) => match does[entry] {
                Does::Zoom(by) => self.zoom_note(by),
                Does::Save => self.save_markdown(),
                Does::Pdf => self.save_pdf(),
                Does::Info => self.info_below(&button),
            },
            MenuStep::Closed | MenuStep::Stays => {}
        }
        widgets::look_again(ui.ctx());
    }
}
