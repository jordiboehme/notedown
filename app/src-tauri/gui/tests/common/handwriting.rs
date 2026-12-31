//! Made-up handwriting: letters of a few points each, written side by side with a slant and a wobble. No
//! hand of a person is in it.

use notedown_app_core::hand::Stroke;

/// The points of a letter as "x y" with y up, ten to the height of a capital letter. The first number is
/// how far the next letter is.
fn letter(letter: char) -> (f32, &'static str) {
    match letter {
        'a' => (
            6.4,
            "5 4 3.5 5 1.5 4.6 .4 2.5 1 .4 2.6 0 4.4 1.6 5 4.8 4.9 1.4 5.6 .1 6.4 .6",
        ),
        'b' => (
            5.6,
            ".8 10 .6 5 .6 .4;.6 3 2.4 5 4.4 4.4 4.9 2.4 3.8 .3 1.8 0 .6 1",
        ),
        'c' => (5.2, "4.6 4.2 3 5 1.2 4.2 .4 2.2 1.4 .3 3.2 0 4.8 1"),
        'd' => (
            6.3,
            "4.8 4 3.4 5 1.4 4.5 .4 2.4 1.1 .3 2.6 .1 4.4 1.8 5 5 5.2 10;5.2 10 4.9 4 5 1 6 .2",
        ),
        'e' => (
            5.3,
            ".6 2.4 3 2.8 4.6 3.6 4 4.9 2.2 5 .7 3.6 .6 1.6 1.8 .1 3.6 .2 5 1.3",
        ),
        'f' => (4.0, "4.2 9.2 3 10 1.9 8.6 1.8 4 1.8 0;.2 5 2 5 3.8 5.2"),
        'g' => (
            5.9,
            "5 4.2 3.2 5 1.2 4.3 .5 2.3 1.6 .4 3.4 .5 4.8 2.4 5 4.8 4.9 0 4.2 -3.4 2.2 -4 .6 -3",
        ),
        'h' => (
            5.6,
            ".9 10 .7 5 .6 0;.6 2.6 2.2 4.8 3.8 4.8 4.4 3 4.4 1 5.2 .1",
        ),
        'i' => (2.4, "1 5 .9 2 1.1 .4 2 .2;1.2 7.4"),
        'k' => (5.0, ".9 10 .6 0;4.4 5 .9 2.3 2.4 1.9 4.6 0"),
        'l' => (2.6, "1 10 .8 4 1 .8 2.2 .2"),
        'm' => (
            7.2,
            ".6 5 .6 0;.6 3 2 5 3 4.4 3.1 0;3.1 3 4.6 5 5.7 4.4 5.8 1 6.6 .1",
        ),
        'n' => (5.4, ".6 5 .6 0;.6 2.8 2.2 4.9 3.8 4.6 4.2 3 4.2 1 5 .1"),
        'o' => (
            5.8,
            "2.8 5 1 4.2 .4 2.2 1.5 .2 3.3 .1 4.8 2 4.2 4.2 2.6 5 3.6 4.6 5.4 4.8",
        ),
        'p' => (
            5.6,
            ".7 5 .6 0 .5 -4;.6 3 2.4 5 4.5 4.3 4.8 2.2 3.4 .2 1.4 .2 .6 1.2",
        ),
        'r' => (3.9, ".6 5 .6 0;.6 2.6 1.8 4.6 3.6 4.8"),
        's' => (4.4, "4 4.5 2.4 5 1 4.2 1.6 3 3.4 2.2 3.8 .9 2.2 0 .4 .7"),
        't' => (3.8, "1.8 8.4 1.6 3 1.8 .6 3.4 .4;.2 5.2 3.6 5.4"),
        'u' => (5.7, ".7 5 .6 1.8 1.8 .1 3.4 .8 4.4 3 4.5 5 4.5 1.4 5.4 .2"),
        'v' => (4.6, ".4 5 2.2 0 4.4 5"),
        'w' => (6.5, ".4 5 1.6 .2 3.2 4.2 4.6 .2 6.2 5"),
        'y' => (
            5.0,
            ".6 5 1 2.2 2.4 1.2 4.4 4.8;4.6 5 3.6 -1 2 -3.8 .4 -3.2",
        ),
        'B' => (
            5.8,
            ".8 10 .6 0;.8 9.6 3.6 10 4.4 7.6 1 5.4 4.6 4.8 5 1.4 3 0 .6 .2",
        ),
        'N' => (6.8, ".6 0 .8 10;.8 10 5.6 .2;5.6 0 5.8 10"),
        'T' => (6.0, "0 9.8 6.6 10;3.4 10 3.2 0"),
        'W' => (8.6, ".2 10 2 0;2 0 4.2 7.4;4.2 7.4 6 0;6 0 8.4 10"),
        '.' => (2.0, ".8 .2"),
        _ => (3.6, ""),
    }
}

/// `text` as somebody could write it. A capital letter is `size` high.
pub fn written(text: &str, size: f32) -> Vec<Stroke> {
    let mut strokes = Vec::new();
    let mut at = 0.0;
    for (n, one) in text.chars().enumerate() {
        let (width, points) = letter(one);
        // The same each time, and never the same for two letters in a row.
        let wobble = |of: f32| ((n as f32 + 1.0) * of).sin();
        let (lift, grows) = (0.35 * wobble(1.7), 1.0 + 0.07 * wobble(2.3));
        for stroke in points.split(';').filter(|stroke| !stroke.is_empty()) {
            let numbers: Vec<f32> = stroke.split(' ').map(|n| n.parse().unwrap()).collect();
            let points = numbers.chunks(2).map(|one| {
                let [x, y] = [one[0] * grows, one[1] * grows + lift];
                [(at + x + 0.22 * y) * size / 10.0, -y * size / 10.0]
            });
            strokes.push(Stroke(rounded(&points.collect::<Vec<_>>())));
        }
        at += width * grows + 0.5;
    }
    strokes
}

/// A curve through all points.
fn rounded(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    const STEPS: usize = 6;
    let Some(last) = points.last() else {
        return Vec::new();
    };
    let at = |n: isize| points[n.clamp(0, points.len() as isize - 1) as usize];
    let mut curve = Vec::new();
    for n in 0..points.len() as isize - 1 {
        let [before, from, to, after] = [at(n - 1), at(n), at(n + 1), at(n + 2)];
        curve.extend((0..STEPS).map(|step| {
            let t = step as f32 / STEPS as f32;
            [0, 1].map(|of| {
                let (a, b, c, d) = (before[of], from[of], to[of], after[of]);
                let bend = (2.0 * a - 5.0 * b + 4.0 * c - d) * t + (3.0 * (b - c) + d - a) * t * t;
                b + 0.5 * t * (c - a + bend)
            })
        }));
    }
    curve.push(*last);
    curve
}
