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
mod notifications;
mod server;
mod server_form;
mod supernote;

use egui::{Rect, ScrollArea, TextureHandle, Ui, UiBuilder, vec2};
use notedown_app_model::SettingsPage;
use notedown_app_model::memory::OpensWith;
use notedown_app_model::panel::Mark;
use notedown_app_model::settings::pages::GROUPS;
use notedown_app_model::settings::{Ask, Link, Row, Settings, Tone, Words};

use crate::icons::Icon;
use crate::widgets::{
    Line, Secret, State, group_name, live_text_unseen, nav_row, page_title, rule, settings_row,
    state_line,
};
use crate::{bidi, metrics, theme};

/// What the window wants of the app.
pub enum Action {
    Ask(Ask),
    OpensWith(OpensWith),
}

/// What the window shows and does not change.
pub struct Around<'a> {
    pub words: &'a Words,
    pub opens_with: OpensWith,
}

/// The window while it is open.
#[derive(Default)]
pub struct Window {
    /// The page of the last frame.
    page: Option<SettingsPage>,
    password: Secret,
    /// The field of the password takes the focus with the next frame.
    to_password: bool,
    icon: Option<TextureHandle>,
}

/// What a page draws with.
struct Page<'a> {
    settings: &'a mut Settings,
    words: &'a Words,
    opens_with: OpensWith,
    window: &'a mut Window,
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
        if self.page.replace(open) != Some(open) {
            self.password.clear();
            self.to_password = false;
        }
        let mut page = Page {
            settings,
            words: around.words,
            opens_with: around.opens_with,
            window: self,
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
            ScrollArea::vertical()
                .id_salt(("page", open.id()))
                .auto_shrink(false)
                .show(ui, |ui| {
                    let width = (place.width() - metrics::SETTINGS_PAD.x - metrics::SETTINGS_PAD.x)
                        .min(metrics::SETTINGS_ROW_W);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(metrics::SETTINGS_PAD.x);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing =
                                vec2(metrics::SPACE_8, metrics::SPACE_8);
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
        // These pages have only their name until they are made.
        SettingsPage::Ocr | SettingsPage::Handwriting | SettingsPage::Setup => {}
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
            None => {
                let ink = theme::palette(ui).ink;
                bidi::sentence(ui, value, metrics::secondary(), ink);
            }
        }
    });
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
