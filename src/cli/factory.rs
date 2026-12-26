//! Project factory and replay commands. Only queueing creates new tasks.
use super::emit;
use anyhow::{Result, ensure};
use clap::Subcommand;
use serde_json::json;
use shiftkiln::{Provider, Store};
use std::path::PathBuf;

#[derive(clap::Args)]
pub(super) struct Selection {
    suite: String,
    #[arg(long)]
    variant: Option<String>,
    #[arg(long)]
    case: Option<String>,
    #[arg(long, default_value = ".")]
    repo: PathBuf,
}

impl Selection {
    fn plan(&self, store: &Store) -> Result<shiftkiln::ReplayPlan> {
        store.plan_replay(
            &self.repo,
            &self.suite,
            self.variant.as_deref(),
            self.case.as_deref(),
        )
    }
}

#[derive(Subcommand)]
pub(super) enum BenchAction {
    /// Save a private, unactivated regression case pinned to a task's starting commit.
    Draft { id: u64 },
    /// Check all pins locally without creating any tasks or contacting a provider.
    Plan(Selection),
    /// Queue one configuration. Reuse a run name to avoid duplicate work.
    Queue {
        #[command(flatten)]
        selection: Selection,
        #[arg(long)]
        run: String,
        /// Require the exact fingerprint in the preview.
        #[arg(long)]
        expect: Option<String>,
        /// Match the trusted check registration seen during preview.
        #[arg(long)]
        expect_checks: Option<String>,
        #[arg(long)]
        expect_implementer: Option<Provider>,
    },
    /// Compare the same cases on matching commits and trusted checks.
    Compare {
        baseline: String,
        candidate: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
    },
    /// Inspect recorded trials. Scoring is local and creates no sessions.
    Report {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        run: Option<String>,
        #[arg(long)]
        score: bool,
    },
}

fn trial_label(row: &serde_json::Value) -> String {
    let mut label = format!("#{}", row["task"]);
    if row["owner_clarification"] == true {
        label.push_str(" (owner clarification)");
    }
    label
}

pub(super) fn bench(store: &Store, action: BenchAction, j: bool) -> Result<()> {
    match action {
        BenchAction::Draft { id } => {
            let dir = store.draft_regression(id)?;
            emit(
                j,
                &json!({"task":id,"directory":dir,"activated":false}),
                format!(
                    "Private draft · {}\nReview notes.json before importing any case. No replay queued.",
                    dir.display()
                ),
            )
        }
        BenchAction::Plan(selection) => {
            let plan = selection.plan(store)?;
            let mut lines = vec![format!(
                "{} · {} · {} implements · Codex reviews\nFactory {}\nChecks {}",
                plan.suite,
                plan.variant,
                plan.implementer.label(),
                plan.fingerprint,
                plan.checks
            )];
            for task in &plan.tasks {
                let gate = if task.requires_acceptance {
                    " · acceptance required"
                } else {
                    ""
                };
                lines.push(format!(
                    "{} · {} · {}{gate}\n{} · {}",
                    task.case, task.title, task.route, task.base, plan.suite
                ));
            }
            lines.push("Preview only. No new tasks.".into());
            emit(j, &plan, lines.join("\n"))
        }
        BenchAction::Queue {
            selection,
            run,
            expect,
            expect_checks,
            expect_implementer,
        } => {
            let plan = selection.plan(store)?;
            ensure!(
                expect.as_deref().is_none_or(|v| v == plan.fingerprint)
                    && expect_checks.as_deref().is_none_or(|v| v == plan.checks)
                    && expect_implementer.is_none_or(|p| p == plan.implementer),
                "The factory, implementer or checks changed. Preview the run again."
            );
            let ids = store.queue_replay(&plan, &run)?;
            let labels = ids
                .iter()
                .map(|id| format!("#{id}"))
                .collect::<Vec<_>>()
                .join(", ");
            emit(
                j,
                &json!({"run":run,"ids":ids,"plan":plan}),
                format!("{run} · {labels}\nQueue controls and usage limits are unchanged."),
            )
        }
        BenchAction::Compare {
            baseline,
            candidate,
            repo,
        } => {
            let pairs = store.compare_replays(&repo, &baseline, &candidate)?;
            let mut lines = vec![format!(
                "{baseline} → {candidate} · {} matched cases",
                pairs.len()
            )];
            for pair in &pairs {
                let a = &pair["baseline"];
                let b = &pair["candidate"];
                let label = pair["case"].as_str().unwrap_or_default();
                let detail = if pair["delta"].is_null() {
                    format!(
                        "{} → {} · no comparison until both commits are verified",
                        a["status"].as_str().unwrap_or_default(),
                        b["status"].as_str().unwrap_or_default()
                    )
                } else {
                    format!(
                        "{} → {} calls · {} → {} repairs · {} → {} ms",
                        a["model_calls"],
                        b["model_calls"],
                        a["stats"]["revisions"],
                        b["stats"]["revisions"],
                        a["stats"]["elapsed_ms"],
                        b["stats"]["elapsed_ms"]
                    )
                };
                lines.push(format!(
                    "{label} · {} → {} · {detail}",
                    trial_label(a),
                    trial_label(b)
                ));
            }
            emit(
                j,
                &json!({"baseline":baseline,"candidate":candidate,"pairs":pairs}),
                lines.join("\n"),
            )
        }
        BenchAction::Report { repo, run, score } => {
            let trials = store.benchmark_report(&repo, run.as_deref(), score)?;
            let mut lines = vec![format!("{} benchmark trials", trials.len())];
            for row in &trials {
                let text = |k: &str| row[k].as_str().unwrap_or("—");
                let stats = &row["stats"];
                let mut line = format!(
                    "{} · {} · {} / {} · {} · {} · {} ms · {} repairs",
                    trial_label(row),
                    text("run"),
                    text("suite"),
                    text("case"),
                    text("variant"),
                    text("status"),
                    stats["elapsed_ms"],
                    stats["revisions"]
                );
                let total = |field: &str| {
                    ["codex", "claude"]
                        .iter()
                        .map(|p| stats["providers"][p][field].as_u64().unwrap_or_default())
                        .sum::<u64>()
                };
                line.push_str(&format!(
                    " · {} checks · {} model calls · {} token reports",
                    stats["checks"],
                    total("attempts"),
                    total("reports")
                ));
                if score {
                    for (key, label) in [
                        ("verified", "verified"),
                        ("first_pass", "first pass"),
                        ("accepted", "accepted"),
                    ] {
                        let verdict = match row["score"][key].as_bool() {
                            Some(true) => "yes",
                            Some(false) => "no",
                            None => "pending",
                        };
                        line.push_str(&format!(" · {label} {verdict}"));
                    }
                }
                lines.push(line);
            }
            emit(j, &json!({"trials":trials}), lines.join("\n"))
        }
    }
}

#[derive(Subcommand)]
pub(super) enum FactoryAction {
    /// Activate a snapshot for future tasks. Only import trusted instructions.
    Import {
        #[arg(default_value = ".shiftkiln")]
        directory: PathBuf,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        expect: Option<String>,
    },
    /// Show the pinned factory and routes for a registered repository.
    Show {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
    },
    /// Write a copy of only the definition to a new folder.
    Export {
        directory: PathBuf,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
    },
    /// Disable the factory for future tasks. Keep existing work intact.
    Remove {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
    },
    /// Create a new editable factory directory, without activating it.
    Init {
        #[arg(long)]
        repository: String,
        #[arg(default_value = ".shiftkiln")]
        directory: PathBuf,
    },
    /// Validate files and references offline. No registration is required.
    Validate {
        #[arg(default_value = ".shiftkiln")]
        directory: PathBuf,
    },
}

pub(super) fn factory(store: &Store, action: FactoryAction, j: bool) -> Result<()> {
    let config = match action {
        FactoryAction::Import {
            directory,
            repo,
            expect,
        } => {
            let config = shiftkiln::Factory::load(&directory)?;
            ensure!(
                expect.as_deref().is_none_or(|s| s == config.fingerprint),
                "Files changed. Validate them again."
            );
            store.set_factory(&repo, Some(config.clone()), None)?;
            config
        }
        FactoryAction::Show { repo } => store.factory(&repo)?,
        FactoryAction::Export { directory, repo } => {
            let config = store.factory(&repo)?;
            config.export(&directory)?;
            config
        }
        FactoryAction::Remove { repo } => {
            store.set_factory(&repo, None, None)?;
            return emit(
                j,
                &json!({"removed":true}),
                "Factory disabled. Existing tasks keep their workflow.",
            );
        }
        FactoryAction::Init {
            repository,
            directory,
        } => shiftkiln::Factory::init(&repository, &directory)?,
        FactoryAction::Validate { directory } => shiftkiln::Factory::load(&directory)?,
    };
    let mut lines = vec![format!(
        "{} · Open Factory {} · {}\n{}",
        config.name, config.schema_version, config.repository, config.fingerprint
    )];
    for r in &config.routes {
        let gate = if r.gate.is_some() {
            " · accept before dependents"
        } else {
            ""
        };
        lines.push(format!(
            "{} · {} ({}) → checks → {} (Codex){gate}",
            r.name,
            r.implement_worker,
            r.implementer.map_or("owner default", Provider::label),
            r.review_worker
        ));
    }
    for (id, s) in &config.suites {
        let variants = s
            .variants
            .iter()
            .map(|v| v.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("Suite {id} · {} cases · {variants}", s.cases.len()));
    }
    emit(j, &config.summary(), lines.join("\n"))
}
