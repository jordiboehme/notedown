//! The menu of a page.

use egui::{Id, Pos2, Ui};
use notedown_app_core::page_image::{COPY_TEXT, PageAction, SAVE_TEXT, SHARE_TEXT, image_name};
use notedown_app_model::note::Note;
use notedown_app_model::page_images::{Look, Png};

use crate::library::{Action, Frame};
use crate::widgets::{ContextMenu, MenuEntry, MenuStep, OpenedBy};

const ENTRIES: [(&str, PageAction); 3] = [
    (COPY_TEXT, PageAction::Copy),
    (SAVE_TEXT, PageAction::Save),
    (SHARE_TEXT, PageAction::Share),
];

/// What the app does with a page. Its texts, also the ones of a failure, are in
/// [`notedown_app_core::page_image`].
#[derive(Clone, PartialEq)]
pub struct PageDo {
    pub action: PageAction,
    /// The file as the core has it.
    pub png: Png,
    /// The name of a file with it: "Garden plan page 2.png".
    pub name: String,
    /// Where the share menu opens, in points of the window.
    pub at: Pos2,
}

/// Without the name, which has the title of the note.
impl std::fmt::Debug for PageDo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageDo")
            .field("action", &self.action)
            .finish_non_exhaustive()
    }
}

/// The open menu. It keeps the page that it is about: the user can scroll on, and the note can get
/// another name.
pub(super) struct Open {
    png: Png,
    name: String,
    at: Pos2,
    opened: Option<OpenedBy>,
    /// What gets the focus after it.
    back: Id,
}

impl Frame<'_> {
    /// Opens the menu of a page. Without its picture there is nothing to do with it.
    pub(super) fn open_page_menu(&mut self, page: usize, at: Pos2, by: OpenedBy) {
        let images = self.library.note().map(Note::images);
        let is_shown = |images: &&notedown_app_model::page_images::PageImages| {
            matches!(images.look(page), Look::Shown(_))
        };
        let png = images
            .filter(is_shown)
            .and_then(|images| images.original(page));
        let Some((png, title)) = png.cloned().zip(self.library.note_title()) else {
            return;
        };
        let back = match &self.window.note.alone {
            Some(alone) => alone.close,
            None => self.note_id(),
        };
        self.window.note.menu = Some(Open {
            png,
            name: image_name(&title, page),
            at,
            opened: Some(by),
            back,
        });
        self.acted = true;
    }

    /// Draws the open menu. Call it after all that it lies on.
    pub(crate) fn page_menu(&mut self, ui: &Ui) {
        let id = self.root.with("page menu");
        let Some(open) = &mut self.window.note.menu else {
            return;
        };
        let entries = ENTRIES.map(|(text, _)| MenuEntry::new(text));
        let menu = ContextMenu {
            id,
            layer: ui.layer_id(),
            at: open.at,
            name: "Page",
            entries: &entries,
        };
        let ctx = ui.ctx();
        let step = menu.show(ctx, open.opened.take());
        if step == MenuStep::Stays {
            return;
        }
        let Some(open) = self.window.note.menu.take() else {
            return;
        };
        self.acted = true;
        // A click beside the menu can have given the focus to something else.
        let is_beside = step == MenuStep::Closed && ctx.input(|input| input.pointer.any_click());
        if !is_beside || ctx.memory(|memory| memory.focused().is_none()) {
            ctx.memory_mut(|memory| memory.request_focus(open.back));
        }
        if let MenuStep::Chosen(entry) = step
            && let Some((_, action)) = ENTRIES.get(entry)
        {
            self.commands.app.push(Action::Page(PageDo {
                action: *action,
                png: open.png,
                name: open.name,
                at: open.at,
            }));
        }
    }
}
