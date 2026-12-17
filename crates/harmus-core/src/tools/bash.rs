//! The bash tool: shell command execution with timeout, cancellation, and
//! process-group kill, rebuilt from the upstream coding-agent's bash tool.

use super::*;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub struct BashTool;

/// Combined output cap for the model-facing result.
const OUTPUT_LIMIT: usize = 100 * 1024;

impl Tool for BashTool {
    fn name(&self) -> &'static str {
        "bash"
    }
    fn description(&self) -> &'static str {
        "Execute a shell command (bash on Unix, PowerShell on Windows) with combined stdout and stderr. Use it for builds, tests, git, and inspection (ls, head, tail) — for reading whole files prefer read, for searching prefer grep/glob."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": prop("Shell command to execute"),
                "timeout": { "type": "number", "description": "Timeout in seconds (optional; default none)" }
            },
            "required": ["command"]
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let Some(command) = str_field(input, "command") else {
            return ToolResult::err("bash: missing required field `command`");
        };
        let timeout_secs = input.get("timeout").and_then(Value::as_f64).filter(|t| *t > 0.0);
        run_shell(&command, timeout_secs, ctx)
    }
}

pub fn run_shell(command: &str, timeout_secs: Option<f64>, ctx: &ToolCtx) -> ToolResult {
    let mut cmd = build_command(command);
    cmd.current_dir(&ctx.cwd);
    for (k, v) in &ctx.env {
        cmd.env(k, v);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(Stdio::null());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return ToolResult::err(format!("bash: failed to spawn shell: {e}")),
    };
    let pid = child.id();

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<String>();
    spawn_reader(stdout, tx.clone());
    spawn_reader(stderr, tx);
    let deadline = timeout_secs.map(|t| Instant::now() + Duration::from_secs_f64(t.min(86_400.0)));
    let started = Instant::now();
    let mut out = String::new();
    let mut timed_out = false;
    let mut cancelled = false;

    loop {
        // Drain available output.
        while let Ok(chunk) = rx.try_recv() {
            if out.len() < OUTPUT_LIMIT {
                out.push_str(&chunk);
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                // Drain the rest.
                while let Ok(chunk) = rx.try_recv() {
                    if out.len() < OUTPUT_LIMIT {
                        out.push_str(&chunk);
                    }
                }
                let code = status.code();
                if timed_out {
                    out.push_str(&format!("\n[harmus] timed out after {}s", timeout_secs.unwrap_or(0.0)));
                    return ToolResult::err(out);
                }
                if cancelled {
                    out.push_str("\n[harmus] cancelled by user");
                    return ToolResult::err(out);
                }
                let truncated = if out.len() >= OUTPUT_LIMIT {
                    out.push_str(&format!("\n… output truncated ({})", crate::util::format_size(OUTPUT_LIMIT as u64)));
                    true
                } else {
                    false
                };
                let _ = truncated;
                let seconds = started.elapsed().as_secs_f32();
                return ToolResult::ok(format!(
                    "{out}\n(exit code {:?}, {:.1}s)",
                    code, seconds
                ));
            }
            Ok(None) => {}
            Err(e) => return ToolResult::err(format!("bash: wait failed: {e}")),
        }

        if ctx.cancel.load(std::sync::atomic::Ordering::Relaxed) {
            kill_group(pid);
            cancelled = true;
            let _ = child.wait();
            continue;
        }
        if let Some(d) = deadline {
            if Instant::now() >= d {
                kill_group(pid);
                timed_out = true;
                let _ = child.wait();
                continue;
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(unix)]
fn build_command(command: &str) -> Command {
    let mut cmd = Command::new(shell_path());
    cmd.arg("-c").arg(command);
    use std::os::unix::process::CommandExt;
    unsafe {
        cmd.pre_exec(|| {
            // Own process group, so one kill reaps the whole tree.
            let _ = libc::setpgid(0, 0);
            Ok(())
        });
    }
    cmd
}

#[cfg(unix)]
fn shell_path() -> String {
    for sh in ["/bin/bash", "/usr/bin/bash", "/bin/zsh", "/bin/sh"] {
        if std::path::Path::new(sh).exists() {
            return sh.to_string();
        }
    }
    "sh".to_string()
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

#[cfg(windows)]
fn build_command(command: &str) -> Command {
    let mut cmd = Command::new("powershell");
    cmd.arg("-NoProfile").arg("-Command").arg(command);
    cmd
}

#[cfg(windows)]
fn kill_group(pid: u32) {
    let _ = (pid,);
}

fn spawn_reader<R: Read + Send + 'static>(reader: Option<R>, tx: mpsc::Sender<String>) {
    if let Some(mut r) = reader {
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match r.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let chunk = String::from_utf8_lossy(&buf[..n]).to_string();
                        if tx.send(chunk).is_err() {
                            break;
                        }
                    }
                }
            }
        });
    }
}
