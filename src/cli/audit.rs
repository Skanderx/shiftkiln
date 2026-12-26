use anyhow::Result;
use serde::Serialize;
use shiftkiln::{Active, Phase, State, Status, Store, Task, now};

#[derive(Serialize)]
struct Finding {
    class: &'static str,
    reason: &'static str,
    task: Option<u64>,
    phase: Option<Phase>,
    related: Option<u64>,
    related_phase: Option<Phase>,
    next: &'static str,
}

impl Finding {
    fn new(class: &'static str, reason: &'static str, next: &'static str) -> Self {
        Self {
            class,
            reason,
            task: None,
            phase: None,
            related: None,
            related_phase: None,
            next,
        }
    }

    fn at(mut self, id: u64, phase: Phase) -> Self {
        self.task = Some(id);
        self.phase = Some(phase);
        self
    }

    fn with(mut self, id: u64, phase: Option<Phase>) -> Self {
        self.related = Some(id);
        self.related_phase = phase;
        self
    }
}

fn anomaly(reason: &'static str) -> Finding {
    Finding::new(
        "anomaly",
        reason,
        "Ask the owner to compare task and claim records",
    )
}

fn wait(reason: &'static str) -> Finding {
    Finding::new("wait", reason, "No further inspection needed")
}

fn claim(state: &State, active: &Active, online: bool, at: i64) -> Finding {
    let Ok(task) = state.task(active.id) else {
        return anomaly("missing_task");
    };
    if task.status != Status::Queued {
        return anomaly("claim_not_queued");
    }
    if task.phase != active.phase {
        return anomaly("claim_phase_mismatch");
    }
    if !online {
        return Finding::new(
            "recovery",
            "offline_claim",
            "Ask the owner to inspect worker recovery",
        );
    }
    if state.paused {
        return wait("draining");
    }
    if active.probing {
        return wait("usage_probe");
    }
    if task.provider().is_some() && active.deadline_at.is_some_and(|end| end <= at) {
        return wait("deadline_cleanup");
    }
    wait("running")
}

// Only simultaneous exclusive resources are evidence. Settings may have
// changed after admission, and Prepare reserves Git, not a model session.
fn conflict(a: &Task, b: &Task) -> Option<&'static str> {
    match (a.resource(), b.resource()) {
        ("check", "check") => Some("check_conflict"),
        ("git", "git") => Some("git_conflict"),
        ("provider", "provider") if a.provider().is_some() && a.provider() == b.provider() => {
            Some("provider_conflict")
        }
        _ => None,
    }
}

fn inspect(state: &State, online: bool, at: i64) -> Vec<Finding> {
    let mut findings = Vec::new();
    if let (Some(a), Some(b)) = (&state.active, &state.second)
        && let (Ok(first), Ok(second)) = (state.task(a.id), state.task(b.id))
        && first.status == Status::Queued
        && second.status == Status::Queued
        && first.phase == a.phase
        && second.phase == b.phase
        && let Some(reason) = conflict(first, second)
    {
        findings.push(anomaly(reason).at(a.id, a.phase).with(b.id, Some(b.phase)));
    } else {
        for active in state.running() {
            findings.push(claim(state, active, online, at).at(active.id, active.phase));
        }
    }

    let next = state.next_step(at);
    let closed = state
        .schedule
        .as_ref()
        .is_some_and(|s| s.next_open(at).is_some());
    for task in &state.tasks {
        let finding = match task.status {
            Status::Done if task.finished_commit().is_err() => Finding::new(
                "anomaly",
                "done_without_commit",
                "Ask the owner to verify the finished task’s commit",
            ),
            Status::Done | Status::Cancelled => continue,
            _ if state.is_active(task.id) => continue,
            Status::Held if task.needs_input() => wait("needs_input"),
            Status::Held if task.can_check_edits() => wait("awaiting_checks"),
            Status::Held => task.repeated_failure().map_or_else(
                || wait("held"),
                |reason| {
                    Finding::new(
                        "anomaly",
                        reason,
                        "Inspect the matching checks with shiftkiln proof for this task",
                    )
                },
            ),
            Status::Queued => {
                if let Some((id, reason)) = state.dependency_wait(task) {
                    let parent = state.task(id).ok();
                    wait(match reason {
                        "approval" => "approval",
                        "integration" => "integration",
                        _ if parent.is_some_and(|t| t.status == Status::Cancelled) => {
                            "cancelled_dependency"
                        }
                        _ => "dependency",
                    })
                    .with(id, parent.map(|t| t.phase))
                } else if state.paused {
                    wait("paused")
                } else if closed {
                    wait("scheduled")
                } else if state.waiting_on(task, at).is_some() {
                    wait("provider_wait")
                } else if next == Some(task.id) {
                    if online {
                        Finding::new(
                            "wait",
                            "ready",
                            "Worker may sleep up to one minute. No polling needed",
                        )
                    } else {
                        Finding::new(
                            "offline",
                            "worker_offline",
                            "Ask the owner to inspect worker status",
                        )
                    }
                } else if state.active.is_some() && next.is_none() {
                    wait("resource_busy")
                } else {
                    wait("queued")
                }
            }
        };
        findings.push(finding.at(task.id, task.phase));
    }
    if findings.is_empty() {
        findings.push(Finding::new(
            "idle",
            "no_work",
            "No further inspection needed",
        ));
    }
    findings
}

pub(super) fn run(store: &Store, json: bool) -> Result<()> {
    let state = store.read()?;
    let findings = inspect(&state, store.online()?, now());
    let mut history = state
        .tasks
        .iter()
        .flat_map(Task::check_alerts)
        .collect::<Vec<_>>();
    history.sort_by_key(|a| std::cmp::Reverse(a.at));
    history.truncate(16);
    if json {
        #[derive(Serialize)]
        struct Report {
            findings: Vec<Finding>,
            history: Vec<shiftkiln::CheckAlert>,
        }
        return super::emit(true, &Report { findings, history }, "");
    }
    for item in history {
        println!(
            "History · {} · #{} {} · {}",
            item.reason,
            item.task,
            item.phase.step_label(),
            if item.resolved_at.is_some() {
                "later passed"
            } else {
                "no later pass recorded"
            }
        );
    }
    for f in findings {
        print!("{} · {}", f.class, f.reason);
        if let (Some(id), Some(phase)) = (f.task, f.phase) {
            print!(" · #{id} {}", phase.step_label());
        }
        if let Some(id) = f.related {
            print!(" · related #{id}");
            if let Some(phase) = f.related_phase {
                print!(" {}", phase.step_label());
            }
        }
        println!(" · {}", f.next);
    }
    Ok(())
}
