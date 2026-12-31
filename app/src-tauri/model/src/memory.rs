//! What the windows remember over a restart, in the file [`FILE`] beside the settings of the app.
//!
//! The released app does not know this file, so nothing here can harm its settings. The file is read
//! value by value: one that is missing, broken or of a later version gives its default, and the others
//! stay.

use std::path::Path;

use notedown_app_core::save_markdown::write_private_atomically;
use serde_json::{Map, Value, json};

use crate::SettingsPage;
use crate::library::Memory;
use crate::paths::is_in_tree;
use crate::place::At;
use crate::sort::{ListKind, Sort, Sorts};
use crate::text::silent;

pub const FILE: &str = "windows.json";

const VERSION: u32 = 1;
/// No screen is so far away.
const FAR: f64 = 100_000.0;
/// The most letters of the number of a version.
const LONGEST_VERSION: usize = 40;
/// The kinds of lists, by their names in the file.
const LISTS: [(&str, ListKind); 3] = [
    ("notes", ListKind::Notes),
    ("folder", ListKind::Folder),
    ("bin", ListKind::Bin),
];

/// Where a window was, in points. The left top corner of the first screen is 0, 0, and `y` goes down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What the library shows when it opens after a start of the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpensWith {
    New,
    /// The folder, the list or the bin that was open last.
    #[default]
    Last,
}

impl OpensWith {
    pub const ALL: [Self; 2] = [Self::New, Self::Last];

    pub fn title(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Last => "Last folder",
        }
    }
}

/// How the user made the parts of the library window. `None` is as it comes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColumnsMemory {
    pub sidebar: Option<f32>,
    pub list: Option<f32>,
    /// A share from 0 to 1.
    pub pages: Option<f32>,
    pub markdown: Option<bool>,
}

#[derive(Clone, PartialEq)]
pub struct WindowMemory {
    pub library: Memory,
    pub opens_with: OpensWith,
    pub library_frame: Option<Frame>,
    pub columns: ColumnsMemory,
    pub settings_page: SettingsPage,
    pub settings_frame: Option<Frame>,
    /// The version that was found and is not installed yet.
    pub update: Option<String>,
}

silent!(WindowMemory);

impl Default for WindowMemory {
    fn default() -> Self {
        Self {
            library: Memory::default(),
            opens_with: OpensWith::default(),
            library_frame: None,
            columns: ColumnsMemory::default(),
            settings_page: SettingsPage::General,
            settings_frame: None,
            update: None,
        }
    }
}

impl WindowMemory {
    /// What is in the folder `config`. It can block.
    pub fn read(config: &Path) -> Self {
        std::fs::read_to_string(config.join(FILE))
            .map(|text| Self::of_text(&text))
            .unwrap_or_default()
    }

    /// Writes it whole or not at all. It can block. The error has no name of a note.
    pub fn write(&self, config: &Path) -> Result<(), String> {
        std::fs::create_dir_all(config).map_err(|why| why.to_string())?;
        write_private_atomically(&config.join(FILE), self.to_text())
    }

    pub fn of_text(text: &str) -> Self {
        let json: Value = serde_json::from_str(text).unwrap_or_default();
        let (library, settings) = (&json["library"], &json["settings"]);
        let columns = &library["columns"];
        Self {
            library: Memory {
                account: words(&library["account"]),
                at: place(&library["at"]),
                open: folders(&library["open"]),
                note: words(&library["note"]),
                sorts: sorts(&library["sorts"]),
            },
            opens_with: match library["opensWith"].as_str() {
                Some("new") => OpensWith::New,
                _ => OpensWith::Last,
            },
            library_frame: frame(&library["frame"]),
            columns: ColumnsMemory {
                sidebar: size(&columns["sidebar"]),
                list: size(&columns["list"]),
                pages: size(&columns["pages"]).filter(|share| *share <= 1.0),
                markdown: columns["markdown"].as_bool(),
            },
            settings_page: settings["page"]
                .as_str()
                .and_then(SettingsPage::of_id)
                .unwrap_or(SettingsPage::General),
            settings_frame: frame(&settings["frame"]),
            update: words(&json["update"]).filter(|version| is_version(version)),
        }
    }

    pub fn to_text(&self) -> String {
        let Memory {
            account,
            at,
            open,
            note,
            sorts,
        } = &self.library;
        let at = match at {
            At::New => json!("new"),
            At::All => json!("all"),
            At::Bin => json!("bin"),
            At::Folder(path) => json!({ "folder": path }),
        };
        let sorts = LISTS.map(|(name, kind)| {
            let Sort { by, ascending } = sorts.get(kind);
            let sort = json!({ "by": by.id(), "ascending": ascending });
            (name.to_owned(), sort)
        });
        let ColumnsMemory {
            sidebar,
            list,
            pages,
            markdown,
        } = self.columns;
        let opens_with = match self.opens_with {
            OpensWith::New => "new",
            OpensWith::Last => "last",
        };
        let json = json!({
            "version": VERSION,
            "library": {
                "opensWith": opens_with,
                "frame": self.library_frame.map(frame_json),
                "columns": {
                    "sidebar": sidebar,
                    "list": list,
                    "pages": pages,
                    "markdown": markdown,
                },
                "account": account,
                "at": at,
                "open": open,
                "note": note,
                "sorts": Map::from_iter(sorts),
            },
            "settings": {
                "page": self.settings_page.id(),
                "frame": self.settings_frame.map(frame_json),
            },
            "update": self.update,
        });
        format!("{json:#}\n")
    }
}

fn frame_json(frame: Frame) -> Value {
    json!({ "x": frame.x, "y": frame.y, "width": frame.width, "height": frame.height })
}

fn words(json: &Value) -> Option<String> {
    json.as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn number(json: &Value) -> Option<f32> {
    let number = json.as_f64().filter(|number| number.abs() < FAR)?;
    Some(number as f32)
}

fn size(json: &Value) -> Option<f32> {
    number(json).filter(|size| *size > 0.0)
}

fn frame(json: &Value) -> Option<Frame> {
    Some(Frame {
        x: number(&json["x"])?,
        y: number(&json["y"])?,
        width: size(&json["width"])?,
        height: size(&json["height"])?,
    })
}

fn place(json: &Value) -> At {
    match json.as_str() {
        Some("all") => At::All,
        Some("bin") => At::Bin,
        Some(_) => At::New,
        None => match words(&json["folder"]).filter(|path| is_in_tree(path)) {
            Some(path) => At::Folder(path),
            None => At::New,
        },
    }
}

fn folders(json: &Value) -> Vec<String> {
    let all = json.as_array().into_iter().flatten();
    all.filter_map(words)
        .filter(|path| is_in_tree(path))
        .collect()
}

fn sorts(json: &Value) -> Sorts {
    let mut sorts = Sorts::default();
    for (name, kind) in LISTS {
        let (by, ascending) = (&json[name]["by"], &json[name]["ascending"]);
        if let (Some(by), Some(ascending)) = (by.as_str(), ascending.as_bool())
            && let Some(sort) = Sort::saved(kind, by, ascending)
        {
            sorts.set(kind, sort);
        }
    }
    sorts
}

/// It comes into a line of the small window.
fn is_version(text: &str) -> bool {
    text.len() <= LONGEST_VERSION && text.chars().all(|sign| sign.is_ascii_graphic())
}
