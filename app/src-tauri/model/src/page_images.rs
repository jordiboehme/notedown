//! The pictures of the pages of the open note.
//!
//! A page comes in two steps. Its file is the PNG of the core: the pages near the view have it, from
//! one before to two after, and [`KEPT`] on each side keep it. Its picture is made from the file on a
//! worker, at the size it is shown at, because the pixels of a page take a hundred times the memory of
//! its file: only what is in view and one page before and after have one.
//!
//! One picture is made at a time, and the window gives it to the graphics card before the next one is
//! asked for. So a frame has one upload at most.

use std::any::Any;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use notedown_app_core::notes::NOTE_GONE;
use notedown_app_core::review::{NO_IMAGE, PAGE_DROPPED, REVIEW_CLOSED};

use crate::command::{Command, DrawAsk, PageAsk, Run};
use crate::text::{ERROR, one_line, silent};

/// The pages before and after the view whose files are asked for.
const BEFORE: usize = 1;
const AFTER: usize = 2;
/// The pages on each side of the view that keep their file.
pub const KEPT: usize = 4;
/// The pages on each side of the view that have a picture.
const MADE: usize = 1;
/// How long the zoom rests before the pictures are made at the new size. Until then they are stretched.
pub const SHARP_AFTER_MS: u64 = 150;

/// The file of a page as the core has it. This is what is copied, saved and shared.
#[derive(Clone, PartialEq, Eq)]
pub struct Png(Arc<[u8]>);

impl Png {
    pub fn new(bytes: Arc<[u8]>) -> Self {
        Self(bytes)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The pixels of a page at the size it is shown at.
#[derive(Clone)]
pub struct Picture {
    /// The size of the page in its file.
    pub original: [u32; 2],
    pub size: [u32; 2],
    pub pixels: Pixels,
}

/// The pixels as the window gives them to the graphics card. Its worker makes them, and here they only
/// wait for their frame, so nothing copies them on the thread that draws.
pub type Pixels = Arc<dyn Any + Send + Sync>;

/// How large a page is shown, in pixels of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// So wide, however high it gets.
    Wide(u32),
    /// As large as it fits in here.
    Within([u32; 2]),
}

/// The size of the picture of a page. It is never larger than the page itself, because that shows no
/// more, and no side is longer than `limit`.
pub fn fitted(page: [u32; 2], size: Size, limit: u32) -> [u32; 2] {
    let [wide, high] = page.map(|side| f64::from(side.max(1)));
    let share = match size {
        Size::Wide(width) => f64::from(width) / wide,
        Size::Within([width, height]) => (f64::from(width) / wide).min(f64::from(height) / high),
    };
    let share = share.min(f64::from(limit) / wide.max(high)).min(1.0);
    [wide, high].map(|side| (side * share).round().max(1.0) as u32)
}

/// Which picture a page shows. Another picture has another number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub id: PictureId,
    pub size: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureId(Run);

/// What stands in the place of a page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look<'a> {
    /// Nothing, and nothing is on its way.
    Empty,
    /// Its file or its picture is on its way.
    Waits,
    Shown(Shown),
    /// Why there is no picture.
    Failed(&'a str),
}

/// The note that the pages are of, as it is now.
#[derive(Clone, Copy)]
pub struct Of<'a> {
    pub path: &'a str,
    pub count: usize,
    /// The text beside the pages is of the file that the server has. Without it no page is asked for:
    /// it could be another one than the text says.
    pub is_current: bool,
}

/// What of the pages can be seen.
#[derive(Clone, Debug, PartialEq)]
pub struct Sight {
    pub pages: RangeInclusive<usize>,
    pub size: Size,
    /// The longest side of a picture that the graphics card takes.
    pub limit: u32,
}

/// How much is in memory, for the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub files: usize,
    pub pictures: usize,
}

#[derive(Clone, Default)]
enum File {
    #[default]
    Unasked,
    /// `since` is the number of [`PageImages::refresh`] when it was asked for.
    Asked {
        run: Run,
        path: String,
        since: u64,
    },
    There(Png),
    /// The review was closed, so it waits for the next [`PageImages::refresh`].
    Ended,
    Failed(String),
}

#[derive(Clone, Default)]
struct Page {
    file: File,
    picture: Option<Shown>,
}

/// See the module.
#[derive(Clone, Default)]
pub struct PageImages {
    pages: BTreeMap<usize, Page>,
    /// The sizes in the files. They stay when the pictures go.
    originals: BTreeMap<usize, [u32; 2]>,
    /// The picture that is made now, and of which page.
    making: Option<(Run, usize)>,
    /// Waits for the window.
    fresh: Option<(usize, PictureId, Picture)>,
    /// The size of the last frame, and until when it has to stay.
    size: Option<(Size, u32)>,
    rests_ms: Option<u64>,
    refreshes: u64,
    /// The calls that [`PageImages::visible`] ends next.
    ended: Vec<(String, usize)>,
}

silent!(Png, Picture, PageImages);

/// Without the reason, which can have a path.
impl std::fmt::Debug for Look<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "Empty",
            Self::Waits => "Waits",
            Self::Shown(_) => "Shown",
            Self::Failed(_) => "Failed",
        })
    }
}

impl PageImages {
    /// Say it in each frame, with `None` when no page is in view: then nothing changes. Gives what the
    /// core must do.
    pub fn visible(&mut self, of: Of<'_>, sight: Option<Sight>, now_ms: u64) -> Vec<Command> {
        self.keep(|page| page < of.count);
        let Some(sight) = sight.filter(|_| of.count > 0) else {
            return self.end_calls().collect();
        };
        let last = of.count - 1;
        let around = |before: usize, after: usize| {
            let (from, to) = sight.pages.clone().into_inner();
            from.saturating_sub(before).min(last)..=to.saturating_add(after).min(last)
        };
        let kept = around(KEPT, KEPT);
        self.keep(|page| kept.contains(&page));
        let mut commands: Vec<_> = self.end_calls().collect();
        let made = around(MADE, MADE);
        for (_, page) in self.pages.iter_mut().filter(|(at, _)| !made.contains(at)) {
            page.picture = None;
        }
        self.fresh.take_if(|(page, ..)| !made.contains(page));
        if of.is_current {
            // What is in view goes first, then what comes when the user scrolls on.
            let view = around(0, 0);
            let mut pages: Vec<_> = around(BEFORE, AFTER).collect();
            pages.sort_by_key(|page| (!view.contains(page), page < view.start()));
            for index in pages {
                commands.extend(self.ask(index, of.path));
            }
        }
        commands.extend(self.make(&sight, made, now_ms));
        commands
    }

    fn end_calls(&mut self) -> impl Iterator<Item = Command> {
        let ended = self.ended.drain(..);
        ended.map(|(path, index)| Command::DropPage { path, index })
    }

    /// Forgets the other pages and remembers to end their calls.
    fn keep(&mut self, is_kept: impl Fn(usize) -> bool) {
        self.fresh.take_if(|(page, ..)| !is_kept(*page));
        for (index, page) in self.pages.extract_if(.., |page, _| !is_kept(*page)) {
            if let File::Asked { path, .. } = page.file {
                self.ended.push((path, index));
            }
        }
    }

    fn ask(&mut self, index: usize, path: &str) -> Option<Command> {
        let page = self.pages.entry(index).or_default();
        if !matches!(page.file, File::Unasked) {
            return None;
        }
        let run = Run::next();
        page.file = File::Asked {
            run,
            path: path.to_owned(),
            since: self.refreshes,
        };
        Some(Command::PageFile(PageAsk {
            run,
            path: path.to_owned(),
            index,
        }))
    }

    /// Asks for the next picture: first of a page in view, then of one beside it.
    fn make(&mut self, sight: &Sight, made: RangeInclusive<usize>, now_ms: u64) -> Option<Command> {
        let (size, limit) = (sight.size, sight.limit);
        let is_other = self.size.replace((size, limit)) != Some((size, limit));
        let wanted = |index: usize| {
            let page = self.pages.get(&index)?;
            let File::There(png) = &page.file else {
                return None;
            };
            let target = self.originals.get(&index);
            let target = target.map(|original| fitted(*original, size, limit));
            match page.picture {
                Some(shown) if target == Some(shown.size) => None,
                shown => Some((index, png, shown.is_some())),
            }
        };
        let beside = made.clone().filter(|index| !sight.pages.contains(index));
        let all = sight.pages.clone().chain(beside);
        let all: Vec<_> = all.filter_map(wanted).collect();
        let stretched = all.iter().any(|(.., is_there)| *is_there);
        // Too far away when the clock was set back.
        let waits = now_ms.saturating_add(1)..=now_ms.saturating_add(SHARP_AFTER_MS);
        self.rests_ms = match self.rests_ms {
            _ if !stretched => None,
            _ if is_other => Some(now_ms.saturating_add(SHARP_AFTER_MS)),
            due => due.filter(|due| waits.contains(due)),
        };
        if self.making.is_some() || self.fresh.is_some() {
            return None;
        }
        let is_rested = self.rests_ms.is_none();
        let mut now = all.into_iter();
        let (index, png, _) = now.find(|(.., is_there)| is_rested || !is_there)?;
        let run = Run::next();
        let png = png.clone();
        self.making = Some((run, index));
        Some(Command::DrawPage(DrawAsk {
            run,
            png,
            size,
            limit,
        }))
    }

    /// The answer to [`Command::PageFile`]. `path` is the one that the note has now. What to do next
    /// comes from [`PageImages::visible`] in the next frame.
    pub fn file(&mut self, ask: PageAsk, answer: Result<Png, String>, path: &str) {
        let is_it =
            |page: &&mut Page| matches!(&page.file, File::Asked { run, .. } if *run == ask.run);
        let Some(page) = self.pages.get_mut(&ask.index).filter(is_it) else {
            return;
        };
        let File::Asked { since, .. } = page.file else {
            return;
        };
        page.file = match answer {
            Ok(png) => File::There(png),
            // A drop of an ask before this one ended this one too.
            Err(why) if why == PAGE_DROPPED => File::Unasked,
            Err(why) if why == REVIEW_CLOSED && since < self.refreshes => File::Unasked,
            Err(why) if why == REVIEW_CLOSED => File::Ended,
            // It was renamed since then.
            Err(why) if why == NOTE_GONE && ask.path != path => File::Unasked,
            Err(why) => File::Failed(reason(&why)),
        };
    }

    /// The answer to [`Command::DrawPage`].
    pub fn drawn(&mut self, ask: DrawAsk, answer: Result<Picture, String>) {
        let Some((_, index)) = self.making.take_if(|(run, _)| *run == ask.run) else {
            return;
        };
        let is_of_it = |page: &&mut Page| matches!(&page.file, File::There(png) if *png == ask.png);
        let Some(page) = self.pages.get_mut(&index).filter(is_of_it) else {
            return;
        };
        match answer {
            Ok(picture) => {
                let id = PictureId(ask.run);
                page.picture = Some(Shown {
                    id,
                    size: picture.size,
                });
                self.originals.insert(index, picture.original);
                self.fresh = Some((index, id, picture));
            }
            Err(why) => {
                page.picture = None;
                page.file = File::Failed(reason(&why));
            }
        }
    }

    /// The picture that the graphics card gets in this frame. It counts as shown already.
    pub fn take_picture(&mut self) -> Option<(usize, PictureId, Picture)> {
        self.fresh.take()
    }

    pub fn look(&self, index: usize) -> Look<'_> {
        match self.pages.get(&index) {
            Some(Page {
                picture: Some(shown),
                ..
            }) => Look::Shown(*shown),
            Some(Page {
                file: File::Failed(why),
                ..
            }) => Look::Failed(why),
            Some(Page {
                file: File::Asked { .. } | File::There(_),
                ..
            }) => Look::Waits,
            _ => Look::Empty,
        }
    }

    /// The file of a page that shows.
    pub fn original(&self, index: usize) -> Option<&Png> {
        match self.pages.get(&index)? {
            Page {
                file: File::There(png),
                picture: Some(_),
            } => Some(png),
            _ => None,
        }
    }

    /// Width by height of a page, once it had a picture.
    pub fn shape(&self, index: usize) -> Option<f32> {
        let [wide, high] = *self.originals.get(&index)?;
        Some(wide.max(1) as f32 / high.max(1) as f32)
    }

    /// The button on a page that failed.
    pub fn retry(&mut self, index: usize) {
        if let Some(page) = self.pages.get_mut(&index)
            && matches!(page.file, File::Failed(_))
        {
            page.file = File::Unasked;
        }
    }

    /// The window can be seen again. The core ended all calls when it was hidden.
    pub fn refresh(&mut self) {
        self.refreshes += 1;
        for page in self.pages.values_mut() {
            if matches!(page.file, File::Ended) {
                page.file = File::Unasked;
            }
        }
    }

    /// The note was read again. Only the pages for which `is_same` holds are the ones of before.
    pub fn changed(&mut self, is_same: impl Fn(usize) -> bool) {
        self.originals.retain(|index, _| is_same(*index));
        self.keep(is_same);
    }

    /// The file is another version, and there can be more on each page.
    pub fn all_changed(&mut self) {
        self.keep(|_| false);
    }

    /// When the pictures are made at the new size, if nothing else happens.
    pub fn next_change_ms(&self) -> Option<u64> {
        self.rests_ms
    }

    pub fn held(&self) -> Held {
        let pages = || self.pages.values();
        Held {
            files: pages()
                .filter(|page| matches!(page.file, File::There(_)))
                .count(),
            pictures: pages().filter(|page| page.picture.is_some()).count(),
        }
    }
}

fn reason(why: &str) -> String {
    let why = one_line(why, ERROR);
    if why.is_empty() {
        NO_IMAGE.to_owned()
    } else {
        why
    }
}
