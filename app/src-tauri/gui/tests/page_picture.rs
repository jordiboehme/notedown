//! The picture of a page from its file: its size, its colours, and files that are none.

use egui::ColorImage;
use notedown_app_model::page_images::{Picture, Size};
use notedown_gui::page_picture::{LONGEST_SIDE, MOST_PIXELS, make};
use png::{BitDepth, ColorType, Encoder};

const LIMIT: u32 = 16_384;

/// A file with `data` as its lines.
fn file(size: [u32; 2], colour: ColorType, depth: BitDepth, data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, size[0], size[1]);
    encoder.set_color(colour);
    encoder.set_depth(depth);
    if colour == ColorType::Indexed {
        encoder.set_palette(vec![255, 255, 255, 10, 20, 30]);
        encoder.set_trns(vec![255, 255]);
    }
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(data).unwrap();
    writer.finish().unwrap();
    bytes
}

fn grey(size: [u32; 2], data: &[u8]) -> Vec<u8> {
    file(size, ColorType::Grayscale, BitDepth::Eight, data)
}

fn wide(png: &[u8], width: u32) -> Picture {
    make(png, Size::Wide(width), LIMIT).expect("a picture")
}

/// The colour of each pixel. All of them are opaque.
fn colours(picture: &Picture) -> Vec<[u8; 3]> {
    let image: &ColorImage = picture.pixels.downcast_ref().expect("for the window");
    assert_eq!(image.resolution(), picture.size.map(|side| side as usize));
    let pixels = image.pixels().iter().map(|pixel| pixel.to_array());
    pixels
        .map(|[r, g, b, a]| {
            assert_eq!(a, 255);
            [r, g, b]
        })
        .collect()
}

#[test]
fn a_page_at_its_own_size_is_as_it_is() {
    let data: Vec<u8> = (0..12).map(|at| at * 20).collect();
    let picture = wide(&grey([4, 3], &data), 4);
    assert_eq!((picture.original, picture.size), ([4, 3], [4, 3]));
    let wanted: Vec<_> = data.iter().map(|grey| [*grey; 3]).collect();
    assert_eq!(colours(&picture), wanted);
    // It never gets larger.
    assert_eq!(wide(&grey([4, 3], &data), 400).size, [4, 3]);
}

#[test]
fn a_smaller_picture_has_the_mean_of_the_pixels() {
    let data = [0, 100, 200, 200, 100, 200, 0, 0];
    let picture = wide(&grey([4, 2], &data), 2);
    assert_eq!(picture.size, [2, 1]);
    assert_eq!(colours(&picture), [[100; 3], [100; 3]]);
    // A pixel on the edge of two counts for both: two of three.
    let picture = wide(&grey([3, 3], &[0, 90, 255, 0, 90, 255, 0, 90, 255]), 2);
    assert_eq!(picture.size, [2, 2]);
    assert_eq!(colours(&picture)[..2], [[30; 3], [200; 3]]);
    // White stays white at every size.
    let white = grey([140, 187], &vec![255; 140 * 187]);
    for width in 1..=140 {
        let picture = wide(&white, width);
        assert!(
            colours(&picture).iter().all(|pixel| *pixel == [255; 3]),
            "{width}"
        );
    }
}

#[test]
fn every_kind_of_file_has_its_colours() {
    use BitDepth::{Eight, One, Sixteen};
    type Case = (ColorType, BitDepth, &'static [u8], [[u8; 3]; 2]);
    let cases: [Case; 6] = [
        (
            ColorType::Rgb,
            Eight,
            &[1, 2, 3, 4, 5, 6],
            [[1, 2, 3], [4, 5, 6]],
        ),
        // What can be seen through lies on white paper.
        (
            ColorType::Rgba,
            Eight,
            &[0, 0, 0, 0, 0, 0, 0, 255],
            [[255; 3], [0; 3]],
        ),
        (
            ColorType::GrayscaleAlpha,
            Eight,
            &[0, 51, 9, 255],
            [[204; 3], [9; 3]],
        ),
        (
            ColorType::Grayscale,
            Sixteen,
            &[7, 200, 9, 1],
            [[7; 3], [9; 3]],
        ),
        (
            ColorType::Grayscale,
            One,
            &[0b0100_0000],
            [[0; 3], [255; 3]],
        ),
        (
            ColorType::Indexed,
            One,
            &[0b0100_0000],
            [[255; 3], [10, 20, 30]],
        ),
    ];
    for (colour, depth, data, wanted) in cases {
        let picture = wide(&file([2, 1], colour, depth, data), 2);
        assert_eq!(colours(&picture), wanted, "{colour:?} {depth:?}");
    }
}

#[test]
fn it_fits_into_what_is_asked_for() {
    let page = grey([140, 187], &vec![255; 140 * 187]);
    let size = |size, limit| make(&page, size, limit).unwrap().size;
    assert_eq!(size(Size::Within([70, 1000]), LIMIT), [70, 94]);
    assert_eq!(size(Size::Wide(140), 100), [75, 100]);
}

/// The start of a file that says how large it is.
fn says(size: [u32; 2]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, size[0], size[1]);
    encoder.set_color(ColorType::Rgba);
    encoder.set_depth(BitDepth::Eight);
    // The end is missing.
    let _ = encoder.write_header().map(|mut writer| {
        let _ = writer.write_chunk(png::chunk::IDAT, &[0x78, 0x9c, 1]);
    });
    bytes
}

#[test]
fn what_is_no_picture_is_an_error() {
    let whole = grey([140, 187], &vec![255; 140 * 187]);
    let mut turned = whole.clone();
    turned[60] ^= 0xff;
    let cases: [(&str, Vec<u8>); 6] = [
        ("empty", Vec::new()),
        ("text", b"<html>not a picture</html>".to_vec()),
        ("cut", whole[..whole.len() / 2].to_vec()),
        ("only its head", whole[..40].to_vec()),
        ("broken", turned),
        ("huge", says([100_000, 100_000])),
    ];
    for (name, bytes) in cases {
        assert!(make(&bytes, Size::Wide(100), LIMIT).is_none(), "{name}");
    }
}

#[test]
fn a_page_may_have_so_many_pixels() {
    const { assert!(MOST_PIXELS >= 4 * 1920 * 2560) };
    const { assert!(MOST_PIXELS as u64 * 4 <= 1 << 28) };
    const { assert!(LONGEST_SIDE >= 4 * 2560) };
}

/// Whole files, of white lines with one bit for each pixel. The files are small.
#[test]
fn a_page_with_a_side_that_is_too_long_is_none() {
    let white = |[wide, high]: [u32; 2]| {
        let line = wide.div_ceil(8) as usize;
        let data = vec![255; line * high as usize];
        file([wide, high], ColorType::Grayscale, BitDepth::One, &data)
    };
    let both = |[wide, high]: [u32; 2]| [[wide, high], [high, wide]];
    for size in both([LONGEST_SIDE, 2]) {
        let picture = make(&white(size), Size::Wide(8), LIMIT);
        assert_eq!(picture.expect("a page").original, size);
    }
    let long = both([LONGEST_SIDE + 1, 1]);
    // Each side is short enough, but not both of them.
    let large = both([LONGEST_SIDE, MOST_PIXELS / LONGEST_SIDE + 1]);
    for size in long.into_iter().chain(large) {
        let picture = make(&white(size), Size::Wide(8), LIMIT);
        assert!(picture.is_none(), "{size:?}");
    }
}

/// As it stands at the end of each part of a PNG.
fn check_of(part: &[u8]) -> [u8; 4] {
    let mut sum = u32::MAX;
    for byte in part {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            sum = (sum >> 1) ^ (0xedb8_8320 * (sum & 1));
        }
    }
    (!sum).to_be_bytes()
}

/// The core writes the lines of a page one after the other. In other files they come in another order.
#[test]
fn a_file_with_other_lines_is_no_page() {
    let mut bytes = grey([8, 8], &[255; 64]);
    assert!(make(&bytes, Size::Wide(8), LIMIT).is_some());
    // The head is after the first 12 bytes, and its last byte says how the lines are ordered.
    bytes[28] = 1;
    let check = check_of(&bytes[12..29]);
    bytes[29..33].copy_from_slice(&check);
    assert!(make(&bytes, Size::Wide(8), LIMIT).is_none());

    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, 8, 8);
    encoder.set_color(ColorType::Grayscale);
    encoder.set_animated(1, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255; 64]).unwrap();
    writer.finish().unwrap();
    assert!(make(&bytes, Size::Wide(8), LIMIT).is_none());
}
