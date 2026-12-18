use crate::fonts::FontEngine;
use crate::media::{
    adb_list_phone_videos, adb_pull_phone_video, apply_video_fx_rgba, probe_media, spawn_export_job,
    spawn_self_update, AudioEngine, PhoneVideo, ThumbnailCache, VideoDecoder,
};
use crate::model::{
    aspect_dims, clamp_f64, default_token, eval_keyframes, make_simple_cue, parse_hex_color,
    parse_srt_or_lrc, to_hex_color, uid, AudioClip, Keyframe, Project, ProjectSettings, ProjectStore,
    Selection, TrackKind, VideoClip,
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

// ---------- CapCut Desktop Calm Dark Palette ----------
const BG_APP: Color32 = Color32::from_rgb(11, 11, 13);
const BG_PANEL: Color32 = Color32::from_rgb(19, 19, 22);
const BG_CARD: Color32 = Color32::from_rgb(26, 26, 31);
const BG_CTRL: Color32 = Color32::from_rgb(31, 31, 38);
const BG_HOVER: Color32 = Color32::from_rgb(42, 42, 51);
const BORDER: Color32 = Color32::from_rgb(34, 34, 41);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(27, 27, 33);
const ACCENT: Color32 = Color32::from_rgb(0, 199, 206);
const ACCENT_DIM: Color32 = Color32::from_rgb(14, 46, 50);
const TEXT_PRI: Color32 = Color32::from_rgb(238, 238, 242);
const TEXT_SEC: Color32 = Color32::from_rgb(142, 142, 154);
const TEXT_MUT: Color32 = Color32::from_rgb(90, 90, 102);

#[derive(Clone, Copy, PartialEq, Eq)]
enum LeftTab {
    Media,
    Text,
    Effects,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InspTab {
    Main,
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
}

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
    preview_tex: Option<TextureHandle>,
    preview_buf: Vec<u8>,
    last_render_key: (u64, u64, i64, usize, usize),
    last_selected_box: Option<(f32, f32, f32, f32)>,

    left_tab: LeftTab,
    insp_tab: InspTab,
    selected: Option<Selection>,
    active_word_idx: Option<usize>, // None = edit whole sentence cleanly; Some(i) = edit single word i
    font_filter: String,
    px_per_sec: f32,
    magnet_push: bool,
    snap_enabled: bool,
    multi_layer: bool,
    hidden_lyrics: bool,
    hidden_video: bool,
    muted_audio: bool,
    svn_query: String,
    phone_videos: Vec<PhoneVideo>,
    show_phone_modal: bool,
    drag: Option<DragMode>,
    snap_guide_t: Option<f64>,

    // Fullscreen states
    player_fullscreen: bool,
    was_os_fullscreen_before_player: bool,

    show_export_modal: bool,
    exp_name: String,
    exp_res: u32,
    exp_fps: u32,
    exp_bitrate: f32,
    exp_codec: String,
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

        apply_capcut_theme(&cc.egui_ctx);

        let decoder = VideoDecoder::new(Arc::clone(&repaint_ctx));
        let audio = AudioEngine::new(cache_dir);
        let thumbs = ThumbnailCache::new();
        let init_name = store.lock().unwrap().project.name.clone();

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
            preview_tex: None,
            preview_buf: Vec::new(),
            last_render_key: (0, 0, -1, 0, 0),
            last_selected_box: None,
            left_tab: LeftTab::Media,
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
            phone_videos: vec![],
            show_phone_modal: false,
            drag: None,
            snap_guide_t: None,
            player_fullscreen: false,
            was_os_fullscreen_before_player: false,
            show_export_modal: false,
            exp_name: init_name,
            exp_res: 1080,
            exp_fps: 60,
            exp_bitrate: 20.0,
            exp_codec: "h264".into(),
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
        let active = proj.audio_track.iter().find(|c| self.playhead >= c.start && self.playhead < c.start + c.duration);
        if let Some(a) = active {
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
        // F11 & Esc always work even if focus is anywhere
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

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Space) { self.set_playing(!self.playing); }
            if i.key_pressed(egui::Key::ArrowLeft) { self.seek_to(self.playhead - 1.0 / 30.0); }
            if i.key_pressed(egui::Key::ArrowRight) { self.seek_to(self.playhead + 1.0 / 30.0); }
            if !i.modifiers.ctrl && i.key_pressed(egui::Key::F) { do_player_fs = true; }
            if (i.modifiers.ctrl && i.key_pressed(egui::Key::B)) || (!i.modifiers.ctrl && i.key_pressed(egui::Key::S)) { do_split = true; }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::D) { do_dup = true; }
            if i.key_pressed(egui::Key::K) { do_kf = true; }
            if i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace) { do_del = true; }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::Z) { do_undo = true; }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::Y) { do_redo = true; }
        });

        if do_player_fs { self.toggle_player_fullscreen(ctx); }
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
                Ok((trk, rid)) => {
                    drop(st);
                    self.select_item(trk, rid);
                }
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

        let w = proj.settings.width.min(960) as usize;
        let h = proj.settings.height.min(720) as usize;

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
                    let src_t = top_v.in_point + if top_v.freeze { 0.0 } else { rel_t * top_v.speed };
                    self.decoder.request(&m.id, &m.path, src_t, w, h, self.playing, top_v.speed, top_v.freeze);
                }
            }
        }

        let decoded = self.decoder.current_frame();
        let vid_gen = decoded.as_ref().map(|d| d.generation).unwrap_or(0);
        let t_ms = (self.playhead * 60.0).round() as i64;
        let key = (rev, vid_gen, t_ms, w, h);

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

        let sel_lyric_id = if self.player_fullscreen {
            None
        } else {
            match &self.selected {
                Some(Selection { track: TrackKind::Lyrics, id }) => Some(id.as_str()),
                _ => None,
            }
        };
        if !self.hidden_lyrics {
            self.last_selected_box = self.fonts.render_lyrics_onto(
                &proj.lyrics_track,
                self.playhead,
                w,
                h,
                &mut self.preview_buf,
                sel_lyric_id,
            );
        } else {
            self.last_selected_box = None;
        }

        let img = ColorImage::from_rgba_unmultiplied([w, h], &self.preview_buf);
        match &mut self.preview_tex {
            Some(tex) => tex.set(img, TextureOptions::LINEAR),
            None => {
                self.preview_tex = Some(ctx.load_texture("preview_gpu", img, TextureOptions::LINEAR));
            }
        }
    }

    // ---------- 1. Minimal CapCut Top Bar ----------
    fn ui_top_bar(&mut self, ctx: &egui::Context) {
        let is_os_fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        egui::TopBottomPanel::top("topbar")
            .exact_height(38.0)
            .frame(egui::Frame::none().fill(BG_PANEL).inner_margin(egui::Margin::symmetric(12.0, 4.0)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (logo_r, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                    draw_capcut_emblem(ui.painter(), logo_r.center(), TEXT_PRI);
                    ui.label(RichText::new("VibeCut").strong().size(13.5).color(TEXT_PRI));
                    ui.add_space(4.0);

                    ui.menu_button(RichText::new("Menu").size(12.0).color(TEXT_SEC), |ui| {
                        ui.set_min_width(185.0);
                        if ui.button("Dự án mới...").clicked() { self.show_new_modal = true; ui.close_menu(); }
                        if ui.button("Mở dự án đã lưu...").clicked() { self.show_open_modal = true; ui.close_menu(); }
                        ui.separator();
                        if ui.button("Nhập Video / Nhạc...").clicked() { self.import_media_dialog(); ui.close_menu(); }
                        if ui.button("Nhập phụ đề SRT / LRC...").clicked() { self.import_subtitles_dialog(); ui.close_menu(); }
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
                    });

                    // Centered borderless project title
                    let center_pad = ((ui.available_width() - 340.0) * 0.5).max(12.0);
                    ui.add_space(center_pad);
                    let mut proj_name = self.store.lock().unwrap().project.name.clone();
                    let te = egui::TextEdit::singleline(&mut proj_name)
                        .frame(false)
                        .horizontal_align(egui::Align::Center)
                        .font(FontId::proportional(12.5))
                        .text_color(TEXT_SEC)
                        .desired_width(200.0);
                    if ui.add(te).changed() {
                        let mut st = self.store.lock().unwrap();
                        st.project.name = proj_name;
                        st.persist();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let exp_btn = egui::Button::new(RichText::new("Xuất").strong().size(12.0).color(Color32::from_rgb(10, 14, 16)))
                            .fill(ACCENT)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(5.0))
                            .min_size(Vec2::new(60.0, 24.0));
                        if ui.add(exp_btn).clicked() {
                            self.exp_name = self.store.lock().unwrap().project.name.clone();
                            self.show_export_modal = true;
                        }

                        let es = self.store.lock().unwrap().export_state.clone();
                        if es.running {
                            let pct = if es.total > 0 { es.progress as f32 / es.total as f32 } else { 0.0 };
                            ui.add(egui::ProgressBar::new(pct).desired_width(90.0).text(format!("{}%", (pct * 100.0) as u32)));
                        }

                        ui.add_space(4.0);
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
    }

    // ---------- 2. Calm 3-Tab Left Browser (Hover-Only `+`, Clean Grid) ----------
    fn ui_left_browser(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("left_browser")
            .default_width(285.0)
            .min_width(230.0)
            .max_width(380.0)
            .frame(egui::Frame::none().fill(BG_PANEL).inner_margin(egui::Margin::same(12.0)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
                    for (tab, lbl) in [
                        (LeftTab::Media, "Phương tiện"),
                        (LeftTab::Text, "Văn bản"),
                        (LeftTab::Effects, "Màu sắc"),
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
                            let imp = egui::Button::new(RichText::new("+ Nhập").strong().size(11.5).color(TEXT_PRI))
                                .fill(BG_CTRL)
                                .stroke(Stroke::new(1.0_f32, BORDER))
                                .rounding(Rounding::same(5.0))
                                .min_size(Vec2::new(70.0, 25.0));
                            if ui.add(imp).clicked() {
                                self.import_media_dialog();
                            }
                            ui.menu_button(RichText::new("Thêm khác ▾").size(11.0).color(TEXT_SEC), |ui| {
                                if ui.button("Nhập phụ đề SRT / LRC...").clicked() {
                                    self.import_subtitles_dialog();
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
                        let card_w = ((ui.available_width() - 10.0) * 0.5).max(96.0);
                        let thumb_h = (card_w * 9.0 / 16.0).round();

                        egui::ScrollArea::vertical().show(ui, |ui| {
                            egui::Grid::new("media_thumb_grid").num_columns(2).spacing([10.0, 12.0]).show(ui, |ui| {
                                for (idx, m) in media.iter().enumerate() {
                                    ui.vertical(|ui| {
                                        ui.set_width(card_w);
                                        let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, thumb_h), Sense::click());
                                        let p = ui.painter_at(r);
                                        p.rect_filled(r, Rounding::same(6.0), Color32::from_rgb(15, 15, 18));

                                        if m.kind == "video" {
                                            if let Some(tex) = self.thumb_textures.get(&m.id) {
                                                p.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                                            } else {
                                                draw_icon(&p, Icon::Film, r.center(), 16.0, TEXT_MUT);
                                            }
                                        } else {
                                            draw_icon(&p, Icon::Music, r.center(), 18.0, ACCENT);
                                        }

                                        p.rect_stroke(r, Rounding::same(6.0), Stroke::new(1.0_f32, if resp.hovered() { ACCENT } else { BORDER_SUBTLE }));

                                        // Quiet bottom-left duration text
                                        let dur_txt = format!("{:.1}s", m.duration);
                                        let pill = Rect::from_min_size(Pos2::new(r.min.x + 5.0, r.max.y - 17.0), Vec2::new(34.0, 13.0));
                                        p.rect_filled(pill, Rounding::same(3.0), Color32::from_rgba_unmultiplied(0, 0, 0, 165));
                                        p.text(pill.center(), Align2::CENTER_CENTER, dur_txt, FontId::proportional(9.0), TEXT_PRI);

                                        // Hover-only `+` badge (zero visual clutter at rest!)
                                        if resp.hovered() {
                                            let plus_c = Pos2::new(r.max.x - 13.0, r.max.y - 13.0);
                                            p.circle_filled(plus_c, 9.0, ACCENT);
                                            draw_icon(&p, Icon::Plus, plus_c, 7.5, Color32::from_rgb(10, 14, 16));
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
                                                st.project.video_track.push(VideoClip {
                                                    id: uid("v"), media_id: m.id.clone(), label: m.name.clone(),
                                                    start: def_s, duration: m.duration.min(10.0).max(1.0), in_point: 0.0,
                                                    speed: 1.0, volume: 0.0, muted: true, brightness: -0.05, contrast: 1.08,
                                                    saturation: 0.95, vignette: 0.8, blur: 0.0, rgb_glitch: 0.0,
                                                    flip_h: false, flip_v: false, reverse: false, freeze: false,
                                                    blend_mode: "normal".into(), transition_in: "none".into(), layer: 0, keyframes: vec![],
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
                        let presets = [
                            ("Mặc định", "sans", "#ffffff", "#ffffff", 42.0, "Văn bản"),
                            ("Nhấn đỏ", "serif_italic", "#ff4b69", "#ff1941", 52.0, "Cảm xúc"),
                            ("Mincho Nhật", "jp_mincho", "#ffffff", "#e655ff", 72.0, "愛してる"),
                            ("Thư pháp", "script", "#ffd2eb", "#ff6ec3", 70.0, "Gió đông"),
                        ];
                        let card_w = ((ui.available_width() - 10.0) * 0.5).max(96.0);
                        egui::Grid::new("text_presets_grid").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                            for (i, (name, fid, col, glow, sz, sample)) in presets.iter().enumerate() {
                                let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, 56.0), Sense::click());
                                let p = ui.painter_at(r);
                                p.rect_filled(r, Rounding::same(6.0), if resp.hovered() { BG_HOVER } else { BG_CARD });
                                p.rect_stroke(r, Rounding::same(6.0), Stroke::new(1.0_f32, if resp.hovered() { ACCENT } else { BORDER_SUBTLE }));
                                let rgb = parse_hex_color(col);
                                p.text(Pos2::new(r.center().x, r.min.y + 21.0), Align2::CENTER_CENTER, *sample, FontId::proportional(13.0), Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                                p.text(Pos2::new(r.center().x, r.max.y - 11.0), Align2::CENTER_CENTER, *name, FontId::proportional(10.0), TEXT_MUT);
                                if resp.clicked() {
                                    let mut cue = make_simple_cue(self.playhead, 2.0, sample);
                                    cue.base_font = (*fid).into();
                                    cue.base_size = *sz;
                                    for tk in &mut cue.tokens {
                                        tk.font = Some((*fid).into());
                                        tk.size = Some(*sz);
                                        tk.color = Some((*col).into());
                                        tk.glow_color = Some((*glow).into());
                                        tk.glow_radius = Some(14.0);
                                    }
                                    let cid = cue.id.clone();
                                    let mut st = self.store.lock().unwrap();
                                    st.snapshot_undo();
                                    st.project.lyrics_track.push(cue);
                                    st.persist();
                                    drop(st);
                                    self.select_item(TrackKind::Lyrics, cid);
                                }
                                if i % 2 == 1 { ui.end_row(); }
                            }
                        });

                        hairline_sep(ui);
                        ui.label(RichText::new(format!("Kho Font SVN ({})", self.fonts.svn.len())).size(11.0).color(TEXT_SEC));
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.svn_query)
                                .hint_text("Tìm font Việt hóa...")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(4.0);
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
                                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
                                let p = ui.painter_at(r);
                                if resp.hovered() {
                                    p.rect_filled(r, Rounding::same(4.0), BG_HOVER);
                                    p.text(Pos2::new(r.max.x - 6.0, r.center().y), Align2::RIGHT_CENTER, "Dùng", FontId::proportional(10.5), ACCENT);
                                }
                                p.text(Pos2::new(r.min.x + 6.0, r.center().y), Align2::LEFT_CENTER, &lbl, FontId::proportional(11.5), TEXT_PRI);
                                if resp.clicked() {
                                    let mut st = self.store.lock().unwrap();
                                    if let Some(Selection { track: TrackKind::Lyrics, ref id }) = self.selected {
                                        st.snapshot_undo();
                                        if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == *id) {
                                            if let Some(wi) = self.active_word_idx {
                                                if let Some(tk) = c.tokens.get_mut(wi) { tk.font = Some(fid.clone()); }
                                            } else {
                                                c.base_font = fid.clone();
                                                for tk in &mut c.tokens { tk.font = Some(fid.clone()); }
                                            }
                                        }
                                        st.persist();
                                        st.set_toast(format!("Font: {}", lbl), false);
                                    } else {
                                        let mut cue = make_simple_cue(self.playhead, 2.0, lbl.trim_start_matches("SVN-"));
                                        cue.base_font = fid.clone();
                                        for tk in &mut cue.tokens { tk.font = Some(fid.clone()); }
                                        let cid = cue.id.clone();
                                        st.snapshot_undo();
                                        st.project.lyrics_track.push(cue);
                                        st.persist();
                                        drop(st);
                                        self.select_item(TrackKind::Lyrics, cid);
                                    }
                                }
                            }
                        });
                    }
                    LeftTab::Effects => {
                        let presets = [
                            ("Đêm Moody", Color32::from_rgb(38, 32, 26), -0.06, 1.08, 0.92, 0.85, 0.0),
                            ("Tối sâu nổi chữ", Color32::from_rgb(20, 22, 30), -0.22, 1.15, 0.85, 1.0, 0.0),
                            ("Cổ điển ấm", Color32::from_rgb(64, 46, 30), -0.04, 1.12, 1.18, 0.9, 0.0),
                            ("Đen trắng", Color32::from_rgb(42, 42, 46), -0.08, 1.25, 0.0, 0.95, 0.0),
                            ("Mờ hậu cảnh", Color32::from_rgb(24, 42, 50), -0.10, 1.05, 0.90, 0.7, 6.0),
                        ];
                        let card_w = ((ui.available_width() - 10.0) * 0.5).max(96.0);
                        egui::Grid::new("fx_grid").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                            for (i, (name, swatch, br, ct, sat, vig, blur)) in presets.iter().enumerate() {
                                let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, 52.0), Sense::click());
                                let p = ui.painter_at(r);
                                p.rect_filled(r, Rounding::same(6.0), *swatch);
                                p.rect_stroke(r, Rounding::same(6.0), Stroke::new(1.0_f32, if resp.hovered() { ACCENT } else { BORDER_SUBTLE }));
                                p.text(r.center(), Align2::CENTER_CENTER, *name, FontId::proportional(11.0), TEXT_PRI);
                                if resp.clicked() {
                                    let mut st = self.store.lock().unwrap();
                                    if let Some(Selection { track: TrackKind::Video, ref id }) = self.selected {
                                        st.snapshot_undo();
                                        if let Some(v) = st.project.video_track.iter_mut().find(|x| x.id == *id) {
                                            v.brightness = *br; v.contrast = *ct; v.saturation = *sat; v.vignette = *vig; v.blur = *blur;
                                        }
                                        st.persist();
                                        st.set_toast(format!("Màu: {}", name), false);
                                    } else {
                                        st.set_toast("Chọn 1 clip Video trên timeline trước", false);
                                    }
                                }
                                if i % 2 == 1 { ui.end_row(); }
                            }
                        });
                    }
                }
            });
    }

    // ---------- 3. Uncluttered Right Inspector (Word-Chip Focus + Collapsible Sections) ----------
    fn ui_right_inspector(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("right_inspector")
            .default_width(290.0)
            .min_width(250.0)
            .max_width(370.0)
            .frame(egui::Frame::none().fill(BG_PANEL).inner_margin(egui::Margin::same(14.0)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                let Some(sel) = self.selected.clone() else {
                    ui.label(RichText::new("Chi tiết").size(12.5).strong().color(TEXT_PRI));
                    hairline_sep(ui);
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
                    return;
                };

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
                    let tabs: &[(InspTab, &str)] = match sel.track {
                        TrackKind::Lyrics => &[(InspTab::Main, "Văn bản"), (InspTab::Anim, "Hoạt ảnh"), (InspTab::Keyframe, "Biến đổi")],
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
                                    // Scope selector chips: [Cả câu] or individual word pills — ZERO multi-card clutter!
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
                                            cue.tokens.push(default_token("từ", 0.0));
                                            self.active_word_idx = Some(cue.tokens.len() - 1);
                                            changed = true;
                                        }
                                    });
                                    ui.add_space(8.0);

                                    if let Some(wi) = self.active_word_idx {
                                        // --- Focused Single-Word Styling ---
                                        let mut remove_word = false;
                                        let can_delete_word = cue.tokens.len() > 1;
                                        if let Some(tk) = cue.tokens.get_mut(wi) {
                                            ui.horizontal(|ui| {
                                                changed |= ui.add(egui::TextEdit::singleline(&mut tk.text).desired_width(ui.available_width() - 78.0)).changed();
                                                changed |= ui.add(egui::DragValue::new(&mut tk.appear_offset).speed(0.05).range(0.0..=30.0).prefix("+").suffix("s")).on_hover_text("Trễ xuất hiện").changed();
                                                if can_delete_word && ui.small_button("×").on_hover_text("Xóa từ này").clicked() {
                                                    remove_word = true;
                                                }
                                            });
                                            ui.add_space(6.0);

                                            let cur_fid = tk.font.clone().unwrap_or_else(|| cue.base_font.clone());
                                            if let Some(new_f) = font_picker_combo(ui, "word_font", &cur_fid, &mut self.font_filter, &self.fonts) {
                                                tk.font = Some(new_f);
                                                changed = true;
                                            }
                                            ui.add_space(6.0);

                                            let mut sz = tk.size.unwrap_or(cue.base_size);
                                            if ui.add(egui::Slider::new(&mut sz, 14.0..=220.0).text("Cỡ chữ")).changed() {
                                                tk.size = Some(sz);
                                                changed = true;
                                            }
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                if style_toggle(ui, "B", tk.bold) { tk.bold = !tk.bold; changed = true; }
                                                if style_toggle(ui, "I", tk.italic) { tk.italic = !tk.italic; changed = true; }
                                                if style_toggle(ui, "U", tk.underline) { tk.underline = !tk.underline; changed = true; }
                                                if style_toggle(ui, "AA", tk.uppercase) { tk.uppercase = !tk.uppercase; changed = true; }
                                                ui.add_space(6.0);
                                                let mut rgb = parse_hex_color(tk.color.as_deref().unwrap_or("#ffffff"));
                                                if ui.color_edit_button_srgb(&mut rgb).on_hover_text("Màu chữ").changed() {
                                                    tk.color = Some(to_hex_color(rgb));
                                                    changed = true;
                                                }
                                            });

                                            ui.add_space(6.0);
                                            egui::CollapsingHeader::new(RichText::new("Viền & Phát sáng").size(11.5).color(TEXT_SEC))
                                                .default_open(false)
                                                .show(ui, |ui| {
                                                    let mut gr = tk.glow_radius.unwrap_or(10.0);
                                                    ui.horizontal(|ui| {
                                                        if ui.add(egui::Slider::new(&mut gr, 0.0..=32.0).text("Phát sáng")).changed() { tk.glow_radius = Some(gr); changed = true; }
                                                        let mut grgb = parse_hex_color(tk.glow_color.as_deref().unwrap_or("#ffffff"));
                                                        if ui.color_edit_button_srgb(&mut grgb).changed() { tk.glow_color = Some(to_hex_color(grgb)); changed = true; }
                                                    });
                                                    let mut sw = tk.stroke_width.unwrap_or(0.0);
                                                    ui.horizontal(|ui| {
                                                        if ui.add(egui::Slider::new(&mut sw, 0.0..=8.0).text("Viền")).changed() { tk.stroke_width = Some(sw); changed = true; }
                                                        let mut sc = parse_hex_color(tk.stroke_color.as_deref().unwrap_or("#000000"));
                                                        if ui.color_edit_button_srgb(&mut sc).changed() { tk.stroke_color = Some(to_hex_color(sc)); changed = true; }
                                                    });
                                                    let mut ls = tk.letter_spacing.unwrap_or(0.0);
                                                    if ui.add(egui::Slider::new(&mut ls, -4.0..=24.0).text("Giãn chữ")).changed() { tk.letter_spacing = Some(ls); changed = true; }
                                                });
                                        }
                                        if remove_word {
                                            cue.tokens.remove(wi);
                                            self.active_word_idx = None;
                                            changed = true;
                                        }
                                    } else {
                                        // --- Clean Whole-Line CapCut Editor ---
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
                                        ui.add_space(8.0);

                                        let cur_fid = cue.tokens.first().and_then(|t| t.font.clone()).unwrap_or_else(|| cue.base_font.clone());
                                        if let Some(new_f) = font_picker_combo(ui, "line_font", &cur_fid, &mut self.font_filter, &self.fonts) {
                                            cue.base_font = new_f.clone();
                                            for tk in &mut cue.tokens { tk.font = Some(new_f.clone()); }
                                            changed = true;
                                        }
                                        ui.add_space(6.0);

                                        let mut sz = cue.tokens.first().and_then(|t| t.size).unwrap_or(cue.base_size);
                                        if ui.add(egui::Slider::new(&mut sz, 14.0..=220.0).text("Cỡ chữ")).changed() {
                                            cue.base_size = sz;
                                            for tk in &mut cue.tokens { tk.size = Some(sz); }
                                            changed = true;
                                        }
                                        ui.add_space(4.0);

                                        let b0 = cue.tokens.first().map(|t| t.bold).unwrap_or(false);
                                        let i0 = cue.tokens.first().map(|t| t.italic).unwrap_or(false);
                                        let u0 = cue.tokens.first().map(|t| t.underline).unwrap_or(false);
                                        let a0 = cue.tokens.first().map(|t| t.uppercase).unwrap_or(false);
                                        let mut rgb = parse_hex_color(cue.tokens.first().and_then(|t| t.color.as_deref()).unwrap_or("#ffffff"));
                                        ui.horizontal(|ui| {
                                            if style_toggle(ui, "B", b0) { for tk in &mut cue.tokens { tk.bold = !b0; } changed = true; }
                                            if style_toggle(ui, "I", i0) { for tk in &mut cue.tokens { tk.italic = !i0; } changed = true; }
                                            if style_toggle(ui, "U", u0) { for tk in &mut cue.tokens { tk.underline = !u0; } changed = true; }
                                            if style_toggle(ui, "AA", a0) { for tk in &mut cue.tokens { tk.uppercase = !a0; } changed = true; }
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
                                                let mut grgb = parse_hex_color(cue.tokens.first().and_then(|t| t.glow_color.as_deref()).unwrap_or("#ffffff"));
                                                ui.horizontal(|ui| {
                                                    if ui.add(egui::Slider::new(&mut gr, 0.0..=32.0).text("Phát sáng")).changed() {
                                                        for tk in &mut cue.tokens { tk.glow_radius = Some(gr); }
                                                        changed = true;
                                                    }
                                                    if ui.color_edit_button_srgb(&mut grgb).changed() {
                                                        let hx = to_hex_color(grgb);
                                                        for tk in &mut cue.tokens { tk.glow_color = Some(hx.clone()); }
                                                        changed = true;
                                                    }
                                                });
                                                let mut sw = cue.tokens.first().and_then(|t| t.stroke_width).unwrap_or(0.0);
                                                let mut sc = parse_hex_color(cue.tokens.first().and_then(|t| t.stroke_color.as_deref()).unwrap_or("#000000"));
                                                ui.horizontal(|ui| {
                                                    if ui.add(egui::Slider::new(&mut sw, 0.0..=8.0).text("Viền")).changed() {
                                                        for tk in &mut cue.tokens { tk.stroke_width = Some(sw); }
                                                        changed = true;
                                                    }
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
                                            ui.horizontal(|ui| {
                                                changed |= ui.add(egui::Slider::new(&mut cue.plate_opacity, 0.0..=1.0).step_by(0.05).text("Độ mờ nền")).changed();
                                                let mut pc = parse_hex_color(&cue.plate_color);
                                                if ui.color_edit_button_srgb(&mut pc).changed() { cue.plate_color = to_hex_color(pc); changed = true; }
                                            });
                                            if cue.plate_opacity > 0.01 {
                                                changed |= ui.add(egui::Slider::new(&mut cue.plate_radius, 0.0..=32.0).text("Bo góc")).changed();
                                            }
                                            ui.add_space(4.0);
                                            let mut ov_txt = cue.overlay_text.clone().unwrap_or_default();
                                            if ui.add(egui::TextEdit::singleline(&mut ov_txt).hint_text("Chữ thư pháp chìm phía sau...").desired_width(f32::INFINITY)).changed() {
                                                cue.overlay_text = if ov_txt.is_empty() { None } else { Some(ov_txt) };
                                                changed = true;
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
                                changed |= ui.add(egui::Slider::new(&mut clip.speed, 0.25..=4.0).text("Tốc độ (x)")).changed();
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    if style_toggle(ui, "Lật ngang", clip.flip_h) { clip.flip_h = !clip.flip_h; changed = true; }
                                    if style_toggle(ui, "Lật dọc", clip.flip_v) { clip.flip_v = !clip.flip_v; changed = true; }
                                    if style_toggle(ui, "Tua ngược", clip.reverse) { clip.reverse = !clip.reverse; changed = true; }
                                });
                                ui.add_space(6.0);
                                egui::CollapsingHeader::new(RichText::new("Hòa trộn & Chuyển cảnh").size(11.5).color(TEXT_SEC))
                                    .default_open(false)
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("Chuyển vào").size(11.0).color(TEXT_SEC));
                                            egui::ComboBox::from_id_salt("v_tr").selected_text(&clip.transition_in).show_ui(ui, |ui| {
                                                for opt in ["none", "flash", "fade"] {
                                                    if ui.selectable_label(clip.transition_in == opt, opt).clicked() { clip.transition_in = opt.into(); changed = true; }
                                                }
                                            });
                                        });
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
                                changed |= ui.add(egui::Slider::new(&mut clip.brightness, -0.6..=0.6).text("Độ sáng")).changed();
                                changed |= ui.add(egui::Slider::new(&mut clip.contrast, 0.4..=2.0).text("Tương phản")).changed();
                                changed |= ui.add(egui::Slider::new(&mut clip.saturation, 0.0..=2.0).text("Bão hòa")).changed();
                                changed |= ui.add(egui::Slider::new(&mut clip.vignette, 0.0..=1.2).text("Viền tối")).changed();
                                changed |= ui.add(egui::Slider::new(&mut clip.blur, 0.0..=16.0).text("Làm mờ")).changed();
                                changed |= ui.add(egui::Slider::new(&mut clip.rgb_glitch, 0.0..=18.0).text("Lệch RGB")).changed();
                            }
                        }
                        TrackKind::Audio => {
                            let Some(clip) = st.project.audio_track.iter_mut().find(|c| c.id == sel.id) else { return; };
                            changed |= ui.add(egui::Slider::new(&mut clip.volume, 0.0..=2.0).text("Âm lượng")).changed();
                            changed |= ui.add(egui::Slider::new(&mut clip.fade_in, 0.0..=5.0).text("Rõ dần (s)")).changed();
                            changed |= ui.add(egui::Slider::new(&mut clip.fade_out, 0.0..=5.0).text("Mờ dần (s)")).changed();
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Hiệu ứng").size(11.0).color(TEXT_SEC));
                                egui::ComboBox::from_id_salt("a_fx").selected_text(&clip.audio_fx).width(150.0).show_ui(ui, |ui| {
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

                    if changed { st.persist(); }
                });
            });
    }

    // ---------- 4. Clean Non-Overlapping Timeline ----------
    fn ui_timeline(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("timeline")
            .default_height(235.0)
            .min_height(175.0)
            .max_height(390.0)
            .resizable(true)
            .frame(egui::Frame::none().fill(BG_PANEL).inner_margin(egui::Margin::symmetric(10.0, 6.0)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                // Pure Icon Toolbar (no clunky text pills!)
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if icon_btn(ui, Icon::Split, false, "Tách đoạn (Ctrl+B / S)").clicked() { self.action_split(); }
                    if icon_btn(ui, Icon::Duplicate, false, "Nhân đôi (Ctrl+D)").clicked() { self.action_duplicate(); }
                    if icon_btn(ui, Icon::Freeze, false, "Đóng băng khung hình 2s").clicked() { self.action_freeze(); }
                    if icon_btn(ui, Icon::Trash, false, "Xóa đoạn đang chọn (Delete)").clicked() { self.action_delete(); }
                    ui.add_space(4.0);
                    v_divider(ui);
                    ui.add_space(4.0);
                    if icon_btn(ui, Icon::Diamond, false, "Đặt mốc Keyframe tại đầu phát (K)").clicked() {
                        self.action_add_keyframe();
                    }
                    if icon_btn(ui, Icon::TextT, false, "Thêm câu văn bản mới tại đầu phát").clicked() {
                        let cue = make_simple_cue(self.playhead, 2.0, "Văn bản mới");
                        let cid = cue.id.clone();
                        let mut st = self.store.lock().unwrap();
                        st.snapshot_undo();
                        st.project.lyrics_track.push(cue);
                        st.persist();
                        drop(st);
                        self.select_item(TrackKind::Lyrics, cid);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().slider_width = 92.0;
                        ui.add(egui::Slider::new(&mut self.px_per_sec, 28.0..=180.0).show_value(false)).on_hover_text("Thu phóng dòng thời gian");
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
                let lane_h = 34.0_f32;
                let lane_gap = 4.0_f32;

                let lyrics_layers = proj.lyrics_track.iter().map(|c| c.layer).max().unwrap_or(0) + 1;
                let video_layers = proj.video_track.iter().map(|c| c.layer).max().unwrap_or(0) + 1;
                let audio_layers = proj.audio_track.iter().map(|c| c.layer).max().unwrap_or(0) + 1;

                let dragging_track = match &self.drag {
                    Some(DragMode::Move { track, start_mouse, .. }) if self.multi_layer => {
                        let ptr_y = ctx.input(|i| i.pointer.hover_pos().map(|p| p.y)).unwrap_or(start_mouse.y);
                        if (ptr_y - start_mouse.y).abs() > 14.0 { Some(*track) } else { None }
                    }
                    _ => None,
                };

                let mut rows: Vec<(TrackKind, usize, bool)> = Vec::new();
                if dragging_track == Some(TrackKind::Lyrics) { rows.push((TrackKind::Lyrics, lyrics_layers, true)); }
                for l in (0..lyrics_layers).rev() { rows.push((TrackKind::Lyrics, l, false)); }
                for l in (0..video_layers).rev() { rows.push((TrackKind::Video, l, false)); }
                if dragging_track == Some(TrackKind::Video) { rows.push((TrackKind::Video, video_layers, true)); }
                for l in 0..audio_layers { rows.push((TrackKind::Audio, l, false)); }
                if dragging_track == Some(TrackKind::Audio) { rows.push((TrackKind::Audio, audio_layers, true)); }

                let timeline_w = ((total_dur as f32 + 4.0) * px).max(ui.available_width() - rail_w - 8.0);
                let total_h = ruler_h + rows.len() as f32 * (lane_h + lane_gap) + 8.0;

                egui::ScrollArea::both().show(ui, |ui| {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(rail_w + timeline_w, total_h), Sense::click_and_drag());
                    let painter = ui.painter_at(rect);
                    let track_left = rect.min.x + rail_w;

                    let ruler_rect = Rect::from_min_size(Pos2::new(track_left, rect.min.y), Vec2::new(timeline_w, ruler_h));
                    painter.rect_filled(ruler_rect, 0.0, Color32::from_rgb(15, 15, 18));
                    painter.line_segment([Pos2::new(track_left, ruler_rect.max.y), Pos2::new(rect.max.x, ruler_rect.max.y)], Stroke::new(1.0_f32, BORDER_SUBTLE));

                    let step_sec = if px >= 90.0 { 1 } else if px >= 48.0 { 2 } else { 5 };
                    let max_sec = (total_dur.ceil() as i32) + 4;
                    for s in 0..=max_sec {
                        let x = track_left + s as f32 * px;
                        let major = s % step_sec == 0;
                        let th = if major { 7.0 } else { 3.5 };
                        painter.line_segment([Pos2::new(x, ruler_rect.max.y - th), Pos2::new(x, ruler_rect.max.y)], Stroke::new(1.0_f32, Color32::from_rgb(62, 62, 72)));
                        if major {
                            painter.text(Pos2::new(x + 4.0, ruler_rect.min.y + 2.0), Align2::LEFT_TOP, format!("{:02}:{:02}", s / 60, s % 60), FontId::proportional(9.5), TEXT_MUT);
                        }
                    }

                    let mut lane_rects: Vec<(TrackKind, usize, Rect)> = Vec::new();
                    let mut rail_toggle_hits: Vec<(TrackKind, Rect)> = Vec::new();
                    for (ri, &(trk, layer, is_ghost)) in rows.iter().enumerate() {
                        let y = rect.min.y + ruler_h + 4.0 + ri as f32 * (lane_h + lane_gap);
                        let r_rail = Rect::from_min_size(Pos2::new(rect.min.x, y), Vec2::new(rail_w - 6.0, lane_h));
                        let r_lane = Rect::from_min_size(Pos2::new(track_left, y), Vec2::new(timeline_w, lane_h));
                        lane_rects.push((trk, layer, r_lane));

                        let (prefix, badge_col) = match trk {
                            TrackKind::Lyrics => ("T", Color32::from_rgb(206, 122, 68)),
                            TrackKind::Video => ("V", Color32::from_rgb(46, 174, 190)),
                            TrackKind::Audio => ("A", Color32::from_rgb(86, 144, 228)),
                        };
                        painter.rect_filled(r_rail, Rounding::same(4.0), if is_ghost { ACCENT_DIM } else { Color32::from_rgb(23, 23, 27) });
                        painter.text(Pos2::new(r_rail.min.x + 13.0, r_rail.center().y), Align2::CENTER_CENTER, format!("{}{}", prefix, layer + 1), FontId::proportional(10.5), badge_col);

                        if !is_ghost && layer == 0 {
                            let icon_r = Rect::from_center_size(Pos2::new(r_rail.max.x - 13.0, r_rail.center().y), Vec2::splat(16.0));
                            let (ic, ic_col) = match trk {
                                TrackKind::Lyrics => if self.hidden_lyrics { (Icon::EyeOff, TEXT_MUT) } else { (Icon::Eye, TEXT_MUT) },
                                TrackKind::Video => if self.hidden_video { (Icon::EyeOff, TEXT_MUT) } else { (Icon::Eye, TEXT_MUT) },
                                TrackKind::Audio => if self.muted_audio { (Icon::SoundOff, Color32::from_rgb(225, 95, 95)) } else { (Icon::SoundOn, TEXT_MUT) },
                            };
                            draw_icon(&painter, ic, icon_r.center(), 10.5, ic_col);
                            rail_toggle_hits.push((trk, icon_r));
                        }

                        painter.rect_filled(r_lane, Rounding::same(4.0), if is_ghost { Color32::from_rgba_unmultiplied(0, 199, 206, 18) } else { Color32::from_rgb(14, 14, 17) });
                        if is_ghost {
                            painter.rect_stroke(r_lane, Rounding::same(4.0), Stroke::new(1.0_f32, ACCENT));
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
                                    painter.rect_filled(cr, Rounding::same(4.0), Color32::from_rgb(96, 48, 32));
                                    painter.rect_stroke(cr, Rounding::same(4.0), Stroke::new(if is_sel { 1.5_f32 } else { 1.0_f32 }, if is_sel { Color32::WHITE } else { Color32::from_rgb(128, 66, 44) }));
                                    if cr.width() > 26.0 {
                                        let cp = ui.painter_at(cr.shrink2(Vec2::new(5.0, 2.0)));
                                        cp.text(Pos2::new(cr.min.x + 6.0, cr.center().y), Align2::LEFT_CENTER, &c.label, FontId::proportional(10.8), TEXT_PRI);
                                    }

                                    let mut kfs = Vec::new();
                                    for (ki, kf) in c.keyframes.iter().enumerate() {
                                        let kx = cr.min.x + (clamp_f64(kf.time / c.duration.max(0.01), 0.0, 1.0) as f32) * cr.width();
                                        let kp = Pos2::new(kx, cr.max.y - 5.0);
                                        if is_sel {
                                            draw_diamond(&painter, kp, 4.0, ACCENT);
                                        } else {
                                            painter.circle_filled(kp, 2.0, Color32::from_rgba_unmultiplied(0, 199, 206, 150));
                                        }
                                        kfs.push((ki, kp));
                                    }
                                    hits.push(HitClip { track: TrackKind::Lyrics, id: c.id.clone(), rect: cr, kfs });
                                }
                            }
                            TrackKind::Video => {
                                for c in proj.video_track.iter().filter(|x| x.layer == layer) {
                                    let cr = Rect::from_min_size(Pos2::new(track_left + c.start as f32 * px, lrect.min.y + 2.0), Vec2::new((c.duration as f32 * px).max(14.0), lane_h - 4.0));
                                    let is_sel = self.selected.as_ref().map(|s| s.id == c.id).unwrap_or(false);
                                    let fill = if c.freeze { Color32::from_rgb(28, 56, 94) } else { Color32::from_rgb(20, 62, 72) };
                                    painter.rect_filled(cr, Rounding::same(4.0), fill);
                                    painter.rect_stroke(cr, Rounding::same(4.0), Stroke::new(if is_sel { 1.5_f32 } else { 1.0_f32 }, if is_sel { Color32::WHITE } else { Color32::from_rgb(34, 102, 118) }));
                                    if cr.width() > 26.0 {
                                        let cp = ui.painter_at(cr.shrink2(Vec2::new(5.0, 2.0)));
                                        cp.text(Pos2::new(cr.min.x + 6.0, cr.center().y), Align2::LEFT_CENTER, &c.label, FontId::proportional(10.8), TEXT_PRI);
                                    }

                                    let mut kfs = Vec::new();
                                    for (ki, kf) in c.keyframes.iter().enumerate() {
                                        let kx = cr.min.x + (clamp_f64(kf.time / c.duration.max(0.01), 0.0, 1.0) as f32) * cr.width();
                                        let kp = Pos2::new(kx, cr.max.y - 5.0);
                                        if is_sel {
                                            draw_diamond(&painter, kp, 4.0, ACCENT);
                                        } else {
                                            painter.circle_filled(kp, 2.0, Color32::from_rgba_unmultiplied(0, 199, 206, 150));
                                        }
                                        kfs.push((ki, kp));
                                    }
                                    hits.push(HitClip { track: TrackKind::Video, id: c.id.clone(), rect: cr, kfs });
                                }
                            }
                            TrackKind::Audio => {
                                for c in proj.audio_track.iter().filter(|x| x.layer == layer) {
                                    let cr = Rect::from_min_size(Pos2::new(track_left + c.start as f32 * px, lrect.min.y + 2.0), Vec2::new((c.duration as f32 * px).max(14.0), lane_h - 4.0));
                                    let is_sel = self.selected.as_ref().map(|s| s.id == c.id).unwrap_or(false);
                                    painter.rect_filled(cr, Rounding::same(4.0), Color32::from_rgb(22, 44, 76));
                                    painter.rect_stroke(cr, Rounding::same(4.0), Stroke::new(if is_sel { 1.5_f32 } else { 1.0_f32 }, if is_sel { Color32::WHITE } else { Color32::from_rgb(46, 88, 146) }));

                                    let cp = ui.painter_at(cr.shrink(2.0));
                                    if let Some(peaks) = self.audio.get_peaks(&c.media_id) {
                                        let bars = ((cr.width() / 4.2) as usize).clamp(16, 280);
                                        let bar_w = cr.width() / bars as f32;
                                        for b in 0..bars {
                                            let pi = ((b * peaks.len()) / bars).min(peaks.len().saturating_sub(1));
                                            let bh = peaks[pi] * (cr.height() - 8.0);
                                            let bx = cr.min.x + b as f32 * bar_w;
                                            let br = Rect::from_min_size(Pos2::new(bx, cr.max.y - 2.0 - bh), Vec2::new((bar_w - 1.2).max(1.4), bh));
                                            cp.rect_filled(br, 1.0, Color32::from_rgba_unmultiplied(88, 190, 238, 115));
                                        }
                                    }
                                    if cr.width() > 36.0 {
                                        cp.text(Pos2::new(cr.min.x + 6.0, cr.min.y + 2.0), Align2::LEFT_TOP, &c.label, FontId::proportional(10.2), TEXT_PRI);
                                    }
                                    hits.push(HitClip { track: TrackKind::Audio, id: c.id.clone(), rect: cr, kfs: vec![] });
                                }
                            }
                        }
                    }

                    if let Some(st_t) = self.snap_guide_t {
                        let gx = track_left + st_t as f32 * px;
                        painter.line_segment([Pos2::new(gx, rect.min.y), Pos2::new(gx, rect.max.y)], Stroke::new(1.4_f32, ACCENT));
                    }

                    // Clean CapCut Playhead
                    let ph_x = track_left + self.playhead as f32 * px;
                    painter.line_segment([Pos2::new(ph_x, rect.min.y + 9.0), Pos2::new(ph_x, rect.max.y)], Stroke::new(1.4_f32, Color32::WHITE));
                    let shield = vec![
                        Pos2::new(ph_x - 5.0, rect.min.y + 1.0),
                        Pos2::new(ph_x + 5.0, rect.min.y + 1.0),
                        Pos2::new(ph_x + 5.0, rect.min.y + 8.0),
                        Pos2::new(ph_x, rect.min.y + 13.0),
                        Pos2::new(ph_x - 5.0, rect.min.y + 8.0),
                    ];
                    painter.add(egui::Shape::convex_polygon(shield, Color32::WHITE, Stroke::NONE));

                    // Pointer Interactions
                    let ptr_down = ctx.input(|i| i.pointer.primary_pressed());
                    let ptr_held = ctx.input(|i| i.pointer.primary_down());
                    let ptr_up = ctx.input(|i| i.pointer.primary_released());
                    let ptr_pos = ctx.input(|i| i.pointer.interact_pos());

                    if ptr_down {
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
                            if self.drag.is_none() && (resp.dragged() || ruler_rect.contains(pos)) && pos.x >= track_left && pos.y >= rect.min.y && pos.y <= ruler_rect.max.y + 12.0 {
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
                            let was_moved = match dm {
                                DragMode::Move { moved, .. } | DragMode::TrimLeft { moved, .. } | DragMode::TrimRight { moved, .. } | DragMode::Keyframe { moved, .. } | DragMode::Canvas { moved, .. } => moved,
                            };
                            if was_moved { self.store.lock().unwrap().persist(); }
                        }
                    }
                });
            });
    }

    fn process_timeline_drag(&mut self, dm: &mut DragMode, pos: Pos2, px: f32, lane_rects: &[(TrackKind, usize, Rect)]) {
        match dm {
            DragMode::Move { track, id, orig_start, orig_layer, orig_starts, start_mouse, moved } => {
                let dt = ((pos.x - start_mouse.x) / px) as f64;
                if (pos.x - start_mouse.x).abs() > 2.0 || (pos.y - start_mouse.y).abs() > 6.0 { *moved = true; }
                let mut st = self.store.lock().unwrap();
                let mut new_layer = *orig_layer;
                if self.multi_layer {
                    for &(ltk, ll, lr) in lane_rects {
                        if ltk == *track && pos.y >= lr.min.y && pos.y <= lr.max.y { new_layer = ll; break; }
                    }
                }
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
                if (pos.x - *start_x).abs() > 2.0 { *moved = true; }
                let max_s = *orig_start + *orig_dur - 0.1;
                let ns = clamp_f64(*orig_start + dt, 0.0, max_s);
                let delta = ns - *orig_start;
                let mut st = self.store.lock().unwrap();
                match *track {
                    TrackKind::Lyrics => if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == *id) { c.start = (ns * 1000.0).round() / 1000.0; c.duration = ((*orig_dur - delta) * 1000.0).round() / 1000.0; }
                    TrackKind::Video => if let Some(c) = st.project.video_track.iter_mut().find(|x| x.id == *id) { c.start = (ns * 1000.0).round() / 1000.0; c.duration = ((*orig_dur - delta) * 1000.0).round() / 1000.0; c.in_point = (*orig_in + delta).max(0.0); }
                    TrackKind::Audio => if let Some(c) = st.project.audio_track.iter_mut().find(|x| x.id == *id) { c.start = (ns * 1000.0).round() / 1000.0; c.duration = ((*orig_dur - delta) * 1000.0).round() / 1000.0; c.in_point = (*orig_in + delta).max(0.0); }
                }
            }
            DragMode::TrimRight { track, id, orig_dur, orig_layer, orig_starts, start_x, moved } => {
                let dt = ((pos.x - *start_x) / px) as f64;
                if (pos.x - *start_x).abs() > 2.0 { *moved = true; }
                let nd = (*orig_dur + dt).max(0.1);
                let mut st = self.store.lock().unwrap();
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
                if (pos.x - *start_x).abs() > 2.0 { *moved = true; }
                let mut st = self.store.lock().unwrap();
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
            DragMode::Canvas { .. } => {}
        }
    }

    // ---------- 5. CapCut Center GPU Player + 100% Cinema Fullscreen Mode ----------
    fn ui_center_player(&mut self, ctx: &egui::Context) {
        let is_cinema = self.player_fullscreen;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(if is_cinema { Color32::BLACK } else { BG_APP }).inner_margin(egui::Margin::same(if is_cinema { 0.0 } else { 10.0 })))
            .show(ctx, |ui| {
                let (settings, total_dur) = {
                    let st = self.store.lock().unwrap();
                    (st.project.settings.clone(), st.total_duration())
                };

                if is_cinema {
                    // --- 100% Fullscreen Cinema Preview ---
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

                    // Click video surface to play/pause, double-click to exit fullscreen
                    let bg_resp = ui.interact(full_rect, ui.id().with("cinema_click"), Sense::click());
                    if bg_resp.double_clicked() {
                        self.toggle_player_fullscreen(ctx);
                    } else if bg_resp.clicked() {
                        let ptr_y = ctx.input(|i| i.pointer.interact_pos().map(|pt| pt.y)).unwrap_or(0.0);
                        if ptr_y < full_rect.max.y - 68.0 {
                            self.set_playing(!self.playing);
                        }
                    }

                    // Show sleek floating bottom HUD when paused or cursor near bottom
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
                                    .fill(Color32::from_rgba_unmultiplied(18, 18, 22, 220))
                                    .rounding(Rounding::same(10.0))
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
                                            ui.painter().rect_filled(track_r, Rounding::same(2.0), Color32::from_rgb(56, 56, 66));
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

                // --- Normal Editing Center Player ---
                let avail = ui.available_size() - Vec2::new(0.0, 34.0);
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
                painter.rect_filled(canvas_rect, 2.0, Color32::BLACK);

                if let Some(ref tex) = self.preview_tex {
                    painter.image(tex.id(), canvas_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                painter.rect_stroke(canvas_rect, 2.0, Stroke::new(1.0_f32, BORDER_SUBTLE));

                let sx = disp_w / (settings.width.min(960) as f32);
                let sy = disp_h / (settings.height.min(720) as f32);
                if let Some((cx, cy, bw, bh)) = self.last_selected_box {
                    let pad_x = 16.0 * sx;
                    let pad_y = 10.0 * sy;
                    let br = Rect::from_center_size(
                        Pos2::new(canvas_rect.min.x + cx * sx, canvas_rect.min.y + cy * sy),
                        Vec2::new(bw * sx + pad_x * 2.0, bh * sy + pad_y * 2.0),
                    );
                    painter.rect_stroke(br, 0.0, Stroke::new(1.3_f32, ACCENT));
                    for corner in [br.left_top(), br.right_top(), br.left_bottom(), br.right_bottom()] {
                        let hr = Rect::from_center_size(corner, Vec2::splat(6.0));
                        painter.rect_filled(hr, 1.0, Color32::WHITE);
                        painter.rect_stroke(hr, 1.0, Stroke::new(1.0_f32, ACCENT));
                    }
                }

                // Direct Canvas Drag + Double-click for Cinema Fullscreen
                let resp = ui.interact(canvas_rect, ui.id().with("gpu_canvas_drag"), Sense::click_and_drag());
                if resp.double_clicked() {
                    self.toggle_player_fullscreen(ctx);
                }
                if resp.drag_started() {
                    if let (Some(sel), Some(pos)) = (self.selected.clone(), resp.interact_pointer_pos()) {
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
                if resp.dragged() {
                    if let (Some(DragMode::Canvas { track, ref id, start_x_val, start_y_val, start_mouse, ref mut guide_x, ref mut guide_y, ref mut cur_x, ref mut cur_y, ref mut moved }), Some(pos)) = (&mut self.drag, resp.interact_pointer_pos()) {
                        let dx = ((pos.x - start_mouse.x) / sx) as f64;
                        let dy = ((pos.y - start_mouse.y) / sy) as f64;
                        if dx.abs() > 1.0 || dy.abs() > 1.0 { *moved = true; }
                        let mut nx = (*start_x_val + dx).round();
                        let mut ny = (*start_y_val + dy).round();
                        *guide_x = None;
                        *guide_y = None;
                        let third_y = (settings.height.min(720) as f64 * 0.24).round();
                        if nx.abs() <= 12.0 { nx = 0.0; *guide_x = Some(canvas_rect.center().x); }
                        if ny.abs() <= 12.0 { ny = 0.0; *guide_y = Some(canvas_rect.center().y); }
                        else if (ny - third_y).abs() <= 10.0 { ny = third_y; *guide_y = Some(canvas_rect.center().y + third_y as f32 * sy); }
                        else if (ny + third_y).abs() <= 10.0 { ny = -third_y; *guide_y = Some(canvas_rect.center().y - third_y as f32 * sy); }
                        *cur_x = nx;
                        *cur_y = ny;

                        let mut st = self.store.lock().unwrap();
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
                    painter.rect_filled(pill, Rounding::same(4.0), Color32::from_rgba_unmultiplied(12, 12, 16, 230));
                    painter.rect_stroke(pill, Rounding::same(4.0), Stroke::new(1.0_f32, ACCENT));
                    painter.text(pill.center(), Align2::CENTER_CENTER, format!("X: {}  Y: {}", *cur_x as i32, *cur_y as i32), FontId::proportional(10.5), TEXT_PRI);
                }

                // Transport Bar (Timecode left · Play controls center · Aspect + Fullscreen right)
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(fmt_tc(self.playhead, settings.fps)).color(ACCENT).monospace().size(11.5));
                    ui.label(RichText::new(format!("/ {}", fmt_tc(total_dur, settings.fps))).color(TEXT_MUT).monospace().size(11.5));

                    ui.add_space(((ui.available_width() - 240.0) * 0.5).max(8.0));
                    if icon_btn(ui, Icon::JumpStart, false, "Về đầu (00:00)").clicked() { self.seek_to(0.0); }
                    if icon_btn(ui, Icon::PrevFrame, false, "Lùi 1 khung (←)").clicked() { self.seek_to(self.playhead - 1.0 / settings.fps.max(1) as f64); }
                    if icon_btn(ui, if self.playing { Icon::Pause } else { Icon::Play }, self.playing, "Phát / Tạm dừng (Space)").clicked() {
                        self.set_playing(!self.playing);
                    }
                    if icon_btn(ui, Icon::NextFrame, false, "Tiến 1 khung (→)").clicked() { self.seek_to(self.playhead + 1.0 / settings.fps.max(1) as f64); }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn(ui, Icon::Fullscreen, false, "Xem trình phát toàn màn hình (F / nháy đúp video)").clicked() {
                            self.toggle_player_fullscreen(ctx);
                        }
                        ui.add_space(4.0);
                        let cur_asp = settings.aspect.clone();
                        egui::ComboBox::from_id_salt("asp_sel")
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
            let est_mb = (total_dur * (self.exp_bitrate as f64 + 0.192) / 8.0).max(0.1);

            egui::Window::new("Xuất Video")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(370.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Tên file").size(11.5).color(TEXT_SEC));
                        ui.add(egui::TextEdit::singleline(&mut self.exp_name).desired_width(f32::INFINITY));
                    });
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
                    ui.add_space(3.0);
                    ui.spacing_mut().slider_width = 270.0;
                    if ui.add(egui::Slider::new(&mut self.exp_res, 480..=2160).step_by(2.0).suffix("p")).changed() {
                        self.exp_res = (self.exp_res / 2) * 2;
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
                    ui.add_space(3.0);
                    ui.add(egui::Slider::new(&mut self.exp_fps, 15..=120).suffix(" fps"));

                    hairline_sep(ui);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Tốc độ bit (Bitrate)").size(11.5).color(TEXT_SEC));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{:.0} Mbps", self.exp_bitrate)).size(11.5).color(ACCENT));
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for (val, lbl) in [(10.0_f32, "10 Mbps"), (20.0, "20 Mbps"), (50.0, "50 Mbps"), (100.0, "100 Mbps")] {
                            if style_toggle(ui, lbl, (self.exp_bitrate - val).abs() < 0.5) { self.exp_bitrate = val; }
                        }
                    });
                    ui.add_space(3.0);
                    ui.add(egui::Slider::new(&mut self.exp_bitrate, 2.0..=150.0).step_by(1.0).suffix(" Mbps"));

                    hairline_sep(ui);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Codec").size(11.5).color(TEXT_SEC));
                        if style_toggle(ui, "H.264", self.exp_codec == "h264") { self.exp_codec = "h264".into(); }
                        if style_toggle(ui, "HEVC (H.265)", self.exp_codec == "hevc") { self.exp_codec = "hevc".into(); }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("Ước tính ~{:.1} MB", est_mb)).size(11.0).color(TEXT_SEC));
                        });
                    });

                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let go = egui::Button::new(RichText::new("Xuất MP4").color(Color32::from_rgb(10, 14, 16)).strong())
                            .fill(ACCENT)
                            .stroke(Stroke::NONE)
                            .min_size(Vec2::new(86.0, 28.0));
                        if ui.add(go).clicked() {
                            let res = spawn_export_job(
                                Arc::clone(&self.store), self.builtin_fonts_dir.clone(), self.svn_fonts_dir.clone(),
                                self.exp_name.clone(), self.exp_res, self.exp_fps, self.exp_bitrate, self.exp_codec.clone(),
                                Arc::clone(&self.repaint_ctx),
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
                        if ui.add(egui::Button::new(RichText::new("Quét Album").color(Color32::from_rgb(10, 14, 16)).strong()).fill(ACCENT).stroke(Stroke::NONE)).clicked() {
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
                        if ui.add(egui::Button::new(RichText::new("Tạo").color(Color32::from_rgb(10, 14, 16)).strong()).fill(ACCENT).stroke(Stroke::NONE)).clicked() {
                            let (w, h) = aspect_dims(&self.new_proj_aspect);
                            let mut st = self.store.lock().unwrap();
                            st.snapshot_undo();
                            st.project = Project {
                                id: uid("proj"), name: self.new_proj_name.clone(),
                                settings: ProjectSettings { width: w, height: h, fps: 30, aspect: self.new_proj_aspect.clone(), codec: None },
                                media: vec![], video_track: vec![], audio_track: vec![], lyrics_track: vec![],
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

        let toast = self.store.lock().unwrap().toast.clone();
        if let Some((txt, is_mcp, ts)) = toast {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
            if now - ts < 3.0 {
                egui::Area::new(egui::Id::new("toast_overlay"))
                    .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 46.0))
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgb(25, 25, 31))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 6.0))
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
    }
}

// ---------- Searchable Font Picker + Custom Vector Primitives ----------
fn font_picker_combo(ui: &mut Ui, id_salt: &str, current_id: &str, filter: &mut String, fonts: &FontEngine) -> Option<String> {
    let mut picked = None;
    let cur_lbl = fonts
        .builtin
        .iter()
        .chain(fonts.svn.iter())
        .find(|f| f.id == current_id)
        .map(|f| f.label.as_str())
        .unwrap_or(current_id);

    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(cur_lbl)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            ui.set_min_width(220.0);
            ui.add(egui::TextEdit::singleline(filter).hint_text("Tìm nhanh font...").desired_width(f32::INFINITY));
            ui.add_space(4.0);
            let kw = filter.trim().to_lowercase();
            egui::ScrollArea::vertical().max_height(230.0).show(ui, |ui| {
                for f in &fonts.builtin {
                    if !kw.is_empty() && !f.label.to_lowercase().contains(&kw) { continue; }
                    if ui.selectable_label(current_id == f.id, &f.label).clicked() {
                        picked = Some(f.id.clone());
                    }
                }
                if !fonts.svn.is_empty() {
                    ui.separator();
                    for f in fonts.svn.iter().filter(|f| kw.is_empty() || f.label.to_lowercase().contains(&kw)).take(120) {
                        if ui.selectable_label(current_id == f.id, &f.label).clicked() {
                            picked = Some(f.id.clone());
                        }
                    }
                }
            });
        });
    picked
}

fn apply_capcut_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(6.0, 5.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.slider_width = 128.0;

    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT_PRI);
    v.panel_fill = BG_APP;
    v.window_fill = BG_PANEL;
    v.window_rounding = Rounding::same(8.0);
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.extreme_bg_color = Color32::from_rgb(14, 14, 18);
    v.faint_bg_color = BG_CARD;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    v.window_shadow = egui::epaint::Shadow::NONE;

    v.widgets.noninteractive.bg_fill = BG_PANEL;
    v.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRI);
    v.widgets.noninteractive.rounding = Rounding::same(4.0);

    v.widgets.inactive.bg_fill = BG_CTRL;
    v.widgets.inactive.weak_bg_fill = BG_CTRL;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRI);
    v.widgets.inactive.rounding = Rounding::same(5.0);

    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(68, 68, 82));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.rounding = Rounding::same(5.0);

    v.widgets.active.bg_fill = ACCENT_DIM;
    v.widgets.active.weak_bg_fill = ACCENT_DIM;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.rounding = Rounding::same(5.0);

    v.widgets.open.bg_fill = BG_HOVER;
    v.widgets.open.weak_bg_fill = BG_HOVER;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 199, 206, 55);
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
        ui.painter().line_segment([Pos2::new(r.min.x, r.max.y - 1.0), Pos2::new(r.max.x, r.max.y - 1.0)], Stroke::new(2.0_f32, ACCENT));
    }
    resp.clicked()
}

fn hairline_sep(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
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
    ui.add_space(5.0);
}

fn style_toggle(ui: &mut Ui, label: &str, active: bool) -> bool {
    let b = egui::Button::new(RichText::new(label).size(11.0).color(if active { ACCENT } else { TEXT_PRI }))
        .fill(if active { ACCENT_DIM } else { BG_CTRL })
        .stroke(Stroke::new(1.0_f32, if active { ACCENT } else { BORDER }))
        .rounding(Rounding::same(4.0));
    ui.add(b).clicked()
}

fn icon_btn(ui: &mut Ui, icon: Icon, active: bool, tip: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(26.0, 24.0), Sense::click());
    let bg = if active { ACCENT_DIM } else if resp.hovered() { BG_HOVER } else { Color32::TRANSPARENT };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(r, Rounding::same(5.0), bg);
    }
    if active {
        ui.painter().rect_stroke(r, Rounding::same(5.0), Stroke::new(1.0_f32, ACCENT));
    }
    let col = if active { ACCENT } else if resp.hovered() { Color32::WHITE } else { TEXT_SEC };
    draw_icon(ui.painter(), icon, r.center(), 12.0, col);
    resp.on_hover_text(tip)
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
            let pts = vec![Pos2::new(c.x - h * 0.45, c.y - h * 0.75), Pos2::new(c.x + h * 0.75, c.y), Pos2::new(c.x - h * 0.45, c.y + h * 0.75)];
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
            // 4 outward corners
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
            // 4 inward corners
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
                .rounding(Rounding::same(5.0))
                .min_size(Vec2::new(btn_w, 25.0));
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
            if ui.small_button(lbl).clicked() {
                upsert_kf(kfs, rel_t, cur, &ease);
                ch = true;
            }
        });
    });
    ui.add_space(4.0);

    let mut sl_ch = false;
    sl_ch |= ui.add(egui::Slider::new(&mut cur.scale, 0.2..=2.5).text("Tỷ lệ")).changed();
    sl_ch |= ui.add(egui::Slider::new(&mut cur.x, -400.0..=400.0).text("Vị trí X")).changed();
    sl_ch |= ui.add(egui::Slider::new(&mut cur.y, -300.0..=300.0).text("Vị trí Y")).changed();
    sl_ch |= ui.add(egui::Slider::new(&mut cur.rotation, -45.0..=45.0).text("Xoay")).changed();
    sl_ch |= ui.add(egui::Slider::new(&mut cur.opacity, 0.0..=1.0).text("Độ mờ")).changed();
    if is_lyric {
        sl_ch |= ui.add(egui::Slider::new(&mut cur.glow, 0.0..=2.0).text("Phát sáng")).changed();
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
                if ui.small_button(format!("{:.2}s", k.time)).clicked() { jump_to = Some(k.time); }
                if ui.small_button("×").clicked() { del_i = Some(i); }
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
