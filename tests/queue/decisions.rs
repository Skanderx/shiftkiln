use super::*;
use serde_json::json;
use std::os::unix::fs::symlink;

fn host(f: &Fixture, code: &str) {
    f.set(
        "fixture-check",
        &format!(
            r#"#!/bin/sh
set -eu
here=$(dirname "$0")
echo "$1" >> "$here/calls"
test -d "$SHIFTKILN_PROOF_DIR"
test -n "$SHIFTKILN_CHECK_DEADLINE_AT"
test -n "$SHIFTKILN_IMPLEMENTATION_MS"
if test "$1" = quick; then test -z "${{SHIFTKILN_QUICK_PASSED:-}}"; else test "$SHIFTKILN_QUICK_PASSED" = 1; fi
echo private-check-marker > "$SHIFTKILN_PROOF_DIR/report.txt"
if test "$1" = full; then
{code}
fi
"#
        ),
    );
}

#[test]
fn verification_distinguishes_no_history_from_no_verdict_and_keeps_old_reports_readable() {
    use shiftkiln::{Phase, Stage, Stats};
    for phase in [Phase::QuickCheck, Phase::Review, Phase::Check] {
        assert_eq!(phase.stage(), Stage::Verify);
    }
    assert_eq!(Phase::Integration.stage(), Stage::Prepare);
    assert_eq!(Phase::Commit.stage(), Stage::Commit);
    let mut old = serde_json::to_value(Stats::default()).unwrap();
    old.as_object_mut().unwrap().remove("verification");
    let mut stats: Stats = serde_json::from_value(old).unwrap();
    assert_eq!(stats.verification.description(), None);
    stats.verification.review.no_verdict = 1;
    assert_eq!(
        stats.verification.description().unwrap(),
        "No verdict yet · 1 incomplete"
    );
    stats.verification.review.passed = 2;
    stats.verification.review.changes_requested = 1;
    assert_eq!(
        stats.verification.description().unwrap(),
        "Changes requested · Review 1/3 · 1 without a verdict"
    );
}

#[test]
fn review_rejections_share_one_stage_but_only_count_decided_reviews() {
    let f = Fixture::new();
    f.ready("revise");
    let result = f.once();
    // The repair limit leaves implementation as the next possible action.
    assert_eq!(result["task"]["stage"], "implement");
    assert_eq!(result["task"]["phase"], "implement");
    assert!(!f.calls().contains("full"));
    let report = f.ok(&["stats", "1"]);
    assert_eq!(
        report["verification"]["review"],
        json!({"passed":0,"changes_requested":2,"no_verdict":0})
    );
    assert_eq!(report["verification"]["quick"]["passed"], 2);
    assert_eq!(report["verification"]["full"]["passed"], 0);
}

#[test]
fn decision_views_do_not_create_a_missing_queue() {
    let f = Fixture::new();
    let missing = f.home.join("absent");
    for args in [["plan", "--explain"], ["inbox", "--all"], ["proof", "1"]] {
        let out = f
            .cmd(&args)
            .env("SHIFTKILN_HOME", &missing)
            .output()
            .unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert!(!missing.exists());
    }
    assert!(f.calls().is_empty());
}

#[test]
fn approval_does_not_skip_full_and_a_temporary_hold_can_resume_it_locally() {
    let f = Fixture::new();
    host(&f, "test -f \"$here/up\" || exit 75");
    f.set("capture", "yes");
    f.ready("ok");
    let hold = f.once();
    let task = &hold["task"];
    assert_eq!(task["status"], "held");
    assert_eq!(task["phase"], "check");
    assert_eq!(task["revised"], false);
    assert_eq!(task["verification"]["reviewed"], true);
    assert_eq!(task["stage"], "verify");
    assert_eq!(f.ok(&["list"])[0]["stage"], "verify");
    assert_eq!(f.ok(&["plan", "--explain"])["tasks"][0]["stage"], "verify");
    assert_eq!(f.ok(&["proof", "1"])["phase"], "check");
    assert!(task["commit"].is_null());
    assert!(task["note"].as_str().unwrap().contains("exit 75"));
    assert_eq!(f.calls(), "usage\nimplement\nquick\nusage\nreview\nfull\n");
    let review = fs::read_to_string(f.bin.join("codex-read-only.txt")).unwrap();
    assert!(review.contains("full check (fixture-check full) is pending"));
    let before = f.calls();
    let report = f.ok(&["proof", "1"]);
    assert_eq!(report["checks"][1]["result"], "incomplete");
    assert_eq!(report["checks"][0]["files"], 1);
    assert!(!report.to_string().contains("private-check-marker"));
    assert!(
        Path::new(report["checks"][0]["folder"].as_str().unwrap())
            .join("report.txt")
            .is_file()
    );
    f.set("up", "1");
    f.ok(&["retry", "1"]);
    let done = f.once();
    assert_eq!(done["task"]["status"], "done");
    assert_eq!(f.calls(), format!("{before}full\n"));
    let report = f.ok(&["proof", "1"]);
    assert_eq!(report["checks"][2]["tree"], task["tree"]);
    assert_ne!(report["checks"][1]["folder"], report["checks"][2]["folder"]);
    assert_eq!(report["missing"], json!(["personal_review"]));
    let stats = f.ok(&["stats", "1"]);
    assert_eq!(
        stats["check_ms"].as_u64(),
        Some(stats["quick_check_ms"].as_u64().unwrap() + stats["full_check_ms"].as_u64().unwrap())
    );
    assert!(stats["implementation_ms"].as_u64().unwrap() > 0);
    assert!(stats["review_ms"].as_u64().unwrap() > 0);
    assert_eq!(
        stats["verification"]["full"],
        json!({"passed":1,"changes_requested":0,"no_verdict":1})
    );
    assert_eq!(stats["verification"]["review"]["passed"], 1);
    assert_eq!(stats["verification"]["quick"]["passed"], 1);
}

#[test]
fn resuming_incomplete_checks_does_not_buy_a_second_repair() {
    let f = Fixture::new();
    host(
        &f,
        r#"
if ! test -f "$here/failed-once"; then touch "$here/failed-once"; exit 1; fi
if ! test -f "$here/timed-out"; then touch "$here/timed-out"; exit 75; fi
exit 1
"#,
    );
    f.ready("ok");
    let held = f.once();
    assert_eq!(held["task"]["status"], "held");
    assert_eq!(held["task"]["revised"], true);
    assert!(held["task"]["note"].as_str().unwrap().contains("exit 75"));
    let calls = f.calls();
    assert_eq!(f.ok(&["retry", "1"])["phase"], "check");
    let rerun = f.once();
    assert_eq!(rerun["task"]["status"], "held");
    assert_eq!(rerun["task"]["phase"], "implement");
    assert_eq!(rerun["task"]["tree"], held["task"]["tree"]);
    assert_eq!(rerun["task"]["verification"]["reviewed"], false);
    assert!(
        rerun["task"]["feedback"]
            .as_str()
            .unwrap()
            .contains("exit 1")
    );
    assert_eq!(rerun["task"]["attempts"], 2);
    assert_eq!(f.calls(), format!("{calls}full\n"));
}

#[test]
fn a_worker_crash_during_a_check_does_not_buy_a_second_repair() {
    let f = Fixture::new();
    host(
        &f,
        r#"
if ! test -f "$here/failed-once"; then touch "$here/failed-once"; exit 1; fi
if ! test -f "$here/hung"; then
    touch "$here/hung"
    n=0
    while test -f "$here/wait" && test $n -lt 200; do sleep .05; n=$((n + 1)); done
fi
exit 1
"#,
    );
    f.set("wait", "1");
    f.ready("ok");
    let mut worker = f
        .cmd(&["run", "--once"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    f.until(|| f.bin.join("hung").exists());
    worker.kill().unwrap();
    worker.wait().unwrap();
    f.clear_wait();
    let held = f.once();
    assert_eq!(held["task"]["status"], "held");
    assert_eq!(held["task"]["phase"], "check");
    assert_eq!(held["task"]["revised"], true);
    let checks = f.ok(&["proof", "1"])["checks"].clone();
    let last = checks.as_array().unwrap().last().unwrap();
    assert_eq!(last["result"], "incomplete");
    let calls = f.calls();
    f.ok(&["retry", "1"]);
    let rerun = f.once();
    assert_eq!(rerun["task"]["status"], "held");
    assert_eq!(rerun["task"]["attempts"], 2);
    assert_eq!(f.calls(), format!("{calls}full\n"));
}

#[test]
fn a_changed_full_failure_requires_fresh_approval_and_the_watchdog_does_not_retry() {
    let f = Fixture::new();
    host(
        &f,
        "echo 'failed test keyboard' >&2; test -f \"$here/up\" || exit 31",
    );
    f.ready("ok");
    let held = f.once();
    assert_eq!(held["task"]["status"], "held");
    assert!(held["task"]["review"].as_str().unwrap().is_empty());
    assert_eq!(
        f.calls(),
        "usage\nimplement\nquick\nusage\nreview\nfull\n".repeat(2)
    );
    let before = f.calls();
    let audit = f.ok(&["audit"]);
    assert_eq!(audit["findings"][0]["reason"], "recurring_failure");
    assert_eq!(audit["history"][0]["reason"], "recurring_failure");
    assert!(!audit.to_string().contains("keyboard"));
    assert_eq!(f.ok(&["inbox"])["items"][0]["alert"], "recurring_failure");
    assert_eq!(f.calls(), before);
    f.set("up", "yes");
    f.ok(&["retry", "1"]);
    assert_eq!(f.once()["task"]["status"], "done");
    let audit = f.ok(&["audit"]);
    assert_eq!(audit["findings"][0]["class"], "idle");
    assert!(audit["history"][0]["resolved_at"].is_number());
    assert_eq!(f.calls().matches("review").count(), 3);
}

#[test]
fn drift_or_missing_receipts_cannot_commit_an_approved_tree() {
    for case in ["drift", "tree", "review", "full"] {
        let f = Fixture::new();
        host(&f, "test -f \"$here/up\" || exit 75");
        f.ready("ok");
        assert_eq!(f.once()["task"]["phase"], "check");
        let before = f.calls();
        f.set("up", "yes");
        f.edit_state(|s| {
            let t = &mut s["tasks"][0];
            match case {
                "drift" => fs::write(f.home.join("work/1/example.txt"), "drift").unwrap(),
                "tree" => t["verification"]["tree"] = json!("wrong-tree"),
                "review" => t["verification"]["reviewed"] = json!(false),
                "full" => t["phase"] = json!("commit"),
                _ => unreachable!(),
            }
        });
        f.ok(&["retry", "1"]);
        let result = f.once();
        assert_eq!(result["task"]["status"], "held", "{case}");
        assert!(result["task"]["commit"].is_null());
        assert_eq!(before, f.calls());
        assert_eq!(
            git(&f.repo, &["rev-parse", "shiftkiln/task-1"]),
            git(&f.repo, &["rev-parse", "main"])
        );
    }
}

#[test]
fn v6_already_at_review_does_not_repeat_a_legacy_suite() {
    let f = Fixture::new();
    f.ready("malformed");
    assert_eq!(f.once()["task"]["phase"], "review");
    // Reconstruct the pre-upgrade state after a v6 host checked the same tree.
    f.edit_state(|s| {
        s["version"] = json!(6);
        s["tasks"][0]
            .as_object_mut()
            .unwrap()
            .remove("verification");
    });
    let before = f.calls();
    f.set("mode", "ok");
    f.ok(&["retry", "1"]);
    let result = f.once();
    assert_eq!(result["task"]["status"], "done");
    assert_eq!(f.calls(), format!("{before}usage\nreview\n"));
    assert_eq!(f.ok(&["proof", "1"])["missing"][0], "legacy_receipts");
}

#[test]
fn local_history_filters_optional_work_and_never_approves_it() {
    let f = Fixture::new();
    f.ready("ok");
    let result = f.once();
    assert_eq!(f.ok(&["inbox"])["count"], 1);
    assert_eq!(f.ok(&["review", "1", "defer"])["deferred"], true);
    assert_eq!(f.ok(&["inbox"])["later"], 1);
    f.ok(&["review", "1", "restore"]);
    let commit = result["task"]["commit"].as_str().unwrap();
    git(&f.repo, &["merge", "--ff-only", commit]);
    let path = f.home.join("queue.json");
    let before = fs::read(&path).unwrap();
    let calls = f.calls();
    assert_eq!(f.ok(&["inbox"])["count"], 0);
    let row = &f.ok(&["inbox", "--all"])["items"][0];
    assert_eq!(row["in_local_main"], true);
    assert_eq!(row["human_review"], "pending");
    assert_eq!(f.ok(&["review", "1"])["status"], "pending");
    assert_eq!(before, fs::read(path).unwrap());
    assert_eq!(calls, f.calls());
    f.ok(&["review", "1", "draft", "--step", "1", "--note", "PRIVATE"]);
    let inbox = f.ok(&["inbox"]);
    assert_eq!(inbox["items"][0]["action"], "draft");
    assert!(!inbox.to_string().contains("PRIVATE"));
    f.bad(&["review", "1", "defer"]);
}

#[test]
fn blockers_are_distinct_and_plan_explains_the_same_next_step_as_dispatch() {
    let f = Fixture::new();
    f.ready("blocked");
    f.ok(&["add", "second fixture task", "--after", "1"]);
    f.ok(&["add", "third fixture task", "--after", "2"]);
    f.ok(&["add", "join fixture task", "--after", "3", "--after", "1"]);
    f.ok(&["add", "another fixture task"]);
    assert_eq!(f.once()["task"]["status"], "held");
    let before = f.calls();
    let inbox = f.ok(&["inbox"]);
    assert_eq!(inbox["items"][0]["downstream"], json!([2, 3, 4]));
    let plan = f.ok(&["plan", "--explain"]);
    assert_eq!(plan["next_step"], f.ok(&["plan"])["next_step"]);
    assert_eq!(plan["next_step"], 5);
    assert_eq!(plan["tasks"][2]["explanation"]["first_blocker"], 1);
    assert_eq!(plan["tasks"][4]["explanation"]["reason"], "next");
    assert_eq!(plan["capacity"]["free_slots"], 1);
    assert_eq!(before, f.calls());
}

#[test]
fn proof_directories_reject_links_and_unsafe_entries() {
    let f = Fixture::new();
    host(
        &f,
        "ln -s \"$here/calls\" \"$SHIFTKILN_PROOF_DIR/data.txt\"",
    );
    f.ready("ok");
    f.once();
    let result = f.ok(&["proof", "1"]);
    assert!(result["checks"][1]["folder"].is_null());
    let original = result["checks"][0]["folder"].as_str().unwrap();
    fs::rename(original, f.home.join("moved")).unwrap();
    symlink(&f.bin, original).unwrap();
    assert!(f.ok(&["proof", "1"])["checks"][0]["folder"].is_null());
    f.edit_state(|s| s["tasks"][0]["verification"]["recent"][0]["proof"] = json!("../../bin"));
    assert!(f.ok(&["proof", "1"])["checks"][0]["folder"].is_null());
}

#[test]
fn explain_respects_gates_and_serial_resources_without_probing_any_account() {
    let f = Fixture::new();
    for title in ["parser", "layout", "navigation"] {
        f.ok(&["add", title]);
    }
    f.ok(&["parallel", "on"]);
    assert_eq!(
        f.ok(&["plan", "--explain"])["tasks"][0]["explanation"]["reason"],
        "paused"
    );
    f.ok(&["resume"]);
    f.edit_state(|s| {
        s["tasks"][0]["phase"] = json!("quick_check");
        s["tasks"][1]["phase"] = json!("check");
        s["tasks"][2]["phase"] = json!("implement");
        s["active"] = json!({"id":1,"phase":"quick_check","since":now(),"probing":false});
    });
    let plan = f.ok(&["plan", "--explain"]);
    assert_eq!(plan["capacity"]["check_in_use_by"], 1);
    assert_eq!(plan["capacity"]["free_slots"], 1);
    assert_eq!(plan["next_step"], 3);
    assert_eq!(plan["tasks"][1]["explanation"]["reason"], "check_busy");
    f.edit_state(|s| {
        s["tasks"][0]["phase"] = json!("review");
        s["active"]["phase"] = json!("review");
    });
    let plan = f.ok(&["plan", "--explain"]);
    assert_eq!(plan["next_step"], 2);
    assert_eq!(plan["tasks"][2]["explanation"]["reason"], "provider_busy");
    assert_eq!(plan["capacity"]["providers"]["codex"]["busy"], 1);
    let reset = now() + 7200;
    f.edit_state(|s| {
        s["active"] = Value::Null;
        s["usage"] =
            json!({"checked_at":now(),"windows":[{"name":"5h","used":100,"resets_at":reset}]});
    });
    let next = f.ok(&["plan", "--explain"]);
    assert_eq!(next["tasks"][2]["explanation"]["reason"], "provider_wait");
    assert_eq!(next["tasks"][2]["explanation"]["next_at"], reset);
    assert_eq!(next["next_step"], 2);
    assert_eq!(f.ok(&["audit"])["findings"][0]["class"], "wait");
    assert!(f.calls().is_empty());
}

#[test]
fn explained_wait_uses_saved_windows_until_an_explicit_refresh() {
    let f = Fixture::new();
    f.ready("ok");
    let checked = now() - 86400;
    let reset = now() + 86400;
    let windows = json!([
        {"name":"5h","used":85,"resets_at":reset-3600},
        {"name":"7d","used":97,"resets_at":reset}
    ]);
    f.edit_state(|s| {
        s["usage"] = json!({"checked_at":checked,"windows":windows});
        s["usage"]["windows"].as_array_mut().unwrap().extend([
            json!({"name":"expired","used":100,"resets_at":checked}),
            json!({"name":"low","used":1,"resets_at":null}),
        ]);
    });
    f.set("week", "3");
    f.set("used", "90");
    assert!(f.ok(&["plan"])["tasks"][0].get("explanation").is_none());
    let plan = f.ok(&["plan", "--explain"]);
    let info = &plan["tasks"][0]["explanation"];
    assert_eq!(info["provider"], "codex");
    assert_eq!(info["reason"], "provider_wait");
    assert_eq!(info["next_at"], reset);
    assert_eq!(
        info["usage_wait"],
        json!({
            "source":"saved","checked_at":checked,"limit":85,"windows":windows,
            "refresh":"shiftkiln usage --provider codex"
        })
    );
    assert!(plan["next_step"].is_null());
    assert!(f.calls().is_empty());

    f.ok(&["usage", "--provider", "codex"]);
    let plan = f.ok(&["plan", "--explain"]);
    let remaining = &plan["tasks"][0]["explanation"]["usage_wait"]["windows"];
    assert_eq!(remaining.as_array().unwrap().len(), 1);
    assert_eq!(remaining[0]["name"], "5h");
    assert!(plan["next_step"].is_null());

    f.ok(&["pause"]);
    f.set("used", "4");
    f.ok(&["usage", "--provider", "codex"]);
    let paused = f.ok(&["plan", "--explain"]);
    assert_eq!(paused["tasks"][0]["explanation"]["reason"], "paused");
    assert!(paused["next_step"].is_null());
    f.ok(&["resume"]);
    assert_eq!(f.ok(&["plan", "--explain"])["next_step"], 1);
    assert_eq!(f.calls(), "usage\nusage\n");
}

#[test]
fn explained_claude_wait_distinguishes_unknown_reset_recheck_and_blocker() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.ready("ok");
    let retry = now() + 3600;
    f.edit_state(|s| {
        s["claude"]["usage"] = json!({"windows":[{"name":"7d","used":99,"resets_at":null}]});
    });
    let plan = f.ok(&["plan", "--explain"]);
    let info = &plan["tasks"][0]["explanation"];
    assert_eq!(info["reason"], "provider_unavailable");
    assert!(info["next_at"].is_null());
    assert_eq!(
        info["usage_wait"],
        json!({
            "source":"saved","checked_at":null,"limit":85,
            "windows":[{"name":"7d","used":99,"resets_at":null}],
            "refresh":"shiftkiln usage --provider claude"
        })
    );
    f.edit_state(|s| s["claude"]["recheck"] = json!({"at":retry,"count":1}));
    let plan = f.ok(&["plan", "--explain"]);
    let info = &plan["tasks"][0]["explanation"];
    assert_eq!(info["next_at"], retry);
    assert_eq!(info["usage_wait"], json!({"source":"recheck"}));
    f.edit_state(|s| s["claude"]["blocker"] = json!("private fixture detail"));
    let plan = f.ok(&["plan", "--explain"]);
    assert!(plan["tasks"][0]["explanation"].get("usage_wait").is_none());
    assert!(!plan.to_string().contains("private fixture detail"));
    assert!(f.calls().is_empty());
}

#[test]
fn only_ready_open_work_defers_an_independent_checkout() {
    let f = Fixture::new();
    f.ready("ok");
    f.ok(&["add", "limited implementation"]);
    f.ok(&["add", "independent checkout"]);
    f.ok(&["add", "dependent checkout", "--after", "1"]);
    f.ok(&["parallel", "on"]);
    f.edit_state(|s| {
        s["tasks"][0]["phase"] = json!("check");
        s["active"] = json!({"id":1,"phase":"check","since":now(),"probing":false});
        s["tasks"][1]["phase"] = json!("implement");
        s["tasks"][2]["implementer"] = json!("claude");
        s["usage"] =
            json!({"checked_at":now(),"windows":[{"name":"5h","used":100,"resets_at":now()+7200}]});
    });
    let plan = f.ok(&["plan", "--explain"]);
    assert_eq!(plan["next_step"], 3);
    assert_eq!(plan["tasks"][1]["explanation"]["reason"], "provider_wait");
    assert_eq!(plan["tasks"][2]["explanation"]["reason"], "next");
    assert_eq!(plan["tasks"][3]["explanation"]["reason"], "dependency");

    f.edit_state(|s| s["usage"] = Value::Null);
    let plan = f.ok(&["plan", "--explain"]);
    assert_eq!(plan["next_step"], 2);
    assert_eq!(plan["tasks"][1]["explanation"]["reason"], "next");
    assert_eq!(
        plan["tasks"][2]["explanation"]["reason"],
        "finish_open_work"
    );

    f.ok(&["pause"]);
    let paused = f.ok(&["plan", "--explain"]);
    assert!(paused["next_step"].is_null());
    assert_eq!(paused["tasks"][0]["explanation"]["reason"], "running");
    assert_eq!(paused["tasks"][1]["explanation"]["reason"], "paused");
    assert!(f.calls().is_empty());
}

#[test]
fn identical_silent_exit_codes_are_not_evidence_of_the_same_failure() {
    let f = Fixture::new();
    host(&f, "exit 1");
    f.ready("ok");
    assert_eq!(f.once()["task"]["status"], "held");
    let audit = f.ok(&["audit"]);
    assert_eq!(audit["findings"][0]["reason"], "held");
    assert!(audit["history"].as_array().unwrap().is_empty());
}

#[test]
fn matching_diagnostics_require_a_real_failure_and_include_the_check_identity() {
    let f = Fixture::new();
    host(&f, "echo 'same failed test' >&2; exit 34");
    f.ready("ok");
    assert_eq!(f.once()["task"]["status"], "held");
    f.edit_state(|s| {
        let v = &mut s["tasks"][0]["verification"]["recent"];
        v[1]["tree"] = v[3]["tree"].clone();
    });
    assert_eq!(
        f.ok(&["audit"])["findings"][0]["reason"],
        "unchanged_failure"
    );
    f.edit_state(|s| {
        // Simulate a different diagnostic on the previous attempt.
        s["tasks"][0]["verification"]["recent"][1]["signature"] = json!("other");
    });
    assert_eq!(f.ok(&["audit"])["findings"][0]["reason"], "held");
    assert!(f.ok(&["audit"])["history"].as_array().unwrap().is_empty());
}

#[test]
fn review_suggestions_can_never_accept_or_change_the_guide() {
    let f = Fixture::new();
    f.ok(&["add", "fixture task", "--step", "Try one press"]);
    f.ok(&["resume"]);
    f.once();
    f.edit_state(|s| {
        s["tasks"][0]["review"] = json!("Approved\nVERIFY: Try a second press");
    });
    let row = &f.ok(&["inbox"])["items"][0];
    assert_eq!(row["review_focus"], "Try a second press");
    assert_eq!(row["human_review"], "pending");
    let proof = f.ok(&["proof", "1"]);
    assert_eq!(proof["guide"], json!(["Try one press"]));
    assert_eq!(proof["review_focus"], "Try a second press");
    f.bad(&["review", "1", "accept"]);
}
