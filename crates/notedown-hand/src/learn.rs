//! Learning a hand: which lines are good, the learning itself, and writing with the model.

use std::collections::BTreeMap;

use gargot::train::{LearnOptions, Learned, Sample, Verdict, rare_letters};
use gargot::{Control, Model, Options, WrittenLine};

use crate::ink::bounds;
use crate::{Answer, Collected, Drawn, Error, Line, Stroke, known, sentences};

/// So many good lines are needed to learn. Gargot has the same limit.
pub const ENOUGH: usize = 50;

/// The name in every learned model.
const NAME: &str = "my hand";

/// What the lines are good for. `good`, `ask` and `left_out` together are all lines of the
/// notes and all drawn ones.
#[derive(Debug)]
pub struct Look {
    /// The lines to learn from.
    pub good: usize,
    /// The lines whose text may be wrong and that have no answer yet.
    pub ask: Vec<Line>,
    /// The lines whose text is wrong, that cannot be learned from or that the person left out.
    pub left_out: usize,
    /// As in [`Collected`].
    pub waiting: usize,
    /// As in [`Collected`].
    pub unreadable: usize,
    /// As in [`Collected`].
    pub landscape: usize,
    /// The lines that were read as a practice sentence, and the drawn ones.
    pub practice: usize,
    /// The letters and digits that the good lines hold too few times.
    pub rare: Vec<char>,
}

/// How a learning went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Went {
    /// The lines that the model learned from or was tested with.
    pub used: usize,
    /// How many of the test words that the new model wrote can be read.
    pub readable: usize,
    /// How many test words it wrote.
    pub words: usize,
}

/// The samples for Gargot: first those of the notes, then the drawn ones.
struct Samples<'a> {
    list: Vec<Sample>,
    /// The lines of the first samples. The samples after them are drawn.
    lines: Vec<&'a Line>,
    /// The lines that the person left out. They have no sample.
    left_out: usize,
    /// How many samples have a practice sentence or are drawn.
    practice: usize,
}

/// A line that the person left out gives no sample. An answer wins over a practice sentence,
/// and both are checked, as are drawn lines. Gargot needs one unit for all: the drawn lines are
/// scaled together, so that their median height is that of the notes.
fn samples<'a>(
    lines: &'a [Line],
    answers: &BTreeMap<String, Answer>,
    drawn: &[Drawn],
) -> Samples<'a> {
    let mut found = Samples {
        list: Vec::new(),
        lines: Vec::new(),
        left_out: 0,
        practice: drawn.len(),
    };
    for line in lines {
        let (text, checked) = match answers.get(&line.id) {
            Some(Answer::LeaveOut) => {
                found.left_out += 1;
                continue;
            }
            Some(Answer::Text(text)) => (&text[..], true),
            None => match known(&line.text) {
                Some(sentence) => {
                    found.practice += 1;
                    (sentence, true)
                }
                None => (&line.text[..], false),
            },
        };
        let sample = Sample::new(text, line.strokes.clone()).checked(checked);
        found.list.push(sample);
        found.lines.push(line);
    }
    let notes = median(found.list.iter().filter_map(|s| height(&s.strokes)));
    let own = median(drawn.iter().filter_map(|d| height(&d.strokes)));
    let scale = match (notes, own) {
        (Some(notes), Some(own)) => notes / own,
        _ => 1.0,
    };
    for line in drawn {
        let mut strokes = line.strokes.clone();
        for v in strokes.iter_mut().flatten().flatten() {
            *v *= scale;
        }
        let sample = Sample::new(&line.text[..], strokes).checked(true);
        found.list.push(sample);
    }
    found
}

/// From the top to the bottom of a line. `None` when it is flat or empty.
fn height(strokes: &[Stroke]) -> Option<f64> {
    let (top, bottom) = strokes
        .iter()
        .filter_map(bounds)
        .map(|b| (b[1], b[3]))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
    (bottom > top).then_some(bottom - top)
}

fn median(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// Judge all lines. `control` shows how far it is and stops it.
pub fn look(
    base: &Model,
    lines: &Collected,
    answers: &BTreeMap<String, Answer>,
    drawn: &[Drawn],
    control: &Control,
) -> Result<Look, Error> {
    let samples = samples(&lines.lines, answers, drawn);
    let options = LearnOptions::default().threads(threads());
    let judged = base.judge(&samples.list, &options, control)?;
    let (mut good, mut ask, mut left_out) = (Vec::new(), Vec::new(), samples.left_out);
    for (i, (sample, judged)) in samples.list.into_iter().zip(judged).enumerate() {
        match (judged.verdict, samples.lines.get(i)) {
            (Verdict::Use, _) => good.push(sample),
            // Only a line of the notes without an answer: all others are checked, and Gargot
            // never asks about those.
            (Verdict::Ask, Some(line)) => ask.push(Line::clone(line)),
            _ => left_out += 1,
        }
    }
    Ok(Look {
        good: good.len(),
        ask,
        left_out,
        waiting: lines.waiting,
        unreadable: lines.unreadable,
        landscape: lines.landscape,
        practice: samples.practice,
        rare: rare_letters(&good),
    })
}

/// Learn the hand. It takes minutes. `control` shows how far it is and stops it.
///
/// Gargot judges the lines first and gives [`Error::TooFew`] before the long work. So there is no
/// [`look`] before it: `control` goes from 0 to 1 only once, with the judging as its first part.
/// Lines with the same text and the same strokes count once here, but one by one in a [`Look`].
pub fn learn(
    base: &Model,
    lines: &Collected,
    answers: &BTreeMap<String, Answer>,
    drawn: &[Drawn],
    seed: u64,
    control: &Control,
) -> Result<(Model, Went), Error> {
    let samples = samples(&lines.lines, answers, drawn);
    let options = LearnOptions::default().seed(seed).threads(threads());
    let Learned { model, report, .. } = base.learn(NAME, &samples.list, &options, control)?;
    let went = Went {
        used: report.used,
        readable: report.readable.passed,
        words: report.readable.tries,
    };
    Ok((model, went))
}

/// Up to `count` sentences to copy by hand, and the letters and digits that the lines hold too
/// few times. The lines are not judged, so this needs no model.
pub fn practice(
    lines: &Collected,
    answers: &BTreeMap<String, Answer>,
    drawn: &[Drawn],
    count: usize,
) -> (Vec<&'static str>, Vec<char>) {
    let have = samples(&lines.lines, answers, drawn).list;
    (sentences(&have, count), rare_letters(&have))
}

/// Write one line. Another seed gives another try.
pub fn write(model: &Model, text: &str, seed: u64) -> Result<WrittenLine, Error> {
    let options = Options::default().seed(seed).threads(threads());
    model
        .write(text, &options, &Control::new())
        .map_err(Error::Write)
}

/// How many threads the work uses: two cores stay free for the person.
pub fn threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    cores.saturating_sub(2).max(1)
}

#[cfg(test)]
pub(crate) mod tests {
    use gargot::train::TrainError;

    use super::*;
    use crate::line_id;

    /// A tiny model with random weights that knows only " abc.". It is tests/fixtures/tiny.fchw
    /// of Gargot (https://github.com/jordiboehme/gargot, same author, MPL-2.0), made by its
    /// tools/reference.py. It holds nothing of a person's hand.
    pub(crate) const TINY: &[u8] = include_bytes!("../tests/fixtures/tiny.fchw");

    fn tiny() -> Model {
        Model::from_bytes(TINY).unwrap()
    }

    /// Made-up ink of `points` points in two strokes, `height` high. `start` moves it.
    fn ink(points: usize, height: f64, start: f64) -> Vec<Stroke> {
        let at = |i: usize| {
            let y = [0.0, 0.5, 1.0, 0.25][i % 4] * height;
            [start + i as f64 * 3.0, 200.0 + y]
        };
        let all: Stroke = (0..points).map(at).collect();
        let (one, two) = all.split_at(points / 2);
        vec![one.to_vec(), two.to_vec()]
    }

    fn line(text: &str, strokes: Vec<Stroke>) -> Line {
        Line {
            id: line_id(&strokes),
            text: text.into(),
            strokes,
            note: "Diary".into(),
            page: 2,
        }
    }

    fn drawn(text: &str, strokes: Vec<Stroke>) -> Drawn {
        let text = text.into();
        Drawn { text, strokes }
    }

    fn collected(lines: Vec<Line>) -> Collected {
        Collected {
            lines,
            ..Collected::default()
        }
    }

    fn answers<const N: usize>(list: [(&Line, Answer); N]) -> BTreeMap<String, Answer> {
        let own = |(line, answer): (&Line, Answer)| (line.id.clone(), answer);
        list.map(own).into()
    }

    fn text(text: &str) -> Answer {
        Answer::Text(text.into())
    }

    fn height_of(sample: &Sample) -> f64 {
        height(&sample.strokes).unwrap()
    }

    #[test]
    fn answers_change_the_samples() {
        let lines = [
            line("as it was read", ink(40, 30.0, 0.0)),
            line("not to learn", ink(40, 30.0, 1.0)),
            line("raed wrong", ink(40, 30.0, 2.0)),
        ];
        let answers = answers([
            (&lines[1], Answer::LeaveOut),
            (&lines[2], text("read wrong")),
        ]);
        let found = samples(&lines, &answers, &[]);
        assert_eq!(found.left_out, 1);
        assert_eq!(found.practice, 0);
        assert_eq!(
            found.list,
            [
                Sample::new("as it was read", lines[0].strokes.clone()),
                Sample::new("read wrong", lines[2].strokes.clone()).checked(true),
            ]
        );
        // The places lead back to the lines.
        let ids: Vec<&str> = found.lines.iter().map(|line| &line.id[..]).collect();
        assert_eq!(ids, [&lines[0].id, &lines[2].id]);
    }

    #[test]
    fn a_practice_sentence_gets_its_exact_text() {
        let sentence = sentences(&[], 1)[0];
        let nearly = format!("{}x", sentence.to_lowercase());
        let lines = [
            line(&nearly, ink(40, 30.0, 0.0)),
            line(&nearly, ink(40, 30.0, 1.0)),
            line(&nearly, ink(40, 30.0, 2.0)),
        ];
        // An answer wins.
        let answers = answers([(&lines[1], text("my own")), (&lines[2], Answer::LeaveOut)]);
        let found = samples(&lines, &answers, &[]);
        assert_eq!(found.practice, 1);
        assert_eq!(found.left_out, 1);
        let texts: Vec<(&str, bool)> = found
            .list
            .iter()
            .map(|s| (&s.text[..], s.checked))
            .collect();
        assert_eq!(texts, [(sentence, true), ("my own", true)]);
    }

    #[test]
    fn drawn_lines_get_the_size_of_the_notes() {
        // Medians 30 and 100. The line that is left out does not count.
        let lines = [
            line("one", ink(40, 30.0, 0.0)),
            line("two", ink(40, 20.0, 1.0)),
            line("three", ink(40, 90.0, 2.0)),
            line("four", ink(40, 1.0, 3.0)),
        ];
        let answers = answers([(&lines[3], Answer::LeaveOut)]);
        let own = [
            drawn("small", ink(40, 50.0, 0.0)),
            drawn("usual", ink(40, 100.0, 0.0)),
            drawn("large", ink(40, 200.0, 0.0)),
        ];
        let found = samples(&lines, &answers, &own);
        assert_eq!(found.lines.len(), 3);
        assert_eq!(found.practice, 3);
        assert_eq!(height_of(&found.list[2]), 90.0);
        let scaled = &found.list[3..];
        assert!(scaled.iter().all(|s| s.checked));
        assert_eq!(scaled[1].text, "usual");
        for (sample, wanted) in scaled.iter().zip([15.0, 30.0, 60.0]) {
            assert!((height_of(sample) - wanted).abs() < 1e-9);
        }
        // The width shrinks with the height.
        let width = |s: &[Stroke]| s[1].last().unwrap()[0] - s[0][0][0];
        let ratio = width(&scaled[1].strokes) / width(&own[1].strokes);
        assert!((ratio - 0.3).abs() < 1e-9);
    }

    #[test]
    fn drawn_lines_keep_their_size_when_there_is_none_to_match() {
        let own = [drawn("mine", ink(40, 100.0, 0.0))];
        // No line, and a flat one.
        for lines in [vec![], vec![line("flat", ink(40, 0.0, 0.0))]] {
            let found = samples(&lines, &BTreeMap::new(), &own);
            assert_eq!(found.list.last().unwrap().strokes, own[0].strokes);
        }
        // A drawn line without a height.
        let lines = [line("note", ink(40, 30.0, 0.0))];
        for strokes in [vec![], ink(40, 0.0, 0.0)] {
            let own = [drawn("mine", strokes)];
            let found = samples(&lines, &BTreeMap::new(), &own);
            assert_eq!(found.list[1].strokes, own[0].strokes);
        }
    }

    #[test]
    fn look_counts_every_line_once() {
        let sentence = sentences(&[], 1)[0];
        let lines = vec![
            line("abc cab", ink(60, 30.0, 0.0)),
            line("wrong", ink(60, 30.0, 1.0)),
            line("bca abc", ink(60, 30.0, 2.0)),
            // The tiny model does not know these letters.
            line("secret", ink(60, 30.0, 3.0)),
            line(sentence, ink(60, 30.0, 4.0)),
            // More letters than points.
            line("wrong", ink(6, 30.0, 5.0)),
            line("wrong", ink(60, 30.0, 6.0)),
            line("wrong", ink(60, 30.0, 7.0)),
        ];
        let answers = answers([
            (&lines[1], text("cab abc")),
            (&lines[2], Answer::LeaveOut),
            (&lines[5], text("abcabcabcabc")),
            (&lines[6], text("")),
            (&lines[7], text("a")),
        ]);
        let own = [
            drawn("cab cab", ink(60, 90.0, 0.0)),
            drawn("cab cab", ink(60, 90.0, 0.0)),
        ];
        let found = Collected {
            lines,
            waiting: 4,
            unreadable: 5,
            landscape: 6,
            ..Collected::default()
        };
        let control = Control::new();
        let look = look(&tiny(), &found, &answers, &own, &control).unwrap();
        assert_eq!(control.progress(), 1.0);
        assert_eq!(look.good + look.ask.len() + look.left_out, 10);
        // The first line alone has no sure verdict from random weights. The empty text and the
        // very short one are too short to learn from.
        assert!((3..=4).contains(&look.good), "{look:?}");
        assert!((6..=7).contains(&look.left_out), "{look:?}");
        assert_eq!(look.practice, 3);
        assert_eq!((look.waiting, look.unreadable, look.landscape), (4, 5, 6));
    }

    #[test]
    fn look_gives_the_lines_to_ask_about() {
        // The same ink with two texts: the one that reads better may be right, the other is
        // wrong. Both are too near to each other to be sure.
        let mut lines = vec![
            line("bac", ink(60, 30.0, 1.0)),
            line("abc cab", ink(60, 30.0, 0.0)),
            line("bca abc", ink(60, 30.0, 0.0)),
        ];
        for (line, page) in lines.iter_mut().zip(1..) {
            line.page = page;
        }
        let answers = answers([(&lines[0], Answer::LeaveOut)]);
        let found = collected(lines);
        let look = look(&tiny(), &found, &answers, &[], &Control::new()).unwrap();
        assert_eq!((look.good, look.ask.len(), look.left_out), (0, 1, 2));
        // The first line has no sample: the places of the samples are not those of the lines.
        let list = samples(&found.lines, &answers, &[]).list;
        let options = LearnOptions::default();
        let judged = tiny().judge(&list, &options, &Control::new()).unwrap();
        let place = judged.iter().position(|j| j.verdict == Verdict::Ask);
        let wanted = &found.lines[1 + place.unwrap()];
        let asked = &look.ask[0];
        assert_eq!((&asked.text, asked.page), (&wanted.text, wanted.page));
        assert_eq!((&asked.id, &asked.strokes), (&wanted.id, &wanted.strokes));
        assert_eq!(asked.note, "Diary");
        // Neither the texts nor the title.
        let shown = format!("{look:?}");
        for content in ["cab", "bca", "Diary"] {
            assert!(!shown.contains(content), "{shown}");
        }
    }

    #[test]
    fn letters_are_rare_when_the_good_lines_lack_them() {
        let mut lines = vec![line("zzzzzzzzzzzzzzzzzzzz", ink(60, 30.0, 0.0))];
        lines.push(line("abab", ink(400, 30.0, 1.0)));
        let answers = answers([(&lines[1], text(&"ab".repeat(15)))]);
        let look = look(&tiny(), &collected(lines), &answers, &[], &Control::new()).unwrap();
        assert_eq!(look.good, 1);
        assert!(!look.rare.contains(&'a') && !look.rare.contains(&'b'));
        // The line with it cannot be learned from.
        assert!(look.rare.contains(&'z'));
    }

    #[test]
    fn practice_is_for_the_letters_that_are_rare() {
        let lines = vec![
            line(&"j".repeat(15), ink(60, 30.0, 0.0)),
            line(&"q".repeat(15), ink(60, 30.0, 1.0)),
            line("wrong", ink(60, 30.0, 2.0)),
        ];
        let answers = answers([
            (&lines[1], Answer::LeaveOut),
            (&lines[2], text(&"z".repeat(15))),
        ]);
        let own = [drawn(&"x".repeat(15), ink(60, 90.0, 0.0))];
        let (chosen, rare) = practice(&collected(lines), &answers, &own, 3);
        let have = ["j", "z", "x"].map(|s| Sample::new(s.repeat(15), vec![]));
        assert_eq!(chosen, sentences(&have, 3));
        assert_ne!(chosen, sentences(&[], 3));
        for (letter, wanted) in [('j', false), ('z', false), ('x', false), ('q', true)] {
            assert_eq!(rare.contains(&letter), wanted, "{letter}");
        }
    }

    #[test]
    fn look_works_without_lines() {
        let nothing = Collected::default();
        let look = look(&tiny(), &nothing, &BTreeMap::new(), &[], &Control::new()).unwrap();
        assert_eq!((look.good, look.ask.len(), look.left_out), (0, 0, 0));
        assert_eq!(look.rare.len(), 62);
    }

    #[test]
    fn too_few_lines_are_not_enough() {
        let own: Vec<Drawn> = (0..3)
            .map(|i| drawn("abc cab", ink(60 + i, 30.0, 0.0)))
            .collect();
        // Not a word of this line may be in the error.
        let found = collected(vec![line("secret", ink(60, 30.0, 0.0))]);
        let control = Control::new();
        let e = learn(&tiny(), &found, &BTreeMap::new(), &own, 1, &control).unwrap_err();
        assert!(matches!(e, Error::TooFew { good: 3 }), "{e:?}");
        assert_eq!(e.to_string(), "3 good lines are there, 50 are needed.");
        assert!(!format!("{e:?}").contains("secret"));
    }

    #[test]
    fn cancelled_work_is_stopped() {
        let found = collected(vec![line("abc cab", ink(60, 30.0, 0.0))]);
        let control = Control::new();
        control.cancel();
        let none = BTreeMap::new();
        let looked = look(&tiny(), &found, &none, &[], &control);
        assert!(matches!(looked, Err(Error::Stopped)));
        let learned = learn(&tiny(), &found, &none, &[], 1, &control);
        assert!(matches!(learned, Err(Error::Stopped)));
    }

    #[test]
    fn every_failed_learning_says_what_to_do() {
        let needed = ENOUGH;
        for (error, wanted) in [
            (TrainError::Cancelled, "start it again"),
            (TrainError::TooLittle { found: 7, needed }, "50 are needed"),
            (TrainError::NoGain, "Add more lines and learn again"),
            (TrainError::Unreadable, "Check the lines"),
            (TrainError::Damaged, "Learn again"),
        ] {
            let shown = Error::from(error).to_string();
            assert!(shown.contains(wanted), "{shown}");
        }
    }

    #[test]
    fn a_line_is_written() {
        let m = tiny();
        let written = write(&m, "abc", 7).unwrap();
        assert!(!written.strokes.is_empty());
        assert_eq!(written, write(&m, "abc", 7).unwrap());
        assert_ne!(written.strokes, write(&m, "abc", 8).unwrap().strokes);
    }

    #[test]
    fn a_text_that_cannot_be_written_says_why() {
        let shown = |text: &str| write(&tiny(), text, 1).unwrap_err().to_string();
        assert_eq!(
            shown("abc 漢"),
            "these characters cannot be written: 漢 - change the text and try again"
        );
        assert_eq!(
            shown(&"a".repeat(201)),
            "the line has 201 characters, at most 200 can be written - change the text and try again"
        );
    }

    #[test]
    fn some_cores_stay_free() {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        assert!(threads() >= 1);
        assert!(threads() == 1 || threads() + 2 == cores);
    }

    /// `GARGOT_MODEL` is the path of ductus-base-1.fchw. Without `--release` it takes far
    /// longer.
    #[test]
    #[ignore = "needs the real base model and takes minutes"]
    fn learns_a_made_up_hand() {
        let path = std::env::var_os("GARGOT_MODEL").expect("GARGOT_MODEL is the base model");
        let base = Model::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let started = std::time::Instant::now();
        let lines = sentences(&[], 80)
            .into_iter()
            .zip(0..)
            .map(|(text, seed)| {
                let options = Options::default().neatness(1.0).seed(seed);
                let written = base.write(text, &options.threads(threads()), &Control::new());
                line(text, written.unwrap().strokes)
            })
            .collect();
        println!("80 lines written after {:?}", started.elapsed());
        let found = collected(lines);
        let control = Control::new();
        let (model, went) = learn(&base, &found, &BTreeMap::new(), &[], 1, &control).unwrap();
        println!("{went:?} after {:?}", started.elapsed());
        assert_eq!(control.progress(), 1.0);
        assert!(went.used >= ENOUGH);
        assert!(went.readable > 0 && went.readable <= went.words);
        let again = Model::from_bytes(&model.to_bytes()).unwrap();
        assert_eq!(again.name(), "my hand");
    }
}
