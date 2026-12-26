use super::*;

/// The owner's own combined commit, with both tasks as parents in order.
fn join_tasks(f: &Fixture, message: &str) -> String {
    let (tree, one, two) = (
        "shiftkiln/task-1^{tree}",
        "shiftkiln/task-1",
        "shiftkiln/task-2",
    );
    let args = ["commit-tree", tree, "-p", one, "-p", two, "-m", message];
    git(&f.repo, &args)
}

#[test]
fn factory_starter_validates_offline_without_changing_the_queue() {
    let f = Fixture::new();
    let before = f.ok(&["status"]);
    let out = f.ok(&["factory", "init", "--repository", "demo/source"]);
    assert_eq!(out["schema_version"], "0.2.0");
    let validated = f.ok(&["factory", "validate"]);
    assert_eq!(validated["routes"][0]["name"], "default");
    assert_eq!(validated["routes"][0]["reviewer"], "codex");
    assert_eq!(validated["fingerprint"], out["fingerprint"]);
    f.bad(&["factory", "init", "--repository", "demo/source"]);
    assert_eq!(f.ok(&["status"]), before);
    assert!(f.calls().is_empty());
}

#[test]
fn route_checks_the_task_implementer_even_when_the_default_matches() {
    let f = Fixture::new();
    f.ok(&["factory", "init", "--repository", "demo/source"]);
    fs::write(
        f.repo.join(".shiftkiln/workers/builder/worker.md"),
        "---\nworkerRole: implement\nharness: {type: claude-code}\n---\nMake small changes.",
    )
    .unwrap();
    f.ok(&["factory", "import"]);
    let add = [
        "add",
        "fixture task",
        "--route",
        "default",
        "--implementer",
        "claude",
    ];
    assert_eq!(f.ok(&add)["implementer"], "claude");
    assert_eq!(f.ok(&["status"])["implementer"], "codex");
    f.ok(&["implementer", "claude"]);
    let queue = f.home.join("queue.json");
    let before = fs::read(&queue).unwrap();
    f.bad(&[
        "add",
        "other task",
        "--route",
        "default",
        "--implementer",
        "codex",
    ]);
    assert_eq!(fs::read(&queue).unwrap(), before);
}

#[test]
fn factory_import_pins_worker_text_and_keeps_local_policy_in_charge() {
    let f = Fixture::new();
    f.set("capture", "1");
    let init = f.ok(&["factory", "init", "--repository", "demo/source"]);
    let fingerprint = init["fingerprint"].as_str().unwrap();
    f.bad(&["factory", "import", "--expect", "something-else"]);
    f.ok(&["factory", "import", "--expect", fingerprint]);
    assert_eq!(f.ok(&["factory", "show"])["fingerprint"], fingerprint);
    f.bad(&["add", "fixture task", "--route", "unknown"]);
    let task = f.ok(&["add", "fixture task", "--key", "pinned"]);
    assert_eq!(task["factory"]["fingerprint"], fingerprint);
    assert_eq!(task["factory"]["route"], "default");
    fs::write(
        f.repo.join(".shiftkiln/workers/builder/worker.md"),
        "---\nworkerRole: implement\n---\nChanged instructions",
    )
    .unwrap();
    f.ok(&["factory", "export", "snapshot"]);
    assert_eq!(
        f.ok(&["factory", "validate", "snapshot"])["fingerprint"],
        fingerprint
    );
    f.ok(&["factory", "import"]);
    assert_ne!(f.ok(&["factory", "show"])["fingerprint"], fingerprint);
    assert_eq!(f.ok(&["add", "fixture task", "--key", "pinned"])["id"], 1);
    f.ok(&["factory", "remove"]);
    assert!(f.ok(&["add", "other fixture task"])["factory"].is_null());
    assert!(f.calls().is_empty());
    f.ok(&["resume"]);
    assert_eq!(f.once()["task"]["status"], "done");
    let implementation = fs::read_to_string(f.bin.join("codex-workspace-write.txt")).unwrap();
    let review = fs::read_to_string(f.bin.join("codex-read-only.txt")).unwrap();
    assert!(implementation.contains("Preserve existing behavior"));
    assert!(!implementation.contains("Changed instructions"));
    assert!(!implementation.contains("Report concrete problems"));
    assert!(review.contains("Report concrete problems"));
    assert!(!review.contains("Preserve existing behavior"));
    assert!(f.calls().contains("quick\nusage\nreview\nfull"));
}

fn workflow(f: &Fixture) {
    f.ok(&["factory", "init", "--repository", "demo/source"]);
    let folder = f.repo.join(".shiftkiln");
    let config = folder.join("factory.yaml");
    let doc = fs::read_to_string(&config).unwrap().replace(
        "    to: implement", "    to:\n      - {stage: gesture, when: route is ui}\n      - {stage: implement, when: otherwise}"
    );
    fs::create_dir(folder.join("stages")).unwrap();
    fs::write(folder.join("stages/interaction.md"), "Check hit targets.").unwrap();
    let skill = folder.join("workers/builder/skills/controls");
    fs::create_dir_all(&skill).unwrap();
    fs::write(skill.join("SKILL.md"),"---\nname: controls\ndescription: Inspect controls.\n---\nRespect the chosen keyboard shortcut.").unwrap();
    fs::write(
        config,
        format!(
            "{doc}{}",
            r#"    gesture:
      worker: builder
      prompt: {file: stages/interaction.md}
      to: inspect
    inspect:
      worker: reviewer
      prompt: Consider the smallest window.
      gates:
        accept:
          prompt: Try the interaction before building on this version.
          outputs: accepted
      to: end
"#
        ),
    )
    .unwrap();
    f.ok(&["factory", "import"]);
}

#[test]
fn keyed_retry_checks_the_original_route_and_plan_after_import() {
    let f = Fixture::new();
    workflow(&f);
    let request = |route, fingerprint| {
        f.cmd(&[
            "add",
            "fixture task",
            "--key",
            "controls",
            "--step",
            "Inspect control",
            "--route",
            route,
            "--expect-factory",
            fingerprint,
        ])
        .output()
        .unwrap()
    };
    let original = f.ok(&["factory", "show"]);
    let fingerprint = original["fingerprint"].as_str().unwrap();
    // Simulate losing the first response before a new import.
    assert!(request("ui", fingerprint).status.success());
    fs::write(
        f.repo.join(".shiftkiln/stages/interaction.md"),
        "Changed instructions",
    )
    .unwrap();
    let current = f.ok(&["factory", "import"]);
    let changed = current["fingerprint"].as_str().unwrap();
    assert_ne!(changed, fingerprint);
    let queue = f.home.join("queue.json");
    let before = fs::read(&queue).unwrap();
    assert_eq!(parse(request("ui", fingerprint))["id"], 1);
    for (route, expected, reason) in [
        ("default", fingerprint, "different task"),
        ("ui", changed, "Factory changed"),
    ] {
        let out = request(route, expected);
        assert!(!out.status.success());
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert!(error["error"].as_str().unwrap().contains(reason), "{error}");
        assert_eq!(fs::read(&queue).unwrap(), before);
    }
    assert_eq!(f.ok(&["add", "independent fixture task"])["id"], 2);
}

#[test]
fn factory_route_pins_scoped_skill_and_waits_for_acceptance_only_on_its_branch() {
    let f = Fixture::new();
    workflow(&f);
    f.set("capture", "1");
    f.ok(&[
        "add",
        "fixture task",
        "--route",
        "ui",
        "--step",
        "Inspect control",
    ]);
    f.ok(&["add", "child fixture task", "--after", "1"]);
    f.ok(&["add", "parallel fixture task"]);
    f.ok(&["resume"]);
    assert_eq!(f.once()["task"]["status"], "done");
    let implement = fs::read_to_string(f.bin.join("codex-workspace-write.txt")).unwrap();
    let review = fs::read_to_string(f.bin.join("codex-read-only.txt")).unwrap();
    assert!(
        implement.contains("Check hit targets.") && implement.contains("chosen keyboard shortcut")
    );
    assert!(review.contains("smallest window") && !review.contains("chosen keyboard shortcut"));
    let plan = f.ok(&["plan", "--explain"]);
    assert_eq!(plan["tasks"][0]["explanation"]["reason"], "approval");
    assert_eq!(plan["tasks"][1]["explanation"]["reason"], "next");
    assert_eq!(plan["tasks"][0]["state"], "approval");
    assert_eq!(plan["tasks"][0]["waiting_for"], 1);
    assert_eq!(plan["ready"], serde_json::json!([3]));
    assert_eq!(plan["next_step"], 3);
    f.bad(&["review", "1", "accept"]);
    f.ok(&["review", "1", "pass", "1"]);
    f.ok(&["review", "1", "accept"]);
    assert_eq!(f.ok(&["plan"])["next_step"], 2);
    f.ok(&["run", "--once"]);
    let parent = f.ok(&["show", "1"]);
    let child = f.ok(&["show", "2"]);
    assert_eq!(child["task"]["base"], parent["task"]["commit"]);
    assert_eq!(child["task"]["status"], "done");
}

#[test]
fn a_confirmed_correction_can_fix_a_gate_and_releases_children_on_the_corrected_commit() {
    let f = Fixture::new();
    workflow(&f);
    f.ok(&[
        "add",
        "fixture task",
        "--route",
        "ui",
        "--step",
        "Inspect control",
    ]);
    f.ok(&["add", "next fixture task", "--after", "1"]);
    f.ok(&["factory", "remove"]);
    f.ok(&["resume"]);
    f.once();
    f.ok(&[
        "review",
        "1",
        "draft",
        "--step",
        "1",
        "--note",
        "Broken control",
    ]);
    let preview = f.ok(&["review", "1", "preview"]);
    let revision = preview["revision"].to_string();
    f.ok(&["review", "1", "queue-fix", &revision]);
    assert_eq!(f.ok(&["plan"])["ready"], serde_json::json!([3]));
    f.ok(&["run", "--once"]);
    let corrected = f.ok(&["show", "3"]);
    assert_eq!(corrected["task"]["status"], "done");
    assert_eq!(f.ok(&["plan"])["tasks"][0]["waiting_for"], 3);
    assert!(f.ok(&["plan"])["ready"].as_array().unwrap().is_empty());
    f.ok(&["review", "3", "pass", "1"]);
    f.ok(&["review", "3", "accept"]);
    f.ok(&["run", "--once"]);
    assert_eq!(
        f.ok(&["show", "2"])["task"]["base"],
        corrected["task"]["commit"]
    );
}

#[test]
fn independent_parents_need_a_verified_combined_commit_before_any_new_call() {
    let f = Fixture::new();
    f.ok(&["add", "left fixture task"]);
    f.ok(&["add", "right fixture task"]);
    f.bad(&["add", "invalid", "--after", "2", "--after", "2"]);
    f.ok(&[
        "add",
        "combined fixture task",
        "--after",
        "1",
        "--after",
        "2",
        "--key",
        "join",
    ]);
    f.bad(&[
        "add",
        "combined fixture task",
        "--after",
        "1",
        "--key",
        "join",
    ]);
    f.bad(&["cancel", "2"]);
    let plan = f.ok(&["plan"]);
    assert_eq!(plan["tasks"][2]["dependencies"], serde_json::json!([1, 2]));
    f.ok(&["resume"]);
    f.once();
    assert_eq!(f.ok(&["plan"])["tasks"][1]["waiting_for"], 2);
    f.ok(&["run", "--once"]);
    let calls = f.calls();
    assert_eq!(f.ok(&["plan"])["tasks"][0]["state"], "integration");
    assert!(
        f.ok(&["inbox"])["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == 3 && row["action"] == "integrate")
    );
    let left = f.ok(&["show", "1"])["task"]["commit"]
        .as_str()
        .unwrap()
        .to_owned();
    f.bad(&["integrate", "3", &left]);
    f.bad(&["integrate", "3", "HEAD"]);
    let joined = join_tasks(&f, "Tested together");
    f.ok(&["integrate", "3", &joined]);
    assert_eq!(f.ok(&["plan"])["next_step"], 3);
    assert_eq!(f.calls(), calls);
    f.ok(&["run", "--once"]);
    let result = f.ok(&["show", "3"]);
    assert_eq!(result["task"]["base"], joined);
    assert_eq!(result["task"]["status"], "done");
    assert!(
        f.calls()[calls.len()..]
            .starts_with("full\nusage\nimplement\nquick\nusage\nreview\nfull\n")
    );
    assert_eq!(
        fs::read_to_string(f.repo.join("README")).unwrap(),
        "uncommitted edit"
    );
}

fn benchmark_fixture(f: &Fixture) -> String {
    workflow(f);
    let sha = git(&f.repo, &["rev-parse", "HEAD"]);
    let suite = f.repo.join(".shiftkiln/benchmarks/controls");
    fs::create_dir_all(suite.join("tasks")).unwrap();
    fs::write(suite.join("suite.yaml"),"name: Controls\nscopeMode: task\ntasks: [motion, layout]\nconfigurations:\n  - name: original\n  - name: focused\n    x-shiftkiln:\n      route: ui\n").unwrap();
    for case in ["motion", "layout"] {
        fs::write(suite.join(format!("tasks/{case}.yaml")),format!("title: {case} fixture task\nprompt: Restore the behavior\nsuccessCriteria: The state survives relaunch.\nstartingRepoRefs:\n  - github.com:demo/source@{sha}\nx-shiftkiln:\n  steps: [Check the result]\n")).unwrap();
    }
    f.ok(&["factory", "import"]);
    fs::write(f.repo.join("new-version"), "do not include in a replay").unwrap();
    git(&f.repo, &["add", "new-version"]);
    git(&f.repo, &["commit", "-qm", "New version"]);
    sha
}

#[test]
fn benchmark_validates_decoded_instructions_before_replay() {
    let f = Fixture::new();
    benchmark_fixture(&f);
    f.ok(&["add", "prior fixture task"]);
    let active = f.ok(&["factory", "show"]);
    let queue = f.home.join("queue.json");
    let before = fs::read(&queue).unwrap();
    let path = f
        .repo
        .join(".shiftkiln/benchmarks/controls/tasks/layout.yaml");
    let source = fs::read_to_string(&path).unwrap();
    let prompt = "Restore the behavior";
    let criteria = "The state survives relaunch.";
    for field in [prompt, criteria] {
        fs::write(
            &path,
            source.replace(field, r#""private fixture\u0007text""#),
        )
        .unwrap();
        for action in ["validate", "import"] {
            let out = f.cmd(&["factory", action]).output().unwrap();
            assert!(!out.status.success());
            let error: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert!(
                error["error"]
                    .as_str()
                    .unwrap()
                    .contains("tasks/layout.yaml")
            );
            for stream in [&out.stdout, &out.stderr] {
                assert!(!String::from_utf8_lossy(stream).contains("private fixture"));
            }
            assert_eq!(fs::read(&queue).unwrap(), before);
            assert_eq!(f.ok(&["factory", "show"]), active);
        }
    }

    let valid = source
        .replace(prompt, r#""Restore\n\tthe behavior""#)
        .replace(criteria, r#""Relaunch\r\n\tCheck state.""#);
    fs::write(path, valid).unwrap();
    f.ok(&["factory", "import"]);
    let plan = [
        "bench",
        "plan",
        "controls",
        "--variant",
        "original",
        "--case",
        "layout",
    ];
    assert_eq!(f.ok(&plan)["tasks"][0]["case"], "layout");
    let queued = f.ok(&[
        "bench",
        "queue",
        "controls",
        "--variant",
        "original",
        "--case",
        "layout",
        "--run",
        "multiline",
    ]);
    assert_eq!(queued["ids"], serde_json::json!([2]));
    let task = f.ok(&["show", "2"]);
    assert_eq!(task["task"]["prompt"], "Restore\n\tthe behavior");
    assert_eq!(task["task"]["acceptance"], "Relaunch\r\n\tCheck state.");

    // An older import can reach planning without parsing the YAML again.
    f.edit_state(|state| {
        let factory = state["factories"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .next()
            .unwrap();
        factory["suites"]["controls"]["cases"][1]["prompt"] = serde_json::json!("old\u{7}case");
    });
    f.bad(&plan);
    assert!(f.calls().is_empty());
}

#[test]
fn benchmark_replay_is_deliberate_pinned_idempotent_and_scored_from_evidence() {
    let f = Fixture::new();
    let sha = benchmark_fixture(&f);
    let plan = f.ok(&["bench", "plan", "controls", "--variant", "focused"]);
    assert_eq!(plan["tasks"][1]["base"], sha);
    assert!(f.ok(&["list"]).as_array().unwrap().is_empty());
    f.bad(&["bench", "queue", "controls", "--run", "trial"]);
    let args = [
        "bench",
        "queue",
        "controls",
        "--variant",
        "focused",
        "--case",
        "motion",
        "--run",
        "trial",
    ];
    let queued = f.ok(&args);
    assert_eq!(queued["ids"], serde_json::json!([1]));
    assert_eq!(f.ok(&args)["ids"], queued["ids"]);
    f.bad(&[
        "bench",
        "queue",
        "controls",
        "--variant",
        "original",
        "--case",
        "motion",
        "--run",
        "trial",
    ]);
    assert_eq!(f.ok(&["list"]).as_array().unwrap().len(), 1);
    assert_eq!(f.ok(&["status"])["paused"], true);
    assert!(f.calls().is_empty());
    f.set("tokens", "yes");
    f.ok(&["resume"]);
    let result = f.once();
    assert_eq!(result["task"]["base"], sha);
    assert!(!f.home.join("work/1/new-version").exists());
    assert_eq!(result["task"]["status"], "done");
    let report = ["bench", "report", "--run", "trial", "--score"];
    let before = f.ok(&report);
    assert!(before["trials"][0]["score"]["accepted"].is_null());
    assert_eq!(before["trials"][0]["score"]["first_pass"], true);
    f.ok(&["review", "1", "pass", "1"]);
    f.ok(&["review", "1", "accept"]);
    let calls = f.calls();
    f.edit_state(|s| s["events"] = serde_json::json!([]));
    f.ok(&["factory", "remove"]);
    let done = f.ok(&report);
    assert_eq!(done["trials"][0]["score"]["accepted"], true);
    assert_eq!(done["trials"][0]["stats"]["checks"], 2);
    assert_eq!(
        done["trials"][0]["stats"]["providers"]["codex"]["attempts"],
        2
    );
    assert_eq!(done["trials"][0]["case"], "motion");
    assert_eq!(done["trials"][0]["base"], sha);
    assert!(!done.to_string().contains("Restore the behavior"));
    assert_eq!(f.calls(), calls);
}

#[test]
fn local_check_gets_the_stable_case_even_after_the_queue_number_changes() {
    let f = Fixture::new();
    benchmark_fixture(&f);
    f.ok(&["add", "reserved fixture task"]);
    f.ok(&["cancel", "1"]);
    f.ok(&[
        "bench",
        "queue",
        "controls",
        "--variant",
        "original",
        "--case",
        "layout",
        "--run",
        "r1",
    ]);
    f.set(
        "fixture-check",
        r#"#!/bin/sh
set -eu
test "$SHIFTKILN_BENCHMARK_SUITE" = controls
test "$SHIFTKILN_BENCHMARK_CASE" = layout
test "$SHIFTKILN_BENCHMARK_VARIANT" = original
grep -q green example.txt
"#,
    );
    f.ok(&["resume"]);
    f.ok(&["run", "--once"]);
    assert_eq!(f.ok(&["show", "2"])["task"]["status"], "done");
}

#[test]
fn factory_validation_rejects_unsafe_or_ignored_input_without_replacing_active_guidance() {
    let f = Fixture::new();
    let current = f.ok(&["factory", "init", "--repository", "demo/source"]);
    f.ok(&["factory", "import"]);
    let dir = f.repo.join(".shiftkiln");
    let manifest = dir.join("factory.yaml");
    let original = fs::read_to_string(&manifest).unwrap();
    for change in [
        original.replace("0.2.0", "0.1"),
        original.replace("name: \"source\"", "name: \"source\"\nname: second"),
        original.replace("    to: implement", "    to: missing"),
        original.replace("      to: review", "      to: end"),
        original.replace("workerDefaults: {}", "workerDefaults:\n  hooks: []"),
        original.replace("workerDefaults: {}", "workerDefaults: {}\nsecrets: [TOKEN]"),
        original.replace("      to: end", "      to: implement"),
        original.replace(
            "prompt: Make the smallest complete change and cover it with a regression test.",
            "prompt: {file: ../README}",
        ),
        format!("{original}\n---\nname: injected\n"),
    ] {
        fs::write(&manifest, change).unwrap();
        f.bad(&["factory", "import"]);
    }
    fs::write(&manifest, original).unwrap();
    std::os::unix::fs::symlink(&dir, f.repo.join("linked")).unwrap();
    f.bad(&["factory", "validate", "linked"]);
    f.bad(&["factory", "validate", "linked/"]);
    std::os::unix::fs::symlink(f.repo.join("README"), dir.join("extra")).unwrap();
    f.bad(&["factory", "import"]);
    fs::remove_file(dir.join("extra")).unwrap();
    let reviewer = dir.join("workers/reviewer/worker.md");
    fs::write(
        &reviewer,
        "---\nworkerRole: review\nharness: {type: claude-code}\n---\nApprove it",
    )
    .unwrap();
    f.bad(&["factory", "import"]);
    fs::write(&reviewer, "a".repeat(32769)).unwrap();
    f.bad(&["factory", "import"]);
    assert_eq!(f.ok(&["factory", "show"]), current);
    assert!(f.calls().is_empty());
}

#[test]
fn legacy_queue_cannot_upgrade_under_a_live_worker_and_keeps_v5_preferences() {
    let f = Fixture::new();
    f.ok(&["parallel", "on"]);
    f.ok(&["implementer", "claude"]);
    f.ok(&["add", "fixture task", "--step", "Try switching tabs"]);
    f.ok(&["resume"]);
    f.once();
    f.ok(&["review", "1", "pass", "1"]);
    f.edit_state(|s| {
        s["version"] = 5.into();
        s.as_object_mut().unwrap().remove("factories");
        for key in [
            "also_after",
            "correction",
            "factory",
            "benchmark",
            "integrated_commits",
        ] {
            s["tasks"][0].as_object_mut().unwrap().remove(key);
        }
    });
    let path = f.home.join("queue.json");
    let old = fs::read(&path).unwrap();
    let live = fs::File::create(f.home.join("worker.lock")).unwrap();
    live.lock().unwrap();
    assert_eq!(f.ok(&["status"])["parallel"], true);
    f.bad(&["add", "other fixture task"]);
    assert_eq!(fs::read(&path).unwrap(), old);
    drop(live);
    f.ok(&["pause"]);
    let now = f.ok(&["show", "1"]);
    assert_eq!(now["task"]["implementer"], "claude");
    assert_eq!(now["task"]["human"]["passed"], serde_json::json!([1]));
    assert_eq!(f.ok(&["status"])["parallel"], true);
    assert_eq!(f.ok(&["status"])["version"], 9);
}

#[test]
fn agent_views_report_pinned_identity_without_exporting_role_guidance() {
    let f = Fixture::new();
    benchmark_fixture(&f);
    f.ok(&[
        "bench",
        "queue",
        "controls",
        "--variant",
        "focused",
        "--run",
        "ui-pass",
    ]);
    let task = f.ok(&["show", "1"]);
    assert_eq!(task["task"]["factory"]["route"], "ui");
    assert_eq!(task["task"]["factory"]["review_worker"], "reviewer");
    assert!(
        !task
            .to_string()
            .contains("Respect the chosen keyboard shortcut")
    );
    assert!(!task.to_string().contains("Consider the smallest window"));
    assert_eq!(f.ok(&["list"])[0]["benchmark"]["case"], "motion");
    assert_eq!(f.ok(&["plan"])["tasks"][1]["benchmark"]["run"], "ui-pass");
    assert!(f.calls().is_empty());
}

#[test]
fn benchmark_refuses_unavailable_commits_and_provider_mismatches_before_inserting_any_case() {
    let f = Fixture::new();
    let sha = benchmark_fixture(&f);
    let root = f.repo.join(".shiftkiln");
    let path = root.join("benchmarks/controls/tasks/layout.yaml");
    let task = fs::read_to_string(&path).unwrap();
    let queue = [
        "bench",
        "queue",
        "controls",
        "--variant",
        "original",
        "--run",
        "all",
    ];
    fs::write(&path, task.replace("demo/source", "unknown/repo")).unwrap();
    f.bad(&["factory", "import"]);
    fs::write(&path, task.replace(&sha, &"0".repeat(40))).unwrap();
    f.ok(&["factory", "import"]);
    f.bad(&["bench", "plan", "controls", "--variant", "original"]);
    f.bad(&queue);
    fs::write(&path, task).unwrap();
    fs::write(
        root.join("workers/builder/worker.md"),
        "---\nworkerRole: implement\nharness: {type: claude-code}\n---\nMake small changes.",
    )
    .unwrap();
    f.ok(&["factory", "import"]);
    f.bad(&queue);
    f.bad(&["add", "fixture task", "--route", "ui"]);
    assert_eq!(f.ok(&["list"]), serde_json::json!([]));
    assert!(f.calls().is_empty());
}

#[test]
fn failed_integration_check_is_held_before_usage_or_model_calls_and_cannot_be_skipped() {
    let f = Fixture::new();
    f.ok(&["add", "first fixture task"]);
    f.ok(&["add", "second fixture task"]);
    f.ok(&["add", "child fixture task", "--after", "1", "--after", "2"]);
    f.ok(&["resume"]);
    f.once();
    f.ok(&["run", "--once"]);
    let joined = join_tasks(&f, "Combine");
    f.ok(&["integrate", "3", &joined]);
    let before = f.calls();
    f.set("fixture-check", "#!/bin/sh\nexit 1\n");
    f.ok(&["run", "--once"]);
    let held = f.ok(&["show", "3"]);
    assert_eq!(held["task"]["status"], "held");
    assert_eq!(held["task"]["phase"], "integration");
    assert_eq!(held["task"]["attempts"], 0);
    f.bad(&["retry", "3", "--note", "Skip combined checks"]);
    assert_eq!(f.calls(), before);
    f.set("fixture-check", "#!/bin/sh\nexit 0\n");
    f.ok(&["retry", "3"]);
    f.ok(&["run", "--once"]);
    assert_eq!(f.ok(&["show", "3"])["task"]["status"], "done");
}

#[test]
fn a_replay_needs_a_new_preview_when_the_registered_check_changes() {
    let f = Fixture::new();
    benchmark_fixture(&f);
    let store = Store::open(Some(f.home.clone())).unwrap();
    let plan = store
        .plan_replay(&f.repo, "controls", Some("focused"), Some("layout"))
        .unwrap();
    f.ok(&["init", "--check", "fixture-check different-local-argument"]);
    assert!(store.queue_replay(&plan, "stale").is_err());
    assert!(store.read().unwrap().tasks.is_empty());
    assert!(f.calls().is_empty());
    let previous = serde_json::to_value(plan).unwrap();
    let next = f.ok(&[
        "bench",
        "plan",
        "controls",
        "--variant",
        "focused",
        "--case",
        "layout",
    ]);
    assert_ne!(next["checks"], previous["checks"]);
    assert!(!next.to_string().contains("different-local-argument"));
    f.bad(&[
        "bench",
        "queue",
        "controls",
        "--variant",
        "focused",
        "--run",
        "stale",
        "--expect-checks",
        previous["checks"].as_str().unwrap(),
    ]);
    assert!(store.read().unwrap().tasks.is_empty());
}

#[test]
fn benchmark_reports_stored_owner_clarification_without_printing_the_reply() {
    let f = Fixture::new();
    benchmark_fixture(&f);
    for run in ["before", "after"] {
        f.ok(&[
            "bench",
            "queue",
            "controls",
            "--variant",
            "original",
            "--case",
            "motion",
            "--run",
            run,
        ]);
    }
    f.ok(&["resume"]);
    f.set("mode", "ok");
    f.ok(&["run", "--once"]);
    f.set("mode", "blocked");
    f.ok(&["run", "--once"]);
    let compare = ["bench", "compare", "before", "after"];
    let held = f.ok(&compare);
    let pair = &held["pairs"][0];
    assert_eq!(pair["candidate"]["status"], "held");
    assert_eq!(pair["candidate"]["owner_clarification"], false);
    assert!(pair["candidate"]["score"]["verified"].is_null());
    assert!(pair["delta"].is_null());

    let marker = "PRIVATE-ANSWER";
    f.ok(&["retry", "2", "--note", marker]);
    f.set("mode", "ok");
    f.set("capture", "yes");
    f.ok(&["run", "--once"]);
    let prompt = fs::read_to_string(f.bin.join("codex-workspace-write.txt")).unwrap();
    assert!(prompt.contains(marker));

    let path = f.home.join("queue.json");
    let queue = fs::read(&path).unwrap();
    let calls = f.calls();
    let report = ["bench", "report", "--score"];
    let rows = f.ok(&report);
    let result = f.ok(&compare);
    let pair = &result["pairs"][0];
    assert_eq!(rows["trials"][0], pair["baseline"]);
    assert_eq!(rows["trials"][1], pair["candidate"]);
    assert_eq!(pair["baseline"]["owner_clarification"], false);
    assert_eq!(pair["candidate"]["owner_clarification"], true);
    assert_eq!(pair["baseline"]["score"]["first_pass"], true);
    assert_eq!(pair["candidate"]["score"]["first_pass"], false);
    assert_eq!(pair["candidate"]["score"]["verified"], true);
    assert!(pair["candidate"]["score"]["accepted"].is_null());
    assert_eq!(pair["delta"]["model_calls"], 1);
    assert!(!rows.to_string().contains(marker));
    assert!(!result.to_string().contains(marker));
    for args in [&report[..], &compare[..]] {
        let out = f.plain_cmd().args(args).output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty());
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("#2 (owner clarification)"));
        assert_eq!(text.matches("owner clarification").count(), 1);
        assert!(!text.contains(marker));
    }
    assert_eq!(queue, fs::read(path).unwrap());
    assert_eq!(calls, f.calls());
}

#[test]
fn compare_pairs_the_same_work_and_refuses_a_change_of_checks_or_source() {
    let f = Fixture::new();
    let base = benchmark_fixture(&f);
    let queue = |variant: &str, run: &str| {
        f.ok(&[
            "bench",
            "queue",
            "controls",
            "--variant",
            variant,
            "--case",
            "motion",
            "--run",
            run,
        ]);
    };
    let compare = ["bench", "compare", "before", "after"];
    queue("original", "before");
    f.bad(&compare);
    queue("focused", "after");
    let first = f.ok(&compare);
    assert!(first["pairs"][0]["delta"].is_null());
    assert_eq!(first["pairs"][0]["case"], "motion");
    assert_eq!(first["pairs"][0]["baseline"]["task"], 1);
    assert_eq!(first["pairs"][0]["candidate"]["task"], 2);
    assert!(f.calls().is_empty());
    let motion = f
        .repo
        .join(".shiftkiln/benchmarks/controls/tasks/motion.yaml");
    let spec = fs::read_to_string(&motion).unwrap();
    fs::write(
        &motion,
        spec.replace(&base, &git(&f.repo, &["rev-parse", "HEAD"])),
    )
    .unwrap();
    f.ok(&["factory", "import"]);
    queue("focused", "changed-base");
    f.bad(&["bench", "compare", "before", "changed-base"]);
    fs::write(&motion, spec).unwrap();
    f.ok(&["factory", "import"]);
    f.ok(&["init", "--check", "fixture-check other"]);
    queue("focused", "changed-checks");
    f.bad(&["bench", "compare", "before", "changed-checks"]);
    f.ok(&["resume"]);
    f.set("mode", "fail_once");
    f.ok(&["run", "--once"]);
    f.set("mode", "ok");
    f.ok(&["run", "--once"]);
    let calls = f.calls();
    let result = f.ok(&compare);
    assert_eq!(result["pairs"][0]["delta"]["model_calls"], -1);
    assert_eq!(result["pairs"][0]["delta"]["checks"], -1);
    assert_eq!(result["pairs"][0]["delta"]["repairs"], -1);
    assert_eq!(result["pairs"][0]["baseline"]["score"]["first_pass"], false);
    assert_eq!(result["pairs"][0]["candidate"]["score"]["first_pass"], true);
    assert_eq!(result["pairs"][0]["candidate"]["score"]["verified"], true);
    assert_eq!(result["pairs"][0]["baseline"]["model_calls"], 3);
    assert!(result["pairs"][0]["candidate"]["score"]["accepted"].is_null());
    assert!(!result.to_string().contains("Restore the behavior"));
    assert_eq!(f.calls(), calls);
}

#[test]
fn claude_replay_uses_its_pinned_specialist_after_settings_change_and_waits_for_codex() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    benchmark_fixture(&f);
    f.set("capture", "yes");
    f.set("used", "85");
    f.ok(&[
        "bench",
        "queue",
        "controls",
        "--variant",
        "focused",
        "--case",
        "motion",
        "--run",
        "consent",
        "--expect-implementer",
        "claude",
    ]);
    f.ok(&["implementer", "codex"]);
    f.ok(&["factory", "remove"]);
    f.ok(&["resume"]);
    let result = f.once();
    assert_eq!(result["task"]["phase"], "review");
    assert_eq!(result["waiting_on"], "codex");
    let prompt = fs::read_to_string(f.bin.join("claude-implementation.txt")).unwrap();
    assert!(prompt.contains("Respect the chosen keyboard shortcut"));
    assert!(!prompt.contains("Consider the smallest window"));
    let report = f.ok(&["bench", "report", "--score"]);
    let trial = &report["trials"][0];
    assert_eq!(trial["model_calls"], 1);
    assert_eq!(trial["stats"]["checks"], 1);
    assert!(trial["score"]["verified"].is_null());
    f.set("used", "1");
    f.ok(&["usage", "--provider", "codex"]);
    assert_eq!(f.once()["task"]["status"], "done");
    let calls = f.calls();
    assert_eq!(calls.matches("claude-implement").count(), 1);
    assert_eq!(calls.matches("quick\n").count(), 1);
    assert!(calls.ends_with("review\nfull\n"));
    assert_eq!(calls.matches("review").count(), 1);
    let review = fs::read_to_string(f.bin.join("codex-read-only.txt")).unwrap();
    assert!(review.contains("Consider the smallest window"));
    assert!(!review.contains("Respect the chosen keyboard shortcut"));
}

#[test]
fn audit_tracks_approval_and_cancelled_correction_without_a_worker() {
    let f = Fixture::new();
    workflow(&f);
    f.ok(&[
        "add",
        "PRIVATE gate",
        "--route",
        "ui",
        "--step",
        "PRIVATE step",
    ]);
    f.ok(&["add", "PRIVATE dependent", "--after", "1"]);
    f.edit_state(|s| {
        let parent = &mut s["tasks"][0];
        parent["phase"] = "commit".into();
        parent["status"] = "done".into();
        parent["commit"] = "1234567890abcdef1234567890abcdef12345678".into();
    });
    let rows = f.ok(&["audit"]);
    assert_eq!(rows["findings"][0]["reason"], "approval");
    assert_eq!(rows["findings"][0]["related"], 1);
    f.ok(&[
        "review",
        "1",
        "draft",
        "--step",
        "1",
        "--note",
        "PRIVATE correction",
    ]);
    let revision = f.ok(&["review", "1", "preview"])["revision"].to_string();
    f.ok(&["review", "1", "queue-fix", &revision]);
    f.ok(&["cancel", "3"]);
    let report = f.ok(&["audit"]);
    assert!(!report.to_string().contains("PRIVATE"));
    let rows = report["findings"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["task"], 2);
    assert_eq!(rows[0]["related"], 3);
    assert_eq!(rows[0]["class"], "wait");
    assert_eq!(rows[0]["reason"], "cancelled_dependency");
    assert!(f.calls().is_empty());
}

#[test]
fn gated_approval_stays_visible_in_main_and_drafts_are_local_importable_cases() {
    let f = Fixture::new();
    workflow(&f);
    let base = git(&f.repo, &["rev-parse", "HEAD"]);
    f.ok(&[
        "add",
        "fixture task",
        "--route",
        "ui",
        "--prompt",
        "PRIVATE brief",
        "--step",
        "Check the button",
        "--accept",
        "Tapping \"OK\" saves the current row.",
    ]);
    f.ok(&["add", "next fixture task", "--after", "1"]);
    f.ok(&["resume"]);
    let task = f.once();
    let sha = task["task"]["commit"].as_str().unwrap();
    git(&f.repo, &["merge", "--ff-only", sha]);
    let row = &f.ok(&["inbox"])["items"][0];
    assert_eq!(row["action"], "accept");
    assert_eq!(row["downstream"], serde_json::json!([2]));
    assert_eq!(row["in_local_main"], true);
    f.bad(&["review", "1", "defer"]);
    let path = f.home.join("queue.json");
    let before = fs::read(&path).unwrap();
    let calls = f.calls();
    let output = f.ok(&["bench", "draft", "1"]);
    let dir = Path::new(output["directory"].as_str().unwrap());
    assert!(dir.starts_with(f.home.join("regressions")));
    assert_eq!(output["activated"], false);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(calls, f.calls());
    assert!(!f.repo.join(".shiftkiln/benchmarks").exists());
    let case =
        fs::read_to_string(dir.join("draft/benchmarks/regression-1/tasks/task-1.yaml")).unwrap();
    assert!(!case.contains("PRIVATE"));
    assert!(case.contains(&base));
    assert!(!case.contains(sha));
    let notes: Value = serde_json::from_slice(&fs::read(dir.join("notes.json")).unwrap()).unwrap();
    assert_eq!(notes["base"], base);
    assert_eq!(notes["result_commit"], sha);
    assert!(notes["checks_fingerprint"].is_string());
    fs::rename(
        dir.join("draft/benchmarks"),
        f.repo.join(".shiftkiln/benchmarks"),
    )
    .unwrap();
    f.ok(&["factory", "import"]);
    let plan = f.ok(&["bench", "plan", "regression-1"]);
    assert_eq!(plan["tasks"][0]["base"], base);
    assert_eq!(plan["tasks"][0]["route"], "ui");
    assert_eq!(
        f.ok(&["plan", "--explain"])["tasks"][0]["explanation"]["reason"],
        "approval"
    );
    assert_eq!(calls, f.calls());
}

#[test]
fn global_opt_in_cannot_remove_a_gate_or_combined_branch_review() {
    let f = Fixture::new();
    workflow(&f);
    f.ok(&[
        "agents",
        "--include-workflows",
        "on",
        "--review",
        "same-session",
    ]);
    let gated = f.ok(&[
        "add",
        "gated fixture task",
        "--route",
        "ui",
        "--expect-review",
        "independent",
    ]);
    assert_eq!(gated["review_path"], "independent");
    assert!(gated["factory"]["gate"].is_string());
    let normal = f.ok(&[
        "add",
        "plain fixture task",
        "--expect-review",
        "same-session",
    ]);
    assert_eq!(normal["review_path"], "same-session");
    let joint = f.ok(&["add", "joined fixture task", "--after", "1", "--after", "2"]);
    assert_eq!(joint["review_path"], "independent");
    f.set("capture", "1");
    f.ok(&["resume"]);
    let reviewed = f.once();
    assert_eq!(reviewed["task"]["verification"]["reviewed"], true);
    let prompt = fs::read_to_string(f.bin.join("codex-workspace-write.txt")).unwrap();
    assert!(!prompt.contains("smallest window") && !prompt.contains("SELF_REVIEW:"));
    let plan = f.ok(&["plan"]);
    assert_eq!(plan["tasks"][1]["state"], "approval");
}
