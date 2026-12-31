//! The library window with the worker that asks the core.

use std::sync::Arc;

use egui::{Context, Ui, ViewportId};
use notedown_app_model::command::Command;
use notedown_app_model::library::{Library, Memory};
use notedown_app_model::names::End;
use notedown_app_model::work::Work;

use super::{Action, Around, Columns, Commands, LibraryUi, show};
use crate::files::FileWorker;
use crate::worker::{Core, Events, Worker};

/// The library window with the worker that asks the core.
///
/// Make it when the window opens and [`close`](Self::close) it when the window closes. It holds
/// nothing that another window needs.
pub struct Window {
    ui: LibraryUi,
    library: Library,
    worker: Worker,
}

/// What the next window starts from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub memory: Memory,
    pub columns: Columns,
}

impl Window {
    /// `account` is `token_key` of the config of now. The error is for the user: the system gave no
    /// thread.
    pub fn open(
        core: Arc<dyn Core>,
        events: &Events,
        ctx: Context,
        viewport: ViewportId,
        saved: Saved,
        account: Option<&str>,
    ) -> Result<Self, String> {
        let worker = Worker::start(core, events, ctx, viewport)?;
        let (library, commands) = Library::new(saved.memory, account, true);
        worker.run(commands);
        Ok(Self {
            ui: LibraryUi::new(saved.columns),
            library,
            worker,
        })
    }

    /// One pass of a frame: takes the answers, draws, and asks. Do each action that comes back. `work`
    /// and `files` belong to the app, which gives the answers of `files` to `work` itself.
    #[must_use = "what the app has to do"]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        work: &mut Work,
        files: &FileWorker,
        around: &Around<'_>,
    ) -> Vec<Action> {
        for answer in self.worker.answers() {
            let next = answer.tell(&mut self.library);
            self.worker.run(next);
        }
        let mut commands = Commands::default();
        let (window, library) = (&mut self.ui, &mut self.library);
        show(ui, window, library, work, around, &mut commands);
        self.worker.run(commands.core);
        files.run(commands.files);
        commands.app
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    /// For what comes from outside of the window: [`Library::open_at`], [`Library::visible`],
    /// [`Library::words_changed`]. Ask for a frame after it.
    pub fn act(&mut self, act: impl FnOnce(&mut Library) -> Vec<Command>) {
        self.worker.run(act(&mut self.library));
    }

    /// Takes the name that is typed, and gives what to save.
    pub fn close(mut self, work: &mut Work, files: &FileWorker) -> Saved {
        self.library.end_name(End::Left);
        let told = work.tell(Some(&mut self.library));
        self.worker.run(told.library);
        files.run(told.files);
        let (memory, commands) = self.library.close();
        self.worker.run(commands);
        Saved {
            memory,
            columns: self.ui.columns,
        }
    }
}
