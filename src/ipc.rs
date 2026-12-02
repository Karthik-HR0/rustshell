//! Control socket: `rustshell msg launcher|dnd|clear|reload|quit`
use crate::msg::{Ipc, Msg};
use calloop::channel::Sender;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

fn sock_path() -> String {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    let wl = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    format!("{dir}/rustshell-{wl}.sock")
}

pub fn alive() -> bool {
    UnixStream::connect(sock_path()).is_ok()
}

pub fn spawn(tx: Sender<Msg>) {
    let path = sock_path();
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        eprintln!("rustshell: cannot bind control socket {path}");
        return;
    };
    std::thread::Builder::new()
        .name("ipc".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                let _ = BufReader::new(&stream).read_line(&mut line);
                let cmd = match line.trim() {
                    "launcher" | "launcher toggle" => Some(Ipc::LauncherToggle),
                    "launcher open" => Some(Ipc::LauncherOpen),
                    "launcher close" => Some(Ipc::LauncherClose),
                    "dnd" | "dnd toggle" => Some(Ipc::DndToggle),
                    "clear" | "notifications clear" => Some(Ipc::ClearNotifications),
                    "reload" => Some(Ipc::Reload),
                    "quit" => Some(Ipc::Quit),
                    _ => None,
                };
                let reply = match cmd {
                    Some(c) => {
                        let _ = tx.send(Msg::Ipc(c));
                        "ok\n"
                    }
                    None => "error: unknown command (launcher | dnd | clear | reload | quit)\n",
                };
                let _ = (&stream).write_all(reply.as_bytes());
            }
        })
        .ok();
}

pub fn client(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("usage: rustshell msg <launcher|dnd|clear|reload|quit>");
        return 2;
    }
    match UnixStream::connect(sock_path()) {
        Ok(mut s) => {
            let _ = writeln!(s, "{}", args.join(" "));
            let mut r = String::new();
            let _ = s.read_to_string(&mut r);
            print!("{r}");
            if r.starts_with("ok") { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("rustshell is not running ({e})");
            1
        }
    }
}
