//! The sums behind the two sides of an open note: which page is where, and how one side follows the
//! other. The numbers are the ones of `review.test.ts` and `review-zoom.test.ts`.

use notedown_app_model::note_scroll::{
    Goes, MOST, Sheets, Step, TwoSides, ZOOMS, Zoom, by_hand, most_for, page_at, share, step,
    zoomed,
};

/// Pages that begin at `tops`, without room between them.
fn sheets(tops: &[f32], end: f32) -> Sheets {
    let ends = tops.iter().skip(1).copied().chain([end]);
    let heights: Vec<f32> = ends.zip(tops).map(|(end, top)| end - top).collect();
    Sheets::new(0.0, heights, 0.0)
}

#[test]
fn the_buttons_go_to_the_next_step() {
    assert_eq!(ZOOMS, [1.0, 1.25, 1.5, 2.0, 3.0]);
    let all = |by: Zoom| ZOOMS.map(|zoom| zoomed(zoom, by, MOST));
    assert_eq!(all(Zoom::In), [1.25, 1.5, 2.0, 3.0, 3.0]);
    assert_eq!(all(Zoom::Out), [1.0, 1.0, 1.25, 1.5, 2.0]);
    assert_eq!(all(Zoom::Actual), [1.0; 5]);
    // From between two steps, where a pinch ended.
    assert_eq!(zoomed(1.7, Zoom::In, MOST), 2.0);
    assert_eq!(zoomed(1.7, Zoom::Out, MOST), 1.5);
}

#[test]
fn a_pinch_has_no_steps_but_the_same_ends() {
    assert_eq!(by_hand(1.0, 1.1, MOST), 1.1);
    assert_eq!(by_hand(2.9, 1.5, MOST), 3.0);
    assert_eq!(by_hand(1.1, 0.5, MOST), 1.0);
    for odd in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
        assert_eq!(by_hand(1.5, odd, MOST), 1.5, "{odd}");
    }
}

/// What is very small when all of it is in view gets more steps.
#[test]
fn there_are_steps_behind_the_ones_of_the_pages() {
    for (times, most) in [
        (0.2, 3.0),
        (3.0, 3.0),
        (3.1, 4.0),
        (4.0, 4.0),
        (4.1, 6.0),
        (31.0, 32.0),
        (33.0, 48.0),
        (f32::NAN, 3.0),
        (f32::INFINITY, 3.0),
    ] {
        assert_eq!(most_for(times), most, "{times}");
    }
    let go = |by: Zoom, mut now: f32| -> Vec<f32> {
        let mut all = Vec::new();
        while zoomed(now, by, 12.0) != now {
            now = zoomed(now, by, 12.0);
            all.push(now);
        }
        all
    };
    let further = [1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0];
    assert_eq!(go(Zoom::In, 1.0), further);
    assert_eq!(
        go(Zoom::Out, 12.0),
        [8.0, 6.0, 4.0, 3.0, 2.0, 1.5, 1.25, 1.0]
    );
    assert_eq!(zoomed(12.0, Zoom::Actual, 12.0), 1.0);
    assert_eq!(by_hand(8.0, 9.0, 12.0), 12.0);
}

#[test]
fn the_page_at_a_place() {
    let tops = [0.0, 500.0, 1100.0, 1600.0];
    let cases = [
        (0.0, 0),
        (499.0, 0),
        (500.0, 1),
        (1599.0, 2),
        (9000.0, 3),
        (-20.0, 0),
    ];
    for (top, page) in cases {
        assert_eq!(page_at(top, &tops), page, "{top}");
    }
    assert_eq!(page_at(100.0, &[]), 0);
}

#[test]
fn the_other_side_goes_to_the_same_share_of_the_same_page() {
    let images = sheets(&[0.0, 1000.0, 2000.0], 3000.0);
    let text = sheets(&[0.0, 200.0, 600.0], 700.0);
    let to_text = [
        (0.0, 0.0),
        (1500.0, 400.0),
        (2500.0, 650.0),
        (5000.0, 700.0),
    ];
    for (top, wanted) in to_text {
        assert_eq!(images.same_share(top, &text), wanted, "{top}");
    }
    assert_eq!(text.same_share(300.0, &images), 1250.0);
    // The other side has fewer pages, or none.
    assert_eq!(images.same_share(2500.0, &sheets(&[0.0], 100.0)), 100.0);
    assert_eq!(images.same_share(2500.0, &Sheets::default()), 0.0);
    assert_eq!(Sheets::default().same_share(10.0, &images), 0.0);
}

#[test]
fn a_point_of_a_page_stays_when_the_pages_grow() {
    // 10 above the first page, and 30 with the name below each.
    let before = Sheets::new(10.0, [100.0, 200.0], 30.0);
    let after = Sheets::new(10.0, [200.0, 400.0], 30.0);
    assert_eq!((before.top(1), before.end()), (140.0, 370.0));
    // A quarter of the second page, and the room below the first one, which does not grow.
    assert_eq!(before.same_point(190.0, &after), 340.0);
    assert_eq!(before.same_point(120.0, &after), 220.0);
    assert_eq!(before.same_point(4.0, &after), 4.0);
    assert_eq!(before.same_point(9000.0, &after), after.end());
    assert_eq!(Sheets::default().same_point(5.0, &after), 0.0);
}

#[test]
fn the_pages_in_view() {
    let pages = Sheets::new(10.0, [100.0, 100.0, 100.0], 20.0);
    assert_eq!(pages.in_view(0.0, 50.0), Some(0..=0));
    assert_eq!(pages.in_view(0.0, 131.0), Some(0..=1));
    // Only the name of the first one is still there, and the edge of the third one just not.
    assert_eq!(pages.in_view(111.0, 139.0), Some(1..=1));
    assert_eq!(pages.in_view(9000.0, 100.0), None);
    assert_eq!(pages.in_view(0.0, 0.0), None);
    assert_eq!(Sheets::default().in_view(0.0, 100.0), None);

    assert_eq!(pages.most_in_view(0.0, 100.0), Some(0));
    assert_eq!(pages.most_in_view(90.0, 100.0), Some(1));
    // All of two pages: the first one.
    assert_eq!(pages.most_in_view(10.0, 220.0), Some(0));
    assert_eq!(pages.most_in_view(9000.0, 100.0), None);
}

const ENDS: [f32; 2] = [2500.0, 600.0];

#[test]
fn a_side_does_not_follow_its_own_echo() {
    let pages = sheets(&[0.0, 1000.0, 2000.0], 3000.0);
    let text = sheets(&[0.0, 200.0, 600.0], 700.0);
    let mut sides = TwoSides::default();
    let mut moved = |at| sides.follow(at, ENDS, [&pages, &text]);
    assert_eq!(moved([0.0, 0.0]), None);
    assert_eq!(moved([1500.0, 0.0]), Some(Goes::Text(400.0)));
    // egui rounds what it was given.
    assert_eq!(moved([1500.0, 400.5]), None);
    // The user scrolls the text then.
    assert_eq!(moved([1500.0, 420.0]), Some(Goes::Pages(1550.0)));
    assert_eq!(moved([1550.0, 420.0]), None);
}

#[test]
fn slow_scrolling_adds_up() {
    let pages = sheets(&[0.0, 1000.0], 2000.0);
    let text = sheets(&[0.0, 1000.0], 2000.0);
    let mut sides = TwoSides::default();
    let mut moves = Vec::new();
    let mut of_text = 0.0;
    for at in 1..=8 {
        let at = [at as f32 * 0.25, of_text];
        let goes = sides.follow(at, [1000.0; 2], [&pages, &text]);
        if let Some(Goes::Text(to)) = goes {
            of_text = to;
        }
        moves.extend(goes);
    }
    assert_eq!(moves, [Goes::Text(1.0), Goes::Text(2.0)]);
}

/// The text cannot scroll as far as the pages want, and that is no scroll of the user.
#[test]
fn the_end_of_one_side_does_not_pull_the_other_back() {
    let pages = sheets(&[0.0, 1000.0], 2000.0);
    let text = sheets(&[0.0, 100.0], 200.0);
    let mut sides = TwoSides::default();
    let most = [1500.0, 50.0];
    assert_eq!(
        sides.follow([1500.0, 0.0], most, [&pages, &text]),
        Some(Goes::Text(50.0))
    );
    assert_eq!(sides.follow([1500.0, 50.0], most, [&pages, &text]), None);
}

#[test]
fn what_the_window_did_itself_is_not_followed() {
    let pages = sheets(&[0.0, 1000.0], 2000.0);
    let mut sides = TwoSides::default();
    sides.are_at([700.0, 300.0]);
    assert_eq!(sides.follow([700.0, 300.0], ENDS, [&pages, &pages]), None);
}

#[test]
fn the_divider_stays_between_a_fifth_and_four_fifths() {
    assert_eq!(
        [0.0, 0.2, 0.5, 0.8, 7.0].map(share),
        [0.2, 0.2, 0.5, 0.8, 0.8]
    );
    assert_eq!([f32::NAN, f32::INFINITY].map(share), [0.5, 0.5]);
}

#[test]
fn a_step_stays_in_the_note() {
    assert_eq!(step(0, 3, Step::Previous), 0);
    assert_eq!(step(1, 3, Step::Previous), 0);
    assert_eq!(step(1, 3, Step::Next), 2);
    assert_eq!(step(2, 3, Step::Next), 2);
    // The note got shorter.
    assert_eq!(step(12, 10, Step::Previous), 9);
    assert_eq!(step(0, 0, Step::Next), 0);
}
