//! The wide table: its heads and its rows.

use egui::accesskit::Role;
use egui::{Align2, CornerRadius, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2};
use notedown_app_model::rows::{RowKind, RowView};
use notedown_app_model::sort::{Column, ListKind, head_name};

use super::list::{Drawn, Look, new_dot, tooltip_of};
use super::{Frame, put};
use crate::icons::{self, Icon};
use crate::{metrics, theme, widgets};

/// The columns of a row in `place`, from left to right. The head has the same ones. A row of the bin
/// has a button at its end.
fn columns(kind: ListKind, place: Rect) -> Vec<(Column, Rect, Align2)> {
    let button = if kind == ListKind::Bin {
        metrics::RESTORE_W + metrics::SPACE_12
    } else {
        0.0
    };
    let mut right = place.right() - metrics::SPACE_12 - button;
    let left = place.left() + metrics::SPACE_12;
    let mut widths: Vec<(Column, f32)> = Vec::new();
    for column in kind.columns().iter().rev() {
        match column {
            Column::Deleted => widths.push((*column, metrics::BIN_TIME_W)),
            Column::Changed => widths.push((*column, metrics::TIME_W)),
            Column::Size if kind == ListKind::Bin => widths.push((*column, metrics::BIN_SIZE_W)),
            Column::Size => widths.push((*column, metrics::SIZE_W)),
            Column::Pages => widths.push((*column, metrics::PAGES_W)),
            Column::Name | Column::Folder => {}
        }
    }
    let mut columns = Vec::new();
    for (column, width) in widths {
        let from = right - width;
        let align = match column {
            Column::Size | Column::Pages => Align2::RIGHT_CENTER,
            _ => Align2::LEFT_CENTER,
        };
        let part = Rect::from_x_y_ranges(from..=right, place.y_range());
        columns.push((column, part, align));
        right = from - metrics::SPACE_24;
    }
    // The name and the folder share what is left.
    let middle = if kind == ListKind::Folder {
        right
    } else {
        (left + right) * 0.5
    };
    let align = Align2::LEFT_CENTER;
    if kind != ListKind::Folder {
        let part = Rect::from_x_y_ranges(middle..=right, place.y_range());
        columns.push((Column::Folder, part, align));
        right = middle - metrics::SPACE_12;
    }
    let part = Rect::from_x_y_ranges(left..=right.max(left), place.y_range());
    columns.push((Column::Name, part, align));
    columns.reverse();
    columns
}

impl Frame<'_> {
    pub(super) fn heads(&mut self, ui: &mut Ui, place: Rect) {
        let (kind, sort) = (self.library.kind(), self.library.sort());
        let mut part = self.part(ui, "heads", place);
        let row = place.shrink2(egui::vec2(metrics::SPACE_8, 0.0));
        let mut chosen = None;
        for (column, cell, align) in columns(kind, row) {
            let title = column.title(kind);
            let sorted = sort.by == column;
            let p = theme::palette(ui);
            let font = metrics::small_medium();
            let arrow = if sorted {
                metrics::ICON_SMALL + metrics::SPACE_6
            } else {
                0.0
            };
            // The arrow of a column on the right stands before its title, so the titles stay in line.
            let on_right = align == Align2::RIGHT_CENTER;
            let wide = widgets::width_of(ui, title, font.clone()) + arrow;
            let text = align.align_size_within_rect(
                egui::vec2(wide.min(cell.width()), metrics::SPACE_24),
                cell,
            );
            let button = text.expand2(egui::vec2(metrics::SPACE_6, 0.0));
            let mut one = part.new_child(UiBuilder::new().max_rect(button));
            let (_, response) = widgets::place(&mut one, title, button.size(), Sense::click());
            response.widget_info(|| {
                WidgetInfo::labeled(Role::Button, true, head_name(kind, column, sort))
            });
            let hovered = response.hovered();
            if hovered {
                let radius = CornerRadius::same(metrics::RADIUS_INNER);
                part.painter().rect_filled(button, radius, p.tint);
            }
            let colour = if sorted || hovered { p.ink } else { p.muted };
            let (words, x) = if on_right {
                let x = text.left() + metrics::ICON_SMALL * 0.5;
                (text.with_min_x(text.left() + arrow), x)
            } else {
                let x = text.right() - metrics::ICON_SMALL * 0.5;
                (text.with_max_x(text.right() - arrow), x)
            };
            let painter = part.painter().clone();
            put(&part, &painter, title, font, colour, words, align);
            if sorted {
                let icon = if sort.ascending {
                    Icon::ChevronUp
                } else {
                    Icon::ChevronDown
                };
                let at = pos2(x, text.center().y);
                icons::paint(&part, icon, at, metrics::ICON_SMALL, colour);
            }
            widgets::focus_ring(&part, &response, button, metrics::RADIUS_INNER);
            if response.clicked() {
                chosen = Some(column);
            }
        }
        if let Some(column) = chosen {
            self.act(|library| library.sort_by(column));
        }
        self.under(ui, place);
    }
}

pub(super) fn icon_of(kind: RowKind) -> Icon {
    match kind {
        RowKind::Folder => Icon::Folder,
        RowKind::File => Icon::File,
        RowKind::Note => Icon::Notebook,
    }
}

/// Draws a row.
pub(super) fn row(ui: &Ui, place: Rect, row: &RowView, kind: ListKind, look: Look) -> Drawn {
    let painter = ui.painter_at(place);
    let middle = place.center().y;
    if row.new {
        new_dot(ui, place, middle, look.first);
    }
    let mut is_cut = false;
    let mut name = place;
    for (column, mut cell, align) in columns(kind, place) {
        let (text, font, colour) = match column {
            Column::Name => {
                let x = cell.left() + metrics::SPACE_2 + metrics::ICON * 0.5;
                let icon = icon_of(row.kind);
                icons::paint(ui, icon, pos2(x, middle), metrics::ICON, look.second);
                cell.min.x = x + metrics::ICON * 0.5 + metrics::FIELD_PAD;
                let font = if look.picked {
                    metrics::body_medium()
                } else {
                    metrics::body()
                };
                name = cell;
                (look.name(row), font, look.first)
            }
            Column::Folder => (row.folder.as_str(), metrics::secondary(), look.second),
            Column::Pages => (row.pages.as_str(), metrics::secondary(), look.second),
            Column::Changed | Column::Deleted => {
                (row.when.as_str(), metrics::secondary(), look.second)
            }
            Column::Size => (row.size.as_str(), metrics::secondary(), look.second),
        };
        let (_, line) = put(ui, &painter, text, font, colour, cell, align);
        is_cut |= line.elided;
    }
    Drawn {
        cut: tooltip_of(row, is_cut, false),
        name,
    }
}
