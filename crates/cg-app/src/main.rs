mod app;
mod icons;
mod logger;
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

use std::ffi::OsString;

use app::CleverGitApp;
use cg_core::WorkspaceConfig;
use eframe::egui;
use shell::cli::{apply_cli_repo_arg, check_direct_cli_flag, handle_direct_cli_exit};

const APP_WINDOW_TITLE: &str = "CleverGit 2.2 — Obsidian Studio";

fn main() -> eframe::Result<()> {
    let raw_args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(exit) = check_direct_cli_flag(&raw_args) {
        handle_direct_cli_exit(exit, APP_WINDOW_TITLE);
        return Ok(());
    }

    logger::init();
    log::info!(
        "CleverGit starting (log={}, DISPLAY={:?}, WAYLAND_DISPLAY={:?})",
        logger::log_file_path().display(),
        std::env::var_os("DISPLAY"),
        std::env::var_os("WAYLAND_DISPLAY"),
    );
    let mut startup_cfg = WorkspaceConfig::load();
    let cli_invalid_path = apply_cli_repo_arg(raw_args, &mut startup_cfg);

    let icon_rgba = include_bytes!("../../../assets/clevergit-icon-64.rgba").to_vec();
    let app_icon = std::sync::Arc::new(egui::IconData {
        rgba: icon_rgba,
        width: 64,
        height: 64,
    });

    let win_w = startup_cfg.layout.window_width.max(1024.0);
    let win_h = startup_cfg.layout.window_height.max(640.0);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_WINDOW_TITLE)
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

    let mut native_options = eframe::NativeOptions {
        viewport,
        vsync: false,
        ..Default::default()
    };
    logger::configure_display_backend(&mut native_options);

    eframe::run_native(
        "CleverGit",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(CleverGitApp::new_with_config_and_cli(
                cc,
                startup_cfg,
                cli_invalid_path,
            )))
        }),
    )
}
