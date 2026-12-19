//! Shared boundaries for the two user-installed command line programs.
use crate::{Provider, claude, codex};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    env,
    os::unix::process::CommandExt,
    path::Path,
    process::{ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Meter {
    pub name: String,
    pub used: u8,
    pub resets_at: Option<i64>,
}

#[derive(Debug)]
pub enum Reply {
    Complete(String),
    Approved(String),
    Revise(String),
    Limited,
}

/// A valid but expired meter can briefly persist after the reported reset.
#[derive(Debug)]
pub(crate) struct ExpiredMeter;
impl std::fmt::Display for ExpiredMeter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The usage report has expired. Check usage again")
    }
}
impl std::error::Error for ExpiredMeter {}

impl Provider {
    pub(crate) fn probe(self) -> Result<Vec<Meter>> {
        match self {
            Self::Codex => codex::probe(),
            Self::Claude => claude::probe(),
        }
    }

    /// Probe and execution must use the same environment. Never inherit API
    /// keys, endpoints, parent agent controls or relative PATH entries.
    pub(crate) fn command(self) -> Result<Command> {
        let path = env::var_os("PATH").context("Set PATH for provider CLIs")?;
        let path = env::join_paths(env::split_paths(&path).filter(|p| p.is_absolute()))?;
        ensure!(!path.is_empty(), "Use absolute directories on PATH");
        let (program, profile) = match self {
            Self::Codex => ("codex", "CODEX_HOME"),
            Self::Claude => ("claude", "CLAUDE_CONFIG_DIR"),
        };
        let mut cmd = Command::new(program);
        cmd.env_clear().env("PATH", path);
        for key in [
            "HOME", profile, "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL",
        ] {
            if let Some(value) = env::var_os(key) {
                if key == "HOME" || key == profile {
                    ensure!(Path::new(&value).is_absolute(), "{key} must be absolute");
                }
                cmd.env(key, value);
            }
        }
        Ok(cmd)
    }
}

// Keep blocking pipe IO off the deadline owner, including the initial write.
// A stalled process must not hold the queue open via an inherited pipe.
pub(crate) fn exchange<T: Send + 'static>(
    provider: Provider,
    mut cmd: Command,
    timeout: Duration,
    io: impl FnOnce(ChildStdin, ChildStdout) -> Result<T> + Send + 'static,
) -> Result<(T, ExitStatus)> {
    let name = provider.label();
    let deadline = Instant::now() + timeout;
    let mut child = cmd
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("Cannot start {name}. Install the official CLI and check PATH"))?;
    let outcome = (|| {
        let input = child.stdin.take().context("Missing CLI input")?;
        let output = child.stdout.take().context("Missing CLI output")?;
        let (send, receive) = mpsc::channel();
        thread::Builder::new().spawn(move || {
            let _ = send.send(io(input, output));
        })?;
        let data = receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .with_context(|| format!("{name} timed out or disconnected"))??;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok((data, status));
            }
            ensure!(Instant::now() < deadline, "{name} timed out while exiting");
            thread::sleep(Duration::from_millis(25));
        }
    })();
    if outcome.is_err() {
        // SAFETY: process_group(0) created a private group with the child's
        // PID. The leader has not been reaped, so its ID cannot be recycled.
        unsafe {
            libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
        }
        let _ = child.wait();
    }
    outcome
}
