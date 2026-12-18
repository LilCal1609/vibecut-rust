use crate::fonts::{FontEngine, TEXT_EFFECTS};
use crate::media::{
    adb_list_phone_videos, adb_pull_phone_video, apply_video_fx_rgba, hidden_cmd,
    list_available_drives, probe_media, spawn_export_job, spawn_self_update, video_filter_label,
    video_source_time, AudioEngine, PhoneVideo, ThumbnailCache, VideoDecoder, VIDEO_FILTERS,
};
use crate::model::{
    aspect_dims, clamp_f64, default_token, eval_keyframes, export_srt, make_simple_cue,
    parse_hex_color, parse_srt_or_lrc, preview_dims, to_hex_color, uid, AudioClip, Keyframe,
    LyricCue, Project, ProjectSettings, ProjectStore, Selection, TrackKind, VideoClip,
};
use egui::{
    Align2, Color32, ColorImage, FontId, Pos2, Rect, Response, RichText, Rounding, Sense, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2,
};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

// ---------- Flagship Studio Dark Palette (Floating Card Depth) ----------
const BG_BED: Color32 = Color32::from_rgb(7, 7, 10);
const BG_PANEL: Color32 = Color32::from_rgb(18, 18, 23);
const BG_CARD: Color32 = Color32::from_rgb(26, 26, 33);
const BG_CTRL: Color32 = Color32::from_rgb(33, 33, 42);
const BG_HOVER: Color32 = Color32::from_rgb(45, 45, 57);
const BORDER: Color32 = Color32::from_rgb(37, 37, 47);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(29, 29, 37);
const ACCENT: Color32 = Color32::from_rgb(0, 212, 218);
const ACCENT_BRIGHT: Color32 = Color32::from_rgb(46, 236, 240);
const ACCENT_DIM: Color32 = Color32::from_rgb(12, 48, 54);
const TEXT_PRI: Color32 = Color32::from_rgb(242, 242, 247);
const TEXT_SEC: Color32 = Color32::from_rgb(148, 148, 164);
const TEXT_MUT: Color32 = Color32::from_rgb(92, 92, 108);

#[derive(Clone, Copy, PartialEq, Eq)]
enum LeftTab {
    Media,
    Text,
    Effects,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextSubTab {
    Vietnamese,
    EnglishFx,
    EnglishFonts,
    SvnFonts,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InspTab {
    Main,
    Effects,
    Anim,
    Keyframe,
    Color,
}

#[derive(Clone, Copy)]
enum Icon {
    Undo,
    Redo,
    Play,
    Pause,
    JumpStart,
    PrevFrame,
    NextFrame,
    Split,
    Duplicate,
    Freeze,
    Trash,
    Diamond,
    TextT,
    Magnet,
    Snap,
    Layers,
    Eye,
    EyeOff,
    SoundOn,
    SoundOff,
    Plus,
    Music,
    Film,
    Fullscreen,
    ExitFullscreen,
    Sparkles,
    Flag,
    BeatAuto,
}

#[derive(Clone)]
struct LyricStyleClipboard {
    base_font: String,
    base_size: f64,
    y_offset: f64,
    color: Option<String>,
    glow_color: Option<String>,
    glow_radius: Option<f64>,
    stroke_width: Option<f64>,
    stroke_color: Option<String>,
    letter_spacing: Option<f64>,
    bold: bool,
    italic: bool,
    underline: bool,
    uppercase: bool,
    effect: Option<String>,
    anim_in: String,
    anim_out: String,
    anim_loop: String,
    anim_in_dur: f64,
    anim_out_dur: f64,
    plate_opacity: f64,
    plate_color: String,
    plate_radius: f64,
}

impl LyricStyleClipboard {
    fn from_cue(c: &LyricCue) -> Self {
        let tk = c.tokens.first();
        Self {
            base_font: tk.and_then(|t| t.font.clone()).unwrap_or_else(|| c.base_font.clone()),
            base_size: tk.and_then(|t| t.size).unwrap_or(c.base_size),
            y_offset: c.y_offset,
            color: tk.and_then(|t| t.color.clone()),
            glow_color: tk.and_then(|t| t.glow_color.clone()),
            glow_radius: tk.and_then(|t| t.glow_radius),
            stroke_width: tk.and_then(|t| t.stroke_width),
            stroke_color: tk.and_then(|t| t.stroke_color.clone()),
            letter_spacing: tk.and_then(|t| t.letter_spacing),
            bold: tk.map(|t| t.bold).unwrap_or(false),
            italic: tk.map(|t| t.italic).unwrap_or(false),
            underline: tk.map(|t| t.underline).unwrap_or(false),
            uppercase: tk.map(|t| t.uppercase).unwrap_or(false),
            effect: tk.and_then(|t| t.effect.clone()),
            anim_in: c.anim_in.clone(),
            anim_out: c.anim_out.clone(),
            anim_loop: c.anim_loop.clone(),
            anim_in_dur: c.anim_in_dur,
            anim_out_dur: c.anim_out_dur,
            plate_opacity: c.plate_opacity,
            plate_color: c.plate_color.clone(),
            plate_radius: c.plate_radius,
        }
    }

    fn apply_to(&self, c: &mut LyricCue) {
        c.base_font = self.base_font.clone();
        c.base_size = self.base_size;
        c.y_offset = self.y_offset;
        c.anim_in = self.anim_in.clone();
        c.anim_out = self.anim_out.clone();
        c.anim_loop = self.anim_loop.clone();
        c.anim_in_dur = self.anim_in_dur;
        c.anim_out_dur = self.anim_out_dur;
        c.plate_opacity = self.plate_opacity;
        c.plate_color = self.plate_color.clone();
        c.plate_radius = self.plate_radius;
        for tk in &mut c.tokens {
            tk.font = Some(self.base_font.clone());
            tk.size = Some(self.base_size);
            tk.color = self.color.clone();
            tk.glow_color = self.glow_color.clone();
            tk.glow_radius = self.glow_radius;
            tk.stroke_width = self.stroke_width;
            tk.stroke_color = self.stroke_color.clone();
            tk.letter_spacing = self.letter_spacing;
            tk.bold = self.bold;
            tk.italic = self.italic;
            tk.underline = self.underline;
            tk.uppercase = self.uppercase;
            tk.effect = self.effect.clone();
        }
    }
}

#[derive(Clone)]
enum DragMode {
    Move {
        track: TrackKind,
        id: String,
        orig_start: f64,
        orig_layer: usize,
        orig_starts: HashMap<String, f64>,
        start_mouse: Pos2,
        moved: bool,
    },
    TrimLeft {
        track: TrackKind,
        id: String,
        orig_start: f64,
        orig_dur: f64,
        orig_in: f64,
        start_x: f32,
        moved: bool,
    },
    TrimRight {
        track: TrackKind,
        id: String,
        orig_dur: f64,
        orig_layer: usize,
        orig_starts: HashMap<String, f64>,
        start_x: f32,
        moved: bool,
    },
    Keyframe {
        track: TrackKind,
        id: String,
        kf_idx: usize,
        orig_time: f64,
        start_x: f32,
        moved: bool,
    },
    Canvas {
        track: TrackKind,
        id: String,
        start_x_val: f64,
        start_y_val: f64,
        start_mouse: Pos2,
        guide_x: Option<f32>,
        guide_y: Option<f32>,
        cur_x: f64,
        cur_y: f64,
        moved: bool,
    },
    Scrub,
}

#[derive(Clone, PartialEq, Eq, Default)]
struct RenderKey {
    rev: u64,
    vid_gen: u64,
    t_ms: i64,
    w: usize,
    h: usize,
    hidden_lyrics: bool,
    hidden_video: bool,
    fullscreen: bool,
    selected_id: Option<String>,
}

struct EnglishPreset {
    title: &'static str,
    subtitle: &'static str,
    sample: &'static str,
    font_id: &'static str,
    effect: &'static str,
    size: f64,
    letter_spacing: f64,
    uppercase: bool,
    color: &'static str,
    glow: &'static str,
    top_col: [u8; 3],
    bot_col: [u8; 3],
    accent: [u8; 3],
}

const ENGLISH_PRESETS: &[EnglishPreset] = &[
    EnglishPreset { title: "Cinema Gold", subtitle: "Cinzel · Luxury", sample: "CINEMA", font_id: "en_cinzel", effect: "gold", size: 78.0, letter_spacing: 6.0, uppercase: true, color: "#fff0b5", glow: "#ffb830", top_col: [255, 245, 190], bot_col: [185, 122, 24], accent: [255, 196, 62] },
    EnglishPreset { title: "Chrome Y2K", subtitle: "Syne · Metallic", sample: "CHROME", font_id: "en_syne", effect: "chrome", size: 74.0, letter_spacing: 2.0, uppercase: true, color: "#eef6ff", glow: "#8ec5ff", top_col: [255, 255, 255], bot_col: [108, 132, 165], accent: [170, 218, 255] },
    EnglishPreset { title: "Cyber Neon", subtitle: "Orbitron · Glow", sample: "FUTURE", font_id: "en_orbitron", effect: "neon_cyan", size: 68.0, letter_spacing: 5.0, uppercase: true, color: "#e6ffff", glow: "#00f0ff", top_col: [232, 255, 255], bot_col: [0, 224, 240], accent: [0, 232, 245] },
    EnglishPreset { title: "Glitch RGB", subtitle: "Bebas · Split", sample: "GLITCH", font_id: "en_bebas", effect: "glitch_rgb", size: 96.0, letter_spacing: 4.0, uppercase: true, color: "#ffffff", glow: "#00f5ff", top_col: [255, 255, 255], bot_col: [0, 240, 255], accent: [255, 38, 92] },
    EnglishPreset { title: "3D Street", subtitle: "Bungee · Block", sample: "3D POP", font_id: "en_bungee", effect: "extrude_3d", size: 74.0, letter_spacing: 2.0, uppercase: true, color: "#fff87a", glow: "#ff7828", top_col: [255, 248, 110], bot_col: [255, 148, 36], accent: [220, 48, 72] },
    EnglishPreset { title: "80s Synth", subtitle: "Monoton · Wave", sample: "SYNTH", font_id: "en_monoton", effect: "synthwave", size: 80.0, letter_spacing: 4.0, uppercase: true, color: "#ff52d0", glow: "#b838ff", top_col: [255, 62, 198], bot_col: [48, 232, 255], accent: [168, 76, 255] },
    EnglishPreset { title: "Tokyo Pink", subtitle: "Great Vibes · Script", sample: "Midnight", font_id: "en_greatvibes", effect: "neon_pink", size: 108.0, letter_spacing: 0.0, uppercase: false, color: "#ffe6f8", glow: "#ff36b8", top_col: [255, 235, 250], bot_col: [255, 68, 188], accent: [255, 42, 175] },
    EnglishPreset { title: "Sunset Vibe", subtitle: "Montserrat · Bold", sample: "GOLDEN", font_id: "en_montserrat", effect: "sunset", size: 76.0, letter_spacing: 2.0, uppercase: true, color: "#ff7096", glow: "#ff5c8a", top_col: [255, 84, 150], bot_col: [255, 224, 86], accent: [255, 128, 74] },
    EnglishPreset { title: "Hollow Neon", subtitle: "Bebas · Outline", sample: "OUTLINE", font_id: "en_bebas", effect: "hollow", size: 102.0, letter_spacing: 5.0, uppercase: true, color: "#e6ffff", glow: "#00e8f0", top_col: [20, 24, 32], bot_col: [20, 24, 32], accent: [0, 232, 240] },
    EnglishPreset { title: "Retro Poster", subtitle: "Abril · Editorial", sample: "Vogue", font_id: "en_abril", effect: "retro_poster", size: 88.0, letter_spacing: 1.0, uppercase: false, color: "#fff4d6", glow: "#d84a34", top_col: [255, 244, 214], bot_col: [242, 216, 170], accent: [216, 74, 52] },
    EnglishPreset { title: "Blaze Fire", subtitle: "Black Ops · Impact", sample: "BLAZE", font_id: "en_blackops", effect: "fire", size: 82.0, letter_spacing: 3.0, uppercase: true, color: "#ff5a22", glow: "#ff4810", top_col: [255, 52, 24], bot_col: [255, 248, 170], accent: [255, 134, 20] },
    EnglishPreset { title: "Frost Ice", subtitle: "Oswald · Clean", sample: "FROST", font_id: "en_oswald", effect: "ice", size: 84.0, letter_spacing: 4.0, uppercase: true, color: "#e0f8ff", glow: "#5cd4ff", top_col: [255, 255, 255], bot_col: [52, 162, 255], accent: [120, 228, 255] },
];

pub struct VibeCutApp {
    store: Arc<Mutex<ProjectStore>>,
    fonts: FontEngine,
    decoder: VideoDecoder,
    audio: AudioEngine,
    thumbs: ThumbnailCache,
    thumb_textures: HashMap<String, TextureHandle>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    builtin_fonts_dir: PathBuf,
    svn_fonts_dir: PathBuf,
    uploads_dir: PathBuf,

    playhead: f64,
    playing: bool,
    last_frame_inst: Instant,
    last_insp_undo_inst: Instant,
    preview_tex: Option<TextureHandle>,
    preview_buf: Vec<u8>,
    preview_dims_wh: (usize, usize),
    last_render_key: RenderKey,
    visible_lyric_boxes: Vec<(String, (f32, f32, f32, f32))>,

    left_tab: LeftTab,
    text_sub_tab: TextSubTab,
    insp_tab: InspTab,
    selected: Option<Selection>,
    active_word_idx: Option<usize>,
    font_filter: String,
    px_per_sec: f32,
    magnet_push: bool,
    snap_enabled: bool,
    multi_layer: bool,
    hidden_lyrics: bool,
    hidden_video: bool,
    muted_audio: bool,
    svn_query: String,
    vn_query: String,
    filter_cat: &'static str,
    phone_videos: Vec<PhoneVideo>,
    show_phone_modal: bool,
    drag: Option<DragMode>,
    snap_guide_t: Option<f64>,
    copied_lyric_style: Option<LyricStyleClipboard>,
    ctx_menu: Option<(TrackKind, String, Pos2)>,

    player_fullscreen: bool,
    was_os_fullscreen_before_player: bool,

    show_export_modal: bool,
    exp_name: String,
    exp_dir: PathBuf,
    exp_res: u32,
    exp_fps: u32,
    exp_bitrate: f32,
    exp_codec: String,
    exp_smart_vbr: bool,
    available_drives: Vec<String>,
    show_open_modal: bool,
    show_new_modal: bool,
    new_proj_name: String,
    new_proj_aspect: String,
}

impl VibeCutApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        store: Arc<Mutex<ProjectStore>>,
        builtin_fonts_dir: PathBuf,
        svn_fonts_dir: PathBuf,
        uploads_dir: PathBuf,
        cache_dir: PathBuf,
        repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    ) -> Self {
        *repaint_ctx.lock().unwrap() = Some(cc.egui_ctx.clone());

        let fonts = FontEngine::new(&builtin_fonts_dir, &svn_fonts_dir);

        if let Some(vn_bytes) = fonts.load_ui_vietnamese_font_bytes() {
            let mut fdefs = egui::FontDefinitions::default();
            fdefs.font_data.insert("viet_ui".into(), egui::FontData::from_owned(vn_bytes));
            fdefs.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "viet_ui".into());
            fdefs.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "viet_ui".into());
            if let Some(jp_bytes) = fonts.load_ui_jp_font_bytes() {
                fdefs.font_data.insert("jp_ui".into(), egui::FontData::from_owned(jp_bytes));
                fdefs.families.entry(egui::FontFamily::Proportional).or_default().insert(1, "jp_ui".into());
            }
            cc.egui_ctx.set_fonts(fdefs);
        }

        apply_studio_theme(&cc.egui_ctx);

        let decoder = VideoDecoder::new(Arc::clone(&repaint_ctx));
        let audio = AudioEngine::new(cache_dir);
        let thumbs = ThumbnailCache::new();
        let (init_name, init_exp_dir) = {
            let st = store.lock().unwrap();
            (st.project.name.clone(), st.exports_dir.clone())
        };
        let available_drives = list_available_drives();

        Self {
            store,
            fonts,
            decoder,
            audio,
            thumbs,
            thumb_textures: HashMap::new(),
            repaint_ctx,
            builtin_fonts_dir,
            svn_fonts_dir,
            uploads_dir,
            playhead: 0.0,
            playing: false,
            last_frame_inst: Instant::now(),
            last_insp_undo_inst: Instant::now() - std::time::Duration::from_secs(5),
            preview_tex: None,
            preview_buf: Vec::new(),
            preview_dims_wh: (960, 720),
            last_render_key: RenderKey::default(),
            visible_lyric_boxes: Vec::new(),
            left_tab: LeftTab::Text,
            text_sub_tab: TextSubTab::Vietnamese,
            insp_tab: InspTab::Main,
            selected: None,
            active_word_idx: None,
            font_filter: String::new(),
            px_per_sec: 68.0,
            magnet_push: true,
            snap_enabled: true,
            multi_layer: true,
            hidden_lyrics: false,
            hidden_video: false,
            muted_audio: false,
            svn_query: String::new(),
            vn_query: String::new(),
            filter_cat: "Tất cả",
            phone_videos: vec![],
            show_phone_modal: false,
            drag: None,
            snap_guide_t: None,
            copied_lyric_style: None,
            ctx_menu: None,
            player_fullscreen: false,
            was_os_fullscreen_before_player: false,
            show_export_modal: false,
            exp_name: init_name,
            exp_dir: init_exp_dir,
            exp_res: 1080,
            exp_fps: 60,
            exp_bitrate: 12.0,
            exp_codec: "h264".into(),
            exp_smart_vbr: true,
            available_drives,
            show_open_modal: false,
            show_new_modal: false,
            new_proj_name: "Dự án mới".into(),
            new_proj_aspect: "4:3".into(),
        }
    }

    fn toggle_window_fullscreen(&mut self, ctx: &egui::Context) {
        let is_fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if is_fs && self.player_fullscreen {
            self.player_fullscreen = false;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!is_fs));
    }

    fn toggle_player_fullscreen(&mut self, ctx: &egui::Context) {
        let is_os_fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if !self.player_fullscreen {
            self.was_os_fullscreen_before_player = is_os_fs;
            self.player_fullscreen = true;
            if !is_os_fs {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            }
        } else {
            self.player_fullscreen = false;
            if !self.was_os_fullscreen_before_player {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
        }
    }

    fn set_playing(&mut self, flag: bool) {
        self.playing = flag;
        self.last_frame_inst = Instant::now();
        if !flag {
            self.audio.stop();
        } else {
            self.sync_audio_playback();
        }
    }

    fn sync_audio_playback(&mut self) {
        if !self.playing || self.muted_audio {
            self.audio.stop();
            return;
        }
        let proj = self.store.lock().unwrap().project.clone();
        if let Some(a) = proj.audio_track.iter().find(|c| self.playhead >= c.start && self.playhead < c.start + c.duration) {
            if let Some(m) = proj.media.iter().find(|x| x.id == a.media_id) {
                self.audio.ensure_prepared(&m.id, &m.path, &self.repaint_ctx);
                let rel = self.playhead - a.start;
                let mut vol = a.volume as f32;
                if a.fade_in > 0.01 && rel < a.fade_in { vol *= (rel / a.fade_in) as f32; }
                if a.fade_out > 0.01 && a.duration - rel < a.fade_out { vol *= ((a.duration - rel) / a.fade_out) as f32; }
                if self.audio.current_clip_id() != Some(a.id.as_str()) {
                    self.audio.start_playback(&a.id, &m.id, a.in_point + rel, vol);
                } else {
                    self.audio.update_volume(vol);
                }
            }
        } else if let Some(v) = proj.video_track.iter().rev().find(|c| !c.muted && c.volume > 0.01 && self.playhead >= c.start && self.playhead < c.start + c.duration) {
            if let Some(m) = proj.media.iter().find(|x| x.id == v.media_id) {
                self.audio.ensure_prepared(&m.id, &m.path, &self.repaint_ctx);
                let rel = self.playhead - v.start;
                let vol = v.volume as f32;
                if self.audio.current_clip_id() != Some(v.id.as_str()) {
                    self.audio.start_playback(&v.id, &m.id, v.in_point + rel * v.speed, vol);
                } else {
                    self.audio.update_volume(vol);
                }
            }
        } else {
            self.audio.stop();
        }
    }

    fn seek_to(&mut self, t: f64) {
        let total = self.store.lock().unwrap().total_duration();
        self.playhead = clamp_f64(t, 0.0, total);
        if self.playing {
            self.audio.stop();
            self.sync_audio_playback();
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let (f11, esc) = ctx.input(|i| (i.key_pressed(egui::Key::F11), i.key_pressed(egui::Key::Escape)));
        if f11 {
            self.toggle_window_fullscreen(ctx);
            return;
        }
        if esc && self.player_fullscreen {
            self.toggle_player_fullscreen(ctx);
            return;
        }
        if ctx.wants_keyboard_input() {
            return;
        }

        let mut do_split = false;
        let mut do_dup = false;
        let mut do_kf = false;
        let mut do_del = false;
        let mut do_undo = false;
        let mut do_redo = false;
        let mut do_player_fs = false;
        let mut do_marker = false;

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Space) { self.set_playing(!self.playing); }
            if i.key_pressed(egui::Key::ArrowLeft) { self.seek_to(self.playhead - 1.0 / 30.0); }
            if i.key_pressed(egui::Key::ArrowRight) { self.seek_to(self.playhead + 1.0 / 30.0); }
            if !i.modifiers.ctrl && i.key_pressed(egui::Key::F) { do_player_fs = true; }
            if !i.modifiers.ctrl && i.key_pressed(egui::Key::M) { do_marker = true; }
            if (i.modifiers.ctrl && i.key_pressed(egui::Key::B)) || (!i.modifiers.ctrl && i.key_pressed(egui::Key::S)) { do_split = true; }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::D) { do_dup = true; }
            if i.key_pressed(egui::Key::K) { do_kf = true; }
            if i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace) { do_del = true; }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::Z) { do_undo = true; }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::Y) { do_redo = true; }
        });

        if do_player_fs { self.toggle_player_fullscreen(ctx); }
        if do_marker { self.action_toggle_beat_marker(); }
        if do_split { self.action_split(); }
        if do_dup { self.action_duplicate(); }
        if do_kf { self.action_add_keyframe(); }
        if do_del { self.action_delete(); }
        if do_undo { self.store.lock().unwrap().undo(); }
        if do_redo { self.store.lock().unwrap().redo(); }
    }

    fn select_item(&mut self, track: TrackKind, id: String) {
        if self.selected.as_ref().map(|s| &s.id) != Some(&id) {
            self.active_word_idx = None;
        }
        self.selected = Some(Selection { track, id });
    }

    fn apply_english_preset(&mut self, pr: &EnglishPreset) {
        let mut st = self.store.lock().unwrap();
        if let Some(Selection { track: TrackKind::Lyrics, ref id }) = self.selected {
            st.snapshot_undo();
            if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == *id) {
                if let Some(wi) = self.active_word_idx {
                    if let Some(tk) = c.tokens.get_mut(wi) {
                        tk.font = Some(pr.font_id.into());
                        tk.effect = Some(pr.effect.into());
                        tk.color = Some(pr.color.into());
                        tk.glow_color = Some(pr.glow.into());
                        tk.letter_spacing = Some(pr.letter_spacing);
                        tk.uppercase = pr.uppercase;
                    }
                } else {
                    c.base_font = pr.font_id.into();
                    for tk in &mut c.tokens {
                        tk.font = Some(pr.font_id.into());
                        tk.effect = Some(pr.effect.into());
                        tk.color = Some(pr.color.into());
                        tk.glow_color = Some(pr.glow.into());
                        tk.letter_spacing = Some(pr.letter_spacing);
                        tk.uppercase = pr.uppercase;
                    }
                }
            }
            st.persist();
            st.set_toast(format!("Đã áp hiệu ứng {}", pr.title), false);
        } else {
            let mut cue = make_simple_cue(self.playhead, 2.5, pr.sample);
            cue.base_font = pr.font_id.into();
            cue.base_size = pr.size;
            cue.anim_in = "pop".into();
            cue.anim_in_dur = 0.35;
            for tk in &mut cue.tokens {
                tk.font = Some(pr.font_id.into());
                tk.size = Some(pr.size);
                tk.color = Some(pr.color.into());
                tk.glow_color = Some(pr.glow.into());
                tk.glow_radius = Some(14.0);
                tk.letter_spacing = Some(pr.letter_spacing);
                tk.uppercase = pr.uppercase;
                tk.effect = Some(pr.effect.into());
            }
            let cid = cue.id.clone();
            st.snapshot_undo();
            st.project.lyrics_track.push(cue);
            st.persist();
            st.set_toast(format!("Đã thêm chữ {}", pr.title), false);
            drop(st);
            self.select_item(TrackKind::Lyrics, cid);
        }
    }

    fn apply_font_to_selection_or_insert(&mut self, fid: &str, label: &str, default_text: &str) {
        let mut st = self.store.lock().unwrap();
        if let Some(Selection { track: TrackKind::Lyrics, ref id }) = self.selected {
            st.snapshot_undo();
            if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == *id) {
                if let Some(wi) = self.active_word_idx {
                    if let Some(tk) = c.tokens.get_mut(wi) { tk.font = Some(fid.into()); }
                } else {
                    c.base_font = fid.into();
                    for tk in &mut c.tokens { tk.font = Some(fid.into()); }
                }
            }
            st.persist();
            st.set_toast(format!("Font: {}", label), false);
        } else {
            let mut cue = make_simple_cue(self.playhead, 2.2, default_text);
            cue.base_font = fid.into();
            cue.base_size = 72.0;
            for tk in &mut cue.tokens {
                tk.font = Some(fid.into());
                tk.size = Some(72.0);
            }
            let cid = cue.id.clone();
            st.snapshot_undo();
            st.project.lyrics_track.push(cue);
            st.persist();
            drop(st);
            self.select_item(TrackKind::Lyrics, cid);
        }
    }

    fn action_split(&mut self) {
        let t = self.playhead;
        let mut st = self.store.lock().unwrap();
        let target_id = if let Some(ref sel) = self.selected {
            let inside = match sel.track {
                TrackKind::Lyrics => st.project.lyrics_track.iter().find(|c| c.id == sel.id).map(|c| t > c.start + 0.05 && t < c.start + c.duration - 0.05).unwrap_or(false),
                TrackKind::Video => st.project.video_track.iter().find(|c| c.id == sel.id).map(|c| t > c.start + 0.05 && t < c.start + c.duration - 0.05).unwrap_or(false),
                TrackKind::Audio => st.project.audio_track.iter().find(|c| c.id == sel.id).map(|c| t > c.start + 0.05 && t < c.start + c.duration - 0.05).unwrap_or(false),
            };
            if inside { Some(sel.id.clone()) } else { None }
        } else {
            None
        }.or_else(|| {
            st.project.lyrics_track.iter().find(|c| t > c.start + 0.05 && t < c.start + c.duration - 0.05).map(|c| c.id.clone())
                .or_else(|| st.project.video_track.iter().find(|c| t > c.start + 0.05 && t < c.start + c.duration - 0.05).map(|c| c.id.clone()))
                .or_else(|| st.project.audio_track.iter().find(|c| t > c.start + 0.05 && t < c.start + c.duration - 0.05).map(|c| c.id.clone()))
        });

        if let Some(id) = target_id {
            match st.split_item(&id, t) {
                Ok((trk, rid)) => { drop(st); self.select_item(trk, rid); }
                Err(e) => st.set_toast(e, false),
            }
        } else {
            st.set_toast("Đưa đầu phát vào giữa đoạn cần tách", false);
        }
    }

    fn action_duplicate(&mut self) {
        if let Some(ref sel) = self.selected.clone() {
            let res = self.store.lock().unwrap().duplicate_item(&sel.id);
            match res {
                Ok((trk, nid)) => self.select_item(trk, nid),
                Err(e) => self.store.lock().unwrap().set_toast(e, false),
            }
        } else {
            self.store.lock().unwrap().set_toast("Chọn 1 đoạn để nhân đôi", false);
        }
    }

    fn action_freeze(&mut self) {
        let t = self.playhead;
        let vid_id = {
            let st = self.store.lock().unwrap();
            if let Some(Selection { track: TrackKind::Video, ref id }) = self.selected {
                Some(id.clone())
            } else {
                st.project.video_track.iter().find(|c| t >= c.start && t <= c.start + c.duration).map(|c| c.id.clone())
            }
        };
        if let Some(id) = vid_id {
            let res = self.store.lock().unwrap().freeze_frame(&id, t, 2.0);
            match res {
                Ok(nid) => self.select_item(TrackKind::Video, nid),
                Err(e) => self.store.lock().unwrap().set_toast(e, false),
            }
        } else {
            self.store.lock().unwrap().set_toast("Đưa đầu phát vào 1 clip Video để đóng băng", false);
        }
    }

    fn action_add_keyframe(&mut self) {
        let Some(ref sel) = self.selected else {
            self.store.lock().unwrap().set_toast("Chọn Video hoặc Văn bản để đặt Keyframe", false);
            return;
        };
        if sel.track == TrackKind::Audio { return; }
        let mut st = self.store.lock().unwrap();
        st.snapshot_undo();
        match sel.track {
            TrackKind::Lyrics => {
                if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == sel.id) {
                    let rel = clamp_f64(self.playhead - c.start, 0.0, c.duration);
                    let cur = eval_keyframes(&c.keyframes, rel);
                    upsert_kf(&mut c.keyframes, rel, cur, "ease_out");
                }
            }
            TrackKind::Video => {
                if let Some(c) = st.project.video_track.iter_mut().find(|x| x.id == sel.id) {
                    let rel = clamp_f64(self.playhead - c.start, 0.0, c.duration);
                    let cur = eval_keyframes(&c.keyframes, rel);
                    upsert_kf(&mut c.keyframes, rel, cur, "ease_out");
                }
            }
            TrackKind::Audio => {}
        }
        st.persist();
        st.set_toast("Đã đặt Keyframe", false);
    }

    fn action_delete(&mut self) {
        if let Some(sel) = self.selected.take() {
            self.active_word_idx = None;
            self.store.lock().unwrap().delete_item(&sel.id);
        }
    }

    fn action_toggle_beat_marker(&mut self) {
        let t = (self.playhead * 100.0).round() / 100.0;
        let mut st = self.store.lock().unwrap();
        st.snapshot_undo();
        if let Some(pos) = st.project.markers.iter().position(|m| (*m - t).abs() < 0.12) {
            st.project.markers.remove(pos);
            st.persist();
            st.set_toast(format!("Đã bỏ mốc Beat @ {:.2}s", t), false);
        } else {
            st.project.markers.push(t);
            st.project.markers.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            st.persist();
            st.set_toast(format!("Đã cắm mốc Beat @ {:.2}s", t), false);
        }
    }

    fn action_auto_detect_beats(&mut self) {
        let target = {
            let st = self.store.lock().unwrap();
            if let Some(Selection { track: TrackKind::Audio, ref id }) = self.selected {
                st.project.audio_track.iter().find(|a| a.id == *id).map(|a| (a.media_id.clone(), a.start, a.in_point, a.duration))
            } else {
                None
            }
            .or_else(|| st.project.audio_track.first().map(|a| (a.media_id.clone(), a.start, a.in_point, a.duration)))
            .or_else(|| st.project.video_track.first().map(|v| (v.media_id.clone(), v.start, v.in_point, v.duration)))
        };
        let Some((mid, start, in_pt, dur)) = target else {
            self.store.lock().unwrap().set_toast("Thêm 1 bản nhạc hoặc video trước để bắt nhịp Beat", false);
            return;
        };
        match self.audio.detect_beats(&mid, start, in_pt, dur) {
            Some(beats) if !beats.is_empty() => {
                let cnt = beats.len();
                let mut st = self.store.lock().unwrap();
                st.snapshot_undo();
                st.project.markers = beats;
                st.persist();
                st.set_toast(format!("Đã tự động bắt {} nhịp Beat (hít tự động khi kéo clip)", cnt), false);
            }
            _ => {
                self.store.lock().unwrap().set_toast("Sóng âm đang nạp hoặc không đủ nhịp rõ để bắt Beat", false);
            }
        }
    }

    fn action_extract_audio(&mut self, video_id: &str) {
        let res = self.store.lock().unwrap().extract_audio_from_video(video_id);
        match res {
            Ok(aid) => self.select_item(TrackKind::Audio, aid),
            Err(e) => self.store.lock().unwrap().set_toast(e, false),
        }
    }

    fn action_copy_lyric_style(&mut self, cue_id: &str) {
        let mut st = self.store.lock().unwrap();
        if let Some(c) = st.project.lyrics_track.iter().find(|x| x.id == cue_id) {
            self.copied_lyric_style = Some(LyricStyleClipboard::from_cue(c));
            st.set_toast("Đã sao chép kiểu chữ (font, màu, hiệu ứng, hoạt ảnh)", false);
        }
    }

    fn action_paste_lyric_style(&mut self, cue_id: &str) {
        let Some(ref style) = self.copied_lyric_style else {
            self.store.lock().unwrap().set_toast("Chưa sao chép kiểu chữ nào", false);
            return;
        };
        let mut st = self.store.lock().unwrap();
        if !st.project.lyrics_track.iter().any(|x| x.id == cue_id) {
            return;
        }
        st.snapshot_undo();
        if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == cue_id) {
            style.apply_to(c);
        }
        st.persist();
        st.set_toast("Đã dán kiểu chữ", false);
    }

    fn action_apply_lyric_style_to_all(&mut self, cue_id: &str) {
        let mut st = self.store.lock().unwrap();
        let Some(style) = st.project.lyrics_track.iter().find(|x| x.id == cue_id).map(LyricStyleClipboard::from_cue) else {
            return;
        };
        let cnt = st.project.lyrics_track.len();
        st.snapshot_undo();
        for c in &mut st.project.lyrics_track {
            style.apply_to(c);
        }
        st.persist();
        st.set_toast(format!("Đã áp kiểu chữ cho tất cả {} câu", cnt), false);
    }

    fn validate_selection(&mut self) {
        if let Some(ref sel) = self.selected {
            let st = self.store.lock().unwrap();
            let exists = match sel.track {
                TrackKind::Lyrics => st.project.lyrics_track.iter().any(|c| c.id == sel.id),
                TrackKind::Video => st.project.video_track.iter().any(|c| c.id == sel.id),
                TrackKind::Audio => st.project.audio_track.iter().any(|c| c.id == sel.id),
            };
            if !exists {
                self.selected = None;
                self.active_word_idx = None;
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect()
        });
        if dropped.is_empty() {
            return;
        }
        let mut added_media = 0usize;
        let mut added_subs = 0usize;
        let mut st = self.store.lock().unwrap();
        st.snapshot_undo();
        for p in dropped {
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            if matches!(ext.as_str(), "srt" | "lrc" | "txt") {
                if let Ok(content) = fs::read_to_string(&p) {
                    let cues = parse_srt_or_lrc(&content);
                    added_subs += cues.len();
                    st.project.lyrics_track.extend(cues);
                }
            } else if matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "webm" | "avi" | "mp3" | "wav" | "m4a" | "aac" | "ogg" | "flac") {
                st.project.media.push(probe_media(p.to_string_lossy().as_ref()));
                added_media += 1;
            }
        }
        if added_media > 0 || added_subs > 0 {
            st.persist();
            let msg = match (added_media, added_subs) {
                (m, 0) => format!("Đã nhập {} tệp phương tiện", m),
                (0, s) => format!("Đã nhập {} câu phụ đề", s),
                (m, s) => format!("Đã nhập {} tệp & {} câu phụ đề", m, s),
            };
            st.set_toast(msg, false);
            if added_media > 0 {
                self.left_tab = LeftTab::Media;
            }
        }
    }

    fn update_preview_and_thumbs(&mut self, ctx: &egui::Context) {
        let (proj, rev) = {
            let st = self.store.lock().unwrap();
            (st.project.clone(), st.revision)
        };

        for a in &proj.audio_track {
            if let Some(m) = proj.media.iter().find(|x| x.id == a.media_id) {
                self.audio.ensure_prepared(&m.id, &m.path, &self.repaint_ctx);
            }
        }
        for v in &proj.video_track {
            if !v.muted && v.volume > 0.01 {
                if let Some(m) = proj.media.iter().find(|x| x.id == v.media_id) {
                    self.audio.ensure_prepared(&m.id, &m.path, &self.repaint_ctx);
                }
            }
        }
        for m in &proj.media {
            if m.kind == "video" && !self.thumb_textures.contains_key(&m.id) {
                self.thumbs.request(&m.id, &m.path, &self.repaint_ctx);
                if let Some(rgba) = self.thumbs.take_ready(&m.id) {
                    let img = ColorImage::from_rgba_unmultiplied([160, 90], &rgba);
                    let tex = ctx.load_texture(format!("thumb_{}", m.id), img, TextureOptions::LINEAR);
                    self.thumb_textures.insert(m.id.clone(), tex);
                }
            }
        }

        let (w, h) = preview_dims(proj.settings.width, proj.settings.height);
        self.preview_dims_wh = (w, h);

        let mut active_vids: Vec<&VideoClip> = proj
            .video_track
            .iter()
            .filter(|c| self.playhead >= c.start && self.playhead < c.start + c.duration)
            .collect();
        active_vids.sort_by_key(|c| c.layer);

        if !self.hidden_video {
            if let Some(top_v) = active_vids.last() {
                if let Some(m) = proj.media.iter().find(|x| x.id == top_v.media_id) {
                    let rel_t = self.playhead - top_v.start;
                    let src_t = video_source_time(top_v, rel_t);
                    self.decoder.request(
                        &m.id,
                        &m.path,
                        src_t,
                        w,
                        h,
                        self.playing && !top_v.reverse,
                        top_v.speed,
                        top_v.freeze,
                    );
                }
            }
        }

        let decoded = self.decoder.current_frame();
        let vid_gen = decoded.as_ref().map(|d| d.generation).unwrap_or(0);
        let t_ms = (self.playhead * 60.0).round() as i64;
        let sel_id = self.selected.as_ref().map(|s| s.id.clone());
        let key = RenderKey {
            rev,
            vid_gen,
            t_ms,
            w,
            h,
            hidden_lyrics: self.hidden_lyrics,
            hidden_video: self.hidden_video,
            fullscreen: self.player_fullscreen,
            selected_id: sel_id,
        };

        if key == self.last_render_key && self.preview_tex.is_some() {
            return;
        }
        self.last_render_key = key;

        let need = w * h * 4;
        if self.preview_buf.len() != need {
            self.preview_buf = vec![0u8; need];
        }
        if !self.hidden_video {
            if let (Some(top_v), Some(ref frame)) = (active_vids.last(), &decoded) {
                if frame.width == w && frame.height == h && frame.media_id == top_v.media_id {
                    self.preview_buf.copy_from_slice(&frame.rgba);
                    apply_video_fx_rgba(&mut self.preview_buf, w, h, top_v, self.playhead - top_v.start);
                } else {
                    clear_black(&mut self.preview_buf);
                }
            } else {
                clear_black(&mut self.preview_buf);
            }
        } else {
            clear_black(&mut self.preview_buf);
        }

        if !self.hidden_lyrics {
            self.visible_lyric_boxes = self.fonts.render_lyrics_onto(
                &proj.lyrics_track,
                self.playhead,
                w,
                h,
                1.0,
                &mut self.preview_buf,
            );
        } else {
            self.visible_lyric_boxes.clear();
        }

        let img = ColorImage::from_rgba_unmultiplied([w, h], &self.preview_buf);
        match &mut self.preview_tex {
            Some(tex) => tex.set(img, TextureOptions::LINEAR),
            None => {
                self.preview_tex = Some(ctx.load_texture("preview_gpu", img, TextureOptions::LINEAR));
            }
        }
    }

    // ---------- 1. Studio Floating Top Bar ----------
    fn ui_top_bar(&mut self, ctx: &egui::Context) {
        let is_os_fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        egui::TopBottomPanel::top("topbar")
            .exact_height(42.0)
            .frame(egui::Frame::none().fill(BG_BED).inner_margin(egui::Margin { left: 6.0, right: 6.0, top: 5.0, bottom: 3.0 }))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .rounding(Rounding::same(9.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 4.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            let (logo_r, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                            draw_capcut_emblem(ui.painter(), logo_r.center(), TEXT_PRI);
                            ui.label(RichText::new("VibeCut").strong().size(13.5).color(TEXT_PRI));
                            ui.add_space(6.0);

                            ui.menu_button(RichText::new("Menu").size(12.0).color(TEXT_SEC), |ui| {
                                ui.set_min_width(190.0);
                                if ui.button("Dự án mới...").clicked() { self.show_new_modal = true; ui.close_menu(); }
                                if ui.button("Mở dự án đã lưu...").clicked() { self.show_open_modal = true; ui.close_menu(); }
                                ui.separator();
                                if ui.button("Nhập Video / Nhạc...").clicked() { self.import_media_dialog(); ui.close_menu(); }
                                if ui.button("Nhập phụ đề SRT / LRC...").clicked() { self.import_subtitles_dialog(); ui.close_menu(); }
                                if ui.button("Xuất phụ đề (.SRT)...").clicked() { self.export_srt_dialog(); ui.close_menu(); }
                                if ui.button("Lấy video từ Điện thoại (ADB)...").clicked() { self.show_phone_modal = true; ui.close_menu(); }
                                ui.separator();
                                if ui.button(if is_os_fs { "Thoát toàn màn hình (F11)" } else { "Toàn màn hình (F11)" }).clicked() {
                                    self.toggle_window_fullscreen(ctx);
                                    ui.close_menu();
                                }
                                if ui.button("Cập nhật bản mới (tự đè)").clicked() {
                                    spawn_self_update(Arc::clone(&self.store), Arc::clone(&self.repaint_ctx));
                                    ui.close_menu();
                                }
                            }).response.on_hover_text("Menu dự án, nhập tệp & cập nhật");

                            let center_pad = ((ui.available_width() - 340.0) * 0.5).max(12.0);
                            ui.add_space(center_pad);
                            let mut proj_name = self.store.lock().unwrap().project.name.clone();
                            let te = egui::TextEdit::singleline(&mut proj_name)
                                .frame(false)
                                .horizontal_align(egui::Align::Center)
                                .font(FontId::proportional(12.5))
                                .text_color(TEXT_SEC)
                                .desired_width(200.0);
                            if attach_tooltip(ui.add(te), "Nhấn để đổi tên dự án").changed() {
                                let mut st = self.store.lock().unwrap();
                                st.project.name = proj_name;
                                st.persist();
                            }

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                // Signature CapCut Luminous Export CTA
                                if attach_tooltip(primary_cta_btn(ui, "Xuất", 64.0, 24.0), "Xuất video MP4 (1080p / 2K / 4K)").clicked() {
                                    let st = self.store.lock().unwrap();
                                    self.exp_name = st.project.name.clone();
                                    self.exp_dir = st.exports_dir.clone();
                                    drop(st);
                                    self.available_drives = list_available_drives();
                                    self.show_export_modal = true;
                                }

                                let es = self.store.lock().unwrap().export_state.clone();
                                if es.running {
                                    let pct = if es.total > 0 { es.progress as f32 / es.total as f32 } else { 0.0 };
                                    let pb = ui.add(egui::ProgressBar::new(pct).desired_width(104.0).text(format!("{}%", (pct * 100.0) as u32)));
                                    attach_tooltip(pb, &es.status);
                                } else if let Some(ref out_file) = es.last_output {
                                    let b = egui::Button::new(RichText::new("Mở MP4").size(11.0).color(ACCENT))
                                        .fill(ACCENT_DIM)
                                        .stroke(Stroke::new(1.0_f32, ACCENT))
                                        .rounding(Rounding::same(6.0));
                                    if attach_tooltip(ui.add(b), &format!("Mở thư mục chứa file vừa xuất: {}", out_file)).clicked() {
                                        let _ = hidden_cmd("explorer.exe").arg(format!("/select,{}", out_file)).spawn();
                                    }
                                } else if let Some(ref err_msg) = es.error {
                                    let b = egui::Button::new(RichText::new("Lỗi xuất").size(11.0).color(Color32::from_rgb(255, 110, 110)))
                                        .fill(Color32::from_rgb(56, 22, 26))
                                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(180, 62, 72)))
                                        .rounding(Rounding::same(6.0));
                                    if attach_tooltip(ui.add(b), err_msg).clicked() {
                                        self.store.lock().unwrap().export_state.error = None;
                                    }
                                }

                                ui.add_space(6.0);
                                if icon_btn(
                                    ui,
                                    if is_os_fs { Icon::ExitFullscreen } else { Icon::Fullscreen },
                                    is_os_fs,
                                    "Toàn màn hình ứng dụng (F11)",
                                )
                                .clicked()
                                {
                                    self.toggle_window_fullscreen(ctx);
                                }
                                if icon_btn(ui, Icon::Redo, false, "Làm lại (Ctrl+Y)").clicked() { self.store.lock().unwrap().redo(); }
                                if icon_btn(ui, Icon::Undo, false, "Hoàn tác (Ctrl+Z)").clicked() { self.store.lock().unwrap().undo(); }
                            });
                        });
                    });
            });
    }

    // ---------- 2. Floating Left Resource Card (English Typography Effects + Media + Color) ----------
    fn ui_left_browser(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("left_browser")
            .default_width(304.0)
            .min_width(250.0)
            .max_width(400.0)
            .frame(egui::Frame::none().fill(BG_BED).inner_margin(egui::Margin { left: 6.0, right: 3.0, top: 3.0, bottom: 3.0 }))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(12.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .show(ui, |ui| {
                        ui.set_min_height(ui.available_height());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 18.0;
                            for (tab, lbl) in [
                                (LeftTab::Media, "Phương tiện"),
                                (LeftTab::Text, "Văn bản"),
                                (LeftTab::Effects, "Bộ lọc"),
                            ] {
                                if underline_tab(ui, lbl, self.left_tab == tab) {
                                    self.left_tab = tab;
                                }
                            }
                        });
                        hairline_sep(ui);

                        match self.left_tab {
                            LeftTab::Media => {
                                ui.horizontal(|ui| {
                                    if attach_tooltip(primary_cta_btn(ui, "+ Nhập", 72.0, 26.0), "Nhập Video hoặc Nhạc từ máy tính").clicked() {
                                        self.import_media_dialog();
                                    }
                                    ui.menu_button(RichText::new("Thêm...").size(11.5).color(TEXT_SEC), |ui| {
                                        if ui.button("Nhập phụ đề SRT / LRC...").clicked() {
                                            self.import_subtitles_dialog();
                                            ui.close_menu();
                                        }
                                        if ui.button("Xuất phụ đề (.SRT)...").clicked() {
                                            self.export_srt_dialog();
                                            ui.close_menu();
                                        }
                                        if ui.button("Lấy video từ Điện thoại (ADB)...").clicked() {
                                            self.show_phone_modal = true;
                                            ui.close_menu();
                                        }
                                    });
                                });
                                ui.add_space(10.0);

                                let media = self.store.lock().unwrap().project.media.clone();
                                if media.is_empty() {
                                    ui.add_space(24.0);
                                    egui::Frame::none()
                                        .fill(Color32::from_rgb(13, 13, 18))
                                        .rounding(Rounding::same(9.0))
                                        .inner_margin(egui::Margin::same(16.0))
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .show(ui, |ui| {
                                            ui.vertical_centered(|ui| {
                                                ui.label(RichText::new("Chưa có video hoặc nhạc").size(12.0).color(TEXT_PRI));
                                                ui.add_space(4.0);
                                                ui.label(RichText::new("Bấm \"+ Nhập\" hoặc kéo thả trực tiếp file MP4, MP3, WAV, SRT từ máy tính vào đây.").size(10.5).color(TEXT_MUT));
                                            });
                                        });
                                }
                                let card_w = ((ui.available_width() - 10.0) * 0.5).max(98.0);
                                let thumb_h = (card_w * 9.0 / 16.0).round();

                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    egui::Grid::new("media_thumb_grid").num_columns(2).spacing([10.0, 12.0]).show(ui, |ui| {
                                        for (idx, m) in media.iter().enumerate() {
                                            ui.vertical(|ui| {
                                                ui.set_width(card_w);
                                                let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, thumb_h), Sense::click());
                                                let p = ui.painter_at(r);
                                                p.rect_filled(r, Rounding::same(7.0), Color32::from_rgb(14, 14, 18));

                                                if m.kind == "video" {
                                                    if let Some(tex) = self.thumb_textures.get(&m.id) {
                                                        p.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                                                    } else {
                                                        draw_icon(&p, Icon::Film, r.center(), 16.0, TEXT_MUT);
                                                    }
                                                } else {
                                                    // Rich audio tile
                                                    p.rect_filled(r, Rounding::same(7.0), Color32::from_rgb(16, 26, 40));
                                                    draw_icon(&p, Icon::Music, r.center(), 20.0, ACCENT);
                                                }

                                                p.rect_stroke(r, Rounding::same(7.0), Stroke::new(if resp.hovered() { 1.4_f32 } else { 1.0_f32 }, if resp.hovered() { ACCENT } else { BORDER_SUBTLE }));

                                                let dur_txt = format!("{:.1}s", m.duration);
                                                let pill = Rect::from_min_size(Pos2::new(r.min.x + 5.0, r.max.y - 18.0), Vec2::new(36.0, 14.0));
                                                p.rect_filled(pill, Rounding::same(4.0), Color32::from_rgba_unmultiplied(0, 0, 0, 175));
                                                p.text(pill.center(), Align2::CENTER_CENTER, dur_txt, FontId::proportional(9.0), TEXT_PRI);

                                                if resp.hovered() {
                                                    let plus_c = Pos2::new(r.max.x - 14.0, r.max.y - 14.0);
                                                    p.circle_filled(plus_c, 9.5, ACCENT);
                                                    draw_icon(&p, Icon::Plus, plus_c, 7.5, Color32::from_rgb(8, 12, 14));
                                                }

                                                if resp.clicked() {
                                                    let mut st = self.store.lock().unwrap();
                                                    st.snapshot_undo();
                                                    if m.kind == "audio" {
                                                        st.project.audio_track.push(AudioClip {
                                                            id: uid("a"), media_id: m.id.clone(), label: m.name.clone(),
                                                            start: self.playhead, duration: m.duration.max(1.0), in_point: 0.0,
                                                            volume: 1.0, fade_in: 0.0, fade_out: 0.4, audio_fx: "normal".into(), layer: 0,
                                                        });
                                                    } else {
                                                        let def_s = st.project.video_track.iter().fold(0.0_f64, |acc, c| acc.max(c.start + c.duration));
                                                        let has_audio_track = !st.project.audio_track.is_empty();
                                                        st.project.video_track.push(VideoClip {
                                                            id: uid("v"), media_id: m.id.clone(), label: m.name.clone(),
                                                            start: def_s, duration: m.duration.min(10.0).max(1.0), in_point: 0.0,
                                                            speed: 1.0,
                                                            volume: if has_audio_track { 0.0 } else { 1.0 },
                                                            muted: has_audio_track,
                                                            brightness: 0.0, contrast: 1.0,
                                                            saturation: 1.0, vignette: 0.0, blur: 0.0, rgb_glitch: 0.0,
                                                            flip_h: false, flip_v: false, reverse: false, freeze: false,
                                                            blend_mode: "normal".into(), transition_in: "none".into(), transition_dur: 0.35,
                                                            filter: "none".into(), filter_intensity: 0.85, layer: 0, keyframes: vec![],
                                                        });
                                                    }
                                                    st.persist();
                                                    st.set_toast(format!("Đã thêm {}", m.name), false);
                                                }

                                                ui.add_space(3.0);
                                                ui.add(egui::Label::new(RichText::new(&m.name).size(10.5).color(TEXT_SEC)).truncate());
                                            });
                                            if idx % 2 == 1 { ui.end_row(); }
                                        }
                                    });
                                });
                            }
                            LeftTab::Text => {
                                // Clean 4-way segmented sub-tabs: [Việt Đẹp] [FX EN] [Font EN] [SVN]
                                egui::Frame::none()
                                    .fill(Color32::from_rgb(13, 13, 17))
                                    .rounding(Rounding::same(7.0))
                                    .inner_margin(egui::Margin::same(3.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 2.0;
                                            let seg_w = ((ui.available_width() - 6.0) / 4.0).max(52.0);
                                            for (st, lbl, tip) in [
                                                (TextSubTab::Vietnamese, "Việt Đẹp", "Kho font Việt mềm & font CapCut"),
                                                (TextSubTab::EnglishFx, "FX EN", "Hiệu ứng chữ Tiếng Anh (Chrome, Neon, 3D...)"),
                                                (TextSubTab::EnglishFonts, "Font EN", "Kho font chữ hiển thị Tiếng Anh"),
                                                (TextSubTab::SvnFonts, "SVN", "Kho 379 font Việt hóa SVN"),
                                            ] {
                                                let active = self.text_sub_tab == st;
                                                let b = egui::Button::new(RichText::new(lbl).size(10.5).color(if active { TEXT_PRI } else { TEXT_SEC }))
                                                    .fill(if active { BG_CTRL } else { Color32::TRANSPARENT })
                                                    .stroke(Stroke::NONE)
                                                    .rounding(Rounding::same(5.0))
                                                    .min_size(Vec2::new(seg_w, 22.0));
                                                if attach_tooltip(ui.add(b), tip).clicked() { self.text_sub_tab = st; }
                                            }
                                        });
                                    });
                                ui.add_space(10.0);

                                match self.text_sub_tab {
                                    TextSubTab::Vietnamese => {
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.vn_query)
                                                    .hint_text(format!("Tìm {} font Việt & CapCut...", self.fonts.vietnamese.len()))
                                                    .desired_width((ui.available_width() - 62.0).max(100.0)),
                                            );
                                            if attach_tooltip(primary_cta_btn(ui, "+ Chữ", 54.0, 22.0), "Thêm dòng chữ mới tại đầu phát").clicked() {
                                                let mut cue = make_simple_cue(self.playhead, 2.2, "Văn bản mới");
                                                cue.base_font = "cc_sans_med".into();
                                                for tk in &mut cue.tokens { tk.font = Some("cc_sans_med".into()); }
                                                let cid = cue.id.clone();
                                                let mut st = self.store.lock().unwrap();
                                                st.snapshot_undo();
                                                st.project.lyrics_track.push(cue);
                                                st.persist();
                                                drop(st);
                                                self.select_item(TrackKind::Lyrics, cid);
                                            }
                                        });
                                        ui.add_space(8.0);
                                        let kw = self.vn_query.trim().to_lowercase();
                                        let vn_list: Vec<(String, String)> = self
                                            .fonts
                                            .vietnamese
                                            .iter()
                                            .filter(|f| kw.is_empty() || f.label.to_lowercase().contains(&kw))
                                            .map(|f| (f.id.clone(), f.label.clone()))
                                            .collect();
                                        egui::ScrollArea::vertical().show(ui, |ui| {
                                            for (fid, lbl) in vn_list {
                                                let mut parts = lbl.split(" · ");
                                                let name = parts.next().unwrap_or(&lbl);
                                                let tag = parts.next().unwrap_or("Việt mềm");
                                                let is_capcut = tag.contains("CapCut");
                                                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
                                                let p = ui.painter_at(r);
                                                p.rect_filled(r, Rounding::same(7.0), if resp.hovered() { BG_HOVER } else { BG_CARD });
                                                p.rect_stroke(r, Rounding::same(7.0), Stroke::new(1.0_f32, if resp.hovered() { ACCENT } else { BORDER_SUBTLE }));
                                                p.text(Pos2::new(r.min.x + 10.0, r.center().y - 5.5), Align2::LEFT_CENTER, name, FontId::proportional(12.0), TEXT_PRI);
                                                p.text(
                                                    Pos2::new(r.min.x + 10.0, r.center().y + 8.5),
                                                    Align2::LEFT_CENTER,
                                                    tag,
                                                    FontId::proportional(9.5),
                                                    if is_capcut { ACCENT } else { TEXT_MUT },
                                                );
                                                if resp.hovered() {
                                                    p.text(Pos2::new(r.max.x - 10.0, r.center().y), Align2::RIGHT_CENTER, "Dùng", FontId::proportional(10.5), ACCENT);
                                                }
                                                if resp.clicked() {
                                                    self.apply_font_to_selection_or_insert(&fid, name, "Chữ Việt mềm mại");
                                                }
                                                ui.add_space(4.0);
                                            }
                                        });
                                    }
                                    TextSubTab::EnglishFx => {
                                        let card_w = ((ui.available_width() - 10.0) * 0.5).max(100.0);
                                        egui::ScrollArea::vertical().show(ui, |ui| {
                                            egui::Grid::new("en_fx_grid").num_columns(2).spacing([10.0, 10.0]).show(ui, |ui| {
                                                for (i, pr) in ENGLISH_PRESETS.iter().enumerate() {
                                                    let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, 68.0), Sense::click());
                                                    paint_effect_preview_card(
                                                        ui.painter_at(r),
                                                        r,
                                                        pr.sample,
                                                        pr.title,
                                                        pr.effect,
                                                        pr.top_col,
                                                        pr.bot_col,
                                                        pr.accent,
                                                        false,
                                                        resp.hovered(),
                                                    );
                                                    if attach_tooltip(resp, &format!("{} ({})", pr.title, pr.subtitle)).clicked() {
                                                        self.apply_english_preset(pr);
                                                    }
                                                    if i % 2 == 1 { ui.end_row(); }
                                                }
                                            });
                                        });
                                    }
                                    TextSubTab::EnglishFonts => {
                                        let en_list: Vec<(String, String)> = self
                                            .fonts
                                            .english
                                            .iter()
                                            .map(|f| (f.id.clone(), f.label.clone()))
                                            .collect();
                                        egui::ScrollArea::vertical().show(ui, |ui| {
                                            for (fid, lbl) in en_list {
                                                let mut parts = lbl.split(" · ");
                                                let name = parts.next().unwrap_or(&lbl);
                                                let tag = parts.next().unwrap_or("Display");
                                                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
                                                let p = ui.painter_at(r);
                                                p.rect_filled(r, Rounding::same(7.0), if resp.hovered() { BG_HOVER } else { BG_CARD });
                                                p.rect_stroke(r, Rounding::same(7.0), Stroke::new(1.0_f32, if resp.hovered() { ACCENT } else { BORDER_SUBTLE }));
                                                p.text(Pos2::new(r.min.x + 10.0, r.center().y - 5.0), Align2::LEFT_CENTER, name, FontId::proportional(12.0), TEXT_PRI);
                                                p.text(Pos2::new(r.min.x + 10.0, r.center().y + 9.0), Align2::LEFT_CENTER, tag, FontId::proportional(9.5), TEXT_MUT);
                                                if resp.hovered() {
                                                    p.text(Pos2::new(r.max.x - 10.0, r.center().y), Align2::RIGHT_CENTER, "Áp dụng", FontId::proportional(10.5), ACCENT);
                                                }
                                                if resp.clicked() {
                                                    self.apply_font_to_selection_or_insert(&fid, name, name);
                                                }
                                                ui.add_space(4.0);
                                            }
                                        });
                                    }
                                    TextSubTab::SvnFonts => {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.svn_query)
                                                .hint_text(format!("Tìm trong {} font SVN...", self.fonts.svn.len()))
                                                .desired_width(f32::INFINITY),
                                        );
                                        ui.add_space(6.0);
                                        let kw = self.svn_query.trim().to_lowercase();
                                        let matches: Vec<(String, String)> = self
                                            .fonts
                                            .svn
                                            .iter()
                                            .filter(|f| kw.is_empty() || f.label.to_lowercase().contains(&kw))
                                            .take(60)
                                            .map(|f| (f.id.clone(), f.label.clone()))
                                            .collect();

                                        egui::ScrollArea::vertical().show(ui, |ui| {
                                            for (fid, lbl) in matches {
                                                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
                                                let p = ui.painter_at(r);
                                                if resp.hovered() {
                                                    p.rect_filled(r, Rounding::same(5.0), BG_HOVER);
                                                    p.text(Pos2::new(r.max.x - 8.0, r.center().y), Align2::RIGHT_CENTER, "Dùng", FontId::proportional(10.5), ACCENT);
                                                }
                                                p.text(Pos2::new(r.min.x + 8.0, r.center().y), Align2::LEFT_CENTER, &lbl, FontId::proportional(11.5), TEXT_PRI);
                                                if resp.clicked() {
                                                    self.apply_font_to_selection_or_insert(&fid, &lbl, lbl.trim_start_matches("SVN-"));
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                            LeftTab::Effects => {
                                // Category filter pills
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                                    for cat in ["Tất cả", "Phim", "Đêm", "Mềm", "Cổ điển"] {
                                        if style_toggle(ui, cat, self.filter_cat == cat) {
                                            self.filter_cat = cat;
                                        }
                                    }
                                });
                                ui.add_space(8.0);

                                // Identify target video clip (selected video OR active video at playhead OR first video)
                                let target_vid_info: Option<(String, String, f64)> = {
                                    let st = self.store.lock().unwrap();
                                    let sel_v = match &self.selected {
                                        Some(Selection { track: TrackKind::Video, id }) => {
                                            st.project.video_track.iter().find(|v| v.id == *id)
                                        }
                                        _ => None,
                                    };
                                    sel_v
                                        .or_else(|| {
                                            st.project.video_track.iter().rev().find(|v| {
                                                self.playhead >= v.start && self.playhead < v.start + v.duration
                                            })
                                        })
                                        .or_else(|| st.project.video_track.first())
                                        .map(|v| (v.id.clone(), v.filter.clone(), v.filter_intensity))
                                };

                                if let Some((ref vid_id, ref cur_fid, mut cur_int)) = target_vid_info {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("Đang lọc: {}", video_filter_label(cur_fid))).size(10.5).color(if cur_fid == "none" { TEXT_MUT } else { ACCENT }));
                                        if cur_fid != "none" {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if attach_tooltip(ui.small_button("Gốc"), "Bỏ bộ lọc màu hiện tại").clicked() {
                                                    let mut st = self.store.lock().unwrap();
                                                    st.snapshot_undo();
                                                    if let Some(v) = st.project.video_track.iter_mut().find(|x| x.id == *vid_id) {
                                                        v.filter = "none".into();
                                                    }
                                                    st.persist();
                                                }
                                            });
                                        }
                                    });
                                    ui.add_space(4.0);
                                    let mut pct = cur_int * 100.0;
                                    if pro_slider(ui, "Cường độ lọc", &mut pct, 0.0..=100.0, 0, "%") {
                                        cur_int = pct / 100.0;
                                        let mut st = self.store.lock().unwrap();
                                        if let Some(v) = st.project.video_track.iter_mut().find(|x| x.id == *vid_id) {
                                            v.filter_intensity = cur_int;
                                        }
                                        st.persist();
                                    }
                                    ui.add_space(6.0);
                                }

                                let cur_active_filter = target_vid_info.as_ref().map(|x| x.1.as_str()).unwrap_or("none");
                                let card_w = ((ui.available_width() - 10.0) * 0.5).max(98.0);
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    egui::Grid::new("fx_grid").num_columns(2).spacing([10.0, 10.0]).show(ui, |ui| {
                                        let filtered: Vec<_> = VIDEO_FILTERS
                                            .iter()
                                            .filter(|f| self.filter_cat == "Tất cả" || f.id == "none" || f.category == self.filter_cat)
                                            .collect();
                                        for (i, flt) in filtered.iter().enumerate() {
                                            let is_active = cur_active_filter == flt.id;
                                            let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, 60.0), Sense::click());
                                            let p = ui.painter_at(r);
                                            paint_two_tone_rect(
                                                &p,
                                                r,
                                                Color32::from_rgb(flt.top_col[0], flt.top_col[1], flt.top_col[2]),
                                                Color32::from_rgb(flt.bot_col[0], flt.bot_col[1], flt.bot_col[2]),
                                                8.0,
                                            );
                                            // Subtle highlight dot + bottom legibility scrim
                                            p.circle_filled(
                                                Pos2::new(r.min.x + 12.0, r.min.y + 12.0),
                                                4.0,
                                                Color32::from_rgb(flt.badge_col[0], flt.badge_col[1], flt.badge_col[2]),
                                            );
                                            let bar = Rect::from_min_max(Pos2::new(r.min.x, r.max.y - 22.0), r.max);
                                            p.rect_filled(bar, Rounding { nw: 0.0, ne: 0.0, sw: 8.0, se: 8.0 }, Color32::from_rgba_unmultiplied(10, 10, 14, 175));
                                            p.text(bar.center(), Align2::CENTER_CENTER, flt.name, FontId::proportional(10.8), if is_active { ACCENT } else { TEXT_PRI });
                                            p.rect_stroke(
                                                r,
                                                Rounding::same(8.0),
                                                Stroke::new(
                                                    if is_active { 1.6_f32 } else { 1.0_f32 },
                                                    if is_active { ACCENT } else if resp.hovered() { Color32::from_rgb(90, 90, 110) } else { BORDER_SUBTLE },
                                                ),
                                            );
                                            if resp.clicked() {
                                                if let Some((ref vid_id, _, _)) = target_vid_info {
                                                    let mut st = self.store.lock().unwrap();
                                                    st.snapshot_undo();
                                                    if let Some(v) = st.project.video_track.iter_mut().find(|x| x.id == *vid_id) {
                                                        v.filter = flt.id.into();
                                                        if flt.id != "none" && v.filter_intensity < 0.05 {
                                                            v.filter_intensity = 0.85;
                                                        }
                                                    }
                                                    st.persist();
                                                    st.set_toast(format!("Bộ lọc: {}", flt.name), false);
                                                    drop(st);
                                                    self.selected = Some(Selection { track: TrackKind::Video, id: vid_id.clone() });
                                                } else {
                                                    self.store.lock().unwrap().set_toast("Thêm 1 video vào timeline trước", false);
                                                }
                                            }
                                            if i % 2 == 1 { ui.end_row(); }
                                        }
                                    });
                                });
                            }
                        }
                    });
            });
    }

    // ---------- 3. Floating Right Inspector Card (Pro Sliders + Visual Text Effect Swatches) ----------
    fn ui_right_inspector(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("right_inspector")
            .default_width(304.0)
            .min_width(258.0)
            .max_width(390.0)
            .frame(egui::Frame::none().fill(BG_BED).inner_margin(egui::Margin { left: 3.0, right: 6.0, top: 3.0, bottom: 3.0 }))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(14.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .show(ui, |ui| {
                        ui.set_min_height(ui.available_height());
                        let Some(sel) = self.selected.clone() else {
                            ui.label(RichText::new("Chi tiết dự án").size(12.5).strong().color(TEXT_PRI));
                            hairline_sep(ui);
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                let (aspect, w, h, fps, dur) = {
                                    let st = self.store.lock().unwrap();
                                    (
                                        st.project.settings.aspect.clone(),
                                        st.project.settings.width,
                                        st.project.settings.height,
                                        st.project.settings.fps,
                                        st.total_duration(),
                                    )
                                };
                                detail_row(ui, "Khung hình", &format!("{} ({}×{})", aspect, w, h));
                                detail_row(ui, "Tốc độ", &format!("{} fps", fps));
                                detail_row(ui, "Thời lượng", &format!("{:.1} giây", dur));
                                detail_row(ui, "Kho font", &format!("{} VN · {} EN · {} SVN", self.fonts.vietnamese.len(), self.fonts.english.len(), self.fonts.svn.len()));
                                ui.add_space(2.0);
                                ui.label(RichText::new("Tỷ lệ khung hình nhanh").size(11.0).color(TEXT_SEC));
                                ui.add_space(3.0);
                                ui.horizontal(|ui| {
                                    for a in ["4:3", "9:16", "16:9", "1:1"] {
                                        if style_toggle(ui, a, aspect == a) {
                                            let (nw, nh) = aspect_dims(a);
                                            let mut st = self.store.lock().unwrap();
                                            st.snapshot_undo();
                                            st.project.settings.aspect = a.into();
                                            st.project.settings.width = nw;
                                            st.project.settings.height = nh;
                                            st.persist();
                                        }
                                    }
                                });
                                hairline_sep(ui);
                                ui.label(RichText::new("Phím tắt nhanh").size(11.0).color(TEXT_SEC));
                                ui.add_space(2.0);
                                for (k, desc) in [
                                    ("Space", "Phát / Tạm dừng"),
                                    ("S / Ctrl+B", "Tách đoạn tại đầu phát"),
                                    ("K", "Đặt Keyframe"),
                                    ("M", "Đánh dấu nhịp Beat"),
                                    ("Ctrl+D", "Nhân đôi đoạn"),
                                    ("Ctrl+Z / Y", "Hoàn tác / Làm lại"),
                                    ("F / F11", "Toàn màn hình video / app"),
                                    ("Chuột phải", "Menu công cụ đoạn"),
                                    ("Delete", "Xóa đoạn đang chọn"),
                                ] {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(k).size(10.5).color(ACCENT).monospace());
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(RichText::new(desc).size(10.5).color(TEXT_MUT));
                                        });
                                    });
                                }
                            });
                            return;
                        };

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            let tabs: &[(InspTab, &str)] = match sel.track {
                                TrackKind::Lyrics => &[
                                    (InspTab::Main, "Văn bản"),
                                    (InspTab::Effects, "Hiệu ứng"),
                                    (InspTab::Anim, "Hoạt ảnh"),
                                    (InspTab::Keyframe, "Biến đổi"),
                                ],
                                TrackKind::Video => &[(InspTab::Main, "Video"), (InspTab::Color, "Màu sắc")],
                                TrackKind::Audio => &[(InspTab::Main, "Âm thanh")],
                            };
                            if !tabs.iter().any(|(t, _)| *t == self.insp_tab) {
                                self.insp_tab = tabs[0].0;
                            }
                            for &(t, name) in tabs {
                                if underline_tab(ui, name, self.insp_tab == t) {
                                    self.insp_tab = t;
                                }
                            }
                        });
                        hairline_sep(ui);

                        let mut changed = false;
                        // Capture a debounced undo snapshot before Inspector mutations so Ctrl+Z always works cleanly
                        let pre_snap = if self.last_insp_undo_inst.elapsed().as_secs_f32() > 0.85 {
                            serde_json::to_string(&self.store.lock().unwrap().project).ok()
                        } else {
                            None
                        };

                        egui::ScrollArea::vertical().show(ui, |ui| {
                            let mut st = self.store.lock().unwrap();
                            match sel.track {
                                TrackKind::Lyrics => {
                                    let Some(cue) = st.project.lyrics_track.iter_mut().find(|c| c.id == sel.id) else { return; };
                                    if let Some(wi) = self.active_word_idx {
                                        if wi >= cue.tokens.len() { self.active_word_idx = None; }
                                    }

                                    match self.insp_tab {
                                        InspTab::Main => {
                                            // Clean word-chip selector
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                                                if style_toggle(ui, "Cả câu", self.active_word_idx.is_none()) {
                                                    self.active_word_idx = None;
                                                }
                                                for (i, tk) in cue.tokens.iter().enumerate() {
                                                    let lbl = if tk.text.is_empty() { "..." } else { tk.text.as_str() };
                                                    if style_toggle(ui, lbl, self.active_word_idx == Some(i)) {
                                                        self.active_word_idx = Some(i);
                                                    }
                                                }
                                                if ui.small_button("+").on_hover_text("Thêm từ nhấn riêng").clicked() {
                                                    cue.tokens.push(default_token("word", 0.0));
                                                    self.active_word_idx = Some(cue.tokens.len() - 1);
                                                    changed = true;
                                                }
                                            });
                                            ui.add_space(10.0);

                                            if let Some(wi) = self.active_word_idx {
                                                let mut remove_word = false;
                                                let can_delete_word = cue.tokens.len() > 1;
                                                if let Some(tk) = cue.tokens.get_mut(wi) {
                                                    ui.horizontal(|ui| {
                                                        changed |= ui.add(egui::TextEdit::singleline(&mut tk.text).desired_width(ui.available_width() - 74.0)).changed();
                                                        changed |= ui.add(egui::DragValue::new(&mut tk.appear_offset).speed(0.05).range(0.0..=30.0).prefix("+").suffix("s")).on_hover_text("Trễ xuất hiện").changed();
                                                        if can_delete_word && ui.small_button("×").on_hover_text("Xóa từ này").clicked() {
                                                            remove_word = true;
                                                        }
                                                    });
                                                    ui.add_space(8.0);

                                                    let cur_fid = tk.font.clone().unwrap_or_else(|| cue.base_font.clone());
                                                    if let Some(new_f) = font_picker_combo(ui, "word_font", &cur_fid, &mut self.font_filter, &self.fonts) {
                                                        tk.font = Some(new_f);
                                                        changed = true;
                                                    }
                                                    ui.add_space(8.0);

                                                    let mut sz = tk.size.unwrap_or(cue.base_size);
                                                    if pro_slider(ui, "Cỡ chữ", &mut sz, 14.0..=220.0, 0, "px") {
                                                        tk.size = Some(sz);
                                                        changed = true;
                                                    }
                                                    let mut ls = tk.letter_spacing.unwrap_or(0.0);
                                                    if pro_slider(ui, "Giãn chữ", &mut ls, -4.0..=24.0, 0, "px") {
                                                        tk.letter_spacing = Some(ls);
                                                        changed = true;
                                                    }
                                                    ui.add_space(6.0);
                                                    ui.horizontal(|ui| {
                                                        if style_toggle_tip(ui, "B", tk.bold, "In đậm") { tk.bold = !tk.bold; changed = true; }
                                                        if style_toggle_tip(ui, "I", tk.italic, "In nghiêng") { tk.italic = !tk.italic; changed = true; }
                                                        if style_toggle_tip(ui, "U", tk.underline, "Gạch chân") { tk.underline = !tk.underline; changed = true; }
                                                        if style_toggle_tip(ui, "AA", tk.uppercase, "Viết hoa toàn bộ") { tk.uppercase = !tk.uppercase; changed = true; }
                                                        ui.add_space(6.0);
                                                        let mut rgb = parse_hex_color(tk.color.as_deref().unwrap_or("#ffffff"));
                                                        if ui.color_edit_button_srgb(&mut rgb).on_hover_text("Màu chữ").changed() {
                                                            tk.color = Some(to_hex_color(rgb));
                                                            changed = true;
                                                        }
                                                    });

                                                    ui.add_space(8.0);
                                                    egui::CollapsingHeader::new(RichText::new("Viền & Phát sáng").size(11.5).color(TEXT_SEC))
                                                        .default_open(false)
                                                        .show(ui, |ui| {
                                                            let mut gr = tk.glow_radius.unwrap_or(10.0);
                                                            if pro_slider(ui, "Phát sáng", &mut gr, 0.0..=32.0, 0, "") { tk.glow_radius = Some(gr); changed = true; }
                                                            ui.horizontal(|ui| {
                                                                ui.label(RichText::new("Màu sáng").size(11.0).color(TEXT_SEC));
                                                                let mut grgb = parse_hex_color(tk.glow_color.as_deref().unwrap_or("#ffffff"));
                                                                if ui.color_edit_button_srgb(&mut grgb).changed() { tk.glow_color = Some(to_hex_color(grgb)); changed = true; }
                                                                ui.add_space(10.0);
                                                                ui.label(RichText::new("Màu viền").size(11.0).color(TEXT_SEC));
                                                                let mut sc = parse_hex_color(tk.stroke_color.as_deref().unwrap_or("#000000"));
                                                                if ui.color_edit_button_srgb(&mut sc).changed() { tk.stroke_color = Some(to_hex_color(sc)); changed = true; }
                                                            });
                                                            let mut sw = tk.stroke_width.unwrap_or(0.0);
                                                            if pro_slider(ui, "Độ dày viền", &mut sw, 0.0..=8.0, 1, "px") { tk.stroke_width = Some(sw); changed = true; }
                                                        });
                                                }
                                                if remove_word {
                                                    cue.tokens.remove(wi);
                                                    self.active_word_idx = None;
                                                    changed = true;
                                                }
                                            } else {
                                                let mut full_line = cue.tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
                                                if ui.add(egui::TextEdit::multiline(&mut full_line).desired_rows(2).desired_width(f32::INFINITY)).changed() {
                                                    let words: Vec<&str> = full_line.split_whitespace().collect();
                                                    if words.is_empty() {
                                                        cue.tokens = vec![default_token("", 0.0)];
                                                    } else if words.len() == cue.tokens.len() {
                                                        for (i, w) in words.iter().enumerate() { cue.tokens[i].text = (*w).to_string(); }
                                                    } else {
                                                        let template = cue.tokens.first().cloned().unwrap_or_else(|| default_token("", 0.0));
                                                        cue.tokens = words.iter().map(|w| {
                                                            let mut nt = template.clone();
                                                            nt.text = (*w).to_string();
                                                            nt
                                                        }).collect();
                                                    }
                                                    changed = true;
                                                }
                                                ui.add_space(10.0);

                                                let cur_fid = cue.tokens.first().and_then(|t| t.font.clone()).unwrap_or_else(|| cue.base_font.clone());
                                                if let Some(new_f) = font_picker_combo(ui, "line_font", &cur_fid, &mut self.font_filter, &self.fonts) {
                                                    cue.base_font = new_f.clone();
                                                    for tk in &mut cue.tokens { tk.font = Some(new_f.clone()); }
                                                    changed = true;
                                                }
                                                ui.add_space(8.0);

                                                let mut sz = cue.tokens.first().and_then(|t| t.size).unwrap_or(cue.base_size);
                                                if pro_slider(ui, "Cỡ chữ", &mut sz, 14.0..=220.0, 0, "px") {
                                                    cue.base_size = sz;
                                                    for tk in &mut cue.tokens { tk.size = Some(sz); }
                                                    changed = true;
                                                }
                                                let mut ls = cue.tokens.first().and_then(|t| t.letter_spacing).unwrap_or(0.0);
                                                if pro_slider(ui, "Giãn chữ", &mut ls, -4.0..=24.0, 0, "px") {
                                                    for tk in &mut cue.tokens { tk.letter_spacing = Some(ls); }
                                                    changed = true;
                                                }
                                                ui.add_space(6.0);

                                                let b0 = cue.tokens.first().map(|t| t.bold).unwrap_or(false);
                                                let i0 = cue.tokens.first().map(|t| t.italic).unwrap_or(false);
                                                let u0 = cue.tokens.first().map(|t| t.underline).unwrap_or(false);
                                                let a0 = cue.tokens.first().map(|t| t.uppercase).unwrap_or(false);
                                                let mut rgb = parse_hex_color(cue.tokens.first().and_then(|t| t.color.as_deref()).unwrap_or("#ffffff"));
                                                ui.horizontal(|ui| {
                                                    if style_toggle_tip(ui, "B", b0, "In đậm") { for tk in &mut cue.tokens { tk.bold = !b0; } changed = true; }
                                                    if style_toggle_tip(ui, "I", i0, "In nghiêng") { for tk in &mut cue.tokens { tk.italic = !i0; } changed = true; }
                                                    if style_toggle_tip(ui, "U", u0, "Gạch chân") { for tk in &mut cue.tokens { tk.underline = !u0; } changed = true; }
                                                    if style_toggle_tip(ui, "AA", a0, "Viết hoa toàn bộ") { for tk in &mut cue.tokens { tk.uppercase = !a0; } changed = true; }
                                                    ui.add_space(6.0);
                                                    if ui.color_edit_button_srgb(&mut rgb).on_hover_text("Màu chữ").changed() {
                                                        let hx = to_hex_color(rgb);
                                                        for tk in &mut cue.tokens { tk.color = Some(hx.clone()); }
                                                        changed = true;
                                                    }
                                                });

                                                ui.add_space(8.0);
                                                egui::CollapsingHeader::new(RichText::new("Viền & Phát sáng").size(11.5).color(TEXT_SEC))
                                                    .default_open(false)
                                                    .show(ui, |ui| {
                                                        let mut gr = cue.tokens.first().and_then(|t| t.glow_radius).unwrap_or(10.0);
                                                        if pro_slider(ui, "Phát sáng", &mut gr, 0.0..=32.0, 0, "") {
                                                            for tk in &mut cue.tokens { tk.glow_radius = Some(gr); }
                                                            changed = true;
                                                        }
                                                        let mut sw = cue.tokens.first().and_then(|t| t.stroke_width).unwrap_or(0.0);
                                                        if pro_slider(ui, "Viền", &mut sw, 0.0..=8.0, 1, "px") {
                                                            for tk in &mut cue.tokens { tk.stroke_width = Some(sw); }
                                                            changed = true;
                                                        }
                                                        ui.horizontal(|ui| {
                                                            ui.label(RichText::new("Màu sáng").size(10.5).color(TEXT_SEC));
                                                            let mut grgb = parse_hex_color(cue.tokens.first().and_then(|t| t.glow_color.as_deref()).unwrap_or("#ffffff"));
                                                            if ui.color_edit_button_srgb(&mut grgb).changed() {
                                                                let hx = to_hex_color(grgb);
                                                                for tk in &mut cue.tokens { tk.glow_color = Some(hx.clone()); }
                                                                changed = true;
                                                            }
                                                            ui.add_space(8.0);
                                                            ui.label(RichText::new("Màu viền").size(10.5).color(TEXT_SEC));
                                                            let mut sc = parse_hex_color(cue.tokens.first().and_then(|t| t.stroke_color.as_deref()).unwrap_or("#000000"));
                                                            if ui.color_edit_button_srgb(&mut sc).changed() {
                                                                let hx = to_hex_color(sc);
                                                                for tk in &mut cue.tokens { tk.stroke_color = Some(hx.clone()); }
                                                                changed = true;
                                                            }
                                                        });
                                                    });
                                            }

                                            if changed {
                                                cue.label = cue.tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
                                            }

                                            egui::CollapsingHeader::new(RichText::new("Nền chữ & Thư pháp phụ").size(11.5).color(TEXT_SEC))
                                                .default_open(cue.plate_opacity > 0.01 || cue.overlay_text.is_some())
                                                .show(ui, |ui| {
                                                    changed |= pro_slider(ui, "Độ mờ nền", &mut cue.plate_opacity, 0.0..=1.0, 2, "");
                                                    if cue.plate_opacity > 0.01 {
                                                        changed |= pro_slider(ui, "Bo góc", &mut cue.plate_radius, 0.0..=32.0, 0, "px");
                                                        ui.horizontal(|ui| {
                                                            ui.label(RichText::new("Màu nền").size(11.0).color(TEXT_SEC));
                                                            let mut pc = parse_hex_color(&cue.plate_color);
                                                            if ui.color_edit_button_srgb(&mut pc).changed() { cue.plate_color = to_hex_color(pc); changed = true; }
                                                        });
                                                    }
                                                    ui.add_space(4.0);
                                                    let mut ov_txt = cue.overlay_text.clone().unwrap_or_default();
                                                    if ui.add(egui::TextEdit::singleline(&mut ov_txt).hint_text("Chữ thư pháp chìm phía sau...").desired_width(f32::INFINITY)).changed() {
                                                        cue.overlay_text = if ov_txt.is_empty() { None } else { Some(ov_txt) };
                                                        changed = true;
                                                    }
                                                });
                                            ui.add_space(8.0);
                                            let cur_cid = sel.id.clone();
                                            let mut do_apply_all = false;
                                            let mut do_copy_style = false;
                                            let mut do_paste_style = false;
                                            ui.horizontal(|ui| {
                                                if attach_tooltip(ui.small_button("Áp cho tất cả"), "Áp font, màu, hiệu ứng & hoạt ảnh của câu này cho toàn bộ các câu chữ").clicked() {
                                                    do_apply_all = true;
                                                }
                                                if attach_tooltip(ui.small_button("Chép kiểu"), "Sao chép kiểu chữ để dán sang câu khác").clicked() {
                                                    do_copy_style = true;
                                                }
                                                if self.copied_lyric_style.is_some() && attach_tooltip(ui.small_button("Dán kiểu"), "Dán kiểu chữ đã sao chép vào câu này").clicked() {
                                                    do_paste_style = true;
                                                }
                                            });
                                            if do_apply_all || do_copy_style || do_paste_style {
                                                drop(st);
                                                if do_apply_all { self.action_apply_lyric_style_to_all(&cur_cid); }
                                                if do_copy_style { self.action_copy_lyric_style(&cur_cid); }
                                                if do_paste_style { self.action_paste_lyric_style(&cur_cid); }
                                                return;
                                            }
                                        }
                                        InspTab::Effects => {
                                            // Visual CapCut Text Effect Swatch Grid!
                                            let cur_fx = if let Some(wi) = self.active_word_idx {
                                                cue.tokens.get(wi).and_then(|t| t.effect.as_deref()).unwrap_or("none")
                                            } else {
                                                cue.tokens.first().and_then(|t| t.effect.as_deref()).unwrap_or("none")
                                            }.to_string();

                                            let card_w = ((ui.available_width() - 8.0) * 0.5).max(100.0);
                                            egui::Grid::new("insp_fx_grid").num_columns(2).spacing([8.0, 8.0]).show(ui, |ui| {
                                                for (i, fx) in TEXT_EFFECTS.iter().enumerate() {
                                                    let active = cur_fx == fx.id;
                                                    let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, 54.0), Sense::click());
                                                    paint_effect_preview_card(
                                                        ui.painter_at(r),
                                                        r,
                                                        fx.sample,
                                                        fx.name,
                                                        fx.id,
                                                        fx.top_col,
                                                        fx.bot_col,
                                                        fx.accent_col,
                                                        active,
                                                        resp.hovered(),
                                                    );
                                                    if resp.clicked() {
                                                        let val = if fx.id == "none" { None } else { Some(fx.id.to_string()) };
                                                        if let Some(wi) = self.active_word_idx {
                                                            if let Some(tk) = cue.tokens.get_mut(wi) { tk.effect = val; }
                                                        } else {
                                                            for tk in &mut cue.tokens { tk.effect = val.clone(); }
                                                        }
                                                        changed = true;
                                                    }
                                                    if i % 2 == 1 { ui.end_row(); }
                                                }
                                            });
                                        }
                                        InspTab::Anim => {
                                            changed |= anim_grid_ui(ui, "Vào", &mut cue.anim_in, Some(&mut cue.anim_in_dur), &[
                                                ("none", "Không"), ("fade", "Mờ vào"), ("pop", "Bật nổi"), ("slide_up", "Trượt lên"),
                                                ("slide_down", "Trượt xuống"), ("slide_left", "Trượt trái"), ("slide_right", "Trượt phải"), ("blur_in", "Mờ nét vào"),
                                            ]);
                                            hairline_sep(ui);
                                            changed |= anim_grid_ui(ui, "Ra", &mut cue.anim_out, Some(&mut cue.anim_out_dur), &[
                                                ("none", "Không"), ("fade", "Mờ dần"), ("zoom_out", "Thu nhỏ"), ("slide_up", "Trượt lên"),
                                                ("slide_down", "Trượt xuống"), ("blur_out", "Mờ nét ra"),
                                            ]);
                                            hairline_sep(ui);
                                            changed |= anim_grid_ui(ui, "Lặp", &mut cue.anim_loop, None, &[
                                                ("none", "Không"), ("pulse", "Nhịp tim"), ("float", "Lơ lửng"), ("shake", "Rung nhẹ"), ("glow_pulse", "Đèn neon"),
                                            ]);
                                        }
                                        InspTab::Keyframe | InspTab::Color => {
                                            let rel_t = clamp_f64(self.playhead - cue.start, 0.0, cue.duration);
                                            let (kf_ch, jump_t) = keyframe_panel_ui(ui, &mut cue.keyframes, rel_t, true);
                                            changed |= kf_ch;
                                            if let Some(jt) = jump_t {
                                                let target = cue.start + jt;
                                                drop(st);
                                                self.seek_to(target);
                                                return;
                                            }
                                        }
                                    }
                                }
                                TrackKind::Video => {
                                    let Some(clip) = st.project.video_track.iter_mut().find(|c| c.id == sel.id) else { return; };
                                    if self.insp_tab == InspTab::Main {
                                        let rel_t = clamp_f64(self.playhead - clip.start, 0.0, clip.duration);
                                        let (kf_ch, jump_t) = keyframe_panel_ui(ui, &mut clip.keyframes, rel_t, false);
                                        changed |= kf_ch;
                                        if let Some(jt) = jump_t {
                                            let target = clip.start + jt;
                                            drop(st);
                                            self.seek_to(target);
                                            return;
                                        }
                                        hairline_sep(ui);
                                        changed |= pro_slider(ui, "Tốc độ", &mut clip.speed, 0.25..=4.0, 2, "x");
                                        let mut do_extract_audio = false;
                                        ui.horizontal(|ui| {
                                            let sound_lbl = if clip.muted { "Đã tắt tiếng" } else { "Âm thanh gốc" };
                                            if style_toggle_tip(ui, sound_lbl, !clip.muted, "Bật / Tắt tiếng gốc của video clip") {
                                                clip.muted = !clip.muted;
                                                if !clip.muted && clip.volume < 0.05 {
                                                    clip.volume = 1.0;
                                                }
                                                changed = true;
                                            }
                                            if attach_tooltip(ui.small_button("Tách âm thanh"), "Tách tiếng gốc của video xuống hàng A1 riêng để chỉnh độc lập").clicked() {
                                                do_extract_audio = true;
                                            }
                                        });
                                        if do_extract_audio {
                                            let vid_id = sel.id.clone();
                                            drop(st);
                                            self.action_extract_audio(&vid_id);
                                            return;
                                        }
                                        if !clip.muted {
                                            let mut vol_pct = clip.volume * 100.0;
                                            if pro_slider(ui, "Âm lượng", &mut vol_pct, 0.0..=200.0, 0, "%") {
                                                clip.volume = vol_pct / 100.0;
                                                changed = true;
                                            }
                                        }
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            if style_toggle_tip(ui, "Lật ngang", clip.flip_h, "Lật gương trái - phải") { clip.flip_h = !clip.flip_h; changed = true; }
                                            if style_toggle_tip(ui, "Lật dọc", clip.flip_v, "Lật ngược trên - dưới") { clip.flip_v = !clip.flip_v; changed = true; }
                                            if style_toggle_tip(ui, "Tua ngược", clip.reverse, "Phát ngược video từ cuối về đầu") { clip.reverse = !clip.reverse; changed = true; }
                                        });
                                        ui.add_space(6.0);
                                        egui::CollapsingHeader::new(RichText::new("Chuyển cảnh & Hòa trộn").size(11.5).color(TEXT_SEC))
                                            .default_open(clip.transition_in != "none" || clip.blend_mode != "normal")
                                            .show(ui, |ui| {
                                                let tr_opts = [
                                                    ("none", "Không"),
                                                    ("fade", "Mờ dần vào"),
                                                    ("flash", "Chớp sáng"),
                                                    ("zoom_in", "Phóng vào"),
                                                    ("zoom_out", "Thu vào"),
                                                    ("slide_left", "Trượt ngang"),
                                                    ("blur_in", "Mờ nét rõ dần"),
                                                ];
                                                let cur_tr_lbl = tr_opts.iter().find(|(id, _)| *id == clip.transition_in).map(|(_, l)| *l).unwrap_or("Không");
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new("Chuyển vào").size(11.0).color(TEXT_SEC));
                                                    egui::ComboBox::from_id_salt("v_tr").selected_text(cur_tr_lbl).show_ui(ui, |ui| {
                                                        for (id, lbl) in tr_opts {
                                                            if ui.selectable_label(clip.transition_in == id, lbl).clicked() { clip.transition_in = id.into(); changed = true; }
                                                        }
                                                    });
                                                });
                                                if clip.transition_in != "none" {
                                                    changed |= pro_slider(ui, "Thời lượng", &mut clip.transition_dur, 0.15..=1.5, 2, "s");
                                                }
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new("Hòa trộn").size(11.0).color(TEXT_SEC));
                                                    egui::ComboBox::from_id_salt("v_blend").selected_text(&clip.blend_mode).show_ui(ui, |ui| {
                                                        for opt in ["normal", "screen", "multiply", "overlay", "addition"] {
                                                            if ui.selectable_label(clip.blend_mode == opt, opt).clicked() { clip.blend_mode = opt.into(); changed = true; }
                                                        }
                                                    });
                                                });
                                            });
                                    } else {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("Bộ lọc màu").size(11.2).color(TEXT_SEC));
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                egui::ComboBox::from_id_salt("v_filter_cb")
                                                    .selected_text(video_filter_label(&clip.filter))
                                                    .width(150.0)
                                                    .show_ui(ui, |ui| {
                                                        for flt in VIDEO_FILTERS {
                                                            if ui.selectable_label(clip.filter == flt.id, flt.name).clicked() {
                                                                clip.filter = flt.id.into();
                                                                changed = true;
                                                            }
                                                        }
                                                    });
                                            });
                                        });
                                        if clip.filter != "none" {
                                            let mut pct = clip.filter_intensity * 100.0;
                                            if pro_slider(ui, "Cường độ lọc", &mut pct, 0.0..=100.0, 0, "%") {
                                                clip.filter_intensity = pct / 100.0;
                                                changed = true;
                                            }
                                        }
                                        hairline_sep(ui);
                                        changed |= pro_slider(ui, "Độ sáng", &mut clip.brightness, -0.6..=0.6, 2, "");
                                        changed |= pro_slider(ui, "Tương phản", &mut clip.contrast, 0.4..=2.0, 2, "");
                                        changed |= pro_slider(ui, "Bão hòa", &mut clip.saturation, 0.0..=2.0, 2, "");
                                        changed |= pro_slider(ui, "Viền tối", &mut clip.vignette, 0.0..=1.2, 2, "");
                                        changed |= pro_slider(ui, "Làm mờ", &mut clip.blur, 0.0..=16.0, 1, "px");
                                        changed |= pro_slider(ui, "Lệch RGB", &mut clip.rgb_glitch, 0.0..=18.0, 0, "px");
                                        ui.add_space(6.0);
                                        if attach_tooltip(ui.small_button("Đặt lại màu sắc"), "Đưa toàn bộ màu, bộ lọc & hiệu ứng về mặc định").clicked() {
                                            clip.filter = "none".into();
                                            clip.filter_intensity = 0.85;
                                            clip.brightness = 0.0;
                                            clip.contrast = 1.0;
                                            clip.saturation = 1.0;
                                            clip.vignette = 0.0;
                                            clip.blur = 0.0;
                                            clip.rgb_glitch = 0.0;
                                            changed = true;
                                        }
                                    }
                                }
                                TrackKind::Audio => {
                                    let Some(clip) = st.project.audio_track.iter_mut().find(|c| c.id == sel.id) else { return; };
                                    changed |= pro_slider(ui, "Âm lượng", &mut clip.volume, 0.0..=2.0, 2, "");
                                    changed |= pro_slider(ui, "Rõ dần", &mut clip.fade_in, 0.0..=5.0, 1, "s");
                                    changed |= pro_slider(ui, "Mờ dần", &mut clip.fade_out, 0.0..=5.0, 1, "s");
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Hiệu ứng").size(11.0).color(TEXT_SEC));
                                        egui::ComboBox::from_id_salt("a_fx").selected_text(&clip.audio_fx).width(156.0).show_ui(ui, |ui| {
                                            for (id, lbl) in [
                                                ("normal", "Mặc định"), ("bass_boost", "Tăng Bass"),
                                                ("slowed_reverb", "Slowed + Reverb"), ("denoise", "Khử ồn giọng"),
                                                ("telephone", "Loa điện thoại"), ("chipmunk", "Giọng cao"),
                                            ] {
                                                if ui.selectable_label(clip.audio_fx == id, lbl).clicked() { clip.audio_fx = id.into(); changed = true; }
                                            }
                                        });
                                    });
                                }
                            }

                            if changed {
                                if let Some(snap) = pre_snap {
                                    st.undo_stack.push_back(snap);
                                    if st.undo_stack.len() > 60 { st.undo_stack.pop_front(); }
                                    st.redo_stack.clear();
                                    self.last_insp_undo_inst = Instant::now();
                                }
                                st.persist();
                            }
                        });
                    });
            });
    }

    // ---------- 4. Floating Filmstrip Timeline Dock ----------
    fn ui_timeline(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("timeline")
            .default_height(242.0)
            .min_height(180.0)
            .max_height(390.0)
            .resizable(true)
            .frame(egui::Frame::none().fill(BG_BED).inner_margin(egui::Margin { left: 6.0, right: 6.0, top: 3.0, bottom: 6.0 }))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .show(ui, |ui| {
                        // Crisp Icon-Only Timeline Toolbar
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if icon_btn(ui, Icon::Split, false, "Tách đoạn (Ctrl+B / S)").clicked() { self.action_split(); }
                            if icon_btn(ui, Icon::Duplicate, false, "Nhân đôi (Ctrl+D)").clicked() { self.action_duplicate(); }
                            if icon_btn(ui, Icon::Freeze, false, "Đóng băng khung hình 2s").clicked() { self.action_freeze(); }
                            if icon_btn(ui, Icon::Trash, false, "Xóa đoạn đang chọn (Delete)").clicked() { self.action_delete(); }
                            ui.add_space(4.0);
                            v_divider(ui);
                            ui.add_space(4.0);
                            if icon_btn(ui, Icon::Diamond, false, "Đặt Keyframe tại đầu phát (K)").clicked() { self.action_add_keyframe(); }
                            if icon_btn(ui, Icon::TextT, false, "Thêm câu văn bản mới").clicked() {
                                let cue = make_simple_cue(self.playhead, 2.0, "Văn bản mới");
                                let cid = cue.id.clone();
                                let mut st = self.store.lock().unwrap();
                                st.snapshot_undo();
                                st.project.lyrics_track.push(cue);
                                st.persist();
                                drop(st);
                                self.select_item(TrackKind::Lyrics, cid);
                            }
                            if icon_btn(ui, Icon::Sparkles, false, "Mở nhanh kho Hiệu ứng chữ Tiếng Anh").clicked() {
                                self.left_tab = LeftTab::Text;
                                self.text_sub_tab = TextSubTab::EnglishFx;
                            }
                            ui.add_space(4.0);
                            v_divider(ui);
                            ui.add_space(4.0);
                            if icon_btn(ui, Icon::Flag, false, "Cắm / Bỏ mốc nhịp Beat tại đầu phát (M)").clicked() {
                                self.action_toggle_beat_marker();
                            }
                            if icon_btn(ui, Icon::BeatAuto, false, "Tự bắt nhịp Beat từ sóng âm nhạc").clicked() {
                                self.action_auto_detect_beats();
                            }

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if attach_tooltip(ui.small_button("+"), "Phóng to dòng thời gian (Ctrl + Cuộn lên)").clicked() {
                                    self.px_per_sec = (self.px_per_sec * 1.2).clamp(28.0, 180.0);
                                }
                                let mut z = self.px_per_sec as f64;
                                if attach_tooltip(slim_track_slider(ui, &mut z, 28.0..=180.0, 88.0), "Thu phóng dòng thời gian (Ctrl + Cuộn chuột)").changed() {
                                    self.px_per_sec = z as f32;
                                }
                                if attach_tooltip(ui.small_button("−"), "Thu nhỏ dòng thời gian (Ctrl + Cuộn xuống)").clicked() {
                                    self.px_per_sec = (self.px_per_sec / 1.2).clamp(28.0, 180.0);
                                }
                                ui.add_space(4.0);
                                v_divider(ui);
                                ui.add_space(4.0);
                                if icon_btn(ui, Icon::Layers, self.multi_layer, "Nhiều tầng (kéo lên/xuống để tạo hàng mới)").clicked() {
                                    self.multi_layer = !self.multi_layer;
                                }
                                if icon_btn(ui, Icon::Snap, self.snap_enabled, "Hít mép giữa các đoạn").clicked() {
                                    self.snap_enabled = !self.snap_enabled;
                                }
                                if icon_btn(ui, Icon::Magnet, self.magnet_push, "Đẩy đoạn kế bên khi kéo qua").clicked() {
                                    self.magnet_push = !self.magnet_push;
                                }
                            });
                        });
                        hairline_sep(ui);

                        let (proj, total_dur) = {
                            let st = self.store.lock().unwrap();
                            (st.project.clone(), st.total_duration())
                        };
                        let px = self.px_per_sec;
                        let rail_w = 58.0_f32;
                        let ruler_h = 20.0_f32;
                        let lane_h = 36.0_f32;
                        let lane_gap = 5.0_f32;

                        let (drag_move_track, drag_move_id, drag_show_ghost) = match &self.drag {
                            Some(DragMode::Move { track, id, start_mouse, orig_layer, .. }) if self.multi_layer => {
                                let ptr_y = ctx
                                    .input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()).map(|p| p.y))
                                    .unwrap_or(start_mouse.y);
                                let cur_layer = match *track {
                                    TrackKind::Lyrics => proj.lyrics_track.iter().find(|c| c.id == *id).map(|c| c.layer).unwrap_or(*orig_layer),
                                    TrackKind::Video => proj.video_track.iter().find(|c| c.id == *id).map(|c| c.layer).unwrap_or(*orig_layer),
                                    TrackKind::Audio => proj.audio_track.iter().find(|c| c.id == *id).map(|c| c.layer).unwrap_or(*orig_layer),
                                };
                                // Only offer a new row below when dragging downward (>10px) or already in that new row
                                let show = (ptr_y - start_mouse.y) > 10.0 || cur_layer > *orig_layer;
                                (Some(*track), Some(id.as_str()), show)
                            }
                            _ => (None, None, false),
                        };

                        // Exclude the currently dragged clip when computing existing layer count so dropping into
                        // the ghost row never triggers an infinite cascade of new rows in subsequent frames.
                        let stable_layers = |trk: TrackKind| -> usize {
                            let ex = if drag_move_track == Some(trk) { drag_move_id } else { None };
                            let max_other = match trk {
                                TrackKind::Lyrics => proj.lyrics_track.iter().filter(|c| Some(c.id.as_str()) != ex).map(|c| c.layer).max().unwrap_or(0),
                                TrackKind::Video => proj.video_track.iter().filter(|c| Some(c.id.as_str()) != ex).map(|c| c.layer).max().unwrap_or(0),
                                TrackKind::Audio => proj.audio_track.iter().filter(|c| Some(c.id.as_str()) != ex).map(|c| c.layer).max().unwrap_or(0),
                            };
                            let drag_orig = match &self.drag {
                                Some(DragMode::Move { track, orig_layer, .. }) if *track == trk => *orig_layer,
                                _ => 0,
                            };
                            max_other.max(drag_orig) + 1
                        };
                        let lyrics_layers = stable_layers(TrackKind::Lyrics);
                        let video_layers = stable_layers(TrackKind::Video);
                        let audio_layers = stable_layers(TrackKind::Audio);

                        // Top-to-bottom ordering (0, 1, 2, ...) so adding a ghost row below never shifts existing rows under the cursor!
                        let mut rows: Vec<(TrackKind, usize, bool)> = Vec::new();
                        for l in 0..lyrics_layers { rows.push((TrackKind::Lyrics, l, false)); }
                        if drag_show_ghost && drag_move_track == Some(TrackKind::Lyrics) {
                            rows.push((TrackKind::Lyrics, lyrics_layers, true));
                        }
                        for l in 0..video_layers { rows.push((TrackKind::Video, l, false)); }
                        if drag_show_ghost && drag_move_track == Some(TrackKind::Video) {
                            rows.push((TrackKind::Video, video_layers, true));
                        }
                        for l in 0..audio_layers { rows.push((TrackKind::Audio, l, false)); }
                        if drag_show_ghost && drag_move_track == Some(TrackKind::Audio) {
                            rows.push((TrackKind::Audio, audio_layers, true));
                        }

                        let timeline_w = ((total_dur as f32 + 4.0) * px).max(ui.available_width() - rail_w - 8.0);
                        let total_h = ruler_h + rows.len() as f32 * (lane_h + lane_gap) + 8.0;

                        egui::ScrollArea::both().show(ui, |ui| {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(rail_w + timeline_w, total_h), Sense::click_and_drag());
                            let painter = ui.painter_at(rect);
                            let track_left = rect.min.x + rail_w;

                            let ruler_rect = Rect::from_min_size(Pos2::new(track_left, rect.min.y), Vec2::new(timeline_w, ruler_h));
                            painter.rect_filled(ruler_rect, Rounding::same(4.0), Color32::from_rgb(13, 13, 17));
                            painter.line_segment([Pos2::new(track_left, ruler_rect.max.y), Pos2::new(rect.max.x, ruler_rect.max.y)], Stroke::new(1.0_f32, BORDER_SUBTLE));

                            let step_sec = if px >= 90.0 { 1 } else if px >= 48.0 { 2 } else { 5 };
                            let max_sec = (total_dur.ceil() as i32) + 4;
                            for s in 0..=max_sec {
                                let x = track_left + s as f32 * px;
                                let major = s % step_sec == 0;
                                let th = if major { 7.0 } else { 3.5 };
                                painter.line_segment([Pos2::new(x, ruler_rect.max.y - th), Pos2::new(x, ruler_rect.max.y)], Stroke::new(1.0_f32, Color32::from_rgb(58, 58, 70)));
                                if major {
                                    let lbl_x = if s == 0 { x + 8.0 } else { x + 4.0 };
                                    painter.text(Pos2::new(lbl_x, ruler_rect.min.y + 2.5), Align2::LEFT_TOP, format!("{:02}:{:02}", s / 60, s % 60), FontId::proportional(9.5), TEXT_MUT);
                                }
                            }

                            let mut lane_rects: Vec<(TrackKind, usize, Rect)> = Vec::new();
                            let mut rail_toggle_hits: Vec<(TrackKind, Rect)> = Vec::new();
                            for (ri, &(trk, layer, is_ghost)) in rows.iter().enumerate() {
                                let y = rect.min.y + ruler_h + 5.0 + ri as f32 * (lane_h + lane_gap);
                                let r_rail = Rect::from_min_size(Pos2::new(rect.min.x, y), Vec2::new(rail_w - 6.0, lane_h));
                                let r_lane = Rect::from_min_size(Pos2::new(track_left, y), Vec2::new(timeline_w, lane_h));
                                lane_rects.push((trk, layer, r_lane));

                                let (prefix, badge_col) = match trk {
                                    TrackKind::Lyrics => ("T", Color32::from_rgb(222, 128, 72)),
                                    TrackKind::Video => ("V", Color32::from_rgb(38, 196, 208)),
                                    TrackKind::Audio => ("A", Color32::from_rgb(92, 156, 244)),
                                };
                                painter.rect_filled(r_rail, Rounding::same(6.0), if is_ghost { ACCENT_DIM } else { Color32::from_rgb(22, 22, 28) });
                                painter.text(Pos2::new(r_rail.min.x + 14.0, r_rail.center().y), Align2::CENTER_CENTER, format!("{}{}", prefix, layer + 1), FontId::proportional(10.5), badge_col);

                                if !is_ghost && layer == 0 {
                                    let icon_r = Rect::from_center_size(Pos2::new(r_rail.max.x - 13.0, r_rail.center().y), Vec2::splat(16.0));
                                    let hover_ir = ctx.input(|i| i.pointer.hover_pos()).map(|p| icon_r.contains(p)).unwrap_or(false);
                                    let (ic, ic_col, ir_tip) = match trk {
                                        TrackKind::Lyrics => if self.hidden_lyrics { (Icon::EyeOff, TEXT_MUT, "Hiện lớp văn bản") } else { (Icon::Eye, TEXT_SEC, "Ẩn lớp văn bản") },
                                        TrackKind::Video => if self.hidden_video { (Icon::EyeOff, TEXT_MUT, "Hiện lớp video") } else { (Icon::Eye, TEXT_SEC, "Ẩn lớp video") },
                                        TrackKind::Audio => if self.muted_audio { (Icon::SoundOff, Color32::from_rgb(232, 95, 95), "Bật lại âm thanh") } else { (Icon::SoundOn, TEXT_SEC, "Tắt tiếng tạm thời") },
                                    };
                                    if hover_ir {
                                        painter.rect_filled(icon_r, Rounding::same(4.0), BG_HOVER);
                                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                        egui::show_tooltip_at_pointer(ctx, ui.layer_id(), ui.id().with(("rail_tip", ri)), |ui| {
                                            paint_tooltip_content(ui, ir_tip);
                                        });
                                    }
                                    draw_icon(&painter, ic, icon_r.center(), 10.5, if hover_ir { Color32::WHITE } else { ic_col });
                                    rail_toggle_hits.push((trk, icon_r));
                                }

                                painter.rect_filled(r_lane, Rounding::same(6.0), if is_ghost { Color32::from_rgba_unmultiplied(0, 212, 218, 22) } else { Color32::from_rgb(13, 13, 17) });
                                if is_ghost {
                                    painter.rect_stroke(r_lane, Rounding::same(6.0), Stroke::new(1.2_f32, ACCENT));
                                    painter.text(
                                        Pos2::new(r_lane.min.x + 12.0, r_lane.center().y),
                                        Align2::LEFT_CENTER,
                                        "+ Thả vào đây để tạo hàng mới",
                                        FontId::proportional(10.5),
                                        ACCENT,
                                    );
                                }
                            }

                            struct HitClip { track: TrackKind, id: String, rect: Rect, kfs: Vec<(usize, Pos2)> }
                            let mut hits: Vec<HitClip> = Vec::new();

                            for &(trk, layer, lrect) in &lane_rects {
                                match trk {
                                    TrackKind::Lyrics => {
                                        for c in proj.lyrics_track.iter().filter(|x| x.layer == layer) {
                                            let cr = Rect::from_min_size(Pos2::new(track_left + c.start as f32 * px, lrect.min.y + 2.0), Vec2::new((c.duration as f32 * px).max(14.0), lane_h - 4.0));
                                            let is_sel = self.selected.as_ref().map(|s| s.id == c.id).unwrap_or(false);
                                            let has_fx = c.tokens.iter().any(|t| t.effect.as_deref().unwrap_or("none") != "none");
                                            let fill_top = if has_fx { Color32::from_rgb(92, 48, 118) } else { Color32::from_rgb(112, 56, 36) };
                                            let fill_bot = if has_fx { Color32::from_rgb(62, 32, 86) } else { Color32::from_rgb(80, 38, 24) };
                                            paint_two_tone_rect(&painter, cr, fill_top, fill_bot, 5.0);
                                            let border_c = if is_sel { Color32::WHITE } else if has_fx { Color32::from_rgb(154, 92, 198) } else { Color32::from_rgb(148, 76, 50) };
                                            painter.rect_stroke(cr, Rounding::same(5.0), Stroke::new(if is_sel { 1.6_f32 } else { 1.0_f32 }, border_c));
                                            if is_sel && cr.width() > 20.0 {
                                                draw_trim_handles(&painter, cr);
                                            }
                                            if cr.width() > 26.0 {
                                                let cp = ui.painter_at(cr.shrink2(Vec2::new(6.0, 2.0)));
                                                cp.text(Pos2::new(cr.min.x + 8.0, cr.center().y), Align2::LEFT_CENTER, &c.label, FontId::proportional(10.8), TEXT_PRI);
                                            }

                                            let mut kfs = Vec::new();
                                            for (ki, kf) in c.keyframes.iter().enumerate() {
                                                let kx = cr.min.x + (clamp_f64(kf.time / c.duration.max(0.01), 0.0, 1.0) as f32) * cr.width();
                                                let kp = Pos2::new(kx, cr.max.y - 5.0);
                                                if is_sel { draw_diamond(&painter, kp, 4.0, ACCENT); }
                                                else { painter.circle_filled(kp, 2.0, Color32::from_rgba_unmultiplied(0, 212, 218, 150)); }
                                                kfs.push((ki, kp));
                                            }
                                            hits.push(HitClip { track: TrackKind::Lyrics, id: c.id.clone(), rect: cr, kfs });
                                        }
                                    }
                                    TrackKind::Video => {
                                        for c in proj.video_track.iter().filter(|x| x.layer == layer) {
                                            let cr = Rect::from_min_size(Pos2::new(track_left + c.start as f32 * px, lrect.min.y + 2.0), Vec2::new((c.duration as f32 * px).max(14.0), lane_h - 4.0));
                                            let is_sel = self.selected.as_ref().map(|s| s.id == c.id).unwrap_or(false);
                                            let fill = if c.freeze { Color32::from_rgb(26, 54, 92) } else { Color32::from_rgb(18, 56, 68) };
                                            painter.rect_filled(cr, Rounding::same(5.0), fill);

                                            // REAL FILMSTRIP THUMBNAIL TILING INSIDE VIDEO CLIPS!
                                            let cp = ui.painter_at(cr.shrink(1.0));
                                            if let Some(tex) = self.thumb_textures.get(&c.media_id) {
                                                let tile_w = (cr.height() * 16.0 / 9.0).max(48.0);
                                                let mut tx = cr.min.x;
                                                while tx < cr.max.x {
                                                    let tr = Rect::from_min_size(Pos2::new(tx, cr.min.y), Vec2::new(tile_w, cr.height()));
                                                    cp.image(tex.id(), tr, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::from_rgba_unmultiplied(255, 255, 255, 145));
                                                    tx += tile_w;
                                                }
                                                // Dark scrim so clip title stays ultra-legible
                                                cp.rect_filled(cr, Rounding::same(4.0), Color32::from_rgba_unmultiplied(8, 14, 18, 115));
                                            }

                                            painter.rect_stroke(cr, Rounding::same(5.0), Stroke::new(if is_sel { 1.6_f32 } else { 1.0_f32 }, if is_sel { Color32::WHITE } else { Color32::from_rgb(38, 118, 136) }));
                                            if is_sel && cr.width() > 20.0 {
                                                draw_trim_handles(&painter, cr);
                                            }
                                            if cr.width() > 28.0 {
                                                cp.text(Pos2::new(cr.min.x + 8.0, cr.center().y), Align2::LEFT_CENTER, &c.label, FontId::proportional(10.8), Color32::WHITE);
                                            }

                                            let mut kfs = Vec::new();
                                            for (ki, kf) in c.keyframes.iter().enumerate() {
                                                let kx = cr.min.x + (clamp_f64(kf.time / c.duration.max(0.01), 0.0, 1.0) as f32) * cr.width();
                                                let kp = Pos2::new(kx, cr.max.y - 5.0);
                                                if is_sel { draw_diamond(&painter, kp, 4.0, ACCENT); }
                                                else { painter.circle_filled(kp, 2.0, Color32::from_rgba_unmultiplied(0, 212, 218, 150)); }
                                                kfs.push((ki, kp));
                                            }
                                            hits.push(HitClip { track: TrackKind::Video, id: c.id.clone(), rect: cr, kfs });
                                        }
                                    }
                                    TrackKind::Audio => {
                                        for c in proj.audio_track.iter().filter(|x| x.layer == layer) {
                                            let cr = Rect::from_min_size(Pos2::new(track_left + c.start as f32 * px, lrect.min.y + 2.0), Vec2::new((c.duration as f32 * px).max(14.0), lane_h - 4.0));
                                            let is_sel = self.selected.as_ref().map(|s| s.id == c.id).unwrap_or(false);
                                            paint_two_tone_rect(&painter, cr, Color32::from_rgb(20, 44, 78), Color32::from_rgb(14, 30, 56), 5.0);
                                            painter.rect_stroke(cr, Rounding::same(5.0), Stroke::new(if is_sel { 1.6_f32 } else { 1.0_f32 }, if is_sel { Color32::WHITE } else { Color32::from_rgb(48, 96, 160) }));

                                            let cp = ui.painter_at(cr.shrink(2.0));
                                            if let Some(peaks) = self.audio.get_peaks(&c.media_id) {
                                                let bars = ((cr.width() / 3.8) as usize).clamp(16, 300);
                                                let bar_w = cr.width() / bars as f32;
                                                for b in 0..bars {
                                                    let pi = ((b * peaks.len()) / bars).min(peaks.len().saturating_sub(1));
                                                    let bh = peaks[pi] * (cr.height() - 8.0);
                                                    let bx = cr.min.x + b as f32 * bar_w;
                                                    let br = Rect::from_min_size(Pos2::new(bx, cr.max.y - 2.0 - bh), Vec2::new((bar_w - 1.1).max(1.4), bh));
                                                    cp.rect_filled(br, 1.5, Color32::from_rgba_unmultiplied(64, 210, 245, 138));
                                                }
                                            }
                                            if is_sel && cr.width() > 20.0 {
                                                draw_trim_handles(&painter, cr);
                                            }
                                            if cr.width() > 36.0 {
                                                cp.text(Pos2::new(cr.min.x + 8.0, cr.min.y + 3.0), Align2::LEFT_TOP, &c.label, FontId::proportional(10.2), TEXT_PRI);
                                            }
                                            hits.push(HitClip { track: TrackKind::Audio, id: c.id.clone(), rect: cr, kfs: vec![] });
                                        }
                                    }
                                }
                            }

                            if let Some(st_t) = self.snap_guide_t {
                                let gx = track_left + st_t as f32 * px;
                                painter.line_segment([Pos2::new(gx, rect.min.y), Pos2::new(gx, rect.max.y)], Stroke::new(1.5_f32, ACCENT));
                            }

                            // Golden Beat Markers on ruler + subtle vertical rhythm guides
                            let beat_col = Color32::from_rgb(255, 198, 48);
                            for &mt in &proj.markers {
                                let mx = track_left + mt as f32 * px;
                                if mx < track_left - 4.0 || mx > rect.max.x + 4.0 { continue; }
                                painter.line_segment(
                                    [Pos2::new(mx, ruler_rect.max.y), Pos2::new(mx, rect.max.y)],
                                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 198, 48, 36)),
                                );
                                draw_diamond(&painter, Pos2::new(mx, ruler_rect.max.y - 4.5), 4.0, beat_col);
                            }

                            // Glowing CapCut Playhead Needle
                            let ph_x = track_left + self.playhead as f32 * px;
                            painter.line_segment([Pos2::new(ph_x, rect.min.y + 9.0), Pos2::new(ph_x, rect.max.y)], Stroke::new(3.0_f32, Color32::from_rgba_unmultiplied(0, 212, 218, 45)));
                            painter.line_segment([Pos2::new(ph_x, rect.min.y + 9.0), Pos2::new(ph_x, rect.max.y)], Stroke::new(1.4_f32, Color32::WHITE));
                            let shield = vec![
                                Pos2::new(ph_x - 5.5, rect.min.y + 1.0),
                                Pos2::new(ph_x + 5.5, rect.min.y + 1.0),
                                Pos2::new(ph_x + 5.5, rect.min.y + 8.0),
                                Pos2::new(ph_x, rect.min.y + 13.0),
                                Pos2::new(ph_x - 5.5, rect.min.y + 8.0),
                            ];
                            painter.add(egui::Shape::convex_polygon(shield, Color32::WHITE, Stroke::NONE));

                            // Ctrl + Mouse Wheel smooth zoom on Timeline
                            if resp.hovered() {
                                let (ctrl, scroll_y) = ctx.input(|i| (i.modifiers.ctrl, i.smooth_scroll_delta.y));
                                if ctrl && scroll_y.abs() > 0.1 {
                                    let factor = if scroll_y > 0.0 { 1.12 } else { 1.0 / 1.12 };
                                    self.px_per_sec = (self.px_per_sec * factor).clamp(28.0, 180.0);
                                }
                            }

                            // Hover cursor affordance on clip edges (trim <->) and clip bodies (grab)
                            if self.drag.is_some() {
                                match &self.drag {
                                    Some(DragMode::TrimLeft { .. } | DragMode::TrimRight { .. }) => ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
                                    Some(DragMode::Scrub) => ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
                                    _ => ctx.set_cursor_icon(egui::CursorIcon::Grabbing),
                                }
                            } else if let Some(hpos) = ctx.input(|i| i.pointer.hover_pos()) {
                                if ruler_rect.contains(hpos) {
                                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                } else if rect.contains(hpos) {
                                    for hc in hits.iter().rev() {
                                        if hc.rect.contains(hpos) {
                                            if (hpos.x - hc.rect.min.x) < 7.0 || (hc.rect.max.x - hpos.x) < 7.0 {
                                                ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                                            } else {
                                                ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                            }
                                            break;
                                        }
                                    }
                                }
                            }

                            // Pointer Interactions
                            let ptr_down = ctx.input(|i| i.pointer.primary_pressed());
                            let ptr_held = ctx.input(|i| i.pointer.primary_down());
                            let ptr_up = ctx.input(|i| i.pointer.primary_released());
                            let ptr_pos = ctx.input(|i| i.pointer.interact_pos());

                            if resp.double_clicked() {
                                if let Some(pos) = ptr_pos {
                                    for hc in hits.iter().rev() {
                                        if hc.rect.contains(pos) && hc.track == TrackKind::Lyrics {
                                            self.select_item(hc.track, hc.id.clone());
                                            self.insp_tab = InspTab::Main;
                                            break;
                                        }
                                    }
                                }
                            }

                            // Right-click Context Menu on any Timeline Clip (CapCut style)
                            if ctx.input(|i| i.pointer.secondary_pressed()) {
                                if let Some(pos) = ptr_pos {
                                    let mut opened = false;
                                    for hc in hits.iter().rev() {
                                        if hc.rect.contains(pos) {
                                            self.select_item(hc.track, hc.id.clone());
                                            self.ctx_menu = Some((hc.track, hc.id.clone(), pos));
                                            opened = true;
                                            break;
                                        }
                                    }
                                    if !opened {
                                        self.ctx_menu = None;
                                    }
                                }
                            }

                            if ptr_down && self.ctx_menu.is_none() {
                                if let Some(pos) = ptr_pos {
                                    let mut handled = false;
                                    for (trk, ir) in &rail_toggle_hits {
                                        if ir.contains(pos) {
                                            match trk {
                                                TrackKind::Lyrics => self.hidden_lyrics = !self.hidden_lyrics,
                                                TrackKind::Video => self.hidden_video = !self.hidden_video,
                                                TrackKind::Audio => {
                                                    self.muted_audio = !self.muted_audio;
                                                    if self.muted_audio { self.audio.stop(); } else { self.sync_audio_playback(); }
                                                }
                                            }
                                            handled = true;
                                            break;
                                        }
                                    }
                                    if !handled && ruler_rect.contains(pos) {
                                        self.seek_to(((pos.x - track_left) / px).max(0.0) as f64);
                                        self.drag = Some(DragMode::Scrub);
                                    } else if !handled && rect.contains(pos) {
                                        let mut matched = false;
                                        'outer: for hc in hits.iter().rev() {
                                            for &(ki, kp) in &hc.kfs {
                                                if kp.distance(pos) <= 7.5 {
                                                    self.select_item(hc.track, hc.id.clone());
                                                    let orig_t = {
                                                        let st = self.store.lock().unwrap();
                                                        match hc.track {
                                                            TrackKind::Lyrics => st.project.lyrics_track.iter().find(|x| x.id == hc.id).and_then(|c| c.keyframes.get(ki)).map(|k| k.time).unwrap_or(0.0),
                                                            TrackKind::Video => st.project.video_track.iter().find(|x| x.id == hc.id).and_then(|c| c.keyframes.get(ki)).map(|k| k.time).unwrap_or(0.0),
                                                            TrackKind::Audio => 0.0,
                                                        }
                                                    };
                                                    self.drag = Some(DragMode::Keyframe { track: hc.track, id: hc.id.clone(), kf_idx: ki, orig_time: orig_t, start_x: pos.x, moved: false });
                                                    matched = true;
                                                    break 'outer;
                                                }
                                            }
                                            if hc.rect.contains(pos) {
                                                self.select_item(hc.track, hc.id.clone());
                                                let edge_l = (pos.x - hc.rect.min.x) < 7.0;
                                                let edge_r = (hc.rect.max.x - pos.x) < 7.0;
                                                let st = self.store.lock().unwrap();
                                                let (orig_start, orig_dur, orig_in, orig_layer, orig_starts) = get_clip_drag_init(&st.project, hc.track, &hc.id);
                                                drop(st);
                                                if edge_l {
                                                    self.drag = Some(DragMode::TrimLeft { track: hc.track, id: hc.id.clone(), orig_start, orig_dur, orig_in, start_x: pos.x, moved: false });
                                                } else if edge_r {
                                                    self.drag = Some(DragMode::TrimRight { track: hc.track, id: hc.id.clone(), orig_dur, orig_layer, orig_starts, start_x: pos.x, moved: false });
                                                } else {
                                                    self.drag = Some(DragMode::Move { track: hc.track, id: hc.id.clone(), orig_start, orig_layer, orig_starts, start_mouse: pos, moved: false });
                                                }
                                                matched = true;
                                                break;
                                            }
                                        }
                                        if !matched && pos.x >= track_left {
                                            self.selected = None;
                                            self.active_word_idx = None;
                                            self.seek_to(((pos.x - track_left) / px).max(0.0) as f64);
                                        }
                                    }
                                }
                            }

                            if ptr_held {
                                if let Some(pos) = ptr_pos {
                                    if matches!(self.drag, Some(DragMode::Scrub)) {
                                        self.seek_to(((pos.x - track_left) / px).max(0.0) as f64);
                                    } else if self.drag.is_none() && (resp.dragged() || ruler_rect.contains(pos)) && pos.x >= track_left && pos.y >= rect.min.y && pos.y <= ruler_rect.max.y + 12.0 {
                                        self.seek_to(((pos.x - track_left) / px).max(0.0) as f64);
                                    } else if let Some(mut dm) = self.drag.take() {
                                        self.process_timeline_drag(&mut dm, pos, px, &lane_rects);
                                        self.drag = Some(dm);
                                    }
                                }
                            }

                            if ptr_up {
                                if let Some(dm) = self.drag.take() {
                                    self.snap_guide_t = None;
                                    let (was_moved, moved_track) = match dm {
                                        DragMode::Move { moved, track, .. } => (moved, Some(track)),
                                        DragMode::TrimLeft { moved, .. }
                                        | DragMode::TrimRight { moved, .. }
                                        | DragMode::Keyframe { moved, .. }
                                        | DragMode::Canvas { moved, .. } => (moved, None),
                                        DragMode::Scrub => (false, None),
                                    };
                                    if was_moved {
                                        let mut st = self.store.lock().unwrap();
                                        if let Some(trk) = moved_track {
                                            compact_track_layers(&mut st.project, trk);
                                        }
                                        st.persist();
                                    }
                                }
                            }
                        });
                    });
            });
    }

    fn process_timeline_drag(&mut self, dm: &mut DragMode, pos: Pos2, px: f32, lane_rects: &[(TrackKind, usize, Rect)]) {
        match dm {
            DragMode::Move { track, id, orig_start, orig_layer, orig_starts, start_mouse, moved } => {
                let dt = ((pos.x - start_mouse.x) / px) as f64;
                let did_move = (pos.x - start_mouse.x).abs() > 2.0 || (pos.y - start_mouse.y).abs() > 6.0;
                if !did_move && !*moved {
                    return;
                }
                let mut st = self.store.lock().unwrap();
                if !*moved {
                    st.snapshot_undo();
                    *moved = true;
                }
                let new_layer = if self.multi_layer {
                    pick_target_layer(*track, pos.y, *orig_layer, lane_rects)
                } else {
                    *orig_layer
                };
                let raw_start = (*orig_start + dt).max(0.0);
                let dur = get_item_duration(&st.project, *track, id);
                let (snapped, guide) = if self.snap_enabled {
                    snap_move(&st.project, self.playhead, raw_start, dur, id, px)
                } else {
                    ((raw_start * 1000.0).round() / 1000.0, None)
                };
                self.snap_guide_t = guide;
                apply_move_and_magnet(&mut st.project, *track, id, snapped, new_layer, orig_starts, self.magnet_push);
            }
            DragMode::TrimLeft { track, id, orig_start, orig_dur, orig_in, start_x, moved } => {
                let dt = ((pos.x - *start_x) / px) as f64;
                if (pos.x - *start_x).abs() <= 2.0 && !*moved { return; }
                let max_s = *orig_start + *orig_dur - 0.1;
                let ns = clamp_f64(*orig_start + dt, 0.0, max_s);
                let delta = ns - *orig_start;
                let mut st = self.store.lock().unwrap();
                if !*moved { st.snapshot_undo(); *moved = true; }
                match *track {
                    TrackKind::Lyrics => if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == *id) { c.start = (ns * 1000.0).round() / 1000.0; c.duration = ((*orig_dur - delta) * 1000.0).round() / 1000.0; }
                    TrackKind::Video => if let Some(c) = st.project.video_track.iter_mut().find(|x| x.id == *id) { c.start = (ns * 1000.0).round() / 1000.0; c.duration = ((*orig_dur - delta) * 1000.0).round() / 1000.0; c.in_point = (*orig_in + delta).max(0.0); }
                    TrackKind::Audio => if let Some(c) = st.project.audio_track.iter_mut().find(|x| x.id == *id) { c.start = (ns * 1000.0).round() / 1000.0; c.duration = ((*orig_dur - delta) * 1000.0).round() / 1000.0; c.in_point = (*orig_in + delta).max(0.0); }
                }
            }
            DragMode::TrimRight { track, id, orig_dur, orig_layer, orig_starts, start_x, moved } => {
                let dt = ((pos.x - *start_x) / px) as f64;
                if (pos.x - *start_x).abs() <= 2.0 && !*moved { return; }
                let nd = (*orig_dur + dt).max(0.1);
                let mut st = self.store.lock().unwrap();
                if !*moved { st.snapshot_undo(); *moved = true; }
                let mut cur_start = 0.0;
                match *track {
                    TrackKind::Lyrics => if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == *id) { c.duration = (nd * 1000.0).round() / 1000.0; cur_start = c.start; }
                    TrackKind::Video => if let Some(c) = st.project.video_track.iter_mut().find(|x| x.id == *id) { c.duration = (nd * 1000.0).round() / 1000.0; cur_start = c.start; }
                    TrackKind::Audio => if let Some(c) = st.project.audio_track.iter_mut().find(|x| x.id == *id) { c.duration = (nd * 1000.0).round() / 1000.0; cur_start = c.start; }
                }
                apply_move_and_magnet(&mut st.project, *track, id, cur_start, *orig_layer, orig_starts, self.magnet_push);
            }
            DragMode::Keyframe { track, id, kf_idx, orig_time, start_x, moved } => {
                let dt = ((pos.x - *start_x) / px) as f64;
                if (pos.x - *start_x).abs() <= 2.0 && !*moved { return; }
                let mut st = self.store.lock().unwrap();
                if !*moved { st.snapshot_undo(); *moved = true; }
                let new_ph = match *track {
                    TrackKind::Lyrics => st.project.lyrics_track.iter_mut().find(|x| x.id == *id).and_then(|c| {
                        let nt = clamp_f64(*orig_time + dt, 0.0, c.duration);
                        if let Some(k) = c.keyframes.get_mut(*kf_idx) { k.time = (nt * 100.0).round() / 100.0; return Some(c.start + k.time); }
                        None
                    }),
                    TrackKind::Video => st.project.video_track.iter_mut().find(|x| x.id == *id).and_then(|c| {
                        let nt = clamp_f64(*orig_time + dt, 0.0, c.duration);
                        if let Some(k) = c.keyframes.get_mut(*kf_idx) { k.time = (nt * 100.0).round() / 100.0; return Some(c.start + k.time); }
                        None
                    }),
                    TrackKind::Audio => None,
                };
                drop(st);
                if let Some(ph) = new_ph { self.playhead = ph; }
            }
            DragMode::Canvas { .. } | DragMode::Scrub => {}
        }
    }

    // ---------- 5. Floating Center GPU Stage + Cinema Fullscreen ----------
    fn ui_center_player(&mut self, ctx: &egui::Context) {
        let is_cinema = self.player_fullscreen;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(if is_cinema { Color32::BLACK } else { BG_BED }).inner_margin(egui::Margin::same(if is_cinema { 0.0 } else { 3.0 })))
            .show(ctx, |ui| {
                let (settings, total_dur) = {
                    let st = self.store.lock().unwrap();
                    (st.project.settings.clone(), st.total_duration())
                };

                if is_cinema {
                    let full_rect = ui.max_rect();
                    let aspect = settings.width as f32 / settings.height.max(1) as f32;
                    let mut disp_w = full_rect.width();
                    let mut disp_h = disp_w / aspect;
                    if disp_h > full_rect.height() {
                        disp_h = full_rect.height();
                        disp_w = disp_h * aspect;
                    }
                    let canvas_rect = Rect::from_center_size(full_rect.center(), Vec2::new(disp_w, disp_h));
                    let p = ui.painter_at(full_rect);
                    p.rect_filled(full_rect, 0.0, Color32::BLACK);
                    if let Some(ref tex) = self.preview_tex {
                        p.image(tex.id(), canvas_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }

                    let bg_resp = ui.interact(full_rect, ui.id().with("cinema_click"), Sense::click());
                    if bg_resp.double_clicked() {
                        self.toggle_player_fullscreen(ctx);
                    } else if bg_resp.clicked() {
                        let ptr_y = ctx.input(|i| i.pointer.interact_pos().map(|pt| pt.y)).unwrap_or(0.0);
                        if ptr_y < full_rect.max.y - 68.0 {
                            self.set_playing(!self.playing);
                        }
                    }

                    let hover_bottom = ctx
                        .input(|i| i.pointer.hover_pos())
                        .map(|pt| pt.y >= full_rect.max.y - 110.0)
                        .unwrap_or(false);
                    if !self.playing || hover_bottom {
                        let hud_w = (full_rect.width() * 0.62).clamp(360.0, 760.0);
                        egui::Area::new(egui::Id::new("cinema_hud"))
                            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -22.0))
                            .show(ctx, |ui| {
                                egui::Frame::none()
                                    .fill(Color32::from_rgba_unmultiplied(16, 16, 21, 226))
                                    .rounding(Rounding::same(12.0))
                                    .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                                    .stroke(Stroke::new(1.0_f32, BORDER))
                                    .show(ui, |ui| {
                                        ui.set_width(hud_w);
                                        ui.horizontal(|ui| {
                                            if icon_btn(ui, if self.playing { Icon::Pause } else { Icon::Play }, false, "Phát / Dừng (Space)").clicked() {
                                                self.set_playing(!self.playing);
                                            }
                                            ui.label(RichText::new(fmt_tc(self.playhead, settings.fps)).color(ACCENT).monospace().size(11.5));

                                            let bar_w = (ui.available_width() - 95.0).max(80.0);
                                            let (bar_r, bar_resp) = ui.allocate_exact_size(Vec2::new(bar_w, 16.0), Sense::click_and_drag());
                                            let track_r = Rect::from_center_size(bar_r.center(), Vec2::new(bar_w, 4.0));
                                            ui.painter().rect_filled(track_r, Rounding::same(2.0), Color32::from_rgb(52, 52, 64));
                                            let frac = (self.playhead / total_dur.max(0.1)).clamp(0.0, 1.0) as f32;
                                            let fill_r = Rect::from_min_size(track_r.min, Vec2::new(bar_w * frac, 4.0));
                                            ui.painter().rect_filled(fill_r, Rounding::same(2.0), ACCENT);
                                            ui.painter().circle_filled(Pos2::new(track_r.min.x + bar_w * frac, track_r.center().y), 5.5, Color32::WHITE);
                                            if (bar_resp.clicked() || bar_resp.dragged()) && bar_w > 1.0 {
                                                if let Some(pt) = bar_resp.interact_pointer_pos() {
                                                    let p_f = ((pt.x - track_r.min.x) / bar_w).clamp(0.0, 1.0) as f64;
                                                    self.seek_to(p_f * total_dur);
                                                }
                                            }

                                            ui.label(RichText::new(fmt_tc(total_dur, settings.fps)).color(TEXT_SEC).monospace().size(11.5));
                                            if icon_btn(ui, Icon::ExitFullscreen, false, "Thoát toàn màn hình (Esc / F)").clicked() {
                                                self.toggle_player_fullscreen(ctx);
                                            }
                                        });
                                    });
                            });
                    }
                    return;
                }

                // Normal Floating Stage Card
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(10.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .show(ui, |ui| {
                        let avail = ui.available_size() - Vec2::new(0.0, 38.0);
                        let aspect = settings.width as f32 / settings.height.max(1) as f32;
                        let mut disp_w = avail.x.max(200.0);
                        let mut disp_h = disp_w / aspect;
                        if disp_h > avail.y.max(150.0) {
                            disp_h = avail.y.max(150.0);
                            disp_w = disp_h * aspect;
                        }

                        let (area_rect, _) = ui.allocate_exact_size(Vec2::new(avail.x.max(200.0), avail.y.max(150.0)), Sense::hover());
                        let canvas_rect = Rect::from_center_size(area_rect.center(), Vec2::new(disp_w, disp_h));
                        let painter = ui.painter_at(area_rect);
                        painter.rect_filled(area_rect, Rounding::same(7.0), Color32::from_rgb(9, 9, 12));
                        painter.rect_filled(canvas_rect, 2.0, Color32::BLACK);

                        if let Some(ref tex) = self.preview_tex {
                            painter.image(tex.id(), canvas_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                        }
                        painter.rect_stroke(canvas_rect, 2.0, Stroke::new(1.0_f32, Color32::from_rgb(30, 30, 38)));

                        let (pw, ph) = self.preview_dims_wh;
                        let sx = disp_w / (pw.max(1) as f32);
                        let sy = disp_h / (ph.max(1) as f32);
                        let sel_lyric_box = match &self.selected {
                            Some(Selection { track: TrackKind::Lyrics, id }) => {
                                self.visible_lyric_boxes.iter().find(|(cid, _)| cid == id).map(|(_, b)| *b)
                            }
                            _ => None,
                        };
                        if let Some((cx, cy, bw, bh)) = sel_lyric_box {
                            let pad_x = 16.0 * sx;
                            let pad_y = 10.0 * sy;
                            let br = Rect::from_center_size(
                                Pos2::new(canvas_rect.min.x + cx * sx, canvas_rect.min.y + cy * sy),
                                Vec2::new(bw * sx + pad_x * 2.0, bh * sy + pad_y * 2.0),
                            );
                            painter.rect_stroke(br, 2.0, Stroke::new(1.3_f32, ACCENT));
                            for corner in [br.left_top(), br.right_top(), br.left_bottom(), br.right_bottom()] {
                                painter.circle_filled(corner, 3.8, Color32::WHITE);
                                painter.circle_stroke(corner, 3.8, Stroke::new(1.2_f32, ACCENT));
                            }
                        }

                        let resp = ui.interact(canvas_rect, ui.id().with("gpu_canvas_drag"), Sense::click_and_drag());
                        // Hit-test visible lyrics on Canvas so clicking directly on text selects it like CapCut!
                        let boxes_snap = self.visible_lyric_boxes.clone();
                        let hit_lyric_at = |pt: Pos2| -> Option<String> {
                            for (cid, (cx, cy, bw, bh)) in boxes_snap.iter().rev() {
                                let br = Rect::from_center_size(
                                    Pos2::new(canvas_rect.min.x + cx * sx, canvas_rect.min.y + cy * sy),
                                    Vec2::new(bw * sx + 32.0 * sx, bh * sy + 20.0 * sy),
                                );
                                if br.contains(pt) {
                                    return Some(cid.clone());
                                }
                            }
                            None
                        };
                        if resp.hovered() {
                            if let Some(hp) = ctx.input(|i| i.pointer.hover_pos()) {
                                if hit_lyric_at(hp).is_some() {
                                    ctx.set_cursor_icon(egui::CursorIcon::Move);
                                }
                            }
                        }
                        if resp.double_clicked() {
                            self.toggle_player_fullscreen(ctx);
                        } else if resp.clicked() {
                            if let Some(pt) = resp.interact_pointer_pos() {
                                if let Some(cid) = hit_lyric_at(pt) {
                                    self.select_item(TrackKind::Lyrics, cid);
                                }
                            }
                        }
                        if resp.drag_started() {
                            if let Some(pos) = resp.interact_pointer_pos() {
                                if let Some(cid) = hit_lyric_at(pos) {
                                    self.select_item(TrackKind::Lyrics, cid);
                                }
                                if let Some(sel) = self.selected.clone() {
                                    if sel.track != TrackKind::Audio {
                                        let st = self.store.lock().unwrap();
                                        let kf = match sel.track {
                                            TrackKind::Lyrics => st.project.lyrics_track.iter().find(|c| c.id == sel.id).map(|c| eval_keyframes(&c.keyframes, clamp_f64(self.playhead - c.start, 0.0, c.duration))),
                                            TrackKind::Video => st.project.video_track.iter().find(|c| c.id == sel.id).map(|c| eval_keyframes(&c.keyframes, clamp_f64(self.playhead - c.start, 0.0, c.duration))),
                                            TrackKind::Audio => None,
                                        }.unwrap_or_default();
                                        drop(st);
                                        self.drag = Some(DragMode::Canvas {
                                            track: sel.track, id: sel.id,
                                            start_x_val: kf.x, start_y_val: kf.y, start_mouse: pos,
                                            guide_x: None, guide_y: None, cur_x: kf.x, cur_y: kf.y, moved: false,
                                        });
                                    }
                                }
                            }
                        }
                        if resp.dragged() {
                            if let (Some(DragMode::Canvas { track, ref id, start_x_val, start_y_val, start_mouse, ref mut guide_x, ref mut guide_y, ref mut cur_x, ref mut cur_y, ref mut moved }), Some(pos)) = (&mut self.drag, resp.interact_pointer_pos()) {
                                let dx = ((pos.x - start_mouse.x) / sx) as f64;
                                let dy = ((pos.y - start_mouse.y) / sy) as f64;
                                if dx.abs() <= 1.0 && dy.abs() <= 1.0 && !*moved {
                                    // Wait for tiny threshold before snapshotting undo
                                } else {
                                    let mut nx = (*start_x_val + dx).round();
                                    let mut ny = (*start_y_val + dy).round();
                                    *guide_x = None;
                                    *guide_y = None;
                                    let third_y = (ph as f64 * 0.24).round();
                                    if nx.abs() <= 12.0 { nx = 0.0; *guide_x = Some(canvas_rect.center().x); }
                                    if ny.abs() <= 12.0 { ny = 0.0; *guide_y = Some(canvas_rect.center().y); }
                                    else if (ny - third_y).abs() <= 10.0 { ny = third_y; *guide_y = Some(canvas_rect.center().y + third_y as f32 * sy); }
                                    else if (ny + third_y).abs() <= 10.0 { ny = -third_y; *guide_y = Some(canvas_rect.center().y - third_y as f32 * sy); }
                                    *cur_x = nx;
                                    *cur_y = ny;

                                    let mut st = self.store.lock().unwrap();
                                    if !*moved {
                                        st.snapshot_undo();
                                        *moved = true;
                                    }
                                    match *track {
                                        TrackKind::Lyrics => if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == *id) {
                                            let rel = clamp_f64(self.playhead - c.start, 0.0, c.duration);
                                            let mut cur = eval_keyframes(&c.keyframes, rel);
                                            cur.x = nx; cur.y = ny;
                                            upsert_kf(&mut c.keyframes, rel, cur, "ease_out");
                                        }
                                        TrackKind::Video => if let Some(c) = st.project.video_track.iter_mut().find(|x| x.id == *id) {
                                            let rel = clamp_f64(self.playhead - c.start, 0.0, c.duration);
                                            let mut cur = eval_keyframes(&c.keyframes, rel);
                                            cur.x = nx; cur.y = ny;
                                            upsert_kf(&mut c.keyframes, rel, cur, "ease_out");
                                        }
                                        TrackKind::Audio => {}
                                    }
                                    st.revision += 1;
                                }
                            }
                        }
                        if resp.drag_stopped() {
                            if let Some(DragMode::Canvas { moved, .. }) = self.drag.take() {
                                if moved { self.store.lock().unwrap().persist(); }
                            }
                        }

                        if let Some(DragMode::Canvas { guide_x, guide_y, cur_x, cur_y, .. }) = &self.drag {
                            painter.line_segment([Pos2::new(canvas_rect.center().x, canvas_rect.min.y), Pos2::new(canvas_rect.center().x, canvas_rect.max.y)], Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 36)));
                            painter.line_segment([Pos2::new(canvas_rect.min.x, canvas_rect.center().y), Pos2::new(canvas_rect.max.x, canvas_rect.center().y)], Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 36)));
                            if let Some(gx) = guide_x { painter.line_segment([Pos2::new(*gx, canvas_rect.min.y), Pos2::new(*gx, canvas_rect.max.y)], Stroke::new(1.6_f32, ACCENT)); }
                            if let Some(gy) = guide_y { painter.line_segment([Pos2::new(canvas_rect.min.x, *gy), Pos2::new(canvas_rect.max.x, *gy)], Stroke::new(1.6_f32, ACCENT)); }
                            let pill = Rect::from_center_size(Pos2::new(canvas_rect.center().x + (*cur_x as f32 * sx), canvas_rect.min.y + 20.0), Vec2::new(106.0, 20.0));
                            painter.rect_filled(pill, Rounding::same(5.0), Color32::from_rgba_unmultiplied(12, 12, 16, 232));
                            painter.rect_stroke(pill, Rounding::same(5.0), Stroke::new(1.0_f32, ACCENT));
                            painter.text(pill.center(), Align2::CENTER_CENTER, format!("X: {}  Y: {}", *cur_x as i32, *cur_y as i32), FontId::proportional(10.5), TEXT_PRI);
                        }

                        // Refined Transport Deck
                        ui.add_space(7.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(fmt_tc(self.playhead, settings.fps)).color(ACCENT).monospace().size(11.5));
                            ui.label(RichText::new(format!("/ {}", fmt_tc(total_dur, settings.fps))).color(TEXT_MUT).monospace().size(11.5));

                            ui.add_space(((ui.available_width() - 252.0) * 0.5).max(8.0));
                            if icon_btn(ui, Icon::JumpStart, false, "Về đầu video (00:00)").clicked() { self.seek_to(0.0); }
                            if icon_btn(ui, Icon::PrevFrame, false, "Lùi 1 khung hình (←)").clicked() { self.seek_to(self.playhead - 1.0 / settings.fps.max(1) as f64); }
                            if play_disc_btn(ui, self.playing).clicked() {
                                self.set_playing(!self.playing);
                            }
                            if icon_btn(ui, Icon::NextFrame, false, "Tiến 1 khung hình (→)").clicked() { self.seek_to(self.playhead + 1.0 / settings.fps.max(1) as f64); }

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if icon_btn(ui, Icon::Fullscreen, false, "Xem toàn màn hình (F / nháy đúp video)").clicked() {
                                    self.toggle_player_fullscreen(ctx);
                                }
                                if icon_btn(
                                    ui,
                                    if self.muted_audio { Icon::SoundOff } else { Icon::SoundOn },
                                    self.muted_audio,
                                    if self.muted_audio { "Bật lại tiếng xem trước" } else { "Tắt tiếng xem trước" },
                                ).clicked() {
                                    self.muted_audio = !self.muted_audio;
                                    if self.muted_audio { self.audio.stop(); } else { self.sync_audio_playback(); }
                                }
                                ui.add_space(2.0);
                                let cur_asp = settings.aspect.clone();
                                let asp_resp = egui::ComboBox::from_id_salt("asp_sel")
                                    .selected_text(&cur_asp)
                                    .width(54.0)
                                    .show_ui(ui, |ui| {
                                        for a in ["4:3", "9:16", "16:9", "1:1"] {
                                            if ui.selectable_label(cur_asp == a, a).clicked() {
                                                let (w, h) = aspect_dims(a);
                                                let mut st = self.store.lock().unwrap();
                                                st.snapshot_undo();
                                                st.project.settings.aspect = a.into();
                                                st.project.settings.width = w;
                                                st.project.settings.height = h;
                                                st.persist();
                                            }
                                        }
                                    });
                                attach_tooltip(asp_resp.response, "Tỷ lệ khung hình video");
                            });
                        });
                    });
            });
    }

    fn ui_modals(&mut self, ctx: &egui::Context) {
        if self.show_export_modal {
            let (proj_w, proj_h, total_dur) = {
                let st = self.store.lock().unwrap();
                (st.project.settings.width, st.project.settings.height, st.total_duration())
            };
            let aspect = proj_w as f64 / (proj_h.max(1) as f64);
            let q = (self.exp_res.clamp(480, 2160) / 2) * 2;
            let (out_w, out_h) = if aspect >= 1.0 {
                ((((q as f64 * aspect) / 2.0).round() as u32) * 2, q)
            } else {
                (q, (((q as f64 / aspect) / 2.0).round() as u32) * 2)
            };
            let vbr_factor = if self.exp_smart_vbr { 0.48 } else { 1.0 };
            let codec_factor = if self.exp_codec == "hevc" { 0.72 } else { 1.0 };
            let est_mb = (total_dur * (self.exp_bitrate as f64 * vbr_factor * codec_factor + 0.192) / 8.0).max(0.1);

            egui::Window::new("Xuất Video")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(400.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Tên file").size(11.5).color(TEXT_SEC));
                        ui.add(egui::TextEdit::singleline(&mut self.exp_name).desired_width(f32::INFINITY));
                    });
                    ui.add_space(6.0);

                    // Drive & Export Folder Picker
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Lưu vào").size(11.5).color(TEXT_SEC));
                        let cur_dir_str = self.exp_dir.to_string_lossy().to_uppercase();
                        for drv in self.available_drives.clone() {
                            let active = cur_dir_str.starts_with(&drv.to_uppercase());
                            let lbl = drv.trim_end_matches('\\');
                            if style_toggle(ui, lbl, active) {
                                self.exp_dir = PathBuf::from(&drv).join("VibeCut_Exports");
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if attach_tooltip(ui.small_button("Chọn thư mục..."), "Chọn thư mục bất kỳ trên ổ đĩa").clicked() {
                                let mut dlg = rfd::FileDialog::new();
                                if self.exp_dir.exists() {
                                    dlg = dlg.set_directory(&self.exp_dir);
                                }
                                if let Some(picked) = dlg.pick_folder() {
                                    self.exp_dir = picked;
                                }
                            }
                        });
                    });
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(self.exp_dir.to_string_lossy().as_ref())
                                .size(10.0)
                                .color(TEXT_MUT)
                                .monospace(),
                        )
                        .truncate(),
                    );
                    hairline_sep(ui);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Độ phân giải").size(11.5).color(TEXT_SEC));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} × {} ({}p)", out_w, out_h, q)).size(11.5).color(ACCENT));
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for (val, lbl) in [(720, "720p"), (1080, "1080p"), (1440, "2K"), (2160, "4K")] {
                            if style_toggle(ui, lbl, self.exp_res == val) { self.exp_res = val; }
                        }
                    });
                    ui.add_space(4.0);
                    let mut res_f = self.exp_res as f64;
                    if slim_track_slider(ui, &mut res_f, 480.0..=2160.0, 380.0).changed() {
                        self.exp_res = (((res_f.round() as u32) / 2) * 2).clamp(480, 2160);
                    }

                    hairline_sep(ui);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Tốc độ khung hình").size(11.5).color(TEXT_SEC));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} fps", self.exp_fps)).size(11.5).color(ACCENT));
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for (val, lbl) in [(24, "24 fps"), (30, "30 fps"), (60, "60 fps")] {
                            if style_toggle(ui, lbl, self.exp_fps == val) { self.exp_fps = val; }
                        }
                    });
                    ui.add_space(4.0);
                    let mut fps_f = self.exp_fps as f64;
                    if slim_track_slider(ui, &mut fps_f, 15.0..=120.0, 380.0).changed() {
                        self.exp_fps = (fps_f.round() as u32).clamp(15, 120);
                    }

                    hairline_sep(ui);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if self.exp_smart_vbr { "Trần Bitrate (VBR)" } else { "Bitrate cố định" }).size(11.5).color(TEXT_SEC));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{:.0} Mbps", self.exp_bitrate)).size(11.5).color(ACCENT));
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for (val, lbl) in [(8.0_f32, "8 Mbps"), (12.0, "12 Mbps"), (20.0, "20 Mbps"), (50.0, "50 Mbps")] {
                            if style_toggle(ui, lbl, (self.exp_bitrate - val).abs() < 0.5) { self.exp_bitrate = val; }
                        }
                    });
                    ui.add_space(4.0);
                    let mut br_f = self.exp_bitrate as f64;
                    if slim_track_slider(ui, &mut br_f, 2.0..=150.0, 380.0).changed() {
                        self.exp_bitrate = br_f.round().clamp(2.0, 150.0) as f32;
                    }

                    hairline_sep(ui);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Codec").size(11.5).color(TEXT_SEC));
                        if style_toggle(ui, "H.264", self.exp_codec == "h264") { self.exp_codec = "h264".into(); }
                        if style_toggle(ui, "HEVC (Nhẹ hơn)", self.exp_codec == "hevc") { self.exp_codec = "hevc".into(); }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("~{:.1} MB", est_mb)).size(11.0).color(ACCENT));
                        });
                    });
                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        if style_toggle(ui, "Nhẹ & Nét (VBR thông minh)", self.exp_smart_vbr) {
                            self.exp_smart_vbr = true;
                        }
                        if style_toggle(ui, "Bitrate cố định (CBR)", !self.exp_smart_vbr) {
                            self.exp_smart_vbr = false;
                        }
                    });

                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_cta_btn(ui, "Xuất MP4", 96.0, 28.0).clicked() {
                            let res = spawn_export_job(
                                Arc::clone(&self.store), self.builtin_fonts_dir.clone(), self.svn_fonts_dir.clone(),
                                self.exp_name.clone(), Some(self.exp_dir.clone()),
                                self.exp_res, self.exp_fps, self.exp_bitrate, self.exp_codec.clone(),
                                self.exp_smart_vbr, Arc::clone(&self.repaint_ctx),
                            );
                            if let Err(e) = res { self.store.lock().unwrap().set_toast(e, false); }
                            self.show_export_modal = false;
                        }
                        if ui.add(egui::Button::new("Hủy").min_size(Vec2::new(60.0, 28.0))).clicked() {
                            self.show_export_modal = false;
                        }
                    });
                });
        }

        if self.show_phone_modal {
            egui::Window::new("Lấy video từ Điện thoại (ADB)")
                .collapsible(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(320.0);
                    ui.horizontal(|ui| {
                        if primary_cta_btn(ui, "Quét Album", 92.0, 26.0).clicked() {
                            match adb_list_phone_videos(15) {
                                Ok(v) => { self.phone_videos = v; }
                                Err(e) => self.store.lock().unwrap().set_toast(e, false),
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Đóng").clicked() { self.show_phone_modal = false; }
                        });
                    });
                    hairline_sep(ui);
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        for pv in self.phone_videos.clone() {
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(RichText::new(&pv.name).size(11.5)).truncate());
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Tải").clicked() {
                                        match adb_pull_phone_video(&pv.remote_path, &self.uploads_dir) {
                                            Ok(item) => {
                                                let mut st = self.store.lock().unwrap();
                                                st.snapshot_undo();
                                                st.project.media.push(item.clone());
                                                st.persist();
                                                st.set_toast(format!("Đã tải {}", item.name), false);
                                            }
                                            Err(e) => self.store.lock().unwrap().set_toast(e, false),
                                        }
                                    }
                                    ui.label(RichText::new(format!("{:.1}s", pv.duration_sec)).size(10.5).color(TEXT_MUT));
                                });
                            });
                            ui.add_space(3.0);
                        }
                    });
                });
        }

        if self.show_open_modal {
            egui::Window::new("Mở dự án")
                .collapsible(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    let list = self.store.lock().unwrap().list_projects();
                    for id in list {
                        if ui.button(&id).clicked() {
                            let _ = self.store.lock().unwrap().load_project(&id);
                            self.selected = None;
                            self.active_word_idx = None;
                            self.playhead = 0.0;
                            self.show_open_modal = false;
                        }
                    }
                    hairline_sep(ui);
                    if ui.button("Đóng").clicked() { self.show_open_modal = false; }
                });
        }

        if self.show_new_modal {
            egui::Window::new("Dự án mới")
                .collapsible(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| { ui.label(RichText::new("Tên").color(TEXT_SEC)); ui.text_edit_singleline(&mut self.new_proj_name); });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Tỷ lệ").color(TEXT_SEC));
                        for a in ["4:3", "9:16", "16:9", "1:1"] { ui.selectable_value(&mut self.new_proj_aspect, a.into(), a); }
                    });
                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_cta_btn(ui, "Tạo", 66.0, 26.0).clicked() {
                            let (w, h) = aspect_dims(&self.new_proj_aspect);
                            let mut st = self.store.lock().unwrap();
                            st.snapshot_undo();
                            st.project = Project {
                                id: uid("proj"), name: self.new_proj_name.clone(),
                                settings: ProjectSettings { width: w, height: h, fps: 30, aspect: self.new_proj_aspect.clone(), codec: None },
                                media: vec![], video_track: vec![], audio_track: vec![], lyrics_track: vec![], markers: vec![],
                            };
                            st.persist();
                            self.selected = None;
                            self.active_word_idx = None;
                            self.playhead = 0.0;
                            self.show_new_modal = false;
                        }
                        if ui.button("Hủy").clicked() { self.show_new_modal = false; }
                    });
                });
        }

        // Floating CapCut-style Right-Click Context Menu for Timeline clips
        if let Some((trk, cid, pos)) = self.ctx_menu.clone() {
            let mut close = false;
            let area_resp = egui::Area::new(egui::Id::new("clip_ctx_menu"))
                .fixed_pos(pos + Vec2::new(4.0, 4.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(Color32::from_rgb(24, 24, 32))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(6.0))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(66, 68, 86)))
                        .shadow(egui::epaint::Shadow {
                            offset: Vec2::new(0.0, 6.0),
                            blur: 14.0,
                            spread: 0.0,
                            color: Color32::from_rgba_unmultiplied(0, 0, 0, 175),
                        })
                        .show(ui, |ui| {
                            ui.set_min_width(185.0);
                            if ui.button("Tách đoạn tại đầu phát (S)").clicked() { self.action_split(); close = true; }
                            if ui.button("Nhân đôi đoạn (Ctrl+D)").clicked() { self.action_duplicate(); close = true; }
                            if trk == TrackKind::Lyrics {
                                ui.separator();
                                if ui.button("Sao chép kiểu chữ").clicked() { self.action_copy_lyric_style(&cid); close = true; }
                                if self.copied_lyric_style.is_some() && ui.button("Dán kiểu chữ").clicked() {
                                    self.action_paste_lyric_style(&cid);
                                    close = true;
                                }
                                if ui.button("Áp kiểu này cho tất cả câu").clicked() {
                                    self.action_apply_lyric_style_to_all(&cid);
                                    close = true;
                                }
                            } else if trk == TrackKind::Video {
                                ui.separator();
                                if ui.button("Tách âm thanh xuống A1").clicked() { self.action_extract_audio(&cid); close = true; }
                                if ui.button("Đóng băng khung hình 2s").clicked() { self.action_freeze(); close = true; }
                            }
                            if !self.store.lock().unwrap().project.markers.is_empty() {
                                ui.separator();
                                if ui.button("Xóa tất cả mốc Beat").clicked() {
                                    let mut st = self.store.lock().unwrap();
                                    st.snapshot_undo();
                                    st.project.markers.clear();
                                    st.persist();
                                    st.set_toast("Đã xóa toàn bộ mốc Beat", false);
                                    close = true;
                                }
                            }
                            ui.separator();
                            if ui.button(RichText::new("Xóa đoạn (Delete)").color(Color32::from_rgb(245, 110, 110))).clicked() {
                                self.action_delete();
                                close = true;
                            }
                        });
                });
            if close || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                || (ctx.input(|i| i.pointer.primary_pressed()) && !area_resp.response.rect.contains(ctx.input(|i| i.pointer.interact_pos()).unwrap_or(Pos2::ZERO)))
            {
                self.ctx_menu = None;
            }
        }

        let toast = self.store.lock().unwrap().toast.clone();
        if let Some((txt, is_mcp, ts)) = toast {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
            if now - ts < 3.0 {
                egui::Area::new(egui::Id::new("toast_overlay"))
                    .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 50.0))
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgb(24, 24, 31))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 7.0))
                            .stroke(Stroke::new(1.0_f32, if is_mcp { ACCENT } else { BORDER }))
                            .show(ui, |ui| { ui.label(RichText::new(txt).color(TEXT_PRI).size(11.5)); });
                    });
            }
        }
    }

    fn import_media_dialog(&mut self) {
        if let Some(files) = rfd::FileDialog::new()
            .add_filter("Video / Audio", &["mp4", "mov", "mkv", "webm", "mp3", "wav", "m4a"])
            .pick_files()
        {
            let mut st = self.store.lock().unwrap();
            st.snapshot_undo();
            for f in files { st.project.media.push(probe_media(f.to_string_lossy().as_ref())); }
            st.persist();
            st.set_toast("Đã nhập tệp phương tiện", false);
        }
    }

    fn export_srt_dialog(&mut self) {
        let (default_name, srt) = {
            let st = self.store.lock().unwrap();
            (format!("{}.srt", st.project.name), export_srt(&st.project.lyrics_track))
        };
        if srt.is_empty() {
            self.store.lock().unwrap().set_toast("Chưa có câu chữ nào để xuất SRT", false);
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("Phụ đề SubRip (.srt)", &["srt"])
            .save_file()
        {
            match fs::write(&path, srt) {
                Ok(()) => self.store.lock().unwrap().set_toast(format!("Đã xuất phụ đề {}", path.file_name().and_then(|s| s.to_str()).unwrap_or("subtitles.srt")), false),
                Err(e) => self.store.lock().unwrap().set_toast(format!("Lỗi lưu SRT: {}", e), false),
            }
        }
    }

    fn import_subtitles_dialog(&mut self) {
        if let Some(file) = rfd::FileDialog::new()
            .add_filter("Phụ đề SRT / LRC", &["srt", "lrc", "txt"])
            .pick_file()
        {
            if let Ok(content) = fs::read_to_string(&file) {
                let cues = parse_srt_or_lrc(&content);
                if !cues.is_empty() {
                    let cnt = cues.len();
                    let mut st = self.store.lock().unwrap();
                    st.snapshot_undo();
                    st.project.lyrics_track.extend(cues);
                    st.persist();
                    st.set_toast(format!("Đã nhập {} câu phụ đề", cnt), false);
                }
            }
        }
    }
}

impl eframe::App for VibeCutApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.playing {
            let now = Instant::now();
            let dt = now.duration_since(self.last_frame_inst).as_secs_f64().min(0.1);
            self.last_frame_inst = now;
            self.playhead += dt;
            let total = self.store.lock().unwrap().total_duration();
            if self.playhead >= total {
                self.playhead = 0.0;
                self.set_playing(false);
            } else {
                self.sync_audio_playback();
            }
            ctx.request_repaint();
        }

        self.validate_selection();
        self.handle_dropped_files(ctx);
        self.handle_shortcuts(ctx);
        self.update_preview_and_thumbs(ctx);

        if !self.player_fullscreen {
            self.ui_top_bar(ctx);
            self.ui_timeline(ctx);
            self.ui_left_browser(ctx);
            self.ui_right_inspector(ctx);
        }
        self.ui_center_player(ctx);
        if !self.player_fullscreen {
            self.ui_modals(ctx);
        }

        // Clean drag-and-drop file import overlay
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            let sr = ctx.screen_rect();
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop_overlay")));
            p.rect_filled(sr, 0.0, Color32::from_rgba_unmultiplied(6, 10, 14, 175));
            let box_r = Rect::from_center_size(sr.center(), Vec2::new(360.0, 92.0));
            p.rect_filled(box_r, Rounding::same(12.0), BG_PANEL);
            p.rect_stroke(box_r, Rounding::same(12.0), Stroke::new(2.0_f32, ACCENT));
            p.text(Pos2::new(box_r.center().x, box_r.center().y - 10.0), Align2::CENTER_CENTER, "Thả tệp để nhập vào VibeCut", FontId::proportional(15.0), TEXT_PRI);
            p.text(Pos2::new(box_r.center().x, box_r.center().y + 14.0), Align2::CENTER_CENTER, "Hỗ trợ Video (MP4/MOV), Nhạc (MP3/WAV) & Phụ đề (SRT/LRC)", FontId::proportional(11.0), ACCENT);
        }
    }
}

// ---------- Pro Studio Widgets & Custom Painters ----------

/// Custom CapCut Pro Slim Slider (replaces chunky default egui sliders!)
fn pro_slider(ui: &mut Ui, label: &str, val: &mut f64, range: std::ops::RangeInclusive<f64>, decimals: usize, suffix: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_sized([74.0, 20.0], egui::Label::new(RichText::new(label).size(11.0).color(TEXT_SEC)).truncate());
        let slider_w = (ui.available_width() - 48.0).max(60.0);
        if slim_track_slider(ui, val, range, slider_w).changed() {
            changed = true;
        }
        let txt = format!("{:.*}", decimals, *val) + suffix;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(txt).size(10.5).color(TEXT_PRI).monospace());
        });
    });
    ui.add_space(2.0);
    changed
}

fn slim_track_slider(ui: &mut Ui, val: &mut f64, range: std::ops::RangeInclusive<f64>, width: f32) -> Response {
    let (r, mut resp) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::click_and_drag());
    let lo = *range.start();
    let hi = *range.end();
    let span = (hi - lo).max(1e-6);

    if resp.clicked() || resp.dragged() {
        if let Some(pt) = resp.interact_pointer_pos() {
            let f = ((pt.x - (r.min.x + 6.0)) / (width - 12.0).max(1.0)).clamp(0.0, 1.0) as f64;
            let nv = lo + f * span;
            if (nv - *val).abs() > 1e-6 {
                *val = nv;
                resp.mark_changed();
            }
        }
    }

    let frac = ((*val - lo) / span).clamp(0.0, 1.0) as f32;
    let x0 = r.min.x + 6.0;
    let x1 = r.max.x - 6.0;
    let cy = r.center().y;
    let kx = x0 + frac * (x1 - x0);
    let p = ui.painter();

    p.rect_filled(Rect::from_min_max(Pos2::new(x0, cy - 1.5), Pos2::new(x1, cy + 1.5)), 2.0, Color32::from_rgb(44, 44, 56));
    p.rect_filled(Rect::from_min_max(Pos2::new(x0, cy - 1.5), Pos2::new(kx, cy + 1.5)), 2.0, ACCENT);

    let active = resp.hovered() || resp.dragged();
    if active {
        p.circle_filled(Pos2::new(kx, cy), 8.5, Color32::from_rgba_unmultiplied(0, 212, 218, 42));
    }
    p.circle_filled(Pos2::new(kx, cy), if active { 5.5 } else { 4.8 }, Color32::WHITE);
    p.circle_stroke(Pos2::new(kx, cy), if active { 5.5 } else { 4.8 }, Stroke::new(1.0_f32, Color32::from_rgb(20, 26, 30)));
    resp
}

fn primary_cta_btn(ui: &mut Ui, label: &str, w: f32, h: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let p = ui.painter();
    let top_c = if resp.hovered() { ACCENT_BRIGHT } else { ACCENT };
    let bot_c = if resp.hovered() { Color32::from_rgb(0, 188, 198) } else { Color32::from_rgb(0, 168, 178) };
    paint_two_tone_rect(p, r, top_c, bot_c, 6.0);
    p.line_segment([Pos2::new(r.min.x + 5.0, r.min.y + 1.0), Pos2::new(r.max.x - 5.0, r.min.y + 1.0)], Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 90)));
    p.text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), Color32::from_rgb(8, 14, 16));
    resp
}

fn play_disc_btn(ui: &mut Ui, playing: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), Sense::click());
    let p = ui.painter();
    let bg = if playing { ACCENT } else if resp.hovered() { Color32::from_rgb(56, 56, 70) } else { BG_CTRL };
    p.circle_filled(r.center(), 12.5, bg);
    let fg = if playing { Color32::from_rgb(8, 14, 16) } else { Color32::WHITE };
    draw_icon(p, if playing { Icon::Pause } else { Icon::Play }, r.center(), 10.5, fg);
    attach_tooltip(resp.on_hover_cursor(egui::CursorIcon::PointingHand), "Phát / Tạm dừng (Space)")
}

fn paint_two_tone_rect(p: &egui::Painter, r: Rect, top: Color32, bot: Color32, radius: f32) {
    p.rect_filled(r, Rounding::same(radius), bot);
    let top_r = Rect::from_min_max(r.min, Pos2::new(r.max.x, r.center().y + 1.0));
    p.rect_filled(
        top_r,
        Rounding { nw: radius, ne: radius, sw: 0.0, se: 0.0 },
        top,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_effect_preview_card(
    p: egui::Painter,
    r: Rect,
    sample: &str,
    title: &str,
    fx_id: &str,
    top_col: [u8; 3],
    bot_col: [u8; 3],
    accent_col: [u8; 3],
    active: bool,
    hovered: bool,
) {
    let bg = if active { Color32::from_rgb(16, 36, 42) } else if hovered { Color32::from_rgb(31, 31, 40) } else { Color32::from_rgb(20, 20, 27) };
    p.rect_filled(r, Rounding::same(8.0), bg);

    // Subtle colored ambient aura behind sample typography
    let ac = Color32::from_rgb(accent_col[0], accent_col[1], accent_col[2]);
    let tc = Color32::from_rgb(top_col[0], top_col[1], top_col[2]);
    let bc = Color32::from_rgb(bot_col[0], bot_col[1], bot_col[2]);
    let text_c = Pos2::new(r.center().x, r.min.y + r.height() * 0.40);

    if fx_id != "none" {
        p.circle_filled(text_c, r.height() * 0.34, Color32::from_rgba_unmultiplied(accent_col[0], accent_col[1], accent_col[2], 32));
    }

    let font = FontId::proportional(14.5);
    match fx_id {
        "glitch_rgb" => {
            p.text(Pos2::new(text_c.x - 2.0, text_c.y), Align2::CENTER_CENTER, sample, font.clone(), Color32::from_rgb(0, 240, 255));
            p.text(Pos2::new(text_c.x + 2.0, text_c.y), Align2::CENTER_CENTER, sample, font.clone(), Color32::from_rgb(255, 38, 92));
            p.text(text_c, Align2::CENTER_CENTER, sample, font, Color32::WHITE);
        }
        "extrude_3d" => {
            p.text(Pos2::new(text_c.x + 2.5, text_c.y + 2.5), Align2::CENTER_CENTER, sample, font.clone(), ac);
            p.text(Pos2::new(text_c.x + 1.2, text_c.y + 1.2), Align2::CENTER_CENTER, sample, font.clone(), bc);
            p.text(text_c, Align2::CENTER_CENTER, sample, font, tc);
        }
        "retro_poster" => {
            p.text(Pos2::new(text_c.x + 2.2, text_c.y + 2.2), Align2::CENTER_CENTER, sample, font.clone(), ac);
            p.text(text_c, Align2::CENTER_CENTER, sample, font, tc);
        }
        "hollow" => {
            for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                p.text(Pos2::new(text_c.x + dx, text_c.y + dy), Align2::CENTER_CENTER, sample, font.clone(), ac);
            }
            p.text(text_c, Align2::CENTER_CENTER, sample, font, bg);
        }
        _ => {
            p.text(Pos2::new(text_c.x, text_c.y + 1.2), Align2::CENTER_CENTER, sample, font.clone(), Color32::from_rgba_unmultiplied(accent_col[0], accent_col[1], accent_col[2], 145));
            p.text(text_c, Align2::CENTER_CENTER, sample, font, tc);
        }
    }

    // Bottom miniature color bar + clean label
    let strip = Rect::from_min_size(Pos2::new(r.min.x + 10.0, r.max.y - 20.0), Vec2::new(r.width() - 20.0, 2.0));
    p.rect_filled(strip, 1.0, Color32::from_rgba_unmultiplied(bot_col[0], bot_col[1], bot_col[2], 130));
    p.text(Pos2::new(r.center().x, r.max.y - 9.0), Align2::CENTER_CENTER, title, FontId::proportional(9.8), if active { ACCENT } else { TEXT_SEC });

    let border_c = if active { ACCENT } else if hovered { Color32::from_rgb(76, 76, 94) } else { BORDER_SUBTLE };
    p.rect_stroke(r, Rounding::same(8.0), Stroke::new(if active { 1.5_f32 } else { 1.0_f32 }, border_c));
}

fn draw_trim_handles(p: &egui::Painter, cr: Rect) {
    let lh = Rect::from_center_size(Pos2::new(cr.min.x + 3.0, cr.center().y), Vec2::new(3.0, cr.height() * 0.45));
    let rh = Rect::from_center_size(Pos2::new(cr.max.x - 3.0, cr.center().y), Vec2::new(3.0, cr.height() * 0.45));
    p.rect_filled(lh, 1.5, Color32::WHITE);
    p.rect_filled(rh, 1.5, Color32::WHITE);
}

fn font_picker_combo(ui: &mut Ui, id_salt: &str, current_id: &str, filter: &mut String, fonts: &FontEngine) -> Option<String> {
    let mut picked = None;
    let cur_lbl = fonts.font_label(current_id);

    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(cur_lbl)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            ui.set_min_width(235.0);
            ui.add(egui::TextEdit::singleline(filter).hint_text("Tìm nhanh font (EN / VN / SVN)...").desired_width(f32::INFINITY));
            ui.add_space(4.0);
            let kw = filter.trim().to_lowercase();
            egui::ScrollArea::vertical().max_height(250.0).show(ui, |ui| {
                if !fonts.vietnamese.is_empty() {
                    ui.label(RichText::new("VIỆT ĐẸP & CAPCUT").size(9.5).color(ACCENT));
                    for f in &fonts.vietnamese {
                        if !kw.is_empty() && !f.label.to_lowercase().contains(&kw) { continue; }
                        if ui.selectable_label(current_id == f.id, &f.label).clicked() { picked = Some(f.id.clone()); }
                    }
                    ui.separator();
                }
                if !fonts.english.is_empty() {
                    ui.label(RichText::new("ENGLISH DISPLAY").size(9.5).color(ACCENT));
                    for f in &fonts.english {
                        if !kw.is_empty() && !f.label.to_lowercase().contains(&kw) { continue; }
                        if ui.selectable_label(current_id == f.id, &f.label).clicked() { picked = Some(f.id.clone()); }
                    }
                    ui.separator();
                }
                ui.label(RichText::new("VIỆT / NHẬT").size(9.5).color(TEXT_MUT));
                for f in &fonts.builtin {
                    if !kw.is_empty() && !f.label.to_lowercase().contains(&kw) { continue; }
                    if ui.selectable_label(current_id == f.id, &f.label).clicked() { picked = Some(f.id.clone()); }
                }
                if !fonts.svn.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(format!("FONT SVN ({})", fonts.svn.len())).size(9.5).color(TEXT_MUT));
                    for f in fonts.svn.iter().filter(|f| kw.is_empty() || f.label.to_lowercase().contains(&kw)).take(120) {
                        if ui.selectable_label(current_id == f.id, &f.label).clicked() { picked = Some(f.id.clone()); }
                    }
                }
            });
        });
    picked
}

fn apply_studio_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(6.0, 5.0);
    style.spacing.button_padding = Vec2::new(9.0, 4.5);
    style.spacing.slider_width = 124.0;
    // Show tool names immediately on the first hover frame (0.0s delay prevents missed tooltips when idle)
    style.interaction.tooltip_delay = 0.0;
    style.interaction.show_tooltips_only_when_still = false;

    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT_PRI);
    v.panel_fill = BG_BED;
    v.window_fill = Color32::from_rgb(24, 24, 32);
    v.window_rounding = Rounding::same(8.0);
    v.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(62, 64, 80));
    v.extreme_bg_color = Color32::from_rgb(13, 13, 17);
    v.faint_bg_color = BG_CARD;
    v.popup_shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 4.0),
        blur: 10.0,
        spread: 0.0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 150),
    };
    v.window_shadow = egui::epaint::Shadow::NONE;

    v.widgets.noninteractive.bg_fill = BG_PANEL;
    v.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRI);
    v.widgets.noninteractive.rounding = Rounding::same(5.0);

    v.widgets.inactive.bg_fill = BG_CTRL;
    v.widgets.inactive.weak_bg_fill = BG_CTRL;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRI);
    v.widgets.inactive.rounding = Rounding::same(6.0);

    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(72, 72, 88));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.rounding = Rounding::same(6.0);

    v.widgets.active.bg_fill = ACCENT_DIM;
    v.widgets.active.weak_bg_fill = ACCENT_DIM;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.rounding = Rounding::same(6.0);

    v.widgets.open.bg_fill = BG_HOVER;
    v.widgets.open.weak_bg_fill = BG_HOVER;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 212, 218, 55);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    style.visuals = v;
    ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Dark);
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

fn underline_tab(ui: &mut Ui, label: &str, active: bool) -> bool {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(12.0), if active { TEXT_PRI } else { TEXT_SEC });
    let w = galley.size().x + 4.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    let col = if active || resp.hovered() { TEXT_PRI } else { TEXT_SEC };
    ui.painter().text(Pos2::new(r.center().x, r.min.y + 10.0), Align2::CENTER_CENTER, label, FontId::proportional(12.0), col);
    if active {
        ui.painter().rect_filled(Rect::from_min_max(Pos2::new(r.min.x, r.max.y - 2.2), Pos2::new(r.max.x, r.max.y)), 1.0, ACCENT);
    }
    resp.clicked()
}

fn hairline_sep(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 10.0), Sense::hover());
    ui.painter().line_segment([Pos2::new(r.min.x, r.center().y), Pos2::new(r.max.x, r.center().y)], Stroke::new(1.0_f32, BORDER_SUBTLE));
}

fn v_divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(2.0, 16.0), Sense::hover());
    ui.painter().line_segment([Pos2::new(r.center().x, r.min.y), Pos2::new(r.center().x, r.max.y)], Stroke::new(1.0_f32, BORDER));
}

fn detail_row(ui: &mut Ui, k: &str, v: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(k).size(11.5).color(TEXT_SEC));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(v).size(11.5).color(TEXT_PRI));
        });
    });
    ui.add_space(3.0);
}

fn style_toggle(ui: &mut Ui, label: &str, active: bool) -> bool {
    let b = egui::Button::new(RichText::new(label).size(11.0).color(if active { ACCENT } else { TEXT_PRI }))
        .fill(if active { ACCENT_DIM } else { BG_CTRL })
        .stroke(Stroke::new(1.0_f32, if active { ACCENT } else { BORDER_SUBTLE }))
        .rounding(Rounding::same(5.0));
    ui.add(b).clicked()
}

fn style_toggle_tip(ui: &mut Ui, label: &str, active: bool, tip: &str) -> bool {
    let b = egui::Button::new(RichText::new(label).size(11.0).color(if active { ACCENT } else { TEXT_PRI }))
        .fill(if active { ACCENT_DIM } else { BG_CTRL })
        .stroke(Stroke::new(1.0_f32, if active { ACCENT } else { BORDER_SUBTLE }))
        .rounding(Rounding::same(5.0));
    attach_tooltip(ui.add(b), tip).clicked()
}

fn split_tip_shortcut(tip: &str) -> (&str, Option<&str>) {
    if let Some(open) = tip.rfind(" (") {
        if tip.ends_with(')') && open + 2 < tip.len() - 1 {
            return (&tip[..open], Some(&tip[open + 2..tip.len() - 1]));
        }
    }
    (tip, None)
}

fn paint_tooltip_content(ui: &mut Ui, tip: &str) {
    let (label, shortcut) = split_tip_shortcut(tip);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new(label).size(11.5).color(TEXT_PRI));
        if let Some(sc) = shortcut {
            ui.label(RichText::new(sc).size(10.5).color(ACCENT).monospace());
        }
    });
}

fn attach_tooltip(resp: Response, tip: &str) -> Response {
    let tip_owned = tip.to_string();
    resp.on_hover_ui(move |ui| {
        paint_tooltip_content(ui, &tip_owned);
    })
}

fn icon_btn(ui: &mut Ui, icon: Icon, active: bool, tip: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(26.0, 24.0), Sense::click());
    let bg = if active { ACCENT_DIM } else if resp.hovered() { BG_HOVER } else { Color32::TRANSPARENT };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(r, Rounding::same(6.0), bg);
    }
    if active {
        ui.painter().rect_stroke(r, Rounding::same(6.0), Stroke::new(1.0_f32, ACCENT));
    }
    let col = if active { ACCENT } else if resp.hovered() { Color32::WHITE } else { TEXT_SEC };
    draw_icon(ui.painter(), icon, r.center(), 12.0, col);
    attach_tooltip(resp.on_hover_cursor(egui::CursorIcon::PointingHand), tip)
}

fn draw_capcut_emblem(p: &egui::Painter, c: Pos2, col: Color32) {
    let s = Stroke::new(1.6_f32, col);
    p.line_segment([Pos2::new(c.x - 5.5, c.y - 3.5), Pos2::new(c.x + 4.5, c.y + 3.5)], s);
    p.line_segment([Pos2::new(c.x - 5.5, c.y + 3.5), Pos2::new(c.x + 4.5, c.y - 3.5)], s);
    p.rect_stroke(Rect::from_center_size(Pos2::new(c.x - 2.5, c.y), Vec2::new(7.5, 7.5)), Rounding::same(2.0), Stroke::new(1.2_f32, ACCENT));
}

fn draw_icon(p: &egui::Painter, icon: Icon, c: Pos2, sz: f32, col: Color32) {
    let h = sz * 0.5;
    let s = Stroke::new(1.4_f32, col);
    match icon {
        Icon::Undo => {
            p.line_segment([Pos2::new(c.x - h * 0.7, c.y - 1.0), Pos2::new(c.x + h * 0.5, c.y - 1.0)], s);
            p.line_segment([Pos2::new(c.x + h * 0.5, c.y - 1.0), Pos2::new(c.x + h * 0.5, c.y + h * 0.6)], s);
            p.line_segment([Pos2::new(c.x - h * 0.7, c.y - 1.0), Pos2::new(c.x - h * 0.2, c.y - h * 0.6)], s);
            p.line_segment([Pos2::new(c.x - h * 0.7, c.y - 1.0), Pos2::new(c.x - h * 0.2, c.y + h * 0.4)], s);
        }
        Icon::Redo => {
            p.line_segment([Pos2::new(c.x + h * 0.7, c.y - 1.0), Pos2::new(c.x - h * 0.5, c.y - 1.0)], s);
            p.line_segment([Pos2::new(c.x - h * 0.5, c.y - 1.0), Pos2::new(c.x - h * 0.5, c.y + h * 0.6)], s);
            p.line_segment([Pos2::new(c.x + h * 0.7, c.y - 1.0), Pos2::new(c.x + h * 0.2, c.y - h * 0.6)], s);
            p.line_segment([Pos2::new(c.x + h * 0.7, c.y - 1.0), Pos2::new(c.x + h * 0.2, c.y + h * 0.4)], s);
        }
        Icon::Play => {
            let pts = vec![Pos2::new(c.x - h * 0.35, c.y - h * 0.75), Pos2::new(c.x + h * 0.78, c.y), Pos2::new(c.x - h * 0.35, c.y + h * 0.75)];
            p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
        }
        Icon::Pause => {
            p.rect_filled(Rect::from_min_max(Pos2::new(c.x - h * 0.55, c.y - h * 0.7), Pos2::new(c.x - h * 0.15, c.y + h * 0.7)), 1.0, col);
            p.rect_filled(Rect::from_min_max(Pos2::new(c.x + h * 0.15, c.y - h * 0.7), Pos2::new(c.x + h * 0.55, c.y + h * 0.7)), 1.0, col);
        }
        Icon::JumpStart => {
            p.line_segment([Pos2::new(c.x - h * 0.65, c.y - h * 0.65), Pos2::new(c.x - h * 0.65, c.y + h * 0.65)], s);
            let pts = vec![Pos2::new(c.x + h * 0.65, c.y - h * 0.65), Pos2::new(c.x - h * 0.35, c.y), Pos2::new(c.x + h * 0.65, c.y + h * 0.65)];
            p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
        }
        Icon::PrevFrame => {
            p.line_segment([Pos2::new(c.x + h * 0.25, c.y - h * 0.65), Pos2::new(c.x - h * 0.4, c.y)], s);
            p.line_segment([Pos2::new(c.x - h * 0.4, c.y), Pos2::new(c.x + h * 0.25, c.y + h * 0.65)], s);
        }
        Icon::NextFrame => {
            p.line_segment([Pos2::new(c.x - h * 0.25, c.y - h * 0.65), Pos2::new(c.x + h * 0.4, c.y)], s);
            p.line_segment([Pos2::new(c.x + h * 0.4, c.y), Pos2::new(c.x - h * 0.25, c.y + h * 0.65)], s);
        }
        Icon::Split => {
            p.line_segment([Pos2::new(c.x, c.y - h * 0.85), Pos2::new(c.x, c.y + h * 0.85)], Stroke::new(1.5_f32, ACCENT));
            p.rect_stroke(Rect::from_min_max(Pos2::new(c.x - h * 0.85, c.y - h * 0.45), Pos2::new(c.x - 2.2, c.y + h * 0.45)), 1.0, s);
            p.rect_stroke(Rect::from_min_max(Pos2::new(c.x + 2.2, c.y - h * 0.45), Pos2::new(c.x + h * 0.85, c.y + h * 0.45)), 1.0, s);
        }
        Icon::Duplicate => {
            p.rect_stroke(Rect::from_min_max(Pos2::new(c.x - h * 0.75, c.y - h * 0.75), Pos2::new(c.x + h * 0.2, c.y + h * 0.2)), 1.5, s);
            p.rect_stroke(Rect::from_min_max(Pos2::new(c.x - h * 0.2, c.y - h * 0.2), Pos2::new(c.x + h * 0.75, c.y + h * 0.75)), 1.5, s);
        }
        Icon::Freeze => {
            p.line_segment([Pos2::new(c.x, c.y - h * 0.8), Pos2::new(c.x, c.y + h * 0.8)], s);
            p.line_segment([Pos2::new(c.x - h * 0.7, c.y - h * 0.4), Pos2::new(c.x + h * 0.7, c.y + h * 0.4)], s);
            p.line_segment([Pos2::new(c.x - h * 0.7, c.y + h * 0.4), Pos2::new(c.x + h * 0.7, c.y - h * 0.4)], s);
        }
        Icon::Trash => {
            p.line_segment([Pos2::new(c.x - h * 0.7, c.y - h * 0.45), Pos2::new(c.x + h * 0.7, c.y - h * 0.45)], s);
            p.line_segment([Pos2::new(c.x - h * 0.3, c.y - h * 0.75), Pos2::new(c.x + h * 0.3, c.y - h * 0.75)], s);
            p.rect_stroke(Rect::from_min_max(Pos2::new(c.x - h * 0.55, c.y - h * 0.45), Pos2::new(c.x + h * 0.55, c.y + h * 0.75)), 1.0, s);
        }
        Icon::Diamond => {
            draw_diamond(p, c, h * 0.75, col);
        }
        Icon::TextT => {
            p.line_segment([Pos2::new(c.x - h * 0.7, c.y - h * 0.7), Pos2::new(c.x + h * 0.7, c.y - h * 0.7)], Stroke::new(1.6_f32, col));
            p.line_segment([Pos2::new(c.x, c.y - h * 0.7), Pos2::new(c.x, c.y + h * 0.75)], Stroke::new(1.6_f32, col));
        }
        Icon::Sparkles => {
            p.line_segment([Pos2::new(c.x, c.y - h * 0.85), Pos2::new(c.x, c.y + h * 0.85)], Stroke::new(1.4_f32, ACCENT));
            p.line_segment([Pos2::new(c.x - h * 0.85, c.y), Pos2::new(c.x + h * 0.85, c.y)], Stroke::new(1.4_f32, ACCENT));
            p.circle_filled(Pos2::new(c.x + h * 0.55, c.y - h * 0.55), 1.4, col);
        }
        Icon::Flag => {
            let pole_x = c.x - h * 0.45;
            p.line_segment([Pos2::new(pole_x, c.y - h * 0.8), Pos2::new(pole_x, c.y + h * 0.8)], s);
            let pts = vec![
                Pos2::new(pole_x, c.y - h * 0.78),
                Pos2::new(c.x + h * 0.72, c.y - h * 0.35),
                Pos2::new(pole_x, c.y + h * 0.12),
            ];
            p.add(egui::Shape::convex_polygon(pts, Color32::from_rgb(255, 198, 48), Stroke::NONE));
        }
        Icon::BeatAuto => {
            let gold = Color32::from_rgb(255, 198, 48);
            let sw = Stroke::new(1.5_f32, gold);
            p.line_segment([Pos2::new(c.x - h * 0.65, c.y + h * 0.25), Pos2::new(c.x - h * 0.65, c.y - h * 0.25)], s);
            p.line_segment([Pos2::new(c.x - h * 0.22, c.y + h * 0.75), Pos2::new(c.x - h * 0.22, c.y - h * 0.75)], sw);
            p.line_segment([Pos2::new(c.x + h * 0.22, c.y + h * 0.42), Pos2::new(c.x + h * 0.22, c.y - h * 0.42)], s);
            p.line_segment([Pos2::new(c.x + h * 0.65, c.y + h * 0.68), Pos2::new(c.x + h * 0.65, c.y - h * 0.68)], sw);
        }
        Icon::Magnet => {
            p.line_segment([Pos2::new(c.x - h * 0.55, c.y - h * 0.65), Pos2::new(c.x - h * 0.55, c.y + h * 0.25)], s);
            p.line_segment([Pos2::new(c.x + h * 0.55, c.y - h * 0.65), Pos2::new(c.x + h * 0.55, c.y + h * 0.25)], s);
            p.line_segment([Pos2::new(c.x - h * 0.55, c.y + h * 0.25), Pos2::new(c.x - h * 0.2, c.y + h * 0.7)], s);
            p.line_segment([Pos2::new(c.x - h * 0.2, c.y + h * 0.7), Pos2::new(c.x + h * 0.2, c.y + h * 0.7)], s);
            p.line_segment([Pos2::new(c.x + h * 0.2, c.y + h * 0.7), Pos2::new(c.x + h * 0.55, c.y + h * 0.25)], s);
        }
        Icon::Snap => {
            p.line_segment([Pos2::new(c.x, c.y - h * 0.8), Pos2::new(c.x, c.y + h * 0.8)], s);
            p.line_segment([Pos2::new(c.x - h * 0.75, c.y - h * 0.3), Pos2::new(c.x - 2.0, c.y)], s);
            p.line_segment([Pos2::new(c.x - h * 0.75, c.y + h * 0.3), Pos2::new(c.x - 2.0, c.y)], s);
            p.line_segment([Pos2::new(c.x + h * 0.75, c.y - h * 0.3), Pos2::new(c.x + 2.0, c.y)], s);
            p.line_segment([Pos2::new(c.x + h * 0.75, c.y + h * 0.3), Pos2::new(c.x + 2.0, c.y)], s);
        }
        Icon::Layers => {
            for dy in [-h * 0.5, 0.0, h * 0.5] {
                p.line_segment([Pos2::new(c.x - h * 0.75, c.y + dy), Pos2::new(c.x + h * 0.75, c.y + dy)], s);
            }
        }
        Icon::Eye | Icon::EyeOff => {
            p.circle_stroke(c, h * 0.42, s);
            p.line_segment([Pos2::new(c.x - h * 0.85, c.y), Pos2::new(c.x - h * 0.42, c.y - h * 0.35)], s);
            p.line_segment([Pos2::new(c.x + h * 0.42, c.y - h * 0.35), Pos2::new(c.x + h * 0.85, c.y)], s);
            if matches!(icon, Icon::EyeOff) {
                p.line_segment([Pos2::new(c.x - h * 0.75, c.y + h * 0.65), Pos2::new(c.x + h * 0.75, c.y - h * 0.65)], s);
            }
        }
        Icon::SoundOn | Icon::SoundOff => {
            p.rect_filled(Rect::from_min_max(Pos2::new(c.x - h * 0.75, c.y - h * 0.3), Pos2::new(c.x - h * 0.25, c.y + h * 0.3)), 1.0, col);
            let pts = vec![Pos2::new(c.x - h * 0.25, c.y - h * 0.3), Pos2::new(c.x + h * 0.3, c.y - h * 0.7), Pos2::new(c.x + h * 0.3, c.y + h * 0.7), Pos2::new(c.x - h * 0.25, c.y + h * 0.3)];
            p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
            if matches!(icon, Icon::SoundOff) {
                p.line_segment([Pos2::new(c.x + h * 0.45, c.y - h * 0.35), Pos2::new(c.x + h * 0.9, c.y + h * 0.35)], s);
                p.line_segment([Pos2::new(c.x + h * 0.9, c.y - h * 0.35), Pos2::new(c.x + h * 0.45, c.y + h * 0.35)], s);
            }
        }
        Icon::Plus => {
            p.line_segment([Pos2::new(c.x - h * 0.75, c.y), Pos2::new(c.x + h * 0.75, c.y)], Stroke::new(1.8_f32, col));
            p.line_segment([Pos2::new(c.x, c.y - h * 0.75), Pos2::new(c.x, c.y + h * 0.75)], Stroke::new(1.8_f32, col));
        }
        Icon::Music => {
            p.line_segment([Pos2::new(c.x + h * 0.25, c.y - h * 0.75), Pos2::new(c.x + h * 0.25, c.y + h * 0.55)], s);
            p.line_segment([Pos2::new(c.x + h * 0.25, c.y - h * 0.75), Pos2::new(c.x + h * 0.8, c.y - h * 0.45)], s);
            p.circle_filled(Pos2::new(c.x - h * 0.05, c.y + h * 0.55), h * 0.32, col);
        }
        Icon::Film => {
            p.rect_stroke(Rect::from_center_size(c, Vec2::new(sz * 0.9, sz * 0.65)), 2.0, s);
            p.line_segment([Pos2::new(c.x - h * 0.45, c.y - h * 0.65), Pos2::new(c.x - h * 0.45, c.y + h * 0.65)], s);
            p.line_segment([Pos2::new(c.x + h * 0.45, c.y - h * 0.65), Pos2::new(c.x + h * 0.45, c.y + h * 0.65)], s);
        }
        Icon::Fullscreen => {
            let r = h * 0.78;
            let l = h * 0.36;
            p.line_segment([Pos2::new(c.x - r, c.y - r), Pos2::new(c.x - r + l, c.y - r)], s);
            p.line_segment([Pos2::new(c.x - r, c.y - r), Pos2::new(c.x - r, c.y - r + l)], s);
            p.line_segment([Pos2::new(c.x + r, c.y - r), Pos2::new(c.x + r - l, c.y - r)], s);
            p.line_segment([Pos2::new(c.x + r, c.y - r), Pos2::new(c.x + r, c.y - r + l)], s);
            p.line_segment([Pos2::new(c.x - r, c.y + r), Pos2::new(c.x - r + l, c.y + r)], s);
            p.line_segment([Pos2::new(c.x - r, c.y + r), Pos2::new(c.x - r, c.y + r - l)], s);
            p.line_segment([Pos2::new(c.x + r, c.y + r), Pos2::new(c.x + r - l, c.y + r)], s);
            p.line_segment([Pos2::new(c.x + r, c.y + r), Pos2::new(c.x + r, c.y + r - l)], s);
        }
        Icon::ExitFullscreen => {
            let r = h * 0.80;
            let m = h * 0.30;
            p.line_segment([Pos2::new(c.x - r, c.y - m), Pos2::new(c.x - m, c.y - m)], s);
            p.line_segment([Pos2::new(c.x - m, c.y - r), Pos2::new(c.x - m, c.y - m)], s);
            p.line_segment([Pos2::new(c.x + r, c.y - m), Pos2::new(c.x + m, c.y - m)], s);
            p.line_segment([Pos2::new(c.x + m, c.y - r), Pos2::new(c.x + m, c.y - m)], s);
            p.line_segment([Pos2::new(c.x - r, c.y + m), Pos2::new(c.x - m, c.y + m)], s);
            p.line_segment([Pos2::new(c.x - m, c.y + r), Pos2::new(c.x - m, c.y + m)], s);
            p.line_segment([Pos2::new(c.x + r, c.y + m), Pos2::new(c.x + m, c.y + m)], s);
            p.line_segment([Pos2::new(c.x + m, c.y + r), Pos2::new(c.x + m, c.y + m)], s);
        }
    }
}

fn clear_black(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) { px[0] = 0; px[1] = 0; px[2] = 0; px[3] = 255; }
}

fn fmt_tc(sec: f64, fps: u32) -> String {
    let s = sec.max(0.0);
    let mm = (s / 60.0).floor() as u32;
    let ss = (s % 60.0).floor() as u32;
    let ff = ((s - s.floor()) * fps.max(1) as f64).floor() as u32;
    format!("{:02}:{:02}:{:02}", mm, ss, ff)
}

fn draw_diamond(painter: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let pts = vec![Pos2::new(c.x, c.y - r), Pos2::new(c.x + r, c.y), Pos2::new(c.x, c.y + r), Pos2::new(c.x - r, c.y)];
    painter.add(egui::Shape::convex_polygon(pts, col, Stroke::new(1.0_f32, Color32::WHITE)));
}

fn upsert_kf(kfs: &mut Vec<Keyframe>, rel_t: f64, cur: crate::model::EvalTransform, easing: &str) {
    let t = (rel_t * 1000.0).round() / 1000.0;
    if let Some(ex) = kfs.iter_mut().find(|k| (k.time - t).abs() < 0.04) {
        ex.x = Some(cur.x); ex.y = Some(cur.y); ex.scale = Some(cur.scale);
        ex.rotation = Some(cur.rotation); ex.opacity = Some(cur.opacity); ex.glow = Some(cur.glow);
        ex.easing = Some(easing.into());
    } else {
        kfs.push(Keyframe {
            time: t, x: Some(cur.x), y: Some(cur.y), scale: Some(cur.scale),
            rotation: Some(cur.rotation), opacity: Some(cur.opacity), glow: Some(cur.glow),
            easing: Some(easing.into()),
        });
        kfs.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    }
}

fn anim_grid_ui(ui: &mut Ui, title: &str, field: &mut String, dur: Option<&mut f64>, choices: &[(&str, &str)]) -> bool {
    let mut ch = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(11.5).color(TEXT_SEC));
        if let Some(d) = dur {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ch |= ui.add(egui::DragValue::new(d).speed(0.05).range(0.1..=3.0).suffix("s")).changed();
            });
        }
    });
    ui.add_space(4.0);
    let btn_w = ((ui.available_width() - 6.0) * 0.5).max(96.0);
    egui::Grid::new(title).num_columns(2).spacing([6.0, 5.0]).show(ui, |ui| {
        for (i, &(val, lbl)) in choices.iter().enumerate() {
            let active = *field == val;
            let b = egui::Button::new(RichText::new(lbl).size(11.0).color(if active { ACCENT } else { TEXT_PRI }))
                .fill(if active { ACCENT_DIM } else { BG_CARD })
                .stroke(Stroke::new(1.0_f32, if active { ACCENT } else { BORDER_SUBTLE }))
                .rounding(Rounding::same(6.0))
                .min_size(Vec2::new(btn_w, 26.0));
            if ui.add(b).clicked() { *field = val.into(); ch = true; }
            if i % 2 == 1 { ui.end_row(); }
        }
    });
    ch
}

fn keyframe_panel_ui(ui: &mut Ui, kfs: &mut Vec<Keyframe>, rel_t: f64, is_lyric: bool) -> (bool, Option<f64>) {
    let mut ch = false;
    let mut jump_to = None;
    let mut cur = eval_keyframes(kfs, rel_t);
    let active_idx = kfs.iter().position(|k| (k.time - rel_t).abs() < 0.04);
    let mut ease = active_idx.and_then(|i| kfs[i].easing.clone()).unwrap_or_else(|| "ease_out".into());

    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Mốc +{:.2}s", rel_t)).size(11.5).color(TEXT_SEC));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let lbl = if active_idx.is_some() { "Cập nhật" } else { "+ Đặt mốc" };
            if attach_tooltip(ui.small_button(lbl), "Lưu vị trí / tỷ lệ / góc xoay tại thời điểm này (K)").clicked() {
                upsert_kf(kfs, rel_t, cur, &ease);
                ch = true;
            }
            if !kfs.is_empty() && attach_tooltip(ui.small_button("Đặt lại"), "Xóa các mốc biến đổi và đưa về giữa khung").clicked() {
                kfs.clear();
                ch = true;
            }
        });
    });
    ui.add_space(6.0);

    let mut sl_ch = false;
    sl_ch |= pro_slider(ui, "Tỷ lệ", &mut cur.scale, 0.2..=2.5, 2, "x");
    sl_ch |= pro_slider(ui, "Vị trí X", &mut cur.x, -400.0..=400.0, 0, "");
    sl_ch |= pro_slider(ui, "Vị trí Y", &mut cur.y, -300.0..=300.0, 0, "");
    sl_ch |= pro_slider(ui, "Xoay", &mut cur.rotation, -45.0..=45.0, 1, "°");
    sl_ch |= pro_slider(ui, "Độ mờ", &mut cur.opacity, 0.0..=1.0, 2, "");
    if is_lyric {
        sl_ch |= pro_slider(ui, "Phát sáng", &mut cur.glow, 0.0..=2.0, 2, "");
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Chuyển động").size(11.0).color(TEXT_SEC));
        egui::ComboBox::from_id_salt("kf_ease").selected_text(&ease).show_ui(ui, |ui| {
            for e in ["ease_out", "linear", "ease_in", "ease_in_out", "back_out"] {
                if ui.selectable_label(ease == e, e).clicked() { ease = e.into(); sl_ch = true; }
            }
        });
    });

    if sl_ch { upsert_kf(kfs, rel_t, cur, &ease); ch = true; }

    if !kfs.is_empty() {
        ui.add_space(6.0);
        let mut del_i = None;
        ui.horizontal_wrapped(|ui| {
            for (i, k) in kfs.iter().enumerate() {
                if attach_tooltip(ui.small_button(format!("{:.2}s", k.time)), "Nhảy đầu phát tới mốc Keyframe này").clicked() { jump_to = Some(k.time); }
                if attach_tooltip(ui.small_button("×"), "Xóa mốc Keyframe này").clicked() { del_i = Some(i); }
            }
        });
        if let Some(di) = del_i { kfs.remove(di); ch = true; }
    }
    (ch, jump_to)
}

fn get_clip_drag_init(proj: &Project, track: TrackKind, id: &str) -> (f64, f64, f64, usize, HashMap<String, f64>) {
    match track {
        TrackKind::Lyrics => {
            let map = proj.lyrics_track.iter().map(|c| (c.id.clone(), c.start)).collect();
            let c = proj.lyrics_track.iter().find(|c| c.id == id);
            (c.map(|x| x.start).unwrap_or(0.0), c.map(|x| x.duration).unwrap_or(1.0), 0.0, c.map(|x| x.layer).unwrap_or(0), map)
        }
        TrackKind::Video => {
            let map = proj.video_track.iter().map(|c| (c.id.clone(), c.start)).collect();
            let c = proj.video_track.iter().find(|c| c.id == id);
            (c.map(|x| x.start).unwrap_or(0.0), c.map(|x| x.duration).unwrap_or(1.0), c.map(|x| x.in_point).unwrap_or(0.0), c.map(|x| x.layer).unwrap_or(0), map)
        }
        TrackKind::Audio => {
            let map = proj.audio_track.iter().map(|c| (c.id.clone(), c.start)).collect();
            let c = proj.audio_track.iter().find(|c| c.id == id);
            (c.map(|x| x.start).unwrap_or(0.0), c.map(|x| x.duration).unwrap_or(1.0), c.map(|x| x.in_point).unwrap_or(0.0), c.map(|x| x.layer).unwrap_or(0), map)
        }
    }
}

fn get_item_duration(proj: &Project, track: TrackKind, id: &str) -> f64 {
    match track {
        TrackKind::Lyrics => proj.lyrics_track.iter().find(|c| c.id == id).map(|c| c.duration).unwrap_or(1.0),
        TrackKind::Video => proj.video_track.iter().find(|c| c.id == id).map(|c| c.duration).unwrap_or(1.0),
        TrackKind::Audio => proj.audio_track.iter().find(|c| c.id == id).map(|c| c.duration).unwrap_or(1.0),
    }
}

fn snap_move(proj: &Project, playhead: f64, raw_start: f64, dur: f64, self_id: &str, px: f32) -> (f64, Option<f64>) {
    let thr = (9.0 / px.max(10.0)) as f64;
    let mut pts = vec![0.0, playhead];
    pts.extend_from_slice(&proj.markers);
    for c in &proj.lyrics_track { if c.id != self_id { pts.push(c.start); pts.push(c.start + c.duration); } }
    for c in &proj.video_track { if c.id != self_id { pts.push(c.start); pts.push(c.start + c.duration); } }
    for c in &proj.audio_track { if c.id != self_id { pts.push(c.start); pts.push(c.start + c.duration); } }

    let mut best_s = raw_start;
    let mut best_d = thr;
    let mut guide = None;
    for p in pts {
        let d_st = (raw_start - p).abs();
        if d_st < best_d { best_d = d_st; best_s = p; guide = Some(p); }
        let d_en = (raw_start + dur - p).abs();
        if d_en < best_d { best_d = d_en; best_s = (p - dur).max(0.0); guide = Some(p); }
    }
    ((best_s * 1000.0).round() / 1000.0, guide)
}

fn apply_move_and_magnet(
    proj: &mut Project,
    track: TrackKind,
    id: &str,
    new_start: f64,
    new_layer: usize,
    orig_starts: &HashMap<String, f64>,
    magnet: bool,
) {
    macro_rules! push_track {
        ($vec:expr) => {
            for c in $vec.iter_mut() {
                if c.id == id { c.start = new_start; c.layer = new_layer; }
                else if let Some(&os) = orig_starts.get(&c.id) { c.start = os; }
            }
            if magnet {
                let mut same_layer: Vec<usize> = $vec.iter().enumerate().filter(|(_, c)| c.layer == new_layer).map(|(i, _)| i).collect();
                same_layer.sort_by(|&a, &b| $vec[a].start.partial_cmp(&$vec[b].start).unwrap_or(std::cmp::Ordering::Equal));
                let mut cursor = 0.0_f64;
                for i in same_layer {
                    if $vec[i].start < cursor - 1e-4 { $vec[i].start = (cursor * 1000.0).round() / 1000.0; }
                    cursor = $vec[i].start + $vec[i].duration;
                }
            }
        };
    }
    match track {
        TrackKind::Lyrics => { push_track!(proj.lyrics_track); }
        TrackKind::Video => { push_track!(proj.video_track); }
        TrackKind::Audio => { push_track!(proj.audio_track); }
    }
}

/// Choose the nearest lane of the same TrackKind by vertical center distance (eliminates 5px gap flicker
/// and prevents snapping back to orig_layer when dragging past the bottom edge of the track).
fn pick_target_layer(track: TrackKind, ptr_y: f32, fallback: usize, lane_rects: &[(TrackKind, usize, Rect)]) -> usize {
    let mut best_layer = fallback;
    let mut best_dist = f32::INFINITY;
    for &(ltk, ll, lr) in lane_rects {
        if ltk == track {
            let d = (ptr_y - lr.center().y).abs();
            if d < best_dist {
                best_dist = d;
                best_layer = ll;
            }
        }
    }
    best_layer
}

/// Collapse empty intermediate layers on a track after a multi-row drag ends (e.g., layers {0, 2} -> {0, 1}).
fn compact_track_layers(proj: &mut Project, track: TrackKind) {
    macro_rules! compact {
        ($vec:expr) => {{
            let mut used: Vec<usize> = $vec.iter().map(|c| c.layer).collect();
            used.sort_unstable();
            used.dedup();
            for c in $vec.iter_mut() {
                if let Some(new_idx) = used.iter().position(|&u| u == c.layer) {
                    c.layer = new_idx;
                }
            }
        }};
    }
    match track {
        TrackKind::Lyrics => compact!(proj.lyrics_track),
        TrackKind::Video => compact!(proj.video_track),
        TrackKind::Audio => compact!(proj.audio_track),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_layer_drag_picks_nearest_lane_and_compacts_cleanly() {
        let lanes = vec![
            (TrackKind::Lyrics, 0, Rect::from_min_size(Pos2::new(60.0, 25.0), Vec2::new(800.0, 36.0))),
            (TrackKind::Lyrics, 1, Rect::from_min_size(Pos2::new(60.0, 66.0), Vec2::new(800.0, 36.0))),
            (TrackKind::Video, 0, Rect::from_min_size(Pos2::new(60.0, 107.0), Vec2::new(800.0, 36.0))),
        ];
        // Inside T1
        assert_eq!(pick_target_layer(TrackKind::Lyrics, 40.0, 0, &lanes), 0);
        // Inside 5px gap closer to T2 -> transitions smoothly without snapping back to T1
        assert_eq!(pick_target_layer(TrackKind::Lyrics, 65.0, 0, &lanes), 1);
        // Dragged below T2 into V1 -> clamps cleanly to T2 (layer 1), never snaps back to 0!
        assert_eq!(pick_target_layer(TrackKind::Lyrics, 130.0, 0, &lanes), 1);

        // Test compaction removes empty middle row after moving clip
        let mut proj = Project {
            id: "p".into(), name: "t".into(),
            settings: ProjectSettings { width: 960, height: 720, fps: 30, aspect: "4:3".into(), codec: None },
            media: vec![], video_track: vec![], audio_track: vec![],
            lyrics_track: vec![
                { let mut c = make_simple_cue(0.0, 2.0, "A"); c.layer = 0; c },
                { let mut c = make_simple_cue(2.0, 2.0, "B"); c.layer = 2; c },
            ],
            markers: vec![1.5, 3.0],
        };
        compact_track_layers(&mut proj, TrackKind::Lyrics);
        assert_eq!(proj.lyrics_track[0].layer, 0);
        assert_eq!(proj.lyrics_track[1].layer, 1);

        // Snap-to-Beat: dragging near beat marker 1.50s snaps cleanly onto 1.50s
        let (snapped, guide) = snap_move(&proj, 0.0, 1.44, 1.0, "other_id", 68.0);
        assert!((snapped - 1.5).abs() < 1e-3);
        assert_eq!(guide, Some(1.5));
    }

    #[test]
    fn tooltip_splits_shortcut_badge_cleanly() {
        assert_eq!(split_tip_shortcut("Tách đoạn (Ctrl+B / S)"), ("Tách đoạn", Some("Ctrl+B / S")));
        assert_eq!(split_tip_shortcut("In đậm"), ("In đậm", None));
        assert_eq!(split_tip_shortcut("Xóa ()"), ("Xóa ()", None));
    }
}
