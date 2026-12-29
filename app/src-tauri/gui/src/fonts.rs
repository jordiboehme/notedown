//! The fonts: IBM Plex, built into the program, and the fonts of the Mac for every letter that
//! IBM Plex does not have.
//!
//! macOS has fonts for all scripts, and they are big: 10 to 190 MB per file. So a font is looked
//! up only when a text has a letter that IBM Plex lacks, and then kept for as long as the app
//! runs. The files of macOS are mapped, not read: only the parts in use come into memory, and
//! the system can drop them again.
//!
//! Measured on an M-series Mac with a release build: 1 to 5 ms for the first text of a script, and
//! 1 to 2 MB of memory, only Korean takes 18 MB. The test `what_the_fonts_of_the_mac_cost` prints
//! the numbers.
//!
//! Emoji are pictures in a font of macOS and keep their colours.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use egui::epaint::text::{
    Blob, FallbackRequest, FontInsert, FontPriority, FontProvider, InsertFontFamily,
};
use egui::{Context, FontData, FontDefinitions, FontFamily, FontId, Id};
use objc2_core_foundation::{CFRange, CFString, CFURL};
use objc2_core_text::{CTFont, kCTFontURLAttribute};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider as _, instance::Size};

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
/// So call it where a text arrives, on the thread that fetched it.
pub fn ensure(ctx: &Context, text: &str) {
    if text.is_ascii() {
        return;
    }
    let missing: BTreeSet<char> = text.chars().filter(|c| !in_plex(*c)).collect();
    if missing.is_empty() {
        return;
    }
    if let Some(mac) = mac_fonts(ctx) {
        for c in missing {
            mac.find(c);
        }
    }
}

/// The fonts of the Mac that are loaded, by name.
pub fn loaded(ctx: &Context) -> Vec<String> {
    let Some(mac) = mac_fonts(ctx) else {
        return Vec::new();
    };
    let found = mac.lock();
    let names: BTreeSet<_> = found.letters.values().flatten().map(|f| &f.name).collect();
    names.into_iter().cloned().collect()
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

/// A face of a font file, ready for egui.
#[derive(Clone)]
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
    letters: HashMap<char, Option<Face>>,
    files: HashMap<PathBuf, Blob>,
}

impl MacFonts {
    fn lock(&self) -> MutexGuard<'_, Found> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, c: char) -> Option<Face> {
        let mut found = self.lock();
        if let Some(known) = found.letters.get(&c) {
            return known.clone();
        }
        let face = search(c, &mut found.files);
        found.letters.insert(c, face.clone());
        face
    }
}

impl FontProvider for MacFonts {
    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        let face = self.find(request.cluster.chars().next()?)?;
        Some(FontInsert::new(
            &face.name,
            FontData::from_blob(face.file, face.index),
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
    face_with(&named, c, files).or_else(|| {
        OTHERS
            .iter()
            .find_map(|name| face_with(&font_by_name(name), c, files))
    })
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
