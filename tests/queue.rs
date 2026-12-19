//! Black-box checks drive the installed CLI contract. No network or sign-in.
use serde_json::Value;
use shiftkiln::{Store, now};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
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
        let mut p = Command::new(env!("CARGO_BIN_EXE_shiftkiln"));
        let mut paths = vec![self.bin.clone()];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        p.current_dir(&self.repo)
            .env("SHIFTKILN_HOME", &self.home)
            .env("HOME", &self.home)
            .env("CODEX_HOME", self.home.join("profile"))
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("OPENAI_API_KEY", "should-never-reach-cli")
            .env("CODEX_API_KEY", "should-never-reach-cli")
            .env("GITHUB_TOKEN", "should-never-reach-cli")
            .env("OPENAI_BASE_URL", "should-never-reach-cli")
            .arg("--json")
            .args(args);
        p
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
    assert_eq!(f.calls(), "usage\nimplement\nquick\nfull\nusage\nreview\n");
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
    f.once();
    assert_eq!(f.calls(), calls);
    // Move only the recorded clock past reset to avoid a real five-hour wait.
    let path = f.home.join("queue.json");
    let mut state: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["usage"]["windows"][0]["resets_at"] = (now() - 1).into();
    fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
    f.set("used", "2");
    assert_eq!(f.once()["task"]["status"], "done");
    assert_eq!(f.calls(), format!("{calls}usage\nreview\n"));
}

#[test]
fn a_failed_quick_check_gets_one_repair_before_the_expensive_steps() {
    let f = Fixture::new();
    f.ready("fail_once");
    let t = f.once();
    assert_eq!(t["task"]["status"], "done", "{t}");
    assert_eq!(
        f.calls(),
        "usage\nimplement\nquick\nusage\nimplement\nquick\nfull\nusage\nreview\n"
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
    for mode in ["noop", "crash", "malformed", "revise", "review_edit"] {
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
fn manual_pause_during_probe_or_model_and_exclusive_worker_lease() {
    for step in ["usage", "implement"] {
        let f = Fixture::new();
        f.ready("ok");
        f.set("wait", "1");
        f.set("pause_at", step);
        let child = f
            .cmd(&["run", "--once"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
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
        .map(|i| {
            f.cmd(&["add", "fixture task", "--key", &format!("key{}", i % 4)])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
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

fn terminate(child: std::process::Child) {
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
    let child = f
        .cmd(&["run", "--once"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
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
    let child = f
        .cmd(&["run"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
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
        "usage\nusage\nimplement\nquick\nfull\nusage\nreview\n"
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
    let schedule = Some("09:00-16:00".parse().unwrap());
    f.ok(&["limit", "70"]);
    store.configure(&(85, None), 85, schedule.clone()).unwrap();
    let state = store.read().unwrap();
    assert_eq!(state.limit, 70);
    assert_eq!(state.schedule, schedule);
    assert!(store.configure(&(85, None), 95, None).is_err());
    assert!(
        store
            .configure(&(70, None), 80, Some("10:00-12:00".parse().unwrap()))
            .is_err()
    );
    assert_eq!(store.read().unwrap().limit, 70);
    assert_eq!(store.read().unwrap().schedule, schedule);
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
    assert_eq!(f.calls().matches("full").count(), 1);
    f.set("mode", "ok");
    f.set("used", "2");
    f.ok(&["usage"]);
    f.once();
    assert_eq!(f.calls().matches("review").count(), 2);
    f.ok(&["retry", "1"]);
    assert_eq!(f.once()["task"]["status"], "done");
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
