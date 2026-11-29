mod app;
mod icons;
mod modals;
mod shell;
mod state;
mod syntax;
#[cfg(test)]
mod tests;
mod theme;
mod views;
mod widgets;
mod worker;

use app::CleverGitApp;
use cg_core::WorkspaceConfig;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let startup_cfg = WorkspaceConfig::load();
    let icon_rgba = include_bytes!("../../../assets/clevergit-icon-64.rgba").to_vec();
    let app_icon = std::sync::Arc::new(egui::IconData {
        rgba: icon_rgba,
        width: 64,
        height: 64,
    });

    let win_w = startup_cfg.layout.window_width.max(1024.0);
    let win_h = startup_cfg.layout.window_height.max(640.0);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("CleverGit 2.0 — Obsidian Studio")
        .with_app_id("clevergit")
        .with_icon(app_icon)
        .with_inner_size([win_w, win_h])
        .with_min_inner_size([1024.0, 640.0])
        .with_maximized(startup_cfg.layout.window_maximized);
    if let (Some(x), Some(y)) = (startup_cfg.layout.window_x, startup_cfg.layout.window_y)
        && x.is_finite()
        && y.is_finite()
    {
        viewport = viewport.with_position([x, y]);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "CleverGit",
        native_options,
        Box::new(move |cc| Ok(Box::new(CleverGitApp::new_with_config(cc, startup_cfg)))),
    )
}
