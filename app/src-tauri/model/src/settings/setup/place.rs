//! Step 1 of the setup: the folders that were found on this Mac, the place, and the start.

use std::path::{Path, PathBuf};

use notedown_app_core::config::{Mode, without_userinfo};
use notedown_app_core::setup::ExistingFolder;

use super::super::checklist::start_offered;
use super::super::server::{Run, ServerForm, Where};
use super::super::{Ask, Settings, Tone};
use crate::SettingsPage;
use crate::text::{NAME, one_line, silent};

/// What was found on this Mac.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The home folder, which shows as "~".
    pub home: Option<PathBuf>,
    pub folders: Vec<ExistingFolder>,
}

impl Found {
    pub(in crate::settings) fn texts(&self) -> Vec<&str> {
        let folders = self.folders.iter().flat_map(|folder| {
            let accounts = folder.server.iter().flat_map(|server| &server.accounts);
            let names = accounts.flat_map(|account| [account.slug.as_str(), &account.email]);
            let url = folder.pipeline.iter().filter_map(|one| one.url.as_deref());
            folder.path.to_str().into_iter().chain(names).chain(url)
        });
        folders.collect()
    }
}

/// A folder that was found on this Mac.
#[derive(Clone, PartialEq, Eq)]
pub struct FoundRow {
    pub note: String,
    /// The config uses it. Else it has the button "Use it".
    pub is_used: bool,
}

silent!(Found, FoundRow);

/// A path with the home folder as "~".
pub(in crate::settings) fn short_path(path: &Path, home: Option<&Path>) -> String {
    let home = home.filter(|home| home.components().count() > 1);
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The place that "Use it" saves. A folder with a server and an OCR counts as the one of a server.
fn place_of(folder: &ExistingFolder) -> ServerForm {
    let url = found_url(folder);
    let (runs, address) = match &folder.server {
        Some(_) => (Where::Here, String::new()),
        None => (Where::Elsewhere, url.unwrap_or_default()),
    };
    ServerForm::new(runs, address, folder.path.display().to_string())
}

/// The server of an OCR on this Mac. A login can stand in its file, and nobody may see that.
fn found_url(folder: &ExistingFolder) -> Option<String> {
    let url = folder.pipeline.as_ref()?.url.as_deref();
    url.map(without_userinfo)
}

fn found_line(folder: &ExistingFolder, home: Option<&Path>) -> String {
    let place = one_line(&short_path(&folder.path, home), NAME);
    if let Some(server) = &folder.server {
        let names = server.accounts.iter();
        let names: Vec<_> = names.map(|one| one_line(&one.slug, NAME)).collect();
        let accounts = match &names[..] {
            [] => String::new(),
            [one] => format!(" with the account {one}"),
            [before @ .., last] => format!(" with the accounts {} and {last}", before.join(", ")),
        };
        return format!("Notedown found a server folder in {place}{accounts}.");
    }
    let to = found_url(folder).map(|url| format!(" to {}", one_line(&url, NAME)));
    let to = to.unwrap_or_default();
    format!("Notedown found an OCR connection in {place}{to}.")
}

/// Step 1. The fields are [`super::super::server::Server::form`]; to save and the question before it are the ones of
/// the page Server.
impl Settings {
    pub fn found_folders(&self) -> Vec<FoundRow> {
        let home = self.setup.found.home.as_deref();
        let folders = self.setup.found.folders.iter();
        let rows = folders.map(|folder| FoundRow {
            note: found_line(folder, home),
            is_used: !place_of(folder).is_changed(&self.config),
        });
        rows.collect()
    }

    /// "Use it" on the row with this number: saves the folder, or asks first when that deletes the login.
    pub fn use_folder(&mut self, row: usize) -> Vec<Ask> {
        let Some(folder) = self.setup.found.folders.get(row) else {
            return Vec::new();
        };
        let accounts = folder.server.iter().flat_map(|server| &server.accounts);
        let mut emails = accounts.map(|account| &account.email);
        let email = match (emails.next(), emails.next()) {
            (Some(only), None) => Some(only.clone()),
            _ => None,
        };
        let form = place_of(folder);
        let before = std::mem::replace(&mut self.server.form, form);
        if !self.can_save() {
            self.server.form = before;
            return Vec::new();
        }
        let asks = self.save_place();
        self.setup.before_use = Some(before);
        self.setup.found_email = email;
        asks
    }

    /// The place was not saved, so the form is as it was before "Use it".
    pub(in crate::settings) fn forget_use(&mut self) {
        self.setup.found_email = None;
        if let Some(before) = self.setup.before_use.take() {
            self.server.form = before;
        }
    }

    /// Another place needs another folder, unless somebody typed or picked one.
    pub fn choose_where(&mut self, runs: Where) {
        let form = &mut self.server.form;
        form.runs = runs;
        if form.folder != self.setup.own_folder {
            return;
        }
        let now = ServerForm::of(&self.config);
        let is_saved = self.config.mode != Mode::NotSet && now.runs == runs;
        // The OCR of another machine stays out of the folder of a server.
        let found = &self.setup.found;
        let mut folders = found.folders.iter();
        let has_server = folders.any(|folder| {
            let path = short_path(&folder.path, found.home.as_deref());
            folder.server.is_some() && path == "~/notedown-data"
        });
        form.pick(match has_server && runs == Where::Elsewhere && !is_saved {
            true => "~/notedown-mac".to_owned(),
            false => now.folder,
        });
        self.setup.own_folder.clone_from(&form.folder);
    }

    /// The place was saved, or not.
    pub(in crate::settings) fn setup_saved(&mut self, is_saved: bool) -> Vec<Ask> {
        if self.page != SettingsPage::Setup {
            return Vec::new();
        }
        if !is_saved {
            self.forget_use();
            return Vec::new();
        }
        let found = self.setup.found_email.take();
        if let Some(email) = found.or_else(|| self.config.email.clone()) {
            self.account.email = email;
        }
        self.setup.before_use = None;
        self.setup.own_folder = self.config.data_dir.display().to_string();
        self.setup.not_connected = None;
        vec![self.setup.look()]
    }

    /// The note of the row "Start". `None` when there is nothing to start.
    pub fn start_note(&self) -> Option<(&str, Tone)> {
        let note = match self.server.run_note() {
            Some(why) => (why, Tone::Bad),
            None => (
                "Start runs the server and the OCR on this Mac.",
                Tone::Plain,
            ),
        };
        self.with_facts(start_offered).then_some(note)
    }

    pub fn start_server(&mut self) -> Vec<Ask> {
        match self.start_note().is_some() {
            true => self.run(Run::Start),
            false => Vec::new(),
        }
    }

    /// The row "Start at login", after the first save of "This Mac" turned that on.
    pub fn at_login_note(&self) -> Option<&'static str> {
        let note = "Start at login is on, so the Supernote can always sync.";
        self.setup.at_login_came.then_some(note)
    }

    pub(in crate::settings) fn were_found(&mut self, number: u64, found: Found) {
        if number == self.setup.looks {
            self.setup.found = found;
        }
    }
}
