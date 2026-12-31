//! The page Handwriting. All handwriting in it is made up, and no test says a text of it when it fails.

#[path = "../common/handwriting.rs"]
mod made_up;

use egui::{Color32, Event, Modifiers, PointerButton, Rect};
use notedown_app_core::hand::{
    HandInfo, HandJob, HandLine, HandLook, Learned, RunningJob, Stroke, Written,
};
use notedown_app_model::settings::hand::{HandAnswer, HandAsk, HandNews};

use super::*;

const TEXTS: [&str; 3] = [
    "Water the tomatoes before noon",
    "Buy new seeds",
    "The path needs a new border",
];

fn line(text: &str, page: u64) -> HandLine {
    HandLine {
        id: format!("line {page}"),
        text: text.to_owned(),
        note: "NOTE/Note/Garden plan.note".to_owned(),
        page,
        strokes: made_up::written(text, 30.0),
    }
}

fn look() -> HandLook {
    HandLook {
        good: 64,
        ask: TEXTS
            .iter()
            .zip(1..)
            .map(|(text, n)| line(text, n))
            .collect(),
        left_out: 3,
        waiting: 0,
        unreadable: 0,
        landscape: 0,
        rare: "JQ".to_owned(),
    }
}

/// All steps were done.
fn learned() -> HandInfo {
    HandInfo {
        model: true,
        before: true,
        ..enough()
    }
}

/// With the lines that a learning needs, and nothing learned yet.
fn enough() -> HandInfo {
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

fn few() -> HandInfo {
    let look = HandLook {
        good: 23,
        waiting: 2,
        ..look()
    };
    HandInfo {
        look: Some(look),
        ..enough()
    }
}

/// Before the first look.
fn no_lines() -> HandInfo {
    HandInfo {
        look: None,
        stored: false,
        ..enough()
    }
}

fn no_base() -> HandInfo {
    HandInfo {
        base: false,
        ..no_lines()
    }
}

fn running(job: HandJob, value: f64, info: HandInfo) -> HandInfo {
    HandInfo {
        running: Some(RunningJob { job, value }),
        ..info
    }
}

fn written(text: &str) -> Written {
    Written {
        strokes: made_up::written(text, 1.0),
        hard_to_read: false,
    }
}

fn sentences() -> Vec<String> {
    let all = [
        "Jan quickly packed the quilt.",
        "The quiet judge joined us at the quay.",
        "Quinces and jam are on the list for June.",
    ];
    all.map(str::to_owned).into()
}

/// What the core answers when all is there.
pub fn well(ask: &HandAsk) -> HandAnswer {
    match ask {
        HandAsk::Read { number, .. } => HandAnswer::Read(*number, Ok(learned())),
        HandAsk::Write { number, text, .. } => HandAnswer::Written(*number, Ok(written(text))),
        HandAsk::Practise(number, _) => HandAnswer::Practice(*number, Ok(sentences())),
        HandAsk::Save { .. } => HandAnswer::Saved(Ok(())),
        HandAsk::Start(job) => HandAnswer::Started(*job, Ok(())),
        HandAsk::Stop => HandAnswer::Stopped(Ok(learned())),
        HandAsk::Swap => HandAnswer::Swapped(Ok(learned())),
        HandAsk::Export => HandAnswer::Exported(Ok(None)),
        HandAsk::Delete => HandAnswer::Deleted(Ok(no_lines())),
    }
}

/// Answers all that is asked, and what is asked for then. The state is `info`.
fn answer_all(settings: &mut Settings, asks: Vec<Ask>, info: &HandInfo) {
    let mut asks = asks;
    while let Some(ask) = asks.pop() {
        let Ask::Hand(place, ask) = &ask else {
            panic!("the page asks for something else")
        };
        let answer = match ask {
            HandAsk::Read { number, .. } => HandAnswer::Read(*number, Ok(info.clone())),
            ask => well(ask),
        };
        asks.extend(settings.answer(Answer::Hand(*place, answer), NOW));
    }
}

fn page(info: &HandInfo) -> Settings {
    let mut settings = Settings::new(config(), PROGRAM.to_owned());
    let asks = settings.open(SettingsPage::Handwriting);
    answer_all(&mut settings, asks, info);
    settings
}

/// The page after its first read failed.
fn unread(config: &AppConfig, why: &str) -> Settings {
    let mut settings = Settings::new(config.clone(), PROGRAM.to_owned());
    let asks = settings.open(SettingsPage::Handwriting);
    let [Ask::Hand(place, HandAsk::Read { number, .. })] = asks[..] else {
        panic!()
    };
    let answer = HandAnswer::Read(number, Err(why.to_owned()));
    settings.answer(Answer::Hand(place, answer), NOW);
    settings
}

struct Rig(Shown);

impl Rig {
    fn new(info: &HandInfo) -> Self {
        Self::sized(whole(1500.0), info)
    }

    fn sized(size: Vec2, info: &HandInfo) -> Self {
        let settings = page(info);
        Self(Shown::new(
            Theme::Light,
            size,
            settings,
            Some(&super::well()),
            &config(),
        ))
    }

    /// The steps that the page asked for since the last time.
    fn asked(&self) -> Vec<(u64, HandAsk)> {
        let all: Vec<_> = self.0.asked.borrow_mut().drain(..).collect();
        let steps = all.into_iter().map(|action| match action {
            Action::Ask(Ask::Hand(place, ask)) => (place, ask),
            _ => panic!("the page asks for something else"),
        });
        steps.collect()
    }

    fn names(&self) -> Vec<String> {
        self.0.asked()
    }

    fn answer(&mut self, answer: HandAnswer) {
        self.0.answer(Answer::Hand(0, answer));
    }

    /// Answers what was asked for, with `info` as the state.
    fn settle(&mut self, info: &HandInfo) {
        let asks = self.asked();
        let asks = asks.into_iter().map(|(place, ask)| Ask::Hand(place, ask));
        answer_all(&mut self.0.settings.borrow_mut(), asks.collect(), info);
        self.0.window.run();
    }

    fn hear(&mut self, news: HandNews) {
        let asks = self.0.settings.borrow_mut().hand.hear(news);
        let asks = asks.into_iter().map(Action::Ask);
        self.0.asked.borrow_mut().extend(asks);
        self.0.window.run();
    }

    fn press(&mut self, key: Key) {
        press(&mut self.0.window, key);
    }

    fn has_focus(&self, name: &str) {
        assert_eq!(self.0.focused().as_deref(), Some(name));
    }

    /// Whether a text of the handwriting shows. It is not in what a failed test says.
    fn shows(&self, text: &str) -> bool {
        heard(&self.0).contains(text)
    }

    fn draft(&self) -> String {
        self.0.settings.borrow().hand.draft.clone()
    }
}

const FIELD: &str = "Text of the line";
const OWN: &str = "Text to write in your handwriting";

/// Draws the page in this height for each state.
fn draws(results: &mut SnapshotResults, all: &[(&str, f32, &dyn Fn() -> Settings)]) {
    for (name, height, make) in all {
        pictures(results, name, whole(*height), &config(), None, make);
    }
}

#[test]
fn pictures_of_the_first_steps() {
    let mut results = SnapshotResults::new();
    both_sizes(&mut results, "hand", &config(), None, || page(&few()));
    draws(
        &mut results,
        &[
            ("hand-reading", 500.0, &|| {
                let mut settings = Settings::new(super::config(), PROGRAM.to_owned());
                settings.open(SettingsPage::Handwriting);
                settings
            }),
            ("hand-base", 500.0, &|| page(&no_base())),
            ("hand-base-loads", 500.0, &|| {
                page(&running(HandJob::Pull, 0.42, no_base()))
            }),
            ("hand-look", 500.0, &|| page(&no_lines())),
            ("hand-looks", 500.0, &|| {
                page(&running(HandJob::Look, 0.3, no_lines()))
            }),
            ("hand-problem", 500.0, &|| {
                unread(&super::config(), "notedown did not answer in time.")
            }),
        ],
    );

    let out = nobody(super::config());
    let size = whole(500.0);
    pictures(&mut results, "hand-account", size, &out, None, || {
        unread(&out, "Log in first.")
    });
}

#[test]
fn pictures_of_the_lines() {
    let mut results = SnapshotResults::new();
    draws(
        &mut results,
        &[
            ("hand-lines", 1000.0, &|| page(&few())),
            ("hand-enough", 900.0, &|| page(&enough())),
            ("hand-loads", 500.0, &|| loads().1),
            ("hand-practice", 1120.0, &|| {
                let mut settings = page(&few());
                let asks = settings.hand.practise();
                answer_all(&mut settings, asks, &few());
                settings
            }),
            ("hand-learning", 900.0, &|| {
                page(&running(HandJob::Learn, 0.61, enough()))
            }),
            ("hand-all-seen", 900.0, &|| {
                let mut info = few();
                info.look.as_mut().unwrap().ask.truncate(1);
                let mut settings = page(&info);
                let asks = settings.hand.right();
                answer_all(&mut settings, asks, &info);
                settings
            }),
        ],
    );
}

#[test]
fn pictures_of_the_result() {
    let mut results = SnapshotResults::new();
    draws(
        &mut results,
        &[
            ("hand-stopped", 1400.0, &|| {
                let running = running(HandJob::Learn, 0.61, learned());
                let mut settings = page(&running);
                let asks = settings.hand.stop();
                answer_all(&mut settings, asks, &learned());
                settings
            }),
            ("hand-learned", 1400.0, &|| {
                let mut settings = page(&running(HandJob::Learn, 0.99, enough()));
                let done = HandNews::Done {
                    job: HandJob::Learn,
                    info: learned(),
                    learned: Some(Learned {
                        used: 64,
                        readable: 71,
                        words: 80,
                    }),
                };
                let asks = settings.hand.hear(done);
                answer_all(&mut settings, asks, &learned());
                let asks = settings
                    .hand
                    .write("The path needs a new border before the garden show opens");
                answer_all(&mut settings, asks, &learned());
                settings
            }),
            ("hand-errors", 1400.0, &|| {
                let mut settings = page(&learned());
                for (asks, why) in [
                    (
                        settings.hand.right(),
                        "An answer is still being saved. Try again.",
                    ),
                    (
                        settings.hand.start(HandJob::Look),
                        "Another handwriting step is running.",
                    ),
                    (
                        settings.hand.export(),
                        "The model was not saved: the disk is full.",
                    ),
                ] {
                    let Some(Ask::Hand(place, ask)) = asks.first() else {
                        panic!()
                    };
                    let why = why.to_owned();
                    let answer = match ask {
                        HandAsk::Save { .. } => HandAnswer::Saved(Err(why)),
                        HandAsk::Start(job) => HandAnswer::Started(*job, Err(why)),
                        _ => HandAnswer::Exported(Err(why)),
                    };
                    let asks = settings.answer(Answer::Hand(*place, answer), NOW);
                    answer_all(&mut settings, asks, &learned());
                }
                settings
            }),
            ("hand-delete", 1420.0, &|| {
                let mut settings = page(&learned());
                settings.hand.ask_delete();
                settings
            }),
        ],
    );
}

/// The line, its text and the answers at once, in the smallest window and in the normal one.
#[test]
fn a_line_is_seen_with_its_text_and_its_answers() {
    let mut results = SnapshotResults::new();
    for (size, name) in [(SETTINGS_MIN, "small"), (SETTINGS_SIZE, "normal")] {
        for key in [Key::Tab, Key::Enter] {
            let mut rig = Rig::sized(size, &few());
            rig.0.tab_to(FIELD);
            if key == Key::Enter {
                rig.press(key);
                rig.settle(&few());
                rig.has_focus(FIELD);
            }
            rig.0.window.run();
            let ink = ink(&rig, 0);
            let field = rig.0.window.get_by_role_and_label(Role::TextInput, FIELD);
            let mut places = vec![ink, field.rect()];
            for button in ["Undo", "Skip", "Leave Out", "Right"] {
                let button = rig.0.window.get_by_role_and_label(Role::Button, button);
                places.push(button.rect());
            }
            for place in places {
                let is_seen = place.top() >= 0.0 && place.bottom() <= size.y;
                assert!(is_seen, "{name}, {key:?}: {place:?}");
            }
            if key == Key::Tab {
                rig.0.window.snapshot(format!("settings-hand-line-{name}"));
                results.extend_harness(&mut rig.0.window);
            }
        }
    }
}

/// Where the ink stands that is number `n` on the page.
fn ink(rig: &Rig, n: usize) -> Rect {
    let mut all = rig.0.window.query_all_by_role(Role::Image);
    all.nth(n).expect("ink").rect()
}

#[test]
fn return_says_right_and_the_next_line_shows() {
    let mut rig = Rig::new(&few());
    assert!(
        rig.0
            .place("NOTE/Note/Garden plan.note, page 1")
            .is_positive()
    );
    assert!(rig.shows("1 of 3"));
    let name = format!("Your handwriting. The text that was read: {}", TEXTS[0]);
    let node = rig.0.window.query_by_role_and_label(Role::Image, &name);
    assert!(node.is_some(), "VoiceOver knows the ink");
    rig.0.tab_to(FIELD);
    rig.press(Key::Enter);
    let asked = rig.asked();
    let [
        (
            place,
            HandAsk::Save {
                id,
                text,
                leave_out,
            },
        ),
    ] = &asked[..]
    else {
        panic!()
    };
    assert_eq!((id.as_str(), *leave_out), ("line 1", false));
    assert!(text.as_deref() == Some(TEXTS[0]));
    // While it is saved, the text stays as it is and nothing else is saved.
    rig.press(Key::Enter);
    rig.0
        .window
        .get_by_role_and_label(Role::TextInput, FIELD)
        .type_text("x");
    rig.0.window.run();
    assert!(rig.draft() == TEXTS[0]);
    for button in ["Skip", "Leave Out", "Right"] {
        rig.0.click(button);
    }
    assert_eq!(rig.names(), [""; 0]);
    let place = *place;
    rig.0.answer(Answer::Hand(place, HandAnswer::Saved(Ok(()))));
    assert!(rig.draft() == TEXTS[1]);
    assert!(rig.shows("1 of 2") && rig.shows("2 to look at"));
}

#[test]
fn a_corrected_text_is_what_is_saved() {
    let mut rig = Rig::new(&few());
    let field = rig.0.window.get_by_role_and_label(Role::TextInput, FIELD);
    field.focus();
    rig.0.window.run();
    cmd(&mut rig.0.window, Key::A);
    let field = rig.0.window.get_by_role_and_label(Role::TextInput, FIELD);
    field.type_text("Made up");
    rig.0.window.run();
    rig.0.click("Right");
    let asked = rig.asked();
    let [(_, HandAsk::Save { text, .. })] = &asked[..] else {
        panic!()
    };
    assert!(text.as_deref() == Some("Made up"));
}

/// Without a text there is nothing that is right.
#[test]
fn an_empty_text_is_not_right() {
    let mut rig = Rig::new(&few());
    rig.0.settings.borrow_mut().hand.draft = "  ".to_owned();
    rig.0.window.run();
    assert!(!rig.0.has("Right"));
    assert!(rig.0.has("Leave Out") && rig.0.has("Skip") && !rig.0.has("Undo"));
}

#[test]
fn after_the_last_line_the_focus_is_on_undo_and_then_on_the_field() {
    let mut info = few();
    info.look.as_mut().unwrap().ask.truncate(1);
    let mut rig = Rig::new(&info);
    assert!(!rig.0.has("Skip"), "there is no other line");
    rig.0.tab_to("Leave Out");
    rig.press(Key::Enter);
    rig.settle(&info);
    assert!(rig.shows("You looked at all lines."));
    rig.has_focus("Undo");
    rig.press(Key::Enter);
    let asked = rig.asked();
    let [
        (
            _,
            HandAsk::Save {
                id,
                text: None,
                leave_out: false,
            },
        ),
    ] = &asked[..]
    else {
        panic!()
    };
    assert_eq!(id, "line 1");
    rig.answer(HandAnswer::Saved(Ok(())));
    rig.has_focus(FIELD);
    assert!(rig.shows("1 of 1") && !rig.0.has("Undo"));
}

#[test]
fn skip_goes_round_and_saves_nothing() {
    let mut rig = Rig::new(&few());
    rig.0.tab_to("Skip");
    for n in [1, 2, 0] {
        rig.press(Key::Enter);
        assert!(rig.draft() == TEXTS[n]);
        rig.has_focus("Skip");
    }
    assert_eq!(rig.names(), [""; 0]);
}

/// A press counts so many seconds after the line has come. The mouse can stay down for as long as the
/// frames of a test take.
fn waits(rig: &Rig, seconds: f64) {
    rig.0.window.ctx.options_mut(|all| {
        all.input_options.max_double_click_delay = seconds;
        all.input_options.max_click_duration = f64::INFINITY;
    });
}

/// The mouse goes down or up in the middle of this button.
fn mouse(rig: &mut Rig, button: &str, pressed: bool) {
    let button = rig.0.window.get_by_role_and_label(Role::Button, button);
    let pos = button.rect().center();
    rig.0.window.event(Event::PointerMoved(pos));
    rig.0.window.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
    rig.0.window.run();
}

fn click(rig: &mut Rig, button: &str) {
    mouse(rig, button, true);
    mouse(rig, button, false);
}

/// The second click of a double click comes on a line that nobody has read.
#[test]
fn a_second_click_does_nothing_on_a_line_that_has_just_come() {
    let mut rig = Rig::new(&few());
    waits(&rig, 1000.0);
    // The line was there when the page opened.
    click(&mut rig, "Right");
    assert_eq!(rig.names(), ["SaveLine"]);
    rig.answer(HandAnswer::Saved(Ok(())));
    assert!(rig.shows("1 of 2"));
    for button in ["Right", "Leave Out", "Skip", "Undo"] {
        click(&mut rig, button);
        assert!(rig.names().is_empty() && rig.shows("1 of 2"), "{button}");
    }
    // It has been there for a while now.
    waits(&rig, 0.1);
    click(&mut rig, "Leave Out");
    assert_eq!(rig.names(), ["SaveLine"]);
}

/// Another line can come while the button of the mouse is down.
#[test]
fn an_answer_is_for_the_line_that_was_there_when_the_mouse_went_down() {
    for button in ["Right", "Leave Out", "Skip"] {
        let mut rig = Rig::new(&running(HandJob::Look, 0.9, few()));
        waits(&rig, 0.0);
        mouse(&mut rig, button, true);
        let mut info = few();
        info.look.as_mut().unwrap().ask.remove(0);
        rig.hear(HandNews::Done {
            job: HandJob::Look,
            info,
            learned: None,
        });
        assert!(rig.draft() == TEXTS[1]);
        mouse(&mut rig, button, false);
        assert!(
            rig.names().is_empty() && rig.draft() == TEXTS[1],
            "{button}"
        );
        click(&mut rig, button);
        let is_heard = !rig.names().is_empty() || rig.draft() == TEXTS[2];
        assert!(is_heard, "{button}");
    }
}

/// Down again without an up is what macOS sends for a held key.
#[test]
fn a_held_return_answers_once() {
    let mut rig = Rig::new(&few());
    waits(&rig, 0.0);
    let down = |rig: &mut Rig| {
        rig.0.window.key_down(Key::Enter);
        rig.0.window.run();
    };
    rig.0.tab_to("Skip");
    for _ in 0..3 {
        down(&mut rig);
        assert!(rig.draft() == TEXTS[1]);
    }
    rig.0.window.key_up(Key::Enter);
    rig.0.tab_to("Leave Out");
    down(&mut rig);
    assert_eq!(rig.names(), ["SaveLine"]);
    rig.answer(HandAnswer::Saved(Ok(())));
    down(&mut rig);
    assert_eq!(rig.names(), [""; 0]);
    rig.0.window.key_up(Key::Enter);
    down(&mut rig);
    assert_eq!(rig.names(), ["SaveLine"]);
}

#[test]
fn a_line_without_its_ink_cannot_be_answered() {
    let mut info = few();
    let look = info.look.as_mut().unwrap();
    look.ask[1].strokes.clear();
    let mut rig = Rig::new(&info);
    assert!(rig.0.has("Right") && rig.0.has("Leave Out"));
    rig.0.click("Skip");
    assert_eq!(rig.names(), ["ReadHand"]);
    assert!(!rig.0.has("Right") && !rig.0.has("Leave Out") && rig.0.has("Skip"));
}

/// The page on its second line, whose ink is still being read. The answer is in `asked`.
fn loads() -> (HandInfo, Settings, Vec<Ask>) {
    let mut info = few();
    info.look.as_mut().unwrap().ask[1].strokes.clear();
    let mut settings = page(&info);
    let asks = settings.hand.skip();
    (info, settings, asks)
}

#[test]
fn a_line_whose_ink_still_comes_says_so() {
    let (_, settings, asks) = loads();
    let mut rig = Rig(Shown::new(
        Theme::Light,
        SETTINGS_SIZE,
        settings,
        None,
        &config(),
    ));
    let text = "Loading the line...";
    let paper = rig.0.place(text);
    let field = rig.0.window.get_by_role_and_label(Role::TextInput, FIELD);
    assert!(paper.bottom() < field.rect().top());
    // VoiceOver hears it when it takes long, and then nothing moves any more.
    let hears = |rig: &Rig| read_out(&rig.0).iter().any(|said| said == text);
    assert!(!hears(&rig));
    let rest = next_frame(&rig.0);
    assert!(rest > std::time::Duration::ZERO && rest <= std::time::Duration::from_secs(1));
    rig.0.window.run_steps(5);
    assert!(hears(&rig));
    assert_eq!(next_frame(&rig.0), std::time::Duration::MAX);
    answer_all(&mut rig.0.settings.borrow_mut(), asks, &few());
    rig.0.window.run();
    assert!(!hears(&rig) && !rig.shows(text));
    assert!(rig.0.has("Right"));
}

/// Nobody knows a line before its ink is there.
#[test]
fn a_press_counts_a_while_after_the_ink_has_come() {
    let (_, settings, asks) = loads();
    let mut rig = Rig(Shown::new(
        Theme::Light,
        whole(1500.0),
        settings,
        None,
        &config(),
    ));
    waits(&rig, 1000.0);
    answer_all(&mut rig.0.settings.borrow_mut(), asks, &few());
    rig.0.window.run();
    click(&mut rig, "Leave Out");
    assert_eq!(rig.names(), [""; 0]);
    waits(&rig, 0.1);
    click(&mut rig, "Leave Out");
    assert_eq!(rig.names(), ["SaveLine"]);
}

/// They would hear nothing: one thing after the other.
#[test]
fn stop_is_off_while_the_models_are_swapped_or_exported() {
    for button in ["Use the One Before", "Export..."] {
        let mut rig = Rig::new(&running(HandJob::Look, 0.1, learned()));
        assert!(rig.0.has("Stop"));
        rig.0.click(button);
        assert_eq!(rig.names().len(), 1);
        assert!(!rig.0.has("Stop"), "{button}");
    }
}

/// The download has ended, and a learning runs. The button for lines comes first, but it is off.
#[test]
fn the_focus_goes_past_a_button_that_is_off() {
    let mut rig = Rig::new(&running(HandJob::Pull, 0.9, no_base()));
    rig.0.tab_to("Stop");
    rig.hear(HandNews::Done {
        job: HandJob::Pull,
        info: running(HandJob::Learn, 0.1, enough()),
        learned: None,
    });
    assert!(!rig.0.has("Look for Lines"));
    rig.has_focus("Stop");
}

/// All of the line is in view without scrolling, also while more good lines are needed.
#[test]
fn the_line_is_in_view_when_the_page_opens() {
    for size in [SETTINGS_SIZE, SETTINGS_MIN] {
        let rig = Rig::sized(size, &few());
        assert!(rig.shows("27\u{a0}more good lines") && rig.shows("2\u{a0}pages wait"));
        let window = &rig.0.window;
        let mut places = vec![ink(&rig, 0)];
        places.push(window.get_by_role_and_label(Role::TextInput, FIELD).rect());
        for button in ["Undo", "Skip", "Leave Out", "Right"] {
            places.push(window.get_by_role_and_label(Role::Button, button).rect());
        }
        for place in places {
            let is_seen = place.top() >= 0.0 && place.bottom() <= size.y - 8.0;
            assert!(is_seen, "{size:?}: {place:?}");
        }
    }
}

#[test]
fn a_step_starts_stops_and_the_focus_goes_with_it() {
    let mut rig = Rig::new(&no_lines());
    rig.0.tab_to("Look for Lines");
    rig.press(Key::Enter);
    assert_eq!(rig.names(), ["StartStep"]);
    rig.has_focus("Stop");
    rig.answer(HandAnswer::Started(HandJob::Look, Ok(())));
    let job = HandJob::Look;
    rig.hear(HandNews::Progress { job, value: 0.429 });
    let bar = rig
        .0
        .window
        .get_by_role_and_label(Role::ProgressIndicator, "Look for lines");
    assert_eq!(bar.accesskit_node().numeric_value(), Some(42.0));
    rig.press(Key::Enter);
    assert_eq!(rig.names(), ["StopStep"]);
    rig.press(Key::Enter);
    assert_eq!(rig.names(), [""; 0], "it stops already");
    rig.has_focus("Stop");
    rig.answer(HandAnswer::Stopped(Ok(no_lines())));
    rig.has_focus("Look for Lines");
}

/// Learning is the last step: its own button has the focus after a stop, not the first one that is on.
#[test]
fn a_learning_that_is_stopped_gives_the_focus_back_to_its_button() {
    let mut rig = Rig::new(&enough());
    rig.0.tab_to("Learn My Handwriting");
    rig.press(Key::Enter);
    rig.has_focus("Stop");
    rig.settle(&running(HandJob::Learn, 0.0, enough()));
    rig.press(Key::Enter);
    rig.0
        .answer(Answer::Hand(0, HandAnswer::Stopped(Ok(enough()))));
    rig.has_focus("Learn My Handwriting");
}

/// Types two texts after each other into this field, so that there is something to undo.
fn type_twice(rig: &mut Rig, name: &str) {
    type_into(&mut rig.0, name, "one");
    rig.0.window.run_steps(8);
    type_into(&mut rig.0, name, " two");
    rig.0.window.run_steps(8);
}

#[test]
fn an_undo_brings_back_no_text_of_the_line_before() {
    let mut rig = Rig::new(&few());
    type_twice(&mut rig, FIELD);
    let typed = rig.draft();
    cmd(&mut rig.0.window, Key::Z);
    assert!(rig.draft() != typed, "in the same line it works");
    rig.press(Key::Enter);
    rig.answer(HandAnswer::Saved(Ok(())));
    assert!(rig.draft() == TEXTS[1]);
    cmd(&mut rig.0.window, Key::Z);
    assert!(rig.draft() == TEXTS[1]);
}

#[test]
fn an_own_text_is_forgotten_with_the_page() {
    let mut rig = Rig::new(&learned());
    type_twice(&mut rig, OWN);
    rig.0.click("General");
    rig.0.click("Handwriting");
    let asks: Vec<_> = rig.0.asked.borrow_mut().drain(..).collect();
    for action in asks {
        if let Action::Ask(ask @ Ask::Hand(..)) = action {
            answer_all(&mut rig.0.settings.borrow_mut(), vec![ask], &learned());
        }
    }
    rig.0.window.run();
    rig.0.tab_to(OWN);
    cmd(&mut rig.0.window, Key::Z);
    assert!(rig.0.settings.borrow().hand.own_text.is_empty());
}

/// Neither a delete nor another account leaves what somebody typed, also not for an undo.
#[test]
fn an_own_text_is_forgotten_with_the_handwriting() {
    let delete = |settings: &mut Settings| {
        settings.hand.ask_delete();
        settings.hand.delete()
    };
    let other = |settings: &mut Settings| {
        settings.know(AppConfig {
            account: Some("ole".to_owned()),
            ..config()
        })
    };
    for (name, act) in [
        ("delete", &delete as &dyn Fn(&mut Settings) -> Vec<Ask>),
        ("account", &other),
    ] {
        let mut rig = Rig::new(&learned());
        type_twice(&mut rig, OWN);
        rig.names();
        let mut asks = act(&mut rig.0.settings.borrow_mut());
        asks.retain(|ask| matches!(ask, Ask::Hand(..)));
        answer_all(&mut rig.0.settings.borrow_mut(), asks, &learned());
        // The handwriting is learned again.
        let asks = rig.0.settings.borrow_mut().hand.open();
        answer_all(&mut rig.0.settings.borrow_mut(), asks, &learned());
        rig.0.window.run();
        rig.0.tab_to(OWN);
        assert!(rig.0.settings.borrow().hand.own_text.is_empty(), "{name}");
        cmd(&mut rig.0.window, Key::Z);
        assert!(rig.0.settings.borrow().hand.own_text.is_empty(), "{name}");
    }
}

/// The base model is loaded: its part of the page goes, and the look is next.
#[test]
fn after_a_step_the_focus_is_on_the_next_one() {
    let mut rig = Rig::new(&no_base());
    rig.0.tab_to("Download");
    rig.press(Key::Enter);
    rig.has_focus("Stop");
    rig.settle(&no_base());
    let job = HandJob::Pull;
    rig.hear(HandNews::Done {
        job,
        info: no_lines(),
        learned: None,
    });
    rig.has_focus("Look for Lines");
}

#[test]
fn the_start_of_a_step_waits_for_the_one_that_runs() {
    let rig = Rig::new(&running(HandJob::Look, 0.1, enough()));
    assert!(rig.0.has("Stop") && !rig.0.has("Learn My Handwriting"));
    let rig = Rig::new(&running(HandJob::Learn, 0.1, learned()));
    assert!(rig.0.has("Stop") && !rig.0.has("Look for Lines"));
    assert!(!rig.0.has("Use the One Before"));
    let rig = Rig::new(&few());
    assert!(rig.0.has("Look for Lines") && !rig.0.has("Learn My Handwriting"));
    assert!(rig.shows("Learning needs 50 good lines. You have 23."));
}

#[test]
fn the_sentences_show_and_can_be_marked() {
    let mut rig = Rig::new(&few());
    rig.0.tab_to("Show Sentences");
    rig.press(Key::Enter);
    let asked = rig.asked();
    let [(place, HandAsk::Practise(number, 10))] = asked[..] else {
        panic!()
    };
    assert!(rig.shows("Looking for sentences..."));
    let answer = HandAnswer::Practice(number, Ok(sentences()));
    rig.0.answer(Answer::Hand(place, answer));
    rig.has_focus("Sentences to copy");
    assert!(rig.shows("Copy these into any note, one sentence per line."));
    assert!(rig.shows(&format!("1. {}", sentences()[0])));
    cmd(&mut rig.0.window, Key::A);
    rig.0.window.event(egui::Event::Copy);
    rig.0.window.step();
    let commands = &rig.0.window.output().platform_output.commands;
    let is_copied = commands.iter().any(|command| match command {
        egui::OutputCommand::CopyText(text) => text.contains(&sentences()[2]),
        _ => false,
    });
    assert!(is_copied);
}

/// The sentences take the focus once. After that it can go back to their button.
#[test]
fn the_button_for_sentences_can_have_the_focus_again() {
    let mut rig = Rig::new(&few());
    rig.0.tab_to("Show Sentences");
    rig.press(Key::Enter);
    rig.settle(&few());
    rig.has_focus("Sentences to copy");
    let button = rig
        .0
        .window
        .get_by_role_and_label(Role::Button, "Show Sentences");
    button.focus();
    rig.0.window.run();
    rig.has_focus("Show Sentences");
}

/// New sentences after a look take the focus from nobody.
#[test]
fn sentences_that_nobody_asked_for_now_take_no_focus() {
    let mut rig = Rig::new(&few());
    let asks = rig.0.settings.borrow_mut().hand.practise();
    answer_all(&mut rig.0.settings.borrow_mut(), asks, &few());
    rig.0.window.run();
    rig.0.tab_to(FIELD);
    let asks = rig.0.settings.borrow_mut().hand.practise();
    answer_all(&mut rig.0.settings.borrow_mut(), asks, &few());
    rig.0.window.run();
    rig.has_focus(FIELD);
}

#[test]
fn an_own_text_is_written_with_return() {
    let mut rig = Rig::new(&learned());
    let first = "In your handwriting: Notedown can write like me.";
    let sample = rig.0.window.query_by_role_and_label(Role::Image, first);
    assert!(sample.is_some());
    type_into(&mut rig.0, OWN, "New border");
    rig.press(Key::Enter);
    let asked = rig.asked();
    let [(place, HandAsk::Write { number, text, .. })] = &asked[..] else {
        panic!()
    };
    assert!(text == "New border");
    assert!(rig.shows("Writing..."));
    rig.press(Key::Enter);
    assert_eq!(rig.names(), [""; 0]);
    let hard = Written {
        hard_to_read: true,
        ..written("New border")
    };
    rig.0
        .answer(Answer::Hand(*place, HandAnswer::Written(*number, Ok(hard))));
    let name = "In your handwriting: New border";
    let sample = rig.0.window.query_by_role_and_label(Role::Image, name);
    assert!(sample.is_some());
    assert!(rig.shows("This one is hard to read. Write it again for another try."));
    rig.has_focus(OWN);
}

#[test]
fn an_own_text_has_at_most_200_letters() {
    let mut rig = Rig::new(&learned());
    type_into(&mut rig.0, OWN, &"ab ".repeat(80));
    let typed = rig.0.settings.borrow().hand.own_text.chars().count();
    assert_eq!(typed, 200);
}

/// The pixels of the picture at this place that are dark, as places.
fn dark(rig: &mut Rig, place: Rect) -> Vec<(u32, u32)> {
    let picture = rig.0.window.render().unwrap();
    let place = place.shrink(3.0) * 2.0;
    let mut dark = Vec::new();
    for y in place.top() as u32..place.bottom() as u32 {
        for x in place.left() as u32..place.right() as u32 {
            let [r, g, b, _] = picture.get_pixel(x, y).0;
            if u32::from(r) + u32::from(g) + u32::from(b) < 300 {
                dark.push((x, y));
            }
        }
    }
    dark
}

/// A short line has all of its ink on the paper. A long one of the model scrolls with the arrow keys, and
/// the next one starts at the left again.
#[test]
fn a_long_sample_scrolls_and_a_new_one_starts_at_the_left() {
    let write = |rig: &mut Rig, text: &str| {
        let asks = rig.0.settings.borrow_mut().hand.write(text);
        answer_all(&mut rig.0.settings.borrow_mut(), asks, &learned());
        rig.0.window.run();
    };
    let mut rig = Rig::new(&learned());
    let short = ink(&rig, 1).height();
    let long = "The path needs a new border before the garden show opens in the spring";
    write(&mut rig, long);
    let place = ink(&rig, 1);
    assert_eq!((short, place.height()), (70.0, 86.0));
    let first = dark(&mut rig, place);
    rig.0.tab_to(&format!("In your handwriting: {long}"));
    rig.press(Key::ArrowRight);
    let moved = dark(&mut rig, place);
    assert!(first != moved, "it scrolls");
    rig.press(Key::ArrowLeft);
    assert!(first == dark(&mut rig, place), "and back");
    for _ in 0..60 {
        rig.press(Key::ArrowRight);
    }
    let end = dark(&mut rig, place);
    rig.press(Key::ArrowRight);
    assert!(end == dark(&mut rig, place), "there is an end");
    // Another text that is as long.
    write(
        &mut rig,
        "The garden show opens in the spring, before the path needs a new border",
    );
    let start = dark(&mut rig, place).iter().map(|(x, _)| *x).min();
    let left = (place.left() * 2.0) as u32;
    assert!(start.is_some_and(|x| (left + 16..left + 40).contains(&x)));
}

/// The paper is light in both themes, so its bar is dark in both.
#[test]
fn the_bar_of_a_long_sample_is_seen_in_light_and_dark() {
    let long = "The path needs a new border before the garden show opens in the spring";
    for (theme, _) in THEMES {
        let mut settings = page(&learned());
        let asks = settings.hand.write(long);
        answer_all(&mut settings, asks, &learned());
        let mut rig = Rig(Shown::new(theme, whole(1500.0), settings, None, &config()));
        let place = ink(&rig, 1);
        let picture = rig.0.window.render().unwrap();
        let bright = |below: f32| {
            let at = (place.left_bottom() + vec2(60.0, -below)) * 2.0;
            let [r, g, b, _] = picture.get_pixel(at.x as u32, at.y as u32).0;
            u32::from(r) + u32::from(g) + u32::from(b)
        };
        // From the edge of the paper up to the room of the ink.
        let darkest = (2..12).map(|step| bright(step as f32 * 0.5 + 1.0)).min();
        assert!(darkest.unwrap() + 200 < bright(10.0), "{theme:?}");
    }
}

/// The ink of a line, with this height of its letters and this many points.
fn with_ink(strokes: Vec<Stroke>) -> HandInfo {
    let mut info = few();
    let look = info.look.as_mut().unwrap();
    look.ask.truncate(1);
    look.ask[0].strokes = strokes;
    info
}

#[test]
fn the_pen_is_as_wide_on_small_and_on_large_ink() {
    let width = |size: f32| {
        let stroke = Stroke(vec![[0.0, 0.0], [0.0, size]]);
        let mut rig = Rig::new(&with_ink(vec![stroke]));
        let place = ink(&rig, 0);
        let dark = dark(&mut rig, place);
        let middle = (place.center().y * 2.0) as u32;
        dark.iter().filter(|(_, y)| *y == middle).count()
    };
    assert_eq!(width(3.0), width(3000.0));
    assert!((2..=4).contains(&width(30.0)));
}

/// A tap of the pen is a dot, and ink without a point is only the paper.
#[test]
fn a_single_point_is_a_dot() {
    let count = |strokes: Vec<Stroke>| {
        let mut rig = Rig::new(&with_ink(strokes));
        let place = ink(&rig, 0);
        dark(&mut rig, place).len()
    };
    assert!((4..=20).contains(&count(vec![Stroke(vec![[5.0, 5.0]])])));
    assert_eq!(count(Vec::new()), 0);
    assert_eq!(count(vec![Stroke(Vec::new())]), 0);
}

/// Paper is light in both themes, so its ink is dark in both.
#[test]
fn the_ink_can_be_read_in_light_and_dark() {
    for (theme, _) in THEMES {
        let settings = page(&few());
        let shown = Shown::new(theme, whole(1050.0), settings, None, &config());
        let mut rig = Rig(shown);
        let place = ink(&rig, 0);
        assert!(dark(&mut rig, place).len() > 200, "{theme:?}");
        let picture = rig.0.window.render().unwrap();
        let corner = (place.right_bottom() - vec2(8.0, 8.0)) * 2.0;
        let [r, g, b, _] = picture.get_pixel(corner.x as u32, corner.y as u32).0;
        let paper = notedown_gui::theme::palette_for(theme).sheet;
        assert_eq!(Color32::from_rgb(r, g, b), paper, "{theme:?}");
    }
}

#[test]
fn the_result_exports_links_and_goes_back() {
    let mut rig = Rig::new(&learned());
    rig.0.tab_to("Export...");
    rig.press(Key::Enter);
    let place = rig.asked().pop().map(|(place, _)| place).unwrap();
    rig.press(Key::Enter);
    assert_eq!(rig.names(), [""; 0], "one dialog at a time");
    let path = "/Users/mia/Downloads/my-hand.fchw";
    let answer = HandAnswer::Exported(Ok(Some(path.into())));
    rig.0.answer(Answer::Hand(place, answer));
    rig.has_focus("Export...");
    assert!(rig.shows(&format!("Saved to {path}")));
    rig.0.click("Get FlatCraft");
    assert_eq!(rig.names(), ["Open(FlatCraft)"]);
    let why = "The browser did not open.";
    rig.0
        .answer(Answer::NotOpened(Link::FlatCraft, why.to_owned()));
    let row = rig.0.place("Write with a plotter");
    let mut all = rig.0.window.query_all_by(|node| {
        node.label().as_deref() == Some(why) || node.value().as_deref() == Some(why)
    });
    assert!(all.any(|node| node.rect().width() > 50.0 && node.rect().top() > row.bottom()));
    drop(all);
    assert!(read_out(&rig.0).iter().any(|text| text == why));
    rig.0.tab_to("Use the One Before");
    rig.press(Key::Enter);
    assert_eq!(rig.names(), ["Swap"]);
    rig.has_focus("Use the One Before");
}

#[test]
fn delete_asks_and_return_keeps_all() {
    let mut rig = Rig::sized(whole(1700.0), &learned());
    rig.0.tab_to("Delete...");
    rig.press(Key::Enter);
    assert!(rig.shows("Delete your handwriting?"));
    rig.has_focus("Cancel");
    rig.press(Key::Enter);
    assert_eq!(rig.names(), [""; 0]);
    rig.has_focus("Delete...");
    rig.press(Key::Enter);
    rig.press(Key::Escape);
    assert!(!rig.0.settings.borrow().hand.asks());
    rig.press(Key::Enter);
    rig.0.click("Delete");
    let asked = rig.asked();
    let [(place, HandAsk::Delete)] = asked[..] else {
        panic!()
    };
    assert!(rig.shows("Deleting..."));
    // All else is off, and the button keeps the focus.
    rig.has_focus("Delete...");
    for button in [
        "Look for Lines",
        "Skip",
        "Leave Out",
        "Right",
        "Show Sentences",
        "Learn My Handwriting",
        "Write",
        "Export...",
        "Get FlatCraft",
        "Use the One Before",
    ] {
        assert!(!rig.0.has(button), "{button}");
    }
    let answer = HandAnswer::Deleted(Ok(no_lines()));
    rig.0.answer(Answer::Hand(place, answer));
    rig.has_focus("Look for Lines");
    assert!(!rig.shows("Delete..."));
}

#[test]
fn a_read_that_failed_can_be_tried_again() {
    let settings = unread(&config(), "notedown did not answer.");
    let shown = Shown::new(Theme::Light, whole(900.0), settings, None, &config());
    let mut rig = Rig(shown);
    assert_eq!(read_out(&rig.0), ["notedown did not answer."]);
    rig.0.tab_to("Retry");
    rig.press(Key::Enter);
    rig.settle(&few());
    rig.has_focus("Look for Lines");
}

#[test]
fn without_an_account_the_page_leads_to_it() {
    let out = nobody(config());
    let settings = unread(&out, "Log in first.");
    let mut shown = Shown::new(Theme::Light, SETTINGS_SIZE, settings, None, &out);
    assert!(heard(&shown).contains("Log in first."));
    assert!(!shown.has("Retry"));
    shown.click("Open Account");
    assert_eq!(shown.settings.borrow().page(), SettingsPage::Account);
}

/// The terms are on the screen before anybody can load the base model.
#[test]
fn the_terms_stand_above_the_download() {
    let rig = Rig::new(&no_base());
    let terms = "The base model comes from Ductus and learned from the IAM handwriting database, which \
                 is free for non-commercial research. The same terms apply to the base model and to the \
                 model that learns your hand.";
    let terms = rig.0.place(terms);
    let button = rig
        .0
        .window
        .get_by_role_and_label(Role::Button, "Download")
        .rect();
    assert!(terms.bottom() < button.top());
    assert!(rig.shows("15 MB") && rig.shows("Not downloaded"));
}

/// Who learns for the first time reads what the model can do. Later it is known.
#[test]
fn the_warning_stands_above_the_first_learning() {
    let warning = "The new model can imitate your handwriting. Only let it learn a hand whose owner \
                   agrees, and keep the file private.";
    let rig = Rig::new(&enough());
    let place = rig.0.place(warning);
    let button = rig
        .0
        .window
        .get_by_role_and_label(Role::Button, "Learn My Handwriting");
    assert!(place.bottom() < button.rect().top());
    assert!(!Rig::new(&learned()).shows(warning));
}

#[test]
fn voiceover_hears_one_text_of_the_page() {
    let mut rig = Rig::new(&few());
    let counts = "23\u{a0}good lines, 3 to look at, 3 left out";
    assert_eq!(read_out(&rig.0), [counts]);
    // Where the next line is, after each answer.
    waits(&rig, 0.0);
    for (button, place) in [
        ("Skip", "2 of 3"),
        ("Right", "2 of 2"),
        ("Undo", "2 of 3"),
        ("Leave Out", "2 of 2"),
    ] {
        rig.0.click(button);
        let asks = rig.asked();
        for (at, ask) in asks {
            rig.0.answer(Answer::Hand(at, well(&ask)));
        }
        assert_eq!(read_out(&rig.0), [place], "{button}");
    }
    let asks = rig.0.settings.borrow_mut().hand.leave_out();
    let Some(Ask::Hand(place, _)) = asks.first() else {
        panic!()
    };
    let why = "An answer is still being saved. Try again.";
    let answer = HandAnswer::Saved(Err(why.to_owned()));
    rig.0.answer(Answer::Hand(*place, answer));
    assert_eq!(read_out(&rig.0), [why]);
}

/// A learning takes ten minutes, and its progress comes often.
#[test]
fn a_step_that_runs_draws_once_for_each_number() {
    let mut rig = Rig::new(&running(HandJob::Learn, 0.1, enough()));
    assert_eq!(next_frame(&rig.0), std::time::Duration::MAX);
    let news = HandNews::Progress {
        job: HandJob::Learn,
        value: 0.5,
    };
    rig.0.settings.borrow_mut().hand.hear(news);
    rig.0.window.step();
    assert_eq!(next_frame(&rig.0), std::time::Duration::MAX);
}
