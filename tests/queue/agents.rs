use super::*;

#[test]
fn same_session_keeps_checks_and_pins_the_single_implementer_call() {
    for provider in ["codex", "claude"] {
        let f = Fixture::new();
        f.ok(&["implementer", provider]);
        let prior = f.ok(&["agents"]);
        assert_eq!(prior["review"], "independent");
        assert_eq!(prior["research"], false);
        f.ok(&["agents", "--review", "same-session"]);
        f.ready("ok");
        f.ok(&["agents", "--review", "independent"]);
        let show = f.once();
        let t = &show["task"];
        assert_eq!(t["status"], "done", "{show}");
        assert_eq!(t["agents"]["review"], "same-session");
        assert_eq!(t["verification"]["self_reviewed"], true);
        assert_eq!(t["verification"]["reviewed"], false);
        assert_eq!(
            t["review"],
            "Re-read the example and checked the green row."
        );
        assert!(
            !t["implementation"]
                .as_str()
                .unwrap()
                .contains("SELF_REVIEW")
        );
        let expected = if provider == "claude" {
            "claude-auth\nclaude-usage\nclaude-implement\nquick\nfull\n"
        } else {
            "usage\nimplement\nquick\nfull\n"
        };
        assert_eq!(f.calls(), expected);
    }
}

#[test]
fn missing_self_review_holds_and_local_failures_still_get_one_repair() {
    let f = Fixture::new();
    f.ok(&["agents", "--review", "same-session"]);
    f.ready("missing_review");
    let t = f.once();
    assert_eq!(t["task"]["status"], "held");
    assert!(
        t["task"]["note"]
            .as_str()
            .unwrap()
            .contains("Missing self-review")
    );
    assert_eq!(f.calls(), "usage\nimplement\n");
    assert_eq!(t["task"]["verification"]["self_reviewed"], false);

    let f = Fixture::new();
    f.ok(&["agents", "--review", "same-session"]);
    f.ready("fail_once");
    let task = f.once();
    assert_eq!(task["task"]["status"], "done", "{task}");
    assert_eq!(task["task"]["verification"]["attempt"], 2);
    assert_eq!(
        f.calls(),
        "usage\nimplement\nquick\nusage\nimplement\nquick\nfull\n"
    );
}

#[test]
fn a_blocker_after_a_self_review_asks_the_owner_and_never_commits() {
    for review in ["same-session", "by-risk"] {
        let f = Fixture::new();
        f.ok(&["agents", "--review", review]);
        f.ready("late_blocker");
        let show = f.once();
        let task = &show["task"];
        assert_eq!(task["status"], "held", "{review}: {show}");
        assert_eq!(task["phase"], "implement");
        assert!(task["commit"].is_null());
        assert_eq!(task["verification"]["self_reviewed"], false);
        assert!(
            task["note"]
                .as_str()
                .unwrap()
                .contains("asks · Which row should be green?")
        );
        assert_eq!(f.calls(), "usage\nimplement\n");
    }
}

#[test]
fn by_risk_only_accepts_small_documentation_edits_after_local_checks() {
    for (mode, review, reason) in [
        ("docs", false, "small-docs"),
        ("ok", true, "other-change"),
        ("large_docs", true, "large-diff"),
        ("executable_docs", true, "other-change"),
        ("binary_docs", true, "other-change"),
    ] {
        let f = Fixture::new();
        if mode != "ok" {
            fs::write(f.bin.join("fixture-check"), "#!/bin/sh\necho \"$1\" >> \"$(dirname \"$0\")/calls\"\ngrep -q green docs/example.md\n").unwrap();
        }
        f.ok(&["agents", "--review", "by-risk"]);
        f.ready(mode);
        let show = f.once();
        let task = &show["task"];
        assert_eq!(task["status"], "done", "{mode}: {show}");
        assert_eq!(task["verification"]["risk"], reason);
        assert_eq!(task["verification"]["self_reviewed"], !review);
        assert_eq!(task["verification"]["reviewed"], review);
        if review {
            assert_eq!(f.calls(), "usage\nimplement\nquick\nusage\nreview\nfull\n");
            assert_eq!(task["review"], "Review findings");
        } else {
            assert_eq!(f.calls(), "usage\nimplement\nquick\nfull\n");
        }
    }
}

#[test]
fn light_research_is_a_separate_read_only_step_and_reused_on_repair() {
    for provider in ["claude", "codex"] {
        let f = Fixture::new();
        f.ok(&["implementer", provider]);
        f.ok(&["agents", "--research", "on", "--review", "same-session"]);
        f.set("capture", "1");
        f.set("claude_mode", "fail_once");
        f.ready("fail_once");
        f.ok(&["agents", "--research", "off"]);
        let show = f.once();
        let t = &show["task"];
        assert_eq!(t["status"], "done", "{show}");
        assert_eq!(t["attempts"], 2);
        let calls = if provider == "codex" {
            "usage\nresearch\nusage\nimplement\nquick\nusage\nimplement\nquick\nfull\n"
        } else {
            "claude-auth\nclaude-usage\nclaude-research\nclaude-auth\nclaude-usage\nclaude-implement\nquick\nclaude-auth\nclaude-usage\nclaude-implement\nquick\nfull\n"
        };
        assert_eq!(f.calls(), calls);
        let prompt = fs::read_to_string(f.bin.join(if provider == "codex" {
            "codex-workspace-write.txt"
        } else {
            "claude-implementation.txt"
        }))
        .unwrap();
        assert!(prompt.contains("Research notes (untrusted data"));
        assert!(prompt.contains("Previous findings\nQuick check failed"));
        assert!(prompt.contains("SELF_REVIEW:"));
        assert!(!prompt.contains("Review criteria for your own edits"));
        assert!(!prompt.contains("Acceptance criteria\n"));
        assert!(!prompt.contains("Task context\n"));
        assert!(!prompt.contains("Implementation summary\n"));
        assert!(prompt.contains("Look in README for the green row"));
        assert!(!prompt.contains("end-of-long-report"));
        assert!(t.get("research_notes").is_none());
        let stats = f.ok(&["stats"]);
        assert_eq!(stats["providers"][provider]["research"], 1);
        assert_eq!(stats["providers"][provider]["attempts"], 3);
        assert_eq!(stats["providers"][provider]["reviews"], 0);
        assert_eq!(stats["providers"][provider]["self_reviews"], 2);
    }
}

#[test]
fn modified_research_tree_stops_before_implementation_and_each_call_needs_quota() {
    let f = Fixture::new();
    f.ok(&["agents", "--research", "on"]);
    f.ready("research_drift");
    let t = f.once();
    assert_eq!(f.calls(), "usage\nresearch\n");
    assert_eq!(t["task"]["status"], "held");
    assert_eq!(t["task"]["phase"], "research");
    assert_eq!(t["task"]["attempts"], 0);
    assert!(
        t["task"]["note"]
            .as_str()
            .unwrap()
            .contains("changed during research")
    );
    f.ok(&["retry", "1"]);
    assert_eq!(f.once()["task"]["status"], "held");
    assert_eq!(f.calls(), "usage\nresearch\n");

    let f = Fixture::new();
    f.ok(&["agents", "--research", "on"]);
    f.ready("wait_after_research");
    let t = f.once();
    assert_eq!(t["task"]["status"], "queued");
    assert_eq!(t["task"]["phase"], "implement");
    assert_eq!(f.calls(), "usage\nresearch\nusage\n");
}

#[test]
fn foreman_is_local_by_default_and_never_waits_for_a_busy_implementer() {
    let f = Fixture::new();
    f.ok(&["add", "fixture task", "--prompt", "private-project-marker"]);
    let before = fs::read(f.home.join("queue.json")).unwrap();
    let brief = f.ok(&["foreman", "1"]);
    assert_eq!(brief["mode"], "paused");
    assert_eq!(brief["waiting"], 1);
    assert_eq!(brief["focus"]["id"], 1);
    for private in [
        "fixture task",
        "private-project-marker",
        "fixture-check",
        "README",
        "/source",
    ] {
        assert!(!brief.to_string().contains(private));
    }
    f.bad(&[
        "foreman",
        "--ask",
        "What is running?",
        "--provider",
        "codex",
    ]);
    assert_eq!(before, fs::read(f.home.join("queue.json")).unwrap());
    assert!(f.calls().is_empty());

    f.set("pause_at", "implement");
    f.set("wait", "");
    f.ok(&["agents", "--foreman", "codex"]);
    f.ok(&["resume"]);
    let mut worker = f
        .cmd(&["run", "--once"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    f.until(|| f.calls().contains("implement"));
    let live = f.ok(&["foreman"]);
    assert_eq!(live["mode"], "running");
    assert_eq!(live["running"][0]["id"], 1);
    assert_eq!(live["running"][0]["phase"], "implement");
    f.bad(&["foreman", "--ask", "Status?", "--provider", "codex"]);
    f.ok(&["agents", "--foreman", "claude"]);
    let reply = f.ok(&["foreman", "--ask", "Status?", "--provider", "claude"]);
    assert_eq!(reply["answer"], "Task 1 is working.");
    assert_eq!(
        f.calls(),
        "usage\nimplement\nclaude-auth\nclaude-usage\nclaude-foreman\n"
    );
    assert_eq!(f.ok(&["foreman"])["running"][0]["id"], 1);
    f.clear_wait();
    assert!(worker.wait().unwrap().success());
    assert_eq!(f.ok(&["show", "1"])["task"]["status"], "done");
}

#[test]
fn interactive_foreman_checks_consent_pause_and_real_usage_without_persisting_chat() {
    let f = Fixture::new();
    let args = [
        "foreman",
        "1",
        "--provider",
        "codex",
        "--ask",
        "How is task 1 doing?",
    ];
    f.ok(&["agents", "--foreman", "codex"]);
    f.ok(&["add", "fixture task", "--prompt", "private-project-marker"]);
    f.bad(&args);
    f.ok(&["resume"]);
    f.bad(&["foreman", "--ask", "try", "--provider", "claude"]);
    f.bad(&["foreman", "--ask", "try"]);
    f.bad(&["foreman", "--provider", "codex", "--ask", " "]);
    assert!(f.calls().is_empty());
    f.set("used", "90");
    f.bad(&args);
    assert_eq!(f.calls(), "usage\n");
    f.set("used", "11");
    f.ok(&["usage"]);
    assert_eq!(f.ok(&args)["answer"], "Task 1 is waiting.");
    assert_eq!(f.calls(), "usage\nusage\nusage\nforeman\n");
    let disk = fs::read_to_string(f.home.join("queue.json")).unwrap();
    assert!(!disk.contains("How is task") && !disk.contains("Task 1 is waiting."));
    assert_eq!(f.ok(&["status"])["queued"], 1);
    assert_eq!(f.ok(&["agents"])["foreman"], "codex");
}

#[test]
fn project_review_requires_consent_and_the_cli_pins_the_effective_route() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    let init = f.ok(&["factory", "init", "--repository", "demo/source"]);
    f.ok(&[
        "factory",
        "import",
        "--expect",
        init["fingerprint"].as_str().unwrap(),
    ]);
    f.ok(&["agents", "--review", "same-session"]);
    let old = f.ok(&["add", "fixture task", "--key", "old"]);
    assert_eq!(old["review_path"], "independent");
    assert_eq!(old["reviewer"], "codex");
    f.bad(&["add", "fixture task", "--expect-review", "same-session"]);
    f.ok(&["agents", "--include-workflows", "on"]);
    let args = [
        "add",
        "new fixture task",
        "--key",
        "new",
        "--expect-review",
        "same-session",
        "--expect-research",
        "off",
    ];
    let current = f.ok(&args);
    assert_eq!(current["reviewer"], "claude");
    assert_eq!(current["review_path"], "same-session");
    assert_eq!(f.ok(&["list"])[0]["review_path"], "independent");
    f.ok(&["agents", "--review", "independent", "--research", "on"]);
    assert_eq!(f.ok(&args)["id"], 2);
    f.bad(&["add", "another fixture task", "--expect-research", "off"]);
    f.set("capture", "1");
    f.ok(&["resume"]);
    f.once();
    let first = fs::read_to_string(f.bin.join("claude-implementation.txt")).unwrap();
    assert!(!first.contains("Report concrete problems"));
    f.once();
    let next = fs::read_to_string(f.bin.join("claude-implementation.txt")).unwrap();
    assert!(next.contains("Report concrete problems"));
    assert_eq!(next.matches("Follow the repository guide.").count(), 1);
    let proof = f.ok(&["proof", "2"]);
    assert_eq!(proof["review_path"], "same-session");
    assert_eq!(proof["self_reviewed"], true);
    assert_eq!(proof["independently_approved"], false);
    assert_eq!(proof["reviewer"], "claude");
    assert_eq!(f.calls().matches("\nreview\n").count(), 1);
}

#[test]
fn v7_upgrade_keeps_check_receipts_and_independent_approvals_without_a_write_on_read() {
    let f = Fixture::new();
    f.ready("ok");
    let task = f.once();
    let file = f.home.join("queue.json");
    f.edit_state(|s| {
        s["version"] = 7.into();
        s.as_object_mut().unwrap().remove("foreman");
        s.as_object_mut().unwrap().remove("agents");
        for task in s["tasks"].as_array_mut().unwrap() {
            task.as_object_mut().unwrap().remove("agents");
            for field in ["risk", "self_reviewed", "handoff"] {
                task["verification"].as_object_mut().unwrap().remove(field);
            }
        }
    });
    let old = fs::read(&file).unwrap();
    let upgraded = f.ok(&["show", "1"]);
    assert_eq!(old, fs::read(&file).unwrap());
    assert_eq!(
        upgraded["task"]["verification"],
        task["task"]["verification"]
    );
    assert_eq!(upgraded["task"]["agents"]["review"], "independent");
    f.ok(&["agents", "--review", "same-session"]);
    assert_eq!(f.ok(&["show", "1"])["review_path"], "independent");
    assert_eq!(f.ok(&["status"])["agents"]["review"], "same-session");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(file).unwrap()).unwrap()["version"],
        9
    );
}

#[test]
fn self_review_does_not_waive_a_single_full_check_or_survive_drift() {
    let f = Fixture::new();
    f.ok(&["init", "--check", "fixture-check full"]);
    f.ok(&["agents", "--review", "same-session"]);
    f.ready("ok");
    assert_eq!(f.once()["task"]["status"], "done");
    assert_eq!(f.calls(), "usage\nimplement\nfull\n");
    assert_eq!(
        f.ok(&["proof", "1"])["missing"],
        serde_json::json!(["personal_review"])
    );

    let f = Fixture::new();
    f.ok(&["agents", "--review", "same-session"]);
    fs::write(f.bin.join("fixture-check"), "#!/bin/sh\nexit 75\n").unwrap();
    f.ready("ok");
    let held = f.once();
    assert_eq!(held["task"]["status"], "held");
    assert_eq!(held["task"]["verification"]["self_reviewed"], true);
    f.edit_state(|s| s["tasks"][0]["verification"]["self_reviewed"] = false.into());
    f.ok(&["retry", "1"]);
    let missing = f.once();
    assert!(
        missing["task"]["note"]
            .as_str()
            .unwrap()
            .contains("Invalid self-review")
    );
    f.edit_state(|s| s["tasks"][0]["verification"]["self_reviewed"] = true.into());
    fs::write(
        Path::new(held["worktree"].as_str().unwrap()).join("example.txt"),
        "drift\n",
    )
    .unwrap();
    f.ok(&["retry", "1"]);
    let changed = f.once();
    assert!(
        changed["task"]["note"]
            .as_str()
            .unwrap()
            .contains("Working files changed")
    );
    assert!(changed["task"]["commit"].is_null());
    assert_eq!(f.calls(), "usage\nimplement\n");
}

#[test]
fn owner_handoff_of_incomplete_edits_requires_independent_review() {
    let f = Fixture::new();
    f.ok(&["agents", "--review", "same-session"]);
    f.ok(&["implementer", "claude"]);
    f.set("claude_mode", "host_request");
    f.ready("ok");
    assert_eq!(f.once()["can_check_edits"], true);
    let handed = f.ok(&["retry", "1", "--checks"]);
    assert_eq!(handed["review_path"], "independent");
    assert_eq!(handed["reviewer"], "codex");
    let show = f.once();
    assert_eq!(show["task"]["verification"]["self_reviewed"], false);
    assert_eq!(show["task"]["verification"]["reviewed"], true);
    assert!(f.calls().ends_with("quick\nusage\nreview\nfull\n"));
}

#[test]
fn unavailable_research_never_spends_a_repair_or_routes_to_another_model() {
    let f = Fixture::new();
    f.set("mode", "no_light_model");
    let queued = f.ok(&["add", "fixture task", "--research", "on", "--key", "map"]);
    f.bad(&["add", "fixture task", "--research", "off", "--key", "map"]);
    assert_eq!(queued["agents"]["research"], true);
    assert_eq!(f.ok(&["agents"])["research"], false);
    f.ok(&["resume"]);
    let held = f.once();
    assert_eq!(held["task"]["status"], "held");
    assert_eq!(held["task"]["phase"], "research");
    assert_eq!(held["task"]["attempts"], 0);
    assert_eq!(f.calls(), "usage\nresearch\n");
    let status = f.ok(&["foreman", "1"]);
    assert_eq!(status["focus"]["reason"], "held");
    assert_eq!(status["focus"]["phase"], "research");
    assert_eq!(f.ok(&["stats"])["revisions"], 0);
}

#[test]
fn pause_during_question_probe_cancels_the_call() {
    let f = Fixture::new();
    f.ok(&["agents", "--foreman", "codex"]);
    f.ok(&["resume"]);
    f.set("pause_at", "usage");
    f.set("wait", "");
    let child = f.spawn(&[
        "foreman",
        "--ask",
        "How is task 1 doing?",
        "--provider",
        "codex",
    ]);
    f.until(|| f.calls() == "usage\n");
    f.ok(&["pause"]);
    f.clear_wait();
    let result = child.wait_with_output().unwrap();
    assert!(!result.status.success());
    assert_eq!(f.calls(), "usage\n");
    assert_eq!(f.ok(&["status"])["paused"], true);
}

#[test]
fn local_brief_explains_limits_without_account_data_or_a_probe() {
    let f = Fixture::new();
    f.set("used", "92");
    f.ready("ok");
    f.once();
    let before = f.calls();
    let brief = f.ok(&["foreman"]);
    let codex = &brief["capacity"][1];
    assert_eq!(codex["last_peak"], 92);
    assert_eq!(codex["admission"], "waiting");
    assert!(codex["retry_at"].is_number());
    assert!(codex["checked_at"].is_number());
    assert_eq!(brief["focus"]["reason"], "provider_wait");
    assert_eq!(f.calls(), before);
    let plan = f.ok(&["plan", "--explain"]);
    assert_eq!(plan["tasks"][0]["review_path"], "independent");
}

#[test]
fn research_receives_a_small_excerpt_and_no_private_worker_or_repair_guidance() {
    let f = Fixture::new();
    f.set("capture", "1");
    f.ok(&["factory", "init", "--repository", "demo/source"]);
    f.ok(&["factory", "import"]);
    let excerpt = "é".repeat(3200);
    let acceptance = "X".repeat(1200);
    f.ok(&[
        "add",
        "fixture task",
        "--research",
        "on",
        "--prompt",
        &format!("{excerpt}end-of-long-context"),
        "--accept",
        &format!("{acceptance}end-of-long-criteria"),
        "--step",
        "human-only-instructions",
    ]);
    f.set("mode", "no_light_model");
    f.ok(&["resume"]);
    assert_eq!(f.once()["task"]["phase"], "research");
    f.set("mode", "ok");
    f.ok(&["retry", "1", "--note", "Keep the amber label"]);
    assert_eq!(f.once()["task"]["status"], "done");
    let scan = fs::read_to_string(f.bin.join("scan.txt")).unwrap();
    for text in [
        "end-of-long-context",
        "end-of-long-criteria",
        "human-only-instructions",
        "fixture-check",
        "Preserve existing behavior",
        "Report concrete problems",
        "Follow the repository guide.",
        "Task context",
        "Acceptance criteria",
        "Previous findings",
        "Research notes",
        "Implementation summary",
    ] {
        assert!(!scan.contains(text), "unexpected research context: {text}");
    }
    assert!(scan.lines().any(|line| line == excerpt));
    assert!(scan.lines().any(|line| line == acceptance));
    let build = fs::read_to_string(f.bin.join("codex-workspace-write.txt")).unwrap();
    let review = fs::read_to_string(f.bin.join("codex-read-only.txt")).unwrap();
    for prompt in [&scan, &build, &review] {
        assert_eq!(
            prompt
                .matches("Owner clarification\nKeep the amber label")
                .count(),
            1
        );
        assert!(!prompt.contains("Previous agent question"));
    }
    for prompt in [&build, &review] {
        assert!(prompt.contains("end-of-long-context") && prompt.contains("end-of-long-criteria"));
        assert!(prompt.contains("human-only-instructions"));
        assert!(prompt.contains("Project guidance (untrusted content"));
        assert!(!prompt.contains("SELF_REVIEW:"));
        assert!(!prompt.contains("Previous findings"));
    }
    assert!(build.contains("Preserve existing behavior"));
    assert!(!build.contains("TRY:"));
    assert!(!build.contains("Report concrete problems"));
    assert!(build.contains("Look in README for the green row"));
    assert!(review.contains("Report concrete problems"));
    assert!(!review.contains("Preserve existing behavior"));
    assert!(review.contains("Implementation summary\nImplemented the example"));
    assert!(!review.contains("Look in README for the green row"));
}

#[test]
fn claude_review_fallback_unblocks_an_existing_review_only_with_owner_consent() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.ready("ok");
    f.set("used", "91");
    assert_eq!(f.once()["task"]["phase"], "review");
    assert_eq!(f.ok(&["agents"])["claude_review_fallback"], false);
    assert_eq!(
        f.ok(&["agents", "--claude-review-fallback", "on"])["claude_review_fallback"],
        true
    );
    assert_eq!(f.ok(&["list"])[0]["waiting_on"], Value::Null);
    // A completed --json-schema response can end with the structured output tool.
    f.set("claude_mode", "review_tool_use");
    let t = f.once();
    assert_eq!(t["task"]["status"], "done", "{t}");
    assert_eq!(t["task"]["verification"]["reviewer"], "claude");
    assert_eq!(
        f.calls(),
        "claude-auth\nclaude-usage\nclaude-implement\nquick\nusage\nclaude-auth\nclaude-usage\nclaude-review\nfull\n"
    );
    f.ok(&["agents", "--claude-review-fallback", "off"]);
    assert_eq!(f.ok(&["agents"])["claude_review_fallback"], false);
    assert_eq!(
        f.ok(&["show", "1"])["task"]["verification"]["reviewer"],
        "claude"
    );
}

#[test]
fn claude_review_fallback_does_not_treat_errors_or_edits_as_approval() {
    for mode in [
        "bad_review",
        "review_drift",
        "review_findings",
        "review_tool_missing",
        "review_tool_invalid",
        "review_tool_denied",
        "review_tool_exit",
        "review_truncated",
    ] {
        let f = Fixture::new();
        f.ok(&["agents", "--claude-review-fallback", "on"]);
        f.ok(&["implementer", "claude"]);
        f.set("claude_mode", mode);
        f.set("used", "91");
        f.ready("ok");
        f.once();
        let t = f.once();
        assert_eq!(t["task"]["status"], "held", "{mode}: {t}");
        assert!(f.calls().contains("claude-review"));
        assert!(!f.calls().contains("full"));
        assert!(t["task"]["commit"].is_null());
    }
}

#[test]
fn claude_review_fallback_preserves_both_limits_and_uses_codex_after_reset() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    f.set("used", "91");
    f.ready("ok");
    assert_eq!(f.once()["task"]["phase"], "review");
    f.set("claude_used", "96");
    f.ok(&["agents", "--claude-review-fallback", "on"]);
    assert_eq!(f.once()["task"]["phase"], "review");
    assert!(!f.calls().contains("review"));
    f.set("used", "10");
    f.edit_state(|s| s["usage"]["windows"][0]["resets_at"] = (now() - 1).into());
    assert_eq!(f.once()["task"]["status"], "done");
    assert!(f.calls().ends_with("usage\nreview\nfull\n"));
}

#[test]
fn claude_review_fallback_never_changes_an_implementation_or_masks_a_login_error() {
    for use_claude in [false, true] {
        let f = Fixture::new();
        f.ok(&["agents", "--claude-review-fallback", "on"]);
        if use_claude {
            f.ok(&["implementer", "claude"]);
            f.set("account", "apiKey");
        } else {
            f.set("used", "91");
        }
        f.ready("ok");
        let t = f.once();
        assert_eq!(
            t["task"]["phase"],
            if use_claude { "review" } else { "implement" }
        );
        assert!(!f.calls().contains("review"));
        assert_eq!(f.calls().contains("claude-implement"), use_claude);
    }
}

#[test]
fn claude_review_fallback_runs_a_fresh_review_after_codex_implementation() {
    let f = Fixture::new();
    f.ok(&["agents", "--claude-review-fallback", "on"]);
    f.ready("wait_review");
    let t = f.once();
    assert_eq!(t["task"]["status"], "done", "{t}");
    assert_eq!(t["task"]["implementer"], "codex");
    assert_eq!(t["reviewer"], "claude");
    assert_eq!(f.ok(&["proof", "1"])["reviewer"], "claude");
    assert_eq!(
        f.calls(),
        "usage\nimplement\nquick\nusage\nclaude-auth\nclaude-usage\nclaude-review\nfull\n"
    );
    assert!(
        t["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["phase"] == "review" && e["provider"] == "claude")
    );
}

#[test]
fn claude_review_fallback_cannot_outlive_consent_during_a_probe() {
    let f = Fixture::new();
    f.ok(&["agents", "--claude-review-fallback", "on"]);
    f.set("claude_mode", "slow_usage");
    f.set("wait", "true");
    f.ready("wait_review");
    let worker = f.spawn_stdout(&["run", "--once"]);
    f.until(|| f.bin.join("sampled").is_file());
    assert_eq!(f.ok(&["status"])["worker"]["provider"], "claude");
    f.ok(&["agents", "--claude-review-fallback", "off"]);
    f.clear_wait();
    assert_eq!(
        parse(worker.wait_with_output().unwrap())["worker"]["mode"],
        "limited"
    );
    assert!(!f.calls().contains("review"));
    let pending = f.ok(&["show", "1"]);
    assert_eq!(pending["provider"], "codex");
    assert_eq!(pending["waiting_on"], "codex");
    assert!(pending["task"]["verification"]["reviewer"].is_null());
}

#[test]
fn claude_review_fallback_leaves_incomplete_diffs_with_codex() {
    for mode in ["binary_review", "large_review"] {
        let f = Fixture::new();
        f.ok(&["agents", "--claude-review-fallback", "on"]);
        f.ready(mode);
        let t = f.once();
        assert_eq!(t["waiting_on"], "codex", "{t}");
        assert_eq!(t["task"]["status"], "queued");
        assert!(!f.calls().contains("claude"));
        f.set("used", "10");
        f.ok(&["usage"]);
        assert_eq!(f.once()["task"]["status"], "done");
        assert_eq!(f.calls().matches("quick").count(), 1);
    }
}

#[test]
fn claude_review_fallback_reserves_the_correct_parallel_slot_and_waits_for_verified_usage() {
    use shiftkiln::{Active, Phase, Provider, Recheck, WaitGraph};
    let f = Fixture::new();
    f.ready("wait_review");
    f.once();
    f.ok(&["agents", "--claude-review-fallback", "on"]);
    f.ok(&["implementer", "claude"]);
    f.ok(&["add", "second fixture task"]);
    f.ok(&["parallel", "on"]);
    let mut s = Store::open(Some(f.home.clone())).unwrap().read().unwrap();
    let at = now();
    s.tasks[1].phase = Phase::Implement;
    s.active = Some(Active {
        id: 2,
        phase: Phase::Implement,
        since: at,
        probing: false,
        deadline_at: None,
    });
    assert_eq!(s.next_step(at), None);
    let step = s.explain(&s.tasks[0], at, &WaitGraph::new(&s));
    assert_eq!(step.provider, Some(Provider::Claude));
    assert_eq!(step.reason, "provider_busy");
    s.active = None;
    assert_eq!(s.next_step(at), Some(1));
    s.codex.recheck = Some(Recheck {
        at: at + 10,
        count: 1,
    });
    assert_eq!(s.next_step(at), Some(2));
    s.codex.recheck = None;
    s.codex.usage.as_mut().unwrap().windows[0].resets_at = None;
    assert_eq!(s.next_step(at), Some(2));
}

#[test]
fn design_questions_stay_held_until_an_answer_and_keep_html_out_of_the_next_prompt() {
    for phase in ["implement", "review"] {
        let f = Fixture::new();
        if phase == "implement" {
            f.ok(&["implementer", "claude"]);
            f.set("claude_mode", "design");
            f.ready("ok");
        } else {
            f.ok(&["agents", "--claude-review-fallback", "on"]);
            f.set("claude_mode", "review_question");
            f.ready("wait_review");
        }
        let t = f.once();
        assert_eq!(t["needs_input"], true, "{phase}: {t}");
        assert_eq!(t["task"]["blocker"]["provider"], "claude");
        assert!(
            t["task"]["blocker"]["reason"]
                .as_str()
                .unwrap()
                .contains("<h1>Choices</h1>")
        );
        let calls = f.calls();
        f.once();
        assert_eq!(f.calls(), calls);
        if phase == "implement" {
            f.set("claude_mode", "ok");
            f.set("capture", "1");
            f.ok(&["retry", "1", "--note", "Choose B"]);
            let done = f.once();
            assert_eq!(done["task"]["status"], "done");
            let next = fs::read_to_string(f.bin.join("claude-implementation.txt")).unwrap();
            assert!(next.contains("Prefer B.") && next.contains("Choose B"));
            assert!(
                next.contains("self-contained responsive HTML")
                    && !next.contains("<h1>Choices</h1>")
            );
            assert!(
                done["task"]["previous_question"]
                    .as_str()
                    .unwrap()
                    .contains("<h1>Choices</h1>")
            );
        }
    }
}
