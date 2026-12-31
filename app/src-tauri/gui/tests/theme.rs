//! The colours, the fonts, the icons and the pictures of the look.

mod common;

use common::contrast;

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use egui::{Color32, Context, MissingGlyphPolicy, Theme, vec2};
use notedown_gui::theme::{DARK, LIGHT, Palette};
use notedown_gui::{fonts, icons, metrics, theme};

const THEMES: [(Theme, &Palette); 2] = [(Theme::Light, &LIGHT), (Theme::Dark, &DARK)];

fn hex(colour: Color32) -> String {
    let [r, g, b, a] = colour.to_array();
    assert_eq!(a, 255, "a colour of the table covers what is below");
    format!("#{r:02X}{g:02X}{b:02X}")
}

// The colours

/// The rows of the table of colours in DESIGN.md: name, light, dark.
fn colour_table(text: &str) -> BTreeMap<String, [String; 2]> {
    let mut table = BTreeMap::new();
    for line in text.lines().filter(|line| line.starts_with("| `")) {
        let cells: Vec<_> = line.split('|').map(str::trim).collect();
        if !cells[2].starts_with('#') {
            continue;
        }
        let name = cells[1].trim_matches('`').to_owned();
        let old = table.insert(name.clone(), [cells[2].to_owned(), cells[3].to_owned()]);
        assert!(old.is_none(), "{name} stands in the table twice");
    }
    table
}

#[test]
fn the_colours_are_the_ones_of_design_md() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../DESIGN.md");
    let design = std::fs::read_to_string(file).expect("DESIGN.md in the root of the repository");
    let code: BTreeMap<_, _> = LIGHT
        .colours()
        .into_iter()
        .zip(DARK.colours())
        .map(|((name, light), (_, dark))| (name.to_owned(), [hex(light), hex(dark)]))
        .collect();
    assert_eq!(colour_table(&design), code);
}

#[test]
fn the_text_sizes_are_the_ones_of_design_md() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../DESIGN.md");
    let design = std::fs::read_to_string(file).expect("DESIGN.md in the root of the repository");
    let fonts = ["Regular", "Medium", "SemiBold", "Mono"];
    let table: BTreeMap<_, _> = design
        .lines()
        .filter_map(|line| {
            let cells: Vec<_> = line.split('|').map(str::trim).collect();
            let font = fonts.iter().position(|font| cells.get(2) == Some(font))?;
            let size: f32 = cells[3].parse().expect("a size");
            Some((cells[1].trim_matches('`').to_owned(), (font, size)))
        })
        .collect();
    let families = [
        metrics::body(),
        metrics::body_medium(),
        metrics::title(),
        metrics::mono(),
    ]
    .map(|font| font.family);
    let code: BTreeMap<_, _> = [
        ("body", metrics::body()),
        ("body_medium", metrics::body_medium()),
        ("body_strong", metrics::body_strong()),
        ("secondary", metrics::secondary()),
        ("button", metrics::button()),
        ("small", metrics::small()),
        ("small_medium", metrics::small_medium()),
        ("title", metrics::title()),
        ("display", metrics::display()),
        ("reading", metrics::reading()),
        ("reading_strong", metrics::reading_strong()),
        ("raised", metrics::raised()),
        ("heading", metrics::heading()),
        ("mono", metrics::mono()),
        ("mono_large", metrics::mono_large()),
    ]
    .into_iter()
    .map(|(name, font)| {
        let family = families.iter().position(|family| *family == font.family);
        (name.to_owned(), (family.expect("a known font"), font.size))
    })
    .collect();
    assert_eq!(table, code);
}

#[test]
fn the_contrast_is_measured_as_in_the_wcag() {
    assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
    assert!((contrast(Color32::from_gray(0x77), Color32::WHITE) - 4.48).abs() < 0.01);
}

/// Every pair of DESIGN.md, "What stands on what".
#[test]
fn every_text_can_be_read_on_every_ground_it_stands_on() {
    for (theme, p) in THEMES {
        let mut pairs = vec![
            ("ink on tint", p.ink, p.tint),
            ("second text on tint", p.second_on_tint(), p.tint),
            ("background on ink", p.background, p.ink),
            ("second text on ink", p.second_on_ink(), p.ink),
            ("background on ink, pointer", p.background, p.ink_hover()),
            ("background on ink, pressed", p.background, p.ink_pressed()),
            ("background on bad", p.background, p.bad),
            ("ink on tint, pressed", p.ink, p.tint_pressed()),
            (
                "second text on tint, pressed",
                p.second_on_tint(),
                p.tint_pressed(),
            ),
            ("ink on side", p.ink, p.side),
            ("muted on side", p.muted, p.side),
        ];
        for (ground, colour) in [("on background", p.background), ("on field", p.field)] {
            for text in [p.ink, p.muted, p.ok, p.wait, p.bad] {
                pairs.push((ground, text, colour));
            }
        }
        for (what, text, ground) in pairs {
            let contrast = contrast(text, ground);
            assert!(
                contrast >= 4.5,
                "{theme:?}, {what}: {} on {} has {contrast:.2}",
                hex(text),
                hex(ground)
            );
        }
    }
}

/// The dot of a state and the edge of a control are no text: 3 to 1 is enough (WCAG 1.4.11).
#[test]
fn every_mark_can_be_seen_on_every_ground_it_stands_on() {
    for (theme, p) in THEMES {
        let mut pairs = vec![
            ("edge on background", p.edge_on(p.background), p.background),
            ("edge on field", p.edge_on(p.field), p.field),
            ("edge on side", p.edge_on(p.side), p.side),
            ("edge on tint", p.edge_on(p.tint), p.tint),
        ];
        for state in [p.ok, p.wait, p.bad] {
            pairs.push(("state on side", state, p.side));
            pairs.push(("state on tint", state, p.tint));
        }
        for (what, mark, ground) in pairs {
            let contrast = contrast(mark, ground);
            assert!(contrast >= 3.0, "{theme:?}, {what}: {contrast:.2}");
        }
    }
}

#[test]
fn egui_draws_with_our_colours_in_light_and_dark() {
    let ctx = Context::default();
    theme::install(&ctx);
    for (theme, p) in THEMES {
        let style = ctx.style_of(theme);
        let v = &style.visuals;
        assert_eq!(v.dark_mode, theme == Theme::Dark);
        assert_eq!(v.panel_fill, p.background);
        assert_eq!(v.window_fill, p.background);
        assert_eq!(v.text_edit_bg_color(), p.field);
        assert_eq!(v.widgets.inactive.bg_stroke.color, p.edge);
        assert_eq!(v.text_color(), p.ink);
        assert_eq!(v.weak_text_color(), p.muted);
        assert_eq!(style.text_styles[&egui::TextStyle::Body], metrics::body());
        // Only menus have a shadow.
        assert_eq!(v.window_shadow, egui::Shadow::NONE);
        assert_ne!(v.popup_shadow, egui::Shadow::NONE);
        // A blinking cursor would draw twice a second.
        assert!(!v.text_cursor.blink);
    }
    assert_eq!(
        ctx.options(|o| o.theme_preference),
        egui::ThemePreference::System
    );
    // Cmd + and Cmd - belong to the pages of a note.
    assert!(!ctx.options(|o| o.zoom_with_keyboard));
}

#[test]
fn less_motion_means_none_and_can_be_taken_back() {
    let ctx = Context::default();
    theme::install(&ctx);
    let usual = ctx.style_of(Theme::Light);
    assert_eq!(usual.animation_time, metrics::MOTION);
    theme::set_less_motion(&ctx, true);
    for (theme, _) in THEMES {
        let style = ctx.style_of(theme);
        assert_eq!(style.animation_time, 0.0);
        assert_eq!(style.scroll_animation, egui::style::ScrollAnimation::none());
    }
    theme::set_less_motion(&ctx, false);
    assert_eq!(ctx.style_of(Theme::Light), usual);
}

#[test]
fn the_palette_follows_the_theme() {
    for (theme, p) in THEMES {
        let ctx = Context::default();
        theme::install(&ctx);
        ctx.set_theme(theme);
        run(&ctx, |ui| assert!(std::ptr::eq(theme::palette(ui), p)));
    }
}

// The fonts

fn run(ctx: &Context, draw: impl FnMut(&mut egui::Ui)) {
    let mut out = ctx.run_ui(Default::default(), draw);
    out.textures_delta.clear();
}

/// A context with the fonts of the app that panics where a box would be drawn.
fn strict() -> Context {
    let ctx = Context::default();
    ctx.set_missing_glyph_policy(MissingGlyphPolicy::Panic);
    theme::install(&ctx);
    ctx
}

/// Lays `text` out in every text style. `false`: somewhere a box or nothing would be drawn.
fn has_every_letter(ctx: &Context, text: &str) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        run(ctx, |ui| {
            for font in metrics::text_styles() {
                let line =
                    ui.painter()
                        .layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
                let glyphs = line.rows.iter().flat_map(|row| &row.row.glyphs);
                for glyph in glyphs.filter(|glyph| !glyph.chr.is_whitespace()) {
                    assert!(
                        !glyph.uv_rect.is_nothing() || glyph.advance_width == 0.0,
                        "{:?} is empty in {font:?}",
                        glyph.chr
                    );
                }
            }
        });
    }))
    .is_ok()
}

/// Without this the tests below would prove nothing.
#[test]
fn a_missing_letter_is_found() {
    assert!(!has_every_letter(&strict(), "\u{10FFFD}"));
    assert!(has_every_letter(&strict(), "Notedown"));
}

const TEXTS: [&str; 10] = [
    "日本語",
    "Gr\u{f6}\u{df}e",
    "Gro\u{308}\u{df}e",
    "🙂",
    "👍🏽 👩‍💻 🇩🇪 ❤️",
    "简体 繁體 한국어",
    "שלום مرحبا",
    "Привет Ελλάδα",
    "ไทย हिन्दी",
    "✓ ☐ ⌘ ⚠ → ≤ ∑",
];

#[test]
fn no_text_shows_boxes() {
    for text in TEXTS {
        let ctx = strict();
        fonts::ensure(&ctx, text);
        assert!(has_every_letter(&ctx, text), "{text} shows a box");
    }
}

/// A text somebody forgot to ask for shows its letters too, only its first frame takes longer.
#[test]
fn a_text_without_ensure_shows_no_boxes() {
    assert!(has_every_letter(&strict(), "日本語 🙂"));
}

#[test]
fn a_font_is_loaded_only_for_a_letter_that_is_missing() {
    let ctx = strict();
    let latin = "All in sync, 4 min ago. Gr\u{f6}\u{df}e, na\u{ef}ve \u{2026} \u{20ac}";
    fonts::ensure(&ctx, "All in sync");
    fonts::ensure(&ctx, latin);
    assert!(has_every_letter(&ctx, latin));
    assert_eq!(fonts::loaded(&ctx), Vec::<String>::new());

    fonts::ensure(&ctx, "日");
    let one = fonts::loaded(&ctx);
    assert_eq!(one.len(), 1, "{one:?}");
    fonts::ensure(&ctx, "日 日");
    assert!(has_every_letter(&ctx, "日"));
    assert_eq!(fonts::loaded(&ctx), one);
}

#[test]
fn a_letter_that_no_font_has_is_no_error() {
    let ctx = Context::default();
    theme::install(&ctx);
    fonts::ensure(&ctx, "\u{10FFFD}");
    run(&ctx, |ui| {
        ui.label("\u{10FFFD}");
    });
    assert_eq!(fonts::loaded(&ctx), Vec::<String>::new());
}

#[test]
fn every_weight_is_a_font_of_its_own() {
    let families = [
        metrics::body(),
        metrics::body_medium(),
        metrics::title(),
        metrics::mono(),
    ]
    .map(|font| font.family);
    for (i, family) in families.iter().enumerate() {
        assert!(!families[..i].contains(family), "{family:?}");
    }
}

// The icons

#[test]
fn every_file_of_an_icon_is_in_use() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".svg").map(str::to_owned)
        })
        .collect();
    let mut icons = icons::Icon::ALL.map(|icon| icon.file().to_owned());
    files.sort();
    icons.sort();
    assert_eq!(files, icons);
}

// The pictures

#[test]
fn the_look() {
    common::compare("look", egui::vec2(940.0, 150.0), look);
}

/// The letters come from the fonts of the Mac, which change with macOS, so nothing compares this
/// picture. To look at it: `cargo test -p notedown-gui --test theme -- --ignored the_letters`.
#[test]
#[ignore = "a picture to look at, by hand"]
fn the_letters() {
    for (theme, ending) in common::THEMES {
        let mut window = common::window(theme, vec2(420.0, 420.0), |ui| {
            let p = theme::palette(ui);
            ui.painter().rect_filled(ui.max_rect(), 0.0, p.background);
            for text in TEXTS {
                ui.label(egui::RichText::new(text).font(metrics::display()));
            }
        });
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("letters-{ending}.png"));
        window.render().unwrap().save(&file).unwrap();
        println!("{}", file.display());
    }
}

/// Prints how long the first letter of a script takes and how much memory its font costs. Run it
/// alone: `cargo test --release -p notedown-gui --test theme -- --ignored --nocapture what_the`.
#[test]
#[ignore = "a measurement, by hand"]
fn what_the_fonts_of_the_mac_cost() {
    let footprint = || {
        let out = std::process::Command::new("/usr/bin/footprint")
            .args(["-f", "bytes", &std::process::id().to_string()])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().find(|line| line.contains("Footprint:"));
        let words = line.unwrap_or_default().split_whitespace();
        let bytes: u64 = words
            .filter_map(|word| word.parse().ok())
            .max()
            .unwrap_or(0);
        bytes as f64 / 1e6
    };
    let ctx = strict();
    assert!(has_every_letter(&ctx, "All in sync"));
    println!("only IBM Plex: {:.1} MB", footprint());
    for text in ["日本語", "한국어", "简体", "مرحبا", "🙂", "👩‍💻 🎉 ❤️ 🇩🇪"]
    {
        let start = std::time::Instant::now();
        fonts::ensure(&ctx, text);
        let ensure = start.elapsed();
        assert!(has_every_letter(&ctx, text));
        println!(
            "{text}: found in {ensure:.1?}, shown after {:.1?}, {:.1} MB",
            start.elapsed(),
            footprint()
        );
    }
    println!("{:#?}", fonts::loaded(&ctx));
}

/// The name of the app and all icons.
fn look(ui: &mut egui::Ui) {
    let p = theme::palette(ui);
    egui::Frame::new()
        .fill(p.background)
        .inner_margin(metrics::SPACE_24)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.label(egui::RichText::new("Notedown").font(metrics::display()));
            ui.label("Written by hand. Read by machine.");
            ui.add_space(metrics::SPACE_16);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for icon in icons::Icon::ALL {
                    let size = egui::Vec2::splat(metrics::CONTROL);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::empty());
                    icons::paint(ui, icon, rect.center(), metrics::ICON, p.ink);
                }
            });
        });
}
