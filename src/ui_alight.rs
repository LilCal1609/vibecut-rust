use crate::model::{
    apply_camera_preset, clamp_f64, eval_camera, eval_cubic_bezier, upsert_camera_keyframe,
    CameraKeyframe, CameraTrack, ProjectStore,
};
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Rounding, Sense, Stroke, Ui, Vec2};
use std::sync::{Arc, Mutex};

pub const AM_GREEN: Color32 = Color32::from_rgb(16, 185, 129);
pub const AM_GREEN_DIM: Color32 = Color32::from_rgb(12, 48, 36);
pub const AM_CYAN: Color32 = Color32::from_rgb(34, 211, 238);
pub const AM_GOLD: Color32 = Color32::from_rgb(245, 158, 11);
const CC_TEAL: Color32 = Color32::from_rgb(0, 193, 205);
const CC_TEAL_DIM: Color32 = Color32::from_rgb(14, 46, 50);
const BG_CARD: Color32 = Color32::from_rgb(32, 32, 38);
const BG_CTRL: Color32 = Color32::from_rgb(22, 22, 27);
const BG_HOVER: Color32 = Color32::from_rgb(46, 46, 55);
const BORDER: Color32 = Color32::from_rgb(45, 45, 54);
const TEXT_PRI: Color32 = Color32::from_rgb(236, 237, 242);
const TEXT_SEC: Color32 = Color32::from_rgb(156, 160, 172);
const TEXT_MUT: Color32 = Color32::from_rgb(108, 112, 124);

pub const CAMERA_PRESETS: &[(&str, &str, &str)] = &[
    ("beat_zoom_in", "Đập Beat Zoom Vào", "Phóng cận 1.38× rồi dịu lại"),
    ("zoom_out_reveal", "Bay Ra (Reveal)", "Từ cận 1.65× kéo mượt về gốc"),
    ("pull_far", "Kéo Ra Xa (0.72×)", "Lùi camera xa tạo chiều sâu"),
    ("pan_left_right", "Lia Trái → Phải", "Lia ngang mượt kèm nghiêng nhẹ"),
    ("pan_right_left", "Lia Phải → Trái", "Lia ngược chiều điện ảnh"),
    ("pan_up_down", "Lia Lên → Xuống", "Quét dọc khung hình 2.5D"),
    ("dutch_beat", "Nghiêng Nhịp Beat", "Nghiêng ±9° bật nảy cuốn mắt"),
    ("handheld_float", "Cầm Tay Nhẹ", "Lắc bồng bềnh tự nhiên 2.4s"),
];

pub const BEZIER_PRESETS: &[(&str, [f64; 4])] = &[
    ("Đều", [0.0, 0.0, 1.0, 1.0]),
    ("Mượt", [0.42, 0.0, 0.20, 1.0]),
    ("Giật AM", [0.16, 1.0, 0.30, 1.0]),
    ("Hút mạnh", [0.76, 0.0, 0.24, 1.0]),
    ("Bật nảy", [0.34, 1.45, 0.64, 1.0]),
];

/// Prominent 2-slot mode switcher right in the native Top Bar ("tách ra 2 ô chọn phong cách edit").
pub fn draw_top_mode_switcher(ui: &mut Ui, is_alight: bool) -> Option<bool> {
    let mut switched: Option<bool> = None;
    let total_w = 276.0_f32;
    let h = 28.0_f32;
    let (pill_r, _) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(pill_r, Rounding::same(6.0), Color32::from_rgb(13, 13, 16));
    p.rect_stroke(pill_r, Rounding::same(6.0), Stroke::new(1.0_f32, BORDER));

    let half_w = (total_w - 6.0) * 0.5;
    let r_cc = Rect::from_min_size(Pos2::new(pill_r.min.x + 2.0, pill_r.min.y + 2.0), Vec2::new(half_w, h - 4.0));
    let r_am = Rect::from_min_size(Pos2::new(r_cc.max.x + 2.0, pill_r.min.y + 2.0), Vec2::new(half_w, h - 4.0));

    let resp_cc = ui.interact(r_cc, ui.id().with("mode_cc_slot"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let resp_am = ui.interact(r_am, ui.id().with("mode_am_slot"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);

    // Slot 1: CapCut Pro
    let cc_bg = if !is_alight { CC_TEAL_DIM } else if resp_cc.hovered() { BG_CARD } else { Color32::TRANSPARENT };
    p.rect_filled(r_cc, Rounding::same(4.5), cc_bg);
    if !is_alight {
        p.rect_stroke(r_cc, Rounding::same(4.5), Stroke::new(1.1_f32, CC_TEAL));
    }
    p.circle_filled(Pos2::new(r_cc.min.x + 12.0, r_cc.center().y), 3.6, CC_TEAL);
    p.text(
        Pos2::new(r_cc.min.x + 22.0, r_cc.center().y),
        Align2::LEFT_CENTER,
        "CapCut Pro",
        FontId::proportional(11.5),
        if !is_alight { Color32::WHITE } else { TEXT_SEC },
    );

    // Slot 2: Alight Motion
    let am_bg = if is_alight { AM_GREEN_DIM } else if resp_am.hovered() { BG_CARD } else { Color32::TRANSPARENT };
    p.rect_filled(r_am, Rounding::same(4.5), am_bg);
    if is_alight {
        p.rect_stroke(r_am, Rounding::same(4.5), Stroke::new(1.1_f32, AM_GREEN));
    }
    p.circle_filled(Pos2::new(r_am.min.x + 12.0, r_am.center().y), 3.6, AM_GREEN);
    p.text(
        Pos2::new(r_am.min.x + 22.0, r_am.center().y),
        Align2::LEFT_CENTER,
        "Alight Motion",
        FontId::proportional(11.5),
        if is_alight { Color32::WHITE } else { TEXT_SEC },
    );

    if resp_cc.clicked() && is_alight {
        switched = Some(false);
    }
    if resp_am.clicked() && !is_alight {
        switched = Some(true);
    }
    switched
}

/// Full 2-Card Style Chooser Modal ("tách ra 2 ô chọn phong cách edit") painted natively on GPU.
pub fn draw_mode_picker_modal(ctx: &egui::Context, is_alight: bool, show: &mut bool) -> Option<bool> {
    if !*show {
        return None;
    }
    let mut picked: Option<bool> = None;
    let mut open = true;
    egui::Window::new("Chọn phong cách chỉnh sửa (2 chế độ)")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(660.0, 320.0))
        .show(ctx, |ui| {
            ui.label(RichText::new("Chuyển đổi tức thì bất cứ lúc nào — dùng chung 1 dự án, 1 timeline và bộ xuất GPU MP4.").size(11.5).color(TEXT_SEC));
            ui.add_space(10.0);

            ui.columns(2, |cols| {
                // Card 1: CapCut Pro
                let active_cc = !is_alight;
                let (r1, resp1) = cols[0].allocate_exact_size(Vec2::new(cols[0].available_width(), 248.0), Sense::click());
                let resp1 = resp1.on_hover_cursor(egui::CursorIcon::PointingHand);
                let p1 = cols[0].painter();
                p1.rect_filled(r1, Rounding::same(8.0), if resp1.hovered() { Color32::from_rgb(36, 38, 44) } else { BG_CARD });
                p1.rect_stroke(r1, Rounding::same(8.0), Stroke::new(if active_cc { 1.8_f32 } else { 1.0_f32 }, if active_cc || resp1.hovered() { CC_TEAL } else { BORDER }));

                // Badge + Mini preview illustration
                let b1 = Rect::from_min_size(Pos2::new(r1.min.x + 12.0, r1.min.y + 12.0), Vec2::new(118.0, 18.0));
                p1.rect_filled(b1, Rounding::same(9.0), CC_TEAL_DIM);
                p1.text(b1.center(), Align2::CENTER_CENTER, "Ô 1 · DESKTOP NLE", FontId::proportional(9.5), CC_TEAL);

                let diag1 = Rect::from_min_size(Pos2::new(r1.min.x + 12.0, r1.min.y + 38.0), Vec2::new(r1.width() - 24.0, 86.0));
                p1.rect_filled(diag1, Rounding::same(6.0), Color32::from_rgb(16, 16, 20));
                p1.rect_stroke(diag1, Rounding::same(6.0), Stroke::new(1.0_f32, BORDER));
                let pv1 = Rect::from_center_size(Pos2::new(diag1.center().x, diag1.min.y + 30.0), Vec2::new(110.0, 44.0));
                p1.rect_filled(pv1, Rounding::same(4.0), Color32::from_rgb(10, 10, 12));
                p1.rect_stroke(pv1, Rounding::same(4.0), Stroke::new(1.0_f32, CC_TEAL));
                p1.text(pv1.center(), Align2::CENTER_CENTER, "Video & Lyrics", FontId::proportional(10.5), TEXT_PRI);
                p1.rect_filled(Rect::from_min_size(Pos2::new(diag1.min.x + 12.0, diag1.max.y - 24.0), Vec2::new(96.0, 8.0)), Rounding::same(2.0), CC_TEAL);
                p1.rect_filled(Rect::from_min_size(Pos2::new(diag1.min.x + 114.0, diag1.max.y - 24.0), Vec2::new(84.0, 8.0)), Rounding::same(2.0), Color32::from_rgb(0, 128, 140));
                p1.rect_filled(Rect::from_min_size(Pos2::new(diag1.min.x + 12.0, diag1.max.y - 12.0), Vec2::new(204.0, 7.0)), Rounding::same(2.0), Color32::from_rgb(66, 134, 214));

                p1.text(Pos2::new(r1.min.x + 12.0, r1.min.y + 142.0), Align2::LEFT_CENTER, "CapCut Pro", FontId::proportional(15.0), Color32::WHITE);
                p1.text(Pos2::new(r1.min.x + 12.0, r1.min.y + 165.0), Align2::LEFT_TOP, "Dựng video & lyrics nhanh chuẩn CapCut PC:\n50+ Font Việt/Anh/SVN, 16 Bộ lọc màu,\nChuyển cảnh, Bắt Beat & Timeline đa tầng.", FontId::proportional(11.0), TEXT_SEC);
                p1.text(Pos2::new(r1.min.x + 12.0, r1.max.y - 18.0), Align2::LEFT_CENTER, if active_cc { "Đang sử dụng CapCut Pro" } else { "Mở phong cách CapCut Pro →" }, FontId::proportional(11.5), CC_TEAL);

                if resp1.clicked() {
                    picked = Some(false);
                }

                // Card 2: Alight Motion
                let active_am = is_alight;
                let (r2, resp2) = cols[1].allocate_exact_size(Vec2::new(cols[1].available_width(), 248.0), Sense::click());
                let resp2 = resp2.on_hover_cursor(egui::CursorIcon::PointingHand);
                let p2 = cols[1].painter();
                p2.rect_filled(r2, Rounding::same(8.0), if resp2.hovered() { Color32::from_rgb(30, 40, 38) } else { BG_CARD });
                p2.rect_stroke(r2, Rounding::same(8.0), Stroke::new(if active_am { 1.8_f32 } else { 1.0_f32 }, if active_am || resp2.hovered() { AM_GREEN } else { BORDER }));

                let b2 = Rect::from_min_size(Pos2::new(r2.min.x + 12.0, r2.min.y + 12.0), Vec2::new(138.0, 18.0));
                p2.rect_filled(b2, Rounding::same(9.0), AM_GREEN_DIM);
                p2.text(b2.center(), Align2::CENTER_CENTER, "Ô 2 · CAMERA 2.5D", FontId::proportional(9.5), AM_GREEN);

                let diag2 = Rect::from_min_size(Pos2::new(r2.min.x + 12.0, r2.min.y + 38.0), Vec2::new(r2.width() - 24.0, 86.0));
                p2.rect_filled(diag2, Rounding::same(6.0), Color32::from_rgb(12, 18, 20));
                p2.rect_stroke(diag2, Rounding::same(6.0), Stroke::new(1.0_f32, Color32::from_rgb(28, 62, 54)));
                // Mini camera viewfinder + bezier curve diagram
                let cam_box = Rect::from_min_size(Pos2::new(diag2.min.x + 14.0, diag2.min.y + 12.0), Vec2::new(112.0, 62.0));
                p2.rect_stroke(cam_box, Rounding::same(3.0), Stroke::new(1.3_f32, AM_GREEN));
                let mut path_pts = Vec::new();
                for i in 0..=16 {
                    let t = i as f32 / 16.0;
                    let px = cam_box.min.x + 14.0 + t * 84.0;
                    let py = cam_box.center().y + (t * 4.5).sin() * 14.0;
                    path_pts.push(Pos2::new(px, py));
                }
                p2.add(egui::Shape::line(path_pts, Stroke::new(1.8_f32, AM_CYAN)));
                p2.circle_filled(Pos2::new(cam_box.min.x + 14.0, cam_box.center().y), 3.5, AM_GOLD);
                p2.circle_filled(Pos2::new(cam_box.max.x - 14.0, cam_box.center().y - 12.0), 3.5, AM_GREEN);

                // Mini Bezier box on right half
                let bz_box = Rect::from_min_size(Pos2::new(diag2.max.x - 108.0, diag2.min.y + 12.0), Vec2::new(94.0, 62.0));
                p2.rect_filled(bz_box, Rounding::same(3.0), Color32::from_rgb(16, 24, 28));
                let mut bz_pts = Vec::new();
                for i in 0..=16 {
                    let x = i as f64 / 16.0;
                    let y = eval_cubic_bezier(x, 0.16, 1.0, 0.30, 1.0);
                    bz_pts.push(Pos2::new(bz_box.min.x + 8.0 + x as f32 * 78.0, bz_box.max.y - 10.0 - y as f32 * 42.0));
                }
                p2.add(egui::Shape::line(bz_pts, Stroke::new(2.0_f32, AM_GREEN)));

                p2.text(Pos2::new(r2.min.x + 12.0, r2.min.y + 142.0), Align2::LEFT_CENTER, "Alight Motion", FontId::proportional(15.0), Color32::WHITE);
                p2.text(Pos2::new(r2.min.x + 12.0, r2.min.y + 165.0), Align2::LEFT_TOP, "Đặt Camera 2.5D rồi lia Trái/Phải/Lên/Xuống,\nđẩy Ra xa / Vào gần, xoay góc nghiêng,\nParallax 3D, Motion Blur & Đồ thị Bezier.", FontId::proportional(11.0), TEXT_SEC);
                p2.text(Pos2::new(r2.min.x + 12.0, r2.max.y - 18.0), Align2::LEFT_CENTER, if active_am { "Đang sử dụng Alight Motion" } else { "Mở phong cách Alight Motion →" }, FontId::proportional(11.5), AM_GREEN);

                if resp2.clicked() {
                    picked = Some(true);
                }
            });
        });

    if !open || picked.is_some() {
        *show = false;
    }
    picked
}

/// Upsert or nudge Camera 2.5D keyframe right at `playhead` (used by D-Pad, Canvas Drag, Wheel Zoom, Sliders).
pub fn nudge_camera(
    store: &Arc<Mutex<ProjectStore>>,
    playhead: f64,
    auto_kf: bool,
    selected_kf: &mut Option<usize>,
    dx: f64,
    dy: f64,
    dz: f64,
    drot: f64,
    snapshot: bool,
) {
    let mut st = store.lock().unwrap();
    if snapshot {
        st.snapshot_undo();
    }
    if !st.project.camera.enabled {
        st.project.camera.enabled = true;
        if st.project.camera.keyframes.is_empty() {
            st.project.camera.keyframes.push(CameraKeyframe::default());
        }
    }
    let cur = eval_camera(&st.project.camera, playhead);
    let t = (playhead.max(0.0) * 100.0).round() / 100.0;
    if auto_kf || st.project.camera.keyframes.is_empty() {
        let mut bz = [0.16, 1.0, 0.30, 1.0];
        if let Some(ex) = st.project.camera.keyframes.iter().find(|k| (k.time - t).abs() < 0.04) {
            bz = ex.bezier;
        }
        upsert_camera_keyframe(
            &mut st.project.camera,
            CameraKeyframe {
                time: t,
                x: clamp_f64((cur.x + dx).round(), -480.0, 480.0),
                y: clamp_f64((cur.y + dy).round(), -480.0, 480.0),
                z: ((clamp_f64(cur.zoom + dz, 0.35, 3.5)) * 100.0).round() / 100.0,
                rotation: ((clamp_f64(cur.rotation + drot, -180.0, 180.0)) * 10.0).round() / 10.0,
                bezier: bz,
            },
        );
        *selected_kf = st.project.camera.keyframes.iter().position(|k| (k.time - t).abs() < 0.04);
    } else {
        st.project.camera.keyframes.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        let idx = selected_kf.unwrap_or(0).min(st.project.camera.keyframes.len().saturating_sub(1));
        if let Some(k) = st.project.camera.keyframes.get_mut(idx) {
            k.x = clamp_f64((k.x + dx).round(), -480.0, 480.0);
            k.y = clamp_f64((k.y + dy).round(), -480.0, 480.0);
            k.z = ((clamp_f64(k.z + dz, 0.35, 3.5)) * 100.0).round() / 100.0;
            k.rotation = ((clamp_f64(k.rotation + drot, -180.0, 180.0)) * 10.0).round() / 10.0;
        }
        *selected_kf = Some(idx);
    }
    st.persist();
}

pub fn set_camera_pose_at(
    store: &Arc<Mutex<ProjectStore>>,
    playhead: f64,
    selected_kf: &mut Option<usize>,
    x: f64,
    y: f64,
    z: f64,
    rot: f64,
    snapshot: bool,
) {
    let mut st = store.lock().unwrap();
    if snapshot {
        st.snapshot_undo();
    }
    st.project.camera.enabled = true;
    let t = (playhead.max(0.0) * 100.0).round() / 100.0;
    let bz = st
        .project
        .camera
        .keyframes
        .iter()
        .find(|k| (k.time - t).abs() < 0.04)
        .map(|k| k.bezier)
        .unwrap_or([0.16, 1.0, 0.30, 1.0]);
    upsert_camera_keyframe(
        &mut st.project.camera,
        CameraKeyframe {
            time: t,
            x: clamp_f64(x, -480.0, 480.0),
            y: clamp_f64(y, -480.0, 480.0),
            z: clamp_f64(z, 0.35, 3.5),
            rotation: clamp_f64(rot, -180.0, 180.0),
            bezier: bz,
        },
    );
    *selected_kf = st.project.camera.keyframes.iter().position(|k| (k.time - t).abs() < 0.04);
    st.revision += 1;
    if snapshot {
        st.persist();
    }
}

/// Alight Motion Left Panel: 1-Click Camera 2.5D Motion Presets + Auto-Beat Camera + Bezier Curve Library.
pub fn draw_alight_left_body(
    ui: &mut Ui,
    store: &Arc<Mutex<ProjectStore>>,
    playhead: f64,
    selected_kf: &mut Option<usize>,
) {
    let (cam_enabled, marker_cnt, kf_cnt) = {
        let st = store.lock().unwrap();
        (st.project.camera.enabled, st.project.markers.len(), st.project.camera.keyframes.len())
    };

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.set_width(ui.available_width());

        // Master Camera Card
        egui::Frame::none()
            .fill(BG_CARD)
            .rounding(Rounding::same(6.0))
            .stroke(Stroke::new(1.0_f32, if cam_enabled { AM_GREEN } else { BORDER }))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Camera 2.5D Alight Motion").strong().size(12.5).color(TEXT_PRI));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let lbl = if cam_enabled { "ĐANG BẬT" } else { "ĐANG TẮT" };
                        let btn = egui::Button::new(RichText::new(lbl).strong().size(10.0).color(if cam_enabled { AM_GREEN } else { TEXT_SEC }))
                            .fill(if cam_enabled { AM_GREEN_DIM } else { BG_CTRL })
                            .stroke(Stroke::new(1.0_f32, if cam_enabled { AM_GREEN } else { BORDER }))
                            .rounding(Rounding::same(9.0));
                        if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            let mut st = store.lock().unwrap();
                            st.snapshot_undo();
                            st.project.camera.enabled = !st.project.camera.enabled;
                            if st.project.camera.enabled && st.project.camera.keyframes.is_empty() {
                                st.project.camera.keyframes.push(CameraKeyframe::default());
                            }
                            let on = st.project.camera.enabled;
                            st.persist();
                            st.set_toast(if on { "Đã bật Camera 2.5D" } else { "Đã tắt Camera 2.5D" }, false);
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Đặt mẫu chuyển động Camera tại {:.2}s hoặc kéo trực tiếp trên khung video. ({} mốc hiện có)",
                        playhead, kf_cnt
                    ))
                    .size(11.0)
                    .color(TEXT_SEC),
                );
                ui.add_space(6.0);
                let beat_btn = egui::Button::new(
                    RichText::new(format!("Tự tạo Camera 2.5D theo toàn bộ Beat ({} mốc)", marker_cnt))
                        .strong()
                        .size(11.5)
                        .color(Color32::from_rgb(4, 24, 16)),
                )
                .fill(AM_GREEN)
                .rounding(Rounding::same(5.0))
                .min_size(Vec2::new(ui.available_width(), 30.0));
                if ui.add(beat_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    let mut st = store.lock().unwrap();
                    st.snapshot_undo();
                    let markers = st.project.markers.clone();
                    let added = apply_camera_preset(&mut st.project.camera, "auto_beat_cam", 0.0, &markers);
                    st.persist();
                    st.set_toast(format!("Đã tạo {} mốc Camera 2.5D theo nhịp Beat!", added), false);
                    *selected_kf = Some(0);
                }
            });

        ui.add_space(10.0);
        ui.label(RichText::new("MẪU CHUYỂN ĐỘNG CAMERA (1 CHẠM)").strong().size(10.5).color(TEXT_MUT));
        ui.add_space(5.0);

        let col_w = ((ui.available_width() - 8.0) * 0.5).max(110.0);
        egui::Grid::new("am_presets_grid").num_columns(2).spacing([6.0, 6.0]).show(ui, |ui| {
            for (idx, &(pid, name, desc)) in CAMERA_PRESETS.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(col_w, 52.0), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let p = ui.painter();
                p.rect_filled(r, Rounding::same(5.0), if resp.hovered() { BG_HOVER } else { BG_CARD });
                p.rect_stroke(r, Rounding::same(5.0), Stroke::new(1.0_f32, if resp.hovered() { AM_GREEN } else { BORDER }));
                p.text(Pos2::new(r.min.x + 8.0, r.min.y + 15.0), Align2::LEFT_CENTER, name, FontId::proportional(11.5), TEXT_PRI);
                p.text(Pos2::new(r.min.x + 8.0, r.min.y + 34.0), Align2::LEFT_CENTER, desc, FontId::proportional(9.8), TEXT_SEC);
                if resp.clicked() {
                    let mut st = store.lock().unwrap();
                    st.snapshot_undo();
                    let markers = st.project.markers.clone();
                    let added = apply_camera_preset(&mut st.project.camera, pid, playhead, &markers);
                    st.persist();
                    st.set_toast(format!("Camera: {} ({} mốc)", name, added), false);
                    *selected_kf = st.project.camera.keyframes.len().checked_sub(1);
                }
                if idx % 2 == 1 {
                    ui.end_row();
                }
            }
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let rst = egui::Button::new(RichText::new("Xóa toàn bộ chuyển động Camera").size(11.0).color(Color32::from_rgb(245, 130, 130)))
                .fill(Color32::from_rgb(44, 22, 26))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(120, 46, 52)))
                .rounding(Rounding::same(5.0))
                .min_size(Vec2::new(ui.available_width(), 26.0));
            if ui.add(rst).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let mut st = store.lock().unwrap();
                st.snapshot_undo();
                st.project.camera.keyframes.clear();
                st.project.camera.enabled = false;
                st.persist();
                st.set_toast("Đã đặt lại Camera về mặc định", false);
                *selected_kf = None;
            }
        });
    });
}

/// Alight Motion Right Inspector: Tactile Camera 4-Way D-Pad + Zoom/Roll + Interactive Bezier Graph + Parallax/Motion Blur.
#[allow(clippy::too_many_arguments)]
pub fn draw_alight_right_inspector(
    ui: &mut Ui,
    store: &Arc<Mutex<ProjectStore>>,
    playhead: f64,
    auto_kf: &mut bool,
    cam_step: &mut f64,
    selected_kf: &mut Option<usize>,
    dragging_bz: &mut Option<u8>,
    jump_to_time: &mut Option<f64>,
) {
    let (cam_snap, cur) = {
        let st = store.lock().unwrap();
        let c = st.project.camera.clone();
        let ev = eval_camera(&c, playhead);
        (c, ev)
    };
    let mut kfs_sorted = cam_snap.keyframes.clone();
    kfs_sorted.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    let active_idx = selected_kf
        .filter(|&i| i < kfs_sorted.len())
        .or_else(|| kfs_sorted.iter().position(|k| (k.time - playhead).abs() < 0.06))
        .or_else(|| if !kfs_sorted.is_empty() { Some(0) } else { None });
    let mut cur_bz = active_idx
        .and_then(|i| kfs_sorted.get(i))
        .map(|k| k.bezier)
        .unwrap_or([0.16, 1.0, 0.30, 1.0]);

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.set_width(ui.available_width());

        // 1. Camera Master + D-Pad Card
        egui::Frame::none()
            .fill(BG_CARD)
            .rounding(Rounding::same(6.0))
            .stroke(Stroke::new(1.0_f32, BORDER))
            .inner_margin(egui::Margin::same(9.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let add_btn = egui::Button::new(RichText::new(format!("+ Đặt mốc {:.2}s (C)", playhead)).strong().size(11.0).color(Color32::from_rgb(4, 24, 16)))
                        .fill(AM_GREEN)
                        .rounding(Rounding::same(5.0));
                    if ui.add(add_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        set_camera_pose_at(store, playhead, selected_kf, cur.x, cur.y, cur.zoom, cur.rotation, true);
                        store.lock().unwrap().set_toast(format!("Đã đặt mốc Camera @ {:.2}s", playhead), false);
                    }
                    let ak_btn = egui::Button::new(RichText::new("Tự ghi mốc").size(10.5).color(if *auto_kf { AM_GREEN } else { TEXT_SEC }))
                        .fill(if *auto_kf { AM_GREEN_DIM } else { BG_CTRL })
                        .stroke(Stroke::new(1.0_f32, if *auto_kf { AM_GREEN } else { BORDER }))
                        .rounding(Rounding::same(5.0));
                    if ui.add(ak_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        *auto_kf = !*auto_kf;
                    }
                });

                ui.add_space(7.0);
                // Tactile 3x3 D-Pad on left + Zoom/Roll/Step controls on right
                ui.horizontal(|ui| {
                    // 3x3 D-Pad
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(3.0);
                        let bsz = Vec2::new(34.0, 26.0);
                        ui.horizontal(|ui| {
                            ui.add_space(37.0);
                            if dpad_btn(ui, "↑", bsz, "Lia Camera lên (Shift+↑)").clicked() {
                                nudge_camera(store, playhead, *auto_kf, selected_kf, 0.0, -*cam_step, 0.0, 0.0, true);
                            }
                        });
                        ui.horizontal(|ui| {
                            if dpad_btn(ui, "←", bsz, "Lia Camera sang trái (Shift+←)").clicked() {
                                nudge_camera(store, playhead, *auto_kf, selected_kf, -*cam_step, 0.0, 0.0, 0.0, true);
                            }
                            if dpad_btn(ui, "0,0", bsz, "Đưa Camera về giữa (X=0, Y=0)").clicked() {
                                set_camera_pose_at(store, playhead, selected_kf, 0.0, 0.0, cur.zoom, cur.rotation, true);
                            }
                            if dpad_btn(ui, "→", bsz, "Lia Camera sang phải (Shift+→)").clicked() {
                                nudge_camera(store, playhead, *auto_kf, selected_kf, *cam_step, 0.0, 0.0, 0.0, true);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add_space(37.0);
                            if dpad_btn(ui, "↓", bsz, "Lia Camera xuống (Shift+↓)").clicked() {
                                nudge_camera(store, playhead, *auto_kf, selected_kf, 0.0, *cam_step, 0.0, 0.0, true);
                            }
                        });
                    });

                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                        let half = ((ui.available_width() - 4.0) * 0.5).max(58.0);
                        ui.horizontal(|ui| {
                            if dpad_btn(ui, "- Ra xa", Vec2::new(half, 26.0), "Đẩy Camera ra xa (Zoom Out)").clicked() {
                                nudge_camera(store, playhead, *auto_kf, selected_kf, 0.0, 0.0, -0.15, 0.0, true);
                            }
                            if dpad_btn(ui, "+ Gần", Vec2::new(half, 26.0), "Đẩy Camera vào gần (Zoom In)").clicked() {
                                nudge_camera(store, playhead, *auto_kf, selected_kf, 0.0, 0.0, 0.18, 0.0, true);
                            }
                        });
                        ui.horizontal(|ui| {
                            if dpad_btn(ui, "Xoay -5°", Vec2::new(half, 26.0), "Nghiêng trái 5°").clicked() {
                                nudge_camera(store, playhead, *auto_kf, selected_kf, 0.0, 0.0, 0.0, -5.0, true);
                            }
                            if dpad_btn(ui, "Xoay +5°", Vec2::new(half, 26.0), "Nghiêng phải 5°").clicked() {
                                nudge_camera(store, playhead, *auto_kf, selected_kf, 0.0, 0.0, 0.0, 5.0, true);
                            }
                        });
                        ui.horizontal(|ui| {
                            for step in [20.0_f64, 60.0, 120.0] {
                                let act = (*cam_step - step).abs() < 1.0;
                                let b = egui::Button::new(RichText::new(format!("{}px", step as i32)).size(10.0).color(if act { AM_GREEN } else { TEXT_SEC }))
                                    .fill(if act { AM_GREEN_DIM } else { BG_CTRL })
                                    .stroke(Stroke::new(1.0_f32, if act { AM_GREEN } else { BORDER }))
                                    .rounding(Rounding::same(4.0));
                                if ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    *cam_step = step;
                                }
                            }
                        });
                    });
                });

                ui.add_space(6.0);
                // Precision Sliders for X, Y, Zoom, Roll
                let mut x = cur.x;
                let mut y = cur.y;
                let mut z = cur.zoom;
                let mut rot = cur.rotation;
                let mut ch = false;
                let mut stopped = false;

                let mut cam_slider = |ui: &mut Ui, lbl: &str, v: &mut f64, range: std::ops::RangeInclusive<f64>, fmt: String| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(lbl).size(11.0).color(TEXT_SEC));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(fmt).size(10.5).monospace().color(TEXT_PRI));
                        });
                    });
                    let r = ui.add(egui::Slider::new(v, range).show_value(false));
                    if r.changed() { ch = true; }
                    if r.drag_stopped() { stopped = true; }
                };

                cam_slider(ui, "Ngang (X)", &mut x, -360.0..=360.0, format!("{:.0} px", cur.x));
                cam_slider(ui, "Dọc (Y)", &mut y, -360.0..=360.0, format!("{:.0} px", cur.y));
                cam_slider(ui, "Ra xa ↔ Vào gần (Zoom)", &mut z, 0.40..=3.20, format!("{:.2}×", cur.zoom));
                cam_slider(ui, "Góc nghiêng (Roll)", &mut rot, -45.0..=45.0, format!("{:.1}°", cur.rotation));

                if ch || stopped {
                    set_camera_pose_at(store, playhead, selected_kf, x, y, z, rot, stopped);
                }
            });

        ui.add_space(8.0);

        // 2. Interactive GPU Cubic-Bezier Velocity Graph Editor (Alight Motion signature!)
        egui::Frame::none()
            .fill(BG_CARD)
            .rounding(Rounding::same(6.0))
            .stroke(Stroke::new(1.0_f32, BORDER))
            .inner_margin(egui::Margin::same(9.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Đồ thị tốc độ Bezier (AM)").strong().size(11.5).color(TEXT_PRI));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.2}, {:.2}, {:.2}, {:.2}", cur_bz[0], cur_bz[1], cur_bz[2], cur_bz[3]))
                                .size(9.8)
                                .monospace()
                                .color(AM_CYAN),
                        );
                    });
                });
                ui.add_space(5.0);

                let graph_w = ui.available_width();
                let graph_h = 152.0_f32;
                let (gr, resp) = ui.allocate_exact_size(Vec2::new(graph_w, graph_h), Sense::click_and_drag());
                let p = ui.painter_at(gr);
                p.rect_filled(gr, Rounding::same(5.0), Color32::from_rgb(10, 14, 17));
                p.rect_stroke(gr, Rounding::same(5.0), Stroke::new(1.0_f32, Color32::from_rgb(36, 52, 60)));

                // Generous top/bottom headroom so overshoot y=1.45 never clips!
                let box_r = Rect::from_min_max(
                    Pos2::new(gr.min.x + 26.0, gr.min.y + 38.0),
                    Pos2::new(gr.max.x - 14.0, gr.max.y - 26.0),
                );
                p.rect_filled(box_r, Rounding::ZERO, Color32::from_rgb(14, 20, 24));
                p.rect_stroke(box_r, Rounding::ZERO, Stroke::new(1.0_f32, Color32::from_rgb(34, 48, 56)));
                p.text(Pos2::new(box_r.min.x - 4.0, box_r.min.y), Align2::RIGHT_CENTER, "1.0", FontId::monospace(8.5), TEXT_MUT);
                p.text(Pos2::new(box_r.min.x - 4.0, box_r.max.y), Align2::RIGHT_CENTER, "0.0", FontId::monospace(8.5), TEXT_MUT);

                let to_pt = |nx: f64, ny: f64| -> Pos2 {
                    Pos2::new(
                        box_r.min.x + nx as f32 * box_r.width(),
                        box_r.max.y - ny as f32 * box_r.height(),
                    )
                };
                let p0 = to_pt(0.0, 0.0);
                let p3 = to_pt(1.0, 1.0);
                let p1 = to_pt(cur_bz[0], cur_bz[1]);
                let p2 = to_pt(cur_bz[2], cur_bz[3]);

                // Reference diagonal + tangent arms
                p.line_segment([p0, p3], Stroke::new(1.0_f32, Color32::from_rgb(38, 52, 60)));
                p.line_segment([p0, p1], Stroke::new(1.4_f32, AM_CYAN));
                p.line_segment([p3, p2], Stroke::new(1.4_f32, AM_GOLD));

                // Smooth sampled Bezier curve (32 segments)
                let mut curve = Vec::with_capacity(33);
                for i in 0..=32 {
                    let t = i as f64 / 32.0;
                    let inv = 1.0 - t;
                    let bx = 3.0 * inv * inv * t * cur_bz[0] + 3.0 * inv * t * t * cur_bz[2] + t * t * t;
                    let by = 3.0 * inv * inv * t * cur_bz[1] + 3.0 * inv * t * t * cur_bz[3] + t * t * t;
                    curve.push(to_pt(bx, by));
                }
                p.add(egui::Shape::line(curve, Stroke::new(2.4_f32, AM_GREEN)));

                p.circle_filled(p0, 3.2, TEXT_SEC);
                p.circle_filled(p3, 3.2, TEXT_SEC);
                p.circle_filled(p1, 6.0, AM_CYAN);
                p.circle_stroke(p1, 6.0, Stroke::new(1.5_f32, Color32::from_rgb(8, 22, 26)));
                p.circle_filled(p2, 6.0, AM_GOLD);
                p.circle_stroke(p2, 6.0, Stroke::new(1.5_f32, Color32::from_rgb(26, 16, 4)));

                // Drag handles directly on GPU canvas
                if resp.drag_started() {
                    if let Some(pt) = resp.interact_pointer_pos() {
                        let d1 = pt.distance(p1);
                        let d2 = pt.distance(p2);
                        if d1 <= 18.0 || d2 <= 18.0 {
                            *dragging_bz = Some(if d1 <= d2 { 1 } else { 2 });
                        }
                    }
                }
                if resp.dragged() {
                    if let (Some(h), Some(pt)) = (*dragging_bz, resp.interact_pointer_pos()) {
                        let nx = clamp_f64(((pt.x - box_r.min.x) / box_r.width().max(1.0)) as f64, 0.0, 1.0);
                        let ny = clamp_f64(((box_r.max.y - pt.y) / box_r.height().max(1.0)) as f64, -0.5, 1.55);
                        if h == 1 {
                            cur_bz[0] = (nx * 100.0).round() / 100.0;
                            cur_bz[1] = (ny * 100.0).round() / 100.0;
                        } else {
                            cur_bz[2] = (nx * 100.0).round() / 100.0;
                            cur_bz[3] = (ny * 100.0).round() / 100.0;
                        }
                        apply_bezier_to_active(store, selected_kf, cur_bz, false);
                    }
                }
                if resp.drag_stopped() && dragging_bz.take().is_some() {
                    store.lock().unwrap().persist();
                }

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                    for &(name, bz) in BEZIER_PRESETS {
                        let act = (cur_bz[0] - bz[0]).abs() < 0.02 && (cur_bz[1] - bz[1]).abs() < 0.02 && (cur_bz[2] - bz[2]).abs() < 0.02;
                        let b = egui::Button::new(RichText::new(name).size(10.2).color(if act { AM_GREEN } else { TEXT_SEC }))
                            .fill(if act { AM_GREEN_DIM } else { BG_CTRL })
                            .stroke(Stroke::new(1.0_f32, if act { AM_GREEN } else { BORDER }))
                            .rounding(Rounding::same(4.0));
                        if ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            apply_bezier_to_active(store, selected_kf, bz, true);
                        }
                    }
                });
            });

        ui.add_space(8.0);

        // 3. 2.5D Parallax Depth, Motion Blur & Edge Mirror Card
        egui::Frame::none()
            .fill(BG_CARD)
            .rounding(Rounding::same(6.0))
            .stroke(Stroke::new(1.0_f32, BORDER))
            .inner_margin(egui::Margin::same(9.0))
            .show(ui, |ui| {
                ui.label(RichText::new("Ống kính 2.5D & Chiều sâu").strong().size(11.5).color(TEXT_PRI));
                ui.add_space(4.0);
                let mut par = cam_snap.parallax_depth;
                let mut mb = cam_snap.motion_blur;
                let mut mir = cam_snap.edge_mirror;
                let mut ch = false;
                let mut done = false;

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Chiều sâu Parallax 3D").size(11.0).color(TEXT_SEC));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{}%", (par * 100.0).round() as i32)).size(10.5).monospace().color(TEXT_PRI));
                    });
                });
                let r1 = ui.add(egui::Slider::new(&mut par, 0.0..=1.0).show_value(false));
                if r1.changed() { ch = true; }
                if r1.drag_stopped() { done = true; }

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Mờ chuyển động (Motion Blur)").size(11.0).color(TEXT_SEC));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{}%", (mb * 100.0).round() as i32)).size(10.5).monospace().color(TEXT_PRI));
                    });
                });
                let r2 = ui.add(egui::Slider::new(&mut mb, 0.0..=1.0).show_value(false));
                if r2.changed() { ch = true; }
                if r2.drag_stopped() { done = true; }

                if ui.checkbox(&mut mir, RichText::new("Gương viền tự động (Tiles — không đen góc)").size(11.0).color(TEXT_PRI)).changed() {
                    ch = true;
                    done = true;
                }

                if ch || done {
                    let mut st = store.lock().unwrap();
                    st.project.camera.parallax_depth = par;
                    st.project.camera.motion_blur = mb;
                    st.project.camera.edge_mirror = mir;
                    st.revision += 1;
                    if done { st.persist(); }
                }
            });

        ui.add_space(8.0);

        // 4. Camera Keyframes List
        egui::Frame::none()
            .fill(BG_CARD)
            .rounding(Rounding::same(6.0))
            .stroke(Stroke::new(1.0_f32, BORDER))
            .inner_margin(egui::Margin::same(9.0))
            .show(ui, |ui| {
                ui.label(RichText::new(format!("Các mốc Camera ({})", kfs_sorted.len())).strong().size(11.5).color(TEXT_PRI));
                ui.add_space(4.0);
                if kfs_sorted.is_empty() {
                    ui.label(RichText::new("Chưa có mốc nào. Chọn mẫu bên trái hoặc nhấn '+ Đặt mốc'.").size(10.8).color(TEXT_MUT));
                }
                let mut del_idx: Option<usize> = None;
                for (i, k) in kfs_sorted.iter().enumerate() {
                    let sel = active_idx == Some(i);
                    ui.horizontal(|ui| {
                        let lbl = format!("{:.2}s · ({:.0},{:.0}) · {:.2}×", k.time, k.x, k.y, k.z);
                        let row_btn = egui::Button::new(RichText::new(lbl).monospace().size(10.5).color(if sel { AM_GREEN } else { TEXT_PRI }))
                            .fill(if sel { AM_GREEN_DIM } else { BG_CTRL })
                            .stroke(Stroke::new(1.0_f32, if sel { AM_GREEN } else { BORDER }))
                            .rounding(Rounding::same(4.0));
                        if ui.add(row_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            *selected_kf = Some(i);
                            *jump_to_time = Some(k.time);
                        }
                        if ui.small_button("×").on_hover_text("Xóa mốc Camera này").clicked() {
                            del_idx = Some(i);
                        }
                    });
                }
                if let Some(di) = del_idx {
                    let mut st = store.lock().unwrap();
                    st.snapshot_undo();
                    st.project.camera.keyframes.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
                    if di < st.project.camera.keyframes.len() {
                        st.project.camera.keyframes.remove(di);
                    }
                    st.persist();
                    *selected_kf = st.project.camera.keyframes.len().checked_sub(1);
                }
            });
    });
}

fn apply_bezier_to_active(store: &Arc<Mutex<ProjectStore>>, selected_kf: &mut Option<usize>, bz: [f64; 4], persist: bool) {
    let mut st = store.lock().unwrap();
    if persist {
        st.snapshot_undo();
    }
    if st.project.camera.keyframes.is_empty() {
        st.project.camera.enabled = true;
        st.project.camera.keyframes.push(CameraKeyframe { bezier: bz, ..CameraKeyframe::default() });
        *selected_kf = Some(0);
    } else {
        st.project.camera.keyframes.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        let idx = selected_kf.unwrap_or(0).min(st.project.camera.keyframes.len() - 1);
        st.project.camera.keyframes[idx].bezier = bz;
        *selected_kf = Some(idx);
    }
    st.revision += 1;
    if persist {
        st.persist();
    }
}

fn dpad_btn(ui: &mut Ui, label: &str, size: Vec2, tip: &str) -> egui::Response {
    let b = egui::Button::new(RichText::new(label).strong().size(11.0).color(TEXT_PRI))
        .fill(BG_CTRL)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(Rounding::same(5.0))
        .min_size(size);
    ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

/// Paint the Alight Motion 2.5D Camera Viewfinder + Motion Path + Live HUD directly onto the GPU stage!
pub fn paint_camera_stage_overlay(
    painter: &egui::Painter,
    canvas_rect: Rect,
    pw: usize,
    ph: usize,
    cam_track: &CameraTrack,
    playhead: f64,
) {
    let cam = eval_camera(cam_track, playhead);
    let sx = canvas_rect.width() / (pw.max(1) as f32);
    let sy = canvas_rect.height() / (ph.max(1) as f32);
    let cc = canvas_rect.center();

    // Emerald frame border indicating active Alight Motion Camera Stage
    painter.rect_stroke(canvas_rect, Rounding::ZERO, Stroke::new(1.5_f32, AM_GREEN));

    // Motion path through all Camera Keyframes
    let mut kfs = cam_track.keyframes.clone();
    kfs.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    if kfs.len() >= 2 {
        let t0 = kfs[0].time;
        let t1 = kfs[kfs.len() - 1].time;
        let mut pts = Vec::with_capacity(41);
        for i in 0..=40 {
            let st = t0 + (t1 - t0) * (i as f64 / 40.0);
            let ev = eval_camera(cam_track, st);
            pts.push(Pos2::new(cc.x + ev.x as f32 * sx, cc.y + ev.y as f32 * sy));
        }
        painter.add(egui::Shape::line(pts, Stroke::new(1.8_f32, AM_CYAN)));
    }
    for k in &kfs {
        let kp = Pos2::new(cc.x + k.x as f32 * sx, cc.y + k.y as f32 * sy);
        painter.circle_filled(kp, 4.2, AM_GOLD);
        painter.circle_stroke(kp, 4.2, Stroke::new(1.2_f32, Color32::from_rgb(10, 14, 18)));
    }

    // Center crosshair
    let cur_p = Pos2::new(cc.x + cam.x as f32 * sx, cc.y + cam.y as f32 * sy);
    painter.line_segment([Pos2::new(cur_p.x - 10.0, cur_p.y), Pos2::new(cur_p.x + 10.0, cur_p.y)], Stroke::new(1.5_f32, AM_GREEN));
    painter.line_segment([Pos2::new(cur_p.x, cur_p.y - 10.0), Pos2::new(cur_p.x, cur_p.y + 10.0)], Stroke::new(1.5_f32, AM_GREEN));

    // Bottom floating Camera HUD pill
    let hud_r = Rect::from_min_max(
        Pos2::new(canvas_rect.min.x + 8.0, canvas_rect.max.y - 26.0),
        Pos2::new(canvas_rect.max.x - 8.0, canvas_rect.max.y - 6.0),
    );
    painter.rect_filled(hud_r, Rounding::same(4.0), Color32::from_rgba_unmultiplied(10, 15, 18, 218));
    painter.rect_stroke(hud_r, Rounding::same(4.0), Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(16, 185, 129, 130)));
    painter.text(
        Pos2::new(hud_r.min.x + 8.0, hud_r.center().y),
        Align2::LEFT_CENTER,
        format!("CAM  X: {:.0} · Y: {:.0} · Zoom: {:.2}× · Xoay: {:.1}°", cam.x, cam.y, cam.zoom, cam.rotation),
        FontId::monospace(10.0),
        Color32::from_rgb(209, 250, 229),
    );
    painter.text(
        Pos2::new(hud_r.max.x - 8.0, hud_r.center().y),
        Align2::RIGHT_CENTER,
        "Kéo khung hình để lia Camera · Lăn chuột để Zoom",
        FontId::proportional(9.8),
        TEXT_SEC,
    );
}
