use crate::fonts::FontEngine;
use crate::media::{adb_list_phone_videos, adb_pull_phone_video, probe_media, render_preview_frame_png, spawn_export_job};
use crate::model::{
    aspect_dims, default_token, parse_srt_or_lrc, uid, AudioClip, Keyframe, LyricCue, Project, ProjectStore, VideoClip,
};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

pub const LIVE_API_PORT: u16 = 4319;

/// Start embedded HTTP co-editing server inside VibeCut.exe so MCP edits update the live GPU window immediately!
pub fn start_live_ipc_server(
    store: Arc<Mutex<ProjectStore>>,
    builtin_fonts_dir: PathBuf,
    svn_fonts_dir: PathBuf,
    uploads_dir: PathBuf,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
) {
    thread::spawn(move || {
        let addr = format!("127.0.0.1:{}", LIVE_API_PORT);
        let Ok(server) = tiny_http::Server::http(&addr) else {
            return;
        };
        for mut req in server.incoming_requests() {
            let url = req.url().to_string();
            let method = req.method().as_str().to_uppercase();
            let mut body_str = String::new();
            let _ = req.as_reader().read_to_string(&mut body_str);
            let body: Value = serde_json::from_str(&body_str).unwrap_or(json!({}));

            let (status, resp_json) = handle_ipc_request(
                &method,
                &url,
                &body,
                &store,
                &builtin_fonts_dir,
                &svn_fonts_dir,
                &uploads_dir,
                &repaint_ctx,
            );

            if let Some(ref c) = *repaint_ctx.lock().unwrap() {
                c.request_repaint();
            }

            let resp = tiny_http::Response::from_string(resp_json.to_string())
                .with_status_code(status)
                .with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap(),
                );
            let _ = req.respond(resp);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn handle_ipc_request(
    method: &str,
    url: &str,
    body: &Value,
    store: &Arc<Mutex<ProjectStore>>,
    builtin_fonts_dir: &PathBuf,
    svn_fonts_dir: &PathBuf,
    uploads_dir: &PathBuf,
    repaint_ctx: &Arc<Mutex<Option<egui::Context>>>,
) -> (u16, Value) {
    let path = url.split('?').next().unwrap_or(url);
    match (method, path) {
        ("GET", "/api/health") => (200, json!({ "ok": true, "app": "VibeCut Rust GPU", "port": LIVE_API_PORT })),
        ("GET", "/api/project") => {
            let st = store.lock().unwrap();
            (200, json!({ "ok": true, "project": st.project }))
        }
        ("GET", "/api/projects") => {
            let st = store.lock().unwrap();
            (200, json!({ "ok": true, "projects": st.list_projects() }))
        }
        ("POST", "/api/project/load") => {
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let mut st = store.lock().unwrap();
            match st.load_project(id) {
                Ok(()) => (200, json!({ "ok": true, "project": st.project })),
                Err(e) => (404, json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "/api/project/new") => {
            let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("New Project");
            let aspect = body.get("aspect").and_then(|v| v.as_str()).unwrap_or("4:3");
            let (w, h) = aspect_dims(aspect);
            let mut st = store.lock().unwrap();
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
            };
            st.persist();
            st.set_toast(format!("MCP: Tạo dự án {}", name), true);
            (200, json!({ "ok": true, "project": st.project }))
        }
        ("POST", "/api/undo") => {
            let mut st = store.lock().unwrap();
            let ok = st.undo();
            (200, json!({ "ok": ok, "project": st.project }))
        }
        ("POST", "/api/redo") => {
            let mut st = store.lock().unwrap();
            let ok = st.redo();
            (200, json!({ "ok": ok, "project": st.project }))
        }
        ("POST", "/api/media/import") => {
            let p = body.get("path").and_then(|v| v.as_str()).unwrap_or("");
            if p.is_empty() || !std::path::Path::new(p).exists() {
                return (400, json!({ "ok": false, "error": format!("File not found: {}", p) }));
            }
            let mut item = probe_media(p);
            if let Some(n) = body.get("name").and_then(|v| v.as_str()) {
                item.name = n.into();
            }
            let mut st = store.lock().unwrap();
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
            let mut st = store.lock().unwrap();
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
                let st = store.lock().unwrap();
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
        ("GET", "/api/adb/videos") => {
            match adb_list_phone_videos(15) {
                Ok(vids) => {
                    let list: Vec<Value> = vids.iter().map(|v| json!({
                        "name": v.name, "remotePath": v.remote_path, "durationSec": v.duration_sec, "sizeMB": v.size_mb
                    })).collect();
                    (200, json!({ "ok": true, "videos": list }))
                }
                Err(e) => (400, json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "/api/adb/pull") => {
            let rp = body.get("remotePath").and_then(|v| v.as_str()).unwrap_or("");
            match adb_pull_phone_video(rp, uploads_dir) {
                Ok(item) => {
                    let mut st = store.lock().unwrap();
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
    let mut st = store.lock().unwrap();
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
            if val.get("id").is_none() {
                val["id"] = json!(uid("l"));
            }
            if val.get("tokens").is_none() {
                val["tokens"] = json!([default_token("Lời mới", 0.0)]);
            }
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
) {
    let store = Arc::new(Mutex::new(ProjectStore::new(projects_dir, exports_dir)));
    let dummy_ctx = Arc::new(Mutex::new(None));
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    let tools = json!([
        { "name": "get_project_state", "description": "Read the VibeCut Rust project state.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "preview_frame", "description": "Render a single composite PNG frame at timestamp (sec) in native Rust.", "inputSchema": { "type": "object", "required": ["time"], "properties": { "time": { "type": "number" } } } },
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
                "serverInfo": { "name": "vibecut-rust", "version": "1.0.0" }
            }),
            "tools/list" => json!({ "tools": tools }),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                // Route directly to local handler (or live window if running)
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
                    let (_, local_out) = handle_ipc_request(m, ep, &b, &store, &builtin_fonts_dir, &svn_fonts_dir, &uploads_dir, &dummy_ctx);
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

/// Forward an MCP tool call to the running VibeCut GUI window if its live IPC server is reachable.
fn try_forward_to_live_window(method: &str, path: &str, body: &Value) -> Option<Value> {
    use std::io::Read;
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
