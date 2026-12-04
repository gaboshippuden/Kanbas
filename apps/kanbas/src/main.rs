#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod board_view;
mod card_details;
mod data_ui;
mod editor;
mod fig;
mod pages;
mod rich;
mod sidebar;
mod tasks;
mod theme;
mod widgets;

// The data layer lives in the library (shared with `kanbas-mcp`).
use kanbas::{db, model, transfer};

use eframe::egui;

/// Window / taskbar icon (the exe's own icon is embedded by build.rs).
fn app_icon() -> egui::IconData {
    const PNG: &[u8] = include_bytes!("../assets/icon/kanbas-256.png");
    match image::load_from_memory_with_format(PNG, image::ImageFormat::Png) {
        Ok(img) => {
            let rgba = img.into_rgba8();
            let (width, height) = rgba.dimensions();
            egui::IconData { rgba: rgba.into_raw(), width, height }
        }
        Err(_) => egui::IconData::default(),
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kanbas")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([720.0, 480.0])
            .with_icon(app_icon()),
        // egui repaints on every window `Moved` event. With the default
        // vsync'd, 2-frame-deep swapchain each of those repaints blocks inside
        // Windows' modal move loop, so dragging the window stutters. Present
        // without waiting for vsync and keep at most one frame queued. egui only
        // repaints when something changes, so this doesn't spin the GPU.
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            surface: eframe::egui_wgpu::SurfaceConfig {
                present_mode: eframe::wgpu::PresentMode::AutoNoVsync,
                desired_maximum_frame_latency: Some(1),
            },
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "Kanbas",
        options,
        Box::new(|cc| match app::KanbasApp::new(cc) {
            Ok(app) => Ok(Box::new(app)),
            Err(e) => Err(format!("{e:#}").into()),
        }),
    )
}
