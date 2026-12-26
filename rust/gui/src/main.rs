// no black console window behind the program
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

use bitweave_gui::app::App;
use bitweave_gui::{theme, view};
use eframe::egui;

struct Program(App);

impl eframe::App for Program {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.0.update(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        view::draw(&mut self.0, ui);
        self.0.open_dialog(frame);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.0.finish();
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}

fn main() -> eframe::Result {
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    eframe::run_native(
        "BitWeave",
        theme::window(),
        Box::new(|creation| {
            theme::apply(&creation.egui_ctx);
            let mut app = App::default();
            app.offer(paths);
            Ok(Box::new(Program(app)))
        }),
    )
}
