#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fonts;
mod mcp;
mod media;
mod model;
mod ui;

use crate::model::{find_existing_path, ProjectStore};
use crate::ui::VibeCutApp;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

fn find_edge_app_browser() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    ];
    for c in candidates {
        let p = Path::new(c);
        if p.exists() {
            return Some(p.to_path_buf());
        }
    }
    None
}

fn is_local_vibecut_running(port: u16) -> bool {
    let Ok(addr) = format!("127.0.0.1:{}", port).parse::<SocketAddr>() else {
        return false;
    };
    TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok()
}

fn spawn_edge_app_window(port: u16, cache_dir: &Path) -> bool {
    let Some(browser) = find_edge_app_browser() else {
        return false;
    };
    let profile_dir = cache_dir.join("web_app_profile");
    let _ = std::fs::create_dir_all(&profile_dir);
    // Sentinel file tells Chromium/Edge that first-run onboarding is done so it NEVER opens a 2nd welcome tab!
    let first_run = profile_dir.join("First Run");
    if !first_run.exists() {
        let _ = std::fs::write(&first_run, b"");
    }
    let url = format!("http://127.0.0.1:{}/", port);
    Command::new(&browser)
        .args([
            &format!("--app={}", url),
            &format!("--user-data-dir={}", profile_dir.to_string_lossy()),
            "--window-size=1440,900",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-session-crashed-bubble",
            "--disable-background-mode",
            "--disable-sync",
            "--disable-extensions",
            "--disable-features=msEdgeSidebarV2",
        ])
        .spawn()
        .is_ok()
}

fn launch_hybrid_app_window(port: u16, cache_dir: &Path) -> bool {
    if !spawn_edge_app_window(port, cache_dir) {
        return false;
    }
    // Keep VibeCut's Rust HTTP/GPU server alive cleanly using UI heartbeat + beforeunload signal,
    // instead of Edge child.wait() (which returns immediately when Edge hands off to its broker process!).
    let started_ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    loop {
        std::thread::sleep(Duration::from_millis(400));
        if mcp::should_exit_window_closed(started_ms) {
            break;
        }
    }
    true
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

    // Single-instance check: if VibeCut Hybrid Server is already live on 4319, just open its window instead of spawning a duplicate!
    let force_egui = args.iter().any(|a| a == "--native-egui");
    let server_only = args.iter().any(|a| a == "--server-only");
    if !force_egui && !server_only && is_local_vibecut_running(mcp::LIVE_API_PORT) {
        let _ = spawn_edge_app_window(mcp::LIVE_API_PORT, &cache_dir);
        return Ok(());
    }

    let store = Arc::new(Mutex::new(ProjectStore::new(projects_dir, exports_dir)));
    let repaint_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));

    // Start Rust Hybrid Studio + MCP co-editing HTTP server on 127.0.0.1:4319
    let port = mcp::start_live_ipc_server(
        Arc::clone(&store),
        builtin_fonts_dir.clone(),
        svn_fonts_dir.clone(),
        uploads_dir.clone(),
        cache_dir.clone(),
        Arc::clone(&repaint_ctx),
    )
    .unwrap_or(mcp::LIVE_API_PORT);

    // Headless server mode (`VibeCut.exe --server-only`)
    if server_only {
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    // Default Hybrid Desktop App Window (Rust GPU Engine + HTML5/SVG/Canvas Dual-Mode CapCut/Alight Motion UI)
    if !force_egui && launch_hybrid_app_window(port, &cache_dir) {
        return Ok(());
    }

    // Fallback or `--native-egui`: Pure Rust WGPU egui Desktop UI
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VibeCut Studio")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([960.0, 600.0])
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
