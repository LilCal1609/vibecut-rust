use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettings {
    #[serde(default = "def_width")]
    pub width: u32,
    #[serde(default = "def_height")]
    pub height: u32,
    #[serde(default = "def_fps")]
    pub fps: u32,
    #[serde(default = "def_aspect")]
    pub aspect: String,
    #[serde(default)]
    pub codec: Option<String>,
}

fn def_width() -> u32 { 960 }
fn def_height() -> u32 { 720 }
fn def_fps() -> u32 { 30 }
fn def_aspect() -> String { "4:3".to_string() }
fn def_one_f64() -> f64 { 1.0 }
fn def_filter_intensity() -> f64 { 0.85 }
fn def_true() -> bool { true }
fn def_normal() -> String { "normal".to_string() }
fn def_none() -> String { "none".to_string() }
fn def_line() -> String { "line".to_string() }
fn def_sans() -> String { "sans".to_string() }
fn def_black() -> String { "#000000".to_string() }
fn def_base_size() -> f64 { 42.0 }
fn def_plate_radius() -> f64 { 10.0 }
fn def_anim_dur() -> f64 { 0.35 }
fn def_editor_mode() -> String { "capcut".to_string() }
fn def_bezier() -> [f64; 4] { [0.25, 0.1, 0.25, 1.0] }
fn def_parallax() -> f64 { 0.35 }
fn def_motion_blur() -> f64 { 0.45 }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraKeyframe {
    #[serde(default)]
    pub time: f64,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default = "def_one_f64")]
    pub z: f64,
    #[serde(default)]
    pub rotation: f64,
    /// Outgoing cubic-bezier curve [x1, y1, x2, y2] to the next keyframe (supports Alight Motion overshoot y in -0.8..1.8)
    #[serde(default = "def_bezier")]
    pub bezier: [f64; 4],
}

impl Default for CameraKeyframe {
    fn default() -> Self {
        Self { time: 0.0, x: 0.0, y: 0.0, z: 1.0, rotation: 0.0, bezier: def_bezier() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraTrack {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "def_parallax")]
    pub parallax_depth: f64,
    #[serde(default = "def_motion_blur")]
    pub motion_blur: f64,
    #[serde(default = "def_true")]
    pub edge_mirror: bool,
    #[serde(default)]
    pub keyframes: Vec<CameraKeyframe>,
}

impl Default for CameraTrack {
    fn default() -> Self {
        Self {
            enabled: false,
            parallax_depth: def_parallax(),
            motion_blur: def_motion_blur(),
            edge_mirror: true,
            keyframes: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EvalCamera {
    pub active: bool,
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
    pub rotation: f64,
    pub vx: f64,
    pub vy: f64,
    pub vzoom: f64,
    pub vrot: f64,
    pub parallax_depth: f64,
    pub motion_blur: f64,
    pub edge_mirror: bool,
}

impl Default for EvalCamera {
    fn default() -> Self {
        Self {
            active: false,
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            rotation: 0.0,
            vx: 0.0,
            vy: 0.0,
            vzoom: 0.0,
            vrot: 0.0,
            parallax_depth: 0.35,
            motion_blur: 0.45,
            edge_mirror: true,
        }
    }
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self { width: 960, height: 720, fps: 30, aspect: "4:3".into(), codec: None }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaItem {
    pub id: String,
    pub name: String,
    #[serde(default = "def_video_kind")]
    pub kind: String,
    pub path: String,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

fn def_video_kind() -> String { "video".to_string() }

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Keyframe {
    #[serde(default)]
    pub time: f64,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub scale: Option<f64>,
    #[serde(default)]
    pub rotation: Option<f64>,
    #[serde(default)]
    pub opacity: Option<f64>,
    #[serde(default)]
    pub glow: Option<f64>,
    #[serde(default)]
    pub easing: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoClip {
    pub id: String,
    pub media_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub start: f64,
    #[serde(default = "def_one_f64")]
    pub duration: f64,
    #[serde(default)]
    pub in_point: f64,
    #[serde(default = "def_one_f64")]
    pub speed: f64,
    #[serde(default)]
    pub volume: f64,
    #[serde(default = "def_true")]
    pub muted: bool,
    #[serde(default)]
    pub brightness: f64,
    #[serde(default = "def_one_f64")]
    pub contrast: f64,
    #[serde(default = "def_one_f64")]
    pub saturation: f64,
    #[serde(default)]
    pub vignette: f64,
    #[serde(default)]
    pub blur: f64,
    #[serde(default)]
    pub rgb_glitch: f64,
    #[serde(default)]
    pub flip_h: bool,
    #[serde(default)]
    pub flip_v: bool,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub freeze: bool,
    #[serde(default = "def_normal")]
    pub blend_mode: String,
    #[serde(default = "def_none")]
    pub transition_in: String,
    #[serde(default = "def_anim_dur")]
    pub transition_dur: f64,
    #[serde(default = "def_none")]
    pub filter: String,
    #[serde(default = "def_filter_intensity")]
    pub filter_intensity: f64,
    #[serde(default)]
    pub layer: usize,
    #[serde(default)]
    pub keyframes: Vec<Keyframe>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioClip {
    pub id: String,
    pub media_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub start: f64,
    #[serde(default = "def_one_f64")]
    pub duration: f64,
    #[serde(default)]
    pub in_point: f64,
    #[serde(default = "def_one_f64")]
    pub volume: f64,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    #[serde(default = "def_normal")]
    pub audio_fx: String,
    #[serde(default)]
    pub layer: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricToken {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub appear_offset: f64,
    #[serde(default)]
    pub font: Option<String>,
    #[serde(default)]
    pub size: Option<f64>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub glow_color: Option<String>,
    #[serde(default)]
    pub glow_radius: Option<f64>,
    #[serde(default)]
    pub dy: Option<f64>,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub uppercase: bool,
    #[serde(default)]
    pub weight: Option<u32>,
    #[serde(default)]
    pub stroke_width: Option<f64>,
    #[serde(default)]
    pub stroke_color: Option<String>,
    #[serde(default)]
    pub letter_spacing: Option<f64>,
    #[serde(default)]
    pub effect: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StackedAccent {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub appear_offset: f64,
    #[serde(default)]
    pub dx: f64,
    #[serde(default)]
    pub dy: f64,
    #[serde(default)]
    pub font: Option<String>,
    #[serde(default)]
    pub size: Option<f64>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub glow_color: Option<String>,
    #[serde(default)]
    pub glow_radius: Option<f64>,
    #[serde(default)]
    pub opacity: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricCue {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub start: f64,
    #[serde(default = "def_one_f64")]
    pub duration: f64,
    #[serde(default = "def_line")]
    pub mode: String,
    #[serde(default = "def_sans")]
    pub base_font: String,
    #[serde(default = "def_base_size")]
    pub base_size: f64,
    #[serde(default)]
    pub spacing: Option<f64>,
    #[serde(default)]
    pub y_offset: f64,
    #[serde(default)]
    pub blackout: f64,
    #[serde(default)]
    pub overlay_text: Option<String>,
    #[serde(default)]
    pub overlay_appear: Option<f64>,
    #[serde(default)]
    pub overlay_font: Option<String>,
    #[serde(default)]
    pub overlay_size: Option<f64>,
    #[serde(default)]
    pub overlay_color: Option<String>,
    #[serde(default)]
    pub overlay_glow: Option<String>,
    #[serde(default)]
    pub overlay_glow_radius: Option<f64>,
    #[serde(default)]
    pub overlay_opacity: Option<f64>,
    #[serde(default)]
    pub overlay_y_offset: Option<f64>,
    #[serde(default)]
    pub stacked_accents: Vec<StackedAccent>,
    #[serde(default)]
    pub tokens: Vec<LyricToken>,
    #[serde(default)]
    pub keyframes: Vec<Keyframe>,
    #[serde(default = "def_none")]
    pub anim_in: String,
    #[serde(default = "def_none")]
    pub anim_out: String,
    #[serde(default = "def_none")]
    pub anim_loop: String,
    #[serde(default = "def_anim_dur")]
    pub anim_in_dur: f64,
    #[serde(default = "def_anim_dur")]
    pub anim_out_dur: f64,
    #[serde(default)]
    pub plate_opacity: f64,
    #[serde(default = "def_black")]
    pub plate_color: String,
    #[serde(default = "def_plate_radius")]
    pub plate_radius: f64,
    #[serde(default)]
    pub layer: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub settings: ProjectSettings,
    #[serde(default)]
    pub media: Vec<MediaItem>,
    #[serde(default)]
    pub video_track: Vec<VideoClip>,
    #[serde(default)]
    pub audio_track: Vec<AudioClip>,
    #[serde(default)]
    pub lyrics_track: Vec<LyricCue>,
    #[serde(default)]
    pub markers: Vec<f64>,
    #[serde(default = "def_editor_mode")]
    pub editor_mode: String,
    #[serde(default)]
    pub camera: CameraTrack,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            id: "untitled".into(),
            name: "Dự án VibeCut mới".into(),
            settings: ProjectSettings::default(),
            media: vec![],
            video_track: vec![],
            audio_track: vec![],
            lyrics_track: vec![],
            markers: vec![],
            editor_mode: def_editor_mode(),
            camera: CameraTrack::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Lyrics,
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub track: TrackKind,
    pub id: String,
}

#[derive(Debug, Clone, Copy)]
pub struct EvalTransform {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub glow: f64,
}

impl Default for EvalTransform {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0, opacity: 1.0, glow: 1.0 }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AnimEval {
    pub dx: f64,
    pub dy: f64,
    pub scale: f64,
    pub opacity: f64,
    pub blur: f64,
    pub glow: f64,
}

static UID_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn uid(prefix: &str) -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let seq = UID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{}_{:x}_{:x}", prefix, ms & 0xFFFF_FFFF, seq)
}

pub fn clamp_f64(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

pub fn apply_easing(x: f64, easing: &str) -> f64 {
    let x = clamp_f64(x, 0.0, 1.0);
    match easing {
        "linear" => x,
        "ease_in" => x * x * x,
        "ease_in_out" => {
            if x < 0.5 { 4.0 * x * x * x } else { 1.0 - (-2.0 * x + 2.0).powi(3) / 2.0 }
        }
        "back_out" => {
            let c1 = 1.70158;
            let c3 = c1 + 1.0;
            1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
        }
        _ => 1.0 - (1.0 - x).powi(3),
    }
}

/// Evaluate an Alight Motion style cubic-bezier timing curve P0=(0,0), P1=(x1,y1), P2=(x2,y2), P3=(1,1).
/// Uses Newton-Raphson with bisection fallback; allows overshoot y values outside [0, 1].
pub fn eval_cubic_bezier(x: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    if x <= 0.0 { return 0.0; }
    if x >= 1.0 { return 1.0; }
    let cx1 = clamp_f64(x1, 0.0, 1.0);
    let cx2 = clamp_f64(x2, 0.0, 1.0);
    let cy1 = clamp_f64(y1, -1.0, 2.0);
    let cy2 = clamp_f64(y2, -1.0, 2.0);
    if (cx1 - cy1).abs() < 1e-6 && (cx2 - cy2).abs() < 1e-6 {
        return x;
    }
    let sample_x = |u: f64| -> f64 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * cx1 + 3.0 * inv * u * u * cx2 + u * u * u
    };
    let sample_dx = |u: f64| -> f64 {
        let inv = 1.0 - u;
        3.0 * inv * inv * cx1 + 6.0 * inv * u * (cx2 - cx1) + 3.0 * u * u * (1.0 - cx2)
    };
    let sample_y = |u: f64| -> f64 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * cy1 + 3.0 * inv * u * u * cy2 + u * u * u
    };

    let mut u = x;
    for _ in 0..8 {
        let err = sample_x(u) - x;
        if err.abs() < 1e-6 {
            return sample_y(u);
        }
        let d = sample_dx(u);
        if d.abs() < 1e-6 {
            break;
        }
        u = clamp_f64(u - err / d, 0.0, 1.0);
    }
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if sample_x(mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    sample_y(0.5 * (lo + hi))
}

fn eval_camera_pose(kfs: &[CameraKeyframe], t: f64) -> (f64, f64, f64, f64) {
    if kfs.is_empty() {
        return (0.0, 0.0, 1.0, 0.0);
    }
    if t <= kfs[0].time {
        let k = &kfs[0];
        return (k.x, k.y, clamp_f64(k.z, 0.3, 4.0), k.rotation);
    }
    let last = &kfs[kfs.len() - 1];
    if t >= last.time {
        return (last.x, last.y, clamp_f64(last.z, 0.3, 4.0), last.rotation);
    }
    for i in 0..kfs.len() - 1 {
        let k0 = &kfs[i];
        let k1 = &kfs[i + 1];
        if t >= k0.time && t <= k1.time {
            let frac = (t - k0.time) / (k1.time - k0.time).max(1e-6);
            let [x1, y1, x2, y2] = k0.bezier;
            let p = eval_cubic_bezier(frac, x1, y1, x2, y2);
            let x = k0.x + (k1.x - k0.x) * p;
            let y = k0.y + (k1.y - k0.y) * p;
            let z = clamp_f64(k0.z + (k1.z - k0.z) * p, 0.3, 4.0);
            let rot = k0.rotation + (k1.rotation - k0.rotation) * p;
            return (x, y, z, rot);
        }
    }
    (0.0, 0.0, 1.0, 0.0)
}

/// Evaluate camera position, zoom, roll, and instantaneous velocity (for motion blur) at timeline time `t`.
pub fn eval_camera(track: &CameraTrack, t: f64) -> EvalCamera {
    if !track.enabled || track.keyframes.is_empty() {
        return EvalCamera {
            active: false,
            parallax_depth: clamp_f64(track.parallax_depth, 0.0, 1.0),
            motion_blur: clamp_f64(track.motion_blur, 0.0, 1.0),
            edge_mirror: track.edge_mirror,
            ..EvalCamera::default()
        };
    }
    let mut kfs = track.keyframes.clone();
    kfs.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    let (x, y, zoom, rotation) = eval_camera_pose(&kfs, t);
    let dt = 0.016_f64;
    let (x_prev, y_prev, z_prev, r_prev) = eval_camera_pose(&kfs, (t - dt).max(0.0));
    let (x_next, y_next, z_next, r_next) = eval_camera_pose(&kfs, t + dt);
    let span = (t + dt) - (t - dt).max(0.0);
    let inv = if span > 1e-5 { 1.0 / span } else { 0.0 };
    let vx = (x_next - x_prev) * inv;
    let vy = (y_next - y_prev) * inv;
    let vzoom = (z_next - z_prev) * inv;
    let vrot = (r_next - r_prev) * inv;
    let is_identity = x.abs() < 0.05
        && y.abs() < 0.05
        && (zoom - 1.0).abs() < 0.002
        && rotation.abs() < 0.05
        && vx.abs() < 1.0
        && vy.abs() < 1.0
        && vzoom.abs() < 0.02
        && vrot.abs() < 0.5;
    EvalCamera {
        active: !is_identity,
        x,
        y,
        zoom,
        rotation,
        vx,
        vy,
        vzoom,
        vrot,
        parallax_depth: clamp_f64(track.parallax_depth, 0.0, 1.0),
        motion_blur: clamp_f64(track.motion_blur, 0.0, 1.0),
        edge_mirror: track.edge_mirror,
    }
}

pub fn upsert_camera_keyframe(track: &mut CameraTrack, kf: CameraKeyframe) {
    track.enabled = true;
    if let Some(ex) = track.keyframes.iter_mut().find(|k| (k.time - kf.time).abs() < 0.03) {
        *ex = kf;
    } else {
        track.keyframes.push(kf);
        track.keyframes.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    }
}

/// Apply 1-click Alight Motion style Camera presets right at `at_time` (or across `markers`).
pub fn apply_camera_preset(track: &mut CameraTrack, preset: &str, at_time: f64, markers: &[f64]) -> usize {
    track.enabled = true;
    let t0 = (at_time.max(0.0) * 100.0).round() / 100.0;
    let snap_am: [f64; 4] = [0.16, 1.0, 0.30, 1.0];
    let smooth: [f64; 4] = [0.42, 0.0, 0.20, 1.0];
    let whip: [f64; 4] = [0.76, 0.0, 0.24, 1.0];
    let bounce: [f64; 4] = [0.34, 1.45, 0.64, 1.0];
    if matches!(preset, "auto_beat_cam" | "reset") {
        track.keyframes.clear();
    }
    let mut added = 0usize;
    let mut put = |t: f64, x: f64, y: f64, z: f64, r: f64, bz: [f64; 4]| {
        upsert_camera_keyframe(track, CameraKeyframe {
            time: (t.max(0.0) * 100.0).round() / 100.0,
            x, y, z, rotation: r, bezier: bz,
        });
        added += 1;
    };

    match preset {
        "beat_zoom_in" => {
            put(t0, 0.0, 0.0, 1.0, 0.0, snap_am);
            put(t0 + 0.14, 0.0, -8.0, 1.38, -2.5, smooth);
            put(t0 + 0.55, 0.0, 0.0, 1.05, 0.0, smooth);
        }
        "zoom_out_reveal" => {
            put(t0, 0.0, 0.0, 1.65, 3.0, snap_am);
            put(t0 + 0.65, 0.0, 0.0, 1.0, 0.0, smooth);
        }
        "pull_far" => {
            put(t0, 0.0, 0.0, 1.0, 0.0, smooth);
            put(t0 + 0.55, 0.0, 0.0, 0.72, 0.0, smooth);
            put(t0 + 1.25, 0.0, 0.0, 1.0, 0.0, snap_am);
        }
        "pan_left_right" => {
            put(t0, -140.0, 0.0, 1.22, -2.0, whip);
            put(t0 + 0.85, 140.0, 0.0, 1.22, 2.0, smooth);
            put(t0 + 1.35, 0.0, 0.0, 1.0, 0.0, smooth);
        }
        "pan_right_left" => {
            put(t0, 140.0, 0.0, 1.22, 2.0, whip);
            put(t0 + 0.85, -140.0, 0.0, 1.22, -2.0, smooth);
            put(t0 + 1.35, 0.0, 0.0, 1.0, 0.0, smooth);
        }
        "pan_up_down" => {
            put(t0, 0.0, -110.0, 1.24, 0.0, whip);
            put(t0 + 0.85, 0.0, 110.0, 1.24, 0.0, smooth);
            put(t0 + 1.35, 0.0, 0.0, 1.0, 0.0, smooth);
        }
        "dutch_beat" => {
            put(t0, 0.0, 0.0, 1.08, 0.0, snap_am);
            put(t0 + 0.22, 32.0, -12.0, 1.28, -9.0, bounce);
            put(t0 + 0.56, -32.0, 12.0, 1.28, 9.0, smooth);
            put(t0 + 0.95, 0.0, 0.0, 1.0, 0.0, smooth);
        }
        "handheld_float" => {
            let pts = [
                (0.0, 0.0, 0.0, 1.08, 0.0),
                (0.6, 26.0, -14.0, 1.12, 1.6),
                (1.2, -22.0, 18.0, 1.09, -1.8),
                (1.8, 18.0, 12.0, 1.13, 1.2),
                (2.4, 0.0, 0.0, 1.08, 0.0),
            ];
            for (dt, x, y, z, r) in pts {
                put(t0 + dt, x, y, z, r, smooth);
            }
        }
        "auto_beat_cam" => {
            let beats: Vec<f64> = if !markers.is_empty() {
                markers.iter().copied().take(24).collect()
            } else {
                (0..10).map(|i| i as f64 * 1.0).collect()
            };
            put(0.0, 0.0, 0.0, 1.0, 0.0, snap_am);
            for (i, &bt) in beats.iter().enumerate() {
                let dir = if i % 2 == 0 { 1.0 } else { -1.0 };
                let pan_x = dir * 42.0;
                let pan_y = if i % 3 == 0 { -22.0 } else { 14.0 };
                let z = if i % 4 == 0 { 1.34 } else { 1.20 };
                let rot = dir * 3.5;
                if bt > 0.12 {
                    put(bt - 0.08, pan_x * 0.15, 0.0, 1.04, 0.0, snap_am);
                }
                put(bt + 0.04, pan_x, pan_y, z, rot, smooth);
            }
            if let Some(&last_b) = beats.last() {
                put(last_b + 0.7, 0.0, 0.0, 1.0, 0.0, smooth);
            }
        }
        "reset" => {
            put(0.0, 0.0, 0.0, 1.0, 0.0, smooth);
        }
        _ => {
            put(t0, 0.0, 0.0, 1.2, 0.0, snap_am);
        }
    }
    added
}

pub fn eval_keyframes(keyframes: &[Keyframe], rel_t: f64) -> EvalTransform {
    let mut res = EvalTransform::default();
    if keyframes.is_empty() {
        return res;
    }
    let mut kfs = keyframes.to_vec();
    kfs.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));

    if rel_t <= kfs[0].time {
        let k = &kfs[0];
        if let Some(v) = k.x { res.x = v; }
        if let Some(v) = k.y { res.y = v; }
        if let Some(v) = k.scale { res.scale = v; }
        if let Some(v) = k.rotation { res.rotation = v; }
        if let Some(v) = k.opacity { res.opacity = v; }
        if let Some(v) = k.glow { res.glow = v; }
        return res;
    }
    let last = &kfs[kfs.length_minus_one()];
    if rel_t >= last.time {
        if let Some(v) = last.x { res.x = v; }
        if let Some(v) = last.y { res.y = v; }
        if let Some(v) = last.scale { res.scale = v; }
        if let Some(v) = last.rotation { res.rotation = v; }
        if let Some(v) = last.opacity { res.opacity = v; }
        if let Some(v) = last.glow { res.glow = v; }
        return res;
    }
    for i in 0..kfs.len() - 1 {
        let k0 = &kfs[i];
        let k1 = &kfs[i + 1];
        if rel_t >= k0.time && rel_t <= k1.time {
            let ease = k1.easing.as_deref().or(k0.easing.as_deref()).unwrap_or("ease_out");
            let p = apply_easing((rel_t - k0.time) / (k1.time - k0.time).max(1e-6), ease);
            let lerp = |a: Option<f64>, b: Option<f64>, def: f64| -> f64 {
                let v0 = a.unwrap_or(def);
                let v1 = b.unwrap_or(v0);
                v0 + (v1 - v0) * p
            };
            res.x = lerp(k0.x, k1.x, res.x);
            res.y = lerp(k0.y, k1.y, res.y);
            res.scale = lerp(k0.scale, k1.scale, res.scale);
            res.rotation = lerp(k0.rotation, k1.rotation, res.rotation);
            res.opacity = lerp(k0.opacity, k1.opacity, res.opacity);
            res.glow = lerp(k0.glow, k1.glow, res.glow);
            return res;
        }
    }
    res
}

trait VecLastIdx {
    fn length_minus_one(&self) -> usize;
}
impl<T> VecLastIdx for Vec<T> {
    fn length_minus_one(&self) -> usize { self.len().saturating_sub(1) }
}

pub fn eval_animation(cue: &LyricCue, rel_t: f64, dur: f64) -> AnimEval {
    let mut out = AnimEval { dx: 0.0, dy: 0.0, scale: 1.0, opacity: 1.0, blur: 0.0, glow: 1.0 };
    let in_dur = cue.anim_in_dur.max(0.05);
    let out_dur = cue.anim_out_dur.max(0.05);

    if cue.anim_in != "none" && rel_t < in_dur {
        let p = apply_easing(rel_t / in_dur, if cue.anim_in == "pop" { "back_out" } else { "ease_out" });
        match cue.anim_in.as_str() {
            "fade" => out.opacity *= p,
            "pop" => { out.scale *= 0.45 + 0.55 * p; out.opacity *= clamp_f64(rel_t / (in_dur * 0.5), 0.0, 1.0); }
            "slide_up" => { out.dy += (1.0 - p) * 60.0; out.opacity *= p; }
            "slide_down" => { out.dy -= (1.0 - p) * 60.0; out.opacity *= p; }
            "slide_left" => { out.dx += (1.0 - p) * 90.0; out.opacity *= p; }
            "slide_right" => { out.dx -= (1.0 - p) * 90.0; out.opacity *= p; }
            "blur_in" => { out.blur += (1.0 - p) * 14.0; out.opacity *= p; }
            _ => {}
        }
    }
    let rem = dur - rel_t;
    if cue.anim_out != "none" && rem < out_dur {
        let p = apply_easing(rem / out_dur, "ease_out");
        match cue.anim_out.as_str() {
            "fade" => out.opacity *= p,
            "zoom_out" => { out.scale *= 0.55 + 0.45 * p; out.opacity *= p; }
            "slide_up" => { out.dy -= (1.0 - p) * 55.0; out.opacity *= p; }
            "slide_down" => { out.dy += (1.0 - p) * 55.0; out.opacity *= p; }
            "blur_out" => { out.blur += (1.0 - p) * 14.0; out.opacity *= p; }
            _ => {}
        }
    }
    match cue.anim_loop.as_str() {
        "pulse" => out.scale *= 1.0 + 0.055 * (rel_t * 6.5).sin(),
        "float" => out.dy += 8.0 * (rel_t * 3.2).sin(),
        "shake" => { out.dx += 5.0 * (rel_t * 32.0).sin(); out.dy += 3.5 * (rel_t * 27.0).cos(); }
        "glow_pulse" => out.glow *= 0.75 + 0.55 * (0.5 + 0.5 * (rel_t * 6.0).sin()),
        _ => {}
    }
    out
}

pub fn parse_hex_color(hex: &str) -> [u8; 3] {
    let s = hex.trim().trim_start_matches('#');
    if s.len() >= 6 {
        let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(255);
        let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(255);
        let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(255);
        return [r, g, b];
    }
    [255, 255, 255]
}

pub fn to_hex_color(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

pub fn aspect_dims(aspect: &str) -> (u32, u32) {
    match aspect {
        "9:16" => (720, 1280),
        "16:9" => (1280, 720),
        "1:1" => (1080, 1080),
        _ => (960, 720),
    }
}

/// Aspect-preserving preview buffer dimensions bounded within 960x720 (always even for FFmpeg/YUV).
pub fn preview_dims(settings_w: u32, settings_h: u32) -> (usize, usize) {
    let sw = settings_w.max(2) as f64;
    let sh = settings_h.max(2) as f64;
    let scale = (960.0 / sw).min(720.0 / sh).min(1.0);
    let pw = (((sw * scale) / 2.0).round() as usize * 2).max(2);
    let ph = (((sh * scale) / 2.0).round() as usize * 2).max(2);
    (pw, ph)
}

pub fn parse_srt_or_lrc(content: &str) -> Vec<LyricCue> {
    let mut cues = Vec::new();
    let trimmed = content.trim();
    if trimmed.contains("-->") {
        // SRT parser
        for block in trimmed.split("\r\n\r\n").flat_map(|b| b.split("\n\n")) {
            let lines: Vec<&str> = block.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
            if let Some(ti) = lines.iter().position(|l| l.contains("-->")) {
                let parts: Vec<&str> = lines[ti].split("-->").collect();
                if parts.len() == 2 {
                    if let (Some(st), Some(en)) = (parse_srt_ts(parts[0]), parse_srt_ts(parts[1])) {
                        let txt = lines[ti + 1..].join(" ");
                        if !txt.is_empty() {
                            cues.push(make_simple_cue(st, (en - st).max(0.3), &txt));
                        }
                    }
                }
            }
        }
    } else {
        // LRC parser: [mm:ss.xx] line
        let mut timed: Vec<(f64, String)> = Vec::new();
        for line in trimmed.lines() {
            let l = line.trim();
            if l.starts_with('[') {
                if let Some(end_b) = l.find(']') {
                    let ts = &l[1..end_b];
                    let txt = l[end_b + 1..].trim();
                    if let Some(sec) = parse_lrc_ts(ts) {
                        if !txt.is_empty() {
                            timed.push((sec, txt.to_string()));
                        }
                    }
                }
            }
        }
        timed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for i in 0..timed.len() {
            let st = timed[i].0;
            let en = if i + 1 < timed.len() { timed[i + 1].0 } else { st + 2.5 };
            cues.push(make_simple_cue(st, (en - st).max(0.4).min(8.0), &timed[i].1));
        }
    }
    cues
}

fn parse_srt_ts(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let p: Vec<&str> = s.split(':').collect();
    if p.len() == 3 {
        let h: f64 = p[0].parse().ok()?;
        let m: f64 = p[1].parse().ok()?;
        let sec: f64 = p[2].parse().ok()?;
        return Some(h * 3600.0 + m * 60.0 + sec);
    }
    None
}

fn parse_lrc_ts(s: &str) -> Option<f64> {
    let p: Vec<&str> = s.split(':').collect();
    if p.len() == 2 {
        let m: f64 = p[0].parse().ok()?;
        let sec: f64 = p[1].parse().ok()?;
        return Some(m * 60.0 + sec);
    }
    None
}

fn fmt_srt_ts(sec: f64) -> String {
    let ms_total = (sec.max(0.0) * 1000.0).round() as u64;
    let h = ms_total / 3_600_000;
    let m = (ms_total % 3_600_000) / 60_000;
    let s = (ms_total % 60_000) / 1000;
    let ms = ms_total % 1000;
    format!("{:02}:{:02}:{:02},{:03}", h, m, s, ms)
}

/// Export all timeline lyric cues into a standard SubRip (.srt) string sorted by start time.
pub fn export_srt(cues: &[LyricCue]) -> String {
    let mut sorted: Vec<&LyricCue> = cues.iter().collect();
    sorted.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = String::new();
    for (i, c) in sorted.iter().enumerate() {
        let txt = if c.tokens.is_empty() {
            c.label.clone()
        } else {
            c.tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ")
        };
        if txt.trim().is_empty() {
            continue;
        }
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            fmt_srt_ts(c.start),
            fmt_srt_ts(c.start + c.duration.max(0.1)),
            txt.trim()
        ));
    }
    out
}

pub fn make_simple_cue(start: f64, duration: f64, text: &str) -> LyricCue {
    let words: Vec<&str> = text.split_whitespace().collect();
    let step = if words.len() > 1 { (duration * 0.55) / (words.len() as f64) } else { 0.0 };
    let tokens = if words.is_empty() {
        vec![default_token(text, 0.0)]
    } else {
        words.iter().enumerate().map(|(i, w)| default_token(w, (i as f64 * step * 100.0).round() / 100.0)).collect()
    };
    LyricCue {
        id: uid("l"),
        label: text.to_string(),
        start: (start * 1000.0).round() / 1000.0,
        duration: (duration * 1000.0).round() / 1000.0,
        mode: "line".into(),
        base_font: "sans".into(),
        base_size: 42.0,
        spacing: Some(14.0),
        y_offset: 0.0,
        blackout: 0.0,
        overlay_text: None,
        overlay_appear: None,
        overlay_font: None,
        overlay_size: None,
        overlay_color: None,
        overlay_glow: None,
        overlay_glow_radius: None,
        overlay_opacity: None,
        overlay_y_offset: None,
        stacked_accents: vec![],
        tokens,
        keyframes: vec![],
        anim_in: "none".into(),
        anim_out: "none".into(),
        anim_loop: "none".into(),
        anim_in_dur: 0.35,
        anim_out_dur: 0.35,
        plate_opacity: 0.0,
        plate_color: "#000000".into(),
        plate_radius: 10.0,
        layer: 0,
    }
}

pub fn default_token(text: &str, appear_offset: f64) -> LyricToken {
    LyricToken {
        text: text.to_string(),
        appear_offset,
        font: Some("sans".into()),
        size: Some(42.0),
        color: Some("#ffffff".into()),
        glow_color: Some("#ffffff".into()),
        glow_radius: Some(10.0),
        dy: None,
        bold: false,
        italic: false,
        underline: false,
        uppercase: false,
        weight: None,
        stroke_width: Some(0.0),
        stroke_color: Some("#000000".into()),
        letter_spacing: Some(0.0),
        effect: None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExportProgress {
    pub running: bool,
    pub progress: u32,
    pub total: u32,
    pub status: String,
    pub last_output: Option<String>,
    pub error: Option<String>,
}

pub struct ProjectStore {
    pub project: Project,
    pub projects_dir: PathBuf,
    pub exports_dir: PathBuf,
    pub undo_stack: VecDeque<String>,
    pub redo_stack: VecDeque<String>,
    pub export_state: ExportProgress,
    pub toast: Option<(String, bool, f64)>, // (text, is_mcp, timestamp)
    pub revision: u64,
}

impl ProjectStore {
    pub fn new(projects_dir: PathBuf, exports_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&projects_dir);
        let prefs_exports = Self::read_saved_exports_dir(&projects_dir).unwrap_or(exports_dir);
        let _ = fs::create_dir_all(&prefs_exports);
        let mut store = Self {
            project: Project::default(),
            projects_dir,
            exports_dir: prefs_exports,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            export_state: ExportProgress::default(),
            toast: None,
            revision: 1,
        };
        store.load_default_or_latest();
        store
    }

    fn prefs_path(projects_dir: &Path) -> PathBuf {
        projects_dir.join("_vibecut_prefs.json")
    }

    fn read_saved_exports_dir(projects_dir: &Path) -> Option<PathBuf> {
        let raw = fs::read_to_string(Self::prefs_path(projects_dir)).ok()?;
        let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
        let s = val.get("lastExportsDir")?.as_str()?;
        if s.trim().is_empty() { return None; }
        let p = PathBuf::from(s);
        // Only restore if its drive root still exists
        if p.ancestors().last().map(|r| r.exists()).unwrap_or(false) {
            Some(p)
        } else {
            None
        }
    }

    pub fn save_exports_dir_pref(&self) {
        let val = serde_json::json!({ "lastExportsDir": self.exports_dir.to_string_lossy() });
        if let Ok(txt) = serde_json::to_string_pretty(&val) {
            let _ = fs::write(Self::prefs_path(&self.projects_dir), txt);
        }
    }

    pub fn load_default_or_latest(&mut self) {
        let starter = self.projects_dir.join("khong-cam-xuc-kiddi.json");
        if starter.exists() {
            if let Ok(raw) = fs::read_to_string(&starter) {
                if let Ok(p) = serde_json::from_str::<Project>(&raw) {
                    self.project = p;
                    return;
                }
            }
        }
        if let Ok(entries) = fs::read_dir(&self.projects_dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("json")
                    && !p.file_name().and_then(|s| s.to_str()).unwrap_or("").starts_with('_')
                {
                    if let Ok(raw) = fs::read_to_string(&p) {
                        if let Ok(proj) = serde_json::from_str::<Project>(&raw) {
                            self.project = proj;
                            return;
                        }
                    }
                }
            }
        }
    }

    pub fn total_duration(&self) -> f64 {
        let mut end = 5.0_f64;
        for c in &self.project.video_track { end = end.max(c.start + c.duration); }
        for c in &self.project.audio_track { end = end.max(c.start + c.duration); }
        for c in &self.project.lyrics_track { end = end.max(c.start + c.duration); }
        (end * 100.0).round() / 100.0
    }

    pub fn snapshot_undo(&mut self) {
        if let Ok(s) = serde_json::to_string(&self.project) {
            self.undo_stack.push_back(s);
            if self.undo_stack.len() > 60 {
                self.undo_stack.pop_front();
            }
            self.redo_stack.clear();
        }
    }

    pub fn persist(&mut self) {
        self.revision += 1;
        let safe_id: String = self.project.id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
        let fp = self.projects_dir.join(format!("{}.json", if safe_id.is_empty() { "project" } else { &safe_id }));
        if let Ok(json) = serde_json::to_string_pretty(&self.project) {
            // Write atomically via temp file + rename so crashes never truncate the project file
            let tmp = fp.with_extension("json.tmp");
            if fs::write(&tmp, &json).is_ok() {
                if fs::rename(&tmp, &fp).is_err() {
                    let _ = fs::write(&fp, &json);
                    let _ = fs::remove_file(&tmp);
                }
            }
        }
    }

    pub fn set_toast(&mut self, msg: impl Into<String>, is_mcp: bool) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        self.toast = Some((msg.into(), is_mcp, now));
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_stack.pop_back() {
            if let Ok(cur) = serde_json::to_string(&self.project) {
                self.redo_stack.push_back(cur);
            }
            if let Ok(p) = serde_json::from_str::<Project>(&prev) {
                self.project = p;
                self.persist();
                self.set_toast("Hoàn tác (Undo)", false);
                return true;
            }
        }
        false
    }

    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo_stack.pop_back() {
            if let Ok(cur) = serde_json::to_string(&self.project) {
                self.undo_stack.push_back(cur);
            }
            if let Ok(p) = serde_json::from_str::<Project>(&next) {
                self.project = p;
                self.persist();
                self.set_toast("Làm lại (Redo)", false);
                return true;
            }
        }
        false
    }

    pub fn list_projects(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(&self.projects_dir) {
            for e in rd.flatten() {
                if let Some(name) = e.file_name().to_str() {
                    if name.ends_with(".json") && !name.starts_with('_') {
                        out.push(name.trim_end_matches(".json").to_string());
                    }
                }
            }
        }
        out.sort();
        out
    }

    pub fn load_project(&mut self, id: &str) -> Result<(), String> {
        if id.trim().is_empty() || id.contains("..") || id.contains('/') || id.contains('\\') || id.contains(':') {
            return Err("Mã dự án không hợp lệ".into());
        }
        let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
        let fp = self.projects_dir.join(format!("{}.json", safe));
        let raw = fs::read_to_string(&fp).map_err(|_| format!("Không tìm thấy dự án: {}", id))?;
        let p: Project = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        self.snapshot_undo();
        self.project = p;
        self.revision += 1;
        self.set_toast(format!("Đã mở: {}", self.project.name), false);
        Ok(())
    }

    pub fn split_item(&mut self, id: &str, at_time: f64) -> Result<(TrackKind, String), String> {
        if let Some(idx) = self.project.lyrics_track.iter().position(|c| c.id == id) {
            let c = self.project.lyrics_track[idx].clone();
            if at_time <= c.start + 0.05 || at_time >= c.start + c.duration - 0.05 {
                return Err("Đầu phát phải nằm bên trong đoạn cần tách".into());
            }
            self.snapshot_undo();
            let left_dur = ((at_time - c.start) * 1000.0).round() / 1000.0;
            let right_dur = ((c.duration - left_dur) * 1000.0).round() / 1000.0;
            let mut left = c.clone();
            let mut right = c.clone();
            right.id = uid("l");
            right.start = (at_time * 1000.0).round() / 1000.0;
            right.duration = right_dur;
            left.duration = left_dur;

            let left_toks: Vec<LyricToken> = c.tokens.iter().filter(|t| t.appear_offset < left_dur).cloned().collect();
            let right_toks: Vec<LyricToken> = c.tokens.iter().filter(|t| t.appear_offset >= left_dur).map(|t| {
                let mut nt = t.clone();
                nt.appear_offset = ((nt.appear_offset - left_dur) * 1000.0).round() / 1000.0;
                nt
            }).collect();
            if !left_toks.is_empty() && !right_toks.is_empty() {
                left.tokens = left_toks;
                right.tokens = right_toks;
            } else {
                right.tokens = c.tokens.iter().map(|t| { let mut nt = t.clone(); nt.appear_offset = 0.0; nt }).collect();
            }
            left.label = left.tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
            right.label = right.tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
            right.keyframes = c.keyframes.iter().filter(|k| k.time >= left_dur).map(|k| {
                let mut nk = k.clone();
                nk.time = ((nk.time - left_dur) * 1000.0).round() / 1000.0;
                nk
            }).collect();
            left.keyframes = c.keyframes.iter().filter(|k| k.time <= left_dur).cloned().collect();

            let rid = right.id.clone();
            self.project.lyrics_track[idx] = left;
            self.project.lyrics_track.insert(idx + 1, right);
            self.persist();
            self.set_toast(format!("Đã tách văn bản tại {:.2}s", at_time), false);
            return Ok((TrackKind::Lyrics, rid));
        }

        if let Some(idx) = self.project.video_track.iter().position(|c| c.id == id) {
            let c = self.project.video_track[idx].clone();
            if at_time <= c.start + 0.05 || at_time >= c.start + c.duration - 0.05 {
                return Err("Đầu phát phải nằm bên trong đoạn video cần tách".into());
            }
            self.snapshot_undo();
            let left_dur = ((at_time - c.start) * 1000.0).round() / 1000.0;
            let right_dur = ((c.duration - left_dur) * 1000.0).round() / 1000.0;
            let mut left = c.clone();
            let mut right = c.clone();
            right.id = uid("v");
            right.start = (at_time * 1000.0).round() / 1000.0;
            right.duration = right_dur;
            right.in_point = ((c.in_point + left_dur * c.speed) * 1000.0).round() / 1000.0;
            right.keyframes = c.keyframes.iter().filter(|k| k.time >= left_dur).map(|k| {
                let mut nk = k.clone();
                nk.time = ((nk.time - left_dur) * 1000.0).round() / 1000.0;
                nk
            }).collect();
            left.keyframes = c.keyframes.iter().filter(|k| k.time <= left_dur).cloned().collect();
            left.duration = left_dur;

            let rid = right.id.clone();
            self.project.video_track[idx] = left;
            self.project.video_track.insert(idx + 1, right);
            self.persist();
            self.set_toast(format!("Đã tách video tại {:.2}s", at_time), false);
            return Ok((TrackKind::Video, rid));
        }

        if let Some(idx) = self.project.audio_track.iter().position(|c| c.id == id) {
            let c = self.project.audio_track[idx].clone();
            if at_time <= c.start + 0.05 || at_time >= c.start + c.duration - 0.05 {
                return Err("Đầu phát phải nằm bên trong đoạn âm thanh cần tách".into());
            }
            self.snapshot_undo();
            let left_dur = ((at_time - c.start) * 1000.0).round() / 1000.0;
            let right_dur = ((c.duration - left_dur) * 1000.0).round() / 1000.0;
            let mut left = c.clone();
            let mut right = c.clone();
            right.id = uid("a");
            right.start = (at_time * 1000.0).round() / 1000.0;
            right.duration = right_dur;
            right.in_point = ((c.in_point + left_dur) * 1000.0).round() / 1000.0;
            right.fade_in = 0.0;
            left.fade_out = 0.0;
            left.duration = left_dur;

            let rid = right.id.clone();
            self.project.audio_track[idx] = left;
            self.project.audio_track.insert(idx + 1, right);
            self.persist();
            self.set_toast(format!("Đã tách âm thanh tại {:.2}s", at_time), false);
            return Ok((TrackKind::Audio, rid));
        }

        Err(format!("Không tìm thấy item {}", id))
    }

    pub fn duplicate_item(&mut self, id: &str) -> Result<(TrackKind, String), String> {
        if let Some(c) = self.project.lyrics_track.iter().find(|x| x.id == id).cloned() {
            self.snapshot_undo();
            let mut cl = c;
            cl.id = uid("l");
            cl.start = ((cl.start + cl.duration) * 1000.0).round() / 1000.0;
            let nid = cl.id.clone();
            self.project.lyrics_track.push(cl);
            self.persist();
            self.set_toast("Đã nhân đôi văn bản", false);
            return Ok((TrackKind::Lyrics, nid));
        }
        if let Some(c) = self.project.video_track.iter().find(|x| x.id == id).cloned() {
            self.snapshot_undo();
            let mut cl = c;
            cl.id = uid("v");
            cl.start = ((cl.start + cl.duration) * 1000.0).round() / 1000.0;
            let nid = cl.id.clone();
            self.project.video_track.push(cl);
            self.persist();
            self.set_toast("Đã nhân đôi video", false);
            return Ok((TrackKind::Video, nid));
        }
        if let Some(c) = self.project.audio_track.iter().find(|x| x.id == id).cloned() {
            self.snapshot_undo();
            let mut cl = c;
            cl.id = uid("a");
            cl.start = ((cl.start + cl.duration) * 1000.0).round() / 1000.0;
            let nid = cl.id.clone();
            self.project.audio_track.push(cl);
            self.persist();
            self.set_toast("Đã nhân đôi âm thanh", false);
            return Ok((TrackKind::Audio, nid));
        }
        Err(format!("Không tìm thấy item {}", id))
    }

    pub fn freeze_frame(&mut self, video_id: &str, at_time: f64, hold_dur: f64) -> Result<String, String> {
        let clip = self.project.video_track.iter().find(|c| c.id == video_id).cloned()
            .ok_or_else(|| format!("Không tìm thấy video {}", video_id))?;
        self.snapshot_undo();
        let rel = clamp_f64(at_time - clip.start, 0.0, clip.duration);
        let freeze_sec = ((clip.in_point + rel * clip.speed) * 1000.0).round() / 1000.0;
        let mut frozen = clip;
        frozen.id = uid("v");
        frozen.label = format!("{} (Đóng băng)", frozen.label);
        frozen.start = (at_time * 1000.0).round() / 1000.0;
        frozen.duration = hold_dur.max(0.3);
        frozen.in_point = freeze_sec;
        frozen.freeze = true;
        frozen.layer += 1;
        frozen.keyframes.clear();
        let nid = frozen.id.clone();
        self.project.video_track.push(frozen);
        self.persist();
        self.set_toast(format!("Đã đóng băng khung hình {:.1}s", hold_dur), false);
        Ok(nid)
    }

    pub fn extract_audio_from_video(&mut self, video_id: &str) -> Result<String, String> {
        let idx = self
            .project
            .video_track
            .iter()
            .position(|c| c.id == video_id)
            .ok_or_else(|| format!("Không tìm thấy video {}", video_id))?;
        let v = self.project.video_track[idx].clone();
        self.snapshot_undo();
        self.project.video_track[idx].muted = true;
        self.project.video_track[idx].volume = 0.0;
        let audio = AudioClip {
            id: uid("a"),
            media_id: v.media_id,
            label: format!("{} (Âm thanh)", v.label),
            start: v.start,
            duration: v.duration,
            in_point: v.in_point,
            volume: if v.volume > 0.05 { v.volume } else { 1.0 },
            fade_in: 0.0,
            fade_out: 0.2,
            audio_fx: "normal".into(),
            layer: 0,
        };
        let nid = audio.id.clone();
        self.project.audio_track.push(audio);
        self.persist();
        self.set_toast("Đã tách âm thanh xuống hàng A1", false);
        Ok(nid)
    }

    pub fn delete_item(&mut self, id: &str) -> bool {
        let exists = self.project.lyrics_track.iter().any(|c| c.id == id)
            || self.project.video_track.iter().any(|c| c.id == id)
            || self.project.audio_track.iter().any(|c| c.id == id);
        if !exists {
            return false;
        }
        self.snapshot_undo();
        self.project.lyrics_track.retain(|c| c.id != id);
        self.project.video_track.retain(|c| c.id != id);
        self.project.audio_track.retain(|c| c.id != id);
        self.persist();
        self.set_toast("Đã xóa đoạn", false);
        true
    }
}

pub fn find_existing_path(candidates: &[&str]) -> PathBuf {
    for c in candidates {
        let p = Path::new(c);
        if p.exists() {
            return p.to_path_buf();
        }
    }
    PathBuf::from(candidates[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn uid_is_unique_under_rapid_loop_and_srt_import() {
        let mut seen = HashSet::new();
        for _ in 0..100 {
            assert!(seen.insert(uid("l")), "uid collision detected");
        }
        let srt = "1\n00:00:00,500 --> 00:00:02,000\nXin chào thế giới\n\n2\n00:00:02,100 --> 00:00:04,000\nCâu thứ hai\n";
        let cues = parse_srt_or_lrc(srt);
        assert_eq!(cues.len(), 2);
        assert_ne!(cues[0].id, cues[1].id);
        assert!((cues[0].start - 0.5).abs() < 1e-3);
        assert!((cues[0].duration - 1.5).abs() < 1e-3);

        let lrc = "[00:01.20]Dòng một\n[00:03.50]Dòng hai\n";
        let lcues = parse_srt_or_lrc(lrc);
        assert_eq!(lcues.len(), 2);
        assert_ne!(lcues[0].id, lcues[1].id);
        assert!((lcues[0].duration - 2.3).abs() < 1e-2);
    }

    #[test]
    fn preview_dims_preserves_aspect_ratio_for_all_presets() {
        for asp in ["4:3", "16:9", "9:16", "1:1"] {
            let (sw, sh) = aspect_dims(asp);
            let (pw, ph) = preview_dims(sw, sh);
            assert!(pw <= 960 && ph <= 720);
            assert_eq!(pw % 2, 0);
            assert_eq!(ph % 2, 0);
            let orig_r = sw as f64 / sh as f64;
            let prev_r = pw as f64 / ph as f64;
            assert!((orig_r - prev_r).abs() < 0.015, "aspect {} distorted: {} vs {}", asp, orig_r, prev_r);
        }
    }

    #[test]
    fn split_duplicate_delete_and_undo_redo_cycle() {
        let tmp_dir = std::env::temp_dir().join(format!("vibecut_test_{}", uid("d")));
        let mut store = ProjectStore::new(tmp_dir.join("p"), tmp_dir.join("e"));
        store.project = Project::default();
        store.project.id = "test_proj".into();
        let c = make_simple_cue(0.0, 4.0, "Một hai ba bốn");
        let cid = c.id.clone();
        store.project.lyrics_track.push(c);

        let (trk, rid) = store.split_item(&cid, 2.0).expect("split ok");
        assert_eq!(trk, TrackKind::Lyrics);
        assert_eq!(store.project.lyrics_track.len(), 2);
        assert_ne!(cid, rid);

        let (_, dup_id) = store.duplicate_item(&rid).expect("dup ok");
        assert_eq!(store.project.lyrics_track.len(), 3);

        let undo_before = store.undo_stack.len();
        assert!(!store.delete_item("non_existent_id"));
        assert_eq!(store.undo_stack.len(), undo_before, "failed delete must not pollute undo stack");

        assert!(store.delete_item(&dup_id));
        assert_eq!(store.project.lyrics_track.len(), 2);
        assert!(store.undo());
        assert_eq!(store.project.lyrics_track.len(), 3);
        assert!(store.redo());
        assert_eq!(store.project.lyrics_track.len(), 2);

        // Export SRT round-trip
        let srt_out = export_srt(&store.project.lyrics_track);
        assert!(srt_out.contains("-->"));
        let reparsed = parse_srt_or_lrc(&srt_out);
        assert_eq!(reparsed.len(), 2);

        // Extract audio from video mutes original video and adds audio clip on A1
        store.project.video_track.push(VideoClip {
            id: "v_ex".into(), media_id: "m1".into(), label: "Clip".into(),
            start: 1.0, duration: 5.0, in_point: 0.5, speed: 1.0, volume: 0.9, muted: false,
            brightness: 0.0, contrast: 1.0, saturation: 1.0, vignette: 0.0, blur: 0.0,
            rgb_glitch: 0.0, flip_h: false, flip_v: false, reverse: false, freeze: false,
            blend_mode: "normal".into(), transition_in: "none".into(), transition_dur: 0.35,
            filter: "none".into(), filter_intensity: 0.85, layer: 0, keyframes: vec![],
        });
        let aid = store.extract_audio_from_video("v_ex").expect("extract ok");
        assert!(store.project.video_track[0].muted);
        assert_eq!(store.project.audio_track.len(), 1);
        assert_eq!(store.project.audio_track[0].id, aid);
        assert!((store.project.audio_track[0].start - 1.0).abs() < 1e-6);

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn cubic_bezier_camera_presets_and_security_checks() {
        // Linear bezier
        assert!((eval_cubic_bezier(0.5, 0.0, 0.0, 1.0, 1.0) - 0.5).abs() < 1e-4);
        // Alight Motion fast-out snap
        let am = eval_cubic_bezier(0.25, 0.16, 1.0, 0.30, 1.0);
        assert!(am > 0.72, "AM snap curve should rise fast, got {}", am);
        // Overshoot bounce curve exceeds 1.0 mid-segment
        let bounce = eval_cubic_bezier(0.55, 0.34, 1.45, 0.64, 1.0);
        assert!(bounce > 1.0, "Overshoot curve must exceed 1.0, got {}", bounce);

        // Camera interpolation & velocity derivative
        let mut cam = CameraTrack::default();
        let added = apply_camera_preset(&mut cam, "pan_left_right", 1.0, &[]);
        assert!(added >= 3 && cam.enabled);
        let mid = eval_camera(&cam, 1.42);
        assert!(mid.active);
        assert!(mid.vx.abs() > 10.0, "expected strong pan velocity vx, got {}", mid.vx);

        // Auto-beat camera uses markers
        let beat_added = apply_camera_preset(&mut cam, "auto_beat_cam", 0.0, &[1.0, 2.0, 3.0]);
        assert!(beat_added >= 5);

        // Backward-compatible Project deserialization without camera/editorMode
        let legacy_json = r#"{"id":"legacy","name":"Old","settings":{"width":960,"height":720,"fps":30,"aspect":"4:3"}}"#;
        let parsed: Project = serde_json::from_str(legacy_json).expect("legacy json must parse");
        assert_eq!(parsed.editor_mode, "capcut");
        assert!(!parsed.camera.enabled);

        // Path traversal guard + exports_dir persistence
        let tmp_dir = std::env::temp_dir().join(format!("vibecut_sec_{}", uid("s")));
        let pdir = tmp_dir.join("p");
        let edir = tmp_dir.join("e");
        let mut st = ProjectStore::new(pdir.clone(), edir.clone());
        assert!(st.load_project("../secret").is_err());
        assert!(st.load_project("sub/proj").is_err());
        assert!(st.load_project(r"C:\Windows\win").is_err());

        let custom_out = tmp_dir.join("custom_exports");
        let _ = fs::create_dir_all(&custom_out);
        st.exports_dir = custom_out.clone();
        st.save_exports_dir_pref();
        let st2 = ProjectStore::new(pdir, edir);
        assert_eq!(st2.exports_dir, custom_out, "saved exports_dir should persist across launches");
        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
