use crate::config::Config;
use crate::data::Stats;
use crate::gfx::{parse_color, Fonts, Rgba};
use crate::icons;
use crate::niri::NiriState;
use std::{cell::RefCell, collections::HashMap, fmt::Write, rc::Rc};
use tiny_skia::Pixmap;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Workspace(u64),
    Volume,
    Brightness,
    Tray(String),
    Notif(u32),
    LauncherRow(usize),
    None,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
    pub act: Action,
}

pub struct Colors {
    pub bg: Rgba,
    pub fg: Rgba,
    pub dim: Rgba,
    pub surface: Rgba,
    pub accent: Rgba,
    pub accent_fg: Rgba,
    pub warn: Rgba,
    pub urgent: Rgba,
    pub good: Rgba,
}

pub struct TrayItem {
    pub id: String,
    pub title: String,
    pub img: Option<Pixmap>,
}

#[derive(Default)]
pub struct Data {
    pub niri: NiriState,
    pub stats: Stats,
    pub tray: Vec<TrayItem>,
    pub clock: String,
    pub dnd: bool,
}

pub struct Ui {
    pub cfg: Config,
    pub colors: Colors,
    pub fonts: Fonts,
    pub data: Data,
    icons: RefCell<HashMap<(String, u32), Option<Rc<Pixmap>>>>,
}

impl Ui {
    pub fn new(cfg: Config) -> Ui {
        let t = &cfg.theme;
        let colors = Colors {
            bg: parse_color(&t.bg),
            fg: parse_color(&t.fg),
            dim: parse_color(&t.dim),
            surface: parse_color(&t.surface),
            accent: parse_color(&t.accent),
            accent_fg: parse_color(&t.accent_fg),
            warn: parse_color(&t.warn),
            urgent: parse_color(&t.urgent),
            good: parse_color(&t.good),
        };
        let fonts = Fonts::load(&cfg.font.family, &cfg.font.icon_family, &cfg.font.fallback);
        Ui { cfg, colors, fonts, data: Data::default(), icons: RefCell::new(HashMap::new()) }
    }

    /// Themed icon (PNG) as a cached pixmap.
    pub fn icon(&self, name: &str, px: u32) -> Option<Rc<Pixmap>> {
        let key = (name.to_string(), px);
        if let Some(v) = self.icons.borrow().get(&key) {
            return v.clone();
        }
        let v = icons::find(name, px, None, &["apps"]).and_then(|p| icons::load_png(&p)).map(Rc::new);
        self.icons.borrow_mut().insert(key, v.clone());
        v
    }

    pub fn tick_clock(&mut self) -> bool {
        let mut s = String::new();
        let now = chrono::Local::now();
        if write!(s, "{}", now.format(&self.cfg.bar.clock_format)).is_err() {
            s = "bad clock_format".into();
        }
        if s != self.data.clock {
            self.data.clock = s;
            true
        } else {
            false
        }
    }
}
