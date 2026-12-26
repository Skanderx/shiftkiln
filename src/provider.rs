//! Shared boundaries for the two user-installed command line programs.
use crate::{Provider, Tokens, claude, codex};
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
pub(crate) struct Response {
    pub reply: Reply,
    pub tokens: Option<Tokens>,
}

#[derive(Debug)]
pub enum Reply {
    Complete(String),
    Blocked(String),
    Approved(String),
    Revise(String),
    Limited,
}

pub(crate) const REVIEW_SCHEMA: &str = r#"{
    "type":"object", "additionalProperties":false, "required":["verdict","summary"],
    "properties":{"verdict":{"type":"string","enum":["approve","revise","blocked"]},"summary":{"type":"string"}}
}"#;

impl Reply {
    pub(crate) fn review(text: &str, provider: Provider) -> Result<Self> {
        let name = provider.label();
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Verdict {
            verdict: String,
            summary: String,
        }
        // Serde also accepts an array of positional values for a struct.
        ensure!(text.trim_start().starts_with('{'), "Invalid {name} review");
        let verdict: Verdict =
            serde_json::from_str(text).map_err(|_| anyhow::anyhow!("Invalid {name} review"))?;
        ensure!(
            (1..=32_768).contains(&verdict.summary.trim().len()),
            "Empty {name} review"
        );
        match verdict.verdict.as_str() {
            "approve" => Ok(Reply::Approved(verdict.summary)),
            "revise" => Ok(Reply::Revise(verdict.summary)),
            "blocked" => Ok(Reply::Blocked(verdict.summary)),
            _ => anyhow::bail!("Invalid {name} verdict"),
        }
    }

    /// Both implementers use one explicit stop signal in their final response.
    /// A blocker can only hold work. Text can never authorize a commit.
    pub(crate) fn implementation(text: String) -> Self {
        let mut body = text.trim();
        // A self-review line never hides a blocker reported right below it.
        if body.starts_with("SELF_REVIEW:") {
            body = body.split_once('\n').map_or("", |(_, rest)| rest.trim());
        }
        let (first, rest) = body.split_once('\n').unwrap_or((body, ""));
        let reason = if matches!(first.trim(), "BLOCKED" | "**BLOCKED**") {
            Some(rest)
        } else {
            ["BLOCKED:", "**BLOCKED**:", "**BLOCKED:**"]
                .into_iter()
                .find_map(|marker| body.strip_prefix(marker))
        };
        match reason.map(str::trim) {
            Some("") => Self::Blocked("The implementer reported a blocker without details.".into()),
            Some(value) => Self::Blocked(value.into()),
            None => Self::Complete(text),
        }
    }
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
    deadline: Instant,
    io: impl FnOnce(ChildStdin, ChildStdout) -> Result<T> + Send + 'static,
) -> Result<(T, ExitStatus)> {
    let name = provider.label();
    ensure!(
        Instant::now() < deadline,
        "{name} session deadline passed before launch"
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_first_line_can_request_input() {
        for text in [
            "BLOCKED: missing file",
            "BLOCKED\r\nmissing file",
            "**BLOCKED**\nmissing file",
            "BLOCKED",
        ] {
            assert!(
                matches!(Reply::implementation(text.into()), Reply::Blocked(reason) if !reason.is_empty()),
                "{text}"
            );
        }
        for text in [
            "Fixed BLOCKED: status",
            "BLOCKED_COUNT = 0",
            "Summary\nBLOCKED",
            "BLOCKED cases now work",
        ] {
            assert!(
                matches!(Reply::implementation(text.into()), Reply::Complete(_)),
                "{text}"
            );
        }
    }

    #[test]
    fn a_self_review_line_cannot_hide_a_blocker() {
        for text in [
            "SELF_REVIEW: checked\n**BLOCKED**\nWhich row?",
            "SELF_REVIEW: checked\n\nBLOCKED: Which row?",
        ] {
            assert!(
                matches!(Reply::implementation(text.into()), Reply::Blocked(reason) if reason == "Which row?"),
                "{text}"
            );
        }
        let text = "SELF_REVIEW: checked\nBLOCKED_COUNT is now zero";
        assert!(
            matches!(Reply::implementation(text.into()), Reply::Complete(body) if body == text)
        );
    }

    #[test]
    fn a_verdict_must_be_one_unambiguous_object() {
        for text in [
            r#"["approve","ok"]"#,
            r#"{"verdict":"revise","verdict":"approve","summary":"ok"}"#,
            r#"{"verdict":"approve","summary":"ok"} {}"#,
        ] {
            assert!(Reply::review(text, Provider::Codex).is_err(), "{text}");
        }
        let text = " \n{\"verdict\":\"approve\",\"summary\":\"ok\"}\n";
        assert!(matches!(
            Reply::review(text, Provider::Codex),
            Ok(Reply::Approved(_))
        ));
    }

    #[test]
    fn expired_budget_never_launches_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let mut cmd = Command::new("/bin/sh");
        cmd.current_dir(dir.path()).args(["-c", "touch launched"]);
        let err = exchange(Provider::Claude, cmd, Instant::now(), |_, _| Ok(())).unwrap_err();
        assert!(err.to_string().contains("before launch"));
        assert!(!dir.path().join("launched").exists());
    }
}
