use notedown_app_model::SettingsPage;
use notedown_app_model::memory::OpensWith;
use notedown_app_model::settings::{Answer, Tone};

use super::*;

const NOTE: &str = "Notedown opens in the menu bar when you log in.";
const NOT_HERE: &str = "Move Notedown to the Applications folder first.";

fn number(asks: &[Ask]) -> u64 {
    match asks {
        [Ask::AtLogin(number)] => *number,
        _ => panic!("{asks:?}"),
    }
}

/// The page with an answer.
fn page(on: bool) -> Settings {
    let mut settings = open(local(), SettingsPage::General);
    let number = number(&settings.front());
    settings.answer(Answer::AtLogin(number, on), NOW);
    settings
}

/// The read can take longer than the change.
#[test]
fn a_read_that_a_change_overtook_is_old() {
    let mut settings = page(false);
    let old = number(&settings.front());
    settings.set_at_login(true);
    settings.answer(Answer::AtLoginSet(true, None), NOW);
    settings.answer(Answer::AtLogin(old, false), NOW);
    assert_eq!(settings.general.at_login(), (true, true));
    // A newer one counts.
    let new = number(&settings.front());
    settings.answer(Answer::AtLogin(new, false), NOW);
    assert_eq!(settings.general.at_login(), (false, true));
}

#[test]
fn the_switch_waits_until_it_is_known() {
    let mut settings = open(local(), SettingsPage::General);
    assert_eq!(settings.general.at_login(), (false, false));
    assert_eq!(settings.general.note(), (NOTE, Tone::Plain));
    assert_eq!(said(&settings.set_at_login(true)), NOTHING);
    let number = number(&settings.front());
    settings.answer(Answer::AtLogin(number, true), NOW);
    assert_eq!(settings.general.at_login(), (true, true));
}

#[test]
fn a_change_shows_at_once_and_then_what_is_set() {
    let mut settings = page(false);
    assert_eq!(said(&settings.set_at_login(true)), ["SetAtLogin(true)"]);
    assert_eq!(settings.general.at_login(), (true, true));
    // Nothing else while it runs, also no older answer.
    assert_eq!(said(&settings.set_at_login(false)), NOTHING);
    assert_eq!(said(&settings.front()), NOTHING);
    settings.answer(Answer::AtLogin(0, false), NOW);
    assert_eq!(settings.general.at_login(), (true, true));
    settings.answer(Answer::AtLoginSet(true, None), NOW);
    assert_eq!(settings.general.at_login(), (true, true));
}

#[test]
fn a_change_that_fails_shows_the_old_value_and_the_reason() {
    let mut settings = page(false);
    settings.set_at_login(true);
    let failed = Answer::AtLoginSet(false, Some(NOT_HERE.to_owned()));
    settings.answer(failed, NOW);
    assert_eq!(settings.general.at_login(), (false, true));
    assert_eq!(settings.general.note(), (NOT_HERE, Tone::Bad));
    // The next look does not take the reason away, the next change does.
    let number = number(&settings.front());
    settings.answer(Answer::AtLogin(number, false), NOW);
    assert_eq!(settings.general.note(), (NOT_HERE, Tone::Bad));
    settings.set_at_login(true);
    assert_eq!(settings.general.note(), (NOTE, Tone::Plain));
}

/// The page can go and come while the change runs.
#[test]
fn a_change_goes_on_without_its_page() {
    let mut settings = page(false);
    settings.set_at_login(true);
    settings.open(SettingsPage::About);
    settings.open(SettingsPage::General);
    assert_eq!(settings.general.at_login(), (true, true));
    settings.answer(Answer::AtLoginSet(true, None), NOW);
    assert_eq!(settings.general.at_login(), (true, true));
}

#[test]
fn the_library_opens_with_new_or_with_the_last_place() {
    let choices = OpensWith::ALL.map(OpensWith::title);
    assert_eq!(choices, ["New", "Last folder"]);
}
