//! Taiga desktop application entry point.
//!
//! Uses eframe with the glow (OpenGL) backend to keep idle memory usage
//! in the ~30-40 MB range (the wgpu backend would be considerably heavier).

// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use app::TaigaApp;

fn main() -> eframe::Result {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,taiga=debug".into()),
        )
        .init();

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        renderer = "glow",
        "starting Taiga"
    );

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Taiga")
            .with_inner_size([960.0, 600.0])
            .with_min_inner_size([640.0, 400.0]),
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "taiga",
        native_options,
        Box::new(|cc| Ok(Box::new(TaigaApp::new(cc)))),
    )
}
