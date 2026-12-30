//! The controls: their names, their keys, their focus, and that they are still when nothing changes.

mod common;

use std::cell::{Cell, RefCell};
use std::time::Duration;

use common::{THEMES, cmd, focused, press, window};
use egui::accesskit::{HasPopup, Role, Toggled};
use egui::{Event, Key, OutputCommand, Rect, Ui, Vec2, ViewportCommand, ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use notedown_gui::icons::Icon;
use notedown_gui::theme;
use notedown_gui::widgets::{
    Answer, Button, Kind, Line, Secret, State, TextField, banner, button, code_box, drop_down,
    entered, footer, group_name, icon_button, icon_menu_button, link, live_text, menu_button,
    nav_row, page_title, password_field, progress, question, question_in, rule, segmented,
    settings_row, sheet, state_line, state_mark, switch, text_field, tick_box,
};

const SIZE: Vec2 = vec2(500.0, 400.0);

/// Draws in the light theme.
fn light<'a>(draw: impl FnMut(&mut Ui) + 'a) -> Harness<'a> {
    window(THEMES[0].0, SIZE, draw)
}

/// Draws a control with room around it for the ring.
fn inset(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().inner_margin(20.0).show(ui, add);
}

/// A control that counts how often it was pressed: its name, its role and how it is drawn.
type Control = (&'static str, Role, fn(&mut Ui) -> bool);

/// Everything that is pressed with Space and Return.
const PRESSED: &[Control] = &[
    ("Open Library", Role::Button, |ui| {
        button(ui, "Open Library", Kind::Main).clicked()
    }),
    ("Cancel", Role::Button, |ui| {
        button(ui, "Cancel", Kind::Plain).clicked()
    }),
    ("Delete", Role::Button, |ui| {
        button(ui, "Delete", Kind::Danger).clicked()
    }),
    ("Settings", Role::Button, |ui| {
        icon_button(ui, Icon::Settings, "Settings").clicked()
    }),
    ("GitHub", Role::Link, |ui| link(ui, "GitHub").clicked()),
    ("Start at login", Role::Switch, |ui| {
        switch(ui, &mut false, "Start at login").changed()
    }),
    ("Show the text", Role::CheckBox, |ui| {
        tick_box(ui, &mut false, "Show the text").changed()
    }),
    ("All notes", Role::Button, |ui| {
        nav_row(ui, Icon::Layers, "All notes", None, false).clicked()
    }),
];

#[test]
fn a_control_has_a_name_and_a_role_and_works_with_mouse_and_keys() {
    for &(name, role, draw) in PRESSED {
        let count = Cell::new(0);
        let mut window = light(|ui| {
            inset(ui, |ui| count.set(count.get() + usize::from(draw(ui))));
        });
        let size = window.get_by_role_and_label(role, name).rect().size();
        assert!(size.min_elem() >= 24.0, "{name}: {size}");

        press(&mut window, Key::Tab);
        assert_eq!(focused(&window).as_deref(), Some(name), "Tab");
        press(&mut window, Key::Space);
        assert_eq!(count.get(), 1, "{name}: Space");
        press(&mut window, Key::Enter);
        assert_eq!(count.get(), 2, "{name}: Return");
        window.get_by_role_and_label(role, name).click();
        window.run();
        assert_eq!(count.get(), 3, "{name}: a click");
    }
}

#[test]
fn a_control_that_is_off_does_nothing() {
    for &(name, role, draw) in PRESSED {
        let count = Cell::new(0);
        let mut window = light(|ui| {
            inset(ui, |ui| {
                ui.add_enabled_ui(false, |ui| {
                    count.set(count.get() + usize::from(draw(ui)));
                });
            });
        });
        press(&mut window, Key::Tab);
        let node = window.get_by_role_and_label(role, name);
        assert!(!node.is_focused(), "{name}");
        assert!(node.accesskit_node().is_disabled(), "{name}");
        node.click();
        press(&mut window, Key::Space);
        press(&mut window, Key::Enter);
        assert_eq!(count.get(), 0, "{name}");
    }
}

/// The colour of the picture at a place in points.
fn colour(picture: &image::RgbaImage, x: f32, y: f32) -> [u8; 4] {
    picture.get_pixel((x * 2.0) as u32, (y * 2.0) as u32).0
}

/// Everything that Tab can reach, with the round corners and the inside of a control left out.
const REACHED: &[Control] = &[
    ("After", Role::ComboBox, |ui| {
        drop_down(ui, "After", &mut 0, &["1 minute", "5 minutes"]).changed()
    }),
    ("Pause OCR", Role::Button, |ui| {
        menu_button(ui, "Pause OCR", "Pause OCR", &["For 1 Hour"]).is_some()
    }),
    ("Pause", Role::Button, |ui| {
        icon_menu_button(ui, Icon::Pause, "Pause", "Pause", &["For 1 Hour"]).is_some()
    }),
    ("E-mail", Role::TextInput, |ui| {
        text_field(ui, "E-mail", &mut String::new()).changed()
    }),
    ("Password", Role::PasswordInput, |ui| {
        password_field(ui, "Password", &mut Secret::default()).changed()
    }),
];

#[test]
fn the_focus_is_a_ring_of_ink_around_the_control() {
    for (theme, _) in THEMES {
        for &(name, role, draw) in PRESSED.iter().chain(REACHED) {
            let mut window = window(theme, vec2(300.0, 70.0), |ui| {
                let ground = theme::palette(ui).background;
                ui.painter().rect_filled(ui.max_rect(), 0.0, ground);
                inset(ui, |ui| _ = draw(ui));
            });
            let rect = window.get_by_role_and_label(role, name).rect();
            // Two points of room, then two points of ink, above the control. The ring of a tick
            // box is around the box, the one of a switch around its track.
            let (x, y) = match role {
                Role::CheckBox => (rect.left() + 7.5, rect.center().y - 7.5),
                Role::Switch => (rect.center().x, rect.center().y - 11.0),
                _ => (rect.center().x, rect.top()),
            };
            let ink = theme::palette_for(theme).ink.to_array();
            let ground = theme::palette_for(theme).background.to_array();
            let ring = |window: &mut Harness<'_>| {
                let picture = window.render().unwrap();
                (colour(&picture, x, y - 1.0), colour(&picture, x, y - 3.0))
            };
            assert_eq!(ring(&mut window), (ground, ground), "{name}, without focus");
            press(&mut window, Key::Tab);
            let node = window.get_by_role_and_label(role, name);
            assert!(node.is_focused(), "{name}");
            assert_eq!(ring(&mut window), (ground, ink), "{name}, with focus");
        }
    }
}

#[test]
fn a_busy_button_keeps_the_focus_and_does_nothing() {
    let (busy, count) = (Cell::new(false), Cell::new(0));
    let mut window = light(|ui| {
        inset(ui, |ui| {
            let text = if busy.get() { "Logging in" } else { "Log In" };
            let button = Button::new(text, Kind::Main)
                .id("log in")
                .busy(busy.get())
                .show(ui);
            if button.clicked() {
                count.set(count.get() + 1);
                busy.set(true);
            }
        });
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Enter);
    press(&mut window, Key::Enter);
    window.get_by_label("Logging in").click();
    window.run();
    assert_eq!(count.get(), 1);
    press(&mut window, Key::Tab);
    press(&mut window, Key::Enter);
    let node = window.get_by_label("Logging in");
    assert!(node.is_focused());
    assert!(node.accesskit_node().is_busy());
    assert_eq!(count.get(), 1);
    busy.set(false);
    window.run();
    assert!(window.get_by_label("Log In").is_focused());
}

#[test]
fn a_switch_and_a_tick_box_tell_their_state() {
    let on = Cell::new(false);
    let mut window = light(|ui| {
        inset(ui, |ui| {
            let mut value = on.get();
            switch(ui, &mut value, "Start at login");
            tick_box(ui, &mut value, "Show the text");
            on.set(value);
        });
    });
    let toggled = |window: &Harness<'_>, name| {
        let node = window.get_by_label(name);
        node.accesskit_node().toggled()
    };
    assert_eq!(toggled(&window, "Start at login"), Some(Toggled::False));
    window.get_by_label("Start at login").click();
    window.run();
    assert!(on.get());
    assert_eq!(toggled(&window, "Start at login"), Some(Toggled::True));
    assert_eq!(toggled(&window, "Show the text"), Some(Toggled::True));
    window.get_by_label("Show the text").click();
    window.run();
    assert!(!on.get());
}

const TIMES: [&str; 4] = [
    "After 1 minute",
    "After 5 minutes",
    "After 15 minutes",
    "After 1 hour",
];

/// A window with a drop-down and a button after it.
fn times(chosen: &Cell<usize>) -> Harness<'_> {
    light(move |ui| {
        inset(ui, |ui| {
            let mut value = chosen.get();
            let changed = drop_down(ui, "Free the memory", &mut value, &TIMES).changed();
            assert_eq!(changed, value != chosen.get());
            chosen.set(value);
            button(ui, "Next", Kind::Plain);
        });
    })
}

#[test]
fn a_drop_down_works_with_the_keys() {
    let chosen = Cell::new(1);
    let mut window = times(&chosen);
    let node = window.get_by_role_and_label(Role::ComboBox, "Free the memory");
    assert_eq!(node.value().as_deref(), Some("After 5 minutes"));
    assert_eq!(node.accesskit_node().has_popup(), Some(HasPopup::Listbox));
    press(&mut window, Key::Tab);
    for open in [Key::Space, Key::Enter, Key::ArrowDown, Key::ArrowUp] {
        press(&mut window, open);
        assert_eq!(
            focused(&window).as_deref(),
            Some("After 5 minutes"),
            "{open:?}"
        );
        let ticked = window.get_by_role_and_label(Role::MenuItemRadio, "After 5 minutes");
        assert_eq!(ticked.accesskit_node().toggled(), Some(Toggled::True));
        press(&mut window, Key::ArrowDown);
        assert_eq!(focused(&window).as_deref(), Some("After 15 minutes"));
        press(&mut window, Key::Escape);
        assert_eq!(focused(&window).as_deref(), Some("Free the memory"));
        assert!(window.query_by_label("After 1 hour").is_none());
        assert_eq!(chosen.get(), 1, "Escape changes nothing");
    }

    // The list ends at both ends, and the other keys go straight there.
    press(&mut window, Key::Space);
    for (key, at) in [
        (Key::End, 3),
        (Key::ArrowDown, 3),
        (Key::Home, 0),
        (Key::ArrowUp, 0),
        (Key::ArrowDown, 1),
        (Key::ArrowDown, 2),
    ] {
        press(&mut window, key);
        assert_eq!(focused(&window).as_deref(), Some(TIMES[at]), "{key:?}");
    }
    press(&mut window, Key::Enter);
    assert_eq!(chosen.get(), 2);
    assert_eq!(focused(&window).as_deref(), Some("Free the memory"));
    assert!(window.query_by_label("After 1 hour").is_none(), "closed");

    press(&mut window, Key::Space);
    press(&mut window, Key::Tab);
    assert!(window.query_by_label("After 1 hour").is_none(), "closed");
    assert_eq!(focused(&window).as_deref(), Some("Free the memory"));
    assert_eq!(chosen.get(), 2);
}

#[test]
fn a_drop_down_works_with_the_mouse() {
    let chosen = Cell::new(1);
    let mut window = times(&chosen);
    let open = |window: &mut Harness<'_>| {
        window
            .get_by_role_and_label(Role::ComboBox, "Free the memory")
            .click();
        window.run();
    };
    open(&mut window);
    window.get_by_label("After 15 minutes").hover();
    window.run();
    assert_eq!(focused(&window).as_deref(), Some("After 15 minutes"));
    window.get_by_label("After 1 hour").click();
    window.run();
    assert_eq!(chosen.get(), 3);
    assert!(window.query_by_label("After 1 minute").is_none());
    assert_eq!(focused(&window), None, "no ring after a click");

    open(&mut window);
    open(&mut window);
    assert!(window.query_by_label("After 1 minute").is_none(), "closed");
    open(&mut window);
    window.hover_at(egui::pos2(450.0, 380.0));
    window.drag_at(egui::pos2(450.0, 380.0));
    window.drop_at(egui::pos2(450.0, 380.0));
    window.run();
    assert!(window.query_by_label("After 1 minute").is_none(), "closed");
    assert_eq!(chosen.get(), 3);
}

#[test]
fn a_menu_button_gives_what_was_chosen() {
    let chosen = RefCell::new(Vec::new());
    let mut window = light(|ui| {
        inset(ui, |ui| {
            let entries = ["For 1 Minute", "For 5 Minutes"];
            chosen
                .borrow_mut()
                .extend(menu_button(ui, "Pause OCR", "Pause OCR", &entries));
            let icon = icon_menu_button(ui, Icon::Pause, "Pause", "Pause", &entries);
            chosen.borrow_mut().extend(icon.map(|i| i + 10));
        });
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Space);
    press(&mut window, Key::ArrowDown);
    press(&mut window, Key::Space);
    assert_eq!(*chosen.borrow(), [1]);
    window.get_by_label("Pause").click();
    window.run();
    window
        .get_by_role_and_label(Role::MenuItem, "For 1 Minute")
        .click();
    window.run();
    assert_eq!(*chosen.borrow(), [1, 10]);
}

#[test]
fn a_choice_is_one_stop_and_the_arrows_change_it() {
    let chosen = Cell::new(0);
    let mut window = light(|ui| {
        inset(ui, |ui| {
            let mut value = chosen.get();
            segmented(ui, "Search in", &mut value, &["This folder", "Everywhere"]);
            chosen.set(value);
            button(ui, "Next", Kind::Plain);
        });
    });
    window.get_by_role_and_label(Role::RadioGroup, "Search in");
    press(&mut window, Key::Tab);
    assert_eq!(focused(&window).as_deref(), Some("This folder"));
    press(&mut window, Key::ArrowRight);
    assert_eq!(chosen.get(), 1);
    assert_eq!(focused(&window).as_deref(), Some("Everywhere"));
    press(&mut window, Key::ArrowRight);
    assert_eq!(chosen.get(), 1, "it ends there");
    press(&mut window, Key::ArrowUp);
    assert_eq!(chosen.get(), 0);
    press(&mut window, Key::Tab);
    assert_eq!(focused(&window).as_deref(), Some("Next"));
    let part = window.get_by_role_and_label(Role::RadioButton, "Everywhere");
    assert_eq!(part.accesskit_node().toggled(), Some(Toggled::False));
    part.click();
    window.run();
    assert_eq!(chosen.get(), 1);
}

#[test]
fn a_text_field_takes_text_up_to_its_limit_and_return_keeps_the_focus() {
    let (text, returns) = (RefCell::new(String::new()), Cell::new(0));
    let mut window = light(|ui| {
        inset(ui, |ui| {
            let mut value = text.borrow_mut();
            let field = TextField::new("Name", &mut value).hint("A name").longest(5);
            let field = field.show(ui);
            returns.set(returns.get() + usize::from(entered(&field)));
        });
    });
    press(&mut window, Key::Enter);
    assert_eq!(returns.get(), 0, "without the focus");
    window.get_by_label("Name").click();
    window.run();
    window.event(Event::Text("Müllers".to_owned()));
    window.run();
    assert_eq!(*text.borrow(), "Mülle");
    press(&mut window, Key::Enter);
    assert_eq!(returns.get(), 1);
    assert!(window.get_by_label("Name").is_focused());
    assert_eq!(window.get_by_label("Name").rect().size(), vec2(240.0, 28.0));
}

/// What was copied in the last frame.
fn copied(window: &Harness<'_>) -> Option<String> {
    let commands = &window.output().platform_output.commands;
    commands.iter().find_map(|command| match command {
        OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    })
}

fn wants_paste(window: &Harness<'_>) -> bool {
    let output = &window.output().viewport_output[&ViewportId::ROOT];
    output.commands.contains(&ViewportCommand::RequestPaste)
}

/// The entries of the open menu.
fn menu(window: &Harness<'_>) -> Vec<String> {
    let entries = window.query_all_by_role(Role::MenuItem);
    entries
        .filter_map(|entry| entry.accesskit_node().label())
        .collect()
}

fn right_click(window: &mut Harness<'_>, name: &str) {
    window.get_by_label(name).click_secondary();
    window.run();
}

/// Clicks an entry and stops at the frame in which something happens.
fn choose(window: &mut Harness<'_>, entry: &str, done: impl Fn(&Harness<'_>) -> bool) {
    window.get_by_role_and_label(Role::MenuItem, entry).click();
    for _ in 0..10 {
        window.step();
        if done(window) {
            return;
        }
    }
    panic!("{entry} did nothing");
}

#[test]
fn a_right_click_in_a_field_offers_what_applies() {
    let text = RefCell::new(String::new());
    let mut window = light(|ui| {
        inset(ui, |ui| {
            text_field(ui, "Name", &mut text.borrow_mut());
        });
    });
    right_click(&mut window, "Name");
    assert_eq!(menu(&window), ["Paste"]);
    press(&mut window, Key::Escape);
    assert_eq!(menu(&window), [""; 0]);
    assert!(
        window.get_by_label("Name").is_focused(),
        "one press, one end"
    );

    window.event(Event::Text("Garden plan".to_owned()));
    window.run();
    right_click(&mut window, "Name");
    assert_eq!(menu(&window), ["Paste", "Select All"]);
    window.get_by_label("Select All").click();
    window.run();
    right_click(&mut window, "Name");
    assert_eq!(menu(&window), ["Cut", "Copy", "Paste", "Select All"]);
    choose(&mut window, "Copy", |w| copied(w).is_some());
    assert_eq!(copied(&window).unwrap(), "Garden plan");
    window.run();
    assert_eq!(*text.borrow(), "Garden plan");

    // A press in the menu that ends beside it only closes it, the text keeps the focus.
    right_click(&mut window, "Name");
    let copy = window.get_by_role_and_label(Role::MenuItem, "Copy").rect();
    // The same for a click on the edge of the menu.
    let edge = copy.left_center() - vec2(3.0, 0.0);
    window.hover_at(edge);
    window.drag_at(edge);
    window.drop_at(edge);
    window.run();
    assert!(window.get_by_label("Name").is_focused(), "on the edge");
    let at = copy.center();
    window.hover_at(at);
    window.drag_at(at);
    window.run();
    assert!(window.get_by_label("Name").is_focused(), "while pressed");
    window.drop_at(egui::pos2(450.0, 380.0));
    window.run();
    assert_eq!(menu(&window), [""; 0]);
    assert!(window.get_by_label("Name").is_focused(), "after it");

    // What was selected is still selected, and Paste replaces it.
    right_click(&mut window, "Name");
    choose(&mut window, "Paste", wants_paste);
    window.event(Event::Paste("Workshop".to_owned()));
    window.run();
    assert_eq!(*text.borrow(), "Workshop");

    cmd(&mut window, Key::A);
    right_click(&mut window, "Name");
    // The keys work too.
    press(&mut window, Key::ArrowDown);
    window.key_press(Key::Enter);
    window.step();
    window.run();
    assert_eq!(*text.borrow(), "", "Cut");
}

#[test]
fn a_code_box_can_be_read_and_copied_but_not_changed() {
    let long = "notedown-server --config /etc/notedown/server.toml\n".repeat(40);
    let mut window = light(|ui| {
        inset(ui, |ui| {
            code_box(ui, "Command", "brew install notedown");
            code_box(ui, "Log", &long);
        });
    });
    let rect = window.get_by_label("Log").rect();
    let button = window.get_all_by_label("Copy").nth(1).unwrap().rect();
    assert!(button.bottom() < SIZE.y, "{button}");
    assert!(rect.height() > 240.0, "it scrolls: {rect}");

    press(&mut window, Key::Tab);
    let node = window.get_by_label("Command");
    assert!(node.is_focused());
    assert!(node.accesskit_node().is_read_only());
    window.event(Event::Text("x".to_owned()));
    press(&mut window, Key::Backspace);
    let text = window.get_by_label("Command").value();
    assert_eq!(text.as_deref(), Some("brew install notedown"));

    right_click(&mut window, "Command");
    assert_eq!(menu(&window), ["Select All"]);
    window.get_by_label("Select All").click();
    window.run();
    right_click(&mut window, "Command");
    assert_eq!(menu(&window), ["Copy", "Select All"]);
    press(&mut window, Key::Escape);

    window.get_all_by_label("Copy").next().unwrap().click();
    for _ in 0..5 {
        window.step();
        if copied(&window).is_some() {
            break;
        }
    }
    assert_eq!(copied(&window).as_deref(), Some("brew install notedown"));
    window.run_steps(2);
    window.get_by_label("Copied");
    let wait = next_frame(&window);
    let end = Duration::ZERO..=Duration::from_millis(1500);
    assert!(
        !wait.is_zero() && end.contains(&wait),
        "one frame at the end: {wait:?}"
    );
    window.run_steps(120);
    assert!(window.query_by_label("Copied").is_none());
}

#[test]
fn a_progress_tells_its_share_and_a_wrong_number_is_no_share() {
    let share = Cell::new(Some(0.426));
    let mut window = light(|ui| {
        inset(ui, |ui| {
            progress(ui, "Download", share.get(), "of 2.7 GB");
        });
    });
    let value = |window: &Harness<'_>| {
        let node = window.get_by_role_and_label(Role::ProgressIndicator, "Download");
        node.accesskit_node().numeric_value()
    };
    assert_eq!(value(&window), Some(42.0));
    window.get_by_value("42 % of 2.7 GB");
    for (wrong, shown) in [
        (Some(7.0), Some(100.0)),
        (Some(f32::NAN), None),
        (None, None),
    ] {
        share.set(wrong);
        window.run();
        assert_eq!(value(&window), shown);
    }
    share.set(Some(0.999));
    window.run();
    window.get_by_value("99 % of 2.7 GB");
}

/// How long until egui wants the next frame.
fn next_frame(window: &Harness<'_>) -> Duration {
    window.output().viewport_output[&ViewportId::ROOT].repaint_delay
}

#[test]
fn a_progress_moves_only_when_its_share_changes_and_not_with_less_motion() {
    let share = Cell::new(Some(0.2));
    let mut window = light(|ui| {
        inset(ui, |ui| {
            progress(ui, "Download", share.get(), "");
        });
    });
    assert_eq!(next_frame(&window), Duration::MAX);
    share.set(Some(0.8));
    window.step();
    assert_eq!(next_frame(&window), Duration::ZERO, "it moves");
    window.run();
    assert_eq!(next_frame(&window), Duration::MAX, "and stops");

    theme::set_less_motion(&window.ctx, true);
    window.run();
    share.set(Some(0.5));
    window.step();
    assert_eq!(next_frame(&window), Duration::MAX, "less motion");
    share.set(None);
    window.run();
    window.step();
    assert_eq!(next_frame(&window), Duration::MAX, "nobody knows the share");
}

/// Everything there is, in one window.
fn everything(ui: &mut Ui, text: &mut String, secret: &mut Secret) {
    inset(ui, |ui| {
        page_title(ui, "OCR");
        group_name(ui, "Your notes");
        nav_row(ui, Icon::Eye, "OCR", Some("3"), true);
        banner(ui, State::Problem, "The server does not answer.");
        ui.horizontal(|ui| {
            button(ui, "Try Again", Kind::Main);
            button(ui, "Cancel", Kind::Plain);
            button(ui, "Delete", Kind::Danger);
            Button::new("Logging in", Kind::Main).busy(true).show(ui);
            icon_button(ui, Icon::Settings, "Settings");
            link(ui, "GitHub");
        });
        settings_row(
            ui,
            "Start at login",
            "Notedown starts with the Mac.",
            |ui| switch(ui, &mut true, "Start at login"),
        );
        rule(ui);
        settings_row(ui, "Free the memory", Line::Path("~/Notes"), |ui| {
            drop_down(ui, "Free the memory", &mut 1, &TIMES);
            let _ = menu_button(ui, "Pause OCR", "Pause OCR", &TIMES);
            let _ = icon_menu_button(ui, Icon::Pause, "Pause", "Pause", &TIMES);
        });
        segmented(ui, "Search in", &mut 0, &["This folder", "Everywhere"]);
        tick_box(ui, &mut true, "Show the text");
        text_field(ui, "E-mail", text);
        password_field(ui, "Password", secret);
        progress(ui, "Download", Some(0.4), "of 2.7 GB");
        progress(ui, "Start", None, "Starting");
        code_box(ui, "Command", "brew install notedown");
        for state in State::ALL {
            state_mark(ui, state);
            state_line(ui, state, "In sync");
        }
        live_text(ui, "Login", "Logged in.");
        footer(ui, "Everything stays on this Mac.");
        let _ = question_in(ui, "Empty the bin?", "", &[Answer::safe("Cancel")]);
    });
}

#[test]
fn a_window_with_everything_asks_for_no_frame_while_nothing_happens() {
    let (mut text, mut secret) = (String::new(), Secret::default());
    let mut window = window(THEMES[1].0, vec2(700.0, 1400.0), |ui| {
        everything(ui, &mut text, &mut secret);
        let _ = question(
            ui.ctx(),
            "Log out?",
            "The login goes away.",
            &[Answer::safe("Cancel"), Answer::new("Log Out", Kind::Danger)],
        );
    });
    for _ in 0..5 {
        window.step();
        assert_eq!(next_frame(&window), Duration::MAX);
    }
}

#[test]
fn a_field_with_the_focus_asks_for_no_frame_either() {
    let (mut text, mut secret) = (String::new(), Secret::default());
    let mut window = window(THEMES[0].0, vec2(700.0, 1400.0), |ui| {
        everything(ui, &mut text, &mut secret);
    });
    for name in ["E-mail", "Password", "Command"] {
        window.get_by_label(name).focus();
        window.run();
        window.event(Event::Text("a".to_owned()));
        window.run();
        assert!(window.get_by_label(name).is_focused());
        for _ in 0..5 {
            window.step();
            assert_eq!(next_frame(&window), Duration::MAX, "{name}");
        }
    }
}

const ANSWERS: [Answer<'_>; 2] = [
    Answer::safe("Keep Running"),
    Answer::new("Quit", Kind::Danger),
];

/// A window with a button, a question that the button asks, and the answers that were given.
fn asks<'a>(open: &'a Cell<bool>, given: &'a RefCell<Vec<usize>>) -> Harness<'a> {
    light(move |ui| {
        inset(ui, |ui| {
            button(ui, "Before", Kind::Plain);
            if button(ui, "Ask", Kind::Plain).clicked() {
                open.set(true);
            }
        });
        if open.get() {
            let line = "The Supernote can't sync while Notedown is closed.";
            if let Some(answer) = question(ui.ctx(), "Quit Notedown?", line, &ANSWERS) {
                given.borrow_mut().push(answer);
                open.set(false);
            }
        }
    })
}

#[test]
fn a_question_holds_the_focus_and_escape_is_the_safe_answer() {
    let (open, given) = (Cell::new(false), RefCell::new(Vec::new()));
    let mut window = asks(&open, &given);
    let ask = |window: &mut Harness<'_>| {
        window.get_by_label("Ask").focus();
        window.run();
        press(window, Key::Enter);
    };
    ask(&mut window);
    let dialog = window.get_by_role_and_label(Role::AlertDialog, "Quit Notedown?");
    assert!(dialog.accesskit_node().is_modal());
    assert_eq!(focused(&window).as_deref(), Some("Keep Running"));
    for next in ["Quit", "Keep Running", "Quit"] {
        press(&mut window, Key::Tab);
        assert_eq!(focused(&window).as_deref(), Some(next));
    }
    // Nothing below it can be pressed, and a click beside it is no answer.
    window.get_by_label("Before").click();
    window.run();
    assert!(open.get() && given.borrow().is_empty());

    press(&mut window, Key::Escape);
    assert_eq!(*given.borrow(), [0]);
    assert_eq!(
        focused(&window).as_deref(),
        Some("Ask"),
        "the focus is back"
    );

    ask(&mut window);
    assert_eq!(focused(&window).as_deref(), Some("Keep Running"), "again");
    press(&mut window, Key::Enter);
    ask(&mut window);
    window.get_by_label("Quit").click();
    window.run();
    assert_eq!(*given.borrow(), [0, 0, 1]);
    assert_eq!(focused(&window).as_deref(), Some("Ask"));
}

#[test]
fn a_question_in_a_page_has_the_safe_answer_first_too() {
    let given = RefCell::new(Vec::new());
    let open = Cell::new(false);
    let mut window = light(|ui| {
        inset(ui, |ui| {
            if button(ui, "Ask", Kind::Plain).clicked() {
                open.set(true);
            }
            if open.get()
                && let Some(answer) = question_in(ui, "Forget it?", "It is gone then.", &ANSWERS)
            {
                given.borrow_mut().push(answer);
                open.set(false);
            }
            // Escape was for the question, not for the window.
            if ui.input(|input| input.key_pressed(Key::Escape)) {
                given.borrow_mut().push(100);
            }
        });
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Enter);
    window.get_by_role_and_label(Role::AlertDialog, "Forget it?");
    assert_eq!(focused(&window).as_deref(), Some("Keep Running"));
    press(&mut window, Key::Escape);
    assert_eq!(*given.borrow(), [0]);
    assert_eq!(focused(&window).as_deref(), Some("Ask"));
}

#[test]
fn a_sheet_gives_the_focus_to_its_first_control_and_escape_closes_one_thing() {
    let (open, chosen) = (Cell::new(false), Cell::new(0));
    let mut window = light(|ui| {
        inset(ui, |ui| {
            if button(ui, "Add", Kind::Plain).clicked() {
                open.set(true);
            }
        });
        if open.get() {
            let shown = sheet(ui.ctx(), "Another server", |ui| {
                let mut value = chosen.get();
                ui.label("Where is it?");
                drop_down(ui, "Place", &mut value, &["This Mac", "Another machine"]);
                chosen.set(value);
                if button(ui, "Done", Kind::Main).clicked() {
                    ui.close();
                }
            });
            open.set(!shown.closed);
        }
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Enter);
    window.get_by_role_and_label(Role::Dialog, "Another server");
    assert_eq!(focused(&window).as_deref(), Some("Place"));
    for next in ["Done", "Place"] {
        press(&mut window, Key::Tab);
        assert_eq!(focused(&window).as_deref(), Some(next));
    }
    // The first Escape is for the list, the second for the sheet.
    press(&mut window, Key::Space);
    assert_eq!(focused(&window).as_deref(), Some("This Mac"));
    press(&mut window, Key::Escape);
    assert!(open.get());
    assert_eq!(focused(&window).as_deref(), Some("Place"));
    press(&mut window, Key::Escape);
    assert!(!open.get());
    assert_eq!(focused(&window).as_deref(), Some("Add"));

    press(&mut window, Key::Enter);
    assert!(
        window.query_by_label("This Mac").is_none(),
        "the key that opened the sheet does not press its first control"
    );
    window.get_by_label("Done").click();
    window.run();
    assert!(!open.get());
    assert_eq!(focused(&window).as_deref(), Some("Add"));
}

#[test]
fn escape_closes_only_the_question_on_top_of_a_sheet() {
    let (sheet_open, asked) = (Cell::new(true), Cell::new(false));
    let mut window = light(|ui| {
        if sheet_open.get() {
            let shown = sheet(ui.ctx(), "Another server", |ui| {
                if button(ui, "Done", Kind::Main).clicked() {
                    asked.set(true);
                }
            });
            sheet_open.set(!shown.closed);
        }
        if asked.get() && question(ui.ctx(), "Really?", "", &ANSWERS).is_some() {
            asked.set(false);
        }
    });
    press(&mut window, Key::Enter);
    assert_eq!(focused(&window).as_deref(), Some("Keep Running"));
    press(&mut window, Key::Escape);
    assert!(!asked.get() && sheet_open.get());
    assert_eq!(focused(&window).as_deref(), Some("Done"));
    press(&mut window, Key::Escape);
    assert!(!sheet_open.get());
}

/// The parts of a row never lie on each other and never leave the row, however wide it is.
#[test]
fn a_row_with_long_words_and_large_text_does_not_break() {
    let title = "Arbeitsspeicherfreigabeverzögerung";
    let line =
        "Das Texterkennungsmodell verlässt den Arbeitsspeicher, wenn es nichts zu lesen gibt.";
    let text = "Benachrichtigungseinstellungen öffnen";
    for zoom in [1.0, 2.0] {
        for width in [700.0, 520.0, 360.0, 300.0] {
            let mut window = window(THEMES[0].0, vec2(width, 600.0) * zoom, |ui| {
                inset(ui, |ui| {
                    settings_row(ui, title, line, |ui| button(ui, text, Kind::Plain));
                    button(ui, "Next", Kind::Plain);
                });
            });
            window.ctx.set_zoom_factor(zoom);
            window.run();
            // kittest gives places in points of the window.
            let rect = |label: &str| {
                let node = window.query_by_label(label);
                node.unwrap_or_else(|| window.get_by_value(label)).rect()
            };
            let parts = [title, line, text, "Next"].map(rect);
            let inside =
                Rect::from_min_max(egui::pos2(20.0, 20.0), egui::pos2(width - 20.0, 600.0));
            for (i, a) in parts.iter().enumerate() {
                assert!(inside.expand(0.5).contains_rect(*a), "{width}: {i} {a}");
                for (j, b) in parts.iter().enumerate().skip(i + 1) {
                    let both = a.intersect(*b);
                    let apart = both.width() <= 0.5 || both.height() <= 0.5;
                    assert!(apart, "{width}: {i} {a} and {j} {b}");
                }
            }
            // The title keeps its room, so its one word is in one line.
            assert!(parts[0].height() < 24.0, "{width}: {}", parts[0]);
        }
    }
}

#[test]
fn a_text_that_was_cut_shows_as_a_whole_in_a_tooltip() {
    let long = "Donaudampfschifffahrtsgesellschaftskapitänsmütze";
    let draws: [fn(&mut Ui, &str); 6] = [
        |ui, text| _ = button(ui, text, Kind::Plain),
        |ui, text| _ = link(ui, text),
        |ui, text| _ = tick_box(ui, &mut true, text),
        |ui, text| _ = nav_row(ui, Icon::Bot, text, None, false),
        |ui, text| _ = drop_down(ui, text, &mut 0, &[text]),
        |ui, text| _ = text_field(ui, text, &mut text.to_owned()),
    ];
    for (i, draw) in draws.into_iter().enumerate() {
        for (width, cut) in [(500.0, false), (120.0, true)] {
            let mut window = light(|ui| {
                inset(ui, |ui| {
                    ui.set_width(width);
                    ui.vertical(|ui| draw(ui, long));
                });
            });
            let rect = window.get_by_label(long).rect();
            assert!(rect.width() <= width, "{i}: {rect}");
            window.get_by_label(long).hover();
            window.run_steps(60);
            let tooltip = window
                .query_all_by_role(Role::Label)
                .any(|node| node.value().as_deref() == Some(long));
            // The field is 240 points wide, so its text is cut in both.
            assert_eq!(tooltip, cut || i == 5, "{i}, {width}");
        }
    }
}

/// The texts on the screen with the letters in the order of the eye.
fn seen(window: &Harness<'_>) -> Vec<String> {
    let texts = window.output().shapes.iter().filter_map(|shape| {
        let egui::Shape::Text(text) = &shape.shape else {
            return None;
        };
        let mut glyphs: Vec<_> = text
            .galley
            .rows
            .iter()
            .flat_map(|row| &row.glyphs)
            .collect();
        glyphs.retain(|glyph| glyph.advance_width > 0.0);
        glyphs.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x));
        Some(glyphs.iter().map(|glyph| glyph.chr).collect())
    });
    texts.collect()
}

#[test]
fn a_name_from_right_to_left_is_right_in_its_row_and_its_tooltip() {
    let name = "רשימת קניות";
    let eye = "תוינק תמישר".to_owned();
    for (width, in_row) in [(200.0, true), (80.0, false)] {
        let mut window = light(|ui| {
            ui.set_max_width(width);
            nav_row(ui, Icon::Bot, name, None, false);
        });
        assert_eq!(seen(&window).contains(&eye), in_row, "{width}");
        window.get_by_label(name).hover();
        window.run_steps(60);
        assert!(seen(&window).contains(&eye), "{width}");
        if !in_row {
            let node = window.get_by_role_and_label(Role::Button, name);
            assert_eq!(node.accesskit_node().description().as_deref(), Some(name));
        }
    }
}
