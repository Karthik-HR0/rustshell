//! rustshell — a lightweight native-Rust desktop shell for niri.
mod app;
mod audio;
mod bar;
mod config;
mod data;
mod gfx;
mod icons;
mod ipc;
mod launcher;
mod msg;
mod niri;
mod notif;
mod panel;
mod tray;
mod ui;
mod util;

use std::{env, path::PathBuf, process::exit};

const DEFAULT_CONFIG: &str = include_str!("../config/rustshell.toml");

fn help() {
    println!(
        "rustshell {}\n\n\
         USAGE:\n  rustshell [--config FILE]     run the shell\n  \
         rustshell msg <cmd>           control a running instance\n  \
         rustshell print-config        print the default config\n\n\
         MSG COMMANDS:\n  launcher [open|close|toggle]\n  dnd\n  clear\n  reload\n  quit",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("msg") => exit(ipc::client(&args[1..])),
        Some("print-config") => print!("{DEFAULT_CONFIG}"),
        Some("-h") | Some("--help") | Some("help") => help(),
        Some("-V") | Some("--version") => println!("rustshell {}", env!("CARGO_PKG_VERSION")),
        _ => {
            let mut cfg: Option<PathBuf> = None;
            let mut i = 0;
            while i < args.len() {
                if args[i] == "--config" || args[i] == "-c" {
                    cfg = args.get(i + 1).map(PathBuf::from);
                    i += 1;
                }
                i += 1;
            }
            if let Err(e) = app::run(cfg) {
                eprintln!("rustshell: {e}");
                exit(1);
            }
        }
    }
}
