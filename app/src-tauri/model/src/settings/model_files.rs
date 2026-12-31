//! The files of the OCR model: their licences, the download with its pause, and what deletes them. The page
//! OCR shows it, and a step of the setup.

use notedown_app_core::links::model_page;
use notedown_app_core::model::{LicenceFile, ModelEvent, ModelState, Progress};

use super::{Ask, DID_NOT_WORK, Settings};
use crate::SettingsPage;
use crate::format::size;
use crate::text::silent;

pub const NOTE: &str = "Qwen3.5-4B reads your notes on your Mac.";
/// How much is loaded, about.
pub const SIZE: &str = "3.6 GB";

pub fn size_line() -> String {
    format!("About {SIZE}")
}

const READING: &str = "Reading the licences...";
/// An answer without a file. Nobody can say what is downloaded then.
const NO_LICENCES: &str = "The licences are not known.";

pub enum ModelAsk {
    /// What is on the disk. The answer has the same number.
    Read(u64),
    Licences,
    Download,
    /// Stops the download. What was loaded stays.
    Pause,
    Remove,
    CleanOld,
}

/// What came of a [`ModelAsk`]. The errors are for the user.
pub enum ModelAnswer {
    /// `None` when it could not be read.
    Read(u64, Option<ModelState>),
    Licences(Result<Vec<LicenceFile>, String>),
    Started(Result<(), String>),
    /// What is on the disk after a pause, or after something was deleted.
    Is(Result<ModelState, String>),
}

impl ModelAsk {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Read(_) => "ReadModel",
            Self::Licences => "Licences",
            Self::Download => "Download",
            Self::Pause => "PauseDownload",
            Self::Remove => "Remove",
            Self::CleanOld => "CleanOld",
        }
    }

    pub(super) fn lost(&self) -> ModelAnswer {
        let why = DID_NOT_WORK.to_owned();
        match self {
            Self::Read(number) => ModelAnswer::Read(*number, None),
            Self::Licences => ModelAnswer::Licences(Err(why)),
            Self::Download => ModelAnswer::Started(Err(why)),
            Self::Pause | Self::Remove | Self::CleanOld => ModelAnswer::Is(Err(why)),
        }
    }
}

impl ModelAnswer {
    pub(super) fn texts(&self) -> Vec<&str> {
        match self {
            Self::Read(_, Some(state)) | Self::Is(Ok(state)) => texts(state),
            Self::Licences(Ok(files)) => {
                let texts = files.iter().flat_map(|file| {
                    [&file.model, &file.licence, &file.licensor].map(String::as_str)
                });
                texts.collect()
            }
            Self::Licences(Err(why)) | Self::Started(Err(why)) | Self::Is(Err(why)) => vec![why],
            Self::Read(_, None) | Self::Started(Ok(())) => Vec::new(),
        }
    }
}

fn texts(state: &ModelState) -> Vec<&str> {
    let more = state.folder.iter().chain(&state.problem);
    more.chain(&state.files).map(String::as_str).collect()
}

/// Every text of an event that can have letters of any script, see [`super::Answer::texts`].
pub fn event_texts(event: &ModelEvent) -> Vec<&str> {
    match event {
        ModelEvent::Progress(_) => Vec::new(),
        ModelEvent::Ready(state) => texts(state),
        ModelEvent::Failed { text } => vec![text],
    }
}

/// The models of one licensor with one licence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LicenceGroup {
    /// The name of each, and its page on Hugging Face.
    pub models: Vec<(String, Option<String>)>,
    pub licensor: String,
    pub licence: String,
}

/// The groups in the order of the files, each model once. The program `notedown` groups its lines the same
/// way (`licence_lines` in `crates/notedown-ocr/src/model.rs`): a change here changes it there too.
pub fn licence_groups(files: &[LicenceFile]) -> Vec<LicenceGroup> {
    let mut groups: Vec<LicenceGroup> = Vec::new();
    for file in files {
        let same =
            |group: &LicenceGroup| group.licensor == file.licensor && group.licence == file.licence;
        let at = groups.iter().position(same).unwrap_or_else(|| {
            groups.push(LicenceGroup {
                models: Vec::new(),
                licensor: file.licensor.clone(),
                licence: file.licence.clone(),
            });
            groups.len() - 1
        });
        let models = &mut groups[at].models;
        if !models.iter().any(|(name, _)| *name == file.model) {
            let page = Some(file.page.clone()).filter(|page| model_page(page));
            models.push((file.model.clone(), page));
        }
    }
    groups
}

/// A part of the line with the licences: words, or the name of a model with its page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub text: String,
    pub page: Option<String>,
}

/// "Licences: A (somebody): MIT; B and C (somebody else): Apache-2.0".
fn licence_line(files: &[LicenceFile]) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut words = "Licences: ".to_owned();
    for (n, group) in licence_groups(files).into_iter().enumerate() {
        if n > 0 {
            words.push_str("; ");
        }
        let last = group.models.len() - 1;
        for (n, (name, page)) in group.models.into_iter().enumerate() {
            words.push_str(match n {
                0 => "",
                _ if n == last => " and ",
                _ => ", ",
            });
            if page.is_none() {
                words.push_str(&name);
                continue;
            }
            let text = std::mem::take(&mut words);
            parts.extend([Part { text, page: None }, Part { text: name, page }]);
        }
        words.push_str(&format!(" ({}): {}", group.licensor, group.licence));
    }
    parts.push(Part {
        text: words,
        page: None,
    });
    parts
}

/// What stands below the name of the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Licences<'a> {
    Reading(&'static str),
    /// With the reason. They can be read again.
    Failed(&'a str),
    Known(&'a [Part]),
}

/// How far the model is.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Checking,
    /// It is downloaded. `share` is `None` before the first number.
    Loads {
        share: Option<f32>,
        text: String,
    },
    Installed,
    /// A part of it is there.
    Partly,
    Missing,
}

/// What deletes files, each after a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    Remove,
    /// The files of Notedown 0.1.
    CleanOld,
}

pub struct QuestionWords {
    pub text: &'static str,
    pub line: String,
    pub yes: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Doing {
    Start,
    Pause,
    Delete(Question),
}

#[derive(Default)]
pub struct ModelFiles {
    /// `None` until it was read.
    state: Option<ModelState>,
    progress: Option<Progress>,
    /// Why the last button did not work.
    problem: Option<String>,
    /// Why the last download ended. It stays until somebody looked at it and does something else.
    not_loaded: Option<String>,
    doing: Option<Doing>,
    asks: Option<Question>,
    licences: Option<Result<Vec<Part>, String>>,
    licences_come: bool,
    /// How often something changed. A read that is older than a change does not count.
    changes: u64,
}

silent!(ModelFiles);

impl ModelFiles {
    fn is_loading(&self) -> bool {
        self.state.as_ref().is_some_and(|state| state.pulling)
    }

    pub fn licences(&self) -> Licences<'_> {
        match &self.licences {
            Some(Ok(parts)) => Licences::Known(parts),
            Some(Err(why)) => Licences::Failed(why),
            None => Licences::Reading(READING),
        }
    }

    pub fn step(&self) -> Step {
        let Some(state) = &self.state else {
            return Step::Checking;
        };
        match &self.progress {
            _ if !state.pulling && state.installed => Step::Installed,
            _ if !state.pulling && state.size_bytes > 0 => Step::Partly,
            _ if !state.pulling => Step::Missing,
            Some(progress) => Step::Loads {
                share: Some(share(progress)),
                text: format!("{} of {}", size(progress.done), size(progress.total)),
            },
            None => Step::Loads {
                share: None,
                text: "Starting...".to_owned(),
            },
        }
    }

    pub fn problem(&self) -> Option<&str> {
        let state = self.state.as_ref();
        let of_state = state.and_then(|state| state.problem.as_deref());
        let own = self.problem.as_deref().or(self.not_loaded.as_deref());
        own.or(of_state)
    }

    /// Download is only there with the licences on the screen.
    pub fn can_download(&self) -> bool {
        let is_known = matches!(self.licences, Some(Ok(_)));
        let is_missing = matches!(self.step(), Step::Partly | Step::Missing);
        is_known && is_missing && self.doing.is_none()
    }

    /// A pause of the download runs.
    pub fn is_pausing(&self) -> bool {
        self.doing == Some(Doing::Pause)
    }

    /// What is being deleted.
    pub fn is_busy_with(&self) -> Option<Question> {
        match self.doing {
            Some(Doing::Delete(what)) => Some(what),
            _ => None,
        }
    }

    /// Whether something that deletes files can be asked for.
    pub fn can_delete(&self, what: Question) -> bool {
        let is_there = self.state.as_ref().is_some_and(|state| match what {
            Question::Remove => state.installed && !state.pulling,
            Question::CleanOld => state.old_files,
        });
        is_there && self.doing.is_none()
    }

    pub fn size(&self) -> Option<String> {
        self.state.as_ref().map(|state| size(state.size_bytes))
    }

    pub fn folder(&self) -> Option<&str> {
        self.state.as_ref()?.folder.as_deref()
    }

    /// The names of the files, when there are any.
    pub fn files(&self) -> Option<String> {
        let files = &self.state.as_ref()?.files;
        (!files.is_empty()).then(|| files.join(", "))
    }

    /// The button for the files of Notedown 0.1, when they are still there.
    pub fn old_files(&self) -> Option<String> {
        let state = self.state.as_ref().filter(|state| state.old_files)?;
        Some(match state.old_bytes {
            0 => "Remove the old model files".to_owned(),
            bytes => format!("Remove the old model files ({})", size(bytes)),
        })
    }

    pub fn question(&self) -> Option<QuestionWords> {
        let bytes = self.state.as_ref().map_or(0, |state| state.old_bytes);
        Some(match self.asks? {
            Question::Remove => QuestionWords {
                text: "Remove the OCR model?",
                line: "Notedown deletes it from your Mac. An OCR that runs now keeps the model it \
                       loaded until it starts again. After that, OCR waits until you download the \
                       model again."
                    .to_owned(),
                yes: "Remove",
            },
            Question::CleanOld => QuestionWords {
                text: "Delete the old model files of Notedown 0.1?",
                line: match bytes {
                    0 => "The new model stays.".to_owned(),
                    bytes => format!("This frees {}. The new model stays.", size(bytes)),
                },
                yes: "Delete",
            },
        })
    }

    /// `None` until it was read.
    pub(super) fn state(&self) -> Option<&ModelState> {
        self.state.as_ref()
    }

    /// The question that is open.
    pub fn asks(&self) -> Option<Question> {
        self.asks
    }

    fn read(&self) -> Ask {
        Ask::Model(ModelAsk::Read(self.changes))
    }

    /// What the page needs. The licences do not change while the app runs.
    pub(super) fn opened(&mut self) -> Vec<Ask> {
        self.problem = None;
        self.asks = None;
        let mut asks = vec![self.read()];
        asks.extend(self.ask_licences());
        asks
    }

    fn ask_licences(&mut self) -> Option<Ask> {
        let is_known = matches!(self.licences, Some(Ok(_)));
        if is_known || self.licences_come {
            return None;
        }
        self.licences_come = true;
        self.licences = None;
        Some(Ask::Model(ModelAsk::Licences))
    }

    fn begin(&mut self, doing: Doing) {
        self.doing = Some(doing);
        self.problem = None;
        self.not_loaded = None;
        self.asks = None;
        self.changes += 1;
    }

    /// Whether a download runs, as far as the page knows.
    fn loads(&mut self, is_running: bool) {
        self.progress = None;
        if let Some(state) = &mut self.state {
            state.pulling = is_running;
        }
    }

    fn is(&mut self, state: ModelState) {
        self.progress.clone_from(&state.progress);
        self.state = Some(state);
    }

    pub(super) fn answer(&mut self, answer: ModelAnswer) {
        match answer {
            ModelAnswer::Read(number, _) if number != self.changes => {}
            ModelAnswer::Read(_, None) => self.problem = Some(DID_NOT_WORK.to_owned()),
            ModelAnswer::Read(_, Some(state)) => {
                let newer = self.progress.take().filter(|_| state.pulling);
                self.is(state);
                self.progress = newer.or(self.progress.take());
            }
            ModelAnswer::Licences(files) => {
                self.licences_come = false;
                self.licences = Some(match files {
                    Ok(files) if files.is_empty() => Err(NO_LICENCES.to_owned()),
                    files => files.map(|files| licence_line(&files)),
                });
            }
            ModelAnswer::Started(answer) => {
                self.doing = None;
                if let Err(why) = answer {
                    self.problem = Some(why);
                    self.loads(false);
                }
            }
            ModelAnswer::Is(answer) => {
                self.doing = None;
                match answer {
                    Ok(state) => self.is(state),
                    Err(why) => self.problem = Some(why),
                }
            }
        }
    }

    /// The download is over. That can be heard before the answer to its start.
    fn ended(&mut self) {
        self.changes += 1;
        self.doing.take_if(|doing| *doing == Doing::Start);
    }

    /// Whether the state has to be read again.
    fn hear(&mut self, event: ModelEvent) -> bool {
        match event {
            ModelEvent::Progress(progress) => {
                self.loads(true);
                self.progress = Some(progress);
                false
            }
            ModelEvent::Ready(state) => {
                self.ended();
                self.problem = None;
                self.not_loaded = None;
                self.is(state);
                false
            }
            ModelEvent::Failed { text } => {
                self.ended();
                self.not_loaded = Some(text);
                self.loads(false);
                true
            }
        }
    }
}

/// From 0 to 1.
fn share(progress: &Progress) -> f32 {
    match progress.total {
        0 => 0.0,
        total => (progress.done as f64 / total as f64).min(1.0) as f32,
    }
}

impl Settings {
    /// Something happened to the download. It goes on without the page.
    pub fn hear_model(&mut self, event: ModelEvent) -> Vec<Ask> {
        let is_there = matches!(self.page, SettingsPage::Ocr | SettingsPage::Setup);
        let reads = self.model.hear(event) && is_there;
        reads.then(|| self.model.read()).into_iter().collect()
    }

    pub fn retry_licences(&mut self) -> Vec<Ask> {
        self.model.ask_licences().into_iter().collect()
    }

    pub fn download_model(&mut self) -> Vec<Ask> {
        if !self.model.can_download() {
            return Vec::new();
        }
        self.model.begin(Doing::Start);
        self.model.loads(true);
        vec![Ask::Model(ModelAsk::Download)]
    }

    pub fn pause_download(&mut self) -> Vec<Ask> {
        if !self.model.is_loading() || self.model.doing.is_some() {
            return Vec::new();
        }
        self.model.begin(Doing::Pause);
        vec![Ask::Model(ModelAsk::Pause)]
    }

    /// Asks before something is deleted.
    pub fn ask_model(&mut self, what: Question) {
        if self.model.can_delete(what) {
            self.model.asks = Some(what);
        }
    }

    /// The question was answered with no.
    pub fn keep_model(&mut self) {
        self.model.asks = None;
    }

    /// The question was answered with yes.
    pub fn do_with_model(&mut self) -> Vec<Ask> {
        let Some(what) = self.model.asks.take() else {
            return Vec::new();
        };
        if !self.model.can_delete(what) {
            return Vec::new();
        }
        self.model.begin(Doing::Delete(what));
        vec![Ask::Model(match what {
            Question::Remove => ModelAsk::Remove,
            Question::CleanOld => ModelAsk::CleanOld,
        })]
    }

    /// Opens the page of a model from the line of the licences.
    pub fn open_model_page(&mut self, page: &str) -> Vec<Ask> {
        self.not_opened = None;
        vec![Ask::OpenPage(page.to_owned())]
    }
}
