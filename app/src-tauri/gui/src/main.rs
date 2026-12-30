use notedown_gui::{App, metrics};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(metrics::START_SIZE),
        ..Default::default()
    };
    eframe::run_native(
        "Notedown",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
}
