//! The settings: what their pages ask for and what comes back, the words of the status in them, and the
//! search for a new version.

use std::sync::Arc;
use std::time::{Duration, Instant};

use notedown_app_core::update::latest::Download;
use notedown_app_core::update::{CHECK_EVERY_MS, UpdateState, Updates, WAKE_EVERY, should_check};
use notedown_app_model::settings::server::Run;
use notedown_app_model::settings::{Answer, Ask, Link, Words};

use super::super::autostart::AtLogin;
use super::super::engine::Engine;
use super::super::inbox::{Inbox, Message};
use super::{Effect, State, World, settings_id};
use crate::fonts;
use crate::settings::Action;

/// When the next search for a new version comes, and what the last one found.
pub(super) struct Search {
    updates: Arc<Updates<Download>>,
    pub state: UpdateState,
    is_running: bool,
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
            is_running: false,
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
    pub(super) fn settings_ask(&mut self, action: Action, out: &mut Vec<Effect>) {
        match action {
            Action::Ask(ask) => self.do_asks(vec![ask], out),
            Action::OpensWith(opens_with) => {
                self.memory.opens_with = opens_with;
                self.write_memory();
            }
        }
        self.ctx.request_repaint_of(settings_id());
    }

    pub(super) fn do_asks(&mut self, asks: Vec<Ask>, out: &mut Vec<Effect>) {
        for ask in asks {
            match ask {
                Ask::ChooseFolder(from) => self.ask_folder(from, out),
                Ask::CheckUpdate => self.search(true),
                ask => {
                    self.asked += 1;
                    let lost = ask.lost();
                    let at_login = self.at_login.clone();
                    self.worker.run(
                        move || Message::Answer(Some(Box::new(lost))),
                        move |engine| Message::Answer(answer(ask, engine, &at_login).map(Box::new)),
                    );
                }
            }
        }
    }

    pub(super) fn answered(&mut self, answer: Answer, now_ms: u64, out: &mut Vec<Effect>) {
        self.config_changed();
        let asks = self.pages.answer(answer, now_ms);
        self.do_asks(asks, out);
        self.ctx.request_repaint_of(settings_id());
    }

    /// The config can be another one now.
    pub(super) fn config_changed(&mut self) {
        let config = self.engine.config();
        if self.config != config {
            self.config = config.clone();
            self.pages.know(config);
            self.look_at_settings();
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
        let mcp = self.pages.mcp_config();
        self.worker.run(
            move || Message::Words(number, None),
            move |_| {
                let words = Words::new(status.as_deref(), &config, clock(), &local);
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
            self.ctx.request_repaint_of(settings_id());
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
        let reads = self.pages.next_ms(world.now_ms).filter(|_| is_seen);
        let page = ends.into_iter().chain(reads).map(Duration::from_millis);
        page.chain(self.search.next(world)).min()
    }

    // The search for a new version.

    /// Looks for one. `asked` says that somebody waits for the answer.
    pub(super) fn search(&mut self, asked: bool) {
        if self.search.is_running {
            if asked {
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
    }

    pub(super) fn update_changed(&mut self) {
        let found = self.memory.update.clone();
        let state = match self.search.asked_again {
            // Somebody waits, also while the quiet one still runs.
            true => UpdateState::Checking,
            false => self.search.state.clone(),
        };
        self.pages.update(state, found);
        self.look();
        self.ctx.request_repaint_of(settings_id());
    }
}

/// Does what was asked for. It can block. `None` when there is nothing to say.
fn answer(ask: Ask, engine: &dyn Engine, at_login: &AtLogin) -> Option<Answer> {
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
        Ask::Open(link) => match (engine.open_link(link.url()), link) {
            (Ok(()), _) => return None,
            (Err(_), Link::NotificationSettings) => {
                Answer::NotOpened("System Settings did not open.".to_owned())
            }
            (Err(why), _) => Answer::NotOpened(why),
        },
        // They need no thread of their own.
        Ask::CheckUpdate | Ask::ChooseFolder(_) => return None,
    })
}
