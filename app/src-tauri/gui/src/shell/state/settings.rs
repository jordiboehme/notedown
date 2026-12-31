//! The settings: what their pages ask for and what comes back, the words of the status in them, and the
//! search for a new version.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use notedown_app_core::notify::LibraryAt;
use notedown_app_core::update::latest::Download;
use notedown_app_core::update::{CHECK_EVERY_MS, UpdateState, Updates, WAKE_EVERY, should_check};
use notedown_app_model::SettingsPage;
use notedown_app_model::panel::ready_version;
use notedown_app_model::settings::hand::{HandAnswer, HandAsk};
use notedown_app_model::settings::import_flow::{Command, Reply};
use notedown_app_model::settings::model_files::{ModelAnswer, ModelAsk};
use notedown_app_model::settings::ocr::{OcrAnswer, OcrAsk};
use notedown_app_model::settings::server::Run;
use notedown_app_model::settings::{Answer, Ask, Link, Words};

use super::super::autostart::AtLogin;
use super::super::engine::{Engine, Saves};
use super::super::inbox::{Inbox, Message};
use super::save::Asked;
use super::{Effect, State, World, settings_id};
use crate::fonts;
use crate::settings::Action;

/// When the next search for a new version comes, and what the last one found.
pub(super) struct Search {
    pub updates: Arc<Updates<Download>>,
    pub state: UpdateState,
    /// The version in the small window.
    ready: Option<String>,
    pub is_running: bool,
    /// What it finds is installed right after it.
    pub then_installs: bool,
    /// Somebody said yes to the end of what runs, for the install that is on its way. The number of jobs that
    /// were let in then: a job that begins later is not in the yes.
    pub agreed: Option<u64>,
    /// The new app starts when all of this one has stopped.
    pub restarts: bool,
    /// Somebody waits for the one that runs.
    is_asked: bool,
    /// Somebody asked for one while a quiet one ran.
    asked_again: bool,
    /// When the server answered last.
    answered_ms: Option<u64>,
    /// Not before this, because the last one failed.
    not_before: Option<Instant>,
}

impl Search {
    pub fn new(inbox: &Inbox, answered_ms: Option<u64>) -> Self {
        let inbox = inbox.clone();
        let listener = move |state: &UpdateState| inbox.send(Message::Update(state.clone()));
        Self {
            updates: Arc::new(Updates::new(Arc::new(listener))),
            state: UpdateState::Idle,
            ready: None,
            is_running: false,
            then_installs: false,
            agreed: None,
            restarts: false,
            is_asked: false,
            asked_again: false,
            answered_ms,
            not_before: None,
        }
    }

    /// Somebody waits for the search that comes after the quiet one.
    #[cfg(test)]
    pub fn is_waited_for(&self) -> bool {
        self.asked_again
    }

    /// How long until the next one, unless something changes. `None` while one runs.
    pub fn next(&self, world: &World) -> Option<Duration> {
        if self.is_running {
            return None;
        }
        let day = match self.answered_ms {
            Some(at) if !should_check(Some(at), world.now_ms) => at + CHECK_EVERY_MS - world.now_ms,
            _ => 0,
        };
        let failed = self
            .not_before
            .map_or(Duration::ZERO, |at| at.saturating_duration_since(world.now));
        Some(failed.max(Duration::from_millis(day)))
    }
}

impl State {
    /// Something that a page of the settings wants.
    pub(super) fn settings_ask(&mut self, action: Action, world: &World, out: &mut Vec<Effect>) {
        match action {
            Action::Ask(ask) => self.do_asks(vec![ask], out),
            Action::OpenBin => self.open_library(Some(LibraryAt::Bin), world, out),
            Action::OpensWith(opens_with) => {
                self.memory.opens_with = opens_with;
                self.write_memory();
            }
        }
        self.draw_settings_again();
    }

    pub(super) fn do_asks(&mut self, asks: Vec<Ask>, out: &mut Vec<Effect>) {
        for ask in asks {
            match ask {
                Ask::ChooseFolder(from) => self.ask_folder(Asked::DataFolder, &from, out),
                Ask::ChooseMarkdown(from) => self.ask_folder(Asked::MarkdownFolder, &from, out),
                Ask::Import(Command::ChooseFolder(from)) => {
                    let from = from.map_or_else(String::new, |from| from.display().to_string());
                    self.ask_folder(Asked::BackupFolder, &from, out);
                }
                Ask::Import(Command::ChooseSnbak) => self.ask_folder(Asked::Snbak, "", out),
                Ask::CheckUpdate => self.search(true),
                Ask::InstallUpdate => self.install_update(),
                Ask::AnswerUpdate(yes) => self.answer_update(yes),
                ask => {
                    self.asked += 1;
                    let lost = ask.lost();
                    let (at_login, ctx) = (self.at_login.clone(), self.ctx.clone());
                    let inbox = self.inbox.clone();
                    self.worker.run(
                        move || Message::Answer(Some(Box::new(lost))),
                        move |engine| {
                            let answer = answer(ask, engine, &at_login, &inbox);
                            for text in answer.iter().flat_map(Answer::texts) {
                                fonts::ensure(&ctx, text);
                            }
                            Message::Answer(answer.map(Box::new))
                        },
                    );
                }
            }
        }
    }

    pub(super) fn answered(&mut self, answer: Answer, now_ms: u64, out: &mut Vec<Effect>) {
        self.config_changed(out);
        let asks = self.pages.answer(answer, now_ms);
        self.do_asks(asks, out);
        self.draw_settings_again();
    }

    /// The config can be another one now.
    pub(super) fn config_changed(&mut self, out: &mut Vec<Effect>) {
        let config = self.engine.config();
        if self.config != config {
            self.config = config.clone();
            let asks = self.pages.know(config);
            self.do_asks(asks, out);
            self.look_at_settings();
            self.draw_settings_again();
        }
    }

    /// The core told something that `pages` show. Nobody draws it while the page is not to be seen.
    pub(super) fn heard(&mut self, pages: &[SettingsPage], asks: Vec<Ask>, out: &mut Vec<Effect>) {
        self.do_asks(asks, out);
        if pages.contains(&self.pages.page()) {
            self.draw_settings_again();
        }
    }

    /// Asks for a frame of the settings. A window that nobody sees gets its frame when it is seen again.
    pub(super) fn draw_settings_again(&self) {
        if self.settings_are_seen() {
            self.ctx.request_repaint_of(settings_id());
        }
    }

    pub(super) fn settings_are_seen(&self) -> bool {
        self.settings.as_ref().is_some_and(|one| one.is_seen)
    }

    /// Makes the words of the settings again, while somebody can see them.
    pub(super) fn look_at_settings(&mut self) {
        if self.settings_are_seen()
            && let Some(number) = self.wordings.ask()
        {
            self.make_words(number);
        }
    }

    fn make_words(&self, number: u64) {
        let (ctx, clock, local) = (self.ctx.clone(), self.clock.clone(), self.local.clone());
        let (status, config) = (self.status.clone(), self.config.clone());
        let address = self.address.clone();
        let mcp = self.pages.mcp_config();
        self.worker.run(
            move || Message::Words(number, None),
            move |_| {
                let words = Words::new(status.as_deref(), &config, clock(), &local)
                    .at_address(address.as_deref(), &config);
                for text in words.texts().chain([mcp.as_str()]) {
                    fonts::ensure(&ctx, text);
                }
                Message::Words(number, Some(Box::new(words)))
            },
        );
    }

    pub(super) fn words(&mut self, number: u64, words: Option<Box<Words>>) {
        let (_, next) = self.wordings.ended(number);
        if let Some(words) = words {
            self.words = Arc::new(*words);
            self.draw_settings_again();
        }
        if let Some(number) = next {
            self.make_words(number);
        }
    }

    /// What is due in the settings and with the search.
    pub(super) fn tick_settings(&mut self, world: &World, out: &mut Vec<Effect>) {
        if self.settings_are_seen() {
            let asks = self.pages.tick(world.now_ms);
            self.do_asks(asks, out);
            let ends = self.words.next_change_ms;
            if !self.wordings.is_running && ends.is_some_and(|at| world.now_ms >= at) {
                self.look_at_settings();
            }
        }
        if self.search.next(world) == Some(Duration::ZERO) {
            self.search(false);
        }
    }

    /// When [`tick_settings`](Self::tick_settings) has something to do.
    pub(super) fn settings_wake(&self, world: &World) -> Option<Duration> {
        let is_seen = self.settings_are_seen();
        let ends = self.words.next_change_ms;
        // A round that runs brings its own message.
        let ends = ends.filter(|_| is_seen && !self.wordings.is_running);
        let ends = ends.map(|at| at.saturating_sub(world.now_ms));
        let reads = self
            .pages
            .next_ms(world.now_ms, &self.local)
            .filter(|_| is_seen);
        let page = ends.into_iter().chain(reads).map(Duration::from_millis);
        page.chain(self.search.next(world)).min()
    }

    // The search for a new version.

    /// Looks for one. `asked` says that somebody waits for the answer.
    pub(super) fn search(&mut self, asked: bool) {
        if asked && self.search.updates.is_installing() {
            // The page says how far that is.
            return;
        }
        if self.search.is_running {
            // An open question says already that there is a new version.
            if asked && !self.search.updates.state().is_under_way() {
                self.search.asked_again = true;
                self.update_changed();
            }
            return;
        }
        self.search.is_running = true;
        self.search.is_asked = asked;
        self.asked += 1;
        let (updates, clock) = (self.search.updates.clone(), self.clock.clone());
        let ctx = self.ctx.clone();
        self.worker.run(
            || Message::Checked(None),
            move |engine| {
                let check = || {
                    let found = engine.check_update();
                    if let Ok(Some((info, _))) = &found {
                        fonts::ensure(&ctx, info.notes.as_deref().unwrap_or_default());
                    }
                    found
                };
                let found = match asked {
                    true => updates.check_now(check),
                    false => updates.check_quietly(check),
                };
                if found.is_ok() {
                    engine.update_checked(clock());
                }
                Message::Checked(found.ok().map(|found| found.map(|found| found.version)))
            },
        );
    }

    /// The search ended. A version that it found is known from now on, also after a restart.
    pub(super) fn searched(&mut self, answer: Option<Option<String>>, world: &World) {
        self.asked -= 1;
        self.search.is_running = false;
        let is_lost = answer.is_none();
        let has_found = matches!(answer, Some(Some(_)));
        match answer {
            None => self.search.not_before = Some(world.now + WAKE_EVERY),
            Some(found) => {
                self.search.not_before = None;
                self.search.answered_ms = Some(world.now_ms);
                if self.memory.update != found {
                    self.memory.update = found;
                    self.write_memory();
                    self.update_changed();
                }
            }
        }
        if std::mem::take(&mut self.search.asked_again) {
            return self.search(true);
        }
        if is_lost {
            let has_failed = matches!(self.search.state, UpdateState::Failed { .. });
            let was_asked = self.search.is_asked && !has_failed;
            if was_asked || self.search.state == UpdateState::Checking {
                // It got lost, so nobody else says how it ended.
                let reason = "the search ended early".to_owned();
                self.search.state = UpdateState::Failed { reason };
            }
            // Also when nothing of it was ever said: the page may still say that it checks.
            self.update_changed();
        }
        if std::mem::take(&mut self.search.then_installs) && has_found {
            self.install_update();
        }
    }

    pub(super) fn update_changed(&mut self) {
        let found = self.memory.update.clone();
        let state = match self.search.asked_again {
            // Somebody waits, also while the quiet one still runs.
            true => UpdateState::Checking,
            false => self.search.state.clone(),
        };
        self.pages.update(state, found);
        let ready = ready_version(&self.search.state, self.memory.update.as_deref());
        let ready = ready.map(str::to_owned);
        // A download changes only its page, and that many times.
        if std::mem::replace(&mut self.search.ready, ready.clone()) != ready {
            self.look();
        }
        self.draw_settings_again();
    }
}

/// Does what was asked for. It can block. `None` when there is nothing to say.
fn answer(ask: Ask, engine: &dyn Engine, at_login: &AtLogin, inbox: &Inbox) -> Option<Answer> {
    Some(match ask {
        Ask::AtLogin(number) => Answer::AtLogin(number, at_login.is_on()),
        Ask::SetAtLogin(on) => {
            let problem = at_login.set(on).err();
            Answer::AtLoginSet(at_login.is_on(), problem)
        }
        Ask::Permission(number) => Answer::Permission(number, engine.notification_permission()),
        Ask::SetNotifications(choices) => Answer::Notifications(engine.set_notifications(choices)),
        Ask::HasLogin(number) => Answer::HasLogin(number, engine.has_login()),
        Ask::Logs => Answer::Logs(engine.process_logs()),
        Ask::SetPlace(place) => {
            let start_at_login = || {
                if let Err(why) = at_login.set(true) {
                    eprintln!("notedown: the start at login was not turned on: {why}");
                }
            };
            let saved = engine.set_place(place.mode, &place.folder, place.address, &start_at_login);
            Answer::Place(saved)
        }
        Ask::Run(run) => Answer::Ran(match run {
            Run::Start => engine.start_programs(),
            Run::Stop => {
                engine.stop_programs();
                Ok(())
            }
        }),
        Ask::LogIn { email, password } => {
            Answer::LoggedIn(engine.log_in_and_connect(&email, password).map(Box::new))
        }
        Ask::LogOut => Answer::LoggedOut(engine.log_out()),
        Ask::CheckAgain => Answer::CheckedAgain(engine.check()),
        Ask::Open(link) => match (open(link, engine), link) {
            (Ok(()), _) => return None,
            (Err(_), Link::NotificationSettings | Link::WifiSettings) => {
                Answer::NotOpened(link, "System Settings did not open.".to_owned())
            }
            (Err(why), _) => Answer::NotOpened(link, why),
        },
        Ask::OpenPage(page) => match engine.open_own_link(&page) {
            Ok(()) => return None,
            Err(why) => Answer::PageNotOpened(why),
        },
        Ask::Ocr(ask) => Answer::Ocr(ocr_answer(ask, engine)),
        Ask::Model(ask) => Answer::Model(model_answer(&ask, engine)),
        Ask::Hand(place, ask) => Answer::Hand(place, hand_answer(ask, engine, inbox)),
        Ask::CreateAccount {
            name,
            email,
            password,
        } => {
            let made = engine.create_account(&name, &email, password);
            Answer::AccountCreated(made.map(Box::new))
        }
        Ask::Find(number) => Answer::Found(number, engine.find_setups()),
        Ask::SeeFirstSync => Answer::FirstSyncSeen(engine.see_first_sync()),
        Ask::Import(command) => Answer::Import(import_answer(command, engine)),
        // They need no thread of their own.
        Ask::CheckUpdate
        | Ask::InstallUpdate
        | Ask::AnswerUpdate(_)
        | Ask::ChooseFolder(_)
        | Ask::ChooseMarkdown(_) => return None,
    })
}

fn open(link: Link, engine: &dyn Engine) -> Result<(), String> {
    match link {
        // The core knows no page of a router. `Link::router` made sure that it is one at home.
        Link::Router(_) => engine.open_link(&link.url()),
        _ => engine.open_own_link(&link.url()),
    }
}

fn import_answer(command: Command, engine: &dyn Engine) -> Reply {
    match command {
        Command::Run(turn, run) => Reply::Began(turn, engine.begin_job(&run)),
        Command::Pause => Reply::Paused(engine.pause_backup()),
        Command::ReadFolder(number) => Reply::Folder(number, Ok(engine.backup_found())),
        Command::FindFolder(number) => Reply::Found(number, engine.free_backup_folder()),
        Command::ReadSnbak(number) => Reply::Snbak(number, engine.snbak_found()),
        Command::UseSnbak(number, file) => Reply::SnbakUsed(number, engine.use_snbak(&file)),
        Command::ReadJob(turn) => Reply::Job(turn, engine.running_job()),
        // The dialogs need no thread of their own.
        Command::ChooseFolder(_) | Command::ChooseSnbak => Reply::NotChosen,
    }
}

fn ocr_answer(ask: OcrAsk, engine: &dyn Engine) -> OcrAnswer {
    match ask {
        OcrAsk::Pause(choice) => OcrAnswer::Paused(engine.pause_ocr(choice)),
        OcrAsk::Resume => OcrAnswer::Resumed(engine.resume_ocr()),
        OcrAsk::Connect(password) => {
            let answer = engine.connect_ocr(password);
            if answer.is_ok() {
                // Else the page still says for a while that the login is refused.
                engine.check_again();
            }
            OcrAnswer::Connected(answer)
        }
        OcrAsk::SetFolder(folder) => OcrAnswer::FolderSet(engine.set_markdown_folder(folder)),
        OcrAsk::ShowFolder => OcrAnswer::FolderShown(engine.show_markdown_folder()),
        OcrAsk::SetIdle(minutes) => OcrAnswer::Idle(engine.set_model_idle(minutes)),
    }
}

fn model_answer(ask: &ModelAsk, engine: &dyn Engine) -> ModelAnswer {
    match ask {
        ModelAsk::Read(number) => ModelAnswer::Read(*number, Some(engine.model())),
        ModelAsk::Licences => ModelAnswer::Licences(engine.model_licences()),
        ModelAsk::Download => ModelAnswer::Started(engine.pull_model()),
        ModelAsk::Pause => ModelAnswer::Is(Ok(engine.pause_model())),
        ModelAsk::Remove => ModelAnswer::Is(engine.remove_model()),
        ModelAsk::CleanOld => ModelAnswer::Is(engine.clean_old_model()),
    }
}

fn hand_answer(ask: HandAsk, engine: &dyn Engine, inbox: &Inbox) -> HandAnswer {
    match ask {
        HandAsk::Read { number, from } => HandAnswer::Read(number, engine.hand(from.as_deref())),
        HandAsk::Start(job) => HandAnswer::Started(job, engine.start_hand(job)),
        HandAsk::Stop => HandAnswer::Stopped(engine.stop_hand()),
        HandAsk::Save {
            id,
            text,
            leave_out,
        } => HandAnswer::Saved(engine.answer_hand(&id, text.as_deref(), leave_out)),
        HandAsk::Practise(number, count) => {
            let practice = engine.practise(count);
            HandAnswer::Practice(number, practice.map(|practice| practice.sentences))
        }
        HandAsk::Write { number, text, seed } => {
            HandAnswer::Written(number, engine.write_by_hand(&text, seed))
        }
        HandAsk::Swap => HandAnswer::Swapped(engine.swap_hand()),
        HandAsk::Export => {
            // The core looks at the account before the dialog and after it, so this thread waits for it.
            let target = || {
                let (to, picked) = mpsc::channel();
                inbox.send(Message::Export(engine.save_folder(Saves::Handwriting), to));
                picked.recv().ok()
            };
            HandAnswer::Exported(engine.export_hand(&target))
        }
        HandAsk::Delete => HandAnswer::Deleted(engine.delete_hand()),
    }
}
