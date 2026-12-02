use crate::gfx::Canvas;
use crate::msg::{Msg, NotifyIn};
use crate::panel::Panel;
use crate::ui::{Action, Hit, Ui};
use calloop::channel::Sender;
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{
        atomic::{AtomicU32, Ordering},
        Mutex,
    },
    time::Instant,
};
use tiny_skia::Pixmap;
use zbus::{
    interface,
    zvariant::{OwnedValue, Value},
};

pub struct Notif {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub icon: String,
    pub urgency: u8,
    pub expires: Option<Instant>,
    pub default_action: bool,
}

// ---------------------------------------------------------------- D-Bus side

struct Server {
    tx: Mutex<Sender<Msg>>,
    next: AtomicU32,
}

#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<String> {
        ["body", "body-markup", "actions", "icon-static", "persistence"].iter().map(|s| s.to_string()).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 { replaces_id } else { self.next.fetch_add(1, Ordering::Relaxed) };
        let urgency = hints
            .get("urgency")
            .map(|v| match &**v {
                Value::U8(u) => *u,
                _ => 1,
            })
            .unwrap_or(1);
        let str_hint = |k: &str| -> Option<String> {
            hints.get(k).and_then(|v| match &**v {
                Value::Str(s) => Some(s.to_string()),
                _ => None,
            })
        };
        let mut icon = app_icon;
        if icon.is_empty() {
            icon = str_hint("image-path").or_else(|| str_hint("image_path")).or_else(|| str_hint("desktop-entry")).unwrap_or_default();
        }
        if let Some(p) = icon.strip_prefix("file://") {
            icon = p.to_string();
        }
        let default_action = actions.chunks(2).any(|c| c.first().map(|s| s == "default").unwrap_or(false));
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(Msg::Notify(NotifyIn { id, app: app_name, icon, summary, body, urgency, timeout_ms: expire_timeout, default_action }));
        }
        id
    }

    fn close_notification(&self, id: u32) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(Msg::CloseNotify(id));
        }
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("rustshell".into(), "rustshell".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";

/// Claims org.freedesktop.Notifications. Fails if mako/dunst/etc. already own it.
pub fn start(tx: Sender<Msg>) -> zbus::Result<zbus::blocking::Connection> {
    let conn = zbus::blocking::Connection::session()?;
    conn.object_server().at(PATH, Server { tx: Mutex::new(tx), next: AtomicU32::new(1) })?;
    conn.request_name(IFACE)?;
    Ok(conn)
}

pub fn emit_closed(conn: &zbus::blocking::Connection, id: u32, reason: u32) {
    let _ = conn.emit_signal(None::<&str>, PATH, IFACE, "NotificationClosed", &(id, reason));
}

pub fn emit_action(conn: &zbus::blocking::Connection, id: u32, key: &str) {
    let _ = conn.emit_signal(None::<&str>, PATH, IFACE, "ActionInvoked", &(id, key));
}

// ------------------------------------------------------------------ drawing

pub fn strip_markup(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'")
}

struct Laid {
    id: u32,
    h: f32,
    title: String,
    lines: Vec<String>,
    icon: Option<Rc<Pixmap>>,
    urgency: u8,
}

const PAD: f32 = 12.0;
const ICON: f32 = 40.0;
const TITLE_PX: f32 = 14.0;
const BODY_PX: f32 = 12.5;
const LINE_H: f32 = 17.0;

fn lay(ui: &Ui, n: &Notif) -> Laid {
    let c = &ui.cfg.notifications;
    let w = c.width as f32;
    let icon = if c.show_icons { ui.icon(&n.icon, 64) } else { None };
    let text_x = PAD + 4.0 + if icon.is_some() { ICON + 10.0 } else { 0.0 };
    let avail = w - text_x - PAD;
    let t = if n.summary.is_empty() { n.app.clone() } else { n.summary.clone() };
    let title = ui.fonts.ellipsize(&strip_markup(&t), TITLE_PX, avail, 1.0);
    let lines = ui.fonts.wrap(&strip_markup(&n.body), BODY_PX, avail, c.max_body_lines, 1.0);
    let mut h = PAD * 2.0 + 20.0 + lines.len() as f32 * LINE_H;
    if icon.is_some() {
        h = h.max(PAD * 2.0 + ICON);
    }
    Laid { id: n.id, h, title, lines, icon, urgency: n.urgency }
}

fn visible<'a>(ui: &Ui, notifs: &'a [Notif]) -> impl Iterator<Item = &'a Notif> {
    notifs.iter().rev().take(ui.cfg.notifications.max_visible.max(1))
}

pub fn total_height(ui: &Ui, notifs: &[Notif]) -> u32 {
    let gap = ui.cfg.notifications.gap as f32;
    let mut h = 0.0;
    let mut n = 0;
    for x in visible(ui, notifs) {
        h += lay(ui, x).h;
        n += 1;
    }
    if n > 1 {
        h += gap * (n - 1) as f32;
    }
    h.ceil().max(1.0) as u32
}

pub fn draw(p: &mut Panel, ui: &Ui, notifs: &[Notif]) {
    let Some(mut pm) = p.begin() else { return };
    let mut hits = Vec::new();
    {
        let mut cv = Canvas { pm: &mut pm, scale: p.scale.max(1) as f32, fonts: &ui.fonts };
        let c = &ui.colors;
        let w = p.w as f32;
        let gap = ui.cfg.notifications.gap as f32;
        let mut y = 0.0;
        for n in visible(ui, notifs) {
            let l = lay(ui, n);
            let r = ui.cfg.theme.radius;
            cv.rrect(0.0, y, w, l.h, r, c.bg);
            let strip = match l.urgency {
                2 => c.urgent,
                0 => c.dim,
                _ => c.accent,
            };
            cv.rrect(0.0, y + 8.0, 3.0, l.h - 16.0, 1.5, strip);
            let mut x = PAD + 4.0;
            if let Some(img) = &l.icon {
                cv.image(x, y + (l.h - ICON) / 2.0, ICON, ICON, img);
                x += ICON + 10.0;
            }
            cv.text(x, y + PAD + 10.0, &l.title, TITLE_PX, c.fg);
            for (i, line) in l.lines.iter().enumerate() {
                cv.text(x, y + PAD + 20.0 + LINE_H * (i as f32 + 0.5) + 2.0, line, BODY_PX, c.dim);
            }
            hits.push(Hit { x0: 0.0, x1: w, y0: y, y1: y + l.h, act: Action::Notif(l.id) });
            y += l.h + gap;
        }
    }
    p.hits = hits;
    p.finish(pm);
}
