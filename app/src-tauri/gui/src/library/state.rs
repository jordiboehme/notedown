//! What belongs only to the drawing of the window, and lives from frame to frame.

use egui::{Context, Id, Rect};
use notedown_app_model::note_scroll::HALF;

use super::{drop, file_menu, info, jobs_line, list, sidebar};
use crate::note::NoteUi;
use crate::{metrics, widgets};

/// How wide the user made the columns and how the text of a note shows, to be saved with the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Columns {
    pub sidebar: f32,
    pub list: f32,
    /// The share of the open note that its pages have beside the text.
    pub pages: f32,
    /// Whether the text of a note shows as its Markdown.
    pub markdown: bool,
}

impl Default for Columns {
    fn default() -> Self {
        Self {
            sidebar: metrics::SIDEBAR_W,
            list: metrics::LIST_W,
            pages: HALF,
            markdown: false,
        }
    }
}

/// What belongs only to the drawing. Make a new one for each window that opens.
pub struct LibraryUi {
    pub(crate) columns: Columns,
    /// No frame was drawn yet.
    pub(super) opening: bool,
    /// The folded columns were brought back beside the open note.
    pub(super) unfolded: bool,
    /// The last thing used was the keyboard, so the ring of the focus shows in the list and the tree.
    pub(crate) by_key: bool,
    /// Whether the window was in front in the last frame.
    pub(super) in_front: bool,
    /// Where the focus goes as soon as that part is drawn.
    pub(crate) wants: Option<Part>,
    pub(super) search_id: Option<Id>,
    /// See [`Library::accounts_left`].
    pub(super) accounts_left: u64,
    /// A column that is dragged, and how wide it was before.
    pub(super) dragged: Option<(Column, f32)>,
    pub(super) list: list::ListUi,
    pub(super) tree: sidebar::TreeUi,
    pub(super) menu: file_menu::MenuUi,
    pub(super) info: info::InfoUi,
    pub(crate) note: NoteUi,
    pub(super) drop: drop::DropUi,
    pub(super) jobs: jobs_line::JobsUi,
    /// The field of the name that is typed.
    pub(super) name_id: Option<Id>,
    /// The restore whose field has the focus, and since when it asks. The next frame takes it.
    pub(super) restores: Option<(String, u64)>,
    /// The question of the page that has the focus.
    pub(super) in_question: Option<&'static str>,
    /// When the button of the mouse went down last.
    pub(super) pressed_ms: u64,
    /// The questions of the page that are drawn, and those of the frame before.
    pub(super) questions: Vec<(&'static str, Rect)>,
    pub(super) were_questions: Vec<(&'static str, Rect)>,
    /// The question in which the mouse was pressed last, while it shows. A click takes the focus from the
    /// answer that is marked, and it comes back.
    pub(super) clicked: Option<&'static str>,
}

/// Without what the user did in it, which has names.
impl std::fmt::Debug for LibraryUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryUi")
            .field("columns", &self.columns)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    List,
    Tree,
    Note,
    Search,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Column {
    Sidebar,
    List,
    /// The pages of the open note, beside their text.
    Pages,
}

impl LibraryUi {
    pub fn new(columns: Columns) -> Self {
        Self {
            columns,
            opening: true,
            unfolded: false,
            by_key: false,
            in_front: true,
            wants: Some(Part::List),
            search_id: None,
            accounts_left: 0,
            dragged: None,
            list: list::ListUi::default(),
            tree: sidebar::TreeUi::default(),
            menu: file_menu::MenuUi::default(),
            info: info::InfoUi::default(),
            note: NoteUi::default(),
            drop: drop::DropUi::default(),
            jobs: jobs_line::JobsUi::default(),
            name_id: None,
            restores: None,
            in_question: None,
            pressed_ms: 0,
            questions: Vec::new(),
            were_questions: Vec::new(),
            clicked: None,
        }
    }

    pub fn columns(&self) -> Columns {
        self.columns
    }

    /// Whether a thread draws a diagram of the open note. The window is drawn again when it has ended.
    pub fn draws_a_diagram(&self) -> bool {
        self.note.is_drawing()
    }

    /// Forgets what can have a name of the account of before.
    pub(super) fn leave_account(&mut self, ctx: &Context) {
        for id in [self.search_id, self.name_id].into_iter().flatten() {
            widgets::forget_typing(ctx, id);
        }
        self.list.leave_account();
        self.tree.leave_account();
        self.menu.leave_account();
        self.info.leave_account();
        self.note.leave_account();
        self.drop.leave_account();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_stays_of_the_account_of_before() {
        let mut ui = LibraryUi::new(Columns::default());
        let as_new = format!("{:?}", (&ui.list.clicked, &ui.tree.at));
        let row = notedown_app_model::rows::RowId::Note("Garden".to_owned());
        ui.list.clicked = Some(row);
        ui.tree.at = Some("NOTE/Note/Garden".to_owned());
        ui.leave_account(&Context::default());
        let now = format!("{:?}", (&ui.list.clicked, &ui.tree.at));
        assert_eq!(now, as_new);
    }

    #[test]
    fn a_note_is_not_known_after_its_account() {
        let mut ui = LibraryUi::new(Columns::default());
        ui.note.show_as_open();
        assert!(ui.note.knows_a_note());
        ui.leave_account(&Context::default());
        assert!(!ui.note.knows_a_note());
    }
}
