//! Read-only projections of the same dependency, quota and resource rules as dispatch.
use crate::{HumanStatus, Phase, Provider, State, Status, Task, model::Gate, worktree};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

#[derive(Default, Clone)]
pub struct MainHistory(BTreeMap<PathBuf, HashSet<String>>);

impl MainHistory {
    /// Run off the UI thread. A repository that is temporarily absent cannot
    /// hide work. Membership describes local history, never a remote or a verdict.
    pub fn read(state: &State) -> Self {
        Self::for_roots(Self::roots(state))
    }

    pub(crate) fn roots(state: &State) -> BTreeSet<PathBuf> {
        state
            .tasks
            .iter()
            .filter(|t| t.status == Status::Done)
            .map(|t| t.project.root.clone())
            .collect()
    }

    pub(crate) fn for_roots(roots: BTreeSet<PathBuf>) -> Self {
        Self(
            roots
                .into_iter()
                .map(|root| {
                    let commits = worktree::recent_main(&root);
                    (root, commits)
                })
                .collect(),
        )
    }

    pub fn contains(&self, t: &Task) -> bool {
        t.finished_commit().is_ok_and(|sha| {
            self.0
                .get(&t.project.root)
                .is_some_and(|commits| commits.contains(sha))
        })
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Answer,
    CheckEdits,
    Inspect,
    Integrate,
    Draft,
    Accept,
    Try,
}

impl DecisionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Answer => "Answer",
            Self::CheckEdits => "Check edits",
            Self::Inspect => "Inspect",
            Self::Integrate => "Integrate",
            Self::Draft => "Finish draft",
            Self::Accept => "Review required",
            Self::Try => "Try",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Decision {
    pub id: u64,
    pub action: DecisionKind,
    pub downstream: Vec<u64>,
    pub in_local_main: bool,
    pub deferred: bool,
    pub later: bool,
}

/// Edges include *all* unresolved prerequisites, even when another appears
/// first in the queue. A transitive dependent is not promised an immediate start.
#[derive(Default)]
pub struct WaitGraph(BTreeMap<u64, Vec<u64>>);

impl WaitGraph {
    pub fn new(state: &State) -> Self {
        let mut graph = Self::default();
        for task in state
            .tasks
            .iter()
            .filter(|t| t.status == Status::Queued && t.base.is_empty())
        {
            for id in task.dependencies() {
                let id = match state.dependency(task, id) {
                    Ok(p)
                        if p.finished_commit().is_ok()
                            && (task.correction
                                || p.acceptance_gate().is_none()
                                || p.human.status() == HumanStatus::Accepted) =>
                    {
                        continue;
                    }
                    Ok(p) => p.id,
                    Err(_) => id,
                };
                graph.0.entry(id).or_default().push(task.id);
            }
        }
        graph
    }

    pub fn downstream(&self, id: u64) -> Vec<u64> {
        let mut seen = BTreeSet::new();
        let mut visit = vec![id];
        while let Some(next) = visit.pop() {
            if seen.insert(next)
                && let Some(children) = self.0.get(&next)
            {
                visit.extend(children);
            }
        }
        seen.remove(&id);
        seen.into_iter().collect()
    }
}

impl Task {
    pub fn resource(&self) -> &'static str {
        match self.phase {
            Phase::Prepare | Phase::Commit => "git",
            Phase::Check | Phase::QuickCheck | Phase::Integration => "check",
            Phase::Research | Phase::Implement | Phase::Review => "provider",
        }
    }

    /// Prepare reserves Git, but opening a third draft for a busy provider
    /// would not make forward progress.
    pub(crate) fn conflict(
        &self,
        other: &Task,
        required: Option<Provider>,
    ) -> Option<&'static str> {
        if self.provider().is_some() && self.provider() == required {
            Some("provider_busy")
        } else if self.resource() == other.resource() {
            match self.resource() {
                "check" => Some("check_busy"),
                "git" => Some("git_busy"),
                _ => None,
            }
        } else {
            None
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum UsageWait {
    Recheck,
    Saved {
        checked_at: Option<i64>,
        limit: u8,
        windows: Vec<crate::Meter>,
        refresh: String,
    },
}

#[derive(Debug, Serialize)]
pub struct StepPlan {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_wait: Option<UsageWait>,
    pub reason: &'static str,
    pub related: Option<u64>,
    pub first_blocker: Option<u64>,
    pub resource: &'static str,
    pub provider: Option<Provider>,
    pub next_at: Option<i64>,
    pub downstream: Vec<u64>,
}

impl State {
    pub fn provider_admission(&self, p: Provider, at: i64) -> (&'static str, Option<i64>) {
        match self.quota(p).gate(at) {
            Gate::Ready => ("probe_before_call", None),
            Gate::Wait(until, _) => ("waiting", Some(until)),
            Gate::Blocked(_) => ("unavailable", None),
        }
    }

    pub fn decisions(&self, history: &MainHistory) -> Vec<Decision> {
        let graph = WaitGraph::new(self);
        let mut rows = Vec::new();
        for t in &self.tasks {
            let action = match t.status {
                Status::Held if t.needs_input() => DecisionKind::Answer,
                Status::Held if t.can_check_edits() => DecisionKind::CheckEdits,
                Status::Held => DecisionKind::Inspect,
                Status::Queued if self.dependency_wait(t) == Some((t.id, "integration")) => {
                    DecisionKind::Integrate
                }
                Status::Done if t.finished_commit().is_err() => DecisionKind::Inspect,
                Status::Done if t.human.status() == HumanStatus::Draft => DecisionKind::Draft,
                Status::Done if t.human.status() == HumanStatus::Pending => {
                    if t.acceptance_gate().is_some() {
                        DecisionKind::Accept
                    } else {
                        DecisionKind::Try
                    }
                }
                _ => continue,
            };
            let in_local_main = history.contains(t);
            let deferred = action == DecisionKind::Try && t.human.deferred;
            let later = deferred
                || (in_local_main && action == DecisionKind::Try && t.human.passed.is_empty());
            let downstream = graph.downstream(t.id);
            let key = (
                later,
                std::cmp::Reverse(downstream.len()),
                t.updated_at,
                t.id,
            );
            rows.push((
                key,
                Decision {
                    id: t.id,
                    action,
                    downstream,
                    in_local_main,
                    deferred,
                    later,
                },
            ));
        }
        rows.sort_by_key(|(key, _)| *key);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    pub fn explain(&self, t: &Task, at: i64, graph: &WaitGraph) -> StepPlan {
        let mut info = StepPlan {
            usage_wait: None,
            reason: "queued",
            related: None,
            first_blocker: None,
            resource: t.resource(),
            provider: self.required_provider(t, at),
            next_at: None,
            downstream: graph.downstream(t.id),
        };
        info.reason = if self.is_active(t.id) {
            "running"
        } else if t.status == Status::Held {
            info.first_blocker = Some(t.id);
            if t.needs_input() {
                "needs_input"
            } else if t.can_check_edits() {
                "check_edits"
            } else {
                "held"
            }
        } else if let Some((id, why)) = self.dependency_wait(t) {
            info.related = Some(id);
            let mut blocker = id;
            let mut visited = BTreeSet::new();
            while visited.insert(blocker) {
                let Ok(parent) = self.task(blocker) else {
                    break;
                };
                let Some((next, _)) = self.dependency_wait(parent) else {
                    break;
                };
                blocker = next;
            }
            info.first_blocker = Some(blocker);
            if why == "waiting" { "dependency" } else { why }
        } else if self.paused {
            "paused"
        } else if let Some(open) = self.schedule.as_ref().and_then(|hours| hours.next_open(at)) {
            info.next_at = Some(open);
            "scheduled"
        } else if let Some(provider) = self.waiting_on(t, at) {
            let quota = self.quota(provider);
            let (gate, reading) = quota.gate_with_usage(at);
            if let Some(usage) = reading {
                let windows: Vec<_> = usage.limiting_windows(quota.limit, at).cloned().collect();
                if !windows.is_empty() && usage.windows.iter().all(|m| m.used <= 100) {
                    info.usage_wait = Some(UsageWait::Saved {
                        checked_at: (usage.checked_at > 0).then_some(usage.checked_at),
                        limit: quota.limit,
                        windows,
                        refresh: format!(
                            "shiftkiln usage --provider {}",
                            provider.label().to_ascii_lowercase()
                        ),
                    });
                }
            } else if matches!(gate, Gate::Wait(..)) {
                info.usage_wait = Some(UsageWait::Recheck);
            }
            match gate {
                Gate::Wait(until, _) => {
                    info.next_at = Some(until);
                    "provider_wait"
                }
                _ => "provider_unavailable",
            }
        } else if self.next_step(at) == Some(t.id) {
            "next"
        } else if let Some(active) = self.active.as_ref() {
            if !self.parallel || self.second.is_some() {
                "slots_full"
            } else if let Some(reason) = self
                .task(active.id)
                .ok()
                .and_then(|busy| busy.conflict(t, info.provider))
            {
                info.related = Some(active.id);
                reason
            } else if t.phase == Phase::Prepare && self.ready_prepared(at).next().is_some() {
                "finish_open_work"
            } else {
                "queue_order"
            }
        } else {
            "queue_order"
        };
        info
    }
}
