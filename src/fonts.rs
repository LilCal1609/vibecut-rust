use crate::model::{clamp_f64, eval_animation, eval_keyframes, parse_hex_color, LyricCue, LyricToken};
use fontdue::{Font, FontSettings};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct FontEntry {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    pub is_svn: bool,
}

pub struct FontEngine {
    pub builtin: Vec<FontEntry>,
    pub svn: Vec<FontEntry>,
    paths: HashMap<String, PathBuf>,
    cache: HashMap<String, Font>,
}

impl FontEngine {
    pub fn new(builtin_dir: &Path, svn_dir: &Path) -> Self {
        let builtin_defs = [
            ("sans", "Be Vietnam Sans", "BeVietnamPro-Regular.ttf"),
            ("sans_bold", "Be Vietnam Bold", "BeVietnamPro-Bold.ttf"),
            ("serif_italic", "Playfair Italic (Nhấn)", "PlayfairDisplay-BoldItalic.ttf"),
            ("serif_bold", "Playfair Bold", "PlayfairDisplay-Bold.ttf"),
            ("poetic_serif", "Cormorant Thơ mộng", "CormorantGaramond-SemiBoldItalic.ttf"),
            ("charm", "Charm Viết tay đậm", "Charm-Bold.ttf"),
            ("dancing", "Dancing Script", "DancingScript-Bold.ttf"),
            ("script", "WindSong Thư pháp", "WindSong-Medium.ttf"),
            ("anton", "Anton Mạnh (Impact)", "Anton-Regular.ttf"),
            ("wide_bold", "Unbounded Bản rộng", "Unbounded-Bold.ttf"),
            ("thin", "Barlow Cao mảnh", "BarlowCondensed-ExtraLight.ttf"),
            ("mono_italic", "JetBrains Mono Indie", "JetBrainsMono-Italic.ttf"),
            ("jp_mincho", "Shippori Mincho (JP)", "ShipporiMincho-Medium.ttf"),
            ("jp_brush", "Yuji Syuku Cọ Nhật (JP)", "YujiSyuku-Regular.ttf"),
        ];

        let mut builtin = Vec::new();
        let mut paths = HashMap::new();
        for (id, label, file) in builtin_defs {
            let p = builtin_dir.join(file);
            if p.exists() {
                paths.insert(id.to_string(), p.clone());
                builtin.push(FontEntry { id: id.into(), label: label.into(), path: p, is_svn: false });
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
                    svn.push(FontEntry { id, label, path: p, is_svn: true });
                }
            }
        }

        Self { builtin, svn, paths, cache: HashMap::new() }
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

    pub fn get_font(&mut self, id: &str) -> Option<&Font> {
        let resolved_id = if self.paths.contains_key(id) {
            id.to_string()
        } else if self.paths.contains_key("sans") {
            "sans".to_string()
        } else {
            return None;
        };
        if !self.cache.contains_key(&resolved_id) {
            let p = self.paths.get(&resolved_id)?.clone();
            if let Ok(bytes) = fs::read(&p) {
                if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                    self.cache.insert(resolved_id.clone(), font);
                }
            }
        }
        self.cache.get(&resolved_id)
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
        // Also ensure fallback fonts are loaded for CJK/VN fallback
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
            let f = self.pick_font_for_char(font_id, ch);
            if let Some(font) = f {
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

    /// Composite all active lyric cues at timeline `t` directly onto an RGBA framebuffer (`w * h * 4`).
    /// Returns optional bounding box `(cx, cy, bw, bh)` of `selected_id` for CapCut selection frame!
    pub fn render_lyrics_onto(
        &mut self,
        cues: &[LyricCue],
        t: f64,
        w: usize,
        h: usize,
        rgba: &mut [u8],
        selected_id: Option<&str>,
    ) -> Option<(f32, f32, f32, f32)> {
        let mut indices: Vec<usize> = (0..cues.len()).collect();
        indices.sort_by_key(|&i| cues[i].layer);
        let mut selected_box = None;

        for idx in indices {
            let cue = &cues[idx];
            let rel_t = t - cue.start;
            if rel_t < 0.0 || rel_t >= cue.duration {
                continue;
            }
            if let Some(bx) = self.render_one_cue(cue, rel_t, w, h, rgba) {
                if selected_id == Some(cue.id.as_str()) {
                    selected_box = Some(bx);
                }
            }
        }
        selected_box
    }

    fn render_one_cue(
        &mut self,
        cue: &LyricCue,
        rel_t: f64,
        w: usize,
        h: usize,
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

        // Optional blackout tint
        if cue.blackout > 0.01 {
            let bo = clamp_f64(cue.blackout * master_alpha as f64, 0.0, 1.0) as f32;
            let inv = 1.0 - bo;
            for px in rgba.chunks_exact_mut(4) {
                px[0] = (px[0] as f32 * inv) as u8;
                px[1] = (px[1] as f32 * inv) as u8;
                px[2] = (px[2] as f32 * inv) as u8;
            }
        }

        // Pre-ensure all referenced fonts are loaded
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

        let scale_f = (kf.scale as f32).clamp(0.15, 3.5);
        let cx = w as f32 * 0.5 + kf.x as f32;
        let cy = h as f32 * 0.5 + cue.y_offset as f32 + kf.y as f32;
        let base_sz = (cue.base_size as f32 * scale_f).max(8.0);
        let spacing = (cue.spacing.unwrap_or(cue.base_size * 0.32) as f32) * scale_f;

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
                rgba, w, h,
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
                    rgba, w, h, fid, osz, ov_txt, cx - ow * 0.5, baseline_y,
                    ocol, oglow, (cue.overlay_glow_radius.unwrap_or(18.0) * kf.glow) as f32 * scale_f,
                    oalpha, 0.0, [0, 0, 0], 0.0, false, false, false,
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
                    rgba, w, h, &acc_fonts[i], asz, &acc.text, ax, ay,
                    acol, aglow, (acc.glow_radius.unwrap_or(16.0) * kf.glow) as f32 * scale_f,
                    aalpha, 0.0, [0, 0, 0], 0.0, false, false, false,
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
                self.draw_token(rgba, w, h, tk, &tok_fonts[0], &txt, tsz, ls, cx - tw * 0.5, cy + tsz * 0.32, p * master_alpha, kf.glow as f32, scale_f);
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
                    self.draw_token(rgba, w, h, tk, &tok_fonts[i], &txt, tsz, ls, x, ty, p * master_alpha, kf.glow as f32, scale_f);
                    x += tw + spacing;
                }
            }
        }

        if box_w > 0.0 {
            Some((cx, cy, box_w, box_h))
        } else {
            None
        }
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
        self.draw_styled_text(
            rgba, w, h, font_id, size, txt, x, baseline_y,
            col, gcol, grad, alpha, sw, scol, ls, is_bold, tk.italic, tk.underline,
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
    ) {
        if alpha <= 0.01 || text.is_empty() {
            return;
        }
        // Rasterize all glyphs into a tight local alpha mask first so glow & stroke are blazing fast!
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
        let pad = glow_r.max(stroke_r) + 4;
        let bx0 = min_x - pad;
        let by0 = min_y - pad;
        let bw = ((max_x - min_x) + pad * 2).max(1) as usize;
        let bh = ((max_y - min_y) + pad * 2).max(1) as usize;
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

        // 1. Fast separable box-blur neon glow (2 passes ≈ smooth Gaussian!)
        if glow_r > 0 {
            let mut gbuf = mask.clone();
            let mut tmp = vec![0u8; bw * bh];
            let r = (glow_r as usize).max(1);
            box_blur_h(&gbuf, bw, bh, r, &mut tmp);
            box_blur_v(&tmp, bw, bh, r, &mut gbuf);
            // Composite glow
            blit_mask(rgba, w, h, &gbuf, bw, bh, bx0, by0, glow_color, (alpha * 0.92).min(1.0));
        }

        // 2. Subtle dark drop shadow for crisp readability over bright frames
        blit_mask(rgba, w, h, &mask, bw, bh, bx0 + 1, by0 + 2, [0, 0, 0], alpha * 0.65);

        // 3. Optional Outline Stroke
        if stroke_r > 0 {
            let smask = dilate_mask(&mask, bw, bh, stroke_r as usize);
            blit_mask(rgba, w, h, &smask, bw, bh, bx0, by0, stroke_color, alpha);
        }

        // 4. Main crisp glyph fill
        blit_mask(rgba, w, h, &mask, bw, bh, bx0, by0, color, alpha);

        // 5. Optional Underline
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

#[inline]
fn blend_pixel(rgba: &mut [u8], off: usize, col: [u8; 3], a: f32) {
    let inv = 1.0 - a;
    rgba[off] = (rgba[off] as f32 * inv + col[0] as f32 * a).min(255.0) as u8;
    rgba[off + 1] = (rgba[off + 1] as f32 * inv + col[1] as f32 * a).min(255.0) as u8;
    rgba[off + 2] = (rgba[off + 2] as f32 * inv + col[2] as f32 * a).min(255.0) as u8;
    rgba[off + 3] = 255;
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
