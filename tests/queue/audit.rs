use super::*;
use serde_json::json;

fn audit(f: &Fixture) -> Vec<Value> {
    audit_outputs(f).0
}

fn audit_outputs(f: &Fixture) -> (Vec<Value>, String) {
    let path = f.home.join("queue.json");
    let before = fs::read(&path).unwrap();
    let calls = f.calls();
    let output = f.cmd(&["audit"]).output().unwrap();
    assert!(output.stderr.is_empty());
    let report = parse(output);
    let plain = Command::new(env!("CARGO_BIN_EXE_shiftkiln"))
        .env("SHIFTKILN_HOME", &f.home)
        .arg("audit")
        .output()
        .unwrap();
    assert!(plain.status.success() && plain.stderr.is_empty());
    let text = String::from_utf8(plain.stdout).unwrap();
    for output in [&text, &report.to_string()] {
        for private in [
            "PRIVATE",
            "prompt-canary",
            "log-canary",
            "question-canary",
            f.repo.to_str().unwrap(),
            f.home.to_str().unwrap(),
            "retry",
        ] {
            assert!(!output.contains(private), "{output}");
        }
    }
    assert_eq!(before, fs::read(path).unwrap());
    assert_eq!(calls, f.calls());
    let rows = report["findings"].as_array().unwrap();
    for row in rows {
        assert!(text.contains(row["reason"].as_str().unwrap()));
        for id in ["task", "related"]
            .into_iter()
            .filter_map(|key| row[key].as_u64())
        {
            assert!(text.contains(&format!("#{id}")));
        }
    }
    (rows.clone(), text)
}

#[test]
fn audit_explains_holds_and_dependencies_without_disclosing_contents() {
    let f = Fixture::new();
    assert_eq!(audit(&f)[0]["class"], "idle");
    f.ok(&["add", "PRIVATE title", "--prompt", "PRIVATE prompt"]);
    f.ok(&["add", "PRIVATE dependent", "--after", "1"]);
    f.edit_state(|s| {
        s["tasks"][0]["status"] = "held".into();
        s["tasks"][0]["note"] = "PRIVATE failure".into();
        s["tasks"][0]["human"]["draft"] =
            json!({"step":0,"note":"PRIVATE draft","implementer":"codex"});
    });
    let rows = audit(&f);
    assert_eq!(rows[0]["reason"], "held");
    assert_eq!(rows[1]["reason"], "dependency");
    assert_eq!(rows[1]["related"], 1);
    assert!(rows.iter().all(|r| r["class"] == "wait"));
    f.edit_state(|s| s["tasks"][0]["status"] = "done".into());
    assert_eq!(audit(&f)[0]["reason"], "done_without_commit");
}

#[test]
fn audit_distinguishes_pending_join_from_missing_parent_commit() {
    let f = Fixture::new();
    f.ok(&["factory", "init", "--repository", "demo/source"]);
    f.ok(&["factory", "import"]);
    f.ok(&["add", "left", "--prompt", "prompt-canary"]);
    f.ok(&["add", "right"]);
    f.ok(&["add", "join", "--after", "1", "--after", "2"]);
    f.ok(&["pause"]);
    let log = f.home.join("checks/1/1-check.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, "log-canary").unwrap();
    let left = "a".repeat(40);
    let right = "b".repeat(40);
    f.edit_state(|s| {
        for (i, sha) in [&left, &right].into_iter().enumerate() {
            let parent = &mut s["tasks"][i];
            parent["attempts"] = 1.into();
            parent["phase"] = "commit".into();
            parent["status"] = "done".into();
            parent["commit"] = json!(sha);
        }
        s["tasks"][0]["factory"]["route"]["gate"] = "Try the change".into();
        s["tasks"][0]["previous_question"] = "question-canary".into();
    });
    let check_wait = |reason: &str, related: Value, line: &str| {
        let (rows, text) = audit_outputs(&f);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["class"], "wait");
        assert_eq!(rows[0]["task"], 3);
        assert_eq!(rows[0]["reason"], reason);
        assert_eq!(rows[0]["related"], related);
        assert_eq!(
            text.trim(),
            format!("{line} · No further inspection needed")
        );
    };
    check_wait(
        "approval",
        json!(1),
        "wait · approval · #3 Prepare · related #1 Commit",
    );
    f.edit_state(|s| s["tasks"][0]["human"]["accepted_at"] = 1.into());
    check_wait(
        "integration",
        json!(3),
        "wait · integration · #3 Prepare · related #3 Prepare",
    );
    f.edit_state(|s| {
        s["tasks"][2]["source_commit"] = "c".repeat(40).into();
        s["tasks"][2]["integrated_commits"] = json!([left, right]);
    });
    check_wait("paused", Value::Null, "wait · paused · #3 Prepare");

    f.edit_state(|s| s["tasks"][0]["commit"] = Value::Null);
    let (rows, text) = audit_outputs(&f);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["class"], "anomaly");
    assert_eq!(rows[0]["reason"], "done_without_commit");
    assert_eq!(rows[0]["task"], 1);
    let hint = "Ask the owner to verify the finished task’s commit";
    assert_eq!(rows[0]["next"], hint);
    assert_eq!(rows[1]["class"], "wait");
    assert_eq!(rows[1]["task"], 3);
    assert_eq!(rows[1]["reason"], "dependency");
    assert_eq!(rows[1]["related"], 1);
    assert_eq!(
        text.trim(),
        format!(
            "anomaly · done_without_commit · #1 Commit · {hint}\n\
        wait · dependency · #3 Prepare · related #1 Commit · No further inspection needed"
        )
    );
    assert_eq!(audit_outputs(&f), (rows, text));
    assert_eq!(fs::read_to_string(log).unwrap(), "log-canary");
}

fn claims(f: &Fixture, first: &str, second: &str) {
    f.edit_state(|s| {
        s["parallel"] = true.into();
        for (i, (key, phase)) in [("active", first), ("second", second)]
            .into_iter()
            .enumerate()
        {
            s["tasks"][i]["phase"] = phase.into();
            s[key] = json!({"id":i+1,"phase":phase,"since":1,"probing":false});
        }
    });
}

#[test]
fn audit_separates_recovery_drain_and_exclusive_resources() {
    let f = Fixture::new();
    for title in ["PRIVATE first", "PRIVATE second", "PRIVATE third"] {
        f.ok(&["add", title]);
    }
    f.ok(&["resume"]);
    assert_eq!(audit(&f)[0]["reason"], "worker_offline");
    claims(&f, "check", "implement");
    f.edit_state(|s| s["second"]["deadline_at"] = 2.into());
    let rows = audit(&f);
    assert_eq!(rows[0]["class"], "recovery");
    assert_eq!(rows[1]["reason"], "offline_claim");
    let lease = fs::File::create(f.home.join("worker.lock")).unwrap();
    lease.try_lock().unwrap();
    let rows = audit(&f);
    assert_eq!(rows[0]["reason"], "running");
    assert_eq!(rows[1]["reason"], "deadline_cleanup");
    assert_eq!(rows[2]["reason"], "resource_busy");
    f.edit_state(|s| {
        s["second"]["probing"] = true.into();
        s["second"]["deadline_at"] = Value::Null;
    });
    assert_eq!(audit(&f)[1]["reason"], "usage_probe");
    f.ok(&["pause"]);
    f.edit_state(|s| s["parallel"] = false.into());
    let rows = audit(&f);
    assert!(rows[..2].iter().all(|r| r["reason"] == "draining"));
    assert_eq!(rows[2]["reason"], "paused");
    claims(&f, "prepare", "implement");
    let rows = audit(&f);
    assert!(rows[..2].iter().all(|r| r["reason"] == "draining"));
    for (a, b, reason) in [
        ("check", "quick_check", "check_conflict"),
        ("prepare", "commit", "git_conflict"),
        ("implement", "review", "provider_conflict"),
    ] {
        claims(&f, a, b);
        let rows = audit(&f);
        let conflicts: Vec<_> = rows.iter().filter(|r| r["class"] == "anomaly").collect();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0]["reason"], reason);
        assert_eq!(conflicts[0]["task"], 1);
        assert_eq!(conflicts[0]["related"], 2);
        assert_eq!(conflicts[0]["phase"], a);
        assert_eq!(conflicts[0]["related_phase"], b);
    }
    f.edit_state(|s| {
        s["tasks"][0]["status"] = "cancelled".into();
        s["second"]["phase"] = "prepare".into();
    });
    let rows = audit(&f);
    assert_eq!(rows[0]["reason"], "claim_not_queued");
    assert_eq!(rows[1]["reason"], "claim_phase_mismatch");
    f.edit_state(|s| s["active"]["id"] = 999.into());
    assert_eq!(audit(&f)[0]["reason"], "missing_task");
}

#[test]
fn audit_ready_and_provider_wait_are_normal() {
    let f = Fixture::new();
    f.ready("ok");
    let lease = fs::File::create(f.home.join("worker.lock")).unwrap();
    lease.try_lock().unwrap();
    assert_eq!(audit(&f)[0]["reason"], "ready");
    f.edit_state(|s| s["blocker"] = "PRIVATE provider error".into());
    assert_eq!(audit(&f)[0]["reason"], "provider_wait");
    let window = if jiff::Zoned::now().hour() < 12 {
        "18:00-18:01"
    } else {
        "06:00-06:01"
    };
    f.edit_state(|s| {
        s["blocker"] = Value::Null;
        s["schedule"] =
            serde_json::to_value(window.parse::<shiftkiln::Schedule>().unwrap()).unwrap();
    });
    assert_eq!(audit(&f)[0]["reason"], "scheduled");
}

#[test]
fn audit_errors_are_redacted_and_never_initialize_storage() {
    let f = Fixture::new();
    let missing = f.home.join("PRIVATE absent");
    let out = f
        .cmd(&["audit"])
        .env("SHIFTKILN_HOME", &missing)
        .output()
        .unwrap();
    assert!(!out.status.success() && !missing.exists());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stderr).unwrap(),
        json!({"error":"audit_unavailable"})
    );
    fs::write(f.home.join("queue.json"), "PRIVATE malformed").unwrap();
    let out = f.cmd(&["audit"]).output().unwrap();
    assert!(!out.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stderr).unwrap(),
        json!({"error":"audit_unavailable"})
    );
}
