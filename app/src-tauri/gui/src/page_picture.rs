//! Makes the picture of a page from its file, on a worker.
//!
//! The file is read line by line and each line goes into the smaller picture at once, so the whole
//! page is never in memory. How large the page is stands at the start of the file: one that says that
//! it is huge is no picture, before anything is taken for it.

use std::io::Cursor;
use std::sync::Arc;

use egui::{Color32, ColorImage};
use notedown_app_model::page_images::{Picture, Size, fitted};
use png::{ColorType, Decoder, Transformations};

/// A page with more pixels is not drawn. The largest Supernote has 1920 x 2560.
pub const MOST_PIXELS: u32 = 40_000_000;
/// A page with a longer side is not drawn. One line of it would take more memory than a whole page, or
/// it would be so high that nothing else of the note is ever in view.
pub const LONGEST_SIDE: u32 = 16_384;

/// The picture at the size that is asked for, on white paper, with a [`ColorImage`] as its pixels.
/// `None` when the file is no page.
///
/// A pixel of it has the mean of all pixels of the page that lie under it, so that thin strokes stay.
pub fn make(png: &[u8], size: Size, limit: u32) -> Option<Picture> {
    let mut decoder = Decoder::new(Cursor::new(png));
    let head = decoder.read_header_info().ok()?;
    let original = [head.width, head.height];
    let is_huge = original[0].max(original[1]) > LONGEST_SIDE
        || original[0].checked_mul(original[1])? > MOST_PIXELS;
    if is_huge || head.interlaced {
        return None;
    }
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut lines = decoder.read_info().ok()?;
    // The first picture of a file that moves can be smaller than the file says.
    if lines.info().animation_control.is_some() {
        return None;
    }
    let colour = lines.output_color_type().0;
    let size = fitted(original, size, limit);
    let columns: Vec<_> = parts(original[0], size[0]).collect();
    let mut rows = Rows::new(size);
    let mut line = vec![0.0; size[0] as usize * 3];
    for part in parts(original[1], size[1]) {
        let read = lines.next_row().ok()??;
        line.fill(0.0);
        shrink(read.data(), colour, &columns, &mut line);
        rows.add(part, &line);
    }
    Some(Picture {
        original,
        size,
        pixels: Arc::new(rows.end()),
    })
}

/// Where a pixel of the page goes: to one pixel of the picture, or to two next to each other.
#[derive(Clone, Copy)]
struct Part {
    at: usize,
    here: f32,
    next: f32,
}

fn parts(from: u32, to: u32) -> impl Iterator<Item = Part> {
    let share = f64::from(to) / f64::from(from);
    (0..from).map(move |pixel| {
        let start = f64::from(pixel) * share;
        let at = (start as u32).min(to - 1);
        let next = start + share - f64::from(at + 1);
        // The last pixel has no next one. What is left there is only the error of the sum.
        let next = if at + 1 < to { next.max(0.0) } else { 0.0 };
        Part {
            at: at as usize,
            here: (share - next) as f32,
            next: next as f32,
        }
    })
}

/// Adds the pixels of a line of the page to the narrower line.
fn shrink(data: &[u8], colour: ColorType, columns: &[Part], line: &mut [f32]) {
    match colour {
        ColorType::Grayscale | ColorType::Indexed => {
            add(data.as_chunks().0, columns, line, |[grey]| [grey; 3]);
        }
        ColorType::GrayscaleAlpha => {
            add(data.as_chunks().0, columns, line, |[grey, alpha]| {
                [on_white(grey, alpha); 3]
            });
        }
        ColorType::Rgb => add(data.as_chunks().0, columns, line, |rgb| rgb),
        ColorType::Rgba => {
            add(data.as_chunks().0, columns, line, |[r, g, b, alpha]| {
                [r, g, b].map(|part| on_white(part, alpha))
            });
        }
    }
}

fn add<const N: usize>(
    pixels: &[[u8; N]],
    columns: &[Part],
    line: &mut [f32],
    rgb: impl Fn([u8; N]) -> [u8; 3],
) {
    let line = line.as_chunks_mut::<3>().0;
    for (pixel, part) in pixels.iter().zip(columns) {
        let rgb = rgb(*pixel).map(f32::from);
        for (sum, colour) in line[part.at].iter_mut().zip(rgb) {
            *sum += colour * part.here;
        }
        if part.next > 0.0 {
            for (sum, colour) in line[part.at + 1].iter_mut().zip(rgb) {
                *sum += colour * part.next;
            }
        }
    }
}

fn on_white(colour: u8, alpha: u8) -> u8 {
    let [colour, alpha] = [colour, alpha].map(u32::from);
    ((colour * alpha + 255 * (255 - alpha) + 127) / 255) as u8
}

/// The lines of the picture. Two of them are not done: a line of the page can lie on both.
struct Rows {
    size: [usize; 2],
    pixels: Vec<Color32>,
    at: usize,
    now: Vec<f32>,
    next: Vec<f32>,
}

impl Rows {
    fn new(size: [u32; 2]) -> Self {
        let size @ [width, height] = size.map(|side| side as usize);
        Self {
            size,
            pixels: Vec::with_capacity(width * height),
            at: 0,
            now: vec![0.0; width * 3],
            next: vec![0.0; width * 3],
        }
    }

    fn add(&mut self, part: Part, line: &[f32]) {
        if part.at > self.at {
            self.at = part.at;
            self.write();
        }
        let rows = [(&mut self.now, part.here), (&mut self.next, part.next)];
        for (row, share) in rows.into_iter().filter(|(_, share)| *share > 0.0) {
            for (sum, colour) in row.iter_mut().zip(line) {
                *sum += colour * share;
            }
        }
    }

    /// The line is done.
    fn write(&mut self) {
        for rgb in self.now.as_chunks::<3>().0 {
            // A cast stays between 0 and 255.
            let [r, g, b] = rgb.map(|sum| sum.round() as u8);
            self.pixels.push(Color32::from_rgb(r, g, b));
        }
        std::mem::swap(&mut self.now, &mut self.next);
        self.next.fill(0.0);
    }

    fn end(mut self) -> ColorImage {
        self.write();
        ColorImage::new(self.size, self.pixels)
    }
}
