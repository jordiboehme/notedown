//! The pictures of the pages of a note: which are asked for, made, kept and dropped. The first part
//! has the cases of `review.test.ts`.

use std::ops::RangeInclusive;
use std::sync::Arc;

use notedown_app_core::notes::NOTE_GONE;
use notedown_app_core::review::{NO_IMAGE, PAGE_DROPPED, REVIEW_CLOSED};
use notedown_app_model::command::{Command, DrawAsk, PageAsk};
use notedown_app_model::page_images::{
    Look, Of, PageImages, Picture, Png, SHARP_AFTER_MS, Sight, Size, fitted,
};

const PATH: &str = "NOTE/Note/Work/Plan.note";
const NOW: u64 = 1_000_000_000;
/// Of a page of a Supernote.
const PAGE: [u32; 2] = [1404, 1872];
const LIMIT: u32 = 16_384;

fn png(index: usize) -> Png {
    Png::new(Arc::from([index as u8].as_slice()))
}

/// What the window would make for the graphics card.
#[derive(Debug)]
struct Pixel(#[expect(dead_code, reason = "Debug must not show it")] u8);

/// The pictures of one note with what they asked for.
struct Pages {
    images: PageImages,
    path: String,
    count: usize,
    is_current: bool,
    size: Size,
    limit: u32,
    now: u64,
    asked: Vec<usize>,
    dropped: Vec<usize>,
    files: Vec<PageAsk>,
    draws: Vec<DrawAsk>,
    seen: Option<RangeInclusive<usize>>,
    /// What the window has as a texture.
    textures: Vec<usize>,
}

impl Pages {
    fn new(count: usize) -> Self {
        Self {
            images: PageImages::default(),
            path: PATH.to_owned(),
            count,
            is_current: true,
            size: Size::Wide(700),
            limit: LIMIT,
            now: NOW,
            asked: Vec::new(),
            dropped: Vec::new(),
            files: Vec::new(),
            draws: Vec::new(),
            seen: None,
            textures: Vec::new(),
        }
    }

    /// A frame in which these pages are in view.
    fn see(&mut self, seen: RangeInclusive<usize>) {
        self.seen = Some(seen);
        self.frame();
    }

    fn frame(&mut self) {
        while let Some((index, _, picture)) = self.images.take_picture() {
            assert!(picture.pixels.is::<Pixel>());
            self.textures.retain(|page| *page != index);
            self.textures.push(index);
        }
        let of = Of {
            path: &self.path,
            count: self.count,
            is_current: self.is_current,
        };
        let sight = self.seen.clone().map(|pages| Sight {
            pages,
            size: self.size,
            limit: self.limit,
        });
        for command in self.images.visible(of, sight, self.now) {
            match command {
                Command::PageFile(ask) => {
                    self.asked.push(ask.index());
                    self.files.push(ask);
                }
                Command::DropPage { path, index } => {
                    assert_eq!(path, self.path);
                    self.dropped.push(index);
                }
                Command::DrawPage(ask) => self.draws.push(ask),
                other => panic!("{other:?}"),
            }
        }
        let images = &self.images;
        self.textures
            .retain(|page| matches!(images.look(*page), Look::Shown(_)));
    }

    /// The oldest ask for this page.
    fn take(&mut self, index: usize) -> PageAsk {
        let at = self.files.iter().position(|ask| ask.index() == index);
        self.files.remove(at.expect("an ask"))
    }

    fn answer(&mut self, index: usize, answer: Result<Png, &str>) {
        let ask = self.take(index);
        self.images
            .file(ask, answer.map_err(str::to_owned), &self.path);
        self.frame();
    }

    fn arrive(&mut self, index: usize) {
        self.answer(index, Ok(png(index)));
    }

    /// Answers the draw that runs, and gives its page.
    fn draw(&mut self) -> Option<usize> {
        let ask = self.draws.pop()?;
        assert!(self.draws.is_empty(), "one at a time");
        let index = usize::from(ask.png().bytes()[0]);
        let size = fitted(PAGE, ask.size(), ask.limit());
        self.images.drawn(ask, Ok(picture(PAGE, size)));
        self.frame();
        Some(index)
    }

    fn draw_all(&mut self) -> Vec<usize> {
        std::iter::from_fn(|| self.draw()).collect()
    }

    /// All answers at once.
    fn settle(&mut self) {
        while let Some(ask) = self.files.pop() {
            let png = png(ask.index());
            self.images.file(ask, Ok(png), &self.path);
            self.frame();
        }
        self.draw_all();
    }

    fn size_of(&self, index: usize) -> [u32; 2] {
        match self.images.look(index) {
            Look::Shown(shown) => shown.size,
            other => panic!("page {index}: {other:?}"),
        }
    }

    fn is_empty(&self, index: usize) -> bool {
        matches!(self.images.look(index), Look::Empty | Look::Waits)
    }
}

fn picture(original: [u32; 2], size: [u32; 2]) -> Picture {
    Picture {
        original,
        size,
        pixels: Arc::new(Pixel(255)),
    }
}

#[test]
fn a_page_is_asked_for_when_it_comes_near() {
    let mut pages = Pages::new(12);
    pages.frame();
    assert_eq!(pages.asked, [0; 0]);
    pages.see(0..=0);
    // The page in view and two ahead.
    assert_eq!(pages.asked, [0, 1, 2]);
    pages.see(0..=1);
    assert_eq!(pages.asked, [0, 1, 2, 3]);
    pages.arrive(0);
    // One that is asked for already is not asked for again.
    pages.see(1..=1);
    pages.see(0..=1);
    assert_eq!(pages.asked, [0, 1, 2, 3]);
    pages.see(4..=5);
    assert_eq!(pages.asked[4..], [4, 5, 6, 7]);
}

#[test]
fn a_page_far_away_is_dropped_and_its_late_answer_is_not_shown() {
    let mut pages = Pages::new(12);
    pages.see(0..=0);
    pages.arrive(0);
    pages.draw();
    pages.see(9..=9);
    assert_eq!(pages.asked, [0, 1, 2, 9, 10, 11, 8]);
    // The first one was there already, so there is no call to end.
    assert_eq!(pages.dropped, [1, 2]);
    assert!(pages.is_empty(0));
    pages.arrive(1);
    pages.answer(2, Err(PAGE_DROPPED));
    assert!(pages.is_empty(1) && pages.is_empty(2));
    pages.see(1..=1);
    assert_eq!(pages.asked[7..], [1, 2, 3, 0]);
    // Nothing of it was made.
    assert!(pages.draws.is_empty());
}

#[test]
fn a_jump_asks_only_near_where_it_lands() {
    let mut pages = Pages::new(300);
    pages.see(290..=290);
    // What is in view first, then what comes next, then the one before.
    assert_eq!(pages.asked, [290, 291, 292, 289]);
    pages.see(0..=0);
    assert_eq!(pages.asked[4..], [0, 1, 2]);
    assert_eq!(pages.dropped, [289, 290, 291, 292]);
}

#[test]
fn a_page_that_was_dropped_late_is_asked_for_again_while_it_is_near() {
    let mut pages = Pages::new(12);
    pages.see(0..=0);
    pages.see(9..=9);
    pages.see(0..=0);
    let of_first = |pages: &Pages| pages.asked.iter().filter(|page| **page == 0).count();
    assert_eq!(of_first(&pages), 2);
    // The drop of the first ask ended the second one too.
    drop(pages.take(0));
    pages.answer(0, Err(PAGE_DROPPED));
    assert_eq!(of_first(&pages), 3);
    // One that is kept and not near is not asked for again.
    pages.see(5..=5);
    drop(pages.take(2));
    pages.answer(2, Err(PAGE_DROPPED));
    assert!(pages.is_empty(2));
    assert_eq!(pages.asked.iter().filter(|page| **page == 2).count(), 2);
}

#[test]
fn a_page_a_little_out_of_view_is_kept() {
    let mut pages = Pages::new(12);
    pages.see(4..=4);
    pages.see(6..=6);
    assert_eq!(pages.asked, [4, 5, 6, 3, 7, 8]);
    assert_eq!(pages.dropped, [0; 0]);
    pages.see(8..=8);
    assert_eq!(pages.dropped, [3]);
}

/// The side with the pages is not there, or it is scrolled to where no page is.
#[test]
fn without_a_page_in_view_nothing_changes() {
    let mut pages = Pages::new(12);
    pages.see(0..=0);
    pages.settle();
    pages.seen = None;
    pages.frame();
    assert_eq!((pages.asked.len(), pages.dropped.len()), (3, 0));
    assert!(matches!(pages.images.look(0), Look::Shown(_)));
}

#[test]
fn a_page_that_failed_says_why_and_is_tried_again_by_hand() {
    let mut pages = Pages::new(3);
    pages.see(0..=0);
    pages.answer(0, Err("The page took  too long\u{202e} to show."));
    let Look::Failed(why) = pages.images.look(0) else {
        panic!("it failed")
    };
    assert_eq!(why, "The page took too long to show.");
    pages.images.refresh();
    pages.frame();
    assert_eq!(pages.asked, [0, 1, 2]);
    pages.images.retry(0);
    assert!(pages.is_empty(0));
    pages.frame();
    assert_eq!(pages.asked, [0, 1, 2, 0]);
    // An error without words has ours.
    pages.answer(0, Err(" "));
    assert!(matches!(pages.images.look(0), Look::Failed(NO_IMAGE)));
}

#[test]
fn a_page_whose_review_was_closed_is_asked_for_when_the_window_is_back() {
    let mut pages = Pages::new(12);
    pages.see(0..=0);
    pages.answer(1, Err(REVIEW_CLOSED));
    assert!(pages.is_empty(1));
    pages.frame();
    assert_eq!(
        pages.asked,
        [0, 1, 2],
        "it is not asked for again and again"
    );
    pages.images.refresh();
    pages.frame();
    assert_eq!(pages.asked, [0, 1, 2, 1]);
    // The window was back before the answer came.
    pages.images.refresh();
    pages.answer(2, Err(REVIEW_CLOSED));
    assert_eq!(pages.asked, [0, 1, 2, 1, 2]);
}

/// The file is at another path since it was asked for.
#[test]
fn a_renamed_note_is_asked_for_at_its_new_path() {
    let mut pages = Pages::new(1);
    pages.see(0..=0);
    pages.path = "NOTE/Note/Work/Next plan.note".to_owned();
    pages.answer(0, Err(NOTE_GONE));
    assert_eq!(pages.asked, [0, 0]);
    assert_eq!(pages.files[0].path(), pages.path);
    pages.answer(0, Err(NOTE_GONE));
    assert!(matches!(pages.images.look(0), Look::Failed(NOTE_GONE)));
    assert_eq!(pages.asked, [0, 0]);
}

#[test]
fn a_view_that_is_not_up_to_date_asks_for_no_page() {
    let mut pages = Pages::new(12);
    pages.see(0..=0);
    pages.is_current = false;
    pages.see(9..=9);
    assert_eq!(
        (pages.asked.as_slice(), pages.dropped.as_slice()),
        ([0, 1, 2].as_slice(), [0, 1, 2].as_slice())
    );
    pages.is_current = true;
    pages.frame();
    assert_eq!(pages.asked, [0, 1, 2, 9, 10, 11, 8]);
}

// The pictures

#[test]
fn a_picture_is_made_one_after_the_other_and_first_what_is_in_view() {
    let mut pages = Pages::new(12);
    pages.see(4..=5);
    for index in [3, 4, 5, 6, 7] {
        pages.arrive(index);
        assert_eq!(pages.draws.len(), 1);
    }
    // The third one was there first. The last one is two pages ahead, and only its file is there.
    assert_eq!(pages.draw_all(), [3, 4, 5, 6]);
    assert!(matches!(pages.images.look(7), Look::Waits));
    pages.see(6..=6);
    assert_eq!(pages.draw_all(), [7]);
    assert!(pages.is_empty(4), "it is two pages away");
    assert_eq!(pages.asked, [4, 5, 6, 7, 3, 8]);
    // Its file is still here.
    pages.see(5..=5);
    assert_eq!(pages.draw_all(), [4]);
    assert_eq!(pages.asked, [4, 5, 6, 7, 3, 8]);
}

#[test]
fn a_long_note_never_holds_more_than_what_is_near() {
    let mut pages = Pages::new(200);
    let there = (0..200).chain((0..200).rev().step_by(7));
    for first in there {
        let last = (first + 1).min(199);
        pages.see(first..=last);
        pages.settle();
        let held = pages.images.held();
        assert!(held.pictures <= 4, "{held:?} at {first}");
        assert!(held.files <= 10, "{held:?} at {first}");
        assert_eq!(pages.textures.len(), held.pictures);
        assert!((first..=last).all(|page| matches!(pages.images.look(page), Look::Shown(_))));
    }
}

#[test]
fn a_picture_is_made_again_only_when_the_zoom_rests() {
    let mut pages = Pages::new(1);
    pages.see(0..=0);
    pages.settle();
    assert_eq!(pages.size_of(0), [700, 933]);
    assert_eq!(pages.images.next_change_ms(), None);
    for (wide, after) in [(720, 0), (800, 100), (1000, 200)] {
        pages.size = Size::Wide(wide);
        pages.now = NOW + after;
        pages.frame();
        assert!(pages.draws.is_empty(), "{wide}");
        assert_eq!(
            pages.images.next_change_ms(),
            Some(pages.now + SHARP_AFTER_MS)
        );
    }
    assert_eq!(SHARP_AFTER_MS, 150);
    pages.now += SHARP_AFTER_MS - 1;
    pages.frame();
    assert!(pages.draws.is_empty());
    pages.now += 1;
    pages.frame();
    assert_eq!(pages.images.next_change_ms(), None);
    // The old one stays until the new one is there.
    assert_eq!(pages.size_of(0), [700, 933]);
    pages.draw_all();
    assert_eq!(pages.size_of(0), [1000, 1333]);
    // Back to where it was before the rest is over: nothing is made.
    pages.size = Size::Wide(1100);
    pages.frame();
    pages.size = Size::Wide(1000);
    pages.now += 1_000;
    pages.frame();
    pages.now += 1_000;
    pages.frame();
    assert!(pages.draws.is_empty());
    assert_eq!(pages.images.next_change_ms(), None);
}

#[test]
fn a_clock_that_was_set_back_does_not_hold_the_sharp_picture() {
    let mut pages = Pages::new(1);
    pages.see(0..=0);
    pages.settle();
    pages.size = Size::Wide(1000);
    pages.frame();
    pages.now = NOW - 3_600_000;
    pages.frame();
    assert_eq!(pages.draws.len(), 1);
}

/// A page that comes into view during a zoom has no picture that could be stretched.
#[test]
fn a_page_without_a_picture_does_not_wait_for_the_zoom() {
    let mut pages = Pages::new(9);
    pages.see(0..=0);
    pages.settle();
    pages.size = Size::Wide(900);
    pages.see(2..=2);
    assert_eq!(pages.draws.len(), 1);
    assert_eq!(pages.draws[0].size(), Size::Wide(900));
}

#[test]
fn a_picture_is_never_larger_than_the_page_or_the_graphics_card() {
    let mut pages = Pages::new(1);
    pages.size = Size::Wide(4000);
    pages.see(0..=0);
    pages.settle();
    assert_eq!(pages.size_of(0), PAGE);
    // It cannot get sharper, so it is not made again.
    pages.size = Size::Wide(5000);
    pages.frame();
    assert_eq!(pages.images.next_change_ms(), None);
    pages.limit = 936;
    pages.frame();
    pages.now += SHARP_AFTER_MS;
    pages.frame();
    pages.draw_all();
    assert_eq!(pages.size_of(0), [702, 936]);
}

#[test]
fn the_size_of_a_picture() {
    let wide = [1872, 1404];
    assert_eq!(fitted(PAGE, Size::Wide(702), LIMIT), [702, 936]);
    assert_eq!(fitted(wide, Size::Wide(936), LIMIT), [936, 702]);
    assert_eq!(fitted(PAGE, Size::Within([2000, 936]), LIMIT), [702, 936]);
    assert_eq!(fitted(wide, Size::Within([936, 2000]), LIMIT), [936, 702]);
    assert_eq!(fitted(PAGE, Size::Wide(0), LIMIT), [1, 1]);
    assert_eq!(fitted([5000, 1], Size::Wide(50), LIMIT), [50, 1]);
}

#[test]
fn a_file_that_is_no_picture_is_a_page_that_failed() {
    let mut pages = Pages::new(2);
    pages.see(0..=0);
    pages.arrive(0);
    let ask = pages.draws.pop().unwrap();
    let why = ask.failed();
    pages.images.drawn(ask, Err(why));
    pages.frame();
    assert!(matches!(pages.images.look(0), Look::Failed(NO_IMAGE)));
    assert!(pages.draws.is_empty());
    // The other one is made all the same, and the file of this one is read again by hand.
    pages.arrive(1);
    assert_eq!(pages.draw_all(), [1]);
    pages.images.retry(0);
    pages.frame();
    pages.arrive(0);
    assert_eq!(pages.draw_all(), [0]);
}

/// The picture of before is of a file that is there no more.
#[test]
fn a_picture_that_cannot_be_made_takes_the_old_one_away() {
    let mut pages = Pages::new(1);
    pages.see(0..=0);
    pages.settle();
    pages.size = Size::Wide(900);
    pages.frame();
    pages.now += SHARP_AFTER_MS;
    pages.frame();
    let ask = pages.draws.pop().unwrap();
    let why = ask.failed();
    pages.images.drawn(ask, Err(why));
    assert!(matches!(pages.images.look(0), Look::Failed(NO_IMAGE)));
}

/// The note has another version while the picture of a page is made.
#[test]
fn a_picture_of_an_older_file_is_not_taken() {
    let mut pages = Pages::new(1);
    pages.see(0..=0);
    pages.arrive(0);
    let old = pages.draws.pop().unwrap();
    pages.images.all_changed();
    pages.frame();
    pages.answer(0, Ok(png(7)));
    let size = fitted(PAGE, old.size(), old.limit());
    pages.images.drawn(old, Ok(picture(PAGE, size)));
    assert!(matches!(pages.images.look(0), Look::Waits));
    assert!(pages.images.take_picture().is_none());
    pages.frame();
    assert_eq!(pages.draw_all(), [7]);
    assert!(matches!(pages.images.look(0), Look::Shown(_)));
}

#[test]
fn a_picture_that_comes_late_is_not_shown() {
    let mut pages = Pages::new(12);
    pages.see(0..=0);
    pages.arrive(0);
    pages.see(6..=6);
    // It is of a page that is far away now, and the next one can begin.
    pages.arrive(6);
    assert_eq!(pages.draws.len(), 1);
    pages.draw();
    assert!(pages.is_empty(0));
    assert_eq!(pages.draw_all(), [6]);
}

/// One picture goes to the graphics card in a frame, so the next one waits until it is there.
#[test]
fn the_next_picture_waits_until_the_window_took_the_one_before() {
    let mut pages = Pages::new(12);
    pages.see(0..=1);
    pages.arrive(0);
    pages.arrive(1);
    let ask = pages.draws.pop().unwrap();
    let size = fitted(PAGE, ask.size(), ask.limit());
    pages.images.drawn(ask, Ok(picture(PAGE, size)));
    let of = Of {
        path: PATH,
        count: 12,
        is_current: true,
    };
    let sight = |pages| {
        Some(Sight {
            pages,
            size: Size::Wide(700),
            limit: LIMIT,
        })
    };
    assert!(pages.images.visible(of, sight(0..=1), NOW).is_empty());
    // It is far away before a frame took it.
    pages.images.visible(of, sight(3..=3), NOW);
    assert!(pages.images.take_picture().is_none());
}

// Another version of the note

#[test]
fn the_pictures_of_the_pages_that_stay_are_kept() {
    let mut pages = Pages::new(4);
    pages.see(0..=0);
    pages.settle();
    pages.images.changed(|page| page != 1);
    pages.frame();
    assert!(matches!(pages.images.look(0), Look::Shown(_)));
    assert!(pages.is_empty(1));
    assert_eq!(pages.asked, [0, 1, 2, 1]);
}

#[test]
fn a_page_that_went_while_it_loads_is_dropped() {
    let mut pages = Pages::new(3);
    pages.see(0..=0);
    pages.images.changed(|page| page == 0);
    pages.count = 1;
    pages.frame();
    assert_eq!(pages.dropped, [1, 2]);
    assert_eq!(pages.asked, [0, 1, 2]);
    pages.arrive(1);
    assert!(pages.is_empty(1));
}

#[test]
fn the_shape_of_a_page_stays_known() {
    let mut pages = Pages::new(12);
    pages.see(0..=0);
    pages.arrive(0);
    let ask = pages.draws.pop().unwrap();
    pages
        .images
        .drawn(ask, Ok(picture([1872, 1404], [700, 525])));
    pages.frame();
    let shape = Some(1872.0 / 1404.0);
    assert_eq!(pages.images.shape(0), shape);
    pages.see(9..=9);
    assert_eq!(pages.images.shape(0), shape);
    // The same page in another version of the file.
    pages.images.all_changed();
    assert_eq!(pages.images.shape(0), shape);
    pages.images.changed(|_| false);
    assert_eq!(pages.images.shape(0), None);
}

#[test]
fn the_original_of_a_shown_page_is_there_for_its_menu() {
    let mut pages = Pages::new(3);
    pages.see(0..=0);
    pages.arrive(0);
    assert!(pages.images.original(0).is_none(), "it does not show yet");
    pages.draw();
    assert_eq!(pages.images.original(0).unwrap().bytes(), [0]);
    assert!(pages.images.original(1).is_none());
}

#[test]
fn nothing_of_a_page_is_in_debug() {
    let mut pages = Pages::new(3);
    pages.see(0..=0);
    pages.arrive(0);
    let picture = Picture {
        original: PAGE,
        size: [1, 1],
        pixels: Arc::new(Pixel(77)),
    };
    let png = Png::new(Arc::from([77, 78, 79].as_slice()));
    let all = format!(
        "{:?} {picture:?} {png:?} {:?} {:?}",
        pages.images, pages.draws, pages.files
    );
    for private in ["77", "78", "[0]", "Work", "Plan"] {
        assert!(!all.contains(private), "{private} in {all}");
    }
}
