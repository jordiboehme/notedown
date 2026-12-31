use std::sync::Arc;

use egui::accesskit::{Live, Role};
use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Galley, Id, Margin, Pos2, Rect, Response, Sense,
    Stroke, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};

use super::focus::{id_of, id_of_row};
use super::{State, focus_ring, one_line, place, state_line, state_mark, whole_text};
use crate::bidi::{self, Start};
use crate::icons::{self, Icon};
use crate::{metrics, theme};

/// The second line of a [`settings_row`].
#[derive(Clone, Copy, Debug)]
pub enum Line<'a> {
    None,
    Text(&'a str),
    /// A result or a problem, with its mark.
    State(State, &'a str),
    /// A path. A long one is cut in the middle, the tooltip has all of it.
    Path(&'a str),
}

impl<'a> From<&'a str> for Line<'a> {
    fn from(text: &'a str) -> Self {
        if text.is_empty() {
            Self::None
        } else {
            Self::Text(text)
        }
    }
}

/// How many characters of a path are shown, and how many of them from its start and its end.
const PATH: usize = 60;
const PATH_START: usize = 24;
const PATH_END: usize = 33;

/// The path with "..." in its middle when it is long. `None` when it is shown as it is.
fn short_path(path: &str) -> Option<String> {
    let count = path.chars().count();
    (count > PATH).then(|| {
        let start: String = path.chars().take(PATH_START).collect();
        let end: String = path.chars().skip(count - PATH_END).collect();
        format!("{start}...{end}")
    })
}

/// A setting: its title, one line that explains it, and its control on the right.
///
/// `control` puts its parts side by side, from left to right. When the window is narrow or the text
/// large, the control goes below the text. Draw [`rule`] between two rows.
///
/// Two rows can have the same title. Rows of a list that gets shorter and longer, accounts for
/// example, stand in a [`keyed_row`] each, so that every row keeps its focus.
pub fn settings_row<'a, R>(
    ui: &mut Ui,
    title: &str,
    line: impl Into<Line<'a>>,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let line = line.into();
    let whole = ui.available_width();
    let id = id_of_row(ui, title);
    // The size of the control is known after it was drawn. When it is another one than the last
    // time, egui does this frame again before anybody sees it.
    let (known, again): (Vec2, bool) = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let left_over = whole - known.x - metrics::SPACE_16;
    let beside = left_over >= metrics::ROW_TEXT_MIN;
    let words = Words::new(ui, title, line, if beside { left_over } else { whole });

    let pad = metrics::SPACE_16;
    let height = if beside {
        let content = words.height.max(known.y) + pad + pad;
        content.max(match words.line {
            Some(_) => metrics::SETTING_ROW,
            None => metrics::SETTING_LINE,
        })
    } else {
        pad + words.height + metrics::SPACE_8 + known.y + pad
    };
    let (_, row) = ui.allocate_space(vec2(whole, height));
    let (text_top, place) = if beside {
        let top = row.center().y - known.y * 0.5;
        let place = pos2(row.right() - known.x, top);
        (row.center().y - words.height * 0.5, place)
    } else {
        let top = row.top() + pad;
        let below = top + words.height + metrics::SPACE_8;
        (top, pos2(row.left(), below))
    };
    words.show(ui, id, pos2(row.left(), text_top));

    // The control always gets the room of the whole row. So its size is the one it wants, and the
    // place it had the last time changes nothing.
    let builder = UiBuilder::new()
        .id_salt(id)
        .max_rect(Rect::from_min_size(place, vec2(whole, known.y)));
    let shown = ui.new_child(builder).horizontal(control);
    let size = shown.response.rect.size();
    let other = (size - known).abs().max_elem() > metrics::LINE;
    if other || again {
        ui.data_mut(|data| data.insert_temp(id, (size, other)));
    }
    // Once is enough. A control with a new size in every frame would double them all.
    if other && !again {
        ui.ctx()
            .request_discard("the control of a row has another size");
    }
    no_gap(ui);
    shown.inner
}

/// A row of a list, by its own `key`. Two of them can have the same title.
pub fn keyed_row<R>(ui: &mut Ui, key: impl egui::AsIdSalt, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shown = ui.push_id(key, add);
    no_gap(ui);
    shown.inner
}

/// Takes back the space that egui puts between two things. A row has its own room above and below.
fn no_gap(ui: &mut Ui) {
    ui.add_space(-ui.spacing().item_spacing.y);
}

/// The title of a row and the line below it, laid out but not drawn yet.
struct Words {
    title: (Arc<Galley>, String),
    line: Option<(Arc<Galley>, String)>,
    mark: Option<State>,
    /// The whole path, when only a part of it is shown.
    path: Option<String>,
    height: f32,
}

impl Words {
    fn new(ui: &Ui, title: &str, line: Line<'_>, width: f32) -> Self {
        let p = theme::palette(ui);
        let layout = |text: &str, start, font, colour, width| {
            let lines = bidi::some_lines(ui, text, start, font, colour, width, usize::MAX);
            (lines, text.to_owned())
        };
        let colour = if ui.is_enabled() { p.ink } else { p.muted };
        let title = layout(
            title,
            Start::AsWritten,
            metrics::body_medium(),
            colour,
            width,
        );
        let second = |text: &str| layout(text, Start::Left, metrics::secondary(), p.muted, width);
        let (mut mark, mut path) = (None, None);
        let line = match line {
            Line::None => None,
            Line::Text(text) => Some(second(text)),
            Line::State(state, text) => {
                mark = Some(state);
                let width = width - metrics::DOT - metrics::SPACE_8;
                Some(layout(
                    text,
                    Start::Left,
                    metrics::secondary(),
                    colour,
                    width,
                ))
            }
            Line::Path(whole) => Some(match short_path(whole) {
                Some(short) => {
                    path = Some(whole.to_owned());
                    second(&short)
                }
                None => second(whole),
            }),
        };
        let below = line
            .as_ref()
            .map_or(0.0, |(line, _)| metrics::SPACE_4 + line.size().y);
        Self {
            height: title.0.size().y + below,
            title,
            line,
            mark,
            path,
        }
    }

    fn show(self, ui: &mut Ui, id: Id, at: Pos2) {
        let size = vec2(ui.available_width(), self.height);
        let builder = UiBuilder::new()
            .id_salt(id.with("words"))
            .max_rect(Rect::from_min_size(at, size));
        let mut ui = ui.new_child(builder);
        ui.spacing_mut().item_spacing = vec2(metrics::SPACE_8, metrics::SPACE_4);
        bidi::label(&mut ui, self.title.0, &self.title.1);
        let Some(line) = self.line else { return };
        ui.horizontal_top(|ui| {
            if let Some(mark) = self.mark {
                state_mark(ui, mark);
            }
            let line = bidi::label(ui, line.0, &line.1);
            if let Some(path) = self.path {
                bidi::tooltip(line, &path, Start::Left);
            }
        });
    }
}

/// The line between two rows or two parts of a window.
pub fn rule(ui: &mut Ui) {
    let size = vec2(ui.available_width(), metrics::LINE);
    let (rect, _) = ui.allocate_exact_size(size, Sense::empty());
    let line = Stroke::new(metrics::LINE, theme::palette(ui).rule);
    ui.painter().hline(rect.x_range(), rect.center().y, line);
    no_gap(ui);
}

fn words(ui: &mut Ui, text: &str, font: FontId, colour: Color32) -> Response {
    bidi::sentence(ui, text, font, colour)
}

fn heading(ui: &mut Ui, text: &str, font: FontId, colour: Color32) {
    let response = words(ui, text, font, colour);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(text);
    });
}

/// The name of a page of the settings.
pub fn page_title(ui: &mut Ui, text: &str) {
    heading(ui, text, metrics::display(), theme::palette(ui).ink);
}

/// The name of a group of rows, in a sidebar or on a page.
pub fn group_name(ui: &mut Ui, text: &str) {
    heading(ui, text, metrics::small_medium(), theme::palette(ui).muted);
}

/// What explains the rows above it.
pub fn footer(ui: &mut Ui, text: &str) {
    words(ui, text, metrics::small(), theme::palette(ui).muted);
}

/// Text that VoiceOver reads out when it changes: "Logging in", then "Logged in as ...". `name` says
/// which text it is and stays the same, nobody sees it. Draw it with an empty text too: VoiceOver
/// has to know it before it changes.
pub fn live_text(ui: &mut Ui, name: &str, text: &str) {
    let id = id_of(ui, name);
    let colour = theme::palette(ui).muted;
    let width = ui.available_width();
    let font = metrics::secondary();
    let lines = bidi::some_lines(ui, text, Start::Left, font, colour, width, usize::MAX);
    let (_, rect) = ui.allocate_space(lines.size());
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.painter().galley(rect.min, lines, colour);
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
}

/// The same for a window whose words are all on the screen, but not in one text that stays. Nobody
/// sees it and it takes no room.
pub fn live_text_unseen(ui: &Ui, name: &str, text: &str) {
    let corner = Rect::from_min_size(ui.max_rect().min, Vec2::splat(metrics::LINE));
    let response = ui.interact(corner, id_of(ui, name), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
}

/// Something about the whole page, on top of it.
pub fn banner(ui: &mut Ui, state: State, text: &str) {
    banner_of(ui, state, &[text]);
}

/// The same with more than one thing to say, each in its own line.
pub fn banner_of(ui: &mut Ui, state: State, texts: &[&str]) {
    let p = theme::palette(ui);
    Frame::new()
        .fill(p.field)
        .stroke(Stroke::new(metrics::LINE, p.rule))
        .corner_radius(CornerRadius::same(metrics::RADIUS))
        .inner_margin(Margin::same(metrics::SPACE_12 as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            for text in texts {
                state_line(ui, state, text);
            }
        });
}

/// A place in a sidebar: its icon, its name, and a count when there is something new.
pub fn nav_row(
    ui: &mut Ui,
    icon: Icon,
    text: &str,
    count: Option<&str>,
    selected: bool,
) -> Response {
    let size = vec2(ui.available_width(), metrics::ROW);
    let (rect, response) = place(ui, text, size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        let name = match count {
            Some(count) => format!("{text}, {count}"),
            None => text.to_owned(),
        };
        WidgetInfo::labeled(Role::Button, enabled, name)
    });
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_selected(selected));

    let p = theme::palette(ui);
    let hovered = response.hovered();
    let ground = if response.is_pointer_button_down_on() {
        p.tint_pressed()
    } else if selected && hovered {
        p.tint_hover()
    } else if selected || hovered {
        p.tint
    } else {
        Color32::TRANSPARENT
    };
    let radius = CornerRadius::same(metrics::RADIUS);
    ui.painter().rect_filled(rect, radius, ground);
    let second = if ground == Color32::TRANSPARENT {
        p.muted
    } else {
        p.second_on_tint()
    };
    let first = if enabled { p.ink } else { p.muted };
    let icon_colour = if selected { first } else { second };
    let x = rect.left() + metrics::FIELD_PAD + metrics::ICON * 0.5;
    let at = pos2(x, rect.center().y);
    icons::paint(ui, icon, at, metrics::ICON, icon_colour);
    let mut free = rect;
    free.min.x = rect.left() + metrics::FIELD_PAD + metrics::ICON + metrics::SPACE_8;
    free.max.x = rect.right() - metrics::FIELD_PAD;
    if let Some(count) = count {
        let font = metrics::small_medium();
        let count = one_line(ui, count, font, second, free.width());
        let at = Align2::RIGHT_CENTER.align_size_within_rect(count.size(), free);
        ui.painter().galley(at.min, count, second);
        free.max.x = at.left() - metrics::SPACE_8;
    }
    let font = if selected {
        metrics::body_medium()
    } else {
        metrics::body()
    };
    let line = one_line(ui, text, font, first, free.width());
    let at = Align2::LEFT_CENTER.align_size_within_rect(line.size(), free);
    ui.painter().galley(at.min, line.clone(), first);
    focus_ring(ui, &response, rect, metrics::RADIUS);
    whole_text(response, &line, text)
}

#[cfg(test)]
mod tests {
    use super::short_path;

    #[test]
    fn a_long_path_is_cut_in_the_middle() {
        assert_eq!(short_path(&"a".repeat(60)), None);
        let folders = "Notizen und Bücher/".repeat(4);
        let path = format!("/Users/müller/{folders}Markdown");
        let short = short_path(&path).unwrap();
        assert_eq!(short.chars().count(), 24 + 3 + 33);
        let (start, end) = short.split_once("...").unwrap();
        assert!(path.starts_with(start) && path.ends_with(end), "{short}");
        assert!(short.ends_with("/Markdown"), "{short}");
    }
}
