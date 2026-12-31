//! The final line of a setup job as a type, for a UI that is not a web page. It is read from the
//! JSON of the [`JobResult`] that the pages get: a field that is not known is left out, and one
//! that is missing is an error without a word of the answer.

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer};

use super::{JobKind, JobResult};
use crate::process::read_answer;

/// What the final line of a job says, by its [`JobKind`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultData {
    Backup(BackupResult),
    ImportDryRun(ImportPlan),
    /// Only whether it went well counts ([`JobResult::ok`]).
    Import,
    AppDataDryRun(AppDataResult),
    AppData(AppDataResult),
}

/// The report of a backup of the Supernote.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BackupResult {
    pub errors: Vec<BackupProblem>,
    /// Files of an earlier run that the Supernote no longer has. An import refuses such a
    /// backup. As in the page and in the check of a paused backup, a report without the field
    /// has none.
    #[serde(default)]
    pub stale: Vec<String>,
}

/// A file that could not be copied.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BackupProblem {
    pub path: String,
    pub message: String,
}

/// What an import of the files would do.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPlan {
    pub folders: Vec<ImportFolder>,
    pub skipped: Vec<SkippedFile>,
    pub errors: Vec<String>,
    /// How many files the account has already.
    pub files_present: u64,
    /// How many files would be imported.
    pub files: u64,
    /// The import must replace the files of the account, and was not asked to.
    pub needs_replace: bool,
}

/// A folder of the backup.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ImportFolder {
    pub source: String,
    pub files: u64,
    pub bytes: u64,
}

/// A file of the backup that is not imported.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SkippedFile {
    pub path: String,
    pub reason: String,
}

/// What an import of the app data did, or would do. The lists are only counted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDataResult {
    pub dry_run: bool,
    pub digests: u64,
    pub groups: u64,
    pub marks: u64,
    #[serde(deserialize_with = "count")]
    pub left_to_device: usize,
    #[serde(deserialize_with = "count")]
    pub without_group: usize,
    #[serde(deserialize_with = "count")]
    pub skipped: usize,
    pub replaced: u64,
}

fn count<'de, D: Deserializer<'de>>(list: D) -> Result<usize, D::Error> {
    Vec::<IgnoredAny>::deserialize(list).map(|list| list.len())
}

impl JobResult {
    /// The final line as a type, also of a job that ended with errors.
    pub fn data(&self) -> Result<ResultData, String> {
        let json = &self.json;
        Ok(match self.kind {
            JobKind::Backup => ResultData::Backup(read_answer(json)?),
            JobKind::ImportDryRun => ResultData::ImportDryRun(read_answer(json)?),
            JobKind::Import => ResultData::Import,
            JobKind::AppDataDryRun => ResultData::AppDataDryRun(read_answer(json)?),
            JobKind::AppData => ResultData::AppData(read_answer(json)?),
        })
    }

    /// The error of a job that did not end well.
    pub fn error(&self) -> Option<&str> {
        self.json.get("error")?.as_str()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::process::UNKNOWN_ANSWER;

    fn result(kind: JobKind, json: Value) -> JobResult {
        JobResult {
            kind,
            ok: true,
            json,
            checked: None,
        }
    }

    fn backup() -> Value {
        json!({
            "url": "http://192.168.1.5:8089", "complete": true, "files": 3, "date_warnings": 0,
            "errors": [{"path": "Note/a.note", "message": "no answer", "later": 1}],
            "stale": ["Note/old.note"],
        })
    }

    fn plan() -> Value {
        json!({
            "folders": [{"source": "Note", "target": "NOTE/Note", "files": 2, "folders": 1,
                         "bytes": 30}],
            "skipped": [{"path": "Note/.x", "reason": "a hidden file"}],
            "errors": ["Note/b.note: no permission"],
            "filesPresent": 7, "files": 2, "bytes": 30, "needsReplace": true, "later": null,
        })
    }

    fn app_data() -> Value {
        json!({
            "dryRun": true, "digests": 5, "groups": 4, "marks": 3, "leftToDevice": ["a", "b"],
            "withoutGroup": ["c"], "skipped": [], "replaced": 6, "later": [1],
        })
    }

    #[test]
    fn each_kind_has_its_data() {
        assert_eq!(
            result(JobKind::Backup, backup()).data(),
            Ok(ResultData::Backup(BackupResult {
                errors: vec![BackupProblem {
                    path: "Note/a.note".to_owned(),
                    message: "no answer".to_owned(),
                }],
                stale: vec!["Note/old.note".to_owned()],
            }))
        );
        assert_eq!(
            result(JobKind::ImportDryRun, plan()).data(),
            Ok(ResultData::ImportDryRun(ImportPlan {
                folders: vec![ImportFolder {
                    source: "Note".to_owned(),
                    files: 2,
                    bytes: 30,
                }],
                skipped: vec![SkippedFile {
                    path: "Note/.x".to_owned(),
                    reason: "a hidden file".to_owned(),
                }],
                errors: vec!["Note/b.note: no permission".to_owned()],
                files_present: 7,
                files: 2,
                needs_replace: true,
            }))
        );
        let data = AppDataResult {
            dry_run: true,
            digests: 5,
            groups: 4,
            marks: 3,
            left_to_device: 2,
            without_group: 1,
            skipped: 0,
            replaced: 6,
        };
        assert_eq!(
            result(JobKind::AppDataDryRun, app_data()).data(),
            Ok(ResultData::AppDataDryRun(data.clone()))
        );
        assert_eq!(
            result(JobKind::AppData, app_data()).data(),
            Ok(ResultData::AppData(data))
        );
        assert_eq!(
            result(JobKind::Import, json!({"files": 2})).data(),
            Ok(ResultData::Import)
        );
    }

    /// What the real program says of made-up data. The main workspace keeps the file up to date
    /// (`crates/notedown/tests/app_answers.rs`).
    #[test]
    fn the_answers_of_the_real_program_are_read() {
        let answers = include_str!("../../tests/answers/setup.json");
        let answers: Value = serde_json::from_str(answers).unwrap();
        let data = |name: &str, kind: JobKind| {
            let last = answers[name].get(kind.final_key()).unwrap();
            result(kind, last.clone()).data().unwrap()
        };

        let ResultData::Backup(backup) = data("backup", JobKind::Backup) else {
            panic!("no backup");
        };
        assert_eq!(backup.errors.len(), 1);
        assert_eq!(backup.errors[0].message, "the name contains / or NUL");
        assert_eq!(backup.stale, ["Note/old.note"]);

        let plan = |name| match data(name, JobKind::ImportDryRun) {
            ResultData::ImportDryRun(plan) => plan,
            other => panic!("{other:?}"),
        };
        let first = plan("importDryRunWithErrors");
        assert_eq!(first.errors.len(), 1);
        assert_eq!((first.files, first.files_present), (1, 0));
        assert!(!first.needs_replace);
        assert_eq!(first.folders.len(), 6);
        assert_eq!(first.skipped[0].path, "REMOVABLE0");
        assert_eq!(first.skipped[0].reason, "SD card");
        let again = plan("importDryRunAgain");
        assert_eq!((again.files_present, again.needs_replace), (1, true));
        assert!(again.errors.is_empty());

        assert_eq!(data("import", JobKind::Import), ResultData::Import);
        let done = AppDataResult {
            dry_run: false,
            digests: 1,
            groups: 0,
            marks: 0,
            left_to_device: 1,
            without_group: 1,
            skipped: 0,
            replaced: 0,
        };
        let planned = AppDataResult {
            dry_run: true,
            ..done.clone()
        };
        assert_eq!(
            data("appDataDryRun", JobKind::AppDataDryRun),
            ResultData::AppDataDryRun(planned)
        );
        assert_eq!(data("appData", JobKind::AppData), ResultData::AppData(done));
    }

    #[test]
    fn a_missing_field_is_an_error_without_the_answer() {
        for (kind, answer, fields) in [
            (JobKind::Backup, backup(), &["errors"][..]),
            (
                JobKind::ImportDryRun,
                plan(),
                &[
                    "folders",
                    "skipped",
                    "errors",
                    "filesPresent",
                    "files",
                    "needsReplace",
                ],
            ),
            (
                JobKind::AppData,
                app_data(),
                &[
                    "dryRun",
                    "digests",
                    "groups",
                    "marks",
                    "leftToDevice",
                    "withoutGroup",
                    "skipped",
                    "replaced",
                ],
            ),
        ] {
            for field in fields {
                let mut answer = answer.clone();
                answer.as_object_mut().unwrap().remove(*field);
                assert_eq!(
                    result(kind, answer).data(),
                    Err(UNKNOWN_ANSWER.to_owned()),
                    "{field}"
                );
            }
        }
        // The message of serde would quote this one.
        assert_eq!(
            result(JobKind::Backup, json!({"errors": "Note/secret.note"})).data(),
            Err(UNKNOWN_ANSWER.to_owned())
        );
    }

    #[test]
    fn a_backup_that_does_not_name_stale_files_has_none() {
        let data = result(JobKind::Backup, json!({"errors": []})).data();
        let Ok(ResultData::Backup(backup)) = data else {
            panic!("{data:?}");
        };
        assert!(backup.stale.is_empty());
    }

    #[test]
    fn a_job_with_errors_has_its_data_and_its_error() {
        let mut json = backup();
        json["error"] = json!("1 file could not be copied");
        let failed = JobResult {
            ok: false,
            ..result(JobKind::Backup, json)
        };
        assert_eq!(failed.error(), Some("1 file could not be copied"));
        assert!(failed.data().is_ok());
        assert_eq!(result(JobKind::Backup, backup()).error(), None);
    }
}
