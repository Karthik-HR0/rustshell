use crate::gfx::Canvas;
use crate::panel::Panel;
use crate::ui::{Action, Hit, Ui};
use crate::util;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub struct Entry {
    pub id: String,
    pub name: String,
    pub lname: String,
    pub comment: String,
    pub lcomment: String,
    pub exec: String,
    pub icon: String,
    pub terminal: bool,
}

pub struct LState {
    pub apps: Vec<Entry>,
    scanned: Option<Instant>,
    pub query: String,
    pub results: Vec<usize>,
    pub sel: usize,
    pub scroll: usize,
    hist: HashMap<String, u32>,
    hist_loaded: bool,
}

fn state_file() -> PathBuf {
    let base = std::env::var("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/state"));
    base.join("rustshell").join("history")
}

fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut v = vec![PathBuf::from(
        std::env::var("XDG_DATA_HOME").unwrap_or_else(|_| format!("{home}/.local/share")),
    )];
    match std::env::var("XDG_DATA_DIRS") {
        Ok(d) if !d.is_empty() => v.extend(d.split(':').map(PathBuf::from)),
        _ => {
            v.push("/usr/local/share".into());
            v.push("/usr/share".into());
        }
    }
    v.push("/var/lib/flatpak/exports/share".into());
    v.push(PathBuf::from(format!("{home}/.local/share/flatpak/exports/share")));
    v
}

fn clean_exec(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '%' {
            match it.next() {
                Some('%') => out.push('%'),
                _ => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn parse_desktop(path: &Path, id: String) -> Option<Entry> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let (mut name, mut exec, mut icon, mut comment) = (String::new(), String::new(), String::new(), String::new());
    let (mut terminal, mut hidden) = (false, false);
    let mut is_app = true;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            match k {
                "Name" => name = v.to_string(),
                "Exec" => exec = clean_exec(v),
                "Icon" => icon = v.to_string(),
                "Comment" => comment = v.to_string(),
                "Terminal" => terminal = v == "true",
                "NoDisplay" | "Hidden" => hidden |= v == "true",
                "Type" => is_app = v == "Application",
                _ => {}
            }
        }
    }
    if hidden || !is_app || name.is_empty() || exec.is_empty() {
        return None;
    }
    Some(Entry { id, lname: name.to_lowercase(), name, lcomment: comment.to_lowercase(), comment, exec, icon, terminal })
}

fn walk(dir: &Path, depth: u32, seen: &mut HashSet<String>, out: &mut Vec<Entry>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 2 {
                walk(&p, depth + 1, seen, out);
            }
            continue;
        }
        if p.extension().and_then(|x| x.to_str()) != Some("desktop") {
            continue;
        }
        let id = e.file_name().to_string_lossy().to_string();
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(entry) = parse_desktop(&p, id) {
            out.push(entry);
        }
    }
}

fn scan() -> Vec<Entry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for d in data_dirs() {
        walk(&d.join("applications"), 0, &mut seen, &mut out);
    }
    out
}

pub fn fuzzy(q: &str, t: &str) -> Option<i32> {
    if q.is_empty() {
        return Some(0);
    }
    if let Some(pos) = t.find(q) {
        let mut s = 1000 - (pos as i32).min(500);
        if pos == 0 {
            s += 500;
        } else if t.as_bytes()[pos - 1] == b' ' {
            s += 300;
        }
        return Some(s);
    }
    let mut chars = t.char_indices();
    let mut score = 0;
    let mut last: Option<usize> = None;
    for qc in q.chars() {
        loop {
            let (i, tc) = chars.next()?;
            if tc == qc {
                score += 10;
                match last {
                    Some(l) if i == l + 1 => score += 15,
                    None if i == 0 => score += 20,
                    _ => {}
                }
                last = Some(i);
                break;
            }
        }
    }
    Some(score)
}

impl LState {
    pub fn new() -> LState {
        LState { apps: vec![], scanned: None, query: String::new(), results: vec![], sel: 0, scroll: 0, hist: HashMap::new(), hist_loaded: false }
    }

    pub fn open(&mut self) {
        if self.scanned.map_or(true, |t| t.elapsed() > Duration::from_secs(60)) {
            self.apps = scan();
            self.scanned = Some(Instant::now());
        }
        if !self.hist_loaded {
            self.hist_loaded = true;
            if let Ok(t) = fs::read_to_string(state_file()) {
                for l in t.lines() {
                    if let Some((c, id)) = l.split_once('\t') {
                        if let Ok(c) = c.parse() {
                            self.hist.insert(id.to_string(), c);
                        }
                    }
                }
            }
        }
        self.query.clear();
        self.update();
    }

    pub fn update(&mut self) {
        let q = self.query.to_lowercase();
        let mut scored: Vec<(i32, usize)> = Vec::new();
        for (i, a) in self.apps.iter().enumerate() {
            let mut best = fuzzy(&q, &a.lname);
            if best.is_none() && !q.is_empty() && a.lcomment.contains(&q) {
                best = Some(1);
            }
            if let Some(s) = best {
                let f = (*self.hist.get(&a.id).unwrap_or(&0)).min(50) as i32;
                scored.push((s + f * 20, i));
            }
        }
        let apps = &self.apps;
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| apps[a.1].lname.cmp(&apps[b.1].lname)));
        self.results = scored.into_iter().take(100).map(|x| x.1).collect();
        self.sel = 0;
        self.scroll = 0;
    }

    pub fn move_sel(&mut self, d: i32, rows: usize) {
        let n = self.results.len();
        if n == 0 {
            return;
        }
        self.sel = (self.sel as i32 + d).rem_euclid(n as i32) as usize;
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + rows {
            self.scroll = self.sel + 1 - rows;
        }
    }

    pub fn bump(&mut self, id: &str) {
        *self.hist.entry(id.to_string()).or_insert(0) += 1;
        let path = state_file();
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let body: String = self.hist.iter().map(|(k, v)| format!("{v}\t{k}\n")).collect();
        let _ = fs::write(path, body);
    }
}

pub fn launch(exec: &str, terminal: bool, term: &str) {
    let cmd = if terminal { format!("{term} -e {exec}") } else { exec.to_string() };
    util::sh(&format!("{cmd} >/dev/null 2>&1 &"));
}

pub fn size(ui: &Ui, st: &LState) -> (u32, u32) {
    let c = &ui.cfg.launcher;
    let mut rows = st.results.len().min(c.max_rows as usize);
    if rows == 0 && !st.query.trim().is_empty() {
        rows = 1;
    }
    let mut h = c.padding * 2 + c.input_height;
    if rows > 0 {
        h += 8 + rows as u32 * c.row_height;
    }
    (c.width, h)
}

pub fn draw(p: &mut Panel, ui: &Ui, st: &LState) {
    let Some(mut pm) = p.begin() else { return };
    let mut hits = Vec::new();
    {
        let mut cv = Canvas { pm: &mut pm, scale: p.scale.max(1) as f32, fonts: &ui.fonts };
        render(&mut cv, ui, st, p.w as f32, p.h as f32, &mut hits);
    }
    p.hits = hits;
    p.finish(pm);
}

fn render(cv: &mut Canvas, ui: &Ui, st: &LState, w: f32, h: f32, hits: &mut Vec<Hit>) {
    let c = &ui.colors;
    let cfg = &ui.cfg.launcher;
    let fs = ui.cfg.font.size + 2.0;
    let r = ui.cfg.theme.radius + 4.0;
    cv.rrect(0.0, 0.0, w, h, r, c.bg);
    let pad = cfg.padding as f32;
    let ih = cfg.input_height as f32;

    // input box
    cv.rrect(pad, pad, w - pad * 2.0, ih, r - 4.0, c.surface);
    let cy = pad + ih / 2.0;
    let glyph = if ui.fonts.has_icons() { "\u{f002}" } else { ">" };
    cv.text(pad + 14.0, cy, glyph, fs, c.accent);
    let tx = pad + 40.0;
    let used = if st.query.is_empty() {
        cv.text(tx, cy, "Search applications…", fs, c.dim);
        0.0
    } else {
        cv.text(tx, cy, &st.query, fs, c.fg)
    };
    cv.rrect(tx + used + 1.0, cy - fs * 0.7, 2.0, fs * 1.4, 1.0, c.accent);

    // rows
    let rh = cfg.row_height as f32;
    let mut y = pad + ih + 8.0;
    let rows = cfg.max_rows as usize;
    if st.results.is_empty() {
        if !st.query.trim().is_empty() {
            cv.rrect(pad, y, w - pad * 2.0, rh - 2.0, r - 6.0, c.accent);
            let t = ui.fonts.ellipsize(&format!("Run “{}”", st.query.trim()), fs - 1.0, w - pad * 2.0 - 28.0, cv.scale);
            cv.text(pad + 14.0, y + rh / 2.0 - 1.0, &t, fs - 1.0, c.accent_fg);
        }
        return;
    }
    for (k, &idx) in st.results.iter().skip(st.scroll).take(rows).enumerate() {
        let e = &st.apps[idx];
        let abs = st.scroll + k;
        let selected = abs == st.sel;
        if selected {
            cv.rrect(pad, y, w - pad * 2.0, rh - 2.0, r - 6.0, c.accent);
        }
        let (fg, dim) = if selected { (c.accent_fg, c.accent_fg) } else { (c.fg, c.dim) };
        let mut x = pad + 12.0;
        let rcy = y + (rh - 2.0) / 2.0;
        if cfg.show_icons {
            let isz = (rh - 14.0).max(16.0);
            if let Some(img) = ui.icon(&e.icon, 48) {
                cv.image(x, rcy - isz / 2.0, isz, isz, &img);
            }
            x += isz + 10.0;
        }
        let name = ui.fonts.ellipsize(&e.name, fs - 1.0, w * 0.5, cv.scale);
        let nw = cv.text(x, rcy, &name, fs - 1.0, fg);
        if cfg.show_comments && !e.comment.is_empty() {
            let cx = x + nw + 12.0;
            let avail = w - pad - 12.0 - cx;
            if avail > 60.0 {
                let ct = ui.fonts.ellipsize(&e.comment, fs - 3.0, avail, cv.scale);
                cv.text(cx, rcy, &ct, fs - 3.0, dim);
            }
        }
        hits.push(Hit { x0: pad, x1: w - pad, y0: y, y1: y + rh, act: Action::LauncherRow(abs) });
        y += rh;
    }
}
