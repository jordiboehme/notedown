//! The text of the open note: how it looks, marking and copying, links, what a search found, and texts
//! that want to harm.

use egui::text::{LayoutSection, TextFormat};
use facts::window::note_view;
use notedown_app_core::review::{BlockView, NoteView};
use notedown_app_model::library::Library;
use notedown_app_model::place::Block;

use super::notes::*;
use super::*;

const GARDEN: &str = include_str!("../data/garden.md");
const TABLES: &str = include_str!("../data/wide-table.md");
const CODE: &str = include_str!("../data/code.md");
const HOSTILE: &str = include_str!("../data/hostile.md");
const FOUND: &str = "Found by the search";
const SHOW_MARKDOWN: &str = "Show Markdown";

/// A note of one page, with a block for each part between empty lines, as the OCR gives them.
pub(super) fn page_of(source: &str) -> NoteView {
    let mut view = note_view(PLAN, &[""]);
    let mut blocks: Vec<String> = Vec::new();
    for part in source.trim_end().split("\n\n") {
        match blocks.last_mut() {
            Some(open) if open.matches("```").count() % 2 == 1 => {
                open.push_str("\n\n");
                open.push_str(part);
            }
            _ => blocks.push(part.to_owned()),
        }
    }
    let blocks = blocks.into_iter().enumerate();
    view.pages[0].blocks = blocks
        .map(|(at, text)| BlockView {
            id: format!("b{at}"),
            text,
        })
        .collect();
    view
}

fn shown(source: &str) -> App {
    App::noted(WIDE, noted(page_of(source)))
}

/// The first frame of a note, before all of its text is laid out.
fn opened(view: NoteView, size: Vec2) -> App {
    let model = garden_with(Ok(view));
    let mut app = App::with_frames_of(0.05, Theme::Light, size, model);
    app.state.borrow_mut().model.click("Garden plan.note");
    app.window.step();
    app
}

/// The note as a search for `query` opens it at the block with `words`.
pub(super) fn found(source: &str, query: &str, words: &str) -> Model {
    let view = page_of(source);
    let blocks = &view.pages[0].blocks;
    let block = blocks.iter().find(|block| block.text.contains(words));
    let hit = Block {
        page: view.pages[0].page_id.clone(),
        block: block.expect("the block").id.clone(),
    };
    let mut model = garden_with(Ok(view));
    model.act(|library| library.search_for(query));
    model.act(|library| library.open_note(PLAN, Some(hit)));
    model
}

impl App {
    /// The looks of the parts of a text.
    fn looks(&self, text: &str) -> Vec<(String, TextFormat)> {
        let shapes = &self.window.output().shapes;
        let job = shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(it) if it.galley.job.text == text => Some(it.galley.job.clone()),
            _ => None,
        });
        let job = job.unwrap_or_else(|| panic!("{text} is not painted"));
        let part = |section: &LayoutSection| {
            let part = &job.text[section.byte_range.start.0..section.byte_range.end.0];
            (part.to_owned(), section.format.clone())
        };
        job.sections.iter().map(part).collect()
    }

    fn look(&self, text: &str, part: &str) -> TextFormat {
        let looks = self.looks(text).into_iter();
        let mut looks = looks.filter(|(words, _)| words == part);
        looks.next().unwrap_or_else(|| panic!("{part} in {text}")).1
    }

    /// Where a letter of a painted text stands.
    pub(super) fn letter(&self, text: &str, part: &str) -> Pos2 {
        let shapes = &self.window.output().shapes;
        let found = shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(it) if it.galley.job.text == text => {
                let at = text[..text.find(part)?].chars().count();
                let at = it.galley.pos_from_cursor(egui::text::CCursor::new(at));
                Some(it.pos + at.center().to_vec2())
            }
            _ => None,
        });
        found.unwrap_or_else(|| panic!("{part} in {text}"))
    }

    /// The letter itself, without the room around it.
    fn ink(&self, text: &str, part: &str) -> Rect {
        let at = text[..text.find(part).unwrap()].chars().count();
        let shapes = &self.window.output().shapes;
        let found = shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(it) if it.galley.job.text == text => {
                let mut before = at;
                for row in &it.galley.rows {
                    if let Some(glyph) = row.glyphs.get(before) {
                        let from = it.pos + row.pos.to_vec2() + glyph.pos.to_vec2();
                        let uv = &glyph.uv_rect;
                        return Some(Rect::from_min_size(from + uv.offset, uv.size));
                    }
                    before -= row.glyphs.len();
                }
                None
            }
            _ => None,
        });
        found.unwrap()
    }

    pub(super) fn mark(&mut self, from: Pos2, to: Pos2) {
        self.window.drag_at(from);
        self.window.run();
        self.window.hover_at(to);
        self.window.run();
        self.window.drop_at(to);
        self.window.run();
        self.window.run_steps(10);
    }

    /// The bar below the first table or code that scrolls sideways.
    fn sideways_bar(&self) -> Rect {
        let shapes = self.window.output().shapes.iter();
        let bars = shapes.filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(it) if (1.5..3.0).contains(&it.rect.height()) => Some(it.rect),
            _ => None,
        });
        let side = self.side(TEXT);
        let mut bars = bars.filter(|bar| side.contains_rect(*bar) && bar.width() > 30.0);
        bars.next().expect("a bar")
    }

    /// What Cmd+C puts on the clipboard.
    pub(super) fn copy(&mut self) -> Option<String> {
        self.window.event(Event::Copy);
        self.window.step();
        self.copied()
    }

    pub(super) fn copied(&self) -> Option<String> {
        let commands = &self.window.output().platform_output.commands;
        commands.iter().find_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
    }

    pub(super) fn cmd_a(&mut self) {
        cmd(&mut self.window, Key::A);
        self.window.run();
    }

    pub(super) fn click_text(&mut self, at: Pos2) {
        self.click_at(at, PointerButton::Primary);
    }

    pub(super) fn click_with(&mut self, at: Pos2, modifiers: Modifiers) {
        self.window.event(Event::PointerMoved(at));
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            };
            self.window.event_modifiers(event, modifiers);
            self.window.step();
        }
        self.window.run();
    }

    /// The addresses that were to be opened since the last call.
    fn opened(&self) -> Vec<String> {
        let links = self.asked().into_iter().filter_map(|action| match action {
            Action::OpenLink(address) => Some(address.as_str().to_owned()),
            _ => None,
        });
        links.collect()
    }

    fn markdown(&self) -> bool {
        self.state.borrow().ui.columns().markdown
    }

    pub(super) fn toggle_markdown(&mut self) {
        self.window
            .get_by_role_and_label(Role::Switch, SHOW_MARKDOWN)
            .click();
        self.window.run();
        self.window.run_steps(10);
    }

    /// Whether the window wants to be drawn again at once.
    pub(super) fn asks_again(&self) -> bool {
        let mut windows = self.window.output().viewport_output.values();
        windows.any(|window| window.repaint_delay.is_zero())
    }

    /// The parts of the text that have the mark of the search.
    pub(super) fn found_parts(&self) -> Vec<String> {
        let nodes = self.nodes().map(|(_, node)| node);
        let marked = nodes.filter(|node| node.description() == Some(FOUND));
        marked.filter_map(said).collect()
    }
}

/// What VoiceOver says of a text.
fn said(node: &NodeData) -> Option<String> {
    node.label().or(node.value()).map(str::to_owned)
}

// How it looks

#[test]
fn the_text_shows_without_its_markdown() {
    let mut app = shown(GARDEN);
    for text in [
        "Garden plan",
        "Buy",
        "Soil, twelve bags",
        "Before the frost",
        "9.",
        "10.",
        "with straw",
    ] {
        assert!(app.has(text), "{text}");
    }
    app.wheel(
        app.side(TEXT).center(),
        vec2(0.0, -9_000.0),
        Modifiers::NONE,
    );
    for text in [
        "Plant",
        "Tomatoes, Sungold",
        "    return area * 4 * days",
        "Ask Mia about the old gate.",
    ] {
        assert!(app.has(text), "{text}");
    }
    assert!(name_clashes(&app.window.ctx).is_empty());
}

#[test]
fn the_words_have_their_styles() {
    let line = "Tomatoes need the sunny side, 20 m3 of rain and CO2, the old gate goes close, `x`.";
    let source = "Tomatoes need the **sunny side**, 20 m<sup>3</sup> of rain and CO<sub>2</sub>, the ~~old gate~~ goes *close*, `` `x` ``.";
    let app = shown(source);
    let plain = app.look(line, "Tomatoes need the ");
    assert_eq!(plain.font_id, metrics::reading());
    assert_eq!(
        app.look(line, "sunny side").font_id,
        metrics::reading_strong()
    );
    assert!(app.look(line, "close").italics && !plain.italics);
    assert!(!app.look(line, "old gate").strikethrough.is_empty());
    assert_eq!(app.look(line, "`x`").font_id, metrics::mono());
    assert_ne!(app.look(line, "`x`").background, plain.background);
    let (up, down) = (app.look(line, "3"), app.look(line, "2"));
    assert!(up.font_id.size < plain.font_id.size && up.valign == egui::Align::TOP);
    assert!(down.font_id.size < plain.font_id.size && down.valign == egui::Align::BOTTOM);
    // The lines stay as far apart as in a paragraph without them.
    assert!(close_to(
        app.painted(line)[0].height() % metrics::READING_LINE,
        0.0
    ));
    let ink = |part: &str| app.ink(line, part);
    assert!(
        ink("3 of").bottom() < ink("m3").bottom() - 2.0,
        "{} {}",
        ink("3 of"),
        ink("m3")
    );
    assert!(
        ink("2,").bottom() > ink("CO2").bottom() + 0.5,
        "{} {}",
        ink("2,"),
        ink("CO2")
    );
}

#[test]
fn the_lines_are_short_enough_to_read() {
    let line = "The rain barrel is enough for ten days without rain, and then the water comes from the well behind the house, which is cold in summer. ";
    let app = App::noted(vec2(1900.0, 900.0), noted(page_of(&line.repeat(6))));
    let shapes = &app.window.output().shapes;
    let rows = shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(it) if it.galley.job.text.starts_with("The rain") => Some(
            it.galley
                .rows
                .iter()
                .map(|row| row.glyphs.len())
                .collect::<Vec<_>>(),
        ),
        _ => None,
    });
    let rows = rows.unwrap();
    let whole = &rows[..rows.len() - 1];
    assert!(
        whole.iter().all(|letters| (55..=82).contains(letters)),
        "{rows:?}"
    );
}

/// Alone in the window the lines stand in the middle.
#[test]
fn the_lines_stand_in_the_middle_of_a_wide_side() {
    let mut app = App::noted(metrics::LIBRARY_MIN, all_of_it());
    choose_side(&mut app, "Text");
    let side = app.side(TEXT);
    let line = app.painted("Page 1")[0].left() - side.left();
    let wanted = (side.width() - metrics::READING_W) * 0.5;
    assert!((line - wanted).abs() < 1.5, "{line} {wanted}");
}

/// What is there instead of a text stands where the text would.
#[test]
fn a_page_without_text_says_so_right_below_its_name() {
    let mut view = page_of("Some words");
    view.pages.push(view.pages[0].clone());
    view.pages[1].blocks.clear();
    let app = App::noted(WIDE, noted(view));
    let names = [app.painted("Page 1"), app.painted("Page 2")];
    let name = |at: usize| names[at].iter().map(|it| it.right()).fold(0.0, f32::max);
    let top = |at: usize| {
        let there = names[at].iter().find(|it| it.right() == name(at));
        there.unwrap().bottom()
    };
    let words = app.painted("Some words")[0].top() - top(0);
    let instead = app.painted("No text on this page.")[0].top() - top(1);
    assert!((words - instead).abs() < 4.0, "{words} {instead}");
}

#[test]
fn numbers_end_and_columns_begin_at_one_place() {
    let app = shown("9. nine\n10. ten\n\n|a|b|\n|-|--:|\n|c|7|\n|dd|12|");
    let at = |text: &str| app.painted(text)[0];
    assert!((at("9.").right() - at("10.").right()).abs() < 0.6);
    assert!((at("nine").left() - at("ten").left()).abs() < 0.6);
    assert!(at("10.").right() < at("ten").left());
    assert!((at("c").left() - at("dd").left()).abs() < 0.6);
    let right = |text: &str| {
        let shapes = &app.window.output().shapes;
        let found = shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(it) if it.galley.job.text == text => {
                Some(shape.shape.visual_bounding_rect().right())
            }
            _ => None,
        });
        found.unwrap()
    };
    assert!((right("7") - right("12")).abs() < 1.0);
}

#[test]
fn a_cell_wraps_before_a_table_scrolls() {
    let long = "word ".repeat(40);
    let app = shown(&format!("|a|b|\n|-|-|\n|{long}|short|"));
    let side = app.side(TEXT);
    let cell = app.painted(long.trim())[0];
    assert!(cell.height() > 60.0, "{cell}");
    assert!(side.contains_rect(app.painted("short")[0]));
}

#[test]
fn a_br_makes_a_row_higher_and_voiceover_hears_no_line_end() {
    let app = shown("|Day|Work|\n|-|-|\n|Monday|dig<br>water|\n|Tuesday|rest|");
    let high = |text: &str| app.painted(text)[0].height();
    assert_eq!(high("dig\nwater"), 2.0 * high("rest"));
    let said: Vec<_> = app.nodes().filter_map(|(_, node)| said(node)).collect();
    assert!(said.contains(&"Monday, dig water".to_owned()), "{said:?}");
}

/// Beside many columns a table is wider than the side, and scrolls on its own.
#[test]
fn a_wide_table_scrolls_in_its_own_place() {
    let mut app = shown(TABLES);
    let side = app.side(TEXT);
    let heading = app.painted("Seeds for next year")[0];
    let first = app.painted("Tomato")[0];
    assert!(
        app.painted("Market hall")
            .iter()
            .all(|at| at.left() > side.right())
    );
    app.wheel(first.center(), vec2(-5_000.0, 0.0), Modifiers::NONE);
    let last = app.painted("Market hall")[0];
    assert!(side.contains_rect(last), "{last} {side}");
    assert_eq!(app.painted("Seeds for next year")[0], heading);
    assert!(side.contains_rect(app.painted("61 mm")[0]));
}

#[test]
fn the_arrows_scroll_a_wide_table() {
    let mut app = shown(TABLES);
    let first = app.painted("Tomato")[0];
    app.click_text(app.painted("Seeds for next year")[0].center());
    assert_eq!(app.focused(), TEXT);
    app.key(Key::ArrowRight);
    assert!(
        app.painted("Tomato")
            .first()
            .is_none_or(|at| at.left() < first.left() - 20.0)
    );
    app.key(Key::ArrowLeft);
    assert_eq!(app.painted("Tomato")[0], first);
}

/// Only the first one that is in view.
#[test]
fn the_arrows_leave_the_second_table_alone() {
    let line = "word ".repeat(30);
    let mut app = shown(&format!(
        "Above\n\n```\none {line}\n```\n\n```\ntwo {line}\n```"
    ));
    let left = |app: &App, name: &str| app.painted(&format!("{name} {line}"))[0].left();
    let before = [left(&app, "one"), left(&app, "two")];
    app.click_text(app.painted("Above")[0].center());
    app.key(Key::ArrowRight);
    assert!(left(&app, "one") < before[0] - 20.0);
    assert_eq!(left(&app, "two"), before[1]);
}

/// Code that is only a little wider than the side scrolls too.
#[test]
fn a_little_too_wide_is_too_wide() {
    let line = "0123456789".repeat(4);
    let mut app = shown(&format!("```\n{line}\n```"));
    let (before, side) = (app.painted(&line)[0], app.side(TEXT));
    assert!(before.right() > side.right() - 30.0 && before.right() < side.right() + 60.0);
    app.wheel(
        before.left_center() + vec2(9.0, 0.0),
        vec2(-500.0, 0.0),
        Modifiers::NONE,
    );
    let after = app.painted(&line)[0];
    assert!(after.left() < before.left() && after.right() < side.right() - 30.0);
}

/// The widest line is guessed by its letters. One with wide letters is seen to its end all the same.
#[test]
fn the_end_of_each_line_of_code_can_be_reached() {
    let wide = "\u{b94}".repeat(40);
    let mut app = shown(&format!("```\n{}\n{wide}\n```", "x".repeat(41)));
    app.window.run_steps(5);
    let (line, side) = (app.painted(&wide)[0], app.side(TEXT));
    assert!(line.width() > 420.0, "{line}");
    app.wheel(
        line.left_center() + vec2(9.0, 0.0),
        vec2(-5_000.0, 0.0),
        Modifiers::NONE,
    );
    let line = app.painted(&wide)[0];
    assert!(line.right() < side.right(), "{line} {side}");
}

/// A tab is as wide as some letters, and a line with many of them has more than one line.
#[test]
fn lines_with_tabs_do_not_lie_over_each_other() {
    let line = format!("{}end", "\t".repeat(13));
    let mut app = shown(&format!("{line}\nnext"));
    app.toggle_markdown();
    let (tabs, next) = (app.painted(&line)[0], app.painted("next")[0]);
    assert!(tabs.height() > metrics::CODE_LINE * 1.5, "{tabs}");
    assert!(tabs.bottom() <= next.top() + 0.5, "{tabs} {next}");
}

/// The bar has room below the last row, and in code it begins where the words begin.
#[test]
fn the_sideways_bar_is_no_line_below_a_word() {
    let app = shown(TABLES);
    let words = app.painted("Lettuce")[0];
    let below = app.sideways_bar().top() - words.bottom();
    assert!((8.0..18.0).contains(&below), "{below}");
    let next = app.painted("A small one below it:")[0].top() - app.sideways_bar().bottom();
    assert!(next > 8.0, "{next}");
    let app = shown(CODE);
    let words = app.painted("import time")[0];
    assert!((app.sideways_bar().left() - words.left()).abs() < 1.0);
}

/// The words of a head are strong and wider than others.
#[test]
fn the_head_of_a_narrow_column_has_one_line() {
    let app = shown("|Rows of beans|b|\n|-|-|\n|1|2|");
    let head = app.painted("Rows of beans")[0];
    assert!(head.height() < metrics::READING_LINE * 1.5, "{head}");
}

#[test]
fn what_stands_before_the_words_has_room() {
    let app = shown("123456. far\n123457. farther\n\nplain");
    let number = app.painted("123457.")[0];
    let left = app.painted("plain")[0].left();
    assert!(number.left() >= left - 0.5, "{number} {left}");
    assert!(number.right() < app.painted("farther")[0].left());
    // Deep lists leave half of the side to the words.
    let deep: String = (0..8)
        .map(|n| format!("{}- in {n}\n", "  ".repeat(n)))
        .collect();
    let app = shown(&deep);
    let side = app.side(TEXT);
    assert!(app.painted("in 7")[0].left() < side.center().x + 1.0);
}

// The Markdown itself

#[test]
fn the_switch_shows_the_markdown() {
    let mut app = shown(GARDEN);
    assert!(!app.markdown());
    app.toggle_markdown();
    assert!(app.markdown());
    assert!(app.has("# Garden plan") && !app.has("Buy"));
    assert_eq!(
        app.look("# Garden plan", "# Garden plan").font_id,
        metrics::mono()
    );
    assert_eq!(
        app.node(Role::Switch, SHOW_MARKDOWN).toggled(),
        Some(Toggled::True)
    );
    // It stays for the next note.
    app.change(|state| {
        state
            .model
            .act(|library| library.open_note("INBOX/Other.note", None));
        state.model.act(|library| library.open_note(PLAN, None));
    });
    assert!(app.has("# Garden plan"));
    app.toggle_markdown();
    assert!(app.has("Buy"));
}

#[test]
fn the_switch_is_only_there_with_a_text() {
    let mut app = App::noted(metrics::LIBRARY_MIN, noted(page_of(GARDEN)));
    let switch = |app: &App| {
        let switch = app
            .window
            .query_by_role_and_label(Role::Switch, SHOW_MARKDOWN);
        switch.map(|switch| switch.rect())
    };
    assert_eq!(switch(&app), None);
    choose_side(&mut app, "Text");
    let at = switch(&app).unwrap();
    let choice = app
        .window
        .get_by_role_and_label(Role::RadioButton, "Pages")
        .rect();
    assert!(at.right() < choice.left());
}

/// The same words stay on top.
#[test]
fn the_switch_keeps_the_place() {
    let source: String = (0..80)
        .map(|n| format!("## Part {n}\n\n{}\n\n", "**Water** early. ".repeat(12)))
        .collect();
    let mut app = shown(&source);
    app.wheel(
        app.side(TEXT).center(),
        vec2(0.0, -4_000.0),
        Modifiers::NONE,
    );
    let first = |app: &App, before: &str| {
        let side = app.side(TEXT);
        let there = (0..80_usize).filter_map(|n| {
            let at = *app.painted(&format!("{before}Part {n}")).first()?;
            side.contains(at.center()).then_some((n, at.top()))
        });
        there.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0
    };
    let before = first(&app, "");
    assert!(before > 5);
    app.toggle_markdown();
    let after = first(&app, "## ");
    assert!(after.abs_diff(before) <= 1, "{before} {after}");
    app.toggle_markdown();
    assert_eq!(first(&app, ""), before);
}

// Marking and copying

#[test]
fn a_copy_over_paragraphs_lists_and_tables() {
    let mut app = shown("One paragraph\n\n- first\n- second\n\n|a|b|\n|-|-|\n|c|dd|");
    let from = app.letter("One paragraph", "paragraph");
    let to = app.painted("dd")[0].right_center() + vec2(12.0, 0.0);
    app.mark(from, to);
    let wanted = "paragraph\n\n- first\n- second\n\na\tb\nc\tdd";
    assert_eq!(app.copy().as_deref(), Some(wanted));
    // From the bottom to the top it is the same.
    app.mark(to, from);
    assert_eq!(app.copy().as_deref(), Some(wanted));
    // A click ends it.
    app.click_text(from);
    assert_eq!(app.copy(), None);
}

#[test]
fn shift_and_a_click_mark_up_to_there() {
    let mut app = shown("one two three\n\nfour five six");
    app.click_text(app.letter("one two three", "two"));
    app.click_with(app.letter("four five six", " six"), Modifiers::SHIFT);
    assert_eq!(app.copy().as_deref(), Some("two three\n\nfour five"));
}

#[test]
fn a_double_click_marks_a_word_and_a_third_one_the_paragraph() {
    let mut app = shown("one two three\n\nfour");
    let at = app.letter("one two three", "wo");
    app.double_click_at(at);
    assert_eq!(app.copy().as_deref(), Some("two"));
    app.window.run_steps(20);
    app.window.event(Event::PointerMoved(at));
    for _ in 0..3 {
        for pressed in [true, false] {
            app.window.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            app.window.step();
        }
    }
    assert_eq!(app.copy().as_deref(), Some("one two three"));
}

#[test]
fn cmd_a_marks_the_whole_text() {
    let mut app = shown(GARDEN);
    app.click_text(app.painted("Buy")[0].center());
    app.cmd_a();
    let all = app.copy().unwrap();
    assert!(all.starts_with("Garden plan\n\nTwo raised beds"));
    assert!(all.ends_with("Ask Mia about the old gate."));
    app.toggle_markdown();
    assert_eq!(app.copy(), None, "another text has no mark");
    app.click_text(app.painted("# Garden plan")[0].center());
    app.cmd_a();
    assert_eq!(app.copy().as_deref(), Some(GARDEN.trim_end()));
    // The search field has its own.
    cmd(&mut app.window, Key::F);
    app.window.run();
    assert_eq!(app.copy(), None);
}

/// What was marked stays when it scrolls out of view.
#[test]
fn a_mark_stays_out_of_view() {
    let source: String = (0..200).map(|n| format!("Line {n}\n\n")).collect();
    let mut app = shown(&source);
    let at = app.painted("Line 2")[0];
    app.mark(at.left_center(), app.painted("Line 4")[0].right_center());
    app.wheel(
        app.side(TEXT).center(),
        vec2(0.0, -3_000.0),
        Modifiers::NONE,
    );
    assert!(!app.has("Line 2"));
    assert_eq!(app.copy().as_deref(), Some("Line 2\n\nLine 3\n\nLine 4"));
}

/// The text scrolls while the pointer pulls below it.
#[test]
fn a_drag_below_the_text_scrolls() {
    let source: String = (0..200).map(|n| format!("Line {n}\n\n")).collect();
    let mut app = shown(&source);
    let side = app.side(TEXT);
    app.window.drag_at(app.painted("Line 2")[0].left_center());
    app.window.step();
    app.window.hover_at(side.center_bottom() + vec2(0.0, 30.0));
    app.window.run_steps(60);
    assert!(!app.has("Line 2"));
    app.window.drop_at(side.center_bottom() + vec2(0.0, 30.0));
    app.window.run_steps(5);
    let copied = app.copy().unwrap();
    assert!(copied.starts_with("Line 2\n\n") && copied.contains("Line 25"));
    assert!(app.window.run() <= 5, "nothing scrolls any more");
}

#[test]
fn the_menu_copies() {
    let mut app = shown("one two\n\nthree");
    let at = app.painted("one two")[0].center();
    app.click_at(at, PointerButton::Secondary);
    assert_eq!(app.menu(), ["Select All"]);
    app.window
        .get_by_role_and_label(Role::MenuItem, "Select All")
        .click();
    app.window.run();
    app.window.run_steps(5);
    app.click_at(at, PointerButton::Secondary);
    assert_eq!(app.menu(), ["Copy", "Select All"]);
    app.window
        .get_by_role_and_label(Role::MenuItem, "Copy")
        .click();
    let mut copied = None;
    for _ in 0..4 {
        app.window.step();
        copied = copied.or(app.copied());
    }
    assert_eq!(copied.as_deref(), Some("one two\n\nthree"));
}

/// What was marked in the old text is another part of the new one.
#[test]
fn the_mark_goes_when_the_text_changes() {
    let mut app = shown("one two three");
    app.double_click_at(app.letter("one two three", "wo"));
    assert_eq!(app.copy().as_deref(), Some("two"));
    app.changed(Ok(page_of("nothing of it is here")));
    app.window.run_steps(10);
    assert!(app.has("nothing of it is here"));
    assert_eq!(app.copy(), None);
}

/// Without the mouse, whose click would take the mark away on its own.
#[test]
fn the_switch_takes_the_mark_away() {
    let mut app = shown("one two three");
    app.double_click_at(app.letter("one two three", "wo"));
    app.window
        .get_by_role_and_label(Role::Switch, SHOW_MARKDOWN)
        .focus();
    app.window.run();
    assert_eq!(app.copy().as_deref(), Some("two"));
    app.key(Key::Space);
    assert!(app.markdown());
    assert_eq!(app.copy(), None);
}

/// Below and beside the words of a cell is still that cell.
#[test]
fn a_mark_in_a_table_goes_by_the_cell() {
    let long = "word ".repeat(40);
    let long = long.trim();
    let mut app = shown(&format!("|a|b|\n|-|-|\n|{long}|short one|"));
    let (cell, words) = (app.painted(long)[0], app.painted("short one")[0]);
    let below = egui::pos2(words.right() - 2.0, cell.bottom() - 2.0);
    assert!(below.y > words.bottom() + 20.0);
    app.double_click_at(below);
    assert_eq!(app.copy().as_deref(), Some("one"));
    app.window.run_steps(20);
    app.mark(words.left_center() + vec2(0.5, 0.0), below);
    assert_eq!(app.copy().as_deref(), Some("short one"));
    // Between two columns too.
    app.window.run_steps(20);
    app.mark(
        words.left_center() + vec2(0.5, 0.0),
        egui::pos2(words.left() - 5.0, words.center().y),
    );
    assert_eq!(app.copy(), None);
}

/// A cell without words is one too, also at the end of a row, where the text leaves it out.
#[test]
fn a_cell_without_words_has_its_own_place() {
    let mut app = shown("|one|two|three|four|\n|-|-|-|-|\n|first||last one||\n|a|b|c|d|");
    let below = |app: &App, head: &str, row: &str| {
        let (head, row) = (app.painted(head)[0], app.painted(row)[0]);
        egui::pos2(head.center().x, row.center().y)
    };
    let empty = below(&app, "two", "first");
    let end = below(&app, "four", "first");
    for at in [empty, end] {
        app.double_click_at(app.letter("first", "irs"));
        assert_eq!(app.copy().as_deref(), Some("first"));
        app.window.run_steps(20);
        app.double_click_at(at);
        assert_eq!(app.copy(), None);
        app.window.run_steps(20);
    }
    let (first, last) = (app.painted("first")[0], app.painted("last one")[0]);
    let (first, last) = (first.left_center(), last.right_center());
    for (from, to, copy) in [
        (first, empty, "first\t"),
        (last, empty, "\tlast one"),
        (first, last, "first\t\tlast one"),
        (last, first, "first\t\tlast one"),
        // The text of a row ends with its last word.
        (first, end, "first\t\tlast one"),
        (empty, end, "\tlast one"),
    ] {
        app.mark(from, to);
        assert_eq!(app.copy().as_deref(), Some(copy));
        app.window.run_steps(20);
    }
}

/// Nothing is left to scroll, so nothing has to be drawn again.
#[test]
fn a_held_pointer_below_the_end_lets_the_window_rest() {
    let source: String = (0..60).map(|n| format!("Line {n}\n\n")).collect();
    let mut app = shown(&source);
    let side = app.side(TEXT);
    app.window.drag_at(app.painted("Line 2")[0].left_center());
    app.window.step();
    app.window.hover_at(side.center_bottom() + vec2(0.0, 60.0));
    let rests = (0..600).any(|_| {
        app.window.step();
        app.has("Line 59") && !app.asks_again()
    });
    assert!(rests, "it still asks for frames");
}

/// A drag from there upwards takes the text along in which it began.
#[test]
fn a_drag_up_from_a_text_from_the_right_marks_it() {
    let hebrew = "\u{5e8}\u{5e9}\u{5d9}\u{5de}\u{5ea}";
    let mut app = shown(&format!("before\n\n{hebrew}\n\nafter"));
    let from = app.painted("after")[0].left_top() - vec2(-10.0, 20.0);
    app.mark(from, app.letter("before", "fore"));
    assert_eq!(app.copy(), Some(format!("fore\n\n{hebrew}")));
}

/// egui draws such a line in the order of the eye, so only the whole of it can be marked. The copy has
/// it as it was written.
#[test]
fn a_text_from_the_right_is_copied_as_it_was_written() {
    let hebrew = "\u{5e8}\u{5e9}\u{5d9}\u{5de}\u{5ea} \u{5e7}\u{5e0}\u{5d9}\u{5d5}\u{5ea} 12";
    let mut app = shown(&format!(
        "before\n\n**{}** {}\n\nafter",
        &hebrew[..10],
        &hebrew[11..]
    ));
    let from = app.letter("before", "fore");
    let below = app.painted("after")[0];
    app.mark(from, pos_above(below));
    assert_eq!(app.copy(), Some(format!("fore\n\n{hebrew}")));
}

/// A little above the top of a text.
fn pos_above(text: Rect) -> Pos2 {
    text.left_top() - vec2(-20.0, 20.0)
}

// Links

const LINKED: &str =
    "See the [seed list](https://example.org/seeds) or [this](javascript:alert(1)).";
const LINKED_TEXT: &str = "See the seed list or this (javascript:alert(1)).";

#[test]
fn only_a_link_of_the_web_opens() {
    let mut app = shown(LINKED);
    app.click_text(app.letter(LINKED_TEXT, "list"));
    assert_eq!(app.opened(), ["https://example.org/seeds"]);
    app.click_text(app.letter(LINKED_TEXT, "this"));
    app.click_text(app.letter(LINKED_TEXT, "See"));
    assert_eq!(app.opened(), [""; 0]);
    // To mark the words of a link opens nothing.
    app.mark(
        app.letter(LINKED_TEXT, "seed"),
        app.letter(LINKED_TEXT, "list"),
    );
    assert_eq!(app.opened(), [""; 0]);
    // With the keyboard.
    app.window
        .get_by_role_and_label(Role::Link, "seed list")
        .focus();
    app.window.run();
    app.key(Key::Enter);
    assert_eq!(app.opened(), ["https://example.org/seeds"]);
    // VoiceOver.
    app.window
        .get_by_role_and_label(Role::Link, "seed list")
        .click_accesskit();
    app.window.run();
    assert_eq!(app.opened(), ["https://example.org/seeds"]);
    let link = app.node(Role::Link, "seed list");
    assert!(link.supports_action(egui::accesskit::Action::Click));
    assert_eq!(link.description(), Some("https://example.org/seeds"));
    assert_eq!(
        app.nodes()
            .filter(|(_, node)| node.role() == Role::Link)
            .count(),
        1
    );
}

/// With Shift a click marks up to there, with Ctrl it opens the menu, and the second click of two marks
/// the word.
#[test]
fn a_click_that_means_something_else_opens_no_link() {
    let mut app = shown(LINKED);
    let (at, link) = (Modifiers::SHIFT, app.letter(LINKED_TEXT, "list"));
    app.click_with(link, at);
    assert_eq!(app.opened(), [""; 0]);
    app.window.run_steps(20);
    app.click_with(link, Modifiers::CTRL);
    assert_eq!(app.opened(), [""; 0]);
    app.key(Key::Escape);
    app.window.run_steps(20);
    app.double_click_at(link);
    assert_eq!(app.opened().len(), 1);
}

/// A right click with Ctrl keeps what is marked, so that the menu can copy it.
#[test]
fn a_click_with_ctrl_keeps_the_mark() {
    let mut app = shown("one two three\n\nfour");
    app.double_click_at(app.letter("one two three", "wo"));
    app.window.run_steps(20);
    app.click_with(app.painted("four")[0].center(), Modifiers::CTRL);
    app.key(Key::Escape);
    assert_eq!(app.copy().as_deref(), Some("two"));
}

#[test]
fn the_mark_is_only_for_the_text() {
    let mut app = shown("one two three\n\nfour");
    app.double_click_at(app.letter("one two three", "wo"));
    app.click_text(app.side(PAGES).left_bottom() + vec2(3.0, -3.0));
    assert_eq!(app.copy(), None, "a click beside it takes the mark away");
    assert_ne!(app.focused(), TEXT);
    app.cmd_a();
    assert_eq!(app.copy(), None, "the keys belong to the other side");
}

/// The tooltip has a few lines at most, and the host is in it.
#[test]
fn a_long_address_does_not_fill_the_window() {
    let address = format!("https://a.example/{}", "b".repeat(1_900));
    let mut app = shown(&format!("[a link]({address})"));
    let at = app.letter("a link", "link");
    let texts = app.texts_after_a_rest_at(at);
    let tip = texts
        .iter()
        .find(|text| text.starts_with("https://a.example/b"));
    let place = app.painted(tip.expect("the tooltip"))[0];
    assert!(place.height() < 100.0, "{place}");
}

#[test]
fn a_link_with_a_strong_word_is_one_link() {
    let app = shown("[one **two** three](https://a.example) [four](https://b.example)");
    let nodes = app.nodes().filter(|(_, node)| node.role() == Role::Link);
    let names: Vec<_> = nodes.filter_map(|(_, node)| said(node)).collect();
    assert_eq!(names, ["one two three", "four"]);
}

/// The ring stands around the words, and Space opens the link.
#[test]
fn a_link_with_the_focus_has_a_ring_and_opens_with_space() {
    let mut app = shown(LINKED);
    let link = |app: &App| {
        let node = app.window.get_by_role_and_label(Role::Link, "seed list");
        node.rect()
    };
    let rings = |app: &App| {
        let around = link(app).expand(metrics::FOCUS_GAP);
        let shapes = app.window.output().shapes.iter();
        let is_ring = |shape: &egui::Shape| match shape {
            egui::Shape::Rect(it) => {
                it.stroke.width == metrics::FOCUS_LINE && it.rect.distance_to_pos(around.min) < 1.0
            }
            _ => false,
        };
        shapes.filter(|shape| is_ring(&shape.shape)).count()
    };
    assert_eq!(rings(&app), 0);
    app.window
        .get_by_role_and_label(Role::Link, "seed list")
        .focus();
    app.window.run();
    assert_eq!(rings(&app), 1);
    app.key(Key::Space);
    assert_eq!(app.opened(), ["https://example.org/seeds"]);
}

/// The lines above the view count for the place of a link, also those that end with a `<br>`.
#[test]
fn a_link_below_many_lines_keeps_its_place() {
    let below: String = (0..60).map(|n| format!("\n\nLine {n}")).collect();
    let above = "x<br>".repeat(60);
    let mut app = shown(&format!("{above}a [link](https://a.example) b{below}"));
    let text = format!("{}a link b", "x\n".repeat(60));
    let to_middle = app.letter(&text, "link").y - app.side(TEXT).center().y;
    app.wheel(
        app.side(TEXT).center(),
        vec2(0.0, -to_middle),
        Modifiers::NONE,
    );
    let at = app.letter(&text, "ink");
    assert!(app.side(TEXT).contains(at));
    app.click_text(at);
    assert_eq!(app.opened(), ["https://a.example"]);
}

/// What stands before a link in its first line is not the link.
#[test]
fn a_link_in_two_lines_is_only_its_words() {
    let link = "a link with so many words that it has to go on in the line below this one";
    let mut app = shown(&format!("Before it [{link}](https://a.example)"));
    let text = format!("Before it {link}");
    let (before, end) = (app.letter(&text, "efore"), app.letter(&text, "ne"));
    assert!(end.y > before.y + 10.0);
    app.click_text(before);
    assert!(app.opened().is_empty());
    app.window.run_steps(20);
    app.click_text(app.letter(&text, "link"));
    assert_eq!(app.opened(), ["https://a.example"]);
}

/// Without a space between them they are one word for the eye. The first one stands on the right.
#[test]
fn two_links_from_the_right_that_touch_are_two() {
    let (first, second) = ("https://a.example", "https://b.example");
    for (one, two) in [
        ("\u{5d7}\u{5dc}\u{5d1}", "\u{5e9}\u{5dc}"),
        ("\u{645}\u{62d}\u{636}\u{631}", "\u{628}\u{64a}\u{62a}"),
    ] {
        let mut app = shown(&format!("[{one}]({first})[{two}]({second})"));
        let of = |app: &App, name: &str| {
            let node = app.window.get_by_role_and_label(Role::Link, name);
            node.rect()
        };
        let (right, left) = (of(&app, one), of(&app, two));
        assert!(left.right() <= right.left() + 0.5, "{left} {right}");
        let word = app.painted(&format!("{one}{two}"))[0];
        app.click_text(word.right_center() - vec2(3.0, 0.0));
        assert_eq!(app.opened(), [first]);
        app.window.run_steps(20);
        app.click_text(word.left_center() + vec2(3.0, 0.0));
        assert_eq!(app.opened(), [second]);
        app.window.get_by_role_and_label(Role::Link, one).focus();
        app.window.run();
        app.key(Key::Enter);
        app.key(Key::Tab);
        app.key(Key::Enter);
        assert_eq!(app.opened(), [first, second]);
    }
}

/// What cannot be seen of a link is no place to click or to point at.
#[test]
fn a_link_ends_where_its_side_or_its_table_ends() {
    let link = "[a link with some words](https://a.example)";
    let row = format!("|{}|", [link; 8].join("|"));
    let line = format!("|{}|", ["-"; 8].join("|"));
    let below: String = (0..80).map(|n| format!("Line {n}\n\n")).collect();
    let mut app = shown(&format!("{row}\n{line}\n\n{link}\n\n{below}"));
    let side = app.side(TEXT);
    let places = |app: &App| -> Vec<Rect> {
        let links = app.window.get_all_by_role(Role::Link);
        links.map(|link| link.rect()).collect()
    };
    let table = side.shrink2(vec2(metrics::SPACE_24, 0.0));
    let there = places(&app);
    assert!((2..8).contains(&there.len()), "{there:?}");
    assert!(
        there.iter().all(|at| at.right() <= table.right() + 0.5),
        "{there:?}"
    );
    assert!(
        there.iter().any(|at| at.right() > table.right() - 0.5),
        "one is cut"
    );
    let last = there.last().unwrap();
    let to_middle = last.center().y - side.top();
    app.wheel(side.center(), vec2(0.0, -to_middle), Modifiers::NONE);
    let there = places(&app);
    assert_eq!(there.len(), 1);
    assert!(
        there[0].top() >= side.top() - 0.5 && there[0].height() < 18.0,
        "{there:?}"
    );
}

#[test]
fn a_link_says_where_it_leads_to() {
    let mut app = shown(LINKED);
    let at = app.letter(LINKED_TEXT, "list");
    let texts = app.texts_after_a_rest_at(at);
    assert!(
        texts.iter().any(|text| text == "https://example.org/seeds"),
        "{texts:?}"
    );
    let cursor = app.window.output().platform_output.cursor_icon;
    assert_eq!(cursor, egui::CursorIcon::PointingHand);
    let texts = app.texts_after_a_rest_at(app.letter(LINKED_TEXT, "See"));
    assert!(!texts.iter().any(|text| text.starts_with("https://")));
}

// What a search found

#[test]
fn a_hit_marks_a_row_an_item_or_a_line() {
    let app = App::noted(WIDE, found(GARDEN, "sungold", "| South"));
    assert_eq!(app.found_parts(), ["South, Tomatoes, Sungold, 12"]);
    let word = app.look("Tomatoes, Sungold", "Sungold");
    assert!(!word.underline.is_empty() && word.background != egui::Color32::TRANSPARENT);
    let row = app.painted("Tomatoes, Sungold")[0];
    assert!(app.side(TEXT).contains_rect(row));
    let app = App::noted(WIDE, found(GARDEN, "THYME", "Basil and"));
    assert_eq!(app.found_parts(), ["Done: Basil and thyme"]);
    let app = App::noted(WIDE, found(GARDEN, "days", "def litres"));
    assert_eq!(app.found_parts().len(), 2);
    let app = App::noted(WIDE, found(GARDEN, "barrel fence", "Two raised"));
    assert_eq!(app.found_parts().len(), 1);
}

/// The ground of a found row ends above the bar.
#[test]
fn the_ground_of_the_last_row_ends_above_the_bar() {
    let app = App::noted(WIDE, found(TABLES, "lettuce", "| Lettuce"));
    let row = app.painted("Lettuce")[0];
    let shapes = app.window.output().shapes.iter();
    let grounds = shapes.filter_map(|shape| match &shape.shape {
        egui::Shape::Rect(it) if it.rect.width() == metrics::FOCUS_LINE => Some(it.rect),
        _ => None,
    });
    let mut grounds = grounds.filter(|at| at.y_range().contains(row.center().y));
    let ground = grounds.next().expect("the line beside the row");
    assert!(ground.bottom() > row.bottom());
    assert!(ground.bottom() <= app.sideways_bar().top());
}

#[test]
fn the_mark_goes_with_a_click_in_the_text() {
    let mut app = App::noted(WIDE, found(GARDEN, "thyme", "Basil and"));
    app.toggle_markdown();
    assert_eq!(app.found_parts(), ["- [x] Basil and thyme"]);
    app.toggle_markdown();
    app.wheel(app.side(TEXT).center(), vec2(0.0, -50.0), Modifiers::NONE);
    assert_eq!(app.found_parts().len(), 1);
    app.click_text(app.painted("Basil and thyme")[0].center());
    assert!(app.found_parts().is_empty());
}

/// The same hit is clicked twice, with some scrolling between, while its note is open.
#[test]
fn a_hit_in_the_open_note_scrolls_to_it_each_time() {
    let source: String = (0..80).map(|n| format!("Line {n} of it\n\n")).collect();
    let mut app = App::noted(WIDE, noted(page_of(&source)));
    let hit = || Block {
        page: page_of(&source).pages[0].page_id.clone(),
        block: "b40".into(),
    };
    for _ in 0..2 {
        assert!(!app.has("Line 40 of it"));
        let open = |library: &mut Library| library.open_note(PLAN, Some(hit()));
        app.state.borrow_mut().model.act(open);
        app.window.run();
        let line = app.painted("Line 40 of it")[0];
        let below = line.top() - app.side(TEXT).top();
        assert!((8.0..16.0).contains(&below), "{below}");
        assert_eq!(app.found_parts(), ["Line 40 of it"]);
        app.wheel(app.side(TEXT).center(), vec2(0.0, 9_000.0), Modifiers::NONE);
        app.window.run_steps(20);
    }
}

/// The found word itself is in view: in a long paragraph, and in a column far on the right.
#[test]
fn the_found_word_is_in_view() {
    let long = format!("{} needle {}", "hay ".repeat(700), "hay ".repeat(200));
    let app = App::noted(WIDE, found(&long, "needle", "needle"));
    let (word, side) = (app.letter(long.trim_end(), "needle"), app.side(TEXT));
    assert!(side.contains(word), "{word} {side}");

    let app = App::noted(WIDE, found(TABLES, "Swap", "Runner"));
    let word = app.letter("Swap with Mia", "Swap");
    assert!(side.contains(word), "{word} {side}");
}

// VoiceOver

#[test]
fn voiceover_knows_the_parts_of_the_text() {
    let app = shown(
        "# One\n\nTwo\n\n## Three\n\n- [ ] four\n- [x] five\n- six\n\n7. seven\n\n|a|b|\n|-|-|\n|c||",
    );
    let headings = app.nodes().map(|(_, node)| node);
    let headings = headings.filter(|node| node.role() == Role::Heading && node.level().is_some());
    let headings: Vec<_> = headings
        .map(|node| (said(node).unwrap(), node.level().unwrap()))
        .collect();
    assert_eq!(headings, [("One".to_owned(), 1), ("Three".to_owned(), 2)]);
    let labels: Vec<_> = app
        .nodes()
        .filter(|(_, node)| node.role() == Role::Label)
        .filter_map(|(_, node)| said(node))
        .collect();
    let mut rest = labels.iter();
    for text in [
        "Two",
        "Not done: four",
        "Done: five",
        "six",
        "7. seven",
        "a, b",
        "c",
    ] {
        assert!(rest.any(|label| label == text), "{text} in {labels:?}");
    }
}

// Texts that want to harm

/// Nothing of the text is outside of its side.
#[test]
fn hostile_texts_stay_in_their_side() {
    let table = |rows: usize| format!("|a|b|\n|-|-|\n{}", "|one two|3|\n".repeat(rows));
    let texts = [
        HOSTILE.to_owned(),
        "> ".repeat(10_000) + "a",
        "- ".repeat(10_000) + "a",
        table(5_000),
        format!(
            "|{}\n|{}\n|{}",
            "word|".repeat(60),
            "-|".repeat(60),
            "x|".repeat(60)
        ),
        "x".repeat(50_000),
        format!("```\n{}", "x".repeat(50_000)),
        format!("|a|\n|-|\n|{}|", "x".repeat(3_000)),
        "\u{5e2}\u{5d5}\u{5d3} ".repeat(3_000),
        format!("a{}", "\u{301}".repeat(5_000)),
    ];
    for text in texts {
        for size in [WIDE, metrics::LIBRARY_MIN] {
            let mut app = opened(page_of(&text), size);
            app.window.run_steps(4);
            if size == metrics::LIBRARY_MIN {
                app.window
                    .get_by_role_and_label(Role::RadioButton, "Text")
                    .click();
                app.window.run_steps(6);
            }
            for _ in 0..2 {
                let side = app.side(TEXT);
                for shape in &app.window.output().shapes {
                    let seen = shape
                        .shape
                        .visual_bounding_rect()
                        .intersect(shape.clip_rect);
                    let is_of_text = matches!(&shape.shape, egui::Shape::Text(it) if it.galley.job.text.len() > 200);
                    if is_of_text && seen.is_positive() {
                        assert!(side.expand(1.0).contains_rect(seen), "{seen} {side}");
                    }
                }
                app.wheel(side.center(), vec2(-300.0, -700.0), Modifiers::NONE);
            }
        }
    }
}

/// While the heights are found out, what is in view stays where it is.
#[test]
fn nothing_jumps_while_a_long_text_is_laid_out() {
    let source: String = (0..600)
        .map(|n| format!("Start {n}\n\n{}\n\n", "\u{fc}ber word ".repeat(n % 60)))
        .collect();
    let mut app = opened(note_view(PLAN, &[&source, &source]), WIDE);
    app.window.step();
    let side = app.side(TEXT);
    app.window.event(Event::PointerMoved(side.center()));
    app.window.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -20_000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    app.window.run_steps(12);
    let first = |app: &App| {
        let there = (0..600).filter_map(|n| {
            let at = *app.painted(&format!("Start {n}")).first()?;
            side.contains(at.center()).then_some((n, at.top()))
        });
        there.min_by(|a, b| a.1.total_cmp(&b.1))
    };
    let before = first(&app).unwrap();
    assert!(before.0 > 20, "{before:?}");
    let mut frames = 0;
    while frames < 400 && app.asks_again() {
        app.window.step();
        frames += 1;
        let now = first(&app).unwrap();
        assert!(
            now.0 == before.0 && (now.1 - before.1).abs() < 1.5,
            "{before:?} {now:?}"
        );
    }
    assert!(frames > 5, "{frames}");
}

/// What comes into view above is higher than it was guessed. The rest moves only as far as the wheel goes.
#[test]
fn nothing_jumps_on_the_way_up() {
    // The guess is made for usual letters, and these are wide.
    let source: String = (0..900)
        .map(|n| format!("Start {n}\n\n{}\n\n", "WWWWWW MMMMMM ".repeat(12)))
        .collect();
    let pages = [source.as_str(); 20];
    let mut app = opened(note_view(PLAN, &pages), WIDE);
    let side = app.side(TEXT);
    let wheel = |app: &mut App, by: f32| {
        app.window.event(Event::PointerMoved(side.center()));
        app.window.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, by),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        app.window.step();
    };
    wheel(&mut app, -900_000.0);
    app.window.run_steps(12);
    let there = |app: &App| -> Vec<(usize, f32)> {
        let all = (0..900).filter_map(|n| {
            let at = *app.painted(&format!("Start {n}")).first()?;
            Some((n, at.top()))
        });
        all.collect()
    };
    let mut before = there(&app);
    for _ in 0..60 {
        assert!(app.asks_again(), "the heights are still found out");
        wheel(&mut app, 30.0);
        let now = there(&app);
        for (n, top) in &now {
            let was = before.iter().find(|(one, _)| one == n);
            let by = was.map_or(0.0, |(_, was)| top - was);
            assert!((-1.5..32.0).contains(&by), "{n} went {by}");
        }
        before = now;
    }
}

/// A page of a megabyte in one line, and the window rests after a while.
#[test]
fn a_megabyte_in_one_line_comes_to_rest() {
    let mut app = opened(page_of(&"word ".repeat(250_000)), WIDE);
    assert!(app.has("Page 1 of 1"));
    for _ in 0..600 {
        if !app.asks_again() {
            return;
        }
        app.window.step();
    }
    panic!("it still asks for frames");
}

// The pictures

fn all_of_it() -> Model {
    noted(page_of(GARDEN))
}

#[test]
fn picture_of_a_text_with_everything() {
    let size = vec2(1200.0, 1500.0);
    take("note-text", size, all_of_it, |_| {});
}

#[test]
fn picture_of_a_wide_table() {
    take("note-text-table", WIDE, || noted(page_of(TABLES)), |_| {});
}

#[test]
fn picture_of_code() {
    take("note-text-code", WIDE, || noted(page_of(CODE)), |_| {});
}

#[test]
fn pictures_of_a_hit() {
    let results = &mut SnapshotResults::new();
    take_all(
        results,
        "note-hit-table",
        WIDE,
        || found(GARDEN, "sungold beans", "| South"),
        |_| {},
    );
    take_all(
        results,
        "note-hit-code",
        WIDE,
        || found(CODE, "sleep bed", "time.sleep"),
        |_| {},
    );
    take_all(
        results,
        "note-hit-text",
        WIDE,
        || found(GARDEN, "rain soil", "Two raised"),
        |_| {},
    );
}

#[test]
fn picture_of_the_markdown() {
    take("note-raw", WIDE, all_of_it, |app| {
        app.toggle_markdown();
        app.window.remove_cursor();
        app.window.run_steps(10);
    });
}

#[test]
fn picture_of_a_text_in_a_narrow_window() {
    take(
        "note-narrow-everything",
        metrics::LIBRARY_MIN,
        all_of_it,
        |app| {
            choose_side(app, "Text");
            app.window.remove_cursor();
            app.window.run_steps(10);
        },
    );
}

#[test]
fn picture_of_a_hostile_text() {
    take(
        "note-hostile",
        vec2(1200.0, 1100.0),
        || noted(page_of(HOSTILE)),
        |_| {},
    );
}

#[test]
fn picture_of_what_is_marked() {
    take("note-marked", WIDE, all_of_it, |app| {
        let from = app.letter("Basil and thyme", "and");
        app.mark(from, app.painted("10.")[0].right_center() + vec2(60.0, 0.0));
    });
}
