use crate::model::{clamp_f64, eval_animation, eval_keyframes, parse_hex_color, LyricCue, LyricToken};
use fontdue::{Font, FontSettings};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct FontEntry {
    pub id: String,
    pub label: String,
    #[allow(dead_code)]
    pub path: PathBuf,
    #[allow(dead_code)]
    pub group: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct TextEffectInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub sample: &'static str,
    pub top_col: [u8; 3],
    pub bot_col: [u8; 3],
    pub accent_col: [u8; 3],
}

pub const TEXT_EFFECTS: &[TextEffectInfo] = &[
    TextEffectInfo { id: "none", name: "Mặc định", sample: "Abc", top_col: [240, 240, 245], bot_col: [200, 200, 210], accent_col: [120, 120, 130] },
    TextEffectInfo { id: "chrome", name: "Chrome 3D", sample: "CHROME", top_col: [255, 255, 255], bot_col: [110, 132, 162], accent_col: [175, 220, 255] },
    TextEffectInfo { id: "gold", name: "Luxury Gold", sample: "GOLD", top_col: [255, 242, 178], bot_col: [178, 118, 28], accent_col: [255, 198, 72] },
    TextEffectInfo { id: "neon_cyan", name: "Cyber Neon", sample: "CYBER", top_col: [230, 255, 255], bot_col: [0, 235, 245], accent_col: [0, 220, 235] },
    TextEffectInfo { id: "neon_pink", name: "Tokyo Pink", sample: "TOKYO", top_col: [255, 232, 248], bot_col: [255, 72, 188], accent_col: [255, 45, 170] },
    TextEffectInfo { id: "glitch_rgb", name: "Glitch RGB", sample: "GLITCH", top_col: [255, 255, 255], bot_col: [0, 245, 255], accent_col: [255, 45, 95] },
    TextEffectInfo { id: "extrude_3d", name: "3D Pop", sample: "3D POP", top_col: [255, 244, 92], bot_col: [255, 146, 36], accent_col: [220, 48, 72] },
    TextEffectInfo { id: "sunset", name: "Sunset", sample: "SUNSET", top_col: [255, 102, 152], bot_col: [255, 210, 72], accent_col: [255, 92, 132] },
    TextEffectInfo { id: "synthwave", name: "80s Synth", sample: "SYNTH", top_col: [255, 62, 196], bot_col: [48, 228, 255], accent_col: [168, 78, 255] },
    TextEffectInfo { id: "fire", name: "Blaze Fire", sample: "BLAZE", top_col: [255, 58, 32], bot_col: [255, 248, 165], accent_col: [255, 125, 20] },
    TextEffectInfo { id: "ice", name: "Frost Ice", sample: "FROST", top_col: [255, 255, 255], bot_col: [58, 172, 255], accent_col: [130, 232, 255] },
    TextEffectInfo { id: "hollow", name: "Hollow Neon", sample: "OUTLINE", top_col: [18, 22, 28], bot_col: [18, 22, 28], accent_col: [0, 232, 238] },
    TextEffectInfo { id: "retro_poster", name: "Retro Poster", sample: "VINTAGE", top_col: [255, 244, 214], bot_col: [240, 218, 174], accent_col: [215, 76, 54] },
];

pub struct FontEngine {
    pub vietnamese: Vec<FontEntry>,
    pub builtin: Vec<FontEntry>,
    pub english: Vec<FontEntry>,
    pub svn: Vec<FontEntry>,
    paths: HashMap<String, PathBuf>,
    cache: HashMap<String, Font>,
}

impl FontEngine {
    pub fn new(builtin_dir: &Path, svn_dir: &Path) -> Self {
        let builtin_defs = [
            ("sans", "Be Vietnam Sans", "BeVietnamPro-Regular.ttf"),
            ("sans_bold", "Be Vietnam Bold", "BeVietnamPro-Bold.ttf"),
            ("serif_italic", "Playfair Italic", "PlayfairDisplay-BoldItalic.ttf"),
            ("serif_bold", "Playfair Bold", "PlayfairDisplay-Bold.ttf"),
            ("poetic_serif", "Cormorant Thơ mộng", "CormorantGaramond-SemiBoldItalic.ttf"),
            ("charm", "Charm Viết tay", "Charm-Bold.ttf"),
            ("dancing", "Dancing Script", "DancingScript-Bold.ttf"),
            ("script", "WindSong Thư pháp", "WindSong-Medium.ttf"),
            ("anton", "Anton Impact", "Anton-Regular.ttf"),
            ("wide_bold", "Unbounded Bản rộng", "Unbounded-Bold.ttf"),
            ("thin", "Barlow Mảnh", "BarlowCondensed-ExtraLight.ttf"),
            ("mono_italic", "JetBrains Mono", "JetBrainsMono-Italic.ttf"),
            ("jp_mincho", "Shippori Mincho (JP)", "ShipporiMincho-Medium.ttf"),
            ("jp_brush", "Yuji Syuku Cọ Nhật (JP)", "YujiSyuku-Regular.ttf"),
        ];

        let english_defs = [
            ("en_bebas", "Bebas Neue · Poster", "BebasNeue-Regular.ttf"),
            ("en_cinzel", "Cinzel Bold · Cinema", "Cinzel-Bold.ttf"),
            ("en_syne", "Syne ExtraBold · Y2K", "Syne-ExtraBold.ttf"),
            ("en_orbitron", "Orbitron · Cyberpunk", "Orbitron-Bold.ttf"),
            ("en_montserrat", "Montserrat Black · Viral", "Montserrat-Black.ttf"),
            ("en_abril", "Abril Fatface · Vogue", "AbrilFatface-Regular.ttf"),
            ("en_greatvibes", "Great Vibes · Signature", "GreatVibes-Regular.ttf"),
            ("en_marker", "Permanent Marker · Street", "PermanentMarker-Regular.ttf"),
            ("en_bungee", "Bungee · 3D Block", "Bungee-Regular.ttf"),
            ("en_pacifico", "Pacifico · Retro Script", "Pacifico-Regular.ttf"),
            ("en_blackops", "Black Ops · Stencil", "BlackOpsOne-Regular.ttf"),
            ("en_monoton", "Monoton · 80s Neon", "Monoton-Regular.ttf"),
            ("en_oswald", "Oswald Bold · Editorial", "Oswald-Bold.ttf"),
        ];

        let vn_soft_defs = [
            // Soft Rounded & CapCut Signature (mềm mại, hiện đại, chuẩn CapCut)
            ("cc_sans_med", "CapCut Sans Mềm · CapCut", "capcut_vn/CapCut Sans Text Medium.otf"),
            ("cc_sans", "CapCut Sans · CapCut", "capcut_vn/CapCut Sans Text.otf"),
            ("cc_sans_bold", "CapCut Sans Đậm · CapCut", "capcut_vn/CapCut Sans Text Bold.otf"),
            ("vn_quicksand", "Quicksand · Bo tròn mềm", "vn_aesthetic/Quicksand-SemiBold.ttf"),
            ("vn_nunito", "Nunito · Bo tròn mượt", "vn_aesthetic/Nunito-SemiBold.ttf"),
            ("vn_baloo2", "Baloo 2 · Tròn dễ thương", "vn_aesthetic/Baloo2-SemiBold.ttf"),
            ("vn_comfortaa", "Comfortaa · Tròn tối giản", "vn_aesthetic/Comfortaa-SemiBold.ttf"),
            ("cc_coiny", "Coiny · CapCut Bầu bĩnh", "capcut_vn/Coiny.ttf"),
            // Handwriting & Chill TikTok Lyric
            ("vn_mali", "Mali · Viết tay cute", "vn_aesthetic/Mali-Medium.ttf"),
            ("vn_mali_italic", "Mali Nghiêng · Viết tay mềm", "vn_aesthetic/Mali-SemiBoldItalic.ttf"),
            ("vn_patrick", "Patrick Hand · Bút bi nhẹ", "vn_aesthetic/PatrickHand-Regular.ttf"),
            ("vn_itim", "Itim · Bút lông tròn", "vn_aesthetic/Itim-Regular.ttf"),
            ("vn_pangolin", "Pangolin · Viết tay chill", "vn_aesthetic/Pangolin-Regular.ttf"),
            ("vn_sriracha", "Sriracha · Cọ mềm tự nhiên", "vn_aesthetic/Sriracha-Regular.ttf"),
            ("cc_amatic", "Amatic SC · CapCut Nét mảnh", "capcut_vn/Amatic SC Bold.ttf"),
            // Dreamy Script & Poetic Soft Serif
            ("vn_merienda", "Merienda · Thư pháp mềm", "vn_aesthetic/Merienda-SemiBold.ttf"),
            ("vn_pattaya", "Pattaya · Cọ mượt TikTok", "vn_aesthetic/Pattaya-Regular.ttf"),
            ("vn_lobster", "Lobster · Retro uyển chuyển", "vn_aesthetic/Lobster-Regular.ttf"),
            ("vn_lora_italic", "Lora Nghiêng · Thơ mộng", "vn_aesthetic/Lora-MediumItalic.ttf"),
            ("vn_fraunces", "Fraunces Nghiêng · Cổ điển mềm", "vn_aesthetic/Fraunces-SemiBoldItalic.ttf"),
            ("vn_philosopher", "Philosopher · Thanh thoát", "vn_aesthetic/Philosopher-Italic.ttf"),
            // Modern Smooth & CapCut Editorial
            ("vn_jakarta", "Plus Jakarta · Hiện đại mịn", "vn_aesthetic/PlusJakartaSans-SemiBold.ttf"),
            ("vn_bricolage", "Bricolage · Đương đại mềm", "vn_aesthetic/BricolageGrotesque-SemiBold.ttf"),
            ("cc_godia", "Godia · CapCut Mềm gọn", "capcut_vn/Godia SemiCondensed.ttf"),
            ("cc_imbue", "Imbue · CapCut Cao thanh", "capcut_vn/Imbue 100pt Medium.ttf"),
            ("cc_xanh_mono", "Xanh Mono · CapCut Retro", "capcut_vn/Xanh Mono Regular.ttf"),
            ("cc_cabin", "Cabin · CapCut Nhẹ gọn", "capcut_vn/Cabin Condensed Regular.ttf"),
            ("cc_ralewe", "ZT Neue Ralewe · CapCut Bìa", "capcut_vn/ZT Neue Ralewe Black Expanded.ttf"),
            ("cc_sigmar", "Sigmar One · CapCut Nổi bật", "capcut_vn/Sigmar One Regular.ttf"),
            ("cc_montserrat", "Montserrat · CapCut Hiện đại", "capcut_vn/Montserrat Bold.otf"),
        ];

        let mut vietnamese = Vec::new();
        let mut builtin = Vec::new();
        let mut english = Vec::new();
        let mut paths = HashMap::new();

        for (id, label, rel_file) in vn_soft_defs {
            let p = builtin_dir.join(rel_file);
            if p.exists() {
                paths.insert(id.to_string(), p.clone());
                vietnamese.push(FontEntry { id: id.into(), label: label.into(), path: p, group: "VN" });
            }
        }
        for (id, label, file) in builtin_defs {
            let p = builtin_dir.join(file);
            if p.exists() {
                paths.insert(id.to_string(), p.clone());
                builtin.push(FontEntry { id: id.into(), label: label.into(), path: p.clone(), group: "VN/JP" });
                // Also surface our softest poetic builtins inside the curated Vietnamese tab
                if matches!(id, "poetic_serif" | "charm" | "dancing" | "script") {
                    vietnamese.push(FontEntry { id: id.into(), label: label.into(), path: p, group: "VN" });
                }
            }
        }
        for (id, label, file) in english_defs {
            let p = builtin_dir.join(file);
            if p.exists() {
                paths.insert(id.to_string(), p.clone());
                english.push(FontEntry { id: id.into(), label: label.into(), path: p, group: "EN" });
            }
        }

        let mut svn = Vec::new();
        if svn_dir.exists() {
            if let Ok(rd) = fs::read_dir(svn_dir) {
                let mut files: Vec<(String, PathBuf)> = rd
                    .flatten()
                    .filter_map(|e| {
                        let p = e.path();
                        let name = e.file_name().to_string_lossy().to_string();
                        let lower = name.to_lowercase();
                        if lower.ends_with(".ttf") || lower.ends_with(".otf") {
                            Some((name, p))
                        } else {
                            None
                        }
                    })
                    .collect();
                files.sort_by(|a, b| a.0.cmp(&b.0));
                for (name, p) in files {
                    let id = format!("svn:{}", name);
                    let label = name
                        .trim_end_matches(".ttf")
                        .trim_end_matches(".TTF")
                        .trim_end_matches(".otf")
                        .trim_end_matches(".OTF")
                        .to_string();
                    paths.insert(id.clone(), p.clone());
                    svn.push(FontEntry { id, label, path: p, group: "SVN" });
                }
            }
        }

        Self { vietnamese, builtin, english, svn, paths, cache: HashMap::new() }
    }

    pub fn load_ui_vietnamese_font_bytes(&self) -> Option<Vec<u8>> {
        if let Some(p) = self.paths.get("sans") {
            if let Ok(b) = fs::read(p) {
                return Some(b);
            }
        }
        for win_f in ["C:\\Windows\\Fonts\\segoeui.ttf", "C:\\Windows\\Fonts\\arial.ttf"] {
            if let Ok(b) = fs::read(win_f) {
                return Some(b);
            }
        }
        None
    }

    pub fn load_ui_jp_font_bytes(&self) -> Option<Vec<u8>> {
        if let Some(p) = self.paths.get("jp_mincho") {
            if let Ok(b) = fs::read(p) {
                return Some(b);
            }
        }
        None
    }

    pub fn font_label<'a>(&'a self, id: &'a str) -> &'a str {
        self.vietnamese
            .iter()
            .chain(self.english.iter())
            .chain(self.builtin.iter())
            .chain(self.svn.iter())
            .find(|f| f.id == id)
            .map(|f| f.label.as_str())
            .unwrap_or(id)
    }

    pub fn font_path(&self, id: &str) -> Option<&PathBuf> {
        self.paths.get(id).or_else(|| self.paths.get("sans"))
    }

    fn ensure_loaded(&mut self, id: &str) -> String {
        let target = if self.paths.contains_key(id) { id.to_string() } else { "sans".to_string() };
        if !self.cache.contains_key(&target) {
            if let Some(p) = self.paths.get(&target).cloned() {
                if let Ok(bytes) = fs::read(&p) {
                    if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                        self.cache.insert(target.clone(), font);
                    }
                }
            }
        }
        for fb in ["sans", "jp_mincho"] {
            if !self.cache.contains_key(fb) {
                if let Some(p) = self.paths.get(fb).cloned() {
                    if let Ok(bytes) = fs::read(&p) {
                        if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                            self.cache.insert(fb.to_string(), font);
                        }
                    }
                }
            }
        }
        target
    }

    fn measure_str(&self, font_id: &str, size: f32, text: &str, letter_spacing: f32) -> f32 {
        let mut w = 0.0_f32;
        let chars: Vec<char> = text.chars().collect();
        for (i, &ch) in chars.iter().enumerate() {
            if let Some(font) = self.pick_font_for_char(font_id, ch) {
                let m = font.metrics(ch, size);
                w += m.advance_width;
                if i + 1 < chars.len() {
                    w += letter_spacing;
                }
            }
        }
        w
    }

    fn pick_font_for_char(&self, primary: &str, ch: char) -> Option<&Font> {
        if let Some(f) = self.cache.get(primary) {
            if f.lookup_glyph_index(ch) != 0 || ch.is_whitespace() {
                return Some(f);
            }
        }
        if let Some(f) = self.cache.get("jp_mincho") {
            if f.lookup_glyph_index(ch) != 0 {
                return Some(f);
            }
        }
        self.cache.get("sans")
    }

    pub fn render_lyrics_onto(
        &mut self,
        cues: &[LyricCue],
        t: f64,
        w: usize,
        h: usize,
        res_scale: f32,
        rgba: &mut [u8],
    ) -> Vec<(String, (f32, f32, f32, f32))> {
        let mut indices: Vec<usize> = (0..cues.len()).collect();
        indices.sort_by_key(|&i| cues[i].layer);
        let mut boxes = Vec::new();
        let rs = res_scale.clamp(0.25, 8.0);

        for idx in indices {
            let cue = &cues[idx];
            let rel_t = t - cue.start;
            if rel_t < 0.0 || rel_t >= cue.duration {
                continue;
            }
            if let Some(bx) = self.render_one_cue(cue, rel_t, w, h, rs, rgba) {
                boxes.push((cue.id.clone(), bx));
            }
        }
        boxes
    }

    fn render_one_cue(
        &mut self,
        cue: &LyricCue,
        rel_t: f64,
        w: usize,
        h: usize,
        res_scale: f32,
        rgba: &mut [u8],
    ) -> Option<(f32, f32, f32, f32)> {
        let dur = cue.duration.max(0.05);
        let mut kf = eval_keyframes(&cue.keyframes, rel_t);
        let an = eval_animation(cue, rel_t, dur);
        kf.x += an.dx;
        kf.y += an.dy;
        kf.scale *= an.scale;
        kf.glow *= an.glow;

        let has_op_kf = cue.keyframes.iter().any(|k| k.opacity.is_some()) || cue.anim_out != "none";
        let auto_fade = if has_op_kf || dur - rel_t > 0.12 || dur < 0.25 {
            1.0
        } else {
            clamp_f64((dur - rel_t) / 0.12, 0.0, 1.0)
        };
        let master_alpha = clamp_f64(kf.opacity * an.opacity * auto_fade, 0.0, 1.0) as f32;
        if master_alpha <= 0.01 {
            return None;
        }

        if cue.blackout > 0.01 {
            let bo = clamp_f64(cue.blackout * master_alpha as f64, 0.0, 1.0) as f32;
            let inv = 1.0 - bo;
            for px in rgba.chunks_exact_mut(4) {
                px[0] = (px[0] as f32 * inv) as u8;
                px[1] = (px[1] as f32 * inv) as u8;
                px[2] = (px[2] as f32 * inv) as u8;
            }
        }

        let base_font_id = self.ensure_loaded(&cue.base_font);
        let ov_font_id = cue.overlay_font.as_deref().map(|s| self.ensure_loaded(s));
        let mut tok_fonts: Vec<String> = Vec::with_capacity(cue.tokens.len());
        for tk in &cue.tokens {
            let fid = tk.font.as_deref().unwrap_or(&base_font_id);
            tok_fonts.push(self.ensure_loaded(fid));
        }
        let mut acc_fonts: Vec<String> = Vec::with_capacity(cue.stacked_accents.len());
        for acc in &cue.stacked_accents {
            let fid = acc.font.as_deref().unwrap_or("anton");
            acc_fonts.push(self.ensure_loaded(fid));
        }

        let scale_f = (kf.scale as f32).clamp(0.15, 3.5) * res_scale;
        let cx = w as f32 * 0.5 + kf.x as f32 * res_scale;
        let cy = h as f32 * 0.5 + (cue.y_offset + kf.y) as f32 * res_scale;
        let base_sz = (cue.base_size as f32 * scale_f).max(8.0);
        let spacing = (cue.spacing.unwrap_or(cue.base_size * 0.32) as f32) * scale_f;

        let need_layer = kf.rotation.abs() > 0.1 || an.blur > 0.3;
        let mut scratch = if need_layer { vec![0u8; w * h * 4] } else { Vec::new() };
        let target: &mut [u8] = if need_layer { &mut scratch } else { rgba };

        // 1. CapCut Text Background Plate
        if cue.plate_opacity > 0.01 && !cue.tokens.is_empty() {
            let mut total_w = 0.0_f32;
            for (i, tk) in cue.tokens.iter().enumerate() {
                let txt = if tk.uppercase { tk.text.to_uppercase() } else { tk.text.clone() };
                let tsz = (tk.size.unwrap_or(cue.base_size) as f32 * scale_f).max(8.0);
                let ls = tk.letter_spacing.unwrap_or(0.0) as f32 * scale_f;
                total_w += self.measure_str(&tok_fonts[i], tsz, &txt, ls);
            }
            total_w += spacing * cue.tokens.len().saturating_sub(1) as f32;
            let pw = total_w + 40.0 * scale_f;
            let ph = base_sz * 1.55;
            let col = parse_hex_color(&cue.plate_color);
            let pa = (cue.plate_opacity as f32 * master_alpha).clamp(0.0, 1.0);
            draw_rounded_rect(
                target, w, h,
                cx - pw * 0.5, cy - ph * 0.5, pw, ph,
                (cue.plate_radius as f32 * scale_f).max(0.0),
                col, pa,
            );
        }

        // 2. Calligraphy Overlay behind main lyrics
        if let Some(ref ov_txt) = cue.overlay_text {
            let ov_ap = cue.overlay_appear.unwrap_or(0.0);
            if !ov_txt.is_empty() && rel_t >= ov_ap {
                let p = crate::model::apply_easing((rel_t - ov_ap) / 0.18, "ease_out") as f32;
                let fid = ov_font_id.as_deref().unwrap_or(&base_font_id);
                let osz = (cue.overlay_size.unwrap_or(136.0) as f32 * scale_f).max(12.0);
                let ocol = parse_hex_color(cue.overlay_color.as_deref().unwrap_or("#ffd2eb"));
                let oglow = parse_hex_color(cue.overlay_glow.as_deref().unwrap_or("#ff6ec3"));
                let oalpha = (cue.overlay_opacity.unwrap_or(0.82) as f32) * p * master_alpha;
                let oy = cy + (cue.overlay_y_offset.unwrap_or(-4.0) as f32) * scale_f;
                let ow = self.measure_str(fid, osz, ov_txt, 0.0);
                let baseline_y = oy + osz * 0.30;
                self.draw_styled_text(
                    target, w, h, fid, osz, ov_txt, cx - ow * 0.5, baseline_y,
                    ocol, oglow, (cue.overlay_glow_radius.unwrap_or(18.0) * kf.glow) as f32 * scale_f,
                    oalpha, 0.0, [0, 0, 0], 0.0, false, false, false, "none",
                );
            }
        }

        // 3. Stacked Accents
        for (i, acc) in cue.stacked_accents.iter().enumerate() {
            if !acc.text.is_empty() && rel_t >= acc.appear_offset {
                let p = crate::model::apply_easing((rel_t - acc.appear_offset) / 0.14, "ease_out") as f32;
                let asz = (acc.size.unwrap_or(80.0) as f32 * (0.9 + 0.1 * p) * scale_f).max(10.0);
                let acol = parse_hex_color(acc.color.as_deref().unwrap_or("#ff2d4e"));
                let aglow = parse_hex_color(acc.glow_color.as_deref().unwrap_or("#eb0f37"));
                let aalpha = (acc.opacity.unwrap_or(0.9) as f32) * p * master_alpha;
                let aw = self.measure_str(&acc_fonts[i], asz, &acc.text, 0.0);
                let ax = cx + acc.dx as f32 * scale_f - aw * 0.5;
                let ay = cy + acc.dy as f32 * scale_f + asz * 0.32;
                self.draw_styled_text(
                    target, w, h, &acc_fonts[i], asz, &acc.text, ax, ay,
                    acol, aglow, (acc.glow_radius.unwrap_or(16.0) * kf.glow) as f32 * scale_f,
                    aalpha, 0.0, [0, 0, 0], 0.0, false, false, false, "none",
                );
            }
        }

        // 4. Main Kinetic Tokens
        let mut box_w = 0.0_f32;
        let mut box_h = base_sz * 1.35;

        if cue.mode == "centered" && cue.tokens.len() == 1 {
            let tk = &cue.tokens[0];
            if rel_t >= tk.appear_offset {
                let p = crate::model::apply_easing((rel_t - tk.appear_offset) / 0.14, "ease_out") as f32;
                let txt = if tk.uppercase { tk.text.to_uppercase() } else { tk.text.clone() };
                let tsz = (tk.size.unwrap_or(cue.base_size) as f32 * scale_f).max(8.0);
                let ls = tk.letter_spacing.unwrap_or(0.0) as f32 * scale_f;
                let tw = self.measure_str(&tok_fonts[0], tsz, &txt, ls);
                box_w = tw;
                box_h = tsz * 1.25;
                self.draw_token(target, w, h, tk, &tok_fonts[0], &txt, tsz, ls, cx - tw * 0.5, cy + tsz * 0.32, p * master_alpha, kf.glow as f32, scale_f);
            }
        } else if !cue.tokens.is_empty() {
            let vis: Vec<(usize, &LyricToken, String, f32, f32, f32)> = cue
                .tokens
                .iter()
                .enumerate()
                .filter(|(_, tk)| rel_t >= tk.appear_offset)
                .map(|(i, tk)| {
                    let txt = if tk.uppercase { tk.text.to_uppercase() } else { tk.text.clone() };
                    let tsz = (tk.size.unwrap_or(cue.base_size) as f32 * scale_f).max(8.0);
                    let ls = tk.letter_spacing.unwrap_or(0.0) as f32 * scale_f;
                    let tw = self.measure_str(&tok_fonts[i], tsz, &txt, ls);
                    (i, tk, txt, tsz, ls, tw)
                })
                .collect();

            if !vis.is_empty() {
                let total_w: f32 = vis.iter().map(|v| v.5).sum::<f32>() + spacing * vis.len().saturating_sub(1) as f32;
                let max_sz = vis.iter().map(|v| v.3).fold(base_sz, f32::max);
                box_w = total_w;
                box_h = max_sz * 1.35;
                let baseline_y = cy + base_sz * 0.32;
                let mut x = cx - total_w * 0.5;
                for (i, tk, txt, tsz, ls, tw) in vis {
                    let p = crate::model::apply_easing((rel_t - tk.appear_offset) / 0.10, "ease_out") as f32;
                    let ty = baseline_y + (tk.dy.unwrap_or(0.0) as f32) * scale_f;
                    self.draw_token(target, w, h, tk, &tok_fonts[i], &txt, tsz, ls, x, ty, p * master_alpha, kf.glow as f32, scale_f);
                    x += tw + spacing;
                }
            }
        }

        if need_layer {
            if an.blur > 0.3 {
                let brad = ((an.blur as f32 * 0.6 * res_scale).round() as usize).clamp(1, 14);
                blur_rgba_alpha(&mut scratch, w, h, brad);
            }
            composite_layer_rotated(rgba, &scratch, w, h, cx, cy, kf.rotation as f32);
        }

        if box_w > 0.0 { Some((cx, cy, box_w, box_h)) } else { None }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_token(
        &self,
        rgba: &mut [u8],
        w: usize,
        h: usize,
        tk: &LyricToken,
        font_id: &str,
        txt: &str,
        size: f32,
        ls: f32,
        x: f32,
        baseline_y: f32,
        alpha: f32,
        glow_mult: f32,
        scale_f: f32,
    ) {
        let col = parse_hex_color(tk.color.as_deref().unwrap_or("#ffffff"));
        let gcol = parse_hex_color(tk.glow_color.as_deref().unwrap_or("#ffffff"));
        let grad = (tk.glow_radius.unwrap_or(10.0) as f32) * glow_mult * scale_f;
        let sw = (tk.stroke_width.unwrap_or(0.0) as f32) * scale_f;
        let scol = parse_hex_color(tk.stroke_color.as_deref().unwrap_or("#000000"));
        let is_bold = tk.bold || tk.weight.unwrap_or(400) >= 700;
        let fx = tk.effect.as_deref().unwrap_or("none");
        self.draw_styled_text(
            rgba, w, h, font_id, size, txt, x, baseline_y,
            col, gcol, grad, alpha, sw, scol, ls, is_bold, tk.italic, tk.underline, fx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_styled_text(
        &self,
        rgba: &mut [u8],
        w: usize,
        h: usize,
        font_id: &str,
        size: f32,
        text: &str,
        start_x: f32,
        baseline_y: f32,
        color: [u8; 3],
        glow_color: [u8; 3],
        glow_radius: f32,
        alpha: f32,
        stroke_width: f32,
        stroke_color: [u8; 3],
        letter_spacing: f32,
        bold: bool,
        italic: bool,
        underline: bool,
        effect: &str,
    ) {
        if alpha <= 0.01 || text.is_empty() {
            return;
        }
        struct PlacedGlyph {
            gx: i32,
            gy: i32,
            gw: usize,
            gh: usize,
            bitmap: Vec<u8>,
        }
        let mut glyphs = Vec::new();
        let mut pen_x = start_x;
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;

        for ch in text.chars() {
            let Some(font) = self.pick_font_for_char(font_id, ch) else { continue; };
            let (metrics, bitmap) = font.rasterize(ch, size);
            let gx = (pen_x + metrics.xmin as f32).round() as i32;
            let gy = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;
            if metrics.width > 0 && metrics.height > 0 {
                min_x = min_x.min(gx);
                min_y = min_y.min(gy);
                max_x = max_x.max(gx + metrics.width as i32);
                max_y = max_y.max(gy + metrics.height as i32);
                glyphs.push(PlacedGlyph { gx, gy, gw: metrics.width, gh: metrics.height, bitmap });
            }
            pen_x += metrics.advance_width + letter_spacing;
        }
        if glyphs.is_empty() {
            return;
        }

        let glow_r = (glow_radius.round() as i32).clamp(0, 22);
        let stroke_r = (stroke_width.round() as i32).clamp(0, 8);
        let fx_pad = if effect != "none" { 18 } else { 4 };
        let pad = glow_r.max(stroke_r).max(fx_pad) + 4;
        let bx0 = min_x - pad;
        let by0 = min_y - pad;
        let bw = ((max_x - min_x) + pad * 2).max(1) as usize;
        let bh = ((max_y - min_y) + pad * 2).max(1) as usize;
        let glyph_y0 = (min_y - by0).max(0) as usize;
        let glyph_h = (max_y - min_y).max(1) as usize;
        let glyph_x0 = (min_x - bx0).max(0) as usize;
        let glyph_w = (max_x - min_x).max(1) as usize;

        let mut mask = vec![0u8; bw * bh];
        let shear = if italic { 0.22_f32 } else { 0.0 };
        for g in &glyphs {
            for ry in 0..g.gh {
                let shear_dx = ((g.gh as f32 - ry as f32) * shear).round() as i32;
                let dy = g.gy + ry as i32 - by0;
                if dy < 0 || dy >= bh as i32 { continue; }
                let row = dy as usize * bw;
                for rx in 0..g.gw {
                    let v = g.bitmap[ry * g.gw + rx];
                    if v == 0 { continue; }
                    let dx = g.gx + rx as i32 + shear_dx - bx0;
                    if dx >= 0 && dx < bw as i32 {
                        let idx = row + dx as usize;
                        mask[idx] = mask[idx].max(v);
                        if bold && (dx + 1) < bw as i32 {
                            mask[idx + 1] = mask[idx + 1].max(v);
                        }
                    }
                }
            }
        }

        // Helper for separable bloom
        let paint_bloom = |rgba: &mut [u8], col: [u8; 3], rad: usize, strength: f32| {
            let mut gbuf = mask.clone();
            let mut tmp = vec![0u8; bw * bh];
            let r = rad.clamp(1, 22);
            box_blur_h(&gbuf, bw, bh, r, &mut tmp);
            box_blur_v(&tmp, bw, bh, r, &mut gbuf);
            blit_mask(rgba, w, h, &gbuf, bw, bh, bx0, by0, col, (alpha * strength).min(1.0));
        };

        // --- Studio Text Effects Pipeline ---
        match effect {
            "chrome" => {
                // Soft ice-blue outer aura + metallic beveled edge + specular horizon chrome gradient
                paint_bloom(rgba, [130, 195, 255], (glow_r as usize).max(8), 0.55);
                let depth = (size * 0.045).round().clamp(2.0, 6.0) as i32;
                for d in (1..=depth).rev() {
                    blit_mask(rgba, w, h, &mask, bw, bh, bx0 + d, by0 + d, [22, 30, 44], alpha * 0.72);
                }
                let rim = dilate_mask(&mask, bw, bh, 2);
                blit_mask(rgba, w, h, &rim, bw, bh, bx0, by0, [34, 44, 62], alpha * 0.9);
                blit_mask_shaded(rgba, w, h, &mask, bw, bh, bx0, by0, alpha, |_mx, my| {
                    let t = ((my as f32 - glyph_y0 as f32) / glyph_h as f32).clamp(0.0, 1.0);
                    // Classic 3D metallic horizon reflection band
                    if t < 0.28 {
                        lerp_rgb([255, 255, 255], [195, 218, 242], t / 0.28)
                    } else if t < 0.50 {
                        lerp_rgb([195, 218, 242], [58, 72, 96], (t - 0.28) / 0.22)
                    } else if t < 0.58 {
                        lerp_rgb([46, 56, 78], [250, 253, 255], (t - 0.50) / 0.08)
                    } else {
                        lerp_rgb([230, 242, 255], [108, 128, 158], (t - 0.58) / 0.42)
                    }
                });
            }
            "gold" => {
                // Luxury Hollywood Gold: warm amber glow + deep bronze 3D bevel + gold metallic shimmer
                paint_bloom(rgba, [255, 184, 48], (glow_r as usize).max(10), 0.65);
                let depth = (size * 0.05).round().clamp(2.0, 7.0) as i32;
                for d in (1..=depth).rev() {
                    blit_mask(rgba, w, h, &mask, bw, bh, bx0 + d, by0 + d, [72, 42, 8], alpha * 0.85);
                }
                let rim = dilate_mask(&mask, bw, bh, 2);
                blit_mask(rgba, w, h, &rim, bw, bh, bx0, by0, [98, 60, 14], alpha * 0.92);
                blit_mask_shaded(rgba, w, h, &mask, bw, bh, bx0, by0, alpha, |_mx, my| {
                    let t = ((my as f32 - glyph_y0 as f32) / glyph_h as f32).clamp(0.0, 1.0);
                    if t < 0.35 {
                        lerp_rgb([255, 250, 210], [255, 206, 78], t / 0.35)
                    } else if t < 0.55 {
                        lerp_rgb([255, 206, 78], [168, 106, 20], (t - 0.35) / 0.20)
                    } else if t < 0.72 {
                        lerp_rgb([168, 106, 20], [255, 232, 142], (t - 0.55) / 0.17)
                    } else {
                        lerp_rgb([255, 232, 142], [196, 134, 34], (t - 0.72) / 0.28)
                    }
                });
            }
            "neon_cyan" => {
                // Double-pass electric cyan neon tube
                paint_bloom(rgba, [0, 165, 255], 16, 0.78);
                paint_bloom(rgba, [0, 245, 250], 7, 0.95);
                let rim = dilate_mask(&mask, bw, bh, 2);
                blit_mask(rgba, w, h, &rim, bw, bh, bx0, by0, [20, 242, 248], alpha * 0.85);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0, by0, [240, 255, 255], alpha);
            }
            "neon_pink" => {
                // Tokyo Cyberpunk Hot Magenta double neon bloom
                paint_bloom(rgba, [160, 20, 255], 16, 0.75);
                paint_bloom(rgba, [255, 42, 182], 7, 0.95);
                let rim = dilate_mask(&mask, bw, bh, 2);
                blit_mask(rgba, w, h, &rim, bw, bh, bx0, by0, [255, 92, 208], alpha * 0.88);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0, by0, [255, 240, 252], alpha);
            }
            "glitch_rgb" => {
                // Chromatic Aberration RGB Split (TikTok / Edgy English Edit look)
                let shift = (size * 0.065).round().clamp(3.0, 9.0) as i32;
                paint_bloom(rgba, [0, 220, 255], 6, 0.45);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0 - shift, by0 - 1, [0, 245, 255], alpha * 0.90);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0 + shift, by0 + 1, [255, 32, 92], alpha * 0.90);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0, by0, [255, 255, 255], alpha);
            }
            "extrude_3d" => {
                // Bold Diagonal 3D Block Extrusion + Crisp Dark Outline + Vivid Front
                paint_bloom(rgba, [255, 120, 40], 8, 0.45);
                let depth = (size * 0.11).round().clamp(4.0, 12.0) as i32;
                for d in (1..=depth).rev() {
                    let frac = d as f32 / depth as f32;
                    let ext_col = lerp_rgb([225, 58, 78], [72, 14, 34], frac);
                    blit_mask(rgba, w, h, &mask, bw, bh, bx0 + d, by0 + d, ext_col, alpha * 0.96);
                }
                let rim = dilate_mask(&mask, bw, bh, 2);
                blit_mask(rgba, w, h, &rim, bw, bh, bx0, by0, [20, 12, 24], alpha);
                blit_mask_shaded(rgba, w, h, &mask, bw, bh, bx0, by0, alpha, |_mx, my| {
                    let t = ((my as f32 - glyph_y0 as f32) / glyph_h as f32).clamp(0.0, 1.0);
                    lerp_rgb([255, 252, 130], [255, 168, 42], t)
                });
            }
            "sunset" => {
                paint_bloom(rgba, [255, 88, 135], (glow_r as usize).max(10), 0.72);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0 + 2, by0 + 3, [28, 6, 22], alpha * 0.75);
                blit_mask_shaded(rgba, w, h, &mask, bw, bh, bx0, by0, alpha, |mx, my| {
                    let tx = ((mx as f32 - glyph_x0 as f32) / glyph_w as f32).clamp(0.0, 1.0);
                    let ty = ((my as f32 - glyph_y0 as f32) / glyph_h as f32).clamp(0.0, 1.0);
                    let t = (tx * 0.65 + ty * 0.35).clamp(0.0, 1.0);
                    if t < 0.5 {
                        lerp_rgb([255, 78, 152], [255, 138, 72], t * 2.0)
                    } else {
                        lerp_rgb([255, 138, 72], [255, 232, 92], (t - 0.5) * 2.0)
                    }
                });
            }
            "synthwave" => {
                paint_bloom(rgba, [182, 52, 255], (glow_r as usize).max(12), 0.80);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0 + 2, by0 + 3, [18, 6, 36], alpha * 0.80);
                blit_mask_shaded(rgba, w, h, &mask, bw, bh, bx0, by0, alpha, |mx, _my| {
                    let tx = ((mx as f32 - glyph_x0 as f32) / glyph_w as f32).clamp(0.0, 1.0);
                    if tx < 0.5 {
                        lerp_rgb([255, 58, 198], [156, 86, 255], tx * 2.0)
                    } else {
                        lerp_rgb([156, 86, 255], [46, 236, 255], (tx - 0.5) * 2.0)
                    }
                });
            }
            "fire" => {
                paint_bloom(rgba, [255, 76, 18], (glow_r as usize).max(12), 0.82);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0 + 1, by0 + 2, [42, 8, 0], alpha * 0.8);
                blit_mask_shaded(rgba, w, h, &mask, bw, bh, bx0, by0, alpha, |_mx, my| {
                    let ty = ((my as f32 - glyph_y0 as f32) / glyph_h as f32).clamp(0.0, 1.0);
                    if ty < 0.45 {
                        lerp_rgb([255, 48, 22], [255, 146, 20], ty / 0.45)
                    } else {
                        lerp_rgb([255, 146, 20], [255, 252, 186], (ty - 0.45) / 0.55)
                    }
                });
            }
            "ice" => {
                paint_bloom(rgba, [92, 212, 255], (glow_r as usize).max(10), 0.75);
                let rim = dilate_mask(&mask, bw, bh, 1);
                blit_mask(rgba, w, h, &rim, bw, bh, bx0, by0, [18, 66, 118], alpha * 0.78);
                blit_mask_shaded(rgba, w, h, &mask, bw, bh, bx0, by0, alpha, |_mx, my| {
                    let ty = ((my as f32 - glyph_y0 as f32) / glyph_h as f32).clamp(0.0, 1.0);
                    if ty < 0.45 {
                        lerp_rgb([255, 255, 255], [176, 238, 255], ty / 0.45)
                    } else {
                        lerp_rgb([176, 238, 255], [48, 148, 255], (ty - 0.45) / 0.55)
                    }
                });
            }
            "hollow" => {
                // Hollow Luminous Outline (transparent center, crisp glowing ring!)
                let ring_r = (stroke_r as usize).max(2).clamp(2, 5);
                let dilated = dilate_mask(&mask, bw, bh, ring_r);
                let mut ring = vec![0u8; bw * bh];
                for i in 0..ring.len() {
                    ring[i] = dilated[i].saturating_sub(mask[i]);
                }
                let mut gbuf = ring.clone();
                let mut tmp = vec![0u8; bw * bh];
                let gr = (glow_r as usize).clamp(4, 14);
                box_blur_h(&gbuf, bw, bh, gr, &mut tmp);
                box_blur_v(&tmp, bw, bh, gr, &mut gbuf);
                blit_mask(rgba, w, h, &gbuf, bw, bh, bx0, by0, glow_color, (alpha * 0.9).min(1.0));
                blit_mask(rgba, w, h, &ring, bw, bh, bx0, by0, color, alpha);
            }
            "retro_poster" => {
                // Editorial Vintage Poster: crisp zero-blur hard drop shadow + warm cream face
                let sh = (size * 0.08).round().clamp(3.0, 8.0) as i32;
                blit_mask(rgba, w, h, &mask, bw, bh, bx0 + sh + 1, by0 + sh + 1, [18, 12, 14], alpha * 0.92);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0 + sh - 1, by0 + sh - 1, [216, 74, 52], alpha * 0.95);
                let rim = dilate_mask(&mask, bw, bh, 1);
                blit_mask(rgba, w, h, &rim, bw, bh, bx0, by0, [24, 18, 20], alpha * 0.85);
                blit_mask(rgba, w, h, &mask, bw, bh, bx0, by0, [255, 244, 214], alpha);
            }
            _ => {
                // Default solid + neon glow + optional stroke
                if glow_r > 0 {
                    paint_bloom(rgba, glow_color, glow_r as usize, 0.92);
                }
                blit_mask(rgba, w, h, &mask, bw, bh, bx0 + 1, by0 + 2, [0, 0, 0], alpha * 0.65);
                if stroke_r > 0 {
                    let smask = dilate_mask(&mask, bw, bh, stroke_r as usize);
                    blit_mask(rgba, w, h, &smask, bw, bh, bx0, by0, stroke_color, alpha);
                }
                blit_mask(rgba, w, h, &mask, bw, bh, bx0, by0, color, alpha);
            }
        }

        // Optional Underline
        if underline {
            let uy = (baseline_y + 4.0).round() as i32;
            let uh = (size * 0.055).max(2.0).round() as i32;
            let ux0 = start_x.round() as i32;
            let ux1 = (pen_x - letter_spacing).round() as i32;
            for yy in uy..(uy + uh) {
                if yy < 0 || yy >= h as i32 { continue; }
                for xx in ux0.max(0)..ux1.min(w as i32) {
                    blend_pixel(rgba, (yy as usize * w + xx as usize) * 4, color, alpha);
                }
            }
        }
    }
}

#[inline]
fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}

fn box_blur_h(src: &[u8], w: usize, h: usize, r: usize, tmp: &mut [u8]) {
    let win = (2 * r + 1) as u32;
    for y in 0..h {
        let row = y * w;
        let mut sum: u32 = src[row] as u32 * (r as u32 + 1);
        for i in 1..=r {
            sum += src[row + i.min(w - 1)] as u32;
        }
        for x in 0..w {
            tmp[row + x] = (sum / win).min(255) as u8;
            let add_i = (x + r + 1).min(w - 1);
            let sub_i = x.saturating_sub(r);
            sum = sum + src[row + add_i] as u32 - src[row + sub_i] as u32;
        }
    }
}

fn box_blur_v(src: &[u8], w: usize, h: usize, r: usize, dst: &mut [u8]) {
    let win = (2 * r + 1) as u32;
    for x in 0..w {
        let mut sum: u32 = src[x] as u32 * (r as u32 + 1);
        for i in 1..=r {
            sum += src[i.min(h - 1) * w + x] as u32;
        }
        for y in 0..h {
            dst[y * w + x] = (sum / win).min(255) as u8;
            let add_y = (y + r + 1).min(h - 1);
            let sub_y = y.saturating_sub(r);
            sum = sum + src[add_y * w + x] as u32 - src[sub_y * w + x] as u32;
        }
    }
}

fn dilate_mask(src: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    let mut tmp = vec![0u8; w * h];
    let mut dst = vec![0u8; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut mx = 0u8;
            for xx in x.saturating_sub(r)..=(x + r).min(w - 1) {
                mx = mx.max(src[row + xx]);
            }
            tmp[row + x] = mx;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut mx = 0u8;
            for yy in y.saturating_sub(r)..=(y + r).min(h - 1) {
                mx = mx.max(tmp[yy * w + x]);
            }
            dst[y * w + x] = mx;
        }
    }
    dst
}

#[allow(clippy::too_many_arguments)]
fn blit_mask(
    rgba: &mut [u8],
    w: usize,
    h: usize,
    mask: &[u8],
    mw: usize,
    mh: usize,
    ox: i32,
    oy: i32,
    col: [u8; 3],
    alpha: f32,
) {
    for my in 0..mh {
        let dy = oy + my as i32;
        if dy < 0 || dy >= h as i32 { continue; }
        let drow = dy as usize * w;
        let mrow = my * mw;
        for mx in 0..mw {
            let mv = mask[mrow + mx];
            if mv == 0 { continue; }
            let dx = ox + mx as i32;
            if dx < 0 || dx >= w as i32 { continue; }
            let a = (mv as f32 / 255.0) * alpha;
            blend_pixel(rgba, (drow + dx as usize) * 4, col, a);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_mask_shaded<F: Fn(usize, usize) -> [u8; 3]>(
    rgba: &mut [u8],
    w: usize,
    h: usize,
    mask: &[u8],
    mw: usize,
    mh: usize,
    ox: i32,
    oy: i32,
    alpha: f32,
    shader: F,
) {
    for my in 0..mh {
        let dy = oy + my as i32;
        if dy < 0 || dy >= h as i32 { continue; }
        let drow = dy as usize * w;
        let mrow = my * mw;
        for mx in 0..mw {
            let mv = mask[mrow + mx];
            if mv == 0 { continue; }
            let dx = ox + mx as i32;
            if dx < 0 || dx >= w as i32 { continue; }
            let col = shader(mx, my);
            let a = (mv as f32 / 255.0) * alpha;
            blend_pixel(rgba, (drow + dx as usize) * 4, col, a);
        }
    }
}

#[inline]
fn blend_pixel(rgba: &mut [u8], off: usize, col: [u8; 3], a: f32) {
    let dst_a = rgba[off + 3] as f32 / 255.0;
    if dst_a >= 0.999 {
        let inv = 1.0 - a;
        rgba[off] = (rgba[off] as f32 * inv + col[0] as f32 * a).min(255.0) as u8;
        rgba[off + 1] = (rgba[off + 1] as f32 * inv + col[1] as f32 * a).min(255.0) as u8;
        rgba[off + 2] = (rgba[off + 2] as f32 * inv + col[2] as f32 * a).min(255.0) as u8;
        rgba[off + 3] = 255;
    } else {
        // Porter-Duff SrcOver for transparent scratch layers (rotation / blur_in / blur_out)
        let out_a = a + dst_a * (1.0 - a);
        if out_a <= 1e-4 {
            return;
        }
        let inv_da = dst_a * (1.0 - a);
        rgba[off] = ((col[0] as f32 * a + rgba[off] as f32 * inv_da) / out_a).clamp(0.0, 255.0) as u8;
        rgba[off + 1] = ((col[1] as f32 * a + rgba[off + 1] as f32 * inv_da) / out_a).clamp(0.0, 255.0) as u8;
        rgba[off + 2] = ((col[2] as f32 * a + rgba[off + 2] as f32 * inv_da) / out_a).clamp(0.0, 255.0) as u8;
        rgba[off + 3] = (out_a * 255.0).clamp(0.0, 255.0) as u8;
    }
}

fn blur_rgba_alpha(rgba: &mut [u8], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 {
        return;
    }
    let rad = radius.min(14);
    let mut tmp = vec![0u8; w * h * 4];
    let win = (rad * 2 + 1) as u32;
    // Premultiply before blurring so transparent black pixels never darken edges
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        px[0] = ((px[0] as u32 * a) / 255) as u8;
        px[1] = ((px[1] as u32 * a) / 255) as u8;
        px[2] = ((px[2] as u32 * a) / 255) as u8;
    }
    for y in 0..h {
        let row = y * w * 4;
        let mut s = [0u32; 4];
        for dx in -(rad as isize)..=(rad as isize) {
            let sx = dx.clamp(0, w as isize - 1) as usize;
            let o = row + sx * 4;
            for c in 0..4 { s[c] += rgba[o + c] as u32; }
        }
        for x in 0..w {
            let o = row + x * 4;
            for c in 0..4 { tmp[o + c] = (s[c] / win) as u8; }
            let sub_x = (x as isize - rad as isize).clamp(0, w as isize - 1) as usize;
            let add_x = (x as isize + rad as isize + 1).clamp(0, w as isize - 1) as usize;
            let os = row + sub_x * 4;
            let oa = row + add_x * 4;
            for c in 0..4 { s[c] = s[c] + rgba[oa + c] as u32 - rgba[os + c] as u32; }
        }
    }
    for x in 0..w {
        let mut s = [0u32; 4];
        for dy in -(rad as isize)..=(rad as isize) {
            let sy = dy.clamp(0, h as isize - 1) as usize;
            let o = (sy * w + x) * 4;
            for c in 0..4 { s[c] += tmp[o + c] as u32; }
        }
        for y in 0..h {
            let o = (y * w + x) * 4;
            let a = (s[3] / win).min(255);
            if a > 0 {
                rgba[o] = (((s[0] / win) * 255) / a).min(255) as u8;
                rgba[o + 1] = (((s[1] / win) * 255) / a).min(255) as u8;
                rgba[o + 2] = (((s[2] / win) * 255) / a).min(255) as u8;
                rgba[o + 3] = a as u8;
            } else {
                rgba[o..o + 4].fill(0);
            }
            let sub_y = (y as isize - rad as isize).clamp(0, h as isize - 1) as usize;
            let add_y = (y as isize + rad as isize + 1).clamp(0, h as isize - 1) as usize;
            let os = (sub_y * w + x) * 4;
            let oa = (add_y * w + x) * 4;
            for c in 0..4 { s[c] = s[c] + tmp[oa + c] as u32 - tmp[os + c] as u32; }
        }
    }
}

fn composite_layer_rotated(dst: &mut [u8], src: &[u8], w: usize, h: usize, cx: f32, cy: f32, deg: f32) {
    if deg.abs() <= 0.1 {
        for i in (0..dst.len()).step_by(4) {
            let sa = src[i + 3];
            if sa == 0 { continue; }
            blend_pixel(dst, i, [src[i], src[i + 1], src[i + 2]], sa as f32 / 255.0);
        }
        return;
    }
    let rad = deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let wf = w as f32;
    let hf = h as f32;
    for y in 0..h {
        let dy = y as f32 - cy;
        let row = y * w * 4;
        for x in 0..w {
            let dx = x as f32 - cx;
            // Inverse rotate to sample source
            let sx = dx * cos_a + dy * sin_a + cx;
            let sy = -dx * sin_a + dy * cos_a + cy;
            if sx < 0.0 || sy < 0.0 || sx >= wf - 1.0 || sy >= hf - 1.0 {
                continue;
            }
            let x0 = sx as usize;
            let y0 = sy as usize;
            let fx = sx - x0 as f32;
            let fy = sy - y0 as f32;
            let i00 = (y0 * w + x0) * 4;
            let i10 = i00 + 4;
            let i01 = i00 + w * 4;
            let i11 = i01 + 4;
            let a00 = src[i00 + 3] as f32;
            let a10 = src[i10 + 3] as f32;
            let a01 = src[i01 + 3] as f32;
            let a11 = src[i11 + 3] as f32;
            if a00 + a10 + a01 + a11 < 1.0 {
                continue;
            }
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            let a = (a00 * w00 + a10 * w10 + a01 * w01 + a11 * w11) / 255.0;
            if a <= 0.005 { continue; }
            let sample_c = |c: usize| -> u8 {
                let num = src[i00 + c] as f32 * a00 * w00
                    + src[i10 + c] as f32 * a10 * w10
                    + src[i01 + c] as f32 * a01 * w01
                    + src[i11 + c] as f32 * a11 * w11;
                (num / (a * 255.0)).clamp(0.0, 255.0) as u8
            };
            blend_pixel(dst, row + x * 4, [sample_c(0), sample_c(1), sample_c(2)], a);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_rounded_rect(
    rgba: &mut [u8],
    w: usize,
    h: usize,
    rx: f32,
    ry: f32,
    rw: f32,
    rh: f32,
    radius: f32,
    col: [u8; 3],
    alpha: f32,
) {
    let x0 = rx.floor().max(0.0) as usize;
    let y0 = ry.floor().max(0.0) as usize;
    let x1 = (rx + rw).ceil().min(w as f32).max(0.0) as usize;
    let y1 = (ry + rh).ceil().min(h as f32).max(0.0) as usize;
    let r = radius.min(rw * 0.5).min(rh * 0.5);
    for y in y0..y1 {
        for x in x0..x1 {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let dx = (rx + r - fx).max(0.0).max(fx - (rx + rw - r));
            let dy = (ry + r - fy).max(0.0).max(fy - (ry + rh - r));
            if dx * dx + dy * dy <= r * r {
                blend_pixel(rgba, (y * w + x) * 4, col, alpha);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn english_fonts_and_all_text_effects_render() {
        let user = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\ACER".into());
        let fonts_dir = PathBuf::from(&user)
            .join(".gemini").join("antigravity").join("scratch").join("vibecut-studio").join("fonts");
        if !fonts_dir.exists() {
            return;
        }
        let mut fe = FontEngine::new(&fonts_dir, Path::new("__no_svn__"));
        assert!(fe.english.len() >= 12, "expected >=12 English display fonts, got {}", fe.english.len());
        let fid = fe.ensure_loaded(&fe.english[0].id.clone());
        let (w, h) = (320usize, 120usize);
        for fx in TEXT_EFFECTS {
            let mut buf = vec![0u8; w * h * 4];
            fe.draw_styled_text(
                &mut buf, w, h, &fid, 48.0, "VIBECUT", 20.0, 82.0,
                [255, 255, 255], [0, 229, 255], 12.0, 1.0, 2.0, [0, 0, 0],
                2.0, true, false, false, fx.id,
            );
            let lit = buf.chunks_exact(4).filter(|p| p[0] > 0 || p[1] > 0 || p[2] > 0).count();
            assert!(lit > 40, "effect '{}' rendered too few pixels ({})", fx.id, lit);
        }
    }

    #[test]
    fn lyric_rotation_blur_and_resolution_scaling_render() {
        let user = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\ACER".into());
        let fonts_dir = PathBuf::from(&user)
            .join(".gemini").join("antigravity").join("scratch").join("vibecut-studio").join("fonts");
        if !fonts_dir.exists() {
            return;
        }
        let mut fe = FontEngine::new(&fonts_dir, Path::new("__no_svn__"));
        let mut cue = crate::model::make_simple_cue(0.0, 3.0, "Xin chào");
        cue.anim_in = "blur_in".into();
        cue.keyframes.push(crate::model::Keyframe {
            time: 0.0,
            x: Some(20.0),
            y: Some(-10.0),
            scale: Some(1.1),
            rotation: Some(15.0),
            opacity: Some(1.0),
            glow: Some(1.0),
            easing: Some("linear".into()),
        });
        let cues = vec![cue];

        let mut buf_720 = vec![0u8; 320 * 240 * 4];
        for px in buf_720.chunks_exact_mut(4) { px[3] = 255; }
        let boxes_720 = fe.render_lyrics_onto(&cues, 0.12, 320, 240, 1.0, &mut buf_720);
        assert_eq!(boxes_720.len(), 1);
        let lit_720 = buf_720.chunks_exact(4).filter(|p| p[0] > 5 || p[1] > 5 || p[2] > 5).count();
        assert!(lit_720 > 100);

        let mut buf_2x = vec![0u8; 640 * 480 * 4];
        for px in buf_2x.chunks_exact_mut(4) { px[3] = 255; }
        let boxes_2x = fe.render_lyrics_onto(&cues, 0.5, 640, 480, 2.0, &mut buf_2x);
        assert_eq!(boxes_2x.len(), 1);
        // Box width at 2x resolution must scale proportionally (~2x of 1x box width)
        assert!(boxes_2x[0].1 .2 > boxes_720[0].1 .2 * 1.6);
    }
}
