//! Tiny software renderer: tiny-skia for shapes/images, fontdue for text.
use fontdue::{Font, FontSettings, Metrics};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use tiny_skia::{FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Transform};

pub type Rgba = [u8; 4];

pub fn parse_color(s: &str) -> Rgba {
    let h = s.trim().trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    match h.len() {
        6 => [p(0), p(2), p(4), 255],
        8 => [p(0), p(2), p(4), p(6)],
        _ => [255, 0, 255, 255],
    }
}

struct Glyph {
    m: Metrics,
    bmp: Vec<u8>,
}

pub struct Fonts {
    fonts: Vec<Font>,
    icon: Option<usize>,
    cache: RefCell<HashMap<(usize, char, u32), Rc<Glyph>>>,
}

fn from_db(db: &fontdb::Database, names: &[&str]) -> Option<Font> {
    for n in names {
        if n.is_empty() {
            continue;
        }
        let q = fontdb::Query { families: &[fontdb::Family::Name(*n)], ..Default::default() };
        if let Some(id) = db.query(&q) {
            if let Some(Ok(f)) = db.with_face_data(id, |d, i| {
                Font::from_bytes(d.to_vec(), FontSettings { collection_index: i, ..Default::default() })
            }) {
                return Some(f);
            }
        }
    }
    None
}

impl Fonts {
    pub fn load(family: &str, icon_family: &str, fallback: &[String]) -> Fonts {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut fonts: Vec<Font> = Vec::new();
        let candidates = [family, "Inter", "Noto Sans", "DejaVu Sans", "Liberation Sans", "Cantarell", "Roboto", "Ubuntu", "Arial"];
        match from_db(&db, &candidates) {
            Some(f) => fonts.push(f),
            None => {
                let first = db.faces().next().map(|f| f.id);
                if let Some(id) = first {
                    if let Some(Ok(f)) = db.with_face_data(id, |d, i| {
                        Font::from_bytes(d.to_vec(), FontSettings { collection_index: i, ..Default::default() })
                    }) {
                        fonts.push(f);
                    }
                }
            }
        }
        if fonts.is_empty() {
            eprintln!("rustshell: no usable fonts found on this system");
            std::process::exit(1);
        }
        let mut icon = None;
        let icon_names = [icon_family, "Symbols Nerd Font", "Symbols Nerd Font Mono", "JetBrainsMono Nerd Font", "FiraCode Nerd Font"];
        if let Some(f) = from_db(&db, &icon_names) {
            fonts.push(f);
            icon = Some(fonts.len() - 1);
        }
        for fb in fallback {
            if let Some(f) = from_db(&db, &[fb.as_str()]) {
                fonts.push(f);
            }
        }
        Fonts { fonts, icon, cache: RefCell::new(HashMap::new()) }
    }

    pub fn has_icons(&self) -> bool {
        self.icon.is_some()
    }

    fn pick(&self, c: char) -> usize {
        if self.fonts[0].lookup_glyph_index(c) != 0 {
            return 0;
        }
        for (i, f) in self.fonts.iter().enumerate().skip(1) {
            if f.lookup_glyph_index(c) != 0 {
                return i;
            }
        }
        0
    }

    fn glyph(&self, c: char, px: u32) -> Rc<Glyph> {
        let idx = self.pick(c);
        let key = (idx, c, px);
        if let Some(g) = self.cache.borrow().get(&key) {
            return g.clone();
        }
        let (m, bmp) = self.fonts[idx].rasterize(c, px as f32);
        let g = Rc::new(Glyph { m, bmp });
        self.cache.borrow_mut().insert(key, g.clone());
        g
    }

    fn vmetrics(&self, px: f32) -> (f32, f32) {
        self.fonts[0]
            .horizontal_line_metrics(px)
            .map(|m| (m.ascent, m.descent))
            .unwrap_or((px * 0.8, -px * 0.2))
    }

    /// Width in logical pixels of `s` at logical size `px` when rendered at `scale`.
    pub fn tw(&self, s: &str, px: f32, scale: f32) -> f32 {
        let p = (px * scale).round().max(1.0) as u32;
        s.chars().map(|c| self.glyph(c, p).m.advance_width).sum::<f32>() / scale
    }

    pub fn ellipsize(&self, s: &str, px: f32, maxw: f32, scale: f32) -> String {
        if self.tw(s, px, scale) <= maxw {
            return s.to_string();
        }
        let ew = self.tw("…", px, scale);
        let mut out = String::new();
        for c in s.chars() {
            let mut t = out.clone();
            t.push(c);
            if self.tw(&t, px, scale) + ew > maxw {
                break;
            }
            out = t;
        }
        out.push('…');
        out
    }

    pub fn wrap(&self, s: &str, px: f32, maxw: f32, max_lines: usize, scale: f32) -> Vec<String> {
        let s: String = s.chars().take(600).collect();
        let mut out: Vec<String> = Vec::new();
        for para in s.split('\n') {
            let mut line = String::new();
            for word in para.split_whitespace() {
                let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if self.tw(&cand, px, scale) <= maxw {
                    line = cand;
                    continue;
                }
                if !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                }
                let mut cur = String::new();
                for ch in word.chars() {
                    cur.push(ch);
                    if cur.chars().count() > 1 && self.tw(&cur, px, scale) > maxw {
                        let last = cur.pop().unwrap();
                        out.push(std::mem::take(&mut cur));
                        cur.push(last);
                    }
                }
                line = cur;
            }
            if !line.is_empty() {
                out.push(line);
            }
            if out.len() > max_lines {
                break;
            }
        }
        if out.len() > max_lines {
            out.truncate(max_lines);
            if let Some(last) = out.last_mut() {
                let l = format!("{last}…");
                *last = self.ellipsize(&l, px, maxw, scale);
            }
        }
        out
    }
}

pub struct Canvas<'a> {
    pub pm: &'a mut Pixmap,
    pub scale: f32,
    pub fonts: &'a Fonts,
}

fn rr_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn blit(data: &mut [u8], w: i32, h: i32, gx: i32, gy: i32, gw: usize, gh: usize, bmp: &[u8], col: Rgba) {
    for row in 0..gh as i32 {
        let y = gy + row;
        if y < 0 || y >= h {
            continue;
        }
        for cx in 0..gw as i32 {
            let x = gx + cx;
            if x < 0 || x >= w {
                continue;
            }
            let cov = bmp[row as usize * gw + cx as usize] as u32;
            if cov == 0 {
                continue;
            }
            let a = cov * col[3] as u32 / 255;
            let ia = 255 - a;
            let i = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                data[i + k] = ((col[k] as u32 * a + data[i + k] as u32 * ia) / 255).min(255) as u8;
            }
            data[i + 3] = (a + data[i + 3] as u32 * ia / 255).min(255) as u8;
        }
    }
}

impl<'a> Canvas<'a> {
    pub fn tw(&self, s: &str, px: f32) -> f32 {
        self.fonts.tw(s, px, self.scale)
    }

    pub fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) {
        let s = self.scale;
        if let Some(p) = rr_path(x * s, y * s, w * s, h * s, r * s) {
            let mut paint = Paint::default();
            paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
            paint.anti_alias = true;
            self.pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    /// Draw text vertically centred on `cy`. Returns the logical width drawn.
    pub fn text(&mut self, x: f32, cy: f32, s: &str, px: f32, col: Rgba) -> f32 {
        let ppx = (px * self.scale).round().max(1.0) as u32;
        let (asc, desc) = self.fonts.vmetrics(ppx as f32);
        let base = (cy * self.scale + (asc + desc) / 2.0).round() as i32;
        let start = x * self.scale;
        let mut pen = start;
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let data = self.pm.data_mut();
        for c in s.chars() {
            let g = self.fonts.glyph(c, ppx);
            let gx = pen.round() as i32 + g.m.xmin;
            let gy = base - g.m.ymin - g.m.height as i32;
            blit(data, w, h, gx, gy, g.m.width, g.m.height, &g.bmp, col);
            pen += g.m.advance_width;
        }
        (pen - start) / self.scale
    }

    pub fn image(&mut self, x: f32, y: f32, w: f32, h: f32, img: &Pixmap) {
        let s = self.scale;
        let sx = w * s / img.width() as f32;
        let sy = h * s / img.height() as f32;
        let mut pp = PixmapPaint::default();
        pp.quality = FilterQuality::Bilinear;
        self.pm.draw_pixmap(0, 0, img.as_ref(), &pp, Transform::from_row(sx, 0.0, 0.0, sy, x * s, y * s), None);
    }
}
