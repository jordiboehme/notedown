//! The icons: Lucide, one file per icon (`assets/icons`, ISC licence), drawn in one colour.
//!
//! The files stay as they are. Each icon is drawn once in white for the size it has on the screen
//! and kept; the colour comes when it is painted, so a change of light and dark draws nothing new.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use egui::{
    Color32, ColorImage, Id, Painter, Pos2, Rect, TextureHandle, TextureOptions, Ui, Vec2, pos2,
};
use resvg::{tiny_skia, usvg};

macro_rules! icons {
    ($($(#[$doc:meta])* $name:ident = $file:literal,)*) => {
        /// The icons of the app, one per file.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($(#[$doc])* $name,)*
        }

        impl Icon {
            pub const ALL: [Self; [$($file),*].len()] = [$(Self::$name),*];

            /// The name of the file, which is the name of the icon in Lucide.
            pub fn file(self) -> &'static str {
                match self {
                    $(Self::$name => $file,)*
                }
            }

            fn svg(self) -> &'static str {
                match self {
                    $(Self::$name => {
                        include_str!(concat!("../assets/icons/", $file, ".svg"))
                    })*
                }
            }
        }
    };
}

icons! {
    /// The page Agents.
    Bot = "bot",
    /// A done step, a ticked box.
    Check = "check",
    /// A drop-down, an open folder of the tree, sorted downwards.
    ChevronDown = "chevron-down",
    /// The page before.
    ChevronLeft = "chevron-left",
    /// A closed folder of the tree, the next part of a path, the next page.
    ChevronRight = "chevron-right",
    /// Sorted upwards.
    ChevronUp = "chevron-up",
    /// Closes the note or the large view.
    Close = "x",
    Copy = "copy",
    /// The page OCR.
    Eye = "eye",
    File = "file",
    Folder = "folder",
    /// An open folder of the tree.
    FolderOpen = "folder-open",
    /// The page About.
    Heart = "heart",
    /// The page Notifications.
    Info = "info",
    /// All notes.
    Layers = "layers",
    /// The page Account.
    Link = "link",
    /// The page Setup.
    ListChecks = "list-checks",
    /// New notes, and the page Supernote.
    Notebook = "notebook-text",
    /// Brings back the folded sidebar.
    PanelLeft = "panel-left",
    /// Shows or hides the text beside the pages.
    PanelRight = "panel-right",
    /// Pause OCR.
    Pause = "pause",
    /// The page Handwriting.
    Pencil = "pencil",
    /// The page Server.
    Plug = "plug",
    Search = "search",
    Settings = "settings",
    Share = "share",
    /// The recycle bin.
    Trash = "trash",
    ZoomIn = "zoom-in",
    ZoomOut = "zoom-out",
}

/// Paints `icon` in `color`, `size` points wide and high, with its middle at `center`.
///
/// It is only a picture: whoever paints it gives the control a name for VoiceOver.
pub fn paint(ui: &Ui, icon: Icon, center: Pos2, size: f32, color: Color32) {
    paint_on(ui.painter(), icon, center, size, color);
}

/// The same over something else than the content of a `Ui`.
pub(crate) fn paint_on(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let scale = painter.pixels_per_point();
    let pixels = (size * scale).round().max(1.0);
    // The edges of the picture on the edges of pixels, or its lines get blurred.
    let min = (center * scale - Vec2::splat(pixels * 0.5)).round();
    let rect = Rect::from_min_size(min / scale, Vec2::splat(pixels / scale));
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let texture = texture(painter.ctx(), icon, pixels as u16);
    painter.image(texture.id(), rect, whole, color);
}

#[derive(Clone, Default)]
struct Textures(Arc<Mutex<HashMap<(Icon, u16), TextureHandle>>>);

fn texture(ctx: &egui::Context, icon: Icon, pixels: u16) -> TextureHandle {
    let textures = ctx.data_mut(|data| data.get_temp_mut_or_default::<Textures>(Id::NULL).clone());
    let mut textures = textures.0.lock().unwrap_or_else(PoisonError::into_inner);
    textures
        .entry((icon, pixels))
        .or_insert_with(|| {
            let name = format!("{} {pixels}", icon.file());
            ctx.load_texture(name, draw(icon, pixels), TextureOptions::LINEAR)
        })
        .clone()
}

/// The icon in white. The files are our own, so an error in one is an error in the program, and
/// the test below draws them all.
fn draw(icon: Icon, pixels: u16) -> ColorImage {
    let svg = icon.svg().replace("currentColor", "#fff");
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .expect("an icon that is no SVG");
    let mut picture =
        tiny_skia::Pixmap::new(pixels.into(), pixels.into()).expect("an icon without a size");
    let scale = f32::from(pixels) / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut picture.as_mut(),
    );
    ColorImage::from_rgba_premultiplied([pixels.into(); 2], picture.data())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_draws_a_picture_of_its_own() {
        let pictures = Icon::ALL.map(|icon| draw(icon, 32));
        for (i, picture) in pictures.iter().enumerate() {
            let icon = Icon::ALL[i];
            let drawn = picture.pixels().iter().filter(|p| p.a() > 0).count();
            assert!(drawn > 20, "{icon:?} is empty");
            let white = |p: &Color32| p.r() == p.a() && p.g() == p.a() && p.b() == p.a();
            assert!(picture.pixels().iter().all(white), "{icon:?} has a colour");
            assert!(!pictures[..i].contains(picture), "{icon:?} is there twice");
        }
    }
}
