//! How the lists are sorted.

use std::cmp::Ordering;

use notedown_app_core::library::EntryKind;

use crate::listings::FolderRead;
use crate::notes_lists::NotesRead;
use crate::rows::BinRead;

/// The three kinds of lists. Each has its own columns and remembers its own sort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    /// New and All notes.
    Notes,
    Folder,
    Bin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Name,
    Folder,
    Pages,
    Changed,
    Size,
    Deleted,
}

impl ListKind {
    /// The columns from left to right.
    pub fn columns(self) -> &'static [Column] {
        match self {
            Self::Notes => &[Column::Name, Column::Folder, Column::Pages, Column::Changed],
            Self::Folder => &[Column::Name, Column::Changed, Column::Size],
            Self::Bin => &[Column::Name, Column::Folder, Column::Deleted, Column::Size],
        }
    }

    /// How it is sorted until the user chooses.
    pub fn first_sort(self) -> Sort {
        let (by, ascending) = match self {
            Self::Notes => (Column::Changed, false),
            Self::Folder => (Column::Name, true),
            Self::Bin => (Column::Deleted, false),
        };
        Sort { by, ascending }
    }
}

impl Column {
    /// The name in a file. These are the names of the released app.
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Folder => "folder",
            Self::Pages => "pages",
            Self::Changed => "date",
            Self::Size => "size",
            Self::Deleted => "deleted",
        }
    }

    /// The text of the head.
    pub fn title(self, kind: ListKind) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Folder if kind == ListKind::Bin => "Was in",
            Self::Folder => "Folder",
            Self::Pages => "Pages",
            Self::Changed => "Changed",
            Self::Size => "Size",
            Self::Deleted => "Deleted",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub by: Column,
    pub ascending: bool,
}

impl Sort {
    /// The sort after a click on the head of `column`: ascending, and the other way round when the
    /// list is sorted by it already.
    #[must_use]
    pub fn click(self, column: Column) -> Self {
        Self {
            by: column,
            ascending: self.by != column || !self.ascending,
        }
    }

    /// A sort that was saved with the [`Column::id`]. `None` for a column the list does not have.
    pub fn saved(kind: ListKind, id: &str, ascending: bool) -> Option<Self> {
        let by = kind
            .columns()
            .iter()
            .copied()
            .find(|column| column.id() == id)?;
        Some(Self { by, ascending })
    }

    fn turn(self, order: Ordering) -> Ordering {
        if self.ascending {
            order
        } else {
            order.reverse()
        }
    }
}

/// The sort of each kind of list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sorts {
    notes: Sort,
    folder: Sort,
    bin: Sort,
}

impl Default for Sorts {
    fn default() -> Self {
        Self {
            notes: ListKind::Notes.first_sort(),
            folder: ListKind::Folder.first_sort(),
            bin: ListKind::Bin.first_sort(),
        }
    }
}

impl Sorts {
    pub fn get(&self, kind: ListKind) -> Sort {
        match kind {
            ListKind::Notes => self.notes,
            ListKind::Folder => self.folder,
            ListKind::Bin => self.bin,
        }
    }

    /// A column that the list does not have changes nothing.
    pub fn set(&mut self, kind: ListKind, sort: Sort) {
        if !kind.columns().contains(&sort.by) {
            return;
        }
        match kind {
            ListKind::Notes => self.notes = sort,
            ListKind::Folder => self.folder = sort,
            ListKind::Bin => self.bin = sort,
        }
    }
}

/// The name of a head for VoiceOver.
pub fn head_name(kind: ListKind, column: Column, sort: Sort) -> String {
    let title = column.title(kind);
    if sort.by != column {
        return format!("Sort by {title}");
    }
    let way = if sort.ascending {
        "ascending"
    } else {
        "descending"
    };
    format!("{title}, sorted {way}")
}

/// A line of the Sort menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortItem {
    pub text: &'static str,
    pub ticked: bool,
    /// The sort that it chooses.
    pub sort: Sort,
}

/// The Sort menu of the narrow list: the columns, then the two directions.
pub fn sort_menu(kind: ListKind, sort: Sort) -> Vec<SortItem> {
    let columns = kind.columns().iter().map(|column| SortItem {
        text: column.title(kind),
        ticked: *column == sort.by,
        sort: if *column == sort.by {
            sort
        } else {
            sort.click(*column)
        },
    });
    let ways = [("Ascending", true), ("Descending", false)].map(|(text, ascending)| SortItem {
        text,
        ticked: sort.ascending == ascending,
        sort: Sort { ascending, ..sort },
    });
    columns.chain(ways).collect()
}

/// The order of the notes `which` (indices into `read`). Equal ones go by their title, then they
/// stay as they came.
pub fn order_notes(read: &NotesRead, which: &[u32], sort: Sort) -> Vec<u32> {
    let mut order = which.to_vec();
    let value = |index: u32| -> i64 {
        read.notes()
            .get(index as usize)
            .map_or(0, |note| match sort.by {
                Column::Folder => note.folder_place.into(),
                Column::Pages => i64::try_from(note.summary().pages).unwrap_or(i64::MAX),
                Column::Changed => note.summary().changed_ms,
                Column::Name | Column::Size | Column::Deleted => note.title_place.into(),
            })
    };
    let title = |index: u32| {
        read.notes()
            .get(index as usize)
            .map_or(0, |n| n.title_place)
    };
    order.sort_by_cached_key(|index| {
        let value = i128::from(value(*index));
        (if sort.ascending { value } else { -value }, title(*index))
    });
    order
}

/// The order of the entries of a folder: folders first, both ways. The server's order while the
/// folder is not complete, so that no row jumps.
pub fn order_folder(read: &FolderRead, sort: Sort) -> Vec<u32> {
    let entries = &read.folder().entries;
    let mut order = indices(entries.len());
    if !read.folder().complete {
        return order;
    }
    order.sort_by(|a, b| {
        let (x, y) = (&entries[*a as usize], &entries[*b as usize]);
        let by_name = (read.place(*a), x.id).cmp(&(read.place(*b), y.id));
        let is_file = |kind| kind == EntryKind::File;
        is_file(x.kind)
            .cmp(&is_file(y.kind))
            .then_with(|| match sort.by {
                Column::Size => sort.turn(x.size.cmp(&y.size)).then(by_name),
                Column::Changed => sort.turn(x.mtime_ms.cmp(&y.mtime_ms)).then(by_name),
                _ => sort.turn(by_name),
            })
    });
    order
}

/// The order of the bin. A folder has no size here, and the server's order stays until the last page
/// came.
pub fn order_bin(read: &BinRead, sort: Sort) -> Vec<u32> {
    let items = read.items();
    let mut order = indices(items.len());
    if !read.is_complete() {
        return order;
    }
    order.sort_by(|a, b| {
        let (x, y) = (*a as usize, *b as usize);
        let size = |i: usize| (items[i].kind == EntryKind::File).then_some(items[i].size);
        let by_name = read.name_place(x).cmp(&read.name_place(y));
        match sort.by {
            Column::Folder => sort.turn(read.folder_place(x).cmp(&read.folder_place(y))),
            Column::Size => sort.turn(size(x).cmp(&size(y))),
            Column::Deleted => sort.turn(items[x].deleted_at.cmp(&items[y].deleted_at)),
            _ => sort.turn(by_name),
        }
        .then(by_name)
    });
    order
}

fn indices(len: usize) -> Vec<u32> {
    (0..u32::try_from(len).unwrap_or(u32::MAX)).collect()
}
