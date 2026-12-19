use crate::fonts::{FontEngine, TEXT_EFFECTS};
use crate::media::{
    adb_list_phone_videos, adb_pull_phone_video, compute_wav_peaks, detect_beats_from_media, ensure_cached_wav,
    ensure_web_preview_mp4, hidden_cmd, list_available_drives, probe_media, render_preview_frame_png,
    render_preview_frame_png_bytes, self_update_status, spawn_export_job, spawn_self_update, VIDEO_FILTERS,
};
use crate::model::{
    apply_camera_preset, aspect_dims, default_token, export_srt, parse_srt_or_lrc, uid, upsert_camera_keyframe,
    AudioClip, CameraKeyframe, CameraTrack, Keyframe, LyricCue, Project, ProjectStore, VideoClip,
};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

pub const LIVE_API_PORT: u16 = 4319;
const MAX_JSON_BODY: u64 = 8 * 1024 * 1024;

static LAST_PING_MS: AtomicU64 = AtomicU64::new(0);
static CLOSED_AT_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn record_ping() {
    LAST_PING_MS.store(now_ms(), Ordering::Relaxed);
    CLOSED_AT_MS.store(0, Ordering::Relaxed);
}

pub fn record_window_closed() {
    CLOSED_AT_MS.store(now_ms(), Ordering::Relaxed);
}

/// Returns true once the hybrid app window has cleanly closed (and stayed closed for >=2s, not an F5 reload)
/// OR if no heartbeat has been seen for 18s after a client previously connected.
pub fn should_exit_window_closed(started_ms: u64) -> bool {
    let now = now_ms();
    let closed = CLOSED_AT_MS.load(Ordering::Relaxed);
    let ping = LAST_PING_MS.load(Ordering::Relaxed);
    if closed > 0 && closed >= ping && now.saturating_sub(closed) >= 2200 {
        return true;
    }
    if ping > 0 && now.saturating_sub(ping) >= 18_000 {
        return true;
    }
    // If browser never connected within 35s of startup, stop cleanly
    if ping == 0 && now.saturating_sub(started_ms) >= 35_000 {
        return true;
    }
    false
}

const WEB_HTML: &str = include_str!("../ui_web/index.html");
const WEB_CSS: &str = include_str!("../ui_web/app.css");
const WEB_JS: &str = include_str!("../ui_web/app.js");

/// Start embedded multi-threaded HTTP Studio + MCP co-editing server inside VibeCut.exe on 127.0.0.1:4319.
/// Returns the bound port (4319 by default, or an ephemeral fallback if 4319 is busy).
pub fn start_live_ipc_server(
    store: Arc<Mutex<ProjectStore>>,
    builtin_fonts_dir: PathBuf,
    svn_fonts_dir: PathBuf,
    uploads_dir: PathBuf,
    cache_dir: PathBuf,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
) -> Option<u16> {
    let server = tiny_http::Server::http(format!("127.0.0.1:{}", LIVE_API_PORT))
        .or_else(|_| tiny_http::Server::http("127.0.0.1:0"))
        .ok()?;
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(LIVE_API_PORT);
    let fonts_shared = Arc::new(Mutex::new(FontEngine::new(&builtin_fonts_dir, &svn_fonts_dir)));

    // Pre-warm H.264 browser preview proxies for any HEVC/non-H.264 clips in the active project
    {
        let warm_media: Vec<(String, String, String)> = {
            let st = store.lock().unwrap_or_else(|e| e.into_inner());
            st.project.media.iter().map(|m| (m.id.clone(), m.path.clone(), m.kind.clone())).collect()
        };
        let warm_cache = cache_dir.clone();
        thread::spawn(move || {
            for (id, path, kind) in warm_media {
                if kind != "audio" {
                    let _ = ensure_web_preview_mp4(&warm_cache, &id, &path, &kind);
                }
            }
        });
    }

    thread::spawn(move || {
        for req in server.incoming_requests() {
            let store = Arc::clone(&store);
            let builtin = builtin_fonts_dir.clone();
            let svn = svn_fonts_dir.clone();
            let uploads = uploads_dir.clone();
            let cache = cache_dir.clone();
            let repaint = Arc::clone(&repaint_ctx);
            let fonts = Arc::clone(&fonts_shared);
            thread::spawn(move || {
                serve_http_request(req, &store, &builtin, &svn, &uploads, &cache, &repaint, &fonts);
            });
        }
    });
    Some(port)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn query_param(url: &str, key: &str) -> Option<String> {
    let (_, qs) = url.split_once('?')?;
    for pair in qs.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

fn content_type_for_path(p: &Path) -> &'static str {
    match p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase().as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" | "aac" => "audio/mp4",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "woff2" => "font/woff2",
        "png" => "image/png",
        _ => "application/octet-stream",
    }
}

fn send_text(req: tiny_http::Request, status: u16, ct: &str, body: &str) {
    let resp = tiny_http::Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], ct.as_bytes()).unwrap())
        .with_header(tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"no-cache"[..]).unwrap());
    let _ = req.respond(resp);
}

fn send_bytes(req: tiny_http::Request, status: u16, ct: &str, bytes: Vec<u8>, cache: &str) {
    let resp = tiny_http::Response::from_data(bytes)
        .with_status_code(status)
        .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], ct.as_bytes()).unwrap())
        .with_header(tiny_http::Header::from_bytes(&b"Cache-Control"[..], cache.as_bytes()).unwrap());
    let _ = req.respond(resp);
}

fn serve_media_range(req: tiny_http::Request, file_path: &Path) {
    let Ok(mut f) = File::open(file_path) else {
        send_text(req, 404, "application/json", r#"{"ok":false,"error":"Media file missing on disk"}"#);
        return;
    };
    let Ok(meta) = f.metadata() else {
        send_text(req, 500, "application/json", r#"{"ok":false,"error":"Stat failed"}"#);
        return;
    };
    let total = meta.len();
    let ct = content_type_for_path(file_path);

    let range_hdr = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .map(|h| h.value.as_str().to_string());

    if let Some(rh) = range_hdr {
        if let Some(spec) = rh.strip_prefix("bytes=") {
            let parts: Vec<&str> = spec.split(',').next().unwrap_or("").split('-').collect();
            let start = parts.first().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0).min(total.saturating_sub(1));
            let requested_end = parts.get(1).and_then(|s| s.parse::<u64>().ok());
            // Stream up to 2 MB per range chunk for snappy scrubbing in <video>/<audio>
            let end = requested_end
                .unwrap_or_else(|| (start + 2 * 1024 * 1024 - 1).min(total.saturating_sub(1)))
                .min(total.saturating_sub(1));
            let len = end.saturating_sub(start) + 1;
            let mut buf = vec![0u8; len as usize];
            if f.seek(SeekFrom::Start(start)).is_ok() && f.read_exact(&mut buf).is_ok() {
                let cr = format!("bytes {}-{}/{}", start, end, total);
                let resp = tiny_http::Response::from_data(buf)
                    .with_status_code(206)
                    .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], ct.as_bytes()).unwrap())
                    .with_header(tiny_http::Header::from_bytes(&b"Accept-Ranges"[..], &b"bytes"[..]).unwrap())
                    .with_header(tiny_http::Header::from_bytes(&b"Content-Range"[..], cr.as_bytes()).unwrap());
                let _ = req.respond(resp);
                return;
            }
        }
    }

    let resp = tiny_http::Response::from_file(f)
        .with_status_code(200)
        .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], ct.as_bytes()).unwrap())
        .with_header(tiny_http::Header::from_bytes(&b"Accept-Ranges"[..], &b"bytes"[..]).unwrap());
    let _ = req.respond(resp);
}

#[allow(clippy::too_many_arguments)]
fn serve_http_request(
    mut req: tiny_http::Request,
    store: &Arc<Mutex<ProjectStore>>,
    builtin_fonts_dir: &PathBuf,
    svn_fonts_dir: &PathBuf,
    uploads_dir: &PathBuf,
    cache_dir: &PathBuf,
    repaint_ctx: &Arc<Mutex<Option<egui::Context>>>,
    fonts_shared: &Arc<Mutex<FontEngine>>,
) {
    let url = req.url().to_string();
    let method = req.method().as_str().to_uppercase();
    let path = url.split('?').next().unwrap_or(&url);

    // 1. Static Embedded Dual-Mode Studio UI
    if method == "GET" {
        match path {
            "/" | "/index.html" => return send_text(req, 200, "text/html; charset=utf-8", WEB_HTML),
            "/app.css" => return send_text(req, 200, "text/css; charset=utf-8", WEB_CSS),
            "/app.js" => return send_text(req, 200, "application/javascript; charset=utf-8", WEB_JS),
            "/api/frame" => {
                let t = query_param(&url, "t").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
                let prev = query_param(&url, "preview").map(|s| s != "0").unwrap_or(true);
                let proj = store.lock().unwrap_or_else(|e| e.into_inner()).project.clone();
                let mut fe = fonts_shared.lock().unwrap_or_else(|e| e.into_inner());
                match render_preview_frame_png_bytes(&proj, &mut fe, t, prev) {
                    Ok(bytes) => return send_bytes(req, 200, "image/png", bytes, "no-store"),
                    Err(e) => return send_text(req, 500, "application/json", &json!({ "ok": false, "error": e }).to_string()),
                }
            }
            _ => {}
        }

        // 2. Secure Project Media Streaming (auto-serves H.264 proxy for HEVC TikTok clips so <video> never shows black!)
        if let Some(raw_id) = path.strip_prefix("/api/media/") {
            let mid = percent_decode(raw_id);
            let media_info = {
                let st = store.lock().unwrap_or_else(|e| e.into_inner());
                st.project.media.iter().find(|m| m.id == mid).map(|m| (m.path.clone(), m.kind.clone()))
            };
            if let Some((mp, kind)) = media_info {
                let playable = ensure_web_preview_mp4(cache_dir, &mid, &mp, &kind);
                return serve_media_range(req, &playable);
            }
            return send_text(req, 404, "application/json", r#"{"ok":false,"error":"Media ID not in project"}"#);
        }

        // 3. Secure Registered Font Streaming for real browser @font-face rendering
        if let Some(raw_id) = path.strip_prefix("/api/font/") {
            let fid = percent_decode(raw_id);
            let fp_opt = {
                let fe = fonts_shared.lock().unwrap_or_else(|e| e.into_inner());
                fe.font_path(&fid).cloned()
            };
            if let Some(fp) = fp_opt {
                if let Ok(bytes) = fs::read(&fp) {
                    return send_bytes(req, 200, content_type_for_path(&fp), bytes, "public, max-age=86400");
                }
            }
            return send_text(req, 404, "application/json", r#"{"ok":false,"error":"Font not found"}"#);
        }

        // 4. Audio Waveform Peaks API
        if let Some(raw_id) = path.strip_prefix("/api/waveform/") {
            let mid = percent_decode(raw_id);
            let media_path = {
                let st = store.lock().unwrap_or_else(|e| e.into_inner());
                st.project.media.iter().find(|m| m.id == mid).map(|m| m.path.clone())
            };
            let out = if let Some(mp) = media_path {
                if let Some(wav) = ensure_cached_wav(cache_dir, &mid, &mp) {
                    let peaks = compute_wav_peaks(&wav, 140);
                    json!({ "ok": true, "peaks": peaks })
                } else {
                    json!({ "ok": false, "peaks": [] })
                }
            } else {
                json!({ "ok": false, "error": "Media not found" })
            };
            return send_text(req, 200, "application/json; charset=utf-8", &out.to_string());
        }
    }

    // 5. JSON API (bounded to 8 MB max body size!)
    let mut body_bytes = Vec::new();
    let _ = req.as_reader().take(MAX_JSON_BODY).read_to_end(&mut body_bytes);
    let body: Value = serde_json::from_slice(&body_bytes).unwrap_or(json!({}));

    let (status, resp_json) = handle_ipc_request(
        &method,
        &url,
        &body,
        store,
        builtin_fonts_dir,
        svn_fonts_dir,
        uploads_dir,
        cache_dir,
        repaint_ctx,
        fonts_shared,
    );

    if let Some(ref c) = *repaint_ctx.lock().unwrap_or_else(|e| e.into_inner()) {
        c.request_repaint();
    }

    send_text(req, status, "application/json; charset=utf-8", &resp_json.to_string());
}

#[allow(clippy::too_many_arguments)]
pub fn handle_ipc_request(
    method: &str,
    url: &str,
    body: &Value,
    store: &Arc<Mutex<ProjectStore>>,
    builtin_fonts_dir: &PathBuf,
    svn_fonts_dir: &PathBuf,
    uploads_dir: &PathBuf,
    cache_dir: &PathBuf,
    repaint_ctx: &Arc<Mutex<Option<egui::Context>>>,
    fonts_shared: &Arc<Mutex<FontEngine>>,
) -> (u16, Value) {
    let path = url.split('?').next().unwrap_or(url);
    match (method, path) {
        ("GET", "/api/health") => (200, json!({ "ok": true, "app": "VibeCut Hybrid Studio", "port": LIVE_API_PORT })),
        ("POST", "/api/ping") => {
            record_ping();
            (200, json!({ "ok": true }))
        }
        ("POST", "/api/window-closed") => {
            record_window_closed();
            (200, json!({ "ok": true }))
        }
        ("GET", "/api/project") => {
            let st = store.lock().unwrap_or_else(|e| e.into_inner());
            (200, json!({ "ok": true, "project": st.project, "revision": st.revision }))
        }
        ("GET", "/api/projects") => {
            let st = store.lock().unwrap_or_else(|e| e.into_inner());
            (200, json!({ "ok": true, "projects": st.list_projects() }))
        }
        ("GET", "/api/export/status") => {
            let st = store.lock().unwrap_or_else(|e| e.into_inner());
            (200, json!({
                "ok": true,
                "exportState": {
                    "running": st.export_state.running,
                    "progress": st.export_state.progress,
                    "total": st.export_state.total,
                    "status": st.export_state.status,
                    "lastOutput": st.export_state.last_output,
                    "error": st.export_state.error
                },
                "exportsDir": st.exports_dir.to_string_lossy(),
                "revision": st.revision
            }))
        }
        ("GET", "/api/drives") => {
            let st = store.lock().unwrap_or_else(|e| e.into_inner());
            (200, json!({
                "ok": true,
                "drives": list_available_drives(),
                "exportsDir": st.exports_dir.to_string_lossy()
            }))
        }
        ("GET", "/api/catalog") => {
            let fe = fonts_shared.lock().unwrap_or_else(|e| e.into_inner());
            let map_fonts = |list: &[crate::fonts::FontEntry]| -> Vec<Value> {
                list.iter().map(|f| json!({ "id": f.id, "label": f.label, "group": f.group })).collect()
            };
            let filters: Vec<Value> = VIDEO_FILTERS.iter().map(|f| json!({ "id": f.id, "name": f.name, "category": f.category })).collect();
            let tfx: Vec<Value> = TEXT_EFFECTS.iter().map(|f| json!({ "id": f.id, "name": f.name, "sample": f.sample })).collect();
            (200, json!({
                "ok": true,
                "fonts": {
                    "vietnamese": map_fonts(&fe.vietnamese),
                    "english": map_fonts(&fe.english),
                    "builtin": map_fonts(&fe.builtin),
                    "svn": map_fonts(&fe.svn),
                },
                "videoFilters": filters,
                "textEffects": tfx,
                "transitions": [
                    { "id": "none", "name": "Không" },
                    { "id": "fade", "name": "Mờ dần" },
                    { "id": "flash", "name": "Chớp sáng" },
                    { "id": "zoom_in", "name": "Phóng vào" },
                    { "id": "zoom_out", "name": "Thu ra" },
                    { "id": "slide_left", "name": "Trượt trái" },
                    { "id": "blur_in", "name": "Mờ → Rõ" }
                ],
                "audioFx": [
                    { "id": "normal", "name": "Gốc" },
                    { "id": "bass_boost", "name": "Tăng Bass" },
                    { "id": "slowed_reverb", "name": "Vang Reverb" },
                    { "id": "denoise", "name": "Lọc ồn" },
                    { "id": "telephone", "name": "Radio" },
                    { "id": "chipmunk", "name": "Cao (Sóc)" }
                ]
            }))
        }
        ("POST", "/api/project/replace") => {
            let Some(proj_val) = body.get("project") else {
                return (400, json!({ "ok": false, "error": "Missing project field" }));
            };
            match serde_json::from_value::<Project>(proj_val.clone()) {
                Ok(p) => {
                    let snap = body.get("snapshot").and_then(|v| v.as_bool()).unwrap_or(true);
                    let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
                    if snap { st.snapshot_undo(); }
                    st.project = p;
                    st.persist();
                    (200, json!({ "ok": true, "revision": st.revision }))
                }
                Err(e) => (400, json!({ "ok": false, "error": e.to_string() })),
            }
        }
        ("POST", "/api/camera/preset") => {
            let preset = body.get("preset").and_then(|v| v.as_str()).unwrap_or("beat_zoom_in");
            let at_time = body.get("atTime").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            st.snapshot_undo();
            let markers = st.project.markers.clone();
            let added = apply_camera_preset(&mut st.project.camera, preset, at_time, &markers);
            st.persist();
            (200, json!({ "ok": true, "added": added, "project": st.project, "revision": st.revision }))
        }
        ("POST", "/api/beats/detect") => {
            let (clip_info, media_path) = {
                let st = store.lock().unwrap_or_else(|e| e.into_inner());
                let a_opt = st.project.audio_track.first().cloned();
                if let Some(a) = a_opt {
                    let mp = st.project.media.iter().find(|m| m.id == a.media_id).map(|m| m.path.clone());
                    (Some((a.media_id, a.start, a.in_point, a.duration)), mp)
                } else {
                    (None, None)
                }
            };
            let (Some((mid, start, in_pt, dur)), Some(mp)) = (clip_info, media_path) else {
                return (400, json!({ "ok": false, "error": "Chưa có bản nhạc trên hàng A1 để bắt Beat" }));
            };
            match detect_beats_from_media(cache_dir, &mid, &mp, start, in_pt, dur) {
                Some(beats) if !beats.is_empty() => {
                    let cnt = beats.len();
                    let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
                    st.snapshot_undo();
                    st.project.markers = beats;
                    st.persist();
                    (200, json!({ "ok": true, "count": cnt, "project": st.project }))
                }
                _ => (400, json!({ "ok": false, "error": "Không tìm thấy nhịp Beat rõ ràng trong bản nhạc" })),
            }
        }
        ("POST", "/api/audio/extract") => {
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            match st.extract_audio_from_video(id) {
                Ok(aid) => (200, json!({ "ok": true, "audioId": aid, "project": st.project })),
                Err(e) => (400, json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "/api/dialog/import-media") => {
            let files = rfd::FileDialog::new()
                .add_filter("Media (Video & Audio)", &["mp4", "mov", "mkv", "webm", "mp3", "wav", "m4a", "aac", "flac"])
                .pick_files();
            let Some(paths) = files else {
                return (200, json!({ "ok": false, "cancelled": true }));
            };
            let mut items = Vec::new();
            for p in paths {
                if let Some(s) = p.to_str() {
                    items.push(probe_media(s));
                }
            }
            let added = items.len();
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            st.snapshot_undo();
            st.project.media.extend(items);
            st.persist();
            (200, json!({ "ok": true, "added": added, "project": st.project }))
        }
        ("POST", "/api/dialog/pick-export-dir") => {
            let cur = store.lock().unwrap_or_else(|e| e.into_inner()).exports_dir.clone();
            let picked = rfd::FileDialog::new().set_directory(&cur).pick_folder();
            let Some(dir) = picked else {
                return (200, json!({ "ok": false, "cancelled": true }));
            };
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            st.exports_dir = dir.clone();
            st.save_exports_dir_pref();
            (200, json!({ "ok": true, "exportsDir": dir.to_string_lossy() }))
        }
        ("POST", "/api/dialog/import-srt") => {
            let picked = rfd::FileDialog::new()
                .add_filter("Phụ đề SRT / LRC", &["srt", "lrc", "txt"])
                .pick_file();
            let Some(fp) = picked else {
                return (200, json!({ "ok": false, "cancelled": true }));
            };
            let Ok(raw) = fs::read_to_string(&fp) else {
                return (400, json!({ "ok": false, "error": "Không đọc được tệp phụ đề" }));
            };
            let cues = parse_srt_or_lrc(&raw);
            let cnt = cues.len();
            if cnt == 0 {
                return (400, json!({ "ok": false, "error": "Tệp không có câu SRT/LRC hợp lệ" }));
            }
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            st.snapshot_undo();
            st.project.lyrics_track = cues;
            st.persist();
            (200, json!({ "ok": true, "count": cnt, "project": st.project }))
        }
        ("POST", "/api/dialog/export-srt") => {
            let srt_text = {
                let st = store.lock().unwrap_or_else(|e| e.into_inner());
                export_srt(&st.project.lyrics_track)
            };
            let picked = rfd::FileDialog::new()
                .set_file_name("lyrics.srt")
                .add_filter("SubRip SRT", &["srt"])
                .save_file();
            let Some(fp) = picked else {
                return (200, json!({ "ok": false, "cancelled": true }));
            };
            match fs::write(&fp, srt_text) {
                Ok(()) => (200, json!({ "ok": true, "path": fp.to_string_lossy() })),
                Err(e) => (500, json!({ "ok": false, "error": e.to_string() })),
            }
        }
        ("POST", "/api/open-explorer") => {
            let target = {
                let st = store.lock().unwrap_or_else(|e| e.into_inner());
                st.export_state.last_output.clone().unwrap_or_else(|| st.exports_dir.to_string_lossy().to_string())
            };
            let p = Path::new(&target);
            if p.is_file() {
                let _ = hidden_cmd("explorer.exe").arg(format!("/select,{}", p.display())).spawn();
            } else if p.exists() {
                let _ = hidden_cmd("explorer.exe").arg(p).spawn();
            }
            (200, json!({ "ok": true }))
        }
        ("GET", "/api/update/status") => {
            let (updating, status) = self_update_status();
            (200, json!({ "ok": true, "updating": updating, "status": status }))
        }
        ("POST", "/api/self-update") => {
            let started = spawn_self_update(Arc::clone(store), Arc::clone(repaint_ctx));
            let (updating, status) = self_update_status();
            if started {
                (202, json!({ "ok": true, "updating": updating, "status": status }))
            } else {
                (200, json!({ "ok": false, "updating": updating, "error": "Đang tải bản cập nhật rồi, vui lòng đợi..." }))
            }
        }
        ("POST", "/api/project/load") => {
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            match st.load_project(id) {
                Ok(()) => (200, json!({ "ok": true, "project": st.project, "revision": st.revision })),
                Err(e) => (404, json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "/api/project/new") => {
            let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("New Project");
            let aspect = body.get("aspect").and_then(|v| v.as_str()).unwrap_or("4:3");
            let (w, h) = aspect_dims(aspect);
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            st.snapshot_undo();
            st.project = Project {
                id: uid("proj"),
                name: name.into(),
                settings: crate::model::ProjectSettings { width: w, height: h, fps: 30, aspect: aspect.into(), codec: None },
                media: vec![],
                video_track: vec![],
                audio_track: vec![],
                lyrics_track: vec![],
                markers: vec![],
                editor_mode: "capcut".into(),
                camera: CameraTrack::default(),
            };
            st.persist();
            st.set_toast(format!("MCP: Tạo dự án {}", name), true);
            (200, json!({ "ok": true, "project": st.project, "revision": st.revision }))
        }
        ("POST", "/api/undo") => {
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            let ok = st.undo();
            (200, json!({ "ok": ok, "project": st.project, "revision": st.revision }))
        }
        ("POST", "/api/redo") => {
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            let ok = st.redo();
            (200, json!({ "ok": ok, "project": st.project, "revision": st.revision }))
        }
        ("POST", "/api/media/import") => {
            let p = body.get("path").and_then(|v| v.as_str()).unwrap_or("");
            if p.is_empty() || !Path::new(p).exists() {
                return (400, json!({ "ok": false, "error": format!("File not found: {}", p) }));
            }
            let mut item = probe_media(p);
            if let Some(n) = body.get("name").and_then(|v| v.as_str()) {
                item.name = n.into();
            }
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            st.snapshot_undo();
            st.project.media.push(item.clone());
            st.persist();
            st.set_toast(format!("MCP: Nhập {}", item.name), true);
            (200, json!({ "ok": true, "media": item }))
        }
        ("POST", "/api/subtitles/import") => {
            let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let replace = body.get("replace").and_then(|v| v.as_bool()).unwrap_or(false);
            let cues = parse_srt_or_lrc(content);
            if cues.is_empty() {
                return (400, json!({ "ok": false, "error": "Không đọc được dòng SRT/LRC nào" }));
            }
            let cnt = cues.len();
            let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
            st.snapshot_undo();
            if replace {
                st.project.lyrics_track = cues;
            } else {
                st.project.lyrics_track.extend(cues);
            }
            st.persist();
            st.set_toast(format!("MCP: Nhập {} câu phụ đề", cnt), true);
            (200, json!({ "ok": true, "count": cnt }))
        }
        ("POST", "/api/preview-frame") => {
            let time = body.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let (proj, exports_dir) = {
                let st = store.lock().unwrap_or_else(|e| e.into_inner());
                (st.project.clone(), st.exports_dir.clone())
            };
            let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
            let out_png = exports_dir.join(format!("_preview_rust_{}.png", ts));
            let mut fonts = FontEngine::new(builtin_fonts_dir, svn_fonts_dir);
            match render_preview_frame_png(&proj, &mut fonts, time, &out_png) {
                Ok(()) => (200, json!({ "ok": true, "time": time, "pngPath": out_png.to_string_lossy() })),
                Err(e) => (500, json!({ "ok": false, "error": e })),
            }
        }
        ("GET", "/api/adb/videos") => match adb_list_phone_videos(15) {
            Ok(vids) => {
                let list: Vec<Value> = vids
                    .iter()
                    .map(|v| json!({ "name": v.name, "remotePath": v.remote_path, "durationSec": v.duration_sec, "sizeMB": v.size_mb }))
                    .collect();
                (200, json!({ "ok": true, "videos": list }))
            }
            Err(e) => (400, json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/adb/pull") => {
            let rp = body.get("remotePath").and_then(|v| v.as_str()).unwrap_or("");
            match adb_pull_phone_video(rp, uploads_dir) {
                Ok(item) => {
                    let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
                    st.snapshot_undo();
                    st.project.media.push(item.clone());
                    st.persist();
                    st.set_toast(format!("MCP: Lấy từ điện thoại {}", item.name), true);
                    (200, json!({ "ok": true, "media": item }))
                }
                Err(e) => (400, json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "/api/export") => {
            let out_name = body.get("outputName").and_then(|v| v.as_str()).unwrap_or("VibeCut_Rust").to_string();
            let out_dir = body.get("outputDir").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()).map(PathBuf::from);
            let target_res = body.get("resolution").and_then(|v| v.as_u64()).map(|n| n as u32).unwrap_or_else(|| {
                match body.get("quality").and_then(|v| v.as_str()).unwrap_or("1080p").to_lowercase().as_str() {
                    "4k" | "2160p" => 2160,
                    "2k" | "1440p" => 1440,
                    "720p" => 720,
                    _ => 1080,
                }
            });
            let fps = body.get("fps").and_then(|v| v.as_u64()).unwrap_or(60) as u32;
            let bitrate_mbps = body.get("bitrateMbps").and_then(|v| v.as_f64()).unwrap_or(12.0) as f32;
            let codec = body.get("codec").and_then(|v| v.as_str()).unwrap_or("h264").to_string();
            let smart_vbr = body.get("smartVbr").and_then(|v| v.as_bool()).unwrap_or(true);
            match spawn_export_job(
                Arc::clone(store),
                builtin_fonts_dir.clone(),
                svn_fonts_dir.clone(),
                out_name,
                out_dir,
                target_res,
                fps,
                bitrate_mbps,
                codec,
                smart_vbr,
                Arc::clone(repaint_ctx),
            ) {
                Ok(p) => (202, json!({ "ok": true, "started": true, "outputPath": p.to_string_lossy() })),
                Err(e) => (400, json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "/api/action") => {
            let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("");
            let payload = body.get("payload").unwrap_or(&Value::Null);
            handle_action(action, payload, store)
        }
        _ => (404, json!({ "ok": false, "error": format!("Not found: {} {}", method, path) })),
    }
}

fn handle_action(action: &str, payload: &Value, store: &Arc<Mutex<ProjectStore>>) -> (u16, Value) {
    let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
    match action {
        "set_settings" => {
            st.snapshot_undo();
            if let Some(n) = payload.get("name").and_then(|v| v.as_str()) { st.project.name = n.into(); }
            if let Some(a) = payload.get("aspect").and_then(|v| v.as_str()) {
                let (w, h) = aspect_dims(a);
                st.project.settings.aspect = a.into();
                st.project.settings.width = w;
                st.project.settings.height = h;
            }
            if let Some(w) = payload.get("width").and_then(|v| v.as_u64()) { st.project.settings.width = w as u32; }
            if let Some(h) = payload.get("height").and_then(|v| v.as_u64()) { st.project.settings.height = h as u32; }
            if let Some(f) = payload.get("fps").and_then(|v| v.as_u64()) { st.project.settings.fps = f as u32; }
            st.persist();
            st.set_toast("MCP: Cập nhật cài đặt", true);
            (200, json!({ "ok": true, "result": st.project.settings }))
        }
        "set_camera_keyframe" => {
            let kf = CameraKeyframe {
                time: payload.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0),
                x: payload.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                y: payload.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0),
                z: payload.get("z").and_then(|v| v.as_f64()).unwrap_or(1.0),
                rotation: payload.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0),
                bezier: payload
                    .get("bezier")
                    .and_then(|v| v.as_array())
                    .filter(|a| a.len() == 4)
                    .map(|a| [
                        a[0].as_f64().unwrap_or(0.25),
                        a[1].as_f64().unwrap_or(0.1),
                        a[2].as_f64().unwrap_or(0.25),
                        a[3].as_f64().unwrap_or(1.0),
                    ])
                    .unwrap_or([0.16, 1.0, 0.30, 1.0]),
            };
            st.snapshot_undo();
            upsert_camera_keyframe(&mut st.project.camera, kf.clone());
            st.persist();
            (200, json!({ "ok": true, "keyframe": kf }))
        }
        "camera_preset" => {
            let preset = payload.get("preset").and_then(|v| v.as_str()).unwrap_or("beat_zoom_in");
            let at = payload.get("atTime").and_then(|v| v.as_f64()).unwrap_or(0.0);
            st.snapshot_undo();
            let markers = st.project.markers.clone();
            let added = apply_camera_preset(&mut st.project.camera, preset, at, &markers);
            st.persist();
            (200, json!({ "ok": true, "added": added }))
        }
        "add_video_clip" => {
            let mid = payload.get("mediaId").and_then(|v| v.as_str()).unwrap_or("");
            let Some(m) = st.project.media.iter().find(|x| x.id == mid).cloned() else {
                return (400, json!({ "ok": false, "error": "Media not found" }));
            };
            st.snapshot_undo();
            let def_start = st.project.video_track.iter().fold(0.0_f64, |acc, c| acc.max(c.start + c.duration));
            let clip = VideoClip {
                id: uid("v"),
                media_id: m.id,
                label: payload.get("label").and_then(|v| v.as_str()).unwrap_or(&m.name).into(),
                start: payload.get("start").and_then(|v| v.as_f64()).unwrap_or(def_start),
                duration: payload.get("duration").and_then(|v| v.as_f64()).unwrap_or(m.duration.min(10.0).max(1.0)),
                in_point: payload.get("inPoint").and_then(|v| v.as_f64()).unwrap_or(0.0),
                speed: payload.get("speed").and_then(|v| v.as_f64()).unwrap_or(1.0),
                volume: payload.get("volume").and_then(|v| v.as_f64()).unwrap_or(0.0),
                muted: payload.get("muted").and_then(|v| v.as_bool()).unwrap_or(true),
                brightness: payload.get("brightness").and_then(|v| v.as_f64()).unwrap_or(-0.05),
                contrast: payload.get("contrast").and_then(|v| v.as_f64()).unwrap_or(1.08),
                saturation: payload.get("saturation").and_then(|v| v.as_f64()).unwrap_or(0.95),
                vignette: payload.get("vignette").and_then(|v| v.as_f64()).unwrap_or(0.8),
                blur: 0.0,
                rgb_glitch: 0.0,
                flip_h: false,
                flip_v: false,
                reverse: false,
                freeze: false,
                blend_mode: "normal".into(),
                transition_in: payload.get("transitionIn").and_then(|v| v.as_str()).unwrap_or("none").into(),
                transition_dur: payload.get("transitionDur").and_then(|v| v.as_f64()).unwrap_or(0.35),
                filter: payload.get("filter").and_then(|v| v.as_str()).unwrap_or("none").into(),
                filter_intensity: payload.get("filterIntensity").and_then(|v| v.as_f64()).unwrap_or(0.85),
                layer: 0,
                keyframes: vec![],
            };
            st.project.video_track.push(clip.clone());
            st.persist();
            st.set_toast(format!("MCP: Thêm video {}", clip.label), true);
            (200, json!({ "ok": true, "result": clip }))
        }
        "add_audio_clip" => {
            let mid = payload.get("mediaId").and_then(|v| v.as_str()).unwrap_or("");
            let Some(m) = st.project.media.iter().find(|x| x.id == mid).cloned() else {
                return (400, json!({ "ok": false, "error": "Media not found" }));
            };
            st.snapshot_undo();
            let clip = AudioClip {
                id: uid("a"),
                media_id: m.id,
                label: payload.get("label").and_then(|v| v.as_str()).unwrap_or(&m.name).into(),
                start: payload.get("start").and_then(|v| v.as_f64()).unwrap_or(0.0),
                duration: payload.get("duration").and_then(|v| v.as_f64()).unwrap_or(m.duration.max(1.0)),
                in_point: payload.get("inPoint").and_then(|v| v.as_f64()).unwrap_or(0.0),
                volume: payload.get("volume").and_then(|v| v.as_f64()).unwrap_or(1.0),
                fade_in: payload.get("fadeIn").and_then(|v| v.as_f64()).unwrap_or(0.0),
                fade_out: payload.get("fadeOut").and_then(|v| v.as_f64()).unwrap_or(0.4),
                audio_fx: payload.get("audioFx").and_then(|v| v.as_str()).unwrap_or("normal").into(),
                layer: 0,
            };
            st.project.audio_track.push(clip.clone());
            st.persist();
            st.set_toast(format!("MCP: Thêm audio {}", clip.label), true);
            (200, json!({ "ok": true, "result": clip }))
        }
        "split_video_clip" | "split_item" => {
            let id = payload.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let at = payload.get("atTime").and_then(|v| v.as_f64()).unwrap_or(0.0);
            match st.split_item(id, at) {
                Ok((_, rid)) => (200, json!({ "ok": true, "result": { "rightId": rid } })),
                Err(e) => (400, json!({ "ok": false, "error": e })),
            }
        }
        "duplicate_item" => {
            let id = payload.get("id").and_then(|v| v.as_str()).unwrap_or("");
            match st.duplicate_item(id) {
                Ok((_, nid)) => (200, json!({ "ok": true, "result": { "id": nid } })),
                Err(e) => (400, json!({ "ok": false, "error": e })),
            }
        }
        "freeze_frame" => {
            let id = payload.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let at = payload.get("atTime").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let hold = payload.get("holdDuration").and_then(|v| v.as_f64()).unwrap_or(2.0);
            match st.freeze_frame(id, at, hold) {
                Ok(nid) => (200, json!({ "ok": true, "result": { "id": nid } })),
                Err(e) => (400, json!({ "ok": false, "error": e })),
            }
        }
        "set_animation" => {
            let id = payload.get("itemId").and_then(|v| v.as_str()).unwrap_or("");
            if !st.project.lyrics_track.iter().any(|c| c.id == id) {
                return (400, json!({ "ok": false, "error": "Lyric item not found" }));
            }
            st.snapshot_undo();
            let Some(cue) = st.project.lyrics_track.iter_mut().find(|c| c.id == id) else {
                return (400, json!({ "ok": false, "error": "Lyric item not found" }));
            };
            if let Some(v) = payload.get("animIn").and_then(|x| x.as_str()) { cue.anim_in = v.into(); }
            if let Some(v) = payload.get("animOut").and_then(|x| x.as_str()) { cue.anim_out = v.into(); }
            if let Some(v) = payload.get("animLoop").and_then(|x| x.as_str()) { cue.anim_loop = v.into(); }
            if let Some(v) = payload.get("animInDur").and_then(|x| x.as_f64()) { cue.anim_in_dur = v; }
            if let Some(v) = payload.get("animOutDur").and_then(|x| x.as_f64()) { cue.anim_out_dur = v; }
            let out = cue.clone();
            st.persist();
            st.set_toast(format!("MCP: Hoạt ảnh {} / {}", out.anim_in, out.anim_loop), true);
            (200, json!({ "ok": true, "result": out }))
        }
        "set_keyframe" => {
            let id = payload.get("itemId").and_then(|v| v.as_str()).unwrap_or("");
            let t = payload.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0);
            let kf = Keyframe {
                time: (t * 1000.0).round() / 1000.0,
                x: payload.get("x").and_then(|v| v.as_f64()),
                y: payload.get("y").and_then(|v| v.as_f64()),
                scale: payload.get("scale").and_then(|v| v.as_f64()),
                rotation: payload.get("rotation").and_then(|v| v.as_f64()),
                opacity: payload.get("opacity").and_then(|v| v.as_f64()),
                glow: payload.get("glow").and_then(|v| v.as_f64()),
                easing: payload.get("easing").and_then(|v| v.as_str()).map(|s| s.into()),
            };
            st.snapshot_undo();
            let kfs_opt = if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == id) {
                Some(&mut c.keyframes)
            } else if let Some(c) = st.project.video_track.iter_mut().find(|x| x.id == id) {
                Some(&mut c.keyframes)
            } else {
                None
            };
            let Some(kfs) = kfs_opt else {
                return (400, json!({ "ok": false, "error": "Item not found" }));
            };
            if let Some(ex) = kfs.iter_mut().find(|k| (k.time - kf.time).abs() < 0.03) {
                if kf.x.is_some() { ex.x = kf.x; }
                if kf.y.is_some() { ex.y = kf.y; }
                if kf.scale.is_some() { ex.scale = kf.scale; }
                if kf.rotation.is_some() { ex.rotation = kf.rotation; }
                if kf.opacity.is_some() { ex.opacity = kf.opacity; }
                if kf.glow.is_some() { ex.glow = kf.glow; }
                if kf.easing.is_some() { ex.easing = kf.easing; }
            } else {
                kfs.push(kf);
                kfs.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
            }
            st.persist();
            st.set_toast(format!("MCP: Keyframe @ {:.2}s", t), true);
            (200, json!({ "ok": true }))
        }
        "delete_keyframe" => {
            let id = payload.get("itemId").and_then(|v| v.as_str()).unwrap_or("");
            let t = payload.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0);
            st.snapshot_undo();
            if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == id) {
                c.keyframes.retain(|k| (k.time - t).abs() >= 0.03);
            } else if let Some(c) = st.project.video_track.iter_mut().find(|x| x.id == id) {
                c.keyframes.retain(|k| (k.time - t).abs() >= 0.03);
            }
            st.persist();
            (200, json!({ "ok": true }))
        }
        "add_lyric_cue" => {
            let mut val = payload.clone();
            if val.get("id").is_none() { val["id"] = json!(uid("l")); }
            if val.get("tokens").is_none() { val["tokens"] = json!([default_token("Lời mới", 0.0)]); }
            match serde_json::from_value::<LyricCue>(val) {
                Ok(mut cue) => {
                    if cue.label.is_empty() {
                        cue.label = cue.tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
                    }
                    st.snapshot_undo();
                    st.project.lyrics_track.push(cue.clone());
                    st.persist();
                    st.set_toast(format!("MCP: Thêm lời {}", cue.label), true);
                    (200, json!({ "ok": true, "result": cue }))
                }
                Err(e) => (400, json!({ "ok": false, "error": e.to_string() })),
            }
        }
        "set_lyrics_batch" => {
            let Some(arr) = payload.get("cues").and_then(|v| v.as_array()) else {
                return (400, json!({ "ok": false, "error": "Missing cues array" }));
            };
            let mut cues = Vec::new();
            for item in arr {
                let mut v = item.clone();
                if v.get("id").is_none() { v["id"] = json!(uid("l")); }
                if let Ok(mut c) = serde_json::from_value::<LyricCue>(v) {
                    if c.label.is_empty() {
                        c.label = c.tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
                    }
                    cues.push(c);
                }
            }
            let cnt = cues.len();
            st.snapshot_undo();
            st.project.lyrics_track = cues;
            st.persist();
            st.set_toast(format!("MCP: Cập nhật {} câu lyrics", cnt), true);
            (200, json!({ "ok": true, "count": cnt }))
        }
        "delete_item" => {
            let id = payload.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let ok = st.delete_item(id);
            (200, json!({ "ok": ok }))
        }
        _ => (400, json!({ "ok": false, "error": format!("Unknown action: {}", action) })),
    }
}

/// Built-in MCP stdio server (`VibeCut.exe --mcp`) — zero Node.js needed!
pub fn run_mcp_stdio(
    projects_dir: PathBuf,
    exports_dir: PathBuf,
    builtin_fonts_dir: PathBuf,
    svn_fonts_dir: PathBuf,
    uploads_dir: PathBuf,
    cache_dir: PathBuf,
) {
    let store = Arc::new(Mutex::new(ProjectStore::new(projects_dir, exports_dir)));
    let dummy_ctx = Arc::new(Mutex::new(None));
    let fonts_shared = Arc::new(Mutex::new(FontEngine::new(&builtin_fonts_dir, &svn_fonts_dir)));
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    let tools = json!([
        { "name": "get_project_state", "description": "Read the VibeCut Rust project state.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "preview_frame", "description": "Render a single composite PNG frame at timestamp (sec) in native Rust.", "inputSchema": { "type": "object", "required": ["time"], "properties": { "time": { "type": "number" } } } },
        { "name": "set_camera_keyframe", "description": "Add or update an Alight Motion 2.5D Camera keyframe (time, x, y, z, rotation, bezier).", "inputSchema": { "type": "object", "required": ["time"], "properties": { "time": { "type": "number" }, "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" }, "rotation": { "type": "number" } } } },
        { "name": "camera_preset", "description": "Apply a 1-click Alight Motion 2.5D Camera preset (beat_zoom_in, zoom_out_reveal, pull_far, pan_left_right, pan_right_left, pan_up_down, dutch_beat, handheld_float, auto_beat_cam).", "inputSchema": { "type": "object", "required": ["preset"], "properties": { "preset": { "type": "string" }, "atTime": { "type": "number" } } } },
        { "name": "set_animation", "description": "Set In/Out/Loop animations on a Lyric cue.", "inputSchema": { "type": "object", "required": ["itemId"], "properties": { "itemId": { "type": "string" }, "animIn": { "type": "string" }, "animOut": { "type": "string" }, "animLoop": { "type": "string" } } } },
        { "name": "split_video_clip", "description": "Split any Video, Lyric, or Audio item at timestamp.", "inputSchema": { "type": "object", "required": ["id", "atTime"], "properties": { "id": { "type": "string" }, "atTime": { "type": "number" } } } },
        { "name": "duplicate_item", "description": "Duplicate any timeline item.", "inputSchema": { "type": "object", "required": ["id"], "properties": { "id": { "type": "string" } } } },
        { "name": "freeze_frame", "description": "Create a Freeze Frame from a video clip.", "inputSchema": { "type": "object", "required": ["id", "atTime"], "properties": { "id": { "type": "string" }, "atTime": { "type": "number" }, "holdDuration": { "type": "number" } } } },
        { "name": "import_subtitles", "description": "Import SRT or LRC subtitles into lyricsTrack.", "inputSchema": { "type": "object", "required": ["content"], "properties": { "content": { "type": "string" }, "replace": { "type": "boolean" } } } },
        { "name": "set_keyframe", "description": "Add/update keyframe on a Video or Lyric item.", "inputSchema": { "type": "object", "required": ["itemId", "time"], "properties": { "itemId": { "type": "string" }, "time": { "type": "number" }, "x": { "type": "number" }, "y": { "type": "number" }, "scale": { "type": "number" }, "rotation": { "type": "number" }, "opacity": { "type": "number" }, "glow": { "type": "number" } } } },
        { "name": "project_list", "description": "List saved projects.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "project_open", "description": "Open a saved project by id.", "inputSchema": { "type": "object", "required": ["id"], "properties": { "id": { "type": "string" } } } },
        { "name": "edit_undo", "description": "Undo last edit.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "edit_redo", "description": "Redo last undone edit.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "export_video", "description": "Export MP4 (720p/1080p/4k, 30/60fps, h264/hevc).", "inputSchema": { "type": "object", "properties": { "outputName": { "type": "string" }, "quality": { "type": "string" }, "fps": { "type": "number" }, "codec": { "type": "string" } } } }
    ]);

    for line in stdin.lock().lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() { continue; }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else { continue; };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").unwrap_or(&Value::Null);

        let result = match method {
            "initialize" => json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "vibecut-rust", "version": "2.0.0" }
            }),
            "tools/list" => json!({ "tools": tools }),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let (m, ep, b) = match name {
                    "get_project_state" => ("GET", "/api/project", json!({})),
                    "preview_frame" => ("POST", "/api/preview-frame", args),
                    "import_subtitles" => ("POST", "/api/subtitles/import", args),
                    "project_list" => ("GET", "/api/projects", json!({})),
                    "project_open" => ("POST", "/api/project/load", args),
                    "edit_undo" => ("POST", "/api/undo", json!({})),
                    "edit_redo" => ("POST", "/api/redo", json!({})),
                    "export_video" => ("POST", "/api/export", args),
                    other => ("POST", "/api/action", json!({ "action": other, "payload": args })),
                };
                let out = try_forward_to_live_window(m, ep, &b).unwrap_or_else(|| {
                    let (_, local_out) = handle_ipc_request(
                        m, ep, &b, &store, &builtin_fonts_dir, &svn_fonts_dir, &uploads_dir, &cache_dir, &dummy_ctx, &fonts_shared,
                    );
                    local_out
                });
                json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&out).unwrap_or_default() }] })
            }
            _ => continue,
        };

        if let Some(req_id) = id {
            let msg = json!({ "jsonrpc": "2.0", "id": req_id, "result": result });
            let _ = writeln!(stdout, "{}", msg);
            let _ = stdout.flush();
        }
    }
}

fn try_forward_to_live_window(method: &str, path: &str, body: &Value) -> Option<Value> {
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;

    let addr: SocketAddr = format!("127.0.0.1:{}", LIVE_API_PORT).parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(120)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let body_bytes = if method == "GET" { String::new() } else { body.to_string() };
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method, path, LIVE_API_PORT, body_bytes.len(), body_bytes
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut resp = String::new();
    stream.read_to_string(&mut resp).ok()?;
    let (_, json_part) = resp.split_once("\r\n\r\n")?;
    serde_json::from_str(json_part).ok()
}
