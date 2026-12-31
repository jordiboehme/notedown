//! The windows of Notedown in egui. This crate only draws and asks. What the app knows and does
//! belongs to `notedown-app-core`, and which words and buttons a window has to
//! `notedown-app-model`.

mod bidi;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod files;
pub mod fonts;
pub mod icons;
pub mod library;
pub mod local_time;
pub mod metrics;
mod motion;
mod note;
pub mod page_picture;
pub mod panel;
pub mod shell;
pub mod theme;
pub mod widgets;
pub mod worker;

/// The app. For now one window with nothing but its name and all icons.
pub struct App;

impl App {
    /// Sets up the look on the context of the window, which follows macOS from then on.
    pub fn new(ctx: &egui::Context) -> Self {
        theme::install(ctx);
        motion::follow(ctx);
        Self
    }

    /// Draws the window.
    pub fn draw(&self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        egui::Frame::new()
            .fill(p.background)
            .inner_margin(metrics::SPACE_24)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.label(egui::RichText::new("Notedown").font(metrics::display()));
                ui.label("Written by hand. Read by machine.");
                ui.add_space(metrics::SPACE_16);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for icon in icons::Icon::ALL {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::Vec2::splat(metrics::CONTROL),
                            egui::Sense::empty(),
                        );
                        icons::paint(ui, icon, rect.center(), metrics::ICON, p.ink);
                    }
                });
            });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}
