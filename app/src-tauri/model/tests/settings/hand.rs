//! The cases of the page of the app before (`hand.test.ts`), and what is new here. The lines are made
//! up. What holds a text or ink has no `Debug`, so it is compared without one.

use std::path::PathBuf;

use notedown_app_core::hand::{
    HandInfo, HandJob, HandLine, HandLook, Learned, RunningJob, Stroke, Written,
};
use notedown_app_model::settings::hand::{
    self, HandAnswer, HandAsk, HandNews, HandPlace, HandUi, LearnEnd, Notice, view,
};
use notedown_app_model::settings::{Answer, Ask};

use super::*;

fn line(n: u64) -> HandLine {
    HandLine {
        id: format!("line-{n}"),
        text: format!("made up line {n}"),
        note: "Garden/Plan.note".to_owned(),
        page: n,
        strokes: vec![Stroke(vec![[0.0, 0.0], [10.0, 20.0]])],
    }
}

fn look() -> HandLook {
    HandLook {
        good: 564,
        ask: vec![line(1), line(2), line(3)],
        left_out: 240,
        waiting: 0,
        unreadable: 0,
        landscape: 0,
        rare: String::new(),
    }
}

fn state() -> HandInfo {
    HandInfo {
        base: true,
        model: false,
        before: false,
        look: Some(look()),
        learning: false,
        stored: true,
        problem: None,
        running: None,
    }
}

fn with_model() -> HandInfo {
    HandInfo {
        model: true,
        ..state()
    }
}

fn with_both() -> HandInfo {
    HandInfo {
        before: true,
        ..with_model()
    }
}

/// After a delete.
fn nothing() -> HandInfo {
    HandInfo {
        look: None,
        stored: false,
        ..state()
    }
}

fn looked(look: HandLook) -> HandInfo {
    HandInfo {
        look: Some(look),
        ..state()
    }
}

fn runs(job: HandJob, value: f64) -> Option<RunningJob> {
    Some(RunningJob { job, value })
}

fn learned() -> Learned {
    Learned {
        used: 592,
        readable: 46,
        words: 80,
    }
}

fn written() -> Written {
    Written {
        strokes: vec![Stroke(vec![[0.0, 0.0]])],
        hard_to_read: false,
    }
}

fn no<T>(why: &str) -> Result<T, String> {
    Err(why.to_owned())
}

/// The page with a core that answers at once, or when a test lets it.
struct Rig {
    page: Settings,
    status: Result<HandInfo, String>,
    /// What a stop, a swap and a delete say.
    after: Result<HandInfo, String>,
    started: Result<(), String>,
    saved: Result<(), String>,
    sentences: Result<Vec<String>, String>,
    written: Result<Written, String>,
    exported: Result<Option<PathBuf>, String>,
    /// These wait for [`Rig::go`].
    slow: Vec<&'static str>,
    waits: Vec<(u64, HandAsk)>,
    /// What was asked for, with what a test looks at.
    asked: Vec<String>,
}

fn told(ask: &HandAsk) -> (&'static str, String) {
    match ask {
        HandAsk::Read { .. } => ("read", String::new()),
        HandAsk::Start(job) => ("start", format!("{job:?}")),
        HandAsk::Stop => ("stop", String::new()),
        HandAsk::Save {
            id,
            text,
            leave_out,
        } => ("save", format!("{id} {text:?} {leave_out}")),
        HandAsk::Practise(_, count) => ("practise", count.to_string()),
        HandAsk::Write { text, seed, .. } => ("write", format!("{text} {seed}")),
        HandAsk::Swap => ("swap", String::new()),
        HandAsk::Export => ("export", String::new()),
        HandAsk::Delete => ("delete", String::new()),
    }
}

impl Rig {
    /// The page of somebody who has this state.
    fn open(status: HandInfo) -> Self {
        let mut rig = Self::before(Ok(status));
        rig.run(|page| page.open(SettingsPage::Handwriting));
        rig.asked.clear();
        rig
    }

    fn before(status: Result<HandInfo, String>) -> Self {
        Self {
            page: Settings::new(local(), PROGRAM.to_owned()),
            after: status.clone(),
            status,
            started: Ok(()),
            saved: Ok(()),
            sentences: Ok(["ab", "cd", "ef"].map(str::to_owned).to_vec()),
            written: Ok(written()),
            exported: Ok(None),
            slow: Vec::new(),
            waits: Vec::new(),
            asked: Vec::new(),
        }
    }

    fn run(&mut self, act: impl FnOnce(&mut Settings) -> Vec<Ask>) {
        let asks = act(&mut self.page);
        self.do_all(asks);
    }

    fn hand(&mut self, act: impl FnOnce(&mut hand::Hand) -> Vec<Ask>) {
        self.run(|page| act(&mut page.hand));
    }

    fn do_all(&mut self, asks: Vec<Ask>) {
        for ask in asks {
            let Ask::Hand(place, ask) = ask else {
                panic!("{ask:?}")
            };
            let (name, more) = told(&ask);
            self.asked.push(format!("{name} {more}").trim().to_owned());
            match self.slow.contains(&name) {
                true => self.waits.push((place, ask)),
                false => self.answer(place, &ask),
            }
        }
    }

    fn answer(&mut self, place: u64, ask: &HandAsk) {
        let answer = match ask {
            HandAsk::Read { number, from } => {
                let mut status = self.status.clone();
                if let Ok(HandInfo {
                    look: Some(look), ..
                }) = &mut status
                {
                    let mut lines = look.ask.iter();
                    let shown = lines.position(|line| Some(&line.id) == from.as_ref());
                    look.keep_ink(shown.unwrap_or(0));
                }
                HandAnswer::Read(*number, status)
            }
            HandAsk::Start(job) => HandAnswer::Started(*job, self.started.clone()),
            HandAsk::Stop => HandAnswer::Stopped(self.after.clone()),
            HandAsk::Save { .. } => HandAnswer::Saved(self.saved.clone()),
            HandAsk::Practise(number, _) => HandAnswer::Practice(*number, self.sentences.clone()),
            HandAsk::Write { number, .. } => HandAnswer::Written(*number, self.written.clone()),
            HandAsk::Swap => HandAnswer::Swapped(self.after.clone()),
            HandAsk::Export => HandAnswer::Exported(self.exported.clone()),
            HandAsk::Delete => HandAnswer::Deleted(self.after.clone()),
        };
        self.run(|page| page.answer(Answer::Hand(place, answer), NOW));
    }

    /// All that waits is answered now.
    fn go(&mut self) {
        self.slow.clear();
        for (place, ask) in std::mem::take(&mut self.waits) {
            self.answer(place, &ask);
        }
    }

    fn hear(&mut self, news: HandNews) {
        self.hand(|hand| hand.hear(news));
    }

    fn done(&mut self, job: HandJob, info: HandInfo, learned: Option<Learned>) {
        self.hear(HandNews::Done { job, info, learned });
    }

    fn failed(&mut self, job: HandJob, done: bool, text: &str) {
        let text = text.to_owned();
        self.hear(HandNews::Failed { job, done, text });
    }

    fn progress(&mut self, job: HandJob, value: f64) {
        self.hear(HandNews::Progress { job, value });
    }

    fn start(&mut self, job: HandJob) {
        self.hand(|hand| hand.start(job));
    }

    fn right(&mut self, text: &str) {
        self.page.hand.draft = text.to_owned();
        self.hand(hand::Hand::right);
    }

    fn write(&mut self, text: &str) {
        self.hand(|hand| hand.write(text));
    }

    fn delete(&mut self) {
        self.page.hand.ask_delete();
        self.hand(hand::Hand::delete);
    }

    /// Somebody else logs in.
    fn other_account(&mut self) {
        self.run(|page| {
            page.know(AppConfig {
                account: Some("ole".to_owned()),
                ..local()
            })
        });
    }

    /// How often something with this name was asked for.
    fn count(&self, name: &str) -> usize {
        let named = |ask: &&String| ask.split(' ').next() == Some(name);
        self.asked.iter().filter(named).count()
    }

    fn info(&self) -> &HandInfo {
        self.page.hand.info().expect("a state")
    }

    fn is(&self, info: &HandInfo) -> bool {
        self.page.hand.info() == Some(info)
    }

    fn good(&self) -> (u64, u64) {
        let look = self.info().look.as_ref().expect("a look");
        (look.good, look.left_out)
    }

    fn ids(&self) -> Vec<String> {
        let lines = self.page.hand.lines().iter();
        lines.map(|line| line.id.clone()).collect()
    }

    fn draft(&self) -> &str {
        &self.page.hand.draft
    }

    fn problems(&self) -> Vec<(HandPlace, &str)> {
        self.page.hand.problems().collect()
    }

    fn running(&self) -> Option<(HandJob, f64)> {
        let running = self.info().running.as_ref();
        running.map(|running| (running.job, running.value))
    }
}

// The box around the ink.

#[test]
fn the_box_has_room_for_the_pen() {
    let ink = |strokes: &[&[[f32; 2]]]| {
        let strokes: Vec<_> = strokes.iter().map(|one| Stroke(one.to_vec())).collect();
        hand::ink_box(&strokes)
    };
    assert_eq!(ink(&[]), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(ink(&[&[]]), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(ink(&[&[[5.0, 7.0]]]), [4.0, 6.0, 2.0, 2.0]);
    let two = ink(&[&[[0.0, 0.0], [10.0, 20.0]], &[[30.0, 5.25], [100.0, 0.0]]]);
    assert_eq!(two, [-2.0, -2.0, 104.0, 24.0]);
    // A long line: 1 % of the width.
    let long = ink(&[&[[0.0, 0.0], [1000.0, 20.0]]]);
    assert_eq!(long, [-10.0, -10.0, 1020.0, 40.0]);
    for size in [0.00001, 0.0004, 0.004, 0.02, 0.5] {
        for end in [[size, size], [size, 0.0], [0.0, size]] {
            let [_, _, width, height] = ink(&[&[[0.0, 0.0], end]]);
            assert!(width > 0.0 && height > 0.0, "{end:?}");
        }
    }
}

// What the page shows.

fn ui() -> HandUi<'static> {
    HandUi {
        unread: None,
        is_logged_in: true,
        learned: None,
        learn_end: None,
        is_deleting: false,
    }
}

/// The sections: base, lines, ask, practice, learn, result, remove.
fn sections(view: &hand::HandView) -> [bool; 7] {
    [
        view.base,
        view.lines,
        view.ask,
        view.practice,
        view.learn,
        view.result,
        view.remove,
    ]
}

fn notice(text: &str, is_bad: bool, retries: bool, logs_in: bool) -> Option<Notice> {
    Some(Notice {
        text: text.to_owned(),
        is_bad,
        retries,
        logs_in,
    })
}

const NO: bool = false;
const YES: bool = true;

#[test]
fn before_a_state_there_is_only_a_notice() {
    let shown = view(None, &ui());
    let reads = "Looking at your handwriting...";
    assert_eq!(shown.notice, notice(reads, NO, NO, NO));
    assert_eq!(sections(&shown), [NO; 7]);
    let nobody = HandUi {
        unread: Some("Log in first."),
        is_logged_in: false,
        ..ui()
    };
    let shown = view(None, &nobody);
    assert_eq!(shown.notice, notice("Log in first.", NO, NO, YES));
    assert_eq!(sections(&shown), [NO; 7]);
    let failed = HandUi {
        unread: Some("No state."),
        ..ui()
    };
    assert_eq!(
        view(None, &failed).notice,
        notice("No state.", YES, YES, NO)
    );
    // A later read that fails: the sections of the last state stay.
    let shown = view(Some(&state()), &failed);
    let old = "No state. This page shows what was read before.";
    assert_eq!(shown.notice, notice(old, YES, YES, NO));
    assert!(shown.lines && shown.ask && shown.learn);
}

#[test]
fn a_file_that_cannot_be_read_leaves_the_result_and_delete() {
    let problem = "Update Notedown to use it.";
    let mut info = HandInfo {
        look: None,
        problem: Some(problem.to_owned()),
        ..with_both()
    };
    let shown = view(Some(&info), &ui());
    assert_eq!(shown.notice, notice(problem, YES, NO, NO));
    assert_eq!(sections(&shown), [NO, NO, NO, NO, NO, YES, YES]);
    assert!(shown.before);
    // A step that runs keeps its Stop.
    for job in [HandJob::Look, HandJob::Learn] {
        info.running = runs(job, 0.4);
        let shown = view(Some(&info), &ui());
        assert_eq!(shown.lines, job == HandJob::Look);
        assert_eq!(shown.learn, job == HandJob::Learn);
    }
}

#[test]
fn each_step_shows_after_the_one_before() {
    let bare = |base, stored| HandInfo {
        base,
        look: None,
        stored,
        ..state()
    };
    let of = |info: &HandInfo| sections(&view(Some(info), &ui()));
    assert_eq!(of(&bare(false, false)), [YES, NO, NO, NO, NO, NO, NO]);
    assert!(view(Some(&bare(false, false)), &ui()).notice.is_none());
    assert_eq!(of(&bare(true, false)), [NO, YES, NO, YES, NO, NO, NO]);
    assert_eq!(of(&bare(true, true)), [NO, YES, NO, YES, NO, NO, YES]);
    assert_eq!(of(&bare(false, true)), [YES, NO, NO, NO, NO, NO, YES]);
    assert_eq!(of(&state()), [NO, YES, YES, YES, YES, NO, YES]);
    assert_eq!(of(&with_model()), [NO, YES, YES, YES, YES, YES, YES]);
    let all_seen = looked(HandLook {
        ask: Vec::new(),
        ..look()
    });
    assert_eq!(of(&all_seen), [NO, YES, NO, YES, YES, NO, YES]);
    assert!(view(Some(&bare(true, false)), &ui()).counts.is_none());
}

#[test]
fn with_too_few_lines_learn_is_off_and_says_why() {
    let few = |good| looked(HandLook { good, ..look() });
    let shown = view(Some(&few(23)), &ui());
    // The lines are next, so it is short and they stay in view.
    assert!(shown.missing.is_none());
    let missing = "You need 27\u{a0}more good lines.";
    assert_eq!(shown.below_lines.as_deref(), Some(missing));
    let note = "Learning needs 50 good lines. You have 23.";
    assert_eq!(shown.learn_note, note);
    assert!(shown.learn && !shown.can_learn && shown.can_start);
    assert!(!view(Some(&few(49)), &ui()).can_learn);
    let enough = view(Some(&few(50)), &ui());
    assert!(enough.can_learn && enough.missing.is_none() && enough.below_lines.is_none());
}

const TAKES: &str = "This takes about 10 minutes. You can use your Mac meanwhile.";

#[test]
fn with_enough_lines_it_can_learn() {
    let many = looked(HandLook {
        ask: (0..194).map(line).collect(),
        ..look()
    });
    let shown = view(Some(&many), &ui());
    let counts = "564\u{a0}good lines, 194 to look at, 240 left out";
    assert_eq!(shown.counts.as_deref(), Some(counts));
    assert!(shown.missing.is_none() && shown.can_learn && shown.is_first_time);
    assert_eq!(shown.learn_note, TAKES);
}

#[test]
fn while_it_learns_nothing_else_starts() {
    let learns = HandInfo {
        learning: true,
        running: runs(HandJob::Learn, 0.4),
        ..with_both()
    };
    let shown = view(Some(&learns), &ui());
    assert_eq!(shown.running, Some((HandJob::Learn, 0.4)));
    assert!(!shown.can_start && !shown.can_learn && !shown.can_swap);
    assert_eq!(shown.learn_note, TAKES);
    // One that this app did not start.
    let elsewhere = HandInfo {
        learning: true,
        ..state()
    };
    let shown = view(Some(&elsewhere), &ui());
    assert_eq!(
        shown.learn_note,
        "A learning runs that this window did not start. Open this page again when it is done."
    );
    assert!(!shown.can_learn && !shown.can_swap);
}

#[test]
fn the_result_says_how_the_learning_went() {
    let numbers = learned();
    let went = HandUi {
        learned: Some(&numbers),
        ..ui()
    };
    let shown = view(Some(&with_model()), &went);
    let readable = "46 of 80 test words can be read";
    assert_eq!(shown.readable.as_deref(), Some(readable));
    assert!(shown.result && !shown.is_first_time && !shown.before);
    assert!(view(Some(&state()), &went).readable.is_none());
    let shown = view(Some(&with_both()), &ui());
    assert!(shown.before && shown.can_swap && shown.readable.is_none());
    for learn_end in [LearnEnd::Failed, LearnEnd::Stopped] {
        let ended = HandUi {
            learn_end: Some(learn_end),
            ..ui()
        };
        assert!(view(Some(&with_model()), &ended).is_kept);
        let shown = view(Some(&state()), &ended);
        assert!(!shown.is_kept);
        let stopped = "The learning was stopped.";
        assert_eq!(shown.learn_note == stopped, learn_end == LearnEnd::Stopped);
    }
    assert!(!view(Some(&with_model()), &ui()).is_kept);
}

#[test]
fn a_delete_blocks_every_step() {
    let deletes = HandUi {
        is_deleting: true,
        ..ui()
    };
    let shown = view(Some(&with_both()), &deletes);
    assert!(!shown.can_start && !shown.can_learn && !shown.can_swap);
}

#[test]
fn the_texts_count_in_singular_and_plural() {
    let shown = |look| view(Some(&looked(look)), &ui());
    let one = shown(HandLook {
        good: 1,
        ask: Vec::new(),
        left_out: 0,
        ..look()
    });
    let counts = "1\u{a0}good line, 0 to look at, 0 left out";
    assert_eq!(one.counts.as_deref(), Some(counts));
    let missing = |good, ask| {
        let shown = shown(HandLook {
            good,
            ask,
            waiting: 1,
            ..look()
        });
        (shown.missing, shown.below_lines)
    };
    let waiting = "1\u{a0}page waits for its text. Look again later.";
    let both = format!("You need 1\u{a0}more good line. {waiting}");
    assert_eq!(missing(49, vec![line(1)]), (None, Some(both)));
    let row = "You need 2\u{a0}more good lines. Copy some practice sentences.";
    let two = (Some(row.to_owned()), Some(waiting.to_owned()));
    assert_eq!(missing(48, Vec::new()), two);
    let not_used = |unreadable, landscape, waiting| {
        shown(HandLook {
            unreadable,
            landscape,
            waiting,
            ..look()
        })
        .below_lines
    };
    assert_eq!(not_used(0, 0, 0), None);
    assert_eq!(
        not_used(3, 2, 1).as_deref(),
        Some(
            "3\u{a0}notes could not be read. 2\u{a0}landscape pages were left out. 1\u{a0}page waits for its \
             text. Look again later."
        )
    );
    assert_eq!(
        not_used(1, 1, 2).as_deref(),
        Some(
            "1\u{a0}note could not be read. 1\u{a0}landscape page was left out. 2\u{a0}pages wait for their \
             text. Look again later."
        )
    );
}

// The lines to look at.

#[test]
fn right_sends_the_text_as_it_is_now() {
    let mut rig = Rig::open(state());
    assert_eq!(rig.draft(), "made up line 1");
    rig.right(" the right text ");
    // The counts are changed here, not asked for.
    assert_eq!(rig.asked, [r#"save line-1 Some("the right text") false"#]);
    assert_eq!(rig.good(), (565, 240));
    assert_eq!(rig.ids(), ["line-2", "line-3"]);
    assert_eq!(rig.draft(), "made up line 2");
}

#[test]
fn right_without_a_text_sends_nothing() {
    let mut rig = Rig::open(state());
    rig.right("  ");
    assert!(rig.asked.is_empty() && !rig.page.hand.can_say_right());
}

#[test]
fn leave_out_sends_no_text() {
    let mut rig = Rig::open(state());
    rig.hand(hand::Hand::leave_out);
    assert_eq!(rig.asked, ["save line-1 None true"]);
    assert_eq!(rig.good(), (564, 241));
}

#[test]
fn undo_shows_the_line_with_the_text_that_was_read() {
    let mut rig = Rig::open(state());
    assert!(!rig.page.hand.can_undo());
    rig.hand(hand::Hand::undo);
    assert!(rig.asked.is_empty());
    rig.hand(hand::Hand::skip);
    rig.right("wrong");
    assert!(rig.page.hand.can_undo());
    rig.hand(hand::Hand::undo);
    assert_eq!(rig.asked[1..], ["save line-2 None false"]);
    assert_eq!(rig.ids(), ["line-1", "line-2", "line-3"]);
    assert_eq!((rig.page.hand.at(), rig.draft()), (1, "made up line 2"));
    assert!(rig.is(&state()));
    assert!(!rig.page.hand.can_undo());
    rig.hand(hand::Hand::leave_out);
    rig.hand(hand::Hand::undo);
    assert!(rig.is(&state()), "it takes back what was left out too");
}

#[test]
fn skip_sends_nothing_and_begins_again_after_the_last_line() {
    let mut rig = Rig::open(state());
    for next in ["made up line 2", "made up line 3", "made up line 1"] {
        rig.hand(hand::Hand::skip);
        assert_eq!(rig.draft(), next);
    }
    // After an answer for the last line the first one comes.
    rig.hand(hand::Hand::skip);
    rig.hand(hand::Hand::skip);
    rig.right("x");
    assert_eq!((rig.page.hand.at(), rig.draft()), (0, "made up line 1"));
}

#[test]
fn one_answer_is_saved_at_a_time() {
    let mut rig = Rig::open(state());
    rig.slow = vec!["save"];
    rig.right("x");
    assert!(rig.page.hand.is_saving());
    rig.hand(hand::Hand::right);
    rig.hand(hand::Hand::leave_out);
    rig.hand(hand::Hand::skip);
    assert_eq!(rig.count("save"), 1);
    assert_eq!(rig.page.hand.at(), 0);
    rig.go();
    assert!(!rig.page.hand.is_saving());
    assert_eq!(rig.ids(), ["line-2", "line-3"]);
}

#[test]
fn an_answer_that_fails_keeps_the_line_and_what_was_typed() {
    let mut rig = Rig::open(state());
    rig.saved = no("The disk is full.");
    rig.right("typed");
    assert_eq!(rig.problems(), [(HandPlace::Ask, "The disk is full.")]);
    assert!(!rig.page.hand.is_saving());
    assert_eq!(rig.count("read"), 1);
    assert_eq!((rig.ids().len(), rig.draft()), (3, "typed"));
    // Also when the read after it fails.
    rig.status = no("The state could not be read.");
    rig.hand(hand::Hand::right);
    let notice = rig.page.hand_view().notice.unwrap();
    let old = "The state could not be read. This page shows what was read before.";
    assert_eq!(notice.text, old);
    assert_eq!((rig.ids().len(), rig.draft()), (3, "typed"));
    rig.status = Ok(state());
    rig.hand(hand::Hand::open);
    assert!(rig.page.hand_view().notice.is_none());
    assert_eq!(rig.draft(), "typed");
}

#[test]
fn a_new_look_during_an_answer_counts_nothing_twice() {
    let mut rig = Rig::open(state());
    rig.start(HandJob::Look);
    rig.slow = vec!["save"];
    rig.right("x");
    let fresh = looked(HandLook {
        good: 1,
        ask: vec![line(9)],
        ..look()
    });
    rig.status = Ok(fresh.clone());
    rig.done(HandJob::Look, fresh.clone(), None);
    rig.go();
    assert!(rig.is(&fresh) && !rig.page.hand.can_undo());
    assert_eq!(rig.count("read"), 1);
}

// The steps.

#[test]
fn a_step_shows_its_progress_and_the_state_after_it() {
    let mut rig = Rig::open(HandInfo {
        look: None,
        ..state()
    });
    rig.start(HandJob::Look);
    assert_eq!(rig.running(), Some((HandJob::Look, 0.0)));
    rig.start(HandJob::Look);
    rig.progress(HandJob::Look, 0.5);
    assert_eq!(rig.running(), Some((HandJob::Look, 0.5)));
    rig.done(HandJob::Look, state(), None);
    assert!(rig.is(&state()));
    assert_eq!(rig.draft(), "made up line 1");
    // The event brought the state.
    assert_eq!(rig.asked, ["start Look"]);
}

/// Two steps never run together. A late word of the one before does not change the bar.
#[test]
fn the_progress_of_another_step_changes_nothing() {
    let mut rig = Rig::open(state());
    rig.start(HandJob::Look);
    rig.progress(HandJob::Look, 0.2);
    rig.progress(HandJob::Pull, 0.9);
    assert_eq!(rig.running(), Some((HandJob::Look, 0.2)));
}

#[test]
fn a_step_that_runs_when_the_page_opens_is_shown() {
    let mut rig = Rig::open(HandInfo {
        learning: true,
        running: runs(HandJob::Learn, 0.3),
        ..state()
    });
    rig.progress(HandJob::Learn, 0.31);
    assert_eq!(rig.running(), Some((HandJob::Learn, 0.31)));
    rig.done(HandJob::Learn, with_model(), Some(learned()));
    assert!(rig.page.hand_view().readable.is_some());
}

#[test]
fn a_learning_writes_the_sample_with_the_new_model() {
    let mut rig = Rig::open(state());
    assert!(rig.page.hand.sample().is_none());
    rig.start(HandJob::Learn);
    rig.done(HandJob::Learn, with_model(), Some(learned()));
    assert_eq!(
        rig.asked,
        ["start Learn", "write Notedown can write like me. 1"]
    );
    let (_, text) = rig.page.hand.sample().unwrap();
    assert_eq!(text, "Notedown can write like me.");
}

#[test]
fn a_learning_that_fails_says_why_until_the_next_one() {
    let mut rig = Rig::open(with_model());
    let why = "The new model is no better.";
    rig.start(HandJob::Learn);
    rig.failed(HandJob::Learn, false, why);
    assert_eq!(rig.problems(), [(HandPlace::Learn, why)]);
    assert!(rig.page.hand_view().is_kept);
    assert_eq!((rig.count("read"), rig.running()), (1, None));
    // The reason stays while somebody goes on with the lines.
    rig.right("x");
    rig.write("Hello");
    assert_eq!(rig.problems(), [(HandPlace::Learn, why)]);
    rig.start(HandJob::Learn);
    assert!(rig.problems().is_empty() && !rig.page.hand_view().is_kept);
}

/// Only its state could not be read.
#[test]
fn a_learning_that_is_done_without_a_state_did_not_fail() {
    let mut rig = Rig::open(with_model());
    rig.start(HandJob::Learn);
    rig.failed(HandJob::Learn, true, "The state could not be read.");
    assert!(!rig.page.hand_view().is_kept);
    assert_eq!(rig.count("write"), 1, "there is a new model");
}

#[test]
fn a_step_that_is_stopped_does_not_come_back() {
    let mut rig = Rig::open(with_model());
    rig.start(HandJob::Learn);
    rig.slow = vec!["stop"];
    rig.hand(hand::Hand::stop);
    assert_eq!(rig.page.hand.busy_with(), Some(HandPlace::Learn));
    rig.hand(hand::Hand::stop);
    assert_eq!(rig.count("stop"), 1);
    rig.go();
    assert!(rig.page.hand.busy_with().is_none());
    let shown = rig.page.hand_view();
    assert_eq!(shown.learn_note, "The learning was stopped.");
    rig.progress(HandJob::Learn, 0.9);
    assert_eq!(rig.running(), None);
    rig.start(HandJob::Look);
    rig.hand(hand::Hand::stop);
    rig.hand(hand::Hand::stop);
    assert_eq!(rig.count("stop"), 2, "nothing runs any more");
}

#[test]
fn a_learning_that_was_done_before_the_stop_is_not_stopped() {
    let mut rig = Rig::open(state());
    rig.after = Ok(with_model());
    rig.start(HandJob::Learn);
    rig.slow = vec!["stop"];
    rig.hand(hand::Hand::stop);
    rig.done(HandJob::Learn, with_model(), Some(learned()));
    rig.go();
    let shown = rig.page.hand_view();
    assert!(!shown.is_kept && shown.readable.is_some());
    // The end can be heard after the answer to the stop too.
    let mut rig = Rig::open(state());
    rig.after = Ok(with_model());
    rig.start(HandJob::Learn);
    rig.hand(hand::Hand::stop);
    rig.done(HandJob::Learn, with_model(), Some(learned()));
    let shown = rig.page.hand_view();
    assert!(!shown.is_kept && shown.readable.is_some());
}

#[test]
fn a_step_that_is_refused_does_not_run() {
    let mut rig = Rig::open(state());
    let why = "Another handwriting step is running.";
    rig.started = no(why);
    rig.start(HandJob::Learn);
    assert_eq!(rig.problems(), [(HandPlace::Learn, why)]);
    assert_eq!((rig.running(), rig.count("read")), (None, 1));
    rig.status = no("The state could not be read.");
    rig.start(HandJob::Learn);
    assert!(rig.is(&state()));
}

#[test]
fn a_read_from_before_a_start_is_made_again() {
    let mut rig = Rig::open(state());
    rig.slow = vec!["read", "start"];
    rig.hand(hand::Hand::open);
    rig.start(HandJob::Look);
    let (place, read) = rig.waits.remove(0);
    rig.answer(place, &read);
    assert_eq!(rig.running(), Some((HandJob::Look, 0.0)), "it is too old");
    rig.status = Ok(HandInfo {
        running: runs(HandJob::Look, 0.2),
        ..state()
    });
    rig.go();
    assert_eq!(rig.count("read"), 2);
    assert_eq!(rig.running(), Some((HandJob::Look, 0.2)));
}

#[test]
fn the_base_model_clears_the_errors_of_the_steps_that_missed_it() {
    let mut rig = Rig::open(state());
    rig.start(HandJob::Look);
    rig.failed(HandJob::Look, false, "The base model is missing.");
    rig.start(HandJob::Pull);
    assert_eq!(rig.problems().len(), 1);
    rig.done(HandJob::Pull, state(), None);
    assert!(rig.problems().is_empty());
}

// An answer while a step ends.

/// What the core says after the answer for the first line.
fn answered() -> HandInfo {
    HandInfo {
        look: Some(HandLook {
            good: 565,
            ask: vec![line(2), line(3)],
            ..look()
        }),
        ..with_both()
    }
}

#[test]
fn an_old_state_does_not_bring_the_line_back() {
    for job in [HandJob::Look, HandJob::Learn, HandJob::Pull] {
        let mut rig = Rig::open(with_both());
        rig.start(job);
        rig.right("x");
        rig.status = Ok(answered());
        rig.done(job, with_both(), None);
        assert!(rig.is(&answered()), "{job:?}");
        assert_eq!((rig.draft(), rig.count("read")), ("made up line 2", 1));
    }
    let acts: [fn(&mut hand::Hand) -> Vec<Ask>; 2] = [hand::Hand::stop, hand::Hand::swap];
    for act in acts {
        let mut rig = Rig::open(with_both());
        rig.slow = vec!["stop", "swap"];
        rig.start(HandJob::Look);
        rig.hand(act);
        // A swap waits for no look.
        rig.right("x");
        rig.status = Ok(answered());
        rig.go();
        assert!(rig.is(&answered()));
        assert_eq!(rig.count("read"), 1);
    }
}

#[test]
fn a_state_waits_for_the_answer_that_is_being_saved() {
    let mut rig = Rig::open(with_both());
    rig.start(HandJob::Learn);
    rig.slow = vec!["save"];
    rig.right("x");
    rig.done(HandJob::Learn, with_both(), None);
    assert_eq!(rig.count("read"), 0);
    rig.status = Ok(answered());
    rig.go();
    assert!(rig.is(&answered()));
    assert_eq!(rig.count("read"), 1);
}

#[test]
fn an_answer_from_before_the_step_needs_no_read() {
    let mut rig = Rig::open(with_both());
    rig.right("x");
    rig.start(HandJob::Learn);
    rig.done(HandJob::Learn, answered(), None);
    assert_eq!(rig.count("read"), 0);
}

// The result.

#[test]
fn the_same_text_is_written_with_another_seed() {
    let mut rig = Rig::before(Ok(with_model()));
    rig.run(|page| page.open(SettingsPage::Handwriting));
    let first = "write Notedown can write like me.";
    assert_eq!(rig.asked, ["read".to_owned(), format!("{first} 1")]);
    rig.write("Hello");
    rig.write("Hello");
    // Without a text of its own the last one is written again.
    rig.write("  ");
    assert_eq!(
        rig.asked[2..],
        ["write Hello 2", "write Hello 3", "write Hello 4"]
    );
    rig.hand(hand::Hand::open);
    assert_eq!(rig.count("write"), 4, "the sample is there");
    let without = Rig::before(Ok(state()));
    assert_eq!(without.count("write"), 0);
}

#[test]
fn only_the_newest_text_is_shown() {
    let mut rig = Rig::open(with_model());
    rig.slow = vec!["write"];
    rig.write("Hello");
    assert!(rig.page.hand.is_writing());
    rig.write("Bye");
    assert_eq!(rig.count("write"), 1, "one at a time");
    rig.start(HandJob::Learn);
    rig.done(HandJob::Learn, with_model(), None);
    // The one of the model before does not count.
    let (place, old) = rig.waits.remove(0);
    rig.answer(place, &old);
    assert!(rig.page.hand.sample().is_none() && rig.page.hand.is_writing());
    rig.go();
    assert!(rig.page.hand.sample().is_some() && !rig.page.hand.is_writing());
}

#[test]
fn a_sample_that_fails_is_not_tried_again_and_again() {
    let mut rig = Rig::before(Ok(with_model()));
    rig.written = no("The model is damaged.");
    rig.run(|page| page.open(SettingsPage::Handwriting));
    let damaged = [(HandPlace::Write, "The model is damaged.")];
    assert_eq!(rig.problems(), damaged);
    assert_eq!(rig.count("write"), 1);
}

#[test]
fn a_swap_writes_the_text_again_and_forgets_the_numbers() {
    for after in [Ok(with_both()), no("The state could not be read.")] {
        let mut rig = Rig::open(with_both());
        rig.start(HandJob::Learn);
        rig.done(HandJob::Learn, with_both(), Some(learned()));
        rig.write("Hello");
        assert!(rig.page.hand_view().readable.is_some());
        let works = after.is_ok();
        rig.after = after;
        rig.hand(hand::Hand::swap);
        assert!(rig.page.hand_view().readable.is_none());
        assert_eq!(rig.asked.last().unwrap() == "write Hello 4", works);
        assert_eq!(rig.problems().len(), usize::from(!works));
    }
}

#[test]
fn the_numbers_belong_to_the_model_in_use() {
    let mut rig = Rig::open(with_model());
    rig.start(HandJob::Learn);
    rig.done(HandJob::Learn, with_model(), Some(learned()));
    // A learning that failed or was stopped changes no model.
    rig.start(HandJob::Learn);
    rig.hand(hand::Hand::stop);
    rig.start(HandJob::Learn);
    rig.failed(HandJob::Learn, false, "No.");
    assert!(rig.page.hand_view().readable.is_some());
    // One that this app did not start can.
    rig.status = Ok(HandInfo {
        learning: true,
        ..with_model()
    });
    rig.hand(hand::Hand::open);
    assert!(rig.page.hand_view().readable.is_none());
}

#[test]
fn an_export_says_where_the_file_is_and_a_cancel_nothing() {
    let mut rig = Rig::open(with_model());
    rig.exported = Ok(Some("/tmp/my-hand.fchw".into()));
    rig.hand(hand::Hand::export);
    let there = Some("/tmp/my-hand.fchw");
    assert_eq!(rig.page.hand.exported(), there);
    rig.exported = Ok(None);
    rig.slow = vec!["export"];
    rig.hand(hand::Hand::export);
    assert_eq!(rig.page.hand.busy_with(), Some(HandPlace::Export));
    rig.hand(hand::Hand::export);
    rig.hand(hand::Hand::swap);
    assert_eq!((rig.count("export"), rig.count("swap")), (2, 0));
    rig.go();
    assert_eq!(rig.page.hand.exported(), None);
    assert!(rig.problems().is_empty() && rig.page.hand.busy_with().is_none());
}

// The practice.

#[test]
fn sentences_come_when_somebody_asks_and_again_after_a_look() {
    let mut rig = Rig::open(state());
    rig.start(HandJob::Look);
    rig.done(HandJob::Look, state(), None);
    assert_eq!(rig.count("practise"), 0, "nobody asked for them");
    rig.slow = vec!["practise"];
    rig.hand(hand::Hand::practise);
    let finds = ("Looking for sentences...", Tone::Plain);
    let note = |rig: &Rig| {
        let (text, tone) = rig.page.hand.practice_note();
        (text.into_owned(), tone)
    };
    assert_eq!(note(&rig), (finds.0.to_owned(), finds.1));
    rig.go();
    assert_eq!(rig.asked.last().unwrap(), "practise 10");
    let sentences = rig.page.hand.sentences().unwrap();
    assert!(sentences == ["ab", "cd", "ef"]);
    rig.sentences = Ok(vec!["gh".to_owned()]);
    rig.start(HandJob::Look);
    rig.done(HandJob::Look, state(), None);
    assert!(rig.page.hand.sentences().unwrap() == ["gh"]);
    rig.sentences = no("The notes cannot be read.");
    rig.hand(hand::Hand::practise);
    let why = "The notes cannot be read.";
    assert_eq!(note(&rig), (why.to_owned(), Tone::Bad));
    assert!(!rig.page.hand.is_finding());
}

#[test]
fn the_practice_names_the_rare_letters() {
    let note = |look: Option<HandLook>| {
        let rig = Rig::open(HandInfo { look, ..state() });
        rig.page.hand.practice_note().0.into_owned()
    };
    let rare = |rare: &str| {
        Some(HandLook {
            rare: rare.to_owned(),
            ..look()
        })
    };
    let begins = "Sentences with letters that are still rare in your lines";
    assert_eq!(note(None), format!("{begins}."));
    assert_eq!(note(rare("JQ4")), format!("{begins}: J Q 4"));
    let enough = "Your lines hold enough of every letter. You can still add more.";
    assert_eq!(note(rare("")), enough);
}

// The notes of the rows.

#[test]
fn an_error_shows_at_its_step() {
    let mut rig = Rig::open(state());
    let counts = "564\u{a0}good lines, 3 to look at, 240 left out";
    let note = |rig: &Rig| {
        let view = rig.page.hand_view();
        let (text, tone) = rig.page.hand.look_note(&view);
        let problem = rig.page.hand.look_problem(&view);
        (text.into_owned(), tone, problem.map(str::to_owned))
    };
    assert_eq!(note(&rig), (counts.to_owned(), Tone::Plain, None));
    rig.start(HandJob::Look);
    rig.failed(HandJob::Look, false, "No.");
    // The counts of the last look stay beside the error.
    let failed = (counts.to_owned(), Tone::Plain, Some("No.".to_owned()));
    assert_eq!(note(&rig), failed);
    let mut rig = Rig::open(nothing());
    let explains = "Notedown looks for written lines in your notes and checks which ones are good \
                    to learn from. This happens on your Mac.";
    assert_eq!(note(&rig), (explains.to_owned(), Tone::Plain, None));
    rig.start(HandJob::Look);
    rig.failed(HandJob::Look, false, "No.");
    assert_eq!(note(&rig), ("No.".to_owned(), Tone::Bad, None));
    // Without the base model there is only its row.
    assert_eq!(rig.page.hand.base_problem(), Some("No."));
    rig.start(HandJob::Pull);
    rig.failed(HandJob::Pull, false, "Offline.");
    assert_eq!(rig.page.hand.base_problem(), Some("Offline."));

    let mut rig = Rig::open(state());
    let view = rig.page.hand_view();
    let learn = |rig: &Rig| rig.page.hand.learn_note(&view).0.into_owned();
    assert_eq!(learn(&rig), TAKES);
    rig.start(HandJob::Learn);
    rig.failed(HandJob::Learn, false, "Too few.");
    assert_eq!(learn(&rig), "Too few.");
}

#[test]
fn the_rows_say_what_they_do() {
    let mut rig = Rig::open(with_both());
    let hand = &rig.page.hand;
    let head = ("Garden/Plan.note, page 1".to_owned(), "1 of 3".to_owned());
    assert_eq!(hand.head(), Some(head));
    let correct = "Correct the text if it is wrong, then press Right. Leave out what is not normal \
                   writing.";
    assert_eq!(hand.ask_note().0, correct);
    assert_eq!(
        hand.write_note().0,
        "Each time it looks a little different."
    );
    assert_eq!(
        hand.export_note().0,
        "Saves the model as a file. It can imitate your handwriting, so keep it private. The \
         terms of the base model apply: non-commercial research."
    );
    assert_eq!(
        hand.swap_note().0,
        "Two learnings can differ. The model in use is kept, so you can change back."
    );
    let delete = "Removes all that Notedown learned from your handwriting.";
    assert_eq!(hand.delete_note().0, delete);
    rig.slow = vec!["write", "delete"];
    rig.write("x");
    assert_eq!(rig.page.hand.write_note().0, "Writing...");
    rig.exported = Ok(Some("/tmp/a.fchw".into()));
    rig.hand(hand::Hand::export);
    let saved = ("Saved to /tmp/a.fchw".into(), Tone::Fine);
    assert_eq!(rig.page.hand.export_note(), saved);
    rig.delete();
    assert_eq!(rig.page.hand.delete_note().0, "Deleting...");
    // After the last line only its answer can be taken back.
    let one = looked(HandLook {
        ask: vec![line(1)],
        ..look()
    });
    let mut rig = Rig::open(one);
    rig.right("x");
    assert!(rig.page.hand.head().is_none() && rig.page.hand_view().ask);
    assert_eq!(rig.page.hand.ask_note().0, "");
}

/// The words of the licence are fixed.
#[test]
fn the_terms_are_word_for_word() {
    assert_eq!(
        hand::TERMS,
        "The base model comes from Ductus and learned from the IAM handwriting database, which is \
         free for non-commercial research. The same terms apply to the base model and to the \
         model that learns your hand."
    );
    assert_eq!(hand::SIZE, "15 MB");
    assert_eq!(
        hand::WARNING,
        "The new model can imitate your handwriting. Only let it learn a hand whose owner agrees, \
         and keep the file private."
    );
    assert_eq!(
        hand::FLATCRAFT_NOTE,
        "FlatCraft writes longer texts with the exported file, and a cutting plotter draws them \
         with a pen. This needs FlatCraft 0.6.0 or later."
    );
    assert_eq!(
        hand::COPY,
        "Copy these into any note, one sentence per line. After the next sync and OCR, press Look \
         for Lines again."
    );
    let (question, line) = hand::QUESTION;
    assert_eq!(
        format!("{question} {line}"),
        "Delete your handwriting? Notedown deletes your answers and the handwriting models of this \
         account. Your notes stay."
    );
}

// Delete, and another account.

#[test]
fn a_delete_forgets_all_also_what_comes_late() {
    let mut rig = Rig::open(with_model());
    rig.right("x");
    rig.hand(hand::Hand::practise);
    rig.slow = vec!["write", "delete"];
    rig.write("Hello");
    rig.after = Ok(nothing());
    rig.delete();
    assert!(rig.page.hand.is_deleting() && !rig.page.hand.asks());
    // Nothing else starts meanwhile.
    rig.asked.clear();
    rig.hand(hand::Hand::right);
    rig.hand(hand::Hand::undo);
    rig.start(HandJob::Look);
    for act in [
        hand::Hand::swap,
        hand::Hand::export,
        hand::Hand::practise,
        hand::Hand::delete,
    ] {
        rig.hand(act);
    }
    assert_eq!(rig.asked, [""; 0]);
    let write = rig.waits.remove(0);
    rig.go();
    rig.answer(write.0, &write.1);
    assert!(!rig.page.hand.is_deleting() && rig.is(&nothing()));
    assert!(rig.page.hand.sample().is_none() && rig.page.hand.sentences().is_none());
    assert!(!rig.page.hand.can_undo());
    assert_eq!(rig.draft(), "");
}

#[test]
fn a_state_from_before_the_delete_does_not_come_back() {
    let mut rig = Rig::open(state());
    rig.slow = vec!["read"];
    rig.hand(hand::Hand::open);
    rig.after = Ok(nothing());
    rig.delete();
    rig.go();
    assert!(rig.is(&nothing()));
}

#[test]
fn a_delete_that_fails_says_why() {
    let mut rig = Rig::open(state());
    rig.after = no("The disk is full.");
    rig.delete();
    assert_eq!(rig.problems(), [(HandPlace::Delete, "The disk is full.")]);
    assert!(!rig.page.hand.is_deleting() && !rig.page.hand.asks());
}

#[test]
fn the_question_goes_with_the_page_and_the_account() {
    let mut rig = Rig::open(state());
    rig.page.hand.ask_delete();
    assert!(rig.page.hand.asks());
    rig.page.hand.keep();
    assert!(!rig.page.hand.asks());
    rig.hand(hand::Hand::delete);
    assert_eq!(rig.count("delete"), 0, "nobody asked");
    rig.page.hand.ask_delete();
    rig.run(|page| page.open(SettingsPage::Handwriting));
    assert!(!rig.page.hand.asks());
    rig.page.hand.ask_delete();
    rig.other_account();
    assert!(!rig.page.hand.asks());
    // Nothing is stored: there is nothing to ask about.
    let mut rig = Rig::open(nothing());
    rig.page.hand.ask_delete();
    assert!(!rig.page.hand.asks());
}

#[test]
fn another_account_never_sees_the_lines_of_the_one_before() {
    let mut rig = Rig::open(with_model());
    rig.start(HandJob::Learn);
    rig.slow = vec!["practise", "write", "save"];
    rig.hand(hand::Hand::practise);
    rig.write("Hello");
    rig.right("x");
    rig.status = no("Log in first.");
    rig.other_account();
    assert_eq!(rig.count("read"), 1, "the new one is read at once");
    rig.go();
    // A step of the one before ends late: only the state is read again.
    rig.done(HandJob::Learn, with_model(), Some(learned()));
    assert_eq!(rig.count("read"), 2);
    rig.failed(HandJob::Learn, false, "No.");
    let hand = &rig.page.hand;
    assert!(hand.info().is_none() && hand.sample().is_none() && hand.sentences().is_none());
    assert!(!hand.is_finding() && !hand.is_writing() && !hand.is_saving());
    assert!(rig.problems().is_empty() && rig.draft().is_empty());
}

/// The numbers of the reads begin again with each account, so the number alone does not say whose it is.
#[test]
fn a_read_of_the_account_before_is_not_the_one_of_this_account() {
    let mut rig = Rig::before(Ok(with_model()));
    rig.slow = vec!["read"];
    rig.run(|page| page.open(SettingsPage::Handwriting));
    rig.other_account();
    let (place, ask) = rig.waits.remove(0);
    rig.answer(place, &ask);
    assert!(rig.page.hand.info().is_none());
    let (place, ask) = rig.waits.remove(0);
    rig.answer(place, &ask);
    assert!(rig.page.hand.info().is_some());
}

#[test]
fn another_data_folder_is_another_place() {
    let mut rig = Rig::open(state());
    rig.run(|page| page.know(local()));
    assert_eq!(rig.count("read"), 0, "it is the same one");
    rig.run(|page| {
        page.know(AppConfig {
            data_dir: "/Volumes/other".into(),
            ..local()
        })
    });
    assert_eq!(rig.count("read"), 1);
    // On another page it is read when somebody goes there.
    rig.run(|page| {
        page.open(SettingsPage::General)
            .into_iter()
            .take(0)
            .collect()
    });
    rig.asked.clear();
    rig.other_account();
    assert!(rig.asked.is_empty() && rig.page.hand.info().is_none());
}

// The memory.

/// The points that the page keeps.
fn points(rig: &Rig) -> usize {
    rig.page.hand.points()
}

#[test]
fn the_ink_goes_with_the_page_and_the_window() {
    let leaves: [fn(&mut Settings); 2] = [
        |page| drop(page.open(SettingsPage::General)),
        Settings::closed,
    ];
    for leave in leaves {
        let mut rig = Rig::open(with_model());
        rig.right("x");
        rig.write("Hello");
        rig.page.hand.draft = "typed".to_owned();
        assert_eq!(
            points(&rig),
            7,
            "three lines, one of them answered, and a dot"
        );
        leave(&mut rig.page);
        assert_eq!(points(&rig), 0);
        assert_eq!(rig.ids(), ["line-2", "line-3"], "only the ink is gone");
        // It comes back as it was.
        rig.status = Ok(HandInfo {
            look: answered().look,
            ..with_model()
        });
        rig.asked.clear();
        rig.run(|page| page.open(SettingsPage::Handwriting));
        assert_eq!(rig.asked, ["read", "write Hello 2"]);
        assert_eq!(rig.draft(), "typed");
        // An answer that is taken back after that has its ink again.
        rig.status = Ok(with_model());
        rig.asked.clear();
        rig.hand(hand::Hand::undo);
        assert_eq!(rig.asked, ["save line-1 None false", "read"]);
        assert_eq!(points(&rig), 7);
    }
}

/// What comes after the page is gone is not kept, and an own text neither.
#[test]
fn a_text_that_is_written_too_late_keeps_no_ink() {
    let mut rig = Rig::open(with_model());
    rig.slow = vec!["write"];
    rig.write("Hello");
    rig.page.hand.own_text = "typed".to_owned();
    rig.page.closed();
    rig.go();
    assert_eq!(points(&rig), 0);
    assert!(rig.page.hand.own_text.is_empty());
}

#[test]
fn a_step_that_ends_without_the_page_keeps_no_ink() {
    let mut rig = Rig::open(with_model());
    rig.start(HandJob::Learn);
    rig.write("Hello");
    rig.slow = vec!["write", "save"];
    rig.write("Bye");
    rig.right("x");
    rig.page.closed();
    rig.go();
    rig.asked.clear();
    rig.done(HandJob::Learn, with_model(), Some(learned()));
    assert_eq!(rig.asked, [""; 0], "nobody sees it");
    assert_eq!(points(&rig), 0);
    rig.run(|page| page.open(SettingsPage::Handwriting));
    assert!(rig.page.hand_view().readable.is_some());
    assert_eq!(rig.asked[0], "read");
    assert_eq!(
        rig.asked[1], "write Bye 4",
        "the last text, with the new model"
    );
    // The error of a step that failed meanwhile is still there.
    rig.start(HandJob::Look);
    rig.page.closed();
    rig.failed(HandJob::Look, false, "No.");
    rig.run(|page| page.open(SettingsPage::Handwriting));
    assert_eq!(rig.problems(), [(HandPlace::Look, "No.")]);
}

// The ink that is there: of the line that shows and of the next ones.

fn many(lines: u64) -> HandInfo {
    looked(HandLook {
        ask: (1..=lines).map(line).collect(),
        ..look()
    })
}

/// Whether the line that shows has its ink.
fn is_seen(rig: &Rig) -> bool {
    let line = rig.page.hand.line().expect("a line");
    !line.strokes.is_empty()
}

fn inked(rig: &Rig) -> usize {
    let lines = rig.page.hand.lines().iter();
    lines.filter(|line| !line.strokes.is_empty()).count()
}

#[test]
fn the_ink_of_the_next_lines_is_read_before_they_show() {
    let mut rig = Rig::open(many(100));
    assert_eq!(inked(&rig), 21);
    for _ in 0..10 {
        rig.hand(hand::Hand::skip);
    }
    assert_eq!(rig.count("read"), 0);
    rig.slow = vec!["read"];
    rig.hand(hand::Hand::skip);
    assert_eq!(rig.count("read"), 1);
    // Nobody waits for it: there are ten more.
    for _ in 0..9 {
        rig.hand(hand::Hand::skip);
        assert!(is_seen(&rig));
    }
    assert_eq!(rig.count("read"), 1);
    rig.page.hand.draft = "typed".to_owned();
    rig.go();
    assert_eq!((rig.page.hand.at(), rig.draft()), (20, "typed"));
    assert!(is_seen(&rig));
    // It began at the line of its start, and that is still enough.
    assert_eq!((rig.count("read"), inked(&rig)), (1, 12));
    rig.hand(hand::Hand::skip);
    rig.hand(hand::Hand::skip);
    assert_eq!((rig.count("read"), inked(&rig)), (2, 21));
}

#[test]
fn every_line_is_seen_twice_around_and_only_a_few_have_ink() {
    let mut rig = Rig::open(many(100));
    for n in 1..=200 {
        rig.hand(hand::Hand::skip);
        assert_eq!(rig.page.hand.at(), n % 100);
        assert!(is_seen(&rig), "{n}");
        assert!(inked(&rig) <= 21, "{n}");
    }
    assert_eq!(rig.count("read"), 200 / 11);
}

#[test]
fn the_ink_comes_in_time_for_answers_too() {
    let mut rig = Rig::open(many(100));
    for n in 1..100 {
        // With the answer the core does not ask for the line any more.
        let Ok(HandInfo {
            look: Some(look), ..
        }) = &mut rig.status
        else {
            panic!()
        };
        look.ask.remove(0);
        look.good += 1;
        rig.right("x");
        assert!(is_seen(&rig), "{n}");
    }
    assert_eq!(rig.good(), (564 + 99, 240));
    assert!(rig.count("read") < 20);
}

/// Each answer makes the read that runs too old. Somebody who is fast would never get the next ink.
#[test]
fn a_read_that_is_too_old_still_gives_its_ink() {
    let mut rig = Rig::open(many(100));
    rig.slow = vec!["read"];
    for _ in 0..11 {
        rig.hand(hand::Hand::skip);
    }
    rig.right("x");
    assert_eq!(rig.count("read"), 2);
    let good = rig.good();
    let (place, old) = rig.waits.remove(0);
    rig.answer(place, &old);
    assert_eq!(
        (rig.good(), rig.ids().len()),
        (good, 99),
        "only its ink counts"
    );
    for _ in 0..19 {
        rig.hand(hand::Hand::skip);
        assert!(is_seen(&rig));
    }
}

#[test]
fn a_line_without_its_ink_has_no_answer_yet() {
    let mut rig = Rig::open(many(100));
    rig.slow = vec!["read"];
    for _ in 0..21 {
        assert!(rig.page.hand.can_leave_out() && rig.page.hand.can_say_right());
        rig.hand(hand::Hand::skip);
    }
    assert!(!is_seen(&rig));
    assert!(!rig.page.hand.can_leave_out() && !rig.page.hand.can_say_right());
    rig.hand(hand::Hand::leave_out);
    rig.right("x");
    assert_eq!(rig.count("save"), 0);
    assert!(rig.page.hand.can_skip());
    rig.go();
    assert!(is_seen(&rig));
    assert!(rig.page.hand.can_leave_out() && rig.page.hand.can_say_right());
}

/// The state at the end of a step has the ink of the first lines only.
#[test]
fn a_state_after_a_step_keeps_the_ink_that_shows() {
    let mut rig = Rig::open(many(100));
    for _ in 0..50 {
        rig.hand(hand::Hand::skip);
    }
    rig.start(HandJob::Pull);
    let mut info = many(100);
    if let Some(look) = &mut info.look {
        look.keep_ink(0);
    }
    rig.slow = vec!["read"];
    rig.done(HandJob::Pull, info, None);
    assert_eq!(rig.page.hand.at(), 50);
    assert!(is_seen(&rig));
    rig.hand(hand::Hand::skip);
    assert!(is_seen(&rig));
}

/// The ink of the read is for the line of its start. Somebody who went on needs more.
#[test]
fn who_goes_on_during_a_read_gets_the_ink_for_the_new_place() {
    let mut rig = Rig::open(many(100));
    rig.slow = vec!["read"];
    for _ in 0..30 {
        rig.hand(hand::Hand::skip);
    }
    assert_eq!((rig.count("read"), is_seen(&rig)), (1, false));
    rig.go();
    assert_eq!((rig.count("read"), inked(&rig)), (2, 21));
    assert!(is_seen(&rig));
}

/// The state of the step makes the read that runs too old, and that one can fail.
#[test]
fn the_end_of_a_step_reads_the_ink_that_is_missing() {
    let mut rig = Rig::open(many(100));
    rig.start(HandJob::Pull);
    rig.slow = vec!["read"];
    for _ in 0..30 {
        rig.hand(hand::Hand::skip);
    }
    rig.waits.clear();
    let mut info = many(100);
    if let Some(look) = &mut info.look {
        look.keep_ink(0);
    }
    rig.done(HandJob::Pull, info, None);
    assert_eq!(rig.count("read"), 2);
    rig.go();
    assert!(is_seen(&rig));
}

#[test]
fn a_line_loads_as_long_as_its_ink_is_read() {
    let mut rig = Rig::open(many(100));
    rig.slow = vec!["read", "start"];
    for _ in 0..21 {
        assert!(!rig.page.hand.is_loading());
        rig.hand(hand::Hand::skip);
    }
    assert!(rig.page.hand.is_loading());
    // The step begins, and the read is made again after that.
    rig.start(HandJob::Pull);
    assert!(rig.page.hand.is_loading());
    rig.go();
    assert!(!rig.page.hand.is_loading());
    // Nothing comes after an error, only its "Retry".
    rig.slow = vec!["read"];
    for _ in 0..21 {
        rig.hand(hand::Hand::skip);
    }
    assert!(rig.page.hand.is_loading());
    rig.status = no("The state could not be read.");
    rig.go();
    assert!(!is_seen(&rig) && !rig.page.hand.is_loading());
}

/// The program gives no such line. If it does, the page does not ask for it without an end.
#[test]
fn lines_without_ink_are_not_read_again_and_again() {
    let empty = |n| HandLine {
        strokes: Vec::new(),
        ..line(n)
    };
    let mut rig = Rig::open(looked(HandLook {
        ask: (1..=30).map(empty).collect(),
        ..look()
    }));
    assert_eq!(rig.count("read"), 0);
    rig.hand(hand::Hand::skip);
    assert!(rig.count("read") <= 2);
}

#[test]
fn the_answers_that_can_be_taken_back_keep_their_ink_up_to_a_limit() {
    let long = |n| HandLine {
        strokes: vec![Stroke(vec![[n as f32, 0.0]; 2_400])],
        ..line(n)
    };
    let state = looked(HandLook {
        ask: (1..=100).map(long).collect(),
        ..look()
    });
    let mut rig = Rig::open(state.clone());
    for _ in 0..99 {
        let Ok(HandInfo {
            look: Some(look), ..
        }) = &mut rig.status
        else {
            panic!()
        };
        look.ask.remove(0);
        rig.right("x");
    }
    // With the lines that show it is less than 1.3 MB.
    assert!(points(&rig) <= 100_000 + 21 * 2_400, "{}", points(&rig));
    rig.asked.clear();
    rig.slow = vec!["read"];
    for _ in 0..41 {
        rig.hand(hand::Hand::undo);
        assert!(is_seen(&rig));
    }
    assert_eq!(rig.count("read"), 0, "their ink is still there");
    rig.hand(hand::Hand::undo);
    assert!(!is_seen(&rig));
    rig.status = Ok(state);
    rig.go();
    assert!(is_seen(&rig), "the core has it again");
}

// What VoiceOver says, and what nobody hears.

/// The place of the next line is news, also when a model is in use.
#[test]
fn voiceover_hears_the_place_after_each_answer() {
    for info in [state(), with_model()] {
        let mut rig = Rig::open(info);
        let said = |rig: &Rig| rig.page.hand_said();
        rig.hand(hand::Hand::skip);
        assert_eq!(said(&rig), "2 of 3");
        rig.hand(hand::Hand::skip);
        assert_eq!(said(&rig), "3 of 3");
        rig.right("x");
        assert_eq!(said(&rig), "1 of 2");
        rig.hand(hand::Hand::leave_out);
        assert_eq!(said(&rig), "1 of 1");
        rig.hand(hand::Hand::undo);
        assert_eq!(said(&rig), "1 of 2");
        rig.right("x");
        rig.right("x");
        assert_eq!(said(&rig), hand::ALL_SEEN);
        rig.hand(hand::Hand::undo);
        assert_eq!(said(&rig), "1 of 1");
        // Else the page would begin with it.
        rig.page.open(SettingsPage::General);
        rig.run(|page| page.open(SettingsPage::Handwriting));
        assert!(!said(&rig).contains(" of 1"));
    }
}

/// An error of another place was heard before the answer.
#[test]
fn the_newest_word_is_said() {
    let mut rig = Rig::open(with_model());
    let said = |rig: &Rig| rig.page.hand_said();
    rig.exported = no("No file.");
    rig.hand(hand::Hand::export);
    rig.right("x");
    assert_eq!(said(&rig), "1 of 2");
    rig.status = Ok(HandInfo {
        look: answered().look,
        ..with_model()
    });
    rig.saved = no("The disk is full.");
    rig.right("x");
    assert_eq!(said(&rig), "The disk is full.");
    rig.saved = Ok(());
    rig.right("x");
    assert_eq!(said(&rig), "1 of 1");
    rig.exported = Ok(None);
    rig.hand(hand::Hand::export);
    rig.right("x");
    rig.status = no("The state could not be read.");
    rig.hand(hand::Hand::open);
    let old = "The state could not be read. This page shows what was read before.";
    assert_eq!(said(&rig), old);
}

/// A stop does nothing while the models are swapped or the dialog of the export is open.
#[test]
fn stop_waits_for_the_swap_and_the_export() {
    for (name, act) in [
        ("swap", hand::Hand::swap as fn(&mut hand::Hand) -> Vec<Ask>),
        ("export", hand::Hand::export),
    ] {
        let mut rig = Rig::open(with_both());
        rig.start(HandJob::Look);
        assert!(rig.page.hand.can_stop());
        rig.after = Ok(HandInfo {
            running: runs(HandJob::Look, 0.0),
            ..with_both()
        });
        rig.slow = vec![name];
        rig.hand(act);
        assert!(!rig.page.hand.can_stop());
        rig.hand(hand::Hand::stop);
        assert_eq!(rig.count("stop"), 0);
        rig.go();
        assert!(rig.page.hand.can_stop());
    }
}

#[test]
fn voiceover_hears_the_most_important() {
    let mut rig = Rig::open(state());
    let said = |rig: &Rig| rig.page.hand_said();
    let counts = "564\u{a0}good lines, 3 to look at, 240 left out";
    assert_eq!(said(&rig), counts);
    rig.right("x");
    assert_eq!(said(&rig), "1 of 2");
    rig.start(HandJob::Learn);
    rig.done(HandJob::Learn, with_model(), Some(learned()));
    assert_eq!(said(&rig), "46 of 80 test words can be read");
    rig.start(HandJob::Learn);
    rig.hand(hand::Hand::stop);
    assert_eq!(said(&rig), "The learning was stopped.");
    rig.saved = no("The disk is full.");
    rig.right("x");
    assert_eq!(said(&rig), "The disk is full.");
    rig.exported = no("No file.");
    rig.hand(hand::Hand::export);
    assert_eq!(said(&rig), "No file.", "the newest one");
    rig.slow = vec!["delete"];
    rig.delete();
    assert_eq!(said(&rig), "Deleting...");
    let rig = Rig::open(HandInfo {
        problem: Some("The file is damaged.".to_owned()),
        ..with_model()
    });
    assert_eq!(said(&rig), "The file is damaged.");
}

#[test]
fn what_gets_lost_leaves_the_handwriting_free() {
    let acts: [fn(&mut hand::Hand) -> Vec<Ask>; 8] = [
        |hand| hand.start(HandJob::Look),
        hand::Hand::leave_out,
        hand::Hand::practise,
        |hand| hand.write("x"),
        hand::Hand::swap,
        hand::Hand::export,
        |hand| {
            hand.ask_delete();
            hand.delete()
        },
        |hand| {
            let _ = hand.start(HandJob::Look);
            hand.stop()
        },
    ];
    for (n, act) in acts.into_iter().enumerate() {
        let mut rig = Rig::open(with_both());
        let asks = act(&mut rig.page.hand);
        assert_eq!(asks.len(), 1, "{n}");
        let lost = asks[0].lost();
        rig.run(|page| page.answer(lost, NOW));
        assert_eq!(rig.problems().len(), 1, "{n}");
        let hand = &rig.page.hand;
        assert!(hand.busy_with().is_none() && !hand.is_saving() && !hand.is_deleting());
        assert!(!hand.is_writing() && !hand.is_finding());
        assert_eq!(rig.running(), None, "{n}");
    }
    let mut rig = Rig::before(no("x"));
    rig.slow = vec!["read"];
    let asks = rig.page.open(SettingsPage::Handwriting);
    rig.run(|page| page.answer(asks[0].lost(), NOW));
    assert!(rig.page.hand_view().notice.unwrap().retries);
}

#[test]
fn nothing_of_the_handwriting_is_in_debug() {
    let mut rig = Rig::open(with_model());
    let mut asks = rig.page.hand.write("purple walrus");
    asks.extend(rig.page.hand.right());
    let text = format!("{:?} {asks:?}", rig.page);
    for word in ["purple", "made up", "Garden", "line-1"] {
        assert!(!text.contains(word), "{word}");
    }
}
