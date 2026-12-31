//! Makes the picture of a diagram from its source, on a worker.
//!
//! The source comes from the OCR, so nothing in it is trusted. It has limits for its length, for the time,
//! for the SVG and for the picture, and a panic on the way is one more diagram that cannot be drawn. The
//! picture has the colours and the fonts of the app and stands on its ground. Nothing in it is loaded: no
//! picture, no font and no address.

mod polish;

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, Context, Pos2, Rect, Vec2, vec2};
use merman::model::families::flowchart::FlowchartLabelSourceOwner as Owner;
use merman::model::families::sequence::LINETYPE_RECT_START;
use merman::model::semantic::SemanticDiagramModel;
use merman::svg::{
    LayoutAdaptation, LayoutOptions, LineTextMeasurer, LineTextMetrics, RenderResourcePolicy,
    TextStyle,
};
use merman::theme::{Appearance, ThemeCompiler, ThemeSelection};
use merman::{OperationControl, RenderOutput, RenderRequest, Renderer, SvgEnvironment, SvgRequest};
use notedown_app_model::diagram::{Diagram, Parts, spoken};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, Font, FontData, FontKey, FontResolver, ImageHrefResolver};

use crate::fonts::{self, Faces};
use crate::theme::Palette;
use crate::{metrics, worker};

/// How long a diagram can take.
pub const LONGEST: Duration = Duration::from_secs(3);
/// The most of the SVG, in bytes, and of the picture, in pixels.
const MOST_SVG: usize = 1 << 20;
pub const MOST_PIXELS: f32 = 4_000_000.0;

/// What a picture is for. Another one needs another picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub palette: &'static Palette,
    /// The room for it in points.
    pub width: f32,
    /// The pixels of a point, and the most pixels of a side that the graphics card takes.
    pub pixels: f32,
    pub limit: usize,
    /// Only in the large view.
    pub large: Option<Large>,
}

/// What a picture in the large view needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Large {
    /// The room for all of it.
    pub view: Vec2,
    /// How many times as large it is than with all of it in view.
    pub zoom: f32,
    /// The width that it was laid out for before, so that another zoom does not arrange it anew. `None`
    /// looks for the one that gives the largest words.
    pub laid: Option<f32>,
}

/// A picture on the ground of a window.
pub struct Drawn {
    pub image: ColorImage,
    /// In points. It can be wider than the room.
    pub size: Vec2,
    pub fit: Fit,
    /// The width that it was laid out for.
    pub laid: f32,
    /// What VoiceOver says of it.
    pub words: String,
}

/// Why there is no picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It cannot be drawn.
    Refused,
    /// It was stopped, or took too long. That can be the fault of a busy Mac.
    Late,
    /// It would be too large with this width.
    TooLarge,
}

/// How a diagram gets its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// With its words as large as they are in the app.
    pub whole: Vec2,
    /// The size of its smallest words then.
    words: f32,
}

impl Fit {
    /// The scale at which all of it is in view. Nothing gets bigger than it is.
    fn whole(self, width: f32) -> f32 {
        (width / self.whole.x).min(WHOLE)
    }

    /// The scale at which all of it is in view in the large view.
    pub fn in_view(self, view: Vec2) -> f32 {
        let scale = (view / self.whole).min_elem();
        scale.min(metrics::DIAGRAM_LARGEST)
    }

    /// Whether its words can be read then.
    fn is_whole(self, width: f32) -> bool {
        self.words * self.whole(width) >= metrics::DIAGRAM_TEXT_WHOLE
    }

    /// The scale in the text.
    pub fn scale(self, width: f32) -> f32 {
        if self.is_whole(width) {
            self.whole(width)
        } else {
            (metrics::DIAGRAM_TEXT_SCROLLS / self.words).min(WHOLE)
        }
    }

    #[cfg(test)]
    pub(crate) fn of_a_test(whole: Vec2) -> Self {
        let words = metrics::DIAGRAM_TEXT;
        Self { whole, words }
    }

    /// The zoom that a picture in the large view is made for. When it cannot have all the pixels that it
    /// needs there, it is a smaller one that is stretched, so another zoom needs no other picture.
    pub fn sharp_zoom(self, view: Vec2, zoom: f32, pixels: f32, limit: usize) -> f32 {
        let size = self.whole * self.in_view(view);
        sharpness(size, pixels * zoom, limit) / pixels
    }

    /// Its size in points when it has this room.
    pub fn size(self, width: f32) -> Vec2 {
        self.whole * self.scale(width)
    }
}

/// Ends the drawing of a diagram from another thread.
#[derive(Clone, Default)]
pub struct Stop(OperationControl);

impl Stop {
    pub fn now(&self) {
        self.0.cancel();
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.0.is_cancelled()
    }
}

/// Do it on a worker.
pub fn draw(ctx: &Context, source: &str, look: &Look, stop: &Stop) -> Result<Drawn, Why> {
    draw_within(ctx, source, look, stop, LONGEST)
}

fn draw_within(
    ctx: &Context,
    source: &str,
    look: &Look,
    stop: &Stop,
    longest: Duration,
) -> Result<Drawn, Why> {
    let work = |faces| Work {
        faces,
        control: stop.0.clone().with_deadline(longest),
        end: Instant::now() + longest,
    };
    let drawn = worker::attempt(|| {
        let work = work(Faces::of(ctx).ok_or(Why::Late)?);
        let why = |work: &Work| {
            if work.is_over() {
                Why::Late
            } else {
                Why::Refused
            }
        };
        let laid = accepted(source, &work.control)
            .and_then(|(diagram, words)| Some((best(&diagram, look, &work)?, words)));
        let (laid, words) = laid.ok_or_else(|| why(&work))?;
        if work.is_over() {
            return Err(Why::Late);
        }
        let (image, size) = picture(&laid, look)?;
        if work.is_over() {
            return Err(Why::Late);
        }
        Ok(Drawn {
            image,
            size,
            fit: laid.fit,
            laid: laid.width,
            words,
        })
    });
    drawn.unwrap_or(Err(Why::Refused))
}

/// What the renderer understands of a source. When it is the same for two sources, their pictures say the
/// same.
#[derive(PartialEq)]
struct Meaning {
    /// Names and labels, shapes and kinds.
    boxes: Vec<[String; 3]>,
    /// Names, titles, and the boxes in them.
    groups: Vec<(String, String, Vec<String>)>,
    arrows: Vec<[String; 4]>,
    parts: Parts,
}

impl Meaning {
    /// `None` when the renderer refuses the source.
    fn of(source: &str, control: &OperationControl) -> Option<Self> {
        let request = RenderRequest::semantic(source, control.clone());
        // What it says is a part of the source, so nobody reads it.
        let Ok(RenderOutput::Semantic(Some(read))) = Renderer::new().render(request) else {
            return None;
        };
        let text = |text: &Option<String>| text.clone().unwrap_or_default();
        match read.model() {
            SemanticDiagramModel::Flowchart(it) => {
                let drawn = |owner| it.label_sources.svg_text_source(owner);
                let boxes = it.nodes.iter().filter(|one| !one.is_subgraph_anchor());
                let boxes = boxes.map(|one| {
                    // The other one is without what looks like HTML, but that is drawn.
                    let label = drawn(Owner::Node(&one.id));
                    let label = label.or(one.label.as_deref()).unwrap_or(&one.id);
                    [one.id.clone(), label.to_owned(), text(&one.layout_shape)]
                });
                let groups = it.subgraphs.iter().enumerate().map(|(at, one)| {
                    let title = drawn(Owner::Subgraph(at, &one.id));
                    let title = title.unwrap_or(&one.title).to_owned();
                    (one.id.clone(), title, one.nodes.clone())
                });
                let arrows = it.edges.iter().map(|one| {
                    let (from, to) = (one.from.clone(), one.to.clone());
                    [from, to, text(&one.label), one.arrow.clone()]
                });
                Some(Self {
                    parts: Parts {
                        boxes: boxes.clone().count(),
                        groups: it.subgraphs.len(),
                        arrows: it.edges.len(),
                    },
                    boxes: boxes.collect(),
                    groups: groups.collect(),
                    arrows: arrows.collect(),
                })
            }
            SemanticDiagramModel::Sequence(it) => {
                let boxes = it.actor_order.iter().filter_map(|name| {
                    let one = it.actors.get(name)?;
                    let kind = one.actor_type.clone();
                    Some([name.clone(), without_marks(&one.description), kind])
                });
                let groups = it.boxes.iter();
                let groups =
                    groups.map(|one| (text(&one.name), String::new(), one.actor_keys.clone()));
                let arrows = it.messages.iter();
                let arrows = arrows.map(|one| {
                    // The words of this one are its colour.
                    let is_said = one.message_type != LINETYPE_RECT_START;
                    let said = if is_said { one.message_text() } else { "" };
                    let kind = one.message_type.to_string();
                    [text(&one.from), text(&one.to), said.to_owned(), kind]
                });
                let signals = it.messages.iter();
                let signals = signals.filter(|one| one.signal_semantics().is_some());
                Some(Self {
                    parts: Parts {
                        boxes: it.actor_order.len(),
                        groups: 0,
                        arrows: signals.count(),
                    },
                    boxes: boxes.collect(),
                    groups: groups.collect(),
                    arrows: arrows.collect(),
                })
            }
            _ => None,
        }
    }

    /// The words of the boxes and of the groups. A group stands before the first box in it.
    fn words(&self) -> String {
        let mut all: Vec<&str> = Vec::new();
        let mut groups: Vec<_> = self.groups.iter().filter(|one| !one.1.is_empty()).collect();
        for [name, label, _] in &self.boxes {
            let (mut inner, mut around) = (name, Vec::new());
            while let Some(at) = groups.iter().position(|one| one.2.contains(inner)) {
                let group = groups.remove(at);
                around.push(group.1.as_str());
                inner = &group.0;
            }
            all.extend(around.into_iter().rev());
            all.push(label);
        }
        all.extend(groups.iter().map(|one| one.1.as_str()));
        let all = all.into_iter().map(spoken);
        let all: Vec<_> = all.filter(|one| !one.is_empty()).collect();
        all.join(", ")
    }
}

/// The renderer has marks of its own in the place of `#59;` and `#lt;`, and does not always take them back.
fn without_marks(label: &str) -> String {
    let label = label.replace("\u{fb02}\u{b0}\u{b0}", "#");
    let label = label.replace("\u{fb02}\u{b0}", "#");
    label.replace("\u{b6}\u{df}", ";")
}

/// The source that is drawn, and its words for VoiceOver. A source that the renderer takes says what it
/// says: only its colours and links go, and not even they when something else goes with them. One that it
/// refuses is put right, and then all that was read in it has to be there.
fn accepted(source: &str, control: &OperationControl) -> Option<(Diagram, String)> {
    let written = Diagram::written(source)?;
    if let Some(meaning) = Meaning::of(written.source(), control) {
        let plain = Diagram::read(source)?;
        let is_same = plain.source() == written.source()
            || Meaning::of(plain.source(), control).as_ref() == Some(&meaning);
        return Some((if is_same { plain } else { written }, meaning.words()));
    }
    let right = Diagram::put_right(source)?;
    let meaning = Meaning::of(right.source(), control)?;
    (right.parts() == Some(meaning.parts)).then(|| (right, meaning.words()))
}

/// What each step of a drawing needs.
#[derive(Clone)]
struct Work {
    faces: Faces,
    control: OperationControl,
    end: Instant,
}

impl Work {
    fn is_over(&self) -> bool {
        self.control.is_cancelled() || Instant::now() > self.end
    }

    /// The face of the Mac that has a letter. To look for one takes time, so it ends with the work.
    fn face_with(&self, c: char) -> Option<usize> {
        if self.is_over() {
            return None;
        }
        self.faces.with(c)
    }
}

/// Lays the diagram out for the room that there is. When its words would get too small, it is tried once
/// more for a narrow one: many are drawn from top to bottom then.
fn best(diagram: &Diagram, look: &Look, work: &Work) -> Option<Laid> {
    let for_width = |width: f32| {
        let svg = svg(diagram, look.palette, width, work)?;
        Laid::of(tree(&svg, work)?, width)
    };
    if let Some(large) = look.large {
        return best_in(large, look.width, diagram.can_be_narrower(), for_width);
    }
    let first = for_width(look.width)?;
    let has_room = first.fit.is_whole(look.width) || look.width <= metrics::DIAGRAM_NARROW;
    if has_room || !diagram.can_be_narrower() {
        return Some(first);
    }
    let second = for_width(metrics::DIAGRAM_NARROW);
    // It has to be worth it: the first one has more air.
    let is_better = |second: &Laid| second.fit.whole.x < first.fit.whole.x * NARROWER;
    Some(second.filter(is_better).unwrap_or(first))
}

/// The layout with the largest words when all of it is in view. `room` is the one of the text.
fn best_in(
    large: Large,
    room: f32,
    has_others: bool,
    for_width: impl Fn(f32) -> Option<Laid>,
) -> Option<Laid> {
    if let Some(width) = large.laid {
        return for_width(width);
    }
    if !has_others {
        return for_width(room);
    }
    let start = Instant::now();
    let wide = large.view.x;
    let words = |laid: &Laid| laid.fit.words * laid.fit.in_view(large.view);
    let mut best: Option<Laid> = None;
    // The first one has all the room when it is as large as it can get.
    let widths = [
        wide / metrics::DIAGRAM_LARGEST,
        wide,
        room,
        metrics::DIAGRAM_NARROW,
    ];
    for width in widths {
        let is_enough = |best: &Laid| {
            best.fit.in_view(large.view) >= metrics::DIAGRAM_LARGEST || start.elapsed() > TRIES
        };
        if best.as_ref().is_some_and(is_enough) {
            break;
        }
        let Some(laid) = for_width(width) else {
            continue;
        };
        if best.as_ref().is_none_or(|best| words(&laid) > words(best)) {
            best = Some(laid);
        }
    }
    best
}

/// After this no other layout is tried, so that there is time left for the picture.
const TRIES: Duration = Duration::from_millis(700);

/// How much narrower the second layout has to be.
const NARROWER: f32 = 0.8;

const WHOLE: f32 = 1.0;

/// A diagram that is laid out.
struct Laid {
    tree: usvg::Tree,
    /// Where something is drawn. The renderer leaves an empty edge around it.
    place: Rect,
    fit: Fit,
    /// The width that it is for.
    width: f32,
}

/// An emoji is a picture that is read again each time, and that cannot be stopped.
const MOST_EMOJI: usize = 500;

impl Laid {
    /// `None` when there is nothing in it, or too much.
    fn of(tree: usvg::Tree, width: f32) -> Option<Self> {
        let all = Rect::from_min_size(Pos2::ZERO, vec2(tree.size().width(), tree.size().height()));
        let (mut place, mut words) = (Rect::NOTHING, f32::INFINITY);
        let mut emoji = 0;
        let mut groups = vec![tree.root()];
        while let Some(group) = groups.pop() {
            for node in group.children() {
                // Words can have a wide line in the colour of their ground around them.
                let one = match node {
                    usvg::Node::Group(group) => {
                        groups.push(group);
                        continue;
                    }
                    usvg::Node::Text(text) => {
                        let spans = text.chunks().iter().flat_map(usvg::TextChunk::spans);
                        let sizes = spans.map(|span| span.font_size().get());
                        let scale = text.abs_transform().get_scale().1;
                        words = words.min(sizes.fold(f32::INFINITY, f32::min) * scale);
                        emoji += images(text.flattened());
                        Some(text.abs_bounding_box())
                    }
                    _ => node.abs_stroke_bounding_box(),
                };
                let Some(one) = one else {
                    continue;
                };
                let (min, max) = ((one.left(), one.top()), (one.right(), one.bottom()));
                let one = Rect::from_min_max(min.into(), max.into());
                // Not the ground of all of it.
                if !one.contains_rect(all) {
                    place |= one;
                }
            }
        }
        // Whole points, so that its lines stay sharp.
        let place = Rect::from_min_max(place.min.floor(), place.max.ceil());
        let whole = place.size();
        let has_size = place.is_finite() && whole.min_elem() >= metrics::DIAGRAM_MIN;
        let fit = Fit { whole, words };
        (has_size && emoji <= MOST_EMOJI).then_some(Self {
            tree,
            place,
            fit,
            width,
        })
    }
}

/// The pictures in a text.
fn images(group: &usvg::Group) -> usize {
    let mut count = 0;
    let mut groups = vec![group];
    while let Some(group) = groups.pop() {
        for node in group.children() {
            match node {
                usvg::Node::Group(group) => groups.push(group),
                usvg::Node::Image(_) => count += 1,
                _ => {}
            }
        }
    }
    count
}

fn svg(diagram: &Diagram, palette: &Palette, width: f32, work: &Work) -> Option<String> {
    let environment = SvgEnvironment::deterministic()
        .with_resource_policy(RenderResourcePolicy::interactive())
        .with_line_text_measurer(Widths::new(work.clone()));
    let layout = LayoutOptions::headless_svg_defaults()
        .with_container_size(width.into(), width.into())
        .with_adaptation_if_supported(LayoutAdaptation::FitWidth)
        .with_fold_wide_ranks(true);
    let request = SvgRequest {
        environment,
        layout,
        ..SvgRequest::default()
    };
    let mut request = request.with_native_theme(theme(palette)?);
    // Without one it makes a name from the source.
    request.options.diagram_id = Some("d".to_owned());
    let request = RenderRequest::svg(diagram.source(), work.control.clone(), request);
    // What it says is a part of the source, so nobody reads it.
    let Ok(RenderOutput::Svg(Some(svg))) = Renderer::new().render(request) else {
        return None;
    };
    let svg = svg.into_parts().0;
    if svg.len() > MOST_SVG {
        return None;
    }
    let svg = polish::signs_beside_letters(&polish::words_in_the_middle(&svg));
    if diagram.can_be_narrower() {
        return Some(svg);
    }
    Some(polish::words_above_lines(&svg, palette.background))
}

fn hex(colour: Color32) -> String {
    let [r, g, b, _] = colour.to_array();
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// The look of `DESIGN.md` in the words of the renderer.
fn theme(p: &Palette) -> Option<ThemeSelection> {
    let [ground, ink, muted, tint, edge, field, side] = [
        p.background,
        p.ink,
        p.muted,
        p.tint,
        p.edge,
        p.field,
        p.side,
    ]
    .map(hex);
    // It wants to know which one it is, and has a look of its own for the rest.
    let (name, appearance) = if std::ptr::eq(p, &raw const crate::theme::DARK) {
        ("dark", Appearance::Dark)
    } else {
        ("light", Appearance::Light)
    };
    let (text, radius) = (metrics::DIAGRAM_TEXT, metrics::RADIUS);
    let (line, arrow) = (metrics::LINE, metrics::DIAGRAM_ARROW);
    let theme = format!(
        r#"{{
            "schema_version": 2,
            "extends": "studio",
            "typography": {{
                "sans": ["IBM Plex Sans", "sans-serif"],
                "mono": ["IBM Plex Mono", "monospace"],
                "base_size_px": {text},
                "title_weight": 600,
                "label_weight": 400
            }},
            "form": {{
                "density": "balanced",
                "radius": {radius},
                "container_radius": {radius},
                "stroke_width": {line},
                "connector_width": {arrow},
                "elevation": "flat"
            }},
            "appearances": {{ "{name}": {{
                "seed": {{
                    "canvas": "{ground}",
                    "surface": "{field}",
                    "ink": "{ink}",
                    "accent": "{ink}",
                    "callout": "{tint}"
                }},
                "roles": {{
                    "surface.emphasis": "{tint}",
                    "surface.container": "{side}",
                    "stroke.border": "{edge}",
                    "stroke.connector": "{muted}",
                    "stroke.guide": "{edge}",
                    "text.primary": "{ink}",
                    "text.muted": "{muted}",
                    "text.title": "{ink}",
                    "text.callout": "{ink}"
                }},
                "data": {{
                    "ink": ["{ink}", "{muted}", "{edge}", "{muted}"],
                    "fill": ["{tint}", "{field}", "{side}", "{tint}"],
                    "fill_ink": "{ink}"
                }}
            }} }}
        }}"#
    );
    let compiled = ThemeCompiler::new().compile_json(theme.as_bytes(), Some(appearance));
    compiled.ok().map(ThemeSelection::compiled)
}

/// How wide words are. The renderer makes the boxes for them.
struct Widths {
    work: Work,
    /// For a size of one point, by the face that is asked first.
    known: Mutex<HashMap<(usize, char), f32>>,
}

impl Widths {
    fn new(work: Work) -> Self {
        Self {
            work,
            known: Mutex::default(),
        }
    }

    fn of(&self, face: usize, c: char) -> f32 {
        if c.is_control() || fonts::is_unseen(c) {
            return 0.0;
        }
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        *known.entry((face, c)).or_insert_with(|| {
            let faces = &self.work.faces;
            let own = faces.width(face, c);
            let mac = || faces.width(self.work.face_with(c)?, c);
            own.or_else(mac).unwrap_or_default()
        })
    }
}

/// How far IBM Plex goes above and below its line.
const ABOVE: f64 = 0.84;
const BELOW: f64 = 0.2;

impl LineTextMeasurer for Widths {
    fn measure_line(&self, text: &str, style: &TextStyle) -> Option<LineTextMetrics> {
        let weight = style.font_weight.as_deref();
        let face = Faces::sans(weight.and_then(|weight| weight.parse().ok()).unwrap_or(400));
        let width: f32 = text.chars().map(|c| self.of(face, c)).sum();
        let size = style.font_size;
        Some(LineTextMetrics::new(
            f64::from(width) * size,
            size * ABOVE,
            size * BELOW,
        ))
    }
}

/// The SVG with its words as outlines.
fn tree(svg: &str, work: &Work) -> Option<usvg::Tree> {
    let options = usvg::Options {
        font_family: "IBM Plex Sans".to_owned(),
        ..usvg::Options::default()
    };
    let resolvers = usvg::Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
        font: work,
    };
    usvg::Tree::from_str(svg, &options, &resolvers).ok()
}

impl FontResolver for Work {
    fn select_font(&self, font: &Font) -> Option<FontKey> {
        let is_mono = |family: &usvg::FontFamily| match family {
            usvg::FontFamily::Monospace => true,
            usvg::FontFamily::Named(name) => name.contains("Mono"),
            _ => false,
        };
        let face = if font.families().first().is_some_and(is_mono) {
            Faces::mono()
        } else {
            Faces::sans(font.weight())
        };
        Some(FontKey(face as u64))
    }

    fn select_fallback(&self, c: char, _: &Font, used: &[FontKey]) -> Option<FontKey> {
        let face = FontKey(self.face_with(c)? as u64);
        (!used.contains(&face)).then_some(face)
    }

    fn load(&self, face: FontKey) -> Option<FontData> {
        let (data, index) = self.faces.file(usize::try_from(face.0).ok()?)?;
        Some(FontData { data, index })
    }
}

/// How many pixels a point can have in a picture of this size, and `pixels` at most.
fn sharpness(size: Vec2, pixels: f32, limit: usize) -> f32 {
    let sides = limit as f32 / size.max_elem();
    let area = (MOST_PIXELS / size.x / size.y).sqrt();
    pixels.min(sides).min(area)
}

/// The pixels, and the size in points.
fn picture(laid: &Laid, look: &Look) -> Result<(ColorImage, Vec2), Why> {
    let whole = laid.fit.whole;
    let size = look.large.map_or_else(
        || laid.fit.size(look.width),
        |large| whole * laid.fit.in_view(large.view) * large.zoom,
    );
    // A long one is less sharp, but not so much that it cannot be read.
    let pixels = sharpness(size, look.pixels, look.limit);
    if look.large.is_none() && pixels < WHOLE.min(look.pixels) {
        return Err(Why::TooLarge);
    }
    // All of the last line, but nothing beside the room.
    let width = (size.x * pixels).floor().max(WHOLE);
    let scale = width / whole.x;
    let [width, height] = [width, (whole.y * scale).ceil()].map(|side| side as u32);
    let mut picture = Pixmap::new(width, height).ok_or(Why::TooLarge)?;
    let [r, g, b, a] = look.palette.background.to_array();
    picture.fill(resvg::tiny_skia::Color::from_rgba8(r, g, b, a));
    let at = laid.place.min;
    let scale = Transform::from_scale(scale, scale).pre_translate(-at.x, -at.y);
    resvg::render(&laid.tree, scale, &mut picture.as_mut());
    // Each pixel is one of the screen, when it is as sharp as that.
    let size = vec2(width as f32, height as f32) / pixels;
    let sides = [width as usize, height as usize];
    let image = ColorImage::from_rgba_premultiplied(sides, picture.data());
    Ok((image, size))
}

#[cfg(test)]
mod tests;
