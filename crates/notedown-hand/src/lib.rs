//! The own hand: pairs the pen strokes of a page with the text that was read
//! from it, so that a handwriting can be learned from the two.

mod ink;
mod text;

pub use ink::{Pair, Stroke, ink_lines, pair};
pub use text::text_lines;
