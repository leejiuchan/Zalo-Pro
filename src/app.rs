// App logic. Use lee::t("key") for text, lee::theme() for colors, lee::data_dir() / lee::cache_dir() for files.
use eframe::egui;

use crate::lee::{self, Item, LeeApp, Menu};

#[derive(Default)]
pub struct App {}

impl LeeApp for App {
    fn new(_ctx: &egui::Context) -> Self {
        Self::default()
    }

    /// Menus shown on the LEE taskbar (or inside the window when LEE Dock is not running).
    fn menus(&self) -> Vec<Menu> {
        vec![Menu::new("menu.help", vec![Item::new("menu.help.about", "about")])]
    }

    fn on_menu(&mut self, id: &str, _ctx: &egui::Context) {
        if id == "about" {
            lee::show_about();
        }
    }

    /// Small icon buttons in the top bar (before theme / language / avatar).
    fn top_actions(&mut self, _ui: &mut egui::Ui) {}

    fn ui(&mut self, ui: &mut egui::Ui) {
        let th = lee::theme();
        ui.centered_and_justified(|ui| {
            egui::Frame::none()
                .fill(th.panel)
                .stroke(egui::Stroke::new(1.0_f32, th.line))
                .rounding(10.0)
                .inner_margin(egui::Margin::symmetric(32.0, 28.0))
                .show(ui, |ui| {
                    ui.set_max_width(460.0);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(lee::t("app.welcome.title")).size(18.0).strong().color(th.text));
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(lee::t("app.welcome.body")).color(th.text2));
                    });
                });
        });
    }
}
