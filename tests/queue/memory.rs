use super::*;

#[test]
fn a_fresh_session_can_find_and_read_the_exact_source() {
    let f = Fixture::new();
    let verbatim = "  Gift cards do not expire.\nKeep a paper receipt.\n";
    let mut command = f.cmd(&[
        "memory",
        "add",
        "Receipt policy",
        "--source",
        "meeting/17",
        "--text",
        "-",
    ]);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(verbatim.as_bytes())
        .unwrap();
    let row = parse(child.wait_with_output().unwrap());
    let again = f.ok(&[
        "memory",
        "add",
        "Receipt policy",
        "--source",
        "meeting/17",
        "--text",
        verbatim,
    ]);
    assert_eq!(row["id"], again["id"]);
    assert_eq!(f.ok(&["memory", "list"]).as_array().unwrap().len(), 1);
    let results = f.ok(&["memory", "search", "PAPER receipt"]);
    assert_eq!(results[0]["id"], row["id"]);
    assert!(
        results[0]["snippet"]
            .as_str()
            .unwrap()
            .contains("paper receipt")
    );
    let source = f.ok(&["memory", "read", &row["id"].to_string()]);
    assert_eq!(source["text"], verbatim);
    assert_eq!(source["source"], "meeting/17");
    assert_eq!(
        fs::metadata(f.home.join("memory.sqlite3"))
            .unwrap()
            .permissions()
            .mode()
            & 0o077,
        0
    );
    assert_eq!(f.calls(), "");
}

fn note(f: &Fixture, reference: &str, text: &str) -> String {
    f.ok(&[
        "memory", "add", "Terms", "--source", reference, "--text", text,
    ])["id"]
        .as_i64()
        .unwrap()
        .to_string()
}

fn decide(f: &Fixture, key: &str, body: &str, source: &str) -> String {
    f.ok(&[
        "spec", "set", key, "--title", "Terms", "--text", body, "--source", source,
    ])["id"]
        .as_i64()
        .unwrap()
        .to_string()
}

#[test]
fn corrections_keep_their_evidence_and_cannot_overwrite_newer_decisions() {
    let f = Fixture::new();
    let s1 = note(&f, "turn/1", "Our credit expires.");
    let old = decide(&f, "credit", "Valid for one year.", &s1);
    let s2 = note(&f, "turn/3", "Revised terms. No expiry.");
    let change = [
        "spec",
        "set",
        "credit",
        "--title",
        "Gift credit",
        "--text",
        "No expiry.",
        "--source",
        &s1,
        "--source",
        &s2,
    ];
    f.bad(&change);
    let revise = [change.as_slice(), &["--replaces", &old]].concat();
    let new = f.ok(&revise);
    let history = f.ok(&["spec", "history", "credit"]);
    f.bad(&revise);
    f.bad(&[
        "spec",
        "retire",
        "credit",
        "--reason",
        "Stale",
        "--replaces",
        &old,
    ]);
    assert_eq!(f.ok(&["spec", "history", "credit"]), history);
    assert_eq!(new["previous"], old.parse::<i64>().unwrap());
    assert_eq!(new["sources"], serde_json::json!([1, 3]));
    assert_eq!(f.ok(&["spec", "show", "credit"]), new);
    assert_eq!(f.ok(&["spec", "list"]).as_array().unwrap().len(), 1);
    assert_eq!(f.ok(&["memory", "read", &old])["replaced_by"], new["id"]);
    assert_eq!(
        f.ok(&["memory", "search", "year"])[0]["state"],
        "superseded"
    );
    assert_eq!(
        f.ok(&["memory", "read", &s1])["text"],
        "Our credit expires."
    );
    let retired = f.ok(&[
        "spec",
        "retire",
        "credit",
        "--reason",
        "Product withdrawn",
        "--replaces",
        &new["id"].to_string(),
    ]);
    assert_eq!(retired["state"], "retired");
    assert_eq!(retired["title"], new["title"]);
    f.bad(&[
        "spec",
        "retire",
        "credit",
        "--reason",
        "Again",
        "--replaces",
        &retired["id"].to_string(),
    ]);
    assert_eq!(f.ok(&["spec", "list"]), serde_json::json!([]));
    assert_eq!(
        f.ok(&["spec", "history", "credit"])
            .as_array()
            .unwrap()
            .len(),
        3
    );
    f.bad(&["spec", "show", "credit"]);
    f.bad(&change);
    f.bad(&[
        "spec",
        "set",
        "unfounded",
        "--title",
        "Policy",
        "--text",
        "Policy",
    ]);
    f.bad(&[
        "spec", "set", "loop", "--title", "Policy", "--text", "Policy", "--source", &old,
    ]);
    f.bad(&[
        "memory", "add", "Terms", "--source", "turn/1", "--text", "changed",
    ]);
}

#[test]
fn a_second_project_cannot_read_search_or_cite_the_first() {
    let f = Fixture::new();
    let id = note(&f, "notes/1", "Unshared material.");
    let spec = decide(&f, "confidential", "Unshared rule.", &id);
    let other = f.home.with_file_name("other");
    fs::create_dir(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    git(&other, &["commit", "--allow-empty", "-qm", "Initial"]);
    let path = other.to_str().unwrap();
    f.ok(&["init", path, "--check", "fixture-check full"]);
    f.bad(&["memory", "list"]);
    f.bad(&["spec", "list"]);
    f.bad(&["memory", "read", &id, "--repo", path]);
    f.bad(&["memory", "read", &spec, "--repo", path]);
    assert_eq!(
        f.ok(&["memory", "search", "unshared", "--repo", path]),
        serde_json::json!([])
    );
    assert_eq!(
        f.ok(&["spec", "list", "--repo", path]),
        serde_json::json!([])
    );
    f.bad(&[
        "spec", "set", "new", "--title", "Claim", "--text", "Test", "--source", &id, "--repo", path,
    ]);
    // The first citation succeeds before the foreign one forces a rollback.
    let foreign = f.ok(&[
        "memory",
        "add",
        "Other",
        "--source",
        "notes/1",
        "--text",
        "foreign-marker",
        "--repo",
        path,
    ]);
    let root = f.repo.to_str().unwrap();
    let history = ["spec", "history", "confidential", "--repo", root];
    let before = f.ok(&history);
    f.bad(&[
        "spec",
        "set",
        "confidential",
        "--title",
        "Claim",
        "--text",
        "Rejected",
        "--replaces",
        &spec,
        "--source",
        &id,
        "--source",
        &foreign["id"].to_string(),
        "--repo",
        root,
    ]);
    assert_eq!(f.ok(&history), before);
    assert_eq!(
        f.ok(&["spec", "show", "confidential", "--repo", root])["id"].to_string(),
        spec
    );
    assert_eq!(
        f.ok(&["memory", "read", &id, "--repo", root])["cited_by"],
        serde_json::json!([before[0]["id"]])
    );
    f.bad(&["memory", "list", "--repo", f.home.to_str().unwrap()]);
}

#[test]
fn selected_versions_follow_the_task_through_all_roles_without_private_history() {
    let f = Fixture::new();
    let source = note(
        &f,
        "private-meeting",
        "private-project-marker and hidden discussion",
    );
    let old = decide(&f, "credit", "Provide printed receipts.", &source);
    let other = decide(&f, "refunds", "Unrelated refunds.", &source);
    f.set("capture", "yes");
    let args = [
        "add",
        "fixture task",
        "--research",
        "on",
        "--key",
        "credit-1",
        "--spec",
        &old,
    ];
    let task = f.ok(&args);
    assert_eq!(task["spec_ids"], serde_json::json!([2]));
    let new = f.ok(&[
        "spec",
        "set",
        "credit",
        "--title",
        "Receipt",
        "--text",
        "Email receipts.",
        "--replaces",
        &old,
        "--source",
        &source,
    ]);
    assert_eq!(f.ok(&args)["id"], task["id"]);
    f.bad(&["add", "fixture task", "--key", "credit-1", "--spec", &other]);
    f.bad(&["add", "fixture task", "--spec", &old]);
    f.bad(&["add", "fixture task", "--spec", &source]);
    f.bad(&["add", "fixture task", "--spec", &other, "--spec", &other]);
    assert_eq!(new["state"], "current");
    // The worker consumes the approved snapshot. No memory file is needed.
    fs::rename(f.home.join("memory.sqlite3"), f.home.join("moved.sqlite3")).unwrap();
    let reopened = f.ok(&["show", &task["id"].to_string()]);
    assert_eq!(
        reopened["task"]["specs"],
        serde_json::json!([{
            "id": task["spec_ids"][0], "key": "credit", "title": "Terms", "text": "Provide printed receipts."
        }])
    );
    f.ok(&["resume"]);
    let done = f.once();
    assert_eq!(done["task"]["status"], "done", "{done}");
    assert_eq!(
        done["task"]["specs"][0]["text"],
        "Provide printed receipts."
    );
    assert_eq!(
        f.calls(),
        "usage\nresearch\nusage\nimplement\nquick\nusage\nreview\nfull\n"
    );
    for path in [
        "scan.txt",
        "codex-workspace-write.txt",
        "codex-read-only.txt",
    ] {
        let input = fs::read_to_string(f.bin.join(path)).unwrap();
        assert!(input.contains("Provide printed receipts."), "{path}");
        assert!(input.contains("credit #2"), "{path}");
        for private in [
            "private-project-marker",
            "private-meeting",
            "Unrelated refunds.",
            "Email receipts.",
        ] {
            assert!(!input.contains(private), "{path}");
        }
    }
}

#[test]
fn no_attachment_keeps_old_tasks_and_unrelated_work_private() {
    let f = Fixture::new();
    f.ok(&["implementer", "claude"]);
    let reference = note(&f, "private meeting", "hidden quotation");
    decide(&f, "billing", "unselected policy", &reference);
    f.set("capture", "yes");
    f.ready("ok");
    let saved = f.home.join("queue.json");
    f.edit_state(|s| s["version"] = 8.into());
    let before = fs::read(&saved).unwrap();
    assert_eq!(f.ok(&["spec", "list"]).as_array().unwrap().len(), 1);
    assert_eq!(fs::read(&saved).unwrap(), before);
    assert_eq!(f.once()["task"]["status"], "done");
    for file in ["claude-implementation.txt", "codex-read-only.txt"] {
        let prompt = fs::read_to_string(f.bin.join(file)).unwrap();
        assert!(!prompt.contains("hidden quotation"));
        assert!(!prompt.contains("unselected policy"));
    }
    let live: Value = serde_json::from_slice(&fs::read(saved).unwrap()).unwrap();
    assert_eq!(live["version"], 9);
    assert_eq!(live["tasks"][0]["implementer"], "claude");
}

#[test]
fn originals_provide_local_context_and_a_path_to_the_rules_they_support() {
    let f = Fixture::new();
    let first = note(&f, "plan/1", "Keep the old warranty.");
    let old = decide(&f, "warranty", "One year.", &first);
    let middle = note(&f, "plan/2", "Double it.");
    let new = f.ok(&[
        "spec",
        "set",
        "warranty",
        "--title",
        "Cover",
        "--source",
        &middle,
        "--source",
        &first,
        "--text",
        "Two years.",
        "--replaces",
        &old,
    ]);
    note(&f, "plan/3", "Other question.");
    note(&f, "plan/4", "Too far away.");
    let window = f.ok(&["memory", "read", &middle, "--around", "1"]);
    assert_eq!(window["before"][0]["text"], "Keep the old warranty.");
    assert_eq!(window["record"]["text"], "Double it.");
    assert_eq!(window["record"]["cited_by"][0], new["id"]);
    assert_eq!(window["after"].as_array().unwrap().len(), 1);
    assert_eq!(window["after"][0]["text"], "Other question.");
    f.bad(&["memory", "read", &middle, "--around", "11"]);
    f.bad(&["memory", "read", &old, "--around", "1"]);
    assert_eq!(
        f.ok(&["memory", "read", &first])["cited_by"],
        serde_json::json!([4, 2])
    );
}

#[test]
fn ranged_search_and_verbatim_unicode_survive_fts_punctuation() {
    let f = Fixture::new();
    let word = "Café 生地 — d’été";
    let id = note(&f, "desk/1", word);
    note(&f, "desk/2", "Café");
    let pages: Vec<_> = (0..2)
        .map(|offset| {
            f.ok(&[
                "memory",
                "search",
                "\"Cafe\"",
                "--limit",
                "1",
                "--offset",
                &offset.to_string(),
            ])[0]["id"]
                .clone()
        })
        .collect();
    assert_ne!(pages[0], pages[1]);
    assert_eq!(
        f.ok(&["memory", "search", "生地"])[0]["id"],
        id.parse::<i64>().unwrap()
    );
    assert_eq!(f.ok(&["memory", "read", &id])["text"], word);
    assert_eq!(
        f.ok(&["memory", "search", "cafe OR missing"]),
        serde_json::json!([])
    );
    f.bad(&["memory", "search", "\"*()"]);
    f.bad(&["memory", "list", "--limit", "0"]);
    f.bad(&["memory", "add", "source", "--source", "a", "--text", "   "]);
    f.bad(&[
        "memory",
        "add",
        "source",
        "--source",
        "a",
        "--text",
        "unsafe\u{001b}[0m",
    ]);
    f.bad(&[
        "spec", "set", "bad key", "--title", "Name", "--text", "Policy", "--source", &id,
    ]);
}

#[test]
fn attachments_cannot_overrun_the_budget_or_leak_across_projects() {
    let f = Fixture::new();
    let source = note(&f, "desk/1", "Text");
    let a = decide(&f, "first", &"1".repeat(4096), &source);
    let b = decide(&f, "second", &"2".repeat(4096), &source);
    f.bad(&["add", "fixture task", "--spec", &a, "--spec", &b]);
    f.bad(&[
        "spec",
        "set",
        "too-long",
        "--title",
        "first",
        "--text",
        &"1".repeat(4097),
        "--source",
        &source,
    ]);
    let other = f.home.with_file_name("second");
    fs::create_dir(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    git(&other, &["commit", "--allow-empty", "-qm", "Initial"]);
    let path = other.to_str().unwrap();
    f.ok(&["init", path, "--check", "fixture-check full"]);
    f.bad(&["add", "fixture task", "--repo", path, "--spec", &a]);
    assert_eq!(f.ok(&["list"]), serde_json::json!([]));
}

#[test]
fn memory_refuses_links_and_keeps_the_queue_usable_on_database_errors() {
    let f = Fixture::new();
    let file = f.home.join("memory.sqlite3");
    let target = f.home.join("other-data");
    fs::write(&target, "intact").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&target, &file).unwrap();
    f.bad(&["memory", "list"]);
    fs::remove_file(&file).unwrap();
    fs::hard_link(&target, &file).unwrap();
    f.bad(&["memory", "list"]);
    fs::remove_file(&file).unwrap();
    fs::write(&file, "corrupt").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    f.bad(&["spec", "list"]);
    f.bad(&["add", "fixture task", "--spec", "1"]);
    assert_eq!(fs::read_to_string(&target).unwrap(), "intact");
    f.ready("ok");
    assert_eq!(f.once()["task"]["status"], "done");
}

#[test]
fn capturing_a_brief_is_local_explicit_and_excludes_private_review_and_check_data() {
    let f = Fixture::new();
    f.ok(&[
        "add",
        "fixture task",
        "--prompt",
        "Original  instruction.\nDo not reword.",
        "--accept",
        "Visible credit.",
        "--step",
        "private walkthrough",
    ]);
    assert_eq!(f.ok(&["memory", "list"]), serde_json::json!([]));
    let id = f.ok(&["memory", "capture", "1"])["id"]
        .as_i64()
        .unwrap()
        .to_string();
    assert_eq!(
        f.ok(&["memory", "capture", "1"])["id"],
        id.parse::<i64>().unwrap()
    );
    let data = f.ok(&["memory", "read", &id]);
    assert!(
        data["text"]
            .as_str()
            .unwrap()
            .contains("Original  instruction.\nDo not reword.")
    );
    assert!(data["text"].as_str().unwrap().contains("Visible credit."));
    assert!(!data.to_string().contains("private walkthrough"));
    assert!(!data.to_string().contains("fixture-check"));
    f.bad(&["memory", "capture", "2"]);
    let old = decide(&f, "billing", "Earlier rule", &id);
    let new = f.ok(&[
        "spec",
        "set",
        "billing",
        "--title",
        "Account terms",
        "--text",
        "Replacement rule",
        "--source",
        &id,
        "--replaces",
        &old,
    ]);
    let export = f.ok(&["spec", "export"]);
    assert_eq!(export, serde_json::json!([new]));
    assert!(!export.to_string().contains("Original  instruction."));
    assert_eq!(f.calls(), "");
}

#[test]
fn read_only_planners_need_no_write_access_and_do_not_create_empty_files() {
    let f = Fixture::new();
    let path = f.home.join("memory.sqlite3");
    assert_eq!(f.ok(&["spec", "list"]), serde_json::json!([]));
    assert_eq!(f.ok(&["memory", "search", "credit"]), serde_json::json!([]));
    assert!(
        !path.exists(),
        "read-only inspection created an empty database"
    );
    let id = note(&f, "record/7", "A credit note.");
    let key = decide(&f, "credit", "A credit policy.", &id);
    let original = fs::read(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
    assert_eq!(
        f.ok(&["spec", "show", "credit"])["id"],
        key.parse::<i64>().unwrap()
    );
    assert!(
        f.ok(&["memory", "search", "credit"])
            .as_array()
            .unwrap()
            .len()
            >= 2
    );
    assert_eq!(original, fs::read(&path).unwrap());
}

#[test]
fn concurrent_revisions_have_one_winner_without_forking_the_history() {
    let f = Fixture::new();
    let source = note(&f, "agreement/1", "Keep the delivery window current.");
    let first = decide(&f, "window", "Open at eight.", &source);
    let gate = std::sync::Barrier::new(2);
    let results = thread::scope(|scope| {
        let submit = |text| {
            let mut cmd = f.cmd(&[
                "spec",
                "set",
                "window",
                "--title",
                "Hours",
                "--source",
                &source,
                "--text",
                text,
                "--replaces",
                &first,
            ]);
            gate.wait();
            cmd.output().unwrap()
        };
        let earlier = scope.spawn(move || submit("Open at seven."));
        let later = scope.spawn(move || submit("Open at nine."));
        [earlier.join().unwrap(), later.join().unwrap()]
    });
    assert_eq!(results.iter().filter(|r| r.status.success()).count(), 1);
    let failure = results.iter().find(|r| !r.status.success()).unwrap();
    assert!(String::from_utf8_lossy(&failure.stderr).contains("spec has changed"));
    let history = f.ok(&["spec", "history", "window"]);
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["previous"], history[1]["id"]);
    assert_eq!(history[1]["replaced_by"], history[0]["id"]);
}

#[test]
fn admission_rejects_retired_specs_while_earlier_tasks_keep_their_snapshot() {
    let f = Fixture::new();
    let src = note(&f, "meeting/1", "Customer preference");
    let a = decide(&f, "hours", "Friday hours", &src);
    let b = decide(&f, "delivery", "Friday delivery", &src);
    let queue = [
        "add",
        "fixture task",
        "--key",
        "two-specs",
        "--spec",
        &a,
        "--spec",
        &b,
    ];
    f.ok(&queue);
    let retired = f.ok(&[
        "spec",
        "retire",
        "hours",
        "--reason",
        "Closing on Fridays",
        "--replaces",
        &a,
    ]);
    assert_eq!(f.ok(&queue)["id"], 1);
    f.bad(&[
        "add",
        "fixture task",
        "--key",
        "two-specs",
        "--spec",
        &b,
        "--spec",
        &a,
    ]);
    f.bad(&["add", "fixture task", "--spec", &a]);
    f.bad(&["add", "fixture task", "--spec", &retired["id"].to_string()]);
    let restored = f.ok(&[
        "spec",
        "set",
        "hours",
        "--title",
        "New policy",
        "--text",
        "New hours",
        "--source",
        &src,
        "--replaces",
        &retired["id"].to_string(),
    ]);
    assert_eq!(restored["previous"], retired["id"]);
    assert_eq!(restored["state"], "current");
    let task = f.ok(&["show", "1"]);
    assert_eq!(task["task"]["specs"][0]["text"], "Friday hours");
    assert_eq!(task["task"]["specs"][1]["text"], "Friday delivery");
    for args in [
        &["plan"][..],
        &["list"][..],
        &["status"][..],
        &["audit"][..],
        &["foreman"][..],
    ] {
        let data = f.ok(args).to_string();
        for private in [
            "Friday hours",
            "Customer preference",
            "New policy",
            "Closing on Fridays",
        ] {
            assert!(!data.contains(private), "{args:?} leaked memory");
        }
    }
    assert_eq!(f.calls(), "");
}
