#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod lee;

fn main() -> eframe::Result<()> {
    lee::run::<app::App>("Zalo Pro")
}
