//! The setup's calls of the bundled `notedown` that need a password: a new account on this
//! Mac (`cloud account add`) and the pipeline's connection to a server on another machine
//! (`connect`). The password goes to the sidecar over stdin only
//! ([`process::run_with_password`]), and no error text that holds it comes back. Also what
//! the data folders on this Mac already hold, so the setup can use them.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use zeroize::Zeroize as _;

use crate::config::{
    AppConfig, Mode, SyncCheck, existing_setup, pipeline_server_url, without_userinfo,
};
use crate::import_job::{BackupFolder, backup_folder_state};
use crate::library::Library;
use crate::login::{self, LoginGate, Password};
use crate::pause::local_day;
use crate::place::log_in_to;
use crate::process::{self, SpawnFn};
use crate::rest::{Rest, RestError};
use crate::serve_info::ServeInfo;
use crate::state::{ConfigAnswer, ConfigState};
use crate::token::{TokenStore, token_key};

/// How long `cloud account add` and `connect` may take.
pub const SETUP_TIMEOUT: Duration = Duration::from_secs(30);
/// How the pipeline's token is listed on the server.
pub const PIPELINE_NAME: &str = "Notedown for Mac pipeline";
/// What an error text that holds the password is replaced with.
pub const COMMAND_FAILED: &str = "The command failed.";
/// The account was made, but the login after it failed.
pub const ACCOUNT_MADE: &str = "The account is made. Log in with it.";
/// What a new account answers in Remote mode (without a mode: [`login::NO_MODE`]).
pub const NOT_HERE: &str = "Accounts on another machine are made there.";
/// What the pipeline connection answers outside Remote mode.
pub const ONLY_REMOTE: &str = "Only a server on another machine needs this connection.";
/// What the pipeline connection answers without an e-mail in the config.
pub const LOG_IN_FIRST: &str = "Log in first.";
/// What an account name that `cloud account add` would refuse answers, before the spawn.
pub const BAD_SLUG: &str =
    "The account name must be 1 to 64 of a-z, 0-9, - and _, starting with a letter or digit.";

/// The bundled `notedown` for the setup's calls.
pub struct Sidecar(pub SpawnFn);

/// Makes the account `slug` in the server folder `data_dir`:
/// `cloud account --data <dir> add <slug> --email <email> --password-stdin`, within
/// [`SETUP_TIMEOUT`].
pub fn create_account(
    spawn: &SpawnFn,
    data_dir: &Path,
    slug: &str,
    email: &str,
    password: &Password,
) -> Result<(), String> {
    password.one_line()?;
    if !valid_slug(slug) {
        return Err(BAD_SLUG.to_owned());
    }
    let args = vec![
        "cloud".to_owned(),
        "account".to_owned(),
        "--data".to_owned(),
        data_dir.display().to_string(),
        "add".to_owned(),
        slug.to_owned(),
        "--email".to_owned(),
        email.trim().to_owned(),
        "--password-stdin".to_owned(),
    ];
    run(spawn, &args, password)
}

/// The rule of `cloud account add`: 1 to 64 of `a-z 0-9 - _`, starting with a letter or a
/// digit. Checked here too, so no account name can pass for an option of the command.
pub(crate) fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && slug.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Runs a call with the password on stdin; a failure is the sidecar's error text, and an
/// error text that holds the password is [`COMMAND_FAILED`].
fn run(spawn: &SpawnFn, args: &[String], password: &Password) -> Result<(), String> {
    let result = match process::run_with_password(spawn, args, password, SETUP_TIMEOUT) {
        Ok(output) if output.status.success() => Ok(()),
        Ok(mut output) => {
            let text = process::error_text(&output.stderr, output.status);
            output.stderr.zeroize();
            Err(text)
        }
        Err(error) => Err(error),
    };
    result.map_err(|text| without_password(text, password))
}

/// `text`, or [`COMMAND_FAILED`] when it holds the password. A password that is not one line
/// never reached the sidecar, so its text cannot be in the answer.
fn without_password(mut text: String, password: &Password) -> String {
    match password.one_line() {
        Ok(line) if text.contains(line) => {
            text.zeroize();
            COMMAND_FAILED.to_owned()
        }
        _ => text,
    }
}

/// Connects the pipeline in `data_dir` to the server at `url` (its address without
/// `/rest/v1`): `connect <url> --data <dir> --email <email> --password-stdin --name
/// "Notedown for Mac pipeline"`, within [`SETUP_TIMEOUT`]. The CLI writes `pipeline.toml` and
/// the pipeline's read token.
pub fn connect_pipeline(
    spawn: &SpawnFn,
    url: &str,
    data_dir: &Path,
    email: &str,
    password: &Password,
) -> Result<(), String> {
    password.one_line()?;
    let url = url.trim().trim_end_matches('/');
    let url = url
        .strip_suffix("/rest/v1")
        .unwrap_or(url)
        .trim_end_matches('/');
    let args = vec![
        "connect".to_owned(),
        url.to_owned(),
        "--data".to_owned(),
        data_dir.display().to_string(),
        "--email".to_owned(),
        email.trim().to_owned(),
        "--password-stdin".to_owned(),
        "--name".to_owned(),
        PIPELINE_NAME.to_owned(),
    ];
    run(spawn, &args, password)
}

/// The new account on this Mac, then a login with it as Log in does. When the account was
/// made but the login failed, the answer says so: the form then offers Log in.
#[allow(clippy::too_many_arguments)]
pub fn create_and_log_in(
    spawn: &SpawnFn,
    gate: &LoginGate,
    state: &ConfigState,
    serve_info: &ServeInfo,
    store: &dyn TokenStore,
    library: &Library,
    slug: &str,
    email: &str,
    password: &Password,
) -> Result<ConfigAnswer, String> {
    let config = state.current();
    match config.mode {
        Mode::Local => {}
        Mode::Remote => return Err(NOT_HERE.to_owned()),
        Mode::NotSet => return Err(login::NO_MODE.to_owned()),
    }
    create_account(spawn, &config.data_dir, slug, email, password)?;
    log_in_to(gate, state, serve_info, store, library, email, password)
        .map_err(|_| ACCOUNT_MADE.to_owned())
}

/// The pipeline connection for the config: its server address, its folder and its e-mail.
pub fn connect_configured(
    spawn: &SpawnFn,
    config: &AppConfig,
    password: &Password,
) -> Result<(), String> {
    let url = match (config.mode, config.server_url.as_deref()) {
        (Mode::Remote, Some(url)) => url,
        _ => return Err(ONLY_REMOTE.to_owned()),
    };
    let Some(email) = config.email.as_deref().filter(|e| !e.trim().is_empty()) else {
        return Err(LOG_IN_FIRST.to_owned());
    };
    connect_pipeline(spawn, url, &config.data_dir, email, password)
}

/// A data folder on this Mac that holds a server, a pipeline or both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExistingFolder {
    pub path: PathBuf,
    pub server: Option<ServerFolder>,
    pub pipeline: Option<PipelineFolder>,
}

/// The server part of a folder: its accounts, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerFolder {
    pub accounts: Vec<ExistingAccount>,
}

/// One account of a server folder, from its `account.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExistingAccount {
    pub slug: String,
    pub email: String,
    /// `cloud import` of a device backup is done.
    pub imported: bool,
}

/// The pipeline part of a folder: the server it reads from (`[server] url` of
/// `pipeline.toml`), when the file names one.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineFolder {
    pub url: Option<String>,
}

/// Without a login in the address.
impl std::fmt::Debug for PipelineFolder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let url = self.url.as_deref().map(without_userinfo);
        f.debug_struct("PipelineFolder").field("url", &url).finish()
    }
}

/// What each folder holds: only folders with a server or a pipeline, each path once.
pub fn existing_details(dirs: &[PathBuf]) -> Vec<ExistingFolder> {
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut found = Vec::new();
    for dir in dirs {
        // The same folder written another way (a link, `/tmp` and `/private/tmp`) is one.
        let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
        if seen.contains(&real) {
            continue;
        }
        seen.push(real);
        let what = existing_setup(dir);
        let server = what.server.then(|| ServerFolder {
            accounts: accounts_in(dir),
        });
        let pipeline = what.pipeline.then(|| PipelineFolder {
            url: pipeline_server_url(dir),
        });
        if server.is_some() || pipeline.is_some() {
            found.push(ExistingFolder {
                path: dir.clone(),
                server,
                pipeline,
            });
        }
    }
    found
}

/// `account.json` as far as the setup reads it; the other fields (the password hash among
/// them) are never read.
#[derive(Deserialize)]
struct AccountFile {
    slug: String,
    email: String,
    #[serde(default)]
    imported: Option<serde_json::Value>,
}

/// The accounts of the server folder `dir`, by name; a file that is not readable is skipped.
fn accounts_in(dir: &Path) -> Vec<ExistingAccount> {
    let Ok(entries) = std::fs::read_dir(dir.join("accounts")) else {
        return Vec::new();
    };
    let mut accounts: Vec<ExistingAccount> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let text = std::fs::read_to_string(entry.path().join("account.json")).ok()?;
            let file: AccountFile = serde_json::from_str(&text).ok()?;
            Some(ExistingAccount {
                slug: file.slug,
                email: file.email,
                imported: file.imported.is_some_and(|v| !v.is_null()),
            })
        })
        .collect();
    accounts.sort_by(|a, b| a.slug.cmp(&b.slug));
    accounts
}

/// Where the setup looks for an earlier installation: the config's folder, and `notedown-data` and
/// `notedown-mac` in the `home` folder.
pub fn setup_folders(config: &AppConfig, home: Option<&Path>) -> Vec<PathBuf> {
    let usual = home.map(|home| ["notedown-data", "notedown-mac"].map(|name| home.join(name)));
    let own = std::iter::once(config.data_dir.clone());
    own.chain(usual.into_iter().flatten()).collect()
}

/// How many names of a backup folder are tried before one is taken without a look.
const BACKUP_NAMES: usize = 20;

/// The folder for a new backup of the Supernote: `supernote-backup-` with the local day of `now_ms` in the
/// `home` folder, then with `-2`, `-3` and so on, the first one that is missing or empty.
pub fn free_backup_folder(home: &Path, now_ms: u64) -> PathBuf {
    let day = local_day(now_ms).map(|day| format!("-{day}"));
    let base = format!("supernote-backup{}", day.unwrap_or_default());
    let folder = |n: usize| match n {
        0 => home.join(&base),
        n => home.join(format!("{base}-{}", n + 1)),
    };
    let is_free = |folder: &PathBuf| {
        let holds = backup_folder_state(folder);
        matches!(holds, BackupFolder::Missing | BackupFolder::Empty)
    };
    let mut folders = (0..BACKUP_NAMES).map(folder);
    // The start of the backup looks at it again.
    folders
        .find(is_free)
        .unwrap_or_else(|| folder(BACKUP_NAMES))
}

/// Rust saved a sync mark or the check of the first sync: the settings window reads the
/// config again.
pub const SETUP_RECORD_EVENT: &str = "setup-record";

/// How long `cloud journal tail` for the check of the first sync may take.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// The deletes a device sync can make on the server.
const FILE_DELETED: &str = "file.deleted";
const FOLDER_DELETED: &str = "folder.deleted";
const DIGEST_DELETED: &str = "digest.deleted";

/// The `end` of `GET /events`: the highest journal number of the server.
#[derive(Deserialize)]
struct EventsEnd {
    end: u64,
}

/// The highest journal number of the server, from `GET /events?from=0&limit=1`.
pub fn journal_end(rest: &Rest) -> Result<u64, RestError> {
    rest.get_json::<EventsEnd>("/events", &[("from", "0"), ("limit", "1")])
        .map(|page| page.end)
}

/// One line of `cloud journal tail`, as far as the check reads it.
#[derive(Deserialize)]
struct JournalLine {
    seq: u64,
    #[serde(default)]
    account: String,
    #[serde(default)]
    origin: String,
    #[serde(rename = "type", default)]
    kind: String,
}

/// What the first sync deleted on this Mac's server: the device deletes of the account
/// `slug` in `(mark, end]`, read with `cloud journal tail --data <dir> --from <mark+1>`
/// within [`CHECK_TIMEOUT`]. Files, folders and digests. The journal numbers follow one
/// another, so a first line after `mark + 1` (or none while `end` is past the mark) means
/// lines are gone: then what the sync did cannot be told.
pub fn sync_check_local(
    spawn: &SpawnFn,
    data_dir: &Path,
    slug: &str,
    mark: u64,
    end: u64,
) -> Result<SyncCheck, String> {
    let from = mark.saturating_add(1);
    let args = vec![
        "cloud".to_owned(),
        "journal".to_owned(),
        "tail".to_owned(),
        "--data".to_owned(),
        data_dir.display().to_string(),
        "--from".to_owned(),
        from.to_string(),
    ];
    let output = process::run_bounded(spawn, &args, CHECK_TIMEOUT)?;
    if !output.status.success() {
        return Err(process::error_text(&output.stderr, output.status));
    }
    let mut check = SyncCheck {
        digests: Some(0),
        ..SyncCheck::default()
    };
    let mut first: Option<u64> = None;
    for text in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(line) = serde_json::from_str::<JournalLine>(text) else {
            continue;
        };
        if line.seq < from {
            continue;
        }
        first.get_or_insert(line.seq);
        if line.seq > end {
            break;
        }
        if line.account != slug || line.origin != "device" {
            continue;
        }
        match line.kind.as_str() {
            FILE_DELETED => check.files += 1,
            FOLDER_DELETED => check.folders += 1,
            DIGEST_DELETED => check.digests = check.digests.map(|n| n + 1),
            _ => {}
        }
    }
    if end >= from && first != Some(from) {
        check.cannot_tell = true;
    }
    Ok(check)
}

/// One page of `GET /events`, as far as the checks read it.
#[derive(Deserialize)]
struct EventsPage {
    events: Vec<FileEvent>,
    next: u64,
    more: bool,
    gap: bool,
}

#[derive(Deserialize)]
struct FileEvent {
    seq: u64,
    #[serde(rename = "type")]
    kind: String,
    origin: String,
    /// The entry; a number for files and folders.
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    path: String,
    /// The device and the time of the change (the server's clock). Not read yet: one
    /// Supernote per account is the rule, so a count does not split devices.
    #[serde(default)]
    #[allow(dead_code)]
    device: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    ts: Option<u64>,
}

/// Whether [`each_event`] read every page up to the end.
#[derive(Debug, PartialEq, Eq)]
enum Paged {
    Done,
    /// It stopped after `pages` pages with more to read.
    Bounded,
    /// `may_start` said no before a page.
    OutOfTime,
}

/// Reads `GET /events` page by page from `from + 1` and hands each event in `(from, end]` to
/// `f`, with whether a page had a `gap`. At most `pages` pages, when given, and each page only
/// when `may_start` says yes.
fn each_event(
    rest: &Rest,
    from: u64,
    end: u64,
    pages: Option<usize>,
    mut may_start: impl FnMut() -> bool,
    mut f: impl FnMut(&FileEvent),
) -> Result<(Paged, bool), RestError> {
    let mut gap = false;
    let mut next = from.saturating_add(1);
    let mut read = 0;
    while next <= end {
        if pages.is_some_and(|most| read >= most) {
            return Ok((Paged::Bounded, gap));
        }
        if !may_start() {
            return Ok((Paged::OutOfTime, gap));
        }
        let query = next.to_string();
        let page = rest.get_json::<EventsPage>("/events", &[("from", query.as_str())])?;
        read += 1;
        gap |= page.gap;
        for event in page.events.iter().filter(|e| e.seq > from && e.seq <= end) {
            f(event);
        }
        // A page that does not move on would be asked again for ever.
        if !page.more || page.next <= next {
            break;
        }
        next = page.next;
    }
    Ok((Paged::Done, gap))
}

/// What the first sync deleted on a server on another machine: the device deletes of the
/// login's account in `(mark, end]`, page by page from `GET /events?from=<mark+1>`. Files and
/// folders only: digest events are not in `/events` (`digests` is `None`). A page with `gap`
/// means events are missing: then what the sync did cannot be told.
pub fn sync_check_remote(rest: &Rest, mark: u64, end: u64) -> Result<SyncCheck, RestError> {
    let mut check = SyncCheck::default();
    let (_, gap) = each_event(
        rest,
        mark,
        end,
        None,
        || true,
        |event| {
            if event.origin != "device" {
                return;
            }
            match event.kind.as_str() {
                FILE_DELETED => check.files += 1,
                FOLDER_DELETED => check.folders += 1,
                _ => {}
            }
        },
    )?;
    check.cannot_tell = gap;
    Ok(check)
}

/// The most pages of `GET /events` one count reads. The status waits for the count, so it is
/// bounded; a sync with more events than that has no number.
pub const COUNT_PAGES: usize = 50;

/// How many files the device changed in `(from, end]`: the distinct entries of the `file.*`
/// events with the origin `device`. Folders and the changes of others are not counted. `None`
/// when it cannot be told: a page with `gap`, or more than [`COUNT_PAGES`] pages.
pub fn count_device_files(rest: &Rest, from: u64, end: u64) -> Result<Option<u64>, RestError> {
    count_device_files_within(rest, from, end, || true)
}

/// The whole time one count may take, the journal end and the pages included: the status
/// waits for it.
pub const COUNT_BUDGET: Duration = Duration::from_secs(20);

/// The longest one REST call of the count may take.
pub const REST_PAGE_TIMEOUT: Duration = crate::poller::REQUEST_TIMEOUT;

/// Whether a REST call started `elapsed` after the count began ends within [`COUNT_BUDGET`].
pub fn page_fits(elapsed: Duration) -> bool {
    elapsed.saturating_add(REST_PAGE_TIMEOUT) <= COUNT_BUDGET
}

/// [`count_device_files`], reading a page only when `may_start` says yes. A count that has to
/// stop for it is an error: it is tried again later.
pub fn count_device_files_within(
    rest: &Rest,
    from: u64,
    end: u64,
    may_start: impl FnMut() -> bool,
) -> Result<Option<u64>, RestError> {
    let mut files = std::collections::BTreeSet::new();
    let (paged, gap) = each_event(rest, from, end, Some(COUNT_PAGES), may_start, |event| {
        if event.origin == "device" && event.kind.starts_with("file.") {
            // An event without an id is told apart by its path.
            files.insert(event.id.map_or_else(
                || (None, event.path.clone()),
                |id| (Some(id), String::new()),
            ));
        }
    })?;
    match paged {
        Paged::OutOfTime => {
            return Err(RestError::Failed(format!(
                "the count took longer than {} s",
                COUNT_BUDGET.as_secs()
            )));
        }
        Paged::Bounded => return Ok(None),
        Paged::Done if gap => return Ok(None),
        Paged::Done => {}
    }
    Ok(Some(files.len() as u64))
}

/// The check of the first sync of the login, for the Setup page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncState {
    pub checked: Option<SyncCheck>,
    pub acknowledged: bool,
}

/// The import of the login was done with the app, which took a sync mark then.
pub fn has_own_mark(config: &AppConfig) -> bool {
    let mark = config.setup.sync_mark.as_ref();
    token_key(config).is_some_and(|key| mark.is_some_and(|mark| mark.key == key))
}

/// The check of the first sync, when the mark is the login's; a mark of another server or
/// account is not this login's.
pub fn sync_state(config: &AppConfig) -> SyncState {
    if !has_own_mark(config) {
        return SyncState::default();
    }
    SyncState {
        checked: config.setup.sync_checked.clone(),
        acknowledged: config.setup.sync_acknowledged,
    }
}

#[cfg(test)]
mod tests;
