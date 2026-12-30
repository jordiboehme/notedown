//! What Escape ends: one press, one thing.

/// What is going on in the window. `gui` fills it in, because it alone knows the menus, the drag and
/// the focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct On {
    pub dragging: bool,
    /// A new name or the name of a new folder is typed.
    pub naming: bool,
    pub menu: bool,
    /// One page covers the window.
    pub large_view: bool,
    /// The focus is in the search field and it holds text.
    pub typed: bool,
    /// The focus is in the open note.
    pub in_note: bool,
    /// A note is open.
    pub note: bool,
    /// The results of a search are shown.
    pub searching: bool,
}

/// The thing that ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    Drag,
    /// The typed name is dropped.
    NameField,
    Menu,
    LargeView,
    /// The search field gets empty.
    SearchText,
    /// The focus goes from the note back to the list.
    NoteFocus,
    /// The note closes.
    Note,
    Search,
}

/// What a press of Escape ends, or `None` when nothing is left. The window stays open.
pub fn escape(on: &On) -> Option<Ends> {
    [
        (on.dragging, Ends::Drag),
        (on.naming, Ends::NameField),
        (on.menu, Ends::Menu),
        (on.large_view, Ends::LargeView),
        (on.typed, Ends::SearchText),
        (on.in_note, Ends::NoteFocus),
        (on.note, Ends::Note),
        (on.searching, Ends::Search),
    ]
    .into_iter()
    .find_map(|(is_on, ends)| is_on.then_some(ends))
}
