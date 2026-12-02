# rustshell

A lightweight, native-Rust desktop shell for **niri**. No Qt, no QML, no GTK: one small binary that
talks Wayland (layer-shell), D-Bus and niri IPC directly, and is configured with a single TOML file.

> **Status: v0.1, first draft.** The code was written without access to a Rust toolchain, so it has
> **not been compiled or run yet**. Expect to fix a handful of compile errors on the first
> `cargo build` (most likely API drift in `smithay-client-toolkit` or `zbus`). Paste the errors back and
> they are quick to fix.

## What's included

| Component | How it works |
|---|---|
| **Bar** (top/bottom, per output) | workspaces (niri IPC), focused window title, clock, CPU, RAM, brightness, volume, network, battery, tray. Click/scroll actions. |
| **Launcher** | scans `.desktop` files, fuzzy search, usage-ranked, PNG icons, keyboard + mouse, key repeat. Run raw commands too. |
| **Notifications** | implements `org.freedesktop.Notifications`: popups, replace, expire, urgency, default action, do-not-disturb. |
| **Tray** | StatusNotifierWatcher + host (icons by name or pixmap; click = Activate / ContextMenu). |
| **Control socket** | `rustshell msg launcher\|dnd\|clear\|reload\|quit` |

## Why it's light

* Software rendering with `tiny-skia` into `wl_shm` buffers: no GPU stack, no toolkit.
* **Redraws only when something changed**; the compositor is never asked for frames while idle.
* One periodic timer (`refresh_ms`, default 2 s). Workspaces, window title, volume (`pactl subscribe`),
  tray and notifications are all event-driven.
* Stats come from `/proc` and `/sys` directly; no helper processes are spawned.
* Notification timer only exists while a popup with a timeout is visible.
* Release profile: fat LTO, 1 codegen unit, `panic = abort`, stripped.

## Build

Dependencies: Rust ≥ 1.75, `libxkbcommon` (dev headers), and at runtime a Nerd Font for icons
(without one, text labels like `CPU` are used), plus `wpctl` + `pactl` (PipeWire) for volume.

```sh
cargo build --release
install -Dm755 target/release/rustshell ~/.cargo/bin/rustshell
mkdir -p ~/.config/rustshell && rustshell print-config > ~/.config/rustshell/config.toml
```

Add the keybinds from `contrib/niri-snippet.kdl` to your niri config. Stop `waybar`, `mako`/`dunst`
or other shells first (only one program can own the notification and tray names).

## Config

See `config/rustshell.toml` (every option documented). Reload live with `rustshell msg reload`.

## Not (yet) in Quickshell parity

Be aware this is a **fixed-feature shell, not a QML runtime**. Quickshell lets you write arbitrary
widgets in QML; rustshell gives you a configurable set of built-in ones. Not implemented yet:

* Custom widgets / scripting layer, lock screen (`ext-session-lock`), wallpaper, OSD popups
* MPRIS media widget, Bluetooth, power menu, system-tray dbusmenu rendering
* SVG icons (PNG only), fractional scaling (integer scale only), per-notification action buttons
* Network SSID (shows signal strength only)

## Push to GitHub

```sh
./push.sh                      # clones the repo, copies this project into rustshell/, commits and pushes
```
