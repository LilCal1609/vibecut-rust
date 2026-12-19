use crate::fonts::FontEngine;
use crate::model::{eval_camera, eval_keyframes, preview_dims, EvalCamera, ExportProgress, MediaItem, Project, ProjectStore, VideoClip};
use rodio::{OutputStream, OutputStreamHandle, Sink};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

static HW_H264_ENC: OnceLock<(&'static str, &'static str)> = OnceLock::new();
static HW_HEVC_ENC: OnceLock<(&'static str, &'static str)> = OnceLock::new();

/// List available filesystem drive roots on Windows (e.g. ["C:\\", "D:\\", "E:\\"]).
pub fn list_available_drives() -> Vec<String> {
    #[cfg(windows)]
    {
        let mut drives = Vec::new();
        for b in b'A'..=b'Z' {
            let root = format!("{}:\\", b as char);
            if Path::new(&root).exists() {
                drives.push(root);
            }
        }
        drives
    }
    #[cfg(not(windows))]
    {
        vec!["/".into()]
    }
}

fn probe_encoder_works(ff: &str, enc: &str) -> bool {
    hidden_cmd(ff)
        .args([
            "-hide_banner", "-loglevel", "error",
            "-f", "lavfi", "-i", "color=c=black:s=256x256:d=0.05",
            "-frames:v", "2",
            "-pix_fmt", "nv12",
            "-c:v", enc,
            "-f", "null", "-",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Auto-detect fastest working GPU hardware encoder (NVENC -> QSV -> AMF -> CPU fallback), cached per session.
pub fn detect_hw_encoder(ff: &str, codec: &str) -> (&'static str, &'static str) {
    if codec == "hevc" {
        *HW_HEVC_ENC.get_or_init(|| {
            for (enc, tag) in [("hevc_nvenc", "GPU NVENC"), ("hevc_qsv", "GPU QSV"), ("hevc_amf", "GPU AMF")] {
                if probe_encoder_works(ff, enc) {
                    return (enc, tag);
                }
            }
            ("libx265", "CPU x265")
        })
    } else {
        *HW_H264_ENC.get_or_init(|| {
            for (enc, tag) in [("h264_nvenc", "GPU NVENC"), ("h264_qsv", "GPU QSV"), ("h264_amf", "GPU AMF")] {
                if probe_encoder_works(ff, enc) {
                    return (enc, tag);
                }
            }
            ("libx264", "CPU x264")
        })
    }
}

pub fn build_encoder_args(
    vcodec: &str,
    w: usize,
    h: usize,
    fps: u32,
    bitrate_mbps: f32,
    smart_vbr: bool,
    total_dur: f64,
    audio_path: Option<&Path>,
    out_path: &Path,
) -> Vec<String> {
    let bv = format!("{}k", (bitrate_mbps * 1000.0).round() as u32);
    let maxr_fixed = format!("{}k", (bitrate_mbps * 1250.0).round() as u32);
    let bufsz = format!("{}k", (bitrate_mbps * 2000.0).round() as u32);
    let is_hevc = vcodec.contains("hevc") || vcodec.contains("265");
    let is_hw = vcodec.ends_with("_nvenc") || vcodec.ends_with("_qsv") || vcodec.ends_with("_amf");

    let mut args: Vec<String> = vec![
        "-loglevel".into(), "error".into(), "-y".into(),
        "-f".into(), "rawvideo".into(), "-pix_fmt".into(), "rgba".into(),
        "-s".into(), format!("{}x{}", w, h),
        "-r".into(), fps.to_string(),
        "-i".into(), "pipe:0".into(),
    ];
    if let Some(ap) = audio_path {
        args.extend(["-i".into(), ap.to_string_lossy().to_string()]);
    }
    args.extend(["-map".into(), "0:v:0".into()]);
    if audio_path.is_some() {
        args.extend(["-map".into(), "1:a:0".into(), "-c:a".into(), "copy".into()]);
    }

    args.extend(["-c:v".into(), vcodec.into()]);
    if is_hw {
        args.extend(["-pix_fmt".into(), "nv12".into()]);
    } else {
        args.extend(["-pix_fmt".into(), "yuv420p".into()]);
    }

    match vcodec {
        "h264_qsv" | "hevc_qsv" => {
            args.extend(["-preset".into(), "veryfast".into()]);
            if smart_vbr {
                let q = if is_hevc { "24" } else { "22" };
                args.extend(["-global_quality".into(), q.into(), "-maxrate".into(), bv, "-bufsize".into(), bufsz]);
            } else {
                args.extend(["-b:v".into(), bv, "-maxrate".into(), maxr_fixed, "-bufsize".into(), bufsz]);
            }
        }
        "h264_nvenc" | "hevc_nvenc" => {
            args.extend(["-preset".into(), "p4".into()]);
            if smart_vbr {
                let cq = if is_hevc { "24" } else { "22" };
                args.extend(["-rc".into(), "vbr".into(), "-cq".into(), cq.into(), "-b:v".into(), "0".into(), "-maxrate".into(), bv, "-bufsize".into(), bufsz]);
            } else {
                args.extend(["-b:v".into(), bv, "-maxrate".into(), maxr_fixed, "-bufsize".into(), bufsz]);
            }
        }
        "h264_amf" | "hevc_amf" => {
            args.extend(["-quality".into(), "speed".into()]);
            if smart_vbr {
                let qp = if is_hevc { "24" } else { "22" };
                args.extend(["-rc".into(), "cqp".into(), "-qp_i".into(), qp.into(), "-qp_p".into(), qp.into()]);
            } else {
                args.extend(["-b:v".into(), bv, "-maxrate".into(), maxr_fixed, "-bufsize".into(), bufsz]);
            }
        }
        _ => {
            // Software libx264 / libx265
            args.extend(["-preset".into(), "veryfast".into()]);
            if smart_vbr {
                let crf = if is_hevc { "24" } else { "21" };
                args.extend(["-crf".into(), crf.into(), "-maxrate".into(), bv, "-bufsize".into(), bufsz]);
            } else {
                args.extend(["-b:v".into(), bv, "-maxrate".into(), maxr_fixed, "-bufsize".into(), bufsz]);
            }
        }
    }

    if is_hevc {
        args.extend(["-tag:v".into(), "hvc1".into()]);
    }
    args.extend([
        "-movflags".into(), "+faststart".into(),
        "-t".into(), format!("{:.3}", total_dur),
        out_path.to_string_lossy().to_string(),
    ]);
    args
}

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn hidden_cmd(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn find_winget_ffmpeg_tool(exe_name: &str) -> Option<String> {
    let local_app = std::env::var("LOCALAPPDATA").ok()?;
    let pkg_root = PathBuf::from(local_app).join("Microsoft").join("WinGet").join("Packages");
    let entries = fs::read_dir(pkg_root).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("Gyan.FFmpeg") {
            continue;
        }
        if let Ok(sub) = fs::read_dir(entry.path()) {
            for s in sub.flatten() {
                let cand = s.path().join("bin").join(exe_name);
                if cand.exists() {
                    return Some(cand.to_string_lossy().to_string());
                }
            }
        }
    }
    None
}

static FFMPEG_PATH: OnceLock<String> = OnceLock::new();
static FFPROBE_PATH: OnceLock<String> = OnceLock::new();

pub fn ffmpeg_bin() -> String {
    FFMPEG_PATH.get_or_init(|| {
        if hidden_cmd("ffmpeg").arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok() {
            return "ffmpeg".into();
        }
        find_winget_ffmpeg_tool("ffmpeg.exe").unwrap_or_else(|| "ffmpeg".into())
    }).clone()
}

pub fn ffprobe_bin() -> String {
    FFPROBE_PATH.get_or_init(|| {
        if hidden_cmd("ffprobe").arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok() {
            return "ffprobe".into();
        }
        find_winget_ffmpeg_tool("ffprobe.exe").unwrap_or_else(|| "ffprobe".into())
    }).clone()
}

pub fn adb_bin() -> PathBuf {
    let user = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    PathBuf::from(user).join(".local").join("platform-tools").join("adb.exe")
}

pub fn probe_media(path: &str) -> MediaItem {
    let p = Path::new(path);
    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("media").to_string();
    let mut duration = 10.0_f64;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut has_video = false;

    if let Ok(out) = hidden_cmd(&ffprobe_bin())
        .args(["-v", "error", "-show_entries", "format=duration:stream=codec_type,width,height", "-of", "json", path])
        .output()
    {
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
            if let Some(d) = val.pointer("/format/duration").and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok()) {
                duration = (d * 100.0).round() / 100.0;
            }
            if let Some(streams) = val.get("streams").and_then(|s| s.as_array()) {
                for st in streams {
                    if st.get("codec_type").and_then(|v| v.as_str()) == Some("video") {
                        has_video = true;
                        width = st.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        height = st.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    }
                }
            }
        }
    }

    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    let kind = if matches!(ext.as_str(), "mp3" | "wav" | "m4a" | "aac" | "ogg" | "flac") || !has_video {
        "audio".to_string()
    } else {
        "video".to_string()
    };

    MediaItem {
        id: crate::model::uid("m"),
        name,
        kind,
        path: path.to_string(),
        duration,
        width,
        height,
    }
}

#[derive(Clone)]
pub struct DecodedFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub media_id: String,
    pub generation: u64,
}

#[derive(Clone, PartialEq)]
struct DecodeRequest {
    media_id: String,
    path: String,
    src_t: f64,
    width: usize,
    height: usize,
    playing: bool,
    speed: f64,
    freeze: bool,
    seek_nonce: u64,
}

pub struct VideoDecoder {
    req: Arc<Mutex<Option<DecodeRequest>>>,
    frame: Arc<Mutex<Option<DecodedFrame>>>,
    stop_flag: Arc<AtomicBool>,
    nonce: u64,
    last_media: String,
    last_t: f64,
    last_playing: bool,
    last_w: usize,
    last_h: usize,
    last_freeze: bool,
    last_speed: f64,
}

impl VideoDecoder {
    pub fn new(repaint_ctx: Arc<Mutex<Option<egui::Context>>>) -> Self {
        let req: Arc<Mutex<Option<DecodeRequest>>> = Arc::new(Mutex::new(None));
        let frame: Arc<Mutex<Option<DecodedFrame>>> = Arc::new(Mutex::new(None));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let req_bg = Arc::clone(&req);
        let frame_bg = Arc::clone(&frame);
        let stop_bg = Arc::clone(&stop_flag);
        let ctx_bg = Arc::clone(&repaint_ctx);

        thread::spawn(move || {
            let ff = ffmpeg_bin();
            let mut active_stream: Option<(DecodeRequest, Child, Instant, u64)> = None;
            let mut last_served_nonce = 0u64;
            let mut gen_counter = 1u64;

            while !stop_bg.load(Ordering::Relaxed) {
                let desired = req_bg.lock().unwrap().clone();
                let Some(d) = desired else {
                    if let Some((_, mut ch, _, _)) = active_stream.take() {
                        let _ = ch.kill();
                        let _ = ch.wait();
                    }
                    thread::sleep(Duration::from_millis(12));
                    continue;
                };

                if d.playing && !d.freeze {
                    let need_restart = match &active_stream {
                        None => true,
                        Some((cur, _, _, _)) => {
                            cur.media_id != d.media_id
                                || cur.width != d.width
                                || cur.height != d.height
                                || cur.seek_nonce != d.seek_nonce
                                || (cur.speed - d.speed).abs() > 0.01
                        }
                    };
                    if need_restart {
                        if let Some((_, mut ch, _, _)) = active_stream.take() {
                            let _ = ch.kill();
                            let _ = ch.wait();
                        }
                        let vf = format!(
                            "scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},fps=30",
                            d.width, d.height, d.width, d.height
                        );
                        if let Ok(ch) = hidden_cmd(&ff)
                            .args([
                                "-loglevel", "error",
                                "-ss", &format!("{:.3}", d.src_t.max(0.0)),
                                "-i", &d.path,
                                "-vf", &vf,
                                "-f", "rawvideo",
                                "-pix_fmt", "rgba",
                                "pipe:1",
                            ])
                            .stdout(Stdio::piped())
                            .stderr(Stdio::null())
                            .spawn()
                        {
                            active_stream = Some((d.clone(), ch, Instant::now(), 0));
                        }
                    }

                    if let Some((ref cur, ref mut ch, start_inst, ref mut fidx)) = active_stream {
                        let target_time = Duration::from_secs_f64((*fidx as f64) / (30.0 * cur.speed.max(0.25)));
                        let now_el = start_inst.elapsed();
                        if target_time > now_el + Duration::from_millis(2) {
                            let wait = (target_time - now_el).min(Duration::from_millis(15));
                            thread::sleep(wait);
                            continue;
                        }
                        let bytes_needed = cur.width * cur.height * 4;
                        let mut buf = vec![0u8; bytes_needed];
                        let ok = if let Some(ref mut out) = ch.stdout {
                            out.read_exact(&mut buf).is_ok()
                        } else {
                            false
                        };
                        if ok {
                            *fidx += 1;
                            gen_counter += 1;
                            *frame_bg.lock().unwrap() = Some(DecodedFrame {
                                width: cur.width,
                                height: cur.height,
                                rgba: buf,
                                media_id: cur.media_id.clone(),
                                generation: gen_counter,
                            });
                            if let Some(ref ctx) = *ctx_bg.lock().unwrap() {
                                ctx.request_repaint();
                            }
                        } else {
                            // Stream ended
                            let _ = ch.kill();
                            let _ = ch.wait();
                            active_stream = None;
                            thread::sleep(Duration::from_millis(16));
                        }
                    }
                } else {
                    // Scrub / paused single-frame decode
                    if let Some((_, mut ch, _, _)) = active_stream.take() {
                        let _ = ch.kill();
                        let _ = ch.wait();
                    }
                    if d.seek_nonce != last_served_nonce {
                        last_served_nonce = d.seek_nonce;
                        if let Some(rgba) = decode_single_frame_rgba(&ff, &d.path, d.src_t, d.width, d.height) {
                            gen_counter += 1;
                            *frame_bg.lock().unwrap() = Some(DecodedFrame {
                                width: d.width,
                                height: d.height,
                                rgba,
                                media_id: d.media_id.clone(),
                                generation: gen_counter,
                            });
                            if let Some(ref ctx) = *ctx_bg.lock().unwrap() {
                                ctx.request_repaint();
                            }
                        }
                    } else {
                        thread::sleep(Duration::from_millis(10));
                    }
                }
            }
            if let Some((_, mut ch, _, _)) = active_stream.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        });

        Self {
            req,
            frame,
            stop_flag,
            nonce: 0,
            last_media: String::new(),
            last_t: -999.0,
            last_playing: false,
            last_w: 0,
            last_h: 0,
            last_freeze: false,
            last_speed: 1.0,
        }
    }

    pub fn request(&mut self, media_id: &str, path: &str, src_t: f64, width: usize, height: usize, playing: bool, speed: f64, freeze: bool) {
        let jumped = self.last_media != media_id
            || self.last_playing != playing
            || self.last_w != width
            || self.last_h != height
            || self.last_freeze != freeze
            || (self.last_speed - speed).abs() > 0.01
            || (!playing && (self.last_t - src_t).abs() > 0.03)
            || (playing && (self.last_t - src_t).abs() > 0.65);

        if jumped {
            self.nonce += 1;
            self.last_media = media_id.to_string();
            self.last_t = src_t;
            self.last_playing = playing;
            self.last_w = width;
            self.last_h = height;
            self.last_freeze = freeze;
            self.last_speed = speed;
            *self.req.lock().unwrap() = Some(DecodeRequest {
                media_id: media_id.to_string(),
                path: path.to_string(),
                src_t: src_t.max(0.0),
                width,
                height,
                playing,
                speed,
                freeze,
                seek_nonce: self.nonce,
            });
        } else if playing {
            self.last_t = src_t;
        }
    }

    pub fn current_frame(&self) -> Option<DecodedFrame> {
        self.frame.lock().unwrap().clone()
    }
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

pub fn decode_single_frame_rgba(ff: &str, path: &str, src_t: f64, width: usize, height: usize) -> Option<Vec<u8>> {
    let vf = format!(
        "scale={}:{}:force_original_aspect_ratio=increase,crop={}:{}",
        width, height, width, height
    );
    let out = hidden_cmd(ff)
        .args([
            "-loglevel", "error",
            "-ss", &format!("{:.3}", src_t.max(0.0)),
            "-i", path,
            "-frames:v", "1",
            "-vf", &vf,
            "-f", "rawvideo",
            "-pix_fmt", "rgba",
            "pipe:1",
        ])
        .output()
        .ok()?;
    let need = width * height * 4;
    if out.stdout.len() >= need {
        Some(out.stdout[..need].to_vec())
    } else {
        None
    }
}

/// Asynchronous 160x90 video thumbnail cache for Media Bin cards (zero UI blocking)
pub struct ThumbnailCache {
    frames: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    loading: Arc<Mutex<HashMap<String, bool>>>,
}

impl ThumbnailCache {
    pub fn new() -> Self {
        Self {
            frames: Arc::new(Mutex::new(HashMap::new())),
            loading: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn request(&self, media_id: &str, path: &str, repaint_ctx: &Arc<Mutex<Option<egui::Context>>>) {
        if self.frames.lock().unwrap().contains_key(media_id) {
            return;
        }
        {
            let mut ld = self.loading.lock().unwrap();
            if ld.contains_key(media_id) {
                return;
            }
            ld.insert(media_id.to_string(), true);
        }
        let mid = media_id.to_string();
        let p = path.to_string();
        let map = Arc::clone(&self.frames);
        let ctx_bg = Arc::clone(repaint_ctx);
        thread::spawn(move || {
            let ff = ffmpeg_bin();
            if let Some(rgba) = decode_single_frame_rgba(&ff, &p, 0.5, 160, 90)
                .or_else(|| decode_single_frame_rgba(&ff, &p, 0.0, 160, 90))
            {
                map.lock().unwrap().insert(mid, rgba);
                if let Some(ref c) = *ctx_bg.lock().unwrap() {
                    c.request_repaint();
                }
            }
        });
    }

    pub fn take_ready(&self, media_id: &str) -> Option<Vec<u8>> {
        self.frames.lock().unwrap().get(media_id).cloned()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VideoFilterInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub top_col: [u8; 3],
    pub bot_col: [u8; 3],
    #[allow(dead_code)]
    pub badge_col: [u8; 3],
}

pub const VIDEO_FILTERS: &[VideoFilterInfo] = &[
    VideoFilterInfo { id: "none", name: "Gốc", category: "Tất cả", top_col: [34, 34, 42], bot_col: [22, 22, 28], badge_col: [155, 160, 175] },
    VideoFilterInfo { id: "teal_orange", name: "Teal & Orange", category: "Phim", top_col: [22, 92, 108], bot_col: [168, 86, 36], badge_col: [45, 210, 220] },
    VideoFilterInfo { id: "kodak_film", name: "Kodak Film", category: "Phim", top_col: [112, 86, 52], bot_col: [48, 38, 34], badge_col: [242, 198, 118] },
    VideoFilterInfo { id: "tokyo_night", name: "Tokyo Đêm", category: "Đêm", top_col: [26, 28, 76], bot_col: [118, 32, 94], badge_col: [195, 110, 255] },
    VideoFilterInfo { id: "pastel_dream", name: "Pastel Mơ", category: "Mềm", top_col: [132, 106, 138], bot_col: [158, 122, 118], badge_col: [248, 188, 212] },
    VideoFilterInfo { id: "moody_dark", name: "Đêm Moody", category: "Đêm", top_col: [34, 30, 28], bot_col: [18, 20, 26], badge_col: [190, 148, 108] },
    VideoFilterInfo { id: "golden_hour", name: "Hoàng Hôn", category: "Mềm", top_col: [176, 108, 46], bot_col: [88, 46, 38], badge_col: [255, 192, 96] },
    VideoFilterInfo { id: "fuji_velvia", name: "Fuji Tươi", category: "Phim", top_col: [26, 112, 92], bot_col: [56, 78, 122], badge_col: [72, 228, 178] },
    VideoFilterInfo { id: "cyberpunk", name: "Cyberpunk", category: "Đêm", top_col: [18, 118, 138], bot_col: [154, 28, 112], badge_col: [0, 232, 245] },
    VideoFilterInfo { id: "vintage_vhs", name: "VHS Cổ Điển", category: "Cổ điển", top_col: [68, 78, 62], bot_col: [92, 54, 68], badge_col: [232, 182, 118] },
    VideoFilterInfo { id: "matte_fade", name: "Phim Matte", category: "Phim", top_col: [72, 74, 84], bot_col: [44, 46, 54], badge_col: [188, 194, 212] },
    VideoFilterInfo { id: "cold_winter", name: "Xanh Lạnh", category: "Đêm", top_col: [36, 78, 124], bot_col: [22, 40, 68], badge_col: [122, 202, 255] },
    VideoFilterInfo { id: "sakura_pink", name: "Hoa Anh Đào", category: "Mềm", top_col: [164, 96, 124], bot_col: [94, 66, 86], badge_col: [255, 168, 208] },
    VideoFilterInfo { id: "bw_noir", name: "Đen Trắng Noir", category: "Cổ điển", top_col: [76, 76, 82], bot_col: [18, 18, 22], badge_col: [225, 225, 235] },
    VideoFilterInfo { id: "warm_coffee", name: "Cà Phê Ấm", category: "Cổ điển", top_col: [106, 74, 50], bot_col: [46, 32, 24], badge_col: [218, 168, 118] },
    VideoFilterInfo { id: "vivid_pop", name: "Sống Động", category: "Mềm", top_col: [42, 124, 152], bot_col: [148, 86, 48], badge_col: [92, 236, 212] },
];

pub fn video_filter_label(id: &str) -> &'static str {
    VIDEO_FILTERS.iter().find(|f| f.id == id).map(|f| f.name).unwrap_or("Gốc")
}

#[inline]
fn apply_color_filter_pixel(r: f32, g: f32, b: f32, filter_id: &str) -> (f32, f32, f32) {
    let luma = (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0);
    let hi = (luma * 1.15 - 0.1).clamp(0.0, 1.0);
    let sh = 1.0 - hi;
    match filter_id {
        "teal_orange" => {
            // Cinema split-tone: teal shadows, warm orange highlights + gentle S-curve
            let cr = ((r - 0.5) * 1.14 + 0.5) + 0.12 * hi - 0.08 * sh;
            let cg = ((g - 0.5) * 1.10 + 0.5) + 0.03 * hi + 0.03 * sh;
            let cb = ((b - 0.5) * 1.12 + 0.5) - 0.10 * hi + 0.11 * sh;
            (cr, cg, cb)
        }
        "kodak_film" => {
            // Warm Kodak Portra/Gold emulation with lifted warm matte blacks
            let cr = (0.04 + r * 0.96) * 1.07 + 0.03 * hi;
            let cg = (0.035 + g * 0.94) * 1.02;
            let cb = (0.05 + b * 0.86) * 0.94;
            (cr, cg, cb)
        }
        "tokyo_night" => {
            // Cool indigo shadows, electric magenta/pink highlights
            let cr = ((r - 0.5) * 1.16 + 0.5) + 0.11 * hi - 0.05 * sh;
            let cg = ((g - 0.5) * 1.12 + 0.5) - 0.05 * hi + 0.02 * sh;
            let cb = ((b - 0.5) * 1.18 + 0.5) + 0.08 * hi + 0.14 * sh;
            (cr, cg, cb)
        }
        "pastel_dream" => {
            // Airy lifted shadows, soft rose-cream tint, gentle contrast
            let sr = luma + (r - luma) * 0.82;
            let sg = luma + (g - luma) * 0.82;
            let sb = luma + (b - luma) * 0.85;
            (0.11 + sr * 0.88 + 0.04, 0.10 + sg * 0.86 + 0.01, 0.12 + sb * 0.86 + 0.03)
        }
        "moody_dark" => {
            // Deep charcoal mood, muted cool tones, warm highlights
            let sr = luma + (r - luma) * 0.78;
            let sg = luma + (g - luma) * 0.76;
            let sb = luma + (b - luma) * 0.74;
            let cr = ((sr - 0.52) * 1.20 + 0.45) + 0.05 * hi;
            let cg = ((sg - 0.52) * 1.18 + 0.44) + 0.01 * hi;
            let cb = ((sb - 0.52) * 1.18 + 0.43) + 0.03 * sh;
            (cr, cg, cb)
        }
        "golden_hour" => {
            // Rich sunset amber glow
            let cr = r * 1.15 + 0.07 * hi + 0.03;
            let cg = g * 1.05 + 0.03 * hi + 0.01;
            let cb = b * 0.84 - 0.03 * hi + 0.02 * sh;
            (cr, cg, cb)
        }
        "fuji_velvia" => {
            // Vibrant Fuji greens & skies, crisp punch
            let sr = luma + (r - luma) * 1.24;
            let sg = luma + (g - luma) * 1.28;
            let sb = luma + (b - luma) * 1.22;
            ((sr - 0.5) * 1.10 + 0.5, (sg - 0.5) * 1.12 + 0.51, (sb - 0.5) * 1.10 + 0.51)
        }
        "cyberpunk" => {
            // Punchy neon cyan + hot magenta split
            let sr = luma + (r - luma) * 1.32;
            let sg = luma + (g - luma) * 1.18;
            let sb = luma + (b - luma) * 1.35;
            let cr = ((sr - 0.5) * 1.22 + 0.5) + 0.14 * hi - 0.10 * sh;
            let cg = ((sg - 0.5) * 1.16 + 0.5) - 0.04 * hi + 0.09 * sh;
            let cb = ((sb - 0.5) * 1.22 + 0.5) + 0.10 * hi + 0.14 * sh;
            (cr, cg, cb)
        }
        "vintage_vhs" => {
            // Faded greenish-warm analog tape look
            let sr = luma + (r - luma) * 0.82;
            let sg = luma + (g - luma) * 0.84;
            let sb = luma + (b - luma) * 0.76;
            (0.06 + sr * 0.94 + 0.02 * hi, 0.07 + sg * 0.92 + 0.03 * sh, 0.05 + sb * 0.88 + 0.02 * sh)
        }
        "matte_fade" => {
            // Milky lifted blacks, soft indie film
            let sr = luma + (r - luma) * 0.80;
            let sg = luma + (g - luma) * 0.80;
            let sb = luma + (b - luma) * 0.82;
            (0.11 + sr * 0.83, 0.11 + sg * 0.83, 0.125 + sb * 0.82)
        }
        "cold_winter" => {
            // Crisp glacier blue tones
            let sr = luma + (r - luma) * 0.88;
            let sg = luma + (g - luma) * 0.94;
            let sb = luma + (b - luma) * 1.14;
            (((sr - 0.5) * 1.12 + 0.49) * 0.91, ((sg - 0.5) * 1.12 + 0.50) * 1.00, ((sb - 0.5) * 1.14 + 0.52) * 1.12)
        }
        "sakura_pink" => {
            // Delicate sakura rose-peach aesthetic
            let sr = luma + (r - luma) * 0.92;
            let sg = luma + (g - luma) * 0.88;
            let sb = luma + (b - luma) * 0.94;
            (0.06 + sr * 0.98 + 0.07 * hi, 0.04 + sg * 0.92 + 0.01 * hi, 0.07 + sb * 0.94 + 0.05 * hi)
        }
        "bw_noir" => {
            // High-contrast velvety B&W silver film
            let bw = ((luma - 0.48) * 1.38 + 0.48).clamp(0.0, 1.0);
            (bw, bw, (bw * 1.02).min(1.0))
        }
        "warm_coffee" => {
            // Espresso shadows, caramel highlights
            let sr = luma + (r - luma) * 0.72;
            let sg = luma + (g - luma) * 0.70;
            let sb = luma + (b - luma) * 0.64;
            (0.04 + sr * 1.06 + 0.05 * hi, 0.03 + sg * 0.96 + 0.02 * hi, 0.02 + sb * 0.80)
        }
        "vivid_pop" => {
            // Crisp vibrant clarity
            let sr = luma + (r - luma) * 1.34;
            let sg = luma + (g - luma) * 1.34;
            let sb = luma + (b - luma) * 1.34;
            ((sr - 0.5) * 1.14 + 0.52, (sg - 0.5) * 1.14 + 0.52, (sb - 0.5) * 1.14 + 0.52)
        }
        _ => (r, g, b),
    }
}

fn box_blur_rgba(rgba: &mut [u8], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 {
        return;
    }
    let rad = radius.min(14);
    let mut tmp = vec![0u8; w * h * 4];
    let win = (rad * 2 + 1) as u32;
    for y in 0..h {
        let row = y * w * 4;
        let mut sr = 0u32; let mut sg = 0u32; let mut sb = 0u32;
        for dx in -(rad as isize)..=(rad as isize) {
            let sx = dx.clamp(0, w as isize - 1) as usize;
            let o = row + sx * 4;
            sr += rgba[o] as u32; sg += rgba[o + 1] as u32; sb += rgba[o + 2] as u32;
        }
        for x in 0..w {
            let o = row + x * 4;
            tmp[o] = (sr / win) as u8;
            tmp[o + 1] = (sg / win) as u8;
            tmp[o + 2] = (sb / win) as u8;
            tmp[o + 3] = 255;
            let sub_x = (x as isize - rad as isize).clamp(0, w as isize - 1) as usize;
            let add_x = (x as isize + rad as isize + 1).clamp(0, w as isize - 1) as usize;
            let os = row + sub_x * 4;
            let oa = row + add_x * 4;
            sr = sr + rgba[oa] as u32 - rgba[os] as u32;
            sg = sg + rgba[oa + 1] as u32 - rgba[os + 1] as u32;
            sb = sb + rgba[oa + 2] as u32 - rgba[os + 2] as u32;
        }
    }
    for x in 0..w {
        let mut sr = 0u32; let mut sg = 0u32; let mut sb = 0u32;
        for dy in -(rad as isize)..=(rad as isize) {
            let sy = dy.clamp(0, h as isize - 1) as usize;
            let o = (sy * w + x) * 4;
            sr += tmp[o] as u32; sg += tmp[o + 1] as u32; sb += tmp[o + 2] as u32;
        }
        for y in 0..h {
            let o = (y * w + x) * 4;
            rgba[o] = (sr / win) as u8;
            rgba[o + 1] = (sg / win) as u8;
            rgba[o + 2] = (sb / win) as u8;
            rgba[o + 3] = 255;
            let sub_y = (y as isize - rad as isize).clamp(0, h as isize - 1) as usize;
            let add_y = (y as isize + rad as isize + 1).clamp(0, h as isize - 1) as usize;
            let os = (sub_y * w + x) * 4;
            let oa = (add_y * w + x) * 4;
            sr = sr + tmp[oa] as u32 - tmp[os] as u32;
            sg = sg + tmp[oa + 1] as u32 - tmp[os + 1] as u32;
            sb = sb + tmp[oa + 2] as u32 - tmp[os + 2] as u32;
        }
    }
}

/// Apply fast native Rust video grading, studio color filters, blur, RGB glitch, flip, keyframe transform,
/// vignette, and transitions to RGBA frame in-place. Shared identically by Preview and MP4 Export!
pub fn apply_video_fx_rgba(rgba: &mut [u8], w: usize, h: usize, clip: &VideoClip, rel_t: f64) {
    apply_video_fx_rgba_opts(rgba, w, h, clip, rel_t, 1.0, true);
}

pub fn apply_video_fx_rgba_opts(
    rgba: &mut [u8],
    w: usize,
    h: usize,
    clip: &VideoClip,
    rel_t: f64,
    res_scale: f32,
    apply_flips: bool,
) {
    let rs = res_scale.clamp(0.25, 8.0);
    // Flip H / Flip V (skip when FFmpeg base already flipped)
    if apply_flips && clip.flip_h {
        for y in 0..h {
            let row = y * w * 4;
            for x in 0..(w / 2) {
                let a = row + x * 4;
                let b = row + (w - 1 - x) * 4;
                for c in 0..4 { rgba.swap(a + c, b + c); }
            }
        }
    }
    if apply_flips && clip.flip_v {
        for y in 0..(h / 2) {
            let ra = y * w * 4;
            let rb = (h - 1 - y) * w * 4;
            for i in 0..(w * 4) { rgba.swap(ra + i, rb + i); }
        }
    }

    // Video Keyframe + Transition-In Transform (position X/Y, scale, rotation, blur, fade, flash)
    let mut kf = eval_keyframes(&clip.keyframes, rel_t);
    let tr_dur = clip.transition_dur.clamp(0.1, 2.0);
    let tr_active = clip.transition_in != "none" && rel_t >= 0.0 && rel_t < tr_dur;
    let tr_p = if tr_active {
        crate::model::apply_easing(rel_t / tr_dur, "ease_out")
    } else {
        1.0
    };
    let mut extra_blur = 0.0_f64;
    let mut fade_op = 1.0_f32;
    let mut flash_add = 0.0_f32;
    if tr_active {
        match clip.transition_in.as_str() {
            "fade" => fade_op = tr_p as f32,
            "flash" => flash_add = ((1.0 - tr_p) * 0.42 * 255.0) as f32,
            "zoom_in" => {
                kf.scale *= 1.38 - 0.38 * tr_p;
                fade_op = (rel_t / (tr_dur * 0.45)).clamp(0.0, 1.0) as f32;
            }
            "zoom_out" => {
                kf.scale *= 0.72 + 0.28 * tr_p;
                fade_op = (rel_t / (tr_dur * 0.45)).clamp(0.0, 1.0) as f32;
            }
            "slide_left" => {
                kf.x += (1.0 - tr_p) * (w as f64 / rs as f64) * 0.35;
                fade_op = (rel_t / (tr_dur * 0.4)).clamp(0.0, 1.0) as f32;
            }
            "blur_in" => {
                extra_blur = (1.0 - tr_p) * 14.0;
                fade_op = (rel_t / (tr_dur * 0.5)).clamp(0.0, 1.0) as f32;
            }
            _ => {}
        }
    }

    if kf.x.abs() > 0.5 || kf.y.abs() > 0.5 || (kf.scale - 1.0).abs() > 0.005 || kf.rotation.abs() > 0.1 {
        let src = rgba.to_vec();
        let hw = w as f32 * 0.5;
        let hh = h as f32 * 0.5;
        let sc = (kf.scale as f32).clamp(0.1, 4.0);
        let inv_sc = 1.0 / sc;
        let tx = kf.x as f32 * rs;
        let ty = kf.y as f32 * rs;
        let rad = (kf.rotation as f32).to_radians();
        let cos_a = rad.cos();
        let sin_a = rad.sin();
        let wf = w as f32;
        let hf = h as f32;
        for y in 0..h {
            let dy = y as f32 - hh - ty;
            let row = y * w * 4;
            for x in 0..w {
                let dx = x as f32 - hw - tx;
                let sx = (dx * cos_a + dy * sin_a) * inv_sc + hw;
                let sy = (-dx * sin_a + dy * cos_a) * inv_sc + hh;
                let dst = row + x * 4;
                if sx >= 0.0 && sy >= 0.0 && sx < wf && sy < hf {
                    let so = (sy as usize * w + sx as usize) * 4;
                    rgba[dst] = src[so];
                    rgba[dst + 1] = src[so + 1];
                    rgba[dst + 2] = src[so + 2];
                    rgba[dst + 3] = 255;
                } else {
                    rgba[dst] = 0;
                    rgba[dst + 1] = 0;
                    rgba[dst + 2] = 0;
                    rgba[dst + 3] = 255;
                }
            }
        }
    }

    let total_blur = clip.blur + extra_blur;
    if total_blur > 0.35 {
        let rad = (total_blur as f32 * 0.65 * rs).round().clamp(1.0, 14.0) as usize;
        box_blur_rgba(rgba, w, h, rad);
    }

    let filter_id = clip.filter.as_str();
    let filter_amt = if filter_id != "none" && !filter_id.is_empty() {
        (clip.filter_intensity as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // Chromatic RGB shift: user RGB Glitch slider + subtle VHS shift
    let mut rgb_shift = if clip.rgb_glitch > 0.4 {
        (clip.rgb_glitch as f32 * rs).round() as usize
    } else {
        0
    };
    if filter_id == "vintage_vhs" && filter_amt > 0.05 {
        rgb_shift = rgb_shift.max(((3.0 * filter_amt * rs).round() as usize).max(1));
    }
    if rgb_shift > 0 && w > rgb_shift + 2 {
        let shift = rgb_shift.min(w / 4);
        for y in 0..h {
            let row = y * w * 4;
            for x in (shift..w).rev() {
                rgba[row + x * 4] = rgba[row + (x - shift) * 4];
            }
            for x in 0..(w - shift) {
                rgba[row + x * 4 + 2] = rgba[row + (x + shift) * 4 + 2];
            }
        }
    }

    let br = clip.brightness as f32;
    let ct = clip.contrast as f32;
    let sat = clip.saturation as f32;
    let vig = clip.vignette as f32;
    let op = (kf.opacity as f32 * fade_op).clamp(0.0, 1.0);

    let need_color = filter_amt > 0.005
        || br.abs() > 0.005 || (ct - 1.0).abs() > 0.005 || (sat - 1.0).abs() > 0.005
        || vig > 0.02 || op < 0.995 || flash_add > 0.5;
    if !need_color {
        return;
    }

    let hw = (w as f32) * 0.5;
    let hh = (h as f32) * 0.5;
    let inv_r2 = 1.0 / (hw * hw + hh * hh).max(1.0);
    let is_vhs = filter_id == "vintage_vhs" && filter_amt > 0.05;

    let process_band = |band: &mut [u8], y_start: usize| {
        let rows = band.len() / (w * 4);
        for ly in 0..rows {
            let y = y_start + ly;
            let dy = y as f32 - hh;
            let dy2 = dy * dy;
            let row = ly * w * 4;
            let scanline = if is_vhs && (y % 3 == 0) { 1.0 - 0.10 * filter_amt } else { 1.0 };
            for x in 0..w {
                let off = row + x * 4;
                let mut r = band[off] as f32 / 255.0;
                let mut g = band[off + 1] as f32 / 255.0;
                let mut b = band[off + 2] as f32 / 255.0;

                r = (r + br - 0.5) * ct + 0.5;
                g = (g + br - 0.5) * ct + 0.5;
                b = (b + br - 0.5) * ct + 0.5;

                if (sat - 1.0).abs() > 0.005 {
                    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                    r = luma + (r - luma) * sat;
                    g = luma + (g - luma) * sat;
                    b = luma + (b - luma) * sat;
                }

                if filter_amt > 0.005 {
                    let (fr, fg, fb) = apply_color_filter_pixel(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), filter_id);
                    r += (fr - r) * filter_amt;
                    g += (fg - g) * filter_amt;
                    b += (fb - b) * filter_amt;
                }

                let mut mult = op * scanline;
                if vig > 0.02 {
                    let dx = x as f32 - hw;
                    let d2 = (dx * dx + dy2) * inv_r2;
                    let v = (1.0 - d2 * vig * 0.72).clamp(0.15, 1.0);
                    mult *= v;
                }

                band[off] = ((r * mult * 255.0) + flash_add).clamp(0.0, 255.0) as u8;
                band[off + 1] = ((g * mult * 255.0) + flash_add).clamp(0.0, 255.0) as u8;
                band[off + 2] = ((b * mult * 255.0) + flash_add).clamp(0.0, 255.0) as u8;
                band[off + 3] = 255;
            }
        }
    };

    let threads = thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    if w * h >= 480_000 && threads > 1 {
        let rows_per_band = h.div_ceil(threads);
        let bytes_per_band = rows_per_band * w * 4;
        thread::scope(|s| {
            for (bi, band) in rgba.chunks_mut(bytes_per_band).enumerate() {
                let y0 = bi * rows_per_band;
                s.spawn(move || process_band(band, y0));
            }
        });
    } else {
        process_band(rgba, 0);
    }
}

/// Real Audio Playback + Real Waveform Peaks using cached PCM WAV + Rodio WASAPI
pub struct AudioEngine {
    cache_dir: PathBuf,
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    sink: Option<Sink>,
    wav_paths: Arc<Mutex<HashMap<String, PathBuf>>>,
    peaks: Arc<Mutex<HashMap<String, Vec<f32>>>>,
    loading: Arc<Mutex<HashMap<String, bool>>>,
    playing_clip_id: Option<String>,
}

impl AudioEngine {
    pub fn new(cache_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&cache_dir);
        let (stream, handle) = match OutputStream::try_default() {
            Ok((s, h)) => (Some(s), Some(h)),
            Err(_) => (None, None),
        };
        Self {
            cache_dir,
            _stream: stream,
            handle,
            sink: None,
            wav_paths: Arc::new(Mutex::new(HashMap::new())),
            peaks: Arc::new(Mutex::new(HashMap::new())),
            loading: Arc::new(Mutex::new(HashMap::new())),
            playing_clip_id: None,
        }
    }

    pub fn ensure_prepared(&self, media_id: &str, src_path: &str, repaint_ctx: &Arc<Mutex<Option<egui::Context>>>) {
        if self.wav_paths.lock().unwrap().contains_key(media_id) {
            return;
        }
        {
            let mut ld = self.loading.lock().unwrap();
            if ld.contains_key(media_id) {
                return;
            }
            ld.insert(media_id.to_string(), true);
        }

        let mid = media_id.to_string();
        let sp = src_path.to_string();
        let wav_out = self.cache_dir.join(format!("audio_{}.wav", mid));
        let wav_map = Arc::clone(&self.wav_paths);
        let peaks_map = Arc::clone(&self.peaks);
        let ctx_bg = Arc::clone(repaint_ctx);

        thread::spawn(move || {
            if !wav_out.exists() {
                let _ = hidden_cmd(&ffmpeg_bin())
                    .args([
                        "-loglevel", "error", "-y",
                        "-i", &sp,
                        "-map_metadata", "-1",
                        "-vn", "-ac", "2", "-ar", "44100", "-sample_fmt", "s16",
                        wav_out.to_str().unwrap_or("out.wav"),
                    ])
                    .output();
            }
            if wav_out.exists() {
                let pks = compute_wav_peaks(&wav_out, 180);
                peaks_map.lock().unwrap().insert(mid.clone(), pks);
                wav_map.lock().unwrap().insert(mid, wav_out);
                if let Some(ref c) = *ctx_bg.lock().unwrap() {
                    c.request_repaint();
                }
            }
        });
    }

    pub fn get_peaks(&self, media_id: &str) -> Option<Vec<f32>> {
        self.peaks.lock().unwrap().get(media_id).cloned()
    }

    pub fn start_playback(&mut self, clip_id: &str, media_id: &str, src_t: f64, volume: f32) {
        self.stop();
        if self.handle.is_none() {
            if let Ok((s, h)) = OutputStream::try_default() {
                self._stream = Some(s);
                self.handle = Some(h);
            }
        }
        let Some(ref handle) = self.handle else { return; };
        let Some(wav_path) = self.wav_paths.lock().unwrap().get(media_id).cloned() else { return; };

        let Ok(mut f) = File::open(&wav_path) else { return; };
        let Some((data_off, data_len)) = find_wav_data_chunk_file(&mut f) else { return; };
        // 44100 Hz * 2 channels * 2 bytes (s16le) = 176400 bytes/sec, 4-byte frame aligned
        let byte_rate = 44100usize * 2 * 2;
        let skip_bytes = ((src_t.max(0.0) * byte_rate as f64) as usize) & !3;
        if skip_bytes >= data_len {
            return;
        }
        let rem = (data_len - skip_bytes) & !3;
        if rem < 4 {
            return;
        }
        let mut raw = vec![0u8; rem];
        if f.seek(SeekFrom::Start((data_off + skip_bytes) as u64)).is_err()
            || f.read_exact(&mut raw).is_err()
        {
            return;
        }
        let mut samples = Vec::with_capacity(rem / 2);
        for ch in raw.chunks_exact(2) {
            samples.push(i16::from_le_bytes([ch[0], ch[1]]));
        }
        if let Ok(sink) = Sink::try_new(handle) {
            let source = rodio::buffer::SamplesBuffer::new(2, 44100, samples);
            sink.set_volume(volume.clamp(0.0, 2.0));
            sink.append(source);
            sink.play();
            self.sink = Some(sink);
            self.playing_clip_id = Some(clip_id.to_string());
        }
    }

    pub fn update_volume(&self, volume: f32) {
        if let Some(ref s) = self.sink {
            s.set_volume(volume.clamp(0.0, 2.0));
        }
    }

    pub fn current_clip_id(&self) -> Option<&str> {
        self.playing_clip_id.as_deref()
    }

    pub fn stop(&mut self) {
        if let Some(s) = self.sink.take() {
            s.stop();
        }
        self.playing_clip_id = None;
    }

    /// Detect musical beat/onset timestamps (in timeline seconds) from the cached 44.1kHz stereo PCM WAV.
    pub fn detect_beats(&self, media_id: &str, clip_start: f64, in_point: f64, clip_dur: f64) -> Option<Vec<f64>> {
        let wav_path = self.wav_paths.lock().unwrap().get(media_id).cloned()?;
        let bytes = fs::read(&wav_path).ok()?;
        let (off, len) = find_wav_data_chunk_bytes(&bytes)?;
        Some(detect_beats_in_pcm(&bytes[off..off + len], 44100, in_point, clip_start, clip_dur))
    }
}

/// Fast adaptive energy-flux beat detector on 16-bit stereo PCM (zero external dependencies).
pub fn detect_beats_in_pcm(pcm: &[u8], sample_rate: usize, in_point: f64, clip_start: f64, clip_dur: f64) -> Vec<f64> {
    let bytes_per_frame = 4usize; // stereo s16le
    let start_frame = (in_point.max(0.0) * sample_rate as f64) as usize;
    let total_frames = pcm.len() / bytes_per_frame;
    if start_frame >= total_frames {
        return vec![];
    }
    let max_frames = ((clip_dur.max(0.1) * sample_rate as f64) as usize).min(total_frames - start_frame);
    let hop = (sample_rate / 25).max(1); // 40ms energy windows
    let num_win = max_frames / hop;
    if num_win < 6 {
        return vec![];
    }
    let mut energies = Vec::with_capacity(num_win);
    for wi in 0..num_win {
        let f0 = start_frame + wi * hop;
        let mut sum_sq = 0.0_f64;
        let step = 4usize; // subsample 4x for speed
        let mut cnt = 0usize;
        let mut fi = 0usize;
        while fi < hop {
            let off = (f0 + fi) * bytes_per_frame;
            if off + 4 <= pcm.len() {
                let l = i16::from_le_bytes([pcm[off], pcm[off + 1]]) as f64 / 32768.0;
                let r = i16::from_le_bytes([pcm[off + 2], pcm[off + 3]]) as f64 / 32768.0;
                let m = 0.5 * (l + r);
                sum_sq += m * m;
                cnt += 1;
            }
            fi += step;
        }
        energies.push(if cnt > 0 { (sum_sq / cnt as f64).sqrt() } else { 0.0 });
    }
    // Positive onset flux (sharp rises in loudness mark drum/beat hits)
    let mut flux = vec![0.0_f64; num_win];
    for i in 1..num_win {
        flux[i] = (energies[i] - energies[i - 1]).max(0.0);
    }
    let mut beats = Vec::new();
    let mut last_beat_t = -10.0_f64;
    let min_gap = 0.34_f64; // <= ~176 BPM cap to avoid double triggers
    let win_half = 10usize; // +/- 0.4s local adaptive threshold
    for i in 1..num_win - 1 {
        let f = flux[i];
        if f < 0.015 || f < flux[i - 1] || f < flux[i + 1] {
            continue;
        }
        let lo = i.saturating_sub(win_half);
        let hi = (i + win_half + 1).min(num_win);
        let avg: f64 = flux[lo..hi].iter().sum::<f64>() / (hi - lo) as f64;
        if f > (avg * 1.65).max(0.025) {
            let t = clip_start + (i * hop) as f64 / sample_rate as f64;
            if t - last_beat_t >= min_gap {
                beats.push((t * 100.0).round() / 100.0);
                last_beat_t = t;
            }
        }
    }
    beats
}

/// Locate the PCM `data` chunk payload (offset, length) in a RIFF/WAVE file,
/// skipping any FFmpeg `LIST`/`INFO`/`fact`/`JUNK` chunks before `data`.
fn find_wav_data_chunk_file(f: &mut File) -> Option<(usize, usize)> {
    let total_len = f.metadata().ok()?.len() as usize;
    if total_len < 44 {
        return None;
    }
    f.seek(SeekFrom::Start(0)).ok()?;
    let mut riff = [0u8; 12];
    f.read_exact(&mut riff).ok()?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut hdr = [0u8; 8];
    while pos + 8 <= total_len {
        f.seek(SeekFrom::Start(pos as u64)).ok()?;
        f.read_exact(&mut hdr).ok()?;
        let sz = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
        let payload = pos + 8;
        if &hdr[0..4] == b"data" {
            let avail = total_len.saturating_sub(payload);
            let len = if sz == 0 || sz > avail { avail } else { sz };
            return Some((payload, len));
        }
        // RIFF chunks are word-aligned (padded to even byte boundary)
        let step = sz.saturating_add(sz & 1);
        pos = payload.checked_add(step)?;
    }
    None
}

fn find_wav_data_chunk_bytes(bytes: &[u8]) -> Option<(usize, usize)> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let sz = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]) as usize;
        let payload = pos + 8;
        if &bytes[pos..pos + 4] == b"data" {
            let avail = bytes.len().saturating_sub(payload);
            let len = if sz == 0 || sz > avail { avail } else { sz };
            return Some((payload, len));
        }
        pos = payload.checked_add(sz.saturating_add(sz & 1))?;
    }
    None
}

static WEB_PROXY_CACHE: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
static WEB_PROXY_BUILD_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn probe_video_codec(path: &str) -> String {
    let fp = ffprobe_bin();
    hidden_cmd(&fp)
        .args([
            "-v", "error",
            "-select_streams", "v:0",
            "-show_entries", "stream=codec_name",
            "-of", "csv=p=0",
            path,
        ])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_lowercase())
        .unwrap_or_default()
}

/// Ensure a browser-compatible H.264 yuv420p MP4 exists for live HTML5 <video> preview.
/// H.264 MP4 files are served zero-copy; HEVC/H.265 (e.g. TikTok clips) & MOV/MKV are transparently transcoded once into cache/.
pub fn ensure_web_preview_mp4(cache_dir: &Path, media_id: &str, media_path: &str, kind: &str) -> PathBuf {
    let orig = PathBuf::from(media_path);
    if kind == "audio" || !orig.exists() {
        return orig;
    }
    let cache = WEB_PROXY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(media_id).cloned() {
        if hit.exists() {
            return hit;
        }
    }
    // Serialize proxy transcode so pre-warmer & concurrent <video> requests never race on the same temp file
    let _build_guard = WEB_PROXY_BUILD_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(media_id).cloned() {
        if hit.exists() {
            return hit;
        }
    }
    let ext = orig.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    let codec = probe_video_codec(media_path);
    if ext == "mp4" && codec == "h264" {
        cache.lock().unwrap_or_else(|e| e.into_inner()).insert(media_id.to_string(), orig.clone());
        return orig;
    }

    let _ = fs::create_dir_all(cache_dir);
    let safe: String = media_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    let proxy = cache_dir.join(format!("proxy_{}.mp4", safe));
    if !proxy.exists() || fs::metadata(&proxy).map(|m| m.len()).unwrap_or(0) < 1024 {
        let tmp = cache_dir.join(format!("proxy_{}_{}.tmp.mp4", safe, crate::model::uid("t")));
        let ff = ffmpeg_bin();
        let ok = hidden_cmd(&ff)
            .args([
                "-loglevel", "error", "-y",
                "-i", media_path,
                "-c:v", "libx264", "-preset", "ultrafast", "-crf", "23",
                "-pix_fmt", "yuv420p",
                "-vf", "scale='min(1280,iw)':-2",
                "-an",
                "-movflags", "+faststart",
                tmp.to_str().unwrap_or("proxy.tmp.mp4"),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && tmp.exists() {
            if fs::rename(&tmp, &proxy).is_err() {
                let _ = fs::copy(&tmp, &proxy);
                let _ = fs::remove_file(&tmp);
            }
        } else {
            let _ = fs::remove_file(&tmp);
        }
    }
    let chosen = if proxy.exists() { proxy } else { orig };
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(media_id.to_string(), chosen.clone());
    chosen
}

pub fn ensure_cached_wav(cache_dir: &Path, media_id: &str, media_path: &str) -> Option<PathBuf> {
    let _ = fs::create_dir_all(cache_dir);
    let safe: String = media_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    let wav_out = cache_dir.join(format!("audio_{}.wav", safe));
    if !wav_out.exists() {
        let ff = ffmpeg_bin();
        let _ = hidden_cmd(&ff)
            .args([
                "-loglevel", "error", "-y",
                "-i", media_path,
                "-vn", "-ac", "2", "-ar", "44100", "-f", "wav",
                wav_out.to_str()?,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    if wav_out.exists() { Some(wav_out) } else { None }
}

pub fn detect_beats_from_media(cache_dir: &Path, media_id: &str, media_path: &str, clip_start: f64, in_point: f64, clip_dur: f64) -> Option<Vec<f64>> {
    let wav = ensure_cached_wav(cache_dir, media_id, media_path)?;
    let bytes = fs::read(&wav).ok()?;
    let (off, len) = find_wav_data_chunk_bytes(&bytes)?;
    Some(detect_beats_in_pcm(&bytes[off..off + len], 44100, in_point, clip_start, clip_dur))
}

pub fn compute_wav_peaks(wav_path: &Path, bars: usize) -> Vec<f32> {
    let Ok(bytes) = fs::read(wav_path) else { return vec![0.2; bars]; };
    let Some((off, len)) = find_wav_data_chunk_bytes(&bytes) else {
        return vec![0.2; bars];
    };
    if len < 4 {
        return vec![0.2; bars];
    }
    let pcm = &bytes[off..off + len];
    let total_samples = pcm.len() / 2;
    let step = (total_samples / bars).max(1);
    let mut peaks = Vec::with_capacity(bars);
    let mut mx = 1e-4_f32;
    for b in 0..bars {
        let start = b * step;
        let end = ((b + 1) * step).min(total_samples);
        let mut p = 0.0_f32;
        let stride = ((end - start) / 400).max(1);
        let mut i = start;
        while i < end {
            let s = i16::from_le_bytes([pcm[i * 2], pcm[i * 2 + 1]]) as f32 / 32768.0;
            p = p.max(s.abs());
            i += stride;
        }
        mx = mx.max(p);
        peaks.push(p);
    }
    for v in &mut peaks {
        *v = ((*v / mx).powf(0.75)).clamp(0.12, 0.98);
    }
    peaks
}

/// Compute source video timestamp honoring freeze, speed, and reverse.
pub fn video_source_time(v: &VideoClip, rel_t: f64) -> f64 {
    if v.freeze {
        v.in_point
    } else if v.reverse {
        (v.in_point + (v.duration - rel_t).max(0.0) * v.speed).max(0.0)
    } else {
        (v.in_point + rel_t * v.speed).max(0.0)
    }
}

fn media_has_audio(ffprobe: &str, path: &str) -> bool {
    hidden_cmd(ffprobe)
        .args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=codec_type", "-of", "csv=p=0", path])
        .output()
        .map(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(false)
}

#[inline]
fn mirror_coord(mut v: f32, max_idx: f32) -> f32 {
    if max_idx <= 0.0 {
        return 0.0;
    }
    let period = max_idx * 2.0;
    v = v.rem_euclid(period);
    if v > max_idx {
        period - v
    } else {
        v
    }
}

#[inline]
fn sample_bilinear_rgba(src: &[u8], w: usize, h: usize, sx: f32, sy: f32, edge_mirror: bool, check_alpha_fast: bool) -> [f32; 4] {
    let max_x = (w - 1) as f32;
    let max_y = (h - 1) as f32;
    let (fx_coord, fy_coord) = if sx >= 0.0 && sx <= max_x && sy >= 0.0 && sy <= max_y {
        (sx, sy)
    } else if edge_mirror {
        (mirror_coord(sx, max_x), mirror_coord(sy, max_y))
    } else {
        return [0.0, 0.0, 0.0, 0.0];
    };
    let x0 = (fx_coord as usize).min(w - 1);
    let y0 = (fy_coord as usize).min(h - 1);
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let i00 = (y0 * w + x0) * 4;
    let i10 = (y0 * w + x1) * 4;
    let i01 = (y1 * w + x0) * 4;
    let i11 = (y1 * w + x1) * 4;
    if check_alpha_fast && (src[i00 + 3] | src[i10 + 3] | src[i01 + 3] | src[i11 + 3]) == 0 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let tx = fx_coord - x0 as f32;
    let ty = fy_coord - y0 as f32;
    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;
    let mut out = [0.0_f32; 4];
    for c in 0..4 {
        out[c] = src[i00 + c] as f32 * w00
            + src[i10 + c] as f32 * w10
            + src[i01 + c] as f32 * w01
            + src[i11 + c] as f32 * w11;
    }
    out
}

/// Apply Alight Motion 2.5D Virtual Camera transform (Pan X/Y, Zoom In/Out, Roll, Mirror Tiles, Velocity Motion Blur).
/// When `composite_over` is false, overwrites `dst` (used for base video layer); when true, alpha-blends over `dst` (used for parallax lyrics layer).
#[allow(clippy::too_many_arguments)]
pub fn apply_camera_layer_rgba(
    dst: &mut [u8],
    src: &[u8],
    w: usize,
    h: usize,
    cam: &EvalCamera,
    depth_mult: f64,
    res_scale: f32,
    composite_over: bool,
) {
    if w < 2 || h < 2 || !cam.active {
        return;
    }
    let dm = depth_mult.clamp(0.35, 1.8);
    let rot_dm = dm.clamp(0.45, 1.45);
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let edge_mirror = !composite_over && cam.edge_mirror;

    // Velocity-driven adaptive multi-sample Motion Blur (3 samples keeps GPU export fast & silky)
    let speed_score = (cam.vx.abs() + cam.vy.abs()) * 0.008 + cam.vzoom.abs() * 2.5 + cam.vrot.abs() * 0.05;
    let shutter = cam.motion_blur * 0.022;
    let samples: usize = if cam.motion_blur > 0.03 && speed_score > 0.30 { 3 } else { 1 };

    struct CamPose {
        inv_s: f32,
        cos_a: f32,
        sin_a: f32,
        tx: f32,
        ty: f32,
    }
    let mut poses = Vec::with_capacity(samples);
    for si in 0..samples {
        let dt = if samples == 1 {
            0.0
        } else {
            ((si as f64 / (samples - 1) as f64) - 0.5) * shutter
        };
        let x = cam.x + cam.vx * dt;
        let y = cam.y + cam.vy * dt;
        let z = (cam.zoom + cam.vzoom * dt).clamp(0.25, 4.5);
        let r = cam.rotation + cam.vrot * dt;
        let eff_scale = (1.0 + (z - 1.0) * dm).clamp(0.25, 5.0) as f32;
        let rad = (-r * rot_dm).to_radians() as f32;
        poses.push(CamPose {
            inv_s: 1.0 / eff_scale,
            cos_a: rad.cos(),
            sin_a: rad.sin(),
            tx: (x * dm) as f32 * res_scale,
            ty: (y * dm) as f32 * res_scale,
        });
    }
    let inv_n = 1.0 / (poses.len() as f32);
    let row_bytes = w * 4;
    let threads = thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 12);
    let rows_per_chunk = (h + threads - 1) / threads;

    thread::scope(|sc| {
        for (chunk_idx, dst_chunk) in dst.chunks_mut(rows_per_chunk * row_bytes).enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            let poses_ref = &poses;
            sc.spawn(move || {
                let chunk_rows = dst_chunk.len() / row_bytes;
                for ly in 0..chunk_rows {
                    let y = y_start + ly;
                    let dy = y as f32 - cy;
                    let row_off = ly * row_bytes;
                    for x in 0..w {
                        let dx = x as f32 - cx;
                        let mut acc = [0.0_f32; 4];
                        for p in poses_ref {
                            let ux = (dx * p.cos_a + dy * p.sin_a) * p.inv_s + cx + p.tx;
                            let uy = (-dx * p.sin_a + dy * p.cos_a) * p.inv_s + cy + p.ty;
                            let s = sample_bilinear_rgba(src, w, h, ux, uy, edge_mirror, composite_over);
                            if composite_over {
                                if s[3] > 0.0 {
                                    let a = s[3] / 255.0;
                                    acc[0] += s[0] * a;
                                    acc[1] += s[1] * a;
                                    acc[2] += s[2] * a;
                                    acc[3] += s[3];
                                }
                            } else {
                                acc[0] += s[0];
                                acc[1] += s[1];
                                acc[2] += s[2];
                                acc[3] += s[3];
                            }
                        }
                        let o = row_off + x * 4;
                        if composite_over {
                            let sa = (acc[3] * inv_n / 255.0).clamp(0.0, 1.0);
                            if sa > 0.004 {
                                let sr = (acc[0] * inv_n / sa).clamp(0.0, 255.0);
                                let sg = (acc[1] * inv_n / sa).clamp(0.0, 255.0);
                                let sb = (acc[2] * inv_n / sa).clamp(0.0, 255.0);
                                let inv = 1.0 - sa;
                                dst_chunk[o] = (dst_chunk[o] as f32 * inv + sr * sa).clamp(0.0, 255.0) as u8;
                                dst_chunk[o + 1] = (dst_chunk[o + 1] as f32 * inv + sg * sa).clamp(0.0, 255.0) as u8;
                                dst_chunk[o + 2] = (dst_chunk[o + 2] as f32 * inv + sb * sa).clamp(0.0, 255.0) as u8;
                                dst_chunk[o + 3] = 255;
                            }
                        } else {
                            dst_chunk[o] = (acc[0] * inv_n).clamp(0.0, 255.0) as u8;
                            dst_chunk[o + 1] = (acc[1] * inv_n).clamp(0.0, 255.0) as u8;
                            dst_chunk[o + 2] = (acc[2] * inv_n).clamp(0.0, 255.0) as u8;
                            dst_chunk[o + 3] = 255;
                        }
                    }
                }
            });
        }
    });
}

/// Apply 2.5D Camera (with separate Video Z-depth and Lyrics Z-depth parallax) + render Lyrics cleanly.
pub fn composite_camera_and_lyrics(
    frame_buf: &mut [u8],
    w: usize,
    h: usize,
    res_scale: f32,
    project: &Project,
    fonts: &mut FontEngine,
    time: f64,
) {
    let cam = eval_camera(&project.camera, time);
    if !cam.active {
        fonts.render_lyrics_onto(&project.lyrics_track, time, w, h, res_scale, frame_buf);
        return;
    }
    let video_depth = 1.0 - 0.22 * cam.parallax_depth;
    let text_depth = 1.0 + 0.35 * cam.parallax_depth;

    let video_src = frame_buf.to_vec();
    apply_camera_layer_rgba(frame_buf, &video_src, w, h, &cam, video_depth, res_scale, false);

    let has_active_lyrics = project.lyrics_track.iter().any(|c| time >= c.start && time < c.start + c.duration);
    if has_active_lyrics {
        let mut lyric_layer = vec![0u8; w * h * 4];
        fonts.render_lyrics_onto(&project.lyrics_track, time, w, h, res_scale, &mut lyric_layer);
        apply_camera_layer_rgba(frame_buf, &lyric_layer, w, h, &cam, text_depth, res_scale, true);
    }
}

/// Render a single full-composite preview PNG bytes (video + FX + 2.5D Camera + kinetic lyrics) natively in Rust!
pub fn render_preview_frame_png_bytes(project: &Project, fonts: &mut FontEngine, time: f64, preview_only: bool) -> Result<Vec<u8>, String> {
    let (w, h) = if preview_only {
        let (pw, ph) = preview_dims(project.settings.width, project.settings.height);
        (pw as usize, ph as usize)
    } else {
        (project.settings.width as usize, project.settings.height as usize)
    };
    let (_, ref_h) = preview_dims(project.settings.width, project.settings.height);
    let res_scale = h as f32 / (ref_h.max(1) as f32);
    let mut rgba = vec![0u8; w * h * 4];
    for px in rgba.chunks_exact_mut(4) { px[3] = 255; }

    let ff = ffmpeg_bin();
    let mut vids: Vec<&VideoClip> = project
        .video_track
        .iter()
        .filter(|c| time >= c.start && time < c.start + c.duration)
        .collect();
    vids.sort_by_key(|c| c.layer);

    for v in vids {
        if let Some(m) = project.media.iter().find(|m| m.id == v.media_id) {
            let rel_t = time - v.start;
            let src_t = video_source_time(v, rel_t);
            if let Some(mut frame) = decode_single_frame_rgba(&ff, &m.path, src_t, w, h) {
                apply_video_fx_rgba_opts(&mut frame, w, h, v, rel_t, res_scale, true);
                rgba = frame;
            }
        }
    }

    composite_camera_and_lyrics(&mut rgba, w, h, res_scale, project, fonts, time);

    let mut out = Vec::with_capacity(w * h);
    {
        let mut encoder = png::Encoder::new(&mut out, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Render a single full-composite preview PNG (video + FX + 2.5D Camera + kinetic lyrics) natively in Rust!
pub fn render_preview_frame_png(project: &Project, fonts: &mut FontEngine, time: f64, out_png: &Path) -> Result<(), String> {
    let bytes = render_preview_frame_png_bytes(project, fonts, time, false)?;
    fs::write(out_png, &bytes).map_err(|e| e.to_string())
}

/// Native Rust + FFmpeg GPU-accelerated MP4 Export (custom resolution 480p-4K, 15-120fps, 2-150Mbps, H.264/HEVC)
#[allow(clippy::too_many_arguments)]
pub fn spawn_export_job(
    store: Arc<Mutex<ProjectStore>>,
    builtin_fonts_dir: PathBuf,
    svn_fonts_dir: PathBuf,
    output_name: String,
    output_dir: Option<PathBuf>,
    target_res: u32,
    fps: u32,
    bitrate_mbps: f32,
    codec: String,
    smart_vbr: bool,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
) -> Result<PathBuf, String> {
    let (mut proj, exports_dir) = {
        let mut st = store.lock().unwrap();
        if st.export_state.running {
            return Err("Đang xuất video rồi, vui lòng đợi xong".into());
        }
        let target_dir = output_dir.filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| st.exports_dir.clone());
        if let Err(e) = fs::create_dir_all(&target_dir) {
            return Err(format!("Không tạo được thư mục xuất '{}': {}", target_dir.display(), e));
        }
        st.exports_dir = target_dir.clone();
        st.save_exports_dir_pref();
        st.export_state = ExportProgress {
            running: true,
            progress: 0,
            total: 100,
            status: "Đang kiểm tra GPU & chuẩn bị xuất...".into(),
            last_output: None,
            error: None,
        };
        (st.project.clone(), target_dir)
    };

    let (_, ref_h) = preview_dims(proj.settings.width, proj.settings.height);
    let q_scale = (target_res.clamp(480, 2160) / 2) * 2;
    let aspect = proj.settings.width as f64 / (proj.settings.height.max(1) as f64);
    if aspect >= 1.0 {
        proj.settings.height = q_scale;
        proj.settings.width = (((q_scale as f64 * aspect) / 2.0).round() as u32) * 2;
    } else {
        proj.settings.width = q_scale;
        proj.settings.height = (((q_scale as f64 / aspect) / 2.0).round() as u32) * 2;
    }
    let res_scale = proj.settings.height as f32 / (ref_h.max(1) as f32);
    proj.settings.fps = fps.clamp(15, 120);
    let br_mbps = bitrate_mbps.clamp(2.0, 150.0);

    let safe_name: String = output_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let out_path = exports_dir.join(format!(
        "{}_{}p_{}fps_{}Mbps_{}.mp4",
        if safe_name.is_empty() { "VibeCut" } else { &safe_name },
        q_scale,
        proj.settings.fps,
        br_mbps.round() as u32,
        ts
    ));
    let out_ret = out_path.clone();

    thread::spawn(move || {
        let res = run_native_export(&proj, &builtin_fonts_dir, &svn_fonts_dir, &out_path, br_mbps, &codec, smart_vbr, res_scale, &store, &repaint_ctx);
        let mut st = store.lock().unwrap();
        match res {
            Ok(()) => {
                let sz_mb = fs::metadata(&out_path).map(|m| m.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0);
                st.export_state = ExportProgress {
                    running: false,
                    progress: st.export_state.total,
                    total: st.export_state.total,
                    status: format!("Hoàn tất! ({:.1} MB)", sz_mb),
                    last_output: Some(out_path.to_string_lossy().to_string()),
                    error: None,
                };
                st.set_toast(format!("Đã xuất xong ({:.1} MB): {}", sz_mb, out_path.file_name().and_then(|s| s.to_str()).unwrap_or("video.mp4")), false);
            }
            Err(e) => {
                st.export_state = ExportProgress {
                    running: false,
                    progress: 0,
                    total: 1,
                    status: "Lỗi xuất".into(),
                    last_output: None,
                    error: Some(e.clone()),
                };
                st.set_toast(format!("Lỗi xuất MP4: {}", e), false);
            }
        }
        if let Some(ref ctx) = *repaint_ctx.lock().unwrap() {
            ctx.request_repaint();
        }
    });

    Ok(out_ret)
}

#[allow(clippy::too_many_arguments)]
pub fn run_native_export(
    proj: &Project,
    builtin_fonts_dir: &Path,
    svn_fonts_dir: &Path,
    out_path: &Path,
    bitrate_mbps: f32,
    codec: &str,
    smart_vbr: bool,
    res_scale: f32,
    store: &Arc<Mutex<ProjectStore>>,
    repaint_ctx: &Arc<Mutex<Option<egui::Context>>>,
) -> Result<(), String> {
    let ff = ffmpeg_bin();
    let w = proj.settings.width as usize;
    let h = proj.settings.height as usize;
    let fps = proj.settings.fps.clamp(15, 120);
    let mut total_dur = 2.0_f64;
    for c in &proj.video_track { total_dur = total_dur.max(c.start + c.duration); }
    for c in &proj.audio_track { total_dur = total_dur.max(c.start + c.duration); }
    for c in &proj.lyrics_track { total_dur = total_dur.max(c.start + c.duration); }
    let total_frames = (total_dur * fps as f64).ceil() as u32;

    let (vcodec, hw_tag) = detect_hw_encoder(&ff, codec);
    let mode_tag = if smart_vbr { "Nhẹ & Nét" } else { "CBR" };
    {
        let mut st = store.lock().unwrap();
        st.export_state.total = total_frames;
        st.export_state.status = format!("Đang trộn âm thanh ({} · {})...", hw_tag, mode_tag);
    }

    // Step 1: Mix audio-only to tiny .m4a (0.2s, ~300KB — eliminates huge base_tmp.mp4 intermediate video encode!)
    let tmp_audio = out_path.with_extension("audio_tmp.m4a");
    let has_audio = build_base_audio_m4a(&ff, proj, total_dur, &tmp_audio)?;
    let audio_arg = if has_audio { Some(tmp_audio.as_path()) } else { None };

    // Step 2: Single-pass pipelined video decode -> multi-core Rust FX/Lyrics -> GPU/CPU encode!
    let mut decoder = if !proj.video_track.is_empty() {
        Some(spawn_base_video_pipe(&ff, proj, w, h, fps, total_dur)?)
    } else {
        None
    };

    let enc_args = build_encoder_args(vcodec, w, h, fps, bitrate_mbps, smart_vbr, total_dur, audio_arg, out_path);
    let mut encoder = hidden_cmd(&ff)
        .args(&enc_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Không mở được FFmpeg encoder: {}", e))?;

    let enc_in = encoder.stdin.take().unwrap();
    let frame_bytes = w * h * 4;
    let pool_n = 4usize;

    let (free_tx, free_rx) = mpsc::sync_channel::<Vec<u8>>(pool_n);
    let (dec_tx, dec_rx) = mpsc::sync_channel::<(u32, Vec<u8>)>(pool_n);
    let (enc_tx, enc_rx) = mpsc::sync_channel::<Vec<u8>>(pool_n);
    for _ in 0..pool_n {
        let _ = free_tx.send(vec![0u8; frame_bytes]);
    }

    // Stage 1: Decoder reader thread (overlaps FFmpeg decoding with Rust FX & GPU encoding)
    let mut dec_stdout = decoder.as_mut().and_then(|d| d.stdout.take());
    let reader_handle = thread::spawn(move || {
        for f in 0..total_frames {
            let Ok(mut buf) = free_rx.recv() else { break; };
            if let Some(ref mut out) = dec_stdout {
                if out.read_exact(&mut buf).is_err() {
                    break;
                }
            } else {
                for px in buf.chunks_exact_mut(4) {
                    px[0] = 0; px[1] = 0; px[2] = 0; px[3] = 255;
                }
            }
            if dec_tx.send((f, buf)).is_err() {
                break;
            }
        }
    });

    // Stage 3: Encoder writer thread (keeps GPU/CPU encoder continuously fed and recycles buffers)
    let free_tx_writer = free_tx.clone();
    let writer_handle = thread::spawn(move || {
        let mut enc_in = enc_in;
        while let Ok(buf) = enc_rx.recv() {
            if enc_in.write_all(&buf).is_err() {
                break;
            }
            let _ = free_tx_writer.send(buf);
        }
    });
    drop(free_tx);

    // Stage 2: Multi-core Rust Video FX + Kinetic Lyrics
    let mut fonts = FontEngine::new(builtin_fonts_dir, svn_fonts_dir);
    let t_start = Instant::now();
    while let Ok((f, mut frame_buf)) = dec_rx.recv() {
        let t = f as f64 / fps as f64;
        if let Some(top_v) = proj
            .video_track
            .iter()
            .filter(|c| t >= c.start && t < c.start + c.duration)
            .max_by_key(|c| c.layer)
        {
            apply_video_fx_rgba_opts(&mut frame_buf, w, h, top_v, t - top_v.start, res_scale, false);
        }
        composite_camera_and_lyrics(&mut frame_buf, w, h, res_scale, proj, &mut fonts, t);
        if enc_tx.send(frame_buf).is_err() {
            break;
        }
        if f % 8 == 0 || f + 1 == total_frames {
            let el = t_start.elapsed().as_secs_f64().max(0.05);
            let cur_fps = (f + 1) as f64 / el;
            let mut st = store.lock().unwrap();
            st.export_state.progress = f + 1;
            st.export_state.status = format!("{} · khung {}/{} ({:.0} fps)", hw_tag, f + 1, total_frames, cur_fps);
            if let Some(ref c) = *repaint_ctx.lock().unwrap() {
                c.request_repaint();
            }
        }
    }

    drop(enc_tx);
    let _ = reader_handle.join();
    let _ = writer_handle.join();
    if let Some(mut d) = decoder {
        let _ = d.wait();
    }
    let out = encoder.wait_with_output().map_err(|e| e.to_string())?;
    if has_audio {
        let _ = fs::remove_file(&tmp_audio);
    }
    if !out.status.success() {
        let err_txt: String = String::from_utf8_lossy(&out.stderr).chars().take(320).collect();
        return Err(if err_txt.trim().is_empty() {
            format!("FFmpeg encode thất bại ({})", vcodec)
        } else {
            format!("FFmpeg ({}) lỗi: {}", vcodec, err_txt.trim())
        });
    }
    Ok(())
}

/// Pipe base composed video (trim/speed/reverse/freeze/scale/flip/blend) straight to raw RGBA stdout — zero intermediate MP4!
fn spawn_base_video_pipe(ff: &str, proj: &Project, w: usize, h: usize, fps: u32, total_dur: f64) -> Result<Child, String> {
    let mut args: Vec<String> = vec![
        "-loglevel".into(), "error".into(),
        "-threads".into(), "0".into(),
        "-f".into(), "lavfi".into(), "-i".into(), format!("color=c=black:s={}x{}:r={}:d={:.3}", w, h, fps, total_dur),
    ];
    let mut filters: Vec<String> = Vec::new();
    let mut cur_v = "[0:v]".to_string();
    let mut in_idx = 1usize;

    let mut vids = proj.video_track.clone();
    vids.sort_by(|a, b| a.layer.cmp(&b.layer).then(a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal)));

    for (vi, c) in vids.iter().enumerate() {
        let Some(m) = proj.media.iter().find(|m| m.id == c.media_id) else { continue; };
        args.extend(["-i".into(), m.path.clone()]);
        let src = format!("[{}:v]", in_idx);
        in_idx += 1;

        let speed = c.speed.max(0.25);
        let src_dur = (c.duration * speed).max(0.1);
        let mut chain = if c.freeze {
            format!(
                "{}trim=start={:.3}:duration=0.05,setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop_duration={:.3}",
                src, c.in_point, c.duration
            )
        } else {
            format!(
                "{}trim=start={:.3}:duration={:.3},setpts=(PTS-STARTPTS)/{:.4}",
                src, c.in_point, src_dur, speed
            )
        };
        if c.reverse && !c.freeze {
            chain.push_str(",reverse");
        }
        chain.push_str(&format!(
            ",scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},fps={}",
            w, h, w, h, fps
        ));
        if c.flip_h { chain.push_str(",hflip"); }
        if c.flip_v { chain.push_str(",vflip"); }
        chain.push_str(&format!(",setpts=PTS+{:.3}/TB[v{}]", c.start, vi));
        filters.push(chain);

        let next_v = format!("[ov{}]", vi);
        let end_t = c.start + c.duration;
        if c.layer > 0 && matches!(c.blend_mode.as_str(), "screen" | "multiply" | "overlay" | "addition") {
            filters.push(format!(
                "{}[v{}]blend=all_mode={}:enable='between(t,{:.3},{:.3})'{}",
                cur_v, vi, c.blend_mode, c.start, end_t, next_v
            ));
        } else {
            filters.push(format!(
                "{}[v{}]overlay=eof_action=pass:enable='between(t,{:.3},{:.3})'{}",
                cur_v, vi, c.start, end_t, next_v
            ));
        }
        cur_v = next_v;
    }

    if !filters.is_empty() {
        args.extend(["-filter_complex".into(), filters.join(";")]);
    }
    args.extend([
        "-map".into(), cur_v,
        "-an".into(),
        "-t".into(), format!("{:.3}", total_dur),
        "-f".into(), "rawvideo".into(),
        "-pix_fmt".into(), "rgba".into(),
        "pipe:1".into(),
    ]);

    hidden_cmd(ff)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Không mở được FFmpeg video pipe: {}", e))
}

/// Mix all timeline audio tracks + unmuted video clip audio into a tiny AAC .m4a (copied directly into final MP4).
fn build_base_audio_m4a(ff: &str, proj: &Project, total_dur: f64, out_m4a: &Path) -> Result<bool, String> {
    let ffprobe = ffprobe_bin();
    let mut args: Vec<String> = vec!["-loglevel".into(), "error".into(), "-y".into()];
    let mut filters: Vec<String> = Vec::new();
    let mut a_labels: Vec<String> = Vec::new();
    let mut in_idx = 0usize;

    let mut vids = proj.video_track.clone();
    vids.sort_by(|a, b| a.layer.cmp(&b.layer).then(a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal)));

    for (vi, c) in vids.iter().enumerate() {
        if c.muted || c.volume <= 0.01 || c.freeze {
            continue;
        }
        let Some(m) = proj.media.iter().find(|m| m.id == c.media_id) else { continue; };
        if !media_has_audio(&ffprobe, &m.path) {
            continue;
        }
        args.extend(["-i".into(), m.path.clone()]);
        let src = format!("[{}:a]", in_idx);
        in_idx += 1;
        let speed = c.speed.clamp(0.5, 2.0);
        let src_dur = (c.duration * c.speed.max(0.25)).max(0.1);
        let delay_ms = (c.start * 1000.0).round() as u64;
        let mut chain = format!(
            "{}atrim=start={:.3}:duration={:.3},asetpts=PTS-STARTPTS,volume={:.3}",
            src, c.in_point, src_dur, c.volume
        );
        if (speed - 1.0).abs() > 0.01 {
            chain.push_str(&format!(",atempo={:.3}", speed));
        }
        if c.reverse {
            chain.push_str(",areverse");
        }
        chain.push_str(&format!(",adelay={}|{}[va{}]", delay_ms, delay_ms, vi));
        filters.push(chain);
        a_labels.push(format!("[va{}]", vi));
    }

    for (ai, a) in proj.audio_track.iter().enumerate() {
        let Some(m) = proj.media.iter().find(|m| m.id == a.media_id) else { continue; };
        args.extend(["-i".into(), m.path.clone()]);
        let src = format!("[{}:a]", in_idx);
        in_idx += 1;

        let mut chain = format!(
            "{}atrim=start={:.3}:duration={:.3},asetpts=PTS-STARTPTS,volume={:.3}",
            src, a.in_point, a.duration, a.volume
        );
        match a.audio_fx.as_str() {
            "bass_boost" => chain.push_str(",bass=g=8:f=90:w=0.6"),
            "slowed_reverb" => chain.push_str(",aecho=0.8:0.88:60:0.45"),
            "telephone" => chain.push_str(",highpass=f=400,lowpass=f=2800"),
            "denoise" => chain.push_str(",highpass=f=90,lowpass=f=12000"),
            "chipmunk" => chain.push_str(",asetrate=44100*1.32,aresample=44100"),
            _ => {}
        }
        if a.fade_in > 0.01 {
            chain.push_str(&format!(",afade=t=in:st=0:d={:.3}", a.fade_in));
        }
        if a.fade_out > 0.01 {
            chain.push_str(&format!(",afade=t=out:st={:.3}:d={:.3}", (a.duration - a.fade_out).max(0.0), a.fade_out));
        }
        let delay_ms = (a.start * 1000.0).round() as u64;
        chain.push_str(&format!(",adelay={}|{}[a{}]", delay_ms, delay_ms, ai));
        filters.push(chain);
        a_labels.push(format!("[a{}]", ai));
    }

    if a_labels.is_empty() {
        return Ok(false);
    }
    if a_labels.len() == 1 {
        filters.push(format!("{}anull[aout]", a_labels[0]));
    } else {
        filters.push(format!("{}amix=inputs={}:normalize=0[aout]", a_labels.join(""), a_labels.len()));
    }

    args.extend([
        "-filter_complex".into(), filters.join(";"),
        "-map".into(), "[aout]".into(),
        "-vn".into(),
        "-c:a".into(), "aac".into(), "-b:a".into(), "192k".into(),
        "-t".into(), format!("{:.3}", total_dur),
        out_m4a.to_string_lossy().to_string(),
    ]);

    let out = hidden_cmd(ff).args(&args).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).chars().take(400).collect());
    }
    Ok(true)
}

#[derive(Debug, Clone)]
pub struct PhoneVideo {
    pub name: String,
    pub remote_path: String,
    pub duration_sec: f64,
    pub size_mb: f64,
}

pub fn adb_list_phone_videos(limit: usize) -> Result<Vec<PhoneVideo>, String> {
    let adb = adb_bin();
    if !adb.exists() {
        return Err("Chưa có ADB tại ~/.local/platform-tools/adb.exe".into());
    }
    let q = format!(
        "content query --uri content://media/external/video/media --projection _id:_display_name:relative_path:duration:_size --sort '_id DESC' | head -n {}",
        limit.min(30)
    );
    let out = hidden_cmd(adb.to_str().unwrap())
        .args(["shell", &q])
        .output()
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut rows = Vec::new();
    for line in stdout.lines() {
        let get_field = |key: &str| -> Option<String> {
            let needle = format!("{}=", key);
            let pos = line.find(&needle)?;
            let rest = &line[pos + needle.len()..];
            let end = rest.find(',').unwrap_or(rest.len());
            Some(rest[..end].trim().to_string())
        };
        if let (Some(name), Some(rel)) = (get_field("_display_name"), get_field("relative_path")) {
            let dur = get_field("duration").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) / 1000.0;
            let sz = get_field("_size").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) / (1024.0 * 1024.0);
            rows.push(PhoneVideo {
                remote_path: format!("/sdcard/{}{}", rel, name),
                name,
                duration_sec: (dur * 10.0).round() / 10.0,
                size_mb: (sz * 100.0).round() / 100.0,
            });
        }
    }
    Ok(rows)
}

pub fn adb_pull_phone_video(remote_path: &str, uploads_dir: &Path) -> Result<MediaItem, String> {
    let adb = adb_bin();
    if !adb.exists() {
        return Err("Chưa có ADB".into());
    }
    let _ = fs::create_dir_all(uploads_dir);
    let fname = Path::new(remote_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("phone_clip.mp4")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' })
        .collect::<String>();
    let local = uploads_dir.join(&fname);
    let out = hidden_cmd(adb.to_str().unwrap())
        .args(["pull", remote_path, local.to_str().unwrap()])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).to_string());
    }
    Ok(probe_media(local.to_str().unwrap()))
}

pub const LATEST_EXE_URL: &str = "https://github.com/LilCal1609/vibecut-rust/releases/latest/download/VibeCut.exe";

static UPDATE_STATE: OnceLock<Mutex<(bool, String)>> = OnceLock::new();

fn update_state_lock() -> &'static Mutex<(bool, String)> {
    UPDATE_STATE.get_or_init(|| Mutex::new((false, String::new())))
}

pub fn self_update_status() -> (bool, String) {
    update_state_lock().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Download the latest VibeCut.exe from GitHub Releases and overwrite the current executable in place.
/// Returns false if an update is already running.
pub fn spawn_self_update(store: Arc<Mutex<ProjectStore>>, repaint_ctx: Arc<Mutex<Option<egui::Context>>>) -> bool {
    {
        let mut us = update_state_lock().lock().unwrap_or_else(|e| e.into_inner());
        if us.0 {
            return false;
        }
        us.0 = true;
        us.1 = "Đang tải bản VibeCut.exe mới nhất từ GitHub...".into();
    }
    {
        let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
        st.set_toast("Đang tải bản VibeCut.exe mới nhất từ GitHub...", false);
    }
    thread::spawn(move || {
        let Ok(cur_exe) = std::env::current_exe() else {
            let mut us = update_state_lock().lock().unwrap_or_else(|e| e.into_inner());
            us.0 = false;
            us.1 = "Không xác định được đường dẫn VibeCut.exe".into();
            return;
        };
        let Some(dir) = cur_exe.parent() else { return; };
        let tmp_new = dir.join("VibeCut.exe.new");
        let backup_dir = dir.join("_trash_backup");
        let _ = fs::create_dir_all(&backup_dir);
        let backup_old = backup_dir.join("VibeCut_prev.exe");

        let dl = hidden_cmd("curl.exe")
            .args(["-fsSL", "--connect-timeout", "15", "-o", tmp_new.to_str().unwrap_or("VibeCut.exe.new"), LATEST_EXE_URL])
            .output();

        let ok_size = tmp_new.metadata().map(|m| m.len()).unwrap_or(0);
        match dl {
            Ok(o) if o.status.success() && ok_size > 5_000_000 => {
                {
                    let mut us = update_state_lock().lock().unwrap_or_else(|e| e.into_inner());
                    us.1 = format!("Tải xong ({:.1} MB)! Đang cập nhật đè & khởi động lại...", ok_size as f64 / (1024.0 * 1024.0));
                }
                thread::sleep(Duration::from_millis(450));
                let bat = format!(
                    "timeout /t 2 /nobreak >nul & move /Y \"{}\" \"{}\" >nul 2>&1 & move /Y \"{}\" \"{}\" >nul & start \"\" \"{}\"",
                    cur_exe.display(),
                    backup_old.display(),
                    tmp_new.display(),
                    cur_exe.display(),
                    cur_exe.display()
                );
                let _ = hidden_cmd("cmd.exe").args(["/C", &bat]).spawn();
                std::process::exit(0);
            }
            _ => {
                let _ = fs::remove_file(&tmp_new);
                {
                    let mut us = update_state_lock().lock().unwrap_or_else(|e| e.into_inner());
                    us.0 = false;
                    us.1 = "Không tải được bản cập nhật (kiểm tra mạng)".into();
                }
                let mut st = store.lock().unwrap_or_else(|e| e.into_inner());
                st.set_toast("Không tải được bản cập nhật (kiểm tra mạng)", false);
                if let Some(ref c) = *repaint_ctx.lock().unwrap_or_else(|e| e.into_inner()) {
                    c.request_repaint();
                }
            }
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::Source;

    #[test]
    fn parses_wav_data_chunk_after_ffmpeg_list_metadata() {
        // Synthetic WAV matching FFmpeg's RIFF -> fmt -> LIST(INFO) -> data layout
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&0u32.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&[1, 0, 2, 0, 0x44, 0xAC, 0, 0, 0x10, 0xB1, 2, 0, 4, 0, 16, 0]);
        // Odd-sized LIST chunk to test word-alignment padding too
        let list_payload = b"INFOISFT\x05\0\0\0Lavf\0";
        wav.extend_from_slice(b"LIST");
        wav.extend_from_slice(&(list_payload.len() as u32).to_le_bytes());
        wav.extend_from_slice(list_payload);
        if list_payload.len() % 2 == 1 {
            wav.push(0);
        }
        wav.extend_from_slice(b"data");
        let pcm_samples: [i16; 4] = [1000, -1000, 2000, -2000];
        wav.extend_from_slice(&((pcm_samples.len() * 2) as u32).to_le_bytes());
        let expected_off = wav.len();
        for s in pcm_samples {
            wav.extend_from_slice(&s.to_le_bytes());
        }
        let riff_sz = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&riff_sz.to_le_bytes());

        let (off, len) = find_wav_data_chunk_bytes(&wav).expect("data chunk must be found after LIST");
        assert_eq!(off, expected_off);
        assert_eq!(len, 8);

        // Also verify real cached FFmpeg WAV if present in workspace cache
        let cached = PathBuf::from("cache").join("audio_m_song.wav");
        if cached.exists() {
            let mut f = File::open(&cached).unwrap();
            let (doff, dlen) = find_wav_data_chunk_file(&mut f).expect("cached wav data chunk");
            assert!(doff > 44, "FFmpeg cached wav had LIST chunk before data (off={})", doff);
            assert!(dlen > 176_400, "cached wav should have >1s of PCM audio");
            let skip = (5.0 * 176_400.0) as usize & !3;
            let mut slice = vec![0u8; 4096];
            f.seek(SeekFrom::Start((doff + skip) as u64)).unwrap();
            f.read_exact(&mut slice).unwrap();
            let samples: Vec<i16> = slice.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
            let max_amp = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            assert!(max_amp > 50, "PCM slice at t=5s should contain audible signal");
            let buf = rodio::buffer::SamplesBuffer::new(2, 44100, samples);
            assert_eq!(buf.channels(), 2);
            assert_eq!(buf.sample_rate(), 44100);
        }
    }

    #[test]
    fn all_video_filters_transform_pixels_cleanly() {
        let base_clip = VideoClip {
            id: "v_test".into(), media_id: "m1".into(), label: "test".into(),
            start: 0.0, duration: 5.0, in_point: 0.0, speed: 1.0, volume: 0.0, muted: true,
            brightness: 0.0, contrast: 1.0, saturation: 1.0, vignette: 0.0, blur: 0.0,
            rgb_glitch: 0.0, flip_h: false, flip_v: false, reverse: false, freeze: false,
            blend_mode: "normal".into(), transition_in: "none".into(), transition_dur: 0.35,
            filter: "none".into(), filter_intensity: 0.9, layer: 0, keyframes: vec![],
        };
        let (w, h) = (32usize, 24usize);
        let mut orig = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                orig[o] = (60 + x * 5) as u8;
                orig[o + 1] = (90 + y * 4) as u8;
                orig[o + 2] = (140 - x * 2) as u8;
                orig[o + 3] = 255;
            }
        }
        assert!(VIDEO_FILTERS.len() >= 16);
        for f in VIDEO_FILTERS {
            let mut buf = orig.clone();
            let mut c = base_clip.clone();
            c.filter = f.id.into();
            apply_video_fx_rgba(&mut buf, w, h, &c, 0.5);
            if f.id != "none" {
                assert_ne!(buf, orig, "filter '{}' must visibly alter pixels", f.id);
            }
        }
    }

    #[test]
    fn rgb_glitch_video_keyframes_and_reverse_time_work() {
        let mut c = VideoClip {
            id: "v_fx".into(), media_id: "m1".into(), label: "fx".into(),
            start: 0.0, duration: 4.0, in_point: 1.0, speed: 1.0, volume: 1.0, muted: false,
            brightness: 0.0, contrast: 1.0, saturation: 1.0, vignette: 0.0, blur: 0.0,
            rgb_glitch: 6.0, flip_h: false, flip_v: false, reverse: true, freeze: false,
            blend_mode: "normal".into(), transition_in: "none".into(), transition_dur: 0.35,
            filter: "none".into(), filter_intensity: 0.85, layer: 0, keyframes: vec![],
        };
        assert!((video_source_time(&c, 1.0) - 4.0).abs() < 1e-6);
        c.reverse = false;
        assert!((video_source_time(&c, 1.0) - 2.0).abs() < 1e-6);
        c.freeze = true;
        assert!((video_source_time(&c, 1.0) - 1.0).abs() < 1e-6);

        let (w, h) = (32usize, 24usize);
        let mut orig = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                orig[o] = if x < 16 { 240 } else { 10 };
                orig[o + 1] = 100;
                orig[o + 2] = if x < 16 { 20 } else { 230 };
                orig[o + 3] = 255;
            }
        }
        let mut glitched = orig.clone();
        apply_video_fx_rgba(&mut glitched, w, h, &c, 0.5);
        assert_ne!(glitched, orig, "rgb_glitch slider must shift R/B channels");

        c.rgb_glitch = 0.0;
        c.keyframes.push(crate::model::Keyframe {
            time: 0.0, x: Some(6.0), y: Some(0.0), scale: Some(1.2), rotation: Some(12.0),
            opacity: Some(1.0), glow: None, easing: None,
        });
        let mut transformed = orig.clone();
        apply_video_fx_rgba(&mut transformed, w, h, &c, 0.5);
        assert_ne!(transformed, orig, "video keyframe transform must alter pixels");

        // All 6 non-none video transitions visibly transform early frames
        c.keyframes.clear();
        for tr in ["fade", "flash", "zoom_in", "zoom_out", "slide_left", "blur_in"] {
            let mut tr_clip = c.clone();
            tr_clip.transition_in = tr.into();
            tr_clip.transition_dur = 0.6;
            let mut buf = orig.clone();
            apply_video_fx_rgba(&mut buf, w, h, &tr_clip, 0.12);
            assert_ne!(buf, orig, "transition '{}' must visibly transform frame", tr);
        }

        // Synthetic 120 BPM drum pulse (beats every 0.5s for 3s at 44100Hz stereo s16le)
        let sr = 44100usize;
        let total_frames = sr * 3;
        let mut pcm = vec![0u8; total_frames * 4];
        for beat_i in 1..6 {
            let f0 = beat_i * (sr / 2); // 0.5s, 1.0s, 1.5s, 2.0s, 2.5s
            for k in 0..2200 {
                let idx = (f0 + k) * 4;
                if idx + 4 <= pcm.len() {
                    let s = (24000.0 * (k as f64 * 0.08).sin()) as i16;
                    let b = s.to_le_bytes();
                    pcm[idx] = b[0]; pcm[idx + 1] = b[1];
                    pcm[idx + 2] = b[0]; pcm[idx + 3] = b[1];
                }
            }
        }
        let beats = detect_beats_in_pcm(&pcm, sr, 0.0, 0.0, 3.0);
        assert!(beats.len() >= 4, "expected >=4 detected beats from 120 BPM pulse, got {:?}", beats);
    }

    #[test]
    fn encoder_args_and_drive_listing_work() {
        let drives = list_available_drives();
        assert!(!drives.is_empty(), "should detect at least one drive root");

        let out = PathBuf::from(r"D:\VibeCut_Exports\demo.mp4");
        let audio = PathBuf::from(r"D:\VibeCut_Exports\demo.audio_tmp.m4a");
        let qsv_vbr = build_encoder_args("h264_qsv", 1920, 1080, 60, 12.0, true, 20.0, Some(&audio), &out);
        assert!(qsv_vbr.contains(&"h264_qsv".to_string()));
        assert!(qsv_vbr.contains(&"-global_quality".to_string()));
        assert!(qsv_vbr.contains(&"nv12".to_string()));
        assert!(qsv_vbr.contains(&"copy".to_string()));

        let x264_cbr = build_encoder_args("libx264", 1920, 1080, 30, 20.0, false, 15.0, None, &out);
        assert!(x264_cbr.contains(&"-b:v".to_string()));
        assert!(x264_cbr.contains(&"yuv420p".to_string()));

        let hevc = build_encoder_args("hevc_nvenc", 2560, 1440, 60, 15.0, true, 10.0, None, &out);
        assert!(hevc.contains(&"-tag:v".to_string()));
        assert!(hevc.contains(&"-cq".to_string()));
    }

    #[test]
    fn camera_25d_transform_parallax_and_motion_blur_render_cleanly() {
        let (w, h) = (64usize, 48usize);
        let mut src = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                src[o] = ((x * 4) % 255) as u8;
                src[o + 1] = ((y * 5) % 255) as u8;
                src[o + 2] = if x > 32 { 220 } else { 30 };
                src[o + 3] = 255;
            }
        }
        let cam = EvalCamera {
            active: true,
            x: 14.0,
            y: -8.0,
            zoom: 1.35,
            rotation: 6.0,
            vx: 180.0,
            vy: -40.0,
            vzoom: 1.2,
            vrot: 15.0,
            parallax_depth: 0.5,
            motion_blur: 0.7,
            edge_mirror: true,
        };
        let mut dst = vec![0u8; w * h * 4];
        apply_camera_layer_rgba(&mut dst, &src, w, h, &cam, 0.89, 1.0, false);
        assert_ne!(dst, src, "2.5D camera transform must visibly pan/zoom/rotate pixels");
        assert!(dst.chunks_exact(4).all(|px| px[3] == 255), "base video layer must remain opaque");

        // Alpha-composited parallax overlay (simulating lyrics floating closer in Z)
        let mut lyric = vec![0u8; w * h * 4];
        for y in 18..30 {
            for x in 20..44 {
                let o = (y * w + x) * 4;
                lyric[o] = 255; lyric[o + 1] = 255; lyric[o + 2] = 255; lyric[o + 3] = 255;
            }
        }
        let before = dst.clone();
        apply_camera_layer_rgba(&mut dst, &lyric, w, h, &cam, 1.18, 1.0, true);
        assert_ne!(dst, before, "parallax lyric layer must composite over transformed video");

        // Verify HEVC video proxy conversion produces browser-playable H.264 if sample TikTok clip exists
        let user = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
        let sample_hevc = PathBuf::from(&user)
            .join(".gemini").join("antigravity").join("scratch").join("lyrics-capcut").join("clips")
            .join("GTok-B32266DA-AC66-42BF-872D-E0395B39B1A4.mp4");
        if sample_hevc.exists() {
            let tmp_cache = std::env::temp_dir().join(format!("vibecut_proxy_test_{}", crate::model::uid("p")));
            let proxy = ensure_web_preview_mp4(&tmp_cache, "test_hevc_1", sample_hevc.to_str().unwrap(), "video");
            assert!(proxy.exists(), "proxy mp4 must exist");
            assert_eq!(probe_video_codec(proxy.to_str().unwrap()), "h264", "HEVC clip must be transcoded to H.264 for HTML5 preview");
            let _ = fs::remove_dir_all(&tmp_cache);
        }
    }
}
