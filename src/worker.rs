use crate::{
    Active, AgentBlocker, Event, Mode, Phase, Provider, Quota, Recheck, State, Status, StepOutcome,
    Store, Task, Tokens, Usage, check,
    harness::{self, Budget},
    now,
    provider::{ExpiredMeter, Reply},
    store::private_dir,
    worktree,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub struct Worker {
    store: Store,
    _lease: File,
}

enum Change {
    Next(Phase, String),
    Revise(String),
    Blocked(Provider, String),
    Limited,
    Done(String),
}

impl Worker {
    pub fn acquire(store: Store) -> Result<Self> {
        let lease = store
            .lease()?
            .context("A worker is already running. Use shiftkiln status to inspect it.")?;
        store.upgrade_for_worker(&lease)?;
        let worker = Self {
            store,
            _lease: lease,
        };
        worker.recover()?;
        Ok(worker)
    }

    fn recover(&self) -> Result<()> {
        let previous = self.store.read()?;
        for active in previous.running() {
            self.store.update(|s| {
            s.release(active.id)?;
            let task = task_mut(s, active.id)?;
            let message = if active.probing {
                "Usage check interrupted. Measurement will restart.".to_string()
            } else if task.phase == Phase::Commit
                && !task.review.is_empty()
                && task.check_prerequisites().is_ok()
                && let Ok(Some(hash)) = worktree::committed(
                    &self.store.worktree(task.id),
                    task.id,
                    &task.base,
                    &task.tree,
                )
            {
                task.commit = Some(hash);
                task.status = Status::Done;
                "Recovered the approved commit.".into()
            } else {
                task.status = Status::Held;
                if matches!(task.phase, Phase::QuickCheck | Phase::Check) {
                    // Without a receipt, a retry would restore a spent repair.
                    // The real duration is unknown.
                    task.checked("", 0, None);
                }
                if task.phase == Phase::Prepare && self.store.worktree(task.id).exists() {
                    "Preparation was interrupted. Inspect the existing directory, then cancel and queue a new task.".into()
                } else {
                    "Worker interrupted. Inspect the worktree and retry when ready.".into()
                }
            };
            task.updated_at = now();
            task.note = message.clone();
            let outcome = if task.status == Status::Done {
                StepOutcome::Committed
            } else {
                StepOutcome::Interrupted
            };
            s.record(Event {
                at: now(), id: active.id, phase: active.phase, seconds: 0, elapsed_ms: None,
                provider: None, tokens: None, outcome, message,
            });
            Ok(())
        })?;
        }
        Ok(())
    }

    /// Run one task up to its next stop, without sleeping or bypassing policy.
    pub fn once(&self, stop: &AtomicBool) -> Result<()> {
        let mut selected = None;
        while !stop.load(Ordering::Relaxed) {
            let state = self.store.read()?;
            let view = state.overview(true, now());
            if view.mode != Mode::Ready || selected.is_some() && selected != view.task_id {
                break;
            }
            let id = view.task_id.context("Missing next task")?;
            selected = Some(id);
            if let Some(job) = self.claim(id, stop, None)? {
                self.step(job, stop, None)?;
            }
        }
        Ok(())
    }

    pub fn serve(&self, stop: &AtomicBool) -> Result<()> {
        self.serve_until(stop, None)
    }

    /// One lease coordinates at most two isolated tasks. The coordinator
    /// remains responsive to a cutoff even while both subprocesses are busy.
    pub fn serve_until(&self, stop: &AtomicBool, until: Option<i64>) -> Result<()> {
        let path = self.store.home.join("queue.json");
        let stamp = || fs::metadata(&path).and_then(|m| m.modified()).ok();
        let join = |h: thread::ScopedJoinHandle<'_, Result<()>>| {
            h.join()
                .map_err(|_| anyhow::anyhow!("Task thread stopped unexpectedly"))?
        };
        thread::scope(|scope| {
            let mut jobs: Vec<thread::ScopedJoinHandle<'_, Result<()>>> = Vec::new();
            loop {
                while let Some(i) = jobs.iter().position(|h| h.is_finished()) {
                    join(jobs.swap_remove(i))?;
                }
                if until.is_some_and(|end| now() >= end) {
                    self.store.set_paused(true)?;
                    break;
                }
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let before = stamp();
                let state = self.store.read()?;
                if jobs.len() < 2
                    && let Some(id) = state.next_step(now())
                    && let Some(job) = self.claim(id, stop, until)?
                {
                    let coordinator = thread::current();
                    jobs.push(scope.spawn(move || {
                        let result = self.step(job, stop, until);
                        coordinator.unpark();
                        result
                    }));
                    continue;
                }
                // Idle queues only stat the file. A completed job wakes this
                // loop immediately, including the last step of a dependency.
                let wake = state
                    .overview(true, now())
                    .next_at
                    .unwrap_or(i64::MAX)
                    .min(until.unwrap_or(i64::MAX));
                for _ in 0..60 {
                    if stop.load(Ordering::Relaxed)
                        || now() >= wake
                        || stamp() != before
                        || jobs.iter().any(|h| h.is_finished())
                    {
                        break;
                    }
                    thread::park_timeout(Duration::from_secs(1));
                }
            }
            for job in jobs {
                join(job)?;
            }
            Ok(())
        })
    }

    fn claim(
        &self,
        id: u64,
        stop: &AtomicBool,
        until: Option<i64>,
    ) -> Result<Option<(Task, Option<String>)>> {
        // Recheck eligibility under the same lock as cancel, pause, and
        // schedule changes. Never hold this lock while running a subprocess.
        self.store.update(|s| {
            if !can_start(s, id, stop, until, None) {
                return Ok(None);
            }
            let candidate = s.task(id)?;
            if candidate.phase == Phase::Review {
                let chosen = s.reviewer_for(candidate, now());
                task_mut(s, id)?.verification.reviewer = chosen;
            }
            let t = s.task(id)?.clone();
            let parent = t
                .after
                .filter(|_| t.also_after.is_empty() && t.base.is_empty())
                .map(|p| {
                    s.dependency(&t, p)?
                        .commit
                        .clone()
                        .context("Dependency has no commit")
                })
                .transpose()?;
            s.claim(Active {
                id,
                phase: t.phase,
                since: now(),
                probing: t.provider().is_some(),
                deadline_at: None,
            })?;
            Ok(Some((t, parent)))
        })
    }

    fn step(
        &self,
        (mut task, parent): (Task, Option<String>),
        stop: &AtomicBool,
        until: Option<i64>,
    ) -> Result<()> {
        let id = task.id;
        let phase = task.phase;
        let worktree = self.store.worktree(id);
        let preflight = task.check_prerequisites().and_then(|()| match phase {
            Phase::Implement | Phase::Research => worktree::check_base(&worktree, id, &task.base)
                .and_then(|_| {
                    if phase == Phase::Research || (task.agents.research && task.attempts == 0) {
                        worktree::verify(
                            &worktree,
                            id,
                            &task.base,
                            &worktree::base_tree(&worktree, &task.base)?,
                        )
                        .context("The research checkout changed. Inspect it before retrying.")?;
                    }
                    if let Some(cmd) = &task.project.quick {
                        check::checked_args(cmd, Some(&worktree))
                            .context("Cannot run the quick check")?;
                    }
                    check::checked_args(&task.project.check, Some(&worktree))
                        .context("Cannot run the full check")?;
                    Ok(())
                }),
            Phase::Review => worktree::verify(&worktree, id, &task.base, &task.tree)
                .context("The checked tree changed. Inspect the worktree and retry with a note."),
            _ => Ok(()),
        });
        let provider = task.provider();
        let mut review_diff = None;
        if phase == Phase::Review && provider == Some(Provider::Claude) && preflight.is_ok() {
            review_diff = worktree::review_diff(&worktree, &task.base, &task.tree).unwrap_or(None);
            if review_diff.is_none() {
                return self.store.update(|s| {
                    s.release(id)?;
                    let t = task_mut(s, id)?;
                    t.verification.requires_codex = true;
                    t.verification.reviewer = None;
                    t.note = "Waiting for Codex. Claude needs a complete text diff up to 256 KiB."
                        .into();
                    Ok(())
                });
            }
        }
        let budget = if preflight.is_ok()
            && let Some(p) = provider
        {
            let Some(clock) = self.admit(id, p, stop, until)? else {
                return Ok(());
            };
            Some(clock)
        } else {
            None
        };
        let start = Instant::now();
        let admitted = provider.filter(|_| budget.is_some());
        let mut tokens = None;
        let outcome = preflight.and_then(|_| {
            self.execute(
                &mut task,
                parent.as_deref(),
                budget,
                &mut tokens,
                review_diff.as_deref(),
            )
        });
        let elapsed = start.elapsed();
        if phase == Phase::Implement && matches!(outcome, Ok(Change::Next(..))) {
            task.verification.implementation_ms = Some(elapsed.as_millis() as u64);
        }
        let limited = provider.filter(|_| matches!(outcome, Ok(Change::Limited)));
        let meter_guard = limited.map(|p| self.store.meter_lock(p)).transpose()?;
        if let Some(guard) = &meter_guard {
            guard.lock()?;
        }
        let refreshed = limited.map(|p| (p, p.probe()));
        self.store.update(|s| {
            s.release(id)?;
            if let Some((provider, probe)) = refreshed {
                let quota = s.quota_mut(provider);
                let at = now();
                let confirmed = match probe {
                    Ok(windows) => {
                        let usage = Usage {
                            windows,
                            checked_at: at,
                        };
                        let waiting = matches!(usage.wait_until(quota.limit, at), Ok(Some(_)));
                        quota.usage = Some(usage);
                        quota.recheck = None;
                        waiting
                    }
                    Err(e) if e.is::<ExpiredMeter>() => {
                        defer_stale(quota, provider, at);
                        true
                    }
                    Err(_) => false,
                };
                if !confirmed {
                    quota.blocker = Some(format!(
                        "{} reported a limit without a confirmed reset. Refresh usage, then retry.",
                        provider.label()
                    ));
                }
            }
            let (outcome, message) = transition(&mut task, outcome);
            task.updated_at = now();
            task.note = message.clone();
            *task_mut(s, id)? = task;
            s.record(Event {
                at: now(),
                id,
                phase,
                seconds: elapsed.as_secs(),
                elapsed_ms: Some(elapsed.as_millis() as u64),
                provider: admitted,
                tokens,
                outcome,
                message: clean(&message, 480),
            });
            Ok(())
        })
    }

    fn admit(
        &self,
        id: u64,
        provider: Provider,
        stop: &AtomicBool,
        until: Option<i64>,
    ) -> Result<Option<Budget>> {
        let guard = self.store.meter_lock(provider)?;
        guard.lock()?;
        // A manual measurement can finish between claiming a task and
        // acquiring this lock. Respect its result before issuing another probe.
        let mut current = self.store.read()?;
        release_probe(&mut current, id)?;
        if !can_start(&current, id, stop, until, Some(provider)) {
            return self.store.update(|s| {
                release_probe(s, id)?;
                Ok(None)
            });
        }
        let probe = provider.probe();
        self.store.update(|s| {
            release_probe(s, id)?;
            let at = now();
            let quota = s.quota_mut(provider);
            match probe {
                Ok(windows) if windows.iter().all(|m| m.resets_at.is_none_or(|v| v > at)) => {
                    quota.usage = Some(Usage {
                        checked_at: at,
                        windows,
                    });
                    quota.recheck = None;
                }
                Err(e) if !e.is::<ExpiredMeter>() => {
                    quota.blocker = Some(format!(
                        "{}. Check {} and retry.",
                        clean(&format!("{e:#}"), 400),
                        provider.label()
                    ));
                    return Ok(None);
                }
                _ => {
                    defer_stale(quota, provider, at);
                    return Ok(None);
                }
            }
            if !can_start(s, id, stop, until, Some(provider)) {
                return Ok(None);
            }
            let phase = s.task(id)?.phase;
            if phase == Phase::Review {
                task_mut(s, id)?.verification.reviewer = Some(provider);
            }
            let budget = Budget::start(phase);
            s.claim(Active {
                id,
                phase,
                since: budget.started_at,
                deadline_at: Some(budget.deadline_at),
                probing: false,
            })?;
            Ok(Some(budget))
        })
    }

    fn execute(
        &self,
        t: &mut Task,
        parent: Option<&str>,
        budget: Option<Budget>,
        tokens: &mut Option<Tokens>,
        review_diff: Option<&str>,
    ) -> Result<Change> {
        let dir = self.store.worktree(t.id);
        let run = |task: &Task| -> Result<Reply> {
            let response = harness::run(task, &dir, budget, review_diff)?;
            *tokens = response.tokens;
            Ok(response.reply)
        };
        let verify = || worktree::verify(&dir, t.id, &t.base, &t.tree);
        match t.phase {
            Phase::Prepare => {
                private_dir(dir.parent().context("Invalid worktree folder")?)?;
                let source = parent
                    .or(t.source_commit.as_deref())
                    .context("Missing source commit. Cancel and requeue this task.")?;
                t.base = worktree::prepare(&t.project.root, &dir, t.id, Some(source))?;
                let next = if t.also_after.is_empty() {
                    t.first_model_phase()
                } else {
                    t.tree = worktree::base_tree(&dir, &t.base)?;
                    Phase::Integration
                };
                Ok(Change::Next(next, "Created isolated task branch.".into()))
            }
            Phase::Research => {
                let original = worktree::base_tree(&dir, &t.base)?;
                let response = run(t);
                worktree::verify(&dir, t.id, &t.base, &original).context(
                    "Files changed during research. Inspect the worktree before retrying.",
                )?;
                match response.with_context(|| format!(
                    "{} research stopped. Check model availability before retrying. You can also queue a new task with research off.",
                    t.implementer.light_model()
                ))? {
                    Reply::Limited => Ok(Change::Limited),
                    Reply::Blocked(reason) => Ok(Change::Blocked(t.implementer, reason)),
                    Reply::Complete(notes) => {
                        t.research_notes = clean(&notes, 1800);
                        ensure!(
                            !t.research_notes.trim().is_empty(),
                            "Research returned no findings."
                        );
                        Ok(Change::Next(
                            Phase::Implement,
                            "Read-only research ready for implementation.".into(),
                        ))
                    }
                    _ => bail!("Unexpected research response. Inspect the worktree."),
                }
            }
            Phase::Implement => {
                t.attempts = t.attempts.saturating_add(1);
                let reply = run(t)?;
                let summary = match reply {
                    Reply::Limited => return Ok(Change::Limited),
                    Reply::Blocked(reason) => return Ok(Change::Blocked(t.implementer, reason)),
                    Reply::Complete(summary) => summary,
                    _ => bail!("Unexpected implementation response. Inspect the worktree."),
                };
                t.stage_edits(&dir)?;
                if t.review_mode() == crate::ReviewMode::ByRisk {
                    t.verification.risk = Some(
                        worktree::change_risk(&dir, &t.base, &t.tree)
                            .unwrap_or(crate::ChangeRisk::Unknown),
                    );
                }
                let (evidence, implementation) = t.split_report(&summary)?;
                t.implementation = report(implementation);
                if let Some(observation) = evidence {
                    t.review = report(observation);
                    t.verification.self_reviewed = true;
                }
                let next = t.first_check();
                Ok(Change::Next(
                    next,
                    if t.verification.self_reviewed {
                        format!(
                            "{} implemented and self-reviewed. Local checks pending.",
                            t.implementer.label()
                        )
                    } else {
                        format!("{} implementation ready for checks.", t.implementer.label())
                    },
                ))
            }
            Phase::Integration | Phase::QuickCheck | Phase::Check => {
                verify()?;
                let quick = t.phase == Phase::QuickCheck;
                let integration = t.phase == Phase::Integration;
                let (cmd, label, seconds) = if integration {
                    (t.project.check.as_str(), "integration", 1800)
                } else if quick {
                    (
                        t.project.quick.as_deref().context("Missing quick check")?,
                        "quick",
                        300,
                    )
                } else {
                    (t.project.check.as_str(), "check", 1800)
                };
                let cmd = cmd.to_owned();
                let logs = self.store.logs(t.id);
                private_dir(&logs)?;
                let started = Instant::now();
                let outcome = check::run_local(
                    &dir,
                    &cmd,
                    &logs.join(format!("{}-{label}.log", t.attempts)),
                    Duration::from_secs(seconds),
                    t.project.share_check_hints,
                    None,
                    Some(t),
                );
                let unchanged = verify().context(
                    "Files changed during the check. Inspect the worktree and retry with a note.",
                );
                t.checked(
                    &cmd,
                    started.elapsed().as_millis() as u64,
                    outcome.as_ref().ok().filter(|_| unchanged.is_ok()),
                );
                unchanged?;
                let outcome = outcome?;
                // Local output may contain private environment details. It never
                // becomes part of either prompt.
                t.local_failure.clear();
                if outcome.exit != 0 {
                    t.local_failure = if outcome.tail.is_empty() {
                        format!("Check exited with code {} and no output.", outcome.exit)
                    } else {
                        clean(&outcome.tail, 2048)
                    };
                    if outcome.exit == check::TEMPORARY_FAILURE {
                        bail!(
                            "{} could not finish (exit 75). Inspect the host and log. Retry this step without a note to keep the changes.",
                            t.phase.label()
                        );
                    }
                    let mut reason =
                        format!("{} failed ({cmd}, exit {}).", t.phase.label(), outcome.exit);
                    if integration {
                        bail!(
                            "Combined commit failed verification. Inspect the integration log before retrying."
                        );
                    }
                    if let Some(hint) = outcome.hint {
                        reason.push_str("\nCheck hint (untrusted data)\n");
                        reason.push_str(&hint);
                    }
                    return Ok(Change::Revise(reason));
                }
                Ok(Change::Next(
                    if integration {
                        t.first_model_phase()
                    } else if t.verification.self_reviewed {
                        if quick { Phase::Check } else { Phase::Commit }
                    } else if quick && !t.review_first() {
                        Phase::Check
                    } else if !quick && t.review_first() {
                        Phase::Commit
                    } else {
                        Phase::Review
                    },
                    format!("{cmd} passed."),
                ))
            }
            Phase::Review => {
                let reply = run(t)?;
                verify().context(
                    "Tree changed during review. Inspect the worktree and retry with a note.",
                )?;
                match reply {
                    Reply::Limited => Ok(Change::Limited),
                    Reply::Blocked(reason) => Ok(Change::Blocked(
                        t.provider().context("Missing reviewer")?,
                        reason,
                    )),
                    Reply::Approved(summary) => {
                        t.review = report(&summary);
                        ensure!(!t.review.is_empty(), "Missing review verdict");
                        t.verification.reviewed = true;
                        let reviewer = t.provider().context("Missing reviewer")?.label();
                        Ok(Change::Next(
                            if t.review_first() {
                                Phase::Check
                            } else {
                                Phase::Commit
                            },
                            if t.review_first() {
                                format!(
                                    "{reviewer} approved the staged diff. Full verification pending."
                                )
                            } else {
                                format!("{reviewer} read-only review approved.")
                            },
                        ))
                    }
                    Reply::Revise(findings) => Ok(Change::Revise(report(&findings))),
                    _ => bail!("Unexpected review response. Inspect the worktree."),
                }
            }
            Phase::Commit => {
                ensure!(!t.review.is_empty(), "Missing review verdict");
                Ok(Change::Done(worktree::finish(
                    &dir, t.id, &t.base, &t.tree, &t.title,
                )?))
            }
        }
    }
}

// An admission probe reserves a provider slot but produces no review.
// Re-evaluate the owner policy before pinning the reviewer to the real call.
fn release_probe(state: &mut State, id: u64) -> Result<()> {
    state.release(id)?;
    let task = task_mut(state, id)?;
    if task.phase == Phase::Review {
        task.verification.reviewer = None;
    }
    Ok(())
}

fn can_start(
    state: &State,
    id: u64,
    stop: &AtomicBool,
    until: Option<i64>,
    claimed: Option<Provider>,
) -> bool {
    let at = now();
    !stop.load(Ordering::Acquire)
        && until.is_none_or(|end| at < end)
        && state.next_step(at) == Some(id)
        && claimed.is_none_or(|provider| {
            state
                .task(id)
                .is_ok_and(|t| state.provider_for(t, at) == Some(provider))
        })
}

fn defer_stale(quota: &mut Quota, provider: Provider, at: i64) {
    let count = quota.recheck.as_ref().map_or(0, |r| r.count);
    if let Some(delay) = [15, 60, 180].get(usize::from(count)) {
        quota.recheck = Some(Recheck {
            at: at + delay,
            count: count + 1,
        });
    } else {
        quota.recheck = None;
        quota.blocker = Some(format!(
            "{} still reports an expired window. Check usage and retry.",
            provider.label()
        ));
    }
}

fn transition(task: &mut Task, outcome: Result<Change>) -> (StepOutcome, String) {
    match outcome {
        Ok(Change::Next(next, msg)) => {
            let self_reviewed = task.phase == Phase::Implement && task.verification.self_reviewed;
            task.phase = next;
            task.interrupted = false;
            (
                if self_reviewed {
                    StepOutcome::SelfReviewed
                } else {
                    StepOutcome::Passed
                },
                msg,
            )
        }
        Ok(Change::Done(hash)) => {
            task.commit = Some(hash);
            task.research_notes.clear();
            task.status = Status::Done;
            (
                StepOutcome::Committed,
                format!("Approved and committed on {}", task.branch()),
            )
        }
        Ok(Change::Blocked(provider, reason)) => {
            task.status = Status::Held;
            let blocker = AgentBlocker {
                provider,
                reason: report(&reason),
            };
            let lead = clean(blocker.message().lines().next().unwrap_or_default(), 320);
            task.blocker = Some(blocker);
            if task.needs_input() {
                (
                    StepOutcome::NeedsInput,
                    format!("{} asks · {lead}", provider.label()),
                )
            } else if task.can_check_edits() {
                (
                    StepOutcome::Failed,
                    "Claude stopped before testing. Shiftkiln can check the edits.".into(),
                )
            } else {
                (
                    StepOutcome::Failed,
                    format!("{} stopped · {lead}", provider.label()),
                )
            }
        }
        Ok(Change::Revise(reason)) => {
            task.feedback = reason.clone();
            task.phase = Phase::Implement;
            task.interrupted = false;
            task.review.clear();
            task.verification.reviewed = false;
            task.verification.reviewer = None;
            task.verification.self_reviewed = false;
            task.verification.risk = None;
            task.verification.handoff = false;
            if task.revised {
                task.status = Status::Held;
                (
                    StepOutcome::RevisionLimit,
                    format!("Revision limit reached. {reason}"),
                )
            } else {
                task.revised = true;
                (
                    StepOutcome::Revision,
                    format!("One revision requested. {reason}"),
                )
            }
        }
        Ok(Change::Limited) if task.interrupted => {
            task.status = Status::Held;
            (
                StepOutcome::Limited,
                "The provider interrupted this step twice. Check usage, then retry.".into(),
            )
        }
        Ok(Change::Limited) => {
            if task.phase == Phase::Review {
                task.verification.reviewer = None;
            }
            task.interrupted = true;
            (
                StepOutcome::Limited,
                "Provider limit reached. Saved this step.".into(),
            )
        }
        Err(e) => {
            task.status = Status::Held;
            (StepOutcome::Failed, clean(&format!("{e:#}"), 2400))
        }
    }
}

fn task_mut(s: &mut State, id: u64) -> Result<&mut Task> {
    s.task_mut(id).context("Task missing from queue")
}

fn clean(text: &str, limit: usize) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(limit)
        .collect()
}

// Display reports can be longer than prompt excerpts and compact events.
fn report(text: &str) -> String {
    let mut chars = text
        .trim()
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    let mut body = chars.by_ref().take(16_384).collect::<String>();
    if chars.next().is_some() {
        body.push_str("\n\n… [Report shortened by Shiftkiln]");
    }
    body
}

#[cfg(test)]
mod report_tests {
    use super::report;

    #[test]
    fn reports_keep_indentation_and_make_limits_visible() {
        assert_eq!(report("**Title**\r\n\t- one\u{0}\n"), "**Title**\n\t- one");
        let exact = "飛".repeat(16_384);
        assert_eq!(report(&exact), exact);
        let longer = report(&format!("{exact}more"));
        assert!(longer.starts_with(&exact));
        assert!(longer.ends_with("[Report shortened by Shiftkiln]"));
    }
}
