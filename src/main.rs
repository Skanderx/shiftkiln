use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use serde::Serialize;
use serde_json::json;
use shiftkiln::{
    Provider, REVIEWER, Schedule, State, Status, Store, Submission, Task, Worker, local_time, now,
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
    },
    /// Queue a task. The title doubles as the instructions when --prompt is omitted.
    Add {
        title: String,
        /// Task context. Use - to read from stdin.
        #[arg(long)]
        prompt: Option<String>,
        /// What must be true for this change to count as done.
        #[arg(long)]
        accept: Option<String>,
        /// Registered repository. Required if there is more than one.
        #[arg(long)]
        repo: Option<PathBuf>,
        /// Idempotency key unique within a repository.
        #[arg(long)]
        key: Option<String>,
        /// Start from the approved commit of another task in this repository.
        #[arg(long)]
        after: Option<u64>,
        /// Reject the task if the selected implementer differs from this provider.
        #[arg(long)]
        expect_implementer: Option<Provider>,
    },
    /// Show the worker, queue, schedule and last measured usage.
    Status,
    /// Summarize recent steps, repairs and reported tokens. Optionally filter by task.
    Stats { id: Option<u64> },
    /// List tasks in queue order, including held and finished tasks.
    List,
    /// Inspect one task, its check logs, branch and recent steps.
    Show { id: u64 },
    /// Allow the current step to finish and persist a pause across restarts.
    Pause,
    /// Clear manual pause and request a fresh preflight on the next model step.
    Resume,
    /// Set the daily local work window (22:00-07:00) or allow all hours (off).
    Schedule { range: String },
    /// Choose who implements future tasks. Codex reviews every task.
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
    /// Requeue held work. A new note requests a fresh implementation and checks.
    Retry {
        id: u64,
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Cancel queued or held work. Its files stay on disk.
    Cancel { id: u64 },
    /// Run a foreground worker. Respects the saved pause, schedule and usage limit.
    Run {
        /// Process at most one task, returning immediately at any wait.
        #[arg(long)]
        once: bool,
    },
}

fn emit(as_json: bool, value: &impl Serialize, message: impl AsRef<str>) -> Result<()> {
    if as_json {
        println!("{}", serde_json::to_string(value)?)
    } else {
        println!("{}", message.as_ref())
    }
    Ok(())
}

fn summary(t: &Task, s: &State) -> serde_json::Value {
    json!({"id":t.id,"title":t.title,"project":t.project.root,"key":t.key,"after":t.after,
        "status":if s.is_active(t.id) {"running".into()} else {serde_json::to_value(t.status).unwrap()},
        "implementer":t.implementer,"reviewer":REVIEWER,"provider":t.provider(), "waiting_on":s.waiting_on(t, now()),
        "phase":t.phase,"needs_input":t.blocker.is_some(),"attempts":t.attempts,"commit":t.commit,"updated_at":t.updated_at})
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
    let needs_input = s.tasks.iter().filter(|t| t.blocker.is_some()).count();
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
        .active
        .as_ref()
        .and_then(|a| a.deadline_at)
        .map(|at| format!(" · Due {}", local_time(at)))
        .unwrap_or_default();
    let msg = format!(
        "{} · {}{deadline}\nWorker {worker} · {hours} local\nNew tasks · {} implements · Codex reviews\n{usage}\n{queued} queued · {held} held{input} · {done} done",
        v.mode.label(),
        v.reason,
        s.implementer.label()
    );
    emit(
        as_json,
        &json!({"version":s.version,"worker":v,"paused":s.paused,"limit":s.codex.limit,"schedule":s.schedule,
        "implementer":s.implementer,"reviewer":REVIEWER,
        "providers":{"codex":s.codex,"claude":s.claude},
        "usage":s.codex.usage,"queued":queued,"held":held,"needs_input":needs_input,"done":done,"active":s.active,"projects":s.projects}),
        msg,
    )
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
    let rows = u
        .windows
        .iter()
        .map(|m| {
            let reset = m
                .resets_at
                .map(local_time)
                .unwrap_or_else(|| "unknown".into());
            format!("{} · {}% used · resets {reset}", m.name, m.used)
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "{name} · {limit}% limit · measured {}\n{rows}",
        local_time(u.checked_at)
    )
}

static STOP: AtomicBool = AtomicBool::new(false);
fn execute(cli: Cli) -> Result<()> {
    let store = Store::open(cli.home)?;
    let j = cli.json;
    match cli.command.unwrap_or(Action::Status) {
        Action::Init {
            repo,
            check,
            quick,
            share_check_hints,
        } => {
            let p =
                store.register_with_hints(&repo, &check, quick.as_deref(), share_check_hints)?;
            let mut msg = format!("Registered {} · Check with {}", p.root.display(), p.check);
            if quick.is_some() && p.quick.is_none() {
                msg.push_str("\nQuick and full checks match. Running the full check once.");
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
            accept,
            key,
            after,
            expect_implementer,
            repo,
        } => {
            let details = match prompt.as_deref() {
                Some("-") => {
                    let mut text = String::new();
                    io::stdin().take(32769).read_to_string(&mut text)?;
                    ensure!(text.len() <= 32768, "Task description too long");
                    text
                }
                Some(text) => text.into(),
                None => title.clone(),
            };
            let t = store.submit(Submission {
                repo: repo.as_deref(),
                title: &title,
                prompt: &details,
                acceptance: accept.as_deref(),
                key: key.as_deref(),
                after,
                expected: expect_implementer,
            })?;
            let s = store.read()?;
            emit(
                j,
                &summary(&t, &s),
                format!(
                    "#{} · {} · {} · {} implements · Codex reviews\n{}",
                    t.id,
                    t.status_label(s.is_active(t.id)),
                    t.title,
                    t.implementer.label(),
                    s.overview(store.online()?, now()).reason
                ),
            )
        }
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
                    "Provider limits {} · Step errors {} · Interruptions {}",
                    stats.limits, stats.failures, stats.interruptions
                ),
            ];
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
                    "{label} · Attempts {} · Reviews {} · {:.1}s · {tokens}",
                    p.attempts,
                    p.reviews,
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
                lines.push(format!(
                    "#{}  {state:<10} {:<12} {} implements · {} · {}{wait}",
                    t.id,
                    t.phase.label(),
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
                    t.phase.label(),
                    t.attempts,
                    if t.attempts == 1 { "call" } else { "calls" }
                ),
                format!("{} implements · Codex reviews", t.implementer.label()),
                t.prompt.clone(),
                format!(
                    "Branch {}\nWorktree {}\nCheck logs {}",
                    t.branch(),
                    dir.display(),
                    logs.display()
                ),
            ];
            if let Some(criteria) = &t.acceptance {
                lines.push(format!("Acceptance criteria\n{criteria}"));
            }
            if let Some(question) = &t.previous_question {
                lines.push(format!("Previous question\n{question}"));
            }
            if !t.guidance.is_empty() {
                lines.push(format!("Owner clarification\n{}", t.guidance));
            }
            if t.blocker.is_some() {
                lines.push(format!(
                    "Answer with shiftkiln retry {id} --note 'Your answer'"
                ));
            }
            if let Some(provider) = s.waiting_on(t, now()) {
                lines.push(format!("Waiting for {} usage", provider.label()));
            }
            if !t.base.is_empty() {
                lines.push(format!("Base {}", t.base));
            } else if let Some(base) = &t.source_commit {
                lines.push(format!("Base {base}"));
            } else if let Some(parent) = t.after {
                lines.push(format!("Builds on task #{parent}"));
            }
            if let Some(sha) = &t.commit {
                lines.push(format!("Commit {sha}"))
            }
            for item in [&t.note, &t.implementation, &t.review, &t.local_failure] {
                if !item.is_empty() {
                    lines.push(item.clone())
                }
            }
            for e in &events {
                lines.push(format!(
                    "{}  {}  {}s  {}",
                    local_time(e.at),
                    e.phase.label(),
                    e.seconds,
                    e.message
                ))
            }
            // Agents only need the log directory. Avoid sending local check output to a model.
            let mut task = serde_json::to_value(t)?;
            if let Some(fields) = task.as_object_mut() {
                fields.remove("local_failure");
            }
            emit(
                j,
                &json!({
                    "task":task,
                    "reviewer":REVIEWER, "provider":t.provider(), "waiting_on":s.waiting_on(t, now()),
                    "active":s.active.as_ref().filter(|a| a.id == id),
                    "events":events,
                    "branch":t.branch(),
                    "worktree":dir,
                    "logs":logs
                }),
                lines.join("\n"),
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
        Action::Implementer { provider } => {
            store.set_implementer(provider)?;
            status(&store, j)
        }
        Action::Limit { provider, percent } => {
            store.set_provider_limit(provider, percent)?;
            status(&store, j)
        }
        Action::Usage { provider } => {
            let u = store.refresh(provider)?;
            emit(
                j,
                &json!({"provider":provider,"checked_at":u.checked_at,"windows":u.windows}),
                usage_text(&store.read()?, provider),
            )
        }
        Action::Retry { id, note } => {
            let t = store.retry(id, &note)?;
            emit(
                j,
                &summary(&t, &store.read()?),
                format!("Queued #{id} for retry."),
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
        Action::Run { once } => {
            // SAFETY: the handler only sets a static atomic flag. The worker
            // finishes its active step and releases its file lease normally.
            for signal in [libc::SIGINT, libc::SIGTERM] {
                unsafe {
                    signal_hook_registry::register(signal, || STOP.store(true, Ordering::Relaxed))
                }
                .context("Could not register shutdown handler")?;
            }
            let w = Worker::acquire(store.clone())?;
            if once {
                w.once(&STOP)?;
            } else {
                if !j {
                    status(&store, false)?;
                    eprintln!("Watching the queue. Control-C stops after the current step.");
                }
                w.serve(&STOP)?;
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
