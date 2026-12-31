//! The settings: what their pages ask of the core, and what its answers change. Also the search for a new
//! version, which goes on without the window.

use notedown_app_core::config::Mode;
use notedown_app_core::device_address::{Addresses, Found, Used};
use notedown_app_core::hand::{HandJob, RunningJob};
use notedown_app_core::library::CHANGED;
use notedown_app_core::login::Password;
use notedown_app_core::model::{ModelEvent, Progress};
use notedown_app_core::notify::deliver::Authorization;
use notedown_app_core::starts::INSTALLING;
use notedown_app_core::state::NEEDS_ADDRESS;
use notedown_app_core::supervisor::ChildState;
use notedown_app_core::update::CHECK_EVERY_MS;
use notedown_app_model::memory::OpensWith;
use notedown_app_model::place::At;
use notedown_app_model::settings::hand::HandNews;
use notedown_app_model::settings::import_flow::Command;
use notedown_app_model::settings::model_files::{ModelAsk, Step};
use notedown_app_model::settings::notifications::Choice;
use notedown_app_model::settings::ocr::OcrAsk;
use notedown_app_model::settings::server::{Run, Where};
use notedown_app_model::settings::{Ask, Link, Settings, Tone};

use super::*;
use crate::settings::Action as Asks;

pub(super) const HOUR: u64 = 60 * 60_000;

impl Rig {
    pub(super) fn open_settings(&mut self, page: SettingsPage) {
        self.say(Message::Notice(Target::Settings(page.id().to_owned())));
        self.settles();
        self.did();
        self.core.calls();
    }

    /// Until everything that was asked has its answer.
    pub(super) fn settles(&mut self) {
        self.until(|rig| rig.state.asked == 0 && !rig.state.wordings.is_running);
        self.settle();
    }

    /// Does what a page does with the settings.
    pub(super) fn press(
        &mut self,
        act: impl FnOnce(&mut Settings) -> Vec<notedown_app_model::settings::Ask>,
    ) {
        for ask in act(&mut self.state.pages) {
            self.say(Message::Settings(Asks::Ask(ask)));
        }
    }

    pub(super) fn pages(&self) -> &Settings {
        &self.state.pages
    }

    pub(super) fn settings_frame(&mut self, closes: bool) {
        self.window_frame(settings_id(), State::draw_settings, info(closes));
    }

    pub(super) fn close_settings(&mut self) {
        self.say(Message::Closed(Window::Settings));
        self.did();
    }

    /// What the file says after the last write.
    pub(super) fn file(&self) -> WindowMemory {
        WindowMemory::read(&self.folder.path().join("config"))
    }

    pub(super) fn file_says(&self, right: impl Fn(&WindowMemory) -> bool) {
        let until = Instant::now() + GUARD;
        while !right(&self.file()) {
            assert!(Instant::now() < until, "the file was not written");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn a_page_asks_for_what_it_shows() {
    let mut rig = Rig::new();
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    rig.settles();
    assert_eq!(rig.pages().page(), SettingsPage::General);
    assert_eq!(rig.pages().general.at_login(), (false, true));
    rig.press(|pages| pages.show(SettingsPage::Notifications));
    rig.settles();
    assert!(rig.pages().notifications.permission().is_some());
    rig.press(|pages| pages.show(SettingsPage::Account));
    rig.settles();
    assert!(rig.pages().may_write());
    rig.press(|pages| pages.show(SettingsPage::Server));
    rig.settles();
    assert_eq!(rig.pages().server.logs()[0], "listening");
    let device = &rig.state.words.supernote[0];
    assert_eq!(device.value.as_deref(), None, "there was no status yet");
}

#[test]
fn the_settings_come_back_at_their_last_page() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::General);
    rig.press(|pages| pages.show(SettingsPage::Account));
    rig.state.pages.account.email = "typed".to_owned();
    // The page is taken over with the next frame.
    rig.settings_frame(false);
    rig.settles();
    rig.close_settings();
    rig.file_says(|memory| memory.settings_page == SettingsPage::Account);
    let mut rig = rig.again();
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    assert_eq!(rig.pages().page(), SettingsPage::Account);
    assert_eq!(rig.pages().account.email, "somebody@example.com");
}

/// The window is open at one page, and a notice is about another one.
#[test]
fn a_notice_goes_to_its_page_in_the_open_window() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Server);
    rig.state.pages.server.form.folder = "/typed".to_owned();
    // The same page: what somebody types there stays.
    rig.say(Message::Notice(Target::Settings("server".to_owned())));
    assert_eq!(rig.pages().server.form.folder, "/typed");
    rig.say(Message::Notice(Target::Settings("supernote".to_owned())));
    assert_eq!(rig.pages().page(), SettingsPage::Supernote);
    assert_eq!(rig.state.memory.settings_page, SettingsPage::Supernote);
}

#[test]
fn the_start_at_login_is_the_file_that_macos_reads() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::General);
    rig.press(|pages| pages.set_at_login(true));
    rig.settles();
    assert_eq!(rig.pages().general.at_login(), (true, true));
    let file = rig.folder.path().join("agents/Notedown.plist");
    assert!(file.exists());
    // Somebody deleted it meanwhile. The window comes to the front again and sees it.
    std::fs::remove_file(&file).unwrap();
    rig.say(Message::InFront(Some(Window::Settings)));
    rig.settles();
    assert_eq!(rig.pages().general.at_login(), (false, true));
}

#[test]
fn a_start_at_login_that_fails_says_why_and_stays_off() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::General);
    std::fs::remove_dir_all(rig.folder.path().join("Notedown.app")).unwrap();
    rig.press(|pages| pages.set_at_login(true));
    rig.settles();
    assert_eq!(rig.pages().general.at_login(), (false, true));
    let why = "Move Notedown to the Applications folder first.";
    assert_eq!(rig.pages().general.note(), (why, Tone::Bad));
}

#[test]
fn a_notice_that_is_turned_off_is_saved() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Notifications);
    rig.press(|pages| pages.set_notification(Choice::Show, true));
    rig.settles();
    assert_eq!(rig.pages().notification(Choice::Show), (true, true));
    assert!(rig.state.engine.config().notifications.enabled);
    rig.core.allows(Authorization::Denied);
    rig.say(Message::InFront(Some(Window::Settings)));
    rig.settles();
    let permission = rig.pages().notifications.permission().unwrap();
    assert!(permission.opens_settings);
    rig.core.fails("notices", "the disk is full");
    rig.press(|pages| pages.set_notification(Choice::Show, false));
    rig.settles();
    assert_eq!(rig.pages().notification(Choice::Show), (true, true));
    let why = Some("the disk is full");
    assert_eq!(rig.pages().notifications.problem(), why);
}

#[test]
fn a_login_goes_to_the_core_and_its_password_nowhere_else() {
    let mut rig = Rig::new();
    rig.core.log_in(None);
    rig.say(Message::Bound);
    rig.open_settings(SettingsPage::Account);
    assert!(!rig.pages().may_write());
    rig.state.pages.account.email = "mia@example.com".to_owned();
    rig.press(|pages| pages.log_in(Password::new("korrekt-pferd")));
    // The window closes while it runs.
    rig.close_settings();
    rig.until(|rig| rig.state.asked == 0);
    let calls = rig.core.calls();
    assert!(calls.contains(&"log in mia@example.com".to_owned()));
    assert!(!format!("{calls:?}").contains("korrekt"));
    rig.open_settings(SettingsPage::Account);
    assert!(rig.pages().may_write());
    assert_eq!(rig.pages().account_rows()[0], ("Account", "mia".into()));
}

#[test]
fn a_login_that_fails_says_why() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Account);
    rig.core.fails("log in", "The server does not answer.");
    rig.press(|pages| pages.log_in(Password::new("korrekt-pferd")));
    rig.settles();
    let (text, tone) = rig.pages().login_note();
    assert_eq!((&*text, tone), ("The server does not answer.", Tone::Bad));
    assert!(rig.pages().may_write());
}

#[test]
fn a_log_out_forgets_the_account() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Account);
    rig.state.pages.log_out();
    assert_eq!(rig.core.calls(), NOTHING);
    rig.press(Settings::leave_account);
    rig.settles();
    assert_eq!(rig.core.calls(), ["log out"]);
    assert_eq!(rig.pages().account_rows()[0].1, "None yet");
}

/// The first change to this Mac turns the start at login on, as the core says.
#[test]
fn another_place_is_saved_with_its_question() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Server);
    let form = &mut rig.state.pages.server.form;
    form.runs = Where::Elsewhere;
    form.address = "http://192.168.1.20:19072".to_owned();
    rig.press(Settings::save_place);
    assert!(rig.pages().server.asks());
    rig.press(Settings::leave_server);
    rig.settles();
    let config = rig.state.engine.config();
    assert_eq!((config.mode, config.account), (Mode::Remote, None));
    assert!(!rig.pages().is_local());
    assert_eq!(rig.pages().server.save_note().1, Tone::Fine);
    let login = rig.folder.path().join("agents/Notedown.plist");
    assert!(!login.exists());
    rig.state.pages.server.form.runs = Where::Here;
    rig.press(Settings::save_place);
    rig.settles();
    assert!(login.exists());
}

#[test]
fn a_place_that_is_refused_stays_in_the_form() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Server);
    rig.core.fails("place", NEEDS_ADDRESS);
    rig.state.pages.server.form.runs = Where::Elsewhere;
    rig.press(Settings::save_place);
    rig.settles();
    assert_eq!(rig.pages().server.save_note(), (NEEDS_ADDRESS, Tone::Bad));
    assert_eq!(rig.pages().server.form.runs, Where::Elsewhere);
}

#[test]
fn stop_and_start_go_to_the_core() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Server);
    rig.press(|pages| pages.run(Run::Stop));
    rig.settles();
    rig.core.fails("start", "Wait until the import is done.");
    rig.press(|pages| pages.run(Run::Start));
    rig.settles();
    assert_eq!(rig.core.calls(), ["stop programs", "start"]);
    let why = Some("Wait until the import is done.");
    assert_eq!(rig.pages().server.run_note(), why);
}

#[test]
fn the_output_is_read_while_somebody_can_see_it() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Server);
    rig.core.prints("ready");
    rig.after(4_000);
    assert_eq!(rig.state.asked, 0);
    rig.after(1_000);
    rig.settles();
    assert_eq!(rig.pages().server.logs()[0], "ready");
    rig.say(Message::Seen(Window::Settings, false));
    rig.core.prints("more");
    rig.after(20_000);
    assert_eq!(rig.state.asked, 0);
    // It is behind now, so it comes at once.
    rig.say(Message::Seen(Window::Settings, true));
    rig.settles();
    assert_eq!(rig.pages().server.logs()[0], "more");
    rig.close_settings();
    rig.after(20_000);
    assert_eq!(rig.state.asked, 0);
}

#[test]
fn the_words_follow_the_status_and_the_time() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Supernote);
    let synced = |rig: &Rig| rig.state.words.supernote[1].value.clone();
    rig.say(Message::Status(Box::new(rig.core.status())));
    rig.settles();
    assert_eq!(synced(&rig).as_deref(), Some("4\u{a0}min ago"));
    rig.after(60_000);
    rig.settles();
    assert_eq!(synced(&rig).as_deref(), Some("5\u{a0}min ago"));
    rig.say(Message::Seen(Window::Settings, false));
    rig.after(120_000);
    rig.settles();
    assert_eq!(synced(&rig).as_deref(), Some("5\u{a0}min ago"));
    rig.say(Message::Seen(Window::Settings, true));
    rig.settles();
    assert_eq!(synced(&rig).as_deref(), Some("7\u{a0}min ago"));
}

/// The core saved something in its config, or somebody else logged in.
#[test]
fn a_change_of_the_config_is_seen() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Account);
    rig.core.log_in(Some("else"));
    rig.say(Message::ConfigChanged);
    assert_eq!(rig.pages().account_rows()[0].1, "else");
}

#[test]
fn a_folder_is_picked_on_the_settings() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Server);
    rig.press(|pages| pages.choose_folder());
    let dialog = rig.dialog();
    let DialogKind::Folder { from, says: None } = &dialog.what else {
        panic!()
    };
    assert_eq!(from, &rig.state.engine.config().data_dir);
    assert_eq!(dialog.what.window(), Window::Settings);
    assert_eq!(DialogKind::Open.window(), Window::Library);
    let picked = PathBuf::from("/picked");
    rig.say(Message::Picked(dialog.number, vec![picked.clone()]));
    assert_eq!(rig.pages().server.form.folder, "/picked");
    // Cancel changes nothing.
    rig.press(|pages| pages.choose_folder());
    let dialog = rig.dialog();
    rig.say(Message::Picked(dialog.number, Vec::new()));
    assert_eq!(rig.pages().server.form.folder, "/picked");
    // The window goes with its dialog, so the next one can open.
    rig.press(|pages| pages.choose_folder());
    rig.dialog();
    rig.close_settings();
    assert!(rig.state.ask.is_none());
}

#[test]
fn a_link_opens_in_the_browser() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::About);
    rig.press(|pages| pages.open_link(Link::GitHub));
    rig.settles();
    let call = "open own link https://github.com/jordiboehme/notedown";
    assert_eq!(rig.core.calls(), [call]);
    rig.core.fails("open own link", NOT_OPENED);
    rig.press(|pages| pages.open_link(Link::GitHub));
    rig.settles();
    assert_eq!(rig.pages().not_opened(), Some(NOT_OPENED));
    rig.press(|pages| pages.open_link(Link::NotificationSettings));
    rig.settles();
    let why = Some("System Settings did not open.");
    assert_eq!(rig.pages().not_opened(), why);
    rig.press(|pages| pages.open_link(Link::WifiSettings));
    rig.settles();
    assert_eq!(rig.pages().not_opened(), why);
    let router = Link::Router([192, 168, 1, 1].into());
    // The core does not know the page of a router, so this one does not go through its list.
    rig.press(|pages| pages.open_link(router));
    rig.settles();
    assert_eq!(rig.pages().failed_link(), None);
    let calls = rig.core.calls();
    let call = "open link http://192.168.1.1";
    assert_eq!(calls.last().map(String::as_str), Some(call));
    rig.core.fails("open link", NOT_OPENED);
    rig.press(|pages| pages.open_link(router));
    rig.settles();
    assert_eq!(rig.pages().failed_link(), Some((router, NOT_OPENED)));
}

#[test]
fn the_library_opens_with_new_when_somebody_wants_it() {
    let mut rig = Rig::new();
    let all = || Message::Notice(Target::Library(LibraryAt::All));
    rig.say(all());
    rig.say(Message::Closed(Window::Library));
    let was_in = |rig: &mut Rig| {
        rig.say(Message::Menu(OPEN_LIBRARY_ID.to_owned()));
        rig.say(Message::Closed(Window::Library));
        rig.state.memory.library.at.clone()
    };
    assert_eq!(was_in(&mut rig), At::All);
    rig.file_says(|memory| memory.library.at == At::All);
    let mut rig = rig.again();
    assert_eq!(was_in(&mut rig), At::All);
    rig.open_settings(SettingsPage::General);
    rig.say(Message::Settings(Asks::OpensWith(OpensWith::New)));
    rig.file_says(|memory| memory.opens_with == OpensWith::New);
    // It is for the start of the app. An open app goes on where it was.
    assert_eq!(was_in(&mut rig), At::All);
    let mut rig = rig.again();
    assert_eq!(was_in(&mut rig), At::New);
    // A notice still says where to go.
    rig.say(all());
    rig.say(Message::Closed(Window::Library));
    assert_eq!(rig.state.memory.library.at, At::All);
}

// The search for a new version.

fn update_line(rig: &Rig) -> Option<String> {
    rig.pages().about.update_line()
}

#[test]
fn check_for_updates_opens_about_and_asks_at_once() {
    let mut rig = Rig::new();
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    assert_eq!(rig.pages().page(), SettingsPage::About);
    rig.settles();
    let line = "Notedown is up to date.";
    assert_eq!(update_line(&rig).as_deref(), Some(line));
    assert!(rig.core.calls().contains(&"check update".to_owned()));
    // About alone asks nothing.
    rig.say(Message::Menu(ABOUT_ID.to_owned()));
    rig.settles();
    assert!(!rig.core.calls().contains(&"check update".to_owned()));
}

#[test]
fn a_new_version_is_in_the_small_window_until_it_is_installed() {
    let mut rig = Rig::new();
    rig.core.has_update(Ok(Some("9.0.0")));
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    rig.settles();
    rig.until(|rig| rig.state.view.update.is_some());
    assert!(rig.pages().about.can_install());
    rig.file_says(|memory| memory.update.as_deref() == Some("9.0.0"));
    let mut rig = rig.again();
    rig.open_small();
    assert!(rig.state.view.update.is_some());
    rig.open_settings(SettingsPage::About);
    assert!(rig.pages().about.can_install());
    // The release was taken back.
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    rig.settles();
    assert!(rig.state.view.update.is_none());
    assert!(!rig.pages().about.can_install());
    rig.file_says(|memory| memory.update.is_none());
}

#[test]
fn it_looks_once_a_day_and_opens_nothing() {
    let mut rig = Rig::new();
    rig.core.has_update(Ok(Some("9.0.0")));
    rig.after(CHECK_EVERY_MS - 1_000);
    assert_eq!(rig.state.asked, 0);
    rig.after(1_000);
    assert_eq!(rig.state.asked, 1);
    rig.settles();
    assert_eq!(rig.state.memory.update.as_deref(), Some("9.0.0"));
    assert_eq!(rig.did(), NOTHING);
    let checked = rig.state.engine.config().last_update_check_ms;
    assert_eq!(checked, Some(rig.world.now_ms));
    rig.core.calls();
    rig.after(CHECK_EVERY_MS - 1_000);
    assert_eq!(rig.state.asked, 0);
}

#[test]
fn a_search_that_fails_is_quiet_and_comes_again_in_an_hour() {
    let mut rig = Rig::new();
    rig.core.has_update(Err("the server did not answer"));
    rig.after(CHECK_EVERY_MS);
    rig.settles();
    assert_eq!(update_line(&rig), None);
    assert_eq!(rig.did(), NOTHING);
    // It does not count as the one of today.
    let checked = rig.state.engine.config().last_update_check_ms;
    assert_ne!(checked, Some(rig.world.now_ms));
    assert_eq!(
        rig.state.next_wake(&rig.world),
        Some(Duration::from_millis(HOUR))
    );
    rig.after(HOUR - 1_000);
    assert_eq!(rig.state.asked, 0);
    rig.core.has_update(Ok(None));
    rig.after(1_000);
    assert_eq!(rig.state.asked, 1);
    rig.settles();
    let checked = rig.state.engine.config().last_update_check_ms;
    assert_eq!(checked, Some(rig.world.now_ms));
}

#[test]
fn a_search_that_somebody_asked_for_says_why_it_failed() {
    let mut rig = Rig::new();
    rig.core.has_update(Err("the server did not answer"));
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    rig.settles();
    let line = "The update could not be checked: the server did not answer.";
    assert_eq!(update_line(&rig).as_deref(), Some(line));
}

/// Somebody asks while the quiet one of the day runs, and gets an answer of their own.
#[test]
fn a_search_that_somebody_asked_for_waits_for_the_quiet_one() {
    let mut rig = Rig::new();
    rig.core.has_update(Err("the server did not answer"));
    rig.after(CHECK_EVERY_MS);
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    rig.settles();
    let line = "The update could not be checked: the server did not answer.";
    assert_eq!(update_line(&rig).as_deref(), Some(line));
}

/// The timer of a day does not count the time that the Mac slept.
#[test]
fn after_a_sleep_it_looks_when_the_day_is_over() {
    let mut rig = Rig::new();
    rig.world.now_ms += CHECK_EVERY_MS;
    rig.time.store(rig.world.now_ms, Ordering::SeqCst);
    rig.say(Message::Woke);
    assert_eq!(rig.state.asked, 1);
    rig.settles();
}

#[test]
fn a_frame_of_each_page_draws() {
    let mut rig = Rig::new();
    for page in SettingsPage::ALL {
        rig.open_settings(page);
        rig.settings_frame(false);
        rig.settings_frame(false);
        assert_eq!(rig.state.memory.settings_page, page);
    }
    rig.settings_frame(true);
    let messages = rig.inbox.take();
    let closes = |one: &Message| matches!(one, Message::Closed(Window::Settings));
    assert!(messages.iter().any(closes));
}

// The address for the Supernote.

fn looks(rig: &Rig) -> usize {
    let calls = rig.core.calls();
    calls
        .iter()
        .filter(|call| *call == "look at address")
        .count()
}

/// The address of a Mac that got another one at home.
fn lost_address(rig: &Rig) -> Box<Addresses> {
    let mut address = rig.core.address();
    address.names.clear();
    address.used = Some(Used {
        host: "192.168.1.10".to_owned(),
        port: Some(19072),
        found: Found::Gone,
        same_network: true,
    });
    Box::new(address)
}

#[test]
fn nobody_looks_for_the_address_before_a_page_shows_it() {
    let mut rig = Rig::new();
    rig.after(60_000);
    rig.open_small();
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    rig.settles();
    rig.settings_frame(false);
    assert_eq!(looks(&rig), 0);
    // The page changes in a frame, and nothing else happens.
    rig.state.pages.show(SettingsPage::Supernote);
    rig.settings_frame(false);
    assert_eq!(looks(&rig), 1);
    rig.settings_frame(false);
    rig.after(60_000);
    assert_eq!(looks(&rig), 0, "it is not asked again while it stays");
    // Somebody was in System Settings.
    rig.say(Message::InFront(Some(Window::Settings)));
    assert_eq!(looks(&rig), 1);
    rig.say(Message::Seen(Window::Settings, false));
    rig.say(Message::InFront(None));
    assert_eq!(looks(&rig), 0);
    rig.say(Message::Seen(Window::Settings, true));
    assert_eq!(looks(&rig), 1);
}

#[test]
fn a_server_on_another_machine_needs_no_look() {
    let mut rig = Rig::new();
    rig.core
        .set_place(
            Mode::Remote,
            "/",
            Some("http://192.168.1.20:19072".into()),
            &|| {},
        )
        .unwrap();
    rig.say(Message::ConfigChanged);
    rig.say(Message::Notice(Target::Settings("server".to_owned())));
    rig.settles();
    rig.settings_frame(false);
    assert_eq!(looks(&rig), 0);
}

/// The steps of the page Setup come from the status, also from one that came before the page.
#[test]
fn the_setup_knows_the_status() {
    let mut rig = Rig::new();
    let first = |rig: &Rig| rig.pages().steps()[0].line.clone();
    let mut status = rig.core.status();
    for (state, line) in [
        (ChildState::Starting, "The server is starting."),
        (ChildState::Stopped, "The server is stopped. Press Start."),
    ] {
        status.server.state = Some(state);
        rig.say(Message::Status(Box::new(status.clone())));
        assert_eq!(first(&rig), line);
    }
}

/// Then the small window can say that the Supernote looks at an old address.
#[test]
fn a_server_with_a_known_supernote_looks_once_without_a_page() {
    let mut rig = Rig::new();
    let mut status = rig.core.status();
    let said = |status: &Status| Message::Status(Box::new(status.clone()));
    let runs = ChildState::Running {
        pid: 7,
        since_ms: 1,
    };
    let device = status.device.name.take();
    status.device.last_sync_ms = None;
    status.server.state = Some(runs.clone());
    rig.say(said(&status));
    assert_eq!(looks(&rig), 0, "no Supernote yet");
    status.device.name = device.or(Some("Nomad".to_owned()));
    status.server.state = Some(ChildState::Stopped);
    rig.say(said(&status));
    assert_eq!(looks(&rig), 0, "no server");
    status.server.state = Some(runs);
    rig.say(said(&status));
    assert_eq!(looks(&rig), 1);
    rig.say(said(&status));
    rig.after(60_000);
    assert_eq!(looks(&rig), 0, "the core goes on by itself");
}

#[test]
fn an_address_wakes_only_a_window_that_shows_it() {
    let mut rig = Rig::new();
    let address = Box::new(rig.core.address());
    let timer = rig.wakes_at;
    rig.say(Message::Address(address.clone()));
    assert!(!rig.state.views.is_running && !rig.state.wordings.is_running);
    assert_eq!(rig.wakes_at, timer);
    rig.open_settings(SettingsPage::Supernote);
    // It was there before the window, and its page and steps have it.
    let part = rig.pages().address.part();
    let url = "http://garden-mac.fritz.box:19072";
    assert_eq!(part.url.as_deref(), Some(url));
    let step = |rig: &Rig| rig.state.words.connect[1].note.clone().unwrap();
    assert!(step(&rig).ends_with(url));
    let lost = lost_address(&rig);
    assert!(rig.draws_settings(|rig| rig.say(Message::Address(lost))));
    rig.settles();
    assert!(rig.pages().address.part().alert.is_some());
    assert!(step(&rig).ends_with("http://192.168.1.20:19072"));
}

/// It can be the network of somebody else, so the icon says nothing.
#[test]
fn a_lost_address_is_in_the_small_window_without_a_dot() {
    let mut rig = Rig::new();
    let mut status = rig.core.status();
    status.attention.clear();
    status.server.state = Some(ChildState::Running {
        pid: 7,
        since_ms: 1,
    });
    let said = |status: &Status| Message::Status(Box::new(status.clone()));
    rig.say(said(&status));
    rig.open_small();
    let has_line = |rig: &Rig| {
        let entries = &rig.state.view.entries;
        entries.iter().any(|one| one.id == "lost address")
    };
    assert!(!has_line(&rig));
    rig.did();
    rig.say(Message::Address(lost_address(&rig)));
    rig.settle();
    assert!(has_line(&rig));
    rig.say(said(&status));
    assert!(!rig.did().iter().any(|did| did.starts_with("Icon")));
    // Without a server nobody has to know it.
    status.server.state = Some(ChildState::Stopped);
    rig.say(said(&status));
    rig.settle();
    assert!(!has_line(&rig));
}

#[test]
fn show_address_opens_the_page_at_the_address() {
    let mut rig = Rig::new();
    let at = |rig: &Rig| (rig.pages().page(), rig.pages().address.comes_into_view);
    rig.open_small();
    rig.say(Message::Panel(Action::ShowAddress, Pos2::ZERO));
    assert_eq!(at(&rig), (SettingsPage::Supernote, true));
    // The window is open already, at another place.
    rig.open_small();
    rig.say(Message::Panel(
        Action::OpenSettings(Some(SettingsPage::About)),
        Pos2::ZERO,
    ));
    assert_eq!(at(&rig), (SettingsPage::About, false));
    rig.open_small();
    rig.say(Message::Panel(Action::ShowAddress, Pos2::ZERO));
    assert_eq!(at(&rig), (SettingsPage::Supernote, true));
}

impl Rig {
    /// Whether the settings are asked for a frame while this happens.
    pub(super) fn draws_settings(&mut self, act: impl FnOnce(&mut Self)) -> bool {
        // egui asks once until the frame came.
        for _ in 0..6 {
            self.settings_frame(false);
        }
        self.frames.lock().unwrap().clear();
        act(self);
        let frames = std::mem::take(&mut *self.frames.lock().unwrap());
        frames.contains(&settings_id())
    }
}

#[test]
fn new_words_and_each_answer_draw_a_new_frame() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Supernote);
    let status = rig.core.status();
    assert!(rig.draws_settings(|rig| {
        rig.say(Message::Status(Box::new(status)));
        rig.settles();
    }));
    let nothing = rig.draws_settings(|rig| rig.after(1_000));
    assert!(!nothing, "it draws only when something is new");
    rig.press(|pages| pages.show(SettingsPage::Server));
    rig.settles();
    let mut ask = rig.state.pages.run(Run::Stop);
    // The press itself draws, and so does the answer after it.
    rig.say(Message::Settings(Asks::Ask(ask.remove(0))));
    assert!(rig.draws_settings(Rig::settles));
    assert!(rig.pages().server.can_run());
}

/// The page is taken from the file again after a crash.
#[test]
fn a_new_page_is_in_the_file_at_once() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::General);
    rig.press(|pages| pages.show(SettingsPage::Account));
    rig.settings_frame(false);
    rig.file_says(|memory| memory.settings_page == SettingsPage::Account);
    rig.say(Message::Notice(Target::Settings("agents".to_owned())));
    rig.file_says(|memory| memory.settings_page == SettingsPage::Agents);
}

#[test]
fn a_save_that_ends_on_another_page_shows_the_new_server() {
    let mut rig = Rig::new();
    rig.core.log_in(None);
    rig.say(Message::Bound);
    rig.open_settings(SettingsPage::Server);
    let form = &mut rig.state.pages.server.form;
    form.runs = Where::Elsewhere;
    form.address = "http://192.168.1.20:19072".to_owned();
    rig.press(Settings::save_place);
    rig.press(|pages| pages.show(SettingsPage::About));
    rig.press(|pages| pages.show(SettingsPage::Server));
    rig.settles();
    assert_eq!(rig.pages().server.form.runs, Where::Elsewhere);
    assert_eq!(rig.pages().server.save_note().1, Tone::Fine);
    assert!(!rig.pages().can_save());
}

#[test]
fn a_search_that_waits_for_the_quiet_one_shows_at_once() {
    let mut rig = Rig::new();
    rig.core.has_update(Ok(Some("9.0.0")));
    rig.after(CHECK_EVERY_MS);
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    let checking = Some("Checking for an update...");
    assert_eq!(update_line(&rig).as_deref(), checking);
    // Also when the quiet one found something.
    rig.until(|rig| !rig.state.search.is_waited_for());
    assert_eq!(update_line(&rig).as_deref(), checking);
    rig.settles();
    assert!(rig.pages().about.can_install());
}

/// Its thread died, so nobody says how it ended.
#[test]
fn a_search_that_gets_lost_does_not_check_for_ever() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::About);
    rig.state.asked += 1;
    rig.say(Message::Update(UpdateState::Checking));
    rig.say(Message::Checked(None));
    assert!(rig.pages().about.can_check());
    let line = "The update could not be checked: the search ended early.";
    assert_eq!(update_line(&rig).as_deref(), Some(line));
}

/// The quiet one ended well, and macOS gave no thread for the one that somebody waits for.
#[test]
fn a_search_that_is_lost_before_it_says_anything_failed() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::About);
    rig.press(|pages| pages.check_update());
    rig.settles();
    rig.state.search(false);
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    let checking = Some("Checking for an update...");
    assert_eq!(update_line(&rig).as_deref(), checking);
    rig.until(|rig| !rig.state.search.is_waited_for());
    // All that the second one says is thrown away.
    let until = Instant::now() + GUARD;
    let ends = |one: &Message| matches!(one, Message::Checked(_));
    while !rig.inbox.take().iter().any(ends) {
        assert!(Instant::now() < until, "the second search did not come");
        std::thread::sleep(Duration::from_millis(1));
    }
    rig.say(Message::Checked(None));
    assert!(rig.pages().about.can_check());
    let line = "The update could not be checked: the search ended early.";
    assert_eq!(update_line(&rig).as_deref(), Some(line));
}

// The install of a new version.

/// About is open, and version 9.0.0 was found.
fn with_update() -> Rig {
    let mut rig = Rig::new();
    rig.core.has_update(Ok(Some("9.0.0")));
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    rig.settles();
    rig.did();
    rig.core.calls();
    rig
}

/// Until nothing runs, with the last word of the update.
fn rests(rig: &mut Rig) {
    rig.settles();
    for message in rig.inbox.take() {
        rig.say(message);
    }
    rig.settles();
}

fn install(rig: &mut Rig) {
    rig.press(|pages| pages.install_update());
}

/// The calls of the install and of the end, without all others.
fn steps(rig: &Rig) -> Vec<String> {
    let ours = ["check update", "prepare", "install", "stop", "start again"];
    let mut calls = rig.core.calls();
    calls.retain(|call| ours.iter().any(|one| call.starts_with(one)));
    calls
}

/// After a yes all is looked at again: the question can have waited for days.
const AFTER_A_YES: [&str; 5] = [
    "prepare update 9.0.0",
    "prepare update 9.0.0",
    "install update",
    "stop",
    "start again",
];

const WHOLE: [&str; 4] = [
    "prepare update 9.0.0",
    "install update",
    "stop",
    "start again",
];

#[test]
fn an_update_is_installed_and_the_app_starts_again() {
    let mut rig = with_update();
    install(&mut rig);
    // A second click.
    install(&mut rig);
    rig.until(|rig| rig.state.has_ended);
    // The windows and the socket go first, then the programs, and the new one starts at the very end.
    assert_eq!(rig.did(), ["HideAll", "Dock off", "GivePlace", "End"]);
    assert_eq!(steps(&rig), WHOLE);
}

/// The new app waits for the place of the old one, so that one gives it away before it waits for the new one.
#[test]
fn the_place_is_free_before_the_new_app_starts() {
    let mut rig = with_update();
    install(&mut rig);
    let is_free = |rig: &Rig| {
        let mut out = rig.out.iter();
        out.any(|one| matches!(one, Effect::GivePlace))
    };
    rig.until(is_free);
    assert_eq!(steps(&rig), WHOLE[..3]);
    assert!(!rig.state.has_ended);
    rig.until(|rig| rig.state.has_ended);
    assert_eq!(steps(&rig), WHOLE[3..]);
}

#[test]
fn a_new_app_that_does_not_start_is_told_before_the_end() {
    let mut rig = with_update();
    rig.core.fails("start again", "macOS did not start it");
    install(&mut rig);
    rig.until(|rig| rig.state.has_ended);
    let Some(Effect::EndAfter { title, text }) = rig.out.last() else {
        panic!("{:?}", rig.out);
    };
    // It can also be slow and come up a moment later.
    assert_eq!(*title, "Notedown has not started yet");
    let words = "Notedown 9.0.0 is installed but has not started yet. If it does not come up, open \
                 Notedown in the Finder.";
    assert_eq!(text, words);
    assert!(!rig.did().contains(&"End".to_owned()));
}

#[test]
fn a_running_job_is_asked_about_before_the_swap() {
    let mut rig = with_update();
    rig.core.works.store(true, Ordering::SeqCst);
    install(&mut rig);
    rests(&mut rig);
    let question = rig.pages().about.question();
    assert_eq!(question.as_deref(), Some("Install Notedown 9.0.0 now?"));
    assert_eq!(steps(&rig), ["prepare update 9.0.0"]);
    // Not now: nothing happens, and the button is there again.
    rig.press(|pages| pages.answer_update(false));
    rests(&mut rig);
    assert!(rig.pages().about.can_install());
    assert!(steps(&rig).is_empty() && !rig.state.is_quitting);
    install(&mut rig);
    rests(&mut rig);
    rig.press(|pages| pages.answer_update(true));
    // It still runs, and that is no second question.
    rig.until(|rig| rig.state.has_ended);
    assert_eq!(steps(&rig), AFTER_A_YES);
}

/// A click that comes late, or twice.
#[test]
fn an_answer_without_a_question_does_nothing() {
    let mut rig = with_update();
    for yes in [true, false] {
        rig.press(|pages| pages.answer_update(yes));
        // The page asks for nothing then, and the state looks too.
        rig.state.answer_update(yes);
        rests(&mut rig);
        assert!(steps(&rig).is_empty());
        assert!(rig.pages().about.can_install() && !rig.state.is_quitting);
    }
}

/// Whether a new job would start now.
fn is_open(rig: &Rig) -> bool {
    rig.core.starts.may().is_ok()
}

/// From the moment on when nobody is asked any more: what starts then would be cut off.
#[test]
fn no_new_job_starts_while_an_update_is_installed() {
    let mut rig = with_update();
    rig.open_library();
    // A dialog that is open is no job yet.
    rig.say(rig.page(PageAction::Save));
    let dialog = rig.dialog();
    install(&mut rig);
    assert!(is_open(&rig), "a download can take a while");
    // The swap runs, and nobody took its answer yet.
    rig.until(|rig| !is_open(rig));
    assert!(!rig.state.is_quitting);
    let target = rig.folder.path().join("page.png");
    rig.say(Message::Picked(dialog.number, vec![target.clone()]));
    assert_eq!(rig.notice(), Some(INSTALLING));
    assert!(!target.exists() && !rig.state.is_busy());
}

#[test]
fn after_a_failure_new_jobs_start_again() {
    for (call, asks) in [
        ("prepare update", false),
        ("install update", false),
        ("install update", true),
    ] {
        let mut rig = with_update();
        rig.core.fails(call, "no");
        rig.core.works.store(asks, Ordering::SeqCst);
        install(&mut rig);
        rests(&mut rig);
        assert!(is_open(&rig), "{call}: also while it asks");
        if asks {
            rig.core.has_file.store(true, Ordering::SeqCst);
            rig.press(|pages| pages.answer_update(true));
            assert!(!is_open(&rig), "from the yes on");
            rests(&mut rig);
            assert!(is_open(&rig));
            // The yes was for this try.
            install(&mut rig);
            rests(&mut rig);
            assert!(rig.pages().about.question().is_some());
        }
    }
    for lost in [Message::Prepared(None), Message::Installed(None)] {
        let mut rig = with_update();
        assert!(rig.state.search.updates.start_install().is_some());
        rig.core.starts.refuse(true);
        rig.state.asked += 1;
        rig.say(lost);
        assert!(is_open(&rig));
    }
}

/// A download can take a while, also after a yes, when macOS removed the file.
#[test]
fn a_job_that_begins_in_the_download_after_a_yes_is_asked_about() {
    let mut rig = with_update();
    rig.core.works.store(true, Ordering::SeqCst);
    install(&mut rig);
    rests(&mut rig);
    steps(&rig);
    *rig.core.begins_at.lock().unwrap() = "download";
    rig.press(|pages| pages.answer_update(true));
    rests(&mut rig);
    assert_eq!(steps(&rig), ["prepare update 9.0.0"]);
    assert!(rig.pages().about.question().is_some() && is_open(&rig));
    // Nothing new begins, so the second yes is enough.
    *rig.core.begins_at.lock().unwrap() = "";
    rig.press(|pages| pages.answer_update(true));
    rig.until(|rig| rig.state.has_ended);
    assert_eq!(steps(&rig), WHOLE);
}

/// First the door closes, then comes the look: what began between the two would be cut off without a question.
#[test]
fn no_job_slips_in_after_the_look() {
    let mut rig = with_update();
    *rig.core.begins_at.lock().unwrap() = "look";
    install(&mut rig);
    rig.until(|rig| rig.state.has_ended);
    assert_eq!(steps(&rig), WHOLE);
    assert!(!rig.core.works.load(Ordering::SeqCst));
}

/// It was let in just before the door closed, and the core does not know it yet.
#[test]
fn a_job_that_is_just_starting_is_asked_about() {
    let mut rig = with_update();
    let start = rig.core.starts.may().unwrap();
    install(&mut rig);
    rests(&mut rig);
    assert!(rig.pages().about.question().is_some());
    drop(start);
    assert!(is_open(&rig));
}

/// Nobody may see the question for days.
#[test]
fn a_question_does_not_stop_the_search_for_updates() {
    let mut rig = with_update();
    rig.core.works.store(true, Ordering::SeqCst);
    install(&mut rig);
    rests(&mut rig);
    steps(&rig);
    // The same version: the question stays.
    rig.after(CHECK_EVERY_MS);
    rests(&mut rig);
    assert_eq!(steps(&rig), ["check update"]);
    let question = rig.pages().about.question();
    assert_eq!(question.as_deref(), Some("Install Notedown 9.0.0 now?"));
    // The menu can do it at any time.
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    rests(&mut rig);
    assert_eq!(steps(&rig), ["check update"]);
    assert_eq!(rig.pages().about.question(), question);
    // While a search runs already, the question stays on the page, and one answer is enough.
    rig.state.search(false);
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    assert_eq!(rig.pages().about.question(), question);
    rests(&mut rig);
    assert_eq!(steps(&rig), ["check update"]);
    // A newer one: the question would install the old one.
    rig.core.has_update(Ok(Some("9.0.1")));
    rig.after(CHECK_EVERY_MS);
    rests(&mut rig);
    assert!(rig.pages().about.question().is_none() && rig.pages().about.can_install());
    let line = "Notedown 9.0.1 is ready. Install it now? Notedown starts again after the update.";
    assert_eq!(update_line(&rig).as_deref(), Some(line));
    install(&mut rig);
    rests(&mut rig);
    assert_eq!(steps(&rig), ["check update", "prepare update 9.0.1"]);
}

/// All that the page Setup begins, with the call of the core that it is.
fn jobs_of_the_setup() -> Vec<(&'static str, Ask)> {
    use notedown_app_core::import_job::Checked;
    use notedown_app_model::settings::import_flow::Run as Job;
    let config = notedown_app_core::config::AppConfig::default();
    let checked = Arc::new(Checked::backup(&config, "/x".as_ref()));
    let import = |job| Ask::Import(Command::Run(1, job));
    let (empty, replace, allow_empty) = (true, false, false);
    let password = || Password::new("korrekt-pferd");
    let email = "mia@example.com".to_owned();
    vec![
        (
            "job Backup",
            import(Job::Backup {
                address: "http://192.168.1.50:8089".to_owned(),
                folder: "/x".into(),
            }),
        ),
        ("job Resume", import(Job::Resume)),
        ("job Check", import(Job::Check)),
        (
            "job Import",
            import(Job::Import {
                replace,
                allow_empty,
                checked: checked.clone(),
            }),
        ),
        (
            "job CheckDigests",
            import(Job::CheckDigests { empty, replace }),
        ),
        (
            "job ImportDigests",
            import(Job::ImportDigests {
                empty,
                replace,
                checked,
            }),
        ),
        ("pull model", Ask::Model(ModelAsk::Download)),
        (
            "create account",
            Ask::CreateAccount {
                name: "mia".to_owned(),
                email: email.clone(),
                password: password(),
            },
        ),
        (
            "log in",
            Ask::LogIn {
                email,
                password: password(),
            },
        ),
        ("connect ocr", Ask::Ocr(OcrAsk::Connect(password()))),
    ]
}

#[test]
fn nothing_of_the_setup_begins_while_an_update_is_installed() {
    for (call, ask) in jobs_of_the_setup() {
        let mut rig = Rig::new();
        rig.open_settings(SettingsPage::Setup);
        rig.core.starts.refuse(true);
        rig.say(Message::Settings(Asks::Ask(ask)));
        rests(&mut rig);
        let calls = rig.core.calls();
        assert!(!calls.iter().any(|one| one.starts_with(call)), "{calls:?}");
    }
}

/// The accounts are through at once in the made-up core. The test of the real one looks at them.
#[test]
fn what_the_setup_began_is_asked_about() {
    for (call, ask) in jobs_of_the_setup() {
        let mut rig = with_update();
        let let_in = rig.core.starts.let_in();
        rig.say(Message::Settings(Asks::Ask(ask)));
        rests(&mut rig);
        let calls = rig.core.calls();
        assert!(calls.iter().any(|one| one.starts_with(call)), "{calls:?}");
        assert_eq!(rig.core.starts.let_in(), let_in + 1, "{call}");
        if !call.starts_with("job") && call != "pull model" {
            continue;
        }
        install(&mut rig);
        rests(&mut rig);
        assert!(rig.pages().about.question().is_some(), "{call}");
        rig.did();
        rig.say(Message::Menu(QUIT_ID.to_owned()));
        assert_eq!(rig.did(), ["ShowPanel"], "{call}");
        assert!(!rig.state.is_quitting);
    }
}

/// The step says why, and the same press works a moment later.
#[test]
fn a_refused_account_says_that_an_update_is_installed() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Setup);
    rig.core.starts.refuse(true);
    let (_, ask) = jobs_of_the_setup().swap_remove(7);
    rig.say(Message::Settings(Asks::Ask(ask)));
    rests(&mut rig);
    assert_eq!(
        rig.pages().account_note(),
        (INSTALLING.to_owned(), Tone::Bad)
    );
}

#[test]
fn an_import_is_asked_about_too() {
    let mut rig = with_update();
    rig.events.library(job(JobState::Running));
    rig.until(|rig| rig.state.work.is_busy());
    install(&mut rig);
    rests(&mut rig);
    assert!(rig.pages().about.question().is_some());
    assert_eq!(steps(&rig), ["prepare update 9.0.0"]);
}

#[test]
fn an_install_that_fails_says_why_and_can_be_tried_again() {
    for call in ["prepare update", "install update"] {
        let mut rig = with_update();
        rig.core.fails(call, "the server did not answer");
        install(&mut rig);
        rests(&mut rig);
        let line = "Notedown 9.0.0 could not be installed: the server did not answer.";
        assert_eq!(update_line(&rig).as_deref(), Some(line), "{call}");
        assert!(rig.pages().about.can_install() && rig.pages().about.offers_page());
        assert!(!rig.state.is_quitting && !steps(&rig).contains(&"stop".to_owned()));
        assert_eq!(rig.did(), NOTHING);
    }
}

#[test]
fn an_app_that_nobody_can_change_leads_to_the_page() {
    let mut rig = with_update();
    rig.core.is_fixed.store(true, Ordering::SeqCst);
    install(&mut rig);
    rests(&mut rig);
    let about = &rig.pages().about;
    assert!(about.offers_page() && !about.can_install());
    let line = about.update_line().unwrap();
    assert!(line.contains("you have no right"), "{line}");
    assert_eq!(steps(&rig), ["prepare update 9.0.0"]);
}

/// It is known from an earlier run, but not where the file is.
#[test]
fn a_remembered_version_is_looked_up_first() {
    let rig = with_update();
    rig.file_says(|memory| memory.update.is_some());
    let mut rig = rig.again();
    rig.core.has_update(Ok(Some("9.0.1")));
    rig.open_settings(SettingsPage::About);
    install(&mut rig);
    rig.until(|rig| rig.state.has_ended);
    let mut wanted = vec!["check update", "prepare update 9.0.1"];
    wanted.extend(&WHOLE[1..]);
    assert_eq!(steps(&rig), wanted);
}

#[test]
fn a_remembered_version_that_is_not_there_any_more_installs_nothing() {
    for (update, line) in [
        (Ok(None), "Notedown is up to date."),
        (Err("no"), "The update could not be checked: no."),
    ] {
        let rig = with_update();
        rig.file_says(|memory| memory.update.is_some());
        let mut rig = rig.again();
        rig.core.has_update(update);
        rig.open_settings(SettingsPage::About);
        install(&mut rig);
        rests(&mut rig);
        assert_eq!(update_line(&rig).as_deref(), Some(line));
        // Nor does a search that comes later.
        rig.core.has_update(Ok(Some("9.0.0")));
        rig.press(|pages| pages.check_update());
        rests(&mut rig);
        assert_eq!(steps(&rig), ["check update"; 2]);
    }
}

/// The menu can do it at any time.
#[test]
fn a_search_during_an_install_changes_nothing() {
    let mut rig = with_update();
    assert!(rig.state.search.updates.start_install().is_some());
    rests(&mut rig);
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    rests(&mut rig);
    assert!(rig.pages().about.is_installing());
    assert!(steps(&rig).is_empty());
}

/// Its thread died.
#[test]
fn an_install_that_gets_lost_does_not_run_for_ever() {
    for lost in [Message::Prepared(None), Message::Installed(None)] {
        let mut rig = with_update();
        assert!(rig.state.search.updates.start_install().is_some());
        rig.state.asked += 1;
        rig.say(lost);
        rests(&mut rig);
        let line = "Notedown 9.0.0 could not be installed: the update ended early.";
        assert_eq!(update_line(&rig).as_deref(), Some(line));
    }
}

/// It says how far it is some times each second.
#[test]
fn a_download_does_not_make_the_small_window_again() {
    let mut rig = with_update();
    rig.say(Message::Seen(Window::Settings, true));
    rig.settle();
    let loads = |done| {
        Message::Update(UpdateState::Downloading {
            version: "9.0.0".to_owned(),
            done,
            total: None,
        })
    };
    rig.say(loads(1));
    rig.settle();
    assert_eq!(rig.state.view.update, None);
    let views = rig.state.views.asked;
    assert!(rig.draws_settings(|rig| rig.say(loads(2))));
    assert_eq!(rig.state.views.asked, views);
    rig.say(Message::Seen(Window::Settings, false));
    assert!(
        !rig.draws_settings(|rig| rig.say(loads(3))),
        "nobody sees it"
    );
}

#[test]
fn a_download_is_told_some_times_each_second() {
    let told = std::cell::RefCell::new(Vec::new());
    let tell =
        super::super::install::some_times(|done, total| told.borrow_mut().push((done, total)));
    for done in 0..=100_000 {
        tell(done, Some(100_000));
    }
    let told = told.borrow();
    assert!(told.len() < 100, "{}", told.len());
    // The first word and the last one always.
    assert_eq!(told.first(), Some(&(0, Some(100_000))));
    assert_eq!(told.last(), Some(&(100_000, Some(100_000))));
}

/// Each message is a turn that asks for the time of the next one.
#[test]
fn a_busy_day_does_not_put_the_search_off() {
    let mut rig = Rig::new();
    for _ in 0..23 {
        rig.after(HOUR);
        rig.say(Message::Woke);
        rig.settle();
        assert_eq!(rig.state.asked, 0);
    }
    rig.after(HOUR);
    assert_eq!(rig.state.asked, 1);
    rig.settles();
}

#[test]
fn new_starts_without_the_last_note() {
    let mut rig = Rig::new();
    rig.state.memory.library.note = Some("/Note/last.note".to_owned());
    rig.state.memory.library.at = At::All;
    rig.say(Message::Settings(Asks::OpensWith(OpensWith::New)));
    rig.file_says(|memory| memory.library.note.is_some() && memory.opens_with == OpensWith::New);
    let rig = rig.again();
    assert_eq!(rig.state.memory.library.note, None);
    assert_eq!(rig.state.memory.library.at, At::New);
}

#[test]
fn one_dialog_at_a_time() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Server);
    rig.press(|pages| pages.choose_folder());
    rig.dialog();
    rig.press(|pages| pages.choose_folder());
    assert_eq!(rig.did(), ["Alert"]);
}

/// macOS does not know "~", and a path that is no whole one begins where macOS wants.
#[test]
fn the_dialog_begins_at_the_typed_folder() {
    let whole = notedown_app_core::state::expand_home("~/notes".as_ref()).unwrap();
    assert!(whole.is_absolute() && whole.ends_with("notes"));
    for (typed, begins) in [
        ("~/notes", whole),
        ("/Users/mia/notes", PathBuf::from("/Users/mia/notes")),
        ("notes", PathBuf::new()),
        ("", PathBuf::new()),
    ] {
        let mut rig = Rig::new();
        rig.open_settings(SettingsPage::Server);
        rig.state.pages.server.form.folder = typed.to_owned();
        rig.press(|pages| pages.choose_folder());
        let DialogKind::Folder { from, says: None } = rig.dialog().what else {
            panic!()
        };
        assert_eq!(from, begins, "{typed}");
    }
}

#[test]
fn the_window_opens_with_the_config_of_now() {
    let mut rig = Rig::new();
    // Nobody said it.
    rig.core.log_in(Some("else"));
    rig.say(Message::Notice(Target::Settings("account".to_owned())));
    assert_eq!(rig.pages().account_rows()[0].1, "else");
    rig.settles();
}

#[test]
fn a_new_time_zone_makes_the_words_again() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Supernote);
    let before = rig.state.wordings.asked;
    rig.say(Message::TimeChanged);
    assert!(rig.state.wordings.asked > before);
    rig.settles();
}

/// Letters that IBM Plex does not have are looked up before a page draws them.
#[test]
fn the_fonts_are_there_before_the_page_draws() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::General);
    let before = fonts::loaded(&rig.ctx).len();
    let mut status = rig.core.status();
    status.device.name = Some("\u{65e5}\u{672c}".to_owned());
    rig.say(Message::Status(Box::new(status)));
    rig.settles();
    let words = fonts::loaded(&rig.ctx).len();
    assert!(words > before);
    rig.core.has_update(Ok(Some("9.0.0")));
    rig.core.says_of_the_update("\u{0e01}\u{0e02}");
    rig.say(Message::Menu(CHECK_UPDATES_ID.to_owned()));
    rig.settles();
    let notes = fonts::loaded(&rig.ctx).len();
    assert!(notes > words);
    // The page Agents shows where the program is.
    let program = "/Users/mia/\u{0531}\u{0532}\u{10d0}\u{5d0}/notedown".to_owned();
    rig.state.pages = Settings::new(rig.state.engine.config(), program);
    rig.say(Message::TimeChanged);
    rig.settles();
    assert!(fonts::loaded(&rig.ctx).len() > notes);
}

// The pages OCR and Handwriting.

#[test]
fn the_ocr_page_does_what_it_says() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Ocr);
    assert_eq!(rig.pages().model.step(), Step::Missing);
    let hour = notedown_app_core::pause::PauseChoice::OneHour;
    rig.press(|pages| pages.pause_ocr(hour));
    rig.settles();
    assert!(rig.state.engine.pause().is_some());
    rig.press(Settings::resume_ocr);
    rig.settles();
    assert!(rig.state.engine.pause().is_none());
    rig.press(|pages| pages.set_idle(3));
    rig.settles();
    assert_eq!(rig.pages().idle(), 3);
    rig.press(Settings::show_markdown);
    rig.press(|pages| pages.connect_ocr(Password::new("korrekt-pferd")));
    rig.settles();
    let calls = rig.core.calls();
    let has = |call: &str| calls.iter().any(|one| one == call);
    assert!(has("show markdown folder") && has("model idle 60"));
    // Without this the status still says that the login is refused.
    assert!(has("connect ocr") && has("check again"));
    assert!(calls.iter().all(|call| !call.contains("korrekt")));
    rig.core.fails("connect ocr", "Wrong password.");
    rig.press(|pages| pages.connect_ocr(Password::new("x")));
    rig.settles();
    assert!(!rig.core.calls().iter().any(|one| one == "check again"));
}

#[test]
fn the_model_is_loaded_paused_and_removed() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Ocr);
    rig.press(Settings::download_model);
    rig.settles();
    assert!(matches!(rig.pages().model.step(), Step::Loads { .. }));
    rig.press(Settings::pause_download);
    rig.settles();
    assert_eq!(rig.pages().model.step(), Step::Missing);
    rig.press(|pages| pages.open_model_page("https://huggingface.co/Qwen/Qwen3.5-4B"));
    rig.settles();
    let calls = rig.core.calls();
    let page = "open own link https://huggingface.co/Qwen/Qwen3.5-4B";
    assert_eq!(calls, ["pull model", "pause model", page]);
}

/// The two folders have the same dialog, and each answer goes to its own page.
#[test]
fn a_folder_for_the_markdown_is_picked() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Ocr);
    let before = rig.pages().server.form.folder.clone();
    rig.press(Settings::choose_markdown);
    let dialog = rig.dialog();
    let DialogKind::Folder { from, says } = &dialog.what else {
        panic!()
    };
    assert_eq!(*says, Some("Choose the Markdown folder"));
    assert_eq!(
        Some(from),
        rig.state.engine.config().markdown_dir().as_ref()
    );
    rig.say(Message::Picked(dialog.number, vec!["/picked".into()]));
    rig.settles();
    let folder = |rig: &Rig| rig.pages().markdown(None);
    assert_eq!(folder(&rig).path.as_deref(), Some("/picked"));
    assert_eq!(rig.pages().server.form.folder, before);
    // It would be the folder of somebody else.
    rig.press(Settings::choose_markdown);
    let dialog = rig.dialog();
    rig.core.log_in(Some("else"));
    rig.core.calls();
    rig.say(Message::Picked(dialog.number, vec!["/theirs".into()]));
    rig.settles();
    assert_eq!(folder(&rig).note, (CHANGED.to_owned(), Tone::Bad));
    assert!(!rig.core.calls().iter().any(|call| call.contains("theirs")));
    // The window goes with its dialog.
    rig.press(Settings::choose_markdown);
    rig.dialog();
    rig.close_settings();
    assert!(rig.state.ask.is_none());
}

fn progress(done: u64) -> Message {
    Message::Model(Box::new(ModelEvent::Progress(Progress {
        file: "a.gguf".to_owned(),
        done,
        total: 10,
    })))
}

fn step(value: f64) -> Message {
    let job = HandJob::Look;
    Message::Hand(Box::new(HandNews::Progress { job, value }))
}

#[test]
fn progress_draws_only_the_page_that_shows_it() {
    for (page, own, other) in [
        (SettingsPage::Ocr, progress as fn(u64) -> Message, step(0.5)),
        (SettingsPage::Handwriting, |_| step(0.25), progress(1)),
    ] {
        let mut rig = Rig::new();
        rig.core.has_hand(|hand| {
            let job = HandJob::Look;
            hand.running = Some(RunningJob { job, value: 0.0 });
        });
        rig.open_settings(page);
        assert!(rig.draws_settings(|rig| rig.say(own(1))), "{page:?}");
        assert!(!rig.draws_settings(|rig| rig.say(other)), "{page:?}");
        rig.say(Message::Seen(Window::Settings, false));
        assert!(!rig.draws_settings(|rig| rig.say(own(2))), "nobody sees it");
        // It is known all the same.
        rig.say(Message::Seen(Window::Settings, true));
        match page {
            SettingsPage::Ocr => {
                assert!(
                    matches!(rig.pages().model.step(), Step::Loads { share: Some(share), .. } if share == 0.2)
                );
            }
            _ => assert_eq!(rig.pages().hand_view().running, Some((HandJob::Look, 0.25))),
        }
    }
}

#[test]
fn the_handwriting_is_read_and_answered() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Handwriting);
    assert!(rig.pages().hand_view().result);
    assert!(rig.pages().hand.sample().is_some());
    rig.press(|pages| pages.hand.right());
    rig.press(|pages| pages.hand.start(HandJob::Look));
    rig.press(|pages| pages.hand.practise());
    rig.settles();
    let calls = rig.core.calls();
    let saves = "answer hand line 1 Some(\"Water the tomatoes\") false";
    for call in [saves, "start hand Look", "practise 10"] {
        assert!(calls.iter().any(|one| one == call), "{call}");
    }
    rig.press(|pages| pages.hand.stop());
    rig.press(|pages| pages.hand.swap());
    rig.settles();
    rig.press(|pages| {
        pages.hand.ask_delete();
        pages.hand.delete()
    });
    rig.settles();
    let calls = rig.core.calls();
    assert!(
        ["stop hand", "delete hand"].map(|call| calls.iter().any(|one| one == call)) == [true; 2]
    );
    assert!(!rig.pages().hand_view().remove);
}

/// Each answer for a line gets to the core as it is meant, and the ink is read for the line that shows.
#[test]
fn a_line_is_left_out_and_taken_back() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Handwriting);
    rig.press(|pages| pages.hand.skip());
    rig.press(|pages| pages.hand.leave_out());
    rig.settles();
    rig.press(|pages| pages.hand.undo());
    rig.settles();
    rig.press(|pages| pages.hand.open());
    rig.settles();
    let calls = rig.core.calls();
    let right = [
        "answer hand line 2 None true",
        "answer hand line 2 None false",
        "hand line 2",
    ];
    assert!(calls.iter().map(String::as_str).eq(right));
}

/// The same text again looks a little different.
#[test]
fn a_text_is_written_with_the_seed_of_its_number() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Handwriting);
    for _ in 0..2 {
        rig.press(|pages| pages.hand.write("Hello"));
        rig.settles();
    }
    let right = ["write by hand Hello 2", "write by hand Hello 3"];
    assert!(rig.core.calls().iter().map(String::as_str).eq(right));
}

/// The window can close before the core asks where the file goes.
#[test]
fn an_export_without_its_window_opens_no_dialog() {
    let mut rig = Rig::new();
    let (to, picked) = std::sync::mpsc::channel();
    rig.say(Message::Export("/picked".into(), to));
    assert!(rig.state.ask.is_none());
    assert!(picked.recv().is_err(), "the core does not wait for it");
}

#[test]
fn an_export_waits_for_its_dialog() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Handwriting);
    let exported = |rig: &Rig| rig.pages().hand.exported().map(str::to_owned);
    let ended = |rig: &Rig| rig.pages().hand.busy_with().is_none();
    rig.press(|pages| pages.hand.export());
    let dialog = rig.dialog();
    let downloads = rig.folder.path().join("downloads");
    let right = DialogKind::Save {
        name: "my-hand.fchw".to_owned(),
        folder: downloads.clone(),
        kind: "fchw",
        on: Window::Settings,
    };
    assert!(dialog.what == right);
    assert!(!ended(&rig));
    let target = PathBuf::from("/picked/my-hand.fchw");
    rig.say(Message::Picked(dialog.number, vec![target]));
    rig.until(ended);
    assert_eq!(exported(&rig).as_deref(), Some("/picked/my-hand.fchw"));
    // The next one opens in Downloads again. Cancel says nothing.
    rig.press(|pages| pages.hand.export());
    let dialog = rig.dialog();
    assert!(dialog.what == right);
    rig.say(Message::Picked(dialog.number, Vec::new()));
    rig.until(ended);
    assert!(exported(&rig).is_none() && rig.pages().hand.problems().next().is_none());
    // Another dialog is open.
    rig.press(Settings::choose_markdown);
    let folder = rig.dialog();
    rig.press(|pages| pages.hand.export());
    rig.until(ended);
    assert!(rig.pages().hand.problems().next().is_none());
    assert!(rig.state.ask.is_some(), "the first one stays");
    rig.say(Message::Picked(folder.number, Vec::new()));
    // The window goes with its dialog, and no thread waits for ever.
    rig.press(|pages| pages.hand.export());
    rig.dialog();
    rig.close_settings();
    assert!(rig.state.ask.is_none());
    rig.until(ended);
}

#[test]
fn the_ink_goes_with_the_window() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Handwriting);
    assert!(rig.pages().hand.points() > 0);
    rig.close_settings();
    assert_eq!(rig.pages().hand.points(), 0);
    rig.open_settings(SettingsPage::Handwriting);
    assert!(rig.pages().hand.points() > 0);
}

/// egui keeps the cursor of a field and what an undo brings back, also when the window is gone.
#[test]
fn what_was_typed_goes_with_the_window() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Handwriting);
    rig.settings_frame(false);
    let open = rig.state.settings.as_ref().unwrap();
    let fields = open.window().hand_fields().to_vec();
    assert!(!fields.is_empty());
    for field in &fields {
        let mut state = egui::text_edit::TextEditState::default();
        let all = egui::text::CCursorRange::one(egui::text::CCursor::new(1));
        state.cursor.set_char_range(Some(all));
        state.store(&rig.ctx, *field);
    }
    rig.close_settings();
    for field in fields {
        let state = egui::TextEdit::load_state(&rig.ctx, field);
        assert!(state.is_none_or(|state| state.cursor.is_empty()));
    }
}

#[test]
fn another_account_reads_its_own_handwriting() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::Handwriting);
    rig.core.log_in(Some("else"));
    rig.core.fails("hand", "Log in first.");
    rig.say(Message::ConfigChanged);
    assert!(rig.pages().hand.info().is_none());
    rig.settles();
    assert!(
        rig.pages()
            .hand_view()
            .notice
            .is_some_and(|notice| notice.retries)
    );
}

/// Letters that IBM Plex does not have are looked up before a page draws them.
#[test]
fn the_fonts_of_an_answer_are_there_before_it() {
    let mut rig = Rig::new();
    rig.open_settings(SettingsPage::General);
    let before = fonts::loaded(&rig.ctx).len();
    rig.core.has_hand(|hand| {
        let look = hand.look.as_mut().unwrap();
        look.ask[1].text = "\u{0e01}\u{0e02}".to_owned();
    });
    rig.press(|pages| pages.show(SettingsPage::Handwriting));
    rig.settles();
    assert!(fonts::loaded(&rig.ctx).len() > before);
}
