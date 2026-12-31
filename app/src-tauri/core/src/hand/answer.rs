//! The answers of `notedown hand` as types, for a UI that is not a web page. They are read from
//! the same JSON that the pages get: a field that is not known is left out, and one that is
//! missing is an error without a word of the answer.
//!
//! What holds a text or strokes has no `Debug`: they are private.

use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

use super::{HandState, RunningJob};
use crate::process::{UNKNOWN_ANSWER, read_answer};

/// What is there of the own hand ([`HandState::info`]).
#[derive(Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandInfo {
    /// The base model is there.
    pub base: bool,
    /// A handwriting was learned.
    pub model: bool,
    /// The model before the last learning is there.
    pub before: bool,
    /// The last look for lines; `None` before the first.
    #[serde(skip)]
    pub look: Option<HandLook>,
    /// A learning runs, also one that this app did not start.
    pub learning: bool,
    /// There is something to delete.
    pub stored: bool,
    /// What is wrong with the files, for the user.
    #[serde(deserialize_with = "Option::deserialize")]
    pub problem: Option<String>,
    /// The long job of this app.
    #[serde(skip)]
    pub running: Option<RunningJob>,
}

/// What a look for lines found.
#[derive(Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandLook {
    /// Lines to learn from.
    pub good: u64,
    /// The lines whose text the user is asked for.
    #[serde(skip)]
    pub ask: Vec<HandLine>,
    /// Lines that are not learned from.
    pub left_out: u64,
    /// Pages that wait for their text.
    pub waiting: u64,
    /// Notes that could not be read.
    pub unreadable: u64,
    /// Landscape pages, which give no lines.
    pub landscape: u64,
    /// The letters that are written too rarely; may be empty.
    pub rare: String,
}

/// A written line and the text that was read in it.
#[derive(Clone, PartialEq)]
pub struct HandLine {
    pub id: String,
    pub text: String,
    /// The wire path of its note.
    pub note: String,
    /// From 1.
    pub page: u64,
    /// Empty when the line is not near the shown one, see [`HandState::info`].
    pub strokes: Vec<Stroke>,
}

/// The answer as it comes. The ink stays its text.
#[derive(Deserialize)]
struct RawInfo<'a> {
    #[serde(flatten)]
    info: HandInfo,
    #[serde(borrow, deserialize_with = "Option::deserialize")]
    look: Option<RawLook<'a>>,
}

#[derive(Deserialize)]
struct RawLook<'a> {
    #[serde(flatten)]
    look: HandLook,
    #[serde(borrow)]
    ask: Vec<RawLine<'a>>,
}

#[derive(Deserialize)]
struct RawLine<'a> {
    id: String,
    text: String,
    note: String,
    page: u64,
    #[serde(borrow)]
    strokes: &'a RawValue,
}

/// The points of one stroke, each `[x, y]`.
#[derive(Clone, PartialEq, Deserialize)]
#[serde(transparent)]
pub struct Stroke(pub Vec<[f32; 2]>);

/// Sentences to copy by hand.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct Practice {
    pub sentences: Vec<String>,
}

/// A text in the own hand. A capital letter is 1.0 high.
#[derive(Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub strokes: Vec<Stroke>,
    pub hard_to_read: bool,
}

/// So many lines after the shown one have their ink.
pub const INK_AHEAD: usize = 20;

impl HandState {
    /// The state as a type, for a page that shows the line with the id `from`, or else the first
    /// one. Only this line and the [`INK_AHEAD`] next ones have their ink; after the last line
    /// comes the first.
    pub fn info(&self, from: Option<&str>) -> Result<HandInfo, String> {
        let info = self.read(from).ok();
        info.ok_or_else(|| UNKNOWN_ANSWER.to_owned())
    }

    fn read(&self, from: Option<&str>) -> serde_json::Result<HandInfo> {
        let RawInfo { info, look } = serde_json::from_slice(&self.answer)?;
        Ok(HandInfo {
            look: look.map(|look| look.read(from)).transpose()?,
            running: self.running.clone(),
            ..info
        })
    }
}

/// Whether the line at `at` of `all` lines has its ink while the one at `shown` shows.
fn is_near(at: usize, shown: usize, all: usize) -> bool {
    (at + all - shown) % all <= INK_AHEAD
}

impl HandLook {
    /// Drops the ink of the lines that are not near the one at `shown`.
    pub fn keep_ink(&mut self, shown: usize) {
        let all = self.ask.len();
        let lines = self.ask.iter_mut().enumerate();
        for (_, line) in lines.filter(|(at, _)| !is_near(*at, shown, all)) {
            line.strokes = Vec::new();
        }
    }
}

impl RawLook<'_> {
    fn read(self, from: Option<&str>) -> serde_json::Result<HandLook> {
        let shown = self
            .ask
            .iter()
            .position(|line| Some(line.id.as_str()) == from);
        let (shown, all) = (shown.unwrap_or(0), self.ask.len());
        let lines = self.ask.into_iter().enumerate().map(|(at, line)| {
            Ok(HandLine {
                id: line.id,
                text: line.text,
                note: line.note,
                page: line.page,
                strokes: match is_near(at, shown, all) {
                    true => serde_json::from_str(line.strokes.get())?,
                    false => Vec::new(),
                },
            })
        });
        Ok(HandLook {
            ask: lines.collect::<serde_json::Result<_>>()?,
            ..self.look
        })
    }
}

impl Practice {
    /// The answer of [`HandJobs::practice`](super::HandJobs::practice).
    pub fn read(answer: &Value) -> Result<Self, String> {
        read_answer(answer)
    }
}

impl Written {
    /// The answer of [`HandJobs::write`](super::HandJobs::write).
    pub fn read(answer: &Value) -> Result<Self, String> {
        read_answer(answer)
    }
}

#[cfg(test)]
mod tests {
    use std::fmt;
    use std::marker::PhantomData;

    use serde_json::json;

    use super::super::HandJob;
    use super::*;
    use crate::process::UNKNOWN_ANSWER;

    const SECRET: &str = "purple walrus";

    fn strokes() -> Value {
        json!([[[0.5, 1], [2, 3.25]], []])
    }

    fn state(hand: Value) -> HandState {
        HandState {
            running: Some(RunningJob {
                job: HandJob::Look,
                value: 0.5,
            }),
            ..HandState::for_test(hand)
        }
    }

    fn status() -> Value {
        json!({
            "base": true, "model": false, "before": true, "learning": false, "stored": true,
            "problem": null, "later": {"any": 1},
            "look": {
                "good": 12, "leftOut": 1, "waiting": 2, "unreadable": 3, "landscape": 4,
                "practice": 5, "rare": "qy", "ask": [{
                    "id": "a1", "text": SECRET, "note": "NOTE/Note/a.note", "page": 2,
                    "strokes": strokes(), "later": true,
                }],
            },
        })
    }

    #[test]
    fn a_status_has_its_look_and_the_running_job() {
        let info = state(status()).info(None).ok().unwrap();
        assert!(info.base && !info.model && info.before && !info.learning && info.stored);
        assert_eq!(info.problem, None);
        assert_eq!(info.running.unwrap().job, HandJob::Look);
        let look = info.look.unwrap();
        assert_eq!(
            [
                look.good,
                look.left_out,
                look.waiting,
                look.unreadable,
                look.landscape
            ],
            [12, 1, 2, 3, 4]
        );
        assert_eq!(look.rare, "qy");
        let line = &look.ask[0];
        assert_eq!((line.id.as_str(), line.page), ("a1", 2));
        assert_eq!(line.note, "NOTE/Note/a.note");
        assert!(line.text == SECRET);
        assert!(line.strokes == [Stroke(vec![[0.5, 1.0], [2.0, 3.25]]), Stroke(vec![])]);
    }

    /// The numbers of the lines with ink, of `lines` lines, when the page shows `from`.
    fn with_ink(lines: usize, from: Option<&str>) -> Vec<usize> {
        let mut hand = status();
        let line = hand["look"]["ask"][0].take();
        let all = (0..lines).map(|n| {
            let mut line = line.clone();
            line["id"] = json!(format!("l{n}"));
            line
        });
        hand["look"]["ask"] = all.collect();
        let look = state(hand).info(from).ok().unwrap().look.unwrap();
        // The rest of a line without ink is there.
        assert!(look.ask.iter().all(|line| line.text == SECRET));
        let ids = look.ask.iter().zip(0..);
        assert!(ids.clone().all(|(line, n)| line.id == format!("l{n}")));
        let ink = ids.filter(|(line, _)| !line.strokes.is_empty());
        ink.map(|(_, n)| n).collect()
    }

    /// A page shows one line and then the next ones, and after the last one the first.
    #[test]
    fn only_the_shown_line_and_the_next_ones_have_ink() {
        let first: Vec<_> = (0..=INK_AHEAD).collect();
        assert_eq!(with_ink(100, None), first);
        assert_eq!(with_ink(100, Some("l0")), first);
        assert_eq!(with_ink(100, Some("a line that is gone")), first);
        let next: Vec<_> = (40..=40 + INK_AHEAD).collect();
        assert_eq!(with_ink(100, Some("l40")), next);
        let round: Vec<_> = (0..INK_AHEAD - 4).chain(95..100).collect();
        assert_eq!(with_ink(100, Some("l95")), round);
        assert_eq!(with_ink(3, Some("l2")), [0, 1, 2]);
        assert_eq!(with_ink(0, None), [0; 0]);
    }

    /// Ink that is not known is an error where it is shown.
    #[test]
    fn ink_that_is_not_known_is_an_error_without_the_answer() {
        let mut hand = status();
        hand["look"]["ask"][0]["strokes"] = json!(SECRET);
        let why = state(hand).info(None).err();
        assert_eq!(why.as_deref(), Some(UNKNOWN_ANSWER));
    }

    #[test]
    fn a_status_before_the_first_look_has_its_problem() {
        let mut hand = status();
        hand["look"] = Value::Null;
        hand["problem"] = json!("The file is damaged.");
        let info = state(hand).info(None).ok().unwrap();
        assert!(info.look.is_none());
        assert_eq!(info.problem.as_deref(), Some("The file is damaged."));
    }

    #[test]
    fn practice_and_a_written_text_are_read() {
        let practice = Practice::read(&json!({"sentences": ["a", "b"], "rare": "q"}));
        assert!(practice.ok().unwrap().sentences == ["a", "b"]);
        let written = Written::read(&json!({"strokes": strokes(), "hardToRead": true, "more": 1}));
        let written = written.ok().unwrap();
        assert!(written.hard_to_read);
        assert!(written.strokes[0].0 == [[0.5, 1.0], [2.0, 3.25]]);
    }

    /// What the real program says of made-up data. The main workspace keeps the file up to date
    /// (`crates/notedown/tests/app_answers.rs`). A look and a learning of the program are not in
    /// it: they need the big base model.
    #[test]
    fn the_answers_of_the_real_program_are_read() {
        let answers = include_str!("../../tests/answers/hand.json");
        let mut answers: Value = serde_json::from_str(answers).unwrap();
        let before = state(answers["statusBefore"].take())
            .info(None)
            .ok()
            .unwrap();
        assert!(!before.model && !before.stored && before.look.is_none());
        let status = state(answers["status"].take()).info(None).ok().unwrap();
        assert!(!status.base && status.model && status.stored);
        let look = status.look.unwrap();
        assert_eq!((look.good, look.left_out), (5, 6));
        assert_eq!((look.waiting, look.unreadable, look.landscape), (1, 2, 3));
        assert_eq!(look.rare, "JQ");
        assert_eq!(look.ask.len(), 1);
        assert_eq!(look.ask[0].strokes.len(), 1);
        assert_eq!(look.ask[0].strokes[0].0.len(), 2);
        let practice = Practice::read(&answers["practice"]).ok().unwrap();
        assert_eq!(practice.sentences.len(), 2);
        let written = Written::read(&answers["write"]).ok().unwrap();
        assert!(!written.strokes.is_empty());
        assert!(written.strokes.iter().all(|stroke| !stroke.0.is_empty()));
    }

    /// Also the two fields that can be `null`: without them the answer is not the known one.
    #[test]
    fn a_missing_field_is_an_error_without_the_answer() {
        let known = |hand: &Value| state(hand.clone()).info(None).err();
        assert_eq!(known(&status()), None);
        let unknown = Some(UNKNOWN_ANSWER.to_owned());
        for field in [
            "base", "model", "before", "look", "learning", "stored", "problem",
        ] {
            let mut hand = status();
            hand.as_object_mut().unwrap().remove(field);
            assert_eq!(known(&hand), unknown, "{field}");
        }
        for field in [
            "good",
            "leftOut",
            "waiting",
            "unreadable",
            "landscape",
            "rare",
            "ask",
        ] {
            let mut hand = status();
            hand["look"].as_object_mut().unwrap().remove(field);
            assert_eq!(known(&hand), unknown, "{field}");
        }
        for field in ["id", "text", "note", "page", "strokes"] {
            let mut hand = status();
            let line = &mut hand["look"]["ask"][0];
            line.as_object_mut().unwrap().remove(field);
            assert_eq!(known(&hand), unknown, "{field}");
        }
        // The message of serde would quote this one.
        assert_eq!(Practice::read(&json!({"sentences": SECRET})).err(), unknown);
        assert_eq!(Practice::read(&json!({})).err(), unknown);
        assert_eq!(Written::read(&json!({"strokes": []})).err(), unknown);
        assert_eq!(Written::read(&json!({"hardToRead": false})).err(), unknown);
    }

    /// `HAS` of the type itself wins when `T` has `Debug`, else the one of the trait counts.
    struct DebugOf<T>(PhantomData<T>);

    impl<T: fmt::Debug> DebugOf<T> {
        const HAS: bool = true;
    }

    trait NoDebug {
        const HAS: bool = false;
    }

    impl<T> NoDebug for DebugOf<T> {}

    #[test]
    fn nothing_private_has_debug() {
        let has = [
            DebugOf::<HandInfo>::HAS,
            DebugOf::<HandLook>::HAS,
            DebugOf::<HandLine>::HAS,
            DebugOf::<Stroke>::HAS,
            DebugOf::<Practice>::HAS,
            DebugOf::<Written>::HAS,
        ];
        assert_eq!(has, [false; 6]);
        // The check itself sees one.
        assert_eq!([DebugOf::<RunningJob>::HAS], [true]);
    }
}
