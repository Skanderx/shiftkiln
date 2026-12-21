//! Local coordination stays available while the worker is occupied. The
//! optional question path sends only a bounded status projection, never Task,
//! Overview.reason, account output or arbitrary values from the worktree.
use crate::{
    Active, Mode, Phase, Provider, ReviewMode, State, Status, Store, Task, Tokens, Usage,
    WaitGraph, claude, codex, harness::Turn, local_time, now, provider::Reply,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Foreman {
    #[default]
    Local,
    Claude,
    Codex,
}

impl Foreman {
    pub fn provider(self) -> Option<Provider> {
        match self {
            Self::Local => None,
            Self::Claude => Some(Provider::Claude),
            Self::Codex => Some(Provider::Codex),
        }
    }
    pub fn label(self) -> &'static str {
        self.provider().map_or("Local", Provider::label)
    }
}

#[derive(Debug, Serialize)]
pub struct Brief {
    pub at: i64,
    pub mode: Mode,
    pub worker_online: bool,
    pub paused: bool,
    pub running: Vec<LiveStep>,
    pub waiting: usize,
    pub held: usize,
    pub needs_input: usize,
    pub to_review: usize,
    pub next: Option<u64>,
    pub next_at: Option<i64>,
    pub focus: Option<Focus>,
    pub capacity: [Capacity; 2],
}

#[derive(Debug, Serialize)]
pub struct LiveStep {
    #[serde(flatten)]
    active: Active,
    provider: Option<Provider>,
}

#[derive(Debug, Serialize)]
pub struct Capacity {
    provider: Provider,
    limit: u8,
    checked_at: Option<i64>,
    last_peak: Option<u8>,
    admission: &'static str,
    retry_at: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Focus {
    pub id: u64,
    status: Status,
    phase: Phase,
    reason: &'static str,
    waiting_on: Option<u64>,
    implementer: Provider,
    review: ReviewMode,
    attempts: u32,
    quick_passed: bool,
    full_passed: bool,
    self_reviewed: bool,
    independently_approved: bool,
}

impl State {
    pub fn brief(&self, online: bool, id: Option<u64>, at: i64) -> Result<Brief> {
        let view = self.overview(online, at);
        let focus = if let Some(id) = id {
            Some(self.task(id)?)
        } else {
            self.tasks
                .iter()
                .find(|t| t.needs_input())
                .or_else(|| self.tasks.iter().find(|t| t.status == Status::Held))
                .or_else(|| view.task_id.and_then(|id| self.task(id).ok()))
                .or_else(|| self.tasks.iter().find(|t| t.status == Status::Queued))
        };
        let focus = focus.map(|t: &Task| {
            let (reason, waiting_on) = match t.status {
                Status::Done => ("done", None),
                Status::Cancelled => ("cancelled", None),
                _ => {
                    let plan = self.explain(t, at, &WaitGraph::new(self));
                    (
                        plan.reason,
                        plan.first_blocker.or(plan.related).filter(|&id| id != t.id),
                    )
                }
            };
            let v = &t.verification;
            Focus {
                id: t.id,
                status: t.status,
                phase: t.phase,
                reason,
                waiting_on,
                implementer: t.implementer,
                review: t.review_path(),
                attempts: t.attempts,
                quick_passed: v.quick_ms.is_some(),
                full_passed: v.full_ms.is_some(),
                self_reviewed: v.self_reviewed,
                independently_approved: v.reviewed,
            }
        });
        Ok(Brief {
            at,
            mode: view.mode,
            paused: self.paused,
            worker_online: online,
            running: self
                .running()
                .map(|a| LiveStep {
                    active: a.clone(),
                    provider: self.task(a.id).ok().and_then(Task::provider),
                })
                .collect(),
            waiting: self
                .tasks
                .iter()
                .filter(|t| t.status == Status::Queued && !self.is_active(t.id))
                .count(),
            held: self
                .tasks
                .iter()
                .filter(|t| t.status == Status::Held)
                .count(),
            needs_input: self.tasks.iter().filter(|t| t.needs_input()).count(),
            to_review: self.to_review(),
            next: online.then(|| self.next_step(at)).flatten(),
            next_at: view.next_at,
            focus,
            capacity: [Provider::Claude, Provider::Codex].map(|provider| {
                let (admission, retry_at) = self.provider_admission(provider, at);
                let q = self.quota(provider);
                let reading = q.usage.as_ref();
                Capacity {
                    provider,
                    limit: q.limit,
                    checked_at: reading.map(|m| m.checked_at),
                    last_peak: reading.and_then(|m| {
                        m.windows
                            .iter()
                            .filter(|w| w.resets_at.is_none_or(|end| end > at))
                            .map(|w| w.used)
                            .max()
                    }),
                    admission,
                    retry_at,
                }
            }),
        })
    }

    pub fn can_ask(&self, p: Provider, at: i64) -> Result<()> {
        ensure!(
            self.foreman.provider() == Some(p),
            "Choose this foreman in Settings before asking."
        );
        ensure!(!self.paused, "Paused. Local status is still available.");
        ensure!(
            self.schedule
                .as_ref()
                .and_then(|s| s.next_open(at))
                .is_none(),
            "Outside work hours. Local status is still available."
        );
        ensure!(
            !self
                .running()
                .any(|a| self.task(a.id).ok().and_then(Task::provider) == Some(p)),
            "{} is busy with a task. Local status is still available.",
            p.label()
        );
        ensure!(
            matches!(self.quota(p).gate(at), crate::Gate::Ready),
            "{} usage is on hold. Check usage or wait for reset.",
            p.label()
        );
        Ok(())
    }
}

impl Brief {
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "{} · {} waiting · {} held · {} to review",
            self.mode.label(),
            self.waiting,
            self.held,
            self.to_review
        )];
        for step in &self.running {
            let a = &step.active;
            let label = if !self.worker_online {
                "Interrupted"
            } else if a.probing {
                "Checking usage"
            } else {
                a.phase.step_label()
            };
            let provider = step
                .provider
                .filter(|_| self.worker_online && (a.probing || a.phase != Phase::Review))
                .map_or_else(String::new, |p| format!("{} ", p.label()));
            let due = a
                .deadline_at
                .map_or_else(String::new, |end| format!(" · due {}", local_time(end)));
            lines.push(format!("#{} · {provider}{label}{due}", a.id));
        }
        if let Some(t) = &self.focus
            && t.reason != "running"
        {
            let dependency = t
                .waiting_on
                .map_or_else(String::new, |n| format!(" · waiting on #{n}"));
            lines.push(format!(
                "#{} · {} · {}{dependency}",
                t.id,
                t.phase.step_label(),
                t.reason.replace('_', " ")
            ));
        }
        if self.needs_input != 0 {
            lines.push(format!(
                "Waiting for your answer on {}.",
                if self.needs_input == 1 {
                    "one task".to_string()
                } else {
                    format!("{} tasks", self.needs_input)
                }
            ));
        }
        for p in &self.capacity {
            let name = p.provider.label();
            let timing = if let Some(when) = p.retry_at {
                format!(" · recheck {}", local_time(when))
            } else if p.admission == "unavailable" {
                " · check usage".to_string()
            } else {
                String::new()
            };
            if let (Some(peak), Some(at)) = (p.last_peak, p.checked_at) {
                lines.push(format!(
                    "{name} · {peak}% used · limit {}% · checked {}{timing}",
                    p.limit,
                    local_time(at)
                ));
            } else if !timing.is_empty() {
                lines.push(format!("{name}{timing}"));
            }
        }
        if let Some(id) = self.next {
            lines.push(format!("#{id} can start next."));
        } else if let Some(at) = self.next_at
            && !self.capacity.iter().any(|p| p.retry_at == Some(at))
        {
            lines.push(format!("Next check at {}.", local_time(at)));
        }
        lines
    }
}

#[derive(Debug, Serialize)]
pub struct Answer {
    pub provider: Provider,
    pub answer: String,
    pub tokens: Option<Tokens>,
    pub at: i64,
}

impl Store {
    /// Share admission with the provider's worker preflight. Never acquire the
    /// worker lease or hold the queue lock across a probe or a question.
    pub fn ask_foreman(
        &self,
        provider: Provider,
        id: Option<u64>,
        question: &str,
    ) -> Result<Answer> {
        let question = question.trim();
        ensure!(
            (1..=1024).contains(&question.len())
                && !question.chars().any(|c| c.is_control() && c != '\n'),
            "Ask a question of 1–1024 bytes."
        );
        let lock = self.meter_lock(provider)?;
        lock.try_lock()
            .context("A usage check or question is in progress.")?;
        let prior = self.read()?;
        prior.can_ask(provider, now())?;
        if let Some(id) = id {
            prior.task(id)?;
        }
        let windows = provider.probe()?;
        let at = now();
        ensure!(
            windows
                .iter()
                .all(|w| w.resets_at.is_none_or(|end| end > at)),
            "Usage has expired. Check again."
        );
        self.update(|s| {
            s.quota_mut(provider).usage = Some(Usage {
                checked_at: at,
                windows,
            });
            Ok(())
        })?;
        let current = self.read()?;
        current.can_ask(provider, now())?;
        let brief = current.brief(self.online()?, id, now())?;
        let turn = Turn {
            deadline: Instant::now() + Duration::from_secs(30),
            prompt: format!(
                "You are the read-only Shiftkiln foreman. Answer the question in up to 90 words using only the status snapshot. No tools or actions. Never claim to have changed anything. Times are Unix seconds. A missing receipt is not evidence of failure. If data is missing, say so.\nStatus snapshot\n{}\nQuestion\n{question}",
                serde_json::to_string(&brief)?
            ),
        };
        let empty = tempfile::tempdir()?;
        let response = match provider {
            Provider::Claude => claude::foreman(empty.path(), turn),
            Provider::Codex => codex::foreman(empty.path(), turn),
        }
        .context("Foreman could not answer. Local status is still available.")?;
        let text = match response.reply {
            Reply::Complete(text) => text,
            Reply::Limited => {
                // A refusal may precede a visible meter update. Stop further
                // calls until the reset is known or the owner checks usage.
                let refreshed = provider.probe();
                self.update(|s| {
                    let quota = s.quota_mut(provider);
                    if let Ok(windows) = refreshed {
                        quota.usage = Some(Usage {
                            checked_at: now(),
                            windows,
                        });
                    }
                    if matches!(quota.gate(now()), crate::Gate::Ready) {
                        quota.blocker =
                            Some("Foreman hit a usage limit. Check usage and retry.".into());
                    }
                    Ok(())
                })?;
                bail!("Foreman reached the provider limit. Check usage.")
            }
            _ => bail!("Foreman did not return a status answer."),
        };
        let answer: String = text
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(1600)
            .collect();
        ensure!(
            !answer.trim().is_empty(),
            "Foreman returned an empty answer."
        );
        Ok(Answer {
            provider,
            answer,
            tokens: response.tokens,
            at: brief.at,
        })
    }
}
