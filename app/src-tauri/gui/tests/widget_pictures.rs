//! Pictures of the controls. `UPDATE_SNAPSHOTS=1` writes them, and then somebody looks at them.

mod common;

use common::{THEMES, compare, montage, window};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, Pos2, Theme, Ui, Vec2, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, SnapshotResults, try_image_snapshot};
use notedown_gui::icons::Icon;
use notedown_gui::widgets::{
    Answer, Button, Kind, Line, Secret, State, TextField, banner, button, code_box, drop_down,
    footer, group_name, icon_button, labelled, link, menu_button, nav_row, notes_box, page_title,
    password_field, progress, question, question_in, rule, segmented, settings_row, sheet,
    state_line, switch, text_field, tick_box,
};
use notedown_gui::{metrics, theme};

fn ground(ui: &mut Ui) {
    let ground = theme::palette(ui).background;
    ui.painter().rect_filled(ui.max_rect(), 0.0, ground);
}

fn page(ui: &mut Ui, margin: f32, add: impl FnOnce(&mut Ui)) {
    ground(ui);
    egui::Frame::new().inner_margin(margin).show(ui, add);
}

const STATES: [&str; 5] = ["Rest", "Pointer", "Pressed", "Focus", "Off"];

type Draw = fn(&mut Ui);

const CONTROLS: [(&str, Draw); 17] = [
    ("Main button", |ui| {
        _ = button(ui, "Open Library", Kind::Main)
    }),
    ("Button", |ui| _ = button(ui, "Add Files...", Kind::Plain)),
    ("Danger", |ui| _ = button(ui, "Delete", Kind::Danger)),
    ("Busy", |ui| {
        Button::new("Logging in", Kind::Main).busy(true).show(ui);
    }),
    ("Icon", |ui| _ = icon_button(ui, Icon::Settings, "Settings")),
    ("Link", |ui| _ = link(ui, "Licences")),
    ("Switch, on", |ui| _ = switch(ui, &mut true, "On")),
    ("Switch, not on", |ui| _ = switch(ui, &mut false, "Not on")),
    ("Tick box", |ui| {
        _ = tick_box(ui, &mut true, "Show the text")
    }),
    ("Not ticked", |ui| {
        _ = tick_box(ui, &mut false, "Show the text")
    }),
    ("Drop-down", |ui| {
        drop_down(ui, "Free", &mut 0, &["After 5 minutes", "After 1 hour"]);
    }),
    ("Menu", |ui| {
        _ = menu_button(ui, "Pause OCR", "Pause OCR", &["For 1 Hour"])
    }),
    ("Choice", |ui| {
        segmented(ui, "Search in", &mut 0, &["Folder", "All"]);
    }),
    ("Search", |ui| {
        let mut text = String::new();
        TextField::new("Search", &mut text)
            .hint("Search all notes")
            .icon(Icon::Search)
            .width(150.0)
            .show(ui);
    }),
    ("Field", |ui| {
        let mut text = "mia@example.com".to_owned();
        TextField::new("E-mail", &mut text).width(150.0).show(ui);
    }),
    ("Place", |ui| {
        nav_row(ui, Icon::Notebook, "New", Some("3"), false);
    }),
    ("Place, chosen", |ui| {
        nav_row(ui, Icon::Eye, "OCR", None, true);
    }),
];

const CELL: Vec2 = vec2(170.0, 44.0);
const NAMES_W: f32 = 120.0;

/// A window with one control in one state.
fn cell(theme: Theme, draw: Draw, state: &str) -> Harness<'static> {
    let off = state == "Off";
    let mut window = window(theme, CELL, move |ui| {
        page(ui, 8.0, |ui| {
            ui.add_enabled_ui(!off, draw);
        });
    });
    let middle = pos2(40.0, 22.0);
    match state {
        "Pointer" => window.hover_at(middle),
        "Pressed" => {
            window.hover_at(middle);
            window.drag_at(middle);
        }
        "Focus" => window.key_press(Key::Tab),
        _ => {}
    }
    window.run_steps(4);
    window
}

#[test]
fn every_control_in_every_state() {
    let size = vec2(
        NAMES_W + CELL.x * STATES.len() as f32,
        CELL.y * (CONTROLS.len() + 1) as f32,
    );
    let mut results = SnapshotResults::new();
    for (theme, ending) in THEMES {
        let names = window(theme, size, move |ui| {
            ground(ui);
            let p = theme::palette(ui);
            let write = |at: Pos2, text: &str| {
                let align = egui::Align2::LEFT_CENTER;
                ui.painter()
                    .text(at, align, text, metrics::small_medium(), p.muted);
            };
            for (i, state) in STATES.iter().enumerate() {
                write(pos2(NAMES_W + 8.0 + CELL.x * i as f32, 22.0), state);
            }
            for (i, (name, _)) in CONTROLS.iter().enumerate() {
                write(pos2(16.0, CELL.y * (i as f32 + 1.5)), name);
            }
        });
        let mut cells = vec![(Pos2::ZERO, names)];
        for (row, (_, draw)) in CONTROLS.iter().enumerate() {
            for (column, state) in STATES.iter().enumerate() {
                let x = NAMES_W + CELL.x * column as f32;
                let at = pos2(x, CELL.y * (row + 1) as f32);
                cells.push((at, cell(theme, *draw, state)));
            }
        }
        let picture = montage(size, &mut cells);
        results.add(try_image_snapshot(
            &picture,
            format!("widgets-states-{ending}"),
        ));
    }
}

/// The rows of the approved picture 5, and the parts that have no states.
#[test]
fn a_page_of_the_settings() {
    compare("widgets-page", vec2(780.0, 910.0), |ui| {
        ground(ui);
        let p = theme::palette(ui);
        let side = ui.max_rect().with_max_x(metrics::SETTINGS_SIDEBAR_W);
        ui.painter().rect_filled(side, 0.0, p.side);
        let builder = egui::UiBuilder::new().max_rect(side.shrink2(vec2(8.0, 20.0)));
        ui.scope_builder(builder, |ui| {
            theme::set_ground(ui, p.side);
            ui.spacing_mut().item_spacing.y = metrics::ROW_GAP;
            nav_row(ui, Icon::Settings, "General", None, false);
            nav_row(ui, Icon::Info, "Notifications", None, false);
            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                group_name(ui, "Your notes");
            });
            nav_row(ui, Icon::Notebook, "Supernote", Some("3"), false);
            nav_row(ui, Icon::Eye, "OCR", None, true);
            ui.add_space(20.0);
            for (state, text) in [
                (State::Fine, "In sync, 4 min ago"),
                (State::Waits, "2 pages wait"),
                (State::Problem, "The OCR has stopped"),
                (State::Off, "Not set up yet"),
            ] {
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    state_line(ui, state, text);
                });
            }
        });
        let content = ui.max_rect().with_min_x(metrics::SETTINGS_SIDEBAR_W);
        let builder = egui::UiBuilder::new().max_rect(content.shrink2(vec2(32.0, 24.0)));
        ui.scope_builder(builder, |ui| {
            page_title(ui, "OCR");
            banner(ui, State::Waits, "The OCR waits until the import is done.");
            let line = "All pages are read. The last one took 9 seconds.";
            settings_row(ui, "Reading", line, |ui| {
                let _ = menu_button(ui, "Pause OCR", "Pause OCR", &["For 1 Hour"]);
            });
            rule(ui);
            let line = "The model leaves the memory when there is nothing to read.";
            settings_row(ui, "Free the memory", line, |ui| {
                let times = ["After 5 minutes", "After 15 minutes"];
                drop_down(ui, "Free the memory", &mut 0, &times);
            });
            rule(ui);
            let path = "/Users/mia/Documents/Notes from the Supernote/Garden and house/Markdown";
            settings_row(ui, "Markdown folder", Line::Path(path), |ui| {
                button(ui, "Choose...", Kind::Plain);
            });
            rule(ui);
            let line = Line::State(State::Problem, "The server does not answer.");
            settings_row(ui, "Server", line, |ui| {
                segmented(ui, "Server", &mut 0, &["This Mac", "Another machine"]);
            });
            rule(ui);
            settings_row(ui, "Download", "", |ui| {
                progress(ui, "Download", Some(0.42), "of 2.7 GB");
            });
            rule(ui);
            settings_row(ui, "Import", "", |ui| {
                progress(ui, "Import", None, "Counting");
            });
            code_box(ui, "Command", "brew install jordiboehme/tap/notedown");
            footer(ui, "Notedown runs this command for you when it can.");
            let notes = "New: a page can be read again with another model.\n\n\
                Fixed: a formula right after a Japanese sign was not found. The search did not \
                find words with an accent when they were typed without one.\n\n\
                Thanks to all who sent a page that was hard to read.\n\n\
                The next version comes in spring.";
            notes_box(ui, "Notes", notes);
            ui.add_space(16.0);
            let answers = [Answer::safe("Keep"), Answer::new("Forget", Kind::Danger)];
            let line = "The app forgets the login. The server keeps all notes.";
            let _ = question_in(ui, "Forget this login?", line, &answers);
        });
    });
}

/// The longest words there are, in a narrow window and with text at 200 percent.
#[test]
fn long_texts_at_double_size() {
    let mut results = SnapshotResults::new();
    for (theme, ending) in THEMES {
        let mut window = window(theme, vec2(780.0, 1060.0), |ui| {
            page(ui, 20.0, |ui| {
                page_title(ui, "Benachrichtigungseinstellungen");
                banner(
                    ui,
                    State::Problem,
                    "Die Texterkennung wurde angehalten, weil der Arbeitsspeicher nicht reicht.",
                );
                let line = "Das Modell verlässt den Arbeitsspeicher, wenn es nichts zu lesen gibt.";
                settings_row(ui, "Arbeitsspeicherfreigabeverzögerung", line, |ui| {
                    let times = ["Nach fünfundvierzig Minuten Untätigkeit", "Nie"];
                    drop_down(ui, "Freigabe", &mut 0, &times);
                });
                rule(ui);
                settings_row(ui, "Serverstandort", "", |ui| {
                    let places = ["Dieser Computer", "Ein anderer Computer"];
                    segmented(ui, "Serverstandort", &mut 1, &places);
                });
                rule(ui);
                settings_row(ui, "Beim Anmelden öffnen", "Startet mit dem Mac.", |ui| {
                    switch(ui, &mut true, "Beim Anmelden öffnen");
                });
                let text = "Datenschutzgrundverordnungskonforme Übertragung";
                tick_box(ui, &mut true, text);
                button(ui, "Benachrichtigungseinstellungen öffnen", Kind::Plain);
                nav_row(
                    ui,
                    Icon::Bot,
                    "Zugriffsberechtigungsverwaltung für alle",
                    Some("1234"),
                    true,
                );
            });
        });
        window.ctx.set_zoom_factor(2.0);
        window.run();
        window.snapshot(format!("widgets-long-{ending}"));
        results.extend_harness(&mut window);
    }
}

fn cmd_a(window: &mut Harness<'_>) {
    window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.run();
}

/// What opens on top: a list, the menu of a text, a question and a form.
#[test]
fn what_opens_on_top_of_a_window() {
    const HALF: Vec2 = vec2(400.0, 300.0);
    let mut results = SnapshotResults::new();
    for (theme, ending) in THEMES {
        let mut list = window(theme, HALF, |ui| {
            page(ui, 20.0, |ui| {
                let times = [
                    "After 1 minute",
                    "After 5 minutes",
                    "After 15 minutes",
                    "After 1 hour",
                ];
                drop_down(ui, "Free the memory", &mut 1, &times);
                ui.add_space(12.0);
                button(ui, "Below the list", Kind::Plain);
            });
        });
        list.key_press(Key::Tab);
        list.run();
        list.key_press(Key::Space);
        list.run();
        list.key_press(Key::ArrowDown);
        list.run();

        let mut text = "Garden plan".to_owned();
        let mut menu = window(theme, HALF, move |ui| {
            page(ui, 20.0, |ui| {
                text_field(ui, "Name", &mut text);
            });
        });
        menu.get_by_label("Name").click();
        menu.run();
        cmd_a(&mut menu);
        menu.get_by_label("Name").click_secondary();
        menu.run();
        menu.get_by_role_and_label(Role::MenuItem, "Copy").hover();
        menu.run();

        let mut asks = window(theme, HALF, |ui| {
            page(ui, 20.0, |ui| {
                button(ui, "Open Library", Kind::Main);
            });
            let line = "The files in the bin are gone after that, also on the Supernote.";
            let answers = [
                Answer::safe("Cancel"),
                Answer::new("Empty Bin", Kind::Danger),
            ];
            let _ = question(ui.ctx(), "Empty the recycle bin?", line, &answers);
        });
        asks.run();

        let (mut email, mut secret) = ("mia@example.com".to_owned(), Secret::default());
        let mut form = window(theme, HALF, move |ui| {
            page(ui, 20.0, |_| {});
            let _ = sheet(ui.ctx(), "Log in", |ui| {
                labelled(ui, "E-mail", |ui, name| text_field(ui, name, &mut email));
                labelled(ui, "Password", |ui, name| {
                    password_field(ui, name, &mut secret)
                });
                button(ui, "Log In", Kind::Main);
            });
        });
        form.get_by_label("Password").focus();
        form.run();
        form.event(Event::Text("not a real one".to_owned()));
        form.run();
        assert!(form.get_by_label("Password").accesskit_node().is_focused());

        let mut cells = [
            (Pos2::ZERO, list),
            (pos2(HALF.x, 0.0), menu),
            (pos2(0.0, HALF.y), asks),
            (HALF.to_pos2(), form),
        ];
        let picture = montage(HALF * 2.0, &mut cells);
        results.add(try_image_snapshot(
            &picture,
            format!("widgets-top-{ending}"),
        ));
    }
}
