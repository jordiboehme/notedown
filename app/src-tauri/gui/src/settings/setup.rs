//! The page Setup, from a new Mac to the first sync. The seven steps stand below each other. The controls of a
//! done step are behind its title, the ones of the step that is next are open.

mod head;
mod import;
mod list;
mod stays;

use egui::{Rect, Response, Ui};
use notedown_app_model::settings::checklist::{State as Is, Step, StepId, main_step};
use notedown_app_model::settings::import_flow::View;
use notedown_app_model::settings::setup::{
    ACCOUNT_NOTE, AccountForm, BIN_NOTE, EMAIL_NOTE, INSTRUCTIONS_NOTE, KEEP_OFF, NAME_NOTE, Typed,
};
use notedown_app_model::settings::{Link, Settings, Tone};

use stays::Stays;

use super::{
    Action, Page, address, agents, failed, line, model_files, row, rows, says, server, state_beside,
};
use crate::metrics;
use crate::widgets::{
    self, Button, Kind, Line, Secret, State, banner, button, code_box, keyed_row, live_text_unseen,
    password_field, rule, segmented, settings_row, text_field,
};

/// What the page remembers while it is open.
#[derive(Default)]
pub(super) struct Seen {
    repeat: Secret,
    /// The password for the OCR in step 3. The one of step 2 is [`super::Window`]'s.
    connect: Secret,
    to_connect: bool,
    /// All passwords belong to this round, see `Settings::password_round`.
    round: u64,
    /// The done steps that somebody opened.
    opened: Vec<StepId>,
    /// The steps whose controls were there in the last pass.
    shown: Vec<StepId>,
    /// Those that would be closed now, but somebody works in them.
    held: Vec<StepId>,
    stays: Stays,
    /// What each step said last, and what VoiceOver reads out of it.
    said: Vec<(Is, String)>,
    news: String,
    /// The step with the control that had the focus last.
    focus: Option<StepId>,
    /// It is a field where somebody types, and in view.
    types: bool,
    /// The form of this step was sent, and nobody typed in it since then.
    sent: Option<StepId>,
    /// Where a link was pressed.
    link: Option<StepId>,
}

/// A step after it was drawn.
struct Drawn {
    id: StepId,
    state: Is,
    title: Response,
    place: Rect,
    /// What can take the focus when another control is gone. None of them begins something.
    stops: Vec<Response>,
}

pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    if !page.settings.knows_steps() {
        settings_row(ui, "Setup", "Looking at the setup...", |_| {});
        return;
    }
    let round = page.settings.password_round();
    if std::mem::replace(&mut page.window.setup.round, round) != round {
        page.window.password.clear();
        page.window.setup.repeat.clear();
        page.window.setup.connect.clear();
    }
    let steps = page.settings.steps();
    tell(ui, page, &steps);
    address::alert(ui, page.settings.address.part());
    let next = after_form(ui, page, &steps);
    hold(ui, page, &steps, next.is_some());
    let main = main_step(&steps);
    let has_arrows = steps.iter().any(|step| is_open(page, step).is_some());
    let mut drawn = Vec::new();
    page.window.setup.shown.clear();
    for (n, step) in steps.iter().enumerate() {
        if n > 0 {
            rule(ui);
        }
        page.main = match main == Some(step.id) {
            true => Kind::Main,
            false => Kind::Plain,
        };
        drawn.push(one(ui, page, step, has_arrows));
    }
    keep_place(ui, page, &drawn);
    match next {
        Some(next) => drawn[next].title.request_focus(),
        None => keep_focus(ui, page, &drawn),
    }
}

/// A form that was sent and worked closes its step, unless somebody typed in it after that. Gives the place of the
/// next step then: its title gets the focus. When it did not work, the focus stays where it is. Nothing jumps for
/// somebody who has the focus nowhere and scrolled since the press.
fn after_form(ui: &Ui, page: &mut Page<'_>, steps: &[Step; 7]) -> Option<usize> {
    let step = page.window.setup.sent?;
    let own = step.number() - 1;
    let has_focus = ui.memory(|memory| memory.focused().is_some());
    let is_elsewhere = has_focus && page.window.setup.focus != Some(step);
    if page.settings.is_sending(step) {
        return None;
    }
    let is_over = is_elsewhere || is_changed(page, step);
    // Its status comes a moment after the answer. One that did not work cannot be closed.
    if !is_over && !page.settings.can_fold(&steps[own]) {
        return None;
    }
    let seen = &mut page.window.setup;
    seen.sent = None;
    if is_over {
        return None;
    }
    seen.opened.retain(|one| *one != step);
    if !has_focus && seen.stays.was_scrolled() {
        return None;
    }
    // What was done stays in view above it.
    seen.stays.go_to(own);
    Some(own + 1)
}

/// The step has something that somebody typed and that is not saved.
fn is_changed(page: &Page<'_>, step: StepId) -> bool {
    let seen = &page.window.setup;
    let has_password = match step {
        StepId::Account => !page.window.password.is_empty() || !seen.repeat.is_empty(),
        StepId::Connection => !seen.connect.is_empty(),
        _ => false,
    };
    has_password || page.settings.has_changed_form(step)
}

/// Finds the steps that stay open though they are done or have to wait again: the ones with something that is
/// not saved, and the one with the field where somebody types, until the focus leaves the step. One that waits
/// stays only that long: what is typed is kept, and comes back with it. `goes_on` says that the focus leaves it now.
fn hold(ui: &Ui, page: &mut Page<'_>, steps: &[Step; 7], goes_on: bool) {
    let types = ui.ctx().text_edit_focused();
    let has_focus = ui.memory(|memory| memory.focused().is_some());
    let seen = &page.window.setup;
    let works_in = |step: StepId| {
        !goes_on && has_focus && seen.focus == Some(step) && (types || seen.held.contains(&step))
    };
    let held = steps.iter().filter(|step| {
        let keeps = || step.state != Is::Blocked && is_changed(page, step.id);
        // Nobody works in one that is closed.
        seen.shown.contains(&step.id) && (works_in(step.id) || keeps())
    });
    page.window.setup.held = held.map(|step| step.id).collect();
}

/// The controls of the step are there: `None` for one whose title says only how it is.
fn is_open(page: &Page<'_>, step: &Step) -> Option<bool> {
    let seen = &page.window.setup;
    let is_held = seen.held.contains(&step.id);
    let can_fold = page.settings.can_fold(step) || is_held && step.state == Is::Blocked;
    can_fold.then(|| is_held || seen.opened.contains(&step.id))
}

fn one(ui: &mut Ui, page: &mut Page<'_>, step: &Step, has_arrows: bool) -> Drawn {
    let top = ui.cursor().top();
    let is_open = is_open(page, step);
    let title = head::show(ui, step, is_open, has_arrows);
    ui.add_space(-ui.spacing().item_spacing.y);
    let is_held = page.window.setup.held.contains(&step.id);
    let closes = is_open == Some(true) && title.clicked();
    if closes {
        page.window.setup.opened.retain(|one| *one != step.id);
    } else if is_open.is_some() && title.clicked() {
        page.window.setup.opened.push(step.id);
    }
    let import = match step.id {
        StepId::Import if is_held => page.settings.held_import_view(page.local),
        StepId::Import => page.settings.import_view(page.local),
        _ => None,
    };
    let has_controls = step.shows_controls() || import.is_some() || is_held;
    let mut stops = Vec::new();
    if has_controls && is_open != Some(false) {
        if !closes {
            page.window.setup.shown.push(step.id);
        }
        // Two steps can have a control with the same name.
        let was_sending = page.settings.is_sending(step.id);
        let shown = ui.push_id(step.id.number(), |ui| {
            let stops = body(ui, page, step, import.as_ref());
            ui.add_space(metrics::SPACE_8);
            stops
        });
        stops = shown.inner;
        let seen = &mut page.window.setup;
        if !was_sending && page.settings.is_sending(step.id) {
            seen.sent = Some(step.id);
            seen.stays.begin();
        } else if seen.sent == Some(step.id) && stops.iter().any(Response::changed) {
            seen.sent = None;
        }
    } else if step.id == StepId::Server {
        at_login(ui, page);
    }
    let place = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
    Drawn {
        id: step.id,
        state: step.state,
        title,
        place,
        stops,
    }
}

fn body(ui: &mut Ui, page: &mut Page<'_>, step: &Step, import: Option<&View>) -> Vec<Response> {
    match step.id {
        StepId::Server => place(ui, page),
        StepId::Account => account(ui, page),
        StepId::Connection => connection(ui, page),
        StepId::Model => {
            // Its buttons begin something.
            model_files::show(ui, page);
            Vec::new()
        }
        StepId::Import => {
            let stops = import.map(|view| import::show(ui, page, view));
            not_opened(ui, page, step.id);
            stops.unwrap_or_default()
        }
        StepId::Supernote => {
            supernote(ui, page, step.state == Is::Done);
            Vec::new()
        }
        StepId::Agent => {
            // Without one the line of the step says all.
            if step.state == Is::Done {
                rows(
                    ui,
                    page.words.agents.iter().enumerate(),
                    |ui, (n, agent)| {
                        keyed_row(ui, n, |ui| row(ui, agent));
                    },
                );
                rule(ui);
            }
            agents::config(ui, page);
            Vec::new()
        }
    }
}

// What the whole page does.

/// Lets VoiceOver read out each step that is another one now, once and in one text.
fn tell(ui: &Ui, page: &mut Page<'_>, steps: &[Step; 7]) {
    let seen = &mut page.window.setup;
    let now = steps.iter().map(|step| (step.state, step.line.clone()));
    let now: Vec<_> = now.collect();
    if seen.said != now {
        let others = steps.iter().zip(&seen.said).filter(|(step, before)| {
            // One that waits says nothing new: the one that it waits for does.
            let is_other = (step.state, &step.line) != (before.0, &before.1);
            is_other && step.state != Is::Blocked
        });
        let texts = others.map(|(step, _)| {
            let (_, word) = step.state.mark();
            format!("{}: {word}. {}", step.title(), step.line)
        });
        let texts: Vec<_> = texts.collect();
        // The words stay when only a step that waits changed.
        if !texts.is_empty() {
            seen.news = texts.join(" ");
        }
        seen.said = now;
    }
    live_text_unseen(ui, "Steps, news", &seen.news);
}

/// The page opens with the step that is next at the top of the view. After that, what somebody reads stays
/// where it is when a step above it gets longer or shorter.
fn keep_place(ui: &Ui, page: &mut Page<'_>, drawn: &[Drawn]) {
    let place = drawn
        .iter()
        .flat_map(|step| [step.place.top(), step.place.bottom()]);
    let edges: Vec<_> = place.map(|edge| edge - page.top).collect();
    let scrolled = ui.clip_rect().top() - page.top;
    // Before the first one stands the name of the page.
    let first = page
        .settings
        .first_step()
        .filter(|step| *step != StepId::Server);
    // The space at the end of the page, see `Window::show`.
    let end = ui.spacing().item_spacing.y + metrics::SPACE_16;
    let height = ui.min_rect().bottom() + end - page.top;
    let most = (height - ui.clip_rect().height()).max(0.0);
    let place = |step: StepId| step.number() - 1;
    let field = ui.memory(|memory| memory.focused());
    let field = field.filter(|_| page.window.setup.types && ui.ctx().text_edit_focused());
    let field = field.zip(widgets::focus_place(ui.ctx()));
    let field = field.map(|(id, place)| (id, place.top() - page.top));
    let stays = &mut page.window.setup.stays;
    let Some(to) = stays.next(edges, scrolled, most, first.map(place), field) else {
        return;
    };
    page.window.scroll_to = Some(to);
    ui.ctx().request_discard("the page keeps its place");
}

/// When the control with the focus is gone, a field or a harmless button of its step gets it, and after a step
/// that is done the next one of a later step. Else it goes to the title, which says how the step is: nobody
/// begins something with a second Return.
fn keep_focus(ui: &Ui, page: &mut Page<'_>, drawn: &[Drawn]) {
    let seen = &mut page.window.setup;
    if let Some(place) = widgets::focus_place(ui.ctx()) {
        let has_it = |step: &&Drawn| step.place.contains(place.center());
        seen.focus = drawn.iter().find(has_it).map(|step| step.id);
        // The view can go back to it in the next pass.
        let is_seen = ui.clip_rect().intersects(place) || seen.types && seen.stays.is_moving();
        seen.types = ui.ctx().text_edit_focused() && is_seen;
        return;
    }
    seen.types = false;
    let own = drawn.iter().position(|step| Some(step.id) == seen.focus);
    let Some(own) = own.filter(|_| widgets::focus_is_gone(ui.ctx())) else {
        return;
    };
    let first = |step: &Drawn| step.stops.iter().find(|stop| stop.enabled()).cloned();
    let step = &drawn[own];
    let is_done = step.state == Is::Done;
    let next = match step.id {
        // Their lines say what came of the press.
        StepId::Connection | StepId::Supernote if is_done => None,
        _ => first(step).or_else(|| {
            let mut later = drawn[own + 1..].iter().filter(|_| is_done);
            later.find_map(first)
        }),
    };
    next.as_ref().unwrap_or(&step.title).request_focus();
}

/// A button that opens `link`. What goes wrong with it stands in this step.
fn link(ui: &mut Ui, page: &mut Page<'_>, step: StepId, text: &str, link: Link) -> Response {
    let button = button(ui, text, Kind::Plain);
    if button.clicked() {
        page.window.setup.link = Some(step);
        page.open_link(link);
    }
    button
}

/// VoiceOver says at the button why it is off.
fn says_why(ui: &Ui, button: &Response, off: Option<&'static str>) {
    if let Some(why) = off {
        ui.ctx()
            .accesskit_node_builder(button.id, |node| node.set_description(why));
    }
}

fn not_opened(ui: &mut Ui, page: &Page<'_>, step: StepId) {
    let is_here = page.window.setup.link == Some(step);
    let why = page.settings.failed_link().filter(|_| is_here);
    let why = why.filter(|(link, _)| *link == Link::OtherMachine);
    failed(ui, "Instructions, result", why.map(|(_, why)| why));
    if why.is_some() {
        ui.add_space(metrics::SPACE_12);
    }
}

// Step 1.

fn place(ui: &mut Ui, page: &mut Page<'_>) -> Vec<Response> {
    let mut uses = None;
    for (n, found) in page.settings.found_folders().into_iter().enumerate() {
        keyed_row(ui, n, |ui| {
            settings_row(ui, "Found on this Mac", found.note.as_str(), |ui| {
                if found.is_used {
                    state_beside(ui, State::Fine, "In use");
                    return;
                }
                let can = !page.settings.server.saves();
                let use_it = |ui: &mut Ui| button(ui, "Use it", Kind::Plain);
                let button = ui.add_enabled_ui(can, use_it).inner;
                if button.clicked() {
                    uses = Some(n);
                }
            });
            rule(ui);
        });
    }
    if let Some(n) = uses {
        let asks = page.settings.use_folder(n);
        page.asks(asks);
    }
    let fields = server::place(ui, page, Settings::choose_where);
    if page.settings.server.form.runs == notedown_app_model::settings::server::Where::Elsewhere {
        rule(ui);
        settings_row(ui, "Instructions", INSTRUCTIONS_NOTE, |ui| {
            let title = Link::OtherMachine.title();
            link(ui, page, StepId::Server, title, Link::OtherMachine);
        });
        not_opened(ui, page, StepId::Server);
    }
    start(ui, page);
    at_login(ui, page);
    if page.settings.is_local() {
        let failed = page.settings.failed_link();
        let pressed = address::show(ui, page.settings.address.part(), None, failed);
        if let Some(link) = pressed {
            page.open_link(link);
        }
    }
    fields
}

fn start(ui: &mut Ui, page: &mut Page<'_>) {
    let note = page.settings.start_note();
    says(ui, "Start, result", note.unwrap_or(("", Tone::Plain)));
    let Some(note) = note else { return };
    let is_busy = page.settings.server.runs().is_some();
    let can = page.settings.server.can_run();
    rule(ui);
    let button = settings_row(ui, "Start", line(note), |ui| {
        ui.add_enabled_ui(can || is_busy, |ui| {
            let text = if is_busy { "Starting..." } else { "Start" };
            // The place is right already, so this is the next thing to do.
            Button::new(text, Kind::Plain)
                .id("Start")
                .busy(is_busy)
                .show(ui)
        })
        .inner
    });
    if button.clicked() {
        let asks = page.settings.start_server();
        page.asks(asks);
    }
}

/// Notedown turned it on by itself, so it says that also when the step is done and closed.
fn at_login(ui: &mut Ui, page: &Page<'_>) {
    if let Some(note) = page.settings.at_login_note() {
        rule(ui);
        settings_row(ui, "Start at login", Line::State(State::Fine, note), |_| {});
    }
}

// Step 2.

fn account(ui: &mut Ui, page: &mut Page<'_>) -> Vec<Response> {
    let mut fields = Vec::new();
    if page.settings.is_local() {
        let all = AccountForm::ALL;
        let form = page.settings.account_form();
        let mut chosen = all.iter().position(|one| *one == form).unwrap_or_default();
        settings_row(ui, "Account", ACCOUNT_NOTE, |ui| {
            segmented(ui, "Account", &mut chosen, &all.map(AccountForm::title))
        });
        if all[chosen] != form {
            page.settings.choose_account_form(all[chosen]);
        }
        rule(ui);
    }
    let creates = page.settings.account_form() == AccountForm::Create;
    fields.push(settings_row(ui, "E-mail", EMAIL_NOTE, |ui| {
        text_field(ui, "E-mail", &mut page.settings.account.email)
    }));
    rule(ui);
    if creates {
        fields.push(settings_row(ui, "Account name", NAME_NOTE, |ui| {
            let mut name = page.settings.account_name();
            let field = text_field(ui, "Account name", &mut name);
            if field.changed() {
                page.settings.name_account(name);
            }
            field
        }));
        rule(ui);
    }
    let password = settings_row(ui, "Password", "", |ui| {
        password_field(ui, "Password", &mut page.window.password)
    });
    if std::mem::take(&mut page.window.to_password) {
        password.request_focus();
    }
    fields.push(password);
    rule(ui);
    if creates {
        fields.push(settings_row(ui, "Repeat the password", "", |ui| {
            password_field(ui, "Repeat the password", &mut page.window.setup.repeat)
        }));
        rule(ui);
    }
    send(ui, page, creates, &fields);
    if let Some(command) = page.settings.account_command() {
        rule(ui);
        no_account(ui, page, &command);
    }
    fields
}

fn send(ui: &mut Ui, page: &mut Page<'_>, creates: bool, fields: &[Response]) {
    let is_busy = page.settings.account.logs_in();
    let can = page.settings.can_send_account();
    let (note, tone) = page.settings.account_note();
    let step = StepId::Account;
    let (note, tone) = page.settings.waiting_note(step, (&note, tone));
    says(ui, "Log in, result", (&note, tone));
    let (title, text, busy) = match creates {
        true => (
            "Create the account",
            "Create account",
            "Creating the account...",
        ),
        false => ("Log in", "Log in", "Logging in..."),
    };
    let pressed = settings_row(ui, title, line((&note, tone)), |ui| {
        ui.add_enabled_ui(can || is_busy, |ui| {
            let text = if is_busy { busy } else { text };
            let mut button = Button::new(text, page.main).id("Send").busy(is_busy);
            for field in fields {
                button = button.on_return(field);
            }
            let shown = button.show(ui);
            says_why(ui, &shown, page.settings.waits(step));
            shown.clicked()
        })
        .inner
    });
    let repeat = &page.window.setup.repeat;
    let typed = Typed {
        has_password: !page.window.password.is_empty(),
        // The field takes no line break.
        is_one_line: true,
        is_same: !creates || page.window.password.is_same(repeat),
    };
    // What is typed stays while it is not right.
    if pressed && page.settings.check_account(typed) {
        page.window.setup.repeat.clear();
        page.window.to_password = true;
        let asks = page.settings.send_account(page.window.password.take());
        page.asks(asks);
    }
}

fn no_account(ui: &mut Ui, page: &mut Page<'_>, command: &str) {
    let note = page.settings.command_note();
    says(ui, "Command, result", note);
    let copies = settings_row(ui, "No account yet?", line(note), |ui| {
        let copies = button(ui, "Copy", Kind::Plain).clicked();
        let title = Link::OtherMachine.title();
        link(ui, page, StepId::Account, title, Link::OtherMachine);
        copies
    });
    not_opened(ui, page, StepId::Account);
    code_box(ui, "Command for the other machine", command);
    if copies && let Some(command) = page.settings.copy_account_command() {
        ui.copy_text(command);
    }
}

// Step 3.

fn connection(ui: &mut Ui, page: &mut Page<'_>) -> Vec<Response> {
    let answers = page.settings.connection_rows();
    rows(ui, &answers, row);
    rule(ui);
    let is_busy = page.settings.is_checking();
    let note = page.settings.check_note();
    says(ui, "Check again, result", note);
    let check = settings_row(ui, "Check again", line(note), |ui| {
        Button::new("Check again", Kind::Plain)
            .busy(is_busy)
            .show(ui)
    });
    if check.clicked() {
        let asks = page.settings.check_again();
        page.asks(asks);
    }
    connect(ui, page).into_iter().collect()
}

/// Gives the field of the password.
fn connect(ui: &mut Ui, page: &mut Page<'_>) -> Option<Response> {
    let connect = page.settings.connect_row();
    let has_field = connect.as_ref().is_some_and(|one| one.button.is_some());
    let step = StepId::Connection;
    let off = page.settings.waits(step).filter(|_| has_field);
    let note = connect
        .as_ref()
        .map_or(("", Tone::Plain), |one| (one.note.as_str(), one.tone));
    let (note, tone) = match off {
        Some(_) => page.settings.waiting_note(step, note),
        None => (note.0.to_owned(), note.1),
    };
    let note = (note.as_str(), tone);
    says(ui, "Connect, result", note);
    if !has_field {
        // What was typed goes together with its field.
        page.window.setup.connect.clear();
        page.window.setup.to_connect = false;
    }
    let connect = connect.as_ref()?;
    let is_busy = page.settings.ocr.connects();
    rule(ui);
    let password = connect.button.map(|_| {
        let password = settings_row(ui, "Password", "", |ui| {
            password_field(ui, "Password", &mut page.window.setup.connect)
        });
        rule(ui);
        password
    });
    if let Some(password) = &password
        && std::mem::take(&mut page.window.setup.to_connect)
    {
        password.request_focus();
    }
    let pressed = settings_row(ui, "Connect the OCR", line(note), |ui| {
        let (Some(text), Some(password)) = (connect.button, &password) else {
            return false;
        };
        let can = off.is_none() && !page.window.setup.connect.is_empty();
        ui.add_enabled_ui(is_busy || can, |ui| {
            let text = if is_busy { "Connecting..." } else { text };
            let shown = Button::new(text, page.main)
                .id("Connect")
                .busy(is_busy)
                .on_return(password)
                .show(ui);
            says_why(ui, &shown, off);
            shown.clicked()
        })
        .inner
    });
    if pressed {
        let asks = page.settings.connect_ocr(page.window.setup.connect.take());
        page.window.setup.to_connect = true;
        page.asks(asks);
    }
    password
}

// Step 6.

fn supernote(ui: &mut Ui, page: &mut Page<'_>, is_done: bool) {
    let sync = page.settings.first_sync();
    let device = page.settings.device_rows();
    let problem = page.settings.sync_problem();
    let has_note = sync.note.is_some();
    // The box about the writing is its own line.
    let ends = |ui: &mut Ui, goes_on: bool| {
        if is_done && goes_on {
            rule(ui);
        }
    };
    if !sync.banner.is_empty() {
        banner(ui, State::Problem, &sync.banner.join(" "));
        settings_row(ui, "Recycle bin", BIN_NOTE, |ui| {
            let open = button(ui, "Open the recycle bin", page.main);
            if open.clicked() {
                page.actions.push(Action::OpenBin);
            }
            let seen = button(ui, "I have seen this", Kind::Plain);
            if seen.clicked() {
                let asks = page.settings.see_first_sync();
                page.asks(asks);
            }
        });
        ends(ui, has_note || problem.is_some() || !device.is_empty());
    }
    if let Some((note, tone)) = &sync.note {
        settings_row(ui, "First sync", line((note, *tone)), |_| {});
        ends(ui, problem.is_some() || !device.is_empty());
    }
    let note = (problem.as_deref().unwrap_or_default(), Tone::Bad);
    says(ui, "Problem, result", note);
    if problem.is_some() {
        settings_row(ui, "Problem", line(note), |_| {});
        ends(ui, !device.is_empty());
    }
    if !is_done {
        banner(ui, State::Waits, KEEP_OFF);
    }
    rows(ui, &device, row);
}
