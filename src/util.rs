use std::process::{Command, Stdio};

/// Spawn a command and reap it in a helper thread (no zombies).
pub fn spawn_wait(mut cmd: Command) {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Ok(mut child) = cmd.spawn() {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// Run a shell command line detached.
pub fn sh(line: &str) {
    if line.trim().is_empty() {
        return;
    }
    let mut c = Command::new("sh");
    c.arg("-c").arg(line);
    spawn_wait(c);
}
