//! What the tests of the windows share: a harness with the look of the app, and a renderer that
//! needs no graphics card.
//!
//! The runners of GitHub draw with another graphics card than a real Mac, so pictures made with one
//! differ a little from place to place. This renderer fills the triangles of egui on the CPU, the
//! way the shader of the app does it: colour times texture, blended in gamma space.

#![allow(
    dead_code,
    reason = "each test file is its own program and uses a part of this"
)]

use std::collections::HashMap;

use egui::epaint::{ClippedPrimitive, ImageData, Primitive, Vertex};
use egui::{
    Color32, Key, Modifiers, TextureFilter, TextureId, TextureOptions, TexturesDelta, Theme, Ui,
    UiBuilder, Vec2, accesskit,
};
use egui_kittest::kittest::{NodeT, Queryable, by};
use egui_kittest::{Harness, SnapshotResults, TestRenderer};
use image::{Rgba, RgbaImage};

/// The two themes with the ending of the file names of their pictures.
pub const THEMES: [(Theme, &str); 2] = [(Theme::Light, "light"), (Theme::Dark, "dark")];

/// A window of `size` points at 2x with the look of the app. `draw` gets all of it, without the
/// room that egui_kittest leaves at the edges.
pub fn window<'a>(theme: Theme, size: Vec2, draw: impl FnMut(&mut Ui) + 'a) -> Harness<'a> {
    // As long as a motion takes, so that a test sees its end.
    window_with_frames_of(0.25, theme, size, draw)
}

/// The same, with `seconds` between two frames.
pub fn window_with_frames_of<'a>(
    seconds: f32,
    theme: Theme,
    size: Vec2,
    mut draw: impl FnMut(&mut Ui) + 'a,
) -> Harness<'a> {
    let mut ready = false;
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .with_step_dt(seconds)
        // An open note gets its pages one after the other, each in a frame of its own.
        .with_max_steps(40)
        .with_os(egui::os::OperatingSystem::Mac)
        .renderer(CpuRenderer::default())
        .build_ui(move |ui| {
            if !std::mem::replace(&mut ready, true) {
                notedown_gui::theme::install(ui.ctx());
                ui.ctx().set_theme(theme);
                // The new look starts with the next frame.
                ui.ctx().request_repaint();
                return;
            }
            let all = ui.ctx().content_rect();
            let mut ui = ui.new_child(UiBuilder::new().max_rect(all));
            ui.set_clip_rect(all);
            draw(&mut ui);
        });
    harness.run();
    harness
}

/// Presses a key and draws until nothing moves.
pub fn press(window: &mut Harness<'_>, key: Key) {
    window.key_press(key);
    window.run();
}

/// Presses a key together with Cmd.
pub fn cmd(window: &mut Harness<'_>, key: Key) {
    window.key_press_modifiers(Modifiers::COMMAND, key);
    window.run();
}

/// The name of what has the focus.
pub fn focused(window: &Harness<'_>) -> Option<String> {
    window
        .query_all(by())
        .find(|node| node.is_focused() && node.accesskit_node().role() != accesskit::Role::Window)
        .and_then(|node| node.accesskit_node().label())
}

/// Compares the window in light and dark with `tests/pictures/<name>-light.png` and `-dark.png`.
/// `UPDATE_SNAPSHOTS=1` writes them.
pub fn compare(name: &str, size: Vec2, mut draw: impl FnMut(&mut Ui)) {
    let mut results = SnapshotResults::new();
    for (theme, ending) in THEMES {
        let mut window = window(theme, size, &mut draw);
        window.snapshot(format!("{name}-{ending}"));
        results.extend_harness(&mut window);
    }
}

/// Draws a window for each state of a control and puts them into one picture. `cells` has the place
/// of the left top corner of each window, in points.
pub fn montage(size: Vec2, cells: &mut [(egui::Pos2, Harness<'_>)]) -> RgbaImage {
    let mut whole = RgbaImage::new((size.x * 2.0) as u32, (size.y * 2.0) as u32);
    for (at, window) in cells {
        let part = window.render().expect("the window draws");
        let place = (*at * 2.0).round();
        image::imageops::replace(&mut whole, &part, place.x as i64, place.y as i64);
    }
    whole
}

fn luminance(colour: Color32) -> f32 {
    let [r, g, b, _] = colour.to_array().map(|c| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The contrast of two colours as in the WCAG.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

struct Texture {
    size: [usize; 2],
    pixels: Vec<Color32>,
    options: TextureOptions,
}

impl Texture {
    fn pixel(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, self.size[0] as i64 - 1) as usize;
        let y = y.clamp(0, self.size[1] as i64 - 1) as usize;
        self.pixels[y * self.size[0] + x]
            .to_array()
            .map(|c| f32::from(c) / 255.0)
    }

    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let (x, y) = (u * self.size[0] as f32, v * self.size[1] as f32);
        if self.options.magnification == TextureFilter::Nearest {
            return self.pixel(x.floor() as i64, y.floor() as i64);
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (right_share, bottom_share) = (x - left, y - top);
        let (left, top) = (left as i64, top as i64);
        let mut sum = [0.0; 4];
        for (dx, dy, share) in [
            (0, 0, (1.0 - right_share) * (1.0 - bottom_share)),
            (1, 0, right_share * (1.0 - bottom_share)),
            (0, 1, (1.0 - right_share) * bottom_share),
            (1, 1, right_share * bottom_share),
        ] {
            let pixel = self.pixel(left + dx, top + dy);
            for (sum, pixel) in sum.iter_mut().zip(pixel) {
                *sum += pixel * share;
            }
        }
        sum
    }
}

/// Draws what egui paints into a picture, on the CPU.
#[derive(Default)]
pub struct CpuRenderer {
    textures: HashMap<TextureId, Texture>,
}

impl TestRenderer for CpuRenderer {
    fn handle_delta(&mut self, delta: &mut TexturesDelta) {
        for (id, images) in delta.set.drain() {
            for image in images {
                let ImageData::Color(new) = &image.image;
                let Some([left, top]) = image.pos else {
                    let texture = Texture {
                        size: new.resolution(),
                        pixels: new.pixels().to_vec(),
                        options: image.options,
                    };
                    self.textures.insert(id, texture);
                    continue;
                };
                let old = self
                    .textures
                    .get_mut(&id)
                    .expect("a part of a known texture");
                for (y, row) in new.pixels().chunks(new.resolution()[0]).enumerate() {
                    let start = (top + y) * old.size[0] + left;
                    old.pixels[start..start + row.len()].copy_from_slice(row);
                }
            }
        }
        for id in delta.free.drain() {
            self.textures.remove(&id);
        }
    }

    fn render(
        &mut self,
        ctx: &egui::Context,
        output: &egui::FullOutput,
    ) -> Result<RgbaImage, String> {
        let scale = output.pixels_per_point;
        let size = ctx.content_rect().size() * scale;
        let (width, height) = (size.x.round() as usize, size.y.round() as usize);
        let mut target = vec![[0.0_f32, 0.0, 0.0, 1.0]; width * height];

        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in ctx.tessellate(output.shapes.clone(), scale)
        {
            let Primitive::Mesh(mesh) = primitive else {
                return Err("paint callbacks cannot be drawn here".to_owned());
            };
            let texture = self
                .textures
                .get(&mesh.texture_id)
                .ok_or_else(|| format!("no texture {:?}", mesh.texture_id))?;
            let limit = |at: f32, max: usize| (at * scale).round().clamp(0.0, max as f32) as i64;
            let clip = [
                limit(clip_rect.min.x, width),
                limit(clip_rect.min.y, height),
                limit(clip_rect.max.x, width),
                limit(clip_rect.max.y, height),
            ];
            for corners in mesh.indices.as_chunks::<3>().0 {
                let corners = corners.map(|i| mesh.vertices[i as usize]);
                fill(&mut target, width, clip, scale, corners, texture);
            }
        }

        Ok(RgbaImage::from_fn(width as u32, height as u32, |x, y| {
            let pixel = target[y as usize * width + x as usize];
            Rgba(pixel.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8))
        }))
    }
}

/// Parts of a pixel the corners are rounded to, so that two triangles with a common side never
/// both fill a pixel on it and never both leave it out.
const PARTS: f32 = 256.0;

fn fill(
    target: &mut [[f32; 4]],
    width: usize,
    clip: [i64; 4],
    scale: f32,
    mut corners: [Vertex; 3],
    texture: &Texture,
) {
    let place = |v: &Vertex| [v.pos.x, v.pos.y].map(|at| (at * scale * PARTS).round() as i64);
    // Twice the area of the triangle, positive when the corners go round clockwise.
    let area = |a: [i64; 2], b: [i64; 2], c: [i64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let mut at = [0, 1, 2].map(|i| place(&corners[i]));
    let mut whole = area(at[0], at[1], at[2]);
    if whole == 0 {
        return;
    }
    if whole < 0 {
        corners.swap(1, 2);
        at.swap(1, 2);
        whole = -whole;
    }
    // A pixel right on a side belongs to the triangle when it is a left or a top side.
    let not_owned = |a: [i64; 2], b: [i64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        i64::from(!(dy < 0 || (dy == 0 && dx > 0)))
    };
    const SIDES: [(usize, usize); 3] = [(1, 2), (2, 0), (0, 1)];
    let parts = PARTS as i64;
    let range = |axis: usize| {
        let all = at.map(|p| p[axis]);
        let low = all.into_iter().min().unwrap_or(0).div_euclid(parts);
        let high = all.into_iter().max().unwrap_or(0).div_euclid(parts) + 1;
        low.max(clip[axis])..high.min(clip[axis + 2])
    };
    let colours = corners.map(|v| v.color.to_array().map(|c| f32::from(c) / 255.0));

    for y in range(1) {
        for x in range(0) {
            let p = [x * parts + parts / 2, y * parts + parts / 2];
            let areas = SIDES.map(|(a, b)| area(at[a], at[b], p));
            let outside = SIDES
                .iter()
                .zip(areas)
                .any(|(&(a, b), side)| side < not_owned(at[a], at[b]));
            if outside {
                continue;
            }
            let share = areas.map(|side| side as f32 / whole as f32);
            let mix = |values: [f32; 3]| {
                values[0] * share[0] + values[1] * share[1] + values[2] * share[2]
            };
            let texel = texture.sample(
                mix(corners.map(|corner| corner.uv.x)),
                mix(corners.map(|corner| corner.uv.y)),
            );
            let mut source = [0.0; 4];
            for (channel, source) in source.iter_mut().enumerate() {
                *source = mix(colours.map(|colour| colour[channel])) * texel[channel];
            }
            let pixel = &mut target[y as usize * width + x as usize];
            for (pixel, new) in pixel.iter_mut().zip(source) {
                *pixel = new + *pixel * (1.0 - source[3]);
            }
        }
    }
}
