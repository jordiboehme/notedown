use notedown_app_core::actions::LoggedIn;
use notedown_app_core::login::Password;
use notedown_app_model::SettingsPage;
use notedown_app_model::settings::{Answer, Ask, Tone};

use super::*;

const KEEPS: &str = "Notedown keeps a write token in the Keychain of this Mac.";
const LEAVES: &str =
    "Deletes the login from this Mac and forgets the account. The notes stay where they are.";
const OCR: &str = "Log out leaves the OCR connection to the other machine.";

/// The page, after the read of the Keychain said whether there is a login.
fn page(config: AppConfig, has_login: bool) -> Settings {
    let mut settings = Settings::new(config, PROGRAM.to_owned());
    let asks = settings.open(SettingsPage::Account);
    let [Ask::HasLogin(number)] = asks[..] else {
        panic!("{asks:?}")
    };
    settings.answer(Answer::HasLogin(number, has_login), NOW);
    settings
}

fn password() -> Password {
    Password::new("korrekt-pferd")
}

fn login_note(settings: &Settings) -> (String, Tone) {
    let (text, tone) = settings.login_note();
    (text.into_owned(), tone)
}

fn plain(text: &str) -> (String, Tone) {
    (text.to_owned(), Tone::Plain)
}

#[test]
fn a_filled_form_can_log_in_and_nobody_can_log_out() {
    let mut settings = page(nobody(local()), false);
    settings.account.email = "me@example.com".to_owned();
    assert!(settings.can_log_in(true));
    assert_eq!(login_note(&settings), plain(KEEPS));
    assert!(!settings.can_log_out());
}

#[test]
fn a_login_needs_a_server_an_email_and_a_password() {
    let mut settings = page(AppConfig::default(), false);
    settings.account.email = "me@example.com".to_owned();
    assert!(!settings.can_log_in(true));
    let first = "Choose where the server runs first.";
    assert_eq!(login_note(&settings), plain(first));
    assert_eq!(said(&settings.log_in(password())), NOTHING);
    let mut settings = page(nobody(local()), false);
    settings.account.email = "  ".to_owned();
    assert!(!settings.can_log_in(true));
    settings.account.email = "me@example.com".to_owned();
    assert!(!settings.can_log_in(false));
}

#[test]
fn another_account_replaces_the_one_of_now() {
    let mut settings = page(remote(), true);
    settings.account.email = "me@example.com".to_owned();
    assert!(settings.can_log_in(true));
    let replaces = "Logging in as another account replaces mia.";
    assert_eq!(login_note(&settings), plain(replaces));
    // The same one, written in another way.
    settings.account.email = " Mia@Example.com ".to_owned();
    assert_eq!(login_note(&settings), plain(KEEPS));
    // Without a login there is nothing to replace, and still an account to forget.
    let mut settings = page(remote(), false);
    settings.account.email = "me@example.com".to_owned();
    assert_eq!(login_note(&settings), plain(KEEPS));
    assert!(settings.can_log_out());
}

#[test]
fn it_says_who_is_logged_in_where() {
    let rows = |settings: &Settings| {
        let rows = settings.account_rows();
        rows.map(|(title, value)| format!("{title}: {value}"))
    };
    let settings = page(local(), true);
    assert_eq!(
        rows(&settings),
        [
            "Account: mia",
            "E-mail: mia@example.com",
            "Server: This Mac"
        ]
    );
    assert!(settings.may_write());
    let settings = page(nobody(remote()), false);
    let there = "Server: http://192.168.1.20:19072";
    assert_eq!(
        rows(&settings),
        ["Account: None yet", "E-mail: None yet", there]
    );
    assert!(!settings.may_write());
    let lost = AppConfig {
        server_url: None,
        ..remote()
    };
    assert_eq!(rows(&page(lost, true))[2], "Server: Not set");
    let new = page(AppConfig::default(), false);
    assert_eq!(rows(&new)[2], "Server: Not set up yet");
}

#[test]
fn log_out_says_what_it_leaves() {
    let both = format!("{LEAVES} {OCR}");
    assert_eq!(page(remote(), true).logout_note(), (both, Tone::Plain));
    for settings in [
        page(local(), true),
        page(remote(), false),
        page(nobody(remote()), false),
    ] {
        assert_eq!(settings.logout_note(), plain(LEAVES));
    }
}

#[test]
fn a_login_runs_alone_and_says_who_it_is() {
    let mut settings = page(nobody(local()), false);
    settings.account.email = "me@example.com".to_owned();
    let asks = settings.log_in(password());
    let email = "me@example.com";
    assert!(matches!(&asks[..], [Ask::LogIn { email: own, .. }] if own == email));
    assert_eq!(login_note(&settings), plain("Logging in."));
    assert!(!settings.can_log_in(true));
    assert!(!settings.can_log_out());
    assert_eq!(said(&settings.log_in(password())), NOTHING);
    settings.know(local());
    settings.answer(Answer::LoggedIn(Ok(done().into())), NOW);
    let who = ("Logged in as mia.".to_owned(), Tone::Fine);
    assert_eq!(login_note(&settings), who);
    assert!(settings.may_write());
    assert!(settings.can_log_out());
}

fn done() -> LoggedIn {
    LoggedIn {
        config: local(),
        keychain: None,
        not_connected: None,
    }
}

#[test]
fn a_login_says_what_did_not_work_beside_it() {
    let keychain = Some("No Keychain.".to_owned());
    let refused = Some("the server refused the email or the password".to_owned());
    for (keychain, not_connected, text) in [
        (keychain.clone(), None, "Logged in as mia. No Keychain."),
        (
            None,
            refused.clone(),
            "Logged in as mia. The OCR did not connect: the server refused the email or the \
             password",
        ),
        (keychain, refused, "Logged in as mia. No Keychain."),
    ] {
        let mut settings = page(nobody(remote()), false);
        settings.account.email = "mia@example.com".to_owned();
        settings.log_in(password());
        let answer = LoggedIn {
            keychain,
            not_connected,
            ..done()
        };
        settings.answer(Answer::LoggedIn(Ok(answer.into())), NOW);
        assert_eq!(login_note(&settings), (text.to_owned(), Tone::Bad));
    }
}

#[test]
fn a_login_that_fails_keeps_the_one_of_before() {
    let mut settings = page(local(), true);
    settings.log_in(password());
    let why = "The server refused the e-mail or the password.";
    settings.answer(Answer::LoggedIn(Err(why.to_owned())), NOW);
    assert_eq!(login_note(&settings), (why.to_owned(), Tone::Bad));
    assert!(settings.may_write());
    assert!(settings.can_log_in(true));
    // The next try starts without it.
    settings.log_in(password());
    assert_eq!(login_note(&settings), plain("Logging in."));
}

/// The answer of the user: one short question before "Log out".
#[test]
fn log_out_asks_first() {
    let mut settings = page(local(), true);
    settings.log_out();
    assert!(settings.account.asks());
    settings.stay();
    assert!(!settings.account.asks());
    settings.log_out();
    let asks = settings.leave_account();
    assert!(matches!(asks[..], [Ask::LogOut]));
    assert!(!settings.account.asks());
    assert!(!settings.can_log_out() && !settings.can_log_in(true));
    assert_eq!(said(&settings.leave_account()), NOTHING);
    settings.know(nobody(local()));
    settings.answer(Answer::LoggedOut(Ok(())), NOW);
    let gone = "Logged out. The login is deleted from this Mac.".to_owned();
    assert_eq!(settings.logout_note(), (gone, Tone::Fine));
    assert!(!settings.may_write());
    assert!(!settings.can_log_out());
    // Nobody to log out: there is no question.
    settings.log_out();
    assert!(!settings.account.asks());
}

#[test]
fn a_log_out_that_fails_says_why() {
    let mut settings = page(local(), true);
    settings.log_out();
    settings.leave_account();
    let why = "Wait until the import is done.";
    settings.answer(Answer::LoggedOut(Err(why.to_owned())), NOW);
    assert_eq!(settings.logout_note(), (why.to_owned(), Tone::Bad));
    assert!(settings.may_write());
    assert!(settings.can_log_out());
}

/// One note at a time: after a login nobody is logged out any more.
#[test]
fn a_login_takes_the_note_of_the_log_out_away_and_back() {
    let mut settings = page(local(), true);
    settings.log_out();
    settings.leave_account();
    settings.know(nobody(local()));
    settings.answer(Answer::LoggedOut(Ok(())), NOW);
    settings.log_in(password());
    settings.know(local());
    settings.answer(Answer::LoggedIn(Ok(done().into())), NOW);
    assert_eq!(settings.logout_note(), plain(LEAVES));
    settings.log_out();
    settings.leave_account();
    settings.know(nobody(local()));
    settings.answer(Answer::LoggedOut(Ok(())), NOW);
    assert_eq!(login_note(&settings), plain(KEEPS));
}

/// The read of the Keychain can take longer than a login.
#[test]
fn an_older_read_of_the_keychain_changes_nothing() {
    let mut settings = Settings::new(local(), PROGRAM.to_owned());
    let asks = settings.open(SettingsPage::Account);
    let [Ask::HasLogin(old)] = asks[..] else {
        panic!()
    };
    settings.log_in(password());
    settings.answer(Answer::LoggedIn(Ok(done().into())), NOW);
    settings.answer(Answer::HasLogin(old, false), NOW);
    assert!(settings.may_write());
}

/// A new server on the page Server forgets the account. The page must not say that it may write.
#[test]
fn a_login_goes_with_its_account() {
    let mut settings = page(local(), true);
    settings.know(nobody(remote()));
    assert!(!settings.may_write());
    assert!(!settings.can_log_out());
}

/// Somebody else ended the login while the question was there.
#[test]
fn a_yes_without_an_account_asks_nothing_of_the_core() {
    let mut settings = page(local(), true);
    settings.log_out();
    settings.know(nobody(local()));
    assert_eq!(said(&settings.leave_account()), NOTHING);
}
