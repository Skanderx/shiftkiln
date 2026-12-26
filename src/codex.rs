//! The installed Codex CLI owns its login. Only metering data and the final
//! response cross this boundary. Never include raw events in an error.

use crate::{
    Meter, Provider, Tokens,
    harness::Turn,
    provider::{ExpiredMeter, Reply, Response, exchange},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

fn command(kind: &str) -> Result<Command> {
    let mut cmd = Provider::Codex.command()?;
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
    let (meters, status) = exchange(
        Provider::Codex,
        cmd,
        Instant::now() + Duration::from_secs(30),
        |input, output| account(input, messages(output, 1024 * 1024)),
    )?;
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
    let profile = if std::env::var_os("CODEX_HOME").is_some() {
        "Check the worker's CODEX_HOME profile"
    } else {
        "Check the worker's default Codex profile"
    };
    ensure!(
        auth["requiresOpenaiAuth"] == true && auth["account"]["type"] == "chatgpt",
        "Sign in to Codex with ChatGPT. {profile} with `codex login status`"
    );
    let plan = auth["account"]["planType"].as_str().unwrap_or_default();
    ensure!(
        matches!(plan, "go" | "plus" | "pro" | "prolite" | "promax"),
        "Codex is signed in. Shiftkiln could not verify a personal ChatGPT subscription. {profile}"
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
    "properties":{"verdict":{"type":"string","enum":["approve","revise","blocked"]},"summary":{"type":"string"}}
}"#;

/// Dispatch one stage after the worker has checked a fresh `probe()` result.
pub(crate) fn implement(dir: &Path, turn: Turn) -> Result<Response> {
    run(dir, turn, Operation::Implement)
}

pub(crate) fn review(dir: &Path, turn: Turn) -> Result<Response> {
    run(dir, turn, Operation::Review)
}

pub(crate) fn research(dir: &Path, turn: Turn) -> Result<Response> {
    run(dir, turn, Operation::Research)
}

pub(crate) fn foreman(dir: &Path, turn: Turn) -> Result<Response> {
    run(dir, turn, Operation::Foreman)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Operation {
    Implement,
    Review,
    Research,
    Foreman,
}

fn run(dir: &Path, turn: Turn, operation: Operation) -> Result<Response> {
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
        if operation != Operation::Implement {
            "read-only"
        } else {
            "workspace-write"
        },
    ]);
    if operation == Operation::Foreman {
        cmd.args(["--skip-git-repo-check", "--ignore-rules"]);
        for feature in [
            "shell_tool",
            "unified_exec",
            "computer_use",
            "view_image",
            "image_generation",
            "multi_agent_v2",
        ] {
            cmd.args(["--disable", feature]);
        }
    }
    if matches!(operation, Operation::Research | Operation::Foreman) {
        cmd.args(["--model", "gpt-6-luna"]);
    }
    let mut schema = (operation == Operation::Review)
        .then(tempfile::NamedTempFile::new)
        .transpose()?;
    if let Some(file) = &mut schema {
        file.write_all(REVIEW_SCHEMA.as_bytes())?;
        cmd.arg("--output-schema").arg(file.path());
    }
    cmd.arg("-");
    let prompt = turn.prompt;
    let (response, status) = exchange(
        Provider::Codex,
        cmd,
        turn.deadline,
        move |mut input, output| {
            input.write_all(prompt.as_bytes())?;
            drop(input);
            result(messages(output, 16 * 1024 * 1024), operation)
        },
    )?;
    ensure!(
        status.success() || matches!(response.reply, Reply::Limited),
        "Codex exited unsuccessfully. Inspect the worktree before retrying"
    );
    Ok(response)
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

fn result(events: impl Iterator<Item = Result<Value>>, operation: Operation) -> Result<Response> {
    let mut started = false;
    let mut completed = false;
    let mut tokens = None;
    let mut answer = None;
    for event in events {
        let mut event = event?;
        ensure!(!completed, "Unexpected Codex events after completion");
        match event["type"].as_str() {
            Some("thread.started") if !started => {}
            Some("turn.started") if !started => started = true,
            Some("error") if hard_limit(&event) => {
                return Ok(Response {
                    reply: Reply::Limited,
                    tokens: None,
                });
            }
            Some("turn.failed") if hard_limit(&event["error"]) => {
                return Ok(Response {
                    reply: Reply::Limited,
                    tokens: None,
                });
            }
            Some("turn.failed" | "error") => {
                bail!("Codex failed. Check the CLI login and connection")
            }
            Some("item.started" | "item.updated" | "item.completed") if started => {
                let complete = event["type"] == "item.completed";
                let item = &mut event["item"];
                let kind = item["type"].as_str().context("Malformed Codex item")?;
                ensure!(
                    kind != "mcp_tool_call",
                    "Codex reported an MCP tool call. Inspect the worktree and retry with local tools only."
                );
                ensure!(
                    operation == Operation::Implement || kind != "file_change",
                    "Codex reported a file change during a read-only session. Inspect the worktree before retrying."
                );
                ensure!(
                    operation != Operation::Foreman
                        || matches!(kind, "reasoning" | "agent_message"),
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
            Some("turn.completed") if started => {
                completed = true;
                // Cached and reasoning subtotals already belong to the totals.
                let usage = &event["usage"];
                tokens = usage["input_tokens"]
                    .as_u64()
                    .zip(usage["output_tokens"].as_u64())
                    .map(|(input, output)| Tokens { input, output });
            }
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
    Ok(Response {
        reply: answer_for(text, operation == Operation::Review)?,
        tokens,
    })
}

fn answer_for(text: String, review: bool) -> Result<Reply> {
    if !review {
        return Ok(Reply::implementation(text));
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
        "blocked" => Ok(Reply::Blocked(verdict.summary)),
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

#[cfg(test)]
mod tests;
