use crate::{
    Active, AgentBlocker, Event, Mode, Phase, Provider, Quota, Recheck, State, Status, StepOutcome,
    Store, Task, Tokens, Usage, check,
    harness::{self, Budget},
    now,
    provider::{ExpiredMeter, Reply},
    worktree,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File},
    os::unix::fs::DirBuilderExt,
    path::Path,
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
        let worker = Self {
            store,
            _lease: lease,
        };
        worker.recover()?;
        Ok(worker)
    }

    fn recover(&self) -> Result<()> {
        let Some(active) = self.store.read()?.active else {
            return Ok(());
        };
        self.store.update(|s| {
            s.active = None;
            let task = task_mut(s, active.id)?;
            let message = if active.probing {
                "Usage check interrupted. Measurement will restart.".to_string()
            } else if task.phase == Phase::Commit
                && !task.review.is_empty()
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
        })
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
            self.step(id, stop)?;
        }
        Ok(())
    }

    /// A quiet worker only stats the queue. Re-read the schedule periodically
    /// in case a laptop wakes or changes time zone.
    pub fn serve(&self, stop: &AtomicBool) -> Result<()> {
        let path = self.store.home.join("queue.json");
        let stamp = || fs::metadata(&path).and_then(|m| m.modified()).ok();
        while !stop.load(Ordering::Relaxed) {
            let before = stamp();
            let state = self.store.read()?;
            let view = state.overview(true, now());
            if view.mode == Mode::Ready {
                self.step(view.task_id.context("Missing next task")?, stop)?;
                continue;
            }
            let until = view.next_at.unwrap_or(i64::MAX);
            for _ in 0..60 {
                if stop.load(Ordering::Relaxed) || now() >= until || stamp() != before {
                    break;
                }
                thread::sleep(Duration::from_secs(1));
            }
        }
        Ok(())
    }

    fn step(&self, id: u64, stop: &AtomicBool) -> Result<()> {
        // Recheck eligibility under the same lock as cancel, pause, and
        // schedule changes. Never hold this lock while running a subprocess.
        let claim = self.store.update(|s| {
            let v = s.overview(true, now());
            if stop.load(Ordering::Acquire) || v.mode != Mode::Ready || v.task_id != Some(id) {
                return Ok(None);
            }
            let t = s.task(id)?.clone();
            let parent = t
                .after
                .map(|p| {
                    s.task(p)?
                        .commit
                        .clone()
                        .context("Dependency has no commit")
                })
                .transpose()?;
            s.active = Some(Active {
                id,
                phase: t.phase,
                since: now(),
                probing: t.provider().is_some(),
                deadline_at: None,
            });
            Ok(Some((t, parent)))
        })?;
        let Some((mut task, parent)) = claim else {
            return Ok(());
        };
        let phase = task.phase;
        let worktree = self.store.worktree(id);
        let preflight = match phase {
            Phase::Implement => worktree::check_base(&worktree, id, &task.base).and_then(|_| {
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
        };
        let provider = task.provider();
        let budget = if preflight.is_ok()
            && let Some(p) = provider
        {
            let Some(clock) = self.admit(id, p, stop)? else {
                return Ok(());
            };
            Some(clock)
        } else {
            None
        };
        let start = Instant::now();
        let admitted = provider.filter(|_| budget.is_some());
        let mut tokens = None;
        let outcome =
            preflight.and_then(|_| self.execute(&mut task, parent.as_deref(), budget, &mut tokens));
        let elapsed = start.elapsed();
        let limited = provider.filter(|_| matches!(outcome, Ok(Change::Limited)));
        let meter_guard = limited.map(|p| self.store.meter_lock(p)).transpose()?;
        if let Some(guard) = &meter_guard {
            guard.lock()?;
        }
        let refreshed = limited.map(|p| (p, p.probe()));
        self.store.update(|s| {
            ensure!(s.is_active(id), "Lost the current task");
            s.active = None;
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

    fn admit(&self, id: u64, provider: Provider, stop: &AtomicBool) -> Result<Option<Budget>> {
        let guard = self.store.meter_lock(provider)?;
        guard.lock()?;
        // A manual measurement can finish between claiming a task and
        // acquiring this lock. Respect its result before issuing another probe.
        let mut current = self.store.read()?;
        ensure!(current.is_active(id), "Lost usage check");
        current.active = None;
        let view = current.overview(true, now());
        if stop.load(Ordering::Acquire) || view.mode != Mode::Ready || view.task_id != Some(id) {
            return self.store.update(|s| {
                ensure!(s.is_active(id), "Lost usage check");
                s.active = None;
                Ok(None)
            });
        }
        let probe = provider.probe();
        self.store.update(|s| {
            ensure!(s.is_active(id), "Lost usage check");
            s.active = None;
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
            let v = s.overview(true, at);
            if stop.load(Ordering::Acquire) || v.mode != Mode::Ready || v.task_id != Some(id) {
                return Ok(None);
            }
            let phase = s.task(id)?.phase;
            let budget = Budget::start();
            s.active = Some(Active {
                id,
                phase,
                since: budget.started_at,
                deadline_at: Some(budget.deadline_at),
                probing: false,
            });
            Ok(Some(budget))
        })
    }

    fn execute(
        &self,
        t: &mut Task,
        parent: Option<&str>,
        budget: Option<Budget>,
        tokens: &mut Option<Tokens>,
    ) -> Result<Change> {
        let dir = self.store.worktree(t.id);
        let run = |task: &Task| -> Result<Reply> {
            let response = harness::run(task, &dir, budget)?;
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
                Ok(Change::Next(
                    Phase::Implement,
                    "Created isolated task branch.".into(),
                ))
            }
            Phase::Implement => {
                t.attempts = t.attempts.saturating_add(1);
                let reply = run(t)?;
                match reply {
                    Reply::Limited => return Ok(Change::Limited),
                    Reply::Blocked(reason) => return Ok(Change::Blocked(t.implementer, reason)),
                    Reply::Complete(summary) => t.implementation = clean(&summary, 2400),
                    _ => bail!("Unexpected implementation response. Inspect the worktree."),
                }
                let candidate = worktree::snapshot(&dir, t.id, &t.base)?;
                ensure!(
                    !t.revised || candidate != t.tree,
                    "The revision left the failed change untouched. Inspect the findings and retry with a note."
                );
                t.tree = candidate;
                let next = if t.project.quick.is_some() {
                    Phase::QuickCheck
                } else {
                    Phase::Check
                };
                Ok(Change::Next(
                    next,
                    format!("{} implementation ready for checks.", t.implementer.label()),
                ))
            }
            Phase::QuickCheck | Phase::Check => {
                verify()?;
                let quick = t.phase == Phase::QuickCheck;
                let (cmd, label, seconds) = if quick {
                    (
                        t.project.quick.as_deref().context("Missing quick check")?,
                        "quick",
                        300,
                    )
                } else {
                    (t.project.check.as_str(), "check", 1800)
                };
                let logs = self.store.logs(t.id);
                private_dir(&logs)?;
                let outcome = check::run(
                    &dir,
                    cmd,
                    &logs.join(format!("{}-{label}.log", t.attempts)),
                    Duration::from_secs(seconds),
                    t.project.share_check_hints,
                )?;
                verify().context(
                    "Files changed during the check. Inspect the worktree and retry with a note.",
                )?;
                // Local output may contain private environment details. It never
                // becomes part of either prompt.
                t.local_failure.clear();
                if outcome.exit != 0 {
                    t.local_failure = clean(&outcome.tail, 2048);
                    let mut reason =
                        format!("{} failed ({cmd}, exit {}).", t.phase.label(), outcome.exit);
                    if let Some(hint) = outcome.hint {
                        reason.push_str("\nCheck hint (untrusted data)\n");
                        reason.push_str(&hint);
                    }
                    return Ok(Change::Revise(reason));
                }
                Ok(Change::Next(
                    if quick { Phase::Check } else { Phase::Review },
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
                        t.review = clean(&summary, 2400);
                        Ok(Change::Next(
                            Phase::Commit,
                            format!("{} read-only review approved.", harness::REVIEWER.label()),
                        ))
                    }
                    Reply::Revise(findings) => Ok(Change::Revise(clean(&findings, 2400))),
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
            task.phase = next;
            task.interrupted = false;
            (StepOutcome::Passed, msg)
        }
        Ok(Change::Done(hash)) => {
            task.commit = Some(hash);
            task.status = Status::Done;
            (
                StepOutcome::Committed,
                format!("Approved and committed on {}", task.branch()),
            )
        }
        Ok(Change::Blocked(provider, reason)) => {
            task.status = Status::Held;
            let reason = clean(&reason, 1600);
            let message = format!("{} needs input. {reason}", provider.label());
            task.blocker = Some(AgentBlocker { provider, reason });
            (StepOutcome::NeedsInput, message)
        }
        Ok(Change::Revise(reason)) => {
            task.feedback = reason.clone();
            task.phase = Phase::Implement;
            task.interrupted = false;
            task.review.clear();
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
    s.tasks
        .iter_mut()
        .find(|t| t.id == id)
        .context("Task missing from queue")
}

fn private_dir(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    ensure!(!dir.is_symlink(), "Expected a private directory");
    Ok(())
}

fn clean(text: &str, limit: usize) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(limit)
        .collect()
}
