use crate::{
    audio, bar,
    config::Config,
    data::Sampler,
    ipc,
    launcher::{self, LState},
    msg::{Ipc, Msg, NotifyIn, TrayCmd, TrayData},
    niri, notif,
    notif::Notif,
    panel::Panel,
    tray,
    ui::{Action, Hit, TrayItem, Ui},
    util,
};
use calloop::{
    timer::{TimeoutAction, Timer},
    EventLoop, LoopHandle, RegistrationToken,
};
use calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer, delegate_registry, delegate_seat,
    delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{Shm, ShmHandler},
};
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use tiny_skia::{IntSize, Pixmap};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_surface},
    Connection, QueueHandle,
};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

#[derive(Clone, Copy)]
enum Which {
    Bar(usize),
    Launcher,
    Notif,
}

pub struct App {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    compositor: CompositorState,
    shm: Shm,
    layer_shell: LayerShell,
    qh: QueueHandle<App>,
    handle: LoopHandle<'static, App>,
    cfg_path: Option<PathBuf>,

    ui: Ui,
    sampler: Sampler,
    tick_n: u64,
    refresh: Duration,

    bars: Vec<Panel>,
    launcher: Option<Panel>,
    lstate: LState,
    notif: Option<Panel>,
    notifs: Vec<Notif>,
    notif_timer: bool,

    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    mods: Modifiers,
    repeat: Option<(u32, RegistrationToken)>,
    pointer_pos: (f64, f64),
    last_scroll: Instant,

    tray_raw: Vec<TrayData>,
    tray_tx: Option<mpsc::Sender<TrayCmd>>,
    dbus: Option<zbus::blocking::Connection>,

    bars_dirty: bool,
    launcher_dirty: bool,
    notif_dirty: bool,
    exit: bool,
}

pub fn run(cfg_path: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    if ipc::alive() {
        return Err("another rustshell instance is already running".into());
    }
    let cfg = Config::load(cfg_path.clone());
    let conn = Connection::connect_to_env()?;
    let (globals, event_queue) = registry_queue_init::<App>(&conn)?;
    let qh = event_queue.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    let handle = event_loop.handle();

    let (tx, rx) = calloop::channel::channel::<Msg>();
    handle
        .insert_source(rx, |ev, _, app| {
            if let calloop::channel::Event::Msg(m) = ev {
                app.on_msg(m);
            }
        })
        .map_err(|_| "failed to register message channel")?;

    let refresh = Duration::from_millis(cfg.bar.refresh_ms.max(250));
    let ui = Ui::new(cfg.clone());

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        compositor: CompositorState::bind(&globals, &qh)?,
        shm: Shm::bind(&globals, &qh)?,
        layer_shell: LayerShell::bind(&globals, &qh)?,
        qh: qh.clone(),
        handle: handle.clone(),
        cfg_path,
        ui,
        sampler: Sampler::default(),
        tick_n: 0,
        refresh,
        bars: Vec::new(),
        launcher: None,
        lstate: LState::new(),
        notif: None,
        notifs: Vec::new(),
        notif_timer: false,
        keyboard: None,
        pointer: None,
        mods: Modifiers::default(),
        repeat: None,
        pointer_pos: (0.0, 0.0),
        last_scroll: Instant::now(),
        tray_raw: Vec::new(),
        tray_tx: None,
        dbus: None,
        bars_dirty: false,
        launcher_dirty: false,
        notif_dirty: false,
        exit: false,
    };

    WaylandSource::new(conn.clone(), event_queue)
        .insert(handle.clone())
        .map_err(|_| "failed to register wayland source")?;

    // The only periodic wakeup: clock + cpu/mem polling.
    handle
        .insert_source(Timer::from_duration(refresh), |_, _, app| {
            app.tick();
            TimeoutAction::ToDuration(app.refresh)
        })
        .map_err(|_| "failed to register timer")?;

    niri::spawn(tx.clone());
    audio::spawn(tx.clone());
    ipc::spawn(tx.clone());
    if cfg.bar.enabled && cfg.bar.tray {
        app.tray_tx = tray::spawn(tx.clone());
    }
    if cfg.notifications.enabled {
        match notif::start(tx.clone()) {
            Ok(c) => app.dbus = Some(c),
            Err(e) => eprintln!("rustshell: notifications disabled ({e}); is mako/dunst running?"),
        }
    }

    app.tick();
    let signal = event_loop.get_signal();
    event_loop.run(None, &mut app, |app| {
        app.flush();
        if app.exit {
            signal.stop();
            signal.wakeup();
        }
    })?;
    Ok(())
}

impl App {
    // ------------------------------------------------------------ messages
    fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::Niri(s) => {
                if self.ui.data.niri != s {
                    self.ui.data.niri = s;
                    self.bars_dirty = true;
                }
            }
            Msg::Volume(v) => {
                if self.ui.data.stats.volume != v {
                    self.ui.data.stats.volume = v;
                    self.bars_dirty = true;
                }
            }
            Msg::Tray(items) => {
                if items != self.tray_raw {
                    self.ui.data.tray = items
                        .iter()
                        .map(|t| TrayItem {
                            id: t.id.clone(),
                            title: t.title.clone(),
                            img: t.icon.as_ref().and_then(|(w, h, d)| Pixmap::from_vec(d.clone(), IntSize::from_wh(*w, *h)?)),
                        })
                        .collect();
                    self.tray_raw = items;
                    self.bars_dirty = true;
                }
            }
            Msg::Notify(n) => self.add_notif(n),
            Msg::CloseNotify(id) => self.close_notif(id, 3),
            Msg::Ipc(c) => match c {
                Ipc::LauncherToggle => {
                    if self.launcher.is_some() {
                        self.close_launcher()
                    } else {
                        self.open_launcher()
                    }
                }
                Ipc::LauncherOpen => self.open_launcher(),
                Ipc::LauncherClose => self.close_launcher(),
                Ipc::DndToggle => {
                    self.ui.data.dnd = !self.ui.data.dnd;
                    self.bars_dirty = true;
                }
                Ipc::ClearNotifications => self.clear_notifs(),
                Ipc::Reload => self.reload(),
                Ipc::Quit => self.exit = true,
            },
        }
    }

    fn tick(&mut self) {
        let mut changed = self.ui.tick_clock();
        changed |= self.sampler.sample(self.tick_n, &mut self.ui.data.stats);
        self.tick_n += 1;
        if changed {
            self.bars_dirty = true;
        }
    }

    fn reload(&mut self) {
        let cfg = Config::load(self.cfg_path.clone());
        self.refresh = Duration::from_millis(cfg.bar.refresh_ms.max(250));
        let data = std::mem::take(&mut self.ui.data);
        self.ui = Ui::new(cfg);
        self.ui.data = data;
        self.ui.tick_clock();
        self.rebuild_bars();
        self.launcher = None;
        self.sync_notifs();
        self.bars_dirty = true;
    }

    fn flush(&mut self) {
        if self.bars_dirty {
            self.bars_dirty = false;
            for p in self.bars.iter_mut() {
                if p.configured {
                    bar::draw(p, &self.ui);
                }
            }
        }
        if self.launcher_dirty {
            self.launcher_dirty = false;
            if let Some(p) = self.launcher.as_mut() {
                if p.configured {
                    launcher::draw(p, &self.ui, &self.lstate);
                }
            }
        }
        if self.notif_dirty {
            self.notif_dirty = false;
            if let Some(p) = self.notif.as_mut() {
                if p.configured {
                    notif::draw(p, &self.ui, &self.notifs);
                }
            }
        }
    }

    // ---------------------------------------------------------------- bars
    fn rebuild_bars(&mut self) {
        self.bars.clear();
        if !self.ui.cfg.bar.enabled {
            return;
        }
        let outs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
        for o in outs {
            self.create_bar(&o);
        }
    }

    fn create_bar(&mut self, output: &wl_output::WlOutput) {
        let cfg = self.ui.cfg.bar.clone();
        if !cfg.enabled {
            return;
        }
        let name = self.output_state.info(output).and_then(|i| i.name).unwrap_or_default();
        if !cfg.outputs.is_empty() && !cfg.outputs.contains(&name) {
            return;
        }
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Top, Some("rustshell-bar"), Some(output));
        let edge = if cfg.position == "bottom" { Anchor::BOTTOM } else { Anchor::TOP };
        layer.set_anchor(edge | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, cfg.height);
        let m = cfg.margin as i32;
        layer.set_margin(m, m, m, m);
        layer.set_exclusive_zone(cfg.height as i32 + m);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        self.bars.push(Panel::new(layer, &self.shm, 0, cfg.height, Some(output.clone()), name));
    }

    // ------------------------------------------------------------ launcher
    fn open_launcher(&mut self) {
        if self.launcher.is_some() || !self.ui.cfg.launcher.enabled {
            return;
        }
        self.lstate.open();
        let (w, h) = launcher::size(&self.ui, &self.lstate);
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("rustshell-launcher"), None);
        layer.set_anchor(Anchor::empty());
        layer.set_size(w, h);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.commit();
        self.launcher = Some(Panel::new(layer, &self.shm, w, h, None, String::new()));
    }

    fn close_launcher(&mut self) {
        self.stop_repeat();
        self.launcher = None;
    }

    fn launcher_refresh(&mut self) {
        let (w, h) = launcher::size(&self.ui, &self.lstate);
        if let Some(p) = self.launcher.as_mut() {
            if p.w != w || p.h != h {
                p.w = w;
                p.h = h;
                p.layer.set_size(w, h);
            }
        }
        self.launcher_dirty = true;
    }

    fn launcher_activate(&mut self) {
        let term = self.ui.cfg.commands.terminal.clone();
        let mut launched = None;
        if let Some(&i) = self.lstate.results.get(self.lstate.sel) {
            let e = &self.lstate.apps[i];
            launcher::launch(&e.exec, e.terminal, &term);
            launched = Some(e.id.clone());
        } else if !self.lstate.query.trim().is_empty() {
            launcher::launch(self.lstate.query.trim(), false, &term);
        }
        if let Some(id) = launched {
            self.lstate.bump(&id);
        }
        self.close_launcher();
    }

    fn launcher_key(&mut self, ev: &KeyEvent) {
        if self.launcher.is_none() {
            return;
        }
        let rows = self.ui.cfg.launcher.max_rows as usize;
        let raw = ev.keysym.raw();
        let ctrl = self.mods.ctrl;
        match ev.keysym {
            Keysym::Escape => return self.close_launcher(),
            Keysym::Return | Keysym::KP_Enter => return self.launcher_activate(),
            Keysym::Up | Keysym::ISO_Left_Tab => self.lstate.move_sel(-1, rows),
            Keysym::Down | Keysym::Tab => self.lstate.move_sel(1, rows),
            Keysym::BackSpace => {
                if ctrl {
                    let t = self.lstate.query.trim_end().len();
                    self.lstate.query.truncate(t);
                    while let Some(c) = self.lstate.query.chars().last() {
                        if c == ' ' {
                            break;
                        }
                        self.lstate.query.pop();
                    }
                } else {
                    self.lstate.query.pop();
                }
                self.lstate.update();
            }
            _ if ctrl && raw == 'n' as u32 || ctrl && raw == 'j' as u32 => self.lstate.move_sel(1, rows),
            _ if ctrl && raw == 'p' as u32 || ctrl && raw == 'k' as u32 => self.lstate.move_sel(-1, rows),
            _ if ctrl && raw == 'u' as u32 => {
                self.lstate.query.clear();
                self.lstate.update();
            }
            _ => {
                if self.mods.ctrl || self.mods.alt || self.mods.logo {
                    return;
                }
                let Some(t) = &ev.utf8 else { return };
                let mut changed = false;
                for ch in t.chars().filter(|c| !c.is_control()) {
                    self.lstate.query.push(ch);
                    changed = true;
                }
                if !changed {
                    return;
                }
                self.lstate.update();
            }
        }
        self.launcher_refresh();
    }

    fn start_repeat(&mut self, ev: KeyEvent) {
        self.stop_repeat();
        if matches!(ev.keysym, Keysym::Escape | Keysym::Return | Keysym::KP_Enter) {
            return;
        }
        let code = ev.raw_code;
        let token = self.handle.insert_source(Timer::from_duration(Duration::from_millis(400)), move |_, _, app| {
            app.launcher_key(&ev);
            if app.launcher.is_some() {
                TimeoutAction::ToDuration(Duration::from_millis(35))
            } else {
                TimeoutAction::Drop
            }
        });
        if let Ok(t) = token {
            self.repeat = Some((code, t));
        }
    }

    fn stop_repeat(&mut self) {
        if let Some((_, t)) = self.repeat.take() {
            self.handle.remove(t);
        }
    }

    // ------------------------------------------------------- notifications
    fn add_notif(&mut self, n: NotifyIn) {
        if self.ui.data.dnd && n.urgency < 2 {
            return;
        }
        let c = &self.ui.cfg.notifications;
        let timeout_ms = if n.urgency >= 2 {
            c.critical_timeout_ms
        } else if n.timeout_ms < 0 {
            c.default_timeout_ms
        } else {
            n.timeout_ms as u64
        };
        let expires = if timeout_ms == 0 { None } else { Some(Instant::now() + Duration::from_millis(timeout_ms)) };
        let item = Notif {
            id: n.id,
            app: n.app,
            summary: n.summary,
            body: n.body,
            icon: n.icon,
            urgency: n.urgency,
            expires,
            default_action: n.default_action,
        };
        if let Some(slot) = self.notifs.iter_mut().find(|x| x.id == item.id) {
            *slot = item;
        } else {
            self.notifs.push(item);
        }
        self.sync_notifs();
        self.ensure_notif_timer();
    }

    fn ensure_notif_timer(&mut self) {
        if self.notif_timer || !self.notifs.iter().any(|n| n.expires.is_some()) {
            return;
        }
        let r = self.handle.insert_source(Timer::from_duration(Duration::from_millis(500)), |_, _, app| {
            app.expire_notifs();
            if app.notifs.iter().any(|n| n.expires.is_some()) {
                TimeoutAction::ToDuration(Duration::from_millis(500))
            } else {
                app.notif_timer = false;
                TimeoutAction::Drop
            }
        });
        self.notif_timer = r.is_ok();
    }

    fn expire_notifs(&mut self) {
        let now = Instant::now();
        let ids: Vec<u32> = self.notifs.iter().filter(|n| n.expires.map_or(false, |e| e <= now)).map(|n| n.id).collect();
        for id in ids {
            self.close_notif(id, 1);
        }
    }

    fn close_notif(&mut self, id: u32, reason: u32) {
        let before = self.notifs.len();
        self.notifs.retain(|n| n.id != id);
        if self.notifs.len() != before {
            if let Some(c) = &self.dbus {
                notif::emit_closed(c, id, reason);
            }
            self.sync_notifs();
        }
    }

    fn clear_notifs(&mut self) {
        let ids: Vec<u32> = self.notifs.iter().map(|n| n.id).collect();
        for id in ids {
            self.close_notif(id, 2);
        }
    }

    fn sync_notifs(&mut self) {
        if self.notifs.is_empty() {
            self.notif = None;
            return;
        }
        let c = self.ui.cfg.notifications.clone();
        let total = notif::total_height(&self.ui, &self.notifs);
        match self.notif.as_mut() {
            Some(p) => {
                if p.h != total || p.w != c.width {
                    p.h = total;
                    p.w = c.width;
                    p.layer.set_size(c.width, total);
                }
            }
            None => {
                let surface = self.compositor.create_surface(&self.qh);
                let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("rustshell-notifications"), None);
                let v = if c.position.contains("bottom") { Anchor::BOTTOM } else { Anchor::TOP };
                let h = if c.position.contains("left") { Anchor::LEFT } else { Anchor::RIGHT };
                layer.set_anchor(v | h);
                layer.set_size(c.width, total);
                let m = c.margin as i32;
                layer.set_margin(m, m, m, m);
                layer.set_exclusive_zone(0);
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                layer.commit();
                self.notif = Some(Panel::new(layer, &self.shm, c.width, total, None, String::new()));
            }
        }
        self.notif_dirty = true;
    }

    // --------------------------------------------------------------- input
    fn which(&self, s: &wl_surface::WlSurface) -> Option<Which> {
        if let Some(i) = self.bars.iter().position(|p| p.is(s)) {
            return Some(Which::Bar(i));
        }
        if self.launcher.as_ref().map_or(false, |p| p.is(s)) {
            return Some(Which::Launcher);
        }
        if self.notif.as_ref().map_or(false, |p| p.is(s)) {
            return Some(Which::Notif);
        }
        None
    }

    fn hit_at(&self, w: Which, pos: (f64, f64)) -> Option<(Action, Hit)> {
        let panel = match w {
            Which::Bar(i) => self.bars.get(i),
            Which::Launcher => self.launcher.as_ref(),
            Which::Notif => self.notif.as_ref(),
        }?;
        let (x, y) = (pos.0 as f32, pos.1 as f32);
        panel.hits.iter().find(|h| x >= h.x0 && x < h.x1 && y >= h.y0 && y < h.y1).map(|h| (h.act.clone(), h.clone()))
    }

    fn click(&mut self, w: Which, button: u32) {
        let Some((act, hit)) = self.hit_at(w, self.pointer_pos) else { return };
        match act {
            Action::Workspace(id) if button == BTN_LEFT => {
                niri::action(serde_json::json!({"FocusWorkspace": {"reference": {"Id": id}}}));
            }
            Action::Volume => {
                if button == BTN_LEFT {
                    util::sh(&self.ui.cfg.commands.volume_mute.clone());
                } else if button == BTN_RIGHT {
                    util::sh(&self.ui.cfg.commands.volume_ui.clone());
                }
            }
            Action::Tray(id) => {
                if let Some(tx) = &self.tray_tx {
                    let _ = tx.send(TrayCmd { id, button, x: hit.x0 as i32, y: hit.y1 as i32 });
                }
            }
            Action::Notif(id) => {
                if button == BTN_RIGHT {
                    self.clear_notifs();
                } else {
                    if button == BTN_LEFT {
                        let has_default = self.notifs.iter().any(|n| n.id == id && n.default_action);
                        if has_default {
                            if let Some(c) = &self.dbus {
                                notif::emit_action(c, id, "default");
                            }
                        }
                    }
                    self.close_notif(id, 2);
                }
            }
            Action::LauncherRow(i) if button == BTN_LEFT => {
                if i < self.lstate.results.len() {
                    self.lstate.sel = i;
                    self.launcher_activate();
                }
            }
            _ => {}
        }
    }

    fn scroll(&mut self, w: Which, dir: i32) {
        if dir == 0 || self.last_scroll.elapsed() < Duration::from_millis(60) {
            return;
        }
        self.last_scroll = Instant::now();
        if let Which::Launcher = w {
            let rows = self.ui.cfg.launcher.max_rows as usize;
            self.lstate.move_sel(dir, rows);
            self.launcher_refresh();
            return;
        }
        let Some((act, _)) = self.hit_at(w, self.pointer_pos) else { return };
        let cmds = self.ui.cfg.commands.clone();
        match act {
            Action::Workspace(_) => {
                let a = if dir > 0 { "FocusWorkspaceDown" } else { "FocusWorkspaceUp" };
                let mut m = serde_json::Map::new();
                m.insert(a.to_string(), serde_json::json!({}));
                niri::action(serde_json::Value::Object(m));
            }
            Action::Volume => util::sh(if dir > 0 { &cmds.volume_down } else { &cmds.volume_up }),
            Action::Brightness => util::sh(if dir > 0 { &cmds.brightness_down } else { &cmds.brightness_up }),
            _ => {}
        }
    }
}

// ============================================================ SCTK handlers

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, new_factor: i32) {
        match self.which(surface) {
            Some(Which::Bar(i)) => {
                self.bars[i].scale = new_factor.max(1);
                self.bars_dirty = true;
            }
            Some(Which::Launcher) => {
                if let Some(p) = self.launcher.as_mut() {
                    p.scale = new_factor.max(1);
                }
                self.launcher_dirty = true;
            }
            Some(Which::Notif) => {
                if let Some(p) = self.notif.as_mut() {
                    p.scale = new_factor.max(1);
                }
                self.notif_dirty = true;
            }
            None => {}
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.create_bar(&output);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.bars.retain(|p| p.output.as_ref() != Some(&output));
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        let s = layer.wl_surface();
        self.bars.retain(|p| !p.is(s));
        if self.launcher.as_ref().map_or(false, |p| p.is(s)) {
            self.close_launcher();
        }
        if self.notif.as_ref().map_or(false, |p| p.is(s)) {
            self.notif = None;
        }
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        let (w, h) = configure.new_size;
        let s = layer.wl_surface();
        if let Some(p) = self.bars.iter_mut().find(|p| p.is(s)) {
            if w > 0 {
                p.w = w;
            }
            if h > 0 {
                p.h = h;
            }
            p.configured = true;
            self.bars_dirty = true;
        } else if let Some(p) = self.launcher.as_mut().filter(|p| p.is(s)) {
            p.configured = true;
            self.launcher_dirty = true;
        } else if let Some(p) = self.notif.as_mut().filter(|p| p.is(s)) {
            p.configured = true;
            self.notif_dirty = true;
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
        if capability == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {
        self.stop_repeat();
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        if self.launcher.is_some() {
            self.launcher_key(&event);
            if self.launcher.is_some() {
                self.start_repeat(event);
            }
        }
    }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        if self.repeat.as_ref().map_or(false, |(c, _)| *c == event.raw_code) {
            self.stop_repeat();
        }
    }
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, modifiers: Modifiers, _: u32) {
        self.mods = modifiers;
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let Some(w) = self.which(&ev.surface) else { continue };
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => self.pointer_pos = ev.position,
                PointerEventKind::Press { button, .. } => {
                    self.pointer_pos = ev.position;
                    self.click(w, button);
                }
                PointerEventKind::Axis { vertical, .. } => {
                    self.pointer_pos = ev.position;
                    let d = if vertical.discrete != 0 { vertical.discrete as f64 } else { vertical.absolute };
                    let dir = if d > 0.0 { 1 } else if d < 0.0 { -1 } else { 0 };
                    self.scroll(w, dir);
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_pointer!(App);
delegate_layer!(App);
delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}
