//! The jobs at the bottom.

mod common;

use JobAction::{Cancel, Clear, KeepBoth, Replace, Retry, ShowInFinder, Skip, Undo};
use common::office::*;
use notedown_app_core::library::{Ask, Job, JobKind, JobState, UploadAsk};
use notedown_app_model::actions::FolderAt;
use notedown_app_model::drag::{NO_FOLDER, NOT_WRITABLE};
use notedown_app_model::file_command::{CHANGED, FileCommand, Sent};
use notedown_app_model::jobs::{
    AskChoice, Asks, CLEAR_AFTER_MS, DOWNLOAD_CLEAR_AFTER_MS, JobAction, JobLine, Question, Tone,
};

const NONE: [&str; 0] = [];

fn one(job: Job) -> Office {
    let mut o = Office::new();
    o.hear(job);
    o
}

/// The lines in short: titles with their buttons, the ids of the rows and what waits.
fn lines(o: &mut Office) -> Vec<String> {
    let lines = o.work.jobs.lines().iter();
    lines
        .map(|line| match line {
            JobLine::Drop {
                drop,
                title,
                retry_all,
                cancel_all,
            } => {
                let retry = if *retry_all { " retry" } else { "" };
                let cancel = if *cancel_all { " cancel" } else { "" };
                format!("{drop}: {title}{retry}{cancel}")
            }
            JobLine::Job(row) => row.id.to_string(),
            JobLine::More(text) => text.clone(),
        })
        .collect()
}

/// The question before an upload, when it is the one that shows.
fn question(o: &mut Office) -> Option<Question> {
    match &o.work.jobs.asking()?.asks {
        Asks::Drop(question) => Some(question.clone()),
        Asks::Job(_) => None,
    }
}

/// The job whose question shows, and how many ask.
fn asking(o: &mut Office) -> Option<(Option<u64>, usize)> {
    let asking = o.work.jobs.asking()?;
    let job = match &asking.asks {
        Asks::Drop(_) => None,
        Asks::Job(row) => Some(row.id),
    };
    Some((job, asking.count))
}

// What a row says.

#[test]
fn l72_the_text_of_a_row() {
    use JobKind::{Change, Download, Upload};
    use JobState::{Asking, Cancelled, Done, Failed, Queued, Running, Waiting};
    for (kind, state, total, text, progress) in [
        (
            Upload,
            Running,
            Some(1_000),
            "250\u{a0}bytes of 1.0\u{a0}KB",
            Some(0.25),
        ),
        (
            Upload,
            Waiting,
            Some(1_000),
            "250\u{a0}bytes of 1.0\u{a0}KB",
            Some(0.25),
        ),
        (Upload, Queued, Some(1_000), "Waiting to start.", Some(0.25)),
        (Upload, Running, None, "Uploading...", None),
        (Download, Running, None, "Downloading...", None),
        (Change, Running, None, "Working...", None),
        (
            Upload,
            Running,
            Some(0),
            "250\u{a0}bytes of 0\u{a0}bytes",
            Some(0.0),
        ),
        (
            Upload,
            Running,
            Some(100),
            "250\u{a0}bytes of 100\u{a0}bytes",
            Some(1.0),
        ),
        (Upload, Asking, Some(1_000), "Waiting for an answer.", None),
        (Upload, Done, Some(1_000), "Done.", None),
        (Upload, Failed, Some(1_000), "This did not work.", None),
        (Upload, Cancelled, Some(1_000), "Cancelled.", None),
    ] {
        let job = Job {
            done: 250,
            total,
            ..job(1, kind, state)
        };
        let row = one(job.clone()).row(1).unwrap();
        assert_eq!((row.text.as_str(), row.progress), (text, progress));
        assert_eq!(row.label, "file 1.pdf");
        // The words of the core win, in one line.
        let text = Some("The connection\nwas cut.".to_owned());
        let row = one(Job { text, ..job }).row(1).unwrap();
        assert_eq!(row.text, "The connection was cut.");
    }
}

#[test]
fn l73_the_buttons_of_a_row() {
    use JobKind::{Change, Download, Upload};
    use JobState::{Cancelled, Done, Failed, Queued, Running, Waiting};
    let result = |job: Job| Job {
        result: Some("/Users/me/Downloads/a.pdf".to_owned()),
        ..job
    };
    for (job, wanted) in [
        (
            clash(upload(1, Queued), true),
            &[Replace, KeepBoth, Skip, Cancel][..],
        ),
        (clash(upload(1, Queued), false), &[KeepBoth, Skip, Cancel]),
        (clash(change(1, Queued), false), &[Cancel]),
        (upload(1, Failed), &[Retry, Cancel]),
        (job(1, Download, Failed), &[Retry, Cancel]),
        (change(1, Failed), &[Clear]),
        (upload(1, Queued), &[Cancel]),
        (upload(1, Running), &[Cancel]),
        (job(1, Upload, Waiting), &[Cancel]),
        // L70: it can be cancelled while it waits for the Supernote, and not when it was sent.
        (change(1, Waiting), &[Cancel]),
        (job(1, Change, Running), &[]),
        (result(job(1, Download, Done)), &[ShowInFinder]),
        (job(1, Download, Done), &[]),
        (result(upload(1, Done)), &[]),
        (result(change(1, Done)), &[]),
        (upload(1, Cancelled), &[]),
    ] {
        assert_eq!(one(job).row(1).unwrap().actions, wanted);
    }
    let texts = [
        Replace,
        KeepBoth,
        Skip,
        Retry,
        Cancel,
        ShowInFinder,
        Clear,
        Undo,
    ];
    assert_eq!(
        texts.map(JobAction::text).join(", "),
        "Replace, Keep both, Skip, Retry, Cancel, Show in Finder, Clear, Undo"
    );
}

#[test]
fn what_a_button_asks_for() {
    let mut o = one(job(1, JobKind::Download, JobState::Failed));
    assert_eq!(o.press(1, Retry), ["retry 1"]);
    let mut o = one(job(1, JobKind::Download, JobState::Failed));
    assert_eq!(o.press(1, Cancel), ["cancel 1"]);
    let mut o = one(change(1, JobState::Waiting));
    assert_eq!(o.press(1, Cancel), ["cancel 1"]);
    let mut o = one(change(1, JobState::Failed));
    assert_eq!(o.press(1, Clear), NONE);
    assert!(o.ids().is_empty());
    let mut o = one(Job {
        result: Some("/d/a.pdf".to_owned()),
        ..job(1, JobKind::Download, JobState::Done)
    });
    assert_eq!(o.press(1, ShowInFinder), ["reveal /d/a.pdf"]);
    // It can be shown again.
    assert_eq!(o.press(1, ShowInFinder), ["reveal /d/a.pdf"]);
    // A button that the row does not have, or not any more.
    assert_eq!(o.press(1, Cancel), NONE);
    assert_eq!(o.press(2, Cancel), NONE);
}

/// A job whose button was pressed has none until the core says more.
#[test]
fn a_double_click_answers_once() {
    for (job, action, wanted) in [
        (
            clash(upload(1, JobState::Queued), true),
            Replace,
            "replace 1",
        ),
        (
            clash(upload(1, JobState::Queued), true),
            KeepBoth,
            "keep both 1",
        ),
        (clash(upload(1, JobState::Queued), true), Skip, "skip 1"),
        (upload(1, JobState::Failed), Retry, "retry 1"),
    ] {
        let mut o = one(job);
        assert_eq!(o.press(1, action), [wanted]);
        assert_eq!(o.press(1, action), NONE);
        let row = o.row(1).unwrap();
        assert_eq!(
            (row.tone, row.text.as_str()),
            (Tone::Running, "Waiting to start.")
        );
        assert_eq!(row.actions, [Cancel]);
        o.hear(upload(1, JobState::Running));
        assert_eq!(o.row(1).unwrap().actions, [Cancel]);
    }
}

/// Such as for a job that the core forgot. Its row would stay for ever.
#[test]
fn a_press_that_fails_says_why_and_can_be_cleared() {
    for (job, action) in [
        (clash(upload(1, JobState::Queued), true), Replace),
        (upload(1, JobState::Failed), Retry),
    ] {
        let mut o = one(job);
        o.press(1, action);
        let Some(FileCommand::Answer(ask, _) | FileCommand::Retry(ask)) = o.held.pop() else {
            panic!()
        };
        o.act(|w| w.pressed(ask, Err("This upload is not there anymore.".to_owned())));
        // The row says it, and nothing else does.
        assert_eq!(o.work.notice(), None);
        let row = o.row(1).unwrap();
        assert_eq!((row.tone, row.actions), (Tone::Failed, vec![Clear]));
        assert_eq!(row.text, "This upload is not there anymore.");
        // The core knows better.
        o.hear(upload(1, JobState::Running));
        assert_eq!(o.row(1).unwrap().actions, [Cancel]);
    }
    // It ended meanwhile. Then only the notice can say it.
    let mut o = one(upload(1, JobState::Failed));
    o.press(1, Retry);
    let Some(FileCommand::Retry(ask)) = o.held.pop() else {
        panic!()
    };
    o.hear(upload(1, JobState::Done));
    o.act(|w| w.pressed(ask, Err("This job is over.".to_owned())));
    assert_eq!(o.row(1).unwrap().text, "Done.");
    assert_eq!(o.work.notice(), Some("This job is over."));
}

/// The box is there while another file of the drop can still ask.
#[test]
fn l62_when_an_answer_can_be_for_all() {
    for (state, can) in [
        (JobState::Asking, true),
        (JobState::Queued, true),
        (JobState::Waiting, true),
        (JobState::Running, false),
        (JobState::Done, false),
    ] {
        let mut o = one(clash(upload(1, JobState::Queued), true));
        o.hear(upload(2, state));
        assert_eq!(o.row(1).unwrap().for_all, can, "{state:?}");
    }
}

// The order of the events.

#[test]
fn l75_a_job_that_is_over_never_goes_back() {
    for over in [JobState::Done, JobState::Cancelled] {
        let mut o = one(upload(1, over));
        o.hear(upload(1, JobState::Running));
        assert_eq!(o.row(1).unwrap().tone, Tone::Done);
        o.after(CLEAR_AFTER_MS);
        assert!(o.ids().is_empty());
        // Also when its row is gone.
        o.hear(upload(1, JobState::Running));
        assert!(o.ids().is_empty());
    }
    let mut o = one(upload(1, JobState::Failed));
    o.hear(upload(1, JobState::Running));
    assert_eq!(o.row(1).unwrap().tone, Tone::Running);
}

/// The answer of a change can overtake its events, and an event can be lost.
#[test]
fn the_answer_of_a_change_is_as_good_as_its_event() {
    let mut o = Office::new();
    o.act(|w| w.delete(&item("INBOX/a.pdf")));
    o.answer(done(1, None), None);
    assert_eq!(o.row(1).unwrap().text, "Done.");
    o.hear(change(1, JobState::Running));
    assert_eq!(o.row(1).unwrap().text, "Done.");
}

#[test]
fn l75_when_rows_go() {
    let download = |state| job(4, JobKind::Download, state);
    let mut o = one(upload(1, JobState::Done));
    o.hear(upload(2, JobState::Cancelled));
    o.hear(upload(3, JobState::Failed));
    o.hear(download(JobState::Done));
    o.hear(clash(upload(5, JobState::Queued), true));
    assert_eq!(o.work.next_change_ms(), Some(o.now + CLEAR_AFTER_MS));
    // An event more does not begin anew.
    o.after(CLEAR_AFTER_MS - 1);
    o.hear(upload(1, JobState::Done));
    assert_eq!(o.ids(), [1, 2, 3, 5, 4]);
    o.after(1);
    assert_eq!(o.ids(), [3, 5, 4]);
    let left = DOWNLOAD_CLEAR_AFTER_MS - CLEAR_AFTER_MS;
    assert_eq!(o.work.next_change_ms(), Some(o.now + left));
    o.after(left);
    assert_eq!(o.ids(), [3, 5]);
    assert_eq!(o.work.next_change_ms(), None, "no frame without a reason");
    // A cancelled download has nothing to show in the Finder.
    let mut o = one(download(JobState::Cancelled));
    assert_eq!(o.work.next_change_ms(), Some(o.now + CLEAR_AFTER_MS));
}

#[test]
fn a_clock_that_was_set_back_does_not_hold_the_rows() {
    let mut o = one(upload(1, JobState::Done));
    o.now -= 3_600_000;
    o.after(0);
    assert_eq!(o.work.next_change_ms(), Some(o.now + CLEAR_AFTER_MS));
    o.after(CLEAR_AFTER_MS);
    assert!(o.ids().is_empty());
}

// The jobs of a drop.

#[test]
fn l74_the_jobs_of_a_drop_stand_together() {
    let mut o = one(upload(1, JobState::Running));
    o.hear(upload(2, JobState::Queued));
    o.hear(job(3, JobKind::Download, JobState::Running));
    let other = Job {
        drop_id: Some(6),
        ..upload(4, JobState::Queued)
    };
    o.hear(other);
    o.hear(upload(5, JobState::Done));
    assert_eq!(
        lines(&mut o),
        ["5: 3 dropped items cancel", "1", "2", "5", "3", "4"]
    );
    // The title counts what is gone too. One is left to stop.
    o.hear(upload(2, JobState::Done));
    o.after(CLEAR_AFTER_MS);
    assert_eq!(lines(&mut o), ["5: 3 dropped items", "1", "3", "4"]);
    // Nothing is left of it, so the number of it is a new one.
    o.hear(upload(1, JobState::Cancelled));
    o.after(CLEAR_AFTER_MS);
    o.hear(upload(9, JobState::Running));
    assert_eq!(lines(&mut o), ["3", "4", "9"]);
}

#[test]
fn l74_a_big_drop_shows_three_that_wait() {
    let mut o = Office::new();
    for id in 1..=1_300 {
        o.hear(upload(id, JobState::Queued));
    }
    o.hear(upload(7, JobState::Failed));
    assert_eq!(
        lines(&mut o),
        [
            "5: 1,300 dropped items cancel",
            "1",
            "2",
            "3",
            "7",
            "1,296 more waiting"
        ]
    );
    o.hear(upload(900, JobState::Failed));
    assert_eq!(lines(&mut o)[0], "5: 1,300 dropped items retry cancel");
    assert_eq!(o.act(|w| w.retry_all(5)), ["retry 7", "retry 900"]);
    assert_eq!(o.act(|w| w.retry_all(5)), NONE);
    assert_eq!(o.act(|w| w.cancel_all(5)), ["cancel drop 5"]);
    assert_eq!(o.act(|w| w.cancel_all(6)), NONE);
}

// The question about a file that is there.

#[test]
fn l62_an_answer_for_all_files_of_the_drop() {
    let asks = |id, can| clash(upload(id, JobState::Queued), can);
    let mut o = one(asks(1, true));
    let row = o.row(1).unwrap();
    assert_eq!(
        (row.default, row.for_all),
        (Some(KeepBoth), false),
        "it is alone"
    );
    o.hear(asks(2, true));
    o.hear(asks(3, false));
    o.hear(upload(4, JobState::Queued));
    o.hear(Job {
        drop_id: Some(6),
        ..asks(5, true)
    });
    assert!(o.row(1).unwrap().for_all);
    assert!(!o.row(5).unwrap().for_all);
    // For those that ask now, as far as it can be done.
    assert_eq!(
        o.act(|w| w.press(1, Replace, true)),
        ["replace 1", "replace 2"]
    );
    assert_eq!(o.row(3).unwrap().tone, Tone::Question);
    // For those that ask later.
    assert_eq!(o.hear(asks(4, true)), ["replace 4"]);
    assert_eq!(
        o.row(4).unwrap().tone,
        Tone::Running,
        "no question flashes by"
    );
    assert_eq!(o.hear(asks(6, false)), NONE);
    assert_eq!(o.row(6).unwrap().tone, Tone::Question);
    // Another file is there now. Nobody was asked about that one.
    assert_eq!(o.hear(asks(4, true)), NONE);
    assert_eq!(o.row(4).unwrap().tone, Tone::Question);
    // Also not with the file whose question had the tick.
    assert_eq!(o.hear(asks(1, true)), NONE);
}

/// Its question comes anew, and nobody has seen it with the box.
#[test]
fn a_file_that_is_tried_again_asks_again() {
    let asks = |id| clash(upload(id, JobState::Queued), true);
    let mut o = one(asks(1));
    o.hear(asks(2));
    o.hear(upload(3, JobState::Failed));
    o.hear(upload(4, JobState::Failed));
    o.hear(upload(5, JobState::Queued));
    assert_eq!(
        o.act(|w| w.press(1, Replace, true)),
        ["replace 1", "replace 2"]
    );
    assert_eq!(o.press(3, Retry), ["retry 3"]);
    o.hear(upload(3, JobState::Running));
    assert_eq!(o.hear(asks(3)), NONE);
    assert_eq!(o.row(3).unwrap().tone, Tone::Question);
    // The first question of this one is covered by the tick.
    assert_eq!(o.hear(asks(5)), ["replace 5"]);
    // A tick in a question that shows now is for all that ask.
    assert_eq!(o.act(|w| w.retry_all(5)), ["retry 4"]);
    assert_eq!(o.hear(asks(4)), NONE);
    assert_eq!(o.act(|w| w.press(3, Skip, true)), ["skip 3", "skip 4"]);
}

/// The box was there after they were tried again, so its tick is for them too.
#[test]
fn a_tick_after_a_retry_is_for_the_files_that_were_tried_again() {
    let asks = |id| clash(upload(id, JobState::Queued), true);
    let mut o = one(upload(1, JobState::Failed));
    for id in 2..=4 {
        o.hear(upload(id, JobState::Failed));
    }
    let again = ["retry 1", "retry 2", "retry 3", "retry 4"];
    assert_eq!(o.act(|w| w.retry_all(5)), again);
    assert_eq!(o.hear(asks(1)), NONE);
    assert!(o.row(1).unwrap().for_all);
    assert_eq!(o.act(|w| w.press(1, Replace, true)), ["replace 1"]);
    assert_eq!(o.hear(asks(2)), ["replace 2"]);
    o.hear(upload(3, JobState::Running));
    assert_eq!(o.hear(asks(3)), ["replace 3"]);
    // Only the last tick counts, and only for what was not tried again after it.
    o.hear(upload(4, JobState::Failed));
    assert_eq!(o.press(4, Retry), ["retry 4"]);
    assert_eq!(o.hear(asks(4)), NONE);
}

/// Each answer for all is for what asks after it, also for a file that an answer was given for before.
#[test]
fn a_retry_ends_a_tick_and_the_next_tick_counts_again() {
    let asks = |id| clash(upload(id, JobState::Queued), true);
    let mut o = one(asks(1));
    o.hear(asks(2));
    o.hear(asks(3));
    let all = ["replace 1", "replace 2", "replace 3"];
    assert_eq!(o.act(|w| w.press(1, Replace, true)), all);
    for id in 1..=3 {
        o.hear(upload(id, JobState::Failed));
    }
    let again = ["retry 1", "retry 2", "retry 3"];
    assert_eq!(o.act(|w| w.retry_all(5)), again);
    assert_eq!(o.hear(asks(1)), NONE);
    assert_eq!(o.act(|w| w.press(1, Skip, true)), ["skip 1"]);
    assert_eq!(o.hear(asks(2)), ["skip 2"]);
    // The tick is for one more question of each file, and this one was tried again after it.
    o.hear(upload(3, JobState::Failed));
    assert_eq!(o.press(3, Retry), ["retry 3"]);
    assert_eq!(o.hear(asks(3)), NONE);
    // Another drop has its own.
    let other = |job| Job {
        drop_id: Some(6),
        ..job
    };
    o.hear(other(upload(7, JobState::Failed)));
    assert_eq!(o.press(7, Retry), ["retry 7"]);
    assert_eq!(o.act(|w| w.press(3, KeepBoth, true)), ["keep both 3"]);
    assert_eq!(o.hear(other(asks(7))), NONE);
}

/// A folder is there under the name of the file.
#[test]
fn what_cannot_be_replaced_asks_after_a_retry_too() {
    let asks = |id, can| clash(upload(id, JobState::Queued), can);
    let mut o = one(upload(1, JobState::Failed));
    o.hear(upload(2, JobState::Failed));
    o.hear(upload(3, JobState::Failed));
    let again = ["retry 1", "retry 2", "retry 3"];
    assert_eq!(o.act(|w| w.retry_all(5)), again);
    o.hear(asks(1, true));
    assert_eq!(o.act(|w| w.press(1, Replace, true)), ["replace 1"]);
    assert_eq!(o.hear(asks(2, false)), NONE);
    assert_eq!(o.row(2).unwrap().tone, Tone::Question);
    assert_eq!(o.hear(asks(3, true)), ["replace 3"]);
}

#[test]
fn an_answer_for_one_file_is_for_one() {
    let asks = |id| clash(upload(id, JobState::Queued), true);
    let mut o = one(asks(1));
    o.hear(asks(2));
    assert_eq!(o.press(1, Skip), ["skip 1"]);
    assert_eq!(o.hear(asks(3)), NONE);
    assert_eq!(o.row(2).unwrap().tone, Tone::Question);
    // Keep both and Skip can always be done. Cancel is no answer for the others.
    let folder = clash(upload(4, JobState::Queued), false);
    assert_eq!(o.act(|w| w.press(2, Cancel, true)), ["cancel 2"]);
    assert_eq!(o.hear(folder), NONE);
    assert_eq!(
        o.act(|w| w.press(3, KeepBoth, true)),
        ["keep both 3", "keep both 4"]
    );
}

#[test]
fn the_answer_for_all_ends_with_the_drop() {
    let asks = |id| clash(upload(id, JobState::Queued), true);
    let mut o = one(asks(1));
    o.hear(asks(2));
    o.act(|w| w.press(1, Replace, true));
    o.hear(upload(1, JobState::Done));
    o.hear(upload(2, JobState::Done));
    o.after(CLEAR_AFTER_MS);
    assert_eq!(o.hear(asks(3)), NONE);
}

// Drops and Add Files.

fn send(o: &mut Office, over: Option<&str>) -> Vec<String> {
    let paths = vec!["/tmp/a.pdf".into(), "/tmp/b".into()];
    let over = over.map(|path| FolderAt {
        path: path.to_owned(),
        generation: o.generation,
    });
    o.act(|w| w.add_files(paths, over.as_ref()))
}

/// The core answers the upload that was asked for last.
fn sent(o: &mut Office, answer: Result<Sent, String>) -> Vec<String> {
    let Some(FileCommand::Upload(ask)) = o.held.pop() else {
        panic!()
    };
    o.act(|w| w.uploaded(ask, answer))
}

fn asks(drop: u64, ask: Ask) -> Result<Sent, String> {
    let text = match ask {
        Ask::Many => "Upload 1,234 files to INBOX?",
        Ask::Packages => "X is a package. Upload what is in it too?",
    };
    let text = text.to_owned();
    Ok(Sent {
        drop,
        ask: Some(UploadAsk { ask, text }),
    })
}

#[test]
fn l58_a_drop_goes_to_the_folder_below_it() {
    let mut o = Office::new();
    assert_eq!(send(&mut o, None), NONE);
    assert_eq!(o.work.notice(), Some(NO_FOLDER));
    assert_eq!(send(&mut o, Some("NOTE")), NONE);
    assert_eq!(o.work.notice(), Some(NOT_WRITABLE));
    assert_eq!(send(&mut o, Some("INBOX/a")), ["upload 2 paths to INBOX/a"]);
    assert_eq!(sent(&mut o, Ok(Sent { drop: 5, ask: None })), NONE);
    assert_eq!(question(&mut o), None);
    assert_eq!(
        o.act(|w| w.add_files(Vec::new(), Some(&into("INBOX")))),
        NONE
    );
}

#[test]
fn l60_the_questions_before_an_upload() {
    let mut o = Office::new();
    send(&mut o, Some("INBOX"));
    sent(&mut o, asks(5, Ask::Packages));
    let asked = question(&mut o).unwrap();
    assert_eq!(asked.text, "X is a package. Upload what is in it too?");
    assert_eq!(
        asked.buttons,
        [
            (AskChoice::Yes, "Upload them too"),
            (AskChoice::No, "Leave them out"),
            (AskChoice::Cancel, "Cancel")
        ]
    );
    assert_eq!(asked.default, AskChoice::Cancel);
    let no = AskChoice::No;
    let next = o.act(|w| w.answer_upload(5, no));
    assert_eq!(next, ["upload drop 5 to INBOX no packages"]);
    assert_eq!(o.act(|w| w.answer_upload(5, no)), NONE, "a double click");
    sent(&mut o, asks(5, Ask::Many));
    let asked = question(&mut o).unwrap();
    assert_eq!(
        asked.buttons,
        [(AskChoice::Yes, "Upload"), (AskChoice::Cancel, "Cancel")]
    );
    assert_eq!(asked.default, AskChoice::Cancel);
    // The answer of before is sent again.
    let next = o.act(|w| w.answer_upload(5, AskChoice::Yes));
    assert_eq!(next, ["upload drop 5 to INBOX no packages many"]);
    sent(&mut o, Ok(Sent { drop: 5, ask: None }));
    assert_eq!(question(&mut o), None);
}

#[test]
fn the_oldest_question_shows_first() {
    let mut o = Office::new();
    for (drop, folder) in [(5, "INBOX"), (6, "EXPORT")] {
        send(&mut o, Some(folder));
        sent(&mut o, asks(drop, Ask::Many));
    }
    let shown = |o: &mut Office| question(o).map(|question| question.drop);
    assert_eq!(shown(&mut o), Some(5));
    let cancel = o.act(|w| w.answer_upload(5, AskChoice::Cancel));
    assert_eq!(cancel, ["cancel drop 5"]);
    assert_eq!(shown(&mut o), Some(6));
}

#[test]
fn an_upload_that_fails_says_why() {
    let mut o = Office::new();
    send(&mut o, Some("INBOX"));
    sent(
        &mut o,
        Err("There is nothing in the drop\nto upload.".to_owned()),
    );
    let text = "There is nothing in the drop to upload.";
    assert_eq!(o.work.notice(), Some(text));
    assert_eq!(question(&mut o), None);
    // The others that have no job.
    let mut o = Office::new();
    o.act(|w| w.download(&item("INBOX/a.pdf")));
    let Some(FileCommand::Download(ask)) = o.held.pop() else {
        panic!()
    };
    let words = ask.failed();
    o.act(|w| w.downloaded(ask, Err(words.clone())));
    assert_eq!(o.work.notice(), Some(words.as_str()));
    let mut o = one(Job {
        result: Some("/d/a.pdf".to_owned()),
        ..job(1, JobKind::Download, JobState::Done)
    });
    o.press(1, ShowInFinder);
    let Some(FileCommand::Reveal(ask)) = o.held.pop() else {
        panic!()
    };
    o.act(|w| w.revealed(ask, Err("The Finder did not open.".to_owned())));
    assert_eq!(o.work.notice(), Some("The Finder did not open."));
}

// Changes.

#[test]
fn a_change_goes_to_the_core_once() {
    let mut o = Office::new();
    let a = item("INBOX/a.pdf");
    assert_eq!(o.act(|w| w.delete(&a)), ["delete INBOX/a.pdf"]);
    // A key that is held down.
    assert_eq!(o.act(|w| w.delete(&a)), NONE);
    assert_eq!(
        o.act(|w| w.new_folder(&into("INBOX"), "x")),
        ["new folder x in INBOX"]
    );
    o.ends(failed(change(1, JobState::Failed), "no"), None);
    assert_eq!(o.act(|w| w.delete(&a)), ["delete INBOX/a.pdf"]);
}

#[test]
fn a_change_without_an_answer_is_told() {
    let mut o = Office::new();
    o.act(|w| w.delete(&item("INBOX/a.pdf")));
    let ask = o.change();
    let words = ask.failed();
    let now = o.now;
    o.act(|w| w.changed(ask, Err(words.clone()), now));
    assert_eq!(o.work.notice(), Some(words.as_str()));
    assert!(!words.is_empty());
}

#[test]
fn l66_a_delete_can_be_undone_while_its_row_stays() {
    let key = "5/INBOX/a.pdf";
    let delete = |in_bin| {
        let mut o = Office::new();
        o.act(|w| w.delete(&item("INBOX/a.pdf")));
        o.ends(done(1, None), in_bin);
        o
    };
    let mut o = delete(Some(key));
    assert_eq!(o.row(1).unwrap().actions, [Undo]);
    assert_eq!(o.work.jobs.line().unwrap().actions, [Undo]);
    assert_eq!(o.press(1, Undo), ["restore 5/INBOX/a.pdf"]);
    assert!(o.row(1).unwrap().actions.is_empty());
    assert_eq!(o.press(1, Undo), NONE);
    // When it is not sure which item it is.
    assert!(delete(None).row(1).unwrap().actions.is_empty());
    // It goes with its row.
    let mut o = delete(Some(key));
    o.after(CLEAR_AFTER_MS);
    assert_eq!(o.press(1, Undo), NONE);
    // The bin said its place late.
    let mut o = Office::new();
    o.act(|w| w.delete(&item("INBOX/a.pdf")));
    o.hear(done(1, None));
    o.after(CLEAR_AFTER_MS);
    o.answer(done(1, None), Some(key));
    assert!(o.ids().is_empty(), "the answer always comes at once");
    // A delete that did not end well has nothing in the bin.
    let mut o = Office::new();
    o.act(|w| w.delete(&item("INBOX/a.pdf")));
    o.ends(failed(change(1, JobState::Failed), "no"), Some(key));
    assert_eq!(o.row(1).unwrap().actions, [Clear]);
}

// The line.

#[test]
fn l71_what_the_line_shows() {
    let line = |o: &mut Office| {
        let line = o.work.jobs.line()?;
        let more = line.more.clone();
        Some((line.tone, line.job, line.text.clone(), more))
    };
    let mut o = Office::new();
    assert_eq!(line(&mut o), None);
    let mut shows = |job: Job, tone, id, text: &str, more: &str| {
        o.hear(job);
        let wanted = (tone, Some(id), text.to_owned(), more.to_owned());
        assert_eq!(line(&mut o), Some(wanted));
    };
    shows(upload(1, JobState::Done), Tone::Done, 1, "Done.", "");
    // The newest of what is done.
    shows(upload(2, JobState::Done), Tone::Done, 2, "Done.", "1 more");
    let queued = upload(3, JobState::Queued);
    shows(queued, Tone::Running, 3, "Waiting to start.", "");
    // What moves, and of these the oldest.
    let running = change(4, JobState::Running);
    shows(running, Tone::Running, 4, "Working...", "1 more");
    let running = change(5, JobState::Running);
    shows(running, Tone::Running, 4, "Working...", "2 more");
    // The newest failure.
    let bad = |id| failed(upload(id, JobState::Failed), "no");
    shows(bad(6), Tone::Failed, 6, "no", "");
    shows(bad(7), Tone::Failed, 7, "no", "1 more");
    // The oldest question.
    let there = "There is already a.pdf here.";
    let asks = |id| clash(upload(id, JobState::Queued), true);
    shows(asks(8), Tone::Question, 8, there, "");
    shows(asks(9), Tone::Question, 8, there, "1 more");
    // The line never answers, so it has no buttons for it.
    assert!(o.work.jobs.line().unwrap().actions.is_empty());
    // The question before an upload waits for its turn.
    send(&mut o, Some("INBOX"));
    sent(&mut o, many());
    assert_eq!(o.work.jobs.line().unwrap().job, Some(8));
    o.press(8, Skip);
    o.press(9, Skip);
    let line = o.work.jobs.line().unwrap();
    assert_eq!((line.tone, line.job), (Tone::Question, None));
    assert_eq!(
        (line.label.as_str(), line.text.as_str()),
        ("", "Upload 1,234 files to INBOX?")
    );
}

fn many() -> Result<Sent, String> {
    asks(5, Ask::Many)
}

#[test]
fn l71_it_opens_by_itself_only_for_a_question() {
    let asks = |id| clash(upload(id, JobState::Queued), true);
    let mut o = one(upload(1, JobState::Failed));
    o.hear(upload(2, JobState::Running));
    assert!(!o.work.jobs.is_open());
    o.hear(asks(3));
    o.hear(asks(4));
    assert!(o.work.jobs.is_open());
    o.press(3, Skip);
    assert!(o.work.jobs.is_open(), "one is left");
    o.press(4, Skip);
    assert!(!o.work.jobs.is_open());
    // The question of a drop.
    send(&mut o, Some("INBOX"));
    sent(&mut o, many());
    assert!(o.work.jobs.is_open());
    o.act(|w| w.answer_upload(5, AskChoice::Cancel));
    assert!(!o.work.jobs.is_open());
    // Cancelled elsewhere.
    o.hear(asks(5));
    o.hear(upload(5, JobState::Cancelled));
    assert!(!o.work.jobs.is_open());
}

#[test]
fn l71_what_the_user_opened_stays_open() {
    let asks = |id| clash(upload(id, JobState::Queued), true);
    let mut o = one(upload(1, JobState::Running));
    o.work.jobs.toggle();
    o.hear(asks(2));
    o.press(2, Skip);
    assert!(o.work.jobs.is_open());
    o.work.jobs.toggle();
    assert!(!o.work.jobs.is_open());
    // Closed over a question it stays closed, until the next one.
    o.hear(asks(3));
    o.work.jobs.toggle();
    o.hear(upload(1, JobState::Running));
    assert!(!o.work.jobs.is_open());
    assert_eq!(o.work.jobs.line().unwrap().tone, Tone::Question);
    o.hear(asks(4));
    assert!(o.work.jobs.is_open());
}

/// An answer for all leaves no question, so nothing opens.
#[test]
fn a_question_that_is_answered_by_itself_opens_nothing() {
    let asks = |id| clash(upload(id, JobState::Queued), true);
    let mut o = one(asks(1));
    o.hear(asks(2));
    o.act(|w| w.press(1, KeepBoth, true));
    assert!(!o.work.jobs.is_open());
    o.hear(asks(3));
    assert!(!o.work.jobs.is_open());
}

/// One question shows at a time, and a new one never takes the place of the one that is read.
#[test]
fn the_question_that_came_first_shows_until_its_answer() {
    let asks = |id| clash(upload(id, JobState::Queued), true);
    let mut o = one(asks(7));
    o.hear(asks(3));
    send(&mut o, Some("INBOX"));
    sent(&mut o, many());
    assert_eq!(asking(&mut o), Some((Some(7), 3)));
    let first = o.work.jobs.asking().unwrap().number;
    // It is told again.
    o.hear(asks(7));
    assert_eq!(asking(&mut o), Some((Some(7), 3)));
    assert_eq!(o.work.jobs.asking().unwrap().number, first);
    o.press(7, Skip);
    assert_eq!(asking(&mut o), Some((Some(3), 2)));
    assert_ne!(o.work.jobs.asking().unwrap().number, first);
    // The next question about the same file waits behind the others.
    o.hear(asks(7));
    o.press(3, Skip);
    assert_eq!(asking(&mut o), Some((None, 2)));
    let of_drop = o.work.jobs.asking().unwrap().number;
    o.act(|w| w.answer_upload(5, AskChoice::Yes));
    assert_eq!(asking(&mut o), Some((Some(7), 1)));
    // The second question of a drop is another one.
    sent(&mut o, many());
    o.press(7, Skip);
    assert_ne!(o.work.jobs.asking().unwrap().number, of_drop);
    o.act(|w| w.answer_upload(5, AskChoice::Cancel));
    assert_eq!(asking(&mut o), None);
}

// The library binds again.

#[test]
fn a_new_binding_of_the_same_account() {
    let mut o = one(failed(change(1, JobState::Failed), "no"));
    send(&mut o, Some("INBOX"));
    sent(&mut o, many());
    send(&mut o, Some("INBOX"));
    // The core forgot the drops, so it need not hear of them.
    assert_eq!(o.relist(false), NONE);
    assert_eq!(question(&mut o), None);
    assert_eq!(o.act(|w| w.answer_upload(5, AskChoice::Yes)), NONE);
    assert!(!o.work.jobs.is_open());
    // A question of the binding of before.
    sent(&mut o, many());
    assert_eq!(question(&mut o), None);
    // What failed can still be read.
    assert_eq!(o.ids(), [1]);
}

#[test]
fn nothing_of_another_account_stays() {
    let mut o = one(clash(upload(3, JobState::Queued), true));
    o.hear(clash(upload(4, JobState::Queued), true));
    o.act(|w| w.press(3, KeepBoth, true));
    send(&mut o, None);
    send(&mut o, Some("INBOX"));
    sent(&mut o, many());
    o.act(|w| w.download(&item("INBOX/a.pdf")));
    send(&mut o, Some("INBOX"));
    let calls = std::mem::take(&mut o.held);
    assert_eq!(o.relist(true), NONE);
    let is_clean = |o: &mut Office| {
        assert!(o.work.jobs.lines().is_empty());
        assert!(o.work.jobs.line().is_none() && question(o).is_none());
        assert_eq!((o.work.notice(), o.work.jobs.is_open()), (None, false));
        assert_eq!(o.work.next_change_ms(), None);
    };
    is_clean(&mut o);
    // What still comes of it: events and answers.
    o.hear_of(1, upload(3, JobState::Cancelled));
    o.hear_of(1, upload(2, JobState::Failed));
    for call in calls {
        let why = "INBOX/a.pdf".to_owned();
        match call {
            FileCommand::Upload(ask) => o.act(|w| w.uploaded(ask, Err("a.pdf".to_owned()))),
            FileCommand::Download(ask) => o.act(|w| w.downloaded(ask, Err(why))),
            FileCommand::Answer(ask, _) => o.act(|w| w.pressed(ask, Err(why))),
            _ => panic!(),
        };
    }
    is_clean(&mut o);
    // The new account has its own drops with a number of their own, and no answer for all.
    assert_eq!(o.hear(clash(upload(5, JobState::Queued), true)), NONE);
    assert_eq!(o.ids(), [5]);
}

/// A change waits for the Supernote on a thread of its own, and hears of the new account later. Each
/// event says which binding it is of, so nothing has to wait until that is clear.
#[test]
fn a_change_of_another_account_shows_no_name() {
    let mut o = Office::new();
    o.act(|w| w.delete(&item("INBOX/a.pdf")));
    o.relist(true);
    // Its first event comes only now.
    o.hear_of(1, change(1, JobState::Running));
    assert!(o.ids().is_empty() && o.work.jobs.line().is_none());
    // One of the new account shows at once.
    let mine = FolderAt {
        path: "INBOX".to_owned(),
        generation: 2,
    };
    assert_eq!(
        o.act(|w| w.new_folder(&mine, "mine")),
        ["new folder mine in INBOX"]
    );
    o.hear(change(2, JobState::Waiting));
    assert_eq!(o.ids(), [2]);
    o.hear_of(1, change(1, JobState::Cancelled));
    o.answer(change(1, JobState::Cancelled), None);
    assert_eq!(o.ids(), [2]);
    // Nor does an item of the old one go to the new one.
    assert_eq!(o.act(|w| w.delete(&item("INBOX/b.pdf"))), NONE);
    assert_eq!(o.work.notice(), Some(CHANGED));
}

// Cost and privacy.

#[test]
fn a_frame_without_a_change_builds_nothing() {
    let mut o = Office::new();
    for id in 1..=2_000 {
        o.hear(upload(id, JobState::Failed));
    }
    let first = o.work.jobs.lines().as_ptr();
    let start = std::time::Instant::now();
    for _ in 0..1_000 {
        assert_eq!(o.work.jobs.lines().as_ptr(), first);
        o.work.jobs.line();
        o.work.next_change_ms();
        o.work.tick(o.now);
    }
    let most = if cfg!(debug_assertions) { 200 } else { 20 };
    assert!(start.elapsed().as_millis() < most, "{:?}", start.elapsed());
}

/// The window works out where each line stands only once for a number.
#[test]
fn another_number_comes_with_other_lines() {
    let mut o = Office::new();
    let mut last = o.work.jobs.version();
    let mut is_new = |o: &Office, what: &str, expected: bool| {
        let now = o.work.jobs.version();
        assert_eq!(now != last, expected, "{what}");
        last = now;
    };
    o.hear(clash(upload(1, JobState::Asking), true));
    is_new(&o, "a new job", true);
    o.hear(upload(2, JobState::Done));
    is_new(&o, "a second one", true);
    o.work.jobs.lines();
    o.work.jobs.toggle();
    o.work.tick(o.now);
    is_new(&o, "a frame", false);
    o.act(|work| work.press(1, KeepBoth, false));
    is_new(&o, "an answer", true);
    o.after(CLEAR_AFTER_MS);
    assert_eq!(o.ids(), [1]);
    is_new(&o, "a row that went", true);
}

#[test]
fn no_log_has_a_name() {
    let mut o = one(failed(upload(1, JobState::Failed), "file 1.pdf"));
    o.act(|w| w.rename(&item("INBOX/file 1.pdf"), "file 2.pdf"));
    o.act(|w| w.download(&item("INBOX/file 1.pdf")));
    send(&mut o, Some("INBOX/file"));
    sent(&mut o, asks(5, Ask::Packages));
    send(&mut o, Some("INBOX/file"));
    let mut said = format!("{:?}", o.held);
    said += &format!("{:?}", o.rows());
    said += &format!("{:?}", o.work.jobs.asking());
    said += &format!("{:?}", o.work);
    said += &format!("{:?}", o.work.jobs.lines());
    said += &format!("{:?}", o.work.jobs.line());
    for word in ["file", "INBOX", "package"] {
        assert!(!said.contains(word), "{word} in {said}");
    }
}

/// Whether Quit has to ask.
#[test]
fn it_is_busy_until_all_is_over() {
    let mut o = Office::new();
    assert!(!o.work.is_busy());
    for state in [
        JobState::Queued,
        JobState::Running,
        JobState::Waiting,
        JobState::Asking,
    ] {
        o.hear(Job {
            state,
            ..change(1, state)
        });
        assert!(o.work.is_busy(), "{state:?}");
    }
    o.hear(change(1, JobState::Failed));
    assert!(!o.work.is_busy());

    // A change that the core has, and one that waits for it.
    o.act(|w| w.delete(&item("INBOX/a.pdf")));
    assert!(o.work.is_busy());
    o.ends(change(2, JobState::Done), None);
    assert!(!o.work.is_busy());

    // Files that go to the core. A question about them is not begun.
    send(&mut o, Some("INBOX"));
    assert!(o.work.is_busy());
    sent(&mut o, asks(5, Ask::Many));
    assert!(!o.work.is_busy());
    send(&mut o, Some("INBOX"));
    sent(&mut o, Err("no".to_owned()));
    assert!(!o.work.is_busy());

    // A download before its job is there.
    let commands = o.act(|w| w.download(&item("INBOX/b.pdf")));
    assert_eq!(commands.len(), 1);
    assert!(o.work.is_busy());
}
