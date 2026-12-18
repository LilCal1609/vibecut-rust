#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fonts;
mod mcp;
mod media;
mod model;
mod ui;

use crate::model::{find_existing_path, ProjectStore};
use crate::ui::VibeCutApp;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn resolve_paths() -> (PathBuf, PathBuf, PathBuf, PathBuf, PathBuf, PathBuf) {
    let user = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\ACER".into());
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

    // Check `--mcp` mode (built-in stdio MCP server, zero Node.js required!)
    if std::env::args().any(|a| a == "--mcp") {
        mcp::run_mcp_stdio(projects_dir, exports_dir, builtin_fonts_dir, svn_fonts_dir, uploads_dir);
        return Ok(());
    }

    // Check `--test-frame <sec> <out.png>` quick headless render test mode
    let args: Vec<String> = std::env::args().collect();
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

    // Launch live co-editing HTTP API inside VibeCut.exe on 127.0.0.1:4319
    mcp::start_live_ipc_server(
        Arc::clone(&store),
        builtin_fonts_dir.clone(),
        svn_fonts_dir.clone(),
        uploads_dir.clone(),
        Arc::clone(&repaint_ctx),
    );

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VibeCut Studio")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([960.0, 600.0])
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
