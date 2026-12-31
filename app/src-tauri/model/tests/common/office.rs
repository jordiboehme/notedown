//! The jobs and the bin, with a test in the place of the core.

use notedown_app_core::library::{Choice, Clash, EntryKind, Job, JobKind, JobState, RecycleItem};
use notedown_app_model::actions::{FolderAt, Item};
use notedown_app_model::file_command::{ChangeAsk, Doing, Ended, FileCommand, Files};
use notedown_app_model::jobs::{JobAction, JobLine, JobRow};
use notedown_app_model::rows::RowKind;
use notedown_app_model::work::{Heard, Work};

use super::NOW;
use super::window::{ACCOUNT, binding};

pub struct Office {
    pub work: Work,
    pub now: u64,
    /// The number of the binding that the core has now.
    pub generation: u64,
    /// What was asked and not answered.
    pub held: Vec<FileCommand>,
}

impl Office {
    pub fn new() -> Self {
        let mut office = Self {
            work: Work::new(Some(ACCOUNT)),
            now: NOW,
            generation: 0,
            held: Vec::new(),
        };
        office.relist(false);
        office
    }

    /// Does something and gives what the core is asked for, in words.
    pub fn act(&mut self, act: impl FnOnce(&mut Work) -> Vec<FileCommand>) -> Vec<String> {
        let commands = act(&mut self.work);
        let said = commands.iter().map(said).collect();
        self.held.extend(commands);
        said
    }

    /// The core tells a job of the binding that it has now.
    pub fn hear(&mut self, job: Job) -> Vec<String> {
        let generation = self.generation;
        self.hear_of(generation, job)
    }

    pub fn hear_of(&mut self, generation: u64, job: Job) -> Vec<String> {
        let job = Job { generation, ..job };
        let now = self.now;
        self.act(|w| w.heard(Heard::Job(job), now))
    }

    pub fn relist(&mut self, leave: bool) -> Vec<String> {
        self.generation += 1;
        self.binds(self.generation, leave, ACCOUNT)
    }

    /// This binding of the core.
    pub fn binds(&mut self, generation: u64, leave: bool, account: &str) -> Vec<String> {
        let (now, binding) = (self.now, binding(generation, account));
        self.act(|w| w.heard(Heard::Relist { leave, binding }, now))
    }

    /// Time goes by.
    pub fn after(&mut self, ms: u64) {
        self.now += ms;
        self.work.tick(self.now);
    }

    pub fn rows(&mut self) -> Vec<JobRow> {
        let lines = self.work.jobs.lines().iter();
        lines
            .filter_map(|line| match line {
                JobLine::Job(row) => Some(row.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn row(&mut self, id: u64) -> Option<JobRow> {
        self.rows().into_iter().find(|row| row.id == id)
    }

    pub fn ids(&mut self) -> Vec<u64> {
        self.rows().iter().map(|row| row.id).collect()
    }

    /// The oldest change that waits for its answer.
    pub fn change(&mut self) -> ChangeAsk {
        let is_change = |command: &FileCommand| matches!(command, FileCommand::Change(_));
        let at = self.held.iter().position(is_change).expect("a change");
        match self.held.remove(at) {
            FileCommand::Change(ask) => ask,
            _ => unreachable!(),
        }
    }

    /// The core answers the oldest change. What was deleted is looked for in the bin after that, with
    /// this key as the answer.
    pub fn answer(&mut self, job: Job, in_bin: Option<&str>) -> Vec<String> {
        let ask = self.change();
        let generation = ask.generation();
        let mut job = Job { generation, ..job };
        let is_delete = matches!(ask.what(), Doing::Delete { .. });
        let looks = is_delete && job.state == JobState::Done;
        if let (true, Doing::Delete { item }) = (looks, ask.what()) {
            job.result.get_or_insert_with(|| item.path.clone());
        }
        let (now, look) = (self.now, ask.look(&job));
        let mut asked = self.act(|w| w.changed(ask, Ok(Ended { job, looks }), now));
        if looks {
            let key = in_bin.map(str::to_owned);
            asked.extend(self.act(|w| w.looked(look, key, now)));
        }
        asked
    }

    /// The change ended: its event and then its answer.
    pub fn ends(&mut self, job: Job, in_bin: Option<&str>) -> Vec<String> {
        self.hear(job.clone());
        self.answer(job, in_bin)
    }

    pub fn press(&mut self, job: u64, action: JobAction) -> Vec<String> {
        self.act(|w| w.press(job, action, false))
    }
}

pub fn job(id: u64, kind: JobKind, state: JobState) -> Job {
    Job {
        id,
        kind,
        label: format!("file {id}.pdf"),
        done: 0,
        total: (kind != JobKind::Change).then_some(1_000),
        state,
        text: None,
        question: None,
        result: None,
        drop_id: None,
        generation: 1,
    }
}

/// An upload of drop 5.
pub fn upload(id: u64, state: JobState) -> Job {
    Job {
        drop_id: Some(5),
        ..job(id, JobKind::Upload, state)
    }
}

pub fn change(id: u64, state: JobState) -> Job {
    job(id, JobKind::Change, state)
}

pub fn clash(job: Job, can_replace: bool) -> Job {
    Job {
        state: JobState::Asking,
        text: Some("There is already a.pdf here.".to_owned()),
        question: Some(Clash {
            name: "a.pdf".to_owned(),
            existing: "a.pdf".to_owned(),
            can_replace,
        }),
        ..job
    }
}

pub fn done(id: u64, result: Option<&str>) -> Job {
    Job {
        result: result.map(str::to_owned),
        ..change(id, JobState::Done)
    }
}

pub fn failed(job: Job, text: &str) -> Job {
    Job {
        state: JobState::Failed,
        text: Some(text.to_owned()),
        ..job
    }
}

pub fn item(path: &str) -> Item {
    Item {
        id: Some(7),
        path: path.to_owned(),
        kind: RowKind::File,
        writable: true,
        generation: 1,
        look: Default::default(),
    }
}

/// A folder of the first binding, for what goes into it.
pub fn into(path: &str) -> FolderAt {
    FolderAt {
        path: path.to_owned(),
        generation: 1,
    }
}

pub fn deleted(path: &str, deleted_at: i64) -> RecycleItem {
    RecycleItem {
        key: format!("{deleted_at}/{path}"),
        path: path.to_owned(),
        name: path.rsplit('/').next().unwrap().to_owned(),
        kind: EntryKind::File,
        deleted_at,
        size: 1,
        files: None,
    }
}

pub fn said(command: &FileCommand) -> String {
    match command {
        FileCommand::Change(ask) => match ask.what() {
            Doing::NewFolder { parent, name } => format!("new folder {name} in {parent}"),
            Doing::Rename { item, name } => format!("rename {} to {name}", item.path),
            Doing::Move { item, to } => format!("move {} to {to}", item.path),
            Doing::Delete { item } => format!("delete {}", item.path),
            Doing::Restore { key, from, to } => {
                assert!(key.ends_with(from.as_str()));
                let to = to.as_ref().map(|to| format!(" to {to}"));
                format!("restore {key}{}", to.unwrap_or_default())
            }
            Doing::EmptyBin => "empty".to_owned(),
        },
        FileCommand::Download(ask) => format!("download {}", ask.item().path),
        FileCommand::SavePdf(ask) => format!("save {} as a PDF", ask.item().path),
        FileCommand::LookUp(ask) => format!("look up {}", ask.path()),
        FileCommand::Upload(ask) => {
            let files = match ask.files() {
                Files::Paths(paths) => format!("{} paths", paths.len()),
                Files::Drop(drop) => format!("drop {drop}"),
            };
            let many = if ask.many() { " many" } else { "" };
            let packages = match ask.packages() {
                Some(true) => " packages",
                Some(false) => " no packages",
                None => "",
            };
            format!("upload {files} to {}{packages}{many}", ask.folder())
        }
        FileCommand::Answer(ask, choice) => {
            let choice = match choice {
                Choice::Replace => "replace",
                Choice::KeepBoth => "keep both",
                Choice::Skip => "skip",
            };
            format!("{choice} {}", ask.job())
        }
        FileCommand::Retry(ask) => format!("retry {}", ask.job()),
        FileCommand::Cancel { job } => format!("cancel {job}"),
        FileCommand::CancelDrop { drop } => format!("cancel drop {drop}"),
        FileCommand::Reveal(ask) => format!("reveal {}", ask.path()),
        FileCommand::ListBin(ask) => format!("bin {}", ask.cursor().unwrap_or("first")),
    }
}
