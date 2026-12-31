//! The settings window: the sidebar with its pages, and the open one. The caller gives it the whole window
//! and does what it asks for.
//!
//! What can change is in the [`Settings`] of the model, which the pages call by themselves. What they only
//! read are the [`Words`]. A page is a function that draws into its column and adds what it wants to
//! [`Page::asks`].

mod about;
mod account;
pub mod address;
mod agents;
mod general;
mod handwriting;
mod ink;
mod model_files;
mod notifications;
mod ocr;
mod server;
mod server_form;
mod setup;
mod supernote;

use egui::{Context, Rect, Response, ScrollArea, TextureHandle, Ui, UiBuilder, vec2};
use notedown_app_model::SettingsPage;
use notedown_app_model::memory::OpensWith;
use notedown_app_model::panel::Mark;
use notedown_app_model::settings::pages::GROUPS;
use notedown_app_model::settings::{Ask, Link, Row, Settings, Tone, Words};
use notedown_app_model::time::LocalTime;

use crate::icons::Icon;
use crate::widgets::{
    self, Kind, Line, Secret, State, group_name, live_text_unseen, nav_row, page_title, rule,
    settings_row, state_line, state_mark,
};
use crate::{bidi, metrics, theme};

/// What the window wants of the app.
pub enum Action {
    Ask(Ask),
    OpensWith(OpensWith),
    /// The library at its recycle bin.
    OpenBin,
}

/// What the window shows and does not change.
pub struct Around<'a> {
    pub words: &'a Words,
    pub opens_with: OpensWith,
    pub now_ms: u64,
    pub local: &'a dyn LocalTime,
}

/// The window while it is open.
#[derive(Default)]
pub struct Window {
    /// The page of the last frame.
    page: Option<SettingsPage>,
    password: Secret,
    /// The password belongs to this round, see [`Settings::place_round`].
    round: u64,
    /// The field of the password takes the focus with the next frame.
    to_password: bool,
    icon: Option<TextureHandle>,
    /// The frame in which the page opened.
    opened_at: u64,
    /// How far below the top of the page the control stands that had the focus last.
    focus_at: f32,
    /// How far the page is scrolled in the next pass, when it says that itself.
    scroll_to: Option<f32>,
    hand: handwriting::Seen,
    setup: setup::Seen,
}

/// What a page draws with.
struct Page<'a> {
    settings: &'a mut Settings,
    words: &'a Words,
    opens_with: OpensWith,
    now_ms: u64,
    local: &'a dyn LocalTime,
    /// The kind of the button that most people want here. In the setup only one step has a main button.
    main: Kind,
    window: &'a mut Window,
    /// Where the page begins, which moves when it scrolls.
    top: f32,
    actions: Vec<Action>,
}

impl Page<'_> {
    fn asks(&mut self, asks: Vec<Ask>) {
        self.actions.extend(asks.into_iter().map(Action::Ask));
    }

    fn open_link(&mut self, link: Link) {
        let asks = self.settings.open_link(link);
        self.asks(asks);
    }
}

impl Window {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        settings: &mut Settings,
        around: &Around<'_>,
    ) -> Vec<Action> {
        let all = ui.max_rect();
        let side = all.with_max_x(all.left() + metrics::SETTINGS_SIDEBAR_W);
        let place = all.with_min_x(side.right());
        let p = theme::palette(ui);
        ui.painter().rect_filled(place, 0.0, p.background);
        ui.painter().rect_filled(side, 0.0, p.side);

        let mut asks = Vec::new();
        if let Some(page) = sidebar(ui, side, settings.page()) {
            asks = settings.show(page);
        }
        let open = settings.page();
        self.opens(ui.ctx(), open);
        // It was typed for the server from before.
        if std::mem::replace(&mut self.round, settings.place_round()) != settings.place_round() {
            self.password.clear();
        }
        let scroll_to = self.scroll_to.take();
        let mut page = Page {
            settings,
            words: around.words,
            opens_with: around.opens_with,
            now_ms: around.now_ms,
            local: around.local,
            main: Kind::Main,
            window: self,
            top: 0.0,
            actions: Vec::new(),
        };
        page.asks(asks);
        let builder = UiBuilder::new().max_rect(place);
        ui.scope_builder(builder, |ui| {
            theme::fade_nothing(ui);
            // The bar is always there when the page is higher than the window: a cut row alone does not
            // say that there is more.
            ui.spacing_mut().scroll.dormant_handle_opacity = metrics::BAR_AT_REST;
            // Each page has its own place in its scroll area.
            let mut area = ScrollArea::vertical()
                .id_salt(("page", open.id()))
                .auto_shrink(false);
            if let Some(to) = scroll_to {
                area = area.vertical_scroll_offset(to);
            }
            area.show(ui, |ui| {
                let width = (place.width() - metrics::SETTINGS_PAD.x - metrics::SETTINGS_PAD.x)
                    .min(metrics::SETTINGS_ROW_W);
                page.top = ui.max_rect().top();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(metrics::SETTINGS_PAD.x);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = vec2(metrics::SPACE_8, metrics::SPACE_8);
                        ui.set_width(width);
                        ui.add_space(metrics::SETTINGS_PAD.y);
                        draw(ui, open, &mut page);
                        // The last thing has its own room below. More would only make a page that
                        // fits scroll a little.
                        ui.add_space(metrics::SPACE_16);
                    });
                });
            });
        });
        page.actions
    }

    /// Looks whether `page` is another one than in the last frame.
    fn opens(&mut self, ctx: &Context, page: SettingsPage) {
        let frame = ctx.cumulative_frame_nr();
        let before = self.page.replace(page);
        if before != Some(page) {
            self.opened_at = frame;
            self.close(ctx);
        }
        // What had the focus on the page before is no control that this one misses.
        let is_new = frame <= self.opened_at + 1;
        if before.is_none() || (is_new && widgets::focus_is_gone(ctx)) {
            widgets::forget_focus(ctx);
        }
    }

    /// The fields for handwriting that were drawn.
    #[cfg(test)]
    pub(crate) fn hand_fields(&self) -> &[egui::Id] {
        self.hand.fields()
    }

    /// Nothing that somebody typed stays when the page or the window goes.
    pub fn close(&mut self, ctx: &Context) {
        self.password.clear();
        self.to_password = false;
        self.hand.forget(ctx);
        self.setup = setup::Seen::default();
        self.scroll_to = None;
    }
}

/// The page that somebody clicked.
fn sidebar(ui: &mut Ui, side: Rect, open: SettingsPage) -> Option<SettingsPage> {
    let place = side.with_min_y(side.top() + metrics::SIDEBAR_TOP);
    let place = place.shrink2(vec2(metrics::SPACE_8, 0.0));
    let mut clicked = None;
    ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
        theme::set_ground(ui, theme::palette(ui).side);
        theme::fade_nothing(ui);
        ScrollArea::vertical()
            .id_salt("sidebar")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = metrics::ROW_GAP;
                for (n, (name, pages)) in GROUPS.into_iter().enumerate() {
                    if n > 0 {
                        ui.add_space(metrics::SPACE_12);
                    }
                    if let Some(name) = name {
                        ui.horizontal(|ui| {
                            ui.add_space(metrics::FIELD_PAD);
                            group_name(ui, name);
                        });
                    }
                    for page in pages {
                        let row = nav_row(ui, icon(*page), page.title(), None, *page == open);
                        if row.clicked() {
                            clicked = Some(*page);
                        }
                    }
                }
                ui.add_space(metrics::SPACE_8);
            });
    });
    clicked
}

fn icon(page: SettingsPage) -> Icon {
    match page {
        SettingsPage::General => Icon::Settings,
        SettingsPage::Notifications => Icon::Info,
        SettingsPage::Supernote => Icon::Notebook,
        SettingsPage::Agents => Icon::Bot,
        SettingsPage::Ocr => Icon::Eye,
        SettingsPage::Handwriting => Icon::Pencil,
        SettingsPage::Server => Icon::Plug,
        SettingsPage::Account => Icon::Link,
        SettingsPage::Setup => Icon::ListChecks,
        SettingsPage::About => Icon::Heart,
    }
}

fn draw(ui: &mut Ui, open: SettingsPage, page: &mut Page<'_>) {
    if open != SettingsPage::About {
        page_title(ui, open.title());
        ui.add_space(metrics::SPACE_4);
    }
    match open {
        SettingsPage::General => general::show(ui, page),
        SettingsPage::Notifications => notifications::show(ui, page),
        SettingsPage::Supernote => supernote::show(ui, page),
        SettingsPage::Agents => agents::show(ui, page),
        SettingsPage::Server => server::show(ui, page),
        SettingsPage::Account => account::show(ui, page),
        SettingsPage::About => about::show(ui, page),
        SettingsPage::Ocr => ocr::show(ui, page),
        SettingsPage::Handwriting => handwriting::show(ui, page),
        SettingsPage::Setup => setup::show(ui, page),
    }
}

// What the pages have in common.

/// The start of the next part of a page, with its name.
fn part(ui: &mut Ui, name: &str) {
    ui.add_space(metrics::SPACE_24);
    group_name(ui, name);
    // It belongs to what follows, which has room above it.
    ui.add_space(-metrics::SPACE_8);
}

/// Rows with a line between each two of them.
fn rows<T>(ui: &mut Ui, all: impl IntoIterator<Item = T>, mut show: impl FnMut(&mut Ui, T)) {
    for (n, one) in all.into_iter().enumerate() {
        if n > 0 {
            rule(ui);
        }
        show(ui, one);
    }
}

/// A row that only says something.
fn row(ui: &mut Ui, row: &Row) {
    let note = row.note.as_deref().unwrap_or_default();
    settings_row(ui, &row.title, note, |ui| {
        let value = row.value.as_deref().unwrap_or_default();
        match row.mark {
            Some(mark) => state_line(ui, state(mark), value),
            None => self::value(ui, value),
        }
    });
}

/// What stands at the right of a row that only says something.
fn value(ui: &mut Ui, text: &str) {
    let ink = theme::palette(ui).ink;
    bidi::sentence(ui, text, metrics::secondary(), ink);
}

/// A state that stands beside a button: in the middle of its height.
fn state_beside(ui: &mut Ui, state: State, text: &str) {
    state_mark(ui, state);
    value(ui, text);
}

/// Gives the focus to the next of these controls when the one that had it is gone or off. They stand in the
/// order of the page.
fn next_focus(ui: &Ui, page: &mut Page<'_>, controls: &[Response]) {
    if let Some(place) = widgets::focus_place(ui.ctx()) {
        page.window.focus_at = place.top() - page.top;
        return;
    }
    if !widgets::focus_is_gone(ui.ctx()) {
        return;
    }
    let on = || controls.iter().filter(|control| control.enabled());
    let below = |control: &&Response| control.rect.bottom() - page.top > page.window.focus_at;
    if let Some(next) = on().find(below).or(on().next_back()) {
        next.request_focus();
    }
}

fn state(mark: Mark) -> State {
    match mark {
        Mark::Fine => State::Fine,
        Mark::Waits => State::Waits,
        Mark::Problem => State::Problem,
        Mark::Off => State::Off,
    }
}

/// The line below the title of a setting. VoiceOver reads it out when it changes, see [`says`].
fn line((text, tone): (&str, Tone)) -> Line<'_> {
    match tone {
        Tone::Plain => text.into(),
        Tone::Fine => Line::State(State::Fine, text),
        Tone::Bad => Line::State(State::Problem, text),
    }
}

/// Lets VoiceOver read out what came of a press. What a line says at rest is not said again.
fn says(ui: &Ui, name: &str, (text, tone): (&str, Tone)) {
    let text = if tone == Tone::Plain { "" } else { text };
    live_text_unseen(ui, name, text);
}

/// Why the last link did not open.
fn not_opened(ui: &mut Ui, page: &Page<'_>) {
    failed(ui, "Links", page.settings.not_opened());
}

/// Why something did not work, below its button. `name` is only for the memory of egui.
fn failed(ui: &mut Ui, name: &str, why: Option<&str>) {
    live_text_unseen(ui, name, why.unwrap_or_default());
    if let Some(why) = why {
        state_line(ui, State::Problem, why);
    }
}
