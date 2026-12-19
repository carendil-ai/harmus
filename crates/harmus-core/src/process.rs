//! Shell process execution shared by the `bash` tool, verification, the
//! test runner, and diagnostics: bounded output, timeouts, cancellation, and
//! process-group cleanup.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Outcome of one shell command.
#[derive(Debug, Clone)]
pub struct ShellOutcome {
    /// Combined stdout and stderr, capped at the caller's limit.
    pub output: String,
    pub exit: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub duration_ms: u64,
    pub truncated: bool,
}

impl ShellOutcome {
    pub fn success(&self) -> bool {
        !self.timed_out && !self.cancelled && self.exit == Some(0)
    }
}

/// Run a shell command in `cwd`. `timeout` bounds the wall clock; `cancel`
/// kills the process group when set.
pub fn run_shell(
    command: &str,
    cwd: &Path,
    timeout: Option<Duration>,
    cancel: &AtomicBool,
    env: &[(String, String)],
    output_limit: usize,
) -> Result<ShellOutcome, String> {
    let mut cmd = build_command(command);
    cmd.current_dir(cwd);
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn shell: {e}"))?;
    let pid = child.id();

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<String>();
    spawn_reader(stdout, tx.clone());
    spawn_reader(stderr, tx);
    let deadline = timeout.map(|t| Instant::now() + t.min(Duration::from_secs(86_400)));
    let started = Instant::now();
    let mut out = String::new();
    let mut truncated = false;
    let mut timed_out = false;
    let mut cancelled = false;

    loop {
        while let Ok(chunk) = rx.try_recv() {
            if out.len() < output_limit {
                let remaining = output_limit - out.len();
                if chunk.len() > remaining {
                    out.push_str(&chunk[..floor_char_boundary(&chunk, remaining)]);
                    truncated = true;
                } else {
                    out.push_str(&chunk);
                }
            } else {
                truncated = true;
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                // Readers may still flush buffered output.
                std::thread::sleep(Duration::from_millis(10));
                while let Ok(chunk) = rx.try_recv() {
                    if out.len() < output_limit {
                        let remaining = output_limit - out.len();
                        if chunk.len() > remaining {
                            out.push_str(&chunk[..floor_char_boundary(&chunk, remaining)]);
                            truncated = true;
                        } else {
                            out.push_str(&chunk);
                        }
                    } else {
                        truncated = true;
                    }
                }
                return Ok(ShellOutcome {
                    output: out,
                    exit: status.code(),
                    timed_out,
                    cancelled,
                    duration_ms: started.elapsed().as_millis() as u64,
                    truncated,
                });
            }
            Ok(None) => {}
            Err(e) => return Err(format!("wait failed: {e}")),
        }

        if cancel.load(Ordering::Relaxed) {
            kill_group(pid);
            cancelled = true;
            let _ = child.wait();
            continue;
        }
        if let Some(deadline) = deadline {
            if Instant::now() >= deadline {
                kill_group(pid);
                timed_out = true;
                let _ = child.wait();
                continue;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn floor_char_boundary(s: &str, mut index: usize) -> usize {
    index = index.min(s.len());
    while index > 0 && !s.is_char_boundary(index) {
        index -= 1;
    }
    index
}

#[cfg(unix)]
fn build_command(command: &str) -> Command {
    let mut cmd = Command::new(shell_path());
    cmd.arg("-c").arg(command);
    use std::os::unix::process::CommandExt;
    unsafe {
        cmd.pre_exec(|| {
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
pub fn kill_group(pid: u32) {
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
pub fn kill_group(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .status();
}

fn spawn_reader<R: Read + Send + 'static>(reader: Option<R>, tx: mpsc::Sender<String>) {
    if let Some(mut reader) = reader {
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_output_and_exit() {
        let dir = std::env::temp_dir();
        let cancel = AtomicBool::new(false);
        let out = run_shell(
            "echo hello; echo err >&2; exit 3",
            &dir,
            Some(Duration::from_secs(10)),
            &cancel,
            &[],
            1024,
        )
        .unwrap();
        assert!(out.output.contains("hello"));
        assert!(out.output.contains("err"));
        assert_eq!(out.exit, Some(3));
        assert!(!out.success());
    }

    #[test]
    fn enforces_timeout() {
        let dir = std::env::temp_dir();
        let cancel = AtomicBool::new(false);
        let out = run_shell(
            "sleep 5",
            &dir,
            Some(Duration::from_millis(150)),
            &cancel,
            &[],
            1024,
        )
        .unwrap();
        assert!(out.timed_out);
    }

    #[test]
    fn cancellation_stops_the_process() {
        let dir = std::env::temp_dir();
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            flag.store(true, Ordering::Relaxed);
        });
        let out = run_shell("sleep 5", &dir, None, &cancel, &[], 1024).unwrap();
        assert!(out.cancelled);
    }

    #[test]
    fn truncates_large_output() {
        let dir = std::env::temp_dir();
        let cancel = AtomicBool::new(false);
        let out = run_shell(
            "yes x | head -c 100000",
            &dir,
            Some(Duration::from_secs(10)),
            &cancel,
            &[],
            500,
        )
        .unwrap();
        assert!(out.truncated);
        assert!(out.output.len() <= 500);
    }
}
