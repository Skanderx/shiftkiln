#[path = "cli/audit.rs"]
mod audit;
#[path = "cli/decisions.rs"]
mod decisions;
#[path = "cli/factory.rs"]
mod factory_cli;
#[path = "cli/memory.rs"]
mod memory_cli;
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use factory_cli::{BenchAction, FactoryAction, bench, factory};
use serde::Serialize;
use serde_json::json;
use shiftkiln::{
    Provider, ReviewEdit, Schedule, Screenshot, State, Status, Store, Submission, Task, Worker,
    local_time, now,
};
use std::{
    io::{self, Read},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Parser)]
#[command(
    version,
    about = "A local queue for coding tasks. Run checks and review on isolated Git branches.",
    after_help = "First run: init --check 'cargo test'  →  add 'Fix the parser'  →  resume  →  run\nThe desktop app also runs the worker. Use --json for scripts and agents."
)]
struct Cli {
    /// Private queue directory. Defaults to the per-user data directory.
    #[arg(long, global = true, env = "SHIFTKILN_HOME")]
    home: Option<PathBuf>,
    /// Print a single JSON value. Errors use stderr and a nonzero exit code.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Find local project sources. Nothing is sent to a provider.
    Memory(memory_cli::Sources),
    /// Read or revise a project requirement with its evidence.
    Spec(memory_cli::Specs),
    /// Plan, queue or evaluate historical cases. Only queue creates work.
    Bench {
        #[command(subcommand)]
        action: BenchAction,
    },
    /// Inspect or install a local Open Factory definition.
    Factory {
        #[command(subcommand)]
        action: FactoryAction,
    },
    /// Register a trusted Git repository and the command that verifies changes.
    Init {
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// One executable with arguments, e.g. 'cargo test --locked'.
        #[arg(long)]
        check: String,
        /// Optional shorter check to catch failures before the full suite.
        #[arg(long)]
        quick: Option<String>,
        /// Let trusted checks send a short failure hint via SHIFTKILN_HINT_FILE.
        #[arg(long)]
        share_check_hints: bool,
        /// Optional trusted command to launch a finished task, e.g. 'open index.html'.
        #[arg(long = "try")]
        try_command: Option<String>,
    },
    /// Queue a task. The title doubles as the instructions when --prompt is omitted.
    Add {
        title: String,
        /// Task context. Use - to read from stdin.
        #[arg(long)]
        prompt: Option<String>,
        /// Attach a current spec ID to this task's model calls. Repeat up to 8 times.
        #[arg(long = "spec")]
        specs: Vec<i64>,
        /// What must be true for this change to count as done.
        #[arg(long)]
        accept: Option<String>,
        /// What a person should do and observe. Repeat for more steps.
        #[arg(long = "step", conflicts_with = "guide_from")]
        steps: Vec<String>,
        /// Reuse a completed task's guide without changing the base commit.
        #[arg(long)]
        guide_from: Option<u64>,
        /// Registered repository. Required if there is more than one.
        #[arg(long)]
        repo: Option<PathBuf>,
        /// Idempotency key unique within a repository.
        #[arg(long)]
        key: Option<String>,
        /// Wait for an approved commit. Repeat for a combined base via integrate.
        #[arg(long)]
        after: Vec<u64>,
        /// Choose the implementer for this task only.
        #[arg(long)]
        implementer: Option<Provider>,
        /// Reject the task if the selected implementer differs from this provider.
        #[arg(long)]
        expect_implementer: Option<Provider>,
        /// Require this effective review policy, including workflow restrictions.
        #[arg(long, value_enum)]
        expect_review: Option<shiftkiln::ReviewMode>,
        /// Reject changes to the expected research selection.
        #[arg(long, value_parser = ["on", "off"])]
        expect_research: Option<String>,
        /// Override light research for this task only. On spends a separate call.
        #[arg(long, value_parser = ["on", "off"])]
        research: Option<String>,
        /// Choose a named route in the imported factory (default if omitted).
        #[arg(long)]
        route: Option<String>,
        /// Require the exact reviewed factory fingerprint.
        #[arg(long)]
        expect_factory: Option<String>,
    },
    /// Pin an existing combined commit for a task with several prerequisites.
    Integrate { id: u64, commit: String },
    /// Show independent branches, their pinned bases and unfinished prerequisites.
    Plan {
        /// Include the first blocker, downstream tasks and resource availability.
        #[arg(long)]
        explain: bool,
    },
    /// Decisions across repositories, ordered by downstream work then age.
    Inbox {
        /// Include optional reviews already in local main or set aside.
        #[arg(long)]
        all: bool,
    },
    /// Inspect local verification and evidence for a task.
    Proof { id: u64 },
    /// Allow two independent Git tasks to overlap. One call per provider and one check at a time.
    Parallel {
        #[arg(value_parser = ["on", "off"])]
        mode: String,
    },
    /// Show the worker, queue, schedule and last measured usage.
    Status,
    /// Inspect a single redacted queue snapshot without starting work.
    Audit,
    /// Summarize recent steps, repairs and reported tokens. Optionally filter by task.
    Stats { id: Option<u64> },
    /// List tasks in queue order, including held and finished tasks.
    List,
    /// Inspect one task, its check logs, branch and recent steps.
    Show { id: u64 },
    /// Launch the verified task worktree with its repository's Try command.
    Try { id: u64 },
    /// View or record a local human review, separate from automated checks.
    Review {
        id: u64,
        #[command(subcommand)]
        edit: Option<ReviewAction>,
    },
    /// Allow the current step to finish and persist a pause across restarts.
    Pause,
    /// Clear manual pause and request a fresh preflight on the next model step.
    Resume,
    /// Set the daily local work window (22:00-07:00) or allow all hours (off).
    Schedule { range: String },
    /// Inspect a local, redacted live brief. A question requires a configured provider.
    Foreman {
        id: Option<u64>,
        /// Ask a single status question. Use - to read it from stdin.
        #[arg(long, requires = "provider")]
        ask: Option<String>,
        /// Must match the foreman in Settings.
        #[arg(long, value_enum, requires = "ask")]
        provider: Option<Provider>,
    },
    /// View or change the foreman and agent defaults for future tasks.
    Agents {
        /// Local status is free. Choose a provider to allow explicit questions.
        #[arg(long, value_enum)]
        foreman: Option<shiftkiln::Foreman>,
        /// Independent starts a separate read-only Codex review. Same-session asks the builder to review its own edits.
        #[arg(long, value_enum)]
        review: Option<shiftkiln::ReviewMode>,
        /// Allow Anthropic to review current and future independent changes while Codex is at its limit.
        #[arg(long, value_parser = ["on", "off"])]
        claude_review_fallback: Option<String>,
        /// Start a separate five-minute read-only scan with Haiku or GPT-6 Luna.
        #[arg(long, value_parser = ["on", "off"])]
        research: Option<String>,
        /// Let the implementer see project review instructions on ungated routes.
        #[arg(long, value_parser = ["on", "off"])]
        include_workflows: Option<String>,
    },
    /// Choose who implements future tasks.
    Implementer { provider: Provider },
    /// Stop starting calls to a provider at this percentage used.
    Limit {
        #[arg(long, value_enum, default_value = "codex")]
        provider: Provider,
        #[arg(value_parser = clap::value_parser!(u8).range(1..=100))]
        percent: u8,
    },
    /// Ask one provider's installed CLI for usage without starting a model.
    Usage {
        #[arg(long, value_enum, default_value = "codex")]
        provider: Provider,
    },
    /// Let the worker recheck a blocked provider. Keep pauses, limits and the other provider intact.
    RetryUsage {
        #[arg(long, value_enum)]
        provider: Provider,
    },
    /// Requeue held work. Questions require --note, which restarts implementation and checks.
    Retry {
        id: u64,
        #[arg(long, default_value = "")]
        note: String,
        /// Queue host checks on existing edits when a file-only agent stopped before testing.
        #[arg(long, conflicts_with = "note")]
        checks: bool,
    },
    /// Cancel queued or held work. Its files stay on disk.
    Cancel { id: u64 },
    /// Run a foreground worker. Respects the saved pause, schedule and usage limit.
    Run {
        /// Process at most one task, returning immediately at any wait.
        #[arg(long)]
        once: bool,
        /// Pause the queue at this Unix second and finish steps already in progress.
        #[arg(long, conflicts_with = "once", value_parser = clap::value_parser!(i64).range(1..))]
        until: Option<i64>,
    },
}

#[derive(Subcommand)]
enum ReviewAction {
    /// Mark a step as verified (numbered from 1).
    Pass { step: usize },
    /// Clear a step.
    Uncheck { step: usize },
    /// Accept this commit locally after checking all steps. Never merges.
    Accept,
    /// Clear the decision and replay this guide.
    Restart,
    /// Set an optional review aside without accepting it.
    Defer,
    /// Return a deferred review to the inbox.
    Restore,
    /// Pin this guide in the new task form for the same repository.
    SaveGuide,
    /// Remove this guide from the new task form.
    UnsaveGuide,
    /// Save or edit a private draft. Nothing is queued.
    Draft {
        #[arg(long)]
        step: usize,
        /// What happened. Use - to read from stdin.
        #[arg(long)]
        note: String,
        /// Keep a local PNG or JPEG copy, never sent to providers.
        #[arg(long, conflicts_with = "remove_screenshot")]
        screenshot: Option<PathBuf>,
        #[arg(long)]
        remove_screenshot: bool,
    },
    /// View the task text, recipients and revision before confirming.
    Preview,
    /// Confirm the exact draft revision shown by preview.
    QueueFix { revision: u64 },
    /// Discard a private draft and its local copy of the screenshot.
    Discard,
}

fn emit(as_json: bool, value: &impl Serialize, message: impl AsRef<str>) -> Result<()> {
    if as_json {
        println!("{}", serde_json::to_string(value)?)
    } else {
        println!("{}", message.as_ref())
    }
    Ok(())
}

fn read_stdin(max: usize, too_long: &str) -> Result<String> {
    let mut text = String::new();
    io::stdin().take(max as u64 + 1).read_to_string(&mut text)?;
    ensure!(text.len() <= max, "{too_long}");
    Ok(text)
}

fn summary(t: &Task, s: &State) -> serde_json::Value {
    json!({"id":t.id,"title":t.title,"project":t.project.root,"key":t.key,"after":t.after,"dependencies":t.dependencies().collect::<Vec<_>>(),
        "status":if s.is_active(t.id) {"running".into()} else {serde_json::to_value(t.status).unwrap()},
        "implementer":t.implementer,"agents":t.agents,"review_mode":t.review_mode(),"review_path":t.review_path(),"reviewer":s.reviewer_for(t, now()),"provider":s.provider_for(t, now()), "waiting_on":s.waiting_on(t, now()),
        "human_review":(t.status == Status::Done).then(||t.human.status()),
        "spec_ids": t.specs.iter().map(|spec| spec.id).collect::<Vec<_>>(),
        "saved_guide":t.human.saved,"factory":t.factory.as_ref().map(|f|f.summary()),"benchmark":t.benchmark.as_ref().map(|b|b.identity()),
        "stage":t.phase.stage(),"phase":t.phase,"needs_input":t.needs_input(),"can_check_edits":t.can_check_edits(),"attempts":t.attempts,"commit":t.commit,"updated_at":t.updated_at})
}

fn plan(store: &Store, as_json: bool, explain: bool) -> Result<()> {
    let s = store.read()?;
    let at = now();
    let graph = explain.then(|| shiftkiln::WaitGraph::new(&s));
    let mut items = Vec::new();
    let mut ready = Vec::new();
    let mut lines = Vec::new();
    for t in s
        .tasks
        .iter()
        .filter(|t| matches!(t.status, Status::Queued | Status::Held))
    {
        let parent = t
            .after
            .filter(|_| t.also_after.is_empty())
            .map(|id| s.dependency(t, id))
            .transpose()?;
        let base = if !t.base.is_empty() {
            Some(t.base.as_str())
        } else {
            t.source_commit
                .as_deref()
                .or_else(|| parent.and_then(|p| p.commit.as_deref()))
        };
        let wait = s.dependency_wait(t);
        let prerequisite = wait
            .filter(|(_, why)| *why != "integration")
            .map(|(id, _)| id);
        let state = if s.is_active(t.id) {
            "running"
        } else if t.status == Status::Held {
            "held"
        } else if let Some((_, reason)) = wait {
            reason
        } else if s.waiting_on(t, at).is_some() {
            "usage"
        } else {
            ready.push(t.id);
            "ready"
        };
        let origin = match (prerequisite, base) {
            _ if state == "integration" => format!("integrate {}", t.id),
            (Some(id), _) => format!("after #{id}"),
            (_, Some(sha)) => sha.chars().take(9).collect(),
            _ => "unknown".into(),
        };
        lines.push(format!(
            "#{:<4} {state:<8} {origin:<12} {} · {}",
            t.id,
            t.branch(),
            t.title
        ));
        let mut item = json!({"id":t.id,"branch":t.branch(),"project":t.project.root,
            "implementer":t.implementer,"agents":t.agents,"review_mode":t.review_mode(),"review_path":t.review_path(),"reviewer":s.reviewer_for(t, now()),
            "title":t.title,"stage":t.phase.stage(),"phase":t.phase,"state":state,"after":t.after,"dependencies":t.dependencies().collect::<Vec<_>>(),"factory":t.factory.as_ref().map(|f|f.summary()),"benchmark":t.benchmark.as_ref().map(|b|b.identity()),
            "base":base,"waiting_for":prerequisite,"waiting_on":s.waiting_on(t, at)});
        if let Some(graph) = &graph {
            let info = s.explain(t, at, graph);
            lines.push(decisions::explanation(&info));
            item["explanation"] = serde_json::to_value(info)?;
        }
        items.push(item);
    }
    let next = s.next_step(at);
    let mode = if s.parallel {
        "Up to two tasks"
    } else {
        "One task at a time"
    };
    let mut output = format!(
        "{mode} · {} ready · {} running",
        ready.len(),
        s.running().count()
    );
    if s.paused {
        output.push_str(" · Paused");
    }
    for line in lines {
        output.push('\n');
        output.push_str(&line);
    }
    output.push_str("\nGive independent changes their own branches. Use --after only when a task needs that commit.");
    if !s.parallel && ready.len() + s.running().count() > 1 {
        output.push_str("\nUse shiftkiln parallel on to overlap independent tasks.");
    }
    let mut report = json!({"parallel":s.parallel,"paused":s.paused,"next_step":next,
        "ready":ready,"running":s.running().map(|a|a.id).collect::<Vec<_>>(),"tasks":items});
    if explain {
        report["capacity"] = decisions::capacity(&s, store.online()?, at, &mut output);
    }
    emit(as_json, &report, output)
}

fn status(store: &Store, as_json: bool) -> Result<()> {
    let s = store.read()?;
    let v = s.overview(store.online()?, now());
    let counts = |status| {
        s.tasks
            .iter()
            .filter(|t| t.status == status && !s.is_active(t.id))
            .count()
    };
    let (queued, held, done) = (
        counts(Status::Queued),
        counts(Status::Held),
        counts(Status::Done),
    );
    let needs_input = s.tasks.iter().filter(|t| t.needs_input()).count();
    let to_review = s.to_review();
    let input = match needs_input {
        0 => String::new(),
        1 => " (1 needs input)".into(),
        n => format!(" ({n} need input)"),
    };
    let mut usage = usage_text(&s, Provider::Codex);
    if s.uses_claude() {
        usage = format!("{}\n{usage}", usage_text(&s, Provider::Claude));
    }
    let hours = s
        .schedule
        .as_ref()
        .map_or_else(|| "All hours".into(), Schedule::label);
    let worker = if v.worker_online { "online" } else { "offline" };
    let deadline = s
        .running()
        .filter_map(|a| a.deadline_at)
        .min()
        .map(|at| format!(" · Due {}", local_time(at)))
        .unwrap_or_default();
    let concurrency = if s.parallel {
        "Up to two tasks"
    } else {
        "One task at a time"
    };
    let msg = format!(
        "{} · {}{deadline}\nWorker {worker} · {hours} local · {concurrency}\nNew tasks · {} implements · {} · Foreman {}\n{usage}\n{queued} queued · {held} held{input} · {done} done · {to_review} to review",
        v.mode.label(),
        v.reason,
        s.implementer.label(),
        s.agents.summary(),
        s.foreman.label()
    );
    emit(
        as_json,
        &json!({"version":s.version,"worker":v,"factories":s.factories.iter().map(|(root,f)|json!({"root":root,"factory":f.summary()})).collect::<Vec<_>>(),"paused":s.paused,"limit":s.codex.limit,"schedule":s.schedule,
        "implementer":s.implementer,"reviewer":s.agents.review.reviewer(s.implementer),"agents":s.agents,"foreman":s.foreman,"claude_review_fallback":s.claude_review_fallback,
        "providers":{"codex":s.codex,"claude":s.claude},
        "usage":s.codex.usage,"queued":queued,"held":held,"needs_input":needs_input,"done":done,"to_review":to_review,"active":s.active,"running":s.running().collect::<Vec<_>>(),"parallel":s.parallel,"projects":s.projects}),
        msg,
    )
}
fn usage_rows(windows: &[shiftkiln::Meter], separator: &str) -> String {
    windows
        .iter()
        .map(|m| {
            let reset = m
                .resets_at
                .map(local_time)
                .unwrap_or_else(|| "unknown".into());
            format!("{} · {}% used · resets {reset}", m.name, m.used)
        })
        .collect::<Vec<_>>()
        .join(separator)
}

fn usage_text(s: &State, provider: Provider) -> String {
    let quota = s.quota(provider);
    let name = provider.label();
    let limit = quota.limit;
    let Some(u) = &quota.usage else {
        return format!(
            "{name} · {limit}% limit · run shiftkiln usage --provider {}",
            name.to_ascii_lowercase()
        );
    };
    measured_usage_text(provider, limit, u)
}

fn measured_usage_text(provider: Provider, limit: u8, u: &shiftkiln::Usage) -> String {
    let name = provider.label();
    let rows = usage_rows(&u.windows, "\n");
    format!(
        "{name} · {limit}% limit · measured {}\n{rows}",
        local_time(u.checked_at)
    )
}

fn review_view(t: &Task) -> serde_json::Value {
    json!({
        "id": t.id, "commit": t.commit, "status": t.human.status(),
        "revision": t.human.revision, "steps": t.guide(), "passed": t.human.passed,
        "saved": t.human.saved, "accepted_at": t.human.accepted_at, "deferred":t.human.deferred,
        "has_screenshot": t.human.has_screenshot(), "fix_id": t.human.fix_id,
    })
}

fn review(store: &Store, id: u64, edit: Option<ReviewAction>, json: bool) -> Result<()> {
    let state = store.read()?;
    let seen = state.task(id)?;
    let commit = seen.finished_commit()?;
    let change = match edit {
        Some(ReviewAction::Draft {
            step,
            mut note,
            screenshot,
            remove_screenshot,
        }) => {
            if note == "-" {
                note = read_stdin(4096, "Note too long")?;
            }
            let screenshot = match screenshot {
                Some(path) => Screenshot::Select(path),
                None if remove_screenshot => Screenshot::Remove,
                None => Screenshot::Keep,
            };
            Some(ReviewEdit::Draft {
                step,
                note,
                screenshot,
            })
        }
        Some(ReviewAction::Discard) => Some(ReviewEdit::Discard),
        Some(ReviewAction::Preview) => {
            let p = seen.fix_preview()?;
            let mut lines = vec![p.title.clone(), p.prompt.clone()];
            for (i, step) in p.steps.iter().enumerate() {
                lines.push(format!("{}. {step}", i + 1));
            }
            if let Some(text) = &p.acceptance {
                lines.push(format!("Acceptance criteria\n{text}"));
            }
            lines.push(format!(
                "{} implements · {} reviews · Screenshots stay local",
                p.implementer.label(),
                if state.claude_review_fallback {
                    "Codex or Claude"
                } else {
                    "Codex"
                }
            ));
            lines.push(format!(
                "To confirm, run shiftkiln review {id} queue-fix {}",
                p.revision
            ));
            let mut preview = serde_json::to_value(&p)?;
            preview["claude_review_fallback"] = json!(state.claude_review_fallback);
            return emit(json, &preview, lines.join("\n"));
        }
        Some(ReviewAction::QueueFix { revision }) => Some(ReviewEdit::QueueFix(revision)),
        Some(ReviewAction::Pass { step }) => Some(ReviewEdit::Step(step, true)),
        Some(ReviewAction::Uncheck { step }) => Some(ReviewEdit::Step(step, false)),
        Some(ReviewAction::Accept) => Some(ReviewEdit::Accept),
        Some(ReviewAction::Restart) => Some(ReviewEdit::Restart),
        Some(ReviewAction::Defer) => Some(ReviewEdit::Defer(true)),
        Some(ReviewAction::Restore) => Some(ReviewEdit::Defer(false)),
        Some(ReviewAction::SaveGuide) => Some(ReviewEdit::SaveGuide(true)),
        Some(ReviewAction::UnsaveGuide) => Some(ReviewEdit::SaveGuide(false)),
        None => None,
    };
    let updated = change.map(|c| store.record(seen, c)).transpose()?;
    let task = updated.as_ref().unwrap_or(seen);
    let mut lines = vec![format!(
        "#{id} · {} · {commit}",
        task.human.status().label()
    )];
    for (i, step) in task.guide().iter().enumerate() {
        let n = i + 1;
        let checked = if task.human.passed.contains(&n) {
            "x"
        } else {
            " "
        };
        lines.push(format!("[{checked}] {n}. {step}"));
    }
    if task.human.draft.is_some() {
        lines.push(format!("Private draft · shiftkiln review {id} preview"));
    }
    if let Some(fix) = task.human.fix_id {
        lines.push(format!("Correction · shiftkiln show {fix}"));
    }
    if task.human.deferred {
        lines.push(format!("Deferred · shiftkiln review {id} restore"));
    }
    if task.human.saved {
        lines.push(format!("Guide saved · add --guide-from {id}"));
    }
    emit(json, &review_view(task), lines.join("\n"))
}

static STOP: AtomicBool = AtomicBool::new(false);
fn watch_signals() -> Result<()> {
    // SAFETY: the handler only sets a static atomic flag. Callers handle cleanup.
    for signal in [libc::SIGINT, libc::SIGTERM] {
        unsafe { signal_hook_registry::register(signal, || STOP.store(true, Ordering::Relaxed)) }
            .context("Could not register shutdown handler")?;
    }
    Ok(())
}

fn execute(cli: Cli) -> Result<()> {
    let auditing = matches!(cli.command, Some(Action::Audit));
    let store = if auditing {
        Store::inspect(cli.home).map_err(|_| anyhow::anyhow!("audit_unavailable"))?
    } else if matches!(
        cli.command,
        Some(
            Action::Inbox { .. }
                | Action::Proof { .. }
                | Action::Plan { explain: true }
                | Action::Memory(_)
                | Action::Spec(_)
        )
    ) {
        Store::inspect(cli.home)?
    } else {
        Store::open(cli.home)?
    };
    let j = cli.json;
    match cli.command.unwrap_or(Action::Status) {
        Action::Memory(args) => args.run(&store, j),
        Action::Spec(args) => args.run(&store, j),
        Action::Factory { action } => factory(&store, action, j),
        Action::Bench { action } => bench(&store, action, j),
        Action::Init {
            repo,
            check,
            quick,
            share_check_hints,
            try_command,
        } => {
            let p = store.register_project(
                &repo,
                &check,
                quick.as_deref(),
                share_check_hints,
                try_command.as_deref(),
            )?;
            let mut msg = format!("Registered {} · Check with {}", p.root.display(), p.check);
            if quick.is_some() && p.quick.is_none() {
                msg.push_str("\nQuick and full checks match. Running the full check once.");
            }
            if let Some(cmd) = &p.try_command {
                msg.push_str(&format!("\nTry finished tasks with {cmd}"));
            }
            if p.share_check_hints {
                msg.push_str("\nFailure hints enabled for new tasks. Keep secrets out of SHIFTKILN_HINT_FILE.");
            }
            msg.push_str("\nQueue work with shiftkiln add 'Task title'");
            emit(j, &p, msg)
        }
        Action::Add {
            title,
            prompt,
            specs,
            accept,
            steps,
            guide_from,
            key,
            after,
            implementer,
            expect_implementer,
            expect_review,
            expect_research,
            research,
            route,
            expect_factory,
            repo,
        } => {
            let details = match prompt.as_deref() {
                Some("-") => read_stdin(32768, "Task description too long")?,
                Some(text) => text.into(),
                None => title.clone(),
            };
            let t = store.submit(Submission {
                repo: repo.as_deref(),
                title: &title,
                prompt: &details,
                specs: &specs,
                acceptance: accept.as_deref(),
                steps: &steps,
                guide_from,
                key: key.as_deref(),
                after: after.first().copied(),
                also_after: after.get(1..).unwrap_or_default(),
                implementer,
                expected: expect_implementer,
                expect_review,
                expect_research: expect_research.map(|v| v == "on"),
                research: research.map(|v| v == "on"),
                route: route.as_deref(),
                expect_factory: expect_factory.as_deref(),
            })?;
            let s = store.read()?;
            // The task is saved. A failed status probe must not look like a
            // failed add, or a caller will queue it twice.
            let status = match store.online() {
                Ok(online) => s.overview(online, now()).reason,
                Err(e) => format!("Worker status unavailable. {e:#}"),
            };
            emit(
                j,
                &summary(&t, &s),
                format!(
                    "#{} · {} · {} · {}\n{status}",
                    t.id,
                    t.status_label(s.is_active(t.id)),
                    t.title,
                    s.role_summary(&t, now()),
                ),
            )
        }
        Action::Integrate { id, commit } => {
            let t = store.integrate(id, &commit)?;
            emit(
                j,
                &summary(&t, &store.read()?),
                format!(
                    "Task #{id} will check the combined commit {commit} before implementation."
                ),
            )
        }
        Action::Plan { explain } => plan(&store, j, explain),
        Action::Inbox { all } => decisions::inbox(&store, j, all),
        Action::Proof { id } => decisions::proof(&store, j, id),
        Action::Parallel { mode } => {
            store.set_parallel(mode == "on")?;
            status(&store, j)
        }
        Action::Audit => audit::run(&store, j).map_err(|_| anyhow::anyhow!("audit_unavailable")),
        Action::Status => status(&store, j),
        Action::Stats { id } => {
            let s = store.read()?;
            if let Some(id) = id {
                s.task(id)?;
            }
            let stats = s.stats(id);
            if j {
                return emit(true, &stats, "");
            }
            let mut lines = vec![
                format!(
                    "Recent steps {} · Legacy {} · {:.1}s active",
                    stats.steps,
                    stats.legacy_steps,
                    stats.elapsed_ms as f64 / 1000.
                ),
                format!(
                    "Commits {} · Repairs requested {} · Repair limits {} · Input requests {}",
                    stats.commits, stats.revisions, stats.revision_limits, stats.needs_input
                ),
                format!(
                    "Check steps {} · Failed {} · {:.1}s checking",
                    stats.checks,
                    stats.failed_checks,
                    stats.check_ms as f64 / 1000.
                ),
                format!(
                    "Research {:.1}s · Implement {:.1}s · Quick {:.1}s · Review {:.1}s · Full {:.1}s · Integration {:.1}s",
                    stats.research_ms as f64 / 1000.,
                    stats.implementation_ms as f64 / 1000.,
                    stats.quick_check_ms as f64 / 1000.,
                    stats.review_ms as f64 / 1000.,
                    stats.full_check_ms as f64 / 1000.,
                    stats.integration_ms as f64 / 1000.
                ),
                format!(
                    "Provider limits {} · Step errors {} · Interruptions {}",
                    stats.limits, stats.failures, stats.interruptions
                ),
            ];
            if let Some(verdicts) = stats.verification.description() {
                lines.push(verdicts);
            }
            for (label, p) in [
                ("Claude", &stats.providers.claude),
                ("Codex", &stats.providers.codex),
            ] {
                if p.attempts == 0 {
                    continue;
                }
                let tokens = p.tokens.map_or_else(
                    || "No token data".to_string(),
                    |n| {
                        format!(
                            "Tokens {} in / {} out ({} of {} reported)",
                            n.input, n.output, p.reports, p.attempts
                        )
                    },
                );
                lines.push(format!(
                    "{label} · Calls {} · Research {} · Independent reviews {} · Self-reviews {} · {:.1}s · {tokens}",
                    p.attempts, p.research,
                    p.reviews, p.self_reviews,
                    p.elapsed_ms as f64 / 1000.
                ));
            }
            emit(j, &stats, lines.join("\n"))
        }
        Action::List => {
            let s = store.read()?;
            let mut lines = vec![];
            for t in &s.tasks {
                let state = t.status_label(s.is_active(t.id));
                let wait = s
                    .waiting_on(t, now())
                    .map_or(String::new(), |p| format!(" · Waiting for {}", p.label()));
                let human = if t.status == Status::Done {
                    format!(" · {}", t.human.status().label())
                } else {
                    String::new()
                };
                lines.push(format!(
                    "#{}  {state:<10} {:<12} {} implements · {} · {}{wait}{human}",
                    t.id,
                    t.phase.step_label(),
                    t.implementer.label(),
                    t.project.name(),
                    t.title
                ))
            }
            if lines.is_empty() {
                lines.push("No tasks yet. Use shiftkiln add 'Task title'.".into())
            }
            emit(
                j,
                &s.tasks.iter().map(|t| summary(t, &s)).collect::<Vec<_>>(),
                lines.join("\n"),
            )
        }
        Action::Show { id } => {
            let s = store.read()?;
            let t = s.task(id)?;
            let logs = store.logs(id);
            let dir = store.worktree(id);
            let events = s.events.iter().filter(|e| e.id == id).collect::<Vec<_>>();
            let mut lines = vec![
                format!(
                    "#{} · {} · {}",
                    id,
                    t.title,
                    t.status_label(s.is_active(id))
                ),
                format!(
                    "{} · {} implementation {}",
                    t.phase.step_label(),
                    t.attempts,
                    if t.attempts == 1 { "call" } else { "calls" }
                ),
                s.role_summary(t, now()),
                t.prompt.clone(),
                format!(
                    "Branch {}\nWorktree {}\nCheck logs {}",
                    t.branch(),
                    dir.display(),
                    logs.display()
                ),
            ];
            for spec in &t.specs {
                lines.push(format!(
                    "Attached spec {} #{}  {}\n{}",
                    spec.key, spec.id, spec.title, spec.text
                ));
            }
            if let Some(f) = &t.factory {
                lines.push(format!("{} · {} · {}", f.name, f.route.name, f.fingerprint));
                if let Some(gate) = t.acceptance_gate() {
                    lines.push(format!("Accept before dependents start · {gate}"));
                }
            }
            if let Some(criteria) = &t.acceptance {
                lines.push(format!("Acceptance criteria\n{criteria}"));
            }
            if let Some(question) = &t.previous_question {
                lines.push(format!("Previous question\n{question}"));
            }
            if !t.guidance.is_empty() {
                lines.push(format!("Owner clarification\n{}", t.guidance));
            }
            if let Some(blocker) = &t.blocker {
                let action = if t.needs_input() {
                    format!("Answer with shiftkiln retry {id} --note 'Your answer'")
                } else if t.can_check_edits() {
                    format!(
                        "No answer needed. Queue checks on existing edits with shiftkiln retry {id} --checks"
                    )
                } else {
                    format!("Technical stop. Fix the issue, then run shiftkiln retry {id}")
                };
                lines.push(format!("{action}\n{}", blocker.message()));
            }
            if let Some(provider) = s.waiting_on(t, now()) {
                lines.push(format!("Waiting for {} usage", provider.label()));
            }
            if !t.base.is_empty() {
                lines.push(format!("Base {}", t.base));
            } else if let Some(base) = &t.source_commit {
                lines.push(format!("Base {base}"));
            }
            if t.after.is_some() {
                let parents = t
                    .dependencies()
                    .map(|p| format!("#{p}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                lines.push(format!("Prerequisites {parents}"));
                if let Some((parent, why)) = s.dependency_wait(t) {
                    lines.push(match why {
                        "integration"=>format!("Pin a commit with all prerequisites using shiftkiln integrate {id} <commit>"),
                        "approval"=>format!("Waiting for acceptance of #{parent}"),
                        _=>format!("Waiting for #{parent}"),
                    });
                }
            }
            if let Some(b) = &t.benchmark {
                lines.push(format!(
                    "Benchmark {} · {} / {} · {}",
                    b.run, b.suite, b.case, b.variant
                ));
            }
            if let Some(sha) = &t.commit {
                lines.push(format!("Commit {sha}"))
            }
            if t.blocker.is_none() && !t.note.is_empty() {
                lines.push(t.note.clone());
            }
            for item in [&t.implementation, &t.review, &t.local_failure] {
                if !item.is_empty() {
                    lines.push(item.clone())
                }
            }
            for e in &events {
                lines.push(format!(
                    "{}  {}  {}s  {}",
                    local_time(e.at),
                    e.phase.step_label(),
                    e.seconds,
                    e.message
                ))
            }
            // Agents only need the log directory. Avoid sending local check output to a model.
            let mut task = serde_json::to_value(t)?;
            let fields = task.as_object_mut().context("Unexpected task record")?;
            fields.remove("local_failure");
            fields.remove("research_notes");
            fields.remove("human");
            fields.insert("stage".into(), json!(t.phase.stage()));
            fields.insert(
                "factory".into(),
                json!(t.factory.as_ref().map(|f| f.summary())),
            );
            fields.insert(
                "dependencies".into(),
                json!(t.dependencies().collect::<Vec<_>>()),
            );
            if let Some((dependency, reason)) = s.dependency_wait(t) {
                fields.insert(
                    "dependency_wait".into(),
                    json!({"id":dependency,"reason":reason}),
                );
            }
            if t.status == Status::Done {
                fields.insert("human".into(), review_view(t));
                lines.push(format!(
                    "Human review · {} · shiftkiln review {id}",
                    t.human.status().label()
                ));
            }
            emit(
                j,
                &json!({
                    "task":task,"needs_input":t.needs_input(),"can_check_edits":t.can_check_edits(),
                    "reviewer":s.reviewer_for(t, now()),"review_path":t.review_path(),"review_mode":t.review_mode(), "provider":s.provider_for(t, now()), "waiting_on":s.waiting_on(t, now()),
                    "active":s.active_for(id),
                    "events":events,
                    "branch":t.branch(),
                    "worktree":dir,
                    "logs":logs
                }),
                lines.join("\n"),
            )
        }
        Action::Review { id, edit } => review(&store, id, edit, j),
        Action::Try { id } => {
            watch_signals()?;
            let trial = store.trial(&store.read()?, id)?;
            store.launch(&trial, &STOP)?;
            emit(
                j,
                &trial,
                format!(
                    "Try finished for #{id} · {}\nLog {}",
                    trial.commit,
                    trial.log.display()
                ),
            )
        }
        Action::Pause => {
            store.set_paused(true)?;
            status(&store, j)
        }
        Action::Resume => {
            store.set_paused(false)?;
            status(&store, j)
        }
        Action::Schedule { range } => {
            store.set_schedule(if range == "off" {
                None
            } else {
                Some(range.parse()?)
            })?;
            status(&store, j)
        }
        Action::Foreman { id, ask, provider } => {
            if let (Some(mut question), Some(p)) = (ask, provider) {
                if question == "-" {
                    question = read_stdin(1024, "Question too long.")?;
                }
                let answer = store.ask_foreman(p, id, &question)?;
                emit(j, &answer, &answer.answer)
            } else {
                let brief = store.read()?.brief(store.online()?, id, now())?;
                emit(j, &brief, brief.lines().join("\n"))
            }
        }
        Action::Agents {
            review,
            claude_review_fallback,
            research,
            include_workflows,
            foreman,
        } => {
            let before = store.read()?.preferences();
            let mut edited = before.clone();
            if let Some(v) = foreman {
                edited.foreman = v;
            }
            if let Some(v) = claude_review_fallback {
                edited.claude_review_fallback = v == "on";
            }
            if let Some(mode) = review {
                edited.agents.review = mode;
            }
            if let Some(v) = research {
                edited.agents.research = v == "on";
            }
            if let Some(v) = include_workflows {
                edited.agents.include_workflows = v == "on";
            }
            if before != edited {
                store.configure(&before, edited)?;
            }
            let state = store.read()?;
            let mut agents = serde_json::to_value(state.agents)?;
            agents["foreman"] = json!(state.foreman);
            agents["claude_review_fallback"] = json!(state.claude_review_fallback);
            emit(
                j,
                &agents,
                format!(
                    "{} · Foreman {} · Claude review fallback {}",
                    state.agents.summary(),
                    state.foreman.label(),
                    if state.claude_review_fallback {
                        "on"
                    } else {
                        "off"
                    }
                ),
            )
        }
        Action::Implementer { provider } => {
            store.set_implementer(provider)?;
            status(&store, j)
        }
        Action::Limit { provider, percent } => {
            store.set_provider_limit(provider, percent)?;
            status(&store, j)
        }
        Action::Usage { provider } => {
            let (u, limit) = store.refresh_with_limit(provider)?;
            emit(
                j,
                &json!({"provider":provider,"checked_at":u.checked_at,"windows":u.windows}),
                measured_usage_text(provider, limit, &u),
            )
        }
        Action::RetryUsage { provider } => {
            store.retry_usage(provider)?;
            status(&store, j)
        }
        Action::Retry { id, note, checks } => {
            let t = if checks {
                store.check_edits(id)?
            } else {
                store.retry(id, &note)?
            };
            emit(
                j,
                &summary(&t, &store.read()?),
                if checks {
                    format!("Queued existing edits on #{id} for checks and independent review.")
                } else {
                    format!("Queued #{id} for retry.")
                },
            )
        }
        Action::Cancel { id } => {
            let t = store.cancel(id)?;
            emit(
                j,
                &summary(&t, &store.read()?),
                format!("Cancelled #{id}. Files retained."),
            )
        }
        Action::Run { once, until } => {
            watch_signals()?;
            let w = Worker::acquire(store.clone())?;
            if once {
                w.once(&STOP)?;
            } else {
                if !j {
                    status(&store, false)?;
                    eprintln!("Watching the queue. Control-C stops after the current step.");
                }
                w.serve_until(&STOP, until)?;
            }
            drop(w);
            status(&store, j)
        }
    }
}

fn main() -> std::process::ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) if error.use_stderr() && std::env::args_os().skip(1).any(|s| s == "--json") => {
            eprintln!("{}", json!({"error":error.to_string().trim()}));
            return std::process::ExitCode::from(2);
        }
        Err(error) => error.exit(),
    };
    let j = cli.json;
    if let Err(e) = execute(cli) {
        let message = format!("{e:#}");
        if j {
            eprintln!("{}", json!({"error":message}));
        } else {
            eprintln!("shiftkiln: {message}");
        }
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
