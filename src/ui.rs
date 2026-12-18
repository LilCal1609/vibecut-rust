use crate::fonts::FontEngine;
use crate::media::{
    adb_list_phone_videos, adb_pull_phone_video, apply_video_fx_rgba, probe_media, spawn_export_job,
    AudioEngine, PhoneVideo, VideoDecoder,
};
use crate::model::{
    aspect_dims, clamp_f64, default_token, eval_keyframes, make_simple_cue, parse_hex_color,
    parse_srt_or_lrc, to_hex_color, uid, AudioClip, Keyframe, Project, ProjectSettings, ProjectStore,
    Selection, TrackKind, VideoClip,
};
use egui::{
    Align2, Color32, ColorImage, FontId, Pos2, Rect, RichText, Rounding, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const BG_DARK: Color32 = Color32::from_rgb(12, 12, 14);
const BG_PANEL: Color32 = Color32::from_rgb(20, 20, 23);
const BG_ELEV: Color32 = Color32::from_rgb(28, 28, 33);
const BORDER_COL: Color32 = Color32::from_rgb(42, 42, 49);
const CYAN: Color32 = Color32::from_rgb(0, 210, 211);
const TEXT_MAIN: Color32 = Color32::from_rgb(241, 241, 244);
const TEXT_DIM: Color32 = Color32::from_rgb(142, 142, 154);

#[derive(Clone, Copy, PartialEq, Eq)]
enum LeftTab {
    Media,
    Audio,
    Text,
    SvnFonts,
    Effects,
    Phone,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InspTab {
    Main,
    Anim,
    Keyframe,
    Color,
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
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    builtin_fonts_dir: PathBuf,
    svn_fonts_dir: PathBuf,
    uploads_dir: PathBuf,

    // Playback & Preview
    playhead: f64,
    playing: bool,
    last_frame_inst: Instant,
    preview_tex: Option<TextureHandle>,
    preview_buf: Vec<u8>,
    last_render_key: (u64, u64, i64, usize, usize), // (proj_rev, video_gen, t_ms, w, h)
    last_selected_box: Option<(f32, f32, f32, f32)>,

    // UI State
    left_tab: LeftTab,
    insp_tab: InspTab,
    selected: Option<Selection>,
    px_per_sec: f32,
    magnet_push: bool,
    snap_enabled: bool,
    multi_layer: bool,
    hidden_lyrics: bool,
    hidden_video: bool,
    muted_audio: bool,
    svn_query: String,
    phone_videos: Vec<PhoneVideo>,
    drag: Option<DragMode>,
    snap_guide_t: Option<f64>,

    // Modals
    show_export_modal: bool,
    exp_name: String,
    exp_quality: String,
    exp_fps: u32,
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

        // Install Vietnamese + Japanese fonts into egui so all VN + JP labels render razor-sharp!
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

        // Apply CapCut 100% Dark Theme (including weak_bg_fill & override_text_color!)
        let mut visuals = egui::Visuals::dark();
        visuals.override_text_color = Some(TEXT_MAIN);
        visuals.panel_fill = BG_DARK;
        visuals.window_fill = BG_PANEL;
        visuals.extreme_bg_color = Color32::from_rgb(15, 15, 19);
        visuals.faint_bg_color = BG_ELEV;
        visuals.widgets.noninteractive.bg_fill = BG_PANEL;
        visuals.widgets.noninteractive.weak_bg_fill = BG_PANEL;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_COL);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_MAIN);
        visuals.widgets.inactive.bg_fill = BG_ELEV;
        visuals.widgets.inactive.weak_bg_fill = BG_ELEV;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_COL);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_MAIN);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(42, 42, 50);
        visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(42, 42, 50);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, CYAN);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
        visuals.widgets.active.bg_fill = Color32::from_rgb(18, 60, 66);
        visuals.widgets.active.weak_bg_fill = Color32::from_rgb(18, 60, 66);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, CYAN);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
        visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 210, 211, 55);
        visuals.selection.stroke = Stroke::new(1.2_f32, CYAN);
        cc.egui_ctx.set_visuals(visuals);

        let decoder = VideoDecoder::new(Arc::clone(&repaint_ctx));
        let audio = AudioEngine::new(cache_dir);
        let init_name = store.lock().unwrap().project.name.clone();

        Self {
            store,
            fonts,
            decoder,
            audio,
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
            px_per_sec: 68.0,
            magnet_push: true,
            snap_enabled: true,
            multi_layer: true,
            hidden_lyrics: false,
            hidden_video: false,
            muted_audio: false,
            svn_query: String::new(),
            phone_videos: vec![],
            drag: None,
            snap_guide_t: None,
            show_export_modal: false,
            exp_name: init_name,
            exp_quality: "720p".into(),
            exp_fps: 30,
            exp_codec: "h264".into(),
            show_open_modal: false,
            show_new_modal: false,
            new_proj_name: "Dự án CapCut mới".into(),
            new_proj_aspect: "4:3".into(),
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
        if ctx.wants_keyboard_input() {
            return;
        }
        let mut do_split = false;
        let mut do_dup = false;
        let mut do_kf = false;
        let mut do_del = false;
        let mut do_undo = false;
        let mut do_redo = false;

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Space) {
                self.set_playing(!self.playing);
            }
            if i.key_pressed(egui::Key::ArrowLeft) {
                self.seek_to(self.playhead - 1.0 / 30.0);
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                self.seek_to(self.playhead + 1.0 / 30.0);
            }
            if (i.modifiers.ctrl && i.key_pressed(egui::Key::B)) || (!i.modifiers.ctrl && i.key_pressed(egui::Key::S)) {
                do_split = true;
            }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::D) {
                do_dup = true;
            }
            if i.key_pressed(egui::Key::K) {
                do_kf = true;
            }
            if i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace) {
                do_del = true;
            }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::Z) {
                do_undo = true;
            }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::Y) {
                do_redo = true;
            }
        });

        if do_split { self.action_split(); }
        if do_dup { self.action_duplicate(); }
        if do_kf { self.action_add_keyframe(); }
        if do_del { self.action_delete(); }
        if do_undo { self.store.lock().unwrap().undo(); }
        if do_redo { self.store.lock().unwrap().redo(); }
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
                Ok((trk, rid)) => { self.selected = Some(Selection { track: trk, id: rid }); }
                Err(e) => st.set_toast(e, false),
            }
        } else {
            st.set_toast("Đưa đầu phát vào giữa đoạn cần tách", false);
        }
    }

    fn action_duplicate(&mut self) {
        if let Some(ref sel) = self.selected {
            let mut st = self.store.lock().unwrap();
            match st.duplicate_item(&sel.id) {
                Ok((trk, nid)) => { self.selected = Some(Selection { track: trk, id: nid }); }
                Err(e) => st.set_toast(e, false),
            }
        } else {
            self.store.lock().unwrap().set_toast("Chọn 1 đoạn để nhân đôi", false);
        }
    }

    fn action_freeze(&mut self) {
        let t = self.playhead;
        let mut st = self.store.lock().unwrap();
        let vid_id = if let Some(Selection { track: TrackKind::Video, ref id }) = self.selected {
            Some(id.clone())
        } else {
            st.project.video_track.iter().find(|c| t >= c.start && t <= c.start + c.duration).map(|c| c.id.clone())
        };
        if let Some(id) = vid_id {
            match st.freeze_frame(&id, t, 2.0) {
                Ok(nid) => { self.selected = Some(Selection { track: TrackKind::Video, id: nid }); }
                Err(e) => st.set_toast(e, false),
            }
        } else {
            st.set_toast("Đưa đầu phát vào 1 clip Video để đóng băng ❄", false);
        }
    }

    fn action_add_keyframe(&mut self) {
        let Some(ref sel) = self.selected else {
            self.store.lock().unwrap().set_toast("Chọn Video hoặc Văn bản để đặt Keyframe ◆", false);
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
        st.set_toast("Đã đặt Keyframe ◆", false);
    }

    fn action_delete(&mut self) {
        if let Some(sel) = self.selected.take() {
            self.store.lock().unwrap().delete_item(&sel.id);
        }
    }

    fn update_preview_texture(&mut self, ctx: &egui::Context) {
        let (proj, rev) = {
            let st = self.store.lock().unwrap();
            (st.project.clone(), st.revision)
        };

        // Ensure audio waveforms are prepared in background
        for a in &proj.audio_track {
            if let Some(m) = proj.media.iter().find(|x| x.id == a.media_id) {
                self.audio.ensure_prepared(&m.id, &m.path, &self.repaint_ctx);
            }
        }

        // Preview resolution (capped at 720p for silky 60-120fps GPU texture upload)
        let w = proj.settings.width.min(960) as usize;
        let h = proj.settings.height.min(720) as usize;

        // Request active video frame decode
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

        // Compose RGBA buffer natively in Rust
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

        // Render kinetic lyrics onto GPU buffer
        let sel_lyric_id = match &self.selected {
            Some(Selection { track: TrackKind::Lyrics, id }) => Some(id.as_str()),
            _ => None,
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

    fn ui_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("topbar")
            .exact_height(42.0)
            .frame(egui::Frame::none().fill(BG_PANEL).inner_margin(egui::Margin::symmetric(12.0, 6.0)).stroke(Stroke::new(1.0, BORDER_COL)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new("✂ CapCut").strong().size(15.0).color(TEXT_MAIN));
                    ui.label(RichText::new("RUST GPU").size(10.0).color(CYAN).strong());
                    ui.separator();

                    ui.menu_button("Menu v", |ui| {
                        if ui.button("Tạo dự án mới...").clicked() {
                            self.show_new_modal = true;
                            ui.close_menu();
                        }
                        if ui.button("Mở dự án đã lưu...").clicked() {
                            self.show_open_modal = true;
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Nhập Video / Nhạc...").clicked() {
                            self.import_media_dialog();
                            ui.close_menu();
                        }
                        if ui.button("Nhập phụ đề SRT / LRC...").clicked() {
                            self.import_subtitles_dialog();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Hoàn tác (Ctrl+Z)").clicked() {
                            self.store.lock().unwrap().undo();
                            ui.close_menu();
                        }
                        if ui.button("Làm lại (Ctrl+Y)").clicked() {
                            self.store.lock().unwrap().redo();
                            ui.close_menu();
                        }
                    });

                    ui.add_space(16.0);
                    let mut proj_name = self.store.lock().unwrap().project.name.clone();
                    if ui.add(egui::TextEdit::singleline(&mut proj_name).desired_width(240.0)).changed() {
                        let mut st = self.store.lock().unwrap();
                        st.project.name = proj_name;
                        st.persist();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let exp_btn = egui::Button::new(RichText::new("⬆ Xuất").strong().color(Color32::BLACK))
                            .fill(CYAN)
                            .rounding(Rounding::same(6.0));
                        if ui.add(exp_btn).clicked() {
                            self.exp_name = self.store.lock().unwrap().project.name.clone();
                            self.show_export_modal = true;
                        }

                        // Export progress indicator
                        let es = self.store.lock().unwrap().export_state.clone();
                        if es.running {
                            let pct = if es.total > 0 { es.progress as f32 / es.total as f32 } else { 0.0 };
                            ui.add(egui::ProgressBar::new(pct).desired_width(110.0).text(format!("{}%", (pct * 100.0) as u32)));
                        }

                        ui.add_space(8.0);
                        if ui.button("Redo").on_hover_text("Làm lại (Ctrl+Y)").clicked() {
                            self.store.lock().unwrap().redo();
                        }
                        if ui.button("Undo").on_hover_text("Hoàn tác (Ctrl+Z)").clicked() {
                            self.store.lock().unwrap().undo();
                        }

                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(Color32::from_rgb(24, 34, 44))
                            .rounding(Rounding::same(12.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(45, 95, 115)))
                            .show(ui, |ui| {
                                ui.label(RichText::new("• MCP Live :4319").size(11.0).color(CYAN));
                            });
                    });
                });
            });
    }

    fn ui_left_browser(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("left_browser")
            .default_width(305.0)
            .min_width(250.0)
            .max_width(420.0)
            .frame(egui::Frame::none().fill(BG_PANEL).inner_margin(egui::Margin::same(8.0)).stroke(Stroke::new(1.0, BORDER_COL)))
            .show(ctx, |ui| {
                // Top CapCut category bar
                ui.horizontal_wrapped(|ui| {
                    for (tab, lbl) in [
                        (LeftTab::Media, "Phương tiện"),
                        (LeftTab::Audio, "Âm thanh"),
                        (LeftTab::Text, "Văn bản"),
                        (LeftTab::SvnFonts, "Font SVN"),
                        (LeftTab::Effects, "Hiệu ứng"),
                        (LeftTab::Phone, "Điện thoại"),
                    ] {
                        let active = self.left_tab == tab;
                        let btn = egui::Button::new(
                            RichText::new(lbl).size(11.5).color(if active { CYAN } else { TEXT_DIM }),
                        )
                        .fill(if active { Color32::from_rgb(18, 44, 48) } else { BG_ELEV })
                        .stroke(Stroke::new(1.0, if active { CYAN } else { BORDER_COL }));
                        if ui.add(btn).clicked() {
                            self.left_tab = tab;
                        }
                    }
                });
                ui.separator();

                match self.left_tab {
                    LeftTab::Media | LeftTab::Audio => {
                        ui.horizontal(|ui| {
                            if ui.add(egui::Button::new(RichText::new("+ Nhập file").color(Color32::BLACK).strong()).fill(CYAN)).clicked() {
                                self.import_media_dialog();
                            }
                            if ui.button("+ SRT / LRC").clicked() {
                                self.import_subtitles_dialog();
                            }
                        });
                        ui.add_space(6.0);
                        let media = self.store.lock().unwrap().project.media.clone();
                        let is_audio_tab = self.left_tab == LeftTab::Audio;
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for m in media {
                                if is_audio_tab && m.kind != "audio" && !m.name.to_lowercase().contains("song") {
                                    // Still allow adding any media as audio
                                }
                                egui::Frame::none()
                                    .fill(BG_ELEV)
                                    .rounding(Rounding::same(6.0))
                                    .inner_margin(egui::Margin::same(8.0))
                                    .stroke(Stroke::new(1.0, BORDER_COL))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(if m.kind == "audio" { "🎵" } else { "🎬" }).size(16.0).color(CYAN));
                                            ui.vertical(|ui| {
                                                ui.label(RichText::new(&m.name).strong().size(12.0));
                                                ui.label(RichText::new(format!("{:.1}s • {}", m.duration, m.kind)).size(10.5).color(TEXT_DIM));
                                            });
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.add(egui::Button::new(RichText::new("+").color(Color32::BLACK).strong()).fill(CYAN)).clicked() {
                                                    let mut st = self.store.lock().unwrap();
                                                    st.snapshot_undo();
                                                    if is_audio_tab || m.kind == "audio" {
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
                                                    st.set_toast(format!("Đã thêm {} xuống timeline", m.name), false);
                                                }
                                            });
                                        });
                                    });
                                ui.add_space(4.0);
                            }
                        });
                    }
                    LeftTab::Text => {
                        let presets = [
                            ("Văn bản mặc định", "sans", "#ffffff", "#ffffff", 42.0, "Văn bản mặc định"),
                            ("Nhấn Playfair Đỏ", "serif_italic", "#ff4b69", "#ff1941", 52.0, "cảm xúc ở đâu"),
                            ("Tiếng Nhật 愛してる", "jp_mincho", "#ffffff", "#e655ff", 74.0, "愛してる"),
                            ("Thư pháp chồng sau", "script", "#ffd2eb", "#ff6ec3", 72.0, "Khi gió đông"),
                            ("Impact Vàng Rực", "anton", "#fff532", "#ffd700", 110.0, "GIÓ MÂY"),
                        ];
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for (name, fid, col, glow, sz, sample) in presets {
                                egui::Frame::none()
                                    .fill(BG_ELEV)
                                    .rounding(Rounding::same(6.0))
                                    .inner_margin(egui::Margin::same(8.0))
                                    .stroke(Stroke::new(1.0, BORDER_COL))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.label(RichText::new(name).strong().size(12.0));
                                                ui.label(RichText::new(sample).size(11.0).color(TEXT_DIM));
                                            });
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.add(egui::Button::new(RichText::new("+").color(Color32::BLACK).strong()).fill(CYAN)).clicked() {
                                                    let mut cue = make_simple_cue(self.playhead, 2.0, sample);
                                                    cue.base_font = fid.into();
                                                    cue.base_size = sz;
                                                    for tk in &mut cue.tokens {
                                                        tk.font = Some(fid.into());
                                                        tk.size = Some(sz);
                                                        tk.color = Some(col.into());
                                                        tk.glow_color = Some(glow.into());
                                                        tk.glow_radius = Some(14.0);
                                                    }
                                                    let cid = cue.id.clone();
                                                    let mut st = self.store.lock().unwrap();
                                                    st.snapshot_undo();
                                                    st.project.lyrics_track.push(cue);
                                                    st.persist();
                                                    self.selected = Some(Selection { track: TrackKind::Lyrics, id: cid });
                                                }
                                            });
                                        });
                                    });
                                ui.add_space(4.0);
                            }
                        });
                    }
                    LeftTab::SvnFonts => {
                        ui.label(RichText::new(format!("Kho Font Việt hóa SVN ({} font)", self.fonts.svn.len())).strong().size(12.0));
                        ui.add(egui::TextEdit::singleline(&mut self.svn_query).hint_text("Tìm font SVN (vd: Script, Abril, Aleo)...").desired_width(f32::INFINITY));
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
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&lbl).size(12.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("Áp dụng").clicked() {
                                            let mut st = self.store.lock().unwrap();
                                            if let Some(Selection { track: TrackKind::Lyrics, ref id }) = self.selected {
                                                st.snapshot_undo();
                                                if let Some(c) = st.project.lyrics_track.iter_mut().find(|x| x.id == *id) {
                                                    c.base_font = fid.clone();
                                                    for tk in &mut c.tokens { tk.font = Some(fid.clone()); }
                                                }
                                                st.persist();
                                                st.set_toast(format!("Đã đổi font: {}", lbl), false);
                                            } else {
                                                let mut cue = make_simple_cue(self.playhead, 2.0, lbl.trim_start_matches("SVN-"));
                                                cue.base_font = fid.clone();
                                                for tk in &mut cue.tokens { tk.font = Some(fid.clone()); }
                                                let cid = cue.id.clone();
                                                st.snapshot_undo();
                                                st.project.lyrics_track.push(cue);
                                                st.persist();
                                                self.selected = Some(Selection { track: TrackKind::Lyrics, id: cid });
                                            }
                                        }
                                    });
                                });
                                ui.separator();
                            }
                        });
                    }
                    LeftTab::Effects => {
                        let presets = [
                            ("Đêm Moody (Mặc định)", -0.06, 1.08, 0.92, 0.85, 0.0),
                            ("Tối sâu nổi chữ", -0.22, 1.15, 0.85, 1.0, 0.0),
                            ("Phim cổ điển ấm", -0.04, 1.12, 1.18, 0.9, 0.0),
                            ("Đen trắng buồn", -0.08, 1.25, 0.0, 0.95, 0.0),
                            ("Làm mờ nền hậu cảnh", -0.10, 1.05, 0.90, 0.7, 6.0),
                        ];
                        for (name, br, ct, sat, vig, blur) in presets {
                            if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(name)).clicked() {
                                let mut st = self.store.lock().unwrap();
                                if let Some(Selection { track: TrackKind::Video, ref id }) = self.selected {
                                    st.snapshot_undo();
                                    if let Some(v) = st.project.video_track.iter_mut().find(|x| x.id == *id) {
                                        v.brightness = br; v.contrast = ct; v.saturation = sat; v.vignette = vig; v.blur = blur;
                                    }
                                    st.persist();
                                    st.set_toast(format!("Áp dụng màu: {}", name), false);
                                } else {
                                    st.set_toast("Chọn 1 Video clip trên timeline trước", false);
                                }
                            }
                            ui.add_space(4.0);
                        }
                    }
                    LeftTab::Phone => {
                        if ui.add(egui::Button::new(RichText::new("📱 Quét Album điện thoại (ADB)").color(Color32::BLACK).strong()).fill(CYAN)).clicked() {
                            match adb_list_phone_videos(15) {
                                Ok(v) => { self.phone_videos = v; }
                                Err(e) => self.store.lock().unwrap().set_toast(e, false),
                            }
                        }
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for pv in self.phone_videos.clone() {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&pv.name).size(11.5));
                                        ui.label(RichText::new(format!("{:.1}s • {:.1}MB", pv.duration_sec, pv.size_mb)).size(10.0).color(TEXT_DIM));
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("Tải").clicked() {
                                            match adb_pull_phone_video(&pv.remote_path, &self.uploads_dir) {
                                                Ok(item) => {
                                                    let mut st = self.store.lock().unwrap();
                                                    st.snapshot_undo();
                                                    st.project.media.push(item.clone());
                                                    st.persist();
                                                    st.set_toast(format!("Đã tải từ ĐT: {}", item.name), false);
                                                }
                                                Err(e) => self.store.lock().unwrap().set_toast(e, false),
                                            }
                                        }
                                    });
                                });
                                ui.separator();
                            }
                        });
                    }
                }
            });
    }

    fn ui_right_inspector(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("right_inspector")
            .default_width(330.0)
            .min_width(275.0)
            .max_width(440.0)
            .frame(egui::Frame::none().fill(BG_PANEL).inner_margin(egui::Margin::same(10.0)).stroke(Stroke::new(1.0, BORDER_COL)))
            .show(ctx, |ui| {
                let Some(sel) = self.selected.clone() else {
                    ui.label(RichText::new("Chi tiết dự án").strong().size(13.5).color(CYAN));
                    ui.separator();
                    let st = self.store.lock().unwrap();
                    let p = &st.project;
                    ui.label(format!("Tên: {}", p.name));
                    ui.label(format!("Tỷ lệ: {} ({}×{} • {}fps)", p.settings.aspect, p.settings.width, p.settings.height, p.settings.fps));
                    ui.label(format!("Track: {} video • {} lyrics • {} audio", p.video_track.len(), p.lyrics_track.len(), p.audio_track.len()));
                    ui.label(format!("Font: {} có sẵn + {} SVN Việt hóa", self.fonts.builtin.len(), self.fonts.svn.len()));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Engine: Rust Native GPU (eframe + wgpu DX12/Vulkan)\nĐồng bộ AI MCP Live: cổng 4319").size(11.0).color(CYAN));
                    ui.add_space(8.0);
                    ui.label(RichText::new("Nhấp chọn 1 Video, Audio hoặc đoạn Văn bản trên timeline để chỉnh font, hoạt ảnh, hiệu ứng và Keyframe ◆.").size(11.5).color(TEXT_DIM));
                    return;
                };

                // Inspector Tabs
                ui.horizontal(|ui| {
                    let tabs: &[(InspTab, &str)] = match sel.track {
                        TrackKind::Lyrics => &[(InspTab::Main, "Văn bản"), (InspTab::Anim, "Hoạt ảnh"), (InspTab::Keyframe, "Keyframe ◆")],
                        TrackKind::Video => &[(InspTab::Main, "Video"), (InspTab::Color, "Điều chỉnh")],
                        TrackKind::Audio => &[(InspTab::Main, "Âm thanh")],
                    };
                    if !tabs.iter().any(|(t, _)| *t == self.insp_tab) {
                        self.insp_tab = tabs[0].0;
                    }
                    for &(t, name) in tabs {
                        let active = self.insp_tab == t;
                        if ui.selectable_label(active, RichText::new(name).strong().color(if active { CYAN } else { TEXT_DIM })).clicked() {
                            self.insp_tab = t;
                        }
                    }
                });
                ui.separator();

                let mut changed = false;
                let mut do_split = false;

                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut st = self.store.lock().unwrap();
                    match sel.track {
                        TrackKind::Lyrics => {
                            let Some(cue) = st.project.lyrics_track.iter_mut().find(|c| c.id == sel.id) else { return; };
                            // Timing header + quick Split
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Thời gian").strong().size(12.0));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("][ Tách").clicked() { do_split = true; }
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label("Vào:");
                                changed |= ui.add(egui::DragValue::new(&mut cue.start).speed(0.05).range(0.0..=999.0).suffix("s")).changed();
                                ui.label("Dài:");
                                changed |= ui.add(egui::DragValue::new(&mut cue.duration).speed(0.05).range(0.1..=300.0).suffix("s")).changed();
                                ui.label("Y:");
                                changed |= ui.add(egui::DragValue::new(&mut cue.y_offset).speed(2.0)).changed();
                            });
                            ui.separator();

                            match self.insp_tab {
                                InspTab::Main => {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Từng từ & Font nhấn mạnh").strong().size(12.0));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button("+ Từ").clicked() {
                                                cue.tokens.push(default_token("từ mới", 0.0));
                                                changed = true;
                                            }
                                        });
                                    });
                                    let mut del_idx = None;
                                    for (idx, tk) in cue.tokens.iter_mut().enumerate() {
                                        egui::Frame::none()
                                            .fill(BG_ELEV)
                                            .rounding(Rounding::same(6.0))
                                            .inner_margin(egui::Margin::same(6.0))
                                            .stroke(Stroke::new(1.0, BORDER_COL))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    changed |= ui.add(egui::TextEdit::singleline(&mut tk.text).desired_width(140.0)).changed();
                                                    changed |= ui.add(egui::DragValue::new(&mut tk.appear_offset).speed(0.05).range(0.0..=30.0).prefix("+").suffix("s")).changed();
                                                    if ui.small_button(RichText::new("×").color(Color32::from_rgb(248, 113, 113))).clicked() {
                                                        del_idx = Some(idx);
                                                    }
                                                });
                                                ui.horizontal(|ui| {
                                                    let cur_fid = tk.font.clone().unwrap_or_else(|| cue.base_font.clone());
                                                    let cur_lbl = self.fonts.builtin.iter().chain(self.fonts.svn.iter())
                                                        .find(|f| f.id == cur_fid).map(|f| f.label.as_str()).unwrap_or(&cur_fid);
                                                    egui::ComboBox::from_id_salt(format!("tk_f_{}", idx))
                                                        .selected_text(cur_lbl)
                                                        .width(155.0)
                                                        .show_ui(ui, |ui| {
                                                            for f in &self.fonts.builtin {
                                                                if ui.selectable_label(cur_fid == f.id, &f.label).clicked() {
                                                                    tk.font = Some(f.id.clone());
                                                                    changed = true;
                                                                }
                                                            }
                                                            ui.separator();
                                                            for f in self.fonts.svn.iter().take(120) {
                                                                if ui.selectable_label(cur_fid == f.id, &f.label).clicked() {
                                                                    tk.font = Some(f.id.clone());
                                                                    changed = true;
                                                                }
                                                            }
                                                        });
                                                    let mut sz = tk.size.unwrap_or(cue.base_size);
                                                    if ui.add(egui::DragValue::new(&mut sz).speed(1.0).range(12.0..=260.0).suffix("px")).changed() {
                                                        tk.size = Some(sz);
                                                        changed = true;
                                                    }
                                                });
                                                // B / I / U / AA + Color + Glow + Stroke
                                                ui.horizontal(|ui| {
                                                    if ui.selectable_label(tk.bold, RichText::new("B").strong()).clicked() { tk.bold = !tk.bold; changed = true; }
                                                    if ui.selectable_label(tk.italic, RichText::new("I").italics()).clicked() { tk.italic = !tk.italic; changed = true; }
                                                    if ui.selectable_label(tk.underline, RichText::new("U").underline()).clicked() { tk.underline = !tk.underline; changed = true; }
                                                    if ui.selectable_label(tk.uppercase, "AA").clicked() { tk.uppercase = !tk.uppercase; changed = true; }
                                                    let mut rgb = parse_hex_color(tk.color.as_deref().unwrap_or("#ffffff"));
                                                    if ui.color_edit_button_srgb(&mut rgb).changed() { tk.color = Some(to_hex_color(rgb)); changed = true; }
                                                    let mut grgb = parse_hex_color(tk.glow_color.as_deref().unwrap_or("#ffffff"));
                                                    if ui.color_edit_button_srgb(&mut grgb).on_hover_text("Màu Glow").changed() { tk.glow_color = Some(to_hex_color(grgb)); changed = true; }
                                                    let mut gr = tk.glow_radius.unwrap_or(10.0);
                                                    if ui.add(egui::DragValue::new(&mut gr).speed(0.5).range(0.0..=32.0).prefix("G:")).changed() { tk.glow_radius = Some(gr); changed = true; }
                                                });
                                                ui.horizontal(|ui| {
                                                    let mut sw = tk.stroke_width.unwrap_or(0.0);
                                                    ui.label("Viền:");
                                                    if ui.add(egui::DragValue::new(&mut sw).speed(0.3).range(0.0..=8.0)).changed() { tk.stroke_width = Some(sw); changed = true; }
                                                    let mut sc = parse_hex_color(tk.stroke_color.as_deref().unwrap_or("#000000"));
                                                    if ui.color_edit_button_srgb(&mut sc).changed() { tk.stroke_color = Some(to_hex_color(sc)); changed = true; }
                                                    let mut ls = tk.letter_spacing.unwrap_or(0.0);
                                                    ui.label("Giãn:");
                                                    if ui.add(egui::DragValue::new(&mut ls).speed(0.5).range(-4.0..=24.0)).changed() { tk.letter_spacing = Some(ls); changed = true; }
                                                });
                                            });
                                        ui.add_space(4.0);
                                    }
                                    if let Some(di) = del_idx {
                                        cue.tokens.remove(di);
                                        changed = true;
                                    }
                                    if changed {
                                        cue.label = cue.tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
                                    }

                                    ui.separator();
                                    ui.label(RichText::new("Chữ thư pháp chồng sau").strong().size(12.0));
                                    let mut ov_txt = cue.overlay_text.clone().unwrap_or_default();
                                    if ui.add(egui::TextEdit::singleline(&mut ov_txt).hint_text("vd: Khi gió đông / Bae").desired_width(f32::INFINITY)).changed() {
                                        cue.overlay_text = if ov_txt.is_empty() { None } else { Some(ov_txt) };
                                        changed = true;
                                    }

                                    ui.separator();
                                    ui.label(RichText::new("Nền chữ (CapCut Plate)").strong().size(12.0));
                                    ui.horizontal(|ui| {
                                        ui.label("Mờ:");
                                        changed |= ui.add(egui::Slider::new(&mut cue.plate_opacity, 0.0..=1.0).step_by(0.05)).changed();
                                        let mut pc = parse_hex_color(&cue.plate_color);
                                        if ui.color_edit_button_srgb(&mut pc).changed() { cue.plate_color = to_hex_color(pc); changed = true; }
                                        changed |= ui.add(egui::DragValue::new(&mut cue.plate_radius).range(0.0..=32.0).prefix("Bo:")).changed();
                                    });
                                }
                                InspTab::Anim => {
                                    changed |= anim_grid_ui(ui, "Hoạt ảnh Vào (In)", &mut cue.anim_in, Some(&mut cue.anim_in_dur), &[
                                        ("none", "Không"), ("fade", "Mờ vào"), ("pop", "Bật nổi"), ("slide_up", "Trượt lên"),
                                        ("slide_down", "Trượt xuống"), ("slide_left", "Trượt trái"), ("slide_right", "Trượt phải"), ("blur_in", "Mờ nét vào"),
                                    ]);
                                    ui.separator();
                                    changed |= anim_grid_ui(ui, "Hoạt ảnh Ra (Out)", &mut cue.anim_out, Some(&mut cue.anim_out_dur), &[
                                        ("none", "Không"), ("fade", "Mờ dần"), ("zoom_out", "Thu nhỏ"), ("slide_up", "Trượt lên"),
                                        ("slide_down", "Trượt xuống"), ("blur_out", "Mờ nét ra"),
                                    ]);
                                    ui.separator();
                                    changed |= anim_grid_ui(ui, "Hoạt ảnh Lặp (Loop)", &mut cue.anim_loop, None, &[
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
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Thời gian").strong().size(12.0));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("][ Tách").clicked() { do_split = true; }
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label("Vào:");
                                changed |= ui.add(egui::DragValue::new(&mut clip.start).speed(0.05).range(0.0..=999.0).suffix("s")).changed();
                                ui.label("Dài:");
                                changed |= ui.add(egui::DragValue::new(&mut clip.duration).speed(0.05).range(0.1..=300.0).suffix("s")).changed();
                                ui.label("In:");
                                changed |= ui.add(egui::DragValue::new(&mut clip.in_point).speed(0.05).range(0.0..=999.0).suffix("s")).changed();
                            });
                            ui.separator();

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
                                ui.separator();
                                ui.label(RichText::new("Tốc độ, Biến hình & Hòa trộn").strong().size(12.0));
                                ui.horizontal(|ui| {
                                    ui.label("Tốc độ:");
                                    changed |= ui.add(egui::DragValue::new(&mut clip.speed).speed(0.05).range(0.25..=4.0).suffix("x")).changed();
                                    egui::ComboBox::from_id_salt("v_tr")
                                        .selected_text(&clip.transition_in)
                                        .show_ui(ui, |ui| {
                                            for opt in ["none", "flash", "fade"] {
                                                if ui.selectable_label(clip.transition_in == opt, opt).clicked() {
                                                    clip.transition_in = opt.into();
                                                    changed = true;
                                                }
                                            }
                                        });
                                });
                                ui.horizontal(|ui| {
                                    if ui.selectable_label(clip.flip_h, "⇄ Lật ngang").clicked() { clip.flip_h = !clip.flip_h; changed = true; }
                                    if ui.selectable_label(clip.flip_v, "⇅ Lật dọc").clicked() { clip.flip_v = !clip.flip_v; changed = true; }
                                    if ui.selectable_label(clip.reverse, "⏪ Tua ngược").clicked() { clip.reverse = !clip.reverse; changed = true; }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Hòa trộn:");
                                    egui::ComboBox::from_id_salt("v_blend")
                                        .selected_text(&clip.blend_mode)
                                        .show_ui(ui, |ui| {
                                            for opt in ["normal", "screen", "multiply", "overlay", "addition"] {
                                                if ui.selectable_label(clip.blend_mode == opt, opt).clicked() {
                                                    clip.blend_mode = opt.into();
                                                    changed = true;
                                                }
                                            }
                                        });
                                });
                            } else {
                                ui.label(RichText::new("Màu sắc & Hiệu ứng").strong().size(12.0));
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
                            ui.label(RichText::new("Âm lượng & Hiệu ứng giọng").strong().size(12.0));
                            changed |= ui.add(egui::Slider::new(&mut clip.volume, 0.0..=2.0).text("Âm lượng")).changed();
                            changed |= ui.add(egui::Slider::new(&mut clip.fade_in, 0.0..=5.0).text("Rõ dần (s)")).changed();
                            changed |= ui.add(egui::Slider::new(&mut clip.fade_out, 0.0..=5.0).text("Mờ dần (s)")).changed();
                            ui.horizontal(|ui| {
                                ui.label("Audio FX:");
                                egui::ComboBox::from_id_salt("a_fx")
                                    .selected_text(&clip.audio_fx)
                                    .show_ui(ui, |ui| {
                                        for (id, lbl) in [
                                            ("normal", "Mặc định (Gốc)"),
                                            ("bass_boost", "Tăng Bass"),
                                            ("slowed_reverb", "Slowed + Reverb"),
                                            ("denoise", "Khử ồn giọng"),
                                            ("telephone", "Loa điện thoại"),
                                            ("chipmunk", "Giọng cao"),
                                        ] {
                                            if ui.selectable_label(clip.audio_fx == id, lbl).clicked() {
                                                clip.audio_fx = id.into();
                                                changed = true;
                                            }
                                        }
                                    });
                            });
                        }
                    }

                    if changed {
                        st.persist();
                    }
                });

                if do_split {
                    self.action_split();
                }
            });
    }

    fn ui_timeline(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("timeline")
            .default_height(265.0)
            .min_height(190.0)
            .max_height(420.0)
            .resizable(true)
            .frame(egui::Frame::none().fill(BG_PANEL).inner_margin(egui::Margin::same(6.0)).stroke(Stroke::new(1.0, BORDER_COL)))
            .show(ctx, |ui| {
                // Timeline Toolbar
                ui.horizontal(|ui| {
                    if ui.button("][ Tách").on_hover_text("Tách tại đầu phát (Ctrl+B / S)").clicked() { self.action_split(); }
                    if ui.button("++ Nhân đôi").on_hover_text("Nhân đôi đoạn đang chọn (Ctrl+D)").clicked() { self.action_duplicate(); }
                    if ui.button("* Đóng băng").on_hover_text("Đóng băng khung hình video 2s").clicked() { self.action_freeze(); }
                    if ui.button("Xóa").on_hover_text("Xóa đoạn đang chọn (Delete)").clicked() { self.action_delete(); }
                    ui.separator();
                    if ui.add(egui::Button::new(RichText::new("+ Keyframe").color(Color32::BLACK).strong()).fill(CYAN)).clicked() {
                        self.action_add_keyframe();
                    }
                    if ui.button("+ Văn bản").clicked() {
                        let cue = make_simple_cue(self.playhead, 2.0, "Câu nhấn mạnh");
                        let cid = cue.id.clone();
                        let mut st = self.store.lock().unwrap();
                        st.snapshot_undo();
                        st.project.lyrics_track.push(cue);
                        st.persist();
                        self.selected = Some(Selection { track: TrackKind::Lyrics, id: cid });
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(egui::Slider::new(&mut self.px_per_sec, 28.0..=180.0).show_value(false).custom_formatter(|v, _| format!("{}px", v as i32)));
                        ui.label(RichText::new("Zoom").size(11.0).color(TEXT_DIM));
                        ui.separator();
                        let toggle_btn = |ui: &mut egui::Ui, flag: &mut bool, label: &str| {
                            let b = egui::Button::new(RichText::new(label).size(11.5).color(if *flag { CYAN } else { TEXT_DIM }))
                                .fill(if *flag { Color32::from_rgb(18, 46, 50) } else { BG_ELEV })
                                .stroke(Stroke::new(1.0_f32, if *flag { CYAN } else { BORDER_COL }));
                            if ui.add(b).clicked() { *flag = !*flag; }
                        };
                        toggle_btn(ui, &mut self.multi_layer, "Nhiều tầng");
                        toggle_btn(ui, &mut self.snap_enabled, "Hít mép");
                        toggle_btn(ui, &mut self.magnet_push, "Đẩy đoạn");
                    });
                });
                ui.separator();

                // Timeline Canvas (Rail + Scrollable Ruler & Multi-Row Lanes)
                let (proj, total_dur) = {
                    let st = self.store.lock().unwrap();
                    (st.project.clone(), st.total_duration())
                };
                let px = self.px_per_sec;
                let rail_w = 56.0_f32;
                let ruler_h = 22.0_f32;
                let lane_h = 38.0_f32;
                let lane_gap = 4.0_f32;

                // Determine active rows per track (extra ghost row ONLY while dragging vertically!)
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
                if dragging_track == Some(TrackKind::Lyrics) {
                    rows.push((TrackKind::Lyrics, lyrics_layers, true));
                }
                for l in (0..lyrics_layers).rev() { rows.push((TrackKind::Lyrics, l, false)); }
                for l in (0..video_layers).rev() { rows.push((TrackKind::Video, l, false)); }
                if dragging_track == Some(TrackKind::Video) {
                    rows.push((TrackKind::Video, video_layers, true));
                }
                for l in 0..audio_layers { rows.push((TrackKind::Audio, l, false)); }
                if dragging_track == Some(TrackKind::Audio) {
                    rows.push((TrackKind::Audio, audio_layers, true));
                }

                let timeline_w = ((total_dur as f32 + 4.0) * px).max(ui.available_width() - rail_w - 8.0);
                let total_h = ruler_h + rows.len() as f32 * (lane_h + lane_gap) + 8.0;

                egui::ScrollArea::both().show(ui, |ui| {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(rail_w + timeline_w, total_h), Sense::click_and_drag());
                    let painter = ui.painter_at(rect);
                    let track_left = rect.min.x + rail_w;

                    // Ruler background + ticks
                    let ruler_rect = Rect::from_min_size(Pos2::new(track_left, rect.min.y), Vec2::new(timeline_w, ruler_h));
                    painter.rect_filled(ruler_rect, 0.0, Color32::from_rgb(16, 16, 20));
                    painter.line_segment([Pos2::new(track_left, ruler_rect.max.y), Pos2::new(rect.max.x, ruler_rect.max.y)], Stroke::new(1.0, BORDER_COL));

                    let step_sec = if px >= 90.0 { 1 } else if px >= 48.0 { 2 } else { 5 };
                    let max_sec = (total_dur.ceil() as i32) + 4;
                    for s in 0..=max_sec {
                        let x = track_left + s as f32 * px;
                        let major = s % step_sec == 0;
                        let th = if major { 9.0 } else { 4.0 };
                        painter.line_segment([Pos2::new(x, ruler_rect.max.y - th), Pos2::new(x, ruler_rect.max.y)], Stroke::new(1.0, Color32::from_rgb(80, 80, 92)));
                        if major {
                            let lbl = format!("{:02}:{:02}", s / 60, s % 60);
                            painter.text(Pos2::new(x + 3.0, ruler_rect.min.y + 3.0), Align2::LEFT_TOP, lbl, FontId::proportional(10.0), TEXT_DIM);
                        }
                    }

                    // Draw Lanes & Left Rail Badges
                    let mut lane_rects: Vec<(TrackKind, usize, Rect)> = Vec::new();
                    for (ri, &(trk, layer, is_ghost)) in rows.iter().enumerate() {
                        let y = rect.min.y + ruler_h + 4.0 + ri as f32 * (lane_h + lane_gap);
                        let r_rail = Rect::from_min_size(Pos2::new(rect.min.x, y), Vec2::new(rail_w - 4.0, lane_h));
                        let r_lane = Rect::from_min_size(Pos2::new(track_left, y), Vec2::new(timeline_w, lane_h));
                        lane_rects.push((trk, layer, r_lane));

                        let (prefix, badge_col) = match trk {
                            TrackKind::Lyrics => ("T", Color32::from_rgb(217, 119, 6)),
                            TrackKind::Video => ("V", Color32::from_rgb(0, 180, 195)),
                            TrackKind::Audio => ("A", Color32::from_rgb(59, 130, 246)),
                        };
                        painter.rect_filled(r_rail, Rounding::same(4.0), if is_ghost { Color32::from_rgba_unmultiplied(0, 210, 211, 25) } else { BG_ELEV });
                        painter.text(r_rail.center(), Align2::CENTER_CENTER, format!("{}{}", prefix, layer + 1), FontId::proportional(11.0), badge_col);

                        let lane_bg = if is_ghost {
                            Color32::from_rgba_unmultiplied(0, 210, 211, 18)
                        } else {
                            Color32::from_rgb(16, 16, 20)
                        };
                        painter.rect_filled(r_lane, Rounding::same(4.0), lane_bg);
                        if is_ghost {
                            painter.rect_stroke(r_lane, Rounding::same(4.0), Stroke::new(1.0, CYAN));
                        }
                    }

                    // Helper to paint clips on each lane
                    struct HitClip {
                        track: TrackKind,
                        id: String,
                        rect: Rect,
                        kfs: Vec<(usize, Pos2)>,
                    }
                    let mut hits: Vec<HitClip> = Vec::new();

                    for &(trk, layer, lrect) in &lane_rects {
                        match trk {
                            TrackKind::Lyrics => {
                                for c in proj.lyrics_track.iter().filter(|x| x.layer == layer) {
                                    let cr = Rect::from_min_size(
                                        Pos2::new(track_left + c.start as f32 * px, lrect.min.y + 3.0),
                                        Vec2::new((c.duration as f32 * px).max(16.0), lane_h - 6.0),
                                    );
                                    let is_sel = self.selected.as_ref().map(|s| s.id == c.id).unwrap_or(false);
                                    painter.rect_filled(cr, Rounding::same(5.0), Color32::from_rgb(112, 54, 30));
                                    painter.rect_stroke(cr, Rounding::same(5.0), Stroke::new(if is_sel { 1.8 } else { 1.0 }, if is_sel { Color32::WHITE } else { Color32::from_rgb(165, 84, 46) }));
                                    let clip_p = ui.painter_at(cr.shrink(3.0));
                                    clip_p.text(Pos2::new(cr.min.x + 5.0, cr.min.y + 3.0), Align2::LEFT_TOP, &c.label, FontId::proportional(11.0), TEXT_MAIN);
                                    clip_p.text(Pos2::new(cr.min.x + 5.0, cr.max.y - 3.0), Align2::LEFT_BOTTOM, format!("{:.2}s", c.duration), FontId::proportional(9.5), Color32::from_rgb(230, 190, 165));

                                    let mut kfs = Vec::new();
                                    for (ki, kf) in c.keyframes.iter().enumerate() {
                                        let kx = cr.min.x + (clamp_f64(kf.time / c.duration.max(0.01), 0.0, 1.0) as f32) * cr.width();
                                        let kp = Pos2::new(kx, cr.max.y - 7.0);
                                        draw_diamond(&painter, kp, 4.5, CYAN);
                                        kfs.push((ki, kp));
                                    }
                                    hits.push(HitClip { track: TrackKind::Lyrics, id: c.id.clone(), rect: cr, kfs });
                                }
                            }
                            TrackKind::Video => {
                                for c in proj.video_track.iter().filter(|x| x.layer == layer) {
                                    let cr = Rect::from_min_size(
                                        Pos2::new(track_left + c.start as f32 * px, lrect.min.y + 3.0),
                                        Vec2::new((c.duration as f32 * px).max(16.0), lane_h - 6.0),
                                    );
                                    let is_sel = self.selected.as_ref().map(|s| s.id == c.id).unwrap_or(false);
                                    let fill = if c.freeze { Color32::from_rgb(30, 64, 110) } else { Color32::from_rgb(18, 72, 86) };
                                    painter.rect_filled(cr, Rounding::same(5.0), fill);
                                    painter.rect_stroke(cr, Rounding::same(5.0), Stroke::new(if is_sel { 1.8 } else { 1.0 }, if is_sel { Color32::WHITE } else { Color32::from_rgb(35, 130, 148) }));
                                    let clip_p = ui.painter_at(cr.shrink(3.0));
                                    clip_p.text(Pos2::new(cr.min.x + 5.0, cr.min.y + 3.0), Align2::LEFT_TOP, &c.label, FontId::proportional(11.0), TEXT_MAIN);
                                    clip_p.text(Pos2::new(cr.min.x + 5.0, cr.max.y - 3.0), Align2::LEFT_BOTTOM, format!("{:.2}s", c.duration), FontId::proportional(9.5), Color32::from_rgb(175, 228, 238));

                                    let mut kfs = Vec::new();
                                    for (ki, kf) in c.keyframes.iter().enumerate() {
                                        let kx = cr.min.x + (clamp_f64(kf.time / c.duration.max(0.01), 0.0, 1.0) as f32) * cr.width();
                                        let kp = Pos2::new(kx, cr.max.y - 7.0);
                                        draw_diamond(&painter, kp, 4.5, CYAN);
                                        kfs.push((ki, kp));
                                    }
                                    hits.push(HitClip { track: TrackKind::Video, id: c.id.clone(), rect: cr, kfs });
                                }
                            }
                            TrackKind::Audio => {
                                for c in proj.audio_track.iter().filter(|x| x.layer == layer) {
                                    let cr = Rect::from_min_size(
                                        Pos2::new(track_left + c.start as f32 * px, lrect.min.y + 3.0),
                                        Vec2::new((c.duration as f32 * px).max(16.0), lane_h - 6.0),
                                    );
                                    let is_sel = self.selected.as_ref().map(|s| s.id == c.id).unwrap_or(false);
                                    painter.rect_filled(cr, Rounding::same(5.0), Color32::from_rgb(24, 52, 92));
                                    painter.rect_stroke(cr, Rounding::same(5.0), Stroke::new(if is_sel { 1.8 } else { 1.0 }, if is_sel { Color32::WHITE } else { Color32::from_rgb(56, 108, 178) }));

                                    // Real FFmpeg Audio Waveform bars painted on GPU!
                                    let clip_p = ui.painter_at(cr.shrink(2.0));
                                    if let Some(peaks) = self.audio.get_peaks(&c.media_id) {
                                        let bars = ((cr.width() / 4.5) as usize).clamp(16, 260);
                                        let bar_w = cr.width() / bars as f32;
                                        for b in 0..bars {
                                            let pi = ((b * peaks.len()) / bars).min(peaks.len().saturating_sub(1));
                                            let bh = peaks[pi] * (cr.height() - 8.0);
                                            let bx = cr.min.x + b as f32 * bar_w;
                                            let br = Rect::from_min_size(Pos2::new(bx, cr.max.y - 2.0 - bh), Vec2::new((bar_w - 1.2).max(1.5), bh));
                                            clip_p.rect_filled(br, 1.0, Color32::from_rgba_unmultiplied(64, 195, 240, 125));
                                        }
                                    }
                                    clip_p.text(Pos2::new(cr.min.x + 5.0, cr.min.y + 2.0), Align2::LEFT_TOP, &c.label, FontId::proportional(11.0), TEXT_MAIN);
                                    hits.push(HitClip { track: TrackKind::Audio, id: c.id.clone(), rect: cr, kfs: vec![] });
                                }
                            }
                        }
                    }

                    // Snap guide line
                    if let Some(st_t) = self.snap_guide_t {
                        let gx = track_left + st_t as f32 * px;
                        painter.line_segment([Pos2::new(gx, rect.min.y), Pos2::new(gx, rect.max.y)], Stroke::new(1.5, CYAN));
                    }

                    // Playhead line + handle
                    let ph_x = track_left + self.playhead as f32 * px;
                    painter.line_segment([Pos2::new(ph_x, rect.min.y), Pos2::new(ph_x, rect.max.y)], Stroke::new(1.6, Color32::WHITE));
                    painter.rect_filled(Rect::from_center_size(Pos2::new(ph_x, rect.min.y + 6.0), Vec2::new(10.0, 12.0)), Rounding::same(2.0), Color32::WHITE);

                    // Pointer interaction: Ruler scrub, Keyframe drag, Clip Move/Trim/Multi-Layer!
                    let ptr_down = ctx.input(|i| i.pointer.primary_pressed());
                    let ptr_held = ctx.input(|i| i.pointer.primary_down());
                    let ptr_up = ctx.input(|i| i.pointer.primary_released());
                    let ptr_pos = ctx.input(|i| i.pointer.interact_pos());

                    if ptr_down {
                        if let Some(pos) = ptr_pos {
                            if ruler_rect.contains(pos) {
                                self.seek_to(((pos.x - track_left) / px).max(0.0) as f64);
                            } else if rect.contains(pos) {
                                // Check keyframes first, then clips
                                let mut matched = false;
                                'outer: for hc in hits.iter().rev() {
                                    for &(ki, kp) in &hc.kfs {
                                        if kp.distance(pos) <= 8.0 {
                                            self.selected = Some(Selection { track: hc.track, id: hc.id.clone() });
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
                                        self.selected = Some(Selection { track: hc.track, id: hc.id.clone() });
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
                            if was_moved {
                                self.store.lock().unwrap().persist();
                            }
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
                        if ltk == *track && pos.y >= lr.min.y && pos.y <= lr.max.y {
                            new_layer = ll;
                            break;
                        }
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
                        let nt = clamp_f64((*orig_time + dt * 100.0 / 100.0), 0.0, c.duration);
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

    fn ui_center_player(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_DARK).inner_margin(egui::Margin::same(8.0)))
            .show(ctx, |ui| {
                let (settings, total_dur) = {
                    let st = self.store.lock().unwrap();
                    (st.project.settings.clone(), st.total_duration())
                };

                // Player Header
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Trình phát — GPU Native").strong().size(12.0).color(TEXT_DIM));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{}×{} • {}fps", settings.width, settings.height, settings.fps)).size(11.0).color(TEXT_DIM));
                    });
                });

                // Preview Canvas Area
                let avail = ui.available_size() - Vec2::new(0.0, 36.0);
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

                // Draw CapCut cyan bounding box + 4 handles around selected lyric cue
                let sx = disp_w / (settings.width.min(960) as f32);
                let sy = disp_h / (settings.height.min(720) as f32);
                if let Some((cx, cy, bw, bh)) = self.last_selected_box {
                    let pad_x = 16.0 * sx;
                    let pad_y = 10.0 * sy;
                    let br = Rect::from_center_size(
                        Pos2::new(canvas_rect.min.x + cx * sx, canvas_rect.min.y + cy * sy),
                        Vec2::new(bw * sx + pad_x * 2.0, bh * sy + pad_y * 2.0),
                    );
                    painter.rect_stroke(br, 0.0, Stroke::new(1.5, CYAN));
                    for corner in [br.left_top(), br.right_top(), br.left_bottom(), br.right_bottom()] {
                        let hr = Rect::from_center_size(corner, Vec2::splat(7.0));
                        painter.rect_filled(hr, 1.0, Color32::WHITE);
                        painter.rect_stroke(hr, 1.0, Stroke::new(1.2, CYAN));
                    }
                }

                // Direct Mouse Drag on Preview Canvas with CapCut Smart Alignment Guides!
                let resp = ui.interact(canvas_rect, ui.id().with("gpu_canvas_drag"), Sense::drag());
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

                // Draw CapCut Alignment Guides while dragging on canvas
                if let Some(DragMode::Canvas { guide_x, guide_y, cur_x, cur_y, .. }) = &self.drag {
                    painter.line_segment([Pos2::new(canvas_rect.center().x, canvas_rect.min.y), Pos2::new(canvas_rect.center().x, canvas_rect.max.y)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 40)));
                    painter.line_segment([Pos2::new(canvas_rect.min.x, canvas_rect.center().y), Pos2::new(canvas_rect.max.x, canvas_rect.center().y)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 40)));
                    if let Some(gx) = guide_x {
                        painter.line_segment([Pos2::new(*gx, canvas_rect.min.y), Pos2::new(*gx, canvas_rect.max.y)], Stroke::new(1.8, CYAN));
                    }
                    if let Some(gy) = guide_y {
                        painter.line_segment([Pos2::new(canvas_rect.min.x, *gy), Pos2::new(canvas_rect.max.x, *gy)], Stroke::new(1.8, CYAN));
                    }
                    let pill = Rect::from_center_size(Pos2::new(canvas_rect.center().x + (*cur_x as f32 * sx), canvas_rect.min.y + 22.0), Vec2::new(118.0, 22.0));
                    painter.rect_filled(pill, Rounding::same(5.0), Color32::from_rgba_unmultiplied(12, 12, 16, 225));
                    painter.rect_stroke(pill, Rounding::same(5.0), Stroke::new(1.0, CYAN));
                    painter.text(pill.center(), Align2::CENTER_CENTER, format!("X: {}   Y: {}", *cur_x as i32, *cur_y as i32), FontId::proportional(11.5), Color32::WHITE);
                }

                // Transport Bar below player
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(fmt_tc(self.playhead, settings.fps)).color(CYAN).monospace().strong());
                    ui.label(RichText::new(format!("/ {}", fmt_tc(total_dur, settings.fps))).color(TEXT_DIM).monospace());

                    ui.add_space((ui.available_width() * 0.5 - 95.0).max(10.0));
                    if ui.button("⏮").clicked() { self.seek_to(0.0); }
                    if ui.button("◀").clicked() { self.seek_to(self.playhead - 1.0 / settings.fps.max(1) as f64); }
                    if ui.add(egui::Button::new(if self.playing { "⏸" } else { "▶" }).min_size(Vec2::new(34.0, 24.0))).clicked() {
                        self.set_playing(!self.playing);
                    }
                    if ui.button("▶|").clicked() { self.seek_to(self.playhead + 1.0 / settings.fps.max(1) as f64); }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let cur_asp = settings.aspect.clone();
                        egui::ComboBox::from_id_salt("asp_sel")
                            .selected_text(format!("Tỷ lệ: {}", cur_asp))
                            .width(86.0)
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
            egui::Window::new("Xuất Video MP4 (FFmpeg + Rust Native)")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Tên file:");
                        ui.text_edit_singleline(&mut self.exp_name);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Độ phân giải:");
                        egui::ComboBox::from_id_salt("exp_q").selected_text(&self.exp_quality).show_ui(ui, |ui| {
                            for (v, l) in [("720p", "720p HD (Nhanh)"), ("1080p", "1080p Full HD"), ("4k", "4K UHD (2160p)")] {
                                if ui.selectable_label(self.exp_quality == v, l).clicked() { self.exp_quality = v.into(); }
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("FPS:");
                        ui.selectable_value(&mut self.exp_fps, 30, "30 fps");
                        ui.selectable_value(&mut self.exp_fps, 60, "60 fps");
                        ui.separator();
                        ui.label("Codec:");
                        ui.selectable_value(&mut self.exp_codec, "h264".into(), "H.264");
                        ui.selectable_value(&mut self.exp_codec, "hevc".into(), "HEVC (H.265)");
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Hủy").clicked() { self.show_export_modal = false; }
                        if ui.add(egui::Button::new(RichText::new("⬆ Bắt đầu xuất").color(Color32::BLACK).strong()).fill(CYAN)).clicked() {
                            let res = spawn_export_job(
                                Arc::clone(&self.store),
                                self.builtin_fonts_dir.clone(),
                                self.svn_fonts_dir.clone(),
                                self.exp_name.clone(),
                                self.exp_quality.clone(),
                                self.exp_fps,
                                self.exp_codec.clone(),
                                Arc::clone(&self.repaint_ctx),
                            );
                            if let Err(e) = res {
                                self.store.lock().unwrap().set_toast(e, false);
                            }
                            self.show_export_modal = false;
                        }
                    });
                });
        }

        if self.show_open_modal {
            egui::Window::new("Mở dự án đã lưu")
                .collapsible(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    let list = self.store.lock().unwrap().list_projects();
                    for id in list {
                        if ui.button(&id).clicked() {
                            let _ = self.store.lock().unwrap().load_project(&id);
                            self.selected = None;
                            self.playhead = 0.0;
                            self.show_open_modal = false;
                        }
                    }
                    ui.separator();
                    if ui.button("Đóng").clicked() { self.show_open_modal = false; }
                });
        }

        if self.show_new_modal {
            egui::Window::new("Tạo dự án mới")
                .collapsible(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| { ui.label("Tên:"); ui.text_edit_singleline(&mut self.new_proj_name); });
                    ui.horizontal(|ui| {
                        ui.label("Tỷ lệ:");
                        for a in ["4:3", "9:16", "16:9", "1:1"] {
                            ui.selectable_value(&mut self.new_proj_aspect, a.into(), a);
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Hủy").clicked() { self.show_new_modal = false; }
                        if ui.add(egui::Button::new(RichText::new("Tạo").color(Color32::BLACK).strong()).fill(CYAN)).clicked() {
                            let (w, h) = aspect_dims(&self.new_proj_aspect);
                            let mut st = self.store.lock().unwrap();
                            st.snapshot_undo();
                            st.project = Project {
                                id: uid("proj"),
                                name: self.new_proj_name.clone(),
                                settings: ProjectSettings { width: w, height: h, fps: 30, aspect: self.new_proj_aspect.clone(), codec: None },
                                media: vec![], video_track: vec![], audio_track: vec![], lyrics_track: vec![],
                            };
                            st.persist();
                            self.selected = None;
                            self.playhead = 0.0;
                            self.show_new_modal = false;
                        }
                    });
                });
        }

        // Toast overlay
        let toast = self.store.lock().unwrap().toast.clone();
        if let Some((txt, is_mcp, ts)) = toast {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
            if now - ts < 3.5 {
                egui::Area::new(egui::Id::new("toast_overlay"))
                    .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 52.0))
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(if is_mcp { Color32::from_rgb(16, 44, 52) } else { Color32::from_rgb(28, 28, 34) })
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 7.0))
                            .stroke(Stroke::new(1.0, if is_mcp { CYAN } else { BORDER_COL }))
                            .show(ui, |ui| {
                                ui.label(RichText::new(txt).color(TEXT_MAIN).size(12.0));
                            });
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
            for f in files {
                let item = probe_media(f.to_string_lossy().as_ref());
                st.project.media.push(item);
            }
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
        // Advance playhead smoothly at native refresh rate (60–120fps)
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
        self.update_preview_texture(ctx);

        self.ui_top_bar(ctx);
        self.ui_timeline(ctx);
        self.ui_left_browser(ctx);
        self.ui_right_inspector(ctx);
        self.ui_center_player(ctx);
        self.ui_modals(ctx);
    }
}

// ---------- Helpers ----------
fn clear_black(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        px[0] = 0; px[1] = 0; px[2] = 0; px[3] = 255;
    }
}

fn fmt_tc(sec: f64, fps: u32) -> String {
    let s = sec.max(0.0);
    let mm = (s / 60.0).floor() as u32;
    let ss = (s % 60.0).floor() as u32;
    let ff = ((s - s.floor()) * fps.max(1) as f64).floor() as u32;
    format!("{:02}:{:02}:{:02}", mm, ss, ff)
}

fn draw_diamond(painter: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let pts = vec![
        Pos2::new(c.x, c.y - r),
        Pos2::new(c.x + r, c.y),
        Pos2::new(c.x, c.y + r),
        Pos2::new(c.x - r, c.y),
    ];
    painter.add(egui::Shape::convex_polygon(pts, col, Stroke::new(1.0, Color32::WHITE)));
}

fn upsert_kf(kfs: &mut Vec<Keyframe>, rel_t: f64, cur: crate::model::EvalTransform, easing: &str) {
    let t = (rel_t * 1000.0).round() / 1000.0;
    if let Some(ex) = kfs.iter_mut().find(|k| (k.time - t).abs() < 0.04) {
        ex.x = Some(cur.x);
        ex.y = Some(cur.y);
        ex.scale = Some(cur.scale);
        ex.rotation = Some(cur.rotation);
        ex.opacity = Some(cur.opacity);
        ex.glow = Some(cur.glow);
        ex.easing = Some(easing.into());
    } else {
        kfs.push(Keyframe {
            time: t,
            x: Some(cur.x),
            y: Some(cur.y),
            scale: Some(cur.scale),
            rotation: Some(cur.rotation),
            opacity: Some(cur.opacity),
            glow: Some(cur.glow),
            easing: Some(easing.into()),
        });
        kfs.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    }
}

fn anim_grid_ui(
    ui: &mut egui::Ui,
    title: &str,
    field: &mut String,
    dur: Option<&mut f64>,
    choices: &[(&str, &str)],
) -> bool {
    let mut ch = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong().size(12.0));
        if let Some(d) = dur {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ch |= ui.add(egui::DragValue::new(d).speed(0.05).range(0.1..=3.0).suffix("s")).changed();
                ui.label(RichText::new("Thời lượng:").size(10.5).color(TEXT_DIM));
            });
        }
    });
    egui::Grid::new(title).num_columns(2).spacing([6.0, 5.0]).show(ui, |ui| {
        for (i, &(val, lbl)) in choices.iter().enumerate() {
            let active = *field == val;
            let b = egui::Button::new(RichText::new(lbl).size(11.5).color(if active { CYAN } else { TEXT_MAIN }))
                .fill(if active { Color32::from_rgb(18, 46, 50) } else { BG_ELEV })
                .stroke(Stroke::new(1.0, if active { CYAN } else { BORDER_COL }))
                .min_size(Vec2::new(138.0, 26.0));
            if ui.add(b).clicked() {
                *field = val.into();
                ch = true;
            }
            if i % 2 == 1 { ui.end_row(); }
        }
    });
    ch
}

fn keyframe_panel_ui(ui: &mut egui::Ui, kfs: &mut Vec<Keyframe>, rel_t: f64, is_lyric: bool) -> (bool, Option<f64>) {
    let mut ch = false;
    let mut jump_to = None;
    let mut cur = eval_keyframes(kfs, rel_t);
    let active_idx = kfs.iter().position(|k| (k.time - rel_t).abs() < 0.04);
    let mut ease = active_idx.and_then(|i| kfs[i].easing.clone()).unwrap_or_else(|| "ease_out".into());

    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Biến đổi & Keyframe (+{:.2}s)", rel_t)).strong().size(12.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let lbl = if active_idx.is_some() { "◆ Đã đặt" } else { "+ Đặt ◆" };
            if ui.add(egui::Button::new(RichText::new(lbl).color(Color32::BLACK).strong()).fill(CYAN)).clicked() {
                upsert_kf(kfs, rel_t, cur, &ease);
                ch = true;
            }
        });
    });

    let mut sl_ch = false;
    sl_ch |= ui.add(egui::Slider::new(&mut cur.scale, 0.2..=2.5).text("Tỷ lệ")).changed();
    sl_ch |= ui.add(egui::Slider::new(&mut cur.x, -400.0..=400.0).text("Vị trí X")).changed();
    sl_ch |= ui.add(egui::Slider::new(&mut cur.y, -300.0..=300.0).text("Vị trí Y")).changed();
    sl_ch |= ui.add(egui::Slider::new(&mut cur.rotation, -45.0..=45.0).text("Xoay (°)")).changed();
    sl_ch |= ui.add(egui::Slider::new(&mut cur.opacity, 0.0..=1.0).text("Độ mờ")).changed();
    if is_lyric {
        sl_ch |= ui.add(egui::Slider::new(&mut cur.glow, 0.0..=2.0).text("Phát sáng")).changed();
    }
    ui.horizontal(|ui| {
        ui.label("Easing:");
        egui::ComboBox::from_id_salt("kf_ease").selected_text(&ease).show_ui(ui, |ui| {
            for e in ["ease_out", "linear", "ease_in", "ease_in_out", "back_out"] {
                if ui.selectable_label(ease == e, e).clicked() { ease = e.into(); sl_ch = true; }
            }
        });
    });

    if sl_ch {
        upsert_kf(kfs, rel_t, cur, &ease);
        ch = true;
    }

    if !kfs.is_empty() {
        ui.add_space(4.0);
        let mut del_i = None;
        ui.horizontal_wrapped(|ui| {
            for (i, k) in kfs.iter().enumerate() {
                if ui.small_button(format!("◆ {:.2}s", k.time)).clicked() { jump_to = Some(k.time); }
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
    // Restore original starts first so dragging back smoothly un-pushes neighbors
    macro_rules! push_track {
        ($vec:expr) => {
            for c in $vec.iter_mut() {
                if c.id == id {
                    c.start = new_start;
                    c.layer = new_layer;
                } else if let Some(&os) = orig_starts.get(&c.id) {
                    c.start = os;
                }
            }
            if magnet {
                let mut same_layer: Vec<usize> = $vec.iter().enumerate().filter(|(_, c)| c.layer == new_layer).map(|(i, _)| i).collect();
                same_layer.sort_by(|&a, &b| $vec[a].start.partial_cmp(&$vec[b].start).unwrap_or(std::cmp::Ordering::Equal));
                let mut cursor = 0.0_f64;
                for i in same_layer {
                    if $vec[i].start < cursor - 1e-4 {
                        $vec[i].start = (cursor * 1000.0).round() / 1000.0;
                    }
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
