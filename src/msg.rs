use crate::data::Volume;
use crate::niri::NiriState;

pub enum Msg {
    Niri(NiriState),
    Volume(Option<Volume>),
    Tray(Vec<TrayData>),
    Notify(NotifyIn),
    CloseNotify(u32),
    Ipc(Ipc),
}

#[derive(Clone, Copy, Debug)]
pub enum Ipc {
    LauncherToggle,
    LauncherOpen,
    LauncherClose,
    DndToggle,
    ClearNotifications,
    Reload,
    Quit,
}

#[derive(Clone, PartialEq)]
pub struct TrayData {
    pub id: String,
    pub title: String,
    /// width, height, premultiplied RGBA
    pub icon: Option<(u32, u32, Vec<u8>)>,
}

pub struct NotifyIn {
    pub id: u32,
    pub app: String,
    pub icon: String,
    pub summary: String,
    pub body: String,
    pub urgency: u8,
    pub timeout_ms: i32,
    pub default_action: bool,
}

pub struct TrayCmd {
    pub id: String,
    pub button: u32,
    pub x: i32,
    pub y: i32,
}
