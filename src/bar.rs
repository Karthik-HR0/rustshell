use crate::data::NetKind;
use crate::gfx::{Canvas, Rgba};
use crate::panel::Panel;
use crate::ui::{Action, Hit, Ui};
use tiny_skia::Pixmap;

enum Part {
    Text(String, Rgba, f32),
    Gap(f32),
    Img(usize, f32), // index into ui.data.tray
}

struct Block {
    parts: Vec<Part>,
    bg: Option<Rgba>,
    pad: f32,
    act: Action,
}

pub fn draw(p: &mut Panel, ui: &Ui) {
    let Some(mut pm) = p.begin() else { return };
    let mut hits = Vec::new();
    {
        let mut cv = Canvas { pm: &mut pm, scale: p.scale.max(1) as f32, fonts: &ui.fonts };
        render(&mut cv, ui, &p.out_name, p.w as f32, p.h as f32, &mut hits);
    }
    p.hits = hits;
    p.finish(pm);
}

fn render(cv: &mut Canvas, ui: &Ui, out: &str, w: f32, h: f32, hits: &mut Vec<Hit>) {
    let cfg = &ui.cfg.bar;
    cv.rrect(0.0, 0.0, w, h, cfg.radius, ui.colors.bg);
    let pad = cfg.padding as f32;
    let gap = cfg.gap as f32;

    let left = blocks(cv, ui, out, &cfg.left, h);
    let center = blocks(cv, ui, out, &cfg.center, h);
    let right = blocks(cv, ui, out, &cfg.right, h);

    let mut x = pad;
    for b in &left {
        x = place(cv, ui, b, x, h, hits) + gap;
    }

    let total = |v: &[Block], cv: &Canvas| -> f32 {
        v.iter().map(|b| bw(cv, ui, b)).sum::<f32>() + gap * v.len().saturating_sub(1) as f32
    };
    let rt = total(&right, cv);
    let mut x = w - pad - rt;
    for b in &right {
        x = place(cv, ui, b, x, h, hits) + gap;
    }

    let ct = total(&center, cv);
    let mut x = (w - ct) / 2.0;
    for b in &center {
        x = place(cv, ui, b, x, h, hits) + gap;
    }
}

fn bw(cv: &Canvas, ui: &Ui, b: &Block) -> f32 {
    let mut w = b.pad * 2.0;
    for p in &b.parts {
        w += match p {
            Part::Text(s, _, px) => cv.tw(s, *px),
            Part::Gap(g) => *g,
            Part::Img(_, sz) => {
                let _ = ui;
                *sz
            }
        };
    }
    w
}

fn place(cv: &mut Canvas, ui: &Ui, b: &Block, x: f32, h: f32, hits: &mut Vec<Hit>) -> f32 {
    let w = bw(cv, ui, b);
    let vpad = 5.0;
    if let Some(bg) = b.bg {
        cv.rrect(x, vpad, w, h - vpad * 2.0, ui.cfg.theme.radius.min((h - vpad * 2.0) / 2.0), bg);
    }
    let cy = h / 2.0;
    let mut px = x + b.pad;
    for p in &b.parts {
        match p {
            Part::Text(s, c, size) => px += cv.text(px, cy, s, *size, *c),
            Part::Gap(g) => px += *g,
            Part::Img(i, sz) => {
                if let Some(item) = ui.data.tray.get(*i) {
                    if let Some(img) = &item.img {
                        let img: &Pixmap = img;
                        cv.image(px, cy - sz / 2.0, *sz, *sz, img);
                    } else {
                        let ch: String = item.title.chars().take(1).collect();
                        cv.text(px + 4.0, cy, &ch, *sz * 0.7, ui.colors.fg);
                    }
                }
                px += *sz;
            }
        }
    }
    if b.act != Action::None {
        hits.push(Hit { x0: x, x1: x + w, y0: 0.0, y1: h, act: b.act.clone() });
    }
    x + w
}

fn ic(ui: &Ui, glyph: &str, label: &str, c: Rgba) -> Part {
    let fs = ui.cfg.font.size;
    if ui.fonts.has_icons() {
        Part::Text(glyph.to_string(), c, fs + 2.0)
    } else {
        Part::Text(label.to_string(), c, fs - 1.0)
    }
}

fn blocks(cv: &Canvas, ui: &Ui, out: &str, names: &[String], bar_h: f32) -> Vec<Block> {
    let c = &ui.colors;
    let fs = ui.cfg.font.size;
    let cfg = &ui.cfg.bar;
    let s = &ui.data.stats;
    let pill = if cfg.pills { Some(c.surface) } else { None };
    let mut v: Vec<Block> = Vec::new();

    let mk = |parts: Vec<Part>, act: Action| Block { parts, bg: pill, pad: 8.0, act };

    for name in names {
        match name.as_str() {
            "workspaces" => {
                for ws in ui.data.niri.workspaces.iter().filter(|w| out.is_empty() || w.output.as_deref() == Some(out)) {
                    let label = ws.name.clone().unwrap_or_else(|| ws.idx.to_string());
                    let (bg, fg) = if ws.active {
                        (Some(c.accent), c.accent_fg)
                    } else if ws.urgent {
                        (Some(c.urgent), c.accent_fg)
                    } else {
                        (None, c.dim)
                    };
                    v.push(Block { parts: vec![Part::Text(label, fg, fs)], bg, pad: 9.0, act: Action::Workspace(ws.id) });
                }
            }
            "window" => {
                if !ui.data.niri.title.is_empty() {
                    let t = ui.fonts.ellipsize(&ui.data.niri.title, fs, cfg.title_max as f32, cv.scale);
                    v.push(Block { parts: vec![Part::Text(t, c.dim, fs)], bg: None, pad: 4.0, act: Action::None });
                }
            }
            "clock" => v.push(mk(vec![Part::Text(ui.data.clock.clone(), c.fg, fs)], Action::None)),
            "cpu" => {
                let col = if s.cpu >= cfg.cpu_warn { c.warn } else { c.fg };
                v.push(mk(vec![ic(ui, "\u{f2db}", "CPU", c.accent), Part::Gap(5.0), Part::Text(format!("{}%", s.cpu), col, fs)], Action::None));
            }
            "memory" => {
                let txt = format!("{:.1}G", s.mem_used_dgib as f32 / 10.0);
                v.push(mk(vec![ic(ui, "\u{f538}", "MEM", c.accent), Part::Gap(5.0), Part::Text(txt, c.fg, fs)], Action::None));
            }
            "brightness" => {
                if let Some(b) = s.brightness {
                    v.push(mk(vec![ic(ui, "\u{f185}", "BRI", c.accent), Part::Gap(5.0), Part::Text(format!("{b}%"), c.fg, fs)], Action::Brightness));
                }
            }
            "volume" => {
                if let Some(vol) = s.volume {
                    let g = if vol.muted { "\u{f026}" } else if vol.pct < 50 { "\u{f027}" } else { "\u{f028}" };
                    let col = if vol.muted { c.dim } else { c.fg };
                    let txt = if vol.muted { "muted".to_string() } else { format!("{}%", vol.pct) };
                    v.push(mk(vec![ic(ui, g, "VOL", c.accent), Part::Gap(5.0), Part::Text(txt, col, fs)], Action::Volume));
                }
            }
            "network" => {
                let parts = match s.net.kind {
                    NetKind::Wifi => {
                        let t = s.net.signal.map(|q| format!("{q}%")).unwrap_or_else(|| "wifi".into());
                        vec![ic(ui, "\u{f1eb}", "WIFI", c.accent), Part::Gap(5.0), Part::Text(t, c.fg, fs)]
                    }
                    NetKind::Ethernet => vec![ic(ui, "\u{f0e8}", "ETH", c.accent), Part::Gap(5.0), Part::Text("wired".into(), c.fg, fs)],
                    NetKind::Down => vec![ic(ui, "\u{f1eb}", "NET", c.dim), Part::Gap(5.0), Part::Text("off".into(), c.dim, fs)],
                };
                v.push(mk(parts, Action::None));
            }
            "battery" => {
                if let Some(b) = s.battery {
                    let g = match b.pct {
                        90..=100 => "\u{f240}",
                        65..=89 => "\u{f241}",
                        40..=64 => "\u{f242}",
                        15..=39 => "\u{f243}",
                        _ => "\u{f244}",
                    };
                    let col = if b.charging { c.good } else if b.pct <= cfg.battery_warn { c.urgent } else { c.fg };
                    let mut parts = vec![ic(ui, g, "BAT", col), Part::Gap(5.0), Part::Text(format!("{}%", b.pct), col, fs)];
                    if b.charging && ui.fonts.has_icons() {
                        parts.push(Part::Gap(3.0));
                        parts.push(Part::Text("\u{f0e7}".into(), c.good, fs));
                    }
                    v.push(mk(parts, Action::None));
                }
            }
            "tray" => {
                let sz = (bar_h * 0.55).round();
                for (i, item) in ui.data.tray.iter().enumerate() {
                    v.push(Block { parts: vec![Part::Img(i, sz)], bg: None, pad: 3.0, act: Action::Tray(item.id.clone()) });
                }
            }
            other => eprintln!("rustshell: unknown bar module '{other}'"),
        }
    }
    v
}
