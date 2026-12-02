use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub font: FontCfg,
    pub theme: ThemeCfg,
    pub bar: BarCfg,
    pub launcher: LauncherCfg,
    pub notifications: NotifCfg,
    pub commands: Commands,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct FontCfg {
    pub family: String,
    pub size: f32,
    pub icon_family: String,
    pub fallback: Vec<String>,
}
impl Default for FontCfg {
    fn default() -> Self {
        Self { family: String::new(), size: 13.0, icon_family: "Symbols Nerd Font".into(), fallback: vec![] }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ThemeCfg {
    pub bg: String,
    pub fg: String,
    pub dim: String,
    pub surface: String,
    pub accent: String,
    pub accent_fg: String,
    pub warn: String,
    pub urgent: String,
    pub good: String,
    pub radius: f32,
}
impl Default for ThemeCfg {
    fn default() -> Self {
        Self {
            bg: "#1e1e2ef2".into(),
            fg: "#cdd6f4".into(),
            dim: "#7f849c".into(),
            surface: "#313244".into(),
            accent: "#89b4fa".into(),
            accent_fg: "#11111b".into(),
            warn: "#f9e2af".into(),
            urgent: "#f38ba8".into(),
            good: "#a6e3a1".into(),
            radius: 10.0,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct BarCfg {
    pub enabled: bool,
    pub position: String,
    pub height: u32,
    pub margin: u32,
    pub radius: f32,
    pub padding: u32,
    pub gap: u32,
    pub pills: bool,
    pub outputs: Vec<String>,
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
    pub clock_format: String,
    pub title_max: u32,
    pub refresh_ms: u64,
    pub cpu_warn: u8,
    pub battery_warn: u8,
    pub tray: bool,
}
impl Default for BarCfg {
    fn default() -> Self {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect();
        Self {
            enabled: true,
            position: "top".into(),
            height: 34,
            margin: 0,
            radius: 0.0,
            padding: 8,
            gap: 6,
            pills: true,
            outputs: vec![],
            left: s(&["workspaces", "window"]),
            center: s(&["clock"]),
            right: s(&["tray", "cpu", "memory", "brightness", "volume", "network", "battery"]),
            clock_format: "%a %d %b  %H:%M".into(),
            title_max: 420,
            refresh_ms: 2000,
            cpu_warn: 85,
            battery_warn: 20,
            tray: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LauncherCfg {
    pub enabled: bool,
    pub width: u32,
    pub row_height: u32,
    pub max_rows: u32,
    pub input_height: u32,
    pub padding: u32,
    pub show_icons: bool,
    pub show_comments: bool,
}
impl Default for LauncherCfg {
    fn default() -> Self {
        Self { enabled: true, width: 640, row_height: 40, max_rows: 8, input_height: 48, padding: 12, show_icons: true, show_comments: true }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct NotifCfg {
    pub enabled: bool,
    pub position: String,
    pub width: u32,
    pub margin: u32,
    pub gap: u32,
    pub max_visible: usize,
    pub max_body_lines: usize,
    pub default_timeout_ms: u64,
    pub critical_timeout_ms: u64,
    pub show_icons: bool,
}
impl Default for NotifCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "top-right".into(),
            width: 360,
            margin: 12,
            gap: 8,
            max_visible: 5,
            max_body_lines: 4,
            default_timeout_ms: 6000,
            critical_timeout_ms: 0,
            show_icons: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Commands {
    pub terminal: String,
    pub volume_up: String,
    pub volume_down: String,
    pub volume_mute: String,
    pub volume_ui: String,
    pub brightness_up: String,
    pub brightness_down: String,
}
impl Default for Commands {
    fn default() -> Self {
        Self {
            terminal: "foot".into(),
            volume_up: "wpctl set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+".into(),
            volume_down: "wpctl set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%-".into(),
            volume_mute: "wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle".into(),
            volume_ui: "pavucontrol".into(),
            brightness_up: "brightnessctl set 5%+".into(),
            brightness_down: "brightnessctl set 5%-".into(),
        }
    }
}

impl Config {
    pub fn default_path() -> PathBuf {
        let base = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
        base.join("rustshell").join("config.toml")
    }

    pub fn load(path: Option<PathBuf>) -> Config {
        let path = path.unwrap_or_else(Self::default_path);
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Config>(&text) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("rustshell: config error in {}: {e}\nrustshell: using defaults", path.display());
                    Config::default()
                }
            },
            Err(_) => Config::default(),
        }
    }
}
