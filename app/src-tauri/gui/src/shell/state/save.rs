//! The dialogs for files. One is open at a time, none of them holds up a frame, and what somebody picks is
//! for what the dialog was opened with.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use egui::Pos2;
use notedown_app_core::library::CHANGED;
use notedown_app_core::notes::NoteSummary;
use notedown_app_core::page_image::{NOT_SHARED, PageAction, SAVE_OPEN};
use notedown_app_core::save_markdown::{ERROR_TITLE, file_name, write_atomically};
use notedown_app_core::state::expand_home;
use notedown_app_model::actions::{FolderAt, Item};
use notedown_app_model::page_images::Png;
use notedown_app_model::pdfs::PdfPlace;
use notedown_app_model::settings::Answer;
use notedown_app_model::settings::ocr::OcrAnswer;

use super::super::engine::Saves;
use super::super::inbox::{Message, Window};
use super::{Dialog, DialogKind, Effect, State, library_id};
use crate::library::PageDo;

/// The dialog that is open, or that opens as soon as its folder is known.
pub(super) struct Ask {
    number: u64,
    /// Whose notes were there then.
    account: Option<String>,
    what: Asked,
}

pub(super) enum Asked {
    /// The text of the note with this key. `None` until it is known that it has one.
    Text {
        key: Option<String>,
        from_menu: bool,
    },
    Image {
        png: Png,
        name: String,
    },
    Pdf(PdfPlace),
    Files(FolderAt),
    /// The folder with the notes, for the page Server.
    DataFolder,
    /// The folder for the Markdown, for the page OCR.
    MarkdownFolder,
    /// The folder for a new backup and the .snbak file, for the page Setup.
    BackupFolder,
    Snbak,
    /// Where the model of the handwriting goes. A thread waits for it.
    Export(mpsc::Sender<PathBuf>),
}

impl Asked {
    /// Its dialog hangs on the settings.
    fn is_of_settings(&self) -> bool {
        matches!(
            self,
            Self::DataFolder
                | Self::MarkdownFolder
                | Self::BackupFolder
                | Self::Snbak
                | Self::Export(_)
        )
    }
}

const NOT_SAVED: &str = "The file was not saved.";

impl State {
    /// Opens a dialog in the state, when there is none.
    fn begin(&mut self, what: Asked) -> u64 {
        self.last_ask += 1;
        let number = self.last_ask;
        self.ask = Some(Ask {
            number,
            account: self.account.clone(),
            what,
        });
        number
    }

    /// Says it where the user is: in the library, or in a message of macOS without one.
    pub(super) fn say(&mut self, why: String, from_menu: bool, out: &mut Vec<Effect>) {
        if from_menu || self.library.is_none() {
            let title = if from_menu { ERROR_TITLE } else { "Notedown" };
            out.push(Effect::Alert { title, text: why });
        } else {
            self.act(|library| {
                library.say(why);
                Vec::new()
            });
        }
    }

    /// "Save Markdown..." is on for a note with a text, while the library is in front and no dialog is
    /// open.
    pub(super) fn save_item(&mut self, out: &mut Vec<Effect>) {
        let is_on = self.can_save && self.in_front == Some(Window::Library) && self.ask.is_none();
        if std::mem::replace(&mut self.save_item, is_on) != is_on {
            out.push(Effect::SaveItem(is_on));
        }
    }

    pub(super) fn save_from_menu(&mut self, out: &mut Vec<Effect>) {
        let open = self.library.as_ref();
        if let Some(item) = open.and_then(|open| open.note_to_save()) {
            self.save_text(&item, true, out);
        }
    }

    pub(super) fn save_text(&mut self, item: &Item, from_menu: bool, out: &mut Vec<Effect>) {
        if self.ask.is_some() {
            return self.say(SAVE_OPEN.to_owned(), from_menu, out);
        }
        let key = None;
        let number = self.begin(Asked::Text { key, from_menu });
        self.saves_text(true);
        self.save_item(out);
        let path = item.path.clone();
        self.worker.run(
            move || Message::NoteToSave(number, Err(NOT_SAVED.to_owned())),
            move |engine| {
                let note = engine.note_with_text(&path);
                let note = note.map(|note| (note, engine.save_folder(Saves::Text)));
                Message::NoteToSave(number, note)
            },
        );
    }

    fn saves_text(&mut self, is_on: bool) {
        self.act(|library| {
            library.saves(is_on);
            Vec::new()
        });
    }

    pub(super) fn note_to_save(
        &mut self,
        number: u64,
        note: Result<(NoteSummary, PathBuf), String>,
        out: &mut Vec<Effect>,
    ) {
        let ask = self.ask.as_mut().filter(|ask| ask.number == number);
        let Some(Asked::Text { key, from_menu }) = ask.map(|ask| &mut ask.what) else {
            return;
        };
        match note {
            Ok((note, folder)) => {
                *key = Some(note.key);
                let name = file_name(&note.title);
                out.push(save_dialog(number, name, folder, "md"));
            }
            Err(why) => {
                let from_menu = *from_menu;
                self.ask = None;
                self.saves_text(false);
                self.save_item(out);
                self.say(why, from_menu, out);
            }
        }
    }

    pub(super) fn save_pdf(&mut self, place: PdfPlace) {
        // Without a word: `Work` turns the entry on again when the place is dropped.
        if self.ask.is_none() {
            let number = self.begin(Asked::Pdf(place));
            self.look_for_folder(number, Saves::Text);
        }
    }

    pub(super) fn page(&mut self, page: PageDo, out: &mut Vec<Effect>) {
        match page.action {
            PageAction::Copy => out.push(Effect::CopyImage(page.png)),
            PageAction::Save if self.ask.is_some() => {
                self.say(SAVE_OPEN.to_owned(), false, out);
            }
            PageAction::Save => {
                let PageDo { png, name, .. } = page;
                let number = self.begin(Asked::Image { png, name });
                self.look_for_folder(number, Saves::Image);
            }
            PageAction::Share => self.share(page.png, page.name, page.at),
        }
    }

    fn share(&self, png: Png, name: String, at: Pos2) {
        self.worker.run(
            move || Message::Share(Err(NOT_SHARED.to_owned()), at),
            move |engine| Message::Share(engine.share_file(&name, png.bytes()), at),
        );
    }

    /// It can block, when the folder of the last save is on a server.
    fn look_for_folder(&self, number: u64, what: Saves) {
        self.worker.run(
            move || Message::SaveFolder(number, PathBuf::new()),
            move |engine| Message::SaveFolder(number, engine.save_folder(what)),
        );
    }

    pub(super) fn save_folder(&mut self, number: u64, folder: PathBuf, out: &mut Vec<Effect>) {
        let ask = self.ask.as_ref().filter(|ask| ask.number == number);
        let dialog = match ask.map(|ask| &ask.what) {
            Some(Asked::Image { name, .. }) => save_dialog(number, name.clone(), folder, "png"),
            Some(Asked::Pdf(place)) => {
                save_dialog(number, place.file_name().to_owned(), folder, "pdf")
            }
            _ => return,
        };
        out.push(dialog);
        self.save_item(out);
    }

    pub(super) fn ask_files(&mut self, folder: FolderAt, out: &mut Vec<Effect>) {
        if self.ask.is_some() {
            return self.say(SAVE_OPEN.to_owned(), false, out);
        }
        let number = self.begin(Asked::Files(folder));
        out.push(Effect::Ask(Dialog {
            number,
            what: DialogKind::Open,
        }));
        self.save_item(out);
    }

    /// For one of the folders of the settings, or for the .snbak file.
    pub(super) fn ask_folder(&mut self, what: Asked, from: &str, out: &mut Vec<Effect>) {
        if self.ask.is_some() {
            let text = SAVE_OPEN.to_owned();
            return out.push(Effect::Alert {
                title: "Notedown",
                text,
            });
        }
        // A folder that is no whole path begins where macOS wants.
        let from = expand_home(Path::new(from)).unwrap_or_default();
        let folder = |says| DialogKind::Folder { from, says };
        let kind = match what {
            Asked::MarkdownFolder => folder(Some("Choose the Markdown folder")),
            Asked::BackupFolder => folder(Some("Choose an empty folder for the backup")),
            Asked::Snbak => DialogKind::File {
                says: "Choose the .snbak file",
                kind: "snbak",
            },
            _ => folder(None),
        };
        let number = self.begin(what);
        out.push(Effect::Ask(Dialog { number, what: kind }));
        self.save_item(out);
    }

    /// The model of the handwriting goes into a file. When `to` is dropped, nothing is saved and nothing
    /// is said, as after Cancel.
    pub(super) fn ask_export(
        &mut self,
        folder: PathBuf,
        to: mpsc::Sender<PathBuf>,
        out: &mut Vec<Effect>,
    ) {
        if self.ask.is_some() || self.settings.is_none() {
            return;
        }
        let number = self.begin(Asked::Export(to));
        out.push(Effect::Ask(Dialog {
            number,
            what: DialogKind::Save {
                name: "my-hand.fchw".to_owned(),
                folder,
                kind: "fchw",
                on: Window::Settings,
            },
        }));
        self.save_item(out);
    }

    /// The settings close, and a dialog on them too.
    pub(super) fn drop_settings_dialog(&mut self) {
        self.ask.take_if(|ask| ask.what.is_of_settings());
    }

    /// The dialog closed, with nothing in `paths` after Cancel.
    pub(super) fn picked(
        &mut self,
        number: u64,
        mut paths: Vec<PathBuf>,
        now_ms: u64,
        out: &mut Vec<Effect>,
    ) {
        let Some(ask) = self.ask.take_if(|ask| ask.number == number) else {
            return;
        };
        self.save_item(out);
        let Ask { account, what, .. } = ask;
        if what.is_of_settings() {
            let Some(path) = paths.pop() else {
                return;
            };
            return match what {
                // The core looks itself whether somebody else is logged in now.
                Asked::Export(to) => drop(to.send(path)),
                Asked::MarkdownFolder if account != self.engine.account() => {
                    let why = Err(CHANGED.to_owned());
                    self.answered(Answer::Ocr(OcrAnswer::FolderSet(why)), now_ms, out);
                }
                Asked::MarkdownFolder => self.answered(Answer::MarkdownFolder(path), now_ms, out),
                // The page is another one for somebody else, and it asks anew.
                Asked::BackupFolder | Asked::Snbak if account != self.engine.account() => {}
                Asked::BackupFolder => self.answered(Answer::BackupFolder(path), now_ms, out),
                Asked::Snbak => self.answered(Answer::SnbakFile(path), now_ms, out),
                _ => self.answered(Answer::Folder(path), now_ms, out),
            };
        }
        // It would be a note of somebody else, or go to them. The core can know it before a message says so.
        if !paths.is_empty() && account != self.engine.account() {
            let from_menu = match what {
                Asked::Text { from_menu, .. } => from_menu,
                _ => false,
            };
            drop(what);
            self.saves_text(false);
            return self.say(CHANGED.to_owned(), from_menu, out);
        }
        match (what, paths.is_empty()) {
            (Asked::Files(folder), false) => {
                self.files.run(self.work.add_files(paths, Some(&folder)));
            }
            (Asked::Pdf(place), false) => {
                // A rename or another account that came while the dialog was open.
                self.take_files(now_ms);
                self.files.run(self.work.save_pdf(place, paths.remove(0)));
            }
            (Asked::Image { png, .. }, false) => {
                let target = paths.remove(0);
                self.write(Saves::Image, target, false, out, move |_| {
                    Ok(png.bytes().to_vec())
                });
            }
            (Asked::Text { key, from_menu }, false) => {
                let (target, key) = (paths.remove(0), key.unwrap_or_default());
                self.write(Saves::Text, target, from_menu, out, move |engine| {
                    let text = engine.markdown(&key, account.as_deref());
                    text.map(String::into_bytes)
                });
            }
            (Asked::Text { .. }, true) => self.saves_text(false),
            (_, true) => {}
            (
                Asked::DataFolder
                | Asked::MarkdownFolder
                | Asked::BackupFolder
                | Asked::Snbak
                | Asked::Export(_),
                _,
            ) => {}
        }
        self.ctx.request_repaint_of(library_id());
    }

    fn write(
        &mut self,
        what: Saves,
        target: PathBuf,
        from_menu: bool,
        out: &mut Vec<Effect>,
        read: impl FnOnce(&dyn super::Engine) -> Result<Vec<u8>, String> + Send + 'static,
    ) {
        self.writing += 1;
        // From here on it counts as something that runs, so no update can come in between.
        if let Err(why) = self.engine.may_start() {
            return self.saved(Err(why), from_menu, out);
        }
        self.worker.run(
            move || Message::Saved(Err(NOT_SAVED.to_owned()), from_menu),
            move |engine| {
                let saved = read(engine).and_then(|bytes| write_atomically(&target, bytes));
                if let (Ok(()), Some(folder)) = (&saved, target.parent().map(Path::to_owned)) {
                    engine.keep_save_folder(what, &folder);
                }
                Message::Saved(saved, from_menu)
            },
        );
    }

    pub(super) fn saved(
        &mut self,
        answer: Result<(), String>,
        from_menu: bool,
        out: &mut Vec<Effect>,
    ) {
        self.writing = self.writing.saturating_sub(1);
        let is_text = |ask: &Ask| matches!(ask.what, Asked::Text { .. });
        if !self.ask.as_ref().is_some_and(is_text) {
            self.saves_text(false);
        }
        if let Err(why) = answer {
            self.say(why, from_menu, out);
        }
    }
}

fn save_dialog(number: u64, name: String, folder: PathBuf, kind: &'static str) -> Effect {
    Effect::Ask(Dialog {
        number,
        what: DialogKind::Save {
            name,
            folder,
            kind,
            on: Window::Library,
        },
    })
}
