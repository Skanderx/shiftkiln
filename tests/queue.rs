//! Black-box checks drive the built CLI contract. No network or sign-in.
use serde_json::Value;
use shiftkiln::{Store, now};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

struct Fixture {
    _tmp: TempDir,
    bin: PathBuf,
    home: PathBuf,
    repo: PathBuf,
}

fn git(repo: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(repo)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@localhost",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim().into()
}

fn parse(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (bin, repo, home) = (root.join("bin"), root.join("source"), root.join("queue"));
        fs::create_dir(&bin).unwrap();
        fs::create_dir(&repo).unwrap();
        let file = bin.join("codex");
        fs::write(&file, include_bytes!("codex_fixture.py")).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
        let claude = bin.join("claude");
        fs::write(&claude, include_bytes!("claude_fixture.py")).unwrap();
        fs::set_permissions(claude, fs::Permissions::from_mode(0o700)).unwrap();
        let check = bin.join("fixture-check");
        fs::write(
            &check,
            r#"#!/bin/sh
set -eu
echo "$1" >> "$(dirname "$0")/calls"
echo 'private-check-marker' >&2
grep -q green example.txt
"#,
        )
        .unwrap();
        fs::set_permissions(check, fs::Permissions::from_mode(0o700)).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("README"), "fixture").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "Initial"]);
        fs::write(repo.join("README"), "uncommitted edit").unwrap();
        let f = Self {
            _tmp: tmp,
            bin,
            home,
            repo,
        };
        f.ok(&[
            "init",
            "--check",
            "fixture-check full",
            "--quick",
            "fixture-check quick",
        ]);
        f
    }
    fn cmd(&self, args: &[&str]) -> Command {
        let mut p = self.plain_cmd();
        p.arg("--json").args(args);
        p
    }
    fn plain_cmd(&self) -> Command {
        let mut p = Command::new(env!("CARGO_BIN_EXE_shiftkiln"));
        let mut paths = vec![self.bin.clone()];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        p.current_dir(&self.repo)
            .env("SHIFTKILN_HOME", &self.home)
            .env("HOME", &self.home)
            .env("CODEX_HOME", self.home.join("profile"))
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("ANTHROPIC_API_KEY", "should-never-reach-cli")
            .env("ANTHROPIC_AUTH_TOKEN", "should-never-reach-cli")
            .env("ANTHROPIC_BASE_URL", "should-never-reach-cli")
            .env("CLAUDE_CODE_USE_BEDROCK", "1")
            .env("CLAUDE_CODE_OAUTH_TOKEN", "should-never-reach-cli")
            .env("CLAUDE_AGENT_SDK_VERSION", "fixture")
            .env("OPENAI_API_KEY", "should-never-reach-cli")
            .env("CODEX_API_KEY", "should-never-reach-cli")
            .env("GITHUB_TOKEN", "should-never-reach-cli")
            .env("OPENAI_BASE_URL", "should-never-reach-cli");
        p
    }
    fn spawn(&self, args: &[&str]) -> Child {
        let mut cmd = self.cmd(args);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd.spawn().unwrap()
    }
    /// Errors stay visible in the test output.
    fn spawn_stdout(&self, args: &[&str]) -> Child {
        self.cmd(args).stdout(Stdio::piped()).spawn().unwrap()
    }
    fn ok(&self, args: &[&str]) -> Value {
        parse(self.cmd(args).output().unwrap())
    }
    fn bad(&self, args: &[&str]) {
        let out = self.cmd(args).output().unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert!(serde_json::from_slice::<Value>(&out.stderr).unwrap()["error"].is_string());
    }
    fn set(&self, key: &str, value: &str) {
        fs::write(self.bin.join(key), value).unwrap();
    }
    fn calls(&self) -> String {
        fs::read_to_string(self.bin.join("calls")).unwrap_or_default()
    }
    fn ready(&self, mode: &str) {
        self.set("mode", mode);
        self.ok(&["add", "fixture task", "--key", "one"]);
        self.ok(&["resume"]);
    }
    fn once(&self) -> Value {
        self.ok(&["run", "--once"]);
        self.ok(&["show", "1"])
    }
    fn clear_wait(&self) {
        fs::remove_file(self.bin.join("wait")).unwrap()
    }
    fn until(&self, condition: impl Fn() -> bool) {
        let start = Instant::now();
        while !condition() {
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "{}",
                self.calls()
            );
            thread::sleep(Duration::from_millis(35));
        }
    }
}

#[test]
fn complete_checks_commit_and_dependency_use_approved_parent_only() {
    let f = Fixture::new();
    f.ready("ok");
    assert_eq!(f.ok(&["add", "fixture task", "--key", "one"])["id"], 1);
    f.bad(&["add", "another", "--key", "one"]);
    f.ok(&["add", "next fixture task", "--after", "1"]);
    let t = f.once();
    assert_eq!(t["task"]["status"], "done", "{t}");
    assert_eq!(f.calls(), "usage\nimplement\nquick\nusage\nreview\nfull\n");
    assert_eq!(git(&f.repo, &["branch", "--show-current"]), "main");
    assert_eq!(
        fs::read_to_string(f.repo.join("README")).unwrap(),
        "uncommitted edit"
    );
    assert_eq!(
        git(&f.repo, &["show", "shiftkiln/task-1:example.txt"]),
        "green"
    );
    f.once();
    assert_eq!(
        git(&f.repo, &["rev-parse", "shiftkiln/task-2^"]),
        t["task"]["commit"]
    );
    assert_eq!(f.ok(&["status"])["done"], 2);
    assert_eq!(
        fs::metadata(f.home.join("queue.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[test]
fn missing_quota_wrong_login_and_both_thresholds_fail_closed() {
    for (name, value) in [
        ("account", "apiKey"),
        ("mode", "no_meters"),
        ("used", "85"),
        ("week", "99"),
    ] {
        let f = Fixture::new();
        f.ready("ok");
        f.set(name, value);
        let t = f.once();
        assert_eq!(t["task"]["phase"], "implement");
        assert_eq!(f.calls(), "usage\n");
        f.once();
        assert_eq!(f.calls(), "usage\n");
        f.set(
            name,
            match name {
                "account" => "chatgpt",
                "mode" => "ok",
                _ => "10",
            },
        );
        f.ok(&["usage"]);
        f.ok(&["resume"]);
        assert_eq!(f.once()["task"]["status"], "done");
    }
}

#[test]
fn retry_usage_rechecks_the_workers_profile_before_resuming_review() {
    let f = Fixture::new();
    f.ready("wait_review");
    let checked = f.once();
    assert_eq!(checked["task"]["phase"], "review");
    f.set("used", "12");
    f.ok(&["usage"]);

    // The app inherited a different profile after a restart. A healthy
    // measurement in a terminal cannot vouch for the worker's own login.
    f.set("plan", "business");
    let blocked = f.ok(&["run", "--once"]);
    let reason = blocked["providers"]["codex"]["blocker"].as_str().unwrap();
    assert!(reason.contains("signed in"), "{reason}");
    assert!(reason.contains("personal ChatGPT subscription"), "{reason}");
    assert!(reason.contains("CODEX_HOME"), "{reason}");
    assert!(!reason.contains(f.home.to_str().unwrap()));
    assert!(!reason.contains("business"));
    f.set("plan", "plus");
    f.ok(&["usage"]);
    assert_eq!(f.ok(&["status"])["worker"]["mode"], "blocked");
    let calls = f.calls();

    f.set("plan", "self_serve_business_prolite");
    f.ok(&["retry-usage", "--provider", "codex"]);
    assert_eq!(f.calls(), calls);
    let retried = f.ok(&["run", "--once"]);
    assert_eq!(retried["worker"]["mode"], "blocked");
    let reason = retried["providers"]["codex"]["blocker"].as_str().unwrap();
    assert!(reason.contains("signed in"), "{reason}");
    assert!(!reason.contains("self_serve_business_prolite"));
    assert_eq!(f.calls(), format!("{calls}usage\n"));

    f.set("plan", "plus");
    f.ok(&["retry-usage", "--provider", "codex"]);
    assert_eq!(f.once()["task"]["status"], "done");
    assert_eq!(f.calls(), format!("{calls}usage\nusage\nreview\nfull\n"));
}

#[test]
fn reviewed_tree_is_checked_again_after_a_wait() {
    let f = Fixture::new();
    f.ready("wait_review");
    let t = f.once();
    assert_eq!(t["task"]["phase"], "review");
    assert_eq!(t["task"]["attempts"], 1);
    f.set("used", "10");
    f.ok(&["usage"]);
    fs::write(
        Path::new(t["worktree"].as_str().unwrap()).join("example.txt"),
        "unverified",
    )
    .unwrap();
    assert_eq!(f.once()["task"]["status"], "held");
    assert!(!f.calls().contains("review"));
    f.ok(&["retry", "1", "--note", "Restore the requested work"]);
    f.set("mode", "ok");
    assert_eq!(f.once()["task"]["status"], "done");
}

#[test]
fn recovers_after_reset_and_skips_completed_checks() {
    let f = Fixture::new();
    f.ready("wait_review");
    let t = f.once();
    assert_eq!(t["task"]["phase"], "review");
    let calls = f.calls();
    f.ok(&["retry-usage", "--provider", "codex"]);
    f.once();
    assert_eq!(f.calls(), calls);
    // Move only the recorded clock past reset to avoid a real five-hour wait.
    f.edit_state(|s| s["usage"]["windows"][0]["resets_at"] = (now() - 1).into());
    f.set("used", "2");
    assert_eq!(f.once()["task"]["status"], "done");
    assert_eq!(f.calls(), format!("{calls}usage\nreview\nfull\n"));
}

#[test]
fn a_failed_quick_check_gets_one_repair_before_the_expensive_steps() {
    let f = Fixture::new();
    f.ready("fail_once");
    let t = f.once();
    assert_eq!(t["task"]["status"], "done", "{t}");
    assert_eq!(
        f.calls(),
        "usage\nimplement\nquick\nusage\nimplement\nquick\nusage\nreview\nfull\n"
    );
}

#[test]
fn persistent_failures_stop_and_independent_tasks_continue() {
    let f = Fixture::new();
    f.ready("fail_check");
    f.ok(&["add", "dependent fixture task", "--after", "1"]);
    f.ok(&["add", "independent fixture task"]);
    let t = f.once();
    assert_eq!(t["task"]["status"], "held");
    assert_eq!(f.calls().matches("implement").count(), 2);
    assert!(!f.calls().contains("full"));
    f.set("mode", "ok");
    f.once();
    assert_eq!(f.ok(&["show", "3"])["task"]["status"], "done");
    assert_eq!(f.ok(&["show", "2"])["task"]["status"], "queued");
    let calls = f.calls();
    f.once();
    assert_eq!(f.calls(), calls);
    f.bad(&["cancel", "1"]);
    f.ok(&["cancel", "2"]);
    f.ok(&["cancel", "1"]);
    assert_eq!(f.ok(&["list"])[0]["status"], "cancelled");
}

#[test]
fn no_false_positive_for_empty_changes_failed_turns_or_bad_reviews() {
    for mode in [
        "noop",
        "crash",
        "malformed",
        "array_review",
        "revise",
        "review_edit",
    ] {
        let f = Fixture::new();
        f.ready(mode);
        let t = f.once();
        assert_eq!(t["task"]["status"], "held", "{mode} {t}");
        assert!(t["task"]["commit"].is_null());
        assert_eq!(
            git(&f.repo, &["rev-parse", "HEAD"]),
            git(&f.repo, &["rev-parse", "shiftkiln/task-1"])
        );
        if mode == "revise" {
            assert_eq!(f.calls().matches("review").count(), 2)
        }
    }
}

#[test]
fn unexpected_review_tools_hold_the_checked_tree_without_persisting_private_events() {
    for (mode, problem) in [("review_mcp", "MCP"), ("review_patch", "file change")] {
        let f = Fixture::new();
        f.ready(mode);
        let held = f.once();
        let t = &held["task"];
        assert_eq!(t["status"], "held");
        assert_eq!(t["phase"], "review");
        assert!(t["commit"].is_null());
        assert!(t["note"].as_str().unwrap().contains(problem), "{t}");
        assert!(
            !fs::read_to_string(f.home.join("queue.json"))
                .unwrap()
                .contains("private-")
        );
        let calls = f.calls();
        f.once();
        assert_eq!(f.calls(), calls);
        f.set("mode", "ok");
        f.ok(&["retry", "1"]);
        let done = f.once();
        assert_eq!(done["task"]["status"], "done");
        assert_eq!(done["task"]["tree"], t["tree"]);
        assert_eq!(f.calls(), format!("{calls}usage\nreview\nfull\n"));
    }
}

#[test]
fn mid_turn_refusal_saves_work_and_waits_for_a_new_measurement() {
    let f = Fixture::new();
    f.ready("hard");
    assert_eq!(f.once()["task"]["status"], "queued");
    f.once();
    assert_eq!(f.calls(), "usage\nimplement\nusage\n");
    f.set("mode", "ok");
    f.set("used", "0");
    f.ok(&["usage"]);
    assert_eq!(f.once()["task"]["status"], "done");
}

#[test]
fn lower_codex_limit_during_probe_guards_dispatch_and_resume() {
    let f = Fixture::new();
    f.ready("ok");
    f.ok(&["limit", "90"]);
    let reset = now() + 7200;
    f.set("reset", &reset.to_string());
    f.set("used", "80");
    f.set("week", "79");
    f.set("wait", "1");
    f.set("pause_at", "usage");
    let worker = f
        .cmd(&["run", "--once"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    f.until(|| f.calls() == "usage\n");
    f.ok(&["limit", "80"]);
    f.clear_wait();
    parse(worker.wait_with_output().unwrap());

    let plan = f.ok(&["plan", "--explain"]);
    let info = &plan["tasks"][0]["explanation"];
    assert!(plan["next_step"].is_null());
    assert_eq!(info["reason"], "provider_wait");
    assert_eq!(info["provider"], "codex");
    assert_eq!(info["next_at"], reset);
    let wait = &info["usage_wait"];
    assert_eq!(wait["source"], "saved");
    assert_eq!(wait["limit"], 80);
    assert_eq!(
        wait["windows"],
        serde_json::json!([{"name":"5h","used":80,"resets_at":reset}])
    );
    assert_eq!(f.ok(&["status"])["usage"]["windows"][1]["used"], 79);
    let task = f.ok(&["show", "1"]);
    assert_eq!(task["task"]["status"], "queued");
    assert_eq!(task["task"]["attempts"], 0);
    assert_eq!(f.calls(), "usage\n");

    // An early reset clears the saved wait, but cannot lift a manual pause.
    f.ok(&["pause"]);
    f.set("used", "2");
    assert_eq!(f.ok(&["usage"])["windows"][0]["used"], 2);
    assert_eq!(f.ok(&["run", "--once"])["worker"]["mode"], "paused");
    assert_eq!(f.calls(), "usage\nusage\n");

    // The worker must act on its own measurement even after a low refresh.
    f.set("used", "80");
    f.ok(&["resume"]);
    assert_eq!(f.once()["task"]["attempts"], 0);
    assert_eq!(f.calls(), "usage\nusage\nusage\n");
    f.set("used", "2");
    f.ok(&["usage"]);
    let done = f.once();
    assert_eq!(done["task"]["status"], "done");
    assert_eq!(done["task"]["attempts"], 1);
    assert_eq!(
        f.calls(),
        "usage\nusage\nusage\nusage\nusage\nimplement\nquick\nusage\nreview\nfull\n"
    );
}

#[test]
fn manual_pause_during_probe_or_model_and_exclusive_worker_lease() {
    for step in ["usage", "implement"] {
        let f = Fixture::new();
        f.ready("ok");
        f.set("wait", "1");
        f.set("pause_at", step);
        let child = f.spawn(&["run", "--once"]);
        f.until(|| f.calls().contains(step));
        f.bad(&["run", "--once"]);
        f.bad(&["cancel", "1"]);
        assert_eq!(f.ok(&["pause"])["worker"]["mode"], "pausing");
        f.clear_wait();
        parse(child.wait_with_output().unwrap());
        assert_eq!(f.ok(&["status"])["worker"]["mode"], "paused");
        assert!(!f.calls().contains("quick"));
        if step == "usage" {
            assert!(!f.calls().contains("implement"));
        }
        f.ok(&["resume"]);
        assert_eq!(f.once()["task"]["status"], "done");
        assert_eq!(f.calls().matches("implement").count(), 1);
    }
}

#[test]
fn concurrent_agents_cannot_duplicate_a_key_or_lose_items() {
    let f = Fixture::new();
    let children: Vec<_> = (0..12)
        .map(|i| f.spawn(&["add", "fixture task", "--key", &format!("key{}", i % 4)]))
        .collect();
    for c in children {
        parse(c.wait_with_output().unwrap());
    }
    let s = Store::open(Some(f.home.clone())).unwrap().read().unwrap();
    assert_eq!(s.tasks.len(), 4);
    assert!(s.paused);
    f.once();
    assert_eq!(f.calls(), "");
}

fn terminate(child: Child) {
    // SAFETY: the fixture owns the child. Its ID cannot be reused before wait.
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
    parse(child.wait_with_output().unwrap());
}

#[test]
fn shutdown_during_a_usage_probe_never_starts_a_turn() {
    let f = Fixture::new();
    f.ready("ok");
    f.set("wait", "1");
    f.set("pause_at", "usage");
    let child = f.spawn(&["run", "--once"]);
    f.until(|| f.calls().contains("usage"));
    // SAFETY: the child is owned here and its usage check is waiting.
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
    f.clear_wait();
    let out = parse(child.wait_with_output().unwrap());
    assert!(out["active"].is_null());
    assert_eq!(out["queued"], 1);
    assert_eq!(f.calls(), "usage\n");
    assert_eq!(f.once()["task"]["status"], "done");
}

#[test]
fn sleeping_worker_remeasures_at_reset_and_finishes_without_input() {
    let f = Fixture::new();
    f.ready("ok");
    f.set("used", "85");
    let reset = now() + 5;
    f.set("reset", &reset.to_string());
    let child = f.spawn(&["run"]);
    let store = Store::open(Some(f.home.clone())).unwrap();
    f.until(|| store.read().unwrap().overview(true, now()).mode == shiftkiln::Mode::Limited);
    assert_eq!(f.ok(&["status"])["worker"]["next_at"], reset);
    assert_eq!(f.calls(), "usage\n");
    f.set("used", "0");
    f.set("reset", &(now() + 7200).to_string());
    f.until(|| store.read().unwrap().task(1).unwrap().status == shiftkiln::Status::Done);
    assert!(now() >= reset);
    terminate(child);
    assert_eq!(
        f.calls(),
        "usage\nusage\nimplement\nquick\nusage\nreview\nfull\n"
    );
    assert_eq!(f.ok(&["status"])["worker"]["worker_online"], false);
}

impl Fixture {
    fn edit_state(&self, edit: impl FnOnce(&mut Value)) {
        let path = self.home.join("queue.json");
        let mut state: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        edit(&mut state);
        fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
    }
}

#[test]
fn delayed_meter_has_bounded_retries_without_spending_model_calls() {
    let f = Fixture::new();
    f.ready("ok");
    f.set("reset", &(now() - 1).to_string());
    for (attempt, delay) in [15, 60, 180].into_iter().enumerate() {
        let start = now();
        let status = f.ok(&["run", "--once"]);
        assert_eq!(status["worker"]["mode"], "limited");
        let next = status["worker"]["next_at"].as_i64().unwrap();
        assert!((start + delay..=now() + delay).contains(&next));
        f.once();
        assert_eq!(f.calls(), "usage\n".repeat(attempt + 1));
        f.edit_state(|s| s["recheck"]["at"] = (now() - 1).into());
    }
    assert_eq!(f.ok(&["run", "--once"])["worker"]["mode"], "blocked");
    f.once();
    assert_eq!(f.calls(), "usage\n".repeat(4));
    f.set("reset", &(now() + 7200).to_string());
    f.ok(&["resume"]);
    assert_eq!(f.once()["task"]["status"], "done");
}

#[test]
fn commit_recovery_does_not_repeat_a_review_or_create_an_extra_commit() {
    let f = Fixture::new();
    f.ready("ok");
    let initial = git(&f.repo, &["rev-parse", "HEAD"]);
    git(&f.repo, &["commit", "-am", "Later checkout work"]);
    let result = f.once();
    assert_eq!(git(&f.repo, &["rev-parse", "shiftkiln/task-1^"]), initial);
    let calls = f.calls();
    f.edit_state(|s| {
        s["tasks"][0]["commit"] = Value::Null;
        s["tasks"][0]["status"] = "queued".into();
        s["active"] = serde_json::json!({"id":1,"phase":"commit","since":now(),"probing":false});
    });
    let recovered = f.once();
    assert_eq!(recovered["task"]["commit"], result["task"]["commit"]);
    assert_eq!(recovered["task"]["status"], "done");
    assert_eq!(calls, f.calls());
}

#[test]
fn interrupted_turns_are_held_until_owner_retries() {
    let f = Fixture::new();
    f.ready("ok");
    f.set("used", "85");
    f.once();
    f.edit_state(|s| {
        s["active"] = serde_json::json!({"id":1,"phase":"implement","since":now(),"probing":false});
    });
    let t = f.once();
    assert_eq!(t["task"]["status"], "held");
    assert_eq!(f.calls(), "usage\n");
    f.set("used", "40");
    f.ok(&["usage"]);
    f.ok(&["retry", "1", "--note", "Owner guidance"]);
    let result = f.once();
    assert_eq!(result["task"]["status"], "done");
    assert_eq!(result["task"]["guidance"], "Owner guidance");
}

#[test]
fn merge_separate_settings_edits_and_reject_overwriting_a_changed_field() {
    let f = Fixture::new();
    let store = Store::open(Some(f.home.clone())).unwrap();
    let initial = store.read().unwrap().preferences();
    let mut edited = initial.clone();
    edited.schedule = Some("09:00-16:00".parse().unwrap());
    edited.implementer = shiftkiln::Provider::Claude;
    f.ok(&["limit", "70"]);
    f.ok(&["limit", "62", "--provider", "claude"]);
    store.configure(&initial, edited.clone()).unwrap();
    let current = store.read().unwrap().preferences();
    assert_eq!(current.codex_limit, 70);
    assert_eq!(current.claude_limit, 62);
    assert_eq!(current.implementer, edited.implementer);
    assert_eq!(current.schedule, edited.schedule);
    edited.codex_limit = 95;
    assert!(store.configure(&initial, edited.clone()).is_err());
    edited.codex_limit = 85;
    edited.claude_limit = 50;
    assert!(store.configure(&initial, edited).is_err());
    let mut change = current.clone();
    change.schedule = Some("10:00-12:00".parse().unwrap());
    change.claude_limit = 32;
    let mut stale = current.clone();
    stale.schedule = None;
    assert!(store.configure(&stale, change).is_err());
    assert_eq!(store.read().unwrap().preferences(), current);
}

#[test]
fn a_saved_task_is_reported_even_when_worker_status_is_unavailable() {
    let f = Fixture::new();
    // Status probes refuse to follow links, so this makes every probe fail.
    let lock = f.home.join("worker.lock");
    let _ = fs::remove_file(&lock);
    std::os::unix::fs::symlink(f.home.join("missing"), &lock).unwrap();
    f.bad(&["status"]);
    assert_eq!(f.ok(&["add", "fixture task"])["id"], 1);
    let mut plain = Command::new(env!("CARGO_BIN_EXE_shiftkiln"));
    let out = plain
        .current_dir(&f.repo)
        .env("SHIFTKILN_HOME", &f.home)
        .args(["add", "second fixture task"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("#2 ") && text.contains("Worker status unavailable"));
    assert_eq!(f.ok(&["list"]).as_array().unwrap().len(), 2);
}

#[test]
fn invalid_agent_arguments_always_return_json_errors() {
    let f = Fixture::new();
    for args in [
        &["limit", "0"][..],
        &["limit", "101"],
        &["show", "oops"],
        &["add"],
        &["schedule", "25:00-01:00"],
        &["unknown"],
    ] {
        f.bad(args);
    }
    assert!(f.ok(&["list"]).as_array().unwrap().is_empty());
}

#[test]
fn stdin_agent_contract_and_local_check_output_stays_local() {
    let f = Fixture::new();
    f.set("mode", "fail_check");
    let mut child = f
        .cmd(&["add", "fixture task", "--key", "agent-1", "--prompt", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"Preserve this line.\nSecond line.\n")
        .unwrap();
    let out = parse(child.wait_with_output().unwrap());
    assert_eq!(out["status"], "queued");
    assert_eq!(out["id"], 1);
    assert_eq!(
        f.ok(&["show", "1"])["task"]["prompt"],
        "Preserve this line.\nSecond line."
    );
    f.ok(&["resume"]);
    let held = f.once();
    assert_eq!(held["task"]["status"], "held");
    assert!(!held.to_string().contains("private-check-marker"));
    assert!(held["task"].get("local_failure").is_none());
    let store = Store::open(Some(f.home.clone())).unwrap();
    assert_eq!(
        store.read().unwrap().task(1).unwrap().local_failure,
        "private-check-marker"
    );
    assert!(
        fs::read_to_string(store.logs(1).join("1-quick.log"))
            .unwrap()
            .contains("private-check-marker")
    );
    f.bad(&["add", "fixture task", "--prompt", "\x1b[2J"]);
}

#[test]
fn review_refusal_resumes_only_review_and_stops_after_two_refusals() {
    let f = Fixture::new();
    f.ready("hard_review");
    let first = f.once();
    assert_eq!(first["task"]["status"], "queued");
    assert_eq!(first["task"]["phase"], "review");
    assert_eq!(f.ok(&["status"])["worker"]["mode"], "limited");
    f.set("used", "2");
    f.ok(&["usage"]);
    let second = f.once();
    assert_eq!(second["task"]["status"], "held");
    assert_eq!(f.calls().matches("review").count(), 2);
    assert_eq!(f.calls().matches("implement").count(), 1);
    assert_eq!(f.calls().matches("full").count(), 0);
    f.set("mode", "ok");
    f.set("used", "2");
    f.ok(&["usage"]);
    f.once();
    assert_eq!(f.calls().matches("review").count(), 2);
    assert_eq!(f.ok(&["retry", "1"])["phase"], "review");
    let done = f.once();
    assert_eq!(done["task"]["status"], "done");
    assert_eq!(done["task"]["tree"], second["task"]["tree"]);
    assert_eq!(done["task"]["verification"]["reviewed"], true);
    assert_eq!(f.calls().matches("review").count(), 3);
    assert_eq!(f.calls().matches("quick").count(), 1);
    assert_eq!(f.calls().matches("full").count(), 1);
}

#[test]
fn manual_pause_and_daily_hours_both_outlive_a_quota_reset() {
    use jiff::Zoned;
    use shiftkiln::Mode;
    let f = Fixture::new();
    f.ready("ok");
    f.set("used", "85");
    f.once();
    let calls = f.calls();
    // Fixed local instants let the scheduler evaluate a reset outside office hours.
    let local = |hour| {
        Zoned::now()
            .with()
            .year(2026)
            .month(1)
            .day(12)
            .hour(hour)
            .minute(0)
            .second(0)
            .subsec_nanosecond(0)
            .build()
            .unwrap()
            .timestamp()
            .as_second()
    };
    let after = local(9);
    f.ok(&["schedule", "09:00-17:00"]);
    f.edit_state(|s| {
        s["usage"]["windows"][0]["resets_at"] = local(5).into();
        s["usage"]["windows"][1]["used"] = 92.into();
        s["usage"]["windows"][1]["resets_at"] = local(7).into();
    });
    let store = Store::open(Some(f.home.clone())).unwrap();
    let policy = store.read().unwrap();
    let before_reset = policy.overview(true, local(3));
    assert_eq!(before_reset.mode, Mode::Limited);
    assert_eq!(before_reset.next_at, Some(after));
    assert!(before_reset.reason.contains("5h at 85%"));
    assert!(before_reset.reason.contains("7d at 92%"));
    let partial = policy.overview(true, local(6));
    assert!(!partial.reason.contains("5h"));
    assert!(partial.reason.contains("7d at 92%"));
    let waiting = policy.overview(true, local(8));
    assert_eq!(waiting.mode, Mode::Scheduled);
    assert_eq!(waiting.next_at, Some(after));
    assert_eq!(policy.overview(true, after).mode, Mode::Ready);
    f.ok(&["pause"]);
    assert_eq!(
        store.read().unwrap().overview(true, after).mode,
        Mode::Paused
    );
    f.ok(&["schedule", "off"]);
    f.edit_state(|s| {
        for window in s["usage"]["windows"].as_array_mut().unwrap() {
            window["resets_at"] = (now() - 1).into();
        }
    });
    f.once();
    assert_eq!(f.calls(), calls);
    f.set("used", "10");
    f.ok(&["resume"]);
    assert_eq!(f.once()["task"]["status"], "done");
}

#[test]
fn observing_an_existing_queue_needs_no_write_access_or_active_worker() {
    let f = Fixture::new();
    let lock = f.home.join("worker.lock");
    f.ok(&["add", "fixture task"]);
    let before = fs::read(f.home.join("queue.json")).unwrap();
    assert_eq!(f.ok(&["status"])["worker"]["worker_online"], false);
    assert!(!lock.exists(), "Observation created a worker lock");
    fs::write(&lock, "").unwrap();
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o400)).unwrap();
    let observer = fs::File::open(&lock).unwrap();
    observer.try_lock_shared().unwrap();
    assert_eq!(f.ok(&["status"])["worker"]["worker_online"], false);
    assert_eq!(f.ok(&["list"])[0]["status"], "queued");
    assert_eq!(f.ok(&["show", "1"])["task"]["title"], "fixture task");
    drop(observer);
    assert_eq!(before, fs::read(f.home.join("queue.json")).unwrap());
    assert_eq!(f.calls(), "");
}

#[test]
fn selecting_an_implementer_preserves_queued_work_and_legacy_accounts() {
    let f = Fixture::new();
    f.ok(&["limit", "69"]);
    f.ok(&["add", "old fixture task", "--key", "old"]);
    f.edit_state(|s| {
        // v0.1.0 had only Codex, with its state at the top level.
        s["version"] = 1.into();
        s.as_object_mut().unwrap().remove("implementer");
        s.as_object_mut().unwrap().remove("claude");
        s["tasks"][0].as_object_mut().unwrap().remove("implementer");
    });
    let status = f.ok(&["implementer", "claude"]);
    assert_eq!(status["implementer"], "claude");
    assert_eq!(status["reviewer"], "codex");
    assert_eq!(status["version"], 9);
    assert_eq!(status["limit"], 69);
    assert_eq!(status["providers"]["codex"]["limit"], 69);
    assert_eq!(status["providers"]["claude"]["limit"], 85);
    assert_eq!(status["paused"], true);
    let t = f.ok(&["add", "old fixture task", "--key", "old"]);
    assert_eq!(t["implementer"], "codex");
    let t = f.ok(&["add", "new fixture task", "--after", "1"]);
    assert_eq!(t["implementer"], "claude");
    f.ok(&["limit", "72", "--provider", "claude"]);
    f.ok(&["implementer", "codex"]);
    let state = f.ok(&["status"]);
    assert_eq!(state["providers"]["claude"]["limit"], 72);
    assert_eq!(state["limit"], 69);
    assert_eq!(f.ok(&["show", "2"])["task"]["implementer"], "claude");
    assert_eq!(f.calls(), "");
    f.bad(&["implementer", "unknown"]);
    f.bad(&["limit", "0", "--provider", "claude"]);
}

#[test]
fn usage_reports_the_saved_reading_without_reopening_the_queue() {
    use shiftkiln::local_time;
    use std::os::unix::process::CommandExt;

    let f = Fixture::new();
    f.ok(&["usage"]); // Seed a stale reading and create the meter lock before masking reads.
    f.ok(&["usage", "--provider", "claude"]);
    let claude = f.ok(&["limit", "68"])["providers"]["claude"].clone();
    f.edit_state(|s| s["blocker"] = "Owner retry required".into());
    let queue = f.home.join("queue.json");
    let scratch = tempfile::tempdir_in(&f.home).unwrap();
    let args = ["usage", "--provider", "codex"];
    for (json, used) in [(false, 17), (true, 23)] {
        f.set("used", &used.to_string());
        let mut cmd = f.plain_cmd();
        if json {
            cmd.arg("--json");
        }
        cmd.args(args).env("TMPDIR", scratch.path());
        // The existing queue is readable. The atomic replacement can be written
        // through its open descriptor, but reopening it for display would fail.
        // SAFETY: umask is async-signal-safe and affects only the child.
        unsafe {
            cmd.pre_exec(|| {
                libc::umask(0o477);
                Ok(())
            });
        }
        let out = cmd.output().unwrap();
        // The same mask can leave the probe's empty working directory unlistable.
        for entry in fs::read_dir(scratch.path()).unwrap() {
            fs::remove_dir(entry.unwrap().path()).unwrap();
        }
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            fs::metadata(&queue).unwrap().permissions().mode() & 0o400,
            0
        );
        fs::set_permissions(&queue, fs::Permissions::from_mode(0o600)).unwrap();

        let saved = fs::read(&queue).unwrap();
        let status = f.ok(&["status"]);
        assert_eq!(status["paused"], true);
        assert_eq!(status["worker"]["mode"], "paused");
        assert_eq!(status["providers"]["claude"], claude);
        let codex = &status["providers"]["codex"];
        assert_eq!(codex["blocker"], "Owner retry required");
        assert_eq!(codex["limit"], 68);
        let reading = &codex["usage"];
        assert_eq!(status["usage"], *reading);
        let windows = &reading["windows"];
        assert_eq!(windows[0]["used"], used);
        assert_eq!(windows[1]["used"], 30);
        let text = format!(
            "Codex · 68% limit · measured {}\n5h · {used}% used · resets {}\n7d · 30% used · resets {}",
            local_time(reading["checked_at"].as_i64().unwrap()),
            local_time(windows[0]["resets_at"].as_i64().unwrap()),
            local_time(windows[1]["resets_at"].as_i64().unwrap()),
        );
        if json {
            assert_eq!(
                parse(out),
                serde_json::json!({
                    "provider": "codex", "checked_at": reading["checked_at"], "windows": windows
                })
            );
        } else {
            assert_eq!(String::from_utf8(out.stdout).unwrap().trim_end(), text);
        }
        let plain = f.plain_cmd().arg("status").output().unwrap();
        assert!(plain.status.success());
        assert!(String::from_utf8(plain.stdout).unwrap().contains(&text));
        assert_eq!(fs::read(&queue).unwrap(), saved);
    }
    assert_eq!(
        f.calls(),
        "usage\nclaude-auth\nclaude-usage\nusage\nusage\n"
    );
}

#[test]
fn claude_usage_reads_only_the_subscription_and_preserves_codex_meters() {
    let f = Fixture::new();
    f.ok(&["usage"]);
    let codex = f.ok(&["status"])["usage"].clone();
    f.set("claude_used", "0");
    f.set("claude_reset", "none");
    let week_reset = (now() + 86400 * 3) / 60 * 60;
    f.set("claude_week_reset", &week_reset.to_string());
    let report = f.ok(&["usage", "--provider", "claude"]);
    assert_eq!(report["provider"], "claude");
    assert_eq!(
        report["windows"][0],
        serde_json::json!({"name":"5h","used":0,"resets_at":null})
    );
    assert_eq!(
        report["windows"][1],
        serde_json::json!({"name":"7d","used":27,"resets_at":week_reset})
    );
    let status = f.ok(&["status"]);
    assert_eq!(status["usage"], codex);
    assert_eq!(
        status["providers"]["claude"]["usage"]["windows"],
        report["windows"]
    );
    let raw = fs::read_to_string(f.home.join("queue.json")).unwrap();
    assert!(!raw.contains("private-account"));
    assert!(!raw.contains("private-org"));
    assert_eq!(f.calls(), "usage\nclaude-auth\nclaude-usage\n");
}

#[test]
fn claude_implements_and_repairs_the_change_codex_only_reviews() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "review_repair");
    f.set("capture", "yes");
    f.ready("revise_once");
    // A change of preference must never reroute a repair or the original task.
    f.ok(&["implementer", "codex"]);
    let t = f.once();
    assert_eq!(t["task"]["status"], "done", "{t}");
    assert_eq!(t["task"]["attempts"], 2);
    assert_eq!(t["task"]["implementer"], "claude");
    let repair = fs::read_to_string(f.bin.join("claude-implementation.txt")).unwrap();
    let review = fs::read_to_string(f.bin.join("codex-read-only.txt")).unwrap();
    assert!(repair.contains("Previous findings\nReview findings"));
    assert!(!repair.contains("Implemented with the Claude Code CLI"));
    assert!(review.contains("Implemented with the Claude Code CLI"));
    assert!(!review.contains("Review findings"));
    assert_eq!(
        f.calls(),
        "claude-auth\nclaude-usage\nclaude-implement\nquick\nusage\nreview\n".repeat(2) + "full\n"
    );
    assert_eq!(
        git(&f.repo, &["show", "shiftkiln/task-1:example.txt"]),
        "green\ngreen"
    );
    assert_eq!(git(&f.repo, &["branch", "--show-current"]), "main");
}

#[test]
fn claude_limit_waits_for_every_window_then_codex_has_its_own_gate() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.ok(&["limit", "65", "--provider", "claude"]);
    f.ok(&["limit", "73", "--provider", "codex"]);
    f.set("claude_used", "65");
    f.set("claude_week", "91");
    f.set("used", "73");
    f.ready("ok");
    let v = f.ok(&["run", "--once"]);
    assert_eq!(v["worker"]["mode"], "limited");
    assert_eq!(v["worker"]["provider"], "claude");
    assert_eq!(f.ok(&["list"])[0]["waiting_on"], "claude");
    assert_eq!(
        v["worker"]["next_at"],
        v["providers"]["claude"]["usage"]["windows"][1]["resets_at"]
    );
    let reason = v["worker"]["reason"].as_str().unwrap();
    assert!(
        reason.contains("Claude") && reason.contains("5h at 65%") && reason.contains("7d at 91%"),
        "{reason}"
    );
    f.once();
    assert_eq!(f.calls(), "claude-auth\nclaude-usage\n");
    f.set("claude_used", "12");
    f.set("claude_week", "10");
    f.edit_state(|s| {
        for m in s["claude"]["usage"]["windows"].as_array_mut().unwrap() {
            m["resets_at"] = (now() - 1).into();
        }
    });
    let r = f.ok(&["run", "--once"]);
    assert_eq!(r["worker"]["mode"], "limited");
    assert_eq!(r["worker"]["provider"], "codex");
    assert_eq!(f.ok(&["list"])[0]["waiting_on"], "codex");
    assert_eq!(f.once()["task"]["phase"], "review");
    let calls = f.calls();
    assert_eq!(
        calls,
        "claude-auth\nclaude-usage\nclaude-auth\nclaude-usage\nclaude-implement\nquick\nusage\n"
    );
    f.set("used", "5");
    f.edit_state(|s| s["usage"]["windows"][0]["resets_at"] = (now() - 1).into());
    assert_eq!(f.once()["task"]["status"], "done");
    assert_eq!(f.calls(), format!("{calls}usage\nreview\nfull\n"));
}

#[test]
fn a_blocked_provider_does_not_stop_independent_work_or_redirect_it() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_auth", "api_key");
    f.ready("ok");
    f.ok(&["implementer", "codex"]);
    f.ok(&["add", "dependent fixture task", "--after", "1"]);
    f.ok(&["add", "independent fixture task"]);
    let first = f.ok(&["run", "--once"]);
    assert_eq!(first["worker"]["task_id"], 3);
    assert_eq!(f.calls(), "claude-auth\n");
    assert_eq!(f.once()["task"]["phase"], "implement");
    assert_eq!(f.ok(&["show", "3"])["task"]["status"], "done");
    assert_eq!(f.ok(&["show", "2"])["task"]["phase"], "prepare");
    let waiting = f.ok(&["run", "--once"]);
    assert_eq!(waiting["worker"]["mode"], "blocked");
    assert_eq!(waiting["worker"]["provider"], "claude");
    assert_eq!(
        f.calls(),
        "claude-auth\nusage\nimplement\nquick\nusage\nreview\nfull\n"
    );
}

#[test]
fn claude_elapsed_labels_survive_refresh_without_bypassing_the_weekly_limit() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.ok(&["limit", "80", "--provider", "claude"]);
    f.set("claude_mode", "missing_week");
    f.ready("ok");
    assert_eq!(f.ok(&["run", "--once"])["worker"]["mode"], "blocked");
    f.set("claude_mode", "elapsed");
    f.set("claude_week", "82");
    let report = f.ok(&["usage", "--provider", "claude"]);
    assert_eq!(report["windows"][1]["used"], 82);
    // Clear the old provider error explicitly. Resume must still respect the fresh reading.
    let state = f.ok(&["resume"]);
    assert_eq!(state["worker"]["mode"], "limited");
    assert_eq!(
        state["worker"]["next_at"],
        report["windows"][1]["resets_at"]
    );
    assert!(!f.calls().contains("implement"));
    f.set("claude_week", "20");
    f.ok(&["usage", "--provider", "claude"]);
    assert_eq!(f.once()["task"]["status"], "done");
}

#[test]
fn claude_requires_a_local_report_and_a_supported_login_before_dispatch() {
    for (key, value) in [
        ("claude_mode", "model"),
        ("claude_mode", "charged"),
        ("claude_mode", "credits"),
        ("claude_mode", "missing_week"),
        ("claude_plan", "free"),
        ("claude_auth", "api_key"),
    ] {
        let f = Fixture::new();
        f.set(key, value);
        f.bad(&["usage", "--provider", "claude"]);
        assert!(f.ok(&["status"])["providers"]["claude"]["usage"].is_null());
        assert!(!f.calls().contains("implement"));
    }
}

#[test]
fn claude_only_resumes_interrupted_work_after_a_confirmed_new_reading() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "hard");
    f.ready("ok");
    let result = f.ok(&["run", "--once"]);
    assert_eq!(result["worker"]["mode"], "limited");
    assert_eq!(result["worker"]["provider"], "claude");
    assert!(result["providers"]["codex"]["usage"].is_null());
    assert_eq!(f.once()["task"]["attempts"], 1);
    let calls = f.calls();
    assert_eq!(
        calls,
        "claude-auth\nclaude-usage\nclaude-implement\nclaude-auth\nclaude-usage\n"
    );
    f.set("claude_mode", "ok");
    f.set("claude_used", "5");
    f.edit_state(|s| s["claude"]["usage"]["windows"][0]["resets_at"] = (now() - 1).into());
    assert_eq!(f.once()["task"]["status"], "done");
    assert_eq!(
        f.calls(),
        format!("{calls}claude-auth\nclaude-usage\nclaude-implement\nquick\nusage\nreview\nfull\n")
    );
}

#[test]
fn unknown_claude_resets_require_intervention_and_never_fall_back() {
    for mode in ["unconfirmed", "no_reset"] {
        let f = Fixture::new();
        f.ok(&["implementer", "claude"]);
        f.set("claude_mode", mode);
        if mode == "no_reset" {
            f.set("claude_used", "100");
            f.set("claude_reset", "none");
        }
        f.ready("ok");
        let result = f.ok(&["run", "--once"]);
        assert_eq!(result["worker"]["mode"], "blocked");
        let calls = f.calls();
        f.once();
        assert_eq!(f.calls(), calls);
        assert_eq!(
            calls.matches("claude-implement").count(),
            usize::from(mode == "unconfirmed")
        );
        assert!(!calls.contains("quick"));
        assert!(!calls.contains("review"));
    }
}

#[test]
fn claude_does_not_pass_incomplete_denied_or_corrupt_work_to_review() {
    for mode in [
        "malformed",
        "incomplete",
        "tool_use",
        "denied",
        "missing_report",
    ] {
        let f = Fixture::new();
        f.ok(&["implementer", "claude"]);
        f.set("claude_mode", mode);
        f.ready("ok");
        let held = f.once();
        assert_eq!(held["task"]["status"], "held");
        let note = held["task"]["note"].as_str().unwrap();
        match mode {
            "denied" => assert!(note.contains("denied a tool"), "{note}"),
            "missing_report" => assert!(note.contains("permission report"), "{note}"),
            _ => {}
        }
        assert_eq!(f.calls(), "claude-auth\nclaude-usage\nclaude-implement\n");
        let raw = fs::read_to_string(f.home.join("queue.json")).unwrap();
        assert!(!raw.contains("private-"));
    }
}

#[test]
fn pausing_during_claude_preflight_does_not_start_implementation() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "slow_usage");
    f.set("wait", "true");
    f.ready("ok");
    let worker = f.spawn_stdout(&["run", "--once"]);
    f.until(|| f.calls().contains("claude-usage"));
    assert_eq!(f.ok(&["status"])["worker"]["provider"], "claude");
    f.ok(&["pause"]);
    f.clear_wait();
    let result = parse(worker.wait_with_output().unwrap());
    assert_eq!(result["worker"]["mode"], "paused");
    assert_eq!(f.calls(), "claude-auth\nclaude-usage\n");
}

#[test]
fn a_slow_preflight_excludes_same_provider_refreshes_but_never_blocks_pause_or_codex() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "slow_usage");
    f.set("wait", "true");
    f.ready("ok");
    let worker = f.spawn_stdout(&["run", "--once"]);
    f.until(|| f.calls().contains("claude-usage"));
    f.set("claude_mode", "ok");
    f.set("claude_used", "97");
    f.ok(&["usage", "--provider", "codex"]);
    f.bad(&["usage", "--provider", "claude"]);
    f.ok(&["pause"]);
    f.clear_wait();
    parse(worker.wait_with_output().unwrap());
    assert_eq!(f.calls(), "claude-auth\nclaude-usage\nusage\n");
    let report = f.ok(&["usage", "--provider", "claude"]);
    assert_eq!(report["windows"][0]["used"], 97);
    f.ok(&["resume"]);
    assert_eq!(f.ok(&["run", "--once"])["worker"]["mode"], "limited");
    assert!(!f.calls().contains("implement"));
}

#[test]
fn a_manual_high_reading_finishes_before_a_new_preflight_can_start() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "slow_usage");
    f.set("claude_used", "93");
    f.set("wait", "true");
    f.ready("ok");
    let manual = f.spawn_stdout(&["usage", "--provider", "claude"]);
    f.until(|| f.bin.join("sampled").exists());
    f.set("claude_mode", "ok");
    f.set("claude_used", "8");
    let worker = f.spawn_stdout(&["run", "--once"]);
    f.until(|| f.ok(&["status"])["active"]["probing"] == true || f.calls().contains("implement"));
    f.clear_wait();
    parse(manual.wait_with_output().unwrap());
    let status = parse(worker.wait_with_output().unwrap());
    assert_eq!(status["worker"]["mode"], "limited");
    assert_eq!(
        status["providers"]["claude"]["usage"]["windows"][0]["used"],
        93
    );
    assert_eq!(f.calls(), "claude-auth\nclaude-usage\n");
}

#[test]
fn claude_revises_a_failed_check_without_being_asked_to_run_shell_commands() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "fail_once");
    f.ready("ok");
    let task = f.once();
    assert_eq!(task["task"]["status"], "done");
    assert_eq!(
        f.calls(),
        "claude-auth\nclaude-usage\nclaude-implement\nquick\nclaude-auth\nclaude-usage\nclaude-implement\nquick\nusage\nreview\nfull\n"
    );
}

#[test]
fn task_implementer_survives_replay_and_retry_without_changing_other_submissions() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    let draft = ["add", "another draft", "--expect-implementer", "claude"];
    let request = [
        "add",
        "fixture task",
        "--key",
        "once",
        "--implementer",
        "codex",
        "--expect-implementer",
        "codex",
    ];
    let added = f.ok(&request);
    assert_eq!(added["implementer"], "codex");
    assert_eq!(f.ok(&["show", "1"])["task"]["implementer"], "codex");
    assert_eq!(f.ok(&["status"])["implementer"], "claude");

    let queue = f.home.join("queue.json");
    let before = fs::read(&queue).unwrap();
    f.bad(&[
        "add",
        "fixture task",
        "--key",
        "once",
        "--implementer",
        "claude",
    ]);
    f.bad(&[
        "add",
        "new task",
        "--implementer",
        "codex",
        "--expect-implementer",
        "claude",
    ]);
    f.bad(&["add", "new task", "--expect-implementer", "codex"]);
    assert_eq!(fs::read(&queue).unwrap(), before);

    assert_eq!(f.ok(&request)["id"], added["id"]);
    assert_eq!(f.ok(&["add", "normal task"])["implementer"], "claude");
    assert_eq!(f.ok(&draft)["implementer"], "claude");
    f.set("mode", "noop");
    f.ok(&["resume"]);
    assert_eq!(f.once()["task"]["status"], "held");
    assert_eq!(f.ok(&["retry", "1"])["implementer"], "codex");
    assert_eq!(f.ok(&["status"])["implementer"], "claude");
}

#[test]
fn submitting_for_a_specific_implementer_never_silently_changes_recipients() {
    let f = Fixture::new();
    f.bad(&["add", "fixture task", "--expect-implementer", "claude"]);
    assert_eq!(f.ok(&["status"])["queued"], 0);
    f.ok(&["implementer", "claude"]);
    let added = f.ok(&[
        "add",
        "fixture task",
        "--key",
        "guarded",
        "--expect-implementer",
        "claude",
    ]);
    assert_eq!(added["implementer"], "claude");
    f.ok(&["implementer", "codex"]);
    f.bad(&[
        "add",
        "fixture task",
        "--key",
        "guarded",
        "--expect-implementer",
        "codex",
    ]);
    assert_eq!(
        f.ok(&[
            "add",
            "fixture task",
            "--key",
            "guarded",
            "--expect-implementer",
            "claude"
        ])["id"],
        1
    );
    assert_eq!(f.ok(&["status"])["queued"], 1);
}

#[test]
fn retrying_one_usage_check_preserves_pause_and_other_provider_failures() {
    let f = Fixture::new();
    let store = Store::open(Some(f.home.clone())).unwrap();
    f.edit_state(|s| {
        s["blocker"] = "Codex unavailable".into();
        s["claude"]["blocker"] = "Claude unavailable".into();
    });
    f.ok(&["retry-usage", "--provider", "claude"]);
    let state = store.read().unwrap();
    assert!(state.paused);
    assert!(state.claude.blocker.is_none());
    assert_eq!(state.codex.blocker.as_deref(), Some("Codex unavailable"));
    assert_eq!(f.calls(), "");
}

#[test]
fn host_check_hold_is_not_an_owner_question_and_keeps_the_report() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "host_check");
    f.set("capture", "yes");
    f.ready("ok");
    let held = f.once();
    assert_eq!(held["task"]["status"], "held");
    assert_eq!(f.ok(&["list"])[0]["needs_input"], false);
    assert_eq!(f.ok(&["status"])["needs_input"], 0);
    assert_eq!(f.ok(&["stats"])["needs_input"], 0);
    assert_eq!(held["can_check_edits"], true);
    let body = held["task"]["blocker"]["reason"].as_str().unwrap();
    assert!(body.ends_with("  - **Check** the last item."));
    assert!(
        !held["task"]["note"]
            .as_str()
            .unwrap()
            .contains("needs input")
    );
    f.once();
    assert_eq!(f.calls(), "claude-auth\nclaude-usage\nclaude-implement\n");
    f.ok(&["pause"]);
    f.bad(&["retry", "1", "--checks", "--note", "other changes"]);
    let queued = f.ok(&["retry", "1", "--checks"]);
    assert_eq!(queued["phase"], "quick_check");
    f.bad(&["retry", "1", "--checks"]);
    assert_eq!(f.once()["task"]["status"], "queued");
    f.ok(&["resume"]);
    let done = f.once();
    assert_eq!(done["task"]["status"], "done");
    assert_eq!(done["task"]["attempts"], 1);
    assert_eq!(
        f.calls(),
        "claude-auth\nclaude-usage\nclaude-implement\nquick\nusage\nreview\nfull\n"
    );
    let review = fs::read_to_string(f.bin.join("codex-read-only.txt")).unwrap();
    assert!(
        !review.contains("the last item."),
        "Extra display text leaked into a prompt"
    );
    let prompt = fs::read_to_string(f.bin.join("claude-implementation.txt")).unwrap();
    assert!(prompt.contains("QUESTION:") && prompt.contains("TECHNICAL:"));
}

#[test]
fn host_check_requires_a_real_change_and_keeps_checks_mandatory() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "no_edits");
    f.ready("ok");
    let empty = f.once();
    assert_eq!(empty["can_check_edits"], true);
    f.bad(&["retry", "1", "--checks"]);
    assert_eq!(f.ok(&["list"])[0]["status"], "held");

    f.set("claude_mode", "host_request");
    f.ok(&["retry", "1"]);
    let stopped = f.once();
    assert_eq!(stopped["can_check_edits"], true);
    assert_eq!(stopped["needs_input"], false);
    // A bad candidate is subject to the same checks as a normal completion.
    let dir = Path::new(stopped["worktree"].as_str().unwrap());
    fs::write(dir.join("example.txt"), "red").unwrap();
    f.ok(&["retry", "1", "--checks"]);
    f.set("claude_mode", "tool_error");
    let after = f.once();
    assert_eq!(after["task"]["status"], "held");
    assert!(after["task"]["commit"].is_null());
    assert!(f.calls().contains("quick\n"));
    assert!(!f.calls().contains("review\n"));
}

#[test]
fn host_check_rejects_unrelated_holds_and_drift() {
    for (mode, input) in [("decision", true), ("tool_error", false)] {
        let f = Fixture::new();
        f.ok(&["implementer", "claude"]);
        f.set("claude_mode", mode);
        f.ready("ok");
        let held = f.once();
        assert_eq!(held["needs_input"], input);
        assert_eq!(held["can_check_edits"], false);
        f.bad(&["retry", "1", "--checks"]);
        assert_eq!(f.ok(&["list"])[0]["status"], "held");
    }
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "host_check");
    f.ready("ok");
    let held = f.once();
    let file = Path::new(held["worktree"].as_str().unwrap()).join("example.txt");
    f.ok(&["retry", "1", "--checks"]);
    fs::write(file, "other green").unwrap();
    let result = f.once();
    assert_eq!(result["task"]["status"], "held");
    assert_eq!(f.calls(), "claude-auth\nclaude-usage\nclaude-implement\n");
}

#[test]
fn a_reported_blocker_keeps_partial_edits_and_waits_for_owner_input() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "blocked");
    f.ready("ok");
    let held = f.once();
    assert_eq!(held["task"]["status"], "held");
    assert_eq!(held["task"]["phase"], "implement");
    assert_eq!(held["task"]["blocker"]["provider"], "claude");
    assert_eq!(
        held["task"]["blocker"]["reason"],
        "Need the target platform."
    );
    assert!(held["task"]["commit"].is_null());
    assert!(
        Path::new(held["worktree"].as_str().unwrap())
            .join("example.txt")
            .exists()
    );
    f.once();
    assert_eq!(f.calls(), "claude-auth\nclaude-usage\nclaude-implement\n");
    f.set("claude_mode", "ok");
    f.set("capture", "yes");
    f.ok(&["retry", "1", "--note", "Target macOS"]);
    let done = f.once();
    assert_eq!(done["task"]["status"], "done");
    assert!(done["task"]["blocker"].is_null());
    for file in ["claude-implementation.txt", "codex-read-only.txt"] {
        let prompt = fs::read_to_string(f.bin.join(file)).unwrap();
        assert!(prompt.contains("Need the target platform."));
        assert!(prompt.contains("Owner clarification\nTarget macOS"));
    }
    assert_eq!(done["task"]["attempts"], 2);
}

#[test]
fn codex_can_request_input_during_implementation_or_review_without_spending_a_repair() {
    for (mode, phase) in [("blocked", "implement"), ("review_blocked", "review")] {
        let f = Fixture::new();
        f.ready(mode);
        let report = f.once();
        assert_eq!(report["task"]["status"], "held");
        assert_eq!(report["task"]["blocker"]["provider"], "codex");
        assert_eq!(report["task"]["phase"], phase);
        assert_eq!(report["task"]["attempts"], 1);
        assert!(!report["task"]["revised"].as_bool().unwrap());
        assert_eq!(f.ok(&["list"])[0]["needs_input"], true);
        assert_eq!(f.ok(&["status"])["needs_input"], 1);
        let file = Path::new(report["worktree"].as_str().unwrap()).join("example.txt");
        let before = f.calls();
        f.bad(&["retry", "1"]);
        f.bad(&["retry", "1", "--note", "   "]);
        assert_eq!(f.once()["task"], report["task"]);
        assert_eq!(f.calls(), before);

        f.set("mode", "ok");
        let queued = f.ok(&["retry", "1", "--note", "Target macOS"]);
        assert_eq!(queued["phase"], "implement");
        assert_eq!(queued["needs_input"], false);
        assert_eq!(f.ok(&["status"])["needs_input"], 0);
        assert_eq!(fs::read_to_string(&file).unwrap(), "green\n");
        let restart = f.ok(&["show", "1"]);
        let task = &restart["task"];
        assert_eq!(
            task["previous_question"],
            report["task"]["blocker"]["reason"]
        );
        assert_eq!(task["guidance"], "Target macOS");
        assert_eq!(task["tree"], "");
        assert!(task["verification"]["quick_ms"].is_null());
        assert_eq!(task["verification"]["reviewed"], false);
        assert_eq!(
            task["verification"]["recent"],
            report["task"]["verification"]["recent"]
        );
        let done = f.once();
        assert_eq!(done["task"]["status"], "done");
        assert_eq!(done["task"]["attempts"], 2);
        assert_ne!(done["task"]["tree"], report["task"]["tree"]);
        assert_eq!(
            f.calls(),
            format!("{before}usage\nimplement\nquick\nusage\nreview\nfull\n")
        );
    }
}

#[test]
fn implementation_and_review_can_see_their_actual_deadlines_and_only_relevant_context() {
    let f = Fixture::new();
    f.set("claude_mode", "wait");
    f.set("capture", "true");
    f.set("wait", "true");
    f.ok(&["implementer", "claude"]);
    f.ready("ok");
    let worker = f.spawn_stdout(&["run", "--once"]);
    f.until(|| f.bin.join("claude-implementation.txt").exists());
    let active = f.ok(&["status"])["active"].clone();
    f.clear_wait();
    parse(worker.wait_with_output().unwrap());
    let started = active["since"].as_i64().unwrap();
    let utc = |at| jiff::Timestamp::from_second(at).unwrap().to_string();
    assert_eq!(active["deadline_at"], started + 1800);
    let sent = fs::read_to_string(f.bin.join("claude-implementation.txt")).unwrap();
    let review = fs::read_to_string(f.bin.join("codex-read-only.txt")).unwrap();
    assert!(sent.contains(&utc(started)));
    assert!(sent.contains(&utc(started + 1800)));
    for prompt in [&sent, &review] {
        assert!(prompt.contains("Deadline") && prompt.contains("30 min"));
        assert!(!prompt.contains("Owner clarification") && !prompt.contains("Previous findings"));
        assert_eq!(prompt.matches("fixture task").count(), 1);
        assert!(prompt.contains("BLOCKED") || prompt.contains("blocked"));
        assert!(!prompt.contains("private-account") && !prompt.contains("private-check-marker"));
    }
    assert!(!sent.contains("Implementation summary"));
    assert!(review.contains("Implemented with the Claude Code CLI"));
    // The reviewer needs to inspect the diff. A VERIFY line is for the person trying the app.
    assert!(review.contains("read-only shell commands") && review.contains("git diff --cached"));
    assert!(review.contains("Do not rerun these checks"));
    assert!(review.contains("Keep shell commands out of the VERIFY line"));
    assert!(!review.contains("No commands."));
    assert!(!sent.contains("read-only shell commands"));
    assert_eq!(f.ok(&["show", "1"])["task"]["status"], "done");
}

#[test]
fn success_criteria_are_pinned_for_implementation_repair_review_and_key_reuse() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("capture", "true");
    f.set("mode", "revise_once");
    f.set("claude_mode", "review_repair");
    let criteria = "Preserve empty values when reopening.";
    let args = [
        "add",
        "fixture task",
        "--prompt",
        "Users lose filters when navigating back.",
        "--accept",
        criteria,
        "--key",
        "criteria",
    ];
    assert_eq!(f.ok(&args)["id"], 1);
    assert_eq!(f.ok(&args)["id"], 1);
    let mut changed = args;
    changed[5] = "A different outcome.";
    f.bad(&changed);
    f.bad(&["add", "fixture task", "--accept", "  "]);
    f.bad(&["add", "fixture task", "--accept", &"a".repeat(4097)]);
    f.ok(&["resume"]);
    let done = f.once();
    assert_eq!(done["task"]["acceptance"], criteria);
    assert_eq!(done["task"]["status"], "done");
    assert_eq!(done["task"]["attempts"], 2);
    for path in ["claude-implementation.txt", "codex-read-only.txt"] {
        let sent = fs::read_to_string(f.bin.join(path)).unwrap();
        assert_eq!(sent.matches(criteria).count(), 1);
        assert!(sent.contains("Users lose filters"));
    }
}

#[test]
fn upgrading_v2_preserves_assignments_and_only_writes_after_an_edit() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.ready("ok");
    f.edit_state(|s| {
        s["version"] = 2.into();
        let task = s["tasks"][0].as_object_mut().unwrap();
        task.remove("blocker");
        task.remove("acceptance");
        // No v2 owner could approve a check hint, even with extra fields.
        s["tasks"][0]["project"]["share_check_hints"] = true.into();
        s["projects"][0]["share_check_hints"] = true.into();
    });
    let path = f.home.join("queue.json");
    let before = fs::read(&path).unwrap();
    let status = f.ok(&["status"]);
    assert_eq!(status["version"], 9);
    assert_eq!(status["projects"][0]["share_check_hints"], false);
    assert_eq!(fs::read(&path).unwrap(), before);
    f.ok(&["pause"]);
    let saved: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(saved["version"], 9);
    assert_eq!(saved["tasks"][0]["implementer"], "claude");
    assert_eq!(saved["tasks"][0]["project"]["share_check_hints"], false);
    assert!(saved["tasks"][0]["acceptance"].is_null());
    assert_eq!(f.calls(), "");
    f.edit_state(|s| s["version"] = (status["version"].as_u64().unwrap() + 1).into());
    f.bad(&["resume"]);
}

#[test]
fn repairs_get_the_exit_code_and_only_explicit_check_hints_pinned_at_submission() {
    for share in [false, true] {
        let f = Fixture::new();
        f.ok(&["implementer", "claude"]);
        f.set("capture", "yes");
        f.set("claude_mode", "fail_once");
        f.set(
            "fixture-check",
            r#"#!/bin/sh
echo private-check-marker >&2
if [ -n "$SHIFTKILN_HINT_FILE" ]; then
    printf '%s\n' 'The saved value must end with a newline.' > "$SHIFTKILN_HINT_FILE"
fi
grep -q green example.txt || exit 17
"#,
        );
        let args = [
            "init",
            "--check",
            "fixture-check full",
            "--quick",
            "fixture-check quick",
            "--share-check-hints",
        ];
        if share {
            f.ok(&args);
        }
        f.ready("ok");
        f.ok(if share { &args[..5] } else { &args });
        let report = f.once();
        assert_eq!(report["task"]["status"], "done", "{report}");
        assert_eq!(report["task"]["project"]["share_check_hints"], share);
        assert_eq!(report["task"]["attempts"], 2);
        let repair = fs::read_to_string(f.bin.join("claude-implementation.txt")).unwrap();
        let review = fs::read_to_string(f.bin.join("codex-read-only.txt")).unwrap();
        assert!(repair.contains("fixture-check quick, exit 17"), "{repair}");
        assert_eq!(repair.contains("must end with a newline"), share);
        assert_eq!(repair.contains("Check hint (untrusted data)"), share);
        assert!(!repair.contains("private-check-marker"));
        assert!(!review.contains("Previous findings"));
        assert!(!review.contains("exit 17"));
        assert!(!review.contains("must end with a newline"));
        assert!(!report.to_string().contains("private-check-marker"));
        assert!(
            fs::read_to_string(f.home.join("checks/1/1-quick.log"))
                .unwrap()
                .contains("private-check-marker")
        );
        assert_eq!(fs::read_dir(f.home.join("checks/1")).unwrap().count(), 3);
    }
}

#[test]
fn a_check_stopped_by_a_signal_holds_the_step_instead_of_spending_a_repair() {
    let f = Fixture::new();
    f.set("fixture-check", "#!/bin/sh\nkill -TERM $$\n");
    f.ready("ok");
    let t = &f.once()["task"];
    assert_eq!(t["status"], "held");
    assert_eq!(t["phase"], "quick_check");
    assert!(t["note"].as_str().unwrap().contains("signal"));
    assert_eq!(t["attempts"], 1);
    assert_eq!(t["revised"], false);
}

#[test]
fn stats_measure_repair_cost_by_provider_without_counting_probes_or_saving_raw_data() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("claude_tokens", "yes");
    f.set("tokens", "yes");
    f.set("claude_mode", "fail_once");
    f.ready("ok");
    let done = f.once();
    assert_eq!(done["task"]["status"], "done");
    let before = f.calls();
    let stats = f.ok(&["stats"]);
    assert_eq!(stats, f.ok(&["stats", "1"]));
    f.bad(&["stats", "999"]);
    assert_eq!(f.calls(), before);
    assert_eq!(stats["steps"], 8);
    assert_eq!(stats["legacy_steps"], 0);
    assert_eq!(stats["commits"], 1);
    assert_eq!(stats["revisions"], 1);
    assert_eq!(stats["checks"], 3);
    assert_eq!(stats["failed_checks"], 1);
    let claude = &stats["providers"]["claude"];
    assert_eq!(claude["attempts"], 2);
    assert_eq!(claude["reports"], 2);
    assert_eq!(claude["tokens"]["input"], 70);
    assert_eq!(claude["tokens"]["output"], 24);
    let codex = &stats["providers"]["codex"];
    assert_eq!(codex["reviews"], 1);
    assert_eq!(codex["attempts"], 1);
    assert_eq!(codex["tokens"]["input"], 210);
    assert_eq!(codex["tokens"]["output"], 42);
    assert!(stats["elapsed_ms"].as_u64().unwrap() >= claude["elapsed_ms"].as_u64().unwrap());
    assert_eq!(done["events"][2]["outcome"], "revision");
    assert_eq!(done["events"][1]["provider"], "claude");
    assert_eq!(done["events"][1]["tokens"]["input"], 35);
    assert!(!stats.to_string().contains("fixture"));
    assert!(
        !fs::read_to_string(f.home.join("queue.json"))
            .unwrap()
            .contains("private-model")
    );
}

#[test]
fn stats_distinguish_missing_reports_legacy_steps_and_unavailable_providers() {
    let f = Fixture::new();
    f.edit_state(|s| {
        s["events"] = serde_json::json!([{
            "id":1, "phase":"implement", "at":1, "seconds":2, "message":"One revision requested."
        }])
    });
    f.ready("ok");
    f.set("used", "100");
    f.once();
    let stats = f.ok(&["stats"]);
    assert_eq!(stats["legacy_steps"], 1);
    assert_eq!(stats["revisions"], 0);
    assert_eq!(stats["providers"]["codex"]["attempts"], 0);
    f.set("used", "3");
    f.set("tokens", "bad");
    f.set("mode", "blocked");
    f.ok(&["usage"]);
    f.once();
    let stats = f.ok(&["stats"]);
    assert_eq!(stats["needs_input"], 1);
    assert_eq!(stats["providers"]["codex"]["attempts"], 1);
    assert_eq!(stats["providers"]["codex"]["reports"], 0);
    assert!(stats["providers"]["codex"]["tokens"].is_null());
    f.ok(&["cancel", "1"]);
    f.ok(&["implementer", "claude"]);
    f.ok(&["add", "second fixture task"]);
    f.set("mode", "ok");
    f.set("claude_tokens", "bad");
    f.ok(&["run", "--once"]);
    let second = f.ok(&["stats", "2"]);
    assert_eq!(second["commits"], 1);
    assert_eq!(second["needs_input"], 0);
    assert_eq!(second["providers"]["claude"]["attempts"], 1);
    assert_eq!(second["providers"]["claude"]["reports"], 0);
    assert!(second["providers"]["claude"]["tokens"].is_null());
    assert_eq!(f.ok(&["stats"])["needs_input"], 1);
}

#[test]
fn missing_host_checks_are_caught_before_spending_a_model_attempt() {
    let f = Fixture::new();
    let missing = f.bin.join("missing-check");
    f.bad(&["init", "--check", missing.to_str().unwrap()]);
    f.bad(&[
        "init",
        "--check",
        "fixture-check full",
        "--quick",
        missing.to_str().unwrap(),
    ]);
    let check = f.bin.join("fixture-check");
    let offline = f.bin.join("offline");
    fs::rename(&check, &offline).unwrap();
    f.ready("ok");
    let held = f.once();
    assert_eq!(held["task"]["status"], "held");
    assert_eq!(held["task"]["phase"], "implement");
    assert_eq!(held["task"]["attempts"], 0);
    assert!(
        held["task"]["note"]
            .as_str()
            .unwrap()
            .contains("fixture-check")
    );
    assert_eq!(f.calls(), "");
    assert_eq!(f.ok(&["stats"])["providers"]["codex"]["attempts"], 0);
    fs::rename(&offline, &check).unwrap();
    f.ok(&["retry", "1"]);
    let done = f.once();
    assert_eq!(done["task"]["status"], "done");
    assert_eq!(done["task"]["attempts"], 1);
}

#[test]
fn an_identical_quick_check_runs_once_with_the_full_check_budget() {
    let f = Fixture::new();
    let project = f.ok(&[
        "init",
        "--check",
        "fixture-check full",
        "--quick",
        "fixture-check  'full'",
    ]);
    assert!(project["quick"].is_null());
    f.ready("ok");
    let done = f.once();
    assert_eq!(done["task"]["status"], "done");
    assert_eq!(f.calls(), "usage\nimplement\nfull\nusage\nreview\n");
    assert_eq!(f.ok(&["stats"])["checks"], 1);
    assert_eq!(done["events"][2]["phase"], "check");
}

#[test]
fn activity_filters_after_eviction_and_tracks_revision_limits_separately() {
    let f = Fixture::new();
    f.ready("revise");
    f.edit_state(|s| {
        s["events"] = (0..256)
            .map(|i| {
                serde_json::json!({
                    "id": 1, "phase": "check", "at": i, "seconds": 2,
                    "message":"Legacy check", "outcome":if i == 0 { "committed" } else { "legacy" }
                })
            })
            .collect::<Vec<_>>()
            .into();
    });
    let result = f.once();
    assert_eq!(result["task"]["status"], "held");
    let events = result["events"].as_array().unwrap();
    assert_eq!(events.len(), 256);
    assert_eq!(events.last().unwrap()["outcome"], "revision_limit");
    let stats = f.ok(&["stats", "1"]);
    assert_eq!(stats["steps"], 256);
    assert_eq!(stats["legacy_steps"], 249);
    assert_eq!(stats["commits"], 0);
    assert_eq!(stats["revisions"], 1);
    assert_eq!(stats["revision_limits"], 1);
    assert_eq!(stats["providers"]["codex"]["attempts"], 4);
    assert_eq!(stats["providers"]["codex"]["reviews"], 2);
}

#[test]
fn check_preflight_does_not_require_a_repository_script_before_implementation() {
    let f = Fixture::new();
    f.ok(&["init", "--check", "./new-check"]);
    f.ready("ok");
    let t = &f.once()["task"];
    assert_eq!(t["phase"], "check");
    assert_eq!(t["attempts"], 1);
    assert_eq!(f.calls(), "usage\nimplement\n");
    let s = f.ok(&["stats"]);
    assert_eq!(s["failed_checks"], 1);
    assert_eq!(s["failures"], 1);
    assert_eq!(s["revisions"], 0);
}

#[test]
fn try_runs_only_the_reviewed_commit_with_a_trusted_command() {
    let f = Fixture::new();
    f.ready("ok");
    f.bad(&["try", "1"]);
    let done = f.once();
    let sha = done["task"]["commit"].as_str().unwrap();
    let before = f.calls();
    f.bad(&["try", "1"]);
    let launcher = f.bin.join("sample-try");
    fs::write(
        &launcher,
        r#"#!/bin/sh
set -eu
test "$1" = 'a & b'
test "$SHIFTKILN_TASK_ID" = 1
test "$SHIFTKILN_COMMIT" = "$(git rev-parse HEAD)"
if env | grep -E '^(OPENAI_API_KEY|ANTHROPIC_API_KEY|GITHUB_TOKEN)='; then exit 2; fi
test "$(cat README)" = fixture
test "$(cat example.txt)" = green
printf 'tried\n' >> "$(dirname "$0")/calls"
echo 'private launch output'
"#,
    )
    .unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o700)).unwrap();
    f.ok(&[
        "init",
        "--check",
        "fixture-check full",
        "--try",
        "sample-try 'a & b'",
    ]);
    f.ok(&["pause"]);
    let result = f.ok(&["try", "1"]);
    assert_eq!(result["commit"], sha);
    assert_eq!(result["id"], 1);
    assert!(!result.to_string().contains("private launch output"));
    assert!(
        fs::read_to_string(result["log"].as_str().unwrap())
            .unwrap()
            .contains("private launch output")
    );
    assert_eq!(f.calls(), format!("{before}tried\n"));
    assert_eq!(f.ok(&["status"])["paused"], true);
    assert_eq!(f.ok(&["show", "1"])["task"]["status"], "done");
    let tree = Path::new(done["worktree"].as_str().unwrap());
    git(tree, &["update-index", "--assume-unchanged", "example.txt"]);
    fs::write(tree.join("example.txt"), "drift").unwrap();
    f.bad(&["try", "1"]);
    assert_eq!(f.calls(), format!("{before}tried\n"));
}

#[test]
fn human_review_tracks_steps_independently_and_copies_a_saved_guide() {
    let f = Fixture::new();
    f.set("capture", "yes");
    let one = "Open the list → all rows are visible";
    let two = "Type 42 → row 42 appears";
    let args = [
        "add",
        "fixture task",
        "--key",
        "one",
        "--step",
        one,
        "--step",
        two,
    ];
    f.ok(&args);
    f.bad(&["add", "fixture task", "--key", "one", "--step", two]);
    f.bad(&["review", "1", "pass", "1"]);
    f.bad(&["add", "another", "--guide-from", "1"]);
    f.ok(&["resume"]);
    let original = f.once();
    let before = f.calls();
    f.ok(&["pause"]);
    let info = f.ok(&["review", "1"]);
    assert_eq!(info["status"], "pending");
    assert_eq!(f.ok(&["status"])["to_review"], 1);
    assert_eq!(info["commit"], original["task"]["commit"]);
    assert_eq!(info["steps"], serde_json::json!([one, two]));
    assert!(
        fs::read_to_string(f.bin.join("codex-workspace-write.txt"))
            .unwrap()
            .contains(two)
    );
    f.bad(&["review", "1", "accept"]);
    f.bad(&["review", "1", "pass", "0"]);
    f.bad(&["review", "1", "pass", "3"]);
    f.ok(&["review", "1", "pass", "1"]);
    f.ok(&["review", "1", "pass", "2"]);
    f.ok(&["review", "1", "uncheck", "2"]);
    f.bad(&["review", "1", "accept"]);
    f.ok(&["review", "1", "pass", "2"]);
    let accepted = f.ok(&["review", "1", "accept"]);
    assert_eq!(accepted["status"], "accepted");
    assert_eq!(f.ok(&["status"])["to_review"], 0);
    assert!(accepted["accepted_at"].is_number());
    assert_eq!(f.ok(&["list"])[0]["human_review"], "accepted");
    assert_eq!(f.ok(&["status"])["done"], 1);
    let current = f.ok(&["show", "1"]);
    assert_eq!(current["task"]["review"], original["task"]["review"]);
    assert_eq!(current["task"]["commit"], original["task"]["commit"]);
    assert_eq!(current["task"]["human"]["status"], "accepted");
    assert_eq!(f.ok(&["review", "1", "save-guide"])["saved"], true);
    f.ok(&["add", "second fixture task", "--guide-from", "1"]);
    f.bad(&["add", "third", "--guide-from", "1", "--step", "abc"]);
    let replay = f.ok(&["show", "2"]);
    assert_eq!(replay["task"]["steps"], info["steps"]);
    assert!(replay["task"]["after"].is_null());
    assert_eq!(
        replay["task"]["source_commit"],
        git(&f.repo, &["rev-parse", "HEAD"])
    );
    let cleared = f.ok(&["review", "1", "restart"]);
    assert_eq!(cleared["status"], "pending");
    assert_eq!(cleared["passed"], serde_json::json!([]));
    assert_eq!(cleared["saved"], true);
    assert_eq!(f.calls(), before);
}

#[test]
fn human_review_uses_plain_text_suggestions_and_falls_back_to_criteria() {
    let f = Fixture::new();
    f.set("mode", "suggest");
    f.ok(&["add", "fixture task", "--accept", "Verify colours"]);
    f.ok(&["resume"]);
    f.once();
    let report = f.ok(&["review", "1"]);
    assert_eq!(
        report["steps"],
        serde_json::json!([
            "Select the green row → it stays highlighted",
            "touch should-never-run"
        ])
    );
    f.bad(&["try", "1"]);
    assert!(!f.home.join("work/1/should-never-run").exists());
    f.set("mode", "ok");
    f.ok(&[
        "add",
        "new fixture task",
        "--accept",
        "First check\nSecond check",
    ]);
    f.once();
    assert_eq!(
        f.ok(&["review", "2"])["steps"],
        serde_json::json!(["First check", "Second check"])
    );
}

#[test]
fn a_private_fix_draft_becomes_one_reviewed_follow_up_only_on_confirmation() {
    let f = Fixture::new();
    f.set("capture", "yes");
    f.ok(&[
        "add",
        "fixture task",
        "--accept",
        "Matches the green example",
        "--step",
        "Open the list",
        "--step",
        "Tap the row → it turns green",
    ]);
    f.ok(&["resume"]);
    let original = f.once();
    let sha = original["task"]["commit"].as_str().unwrap();
    f.ok(&["pause"]);
    let before = f.calls();
    f.ok(&["review", "1", "pass", "1"]);
    let screenshot = f.bin.join("private name.png");
    // A real one-pixel PNG. The launcher and both model fixtures must never receive it.
    let bytes = include_bytes!("../assets/kiln-sky.svg");
    fs::write(&screenshot, bytes).unwrap();
    let draft = [
        "review",
        "1",
        "draft",
        "--step",
        "2",
        "--note",
        "The row stayed grey.",
        "--screenshot",
        screenshot.to_str().unwrap(),
    ];
    f.bad(&draft);
    fs::write(&screenshot, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x04\0\0\0\xb5\x1c\x0c\x02\0\0\0\x0bIDATx\xdac\xfc\xff\x1f\0\x03\x03\x02\0\xef\xa2\xa7[\0\0\0\0IEND\xaeB`\x82").unwrap();
    let local = f.ok(&draft);
    assert_eq!(local["status"], "draft");
    assert_eq!(local["has_screenshot"], true);
    let store = Store::open(Some(f.home.clone())).unwrap();
    let state = store.read().unwrap();
    let copy = store.screenshot(state.task(1).unwrap()).unwrap();
    assert!(copy.starts_with(f.home.join("reviews")));
    assert_eq!(fs::read(&copy).unwrap(), fs::read(&screenshot).unwrap());
    assert_eq!(
        fs::metadata(&copy).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::remove_file(&screenshot).unwrap();
    assert!(copy.exists());
    for item in [
        local,
        f.ok(&["review", "1"]),
        f.ok(&["show", "1"]),
        f.ok(&["list"]),
    ] {
        assert!(!item.to_string().contains("stayed grey"));
        assert!(!item.to_string().contains("private name"));
        assert!(!item.to_string().contains("capture-"));
    }
    f.bad(&["review", "1", "accept"]);
    f.bad(&["review", "1", "restart"]);
    let preview = f.ok(&["review", "1", "preview"]);
    assert_eq!(preview["after"], 1);
    assert_eq!(preview["failed_step"], 2);
    assert!(preview["prompt"].as_str().unwrap().contains(sha));
    assert!(preview["prompt"].as_str().unwrap().contains("stayed grey"));
    assert_eq!(preview["implementer"], "codex");
    let old = preview["revision"].to_string();
    f.ok(&[
        "review",
        "1",
        "draft",
        "--step",
        "2",
        "--note",
        "Still grey after two taps.",
    ]);
    f.bad(&["review", "1", "queue-fix", &old]);
    f.ok(&["implementer", "claude"]);
    let changed = f.ok(&["review", "1", "preview"]);
    let rev = changed["revision"].to_string();
    assert!(changed["has_screenshot"].as_bool().unwrap());
    f.bad(&["review", "1", "queue-fix", &rev]);
    assert_eq!(f.ok(&["list"]).as_array().unwrap().len(), 1);
    assert_eq!(f.calls(), before);
    f.ok(&["implementer", "codex"]);
    let confirm = ["review", "1", "queue-fix", &rev];
    let a = f.spawn(&confirm);
    let b = f.cmd(&confirm).output().unwrap();
    let a = a.wait_with_output().unwrap();
    assert_ne!(a.status.success(), b.status.success());
    let recorded = parse(if a.status.success() { a } else { b });
    assert_eq!(recorded["status"], "changes_requested");
    assert_eq!(recorded["fix_id"], 2);
    f.bad(&confirm);
    assert_eq!(f.ok(&["status"])["queued"], 1);
    let child = f.ok(&["show", "2"]);
    assert_eq!(child["task"]["after"], 1);
    for field in ["title", "prompt", "steps", "acceptance", "implementer"] {
        assert_eq!(child["task"][field], changed[field], "{field}");
    }
    assert_eq!(f.ok(&["show", "1"])["task"]["commit"], sha);
    assert_eq!(f.calls(), before);
    f.ok(&["resume"]);
    f.once();
    assert_eq!(git(&f.repo, &["rev-parse", "shiftkiln/task-2^"]), sha);
    for role in ["workspace-write", "read-only"] {
        let sent = fs::read_to_string(f.bin.join(format!("codex-{role}.txt"))).unwrap();
        assert!(sent.contains("Still grey after two taps."));
        assert!(sent.contains("Tap the row"));
        assert!(!sent.contains("private name"));
        assert!(!sent.contains("capture-"));
        assert!(!sent.contains("stayed grey"));
    }
}

#[test]
fn upgrading_v3_preserves_consent_but_never_enables_a_launcher_or_acceptance() {
    let f = Fixture::new();
    f.ok(&[
        "init",
        "--check",
        "fixture-check full",
        "--share-check-hints",
    ]);
    f.ready("ok");
    f.once();
    f.edit_state(|s| {
        s["version"] = 3.into();
        s["projects"][0]["try_command"] = "touch should-not-launch".into();
        s["tasks"][0]["human"]["accepted_at"] = 5.into();
        s["tasks"][0]["project"]["try_command"] = "touch also-bad".into();
        s["tasks"][0].as_object_mut().unwrap().remove("steps");
    });
    let path = f.home.join("queue.json");
    let before = fs::read(&path).unwrap();
    let project = &f.ok(&["status"])["projects"][0];
    assert_eq!(project["share_check_hints"], true);
    assert!(project["try_command"].is_null());
    assert_eq!(f.ok(&["review", "1"])["status"], "pending");
    f.bad(&["try", "1"]);
    assert_eq!(fs::read(&path).unwrap(), before);
    f.ok(&["review", "1", "pass", "1"]);
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["version"], 9);
    assert_eq!(saved["tasks"][0]["project"]["share_check_hints"], true);
    assert!(saved["tasks"][0]["project"]["try_command"].is_null());
}

#[test]
fn a_short_status_probe_does_not_prevent_the_worker_from_starting() {
    let f = Fixture::new();
    let store = Store::open(Some(f.home.clone())).unwrap();
    let observer = fs::File::create_new(f.home.join("worker.lock")).unwrap();
    observer.try_lock_shared().unwrap();
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(5));
        drop(observer);
    });
    let worker = shiftkiln::Worker::acquire(store.clone());
    release.join().unwrap();
    let _lease = worker.unwrap();
    assert!(store.online().unwrap());
    assert!(shiftkiln::Worker::acquire(store).is_err());
}

#[test]
fn try_can_stop_a_local_preview_and_does_not_lock_the_queue_or_run_stale_settings() {
    let f = Fixture::new();
    f.ready("ok");
    f.once();
    let store = Store::open(Some(f.home.clone())).unwrap();
    let preview = f.bin.join("serve-preview");
    fs::write(
        &preview,
        r#"#!/bin/sh
set -eu
printf 'started\n' > "$SHIFTKILN_TRY_DIR/started"
exec sleep 40
"#,
    )
    .unwrap();
    fs::set_permissions(&preview, fs::Permissions::from_mode(0o700)).unwrap();
    f.bad(&[
        "init",
        "--check",
        "fixture-check full",
        "--try",
        "true; touch should-not-run",
    ]);
    store
        .set_launcher(&f.repo, None, Some("serve-preview"))
        .unwrap();
    let trial = store.trial(&store.read().unwrap(), 1).unwrap();
    let child = f.spawn(&["try", "1"]);
    f.until(|| trial.output.join("started").is_file());
    let other = f.cmd(&["try", "1"]).output().unwrap();
    assert!(
        !other.status.success() && String::from_utf8_lossy(&other.stderr).contains("Another Try")
    );
    assert_eq!(f.ok(&["pause"])["paused"], true);
    f.ok(&["review", "1", "pass", "1"]);
    assert!(store.set_launcher(&f.repo, None, Some("true")).is_err());
    store
        .set_launcher(&f.repo, Some("serve-preview"), Some("false"))
        .unwrap();
    // SAFETY: Signal only this fixture's live foreground CLI.
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGINT) }, 0);
    let stopped = child.wait_with_output().unwrap();
    assert!(!stopped.status.success());
    assert!(String::from_utf8_lossy(&stopped.stderr).contains("Try stopped"));
    let stale = store
        .launch(&trial, &std::sync::atomic::AtomicBool::new(false))
        .unwrap_err();
    assert!(stale.to_string().contains("command changed"));
    f.bad(&["try", "1"]);
    store
        .set_launcher(&f.repo, Some("false"), Some("true"))
        .unwrap();
    f.ok(&["try", "1"]);
    store.set_launcher(&f.repo, Some("true"), None).unwrap();
    f.bad(&["try", "1"]);
    assert_eq!(f.ok(&["review", "1"])["passed"], serde_json::json!([1]));
}

#[test]
fn private_review_changes_reject_stale_inputs_and_remove_only_the_copy() {
    use shiftkiln::{ReviewEdit, Screenshot};
    let f = Fixture::new();
    f.ready("ok");
    f.once();
    let store = Store::open(Some(f.home.clone())).unwrap();
    let initial = store.read().unwrap();
    let task = initial.task(1).unwrap();
    let img = f.bin.join("photo.jpg");
    fs::write(&img, b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x02\0").unwrap();
    let link = f.bin.join("unsafe.jpg");
    std::os::unix::fs::symlink(&img, &link).unwrap();
    let draft = |source: PathBuf| ReviewEdit::Draft {
        step: 1,
        note: "Private note".into(),
        screenshot: Screenshot::Select(source),
    };
    assert!(store.record(task, draft(link)).is_err());
    let saved = store.record(task, draft(img.clone())).unwrap();
    let local = store.screenshot(&saved).unwrap();
    assert!(local.exists());
    assert!(store.record(task, draft(img.clone())).is_err());
    assert_eq!(fs::read_dir(f.home.join("reviews")).unwrap().count(), 1);
    assert!(store.record(task, ReviewEdit::Discard).is_err());
    let reset = store.record(&saved, ReviewEdit::Discard).unwrap();
    assert!(!reset.human.has_screenshot());
    assert!(!local.exists());
    assert!(img.exists());
    assert!(
        !fs::read_to_string(f.home.join("queue.json"))
            .unwrap()
            .contains("Private note")
    );
    f.bad(&["review", "1", "queue-fix", "1"]);
}

#[test]
fn offline_first_submission() {
    let f = Fixture::new();
    let queue = f.home.join("queue.json");
    let before = fs::read(&queue).unwrap();
    assert_eq!(f.ok(&["plan"])["tasks"], serde_json::json!([]));
    assert_eq!(fs::read(&queue).unwrap(), before);

    let status = f.ok(&["status"]);
    assert_eq!(status["worker"]["worker_online"], false);
    assert_eq!(status["factories"], serde_json::json!([]));
    assert_eq!(status["implementer"], "codex");
    assert_eq!(status["agents"]["review"], "independent");
    assert_eq!(status["agents"]["research"], false);

    fn submission<'a>(key: &'a str, factory: &'a str, provider: &'a str) -> Vec<&'a str> {
        let mut args = vec!["add", "Restore keyboard focus after search", "--key", key];
        args.extend([
            "--expect-factory",
            factory,
            "--expect-implementer",
            provider,
        ]);
        args.extend(["--expect-review", "independent", "--expect-research", "off"]);
        args
    }
    let add = submission("search/focus", "", "codex");
    let task = f.ok(&add);
    assert_eq!(task["id"], 1);
    assert_eq!(task["status"], "queued");
    assert_eq!(task["implementer"], "codex");
    assert_eq!(f.ok(&add)["id"], task["id"]);

    // A fresh key exercises the new-task guards instead of replaying task 1.
    let saved = fs::read(&queue).unwrap();
    f.bad(&submission("search/other", "stale", "codex"));
    f.bad(&submission("search/other", "", "claude"));
    let plan = f.ok(&["plan"]);
    assert_eq!(plan["ready"], serde_json::json!([1]));
    assert_eq!(
        plan["tasks"][0]["base"],
        git(&f.repo, &["rev-parse", "HEAD"])
    );
    assert_eq!(f.ok(&["list"]).as_array().unwrap().len(), 1);
    assert_eq!(fs::read(&queue).unwrap(), saved);
    assert!(f.calls().is_empty());
}

#[test]
fn plan_distinguishes_independent_git_bases_from_required_predecessors() {
    let f = Fixture::new();
    let head = git(&f.repo, &["rev-parse", "HEAD"]);
    f.ok(&["add", "first fixture task"]);
    f.ok(&["add", "second fixture task", "--after", "1"]);
    f.ok(&["add", "independent fixture task"]);
    let before = fs::read(f.home.join("queue.json")).unwrap();
    let plan = f.ok(&["plan"]);
    assert_eq!(plan["ready"], serde_json::json!([1, 3]));
    assert!(plan["next_step"].is_null());
    assert_eq!(plan["tasks"][0]["base"], head);
    assert_eq!(plan["tasks"][1]["waiting_for"], 1);
    assert!(plan["tasks"][1]["base"].is_null());
    assert_eq!(plan["tasks"][2]["branch"], "shiftkiln/task-3");
    assert_eq!(plan["tasks"][2]["base"], head);
    assert_eq!(before, fs::read(f.home.join("queue.json")).unwrap());
    assert_eq!(f.calls(), "");
    f.ok(&["parallel", "on"]);
    f.ok(&["resume"]);
    let first = f.once();
    assert_eq!(first["task"]["status"], "done");
    let plan = f.ok(&["plan"]);
    assert_eq!(plan["tasks"][0]["base"], first["task"]["commit"]);
    assert_eq!(plan["tasks"][1]["base"], head);
    assert_eq!(plan["ready"], serde_json::json!([2, 3]));
    assert!(
        !f.home.join("work/3").exists(),
        "--once is always single-task"
    );
}

#[test]
fn parallel_selection_prefers_the_oldest_compatible_prepared_task() {
    use shiftkiln::{Active, Phase::*, WaitGraph};

    let f = Fixture::new();
    f.ready("ok");
    f.ok(&["add", "second fixture task"]);
    f.ok(&["add", "third fixture task"]);
    f.ok(&["add", "fresh checkout"]);
    f.ok(&["parallel", "on"]);
    let mut state = Store::open(Some(f.home.clone())).unwrap().read().unwrap();

    // Exercise the public scheduling policy on a snapshot without racing a worker.
    let graph = WaitGraph::new(&state);
    for (busy, older, newer, expected, reasons) in [
        (
            Implement,
            Implement,
            QuickCheck,
            Some(3),
            ["provider_busy", "next", "provider_busy"],
        ),
        (
            Check,
            QuickCheck,
            Implement,
            Some(3),
            ["check_busy", "next", "finish_open_work"],
        ),
        (
            Commit,
            Commit,
            QuickCheck,
            Some(3),
            ["git_busy", "next", "git_busy"],
        ),
        (
            Implement,
            QuickCheck,
            Commit,
            Some(2),
            ["next", "queue_order", "provider_busy"],
        ),
        (Implement, Implement, Implement, None, ["provider_busy"; 3]),
        (
            QuickCheck,
            Check,
            Prepare,
            None,
            ["check_busy", "finish_open_work", "finish_open_work"],
        ),
        (
            QuickCheck,
            Prepare,
            Implement,
            Some(3),
            ["finish_open_work", "next", "finish_open_work"],
        ),
        (
            QuickCheck,
            Prepare,
            Prepare,
            Some(2),
            ["next", "queue_order", "queue_order"],
        ),
    ] {
        state.active = Some(Active {
            id: 1,
            phase: busy,
            since: 1,
            probing: false,
            deadline_at: None,
        });
        state.tasks[0].phase = busy;
        state.tasks[1].phase = older;
        state.tasks[2].phase = newer;
        for (task, reason) in state.tasks[1..].iter().zip(reasons) {
            let plan = state.explain(task, 1, &graph);
            assert_eq!(
                plan.reason, reason,
                "{busy:?}, {older:?}, {newer:?}, #{}",
                task.id
            );
            assert_eq!(plan.related, reason.ends_with("_busy").then_some(1));
        }
        assert_eq!(
            state.next_step(1),
            expected,
            "{busy:?}, {older:?}, {newer:?}"
        );
    }
}

#[test]
fn parallel_work_overlaps_an_independent_check_without_starting_two_suites() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.ready("ok");
    f.ok(&["add", "dependent fixture task", "--after", "1"]);
    f.ok(&["add", "independent fixture task"]);
    f.ok(&["add", "other fixture task"]);
    f.ok(&["parallel", "on"]);
    f.set("wait", "1");
    f.set(
        "fixture-check",
        r#"#!/bin/sh
set -eu
root=$(dirname "$0")
echo "check-$1-$(basename "$PWD")" >> "$root/calls"
i=0
while [ -e "$root/wait" ] && [ "$i" -lt 240 ]; do sleep .05; i=$((i+1)); done
grep -q green example.txt
"#,
    );
    let worker = f.spawn(&["run"]);
    let store = Store::open(Some(f.home.clone())).unwrap();
    f.until(|| {
        f.calls().contains("check-quick-1")
            && store.read().unwrap().task(3).unwrap().phase == shiftkiln::Phase::QuickCheck
    });
    assert_eq!(f.calls().matches("claude-implement").count(), 2);
    assert_eq!(f.calls().matches("check-").count(), 1);
    assert!(!f.home.join("work/2").exists());
    assert!(!f.home.join("work/4").exists());
    f.clear_wait();
    f.until(|| {
        store
            .read()
            .unwrap()
            .tasks
            .iter()
            .all(|t| t.status == shiftkiln::Status::Done)
    });
    terminate(worker);
    let s = store.read().unwrap();
    assert_eq!(
        s.task(2).unwrap().base,
        *s.task(1).unwrap().commit.as_ref().unwrap()
    );
    assert_eq!(s.task(1).unwrap().base, s.task(3).unwrap().base);
    assert_ne!(s.task(1).unwrap().branch(), s.task(3).unwrap().branch());
    assert_eq!(f.calls().matches("review").count(), 4);
    assert_eq!(git(&f.repo, &["status", "--short"]), "M README");
}

#[test]
fn parallel_provider_claims_are_visible_and_pause_drains_both() {
    let f = Fixture::new();
    f.ready("ok");
    f.ok(&["add", "same provider fixture task"]);
    f.ok(&["implementer", "claude"]);
    f.ok(&["add", "different provider fixture task"]);
    f.set("wait", "1");
    f.set("pause_at", "implement");
    f.set("claude_mode", "wait");
    let worker = f.spawn(&["run"]);
    f.until(|| f.calls().contains("implement"));
    assert_eq!(f.ok(&["status"])["parallel"], false);
    f.ok(&["parallel", "on"]);
    f.until(|| f.calls().contains("claude-implement"));
    let status = f.ok(&["status"]);
    assert_eq!(status["running"].as_array().unwrap().len(), 2);
    assert_eq!(status["queued"], 1);
    assert_eq!(status["active"]["id"], 1);
    assert_eq!(f.ok(&["show", "3"])["active"]["id"], 3);
    assert_eq!(f.ok(&["list"])[2]["status"], "running");
    assert_eq!(f.ok(&["plan"])["running"], serde_json::json!([1, 3]));
    assert!(!f.home.join("work/2").exists());
    f.bad(&["cancel", "3"]);
    f.bad(&["run", "--once"]);
    assert_eq!(f.ok(&["pause"])["worker"]["mode"], "pausing");
    f.clear_wait();
    f.until(|| f.ok(&["status"])["worker"]["mode"] == "paused");
    terminate(worker);
    assert!(!f.calls().contains("quick"));
    assert!(f.ok(&["status"])["running"].as_array().unwrap().is_empty());
}

#[test]
fn cutoff_during_probe_persists_pause_before_model_admission() {
    let f = Fixture::new();
    f.ready("ok");
    f.set("wait", "1");
    f.set("pause_at", "usage");
    let worker = f.spawn(&["run", "--until", &(now() + 4).to_string()]);
    f.until(|| f.calls().contains("usage"));
    f.until(|| f.ok(&["status"])["paused"] == true);
    f.clear_wait();
    let final_status = parse(worker.wait_with_output().unwrap());
    assert_eq!(final_status["worker"]["mode"], "paused");
    assert!(final_status["running"].as_array().unwrap().is_empty());
    assert_eq!(f.calls(), "usage\n");
    f.bad(&["run", "--once", "--until", "1"]);
}

#[test]
fn both_interrupted_branches_recover_without_losing_the_probe() {
    let f = Fixture::new();
    f.ready("ok");
    f.ok(&["add", "other fixture task"]);
    f.ok(&["pause"]);
    f.edit_state(|s| {
        s["tasks"][0]["phase"] = "check".into();
        s["tasks"][1]["phase"] = "implement".into();
        s["active"] = serde_json::json!({"id":1,"phase":"check","since":now(),"probing":false});
        s["second"] = serde_json::json!({"id":2,"phase":"implement","since":now(),"probing":true});
        s["parallel"] = true.into();
    });
    let status = f.ok(&["run", "--once"]);
    assert!(status["running"].as_array().unwrap().is_empty());
    assert_eq!(status["held"], 1);
    assert_eq!(status["queued"], 1);
    assert_eq!(f.ok(&["stats"])["interruptions"], 2);
    assert!(f.calls().is_empty());
}

#[test]
fn version_four_keeps_review_and_launch_consent_but_defaults_to_one_task() {
    let f = Fixture::new();
    f.ok(&[
        "init",
        "--check",
        "fixture-check full",
        "--try",
        "fixture-check trial",
    ]);
    f.ok(&["add", "fixture task", "--step", "Inspect the result"]);
    f.edit_state(|s| {
        s["version"] = 4.into();
        s["parallel"] = true.into();
        s["tasks"][0]["human"]["accepted_at"] = 5.into();
    });
    let state = f.ok(&["status"]);
    assert_eq!(state["parallel"], false);
    assert_eq!(state["projects"][0]["try_command"], "fixture-check trial");
    f.ok(&["parallel", "on"]);
    let saved: Value =
        serde_json::from_slice(&fs::read(f.home.join("queue.json")).unwrap()).unwrap();
    assert_eq!(saved["version"], 9);
    assert_eq!(saved["tasks"][0]["steps"][0], "Inspect the result");
    assert_eq!(saved["tasks"][0]["human"]["accepted_at"], 5);
    assert_eq!(saved["parallel"], true);
}

#[test]
fn parallel_limit_at_admission_preserves_the_other_branch_and_its_provider() {
    let f = Fixture::new();
    f.ready("ok");
    f.ok(&["implementer", "claude"]);
    f.ok(&["add", "other fixture task"]);
    f.ok(&["parallel", "on"]);
    f.set("wait", "1");
    f.set("pause_at", "implement");
    f.set("claude_used", "85");
    let worker = f.spawn(&["run"]);
    let store = Store::open(Some(f.home.clone())).unwrap();
    f.until(|| {
        let s = store.read().unwrap();
        s.is_active(1)
            && s.waiting_on(s.task(2).unwrap(), now()) == Some(shiftkiln::Provider::Claude)
    });
    let plan = f.ok(&["plan"]);
    assert_eq!(plan["tasks"][1]["state"], "usage");
    assert_eq!(plan["tasks"][1]["waiting_on"], "claude");
    assert_eq!(plan["running"], serde_json::json!([1]));
    assert!(!f.calls().contains("claude-implement"));
    f.clear_wait();
    f.until(|| store.read().unwrap().task(1).unwrap().status == shiftkiln::Status::Done);
    terminate(worker);
    let s = store.read().unwrap();
    assert_eq!(s.task(2).unwrap().attempts, 0);
    assert_eq!(s.task(2).unwrap().implementer, shiftkiln::Provider::Claude);
    assert_eq!(f.calls().matches("claude-usage").count(), 1);
    assert_eq!(f.calls().matches("review").count(), 1);
}

#[path = "queue/decisions.rs"]
mod decision_tests;
#[path = "queue/factory.rs"]
mod factory_tests;

#[path = "queue/agents.rs"]
mod agent_tests;
#[path = "queue/audit.rs"]
mod audit_tests;
#[path = "queue/memory.rs"]
mod memory_tests;
