//! System statistics read straight from /proc and /sys (no extra processes, no crates).
use std::fs;

#[derive(Default, Clone, PartialEq)]
pub struct Stats {
    pub cpu: u8,
    pub mem: u8,
    pub mem_used_dgib: u16,
    pub battery: Option<Battery>,
    pub volume: Option<Volume>,
    pub net: Net,
    pub brightness: Option<u8>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Battery {
    pub pct: u8,
    pub charging: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Volume {
    pub pct: u8,
    pub muted: bool,
}

#[derive(Default, Clone, Copy, PartialEq)]
pub enum NetKind {
    #[default]
    Down,
    Wifi,
    Ethernet,
}

#[derive(Default, Clone, Copy, PartialEq)]
pub struct Net {
    pub kind: NetKind,
    pub signal: Option<u8>,
}

#[derive(Default)]
pub struct Sampler {
    total: u64,
    idle: u64,
}

fn read(p: &str) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

impl Sampler {
    /// Returns true if any displayed value changed.
    pub fn sample(&mut self, tick: u64, st: &mut Stats) -> bool {
        let old = st.clone();
        self.cpu(st);
        mem(st);
        if tick % 5 == 0 {
            battery(st);
            brightness(st);
        }
        if tick % 3 == 0 {
            net(st);
        }
        *st != old
    }

    fn cpu(&mut self, st: &mut Stats) {
        let Ok(s) = fs::read_to_string("/proc/stat") else { return };
        let Some(l) = s.lines().next() else { return };
        let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
        if v.len() < 5 {
            return;
        }
        let idle = v[3] + v[4];
        let total: u64 = v.iter().take(8).sum();
        let dt = total.saturating_sub(self.total);
        let di = idle.saturating_sub(self.idle).min(dt);
        if dt > 0 {
            st.cpu = (100 * (dt - di) / dt) as u8;
        }
        self.total = total;
        self.idle = idle;
    }
}

fn kb(r: &str) -> u64 {
    r.trim().trim_end_matches("kB").trim().parse().unwrap_or(0)
}

fn mem(st: &mut Stats) {
    let Ok(s) = fs::read_to_string("/proc/meminfo") else { return };
    let (mut t, mut a) = (0u64, 0u64);
    for l in s.lines() {
        if let Some(r) = l.strip_prefix("MemTotal:") {
            t = kb(r);
        } else if let Some(r) = l.strip_prefix("MemAvailable:") {
            a = kb(r);
            break;
        }
    }
    if t > 0 {
        let used = t.saturating_sub(a);
        st.mem = (used * 100 / t) as u8;
        st.mem_used_dgib = (used * 10 / 1_048_576) as u16;
    }
}

fn battery(st: &mut Stats) {
    st.battery = None;
    let Ok(rd) = fs::read_dir("/sys/class/power_supply") else { return };
    for e in rd.flatten() {
        let p = e.path();
        let ps = p.to_string_lossy().to_string();
        if read(&format!("{ps}/type")).as_deref() != Some("Battery") {
            continue;
        }
        let Some(pct) = read(&format!("{ps}/capacity")).and_then(|c| c.parse::<u8>().ok()) else { continue };
        let status = read(&format!("{ps}/status")).unwrap_or_default();
        st.battery = Some(Battery { pct: pct.min(100), charging: status == "Charging" || status == "Full" });
        break;
    }
}

fn brightness(st: &mut Stats) {
    st.brightness = None;
    let Ok(rd) = fs::read_dir("/sys/class/backlight") else { return };
    for e in rd.flatten() {
        let ps = e.path().to_string_lossy().to_string();
        let cur = read(&format!("{ps}/brightness")).and_then(|c| c.parse::<u64>().ok());
        let max = read(&format!("{ps}/max_brightness")).and_then(|c| c.parse::<u64>().ok());
        if let (Some(c), Some(m)) = (cur, max) {
            if m > 0 {
                st.brightness = Some((c * 100 / m).min(100) as u8);
                return;
            }
        }
    }
}

fn net(st: &mut Stats) {
    let mut kind = NetKind::Down;
    let Ok(rd) = fs::read_dir("/sys/class/net") else { return };
    let skip = ["lo", "veth", "docker", "br-", "virbr", "tun", "tap", "wg", "zt"];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if skip.iter().any(|s| name.starts_with(s)) {
            continue;
        }
        let ps = e.path().to_string_lossy().to_string();
        if read(&format!("{ps}/operstate")).as_deref() != Some("up") {
            continue;
        }
        let wifi = std::path::Path::new(&format!("{ps}/wireless")).exists() || std::path::Path::new(&format!("{ps}/phy80211")).exists();
        if wifi {
            if kind == NetKind::Down {
                kind = NetKind::Wifi;
            }
        } else {
            kind = NetKind::Ethernet;
        }
    }
    let mut signal = None;
    if kind == NetKind::Wifi {
        if let Ok(s) = fs::read_to_string("/proc/net/wireless") {
            for l in s.lines().skip(2) {
                let parts: Vec<&str> = l.split_whitespace().collect();
                if let Some(q) = parts.get(2).and_then(|q| q.trim_end_matches('.').parse::<f32>().ok()) {
                    signal = Some((q / 70.0 * 100.0).clamp(0.0, 100.0) as u8);
                    break;
                }
            }
        }
    }
    st.net = Net { kind, signal };
}
