//! StatusNotifierWatcher + host. Items are polled every ~1.5 s from a single background thread.
//! Left click = Activate, middle = SecondaryActivate, right = ContextMenu.
//! (dbusmenu rendering for apps that expose menus only through dbusmenu is not implemented yet.)
use crate::icons;
use crate::msg::{Msg, TrayCmd, TrayData};
use calloop::channel::Sender;
use std::{
    collections::HashMap,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};
use zbus::{
    blocking::Connection,
    interface,
    message::Header,
    zvariant::{OwnedValue, Value},
};

const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";

#[derive(Clone, PartialEq)]
struct Item {
    dest: String,
    path: String,
}
impl Item {
    fn key(&self) -> String {
        format!("{}{}", self.dest, self.path)
    }
}

struct Watcher {
    items: Arc<Mutex<Vec<Item>>>,
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: &str, #[zbus(header)] hdr: Header<'_>) {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        let (dest, path) = if service.starts_with('/') {
            (sender, service.to_string())
        } else if let Some(i) = service.find('/') {
            (service[..i].to_string(), service[i..].to_string())
        } else {
            (service.to_string(), "/StatusNotifierItem".to_string())
        };
        if dest.is_empty() {
            return;
        }
        let item = Item { dest, path };
        if let Ok(mut v) = self.items.lock() {
            if !v.contains(&item) {
                v.push(item);
            }
        }
    }

    fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().map(|v| v.iter().map(|i| i.key()).collect()).unwrap_or_default()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

fn get_prop(conn: &Connection, it: &Item, prop: &str) -> Option<OwnedValue> {
    let m = conn
        .call_method(Some(it.dest.as_str()), it.path.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &(ITEM_IFACE, prop))
        .ok()?;
    m.body().deserialize::<OwnedValue>().ok()
}

fn as_string(v: &OwnedValue) -> Option<String> {
    match &**v {
        Value::Str(s) => Some(s.to_string()),
        _ => None,
    }
}

/// IconPixmap is a(iiay) with ARGB32 bytes in network order.
fn pixmap_from(v: &Value) -> Option<(u32, u32, Vec<u8>)> {
    let Value::Array(arr) = v else { return None };
    let mut best: Option<(i32, i32, Vec<u8>)> = None;
    for item in arr.iter() {
        let Value::Structure(st) = item else { continue };
        let f = st.fields();
        if f.len() < 3 {
            continue;
        }
        let (Ok(w), Ok(h)) = (i32::try_from(&f[0]), i32::try_from(&f[1])) else { continue };
        let Value::Array(bytes) = &f[2] else { continue };
        let data: Vec<u8> = bytes.iter().filter_map(|b| u8::try_from(b).ok()).collect();
        if w <= 0 || h <= 0 || data.len() != (w * h * 4) as usize {
            continue;
        }
        let better = match &best {
            None => true,
            Some((bw, _, _)) => (*bw < 32 && w > *bw) || (w >= 32 && w < *bw),
        };
        if better {
            best = Some((w, h, data));
        }
    }
    let (w, h, argb) = best?;
    let mut rgba = Vec::with_capacity(argb.len());
    for px in argb.chunks_exact(4) {
        let (a, r, g, b) = (px[0] as u32, px[1] as u32, px[2] as u32, px[3] as u32);
        rgba.push((r * a / 255) as u8);
        rgba.push((g * a / 255) as u8);
        rgba.push((b * a / 255) as u8);
        rgba.push(a as u8);
    }
    Some((w as u32, h as u32, rgba))
}

fn name_has_owner(conn: &Connection, name: &str) -> bool {
    conn.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &(name,))
        .ok()
        .and_then(|m| m.body().deserialize::<bool>().ok())
        .unwrap_or(false)
}

fn collect(conn: &Connection, it: &Item, icon_cache: &mut HashMap<String, Option<(u32, u32, Vec<u8>)>>) -> TrayData {
    let title = get_prop(conn, it, "Title")
        .and_then(|v| as_string(&v))
        .filter(|s| !s.is_empty())
        .or_else(|| get_prop(conn, it, "Id").and_then(|v| as_string(&v)))
        .unwrap_or_default();
    let name = get_prop(conn, it, "IconName").and_then(|v| as_string(&v)).unwrap_or_default();
    let theme_path = get_prop(conn, it, "IconThemePath").and_then(|v| as_string(&v)).filter(|s| !s.is_empty());

    let mut icon = None;
    if !name.is_empty() {
        let key = format!("{name}|{}", theme_path.clone().unwrap_or_default());
        icon = icon_cache
            .entry(key)
            .or_insert_with(|| {
                icons::find(&name, 32, theme_path.as_deref(), &["apps", "status"])
                    .and_then(|p| icons::load_png(&p))
                    .map(|pm| (pm.width(), pm.height(), pm.data().to_vec()))
            })
            .clone();
    }
    if icon.is_none() {
        icon = get_prop(conn, it, "IconPixmap").and_then(|v| pixmap_from(&v));
    }
    TrayData { id: it.key(), title, icon }
}

fn run(tx: Sender<Msg>, crx: mpsc::Receiver<TrayCmd>) -> zbus::Result<()> {
    let conn = Connection::session()?;
    let items: Arc<Mutex<Vec<Item>>> = Arc::new(Mutex::new(Vec::new()));
    conn.object_server().at("/StatusNotifierWatcher", Watcher { items: items.clone() })?;
    conn.request_name("org.kde.StatusNotifierWatcher")?;
    let _ = conn.request_name(format!("org.kde.StatusNotifierHost-{}-1", std::process::id()));

    let mut icon_cache = HashMap::new();
    let mut last: Vec<TrayData> = Vec::new();
    loop {
        match crx.recv_timeout(Duration::from_millis(1500)) {
            Ok(cmd) => {
                let found = items.lock().ok().and_then(|v| v.iter().find(|i| i.key() == cmd.id).cloned());
                if let Some(it) = found {
                    let method = match cmd.button {
                        0x110 => "Activate",
                        0x112 => "SecondaryActivate",
                        _ => "ContextMenu",
                    };
                    let _ = conn.call_method(Some(it.dest.as_str()), it.path.as_str(), Some(ITEM_IFACE), method, &(cmd.x, cmd.y));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }

        // Drop items whose owner vanished.
        let snapshot: Vec<Item> = items.lock().map(|v| v.clone()).unwrap_or_default();
        let alive: Vec<Item> = snapshot.into_iter().filter(|i| name_has_owner(&conn, &i.dest)).collect();
        if let Ok(mut v) = items.lock() {
            *v = alive.clone();
        }

        let data: Vec<TrayData> = alive.iter().map(|i| collect(&conn, i, &mut icon_cache)).collect();
        if data != last {
            last = data.clone();
            if tx.send(Msg::Tray(data)).is_err() {
                return Ok(());
            }
        }
    }
}

pub fn spawn(tx: Sender<Msg>) -> Option<mpsc::Sender<TrayCmd>> {
    let (ctx, crx) = mpsc::channel::<TrayCmd>();
    std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || {
            if let Err(e) = run(tx, crx) {
                eprintln!("rustshell: tray disabled: {e}");
            }
        })
        .ok()?;
    Some(ctx)
}
