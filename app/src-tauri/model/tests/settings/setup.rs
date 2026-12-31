//! The page Setup beside its steps and its import: the forms, what was found, and when it asks for what.

use std::path::PathBuf;

use notedown_app_core::actions::LoggedIn;
use notedown_app_core::config::{SyncCheck, SyncMark};
use notedown_app_core::import_job::{BackupFolder, JobEvent, JobKind};
use notedown_app_core::login::Password;
use notedown_app_core::model::ModelState;
use notedown_app_core::setup::{ExistingAccount, ExistingFolder, PipelineFolder, ServerFolder};
use notedown_app_core::status::{Connection, ImportState as Imported, Status, Subject};
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::panel::Mark;
use notedown_app_model::settings::checklist::{State, StepId};
use notedown_app_model::settings::import_flow::{Command, Press, Reply, Stage};
use notedown_app_model::settings::model_files::{ModelAnswer, ModelAsk};
use notedown_app_model::settings::ocr::{OcrAnswer, OcrAsk};
use notedown_app_model::settings::server::Where;
use notedown_app_model::settings::setup::{
    AccountForm, Found, Typed, account_command, account_name,
};
use notedown_app_model::settings::{Answer, Ask, Tone};

use super::import_flow::{complete, done};
use super::*;
use crate::common::{HOUR, Utc, running, status};

const DATA: &str = "/Users/mia/notedown-data";
const URL: &str = "http://192.168.1.20:19072";
const DID_NOT: &str = "That did not work.";

fn account(name: &str) -> ExistingAccount {
    ExistingAccount {
        slug: name.to_owned(),
        email: format!("{name}@example.com"),
        imported: false,
    }
}

fn server_in(path: &str, names: &[&str]) -> ExistingFolder {
    ExistingFolder {
        path: path.into(),
        server: Some(ServerFolder {
            accounts: names.iter().map(|name| account(name)).collect(),
        }),
        pipeline: None,
    }
}

fn ocr_in(path: &str, url: Option<&str>) -> ExistingFolder {
    ExistingFolder {
        path: path.into(),
        server: None,
        pipeline: Some(PipelineFolder {
            url: url.map(str::to_owned),
        }),
    }
}

/// Everything works, and nothing is imported.
fn works() -> Status {
    let mut status = status();
    status.server.state = Some(running());
    status.connection = Connection::Reached;
    status.device.last_sync_ms = None;
    status.agents.clear();
    status.existing.pipeline = true;
    status.ocr.token_refused = false;
    status.account = Some(Imported {
        imported: Some(false),
        app_data_imported: Some(false),
    });
    status
}

fn model() -> ModelState {
    ModelState {
        installed: true,
        size_bytes: 3_600_000_000,
        folder: None,
        files: Vec::new(),
        pulling: false,
        progress: None,
        problem: None,
        old_files: false,
        old_bytes: 0,
    }
}

/// The status about the place and the account of now.
fn told(settings: &mut Settings, status: &Status) -> Vec<Ask> {
    let mut status = status.clone();
    status.subject = settings.subject();
    settings.know_status(&status, NOW)
}

/// Answers the first reads: a login, the model, `folders`, no backup and no job.
fn read(settings: &mut Settings, asks: Vec<Ask>, folders: &[ExistingFolder]) {
    for ask in asks {
        let answer = match ask {
            Ask::HasLogin(number) => Answer::HasLogin(number, true),
            Ask::Model(ModelAsk::Read(number)) => {
                Answer::Model(ModelAnswer::Read(number, Some(model())))
            }
            Ask::Find(number) => Answer::Found(
                number,
                Found {
                    home: Some("/Users/mia".into()),
                    folders: folders.to_vec(),
                },
            ),
            Ask::Import(Command::ReadFolder(number)) => {
                Answer::Import(Reply::Folder(number, Ok(None)))
            }
            Ask::Import(Command::FindFolder(number)) => {
                Answer::Import(Reply::Found(number, Some("/Users/mia/backup".into())))
            }
            Ask::Import(Command::ReadSnbak(number)) => Answer::Import(Reply::Snbak(number, None)),
            Ask::Import(Command::ReadJob(number)) => Answer::Import(Reply::Job(number, None)),
            _ => continue,
        };
        assert_eq!(said(&settings.answer(answer, NOW)), NOTHING);
    }
}

fn page_with(config: AppConfig, folders: &[ExistingFolder]) -> Settings {
    let mut settings = Settings::new(config, PROGRAM.to_owned());
    told(&mut settings, &works());
    let asks = settings.open(SettingsPage::Setup);
    read(&mut settings, asks, folders);
    settings
}

fn page(config: AppConfig) -> Settings {
    page_with(config, &[])
}

/// The same password in both fields.
const BOTH: Typed = Typed {
    has_password: true,
    is_one_line: true,
    is_same: true,
};
const ONE: Typed = Typed {
    is_same: false,
    ..BOTH
};
const NONE: Typed = Typed {
    has_password: false,
    ..BOTH
};

fn password() -> Password {
    Password::new("korrekt-pferd")
}

fn bad(text: &str) -> (String, Tone) {
    (text.to_owned(), Tone::Bad)
}

fn plain(text: &str) -> (String, Tone) {
    (text.to_owned(), Tone::Plain)
}

fn fine(text: &str) -> (String, Tone) {
    (text.to_owned(), Tone::Fine)
}

fn logged_in(config: &AppConfig) -> LoggedIn {
    LoggedIn {
        config: config.clone(),
        keychain: None,
        not_connected: None,
    }
}

// How the page opens.

#[test]
fn it_reads_what_the_steps_need() {
    let mut settings = Settings::new(nobody(local()), PROGRAM.to_owned());
    let asks = settings.open(SettingsPage::Setup);
    assert_eq!(
        said(&asks),
        [
            "HasLogin",
            "ReadModel",
            "Licences",
            "ReadFolder",
            "FindFolder",
            "ReadSnbak",
            "ReadJob",
            "Find"
        ]
    );
    // Another page reads none of that.
    let asks = settings.open(SettingsPage::Supernote);
    assert_eq!(said(&asks), NOTHING);
}

/// It decides once, when all is known.
#[test]
fn it_opens_at_the_first_step_that_is_not_done() {
    let mut settings = Settings::new(local(), PROGRAM.to_owned());
    let asks = settings.open(SettingsPage::Setup);
    read(&mut settings, asks, &[]);
    assert_eq!(settings.first_step(), None, "the status is not there yet");
    told(&mut settings, &works());
    assert_eq!(settings.first_step(), Some(StepId::Import));
    // Nothing jumps while somebody works in it.
    let mut off = works();
    off.server.state = Some(ChildState::Stopped);
    told(&mut settings, &off);
    assert_eq!(settings.steps()[0].state, State::Todo);
    assert_eq!(settings.first_step(), Some(StepId::Import));
    // The next time it is another one.
    let asks = settings.open(SettingsPage::Setup);
    assert_eq!(settings.first_step(), None);
    read(&mut settings, asks, &[]);
    assert_eq!(settings.first_step(), Some(StepId::Server));
}

/// Until then the page says that it looks, and shows no step.
#[test]
fn the_steps_are_there_once_they_are_known() {
    let mut settings = Settings::new(nobody(local()), PROGRAM.to_owned());
    assert!(!settings.knows_steps());
    let asks = settings.open(SettingsPage::Setup);
    read(&mut settings, asks, &[]);
    assert!(!settings.knows_steps(), "there is no status yet");
    told(&mut settings, &works());
    assert!(settings.knows_steps());
    settings.closed();
    let asks = settings.open(SettingsPage::Setup);
    assert!(!settings.knows_steps());
    read(&mut settings, asks, &[]);
    assert!(settings.knows_steps());
}

#[test]
fn each_of_the_first_reads_is_waited_for() {
    let names = ["HasLogin", "ReadModel", "ReadFolder", "ReadJob"];
    for last in names {
        let mut settings = Settings::new(local(), PROGRAM.to_owned());
        told(&mut settings, &works());
        let asks = settings.open(SettingsPage::Setup);
        let (late, first): (Vec<_>, Vec<_>) =
            asks.into_iter().partition(|ask| format!("{ask:?}") == last);
        read(&mut settings, first, &[]);
        assert_eq!(settings.first_step(), None, "{last}");
        // One that is lost holds nothing up for ever.
        settings.answer(late[0].lost(), NOW);
        assert!(settings.first_step().is_some(), "{last}");
    }
}

#[test]
fn only_a_done_step_without_a_problem_is_folded() {
    let mut settings = page(local());
    let fold = |settings: &Settings| {
        let steps = settings.steps();
        steps.map(|step| settings.can_fold(&step))
    };
    assert_eq!(
        fold(&settings),
        [true, true, true, true, false, false, false]
    );
    settings.answer(Answer::Ran(Err("no".to_owned())), NOW);
    settings.choose_account_form(AccountForm::Create);
    settings.account.email.clear();
    assert!(!settings.check_account(BOTH));
    settings.answer(Answer::Model(ModelAnswer::Is(Err("no".to_owned()))), NOW);
    let only_the_connection = [false, false, true, false, false, false, false];
    assert_eq!(fold(&settings), only_the_connection);

    let mut settings = page(local());
    settings.server.form.folder = "/x".to_owned();
    settings.save_place();
    assert!(!fold(&settings)[0], "the question is there");
    settings.leave_server();
    assert!(!fold(&settings)[0], "it is being saved");
    settings.answer(Answer::Place(Err("no".to_owned())), NOW);
    assert!(!fold(&settings)[0], "it was not saved");

    // An error while it logs in again.
    let mut settings = page(local());
    settings.send_account(password());
    assert!(!fold(&settings)[1]);
    settings.answer(Answer::LoggedIn(Err("no".to_owned())), NOW);
    assert!(!fold(&settings)[1]);

    // Another machine: the backup of the login failed, so the OCR has to connect again.
    let mut settings = page(remote());
    assert!(fold(&settings)[2]);
    let mut status = works();
    status.ocr.token_refused = true;
    told(&mut settings, &status);
    assert!(!fold(&settings)[2]);
}

// Step 1.

#[test]
fn each_folder_on_this_mac_has_its_line() {
    let line = |folder: ExistingFolder| {
        let settings = page_with(nobody(AppConfig::default()), &[folder]);
        settings.found_folders().remove(0).note
    };
    let start = "Notedown found a server folder in ~/notedown-data";
    assert_eq!(line(server_in(DATA, &[])), format!("{start}."));
    assert_eq!(
        line(server_in(DATA, &["mia"])),
        format!("{start} with the account mia.")
    );
    assert_eq!(
        line(server_in(DATA, &["ben", "mia"])),
        format!("{start} with the accounts ben and mia.")
    );
    assert_eq!(
        line(server_in(DATA, &["ben", "lea", "mia"])),
        format!("{start} with the accounts ben, lea and mia.")
    );
    let ocr = "Notedown found an OCR connection in ~/notedown-mac";
    let mac = "/Users/mia/notedown-mac";
    assert_eq!(line(ocr_in(mac, None)), format!("{ocr}."));
    assert_eq!(line(ocr_in(mac, Some(URL))), format!("{ocr} to {URL}."));
    // A folder with both is one of a server.
    let both = ExistingFolder {
        pipeline: Some(PipelineFolder { url: None }),
        ..server_in(DATA, &[])
    };
    assert_eq!(line(both), format!("{start}."));
}

#[test]
fn the_home_folder_is_short_and_nothing_else() {
    for (path, shown) in [
        ("/Users/mia", "~"),
        ("/Users/mia/a/b", "~/a/b"),
        ("/Users/miaow/a", "/Users/miaow/a"),
        ("/Volumes/x", "/Volumes/x"),
    ] {
        let folders = [server_in(path, &[])];
        let settings = page_with(nobody(local()), &folders);
        let note = &settings.found_folders()[0].note;
        assert_eq!(note, &format!("Notedown found a server folder in {shown}."));
    }
}

#[test]
fn a_folder_is_in_use_by_its_whole_place() {
    let used = |config: AppConfig, folder: ExistingFolder| {
        page_with(config, &[folder]).found_folders()[0].is_used
    };
    assert!(used(local(), server_in(DATA, &["mia"])));
    assert!(!used(local(), server_in("/Users/mia/x", &["mia"])));
    assert!(!used(remote(), server_in(DATA, &["mia"])));
    assert!(used(remote(), ocr_in(DATA, Some(URL))));
    assert!(!used(remote(), ocr_in(DATA, Some("http://192.168.1.21"))));
    assert!(!used(remote(), ocr_in(DATA, None)));
    assert!(!used(local(), ocr_in(DATA, None)));
}

#[test]
fn use_it_saves_the_place_and_fills_the_only_email() {
    let new = AppConfig::default();
    let one = server_in(DATA, &["mia"]);
    let mut settings = page_with(new.clone(), &[one]);
    let asks = settings.use_folder(0);
    let [Ask::SetPlace(place)] = &asks[..] else {
        panic!("{asks:?}");
    };
    assert!(place.mode == Mode::Local && place.folder == DATA && place.address.is_none());
    assert_eq!(said(&settings.use_folder(0)), NOTHING, "it is being saved");
    settings.know(nobody(local()));
    let asks = settings.answer(Answer::Place(Ok(None)), NOW);
    assert_eq!(said(&asks), ["Find"]);
    assert_eq!(settings.account.email, "mia@example.com");
    assert_eq!(said(&settings.use_folder(1)), NOTHING);

    // Nobody knows which of two it is.
    let mut settings = page_with(new.clone(), &[server_in(DATA, &["ben", "mia"])]);
    settings.use_folder(0);
    settings.know(nobody(local()));
    settings.answer(Answer::Place(Ok(None)), NOW);
    assert_eq!(settings.account.email, "");

    let mut settings = page_with(new, &[ocr_in(DATA, Some(URL))]);
    let asks = settings.use_folder(0);
    let [Ask::SetPlace(place)] = &asks[..] else {
        panic!("{asks:?}");
    };
    assert!(place.mode == Mode::Remote && place.address.as_deref() == Some(URL));
}

/// Another folder has other accounts, so there is the question of the page Server.
#[test]
fn use_it_asks_before_it_deletes_a_login() {
    let folders = [server_in("/Users/mia/x", &["ben"])];
    let mut settings = page_with(local(), &folders);
    settings.server.form.folder = "/typed".to_owned();
    assert_eq!(said(&settings.use_folder(0)), NOTHING);
    assert!(settings.server.asks());
    settings.keep_place();
    assert_eq!(settings.server.form.folder, "/typed");
    // The e-mail was for that folder only.
    settings.save_place();
    settings.leave_server();
    settings.answer(Answer::Place(Ok(None)), NOW);
    assert_eq!(settings.account.email, "mia@example.com");

    settings.use_folder(0);
    assert_eq!(said(&settings.leave_server()), ["SetPlace"]);
    settings.answer(Answer::Place(Err("no".to_owned())), NOW);
    assert_ne!(settings.server.form.folder, "/Users/mia/x");
    assert_eq!(settings.server.save_note(), ("no", Tone::Bad));
}

#[test]
fn the_ocr_of_another_machine_stays_out_of_a_server_folder() {
    let server = [server_in(DATA, &[])];
    let folder = |config: AppConfig, found: &[ExistingFolder], runs: Where| {
        let mut settings = page_with(config, found);
        settings.choose_where(runs);
        settings.server.form.folder.clone()
    };
    assert_eq!(folder(local(), &server, Where::Elsewhere), "~/notedown-mac");
    assert_eq!(folder(local(), &[], Where::Elsewhere), DATA);
    // Only the folder that the server gets by itself.
    let other = [server_in("/Users/mia/x", &[])];
    assert_eq!(folder(local(), &other, Where::Elsewhere), DATA);
    let ocr = [ocr_in(DATA, None)];
    assert_eq!(folder(local(), &ocr, Where::Elsewhere), DATA);
    // What is saved stays.
    assert_eq!(folder(remote(), &server, Where::Elsewhere), DATA);
    assert_eq!(folder(local(), &server, Where::Here), DATA);

    // There and back again.
    let mut settings = page_with(local(), &server);
    settings.choose_where(Where::Elsewhere);
    settings.choose_where(Where::Here);
    assert_eq!(settings.server.form.folder, DATA);
    // What somebody typed or picked stays too.
    settings.answer(Answer::Folder("/picked".into()), NOW);
    settings.choose_where(Where::Elsewhere);
    assert_eq!(settings.server.form.folder, "/picked");
    assert_eq!(settings.server.form.runs, Where::Elsewhere);
}

#[test]
fn start_is_there_only_for_a_server_that_does_not_run() {
    let mut settings = page(local());
    assert_eq!(settings.start_note(), None);
    assert_eq!(said(&settings.start_server()), NOTHING);
    let mut off = works();
    off.server.state = Some(ChildState::Stopped);
    told(&mut settings, &off);
    let note = "Start runs the server and the OCR on this Mac.";
    assert_eq!(settings.start_note(), Some((note, Tone::Plain)));
    assert_eq!(said(&settings.start_server()), ["Run(Start)"]);
    settings.answer(Answer::Ran(Err("Another step is running.".to_owned())), NOW);
    let why = "Another step is running.";
    assert_eq!(settings.start_note(), Some((why, Tone::Bad)));
}

#[test]
fn the_start_at_login_is_said_until_the_page_closes() {
    let offered = |mut config: AppConfig| {
        config.setup.autostart_offered = true;
        config
    };
    let mut settings = page(AppConfig::default());
    assert_eq!(settings.at_login_note(), None);
    settings.know(offered(nobody(local())));
    let note = "Start at login is on, so the Supernote can always sync.";
    assert_eq!(settings.at_login_note(), Some(note));
    settings.know(offered(local()));
    assert_eq!(settings.at_login_note(), Some(note));
    settings.closed();
    assert_eq!(settings.at_login_note(), None);
    // It was on before.
    let mut settings = page(offered(local()));
    settings.know(offered(remote()));
    assert_eq!(settings.at_login_note(), None);
}

#[test]
fn another_place_reads_the_login_again_and_forgets_the_status() {
    let mut settings = page(local());
    assert_eq!(settings.steps()[1].state, State::Done);
    let mut other = remote();
    other.account = Some("ben".to_owned());
    let asks = settings.know(other.clone());
    assert!(said(&asks).contains(&"HasLogin".to_owned()));
    let line = &settings.steps()[0].line;
    assert_eq!(line, "Checking the server.");
    // Nobody knows yet whether there is a login for it.
    assert_eq!(settings.steps()[1].state, State::Blocked);
    told(&mut settings, &works());
    assert_eq!(settings.steps()[1].state, State::Todo);
    // An answer about the last one says nothing.
    settings.answer(Answer::HasLogin(0, true), NOW);
    assert_eq!(settings.steps()[1].state, State::Todo);
    let Some(Ask::HasLogin(number)) = asks.iter().find(|ask| matches!(ask, Ask::HasLogin(_)))
    else {
        panic!();
    };
    settings.answer(Answer::HasLogin(*number, true), NOW);
    assert_eq!(settings.steps()[1].state, State::Done);
    assert_eq!(said(&settings.know(other)), NOTHING);
    // Only another account: the server still runs.
    let mut settings = page(local());
    let mut ben = local();
    ben.account = Some("ben".to_owned());
    settings.know(ben);
    assert_eq!(settings.steps()[0].state, State::Done);
    let rows = settings.connection_rows();
    assert_eq!(rows[0].value.as_deref(), Some("Not known yet"));
}

// Step 2.

#[test]
fn an_account_name_comes_from_the_email() {
    let long = "a".repeat(80);
    for (email, name) in [
        ("Mia.Berg+sn@x.de", "mia-berg-sn"),
        ("@x", "me"),
        ("", "me"),
        ("...@x", "me"),
        (&format!("{long}@x"), &long[..64]),
        (&format!("{}.b@x", &long[..63]), &long[..63]),
        ("__a__@x", "a"),
        ("-a_b-@x", "a_b"),
        ("a..b--c@x", "a-b-c"),
        ("Jürgen@x", "j-rgen"),
        ("mia", "mia"),
        ("a@b@c", "a"),
        ("a__b@x", "a__b"),
    ] {
        assert_eq!(account_name(email), name, "{email}");
    }
}

#[test]
fn the_command_for_another_machine_has_the_account() {
    let start = "notedown cloud account --data ~/notedown-data add";
    assert_eq!(
        account_command(" mia@example.com "),
        format!("{start} mia --email mia@example.com")
    );
    assert_eq!(
        account_command("  "),
        format!("{start} me --email you@example.org")
    );
    let mut settings = page(remote());
    let make = "Make the account on the other machine with this command.";
    assert_eq!(settings.command_note(), (make, Tone::Plain));
    let command = format!("{start} mia --email mia@example.com");
    assert_eq!(settings.account_command(), Some(command.clone()));
    assert_eq!(settings.copy_account_command(), Some(command));
    let copied = "Copied. Run it on the other machine. It asks for the password.";
    assert_eq!(settings.command_note(), (copied, Tone::Fine));
    assert_eq!(page(local()).account_command(), None);
}

#[test]
fn a_new_account_needs_each_field_in_order() {
    let mut settings = page(nobody(local()));
    settings.choose_account_form(AccountForm::Create);
    let make = "Notedown makes the account and logs in with it.";
    assert_eq!(settings.account_note(), plain(make));
    settings.name_account(" ".to_owned());
    // Each case fits the later lines too.
    assert!(!settings.check_account(Typed::default()));
    assert_eq!(settings.account_note(), bad("Enter the e-mail."));
    settings.account.email = " mia@example.com ".to_owned();
    assert!(!settings.check_account(Typed::default()));
    assert_eq!(settings.account_note(), bad("Enter the account name."));
    settings.name_account(" berg ".to_owned());
    assert!(!settings.check_account(Typed::default()));
    assert_eq!(settings.account_note(), bad("Enter a password."));
    // Before it is compared with the second field.
    let two_lines = Typed {
        is_one_line: false,
        ..ONE
    };
    assert!(!settings.check_account(two_lines));
    assert_eq!(
        settings.account_note(),
        bad("The password must be one line.")
    );
    assert!(!settings.check_account(ONE));
    let not_same = "The two passwords are not the same.";
    assert_eq!(settings.account_note(), bad(not_same));
    assert!(settings.check_account(BOTH));
    assert_eq!(settings.account_note(), plain(make));
    let one_line = "The password must be one line.";
    assert_eq!(said(&settings.send_account(Password::new("a\nb"))), NOTHING);
    assert_eq!(settings.account_note(), bad(one_line));
    let asks = settings.send_account(password());
    let [Ask::CreateAccount { name, email, .. }] = &asks[..] else {
        panic!("{asks:?}");
    };
    assert_eq!((name.as_str(), email.as_str()), ("berg", "mia@example.com"));
    assert!(!format!("{asks:?}").contains("korrekt"));
    // One at a time, on the page Account as well.
    assert!(!settings.can_send_account());
    assert_eq!(said(&settings.send_account(password())), NOTHING);
    assert!(!settings.can_log_in(true));
    assert_eq!(settings.account_note(), plain(make));
}

#[test]
fn a_login_needs_both_fields() {
    let mut settings = page(nobody(local()));
    let missing = bad("Enter the e-mail and the password.");
    assert!(!settings.check_account(BOTH));
    assert_eq!(settings.account_note(), missing);
    settings.account.email = "mia@example.com".to_owned();
    assert!(!settings.check_account(NONE));
    assert_eq!(settings.account_note(), missing);
    // The second field is not there.
    assert!(settings.check_account(ONE));
    let asks = settings.send_account(password());
    assert_eq!(said(&asks), ["LogIn"]);
    assert_eq!(settings.account_note(), plain("Logging in."));
    settings.answer(asks[0].lost(), NOW);
    assert_eq!(settings.account_note(), bad(DID_NOT));

    let mut settings = page(AppConfig::default());
    assert!(!settings.check_account(Typed::default()));
    let first = "Choose where the server runs first.";
    assert_eq!(settings.account_note(), bad(first));
}

#[test]
fn only_this_mac_makes_an_account() {
    for config in [nobody(remote()), AppConfig::default()] {
        let mut settings = page(config);
        settings.choose_account_form(AccountForm::Create);
        assert_eq!(settings.account_form(), AccountForm::LogIn);
    }
    let mut settings = page(nobody(local()));
    settings.choose_account_form(AccountForm::Create);
    assert_eq!(settings.account_form(), AccountForm::Create);
}

#[test]
fn the_name_follows_the_email_until_somebody_changes_it() {
    let mut settings = page(nobody(local()));
    assert_eq!(settings.account_name(), "");
    settings.account.email = "ben@example.com".to_owned();
    assert_eq!(settings.account_name(), "ben");
    settings.name_account("b".to_owned());
    settings.account.email = "mia@example.com".to_owned();
    assert_eq!(settings.account_name(), "b");
    // Also when it is empty now.
    settings.name_account(String::new());
    assert_eq!(settings.account_name(), "");
}

#[test]
fn an_account_without_its_login_goes_to_the_login() {
    let mut settings = page(nobody(local()));
    settings.choose_account_form(AccountForm::Create);
    settings.account.email = "mia@example.com".to_owned();
    settings.send_account(password());
    let made = "The account is made. Log in with it.";
    settings.answer(Answer::AccountCreated(Err(made.to_owned())), NOW);
    assert_eq!(settings.account_form(), AccountForm::LogIn);
    assert_eq!(settings.account_note(), plain(made));
    assert_eq!(settings.account.email, "mia@example.com");
    assert!(settings.can_send_account());
    // Any other error stays with its form.
    settings.choose_account_form(AccountForm::Create);
    settings.send_account(password());
    settings.answer(Answer::AccountCreated(Err("no".to_owned())), NOW);
    assert_eq!(settings.account_form(), AccountForm::Create);
    assert_eq!(settings.account_note(), bad("no"));
}

#[test]
fn a_login_says_who_and_leaves_the_ocr_to_step_3() {
    let mut settings = page(nobody(remote()));
    let mut status = works();
    status.existing.pipeline = false;
    told(&mut settings, &status);
    settings.account.email = "mia@example.com".to_owned();
    settings.send_account(password());
    settings.know(remote());
    let done = LoggedIn {
        not_connected: Some("the server refused the password".to_owned()),
        ..logged_in(&remote())
    };
    settings.answer(Answer::LoggedIn(Ok(Box::new(done))), NOW);
    assert_eq!(settings.account_note(), fine("Logged in as mia."));
    assert_eq!(settings.steps()[1].state, State::Blocked, "no status yet");
    told(&mut settings, &status);
    assert_eq!(settings.steps()[1].state, State::Done);
    let row = settings.connect_row().unwrap();
    let why = "the server refused the password";
    assert_eq!((row.note.as_str(), row.tone), (why, Tone::Bad));
    assert_eq!(row.button, Some("Connect"));
    // The next save forgets it.
    settings.server.form.address = "http://192.168.1.30:19072".to_owned();
    settings.save_place();
    settings.leave_server();
    settings.answer(Answer::Place(Ok(None)), NOW);
    assert_eq!(settings.connect_row().unwrap().tone, Tone::Plain);

    // A problem of the Keychain belongs to step 2.
    let done = LoggedIn {
        keychain: Some("No Keychain.".to_owned()),
        ..logged_in(&local())
    };
    settings.answer(Answer::AccountCreated(Ok(Box::new(done))), NOW);
    let note = bad("Logged in as mia. No Keychain.");
    assert_eq!(settings.account_note(), note);
}

#[test]
fn another_mode_and_the_end_of_the_page_empty_the_form() {
    let mut settings = page(nobody(local()));
    settings.choose_account_form(AccountForm::Create);
    settings.name_account("berg".to_owned());
    settings.check_account(Typed::default());
    let before = settings.password_round();
    settings.know(nobody(local()));
    assert_eq!(settings.password_round(), before);
    settings.know(nobody(remote()));
    assert_ne!(settings.password_round(), before);
    settings.know(nobody(local()));
    assert_eq!(settings.account_form(), AccountForm::LogIn);
    assert_eq!(settings.account_name(), "");
    assert_eq!(settings.account_note().1, Tone::Plain);
    let before = settings.password_round();
    settings.closed();
    let closed = settings.password_round();
    assert_ne!(closed, before);
    settings.open(SettingsPage::Setup);
    let opened = settings.password_round();
    assert_ne!(opened, closed);
    settings.show(SettingsPage::Account);
    assert_ne!(settings.password_round(), opened);
}

// Step 3.

const YES: (&str, Mark) = ("Yes", Mark::Fine);
const UNKNOWN: (&str, Mark) = ("Not known yet", Mark::Off);

fn checks(settings: &Settings) -> Vec<(String, Mark)> {
    let rows = settings.connection_rows().into_iter();
    rows.map(|row| (row.value.unwrap(), row.mark.unwrap()))
        .collect()
}

fn owned(rows: &[(&str, Mark)]) -> Vec<(String, Mark)> {
    let rows = rows.iter();
    rows.map(|(text, mark)| ((*text).to_owned(), *mark))
        .collect()
}

#[test]
fn each_check_has_its_answer() {
    let no = ("No", Mark::Problem);
    let refused = ("No. Log in again.", Mark::Problem);
    for (connection, rows) in [
        (Connection::Reached, [YES, YES, YES]),
        (Connection::Refused, [YES, refused, UNKNOWN]),
        (Connection::Unreachable, [no, UNKNOWN, UNKNOWN]),
        (Connection::Failed, [no, UNKNOWN, UNKNOWN]),
        (Connection::Unknown, [UNKNOWN; 3]),
    ] {
        let mut settings = page(local());
        let mut status = works();
        status.connection = connection;
        told(&mut settings, &status);
        assert_eq!(checks(&settings), owned(&rows));
    }
    let settings = page(local());
    let titles: Vec<_> = settings
        .connection_rows()
        .into_iter()
        .map(|row| row.title)
        .collect();
    let all = ["The server answers", "The login works", "Write access"];
    assert_eq!(titles, all);
    let mut settings = page(local());
    settings.account.email.clear();
    settings.answer(Answer::LoggedOut(Ok(())), NOW);
    assert_eq!(checks(&settings)[2].0, "Not known yet");
}

#[test]
fn the_ocr_has_an_answer_and_a_way_to_connect() {
    let first = "The OCR on this Mac logs in to the server with your password.";
    let again = "The server no longer accepts the OCR's login. This happens after a password \
                 change. Enter the password to connect again.";
    let connect = Some((first, "Connect"));
    let retry = Some((again, "Connect again"));
    use Connection::{Reached, Unknown, Unreachable};
    for (connection, pipeline, refused, answer, button) in [
        (
            Reached,
            false,
            false,
            ("Not connected yet", Mark::Waits),
            connect,
        ),
        (
            Reached,
            false,
            true,
            ("Not connected yet", Mark::Waits),
            connect,
        ),
        (
            Unreachable,
            false,
            false,
            ("Not connected yet", Mark::Waits),
            connect,
        ),
        (Unknown, false, false, UNKNOWN, None),
        (
            Reached,
            true,
            true,
            ("No. Connect again.", Mark::Problem),
            retry,
        ),
        (
            Unknown,
            true,
            true,
            ("No. Connect again.", Mark::Problem),
            retry,
        ),
        (Reached, true, false, YES, None),
    ] {
        let mut settings = page(remote());
        let mut status = works();
        status.connection = connection;
        status.existing.pipeline = pipeline;
        status.ocr.token_refused = refused;
        told(&mut settings, &status);
        assert_eq!(checks(&settings)[3..], owned(&[answer]));
        let row = settings.connect_row();
        let shown = row
            .as_ref()
            .map(|row| (row.note.as_str(), row.button.unwrap()));
        assert_eq!(shown, button);
        // The server on this Mac needs none of it.
        let mut settings = page(local());
        told(&mut settings, &status);
        assert!(settings.connect_row().is_none());
        assert_eq!(checks(&settings).len(), 3);
    }
}

#[test]
fn the_row_says_what_came_of_the_last_try() {
    let mut settings = page(remote());
    let mut status = works();
    status.existing.pipeline = false;
    told(&mut settings, &status);
    assert_eq!(said(&settings.connect_ocr(password())), ["Connect"]);
    let no = OcrAnswer::Connected(Err("no".to_owned()));
    settings.answer(Answer::Ocr(no), NOW);
    let row = settings.connect_row().unwrap();
    assert_eq!((row.note.as_str(), row.tone), ("no", Tone::Bad));
    settings.connect_ocr(password());
    settings.answer(Answer::Ocr(OcrAnswer::Connected(Ok(()))), NOW);
    told(&mut settings, &works());
    let row = settings.connect_row().unwrap();
    let connected = "The OCR on this Mac is connected to the server.";
    assert_eq!((row.note.as_str(), row.tone), (connected, Tone::Fine));
    assert_eq!(row.button, None);
    // An error goes with the reason for it.
    let mut settings = page(remote());
    settings.connect_ocr(password());
    let no = OcrAnswer::Connected(Err("no".to_owned()));
    settings.answer(Answer::Ocr(no), NOW);
    assert!(settings.connect_row().is_none());
}

#[test]
fn check_again_says_that_it_did() {
    let mut settings = page(local());
    let note = "Notedown checks the server and the OCR now.";
    assert_eq!(settings.check_note(), (note, Tone::Plain));
    let asks = settings.check_again();
    assert_eq!(said(&asks), ["CheckAgain"]);
    // The status that comes first can be from before it.
    assert_eq!(settings.check_note(), ("Checking...", Tone::Plain));
    told(&mut settings, &works());
    assert_eq!(settings.check_note(), ("Checking...", Tone::Plain));
    assert!(settings.is_checking());
    assert_eq!(said(&settings.check_again()), NOTHING, "one at a time");
    settings.answer(Answer::CheckedAgain(Ok(())), NOW);
    assert!(!settings.is_checking());
    let new = "Checked. The answers above are new.";
    assert_eq!(settings.check_note(), (new, Tone::Plain));
    settings.answer(asks[0].lost(), NOW);
    assert_eq!(settings.check_note(), (DID_NOT, Tone::Bad));
    settings.check_again();
    assert_eq!(settings.check_note(), ("Checking...", Tone::Plain));
    // The page can close while it runs. The next one does not hear of it.
    settings.open(SettingsPage::Setup);
    assert!(settings.is_checking());
    settings.open(SettingsPage::General);
    settings.answer(Answer::CheckedAgain(Ok(())), NOW);
    settings.open(SettingsPage::Setup);
    assert_eq!(settings.check_note(), (note, Tone::Plain));
}

/// The same row on the page OCR, which cannot connect for the first time.
#[test]
fn the_page_ocr_only_connects_again() {
    let mut status = works();
    status.existing.pipeline = false;
    let words = notedown_app_model::settings::Words::new(Some(&status), &remote(), NOW, &Utc);
    let settings = page(remote());
    assert!(settings.connect_note(words.ocr.as_ref()).is_none());
}

// Step 5.

fn import_job(settings: &mut Settings, asks: &[Ask]) {
    for ask in asks {
        if let Ask::Import(Command::Run(turn, _)) = ask {
            settings.answer(Answer::Import(Reply::Began(*turn, Ok(()))), NOW);
        }
    }
}

#[test]
fn the_import_shows_when_the_earlier_steps_are_done() {
    let rows = |settings: &Settings| {
        let view = settings.import_view(&Utc)?;
        Some(
            view.rows
                .into_iter()
                .map(|row| row.title)
                .collect::<Vec<_>>(),
        )
    };
    let mut settings = page(local());
    assert!(rows(&settings).is_some());
    let mut off = works();
    off.server.state = Some(ChildState::Stopped);
    told(&mut settings, &off);
    assert_eq!(rows(&settings), None);
    // What is not there cannot be pressed.
    settings.type_backup_address("http://192.168.1.50:8089".to_owned());
    assert_eq!(
        said(&settings.press_import(Press::MakeBackup, NOW)),
        NOTHING
    );
    told(&mut settings, &works());
    let asks = settings.press_import(Press::MakeBackup, NOW);
    assert_eq!(said(&asks), ["Backup"]);
    import_job(&mut settings, &asks);
    // A job that runs shows also without the server.
    told(&mut settings, &off);
    assert_eq!(rows(&settings).unwrap(), ["Backing up"]);
    // Its result stays, with the way to the server.
    let failed = JobEvent::Failed {
        kind: JobKind::Backup,
        text: "no".to_owned(),
    };
    assert_eq!(said(&settings.hear_job(failed, NOW)), ["ReadFolder"]);
    let last = rows(&settings).unwrap().pop();
    assert_eq!(last.as_deref(), Some("Server"));
    let view = settings.import_view(&Utc).unwrap();
    let row = view.rows.last().unwrap();
    assert_eq!(
        (row.note.as_str(), row.tone),
        ("Press Start in step 1.", Tone::Bad)
    );
    let mut starts = works();
    starts.connection = Connection::Unreachable;
    for state in [ChildState::Starting, running()] {
        starts.server.state = Some(state);
        told(&mut settings, &starts);
        let last = rows(&settings).unwrap().pop();
        assert_ne!(last.as_deref(), Some("Server"));
    }
}

#[test]
fn another_machine_has_only_its_instructions() {
    let mut settings = page(remote());
    let view = settings.import_view(&Utc).unwrap();
    assert_eq!(view.rows.len(), 1);
    let mut status = works();
    status.connection = Connection::Unreachable;
    told(&mut settings, &status);
    assert!(settings.import_view(&Utc).is_none());
}

#[test]
fn the_two_dialogs_answer_the_import_and_not_the_form() {
    let mut settings = page(local());
    let asks = settings.press_import(Press::ChooseFolder, NOW);
    assert_eq!(said(&asks), ["ChooseBackup"]);
    settings.answer(Answer::BackupFolder("/Users/mia/new".into()), NOW);
    assert_eq!(settings.server.form.folder, DATA);
    let view = settings.import_view(&Utc).unwrap();
    assert!(view.texts().any(|text| text == "~/new"));
    // And the other way round.
    settings.answer(Answer::Folder("/Users/mia/data".into()), NOW);
    let view = settings.import_view(&Utc).unwrap();
    assert!(view.texts().any(|text| text == "~/new"));

    let mut status = works();
    status.account = Some(Imported {
        imported: Some(true),
        app_data_imported: Some(false),
    });
    told(&mut settings, &status);
    let asks = settings.press_import(Press::ChooseSnbak, NOW);
    assert_eq!(said(&asks), ["ChooseSnbak"]);
    let file = PathBuf::from("/Users/mia/a.snbak");
    let asks = settings.answer(Answer::SnbakFile(file.clone()), NOW);
    assert!(matches!(&asks[..], [Ask::Import(Command::UseSnbak(_, chosen))] if *chosen == file));
}

/// The clock can make a backup too old, but only somebody who sees the page needs that.
#[test]
fn the_clock_of_the_import_runs_only_on_its_page() {
    let mut config = local();
    config.setup.backup_dir = Some("/Users/mia/backup".into());
    let mut settings = Settings::new(config, PROGRAM.to_owned());
    told(&mut settings, &works());
    let asks = settings.open(SettingsPage::Setup);
    let Some(Ask::Import(Command::ReadFolder(number))) = asks
        .iter()
        .find(|ask| matches!(ask, Ask::Import(Command::ReadFolder(_))))
    else {
        panic!();
    };
    let holds = complete(NOW - 23 * HOUR);
    let read = Reply::Folder(*number, Ok(Some(("/Users/mia/backup".into(), holds))));
    settings.answer(Answer::Import(read), NOW);
    assert_eq!(settings.import().stage(), Stage::Review);
    assert_eq!(settings.next_ms(NOW, &Utc), Some(30_000));
    settings.tick(NOW + HOUR + 1);
    assert_eq!(settings.import().stage(), Stage::TooOld);
    assert_eq!(settings.next_ms(NOW, &Utc), None);
    settings.tick(NOW);
    settings.show(SettingsPage::About);
    assert_eq!(settings.next_ms(NOW, &Utc), None);
    settings.tick(NOW + HOUR + 1);
    assert_eq!(settings.import().stage(), Stage::Review);
    // A press looks at the clock itself.
    settings.press_import(Press::Check, NOW + HOUR + 1);
    assert_eq!(settings.import().job(), None);
}

/// It goes on by itself without the page, once the page was there.
#[test]
fn a_job_goes_on_without_the_page() {
    let mut settings = page(local());
    settings.type_backup_address("http://192.168.1.50:8089".to_owned());
    let asks = settings.press_import(Press::MakeBackup, NOW);
    import_job(&mut settings, &asks);
    settings.closed();
    let ends = done(
        JobKind::Backup,
        true,
        serde_json::json!({"errors": []}),
        None,
    );
    let asks = settings.hear_job(ends, NOW);
    let [Ask::Import(Command::ReadFolder(number))] = asks[..] else {
        panic!("{asks:?}");
    };
    let read = Ok(Some(("/Users/mia/backup".into(), complete(NOW))));
    let asks = settings.answer(Answer::Import(Reply::Folder(number, read)), NOW);
    assert_eq!(said(&asks), ["CheckBackup"]);

    // Nobody opened it: a job of somebody else is none of the settings.
    let mut settings = open(local(), SettingsPage::General);
    let ends = done(
        JobKind::Backup,
        true,
        serde_json::json!({"errors": []}),
        None,
    );
    assert_eq!(said(&settings.hear_job(ends, NOW)), NOTHING);
    let empty = Reply::Folder(1, Ok(Some(("/x".into(), BackupFolder::Empty))));
    assert_eq!(said(&settings.answer(Answer::Import(empty), NOW)), NOTHING);
}

// Step 6.

fn synced(config: AppConfig, key: &str, checked: Option<SyncCheck>, seen: bool) -> AppConfig {
    let mut config = config;
    config.setup.sync_mark = Some(SyncMark {
        key: key.to_owned(),
        seq: 1,
        at_ms: NOW,
        sync_at_mark: None,
    });
    config.setup.sync_checked = checked;
    config.setup.sync_acknowledged = seen;
    config
}

fn check(files: u64, folders: u64, digests: Option<u64>, cannot_tell: bool) -> SyncCheck {
    SyncCheck {
        files,
        folders,
        digests,
        cannot_tell,
    }
}

const HERE: &str = "local|mia";
const THERE: &str = "http://192.168.1.20:19072|mia";

#[test]
fn a_clean_first_sync_turns_auto_sync_on() {
    let said = |config| Settings::new(config, PROGRAM.to_owned()).first_sync();
    let line =
        "The first sync worked. Nothing was deleted. Now turn Auto Sync on, on the Supernote.";
    let clean = said(synced(
        local(),
        HERE,
        Some(check(0, 0, Some(0), false)),
        false,
    ));
    assert_eq!((clean.note, clean.banner.len()), (Some(fine(line)), 0));
    let clean = said(synced(
        remote(),
        THERE,
        Some(check(0, 0, None, false)),
        false,
    ));
    let digests = "Deleted digests are not checked for a server on another machine.";
    assert_eq!(clean.note, Some(fine(&format!("{line} {digests}"))));
    // Not checked yet, or for somebody else.
    for config in [
        synced(local(), HERE, None, false),
        synced(local(), "local|ben", Some(check(1, 0, None, false)), false),
        local(),
    ] {
        let none = said(config);
        assert!(none.note.is_none() && none.banner.is_empty());
    }
}

#[test]
fn deletes_are_said_until_somebody_saw_them() {
    let banner = |config: AppConfig, key, checked| {
        let config = synced(config, key, Some(checked), false);
        let sync = Settings::new(config, PROGRAM.to_owned()).first_sync();
        assert!(sync.note.is_none());
        sync.banner.join("|").replace('\u{a0}', " ")
    };
    let bin = "on the server. They are in the recycle bin.";
    let digests = "Deleted digests are not checked for a server on another machine.";
    assert_eq!(
        banner(local(), HERE, check(3, 1, Some(2), false)),
        format!("The Supernote deleted 3 files {bin}|It also deleted 1 folder and 2 digests.")
    );
    assert_eq!(
        banner(remote(), THERE, check(3, 0, None, false)),
        format!("The Supernote deleted 3 files {bin}|{digests}")
    );
    assert_eq!(
        banner(local(), HERE, check(0, 2, Some(0), false)),
        format!("The Supernote deleted 2 folders {bin}")
    );
    let cannot = "Notedown cannot tell what the first sync changed. Check the recycle bin.";
    assert_eq!(banner(remote(), THERE, check(0, 0, None, true)), cannot);
    assert_eq!(banner(local(), HERE, check(2, 0, Some(0), true)), cannot);
    for checked in [check(3, 1, Some(2), false), check(0, 0, None, true)] {
        let config = synced(local(), HERE, Some(checked), true);
        let sync = Settings::new(config, PROGRAM.to_owned()).first_sync();
        let next = "Now turn Auto Sync on, on the Supernote.";
        assert_eq!((sync.note, sync.banner.len()), (Some(fine(next)), 0));
    }
}

#[test]
fn step_6_says_what_to_do_on_the_supernote() {
    let notes = |settings: &Settings| {
        let rows = settings.device_rows().into_iter();
        rows.map(|row| format!("{}: {}", row.title, row.note.unwrap()))
            .collect::<Vec<_>>()
    };
    let mut settings = page(local());
    let private = "Private Cloud: Open Private Cloud and enter the address of the server from \
                   step 1.";
    assert_eq!(
        notes(&settings),
        [
            "Ratta's cloud: On the Supernote, log out of Ratta's cloud and choose \"Retain \
             locally\".",
            private,
            "Log in: Log in with the e-mail and the password from step 2.",
            "Folders: Select the folders Note, Document, MyStyle, EXPORT, SCREENSHOT and INBOX.",
            "Auto Sync: Leave Auto Sync off for now.",
            "Sync: Sync once by hand.",
        ]
    );
    settings.know_address(crate::common::address::wifi());
    let url = settings.address.part().url.clone().unwrap();
    let there =
        format!("Private Cloud: Open Private Cloud and enter the address from step 1: {url}");
    assert_eq!(notes(&settings)[1], there);
    assert_eq!(notes(&page(remote()))[1], private);

    // Everything is done.
    let config = synced(local(), HERE, Some(check(0, 0, Some(0), false)), false);
    let mut settings = page(config);
    let mut status = works();
    status.account = Some(Imported {
        imported: Some(true),
        app_data_imported: Some(true),
    });
    told(&mut settings, &status);
    assert_eq!(settings.steps()[5].state, State::Done);
    assert_eq!(notes(&settings), NOTHING);

    // The first sync deleted something: it is connected all the same, also before somebody looked.
    let deleted = synced(local(), HERE, Some(check(3, 0, Some(0), false)), false);
    let mut settings = page(deleted);
    told(&mut settings, &status);
    assert_eq!(settings.steps()[5].state, State::Todo);
    assert_eq!(notes(&settings), NOTHING);

    // Imported without the app, so nothing was checked, and nobody said yet what comes next.
    let mut settings = page(local());
    status.device.last_sync_ms = Some(NOW - HOUR);
    told(&mut settings, &status);
    assert_eq!(settings.steps()[5].state, State::Done);
    let next = "Auto Sync: Turn Auto Sync on, on the Supernote.";
    assert_eq!(notes(&settings), [next]);
}

/// Each place has its own accounts and passwords, also when the server runs where it did.
#[test]
fn another_place_empties_the_form_in_the_same_mode() {
    let other_folder = |mut config: AppConfig| {
        config.data_dir = "/Users/mia/garden".into();
        config
    };
    let other_address = |mut config: AppConfig| {
        config.server_url = Some("http://192.168.1.30:19072".to_owned());
        config
    };
    for (before, after) in [
        (local(), other_folder(nobody(local()))),
        (remote(), other_address(nobody(remote()))),
    ] {
        let mut settings = page(before.clone());
        settings.send_account(password());
        settings.answer(Answer::LoggedIn(Ok(Box::new(logged_in(&before)))), NOW);
        settings.choose_account_form(AccountForm::Create);
        settings.name_account("berg".to_owned());
        settings.answer(Answer::CheckedAgain(Ok(())), NOW);
        settings.answer(Answer::FirstSyncSeen(Err("no".to_owned())), NOW);
        let round = settings.password_round();
        settings.know(after);
        assert_ne!(settings.password_round(), round);
        assert_eq!(settings.account_form(), AccountForm::LogIn);
        let (note, tone) = settings.account_note();
        assert!(tone == Tone::Plain && !note.contains("Logged in"), "{note}");
        assert!(!settings.login_note().0.contains("Logged in"));
        assert!(settings.check_note().0.starts_with("Notedown checks"));
        assert_eq!(settings.sync_problem(), None);
        settings.choose_account_form(AccountForm::Create);
        settings.account.email = "mia@example.com".to_owned();
        assert_eq!(settings.account_name(), "mia");
    }
}

/// The OCR has a login for each server.
#[test]
fn another_address_forgets_that_the_ocr_connected() {
    let mut away = nobody(remote());
    away.server_url = Some("http://192.168.1.30:19072".to_owned());
    let mut status = works();
    status.existing.pipeline = false;
    let note = |settings: &mut Settings| {
        settings.know(away.clone());
        told(settings, &status);
        settings.connect_row().unwrap()
    };
    let first = "The OCR on this Mac logs in to the server with your password.";
    let connected = || Answer::Ocr(OcrAnswer::Connected(Ok(())));

    let mut settings = page(remote());
    settings.connect_ocr(password());
    settings.answer(connected(), NOW);
    assert_eq!(note(&mut settings).note, first);

    // Its answer can come after the change.
    let mut settings = page(remote());
    settings.connect_ocr(password());
    settings.know(away.clone());
    settings.answer(connected(), NOW);
    assert_eq!(note(&mut settings).note, first);
    // The next one counts again.
    settings.connect_ocr(password());
    settings.answer(connected(), NOW);
    assert_eq!(settings.connect_row().unwrap().tone, Tone::Fine);
}

/// The config can change without the button "Save" of this window.
#[test]
fn another_address_forgets_why_the_ocr_did_not_connect() {
    let mut settings = page(nobody(remote()));
    settings.account.email = "mia@example.com".to_owned();
    settings.send_account(password());
    let mut done = logged_in(&remote());
    done.not_connected = Some("The OCR did not answer.".to_owned());
    settings.know(remote());
    settings.answer(Answer::LoggedIn(Ok(Box::new(done))), NOW);
    let mut status = works();
    status.existing.pipeline = false;
    told(&mut settings, &status);
    let note = |settings: &Settings| settings.connect_row().unwrap().note;
    assert!(note(&settings).contains("did not answer"));

    let mut away = remote();
    away.server_url = Some("http://192.168.1.30:19072".to_owned());
    settings.know(away);
    told(&mut settings, &status);
    let first = "The OCR on this Mac logs in to the server with your password.";
    assert_eq!(note(&settings), first);
}

/// The pages that keep a typed password empty their field with it.
#[test]
fn only_another_place_begins_another_round() {
    let mut settings = page(local());
    let mut round = settings.place_round();
    settings.know(nobody(local()));
    assert_eq!(settings.place_round(), round);
    let mut folder = local();
    folder.data_dir = "/x".into();
    let mut address = remote();
    address.server_url = Some("http://192.168.1.30:19072".to_owned());
    for config in [folder, remote(), address] {
        settings.know(config);
        assert_ne!(settings.place_round(), round);
        round = settings.place_round();
    }
}

/// The login would go to one of two places.
#[test]
fn nobody_logs_in_while_the_place_is_saved() {
    let mut settings = page(nobody(local()));
    settings.account.email = "mia@example.com".to_owned();
    assert!(settings.can_send_account() && settings.can_log_in(true));
    settings.server.form.folder = "/x".to_owned();
    assert_eq!(said(&settings.save_place()), ["SetPlace"]);
    assert!(!settings.can_send_account() && !settings.can_log_in(true));
    assert_eq!(said(&settings.send_account(password())), NOTHING);
    assert_eq!(said(&settings.log_in(password())), NOTHING);
    settings.answer(Answer::Place(Ok(None)), NOW);
    assert!(settings.can_send_account());
    assert_eq!(said(&settings.send_account(password())), ["LogIn"]);
}

/// A password that is sent to nobody is lost, so nothing can be sent while an earlier step is to do.
#[test]
fn a_step_that_waits_sends_nothing() {
    let why = "Do the steps above first.";
    let mut settings = page(nobody(local()));
    settings.account.email = "mia@example.com".to_owned();
    let note =
        |settings: &Settings, text, tone| settings.waiting_note(StepId::Account, (text, tone));
    assert_eq!(settings.waits(StepId::Account), None);
    assert_eq!(note(&settings, "It is so.", Tone::Fine), fine("It is so."));
    let mut now = works();
    now.server.state = Some(ChildState::Stopped);
    // The one that runs goes on.
    let asks = settings.send_account(password());
    told(&mut settings, &now);
    assert_eq!(
        note(&settings, "Logging in.", Tone::Plain),
        plain("Logging in.")
    );
    settings.answer(asks[0].lost(), NOW);
    assert_eq!(settings.waits(StepId::Account), Some(why));
    assert_eq!(note(&settings, "It is so.", Tone::Plain), plain(why));
    assert_eq!(
        note(&settings, "No answer.", Tone::Bad),
        bad("No answer. Do the steps above first.")
    );
    assert!(!settings.can_send_account());
    assert_eq!(said(&settings.send_account(password())), NOTHING);
}

/// Why the OCR did not connect belongs to the login before.
#[test]
fn a_new_login_forgets_why_the_ocr_did_not_connect() {
    let mut settings = page(remote());
    let mut status = works();
    status.existing.pipeline = false;
    told(&mut settings, &status);
    let done = LoggedIn {
        not_connected: Some("The OCR did not answer.".to_owned()),
        ..logged_in(&remote())
    };
    settings.answer(Answer::LoggedIn(Ok(Box::new(done))), NOW);
    assert_eq!(settings.connect_row().unwrap().tone, Tone::Bad);
    assert_eq!(said(&settings.send_account(password())), ["LogIn"]);
    assert_eq!(settings.connect_row().unwrap().tone, Tone::Plain);
    settings.answer(Answer::LoggedIn(Err("no".to_owned())), NOW);
    assert_eq!(settings.connect_row().unwrap().tone, Tone::Plain);
}

/// What somebody typed and did not send yet keeps its step open.
#[test]
fn a_changed_form_is_known() {
    let mut settings = page(local());
    let changed = |settings: &Settings| StepId::ALL.map(|step| settings.has_changed_form(step));
    assert_eq!(changed(&settings), [false; 7]);
    settings.server.form.folder.push_str("-garden");
    settings.account.email = "ben@example.com".to_owned();
    settings.type_backup_address("http://192".to_owned());
    let three = [true, true, false, false, true, false, false];
    assert_eq!(changed(&settings), three);
    settings.server.form = notedown_app_model::settings::server::ServerForm::of(&local());
    settings.account.email = local().email.unwrap().to_uppercase() + " ";
    settings.type_backup_address("  ".to_owned());
    assert_eq!(changed(&settings), [false; 7]);
}

/// The server is away for a moment. The field stays for who types in it, but nothing begins.
#[test]
fn a_held_import_waits_with_its_text() {
    let mut settings = page(local());
    settings.type_backup_address("http://192.168.1.50:8089".to_owned());
    let mut off = works();
    off.server.state = Some(ChildState::Stopped);
    told(&mut settings, &off);
    assert!(settings.import_view(&Utc).is_none());
    let view = settings.held_import_view(&Utc).unwrap();
    assert_eq!(settings.import().address(), "http://192.168.1.50:8089");
    assert_eq!(view.rows[0].title, "Supernote address");
    let wait = "Do the steps above first.";
    assert_eq!(view.rows[2].note, wait);
    assert!(!view.offers(Press::MakeBackup) && !view.offers(Press::ChooseFolder));
    assert_ne!(view.rows[1].note, wait, "the folder is still said");
}

#[test]
fn seen_deletes_are_saved() {
    let mut settings = page(local());
    let asks = settings.see_first_sync();
    assert_eq!(said(&asks), ["SeeFirstSync"]);
    settings.answer(asks[0].lost(), NOW);
    assert_eq!(settings.sync_problem().as_deref(), Some(DID_NOT));
    settings.see_first_sync();
    assert_eq!(settings.sync_problem(), None);
}

/// The names of the page OCR for its asks hold for the setup as well.
#[test]
fn a_download_that_ends_is_read_again_here_too() {
    use notedown_app_core::model::ModelEvent;
    let failed = || ModelEvent::Failed {
        text: "no".to_owned(),
    };
    let mut settings = page(local());
    let on_setup = said(&settings.hear_model(failed()));
    let mut settings = open(local(), SettingsPage::Ocr);
    assert_eq!(on_setup, said(&settings.hear_model(failed())));
    assert!(matches!(
        settings.connect_ocr(password())[..],
        [Ask::Ocr(OcrAsk::Connect(_))]
    ));
}

// What the review of the first version found.

/// Also the field with the password for the second time.
#[test]
fn both_passwords_go_after_each_answer() {
    let mut settings = page(nobody(local()));
    settings.account.email = "mia@example.com".to_owned();
    for form in AccountForm::ALL {
        settings.choose_account_form(form);
        for ends_well in [false, true] {
            let before = settings.password_round();
            let asks = settings.send_account(password());
            assert_eq!(settings.password_round(), before);
            let answer = match (ends_well, form) {
                (false, _) => asks[0].lost(),
                (_, AccountForm::LogIn) => Answer::LoggedIn(Ok(Box::new(logged_in(&local())))),
                _ => Answer::AccountCreated(Ok(Box::new(logged_in(&local())))),
            };
            settings.answer(answer, NOW);
            assert_ne!(settings.password_round(), before);
        }
    }
}

/// It began before the login, and ends after it.
#[test]
fn a_status_of_the_last_account_is_not_taken() {
    let mut settings = page(local());
    let mut late = works();
    late.subject = Subject::of(&local());
    let mut ben = local();
    ben.account = Some("ben".to_owned());
    settings.know(ben.clone());
    late.device.last_sync_ms = Some(NOW);
    assert_eq!(said(&settings.know_status(&late, NOW)), NOTHING);
    assert_ne!(settings.steps()[2].state, State::Done);
    let mut right = works();
    right.subject = Subject::of(&ben);
    settings.know_status(&right, NOW);
    let read = settings.open(SettingsPage::Setup);
    let folder = read.iter().find_map(|ask| match ask {
        Ask::Import(Command::ReadFolder(number)) => Some(*number),
        _ => None,
    });
    let made = Reply::Folder(
        folder.unwrap(),
        Ok(Some(("/b".into(), complete(NOW - HOUR)))),
    );
    settings.answer(Answer::Import(made), NOW);
    assert_eq!(
        settings.import().stage(),
        Stage::Review,
        "that sync was of somebody else"
    );
}

#[test]
fn a_found_address_says_no_password() {
    let url = "http://mia:geheim@192.168.1.20:19072";
    let mut settings = page_with(AppConfig::default(), &[ocr_in(DATA, Some(url))]);
    let note = settings.found_folders()[0].note.clone();
    assert!(note.contains("http://192.168.1.20:19072"), "{note}");
    let asks = settings.use_folder(0);
    let [Ask::SetPlace(place)] = &asks[..] else {
        panic!("{asks:?}");
    };
    assert_eq!(place.address.as_deref(), Some(URL));
    let form = &settings.server.form;
    assert!(!note.contains("geheim") && !form.address.contains("geheim"));
    // The same for an address that an old version saved, which is still the same place.
    let mut config = remote();
    config.server_url = Some(url.to_owned());
    let settings = page_with(config, &[ocr_in(DATA, Some(url))]);
    assert_eq!(settings.server.form.address, URL);
    assert!(!settings.can_save() && settings.found_folders()[0].is_used);
    let rows = settings.account_rows();
    assert!(rows.iter().any(|(_, text)| text == URL));
    let part = settings.address.part();
    assert_eq!(part.url.as_deref(), Some(URL));
}

/// A folder from the dialog is taken as it is. Blanks that somebody typed are none of its name.
#[test]
fn a_picked_folder_keeps_the_blank_at_its_end() {
    let mut settings = page(AppConfig::default());
    settings.answer(Answer::Folder("/Users/mia/notes ".into()), NOW);
    let asks = settings.save_place();
    let [Ask::SetPlace(place)] = &asks[..] else {
        panic!("{asks:?}");
    };
    assert_eq!(place.folder, "/Users/mia/notes ");
    let mut saved = local();
    saved.data_dir = "/Users/mia/notes ".into();
    let mut settings = page(saved);
    assert!(!settings.can_save(), "it is what is saved");
    settings.server.form.folder = "/Users/mia/other ".to_owned();
    assert_eq!(settings.server.form.place().folder, "/Users/mia/other");
}

/// It would be a new folder with a blank in its name, and the login would go.
#[test]
fn a_typed_blank_at_the_end_is_no_other_folder() {
    let mut settings = page(local());
    let folder = local().data_dir.display().to_string();
    settings.server.form.folder = format!(" {folder} ");
    assert!(!settings.can_save());
    assert!(settings.save_place().is_empty());
    assert!(!settings.server.asks());
}

/// The folder was saved, so a later save that fails does not bring the old form back.
#[test]
fn a_used_folder_stays_after_it_was_saved() {
    let mut settings = page_with(AppConfig::default(), &[server_in(DATA, &["mia"])]);
    settings.use_folder(0);
    settings.know(nobody(local()));
    settings.answer(Answer::Place(Ok(None)), NOW);
    settings.server.form.folder = "/Users/mia/typed".to_owned();
    let asks = settings.save_place();
    settings.answer(asks[0].lost(), NOW);
    assert_eq!(settings.server.form.folder, "/Users/mia/typed");
}

#[test]
fn a_new_place_forgets_why_the_ocr_did_not_connect() {
    let mut settings = page(nobody(remote()));
    let mut done = logged_in(&remote());
    done.not_connected = Some("The OCR did not answer.".to_owned());
    settings.know(remote());
    let mut status = works();
    status.existing.pipeline = false;
    told(&mut settings, &status);
    settings.answer(Answer::LoggedIn(Ok(Box::new(done))), NOW);
    let note = |settings: &Settings| settings.connect_row().map(|row| row.note);
    assert_eq!(note(&settings).as_deref(), Some("The OCR did not answer."));
    settings.answer(Answer::Place(Ok(None)), NOW);
    assert_ne!(note(&settings).as_deref(), Some("The OCR did not answer."));
}

#[test]
fn an_old_look_for_folders_does_not_count() {
    let mut settings = page(AppConfig::default());
    let find = |asks: Vec<Ask>| {
        asks.iter().find_map(|ask| match ask {
            Ask::Find(number) => Some(*number),
            _ => None,
        })
    };
    let old = find(settings.open(SettingsPage::Setup)).unwrap();
    let new = find(settings.open(SettingsPage::Setup)).unwrap();
    let found = |names: &[&str]| Found {
        home: None,
        folders: vec![server_in(DATA, names)],
    };
    settings.answer(Answer::Found(new, found(&["mia"])), NOW);
    settings.answer(Answer::Found(old, found(&["ben"])), NOW);
    assert!(settings.found_folders()[0].note.contains("the account mia"));
}

/// The server elsewhere counts them, but the app does not check them there.
#[test]
fn digests_of_another_machine_are_never_said_to_be_checked() {
    for (files, digests) in [(0, Some(0)), (2, Some(1))] {
        let checked = check(files, 0, digests, false);
        let settings = page(synced(remote(), THERE, Some(checked), false));
        let said = settings.first_sync();
        let mut lines = said
            .banner
            .into_iter()
            .chain(said.note.map(|(note, _)| note));
        let not_counted = "Deleted digests are not checked for a server on another machine.";
        assert!(lines.any(|line| line.ends_with(not_counted)));
    }
}
