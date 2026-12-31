use notedown_app_core::actions::ProcessLogs;
use notedown_app_core::state::{NEEDS_ADDRESS, NEEDS_FULL_PATH};
use notedown_app_core::status::Status;
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::SettingsPage;
use notedown_app_model::panel::Mark;
use notedown_app_model::settings::server::{Run, Where};
use notedown_app_model::settings::{Answer, Ask, Tone, Words};

use super::common::{Utc, backoff, outside, running, status};
use super::*;

const SAVE: &str = "Notedown starts again with the new place.";
const SAVED: &str = "Saved. Notedown started again with it.";

fn page(config: AppConfig) -> Settings {
    open(config, SettingsPage::Server)
}

fn note(settings: &Settings) -> (&str, Tone) {
    settings.server.save_note()
}

#[test]
fn the_fields_have_the_place_of_now() {
    let settings = page(remote());
    let form = &settings.server.form;
    assert_eq!(form.runs, Where::Elsewhere);
    assert_eq!(form.address, "http://192.168.1.20:19072");
    assert_eq!(form.folder, "/Users/mia/notedown-data");
    assert_eq!(page(local()).server.form.runs, Where::Here);
    // Nothing was chosen yet: this Mac is offered.
    assert_eq!(page(AppConfig::default()).server.form.runs, Where::Here);
}

#[test]
fn each_field_explains_itself() {
    let titles = Where::ALL.map(Where::title);
    assert_eq!(titles, ["This Mac", "Another machine"]);
    let folders = Where::ALL.map(Where::folder_note);
    let here = "Where the notes live on this Mac.";
    let there = "Where the OCR keeps its work on this Mac.";
    assert_eq!(folders, [here, there]);
}

/// The order of the fields: where, the address, the folder.
#[test]
fn save_is_on_only_with_another_place() {
    let mut settings = page(remote());
    assert!(!settings.can_save());
    settings.server.form.runs = Where::Here;
    assert!(settings.can_save());
    settings.server.form.runs = Where::Elsewhere;
    settings.server.form.address = " http://192.168.1.20:19072 ".to_owned();
    assert!(!settings.can_save());
    settings.server.form.address.push('0');
    assert!(settings.can_save());
    let mut settings = page(remote());
    settings.server.form.folder = " /Users/mia/notedown-data ".to_owned();
    assert!(!settings.can_save());
    settings.server.form.folder = "/Users/mia/other".to_owned();
    assert!(settings.can_save());
    // The address says nothing for this Mac.
    let mut settings = page(local());
    settings.server.form.address = "http://192.168.1.20".to_owned();
    assert!(!settings.can_save());
    // The first choice is one, also with the folder as it is.
    assert!(page(AppConfig::default()).can_save());
}

fn place(asks: &[Ask]) -> (Mode, &str, Option<&str>) {
    match asks {
        [Ask::SetPlace(place)] => (place.mode, &place.folder, place.address.as_deref()),
        _ => panic!("{asks:?}"),
    }
}

#[test]
fn a_place_without_a_login_is_saved_at_once() {
    let mut settings = page(nobody(local()));
    settings.answer(logs(&[]), NOW);
    assert_eq!(note(&settings), (SAVE, Tone::Plain));
    settings.server.form.runs = Where::Elsewhere;
    settings.server.form.address = "http://192.168.1.30".to_owned();
    let asks = settings.save_place();
    let folder = "/Users/mia/notedown-data";
    assert_eq!(
        place(&asks),
        (Mode::Remote, folder, Some("http://192.168.1.30"))
    );
    assert!(!settings.server.asks());
    // Once is enough.
    assert!(!settings.can_save());
    assert_eq!(said(&settings.save_place()), NOTHING);
    let config = AppConfig {
        server_url: Some("http://192.168.1.30".to_owned()),
        data_dir: "/Users/mia/as-saved".into(),
        ..nobody(remote())
    };
    settings.know(config);
    let asks = settings.answer(Answer::Place(Ok(None)), NOW);
    assert_eq!(said(&asks), ["Logs"]);
    assert_eq!(note(&settings), (SAVED, Tone::Fine));
    assert_eq!(settings.server.form.folder, "/Users/mia/as-saved");
    assert!(!settings.can_save());
}

/// The address that somebody typed for another machine is not sent for this Mac.
#[test]
fn this_mac_has_no_address() {
    let mut settings = page(nobody(remote()));
    settings.server.form.runs = Where::Here;
    let asks = settings.save_place();
    assert_eq!(place(&asks).2, None);
}

/// The answer of the user: one short question before a new server deletes the login.
#[test]
fn a_new_server_asks_before_it_deletes_the_login() {
    let mut settings = page(local());
    settings.server.form.folder = "/Users/mia/other".to_owned();
    assert_eq!(said(&settings.save_place()), NOTHING);
    assert!(settings.server.asks());
    settings.keep_place();
    assert!(!settings.server.asks());
    assert_eq!(settings.server.form.folder, "/Users/mia/other");
    settings.save_place();
    let asks = settings.leave_server();
    assert_eq!(place(&asks).1, "/Users/mia/other");
    assert!(!settings.server.asks());
    // Without the question there is nothing to answer.
    settings.answer(Answer::Place(Err("no".to_owned())), NOW);
    assert_eq!(said(&settings.leave_server()), NOTHING);
}

/// Another folder for the OCR is the same server.
#[test]
fn the_same_server_asks_nothing() {
    let mut settings = page(remote());
    settings.server.form.folder = "/Users/mia/other".to_owned();
    let asks = settings.save_place();
    assert_eq!(place(&asks).1, "/Users/mia/other");
}

/// The core checks the fields in their order. A question before a place that it refuses would be for
/// nothing.
#[test]
fn a_place_that_is_refused_asks_nothing_and_says_why() {
    let mut settings = page(local());
    settings.server.form.runs = Where::Elsewhere;
    settings.server.form.address = "pi.local".to_owned();
    settings.server.form.folder = "notes".to_owned();
    assert_eq!(place(&settings.save_place()).2, Some("pi.local"));
    settings.answer(Answer::Place(Err(NEEDS_ADDRESS.to_owned())), NOW);
    assert_eq!(note(&settings), (NEEDS_ADDRESS, Tone::Bad));
    // What was typed stays, to be corrected.
    assert_eq!(settings.server.form.address, "pi.local");
    assert_eq!(settings.server.form.folder, "notes");
    settings.server.form.address = "http://192.168.1.30".to_owned();
    assert_eq!(place(&settings.save_place()).1, "notes");
    settings.answer(Answer::Place(Err(NEEDS_FULL_PATH.to_owned())), NOW);
    assert_eq!(note(&settings), (NEEDS_FULL_PATH, Tone::Bad));
}

#[test]
fn a_problem_of_the_keychain_is_said_after_the_save() {
    let mut settings = page(nobody(local()));
    settings.server.form.folder = "/Users/mia/other".to_owned();
    settings.save_place();
    let why = "The old login is still in the Keychain.";
    settings.answer(Answer::Place(Ok(Some(why.to_owned()))), NOW);
    assert_eq!(note(&settings), (why, Tone::Bad));
}

#[test]
fn a_folder_that_was_picked_goes_into_its_field() {
    let mut settings = page(local());
    let asks = settings.choose_folder();
    let start = "/Users/mia/notedown-data";
    assert!(matches!(&asks[..], [Ask::ChooseFolder(from)] if from == start));
    settings.answer(Answer::Folder("/Users/mia/picked".into()), NOW);
    assert_eq!(settings.server.form.folder, "/Users/mia/picked");
    // The page that asked is gone.
    settings.show(SettingsPage::About);
    settings.answer(Answer::Folder("/Users/mia/late".into()), NOW);
    settings.show(SettingsPage::Server);
    assert_eq!(settings.server.form.folder, start);
}

#[test]
fn start_and_stop_run_one_at_a_time() {
    let mut settings = page(local());
    settings.answer(logs(&[]), NOW);
    assert!(settings.server.can_run());
    let asks = settings.run(Run::Stop);
    assert!(matches!(asks[..], [Ask::Run(Run::Stop)]));
    assert_eq!(settings.server.runs(), Some(Run::Stop));
    settings.server.form.folder = "/other".to_owned();
    assert!(!settings.can_save());
    for run in [Run::Start, Run::Stop] {
        assert!(!settings.server.can_run());
        assert_eq!(said(&settings.run(run)), NOTHING);
    }
    let why = "Wait until the import is done.";
    let asks = settings.answer(Answer::Ran(Err(why.to_owned())), NOW);
    assert_eq!(said(&asks), ["Logs"]);
    assert_eq!(settings.server.run_note(), Some(why));
    assert_eq!(note(&settings), (SAVE, Tone::Plain));
    settings.run(Run::Start);
    assert_eq!(settings.server.run_note(), None);
    settings.answer(Answer::Ran(Ok(())), NOW);
    assert_eq!(settings.server.run_note(), None);
}

fn words(change: impl FnOnce(&mut Status), config: &AppConfig) -> Words {
    let mut now = status();
    change(&mut now);
    Words::new(Some(&now), config, NOW, &Utc)
}

#[test]
fn the_state_has_a_mark_for_each_state_of_a_program() {
    for (state, mark) in [
        (running(), Mark::Fine),
        (ChildState::Starting, Mark::Waits),
        (ChildState::Stopping, Mark::Waits),
        (outside(), Mark::Waits),
        (backoff(), Mark::Problem),
        (ChildState::Stopped, Mark::Off),
        (ChildState::NotConnected, Mark::Off),
    ] {
        let own = state.clone();
        let said = words(|now| now.pipeline.state = own, &local());
        assert_eq!(said.programs[1].mark, Some(mark), "{state:?}");
        let said = words(|now| now.server.state = Some(state.clone()), &local());
        assert_eq!(said.programs[0].mark, Some(mark), "{state:?}");
    }
}

#[test]
fn the_state_of_another_machine_is_a_line_and_without_a_mode_there_is_none() {
    let line = "http://192.168.1.20:19072 answers";
    let change = |now: &mut Status| {
        now.server.state = None;
        now.server.line = line.to_owned();
    };
    let said = words(change, &remote());
    let [server, ocr] = &said.programs[..] else {
        panic!()
    };
    assert_eq!(server.title, "Server");
    assert_eq!(server.note.as_deref(), Some(line));
    assert_eq!((server.value.as_deref(), server.mark), (None, None));
    assert_eq!((ocr.title.as_str(), ocr.mark), ("OCR", Some(Mark::Fine)));
    assert_eq!(ocr.value.as_deref(), Some("Runs"));
    assert!(words(|_| {}, &AppConfig::default()).programs.is_empty());
    assert!(Words::new(None, &local(), NOW, &Utc).programs.is_empty());
}

#[test]
fn stop_needs_something_that_runs() {
    let set = |server: Option<ChildState>, pipeline: ChildState| {
        let change = |now: &mut Status| {
            now.server.state = server;
            now.pipeline.state = pipeline;
        };
        words(change, &local()).something_runs
    };
    let off = || ChildState::Stopped;
    assert!(set(Some(running()), off()));
    assert!(set(None, running()));
    assert!(set(None, ChildState::Starting));
    assert!(set(Some(backoff()), off()));
    assert!(!set(Some(off()), off()));
    assert!(!set(Some(ChildState::Stopping), outside()));
    assert!(!set(None, ChildState::NotConnected));
    assert!(!Words::new(None, &local(), NOW, &Utc).something_runs);
}

fn logs(lines: &[&str]) -> Answer {
    Answer::Logs(ProcessLogs {
        server: lines.iter().map(|line| (*line).to_owned()).collect(),
        pipeline: Vec::new(),
    })
}

#[test]
fn the_output_is_read_every_five_seconds_while_the_page_is_there() {
    let mut settings = page(local());
    // It is on its way.
    assert_eq!(settings.next_ms(NOW), None);
    assert_eq!(said(&settings.tick(NOW + 60_000)), NOTHING);
    settings.answer(logs(&["one", "two"]), NOW);
    assert_eq!(settings.server.logs(), ["one\ntwo", ""]);
    assert_eq!(settings.next_ms(NOW + 1_000), Some(4_000));
    assert_eq!(said(&settings.tick(NOW + 4_999)), NOTHING);
    assert_eq!(said(&settings.tick(NOW + 5_000)), ["Logs"]);
    assert_eq!(settings.next_ms(NOW + 5_000), None);
    settings.answer(logs(&["three"]), NOW + 5_100);
    // Somebody set the clock back.
    assert_eq!(said(&settings.tick(NOW - 9_000_000)), ["Logs"]);
    settings.answer(logs(&["four"]), NOW);
    settings.show(SettingsPage::About);
    assert_eq!(settings.next_ms(NOW), None);
    assert_eq!(said(&settings.tick(NOW + 60_000)), NOTHING);
}

/// The answer does not come, because the thread of it did not start.
#[test]
fn an_output_that_is_lost_is_asked_for_again() {
    let mut settings = page(local());
    settings.answer(Ask::Logs.lost(), NOW);
    assert_eq!(settings.next_ms(NOW), Some(5_000));
}

/// A line of a program can hold anything, and its page shows it.
#[test]
fn the_output_steers_nothing() {
    let mut settings = page(local());
    settings.answer(logs(&["\u{1b}[31mred\u{1b}[0m\ttab", "\u{202e}back"]), NOW);
    let [server, _] = settings.server.logs();
    assert!(!server.contains(['\u{1b}', '\u{202e}']), "{server:?}");
    assert!(server.contains("tab\nback"), "{server:?}");
}
