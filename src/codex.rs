//! The installed Codex CLI owns its login. Only metering data and the final
//! response cross this boundary. Never include raw events in an error.

use std::{
    env,
    io::{BufRead, BufReader, Read, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::{ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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
        f.write_str("The Codex usage report has expired. Check usage again")
    }
}
impl std::error::Error for ExpiredMeter {}

// Both subprocesses must select the same local login and first-party provider.
// Never forward API keys, remote endpoints, repo-relative PATH entries or
// parent agent controls. Managed Codex policy and command rules still apply.
fn command(kind: &str) -> Result<Command> {
    let path = env::var_os("PATH").context("Add the Codex CLI to PATH")?;
    let path = env::join_paths(env::split_paths(&path).filter(|p| p.is_absolute()))?;
    ensure!(
        !path.is_empty(),
        "PATH needs an absolute directory for Codex"
    );
    let mut cmd = Command::new("codex");
    cmd.env_clear().env("PATH", path);
    for key in ["HOME", "CODEX_HOME", "USER", "TMPDIR", "LANG", "LC_ALL"] {
        if let Some(value) = env::var_os(key) {
            if matches!(key, "HOME" | "CODEX_HOME") {
                ensure!(Path::new(&value).is_absolute(), "{key} must be absolute");
            }
            cmd.env(key, value);
        }
    }
    // exec ignores user configuration. app-server cannot, so explicitly use
    // Codex's default file backend on both invocations. This does not migrate
    // credentials or change settings. Keyring-only logins are unsupported.
    cmd.args([
        kind,
        "-c",
        "model_provider=\"openai\"",
        "-c",
        "cli_auth_credentials_store=\"file\"",
        "--disable",
        "apps",
        "--disable",
        "plugins",
    ]);
    Ok(cmd)
}

/// Query only account metadata over the CLI's private stdio connection.
pub fn probe() -> Result<Vec<Meter>> {
    let dir = tempfile::tempdir()?;
    let mut cmd = command("app-server")?;
    cmd.current_dir(dir.path()).args(["--listen", "stdio://"]);
    let (meters, status) = exchange(cmd, Duration::from_secs(30), |input, output| {
        account(input, messages(output, 1024 * 1024))
    })?;
    ensure!(
        status.success(),
        "Codex could not confirm usage. Check the CLI login"
    );
    Ok(meters)
}

fn account(
    mut input: impl Write,
    mut events: impl Iterator<Item = Result<Value>>,
) -> Result<Vec<Meter>> {
    let mut startup_plan: Option<String> = None;
    let mut request =
        |input: &mut dyn Write, id: u8, method: &str, params: Value| -> Result<Value> {
            writeln!(
                input,
                "{}",
                json!({"id":id, "method":method, "params":params})
            )?;
            input.flush()?;
            for event in &mut events {
                let mut event = event?;
                if event.get("id").is_none() && event["method"].is_string() {
                    // Routing readiness is asynchronous and can arrive after
                    // account/read. Check the plan against the authoritative
                    // response below and reject any other late login change.
                    if event["method"] == "account/updated" {
                        let login = &event["params"];
                        ensure!(
                            (id <= 2 || login["reason"] == "workspaceRoutingReady")
                                && login["authMode"] == "chatgpt"
                                && (login["planType"].is_null() || login["planType"].is_string())
                                && startup_plan
                                    .as_ref()
                                    .is_none_or(|p| login["planType"] == *p),
                            "Codex login changed. Check usage again"
                        );
                        startup_plan = login["planType"].as_str().map(str::to_owned);
                    }
                    continue;
                }
                ensure!(
                    event["id"] == id
                        && event.get("error").is_none()
                        && event.get("method").is_none()
                        && event["result"].is_object(),
                    "Codex could not verify the account or limits. Check your login and connection"
                );
                return Ok(event["result"].take());
            }
            bail!("Codex closed the usage check. Verify the CLI version and login")
        };
    let init = request(
        &mut input,
        1,
        "initialize",
        json!({"clientInfo":{
            "name":"shiftkiln", "title":"Shiftkiln", "version": env!("CARGO_PKG_VERSION")
        }}),
    )?;
    ensure!(
        init["userAgent"].is_string(),
        "Unexpected Codex startup response"
    );
    writeln!(input, "{}", json!({"method":"initialized"}))?;
    let auth = request(&mut input, 2, "account/read", json!({"refreshToken":false}))?;
    let plan = auth["account"]["planType"].as_str().unwrap_or_default();
    ensure!(
        auth["requiresOpenaiAuth"] == true
            && auth["account"]["type"] == "chatgpt"
            && matches!(plan, "go" | "plus" | "pro" | "prolite" | "promax"),
        "Sign in to Codex with a personal ChatGPT subscription using `codex login`"
    );
    let report = request(&mut input, 3, "account/rateLimits/read", Value::Null)?;
    ensure!(
        startup_plan.as_ref().is_none_or(|p| p == plan),
        "Codex login changed. Check usage again"
    );
    if let (Some(selected), Some(measured)) = (
        auth["workspaceRouting"]["chatgptAccountId"].as_str(),
        report["accountId"].as_str(),
    ) {
        ensure!(
            selected == measured,
            "Codex measured a different account. Check your login"
        );
    }
    meters(&report, plan, Timestamp::now().as_second())
}

fn meters(report: &Value, plan: &str, now: i64) -> Result<Vec<Meter>> {
    let legacy = &report["rateLimits"];
    let keyed = &report["rateLimitsByLimitId"];
    let bucket = if keyed.is_null() {
        legacy
    } else {
        let main = &keyed["codex"];
        ensure!(main.is_object(), "No standard Codex usage bucket");
        if !legacy.is_null() {
            for key in [
                "primary",
                "secondary",
                "rateLimitReachedType",
                "spendControlReached",
            ] {
                ensure!(main[key] == legacy[key], "Conflicting Codex usage readings");
            }
        }
        main
    };
    for view in [bucket, legacy] {
        ensure!(
            (view["limitId"].is_null() || view["limitId"] == "codex")
                && (view["planType"].is_null() || view["planType"] == plan),
            "Unexpected Codex plan or usage bucket"
        );
    }
    let mut readings = Vec::new();
    for (key, label) in [("primary", "Primary"), ("secondary", "Secondary")] {
        let window = &bucket[key];
        if window.is_null() {
            continue;
        }
        let used = window["usedPercent"]
            .as_u64()
            .filter(|v| *v <= 100)
            .context("Invalid Codex usage percentage")? as u8;
        let resets_at = if window["resetsAt"].is_null() {
            None
        } else {
            let epoch = window["resetsAt"]
                .as_i64()
                .filter(|t| *t > 0 && Timestamp::from_second(*t).is_ok())
                .context("Invalid Codex reset time. Check usage again")?;
            if epoch <= now {
                return Err(ExpiredMeter.into());
            }
            Some(epoch)
        };
        let name = if window["windowDurationMins"].is_null() {
            label.into()
        } else {
            let minutes = window["windowDurationMins"]
                .as_u64()
                .filter(|m| *m > 0)
                .context("Invalid Codex window duration")?;
            match minutes {
                m if m % 1440 == 0 => format!("{}d", m / 1440),
                m if m % 60 == 0 => format!("{}h", m / 60),
                m => format!("{m}m"),
            }
        };
        readings.push(Meter {
            name,
            used,
            resets_at,
        });
    }
    ensure!(!readings.is_empty(), "Codex did not return a usage window");

    // A provider refusal overrides even a low percentage. Some servers return
    // this flag before a meter catches up. Wake at the first possible reset to
    // recheck, never to grant work based on elapsed time alone.
    let denied = report["ordinaryUsageAllowed"] == false
        || !bucket["rateLimitReachedType"].is_null()
        || bucket["spendControlReached"] == true;
    if !readings.iter().any(|m| m.used == 100) {
        if denied {
            let reset = readings
                .iter()
                .filter_map(|m| m.resets_at)
                .min()
                .context("Codex refused included usage without a reset time")?;
            readings.push(Meter {
                name: "Provider limit".into(),
                used: 100,
                resets_at: Some(reset),
            });
        } else {
            // Older CLIs predate ordinaryUsageAllowed. An explicit null on
            // current versions means the backend could not confirm permission.
            ensure!(
                report.get("ordinaryUsageAllowed").is_none_or(|v| v == true)
                    && (bucket["spendControlReached"].is_null()
                        || bucket["spendControlReached"] == false),
                "Codex could not confirm included usage"
            );
        }
    }
    Ok(readings)
}

const REVIEW_SCHEMA: &str = r#"{
    "type":"object", "additionalProperties":false, "required":["verdict","summary"],
    "properties":{"verdict":{"type":"string","enum":["approve","revise"]},"summary":{"type":"string"}}
}"#;

/// Dispatch one stage after the worker has checked a fresh `probe()` result.
pub fn run(dir: &Path, prompt: &str, review: bool) -> Result<Reply> {
    let mut cmd = command("exec")?;
    cmd.current_dir(dir).args([
        "--json",
        "--ephemeral",
        "--ignore-user-config",
        "--disable",
        "multi_agent",
        "-c",
        "web_search=\"disabled\"",
        "-c",
        "approval_policy=\"never\"",
        "-c",
        "sandbox_workspace_write.network_access=false",
        "-c",
        "sandbox_workspace_write.exclude_slash_tmp=true",
        "-c",
        "sandbox_workspace_write.exclude_tmpdir_env_var=true",
        "--sandbox",
        if review {
            "read-only"
        } else {
            "workspace-write"
        },
    ]);
    let mut schema = review.then(tempfile::NamedTempFile::new).transpose()?;
    if let Some(file) = &mut schema {
        file.write_all(REVIEW_SCHEMA.as_bytes())?;
        cmd.arg("--output-schema").arg(file.path());
    }
    cmd.arg("-");
    let prompt = prompt.to_owned();
    let (reply, status) = exchange(cmd, Duration::from_secs(1800), move |mut input, output| {
        input.write_all(prompt.as_bytes())?;
        drop(input);
        result(messages(output, 16 * 1024 * 1024), review)
    })?;
    ensure!(
        status.success() || matches!(reply, Reply::Limited),
        "Codex exited unsuccessfully. Inspect the worktree before retrying"
    );
    Ok(reply)
}

fn hard_limit(error: &Value) -> bool {
    if error["codexErrorInfo"] == "usageLimitExceeded" || error["code"] == "usage_limit_reached" {
        return true;
    }
    // Current exec JSONL preserves only the diagnostic message. Match the
    // provider's leading sentence on a failed event, never model or tool text.
    let msg = error["message"].as_str().unwrap_or_default();
    ["You’ve hit your usage limit", "You've hit your usage limit"]
        .iter()
        .any(|prefix| {
            msg.strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.') || rest.starts_with(" for "))
        })
}

fn result(events: impl Iterator<Item = Result<Value>>, review: bool) -> Result<Reply> {
    let mut started = false;
    let mut completed = false;
    let mut answer = None;
    for event in events {
        let mut event = event?;
        ensure!(!completed, "Unexpected Codex events after completion");
        match event["type"].as_str() {
            Some("thread.started") if !started => {}
            Some("turn.started") if !started => started = true,
            Some("error") if hard_limit(&event) => return Ok(Reply::Limited),
            Some("turn.failed") if hard_limit(&event["error"]) => return Ok(Reply::Limited),
            Some("turn.failed" | "error") => {
                bail!("Codex failed. Check the CLI login and connection")
            }
            Some("item.started" | "item.updated" | "item.completed") if started => {
                let complete = event["type"] == "item.completed";
                let item = &mut event["item"];
                let kind = item["type"].as_str().context("Malformed Codex item")?;
                ensure!(
                    kind != "mcp_tool_call" && !(review && kind == "file_change"),
                    "Unexpected tool use in Codex session"
                );
                if complete && kind == "agent_message" && item["phase"] != "commentary" {
                    ensure!(
                        item["phase"].is_null() || item["phase"] == "final_answer",
                        "Unknown Codex answer phase"
                    );
                    ensure!(answer.is_none(), "Ambiguous Codex response");
                    answer = Some(item["text"].take());
                }
            }
            Some("turn.completed") if started => completed = true,
            _ => bail!("Unexpected Codex event. Check your CLI version"),
        }
    }
    ensure!(completed, "Codex did not finish the turn");
    let Some(Value::String(text)) = answer else {
        bail!("Missing Codex final answer")
    };
    ensure!(
        text.len() <= 32 * 1024 && !text.trim().is_empty(),
        "Invalid Codex answer length"
    );
    if !review {
        return Ok(Reply::Complete(text));
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Verdict {
        verdict: String,
        summary: String,
    }
    let verdict: Verdict =
        serde_json::from_str(&text).map_err(|_| anyhow!("Invalid Codex review"))?;
    ensure!(!verdict.summary.trim().is_empty(), "Empty Codex review");
    match verdict.verdict.as_str() {
        "approve" => Ok(Reply::Approved(verdict.summary)),
        "revise" => Ok(Reply::Revise(verdict.summary)),
        _ => bail!("Invalid Codex verdict"),
    }
}

fn messages(reader: impl Read, max: u64) -> impl Iterator<Item = Result<Value>> {
    let mut reader = BufReader::new(reader).take(max + 1);
    let mut buf = Vec::new();
    std::iter::from_fn(move || {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => None,
            Err(_) => Some(Err(anyhow!("Cannot read Codex output"))),
            Ok(_) if reader.limit() == 0 => Some(Err(anyhow!("Codex exceeded the output limit"))),
            Ok(_) => Some(serde_json::from_slice(&buf).map_err(|_| anyhow!("Invalid Codex JSON"))),
        }
    })
}

// Keep blocking pipe IO off the deadline owner, including the initial write.
// A stalled process must not hold the queue open via an inherited pipe.
fn exchange<T: Send + 'static>(
    mut cmd: Command,
    timeout: Duration,
    io: impl FnOnce(ChildStdin, ChildStdout) -> Result<T> + Send + 'static,
) -> Result<(T, ExitStatus)> {
    let deadline = Instant::now() + timeout;
    let mut child = cmd
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Cannot start Codex. Install the official CLI and check PATH")?;
    let outcome = (|| {
        let input = child.stdin.take().context("Missing Codex input")?;
        let output = child.stdout.take().context("Missing Codex output")?;
        let (send, receive) = mpsc::channel();
        thread::Builder::new().spawn(move || {
            let _ = send.send(io(input, output));
        })?;
        let data = receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .context("Codex timed out or disconnected")??;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok((data, status));
            }
            ensure!(Instant::now() < deadline, "Codex timed out while exiting");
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
mod tests;
