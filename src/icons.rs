//! Minimal freedesktop icon lookup (PNG only). Results are cached by the caller.
use std::path::PathBuf;

pub fn find(name: &str, want: u32, extra_dir: Option<&str>, cats: &[&str]) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.starts_with('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    if let Some(d) = extra_dir {
        let p = PathBuf::from(format!("{d}/{name}.png"));
        if p.is_file() {
            return Some(p);
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let mut bases = vec![format!("{home}/.local/share/icons"), format!("{home}/.icons")];
    match std::env::var("XDG_DATA_DIRS") {
        Ok(d) if !d.is_empty() => bases.extend(d.split(':').map(|p| format!("{p}/icons"))),
        _ => {
            bases.push("/usr/local/share/icons".into());
            bases.push("/usr/share/icons".into());
        }
    }
    let themes = ["hicolor", "Adwaita", "Papirus", "Papirus-Dark", "breeze", "Numix"];
    let sizes = [want, 48, 64, 32, 128, 256, 24];
    for base in &bases {
        for th in themes {
            for sz in sizes {
                for cat in cats {
                    let a = PathBuf::from(format!("{base}/{th}/{sz}x{sz}/{cat}/{name}.png"));
                    if a.is_file() {
                        return Some(a);
                    }
                    let b = PathBuf::from(format!("{base}/{th}/{cat}/{sz}/{name}.png"));
                    if b.is_file() {
                        return Some(b);
                    }
                }
            }
        }
    }
    let p = PathBuf::from(format!("/usr/share/pixmaps/{name}.png"));
    p.is_file().then_some(p)
}

pub fn load_png(path: &std::path::Path) -> Option<tiny_skia::Pixmap> {
    let bytes = std::fs::read(path).ok()?;
    tiny_skia::Pixmap::decode_png(&bytes).ok()
}
