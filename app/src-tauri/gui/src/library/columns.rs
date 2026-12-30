//! Where the parts of the window stand, and the lines between the columns that change their width.

use egui::accesskit::{Action as NodeAction, Role};
use egui::{CursorIcon, EventFilter, Key, Rect, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use notedown_app_model::library::NameAt;

use super::{Column, Columns, Frame};
use crate::{metrics, theme, widgets};

/// Where the parts stand in this frame. A folded one has no place.
#[derive(Clone, Copy, Debug)]
pub(super) struct Places {
    pub(super) sidebar: Option<Rect>,
    pub(super) list: Option<Rect>,
    pub(super) note: Option<Rect>,
    /// The line at the foot of the list and the note.
    pub(super) foot: Option<Rect>,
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
        let Columns { sidebar, list } = self.window.columns;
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
        }
    }

    /// The line right of `place`, which makes it wider and narrower.
    pub(super) fn divider(&mut self, ui: &Ui, column: Column, place: Rect) {
        let (name, least, most) = match column {
            Column::Sidebar => (
                "Width of the sidebar",
                metrics::SIDEBAR_MIN,
                metrics::SIDEBAR_MAX,
            ),
            Column::List => ("Width of the list", metrics::LIST_MIN, metrics::LIST_MAX),
        };
        let x = place.right() - metrics::LINE * 0.5;
        let grab = Rect::from_center_size(
            pos2(x, place.center().y),
            vec2(metrics::GRAB, place.height()),
        );
        let id = self.root.with(name);
        let response = ui
            .interact(grab, id, Sense::drag())
            .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
        let shown = place.width();
        let mut wide = None;
        if response.drag_started() {
            let before = *self.width(column);
            self.window.dragged = Some((column, before));
        }
        if response.dragged()
            && self.window.dragged.is_some()
            && let Some(at) = response.interact_pointer_pos()
        {
            wide = Some(at.x - place.left());
        }
        if response.drag_stopped() {
            self.window.dragged = None;
        }
        if response.has_focus() {
            let filter = EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
            for key in widgets::keys(ui.ctx(), &[Key::ArrowLeft, Key::ArrowRight]) {
                let step = match key {
                    Key::ArrowLeft => -metrics::SPACE_16,
                    _ => metrics::SPACE_16,
                };
                wide = Some(wide.unwrap_or(shown) + step);
            }
        }
        let asked = |action| ui.input(|input| input.num_accesskit_action_requests(id, action));
        let steps = asked(NodeAction::Increment) as f32 - asked(NodeAction::Decrement) as f32;
        if steps != 0.0 {
            wide = Some(shown + steps * metrics::SPACE_16);
        }
        if let Some(wide) = wide {
            let wide = wide.clamp(least, most);
            self.acted |= std::mem::replace(self.width(column), wide) != wide;
        }

        response.widget_info(|| WidgetInfo::labeled(Role::Splitter, true, name));
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_numeric_value(f64::from(shown.round()));
            node.set_min_numeric_value(f64::from(least));
            node.set_max_numeric_value(f64::from(most));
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
