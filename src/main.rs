#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fonts;
mod mcp;
mod media;
mod model;
mod ui;
mod ui_alight;

use crate::model::{find_existing_path, ProjectStore};
use crate::ui::VibeCutApp;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn resolve_paths() -> (PathBuf, PathBuf, PathBuf, PathBuf, PathBuf, PathBuf) {
    let user = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let studio_root = PathBuf::from(&user).join(".gemini").join("antigravity").join("scratch").join("vibecut-studio");

    let exe_fonts = exe_dir.join("fonts");
    let studio_fonts = studio_root.join("fonts");
    let projects_dir = find_existing_path(&[
        studio_root.join("projects").to_str().unwrap_or("projects"),
        "projects",
    ]);
    let exports_dir = find_existing_path(&[
        studio_root.join("exports").to_str().unwrap_or("exports"),
        "exports",
    ]);
    let builtin_fonts_dir = find_existing_path(&[
        exe_fonts.to_str().unwrap_or("fonts"),
        studio_fonts.to_str().unwrap_or("fonts"),
        "fonts",
    ]);
    let svn_fonts_dir = PathBuf::from(&user)
        .join("Downloads")
        .join("drive-download-20251201T060309Z-1-001");
    let uploads_dir = find_existing_path(&[
        studio_root.join("uploads").to_str().unwrap_or("uploads"),
        "uploads",
    ]);
    let cache_dir = PathBuf::from(&user)
        .join(".gemini")
        .join("antigravity")
        .join("scratch")
        .join("vibecut-rust")
        .join("cache");

    (projects_dir, exports_dir, builtin_fonts_dir, svn_fonts_dir, uploads_dir, cache_dir)
}

fn main() -> eframe::Result<()> {
    let (projects_dir, exports_dir, builtin_fonts_dir, svn_fonts_dir, uploads_dir, cache_dir) = resolve_paths();
    let args: Vec<String> = std::env::args().collect();

    // Built-in stdio MCP server (`VibeCut.exe --mcp`)
    if args.iter().any(|a| a == "--mcp") {
        mcp::run_mcp_stdio(projects_dir, exports_dir, builtin_fonts_dir, svn_fonts_dir, uploads_dir, cache_dir);
        return Ok(());
    }

    // Quick headless render test (`VibeCut.exe --test-frame <sec> <out.png>`)
    if let Some(pos) = args.iter().position(|a| a == "--test-frame") {
        let sec: f64 = args.get(pos + 1).and_then(|s| s.parse().ok()).unwrap_or(4.2);
        let out = args.get(pos + 2).map(PathBuf::from).unwrap_or_else(|| exports_dir.join("rust_test_frame.png"));
        let store = ProjectStore::new(projects_dir, exports_dir);
        let mut fe = fonts::FontEngine::new(&builtin_fonts_dir, &svn_fonts_dir);
        match media::render_preview_frame_png(&store.project, &mut fe, sec, &out) {
            Ok(()) => {
                println!("RUST_FRAME_OK {}", out.display());
                return Ok(());
            }
            Err(e) => {
                eprintln!("RUST_FRAME_ERR {}", e);
                std::process::exit(1);
            }
        }
    }

    let store = Arc::new(Mutex::new(ProjectStore::new(projects_dir, exports_dir)));
    let repaint_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));

    // Background live co-editing IPC server (127.0.0.1:4319) for Antigravity MCP — does NOT open any browser!
    let _ = mcp::start_live_ipc_server(
        Arc::clone(&store),
        builtin_fonts_dir.clone(),
        svn_fonts_dir.clone(),
        uploads_dir.clone(),
        cache_dir.clone(),
        Arc::clone(&repaint_ctx),
    );

    if args.iter().any(|a| a == "--server-only") {
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    // 100% Native Standalone GPU Desktop App (`VibeCut.exe` — zero Edge/browser tabs!)
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VibeCut Studio — CapCut Pro & Alight Motion 2.5D")
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([980.0, 620.0])
            .with_icon(build_window_icon())
            .with_maximized(true),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "VibeCut Studio",
        options,
        Box::new(move |cc| {
            Ok(Box::new(VibeCutApp::new(
                cc,
                store,
                builtin_fonts_dir,
                svn_fonts_dir,
                uploads_dir,
                cache_dir,
                repaint_ctx,
            )))
        }),
    )
}

fn build_window_icon() -> egui::IconData {
    let sz = 64usize;
    let mut rgba = vec![0u8; sz * sz * 4];
    for y in 0..sz {
        for x in 0..sz {
            let o = (y * sz + x) * 4;
            if x >= 4 && x < 60 && y >= 4 && y < 60 {
                let fx = x as f32;
                let fy = y as f32;
                let on_top_bar = (fy - (18.0 + (fx - 18.0) * 0.5)).abs() <= 3.2 && fx >= 18.0 && fx <= 46.0;
                let on_bot_bar = (fy - (46.0 - (fx - 18.0) * 0.5)).abs() <= 3.2 && fx >= 18.0 && fx <= 46.0;
                let on_left = (fx - 20.0).abs() <= 2.6 && fy >= 24.0 && fy <= 40.0;
                if on_top_bar || on_bot_bar {
                    rgba[o] = 236; rgba[o + 1] = 242; rgba[o + 2] = 248; rgba[o + 3] = 255;
                } else if on_left {
                    rgba[o] = 0; rgba[o + 1] = 193; rgba[o + 2] = 205; rgba[o + 3] = 255;
                } else {
                    rgba[o] = 18; rgba[o + 1] = 18; rgba[o + 2] = 22; rgba[o + 3] = 255;
                }
            }
        }
    }
    egui::IconData { rgba, width: sz as u32, height: sz as u32 }
}
