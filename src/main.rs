#![windows_subsystem = "windows"]

mod app;
mod collect;
mod icon_art;
mod rf_theme;
mod startup;
mod win;

use std::sync::Arc;

use eframe::egui;

pub const TITLE: &str = "Rusty Tasks";

fn fonts() -> egui::FontDefinitions {
    let mut f = egui::FontDefinitions::default();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let mut load = |key: &str, files: &[&str]| -> bool {
        for file in files {
            if let Ok(b) = std::fs::read(format!("{dir}{file}")) {
                f.font_data.insert(key.into(), Arc::new(egui::FontData::from_owned(b)));
                return true;
            }
        }
        false
    };
    let ui = load("segoe", &["segoeui.ttf"]);
    let semi = load("segoe-semibold", &["seguisb.ttf", "segoeuib.ttf"]);
    let icons = load("icons", &["SegoeIcons.ttf", "segmdl2.ttf"]);
    let prop = f.families.entry(egui::FontFamily::Proportional).or_default();
    if ui {
        prop.insert(0, "segoe".into());
    }
    let mut semibold = Vec::new();
    if semi {
        semibold.push("segoe-semibold".to_string());
    }
    semibold.extend(f.families[&egui::FontFamily::Proportional].clone());
    f.families.insert(egui::FontFamily::Name("semibold".into()), semibold);
    let mut ic = Vec::new();
    if icons {
        ic.push("icons".to_string());
    }
    ic.extend(f.families[&egui::FontFamily::Proportional].clone());
    f.families.insert(egui::FontFamily::Name("icons".into()), ic);
    f
}

fn main() -> eframe::Result {
    let restarted = std::env::args().any(|a| a == "--restarted");
    if !restarted && !win::single_instance("Local\\RustyTasks.SingleInstance") {
        // Already open (also when Ctrl+Shift+Esc is pressed again): bring it to the front.
        win::focus_window(TITLE);
        return Ok(());
    }
    if restarted {
        win::single_instance("Local\\RustyTasks.SingleInstance");
    }
    let settings = app::Settings::load();
    let px = 48u32;
    let icon = egui::IconData { rgba: icon_art::icon_rgba(px), width: px, height: px };
    let mut vp = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([settings.w, settings.h])
        .with_min_inner_size([560.0, 380.0])
        .with_transparent(true)
        .with_icon(Arc::new(icon));
    if settings.on_top {
        vp = vp.with_always_on_top();
    }
    let opts = eframe::NativeOptions { viewport: vp, centered: true, ..Default::default() };
    eframe::run_native(
        TITLE,
        opts,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(fonts());
            Ok(Box::new(app::App::new(cc, settings)))
        }),
    )
}
