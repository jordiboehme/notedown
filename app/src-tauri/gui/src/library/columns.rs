//! Where the parts of the window stand, and the lines between the columns that change their width.

use egui::accesskit::{Action as NodeAction, Role};
use egui::{CursorIcon, EventFilter, Key, Rect, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use notedown_app_model::library::NameAt;

use super::{Column, Columns, Frame};
use crate::{metrics, theme, widgets};

/// Where the parts stand in this frame. A folded one has no place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Places {
    pub(crate) sidebar: Option<Rect>,
    pub(crate) list: Option<Rect>,
    pub(crate) note: Option<Rect>,
    /// The line at the foot of the list and the note.
    pub(crate) foot: Option<Rect>,
}

impl Frame<'_> {
    pub(super) fn places(&mut self, all: Rect) -> Places {
        let note = self.library.place().note().is_some();
        // A column stays while a name is typed in it.
        let (names_in_tree, names_in_list) = match self.name_at() {
            Some(NameAt::TreeRow(_)) => (true, false),
            Some(NameAt::Row(_) | NameAt::NewFolder) => (false, true),
            None => (false, false),
        };
        let folds = |below: f32| note && !self.window.unfolded && all.width() < below;
        let Columns { sidebar, list, .. } = self.window.columns;
        let mut left = all;
        let mut take = |least: f32, wide: f32, others: f32| {
            let wide = wide.min(left.width() - others).max(least);
            let (part, rest) = left.split_left_right_at_x(left.left() + wide);
            left = rest;
            part
        };
        let others = metrics::NOTE_MIN + if note { metrics::LIST_MIN } else { 0.0 };
        let sidebar = (names_in_tree || !folds(metrics::SIDEBAR_FOLDS))
            .then(|| take(metrics::SIDEBAR_MIN, sidebar, others));
        // The foot is below the list and the note.
        let notice = self.library.notice().map_or(0.0, |_| metrics::FOOT_BAR);
        let foot_height = notice + self.jobs_height;
        let foot_top = all.bottom() - foot_height;
        // Else nobody would see what a search finds.
        let shows_list = names_in_list || self.is_searching() || !folds(metrics::LIST_FOLDS);
        let list = (note && shows_list).then(|| take(metrics::LIST_MIN, list, metrics::NOTE_MIN));
        let mut foot = None;
        let mut above = |part: Rect| {
            if foot_height <= 0.0 {
                return part;
            }
            let bar = part.with_min_y(foot_top);
            foot = Some(foot.map_or(bar, |foot: Rect| foot.union(bar)));
            part.with_max_y(foot_top)
        };
        let (list, note) = if note {
            (list.map(&mut above), Some(above(left)))
        } else {
            (Some(above(left)), None)
        };
        Places {
            sidebar,
            list,
            note,
            foot,
        }
    }

    pub(super) fn width(&mut self, column: Column) -> &mut f32 {
        match column {
            Column::Sidebar => &mut self.window.columns.sidebar,
            Column::List => &mut self.window.columns.list,
            Column::Pages => &mut self.window.columns.pages,
        }
    }

    /// The line right of `place`, which makes it wider and narrower.
    pub(super) fn divider(&mut self, ui: &Ui, column: Column, place: Rect) {
        let (name, least, most) = match column {
            Column::List => ("Width of the list", metrics::LIST_MIN, metrics::LIST_MAX),
            _ => (
                "Width of the sidebar",
                metrics::SIDEBAR_MIN,
                metrics::SIDEBAR_MAX,
            ),
        };
        let line = Divider {
            name,
            least,
            most,
            step: metrics::SPACE_16,
            shown: place.width(),
            one: metrics::LINE,
            spoken: metrics::LINE,
            usual: None,
        };
        self.divide(ui, column, place, &line);
    }

    /// The line between two parts, right of `place`.
    pub(crate) fn divide(&mut self, ui: &Ui, column: Column, place: Rect, line: &Divider) {
        let Divider {
            name, least, most, ..
        } = *line;
        let x = place.right() - metrics::LINE * 0.5;
        let grab = Rect::from_center_size(
            pos2(x, place.center().y),
            vec2(metrics::GRAB, place.height()),
        );
        let id = self.root.with(name);
        let sense = match line.usual {
            Some(_) => Sense::click_and_drag(),
            None => Sense::drag(),
        };
        let response = ui
            .interact(grab, id, sense)
            .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
        let shown = line.shown;
        let mut wide = None;
        if response.drag_started() {
            let before = *self.width(column);
            self.window.dragged = Some((column, before));
        }
        if response.dragged()
            && self.window.dragged.is_some()
            && let Some(at) = response.interact_pointer_pos()
        {
            wide = Some((at.x - place.left()) / line.one);
        }
        if response.drag_stopped() {
            self.window.dragged = None;
        }
        if response.double_clicked() {
            wide = line.usual.or(wide);
        }
        if response.has_focus() {
            let filter = EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
            for key in widgets::keys(ui.ctx(), &[Key::ArrowLeft, Key::ArrowRight]) {
                let step = match key {
                    Key::ArrowLeft => -line.step,
                    _ => line.step,
                };
                wide = Some(wide.unwrap_or(shown) + step);
            }
        }
        let asked = |action| ui.input(|input| input.num_accesskit_action_requests(id, action));
        let steps = asked(NodeAction::Increment) as f32 - asked(NodeAction::Decrement) as f32;
        if steps != 0.0 {
            wide = Some(shown + steps * line.step);
        }
        if let Some(wide) = wide {
            let wide = wide.clamp(least, most);
            self.acted |= std::mem::replace(self.width(column), wide) != wide;
        }

        response.widget_info(|| WidgetInfo::labeled(Role::Splitter, true, name));
        ui.ctx().accesskit_node_builder(id, |node| {
            let spoken = |value: f32| f64::from((value * line.spoken).round());
            node.set_numeric_value(spoken(shown));
            node.set_min_numeric_value(spoken(least));
            node.set_max_numeric_value(spoken(most));
            node.add_action(NodeAction::Increment);
            node.add_action(NodeAction::Decrement);
        });
        let p = theme::palette(ui);
        let line = if response.has_focus() {
            Stroke::new(metrics::FOCUS_LINE, p.ink)
        } else if response.hovered() || response.dragged() {
            Stroke::new(metrics::LINE, p.edge)
        } else {
            Stroke::new(metrics::LINE, p.rule)
        };
        ui.painter().vline(x, place.y_range(), line);
    }
}

/// What a line between two parts changes: a width, or a share of one.
pub(crate) struct Divider {
    /// For VoiceOver.
    pub name: &'static str,
    pub least: f32,
    pub most: f32,
    /// What an arrow adds.
    pub step: f32,
    /// The value that is drawn now.
    pub shown: f32,
    /// How many points a value of one has.
    pub one: f32,
    /// VoiceOver says the value times this.
    pub spoken: f32,
    /// What two clicks bring back.
    pub usual: Option<f32>,
}
