//! The menu bar icon.

use std::cell::Cell;

use dispatch2::DispatchQueue;
use egui::Vec2;
use notedown_app_core::menu_model::TrayEntry;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSStatusBarButton,
    NSView,
};
use objc2_foundation::{NSArray, NSRect};
use tray_icon::menu::{ContextMenu, Menu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use super::app_menu::entries_of;
use super::panel_place::Area;
use crate::metrics;

// Both are 36 pixels, for 18 points. `app/scripts/tray-icons.sh` makes them.
const NORMAL: &[u8] = include_bytes!("../../../icons/tray/icon@2x.png");
const ATTENTION: &[u8] = include_bytes!("../../../icons/tray/attention@2x.png");
/// The red of macOS for something that needs a look.
const RED: [u8; 3] = [255, 59, 48];

const NAME: &str = "Notedown";
const NEEDS_A_LOOK: &str = "Notedown needs a look";

pub struct Tray {
    icon: TrayIcon,
    has_dot: Cell<bool>,
    /// How it was drawn the last time.
    drawn: Cell<Drawn>,
    _look: Retained<LookWatch>,
}

/// The pictures of the icon.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drawn {
    /// In the colour that macOS gives it.
    Plain,
    WithDot {
        is_dark: bool,
    },
}

/// Why the icon is not there, for the log.
type Failed = Box<dyn std::error::Error + Send + Sync>;

impl Tray {
    pub fn new(mtm: MainThreadMarker, look_changed: fn()) -> Result<Self, Failed> {
        let icon = TrayIconBuilder::new()
            .with_tooltip(NAME)
            .with_menu_on_left_click(false)
            .with_icon_templated(picture(NORMAL, |_, color| color)?)
            .build()?;
        let look = LookWatch::new(mtm, look_changed);
        if let Some(button) = button(&icon, mtm) {
            button.addSubview(&look);
        }
        Ok(Self {
            icon,
            has_dot: Cell::new(false),
            drawn: Cell::new(Drawn::Plain),
            _look: look,
        })
    }

    pub fn set_menu(&self, entries: &[TrayEntry]) {
        let menu = Menu::new();
        let filled = entries_of(entries).and_then(|items| {
            let items: Vec<_> = items.iter().map(|item| &**item).collect();
            menu.append_items(&items)
        });
        match filled {
            Ok(()) => {
                let menu: Box<dyn ContextMenu> = Box::new(menu);
                self.icon.set_menu(Some(menu));
            }
            Err(why) => eprintln!("notedown: the menu of the icon was not made: {why}"),
        }
    }

    pub fn set_dot(&self, has_dot: bool, mtm: MainThreadMarker) {
        self.has_dot.set(has_dot);
        let tooltip = if has_dot { NEEDS_A_LOOK } else { NAME };
        let _ = self.icon.set_tooltip(Some(tooltip));
        self.draw(mtm);
    }

    /// macOS colours the icon for its menu bar by itself, but only one without a colour of its own. The
    /// one with the red dot is drawn again when the menu bar changes.
    pub fn draw(&self, mtm: MainThreadMarker) {
        let how = match self.has_dot.get() {
            true => Drawn::WithDot {
                is_dark: button(&self.icon, mtm).is_some_and(|button| is_dark(&button)),
            },
            false => Drawn::Plain,
        };
        change(&self.drawn, how, || {
            match how {
                Drawn::WithDot { is_dark } => self.icon.set_icon(Some(with_dot(is_dark)?))?,
                Drawn::Plain => {
                    let plain = picture(NORMAL, |_, color| color)?;
                    self.icon.set_icon_templated(Some(plain))?;
                }
            }
            Ok(())
        });
    }

    /// Where it is, as far as macOS shows it.
    pub fn area(&self, mtm: MainThreadMarker) -> Option<Area> {
        let window = button(&self.icon, mtm)?.window()?;
        window.isVisible().then(|| area(window.frame()))
    }

    #[cfg(feature = "fake")]
    pub fn icon(&self) -> &TrayIcon {
        &self.icon
    }
}

/// Makes `there` into `how`, unless it is that already. A new picture brings the message that the look
/// changed, which leads here again: it finds nothing to do. One that failed is tried again then.
fn change<T: Copy + PartialEq>(there: &Cell<T>, how: T, set: impl FnOnce() -> Result<(), Failed>) {
    if there.get() == how {
        return;
    }
    match set() {
        Ok(()) => there.set(how),
        Err(why) => eprintln!("notedown: the menu bar icon was not set: {why}"),
    }
}

pub fn area(rect: NSRect) -> Area {
    Area {
        x: rect.origin.x,
        y: rect.origin.y,
        width: rect.size.width,
        height: rect.size.height,
    }
}

fn button(icon: &TrayIcon, mtm: MainThreadMarker) -> Option<Retained<NSStatusBarButton>> {
    icon.ns_status_item()?.button(mtm)
}

fn is_dark(view: &NSView) -> bool {
    // SAFETY: both are names of AppKit, which never change.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let names = NSArray::from_slice(&[light, dark]);
    let best = view
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&names);
    best.is_some_and(|name| &*name == dark)
}

fn with_dot(is_dark: bool) -> Result<Icon, Failed> {
    let line = if is_dark { [255; 3] } else { [0; 3] };
    picture(ATTENTION, |at, _| {
        let is_red = at.distance(metrics::TRAY_DOT) < metrics::TRAY_DOT_RADIUS;
        if is_red { RED } else { line }
    })
}

/// The icon in `bytes`. `color` gives the colour at a place in points, from the one that is there.
fn picture(bytes: &[u8], color: impl Fn(egui::Pos2, [u8; 3]) -> [u8; 3]) -> Result<Icon, Failed> {
    let (mut pixels, width, height) = pixels(bytes)?;
    for (n, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (n as u32 % width, n as u32 / width);
        let middle = |n: u32| (2 * n + 1) as f32 * 0.5;
        let middle = Vec2::new(middle(x), middle(y));
        let at = (middle / metrics::TRAY_SCALE as f32).to_pos2();
        let new = color(at, [pixel[0], pixel[1], pixel[2]]);
        pixel[..3].copy_from_slice(&new);
    }
    Ok(Icon::from_rgba_with_scale(
        pixels,
        width,
        height,
        metrics::TRAY_SCALE,
    )?)
}

fn pixels(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), Failed> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("too large")?];
    let info = reader.next_frame(&mut pixels)?;
    let pixels = match info.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::GrayscaleAlpha => {
            let pairs = pixels.as_chunks::<2>().0.iter();
            pairs.flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
        }
        _ => return Err("the picture has no see-through parts".into()),
    };
    Ok((pixels, info.width, info.height))
}

pub struct Changed(fn());

define_class!(
    /// Sees when the menu bar gets light or dark, which can differ from the look of the windows.
    // SAFETY: NSView asks nothing of its subclasses that this one breaks, and it has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "NotedownLookWatch"]
    #[ivars = Changed]
    struct LookWatch;

    impl LookWatch {
        // SAFETY: the method has this signature in NSView.
        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn changed(&self) {
            let changed = self.ivars().0;
            // Later: setting the picture of the button can change its look once more.
            DispatchQueue::main().exec_async(changed);
        }
    }
);

impl LookWatch {
    fn new(mtm: MainThreadMarker, changed: fn()) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Changed(changed));
        // SAFETY: `initWithFrame:` is the initializer of NSView and takes a rect.
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixel at this place in points, of the picture that the menu bar gets.
    fn colors(bytes: &[u8]) -> Vec<[u8; 4]> {
        let (pixels, width, height) = pixels(bytes).unwrap();
        assert_eq!((width, height), (36, 36));
        pixels.as_chunks::<4>().0.to_vec()
    }

    #[test]
    fn the_dot_of_the_picture_is_where_it_is_painted_red() {
        let all = colors(ATTENTION);
        let far = |n: usize| {
            let at = Vec2::new((n % 36) as f32 + 0.5, (n / 36) as f32 + 0.5) / 2.0;
            at.to_pos2().distance(metrics::TRAY_DOT)
        };
        // A ring without colour is around the dot, so no line of the pen turns red.
        let ring = (0..all.len()).filter(|n| (far(*n) - metrics::TRAY_DOT_RADIUS).abs() < 0.3);
        for n in ring {
            // Nobody sees as little as this.
            assert!(all[n][3] < 5, "{n}");
        }
        let dot = (0..all.len()).filter(|n| far(*n) < 2.0);
        assert!(dot.clone().count() > 30);
        for n in dot {
            assert_eq!(all[n][3], 255, "{n}");
        }
        // The one without a dot has no such ring: it is another picture.
        assert_ne!(all, colors(NORMAL));
    }

    #[test]
    fn a_picture_that_failed_is_tried_again_and_a_good_one_is_not() {
        let there = Cell::new(1);
        let mut tries = 0;
        for (how, works, there_after, tries_after) in [
            (1, true, 1, 0),
            (2, false, 1, 1),
            (2, true, 2, 2),
            // The new picture says that the look changed.
            (2, true, 2, 2),
        ] {
            change(&there, how, || {
                tries += 1;
                if works { Ok(()) } else { Err("no".into()) }
            });
            assert_eq!((there.get(), tries), (there_after, tries_after));
        }
    }

    #[test]
    fn both_icons_can_be_made() {
        assert!(picture(NORMAL, |_, color| color).is_ok());
        assert!(with_dot(true).is_ok() && with_dot(false).is_ok());
    }
}
