//! niri IPC: event stream (workspaces / focused window) and actions.
use crate::msg::Msg;
use calloop::channel::Sender;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

#[derive(Clone, PartialEq, Debug)]
pub struct Ws {
    pub id: u64,
    pub idx: u32,
    pub name: Option<String>,
    pub output: Option<String>,
    pub active: bool,
    pub focused: bool,
    pub urgent: bool,
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct NiriState {
    pub workspaces: Vec<Ws>,
    pub title: String,
}

#[derive(Default)]
struct Model {
    ws: Vec<Ws>,
    windows: HashMap<u64, String>,
    focused: Option<u64>,
}

fn parse_ws(v: &Value) -> Option<Ws> {
    Some(Ws {
        id: v["id"].as_u64()?,
        idx: v["idx"].as_u64().unwrap_or(0) as u32,
        name: v["name"].as_str().map(String::from),
        output: v["output"].as_str().map(String::from),
        active: v["is_active"].as_bool().unwrap_or(false),
        focused: v["is_focused"].as_bool().unwrap_or(false),
        urgent: v["is_urgent"].as_bool().unwrap_or(false),
    })
}

impl Model {
    fn apply(&mut self, v: &Value) {
        if let Some(e) = v.get("WorkspacesChanged") {
            self.ws = e["workspaces"].as_array().map(|a| a.iter().filter_map(parse_ws).collect()).unwrap_or_default();
        } else if let Some(e) = v.get("WorkspaceActivated") {
            let id = e["id"].as_u64().unwrap_or(0);
            let focused = e["focused"].as_bool().unwrap_or(false);
            let out = self.ws.iter().find(|w| w.id == id).and_then(|w| w.output.clone());
            for w in self.ws.iter_mut() {
                if w.output == out {
                    w.active = w.id == id;
                }
                if focused {
                    w.focused = w.id == id;
                }
            }
        } else if let Some(e) = v.get("WorkspaceUrgencyChanged") {
            let id = e["id"].as_u64().unwrap_or(0);
            if let Some(w) = self.ws.iter_mut().find(|w| w.id == id) {
                w.urgent = e["urgent"].as_bool().unwrap_or(false);
            }
        } else if let Some(e) = v.get("WindowsChanged") {
            self.windows.clear();
            if let Some(a) = e["windows"].as_array() {
                for w in a {
                    self.window(w);
                }
            }
        } else if let Some(e) = v.get("WindowOpenedOrChanged") {
            self.window(&e["window"]);
        } else if let Some(e) = v.get("WindowClosed") {
            if let Some(id) = e["id"].as_u64() {
                self.windows.remove(&id);
                if self.focused == Some(id) {
                    self.focused = None;
                }
            }
        } else if let Some(e) = v.get("WindowFocusChanged") {
            self.focused = e["id"].as_u64();
        }
    }

    fn window(&mut self, w: &Value) {
        if let Some(id) = w["id"].as_u64() {
            self.windows.insert(id, w["title"].as_str().unwrap_or("").to_string());
            if w["is_focused"].as_bool() == Some(true) {
                self.focused = Some(id);
            }
        }
    }

    fn snapshot(&self) -> NiriState {
        let mut ws = self.ws.clone();
        ws.sort_by(|a, b| a.output.cmp(&b.output).then(a.idx.cmp(&b.idx)));
        let title = self.focused.and_then(|id| self.windows.get(&id)).cloned().unwrap_or_default();
        NiriState { workspaces: ws, title }
    }
}

fn run(tx: &Sender<Msg>) -> std::io::Result<()> {
    let path = std::env::var("NIRI_SOCKET").map_err(|_| std::io::Error::new(std::io::ErrorKind::NotFound, "NIRI_SOCKET not set"))?;
    let mut s = UnixStream::connect(path)?;
    s.write_all(b"\"EventStream\"\n")?;
    let mut model = Model::default();
    let mut last = NiriState::default();
    for line in BufReader::new(s).lines() {
        let line = line?;
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        model.apply(&v);
        let snap = model.snapshot();
        if snap != last {
            last = snap.clone();
            if tx.send(Msg::Niri(snap)).is_err() {
                return Ok(());
            }
        }
    }
    Ok(())
}

pub fn spawn(tx: Sender<Msg>) {
    std::thread::Builder::new()
        .name("niri".into())
        .spawn(move || loop {
            if let Err(e) = run(&tx) {
                eprintln!("rustshell: niri ipc: {e}");
            }
            std::thread::sleep(Duration::from_secs(2));
        })
        .ok();
}

/// Send a niri action, e.g. `action(json!({"FocusWorkspaceDown": {}}))`.
pub fn action(a: Value) {
    let Ok(path) = std::env::var("NIRI_SOCKET") else { return };
    let Ok(mut s) = UnixStream::connect(path) else { return };
    let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
    let req = json!({ "Action": a });
    let _ = writeln!(s, "{req}");
    let mut buf = String::new();
    let _ = BufReader::new(s).read_line(&mut buf);
}
