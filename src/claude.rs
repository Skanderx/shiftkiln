//! Claude Code owns its authentication. Parse its built-in local /usage command
//! independently from model output. Never persist the report or account data.
use crate::{
    Meter, Provider, Tokens,
    harness::Turn,
    now,
    provider::{ExpiredMeter, Reply, Response, exchange},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use jiff::{
    Timestamp,
    civil::{Date, Time},
    tz::TimeZone,
};
use serde_json::Value;
use std::{
    io::{Read, Write},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const SUBSCRIPTION: &str =
    "You are currently using your subscription to power your Claude Code usage";
const MAX_OUTPUT: u64 = 1024 * 1024;
pub(crate) const FILE_TOOLS: &str = "Read,Glob,Grep,Edit,Write";

fn command() -> Result<Command> {
    let mut cmd = Provider::Claude.command()?;
    // C is the CLI's English format. Do not parse a localised or inferred meter.
    cmd.env("LC_ALL", "C");
    Ok(cmd)
}

fn print_command(tools: &str) -> Result<Command> {
    let mut cmd = command()?;
    cmd.args([
        "--print",
        "--restricted",
        "--safe-mode",
        "--strict-mcp-config",
        "--mcp-config",
        r#"{"mcpServers":{}}"#,
        "--no-chrome",
        "--no-session-persistence",
        "--permission-mode",
        "dontAsk",
        "--permission-prompts",
        "none",
        "--output-format",
        "json",
        "--tools",
        tools,
    ]);
    Ok(cmd)
}

fn invoke(cmd: Command, input: Option<String>, deadline: Instant) -> Result<(Value, bool)> {
    let (data, status) = exchange(Provider::Claude, cmd, deadline, move |mut stdin, stdout| {
        if let Some(text) = input {
            stdin.write_all(text.as_bytes())?;
        }
        drop(stdin);
        let mut bytes = Vec::new();
        stdout.take(MAX_OUTPUT + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_OUTPUT,
            "Claude Code exceeded the response limit"
        );
        serde_json::from_slice(&bytes)
            .map_err(|_| anyhow!("Unexpected Claude Code output. Check the CLI version and login"))
    })?;
    Ok((data, status.success()))
}

// Claude reports uncached input, cache reads and cache creation separately.
// Keep counts only. Partial per-model data would understate the session total.
fn token_counts(usage: &Value) -> Option<Tokens> {
    let models = usage.as_object()?;
    if models.is_empty() {
        return None;
    }
    models
        .values()
        .try_fold(Tokens::default(), |mut sum, model| {
            for field in [
                "inputTokens",
                "cacheReadInputTokens",
                "cacheCreationInputTokens",
            ] {
                sum.input = sum.input.checked_add(model[field].as_u64()?)?;
            }
            sum.output = sum.output.checked_add(model["outputTokens"].as_u64()?)?;
            Some(sum)
        })
}

pub(crate) fn implement(dir: &Path, turn: Turn) -> Result<Response> {
    run(dir, turn, "sonnet", FILE_TOOLS, false)
}

pub(crate) fn review(dir: &Path, turn: Turn) -> Result<Response> {
    run(dir, turn, "sonnet", "Read,Glob,Grep", true)
}

pub(crate) fn research(dir: &Path, turn: Turn) -> Result<Response> {
    run(dir, turn, "haiku", "Read,Glob,Grep", false)
}

pub(crate) fn foreman(dir: &Path, turn: Turn) -> Result<Response> {
    run(dir, turn, "haiku", "", false)
}

fn run(dir: &Path, turn: Turn, model: &str, tools: &str, review: bool) -> Result<Response> {
    let mut cmd = print_command(tools)?;
    cmd.current_dir(dir).args(["--model", model]);
    if review {
        cmd.args(["--json-schema", crate::provider::REVIEW_SCHEMA]);
    }
    if !tools.is_empty() {
        cmd.args(["--allowedTools", tools]);
    }
    let (data, ok) = invoke(cmd, Some(turn.prompt), turn.deadline)?;
    ensure!(
        data["type"] == "result" && data["local_command"].is_null(),
        "Expected a Claude Code session result. Inspect the worktree."
    );
    let tokens = token_counts(&data["modelUsage"]);
    let summary = data["result"].as_str().unwrap_or("").trim();
    // Only classifier fields or a failure from the CLI may signal a limit.
    // Text from a successful model turn is never a usage report.
    if data["is_error"] == true
        && (data["api_error_status"] == 429
            || summary.starts_with("You've hit your limit")
            || summary.starts_with("You've hit your usage limit"))
    {
        return Ok(Response {
            reply: Reply::Limited,
            tokens,
        });
    }
    let denials = data["permission_denials"].as_array().context(
        "Claude Code returned no valid permission report. Check the CLI version and inspect the worktree before retrying.",
    )?;
    ensure!(
        denials.is_empty(),
        "Claude Code denied a tool request. Inspect the worktree and keep edits within the allowed file tools."
    );
    // With --json-schema Claude can finish by calling its structured output
    // tool. Only a review uses that tool. Reply::review validates the verdict.
    let completed = data["stop_reason"] == "end_turn"
        || (review && data["stop_reason"] == "tool_use" && data["structured_output"].is_object());
    ensure!(
        ok && data["subtype"] == "success"
            && data["is_error"] == false
            && data["api_error_status"].is_null()
            && completed
            && data["num_turns"].as_u64().is_some_and(|n| n > 0)
            && (review || (1..=32_768).contains(&summary.len())),
        "Claude Code did not finish the session. Inspect the worktree before retrying."
    );
    Ok(Response {
        reply: if review {
            // Never fall back to free text, even if it looks like an approval.
            Reply::review(&data["structured_output"].to_string(), Provider::Claude)?
        } else {
            Reply::implementation(summary.to_owned())
        },
        tokens,
    })
}

pub(crate) fn probe() -> Result<Vec<Meter>> {
    let tmp = tempfile::tempdir()?;
    let mut auth = command()?;
    auth.current_dir(tmp.path())
        .args(["auth", "status", "--json"]);
    let (account, ok) = invoke(auth, None, Instant::now() + Duration::from_secs(20))?;
    ensure!(
        ok && account["loggedIn"] == true
            && account["authMethod"] == "claude.ai"
            && account["apiProvider"] == "firstParty"
            && matches!(
                account["subscriptionType"].as_str(),
                Some("pro" | "max" | "ultra" | "team" | "enterprise")
            ),
        "Sign in to a supported Claude Code subscription with claude auth login"
    );
    let mut usage = print_command("")?;
    usage.current_dir(tmp.path()).args(["--", "/usage"]);
    let (data, ok) = invoke(usage, None, Instant::now() + Duration::from_secs(45))?;
    ensure!(
        ok && data["type"] == "result"
            && data["subtype"] == "success"
            && data["is_error"] == false
            && data["api_error_status"].is_null()
            && data["local_command"] == "usage"
            && data["num_turns"] == 0
            && data["duration_api_ms"] == 0
            && data["total_cost_usd"].as_f64() == Some(0.)
            && data["modelUsage"].as_object().is_some_and(|x| x.is_empty()),
        "Claude Code did not return a local usage report"
    );
    meters(
        data["result"]
            .as_str()
            .context("No Claude Code usage data")?,
        now(),
    )
}

fn meters(report: &str, at: i64) -> Result<Vec<Meter>> {
    let mut readings = Vec::new();
    let mut included = false;
    for line in report.lines().map(str::trim) {
        if line == SUBSCRIPTION {
            included = true;
            continue;
        }
        if line.contains("using your overages") || line.contains("using usage credits") {
            bail!("Claude Code reports additional usage outside the subscription");
        }
        if !line.starts_with("Current ") {
            continue;
        }
        let (kind, reading) = line
            .split_once(": ")
            .context("Unexpected Claude usage window")?;
        let name = match kind {
            "Current session" => "5h",
            "Current week (all models)" => "7d",
            "Current week (Sonnet only)" => "Sonnet 7d",
            _ => bail!("Unknown Claude usage window. Inspect /usage in Claude Code"),
        };
        ensure!(
            !readings.iter().any(|m: &Meter| m.name == name),
            "Duplicate Claude usage window"
        );
        let (number, reset) = reading
            .split_once("% used")
            .context("Missing Claude usage percentage")?;
        ensure!(
            !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()),
            "Invalid Claude percentage"
        );
        let used = number
            .parse::<u8>()
            .ok()
            .filter(|n| *n <= 100)
            .context("Invalid Claude percentage")?;
        let resets_at = if reset.is_empty() {
            None
        } else {
            let (prefix, value) = reset
                .split_once(" · resets ")
                .context("Unknown Claude reset format")?;
            ensure!(
                prefix.is_empty()
                    || prefix
                        .strip_prefix(" · ")
                        .is_some_and(|label| elapsed_label(name, label)),
                "Unknown Claude reset format"
            );
            Some(reset_time(value, at)?)
        };
        readings.push(Meter {
            name: name.into(),
            used,
            resets_at,
        });
    }
    ensure!(
        included
            && ["5h", "7d"]
                .iter()
                .all(|n| readings.iter().any(|m| &m.name == n)),
        "Claude Code could not confirm included session and weekly usage. Check /usage"
    );
    Ok(readings)
}

// Claude Code 2.1.352 adds elapsed time before the explicit reset. Validate the
// label against the window, but never infer availability or reset time from it.
fn elapsed_label(window: &str, label: &str) -> bool {
    fn number(s: &str) -> Option<u8> {
        if s.is_empty() || s.len() > 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    }
    if window != "5h" {
        return label
            .strip_prefix("day ")
            .and_then(|s| s.strip_suffix(" of 7"))
            .and_then(number)
            .is_some_and(|day| (1..=7).contains(&day));
    }
    let Some(duration) = label.strip_suffix(" of 5h") else {
        return false;
    };
    let (hours, minutes) = match duration.split_once('h') {
        Some((h, "")) => (number(h), Some(0)),
        Some((h, m)) => (
            number(h),
            m.strip_prefix(' ')
                .and_then(|s| s.strip_suffix('m'))
                .and_then(number),
        ),
        None => (Some(0), duration.strip_suffix('m').and_then(number)),
    };
    matches!(
        (hours, minutes),
        (Some(0..=4), Some(0..=59)) | (Some(5), Some(0))
    )
}

/// Resolve a wall time only in the zone printed by the CLI. A session reset
/// may omit the day and a weekly reset may cross the end of the year.
fn reset_time(value: &str, at: i64) -> Result<i64> {
    let (when, zone) = value
        .strip_suffix(')')
        .and_then(|x| x.rsplit_once(" ("))
        .context("Claude reset needs a time zone")?;
    let zone = TimeZone::get(zone).map_err(|_| anyhow!("Unknown Claude reset time zone"))?;
    let today = zone.to_datetime(Timestamp::from_second(at)?).date();
    let (day, clock) = match when.split_once(" at ") {
        Some((date, time)) => (Some(date), time),
        None => (None, when),
    };
    let format = if clock.contains(':') {
        "%I:%M%p"
    } else {
        "%I%p"
    };
    let time = Time::strptime(format, clock).map_err(|_| anyhow!("Invalid Claude reset clock"))?;
    let mut dates = vec![];
    if let Some(label) = day {
        for year in today.year() - 1..=today.year() + 1 {
            if let Ok(date) = Date::strptime("%Y %b %d", format!("{year} {label}")) {
                dates.push(date);
            }
        }
    } else {
        dates.extend([today, today.tomorrow()?]);
    }
    ensure!(!dates.is_empty(), "Invalid Claude reset date");
    let horizon = if day.is_some() { 8 * 86400 } else { 6 * 3600 };
    for date in dates {
        let Ok(reset) = zone
            .to_ambiguous_timestamp(date.to_datetime(time))
            .unambiguous()
        else {
            continue;
        };
        let delta = reset.as_second() - at;
        if (1..=horizon).contains(&delta) {
            return Ok(reset.as_second());
        }
    }
    Err(ExpiredMeter.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn epoch(raw: &str) -> i64 {
        raw.parse::<Timestamp>().unwrap().as_second()
    }

    #[test]
    fn resolve_cli_wall_times_in_the_reported_zone() {
        let at = epoch("2026-12-31T22:45:00Z");
        for (input, expected) in [
            ("12am (Africa/Tunis)", "2026-12-31T23:00:00Z"),
            ("1:37am (Africa/Tunis)", "2027-01-01T00:37:00Z"),
            ("Jan 3 at 12pm (UTC)", "2027-01-03T12:00:00Z"),
            ("Dec 31 at 11pm (UTC)", "2026-12-31T23:00:00Z"),
            ("Jan 1 at 10am (America/New_York)", "2027-01-01T15:00:00Z"),
        ] {
            assert_eq!(reset_time(input, at).unwrap(), epoch(expected), "{input}");
        }
        assert!(
            reset_time("10:44pm (UTC)", at)
                .unwrap_err()
                .is::<ExpiredMeter>()
        );
        for input in [
            "Dec 35 at 10am (UTC)",
            "11pm",
            "11pm (Not/AZone)",
            "tomorrow (UTC)",
            "Dec 15 at 9am (UTC)",
        ] {
            assert!(reset_time(input, at).is_err(), "{input}");
        }
        // Neither a nonexistent local hour nor an ambiguous hour grants capacity.
        assert!(reset_time("2:30am (America/New_York)", epoch("2026-03-08T06:40:00Z")).is_err());
        assert!(reset_time("1:30am (America/New_York)", epoch("2026-11-01T04:50:00Z")).is_err());
    }

    #[test]
    fn elapsed_time_is_display_only_and_must_match_its_window() {
        let at = epoch("2026-03-03T13:00:00Z");
        let valid = format!(
            "{SUBSCRIPTION}\nCurrent session: 31% used · 1h 50m of 5h · resets Mar 3 at 4:10pm (UTC)\nCurrent week (all models): 87% used · day 3 of 7 · resets Mar 8 at 10am (UTC)"
        );
        let windows = meters(&valid, at).unwrap();
        assert_eq!(windows[0].used, 31);
        assert_eq!(windows[0].resets_at, Some(epoch("2026-03-03T16:10:00Z")));
        assert_eq!(windows[1].used, 87);
        assert_eq!(windows[1].resets_at, Some(epoch("2026-03-08T10:00:00Z")));
        for elapsed in ["0m", "43m", "1h", "3h 05m", "5h"] {
            assert!(meters(&valid.replace("1h 50m", elapsed), at).is_ok());
        }
        for invalid in [
            valid.replace("1h 50m", "1h 61m"),
            valid.replace("1h 50m", "6h"),
            valid.replace("1h 50m of 5h", "day 1 of 7"),
            valid.replace("1h 50m of 5h", "1h of 6h"),
            valid.replace("day 3 of 7", "day 0 of 7"),
            valid.replace("day 3 of 7", "day 8 of 7"),
            valid.replace("day 3 of 7", "day 1 of 30"),
            valid.replace("day 3 of 7", "unknown · day 3 of 7"),
            valid.replace(" · resets Mar 3 at 4:10pm (UTC)", ""),
            valid.replace("day 3 of 7", "using usage credits"),
        ] {
            assert!(meters(&invalid, at).is_err(), "{invalid}");
        }
    }

    #[test]
    fn require_an_unambiguous_included_session_and_week() {
        let at = epoch("2026-03-03T13:00:00Z");
        let valid = format!(
            "{SUBSCRIPTION}\nCurrent session: 0% used\nCurrent week (all models): 23% used · resets Mar 8 at 10am (UTC)"
        );
        let extended =
            format!("{valid}\nCurrent week (Sonnet only): 88% used · resets Mar 7 at 11am (UTC)");
        let windows = meters(&extended, at).unwrap();
        assert_eq!(windows.len(), 3);
        assert_eq!(windows[2].used, 88);
        assert_eq!(windows[2].name, "Sonnet 7d");
        for invalid in [
            valid.replace(SUBSCRIPTION, ""),
            valid.replace("0% used", "105% used"),
            valid.replace("0% used", "-1% used"),
            valid.replace("0% used", "0.5% used"),
            valid.replace("Current session", "Session"),
            valid.replace(" (all models)", " (other)"),
            valid.replace(" · resets", " · unknown"),
            format!("{valid}\nCurrent session: 1% used"),
            format!("{valid}\nYou are currently using your overages"),
            format!("{valid}\nYou are currently using usage credits"),
        ] {
            assert!(meters(&invalid, at).is_err(), "{invalid}");
        }
    }
}
