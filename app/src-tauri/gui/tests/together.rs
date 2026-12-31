//! How the controls behave together in a window: what moves the focus and what must not, which
//! control gets a key, and what happens when two controls look alike.

mod common;

use std::cell::{Cell, RefCell};

use common::{THEMES, focused, press, window};
use egui::accesskit::Role;
use egui::{Event, Frame, Key, Modifiers, Rect, ScrollArea, Ui, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable, by};
use notedown_gui::icons::Icon;
use notedown_gui::widgets::{
    Answer, Button, Kind, Secret, State, banner, button, drop_down, entered, icon_button,
    icon_menu_button, labelled, link, live_text, menu_button, name_clashes, nav_row, notes_box,
    password_field, question, question_in, segmented, settings_row, sheet, switch, text_field,
    tick_box,
};

const SIZE: Vec2 = vec2(500.0, 400.0);

fn light<'a>(draw: impl FnMut(&mut Ui) + 'a) -> Harness<'a> {
    window(THEMES[0].0, SIZE, draw)
}

fn focus(window: &mut Harness<'_>, name: &str) {
    window.get_by_label(name).focus();
    window.run();
}

/// The control with the focus, with its ring.
fn ring(window: &Harness<'_>) -> Rect {
    let mut nodes = window.query_all(by());
    let node = nodes.find(|node| node.is_focused() && node.accesskit_node().role() != Role::Window);
    node.expect("something has the focus").rect().expand(4.0)
}

const ANSWERS: [Answer<'_>; 2] = [
    Answer::safe("Keep"),
    Answer::new("Throw Away", Kind::Danger),
];

// Scrolling

/// Thirty rows in a page that is much lower.
fn long_page<'a>() -> Harness<'a> {
    window(THEMES[0].0, vec2(400.0, 300.0), |ui| {
        ScrollArea::vertical().show(ui, |ui| {
            for i in 0..30 {
                settings_row(ui, &format!("Row {i}"), "", |ui| {
                    button(ui, &format!("Button {i}"), Kind::Plain);
                });
            }
        });
    })
}

#[test]
fn tab_brings_the_control_into_view_in_a_page() {
    let mut window = long_page();
    let view = Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0));
    for i in 0..12 {
        press(&mut window, Key::Tab);
        assert_eq!(focused(&window), Some(format!("Button {i}")));
        let ring = ring(&window).y_range();
        assert!(
            view.y_range().contains(ring.min) && view.y_range().contains(ring.max),
            "{i}: {ring:?}"
        );
    }
    for i in (0..11).rev() {
        window.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
        window.run();
        assert_eq!(focused(&window), Some(format!("Button {i}")));
        let ring = ring(&window).y_range();
        assert!(
            view.y_range().contains(ring.min) && view.y_range().contains(ring.max),
            "{i}: {ring:?}"
        );
    }
}

#[test]
fn tab_brings_the_control_into_view_in_a_sheet() {
    let mut window = window(THEMES[0].0, vec2(400.0, 300.0), |ui| {
        let _ = sheet(ui.ctx(), "Many", |ui| {
            for i in 0..30 {
                button(ui, &format!("Button {i}"), Kind::Plain);
            }
        });
    });
    // The sheet has 16 points of room around it, a line and 24 points inside.
    let view = Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0)).shrink(36.0);
    for i in 1..20 {
        press(&mut window, Key::Tab);
        assert_eq!(focused(&window), Some(format!("Button {i}")));
        let ring = ring(&window).y_range();
        assert!(
            view.y_range().contains(ring.min) && view.y_range().contains(ring.max),
            "{i}: {ring:?}"
        );
    }
}

#[test]
fn a_click_does_not_move_the_page() {
    let text = RefCell::new(String::new());
    let mut window = window(THEMES[0].0, vec2(400.0, 100.0), |ui| {
        ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(85.0);
            text_field(ui, "Half in view", &mut text.borrow_mut());
            ui.add_space(500.0);
        });
    });
    let before = window.get_by_label("Half in view").rect();
    let at = before.left_top() + vec2(20.0, 5.0);
    window.hover_at(at);
    window.drag_at(at);
    window.run();
    window.drop_at(at);
    window.run();
    assert_eq!(focused(&window).as_deref(), Some("Half in view"));
    assert_eq!(window.get_by_label("Half in view").rect(), before);
}

#[test]
fn a_long_list_opens_where_the_chosen_entry_is() {
    let names: Vec<String> = (0..40).map(|i| format!("Entry {i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut window = light(|ui| {
        drop_down(ui, "Long", &mut 35, &names);
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Space);
    assert_eq!(focused(&window).as_deref(), Some("Entry 35"));
    let rect = window
        .get_by_role_and_label(Role::MenuItemRadio, "Entry 35")
        .rect();
    assert!(rect.bottom() < 370.0, "{rect}");
}

// Something comes and goes above

#[test]
fn a_banner_that_comes_and_goes_takes_no_focus() {
    let shown = Cell::new(false);
    let (mut text, mut secret) = (String::new(), Secret::default());
    let mut window = window(THEMES[0].0, vec2(500.0, 700.0), |ui| {
        if shown.get() {
            banner(ui, State::Problem, "The server does not answer.");
        }
        button(ui, "Log In", Kind::Main);
        icon_button(ui, Icon::Settings, "Settings");
        link(ui, "Licences");
        switch(ui, &mut true, "Start at login");
        tick_box(ui, &mut true, "Show the text");
        drop_down(ui, "Free the memory", &mut 0, &["Never"]);
        let _ = menu_button(ui, "Pause OCR", "Pause OCR", &["For 1 Hour"]);
        segmented(ui, "Search in", &mut 0, &["Folder", "All"]);
        text_field(ui, "E-mail", &mut text);
        password_field(ui, "Password", &mut secret);
        nav_row(ui, Icon::Eye, "OCR", None, true);
        settings_row(ui, "Row", "", |ui| {
            button(ui, "In a row", Kind::Plain);
        });
    });
    for name in [
        "Log In",
        "Settings",
        "Licences",
        "Start at login",
        "Show the text",
        "Free the memory",
        "Pause OCR",
        "Folder",
        "E-mail",
        "Password",
        "OCR",
        "In a row",
    ] {
        focus(&mut window, name);
        for show in [true, false] {
            shown.set(show);
            window.run();
            assert_eq!(focused(&window).as_deref(), Some(name), "banner: {show}");
        }
    }
}

#[test]
fn a_banner_closes_no_open_list() {
    let shown = Cell::new(false);
    let mut window = light(|ui| {
        if shown.get() {
            banner(ui, State::Problem, "The server does not answer.");
        }
        drop_down(ui, "Free the memory", &mut 0, &["Never", "After 1 hour"]);
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Space);
    press(&mut window, Key::ArrowDown);
    for show in [true, false] {
        shown.set(show);
        window.run();
        assert_eq!(focused(&window).as_deref(), Some("After 1 hour"), "{show}");
    }
}

// Two that look alike

#[test]
fn two_controls_with_one_name_both_work() {
    let pressed = RefCell::new(Vec::new());
    let mut window = light(|ui| {
        for account in ["mia", "tom"] {
            ui.push_id(account, |ui| {
                settings_row(ui, account, "", |ui| {
                    if button(ui, "Log Out", Kind::Plain).clicked() {
                        pressed.borrow_mut().push(account);
                    }
                });
            });
        }
    });
    for i in 0..2 {
        let button = window.query_all_by_label("Log Out").nth(i);
        button.unwrap().click();
        window.run();
    }
    press(&mut window, Key::Tab);
    press(&mut window, Key::Space);
    press(&mut window, Key::Tab);
    press(&mut window, Key::Space);
    assert_eq!(*pressed.borrow(), ["mia", "tom", "mia", "tom"]);
}

#[test]
fn a_name_that_is_there_twice_is_told_and_both_work() {
    let clicked = Cell::new([0, 0]);
    let mut window = light(|ui| {
        for i in 0..2 {
            if button(ui, "Remove", Kind::Plain).clicked() {
                let mut counts = clicked.get();
                counts[i] += 1;
                clicked.set(counts);
            }
        }
    });
    // Only a debug build looks for it.
    let told: &[&str] = if cfg!(debug_assertions) {
        &["Remove"]
    } else {
        &[]
    };
    assert_eq!(name_clashes(&window.ctx), told);
    for _ in 0..2 {
        press(&mut window, Key::Tab);
        press(&mut window, Key::Space);
    }
    assert_eq!(clicked.get(), [1, 1]);
}

#[test]
fn controls_with_a_key_of_their_own_do_not_clash() {
    let window = light(|ui| {
        for account in ["a", "b"] {
            ui.push_id(account, |ui| button(ui, "Remove", Kind::Plain));
        }
        // Two accounts can have one name, so a row is no mistake.
        for _ in 0..2 {
            settings_row(ui, "Notes", "", |_| {});
        }
    });
    assert!(name_clashes(&window.ctx).is_empty());
}

#[test]
fn a_button_with_an_id_keeps_the_focus_when_its_text_changes() {
    let busy = Cell::new(false);
    let mut window = light(|ui| {
        let text = if busy.get() { "Logging in" } else { "Log In" };
        Button::new(text, Kind::Main)
            .id("log in")
            .busy(busy.get())
            .show(ui);
    });
    focus(&mut window, "Log In");
    busy.set(true);
    window.run();
    assert_eq!(focused(&window).as_deref(), Some("Logging in"));
    busy.set(false);
    window.run();
    assert_eq!(focused(&window).as_deref(), Some("Log In"));
}

#[test]
fn a_list_stays_open_when_the_text_of_its_button_changes() {
    let text = Cell::new("Pause OCR");
    let mut window = light(|ui| {
        _ = menu_button(ui, "pause", text.get(), &["For 1 Hour"]);
    });
    window.get_by_label("Pause OCR").click();
    window.run();
    window.get_by_label("For 1 Hour");
    text.set("Pause");
    window.run();
    window.get_by_label("For 1 Hour");
}

#[test]
fn a_live_text_stays_the_same_node() {
    let state = Cell::new((false, "Logging in"));
    let mut window = light(|ui| {
        if state.get().0 {
            banner(ui, State::Problem, "No connection.");
        }
        live_text(ui, "login", state.get().1);
    });
    let node = |window: &Harness<'_>, text: &str| {
        let by = by().predicate(|node| {
            node.live() == egui::accesskit::Live::Polite
                && [node.label(), node.value()].contains(&Some(text.to_owned()))
        });
        window.get(by).accesskit_node().id()
    };
    let before = node(&window, "Logging in");
    state.set((true, "Logged in"));
    window.run();
    assert_eq!(node(&window, "Logged in"), before);
}

// Forms

#[test]
fn return_in_a_field_presses_the_button_only_while_it_can_be_pressed() {
    let (busy, off, logins) = (Cell::new(false), Cell::new(false), Cell::new(0));
    let mut mail = String::new();
    let mut window = light(|ui| {
        let field = text_field(ui, "E-mail", &mut mail);
        ui.add_enabled_ui(!off.get(), |ui| {
            let button = Button::new("Log In", Kind::Main).busy(busy.get());
            if button.on_return(&field).show(ui).clicked() {
                logins.set(logins.get() + 1);
                busy.set(true);
            }
        });
    });
    focus(&mut window, "E-mail");
    press(&mut window, Key::Enter);
    assert_eq!(logins.get(), 1);
    press(&mut window, Key::Enter);
    assert_eq!(logins.get(), 1, "busy");
    busy.set(false);
    off.set(true);
    press(&mut window, Key::Enter);
    assert_eq!(logins.get(), 1, "off");
    off.set(false);
    press(&mut window, Key::Enter);
    assert_eq!(logins.get(), 2);
    assert_eq!(focused(&window).as_deref(), Some("E-mail"));
}

#[test]
fn a_click_on_the_name_above_a_field_goes_into_the_field() {
    let mut mail = String::new();
    let mut window = light(|ui| {
        labelled(ui, "E-mail", |ui, name| text_field(ui, name, &mut mail));
    });
    // VoiceOver finds the name once, at the field.
    let field = window.get_by_label("E-mail").rect();
    assert!(field.top() > 16.0, "{field}");
    let at = field.left_top() + vec2(8.0, -10.0);
    window.hover_at(at);
    window.drag_at(at);
    window.drop_at(at);
    window.run();
    assert_eq!(focused(&window).as_deref(), Some("E-mail"));
}

#[test]
fn notes_can_be_read_and_copied_and_a_long_text_scrolls() {
    let long = "One line of the notes.\n".repeat(40);
    let mut window = light(|ui| {
        notes_box(ui, "Notes", &long);
        button(ui, "After", Kind::Plain);
    });
    let after = window.get_by_label("After").rect();
    assert!((110.0..=132.0).contains(&after.top()), "{after}");
    focus(&mut window, "Notes");
    common::cmd(&mut window, Key::A);
    window.input_mut().events.push(Event::Copy);
    window.step();
    let copied = window.output().platform_output.commands.clone();
    assert!(copied.contains(&egui::OutputCommand::CopyText(long.clone())));
}

#[test]
fn two_rows_with_one_title_keep_their_layout_and_rest() {
    let passes = Cell::new(0);
    let mut window = light(|ui| {
        passes.set(passes.get() + 1);
        Frame::new().inner_margin(20.0).show(ui, |ui| {
            settings_row(ui, "Claude", "", |ui| button(ui, "A", Kind::Plain));
            settings_row(ui, "Claude", "", |ui| {
                button(ui, "A much longer button", Kind::Plain)
            });
        });
    });
    for name in ["A", "A much longer button"] {
        let rect = window.get_by_label(name).rect();
        assert!((rect.right() - 480.0).abs() < 1.0, "{name}: {rect}");
    }
    let before = passes.get();
    window.step();
    assert_eq!(passes.get() - before, 1, "one pass in a frame");
}

#[test]
fn a_control_that_never_rests_does_not_double_every_frame() {
    let passes = Cell::new(0);
    let mut window = light(|ui| {
        passes.set(passes.get() + 1);
        let width = if passes.get() % 2 == 0 { 50.0 } else { 90.0 };
        settings_row(ui, "Restless", "", |ui| {
            ui.allocate_exact_size(vec2(width, 20.0), egui::Sense::hover());
        });
    });
    let before = passes.get();
    window.run_steps(10);
    let more = passes.get() - before;
    assert!(more <= 11, "{more} passes in 10 frames");
}

#[test]
fn the_width_of_the_window_before_does_not_change_a_row() {
    let title = |window: &Harness<'_>| window.get_by_value("Title").rect();
    let text = "A long button text that needs quite a lot of room, four hundred points or so";
    let rects: Vec<(Rect, Rect)> = [600.0, 1000.0, 300.0]
        .into_iter()
        .map(|before| {
            let width = Cell::new(before);
            let mut window = window(THEMES[0].0, vec2(1100.0, 300.0), |ui| {
                ui.set_max_width(width.get());
                settings_row(ui, "Title", "", |ui| button(ui, text, Kind::Plain));
            });
            width.set(600.0);
            window.run();
            (window.get_by_role(Role::Button).rect(), title(&window))
        })
        .collect();
    assert_eq!(rects[0], rects[1]);
    assert_eq!(rects[0], rects[2]);
}

// Dialogs

#[test]
fn escape_is_for_the_question_on_top_not_for_the_one_in_the_page() {
    let given = RefCell::new(Vec::new());
    let (page, top) = (Cell::new(true), Cell::new(false));
    for first in [false, true] {
        page.set(true);
        top.set(false);
        given.borrow_mut().clear();
        let ask_top = |ui: &mut Ui| {
            if top.get()
                && let Some(answer) = question(ui.ctx(), "Top?", "", &ANSWERS)
            {
                given.borrow_mut().push(("top", answer));
                top.set(false);
            }
        };
        let mut window = light(|ui| {
            if first {
                ask_top(ui);
            }
            if page.get()
                && let Some(answer) = question_in(ui, "Page?", "", &ANSWERS)
            {
                given.borrow_mut().push(("page", answer));
                page.set(false);
            }
            if !first {
                ask_top(ui);
            }
        });
        top.set(true);
        if first {
            // In the first frame of the question on top.
            press(&mut window, Key::Escape);
            assert!(page.get(), "{:?}", given.borrow());
        } else {
            window.run();
        }
        press(&mut window, Key::Escape);
        assert_eq!(*given.borrow(), [("top", 0)]);
        press(&mut window, Key::Escape);
        assert_eq!(*given.borrow(), [("top", 0), ("page", 0)]);
    }
}

#[test]
fn the_question_that_came_last_gets_escape() {
    let given = RefCell::new(Vec::new());
    let open = Cell::new([true, false]);
    let mut window = light(|ui| {
        for (i, text) in [(0, "First?"), (1, "Second?")] {
            if open.get()[i] && question_in(ui, text, "", &ANSWERS).is_some() {
                given.borrow_mut().push(text);
                let mut left = open.get();
                left[i] = false;
                open.set(left);
            }
        }
    });
    open.set([true, true]);
    window.run();
    press(&mut window, Key::Escape);
    assert_eq!(*given.borrow(), ["Second?"]);
    press(&mut window, Key::Escape);
    assert_eq!(*given.borrow(), ["Second?", "First?"]);
}

#[test]
fn a_sheet_that_is_not_drawn_any_more_gives_the_focus_back() {
    let open = Cell::new(false);
    let mut window = light(|ui| {
        if button(ui, "Add", Kind::Plain).clicked() {
            open.set(true);
        }
        if open.get() {
            _ = sheet(ui.ctx(), "Log in", |ui| button(ui, "Log In", Kind::Main));
        }
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Enter);
    assert_eq!(focused(&window).as_deref(), Some("Log In"));
    // The login worked, on another thread.
    open.set(false);
    window.run();
    assert_eq!(focused(&window).as_deref(), Some("Add"));
}

/// A sheet that asks before it closes.
fn asks_before<'a>(sheet_open: &'a Cell<bool>, asks: &'a Cell<bool>) -> Harness<'a> {
    let mut window = light(move |ui| {
        if button(ui, "Add", Kind::Plain).clicked() {
            sheet_open.set(true);
        }
        if sheet_open.get() {
            let shown = sheet(ui.ctx(), "Another server", |ui| {
                button(ui, "First", Kind::Plain);
                button(ui, "Done", Kind::Main);
            });
            if shown.closed {
                asks.set(true);
            }
        }
        if asks.get()
            && let Some(answer) = question(ui.ctx(), "Throw it away?", "", &ANSWERS)
        {
            asks.set(false);
            if answer == 1 {
                sheet_open.set(false);
            }
        }
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Enter);
    press(&mut window, Key::Tab);
    assert_eq!(focused(&window).as_deref(), Some("Done"));
    press(&mut window, Key::Escape);
    assert_eq!(focused(&window).as_deref(), Some("Keep"));
    window
}

#[test]
fn the_focus_comes_back_through_a_question_on_a_sheet() {
    for keys in [true, false] {
        let (sheet_open, asks) = (Cell::new(false), Cell::new(false));
        let mut window = asks_before(&sheet_open, &asks);
        if keys {
            press(&mut window, Key::Tab);
            press(&mut window, Key::Enter);
        } else {
            window.get_by_label("Throw Away").click();
            window.run();
        }
        assert!(!sheet_open.get());
        assert_eq!(focused(&window).as_deref(), Some("Add"), "keys: {keys}");
    }
    let (sheet_open, asks) = (Cell::new(false), Cell::new(false));
    let mut window = asks_before(&sheet_open, &asks);
    press(&mut window, Key::Escape);
    assert!(sheet_open.get());
    assert_eq!(
        focused(&window).as_deref(),
        Some("Done"),
        "back in the sheet"
    );
}

#[test]
fn without_its_opener_a_sheet_leaves_no_focus() {
    let (open, there) = (Cell::new(false), Cell::new(true));
    let mut window = light(|ui| {
        button(ui, "Other", Kind::Plain);
        if there.get() && button(ui, "Add", Kind::Plain).clicked() {
            open.set(true);
        }
        if open.get() {
            _ = sheet(ui.ctx(), "New", |ui| button(ui, "Done", Kind::Main));
        }
    });
    focus(&mut window, "Add");
    press(&mut window, Key::Enter);
    assert_eq!(focused(&window).as_deref(), Some("Done"));
    there.set(false);
    open.set(false);
    window.run();
    assert_eq!(focused(&window), None);
    press(&mut window, Key::Tab);
    assert_eq!(focused(&window).as_deref(), Some("Other"));
}

#[test]
fn a_question_with_new_words_keeps_what_had_the_focus_before() {
    let count = Cell::new(0);
    let mut window = light(|ui| {
        button(ui, "Delete", Kind::Plain);
        if count.get() > 0 {
            let text = format!("Delete {} notes?", count.get());
            if question(ui.ctx(), &text, "", &ANSWERS).is_some() {
                count.set(0);
            }
        }
    });
    focus(&mut window, "Delete");
    for notes in [3, 2] {
        count.set(notes);
        window.run();
        assert_eq!(focused(&window).as_deref(), Some("Keep"));
    }
    press(&mut window, Key::Enter);
    assert_eq!(focused(&window).as_deref(), Some("Delete"));
}

#[test]
fn shift_tab_stays_in_a_sheet() {
    let mut text = String::new();
    let mut window = light(|ui| {
        button(ui, "Below", Kind::Plain);
        _ = sheet(ui.ctx(), "New", |ui| {
            text_field(ui, "One", &mut text);
            button(ui, "Two", Kind::Plain);
            button(ui, "Three", Kind::Plain);
        });
    });
    assert_eq!(focused(&window).as_deref(), Some("One"));
    for name in ["Three", "Two", "One", "Three"] {
        window.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
        window.run();
        assert_eq!(focused(&window).as_deref(), Some(name));
    }
}

#[test]
fn a_sheet_is_in_the_middle_and_as_wide_as_it_should_be() {
    for (all, wide) in [(800.0, 420.0), (400.0, 368.0)] {
        for form in [false, true] {
            let mut window = window(THEMES[0].0, vec2(all, 400.0), |ui| {
                if form {
                    _ = sheet(ui.ctx(), "New", |ui| button(ui, "Done", Kind::Main));
                } else {
                    _ = question(ui.ctx(), "Really?", "A line.", &ANSWERS);
                }
            });
            let picture = window.render().unwrap();
            let y = picture.height() / 2;
            let ground = picture.get_pixel(0, y);
            let inside = |x: &u32| picture.get_pixel(*x, y) != ground;
            let left = (0..picture.width()).find(inside).unwrap() as f32 / 2.0;
            let right = ((0..picture.width()).rfind(inside).unwrap() + 1) as f32 / 2.0;
            assert_eq!((left, right), ((all - wide) * 0.5, (all + wide) * 0.5));
        }
    }
}

// The menu of a text

#[test]
fn typing_with_the_menu_open_changes_nothing() {
    let text = RefCell::new("Garden plan".to_owned());
    let mut window = light(|ui| {
        text_field(ui, "Name", &mut text.borrow_mut());
    });
    focus(&mut window, "Name");
    common::cmd(&mut window, Key::A);
    window.get_by_label("Name").click_secondary();
    window.run();
    for event in [
        Event::Text("xyz".to_owned()),
        Event::Paste("xyz".to_owned()),
        Event::Cut,
    ] {
        window.event(event);
        window.run();
    }
    press(&mut window, Key::Backspace);
    assert_eq!(*text.borrow(), "Garden plan");
    window.get_by_label("Cut").click();
    window.run();
    assert_eq!(*text.borrow(), "");
}

#[test]
fn the_menu_closes_when_the_text_becomes_another_one() {
    let text = RefCell::new("Garden plan".to_owned());
    let mut window = light(|ui| {
        text_field(ui, "Name", &mut text.borrow_mut());
    });
    focus(&mut window, "Name");
    common::cmd(&mut window, Key::A);
    window.get_by_label("Name").click_secondary();
    window.run();
    window.get_by_label("Cut");
    *text.borrow_mut() = "Something else".to_owned();
    window.run();
    assert!(window.query_by_label("Cut").is_none());
    assert_eq!(*text.borrow(), "Something else");
}

#[test]
fn a_click_with_ctrl_opens_the_menu_of_a_text() {
    let mut text = "Garden plan".to_owned();
    let mut window = light(|ui| {
        text_field(ui, "Name", &mut text);
    });
    focus(&mut window, "Name");
    common::cmd(&mut window, Key::A);
    let at = window.get_by_label("Name").rect().left_center() + vec2(30.0, 0.0);
    window.hover_at(at);
    for pressed in [true, false] {
        window.input_mut().events.push(Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::CTRL,
        });
        window.step();
    }
    window.run();
    // What was selected still is.
    window.get_by_role_and_label(Role::MenuItem, "Copy");
}

// A choice from a list that does not have it

#[test]
fn an_unknown_choice_can_be_reached_and_changed() {
    let chosen = Cell::new(9);
    let mut window = light(|ui| {
        let mut value = chosen.get();
        segmented(ui, "Search in", &mut value, &["Folder", "All"]);
        chosen.set(value);
        button(ui, "Next", Kind::Plain);
    });
    let none = |window: &Harness<'_>| {
        window
            .query_all_by_role(Role::RadioButton)
            .all(|part| part.accesskit_node().toggled() == Some(egui::accesskit::Toggled::False))
    };
    for (key, at) in [(Key::Space, 0), (Key::ArrowRight, 0), (Key::ArrowLeft, 0)] {
        chosen.set(9);
        window.run();
        focus(&mut window, "Folder");
        assert!(none(&window) && chosen.get() == 9, "nothing is chosen yet");
        press(&mut window, key);
        assert_eq!(chosen.get(), at, "{key:?}");
        assert_eq!(focused(&window).as_deref(), Some("Folder"));
    }
    chosen.set(9);
    focus(&mut window, "Next");
    window.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    window.run();
    assert_eq!(focused(&window).as_deref(), Some("Folder"));

    let chosen = Cell::new(9);
    let mut window = light(|ui| {
        let mut value = chosen.get();
        drop_down(ui, "Free", &mut value, &["Never", "After 1 hour"]);
        chosen.set(value);
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Space);
    assert_eq!(focused(&window).as_deref(), Some("Never"));
    assert_eq!(chosen.get(), 9);
    press(&mut window, Key::ArrowDown);
    press(&mut window, Key::Enter);
    assert_eq!(chosen.get(), 1);
}

#[test]
fn an_empty_choice_does_no_harm() {
    let mut window = light(|ui| {
        drop_down(ui, "Free", &mut 0, &[]);
        segmented(ui, "Search in", &mut 0, &[]);
    });
    for key in [
        Key::Tab,
        Key::Space,
        Key::ArrowDown,
        Key::Enter,
        Key::Escape,
    ] {
        press(&mut window, key);
    }
}

#[test]
fn a_choice_tells_when_it_changed_and_its_parts_belong_to_it() {
    let changes = Cell::new(0);
    let chosen = Cell::new(0);
    let mut window = light(|ui| {
        let mut value = chosen.get();
        let shown = segmented(ui, "Search in", &mut value, &["Folder", "All"]);
        chosen.set(value);
        changes.set(changes.get() + usize::from(shown.changed()));
        if shown.has_focus() {
            changes.set(changes.get() + 100);
        }
    });
    window.get_by_label("All").click();
    window.run();
    assert_eq!(changes.get(), 1);
    let group = window.get_by_role_and_label(Role::RadioGroup, "Search in");
    assert_eq!(group.query_all_by_role(Role::RadioButton).count(), 2);
    focus(&mut window, "All");
    assert!(changes.get() >= 100, "the part that has the focus");
}

#[test]
fn a_list_is_as_wide_as_its_button() {
    let mut window = light(|ui| {
        ui.add_space(20.0);
        drop_down(ui, "Free", &mut 0, &["Never", "After 15 minutes"]);
    });
    press(&mut window, Key::Tab);
    press(&mut window, Key::Space);
    let button = window.get_by_role(Role::ComboBox).rect();
    let entry = window
        .get_by_role_and_label(Role::MenuItemRadio, "Never")
        .rect();
    // A menu has 6 points of room and a line on each side.
    assert_eq!(entry.width() + 14.0, button.width());
}

#[test]
fn a_copy_button_is_read_out_only_after_a_copy() {
    let mut window = light(|ui| {
        notedown_gui::widgets::code_box(ui, "Command", "brew install notedown");
    });
    assert_eq!(
        window.get_by_label("Copy").accesskit_node().live(),
        egui::accesskit::Live::Off
    );
    window.get_by_label("Copy").focus();
    window.run();
    window.key_press(Key::Space);
    window.run_steps(3);
    let copied = window.get_by_label("Copied");
    assert_eq!(
        copied.accesskit_node().live(),
        egui::accesskit::Live::Polite
    );
    assert!(copied.is_focused());
}

// Keys that are held down, and keys with a modifier

/// Holds `key` down for `frames` frames, as macOS does it: a press for each repeat.
fn hold(window: &mut Harness<'_>, key: Key, modifiers: Modifiers, frames: usize) {
    for _ in 0..frames {
        send(window, key, modifiers, true);
    }
}

fn send(window: &mut Harness<'_>, key: Key, modifiers: Modifiers, pressed: bool) {
    window.input_mut().events.push(Event::Key {
        key,
        physical_key: None,
        pressed,
        // egui sets it for every press without a release before.
        repeat: false,
        modifiers,
    });
    window.step();
}

#[test]
fn a_held_key_presses_a_control_once() {
    let presses = Cell::new(0);
    let count = |pressed: bool| presses.set(presses.get() + usize::from(pressed));
    let mut on = false;
    let mut place = 0;
    let mut window = light(|ui| {
        count(button(ui, "Button", Kind::Plain).clicked());
        count(icon_button(ui, Icon::Settings, "Icon").clicked());
        count(link(ui, "Link").clicked());
        count(switch(ui, &mut on, "Switch").changed());
        count(tick_box(ui, &mut on, "Tick box").changed());
        count(nav_row(ui, Icon::Eye, "Place", None, false).clicked());
        segmented(ui, "Choice", &mut place, &["Folder", "All"]);
    });
    for name in ["Button", "Icon", "Link", "Switch", "Tick box", "Place"] {
        for key in [Key::Enter, Key::Space] {
            focus(&mut window, name);
            presses.set(0);
            hold(&mut window, key, Modifiers::NONE, 4);
            assert_eq!(presses.get(), 1, "{name}, {key:?}");
            send(&mut window, key, Modifiers::NONE, false);
            press(&mut window, key);
            assert_eq!(presses.get(), 2, "{name}, {key:?} again");
        }
    }
}

const NOT_ALONE: [Modifiers; 3] = [
    Modifiers {
        mac_cmd: true,
        command: true,
        ..Modifiers::NONE
    },
    Modifiers::CTRL,
    Modifiers::ALT,
];

#[test]
fn a_key_with_a_modifier_presses_nothing() {
    let presses = Cell::new(0);
    let mut mail = String::new();
    let mut window = light(|ui| {
        let field = text_field(ui, "E-mail", &mut mail);
        let form = Button::new("Log In", Kind::Main).on_return(&field);
        if form.show(ui).clicked() || entered(&field) {
            presses.set(presses.get() + 1);
        }
    });
    for name in ["E-mail", "Log In"] {
        focus(&mut window, name);
        for modifiers in NOT_ALONE {
            for pressed in [true, false] {
                send(&mut window, Key::Enter, modifiers, pressed);
            }
            assert_eq!(presses.get(), 0, "{name}, {modifiers:?}");
        }
    }
}

#[test]
fn a_key_with_a_modifier_chooses_no_part() {
    let mut place = 9;
    let mut window = light(|ui| {
        segmented(ui, "Choice", &mut place, &["Folder", "All"]);
    });
    window.key_press(Key::Tab);
    window.run();
    assert_eq!(focused(&window).as_deref(), Some("Folder"));
    for modifiers in NOT_ALONE {
        for pressed in [true, false] {
            send(&mut window, Key::Enter, modifiers, pressed);
        }
    }
    drop(window);
    assert_eq!(place, 9);
}

#[test]
fn return_that_is_held_in_a_field_counts_once() {
    let (forms, fields) = (Cell::new(0), Cell::new(0));
    let mut mail = String::new();
    let mut window = light(|ui| {
        let field = text_field(ui, "E-mail", &mut mail);
        let form = Button::new("Log In", Kind::Main).on_return(&field);
        forms.set(forms.get() + usize::from(form.show(ui).clicked()));
        fields.set(fields.get() + usize::from(entered(&field)));
    });
    focus(&mut window, "E-mail");
    hold(&mut window, Key::Enter, Modifiers::NONE, 4);
    assert_eq!((forms.get(), fields.get()), (1, 1));
}

#[test]
fn a_key_that_opened_a_question_does_not_answer_it() {
    for key in [Key::Enter, Key::Space] {
        let open = Cell::new(false);
        let answer = Cell::new(None);
        let mut window = light(|ui| {
            if button(ui, "Delete", Kind::Danger).clicked() {
                open.set(true);
            }
            if open.get()
                && let Some(given) = question(ui.ctx(), "Delete it?", "", &ANSWERS)
            {
                answer.set(Some(given));
                open.set(false);
            }
        });
        focus(&mut window, "Delete");
        hold(&mut window, key, Modifiers::NONE, 8);
        assert_eq!(focused(&window).as_deref(), Some("Keep"), "{key:?}");
        assert_eq!(answer.get(), None, "{key:?}");
        send(&mut window, key, Modifiers::NONE, false);
        press(&mut window, key);
        assert_eq!(answer.get(), Some(0), "{key:?}");
    }
}

#[test]
fn a_key_that_opened_a_list_chooses_nothing() {
    let mut chosen = 1;
    let mut window = light(|ui| {
        drop_down(ui, "Free", &mut chosen, &["Never", "After 1 hour"]);
    });
    focus(&mut window, "Free");
    hold(&mut window, Key::Enter, Modifiers::NONE, 8);
    window.get_by_label("Never");
    send(&mut window, Key::Enter, Modifiers::NONE, false);
    press(&mut window, Key::Enter);
    assert!(window.query_by_label("Never").is_none());
}

#[test]
fn escape_that_is_held_closes_one_thing() {
    let (sheet_open, asks) = (Cell::new(true), Cell::new(false));
    let answers = Cell::new(0);
    let mut window = light(|ui| {
        if sheet_open.get() && sheet(ui.ctx(), "Log in", |ui| button(ui, "Go", Kind::Main)).closed {
            asks.set(true);
        }
        if asks.get() && question(ui.ctx(), "Stop?", "", &ANSWERS).is_some() {
            answers.set(answers.get() + 1);
            asks.set(false);
        }
    });
    hold(&mut window, Key::Escape, Modifiers::NONE, 8);
    assert_eq!((asks.get(), answers.get()), (true, 0));
    assert_eq!(focused(&window).as_deref(), Some("Keep"));
}

#[test]
fn space_that_is_held_in_a_password_presses_no_button() {
    let presses = Cell::new(0);
    let mut secret = Secret::default();
    let mut window = light(|ui| {
        password_field(ui, "Password", &mut secret);
        if button(ui, "Log In", Kind::Main).clicked() {
            presses.set(presses.get() + 1);
        }
    });
    focus(&mut window, "Password");
    hold(&mut window, Key::Space, Modifiers::NONE, 2);
    window.get_by_label("Log In").focus();
    window.step();
    hold(&mut window, Key::Space, Modifiers::NONE, 3);
    assert_eq!(focused(&window).as_deref(), Some("Log In"));
    assert_eq!(presses.get(), 0);
}

#[test]
fn voiceover_presses_a_button_also_while_a_key_is_held() {
    let presses = Cell::new(0);
    let mut window = light(|ui| {
        if button(ui, "Log In", Kind::Main).clicked() {
            presses.set(presses.get() + 1);
        }
    });
    focus(&mut window, "Log In");
    hold(&mut window, Key::Space, Modifiers::NONE, 2);
    window.get_by_label("Log In").click_accesskit();
    hold(&mut window, Key::Space, Modifiers::NONE, 1);
    assert_eq!(presses.get(), 2);
}

// A pass that egui throws away

#[test]
fn a_sheet_that_a_discarded_pass_left_out_goes_on() {
    let skip = Cell::new(false);
    let mut window = light(|ui| {
        button(ui, "Below", Kind::Plain);
        if skip.replace(false) {
            ui.ctx().request_discard("a test");
            return;
        }
        _ = sheet(ui.ctx(), "Log in", |ui| {
            button(ui, "First", Kind::Plain);
            button(ui, "Second", Kind::Plain);
        });
    });
    press(&mut window, Key::Tab);
    assert_eq!(focused(&window).as_deref(), Some("Second"));
    skip.set(true);
    window.run();
    assert!(!skip.get());
    assert_eq!(focused(&window).as_deref(), Some("Second"));
}

#[test]
fn the_list_of_an_icon_stays_open_when_its_text_changes() {
    let text = Cell::new("Pause");
    let mut window = light(|ui| {
        _ = icon_menu_button(ui, Icon::Pause, "pause", text.get(), &["For 1 Hour"]);
    });
    window.get_by_label("Pause").click();
    window.run();
    window.get_by_label("For 1 Hour");
    text.set("Paused until 10:00");
    window.run();
    window.get_by_label("For 1 Hour");
}

/// The entry of the keys stands at the edge of a long list. Nothing fades over it there.
#[test]
fn nothing_lies_over_the_marked_entry_of_a_long_list() {
    let names: Vec<_> = (0..40).map(|i| format!("Entry {i}")).collect();
    let mut chosen = 0;
    let mut window = light(move |ui| {
        let entries: Vec<_> = names.iter().map(String::as_str).collect();
        drop_down(ui, "Long", &mut chosen, &entries);
    });
    focus(&mut window, "Long");
    press(&mut window, Key::ArrowDown);
    for _ in 0..20 {
        press(&mut window, Key::ArrowDown);
    }
    let entry = window.get_by_label("Entry 20").rect();
    assert_eq!(focused(&window).as_deref(), Some("Entry 20"));
    for shape in &window.output().shapes {
        if let egui::Shape::Mesh(mesh) = &shape.shape {
            let place = mesh.calc_bounds();
            // The icons are meshes too.
            let is_wide = place.width() > entry.width() * 0.5;
            assert!(!(is_wide && place.intersects(entry)), "{place} {entry}");
        }
    }
}
