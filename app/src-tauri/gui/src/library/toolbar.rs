//! The bars on top of the list and of the note: the title or the path, sorting and the search field.

use egui::accesskit::Role;
use egui::{Align2, CornerRadius, FontId, Id, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use notedown_app_model::actions::Action as Do;
use notedown_app_model::library::Library;
use notedown_app_model::place::{At, PathView};
use notedown_app_model::search::{LONGEST, Scope};
use notedown_app_model::sort::sort_menu;

use super::{Frame, Places, put};
use crate::bidi::{Start, tooltip};
use crate::icons::{self, Icon};
use crate::widgets::{self, Button, Kind, TextField, icon_button};
use crate::{metrics, theme};

impl Frame<'_> {
    /// The table over the whole width: its bar, its heads and its rows.
    pub(super) fn wide_list(&mut self, ui: &mut Ui, place: Rect) {
        let bar = place.with_max_y(place.top() + metrics::TOP_BAR);
        let field = self.search_place(bar);
        let left = bar.left() + metrics::SPACE_20;
        let mut words =
            Rect::from_x_y_ranges(left..=field.left() - metrics::SPACE_16, bar.y_range());
        if let Some(on) = self.library.list().mark_all {
            let mut part = self.part(ui, "seen", bar.with_max_x(field.left() - metrics::SPACE_12));
            words.max.x = self.mark_all(&mut part, on) - metrics::SPACE_12;
        }
        let above_buttons = bar.with_max_x(field.left() - metrics::SPACE_12);
        let is_folder = matches!(self.library.place().at(), At::Folder(_));
        if self.shows_bin() {
            let mut part = self.part(ui, "bin", above_buttons);
            words.max.x = self.bin_buttons(&mut part, above_buttons) - metrics::SPACE_12;
        } else if is_folder && !self.is_searching() {
            let mut part = self.part(ui, "files", above_buttons);
            words.max.x = self.folder_buttons(&mut part, above_buttons) - metrics::SPACE_12;
        }
        // The results from everywhere are not of the folder.
        let search = self.library.search();
        let is_everywhere = search.is_on && search.scope == Scope::Everywhere;
        if is_folder && !is_everywhere {
            let path = self.library.place().path();
            self.path(ui, words, &path, metrics::title());
        } else {
            let title = self.library.list().title;
            heading(
                ui,
                words,
                &title,
                metrics::title(),
                self.root.with("title"),
                &title,
            );
        }
        self.search_field(ui, field);
        self.under(ui, bar);
        let mut below = place.with_min_y(bar.bottom());
        if self.is_searching() {
            let line = below.with_max_y(below.top() + metrics::SCOPE_BAR);
            self.busy(ui, line.with_max_x(line.right() - metrics::SPACE_20));
            below.min.y = self.scope_bar(ui, below, metrics::SPACE_20);
        } else if self.library.list().instead.is_none() {
            let heads = below.with_max_y(below.top() + metrics::TABLE_HEAD);
            self.heads(ui, heads);
            below.min.y = heads.bottom();
        }
        below.min.y = self.list_error(ui, below);
        if self.shows_bin() {
            below.min.y = self.empty_question(ui, below);
        }
        if self.library.list().instead.is_none() {
            below.min.y += metrics::SPACE_6;
        }
        self.list(ui, below);
    }

    /// "New Folder" and "Add Files..." at the right end of `place`. Gives where they begin.
    fn folder_buttons(&mut self, ui: &mut Ui, place: Rect) -> f32 {
        let can = self.library.can();
        let all = [Do::NewFolder, Do::AddFiles];
        let buttons = all.map(|action| (action.text(), can.contains(&action)));
        let (left, pressed) = button_row(ui, place, &buttons);
        match pressed {
            Some(0) => self.new_folder(ui.ctx()),
            Some(_) => self.add_files(),
            None => {}
        }
        left
    }

    /// The cards beside the note. Without the sidebar the title is right of the buttons of macOS, in one
    /// line with the path. The buttons go into a line below when the title needs their room.
    pub(super) fn narrow_list(&mut self, ui: &mut Ui, place: Rect, is_first: bool) {
        let bar = place.with_max_y(place.top() + metrics::TOP_BAR);
        let view = self.library.list();
        let end = bar.right() - metrics::SPACE_8;
        let mut left = bar.left() + metrics::SPACE_16;
        let mut buttons = bar;
        if is_first {
            left = self.fold_button(ui, bar, false) + metrics::SPACE_12;
            let quiet = |text| Button::new(text, Kind::Quiet).width(ui);
            let seen = view.mark_all.map_or(0.0, |_| quiet(MARK_ALL));
            let title = widgets::width_of(ui, &view.title, metrics::title());
            let wide = left + title + metrics::SPACE_8 + seen + quiet(SORT);
            if !self.is_searching() && wide > end {
                buttons = Rect::from_x_y_ranges(
                    bar.x_range(),
                    bar.bottom()..=bar.bottom() + metrics::CONTROL + metrics::SPACE_4,
                );
            }
        }
        let is_below = buttons != bar;
        // The results have their own order.
        let mut right = if self.is_searching() {
            let mut busy = bar.with_max_x(end - metrics::SPACE_8);
            let is_beside_scope = self.has_room_for_busy(ui, bar.width());
            if is_beside_scope {
                busy = busy.with_min_y(bar.bottom());
                busy.max.y = bar.bottom() + metrics::SCOPE_BAR;
            }
            let left = self.busy(ui, busy);
            if is_beside_scope { end } else { left }
        } else {
            let mut part = self.part(ui, "sort", buttons.with_max_x(end));
            self.sort_button(&mut part)
        };
        if let Some(on) = view.mark_all {
            let mut part = self.part(ui, "seen", buttons.with_max_x(right));
            right = self.mark_all(&mut part, on);
        }
        let right = if is_below { end } else { right };
        let words = bar.with_min_x(left).with_max_x(right - metrics::SPACE_8);
        heading(
            ui,
            words,
            &view.title,
            metrics::title(),
            self.root.with("list title"),
            &view.title,
        );
        let mut below = place.with_min_y(buttons.bottom());
        if self.is_searching() {
            self.under(ui, bar);
            below.min.y = self.scope_bar(ui, below, metrics::SPACE_16);
        }
        below.min.y = self.list_error(ui, below);
        self.list(ui, below);
    }

    /// The bar of the open note.
    pub(crate) fn note_bar(&mut self, ui: &mut Ui, bar: Rect, places: Places) {
        let mut left = bar.left() + metrics::SPACE_20;
        let is_first = places.sidebar.is_none() && places.list.is_none();
        if is_first || self.window.unfolded {
            // With the sidebar there the buttons of macOS stand on it.
            let part = if is_first {
                bar
            } else {
                bar.translate(vec2(metrics::SPACE_12 - metrics::WINDOW_BUTTONS_W, 0.0))
            };
            left = self.fold_button(ui, part, self.window.unfolded) + metrics::SPACE_8;
        }
        let search = self.search_place(bar);
        let close = Rect::from_min_max(
            pos2(
                search.left() - metrics::SPACE_8 - metrics::CONTROL,
                search.top(),
            ),
            pos2(search.left() - metrics::SPACE_8, search.bottom()),
        );
        let mut path = self.library.place().path();
        if let (Some(last), Some(title)) = (path.parts.last_mut(), self.library.note_title()) {
            last.label = title;
        }
        let title = path.parts.last().map_or("", |part| part.label.as_str());
        let title = widgets::width_of(ui, title, metrics::body_strong());
        let right = close.left() - metrics::SPACE_8;
        let head = self.note_head(ui, right - left, title, folder_width(ui, &path));
        let buttons = bar.with_max_x(right).with_min_x(right - head.width(ui));
        let words = Rect::from_x_y_ranges(left..=buttons.left() - metrics::SPACE_12, bar.y_range());
        self.path(ui, words, &path, metrics::body_strong());
        self.note_buttons(ui, buttons, &head);
        if head.info {
            let beside = vec2(-metrics::CONTROL - metrics::SPACE_4, 0.0);
            self.info_button(ui, close.translate(beside));
        }
        let mut part = self.part(ui, "close", close);
        if icon_button(&mut part, Icon::Close, "Close").clicked() {
            self.act(Library::close_note);
        }
    }

    pub(super) fn search_place(&self, bar: Rect) -> Rect {
        let size = vec2(metrics::search_width(bar.width()), metrics::CONTROL);
        let right = pos2(bar.right() - metrics::SPACE_16, bar.center().y);
        Align2::RIGHT_CENTER.anchor_size(right, size)
    }

    pub(super) fn search_field(&mut self, ui: &mut Ui, place: Rect) {
        let mut part = self.part(ui, "search", place);
        // The ring of the focus is around the field.
        part.set_clip_rect(place.expand(metrics::SPACE_6));
        let mut text = self.library.search().text.to_owned();
        let field = TextField::new("Search", &mut text)
            .hint("Search")
            .icon(Icon::Search)
            .longest(LONGEST)
            .width(place.width());
        let response = field.show(&mut part);
        if response.changed() {
            self.act(|library| library.search_for(&text));
        }
        self.window.search_id = Some(response.id);
        part.ctx()
            .accesskit_node_builder(response.id, |node| node.set_role(Role::SearchInput));
    }

    /// Brings the folded columns back or folds them again. Gives where it ends.
    fn fold_button(&mut self, ui: &mut Ui, bar: Rect, unfolded: bool) -> f32 {
        let left = bar.left() + metrics::WINDOW_BUTTONS_W;
        let size = vec2(metrics::CONTROL, metrics::CONTROL);
        let place = Align2::LEFT_CENTER.anchor_size(pos2(left, bar.center().y), size);
        let mut part = self.part(ui, "fold", place);
        part.set_clip_rect(place.expand(metrics::SPACE_6));
        let text = if unfolded {
            "Hide Sidebar"
        } else {
            "Show Sidebar"
        };
        let button = Button::new(text, Kind::Plain).id("fold");
        if button.icon(Icon::PanelLeft).show(&mut part).clicked() {
            self.window.unfolded = !unfolded;
            self.acted = true;
        }
        place.right()
    }

    /// At the right edge of `ui`. Gives where it begins.
    fn mark_all(&mut self, ui: &mut Ui, on: bool) -> f32 {
        let button = at_right(ui, |ui| {
            let button = Button::new(MARK_ALL, Kind::Quiet);
            ui.add_enabled_ui(on, |ui| button.show(ui)).inner
        });
        if button.clicked() {
            self.act(Library::mark_all_seen);
        }
        button.rect.left()
    }

    /// At the right edge of `ui`. Gives where it begins.
    fn sort_button(&mut self, ui: &mut Ui) -> f32 {
        let items = sort_menu(self.library.kind(), self.library.sort());
        let texts: Vec<_> = items.iter().map(|item| item.text).collect();
        let ticks: Vec<_> = items.iter().map(|item| item.ticked).collect();
        let (chosen, left) = at_right(ui, |ui| {
            let chosen = widgets::quiet_menu(ui, SORT, &texts, &ticks);
            (chosen, ui.min_rect().left())
        });
        if let Some(item) = chosen.and_then(|chosen| items.get(chosen)) {
            let sort = item.sort;
            self.act(|library| library.set_sort(sort));
        }
        left
    }

    /// The path in `place`, cut on the left when it is long. The last part is the name. When not even
    /// the folder beside it has room, that one is cut.
    fn path(&mut self, ui: &mut Ui, place: Rect, path: &PathView, last: FontId) {
        let mut part = self.part(ui, "path", place);
        part.set_clip_rect(place.expand(metrics::SPACE_6));
        let Some((name, folders)) = path.parts.split_last() else {
            return;
        };
        let p = theme::palette(ui);
        let id = self.root.with("path");
        let whole = part.interact(place, id, Sense::hover());
        whole.widget_info(|| WidgetInfo::labeled(Role::Group, true, "Path"));
        part.ctx()
            .accesskit_node_builder(id, |node| node.set_value(path.full.as_str()));

        let (pad, between) = (metrics::SPACE_4, BETWEEN);
        let font = metrics::secondary();
        let name_width = widgets::width_of(&part, &name.label, last.clone());
        let mut widths: Vec<f32> = folders
            .iter()
            .map(|folder| part_width(&part, &folder.label))
            .collect();
        // From the right, as many folders as there is room for.
        let dots = part_width(&part, DOTS);
        let mut room = place.width() - name_width;
        let mut first = folders.len();
        while first > 0 {
            let more = if first > 1 { dots } else { 0.0 };
            if widths[first - 1] + more > room {
                break;
            }
            first -= 1;
            room -= widths[first];
        }
        // The folder beside the name says the most, so it is cut and not left out.
        let is_last_cut = first > 0 && first == folders.len() && {
            let room = room - if first > 1 { dots } else { 0.0 };
            let there = room - between >= metrics::PATH_PART_MIN;
            if there {
                first -= 1;
                widths[first] = room;
            }
            there
        };
        let is_cut = first > 0 || is_last_cut || name_width > place.width();
        // The name needs the room more than the dots.
        let has_dots = first > 0 && name_width + dots <= place.width();

        let painter = part.painter().clone();
        let mut x = place.left();
        let chevron = |ui: &Ui, x: f32| {
            let at = pos2(x + pad + metrics::ICON_SMALL * 0.5, place.center().y);
            icons::paint(ui, Icon::ChevronRight, at, metrics::ICON_SMALL, p.muted);
        };
        let left = Align2::LEFT_CENTER;
        if has_dots {
            let at = place.with_min_x(x).with_max_x(x + dots);
            put(&part, &painter, DOTS, font.clone(), p.muted, at, left);
            chevron(&part, x + dots - between);
            x += dots;
        }
        let mut shown = None;
        for (folder, width) in folders.iter().zip(&widths).skip(first) {
            let words = Rect::from_min_size(
                pos2(x, place.center().y - metrics::SPACE_12),
                vec2(width - between, metrics::SPACE_24),
            );
            let button = words.expand2(vec2(pad, 0.0));
            let salt = folder.path.as_deref().unwrap_or_default();
            let builder = UiBuilder::new().id_salt(salt).max_rect(button);
            let mut one = part.new_child(builder);
            let (_, response) = widgets::place(&mut one, "folder", button.size(), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, folder.label.as_str()));
            let hovered = response.hovered();
            if hovered {
                let radius = CornerRadius::same(metrics::RADIUS_INNER);
                painter.rect_filled(button, radius, p.tint);
            }
            let colour = if hovered { p.ink } else { p.muted };
            let label = folder.label.as_str();
            let (_, line) = put(&part, &painter, label, font.clone(), colour, words, left);
            widgets::focus_ring(&part, &response, button, metrics::RADIUS_INNER);
            if response.clicked() {
                shown.clone_from(&folder.path);
            }
            widgets::whole_text(response, &line, label);
            chevron(&part, words.right());
            x += width;
        }
        let name_at = place.with_min_x(x);
        heading(
            &mut part,
            name_at,
            &name.label,
            last,
            self.root.with("title"),
            &path.full,
        );
        if is_cut {
            tooltip(whole, &path.full, Start::Left);
        }
        if let Some(folder) = shown {
            self.act(|library| library.open_part(&folder));
        }
    }
}

const DOTS: &str = "...";
/// The arrow between two parts of the path, with its room.
const BETWEEN: f32 = metrics::SPACE_4 + metrics::ICON_SMALL + metrics::SPACE_4;

/// How wide a folder of the path is with the arrow behind it.
fn part_width(ui: &Ui, label: &str) -> f32 {
    widgets::width_of(ui, label, metrics::secondary()) + BETWEEN
}

/// The room that the last folder of the path needs before the name. A long one can be cut a little.
fn folder_width(ui: &Ui, path: &PathView) -> Option<f32> {
    let (_, folders) = path.parts.split_last()?;
    let (folder, others) = folders.split_last()?;
    let folder = part_width(ui, &folder.label).min(metrics::NOTE_TITLE_MIN);
    let dots = if others.is_empty() {
        0.0
    } else {
        part_width(ui, DOTS)
    };
    Some(folder + dots)
}

const MARK_ALL: &str = "Mark All as Seen";
const SORT: &str = "Sort";

/// Buttons with their text and whether they are on, at the right end of `place`. The first one is on the
/// left, also for Tab. Gives where they begin and which one was pressed.
pub(super) fn button_row(
    ui: &mut Ui,
    place: Rect,
    buttons: &[(&str, bool)],
) -> (f32, Option<usize>) {
    let widths = buttons
        .iter()
        .map(|(text, _)| Button::new(text, Kind::Plain).width(ui));
    let gaps = buttons.len().saturating_sub(1) as f32 * metrics::SPACE_8;
    let left = place.right() - widths.sum::<f32>() - gaps;
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let builder = UiBuilder::new()
        .max_rect(place.with_min_x(left))
        .layout(layout);
    let mut row = ui.new_child(builder);
    row.spacing_mut().item_spacing.x = metrics::SPACE_8;
    let mut pressed = None;
    for (at, (text, is_on)) in buttons.iter().enumerate() {
        let button = Button::new(text, Kind::Plain);
        if row
            .add_enabled_ui(*is_on, |ui| button.show(ui))
            .inner
            .clicked()
        {
            pressed = Some(at);
        }
    }
    (left, pressed)
}

/// Draws something at the right end of the line `ui`, in the middle of its height.
fn at_right<R>(ui: &mut Ui, draw: impl FnOnce(&mut Ui) -> R) -> R {
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    let builder = UiBuilder::new().max_rect(ui.max_rect()).layout(layout);
    draw(&mut ui.new_child(builder))
}

/// The name of the list or of the note. `cut` is what shows as a whole when the name has no room.
fn heading(ui: &mut Ui, place: Rect, text: &str, font: FontId, id: Id, cut: &str) {
    let painter = ui.painter_at(place);
    let colour = theme::palette(ui).ink;
    let left = Align2::LEFT_CENTER;
    let (at, line) = put(ui, &painter, text, font, colour, place, left);
    let response = ui.interact(at, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, text));
    if line.elided {
        tooltip(response, cut, Start::Left);
    }
}
