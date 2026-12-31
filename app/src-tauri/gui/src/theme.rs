//! The colours of the app in light and dark, and the style egui draws with.
//!
//! The two tables are the ones of `DESIGN.md`; `tests/theme.rs` compares them and measures the
//! contrast. No other module names a colour.

use egui::{
    Color32, Context, CornerRadius, Margin, Shadow, Stroke, Style, TextStyle, Theme,
    ThemePreference, Ui, Vec2,
    style::{ScrollAnimation, WidgetVisuals},
    vec2,
};

use crate::{fonts, metrics};

/// The colours of one theme.
#[derive(Debug, PartialEq)]
pub struct Palette {
    /// The ground of a window.
    pub background: Color32,
    /// The ground of a sidebar.
    pub side: Color32,
    /// The paper of a page.
    pub sheet: Color32,
    /// Text, icons, and what is selected.
    pub ink: Color32,
    /// Second text: dates, folders, explanations. Not on `tint`, see [`Self::second_on_tint`].
    pub muted: Color32,
    /// The line between two parts.
    pub rule: Color32,
    /// The row under the pointer, and the place in the sidebar.
    pub tint: Color32,
    /// The edge of a control on `background` and `field`, see [`Self::edge_on`].
    pub edge: Color32,
    /// The ground of a field and of a plain button.
    pub field: Color32,
    /// Everything is fine.
    pub ok: Color32,
    /// Something waits.
    pub wait: Color32,
    /// Something is wrong.
    pub bad: Color32,
}

pub static LIGHT: Palette = Palette {
    background: rgb(0xF6F4ED),
    side: rgb(0xE9E6DC),
    sheet: rgb(0xFFFEFA),
    ink: rgb(0x1D1C1A),
    muted: rgb(0x625D53),
    rule: rgb(0xDDD9CC),
    tint: rgb(0xD7D3C5),
    edge: rgb(0x8C877A),
    field: rgb(0xFFFEFA),
    ok: rgb(0x2F7D4F),
    wait: rgb(0x9A6412),
    bad: rgb(0xB3261E),
};

pub static DARK: Palette = Palette {
    background: rgb(0x1D1C1A),
    side: rgb(0x151412),
    sheet: rgb(0xE9E6DC),
    ink: rgb(0xE9E6DC),
    muted: rgb(0xA39E92),
    rule: rgb(0x34322E),
    tint: rgb(0x35332E),
    edge: rgb(0x7D786C),
    field: rgb(0x272622),
    ok: rgb(0x5CB27E),
    wait: rgb(0xD9A441),
    bad: rgb(0xE5675F),
};

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The share of the text colour in second text on a filled row.
const SECOND: f32 = 0.82;

/// How far a filled control goes towards the colour of its text, under the pointer and pressed. The mark
/// of a drop is as strong as the first.
const HOVER: f32 = 0.14;
const PRESSED: f32 = 0.24;
/// The same for a chosen row, which is filled already.
const HOVER_CHOSEN: f32 = 0.06;
/// How much ink lies over a picture in the text that is marked.
const MARKED: f32 = 0.2;

impl Palette {
    /// The names of `DESIGN.md` with their colours.
    pub fn colours(&self) -> [(&'static str, Color32); 12] {
        [
            ("background", self.background),
            ("side", self.side),
            ("sheet", self.sheet),
            ("ink", self.ink),
            ("muted", self.muted),
            ("rule", self.rule),
            ("tint", self.tint),
            ("edge", self.edge),
            ("field", self.field),
            ("ok", self.ok),
            ("wait", self.wait),
            ("bad", self.bad),
        ]
    }

    /// Second text on a selected row, which is filled with ink. Its first text is `background`.
    pub fn second_on_ink(&self) -> Color32 {
        self.ink.lerp_to_gamma(self.background, SECOND)
    }

    /// Second text on a row filled with `tint`, where `muted` has too little contrast.
    pub fn second_on_tint(&self) -> Color32 {
        self.tint.lerp_to_gamma(self.ink, SECOND)
    }

    /// The pen on `sheet`. The paper is light in both themes, so its ink is dark in both.
    pub fn pen(&self) -> Color32 {
        LIGHT.ink
    }

    /// Quiet words on `sheet`.
    pub fn muted_on_sheet(&self) -> Color32 {
        LIGHT.muted
    }

    /// What lies over a folder that takes what is dragged onto it.
    pub fn drop_mark(&self) -> Color32 {
        self.ink.gamma_multiply(HOVER)
    }

    /// The edge of a control that stands on `ground`. On `side` and `tint` it is `muted`, because
    /// `edge` is too weak there.
    pub fn edge_on(&self, ground: Color32) -> Color32 {
        if ground == self.side || ground == self.tint {
            self.muted
        } else {
            self.edge
        }
    }

    /// The ground of the main button under the pointer.
    pub fn ink_hover(&self) -> Color32 {
        self.ink.lerp_to_gamma(self.background, HOVER)
    }

    /// The ground of the main button while it is pressed.
    pub fn ink_pressed(&self) -> Color32 {
        self.ink.lerp_to_gamma(self.background, PRESSED)
    }

    /// The ground of a chosen row under the pointer.
    pub fn tint_hover(&self) -> Color32 {
        self.tint.lerp_to_gamma(self.ink, HOVER_CHOSEN)
    }

    /// What lies over a marked picture. Behind it nobody would see the mark.
    pub fn over_marked(&self) -> Color32 {
        self.ink.gamma_multiply(MARKED)
    }

    /// The ground of any other control while it is pressed. Under the pointer it is `tint`.
    pub fn tint_pressed(&self) -> Color32 {
        self.tint.lerp_to_gamma(self.ink, HOVER)
    }

    fn of(theme: Theme) -> &'static Self {
        match theme {
            Theme::Light => &LIGHT,
            Theme::Dark => &DARK,
        }
    }
}

/// The colours `ui` is drawn with.
pub fn palette(ui: &Ui) -> &'static Palette {
    Palette::of(Theme::from_dark_mode(ui.visuals().dark_mode))
}

/// The colours of one theme.
pub fn palette_for(theme: Theme) -> &'static Palette {
    Palette::of(theme)
}

/// The scroll bar of `ui` lies on `sheet`, which is light in both themes, so the bar has the colour of its pen.
pub(crate) fn bar_on_sheet(ui: &mut Ui) {
    let pen = palette(ui).pen();
    let widgets = &mut ui.visuals_mut().widgets;
    for state in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        state.fg_stroke.color = pen;
    }
}

/// Nothing gets weaker at the edge of what scrolls in `ui`. The fade of egui lies over the row there,
/// also over the one that is picked or has the focus.
pub(crate) fn fade_nothing(ui: &mut Ui) {
    ui.spacing_mut().scroll.fade.strength = 0.0;
}

/// Says that `ui` stands on another ground than `background`, a sidebar for example. The controls
/// in it then take the edge that can be seen there.
pub fn set_ground(ui: &mut Ui, ground: Color32) {
    ui.visuals_mut().panel_fill = ground;
}

/// The edge of a control in `ui`, see [`Palette::edge_on`].
pub fn edge(ui: &Ui) -> Color32 {
    palette(ui).edge_on(ui.visuals().panel_fill)
}

/// What lies over a window while a question is open.
pub(crate) fn veil() -> Color32 {
    Color32::from_black_alpha(100)
}

/// Gives the context the fonts, the colours and the sizes of the app. Light and dark follow the
/// system.
pub fn install(ctx: &Context) {
    fonts::install(ctx);
    crate::widgets::install(ctx);
    for theme in [Theme::Light, Theme::Dark] {
        ctx.set_style_of(theme, style(theme));
    }
    ctx.set_theme(ThemePreference::System);
    // Cmd with +, - and 0 zooms the pages of a note, not the window.
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
}

/// With `less`, controls change and lists scroll without any motion.
pub fn set_less_motion(ctx: &Context, less: bool) {
    for theme in [Theme::Light, Theme::Dark] {
        let usual = style(theme);
        ctx.style_mut_of(theme, |style| {
            (style.animation_time, style.scroll_animation) = if less {
                (0.0, ScrollAnimation::none())
            } else {
                (usual.animation_time, usual.scroll_animation)
            };
        });
    }
}

fn style(theme: Theme) -> Style {
    let p = Palette::of(theme);
    let mut style = theme.default_style();
    style.text_styles = [
        (TextStyle::Body, metrics::body()),
        (TextStyle::Button, metrics::button()),
        (TextStyle::Small, metrics::small()),
        (TextStyle::Heading, metrics::title()),
        (TextStyle::Monospace, metrics::mono()),
    ]
    .into();
    style.animation_time = metrics::MOTION;

    let spacing = &mut style.spacing;
    spacing.item_spacing = Vec2::splat(metrics::SPACE_8);
    spacing.button_padding = vec2(metrics::SPACE_12, metrics::SPACE_4);
    spacing.interact_size = Vec2::splat(metrics::CONTROL);
    spacing.indent = metrics::INDENT;
    spacing.window_margin = Margin::same(metrics::SPACE_16 as i8);
    spacing.menu_margin = Margin::same(metrics::SPACE_6 as i8);

    let line = |colour| Stroke::new(metrics::LINE, colour);
    let radius = CornerRadius::same(metrics::RADIUS);
    let visuals = &mut style.visuals;
    visuals.panel_fill = p.background;
    visuals.window_fill = p.background;
    visuals.extreme_bg_color = p.field;
    visuals.text_edit_bg_color = Some(p.field);
    visuals.faint_bg_color = p.side;
    visuals.code.bg_color = p.side;
    visuals.weak_text_color = Some(p.muted);
    visuals.hyperlink_color = p.ink;
    visuals.warn_fg_color = p.wait;
    visuals.error_fg_color = p.bad;
    // A step more than `tint`, which can hardly be seen on a dark field.
    visuals.selection.bg_fill = p.tint_pressed();
    visuals.selection.stroke = line(p.ink);
    visuals.window_stroke = line(p.rule);
    visuals.window_corner_radius = CornerRadius::same(metrics::RADIUS_WINDOW);
    visuals.menu_corner_radius = radius;
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow {
        offset: metrics::SHADOW_OFFSET,
        blur: metrics::SHADOW_BLUR,
        ..visuals.popup_shadow
    };
    visuals.text_cursor.stroke = Stroke::new(metrics::TEXT_CURSOR, p.ink);
    // A blinking cursor draws the window twice a second for as long as a field has the focus.
    visuals.text_cursor.blink = false;

    // Our controls have a look of their own for off, with text that can still be read.
    visuals.disabled_alpha = 1.0;

    let widget = |ground: Color32, edge: Color32| WidgetVisuals {
        bg_fill: ground,
        weak_bg_fill: ground,
        bg_stroke: line(edge),
        corner_radius: radius,
        fg_stroke: line(p.ink),
        expansion: 0.0,
    };
    let widgets = &mut visuals.widgets;
    widgets.noninteractive = widget(p.background, p.rule);
    widgets.inactive = widget(p.field, p.edge);
    widgets.hovered = widget(p.tint, p.ink);
    widgets.active = widget(p.tint, p.ink);
    widgets.open = widget(p.tint, p.ink);
    style
}
