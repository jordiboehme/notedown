use egui::accesskit::{HasPopup, Role};
use egui::{
    Align2, Color32, CornerRadius, Event, EventFilter, FocusDirection, Id, Key, Modifiers, Popup,
    PopupCloseBehavior, PopupKind, Rect, Response, ScrollArea, Sense, SetOpenCommand, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};

use super::focus::{bring_into_view, id_of};
use super::{Button, Kind, focus_ring, one_line, place, press_area, room, whole_text, width_of};
use crate::bidi::{Start, tooltip};
use crate::icons::{self, Icon};
use crate::{metrics, theme};

/// Shows the chosen one of `options` and a list to choose another one.
///
/// Space, Return and the arrows up and down open the list. In the list the arrows, Home and End
/// move, Space and Return choose, Escape and Tab close it and change nothing.
///
/// `chosen` can be beyond `options`, for a value that this version does not know. Then nothing is
/// shown as chosen until somebody chooses.
pub fn drop_down(ui: &mut Ui, name: &str, chosen: &mut usize, options: &[&str]) -> Response {
    let widest = options
        .iter()
        .map(|option| width_of(ui, option, metrics::button()))
        .fold(0.0, f32::max);
    let text = options.get(*chosen).copied().unwrap_or_default();
    let list_width = menu_width(ui, options, true) + frame_width(ui);
    let mut response = opener(ui, name, text, Some(text), widest, list_width);
    if let Some(choice) = list(&response, name, options, Ticks::One(*chosen))
        && choice != *chosen
    {
        *chosen = choice;
        response.mark_changed();
    }
    response
}

/// A button that opens a list of things to do. Gives the one that was chosen. The keys are the ones
/// of [`drop_down`]. `name` stays the same when the text changes, VoiceOver reads the text.
#[must_use = "the entry that was chosen"]
pub fn menu_button(ui: &mut Ui, name: &str, text: &str, entries: &[&str]) -> Option<usize> {
    let width = width_of(ui, text, metrics::button());
    let response = opener(ui, name, text, None, width, 0.0);
    list(&response, text, entries, Ticks::None)
}

/// Like [`menu_button`], with only an icon. The text is its tooltip and its name for VoiceOver.
#[must_use = "the entry that was chosen"]
pub fn icon_menu_button(
    ui: &mut Ui,
    icon: Icon,
    name: &str,
    text: &str,
    entries: &[&str],
) -> Option<usize> {
    let button = Button::new(text, Kind::Plain).id(name).icon(icon);
    let response = button.show(ui);
    tell_popup(&response, HasPopup::Menu);
    list(&response, text, entries, Ticks::None)
}

/// A small button beside a title that opens a list. `ticks` says for each entry whether it holds now.
#[must_use = "the entry that was chosen"]
pub(crate) fn quiet_menu(
    ui: &mut Ui,
    name: &str,
    entries: &[&str],
    ticks: &[bool],
) -> Option<usize> {
    let response = Button::new(name, Kind::Quiet).show(ui);
    tell_popup(&response, HasPopup::Menu);
    list(&response, name, entries, Ticks::Each(ticks))
}

/// Whether a menu is asked for with the pointer: a right click, or a click with Ctrl as everywhere on
/// a Mac.
pub(crate) fn right_clicked(target: &Response) -> bool {
    let ctrl = || target.ctx.input(|input| input.modifiers.ctrl);
    target.secondary_clicked() || (target.clicked() && ctrl())
}

/// The menu that a right click on `target` opens under the pointer. `None` while nothing was chosen.
/// Leave the menu out when it has nothing to do.
pub(crate) fn right_click_menu(target: &Response, name: &str, entries: &[&str]) -> Option<usize> {
    match right_click_menu_at(target, name, entries, None)? {
        MenuStep::Chosen(entry) => Some(entry),
        MenuStep::Stays | MenuStep::Closed => None,
    }
}

/// The same menu, which a key opens too: `by_key` is where. `None` while it is not there.
pub(crate) fn right_click_menu_at(
    target: &Response,
    name: &str,
    entries: &[&str],
    by_key: Option<egui::Pos2>,
) -> Option<MenuStep> {
    let ctx = &target.ctx;
    let id = target.id.with("right click");
    let opened = if right_clicked(target) {
        let at = ctx.input(|input| input.pointer.interact_pos());
        Some((at.unwrap_or(target.rect.center()), OpenedBy::Pointer))
    } else {
        by_key.map(|at| (at, OpenedBy::Keys))
    };
    if let Some((at, _)) = opened {
        ctx.data_mut(|data| data.insert_temp(id, at));
    } else if !Popup::is_id_open(ctx, id) {
        return None;
    }
    let at = ctx.data(|data| data.get_temp::<egui::Pos2>(id))?;
    let entries: Vec<_> = entries.iter().map(|text| MenuEntry::new(text)).collect();
    let menu = ContextMenu {
        id,
        layer: target.layer_id,
        at,
        name,
        entries: &entries,
    };
    Some(menu.show(ctx, opened.map(|(_, by)| by)))
}

/// An entry of a menu.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MenuEntry<'a> {
    pub text: &'a str,
    /// The keys that do the same without the menu.
    pub keys: Option<&'static str>,
    /// One that is off does nothing, and the keys leave it out.
    pub is_on: bool,
    /// Why it is off, as its tooltip.
    pub why_off: Option<&'a str>,
    /// A line parts it from the entry above it.
    pub is_apart: bool,
}

impl<'a> MenuEntry<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            text,
            keys: None,
            is_on: true,
            why_off: None,
            is_apart: false,
        }
    }
}

/// How a menu was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenedBy {
    /// Nothing is marked before the pointer moves onto an entry, or an arrow goes to one.
    Pointer,
    /// The first entry is marked.
    Keys,
}

/// What happened to a [`ContextMenu`] in this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuStep {
    Stays,
    Closed,
    Chosen(usize),
}

/// A menu with its corner at `at`, for what can change or go while it is open: the caller keeps what it
/// is about.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ContextMenu<'a> {
    pub id: Id,
    pub layer: egui::LayerId,
    pub at: egui::Pos2,
    /// For VoiceOver.
    pub name: &'a str,
    pub entries: &'a [MenuEntry<'a>],
}

impl ContextMenu<'_> {
    /// Call it with `opened` in the frame that opens it, and then until it is not [`MenuStep::Stays`].
    pub(crate) fn show(self, ctx: &egui::Context, opened: Option<OpenedBy>) -> MenuStep {
        let id = self.id;
        if opened.is_some() {
            Popup::open_id(ctx, id);
        } else if !Popup::is_id_open(ctx, id) {
            return MenuStep::Closed;
        }
        let first = (0..self.entries.len())
            .find(|entry| opened == Some(OpenedBy::Keys) && self.entries[*entry].is_on);
        // Until an entry is marked the focus is on the menu, so that the keys are for it.
        let itself = id.with("itself");
        let shown = Popup::new(id, ctx.clone(), self.at, self.layer)
            .kind(PopupKind::Popup)
            .open_memory(None)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .accessible_name(self.name)
            .show(|ui| {
                let response =
                    ui.interact(ui.max_rect(), itself, Sense::focusable_noninteractive());
                response.widget_info(|| WidgetInfo::labeled(Role::Menu, true, self.name));
                if response.has_focus() {
                    ui.memory_mut(|memory| memory.set_focus_lock_filter(itself, ALL_KEYS));
                }
                rows(ui, id, self.entries, Ticks::None, first, 0.0)
            });
        // After it is drawn, because the click that opened it takes the focus from what it missed.
        if opened.is_some() && first.is_none() {
            ctx.memory_mut(|memory| memory.request_focus(itself));
        }
        let step = match shown.map(|shown| shown.inner) {
            Some(Step::Stay) => return MenuStep::Stays,
            Some(Step::Choose(entry)) => MenuStep::Chosen(entry),
            Some(Step::Close) | None => MenuStep::Closed,
        };
        Popup::close_id(ctx, id);
        // The key that chose the entry must not press what has the focus after it.
        take_key(ctx, Key::Enter);
        take_key(ctx, Key::Space);
        step
    }
}

/// An open menu moves with the arrows itself, and Tab and Escape close it.
pub(crate) const ALL_KEYS: EventFilter = EventFilter {
    tab: true,
    horizontal_arrows: true,
    vertical_arrows: true,
    escape: true,
};

/// Which entries of a list have a tick.
#[derive(Clone, Copy)]
enum Ticks<'a> {
    /// The list has no ticks.
    None,
    One(usize),
    Each(&'a [bool]),
}

impl Ticks<'_> {
    fn of(self, entry: usize) -> Option<bool> {
        match self {
            Self::None => None,
            Self::One(ticked) => Some(ticked == entry),
            Self::Each(ticks) => Some(ticks.get(entry).copied().unwrap_or(false)),
        }
    }
}

fn list_id(opener: Id) -> Id {
    opener.with("list")
}

fn tell_popup(response: &Response, kind: HasPopup) {
    let open = Popup::is_id_open(&response.ctx, list_id(response.id));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_has_popup(kind);
        node.set_expanded(open);
    });
}

/// The button of a list. It is at least `least` wide, so that the list below it is not wider.
fn opener(
    ui: &mut Ui,
    name: &str,
    text: &str,
    value: Option<&str>,
    text_width: f32,
    least: f32,
) -> Response {
    let arrow = metrics::SPACE_8 + metrics::ICON_SMALL;
    let width = (metrics::SPACE_12 + text_width + arrow + metrics::FIELD_PAD).max(least);
    let size = vec2(width.min(room(ui)).max(metrics::CONTROL), metrics::CONTROL);
    let (rect, response) = place(ui, name, size, Sense::click());
    let role = if value.is_some() {
        Role::ComboBox
    } else {
        Role::Button
    };
    response.widget_info(|| {
        let label = if value.is_some() { name } else { text };
        let mut info = WidgetInfo::labeled(role, ui.is_enabled(), label);
        info.current_text_value = value.map(str::to_owned);
        info
    });
    let kind = if value.is_some() {
        HasPopup::Listbox
    } else {
        HasPopup::Menu
    };
    tell_popup(&response, kind);

    let p = theme::palette(ui);
    let open = Popup::is_id_open(ui.ctx(), list_id(response.id));
    let (ground, edge, colour) = if !ui.is_enabled() {
        (Color32::TRANSPARENT, p.rule, p.muted)
    } else if response.is_pointer_button_down_on() {
        (p.tint_pressed(), p.ink, p.ink)
    } else if open || response.hovered() {
        (p.tint, p.edge_on(p.tint), p.ink)
    } else {
        (p.field, theme::edge(ui), p.ink)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(metrics::RADIUS),
        ground,
        Stroke::new(metrics::LINE, edge),
        StrokeKind::Inside,
    );
    let middle = rect.right() - metrics::FIELD_PAD - metrics::ICON_SMALL * 0.5;
    let at = pos2(middle, rect.center().y);
    icons::paint(ui, Icon::ChevronDown, at, metrics::ICON_SMALL, colour);
    let left = rect.left() + metrics::SPACE_12;
    let free = Rect::from_min_max(
        pos2(left, rect.top()),
        pos2(rect.right() - arrow - metrics::FIELD_PAD, rect.bottom()),
    );
    let line = one_line(ui, text, metrics::button(), colour, free.width());
    let place = Align2::LEFT_CENTER.align_size_within_rect(line.size(), free);
    ui.painter().galley(place.min, line.clone(), colour);
    focus_ring(ui, &response, rect, metrics::RADIUS);
    whole_text(response, &line, text)
}

/// The list below `opener`, while it is open. Gives the entry that was chosen in this frame.
fn list(opener: &Response, name: &str, entries: &[&str], ticks: Ticks<'_>) -> Option<usize> {
    let ctx = &opener.ctx;
    let id = list_id(opener.id);
    let was_open = Popup::is_id_open(ctx, id);
    let mut open = was_open;
    if opener.has_focus() && !was_open {
        let filter = EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(opener.id, filter));
        open = take_key(ctx, Key::ArrowDown) || take_key(ctx, Key::ArrowUp);
        if open {
            ctx.memory_mut(|memory| memory.move_focus(FocusDirection::None));
        }
    }
    if opener.clicked() {
        open = !was_open;
    }
    // Who came with the keyboard gets the focus back. After a click no ring is left behind.
    let by_key = id.with("by key");
    if open && !was_open {
        let key = opener.has_focus() && !opener.clicked_by(egui::PointerButton::Primary);
        ctx.data_mut(|data| data.insert_temp(by_key, key));
    }
    let back = || {
        if ctx.data(|data| data.get_temp(by_key)).unwrap_or(false) {
            ctx.memory_mut(|memory| memory.request_focus(opener.id));
        }
    };
    if !open {
        if was_open {
            Popup::close_id(ctx, id);
        }
        return None;
    }

    let known = (0..entries.len()).find(|entry| ticks.of(*entry) == Some(true));
    let first = (open && !was_open).then(|| known.unwrap_or(0));
    let entries: Vec<_> = entries.iter().map(|text| MenuEntry::new(text)).collect();
    let shown = Popup::from_response(opener)
        .id(id)
        .kind(PopupKind::Popup)
        .open_memory(first.map(|_| SetOpenCommand::Bool(true)))
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .accessible_name(name)
        .gap(metrics::SPACE_4)
        .show(|ui| rows(ui, id, &entries, ticks, first, opener.rect.width()))?
        .inner;
    match shown {
        Step::Stay => None,
        Step::Close => {
            Popup::close_id(ctx, id);
            back();
            None
        }
        Step::Choose(entry) => {
            Popup::close_id(ctx, id);
            back();
            // The key that chose the entry must not press the opener too, which has the focus now.
            take_key(ctx, Key::Enter);
            take_key(ctx, Key::Space);
            Some(entry)
        }
    }
}

enum Step {
    Stay,
    Close,
    Choose(usize),
}

fn rows(
    ui: &mut Ui,
    id: Id,
    entries: &[MenuEntry<'_>],
    ticks: Ticks<'_>,
    first: Option<usize>,
    least: f32,
) -> Step {
    let ctx = ui.ctx().clone();
    // The closing keys work wherever the focus is, also when egui took it away for Escape.
    let leave = take_key(&ctx, Key::Escape) || take_key(&ctx, Key::Tab);
    let texts: Vec<_> = entries.iter().map(|entry| entry.text).collect();
    let keys = entries.iter().filter_map(|entry| entry.keys);
    let keys = keys
        .map(|keys| metrics::SPACE_24 + width_of(ui, keys, metrics::secondary()))
        .fold(0.0, f32::max);
    let width = menu_width(ui, &texts, ticks.of(0).is_some()) + keys.ceil();
    let width = width.max(least - frame_width(ui));
    let ids: Vec<Id> = (0..entries.len()).map(|i| id.with(i)).collect();
    let mut chosen = None;
    let mut focused = None;
    theme::fade_nothing(ui);
    ScrollArea::vertical()
        .max_height(metrics::MENU_MAX_H)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (i, one) in entries.iter().enumerate() {
                let MenuEntry { text, is_on, .. } = *one;
                if one.is_apart && i > 0 {
                    let (_, gap) = ui.allocate_space(vec2(width, metrics::SPACE_8));
                    let line = Stroke::new(metrics::LINE, theme::palette(ui).rule);
                    ui.painter().hline(gap.x_range(), gap.center().y, line);
                }
                let (_, rect) = ui.allocate_space(vec2(width, metrics::CONTROL));
                let sense = if is_on {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                let response = press_area(ui, rect, ids[i], sense);
                let tick = ticks.of(i);
                let role = if tick.is_some() {
                    Role::MenuItemRadio
                } else {
                    Role::MenuItem
                };
                response.widget_info(|| {
                    let mut info = WidgetInfo::labeled(role, is_on, text);
                    info.selected = tick;
                    info
                });
                if let Some(keys) = one.keys {
                    ui.ctx()
                        .accesskit_node_builder(ids[i], |node| node.set_keyboard_shortcut(keys));
                }
                let moved = ui.input(|input| input.pointer.delta() != Vec2::ZERO);
                let pointed_at = is_on && response.hovered() && moved;
                if first == Some(i) || (pointed_at && !response.has_focus()) {
                    response.request_focus();
                }
                if response.has_focus() {
                    focused = Some(i);
                    bring_into_view(ui, response.id, rect, !pointed_at);
                    ui.memory_mut(|memory| memory.set_focus_lock_filter(ids[i], ALL_KEYS));
                }
                if response.clicked() {
                    chosen = Some(i);
                }
                let marked = response.has_focus();
                let line = entry(ui, rect, text, tick, marked, is_on);
                if let Some(keys) = one.keys {
                    let p = theme::palette(ui);
                    let colour = if marked { p.second_on_ink() } else { p.muted };
                    let line = one_line(ui, keys, metrics::secondary(), colour, width);
                    let free = rect.shrink2(vec2(metrics::FIELD_PAD, 0.0));
                    let at = Align2::RIGHT_CENTER.align_size_within_rect(line.size(), free);
                    ui.painter().galley(at.min, line, colour);
                }
                let response = whole_text(response, &line, text);
                if let Some(why) = one.why_off.filter(|_| !is_on) {
                    ui.ctx()
                        .accesskit_node_builder(ids[i], |node| node.set_description(why));
                    response.on_hover_text(why);
                }
            }
            let on: Vec<usize> = (0..entries.len()).filter(|i| entries[*i].is_on).collect();
            let to = match focused.and_then(|at| on.iter().position(|i| *i == at)) {
                Some(at) => step(ui.ctx(), at, on.len()),
                None => enter(ui.ctx(), on.len()),
            };
            if let Some(to) = to {
                let to = on[to];
                ui.memory_mut(|memory| {
                    memory.move_focus(FocusDirection::None);
                    memory.request_focus(ids[to]);
                });
            }
        });
    match chosen {
        Some(entry) => Step::Choose(entry),
        None if leave => Step::Close,
        None => Step::Stay,
    }
}

/// Where the arrows, Home and End lead from the entry `at`.
pub(super) fn step(ctx: &egui::Context, at: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let mut to = at;
    for key in step_keys(ctx) {
        to = match key {
            Key::ArrowDown => (to + 1).min(last),
            Key::ArrowUp => to.saturating_sub(1),
            Key::Home => 0,
            _ => last,
        };
    }
    (to != at).then_some(to)
}

/// The entry that the first arrow, Home or End leads to when none is marked.
fn enter(ctx: &egui::Context, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let key = *step_keys(ctx).first()?;
    Some(match key {
        Key::ArrowDown | Key::Home => 0,
        _ => last,
    })
}

/// Takes the presses of the keys that move in a list, in their order.
fn step_keys(ctx: &egui::Context) -> Vec<Key> {
    keys(ctx, &[Key::ArrowDown, Key::ArrowUp, Key::Home, Key::End])
}

/// Takes the presses of `wanted` without Cmd or another such key, in their order. A held key is
/// there again with each repeat.
pub(crate) fn keys(ctx: &egui::Context, wanted: &[Key]) -> Vec<Key> {
    let mut keys = Vec::new();
    ctx.input_mut(|input| {
        input.events.retain(|event| match event {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if modifiers.is_none() && wanted.contains(key) => {
                keys.push(*key);
                false
            }
            _ => true,
        });
    });
    keys
}

pub(super) fn take_key(ctx: &egui::Context, key: Key) -> bool {
    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key))
}

/// The room left and right that the frame of a menu takes.
fn frame_width(ui: &Ui) -> f32 {
    let margin = ui.spacing().menu_margin;
    f32::from(margin.left) + f32::from(margin.right) + metrics::LINE + metrics::LINE
}

/// The width that shows every entry, or the one of the window.
pub(super) fn menu_width(ui: &Ui, entries: &[&str], ticks: bool) -> f32 {
    let text = entries
        .iter()
        .map(|text| width_of(ui, text, metrics::secondary()))
        .fold(0.0, f32::max);
    let tick = if ticks { tick_width() } else { 0.0 };
    let whole = text + tick + metrics::FIELD_PAD + metrics::FIELD_PAD;
    let window = ui.ctx().content_rect().width() - frame_width(ui) - metrics::SPACE_16;
    whole.min(window).ceil()
}

fn tick_width() -> f32 {
    metrics::ICON_SMALL + metrics::SPACE_8
}

/// One entry of a menu. The marked one is filled with ink, as everything that is selected. One that is
/// off is muted, as a button that is off.
pub(super) fn entry(
    ui: &Ui,
    rect: Rect,
    text: &str,
    tick: Option<bool>,
    marked: bool,
    is_on: bool,
) -> std::sync::Arc<egui::Galley> {
    let p = theme::palette(ui);
    let (ground, colour) = if marked {
        (p.ink, p.background)
    } else if is_on {
        (Color32::TRANSPARENT, p.ink)
    } else {
        (Color32::TRANSPARENT, p.muted)
    };
    let radius = CornerRadius::same(metrics::RADIUS_INNER);
    ui.painter().rect_filled(rect, radius, ground);
    let mut left = rect.left() + metrics::FIELD_PAD;
    if let Some(ticked) = tick {
        if ticked {
            let at = pos2(left + metrics::ICON_SMALL * 0.5, rect.center().y);
            icons::paint(ui, Icon::Check, at, metrics::ICON_SMALL, colour);
        }
        left += tick_width();
    }
    let right = rect.right() - metrics::FIELD_PAD;
    let free = Rect::from_x_y_ranges(left..=right.max(left), rect.y_range());
    let line = one_line(ui, text, metrics::secondary(), colour, free.width());
    let at = Align2::LEFT_CENTER.align_size_within_rect(line.size(), free);
    ui.painter().galley(at.min, line.clone(), colour);
    line
}

/// A few options side by side, one of them chosen. Tab goes to the chosen one, the arrows choose
/// the one before or after it. Gives the response of the chosen one.
///
/// `chosen` can be beyond `options`, for a value that this version does not know. Then nothing is
/// shown as chosen, Tab goes to the first one, and Space or an arrow chooses it.
pub fn segmented(ui: &mut Ui, name: &str, chosen: &mut usize, options: &[&str]) -> Response {
    segmented_without(ui, name, chosen, options, None)
}

/// How wide it is when there is room.
pub fn segmented_width(ui: &Ui, options: &[&str]) -> f32 {
    let widest = options
        .iter()
        .map(|option| width_of(ui, option, metrics::button()))
        .fold(0.0, f32::max);
    (widest + metrics::SPACE_12 + metrics::SPACE_12) * options.len().max(1) as f32
}

/// The same, where one option can be off: `off` has its index and says why.
pub fn segmented_without(
    ui: &mut Ui,
    name: &str,
    chosen: &mut usize,
    options: &[&str],
    off: Option<(usize, &str)>,
) -> Response {
    let why_off = |i: usize| off.filter(|(at, _)| *at == i).map(|(_, why)| why);
    let count = options.len().max(1) as f32;
    let width = segmented_width(ui, options).min(room(ui));
    let id = id_of(ui, name);
    let (_, rect) = ui.allocate_space(vec2(width, metrics::CONTROL));
    // The parts are children of the group for VoiceOver.
    let builder = UiBuilder::new()
        .scope_id(id)
        .max_rect(rect)
        .accessibility_role(Role::RadioGroup)
        .accessibility_label(name);
    let ui = &mut ui.new_child(builder);
    let enabled = ui.is_enabled();

    let part = width / count;
    let place = |i: usize| {
        let left = rect.left() + part * i as f32;
        Rect::from_min_size(pos2(left, rect.top()), vec2(part, rect.height()))
    };
    let known = *chosen < options.len();
    // Only one part takes part in Tab, so the choice is one stop.
    let stop = if known { *chosen } else { 0 };
    let mut parts: Vec<Response> = (0..options.len())
        .map(|i| {
            let sense = if why_off(i).is_some() {
                Sense::hover()
            } else if i == stop {
                Sense::click()
            } else {
                Sense::CLICK
            };
            press_area(ui, place(i), id.with(i), sense)
        })
        .collect();
    let mut choice = parts.iter().position(Response::clicked);
    if let Some(at) = parts.get(stop)
        && at.has_focus()
    {
        let arrows = EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(at.id, arrows));
        let back = take_key(ui.ctx(), Key::ArrowLeft) || take_key(ui.ctx(), Key::ArrowUp);
        let on = take_key(ui.ctx(), Key::ArrowRight) || take_key(ui.ctx(), Key::ArrowDown);
        if back || on {
            let to = match (known, back) {
                (false, _) => 0,
                (true, true) => stop.saturating_sub(1),
                (true, false) => (stop + 1).min(options.len() - 1),
            };
            if why_off(to).is_none() {
                choice = Some(to);
                ui.memory_mut(|memory| {
                    memory.move_focus(FocusDirection::None);
                    memory.request_focus(id.with(to));
                });
            }
        }
    }
    if let Some(choice) = choice
        && choice != *chosen
    {
        *chosen = choice;
        parts[choice].mark_changed();
    }

    let p = theme::palette(ui);
    let radius = CornerRadius::same(metrics::RADIUS);
    let (ground, edge) = if enabled {
        (p.field, theme::edge(ui))
    } else {
        (Color32::TRANSPARENT, p.rule)
    };
    let line = Stroke::new(metrics::LINE, edge);
    ui.painter()
        .rect(rect, radius, ground, line, StrokeKind::Inside);
    for (i, text) in options.iter().enumerate() {
        let is_chosen = i == *chosen;
        let is_on = enabled && why_off(i).is_none();
        let space = place(i).shrink(metrics::SPACE_2);
        let pressed = parts[i].is_pointer_button_down_on();
        let hovered = parts[i].hovered();
        let (ground, colour) = match (is_on, is_chosen) {
            (true, true) if pressed => (p.ink_pressed(), p.background),
            (true, true) if hovered => (p.ink_hover(), p.background),
            (true, true) => (p.ink, p.background),
            (true, false) if pressed => (p.tint_pressed(), p.ink),
            (true, false) if hovered => (p.tint, p.ink),
            (true, false) => (Color32::TRANSPARENT, p.ink),
            (false, true) => (p.tint, p.second_on_tint()),
            (false, false) => (Color32::TRANSPARENT, p.muted),
        };
        let inner = CornerRadius::same(metrics::RADIUS_INNER);
        ui.painter().rect_filled(space, inner, ground);
        let free = space.width() - metrics::SPACE_4;
        let line = one_line(ui, text, metrics::button(), colour, free);
        let at = Align2::CENTER_CENTER.align_size_within_rect(line.size(), space);
        ui.painter().galley(at.min, line.clone(), colour);
        parts[i].widget_info(|| WidgetInfo::selected(Role::RadioButton, is_on, is_chosen, text));
        // The ring goes around the whole choice, not around one part of it.
        focus_ring(ui, &parts[i], rect, metrics::RADIUS);
        if let Some(why) = why_off(i) {
            ui.ctx()
                .accesskit_node_builder(parts[i].id, |node| node.set_description(why));
            tooltip(parts[i].clone(), why, Start::Left);
        } else {
            whole_text(parts[i].clone(), &line, text);
        }
    }
    let shown = if *chosen < options.len() { *chosen } else { 0 };
    if shown < parts.len() {
        parts.swap_remove(shown)
    } else {
        ui.interact(rect, id.with("empty"), Sense::hover())
    }
}
