//! Volume state. Event driven via `pactl subscribe` (works with PipeWire-pulse); values read with wpctl.
use crate::data::Volume;
use crate::msg::Msg;
use calloop::channel::Sender;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;

fn fetch() -> Option<Volume> {
    let out = Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    let v: f32 = s.split_whitespace().nth(1)?.parse().ok()?;
    Some(Volume { pct: (v * 100.0).round().clamp(0.0, 255.0) as u8, muted: s.contains("MUTED") })
}

pub fn spawn(tx: Sender<Msg>) {
    std::thread::Builder::new()
        .name("audio".into())
        .spawn(move || loop {
            let _ = tx.send(Msg::Volume(fetch()));
            let child = Command::new("pactl").arg("subscribe").stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
            match child {
                Ok(mut child) => {
                    if let Some(out) = child.stdout.take() {
                        for line in BufReader::new(out).lines().map_while(Result::ok) {
                            if line.contains(" sink #") || line.contains(" server ") {
                                std::thread::sleep(Duration::from_millis(40));
                                let _ = tx.send(Msg::Volume(fetch()));
                            }
                        }
                    }
                    let _ = child.wait();
                    std::thread::sleep(Duration::from_secs(2));
                }
                Err(_) => {
                    // No pactl: fall back to slow polling.
                    std::thread::sleep(Duration::from_secs(2));
                }
            }
        })
        .ok();
}
