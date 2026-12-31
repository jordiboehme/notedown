//! The fonts: IBM Plex, built into the program, and the fonts of the Mac for every letter that
//! IBM Plex does not have.
//!
//! macOS has fonts for all scripts, and they are big: 10 to 190 MB per file. So a font is looked
//! up only when a text has a letter that IBM Plex lacks, and then kept for as long as the app
//! runs. The files of macOS are mapped, not read: only the parts in use come into memory, and
//! the system can drop them again.
//!
//! Measured on an M-series Mac with a release build: up to 20 ms for the first letter of all, below
//! 1 ms for the first one of another script, and 4 MB of memory for six fonts together. The test
//! `what_the_fonts_of_the_mac_cost` prints the numbers.
//!
//! Emoji are pictures in a font of macOS and keep their colours.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use egui::epaint::text::{
    Blob, FallbackRequest, FontInsert, FontPriority, FontProvider, InsertFontFamily,
};
use egui::{Context, FontData, FontDefinitions, FontFamily, FontId, Id};
use objc2_core_foundation::{CFRange, CFString, CFURL};
use objc2_core_text::{CTFont, kCTFontURLAttribute};
use skrifa::instance::{LocationRef, Size};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider as _};
use unicode_general_category::{GeneralCategory, get_general_category};

const REGULAR: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf");
const MEDIUM: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf");
const MONO: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf");

pub(crate) fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub(crate) fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub(crate) fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub(crate) fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Gives the context the fonts. Call it before the first frame.
pub(crate) fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    for (family, name, file) in [
        (FontFamily::Proportional, "IBM Plex Sans", REGULAR),
        (
            FontFamily::Name("medium".into()),
            "IBM Plex Sans Medium",
            MEDIUM,
        ),
        (
            FontFamily::Name("semibold".into()),
            "IBM Plex Sans SemiBold",
            SEMIBOLD,
        ),
        (FontFamily::Monospace, "IBM Plex Mono", MONO),
    ] {
        let data = Arc::new(FontData::from_static(file));
        fonts.font_data.insert(name.to_owned(), data);
        fonts.families.insert(family, vec![name.to_owned()]);
    }
    ctx.set_fonts(fonts);

    let mac = ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Arc<MacFonts>>(Id::NULL)
            .clone()
    });
    ctx.set_font_providers(vec![mac]);
}

fn mac_fonts(ctx: &Context) -> Option<Arc<MacFonts>> {
    ctx.data(|data| data.get_temp(Id::NULL))
}

/// Finds the fonts of the Mac for the letters of `text` that IBM Plex does not have.
///
/// A text shows its letters without this too, but then the search runs while the window is drawn.
/// So call it where a text arrives, on the thread that fetched it. Every letter
/// that is new is looked up here, however many there are, and drawing can go on meanwhile.
pub fn ensure(ctx: &Context, text: &str) {
    if text.is_ascii() {
        return;
    }
    let Some(mac) = mac_fonts(ctx) else {
        return;
    };
    let mut seen = HashSet::new();
    text.chars()
        .filter(|c| !in_plex(*c) && !is_unseen(*c) && seen.insert(*c) && !mac.knows(*c))
        .for_each(|c| {
            mac.find(c);
        });
}

/// The fonts of the Mac that are loaded, by name.
pub fn loaded(ctx: &Context) -> Vec<String> {
    let Some(mac) = mac_fonts(ctx) else {
        return Vec::new();
    };
    let found = mac.lock();
    let mut names: Vec<_> = found.faces.iter().map(|face| face.name.clone()).collect();
    names.sort();
    names
}

/// The same fonts for a picture that egui does not draw. Each face has a number.
///
/// It looks fonts up like [`ensure`], so it is for a worker too.
#[derive(Clone)]
pub(crate) struct Faces(Arc<MacFonts>);

/// The numbers of our own ones. Those of the Mac come behind them.
const OWN: [&[u8]; 4] = [REGULAR, MEDIUM, SEMIBOLD, MONO];

impl Faces {
    /// `None` before the fonts are installed.
    pub fn of(ctx: &Context) -> Option<Self> {
        mac_fonts(ctx).map(Self)
    }

    /// IBM Plex Sans with this weight, from 100 to 900.
    pub fn sans(weight: u16) -> usize {
        match weight {
            0..=449 => 0,
            450..=549 => 1,
            _ => 2,
        }
    }

    pub fn mono() -> usize {
        3
    }

    /// The face of the Mac that has a letter.
    pub fn with(&self, c: char) -> Option<usize> {
        let face = self.0.find(c)?;
        let found = self.0.lock();
        let at = found.faces.iter().position(|one| Arc::ptr_eq(one, &face))?;
        Some(OWN.len() + at)
    }

    /// The file of a face, and which one of it.
    pub fn file(&self, face: usize) -> Option<(Blob, u32)> {
        if let Some(own) = OWN.get(face) {
            return Some((Arc::new(*own), 0));
        }
        let found = self.0.lock();
        let face = found.faces.get(face - OWN.len())?;
        Some((face.file.clone(), face.index))
    }

    /// How wide a letter is in a face with a size of one point. `None` when the face does not have it.
    pub fn width(&self, face: usize, c: char) -> Option<f32> {
        let (file, index) = self.file(face)?;
        let font = FontRef::from_index((*file).as_ref(), index).ok()?;
        let glyph = font.charmap().map(c)?;
        let widths = font.glyph_metrics(Size::new(1.0), LocationRef::default());
        widths.advance_width(glyph)
    }
}

/// Whether both IBM Plex Sans and IBM Plex Mono have the letter.
fn in_plex(c: char) -> bool {
    static LETTERS: LazyLock<[Option<skrifa::charmap::Charmap<'static>>; 2]> =
        LazyLock::new(|| [REGULAR, MONO].map(|file| Some(FontRef::new(file).ok()?.charmap())));
    c.is_control()
        || LETTERS
            .iter()
            .flatten()
            .all(|letters| letters.map(c).is_some())
}

/// Marks on another letter and characters that only steer the text. They come with the font of the
/// letter beside them, or need none.
pub(crate) fn is_unseen(c: char) -> bool {
    use GeneralCategory::{EnclosingMark, Format, NonspacingMark, SpacingMark};
    matches!(
        get_general_category(c),
        Format | NonspacingMark | SpacingMark | EnclosingMark
    )
}

/// Characters without a meaning that everybody knows, so no font has them. Only the apple is in
/// the fonts of every Mac.
fn has_no_font(c: char) -> bool {
    let is_noncharacter = matches!(c, '\u{FDD0}'..='\u{FDEF}') || u32::from(c) & 0xFFFE == 0xFFFE;
    is_noncharacter || (c != '\u{F8FF}' && get_general_category(c) == GeneralCategory::PrivateUse)
}

/// A face of a font file, ready for egui.
struct Face {
    name: String,
    file: Blob,
    index: u32,
}

/// The fonts of the Mac that were needed so far.
#[derive(Default)]
struct MacFonts(Mutex<Found>);

#[derive(Default)]
struct Found {
    /// The answer for each letter, also when no font has it.
    letters: HashMap<char, Option<Arc<Face>>>,
    faces: Vec<Arc<Face>>,
    files: HashMap<PathBuf, Blob>,
}

impl MacFonts {
    fn lock(&self) -> MutexGuard<'_, Found> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn knows(&self, c: char) -> bool {
        has_no_font(c) || self.lock().letters.contains_key(&c)
    }

    fn find(&self, c: char) -> Option<Arc<Face>> {
        if has_no_font(c) {
            return None;
        }
        let mut found = self.lock();
        if let Some(known) = found.letters.get(&c) {
            return known.clone();
        }
        let face = search(c, &mut found.files).map(|new| {
            let known = found.faces.iter().find(|face| face.name == new.name);
            known.cloned().unwrap_or_else(|| {
                let new = Arc::new(new);
                found.faces.push(new.clone());
                new
            })
        });
        found.letters.insert(c, face.clone());
        face
    }
}

impl FontProvider for MacFonts {
    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        let face = self.find(request.cluster.chars().next()?)?;
        Some(FontInsert::new(
            &face.name,
            FontData::from_blob(face.file.clone(), face.index),
            vec![InsertFontFamily {
                family: request.family.clone(),
                priority: FontPriority::Lowest,
            }],
        ))
    }
}

/// Asked in this order when egui cannot draw the font that macOS names. The Chinese font of newer
/// systems is one: its letters are in a format of Apple's own.
const OTHERS: [&str; 5] = [
    "HiraginoSansGB-W3",
    "STHeitiSC-Light",
    "AppleSDGothicNeo-Regular",
    "AppleSymbols",
    "ArialUnicodeMS",
];

/// Asks macOS for a font with the letter. What macOS picks depends on the languages of the system,
/// so a Mac set to Japanese shows Japanese forms.
fn search(c: char, files: &mut HashMap<PathBuf, Blob>) -> Option<Face> {
    let base = font_by_name("Helvetica");
    let text = CFString::from_str(c.encode_utf8(&mut [0; 4]));
    let range = CFRange {
        location: 0,
        length: c.len_utf16() as isize,
    };
    // SAFETY: the range is inside the text.
    let named = unsafe { base.for_string(&text, range) };
    let face = face_with(&named, c, files);
    if face.is_some() || get_general_category(c) == GeneralCategory::Unassigned {
        // What our table of Unicode does not know can be a new emoji. Then macOS names its font,
        // and the others are older than the letter.
        return face;
    }
    OTHERS
        .iter()
        .find_map(|name| face_with(&font_by_name(name), c, files))
}

/// The font `name`, or another one when the Mac does not have it.
fn font_by_name(name: &str) -> objc2_core_foundation::CFRetained<CTFont> {
    // SAFETY: a null matrix is allowed and means none.
    unsafe { CTFont::with_name(&CFString::from_str(name), 0.0, std::ptr::null()) }
}

/// The face of `font` in its file. `None` when egui cannot draw the letter with it.
fn face_with(font: &CTFont, c: char, files: &mut HashMap<PathBuf, Blob>) -> Option<Face> {
    // SAFETY: both only read the font, and the attribute is one CoreText defines.
    let (name, url) = unsafe {
        (
            font.post_script_name().to_string(),
            font.attribute(kCTFontURLAttribute)?,
        )
    };
    // The font of last resort has a box for every letter.
    if name.contains("LastResort") {
        return None;
    }
    let path = url.downcast::<CFURL>().ok()?.to_file_path()?;
    let file = match files.get(&path) {
        Some(file) => file.clone(),
        None => {
            let file = open(&path)?;
            files.insert(path.clone(), file.clone());
            file
        }
    };

    let bytes = (*file).as_ref();
    let faces = || (0..).map_while(|index| Some((index, FontRef::from_index(bytes, index).ok()?)));
    let drawn = |(_, face): &(u32, FontRef<'_>)| draws(face, c);
    // A variable font has one face for all its names, so the name is not always found.
    let index = faces()
        .filter(|(_, face)| has_name(face, &name))
        .find(drawn)
        .or_else(|| faces().find(drawn))?
        .0;
    Some(Face {
        name: format!("{}#{index}", path.display()),
        file,
        index,
    })
}

fn has_name(face: &FontRef<'_>, name: &str) -> bool {
    face.localized_strings(StringId::POSTSCRIPT_NAME)
        .any(|own| own.chars().eq(name.chars()))
}

/// Whether the face has the letter as an outline or as a picture.
fn draws(face: &FontRef<'_>, c: char) -> bool {
    face.charmap().map(c).is_some_and(|glyph| {
        face.outline_glyphs().get(glyph).is_some()
            || face.color_glyphs().get(glyph).is_some()
            || face
                .bitmap_strikes()
                .glyph_for_size(Size::unscaled(), glyph)
                .is_some()
    })
}

fn open(path: &Path) -> Option<Blob> {
    if !path.starts_with("/System") {
        // A font somebody installed can be replaced while the app runs, and a mapped file that
        // gets shorter ends the app.
        return Some(Arc::new(std::fs::read(path).ok()?));
    }
    let file = std::fs::File::open(path).ok()?;
    // SAFETY: only macOS itself changes files in /System, and it puts a new file in place of the
    // old one, which keeps the mapped one as it is.
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    Some(Arc::new(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> (Context, Arc<MacFonts>) {
        let ctx = Context::default();
        install(&ctx);
        let mac = mac_fonts(&ctx).expect("the fonts are installed");
        (ctx, mac)
    }

    fn draw(ctx: &Context, text: &str) {
        ctx.run_ui(Default::default(), |ui| {
            ui.label(egui::RichText::new(text).font(crate::metrics::body()));
        })
        .textures_delta
        .clear();
    }

    /// CoreText needs most of a millisecond to say no, and a damaged text can have thousands.
    #[test]
    fn a_letter_that_can_have_no_font_is_not_looked_up() {
        let (ctx, mac) = context();
        let private: String = ('\u{E000}'..='\u{F8FE}')
            .chain('\u{F0000}'..='\u{F2000}')
            .collect();
        ensure(&ctx, &private);
        ensure(&ctx, "\u{FDD0}\u{FFFE}\u{10FFFF}");
        assert_eq!(mac.lock().letters.len(), 0);
        assert!(mac.find('\u{E000}').is_none());
        assert_eq!(mac.lock().letters.len(), 0);
    }

    /// The apple is a private character too, but every Mac has it and people type it.
    #[test]
    fn the_apple_is_found() {
        assert!(context().1.find('\u{F8FF}').is_some());
    }

    /// The thread that draws finds every answer ready, also for thousands of letters.
    #[test]
    fn after_ensure_a_draw_looks_up_nothing() {
        let (ctx, mac) = context();
        let long: String = ('\u{4E00}'..)
            .take(3000)
            .chain(('\u{40000}'..).take(500))
            .collect();
        ensure(&ctx, &long);
        assert!(long.chars().all(|c| mac.knows(c)));
        let known = mac.lock().letters.len();
        assert_eq!(known, 3500);
        draw(&ctx, &long);
        assert_eq!(mac.lock().letters.len(), known);
    }

    /// It may be an emoji that is newer than our table, so macOS is asked, but nobody else.
    #[test]
    fn a_letter_unicode_does_not_know_is_asked_for_once() {
        let (_, mac) = context();
        assert!(mac.find('\u{40000}').is_none());
        let files = mac.lock().files.len();
        assert!(files <= 1, "{files} fonts were opened");
    }

    /// Prints how long a text of 16,384 letters that no font has takes. Run it with `--release`.
    #[test]
    #[ignore = "a measurement, by hand"]
    fn what_letters_without_a_font_cost() {
        let (ctx, _) = context();
        let long: String = ('\u{40000}'..).take(16_384).collect();
        for (what, asks) in [
            ("ensure", true),
            ("first draw", false),
            ("second draw", false),
        ] {
            let start = std::time::Instant::now();
            if asks {
                ensure(&ctx, &long);
            } else {
                draw(&ctx, &long);
            }
            println!("{what}: {:.1?}", start.elapsed());
        }
    }

    #[test]
    fn what_cannot_be_seen_loads_no_font() {
        for text in [
            "\u{200E}a",
            "\u{202E}abc",
            "a\u{2060}b",
            "a\u{20DD}",
            "a\u{FE0F}",
            "a\u{200D}b",
        ] {
            let (ctx, _) = context();
            ensure(&ctx, text);
            assert_eq!(loaded(&ctx), Vec::<String>::new(), "{text:?}");
        }
    }

    #[test]
    fn the_letters_of_a_font_share_it() {
        let (_, mac) = context();
        let [a, b] = ['日', '本'].map(|c| mac.find(c).expect("a Mac has a Japanese font"));
        assert!(Arc::ptr_eq(&a, &b));
    }
}
