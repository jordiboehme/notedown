//! The page Setup with the shell around it: a new Mac from nothing to its first sync, an import that goes
//! wrong, and in which order the answers and the events come.

use notedown_app_core::config::{AppConfig, Mode, SyncCheck};
use notedown_app_core::import_job::{JobEvent, JobKind, JobProgress, RESTARTING, SERVER_IN_USE};
use notedown_app_core::login::Password;
use notedown_app_core::process::ChildKind;
use notedown_app_core::status::{Connection, Subject};
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::panel::Mark;
use notedown_app_model::place::At;
use notedown_app_model::settings::checklist::{State as Is, StepId};
use notedown_app_model::settings::import_flow::{Press, Stage};
use notedown_app_model::settings::server::Where;
use notedown_app_model::settings::setup::{AccountForm, Typed};
use notedown_app_model::settings::{Settings, Tone};
use serde_json::json;

use super::settings::HOUR;
use super::*;
use crate::fake::setup::{digests, done, plan, progress};
use crate::settings::Action as Asks;
use crate::shell::told::Told;

const SUPERNOTE: &str = "http://192.168.1.21:8089";
const MB: u64 = 1_000_000;

fn backed_up() -> JobEvent {
    done(JobKind::Backup, json!({"errors": [], "stale": []}))
}

fn failed(kind: JobKind, why: &str) -> JobEvent {
    JobEvent::Failed {
        kind,
        text: why.to_owned(),
    }
}

fn copied(files: u64) -> JobEvent {
    JobEvent::Progress(JobProgress {
        files: Some(files),
        bytes: Some(files * MB),
        ..progress(JobKind::Backup)
    })
}

impl Rig {
    /// The core tells the shell what happens, as the real one does.
    fn connected(self) -> Self {
        let told = Told::new(self.ctx.clone(), self.events.clone(), self.inbox.clone());
        self.core.tells(told);
        self
    }

    /// A Mac that never had Notedown, with the page open that the first start opens.
    fn on_a_new_mac() -> Self {
        let mut rig = Self::new().connected();
        rig.core.is_fresh();
        rig.say(Message::Bound);
        rig.say(Message::ConfigChanged);
        rig.core.knows(|_| {});
        rig.say(Message::FirstStart);
        rig.hears();
        rig.did();
        rig
    }

    /// One that is logged in to its own server, with nothing imported.
    fn before_the_import() -> Self {
        let mut rig = Self::on_a_new_mac();
        rig.picks_this_mac();
        rig.makes_an_account();
        rig.core.calls();
        rig
    }

    /// Takes what is there, until every question has its answer.
    fn hears(&mut self) {
        loop {
            let messages = self.inbox.take();
            if messages.is_empty() {
                break;
            }
            messages.into_iter().for_each(|one| self.say(one));
        }
        self.settles();
    }

    fn picks_this_mac(&mut self) {
        self.state.pages.choose_where(Where::Here);
        self.press(Settings::save_place);
        self.hears();
        self.core.knows(|_| {});
        self.hears();
    }

    fn makes_an_account(&mut self) {
        self.state.pages.choose_account_form(AccountForm::Create);
        self.state.pages.account.email = "Garden.Bench@example.org".to_owned();
        assert!(self.state.pages.check_account(Typed {
            has_password: true,
            is_one_line: true,
            is_same: true,
        }));
        self.press(|pages| pages.send_account(Password::new("secret")));
        self.hears();
        // The library of the new account is there.
        self.say(Message::Bound);
        self.core.knows(|_| {});
        self.hears();
    }

    fn presses(&mut self, press: Press) {
        let now = self.world.now_ms;
        self.press(|pages| pages.press_import(press, now));
        self.settles();
    }

    fn job(&mut self, event: JobEvent) {
        self.core.job_says(event);
        self.hears();
    }

    fn stage(&self) -> Stage {
        self.pages().import().stage()
    }

    fn step(&self, id: StepId) -> (Is, String) {
        let step = self.pages().steps().into_iter().find(|step| step.id == id);
        let step = step.unwrap();
        (step.state, step.line)
    }

    fn states(&self) -> [Is; 7] {
        self.pages().steps().map(|step| step.state)
    }

    fn makes_a_backup(&mut self) {
        self.state.pages.type_backup_address(SUPERNOTE.to_owned());
        self.presses(Press::MakeBackup);
        assert_eq!(self.stage(), Stage::BackingUp);
    }
}

#[test]
fn a_new_mac_gets_to_its_first_sync() {
    use Is::{Blocked, Done, Optional, Todo};
    let mut rig = Rig::on_a_new_mac();
    assert_eq!(rig.pages().page(), SettingsPage::Setup);
    assert_eq!(rig.pages().first_step(), Some(StepId::Server));
    let blocked = [Todo, Blocked, Blocked, Todo, Blocked, Blocked, Optional];
    assert_eq!(rig.states(), blocked);

    // Another folder than the one that is offered.
    rig.state.pages.choose_where(Where::Here);
    rig.press(|pages| pages.choose_folder());
    let dialog = rig.dialog();
    let folder = rig.folder.path().join("home/garden");
    rig.say(Message::Picked(dialog.number, vec![folder.clone()]));
    rig.picks_this_mac();
    assert_eq!(rig.state.engine.config().data_dir, folder);
    assert_eq!(rig.states()[..2], [Done, Todo]);
    let at_login = "Start at login is on, so the Supernote can always sync.";
    assert_eq!(rig.pages().at_login_note(), Some(at_login));

    // The server stopped, and starts again.
    rig.core
        .knows(|status| status.server.state = Some(ChildState::Stopped));
    rig.hears();
    assert_eq!(rig.states()[0], Todo);
    rig.press(Settings::start_server);
    rig.hears();
    assert!(rig.core.calls().contains(&"start".to_owned()));
    rig.core.knows(|status| {
        status.server.state = Some(ChildState::Running {
            pid: 7,
            since_ms: 1,
        });
    });
    rig.hears();

    rig.makes_an_account();
    let calls = rig.core.calls();
    let account = "create account garden-bench Garden.Bench@example.org";
    assert!(calls.contains(&account.to_owned()), "{calls:?}");
    assert_eq!(rig.states()[..3], [Done, Done, Done]);

    rig.press(Settings::check_again);
    assert_eq!(rig.pages().check_note().0, "Checking...");
    rig.hears();
    let checked = "Checked. The answers above are new.";
    assert_eq!(rig.pages().check_note(), (checked, Tone::Plain));

    rig.press(Settings::download_model);
    rig.hears();
    assert_eq!(rig.states()[3], Is::Working);
    rig.core.has_model();
    rig.hears();
    assert_eq!(rig.states()[3], Done);

    rig.makes_a_backup();
    rig.job(copied(12));
    assert_eq!(rig.step(StepId::Import).0, Is::Working);
    rig.job(backed_up());
    // The check begins by itself.
    rig.job(done(JobKind::ImportDryRun, plan(120, 0)));
    assert_eq!(rig.stage(), Stage::Review);
    rig.presses(Press::Import);
    rig.job(done(JobKind::Import, json!({})));
    assert_eq!(rig.stage(), Stage::Digests);
    rig.presses(Press::NoDigests);
    rig.job(done(JobKind::AppDataDryRun, digests(0, true)));
    if rig.stage() == Stage::DigestReview {
        rig.presses(Press::ImportDigests);
    }
    rig.job(done(JobKind::AppData, digests(0, false)));
    rig.core.knows(|_| {});
    rig.hears();
    assert_eq!(rig.stage(), Stage::Done);
    assert_eq!(rig.states(), [Done, Done, Done, Done, Done, Todo, Optional]);

    rig.core.records(|record| {
        record.sync_checked = Some(SyncCheck {
            files: 0,
            folders: 0,
            digests: Some(0),
            cannot_tell: false,
        });
    });
    rig.hears();
    assert_eq!(rig.states(), [Done, Done, Done, Done, Done, Done, Optional]);
    let good = "The first sync worked. Now turn Auto Sync on, on the Supernote.";
    assert_eq!(rig.step(StepId::Supernote).1, good);
}

#[test]
fn an_empty_supernote_is_imported_too() {
    let mut rig = Rig::before_the_import();
    rig.makes_a_backup();
    rig.job(backed_up());
    rig.job(done(JobKind::ImportDryRun, plan(0, 0)));
    rig.core.calls();
    rig.presses(Press::Import);
    assert!(
        rig.core
            .calls()
            .contains(&"job Import false true".to_owned())
    );
    rig.job(done(JobKind::Import, json!({})));
    assert_eq!(rig.stage(), Stage::Digests);
}

/// An error, then the app quits in the middle of the backup, and the next start goes on with it.
#[test]
fn an_import_survives_an_error_a_quit_and_a_second_start() {
    let mut rig = Rig::before_the_import();
    rig.core.fails("job", SERVER_IN_USE);
    rig.state.pages.type_backup_address(SUPERNOTE.to_owned());
    rig.presses(Press::MakeBackup);
    assert_eq!(rig.stage(), Stage::Address);
    let row = |rig: &Rig| {
        let view = rig.pages().import_view(&rig.state.local).unwrap();
        view.rows
            .into_iter()
            .map(|row| row.note)
            .collect::<Vec<_>>()
    };
    assert!(row(&rig).iter().any(|note| note == SERVER_IN_USE));
    rig.core.works_again();
    rig.presses(Press::MakeBackup);
    rig.job(copied(3));
    // Quit asks, because the backup runs. Yes stops it.
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    rig.settle();
    assert!(rig.state.view.quit_asked);
    let record = rig.core.config();
    rig.say(Message::Panel(Action::Quit, Pos2::ZERO));
    rig.until(|rig| rig.state.has_ended);

    let mut rig = rig.again().connected();
    rig.core.had(record);
    rig.say(Message::Bound);
    rig.say(Message::ConfigChanged);
    rig.core
        .knows(|status| status.connection = Connection::Reached);
    rig.hears();
    rig.open_settings(SettingsPage::Setup);
    assert_eq!(rig.stage(), Stage::Paused);
    rig.presses(Press::Resume);
    rig.job(backed_up());
    rig.job(done(JobKind::ImportDryRun, plan(120, 0)));
    rig.presses(Press::Import);
    rig.job(failed(JobKind::Import, "The disk is full."));
    assert_eq!(rig.stage(), Stage::ImportFailed);
    rig.core.calls();
    rig.presses(Press::RetryImport);
    let again = "job Import true false".to_owned();
    assert!(rig.core.calls().contains(&again));
    rig.job(done(JobKind::Import, json!({})));
    assert_eq!(rig.stage(), Stage::Digests);
}

/// The end comes before the answer that it began, and without any progress.
#[test]
fn a_job_can_end_before_the_page_hears_that_it_began() {
    let mut rig = Rig::before_the_import();
    rig.state.pages.type_backup_address(SUPERNOTE.to_owned());
    rig.core.next_job_says(vec![backed_up()]);
    rig.presses(Press::MakeBackup);
    rig.hears();
    // The backup is there, so its check runs.
    assert_eq!(rig.stage(), Stage::Review);
    let calls = rig.core.calls();
    assert!(calls.contains(&"job Check".to_owned()), "{calls:?}");
    // Two events in one turn of the app.
    rig.core.job_says(done(JobKind::ImportDryRun, plan(3, 0)));
    rig.hears();
    rig.presses(Press::Import);
    let restarts = JobProgress {
        phase: Some(RESTARTING.to_owned()),
        ..progress(JobKind::Import)
    };
    rig.core.job_says(JobEvent::Progress(restarts));
    rig.core.job_says(done(JobKind::Import, json!({})));
    rig.hears();
    assert_eq!(rig.stage(), Stage::Digests);
}

/// The backup goes on without its window.
#[test]
fn a_job_goes_on_while_the_window_is_closed() {
    let mut rig = Rig::before_the_import();
    rig.makes_a_backup();
    rig.close_settings();
    rig.job(copied(5));
    rig.open_settings(SettingsPage::Setup);
    assert_eq!(rig.stage(), Stage::BackingUp);
    rig.presses(Press::Pause);
    rig.hears();
    assert_eq!(rig.stage(), Stage::Paused);
    // It ends while nobody looks.
    rig.presses(Press::Resume);
    rig.close_settings();
    rig.job(backed_up());
    rig.open_settings(SettingsPage::Setup);
    assert!(matches!(rig.stage(), Stage::Review));
}

#[test]
fn each_dialog_answers_who_asked() {
    let mut rig = Rig::before_the_import();
    let data = rig.pages().server.form.folder.clone();
    rig.presses(Press::ChooseFolder);
    let dialog = rig.dialog();
    let DialogKind::Folder { from, says } = &dialog.what else {
        panic!()
    };
    assert_eq!(*says, Some("Choose an empty folder for the backup"));
    let home = rig.folder.path().join("home");
    assert!(from.starts_with(&home) && home.is_dir(), "{from:?}");
    // Nothing comes after Cancel, and it can be asked again.
    rig.say(Message::Picked(dialog.number, Vec::new()));
    rig.presses(Press::ChooseFolder);
    let dialog = rig.dialog();
    rig.say(Message::Picked(dialog.number, vec!["/picked".into()]));
    rig.settles();
    assert_eq!(rig.pages().server.form.folder, data);
    rig.makes_a_backup();
    let folder = rig.state.engine.config().setup.backup_dir;
    assert_eq!(folder.as_deref(), Some(std::path::Path::new("/picked")));
    rig.job(backed_up());
    rig.job(done(JobKind::ImportDryRun, plan(3, 0)));
    rig.presses(Press::Import);
    rig.job(done(JobKind::Import, json!({})));
    rig.presses(Press::ChooseSnbak);
    let dialog = rig.dialog();
    assert_eq!(dialog.what.window(), Window::Settings);
    let DialogKind::File { says, kind } = &dialog.what else {
        panic!()
    };
    assert_eq!((*says, *kind), ("Choose the .snbak file", "snbak"));
    rig.core.calls();
    rig.say(Message::Picked(dialog.number, vec!["/a/b.snbak".into()]));
    rig.hears();
    let calls = rig.core.calls();
    assert!(calls.contains(&"use snbak b.snbak".to_owned()), "{calls:?}");
    // It would be a backup for somebody else.
    rig.job(done(JobKind::AppDataDryRun, digests(3, true)));
    rig.presses(Press::AnotherSnbak);
    rig.presses(Press::ChooseSnbak);
    let dialog = rig.dialog();
    rig.core.log_in(Some("else"));
    rig.core.calls();
    rig.say(Message::Picked(dialog.number, vec!["/theirs.snbak".into()]));
    rig.hears();
    let calls = rig.core.calls();
    assert!(
        !calls.iter().any(|call| call.contains("theirs")),
        "{calls:?}"
    );
}

/// Somebody else logs in while the dialog is open. The next backup is not for the folder of the first one.
#[test]
fn a_backup_folder_belongs_to_who_picked_it() {
    let mut rig = Rig::before_the_import();
    let folder = |rig: &Rig| {
        let view = rig.pages().import_view(&rig.state.local).unwrap();
        let row = view
            .rows
            .into_iter()
            .find(|row| row.title == "Backup folder");
        row.unwrap().note
    };
    let before = folder(&rig);
    rig.presses(Press::ChooseFolder);
    let dialog = rig.dialog();
    rig.core.log_in(Some("else"));
    rig.say(Message::Picked(dialog.number, vec!["/theirs".into()]));
    assert_eq!(folder(&rig), before);
}

#[test]
fn a_dialog_that_is_open_already_leaves_the_page_as_it_was() {
    let mut rig = Rig::before_the_import();
    rig.presses(Press::ChooseFolder);
    rig.dialog();
    rig.presses(Press::ChooseFolder);
    assert_eq!(rig.did(), ["Alert"]);
    rig.close_settings();
    assert!(rig.state.ask.is_none(), "the window goes with its dialog");
}

/// A poll that began before the place was changed ends after it.
#[test]
fn what_the_status_said_of_the_old_place_is_not_shown() {
    let mut rig = Rig::on_a_new_mac();
    rig.picks_this_mac();
    let mut old = rig.core.status();
    old.connection = Connection::Reached;
    old.subject = Subject::of(&AppConfig {
        mode: Mode::Remote,
        ..rig.state.engine.config()
    });
    old.attention.push(Attention::OcrError);
    let before = rig.states();
    let status = rig.state.status.clone();
    rig.did();
    rig.say(Message::Status(Box::new(old)));
    assert_eq!(rig.states(), before);
    // Nor does the rest of the app use it.
    assert!(!rig.did().iter().any(|did| did.starts_with("Icon")));
    let same = match (&status, &rig.state.status) {
        (Some(before), Some(now)) => std::sync::Arc::ptr_eq(before, now),
        (before, now) => before.is_none() && now.is_none(),
    };
    assert!(same, "the panel and the settings read it");
    let rows = rig.pages().connection_rows();
    assert_ne!(rows[1].mark, Some(Mark::Fine));
}

#[test]
fn folders_of_an_earlier_notedown_are_offered() {
    let mut rig = Rig::on_a_new_mac();
    assert!(rig.pages().found_folders().is_empty());
    let folder = rig.folder.path().join("home/notedown-data");
    let account = folder.join("accounts/garden");
    std::fs::create_dir_all(&account).unwrap();
    let file = r#"{"slug": "garden", "email": "garden@example.org"}"#;
    std::fs::write(account.join("account.json"), file).unwrap();
    std::fs::write(folder.join("server.toml"), "").unwrap();
    rig.close_settings();
    rig.open_settings(SettingsPage::Setup);
    let rows = rig.pages().found_folders();
    let note = "Notedown found a server folder in ~/notedown-data with the account garden.";
    assert_eq!((rows[0].note.as_str(), rows[0].is_used), (note, false));
    rig.press(|pages| pages.use_folder(0));
    rig.hears();
    assert_eq!(rig.state.engine.config().data_dir, folder);
    assert_eq!(rig.pages().account.email, "garden@example.org");
    assert!(rig.pages().found_folders()[0].is_used);
}

#[test]
fn deletes_of_the_first_sync_lead_to_the_recycle_bin() {
    let mut rig = Rig::before_the_import();
    rig.core.records(|record| {
        record.sync_checked = Some(SyncCheck {
            files: 3,
            folders: 0,
            digests: Some(0),
            cannot_tell: false,
        });
    });
    rig.hears();
    rig.say(Message::Settings(Asks::OpenBin));
    assert_eq!(rig.library().place().at(), &At::Bin);
    rig.core.fails("see first sync", "The disk is full.");
    rig.press(Settings::see_first_sync);
    rig.hears();
    let problem = rig.pages().sync_problem();
    assert_eq!(problem.as_deref(), Some("The disk is full."));
    rig.core.works_again();
    rig.press(Settings::see_first_sync);
    rig.hears();
    assert!(rig.state.engine.config().setup.sync_acknowledged);
    assert_eq!(rig.pages().sync_problem(), None);
}

/// Nobody can see it, so nothing draws it. The page is right when it comes back.
#[test]
fn a_hidden_window_is_not_drawn() {
    let mut rig = Rig::before_the_import();
    rig.makes_a_backup();
    assert!(rig.draws_settings(|rig| rig.job(copied(1))));
    // Another page does not show the job.
    rig.press(|pages| pages.show(SettingsPage::About));
    rig.hears();
    assert!(!rig.draws_settings(|rig| rig.job(copied(2))));
    rig.press(|pages| pages.show(SettingsPage::Setup));
    rig.hears();
    rig.say(Message::Seen(Window::Settings, false));
    let is_drawn = rig.draws_settings(|rig| {
        rig.job(copied(3));
        rig.core.knows(|_| {});
        rig.hears();
        rig.core.has_model();
        rig.hears();
        rig.after(120_000);
        // Its answers come while nobody looks.
        rig.job(backed_up());
    });
    assert!(!is_drawn);
    assert_eq!(rig.stage(), Stage::Review);
    let shown = rig.draws_settings(|rig| {
        rig.say(Message::Seen(Window::Settings, true));
        rig.hears();
    });
    assert!(shown);
}

/// A backup gets too old while the page is open. Without one there is no clock.
#[test]
fn the_clock_of_the_page_runs_only_when_something_gets_old() {
    let mut rig = Rig::before_the_import();
    let settings = |rig: &Rig| rig.state.settings_wake(&rig.world);
    let day = Duration::from_millis(HOUR * 23);
    assert!(settings(&rig).is_none_or(|wait| wait > day));
    rig.makes_a_backup();
    rig.job(backed_up());
    rig.job(done(JobKind::ImportDryRun, plan(3, 0)));
    let soon = Duration::from_secs(30);
    assert!(settings(&rig).is_some_and(|wait| wait <= soon));
    rig.say(Message::Seen(Window::Settings, false));
    assert!(settings(&rig).is_none_or(|wait| wait > soon));
    rig.say(Message::Seen(Window::Settings, true));
    rig.after(25 * HOUR);
    rig.hears();
    assert_eq!(rig.stage(), Stage::TooOld);
}

/// The page Server shows what the programs said last, also when one of them ended.
#[test]
fn a_program_that_ends_lets_the_page_read_its_output() {
    let mut rig = Rig::new().connected();
    rig.open_settings(SettingsPage::Server);
    rig.core.prints("the port is taken");
    rig.core.program_changes(ChildKind::Server);
    rig.hears();
    let logs = rig.pages().server.logs();
    assert!(logs.contains(&"the port is taken"));
    rig.press(|pages| pages.show(SettingsPage::About));
    rig.hears();
    rig.core.calls();
    rig.core.program_changes(ChildKind::Server);
    rig.hears();
    assert_eq!(rig.core.calls(), NOTHING);
}
