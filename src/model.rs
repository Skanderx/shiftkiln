use anyhow::{Context, Result, ensure};
use jiff::{Timestamp, Zoned, tz::TimeZone};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, str::FromStr};

use crate::{Event, Meter};

pub(crate) const QUEUE_VERSION: u32 = 9;

pub fn now() -> i64 {
    Timestamp::now().as_second()
}

pub fn local_time(epoch: i64) -> String {
    Timestamp::from_second(epoch)
        .map(|t| {
            t.to_zoned(TimeZone::system())
                .strftime("%b %d, %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| "Unknown time".into())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub start: String,
    pub end: String,
}

fn minute(s: &str) -> Result<i16> {
    let (hour, min) = s.split_once(':').context("Use 24-hour time like 09:30")?;
    ensure!(
        hour.len() == 2
            && min.len() == 2
            && [hour, min]
                .iter()
                .all(|s| s.bytes().all(|b| b.is_ascii_digit())),
        "Use 24-hour time like 09:30"
    );
    let (h, m) = (hour.parse::<i16>()?, min.parse::<i16>()?);
    ensure!(h < 24 && m < 60, "Time must be between 00:00 and 23:59");
    Ok(h * 60 + m)
}

impl FromStr for Schedule {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> Result<Self> {
        let (start, end) = value
            .split_once('-')
            .context("Use a daily range like 22:00-07:00 or off")?;
        ensure!(
            minute(start)? != minute(end)?,
            "Start and end must differ. Use off to allow all hours."
        );
        Ok(Self {
            start: start.into(),
            end: end.into(),
        })
    }
}

impl Schedule {
    pub fn label(&self) -> String {
        format!("{}–{}", self.start, self.end)
    }

    fn open_test(&self) -> Option<impl Fn(&Zoned) -> bool> {
        let (a, b) = (minute(&self.start).ok()?, minute(&self.end).ok()?);
        Some(move |t: &Zoned| {
            let m = i16::from(t.hour()) * 60 + i16::from(t.minute());
            if a < b {
                (a..b).contains(&m)
            } else {
                m >= a || m < b
            }
        })
    }

    // The preview uses the same local-time predicate as dispatch. Sampling
    // actual minutes keeps gaps and repeats on daylight-saving days honest.
    #[cfg(feature = "desktop")]
    pub(crate) fn open_minutes(&self, instant: &Zoned) -> Vec<std::ops::Range<u16>> {
        let Some(open) = self.open_test() else {
            return Vec::new();
        };
        let mut spans = Vec::new();
        let mut start = None;
        let base = instant.timestamp().as_second().div_euclid(60) * 60;
        for i in 0..=1440_u16 {
            let allowed = i < 1440
                && Timestamp::from_second(base + i64::from(i) * 60)
                    .is_ok_and(|t| open(&t.to_zoned(instant.time_zone().clone())));
            if allowed {
                start.get_or_insert(i);
            } else if let Some(from) = start.take() {
                spans.push(from..i);
            }
        }
        spans
    }

    // Evaluate wall time on the local clock. Searching real minutes also handles
    // a missing hour in spring and two occurrences of an hour in autumn.
    fn next_in(&self, instant: Zoned) -> Option<i64> {
        let open = self.open_test()?;
        if open(&instant) {
            return None;
        }
        let zone = instant.time_zone();
        let base = instant.timestamp().as_second().div_euclid(60) * 60;
        (1..=60 * 50)
            .map(|i| base + i * 60)
            .find(|&s| Timestamp::from_second(s).is_ok_and(|t| open(&t.to_zoned(zone.clone()))))
            .or(Some(base + 60))
    }

    pub fn next_open(&self, at: i64) -> Option<i64> {
        self.next_in(
            Timestamp::from_second(at)
                .ok()?
                .to_zoned(TimeZone::system()),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub root: PathBuf,
    pub check: String,
    pub quick: Option<String>,
    #[serde(default)]
    pub share_check_hints: bool,
    /// Optional owner-selected program. Only an explicit Try runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub try_command: Option<String>,
}
impl Project {
    pub fn name(&self) -> String {
        self.root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Prepare,
    Integration,
    Research,
    Implement,
    QuickCheck,
    Check,
    Review,
    Commit,
}
/// Work shown to the owner. The worker retains the exact phase for
/// resource admission, evidence and recovery within each stage.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Prepare,
    Implement,
    Verify,
    Commit,
}

impl Stage {
    pub const ALL: [Self; 4] = [Self::Prepare, Self::Implement, Self::Verify, Self::Commit];

    pub fn label(self) -> &'static str {
        match self {
            Self::Prepare => "Prepare",
            Self::Implement => "Implement",
            Self::Verify => "Verify",
            Self::Commit => "Commit",
        }
    }
}

impl Phase {
    pub fn stage(self) -> Stage {
        match self {
            Self::Prepare | Self::Integration | Self::Research => Stage::Prepare,
            Self::Implement => Stage::Implement,
            Self::QuickCheck | Self::Check | Self::Review => Stage::Verify,
            Self::Commit => Stage::Commit,
        }
    }

    pub fn step_label(self) -> &'static str {
        match self {
            Self::Integration => "Check combined base",
            Self::Check => "Full check",
            phase => phase.label(),
        }
    }

    fn worker_label(self, provider: Option<Provider>, probing: bool) -> String {
        let step = if probing {
            "Checking usage"
        } else {
            self.step_label()
        };
        match provider {
            Some(p) => format!("{} · {step}", p.label()),
            _ => step.to_owned(),
        }
    }

    // These short names are also part of the stored check failure signature.
    // Use step_label for display when no provider prefix is present.
    pub fn label(self) -> &'static str {
        match self {
            Self::Prepare => "Prepare",
            Self::Integration => "Integration",
            Self::Research => "Research",
            Self::Implement => "Implement",
            Self::QuickCheck => "Quick check",
            Self::Check => "Check",
            Self::Review => "Review",
            Self::Commit => "Commit",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Queued,
    Held,
    Done,
    Cancelled,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Held => "Held",
            Self::Done => "Done",
            Self::Cancelled => "Cancelled",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Codex,
    Claude,
}

impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentBlocker {
    pub provider: Provider,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    /// Pin the recipient of the task text and repository when the owner queues it.
    pub implementer: Provider,
    #[serde(default)]
    pub agents: crate::AgentSettings,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) research_notes: String,
    pub project: Project,
    pub title: String,
    pub prompt: String,
    /// Exact opt-in snapshots, immutable across retries and later edits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub specs: Vec<crate::memory::Snapshot>,
    #[serde(default)]
    pub acceptance: Option<String>,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub guide_from: Option<u64>,
    #[serde(default)]
    pub human: crate::HumanReview,
    pub key: Option<String>,
    pub after: Option<u64>,
    #[serde(default)]
    pub also_after: Vec<u64>,
    #[serde(default)]
    pub integrated_commits: Vec<String>,
    #[serde(default)]
    pub factory: Option<crate::Assignment>,
    /// Only an owner-confirmed correction may use an unaccepted gated parent.
    #[serde(default)]
    pub correction: bool,
    #[serde(default)]
    pub benchmark: Option<crate::Benchmark>,
    pub status: Status,
    pub phase: Phase,
    pub created_at: i64,
    pub updated_at: i64,
    pub attempts: u32,
    /// Independent tasks pin HEAD at enqueue. Dependencies pin their parent's approved result.
    pub source_commit: Option<String>,
    pub base: String,
    #[serde(default)]
    pub local_failure: String,
    #[serde(default)]
    pub verification: crate::Verification,
    pub tree: String,
    pub commit: Option<String>,
    pub note: String,
    #[serde(default)]
    pub blocker: Option<AgentBlocker>,
    pub implementation: String,
    pub review: String,
    pub feedback: String,
    #[serde(default)]
    pub guidance: String,
    /// Preserve the question behind a short owner answer across fresh sessions.
    #[serde(default)]
    pub previous_question: Option<String>,
    pub(crate) revised: bool,
    pub(crate) interrupted: bool,
}

impl Task {
    pub fn dependencies(&self) -> impl Iterator<Item = u64> + '_ {
        self.after
            .into_iter()
            .chain(self.also_after.iter().copied())
    }

    pub fn acceptance_gate(&self) -> Option<&str> {
        self.factory.as_ref()?.route.gate.as_deref()
    }

    pub fn status_label(&self, active: bool) -> &'static str {
        if active {
            "Running"
        } else if self.needs_input() {
            "Needs input"
        } else if self.can_check_edits() {
            "Awaiting checks"
        } else {
            self.status.label()
        }
    }

    pub fn provider(&self) -> Option<Provider> {
        self.role().map(|role| role.provider)
    }

    pub fn branch(&self) -> String {
        format!("shiftkiln/task-{}", self.id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Active {
    pub id: u64,
    pub phase: Phase,
    pub since: i64,
    pub probing: bool,
    #[serde(default)]
    pub deadline_at: Option<i64>,
}

impl Active {
    pub(crate) fn step_label(&self) -> &'static str {
        if self.probing {
            "Checking usage"
        } else {
            self.phase.step_label()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub checked_at: i64,
    pub windows: Vec<Meter>,
}

impl Meter {
    fn limits_at(&self, limit: u8, at: i64) -> bool {
        self.used >= limit && self.resets_at.is_none_or(|end| end > at)
    }
}

impl Usage {
    pub(crate) fn limiting_windows(&self, limit: u8, at: i64) -> impl Iterator<Item = &Meter> {
        self.windows.iter().filter(move |m| m.limits_at(limit, at))
    }

    // Unknown resets never grant capacity. A past reset grants permission
    // only to *measure again*, never to start work using a cached result.
    pub fn wait_until(&self, limit: u8, at: i64) -> Result<Option<i64>> {
        self.evaluate_windows(limit, at, |_| {})
    }

    fn evaluate_windows(
        &self,
        limit: u8,
        at: i64,
        mut on_wait: impl FnMut(&Meter),
    ) -> Result<Option<i64>> {
        ensure!(
            !self.windows.is_empty(),
            "No usage windows. Check your login and refresh usage."
        );
        let mut reset = None;
        for w in &self.windows {
            ensure!(w.used <= 100, "Invalid usage reading. Refresh usage.");
            if w.limits_at(limit, at) {
                let end = w.resets_at.context(
                    "Usage reached the limit with no reset time. Refresh usage before resuming.",
                )?;
                reset = Some(reset.unwrap_or(0).max(end));
                on_wait(w);
            }
        }
        Ok(reset)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recheck {
    pub at: i64,
    pub count: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Quota {
    pub limit: u8,
    pub usage: Option<Usage>,
    pub blocker: Option<String>,
    pub recheck: Option<Recheck>,
}

impl Default for Quota {
    fn default() -> Self {
        Self {
            limit: 85,
            usage: None,
            blocker: None,
            recheck: None,
        }
    }
}

pub(crate) enum Gate {
    Ready,
    Wait(i64, String),
    Blocked(String),
}

impl Quota {
    pub(crate) fn gate(&self, at: i64) -> Gate {
        self.gate_with_usage(at).0
    }

    // Only attribute a decision to the saved reading when the gate consulted it.
    pub(crate) fn gate_with_usage(&self, at: i64) -> (Gate, Option<&Usage>) {
        if let Some(reason) = &self.blocker {
            return (Gate::Blocked(reason.clone()), None);
        }
        if let Some(retry) = &self.recheck
            && retry.at > at
        {
            return (Gate::Wait(retry.at, "Awaiting fresh usage".into()), None);
        }
        let Some(usage) = &self.usage else {
            return (Gate::Ready, None);
        };
        let mut reached = Vec::new();
        let gate = match usage.evaluate_windows(self.limit, at, |m| {
            reached.push(format!("{} at {}%", m.name, m.used));
        }) {
            Ok(None) => Gate::Ready,
            Err(e) => Gate::Blocked(e.to_string()),
            Ok(Some(end)) => Gate::Wait(end, reached.join(" · ")),
        };
        (gate, Some(usage))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    pub paused: bool,
    pub schedule: Option<Schedule>,
    pub implementer: Provider,
    #[serde(default)]
    pub agents: crate::AgentSettings,
    #[serde(default)]
    pub foreman: crate::Foreman,
    /// Owner permission for pending independent reviews, including existing work.
    #[serde(default)]
    pub claude_review_fallback: bool,
    // Keep Codex's original on-disk field names when upgrading a v1 queue.
    #[serde(flatten)]
    pub codex: Quota,
    pub claude: Quota,
    pub projects: Vec<Project>,
    #[serde(default)]
    pub factories: std::collections::BTreeMap<PathBuf, crate::Factory>,
    pub tasks: Vec<Task>,
    /// Keep the oldest claim first so single-task clients have a stable focus.
    pub active: Option<Active>,
    #[serde(default)]
    pub second: Option<Active>,
    #[serde(default)]
    pub parallel: bool,
    pub events: Vec<Event>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: QUEUE_VERSION,
            paused: true,
            schedule: None,
            implementer: Provider::Codex,
            agents: Default::default(),
            claude_review_fallback: false,
            foreman: Default::default(),
            codex: Quota::default(),
            claude: Quota::default(),
            projects: vec![],
            factories: Default::default(),
            tasks: vec![],
            active: None,
            second: None,
            parallel: false,
            events: vec![],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Offline,
    Paused,
    Pausing,
    Scheduled,
    Limited,
    Blocked,
    Idle,
    Ready,
    Running,
    Attention,
}
impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Offline => "Worker offline",
            Self::Paused => "Paused",
            Self::Pausing => "Pausing",
            Self::Scheduled => "Scheduled",
            Self::Limited => "Waiting for reset",
            Self::Blocked => "Action needed",
            Self::Idle => "Idle",
            Self::Ready => "Ready",
            Self::Running => "Working",
            Self::Attention => "Needs review",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Overview {
    pub mode: Mode,
    pub reason: String,
    pub next_at: Option<i64>,
    pub task_id: Option<u64>,
    pub provider: Option<Provider>,
    pub worker_online: bool,
}

/// Editable settings are separate from the provider's latest readings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub parallel: bool,
    pub implementer: Provider,
    pub agents: crate::AgentSettings,
    pub foreman: crate::Foreman,
    pub claude_review_fallback: bool,
    pub codex_limit: u8,
    pub claude_limit: u8,
    pub schedule: Option<Schedule>,
}

impl State {
    pub fn preferences(&self) -> Preferences {
        Preferences {
            parallel: self.parallel,
            implementer: self.implementer,
            agents: self.agents,
            foreman: self.foreman,
            claude_review_fallback: self.claude_review_fallback,
            codex_limit: self.codex.limit,
            claude_limit: self.claude.limit,
            schedule: self.schedule.clone(),
        }
    }

    pub fn quota(&self, provider: Provider) -> &Quota {
        match provider {
            Provider::Codex => &self.codex,
            Provider::Claude => &self.claude,
        }
    }
    pub(crate) fn quota_mut(&mut self, provider: Provider) -> &mut Quota {
        match provider {
            Provider::Codex => &mut self.codex,
            Provider::Claude => &mut self.claude,
        }
    }

    pub fn uses_claude(&self) -> bool {
        self.claude_review_fallback
            || self.implementer == Provider::Claude
            || self.tasks.iter().any(|t| {
                t.implementer == Provider::Claude
                    && matches!(t.status, Status::Queued | Status::Held)
            })
    }
    pub fn task(&self, id: u64) -> Result<&Task> {
        self.tasks
            .iter()
            .find(|t| t.id == id)
            .context("No task with this ID")
    }
    pub fn dependency(&self, task: &Task, id: u64) -> Result<&Task> {
        let mut parent = self.task(id)?;
        while !task.correction && parent.acceptance_gate().is_some() {
            let Some(fix) = parent.human.fix_id else {
                break;
            };
            let child = self.task(fix)?;
            ensure!(
                fix > parent.id
                    && child.correction
                    && child.after == Some(parent.id)
                    && child.project.root == task.project.root,
                "Invalid correction chain"
            );
            parent = child;
        }
        Ok(parent)
    }

    /// Once a worktree is prepared the source is pinned. A later restart
    /// of a human checklist must never strand a running step.
    pub fn dependency_wait(&self, task: &Task) -> Option<(u64, &'static str)> {
        if task.status != Status::Queued || !task.base.is_empty() {
            return None;
        }
        let mut combined = !task.also_after.is_empty() && task.source_commit.is_some();
        for (index, id) in task.dependencies().enumerate() {
            let Ok(parent) = self.dependency(task, id) else {
                return Some((id, "waiting"));
            };
            let Ok(sha) = parent.finished_commit() else {
                return Some((parent.id, "waiting"));
            };
            if !task.correction
                && parent.acceptance_gate().is_some()
                && parent.human.status() != crate::HumanStatus::Accepted
            {
                return Some((parent.id, "approval"));
            }
            combined &= task.integrated_commits.get(index).is_some_and(|s| s == sha);
        }
        (!task.also_after.is_empty() && !combined).then_some((task.id, "integration"))
    }

    /// Compare the exact dependency revisions again after Git ancestry checks
    /// outside the queue lock. A concurrent human correction invalidates a join.
    pub(crate) fn integration_sources(&self, id: u64) -> Result<Vec<String>> {
        let t = self.task(id)?;
        ensure!(
            t.status == Status::Queued
                && !self.is_active(id)
                && t.base.is_empty()
                && !t.also_after.is_empty(),
            "Choose a pending task with multiple prerequisites"
        );
        ensure!(
            self.dependency_wait(t)
                .is_none_or(|(_, reason)| reason == "integration"),
            "Wait for all required commits and human approvals"
        );
        t.dependencies()
            .map(|id| Ok(self.dependency(t, id)?.finished_commit()?.to_owned()))
            .collect()
    }

    pub fn eligible(&self, task: &Task) -> bool {
        task.status == Status::Queued && self.dependency_wait(task).is_none()
    }

    /// Route only a pending, independent review. A failed probe, a busy slot
    /// or a previous verdict is never permission to use another account.
    /// Keep an admitted session pinned even if the owner changes this setting.
    pub fn reviewer_for(&self, task: &Task, at: i64) -> Option<Provider> {
        if task.phase != Phase::Review || task.status != Status::Queued || self.is_active(task.id) {
            return task.reviewer();
        }
        if self.claude_review_fallback
            && task.benchmark.is_none()
            && !task.verification.requires_codex
            && self.codex.recheck.is_none()
            && let Gate::Wait(codex_reset, _) = self.codex.gate(at)
        {
            match self.claude.gate(at) {
                Gate::Ready => return Some(Provider::Claude),
                Gate::Wait(end, _) if end < codex_reset => return Some(Provider::Claude),
                _ => {}
            }
        }
        Some(Provider::Codex)
    }

    pub fn role_summary(&self, task: &Task, at: i64) -> String {
        let role = task.implementer.label();
        let plan = if task.agents.research {
            format!("{} research · ", task.implementer.light_model())
        } else {
            String::new()
        };
        let review = if self.claude_review_fallback
            && task.benchmark.is_none()
            && task.review_path() == crate::ReviewMode::Independent
            && !task.verification.reviewed
            && task.phase != Phase::Review
        {
            "Independent review by Codex or Claude"
        } else {
            task.review_label_for(self.reviewer_for(task, at))
        };
        format!("{plan}{role} implements · {review}")
    }

    pub fn provider_for(&self, task: &Task, at: i64) -> Option<Provider> {
        if task.phase == Phase::Review {
            self.reviewer_for(task, at)
        } else {
            task.provider()
        }
    }

    pub(crate) fn required_provider(&self, task: &Task, at: i64) -> Option<Provider> {
        if task.phase == Phase::Prepare {
            Some(task.implementer)
        } else {
            self.provider_for(task, at)
        }
    }

    /// A pause or unfinished dependency is distinct from a provider wait.
    pub fn waiting_on(&self, task: &Task, at: i64) -> Option<Provider> {
        if self.is_active(task.id) || !self.eligible(task) {
            return None;
        }
        let provider = self.required_provider(task, at)?;
        (!matches!(self.quota(provider).gate(at), Gate::Ready)).then_some(provider)
    }

    /// Oldest ready task first. An unavailable provider must not stall
    /// independent tasks. With no ready task, wake on the earliest known reset.
    fn select(&self, at: i64) -> Option<(&Task, Gate)> {
        let mut waiting = None;
        let mut earliest = i64::MAX;
        for task in self.tasks.iter().filter(|t| self.eligible(t)) {
            let gate = self
                .required_provider(task, at)
                .map_or(Gate::Ready, |p| self.quota(p).gate(at));
            match gate {
                Gate::Ready => return Some((task, gate)),
                Gate::Wait(end, _) if end < earliest => {
                    earliest = end;
                    waiting = Some((task, gate));
                }
                Gate::Blocked(_) if waiting.is_none() => waiting = Some((task, gate)),
                _ => {}
            }
        }
        waiting
    }
    pub fn running(&self) -> impl Iterator<Item = &Active> {
        self.active.iter().chain(self.second.iter())
    }
    pub fn active_for(&self, id: u64) -> Option<&Active> {
        self.running().find(|a| a.id == id)
    }
    pub(crate) fn task_mut(&mut self, id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }
    pub fn is_active(&self, id: u64) -> bool {
        self.active_for(id).is_some()
    }
    pub(crate) fn claim(&mut self, active: Active) -> Result<()> {
        ensure!(
            !self.is_active(active.id) && self.second.is_none(),
            "Step already claimed"
        );
        if self.active.is_some() {
            self.second = Some(active);
        } else {
            self.active = Some(active);
        }
        Ok(())
    }
    pub(crate) fn release(&mut self, id: u64) -> Result<()> {
        if self.active.as_ref().is_some_and(|a| a.id == id) {
            self.active = self.second.take();
        } else {
            ensure!(
                self.second.as_ref().is_some_and(|a| a.id == id),
                "Lost the current task"
            );
            self.second = None;
        }
        Ok(())
    }

    fn ready_for_slot(&self, at: i64) -> impl Iterator<Item = &Task> {
        self.tasks.iter().filter(move |t| {
            !self.is_active(t.id) && self.eligible(t) && self.waiting_on(t, at).is_none()
        })
    }

    // Decide before checking conflicts. Even a conflicting ready draft
    // prevents opening a third worktree, but a blocked draft does not.
    pub(crate) fn ready_prepared(&self, at: i64) -> impl Iterator<Item = &Task> {
        self.ready_for_slot(at)
            .filter(|t| t.phase != Phase::Prepare)
    }

    /// Select a free step under the same policy used for single-task runs.
    /// Never speculate on a dependency. Keep one suite, one Git mutation
    /// and one admission per provider in flight, even across repositories.
    pub fn next_step(&self, at: i64) -> Option<u64> {
        if self.paused
            || self
                .schedule
                .as_ref()
                .is_some_and(|s| s.next_open(at).is_some())
        {
            return None;
        }
        let Some(active) = &self.active else {
            return self
                .select(at)
                .and_then(|(t, gate)| matches!(gate, Gate::Ready).then_some(t.id));
        };
        if !self.parallel || self.second.is_some() {
            return None;
        }
        let busy = self.task(active.id).ok()?;
        let compatible = |other: &&Task| {
            busy.conflict(other, self.required_provider(other, at))
                .is_none()
        };
        let mut prepared = self.ready_prepared(at).peekable();
        if prepared.peek().is_some() {
            prepared.find(compatible)
        } else {
            self.ready_for_slot(at).find(compatible)
        }
        .map(|t| t.id)
    }
    pub fn overview(&self, online: bool, at: i64) -> Overview {
        let next = self.select(at);
        let task_id = self
            .active
            .as_ref()
            .map(|a| a.id)
            .or_else(|| next.as_ref().map(|(t, _)| t.id));
        let provider = if let Some(a) = &self.active {
            self.task(a.id).ok().and_then(Task::provider)
        } else {
            next.as_ref().and_then(|(task, gate)| match gate {
                Gate::Ready => self.provider_for(task, at),
                _ => self.required_provider(task, at),
            })
        };
        let report = |mode, reason: String, next_at| Overview {
            mode,
            reason,
            next_at,
            task_id,
            provider,
            worker_online: online,
        };
        if let Some(a) = &self.active {
            if !online {
                return report(
                    Mode::Offline,
                    format!(
                        "Task #{} stopped during {}. Start the worker to recover.",
                        a.id,
                        a.phase.step_label()
                    ),
                    None,
                );
            }
            if let Some(b) = &self.second {
                let work = format!(
                    "#{} {} · #{} {}",
                    a.id,
                    a.step_label(),
                    b.id,
                    b.step_label()
                );
                return report(
                    if self.paused {
                        Mode::Pausing
                    } else {
                        Mode::Running
                    },
                    work,
                    None,
                );
            }
            if self.paused {
                return report(
                    Mode::Pausing,
                    "The current step will finish before the worker pauses.".into(),
                    None,
                );
            }
            let step = a.phase.worker_label(provider, a.probing);
            return report(Mode::Running, format!("{step} · #{}", a.id), None);
        }
        if self.paused {
            return report(Mode::Paused, "Resume to allow new steps.".into(), None);
        }
        let Some((task, gate)) = next else {
            if let Some(t) = self
                .tasks
                .iter()
                .find(|t| t.needs_input())
                .or_else(|| self.tasks.iter().find(|t| t.can_check_edits()))
            {
                return report(
                    Mode::Attention,
                    if t.needs_input() {
                        format!("Task #{} needs input. Open it in Held to reply.", t.id)
                    } else {
                        format!(
                            "Task #{} stopped before testing. Open it in Held to check the edits.",
                            t.id
                        )
                    },
                    None,
                );
            }
            if let Some((id, _)) = self
                .tasks
                .iter()
                .filter_map(|t| self.dependency_wait(t))
                .find(|(_, why)| *why == "integration")
            {
                return report(
                    Mode::Attention,
                    format!("Task #{id} needs a commit containing all prerequisites."),
                    None,
                );
            }
            if let Some((id, _)) = self
                .tasks
                .iter()
                .filter_map(|t| self.dependency_wait(t))
                .find(|(_, why)| *why == "approval")
            {
                return report(
                    Mode::Attention,
                    format!("Try task #{id} and accept it to release dependent work."),
                    None,
                );
            }
            if self
                .tasks
                .iter()
                .any(|t| matches!(t.status, Status::Held | Status::Queued))
            {
                return report(
                    Mode::Attention,
                    "Inspect held tasks and dependencies before retrying.".into(),
                    None,
                );
            }
            return report(Mode::Idle, "The queue is empty.".into(), None);
        };
        let name = provider.map_or(String::new(), |p| format!("{} · ", p.label()));
        match gate {
            Gate::Blocked(reason) => return report(Mode::Blocked, format!("{name}{reason}"), None),
            Gate::Wait(end, reason) => {
                let wake = self
                    .schedule
                    .as_ref()
                    .and_then(|s| s.next_open(end))
                    .unwrap_or(end);
                return report(
                    Mode::Limited,
                    format!("{name}{reason} · Next check {}", local_time(wake)),
                    Some(wake),
                );
            }
            Gate::Ready => {}
        }
        if let Some(t) = self.schedule.as_ref().and_then(|s| s.next_open(at)) {
            return report(
                Mode::Scheduled,
                format!("Next window opens {}.", local_time(t)),
                Some(t),
            );
        }
        if !online {
            return report(
                Mode::Offline,
                "Open the app or run shiftkiln run to start work.".into(),
                None,
            );
        }
        report(
            Mode::Ready,
            format!(
                "{} · #{}",
                task.phase.worker_label(provider, false),
                task.id
            ),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_daily_range() {
        for bad in [
            "00:00-00:00",
            "1:10-13:00",
            "23:00-24:00",
            "12:66-16:10",
            "-1:10-11:10",
            "1a:20-19:00",
        ] {
            assert!(bad.parse::<Schedule>().is_err(), "{bad}")
        }
        let s: Schedule = "22:00-07:00".parse().unwrap();
        for t in ["22:00", "23:59", "00:00", "06:59"] {
            let when: Zoned = format!("2026-01-01T{t}[UTC]").parse().unwrap();
            assert_eq!(s.next_in(when), None);
        }
        let close: Zoned = "2026-01-01T07:00[UTC]".parse().unwrap();
        assert_eq!(
            s.next_in(close.clone()),
            Some(close.timestamp().as_second() + 15 * 3600)
        );
    }
    #[test]
    fn missing_and_repeated_hours_use_local_wall_time() {
        let s: Schedule = "02:30-04:00".parse().unwrap();
        let spring: Zoned = "2026-03-08T01:59-05:00[America/New_York]".parse().unwrap();
        assert_eq!(
            s.next_in(spring.clone()),
            Some(spring.timestamp().as_second() + 60)
        );
        let repeated: Schedule = "01:15-01:30".parse().unwrap();
        let fall: Zoned = "2026-11-01T01:45-04:00[America/New_York]".parse().unwrap();
        assert_eq!(
            repeated.next_in(fall.clone()),
            Some(fall.timestamp().as_second() + 1800)
        );
    }
    #[test]
    fn every_window_can_stop_work() {
        let meter = |used, resets_at| Meter {
            name: "Test".into(),
            used,
            resets_at,
        };
        let mut u = Usage {
            checked_at: 1,
            windows: vec![meter(85, Some(30)), meter(95, Some(45))],
        };
        assert_eq!(u.wait_until(85, 10).unwrap(), Some(45));
        assert_eq!(u.wait_until(85, 45).unwrap(), None);
        assert_eq!(u.wait_until(96, 10).unwrap(), None);
        u.windows = vec![meter(85, None)];
        assert!(u.wait_until(85, 10).is_err());
        u.windows.clear();
        assert!(u.wait_until(85, 10).is_err());
    }

    #[test]
    fn quota_admission_tracks_only_outstanding_windows() {
        let mut state = State::default();
        let provider = Provider::Claude;
        let meter = |name: &str, used, resets_at| Meter {
            name: name.into(),
            used,
            resets_at,
        };
        let usage = Usage {
            checked_at: 1,
            windows: vec![
                meter("weekly", 66, Some(45)),
                meter("session", 65, Some(30)),
                meter("other", 64, Some(60)),
            ],
        };
        state.claude.limit = 65;
        state.claude.usage = Some(usage.clone());
        state.codex.usage = Some(usage);
        for (at, reason) in [
            (10, "weekly at 66% · session at 65%"),
            (30, "weekly at 66%"),
        ] {
            assert_eq!(
                state.provider_admission(provider, at),
                ("waiting", Some(45))
            );
            assert!(matches!(state.claude.gate(at), Gate::Wait(_, text) if text == reason));
        }
        assert_eq!(
            state.provider_admission(provider, 45),
            ("probe_before_call", None)
        );
        assert_eq!(
            state.provider_admission(Provider::Codex, 10),
            ("probe_before_call", None)
        );
    }

    #[test]
    fn quota_admission_rejects_partial_or_missing_readings() {
        let mut state = State::default();
        let provider = Provider::Codex;
        let meter = |used, resets_at| Meter {
            name: "Test".into(),
            used,
            resets_at,
        };
        for windows in [
            vec![],
            vec![meter(90, Some(50)), meter(101, Some(60))],
            vec![meter(90, Some(50)), meter(85, None)],
        ] {
            state.codex.usage = Some(Usage {
                checked_at: 1,
                windows,
            });
            assert_eq!(
                state.provider_admission(provider, 10),
                ("unavailable", None)
            );
        }
        state.codex.recheck = Some(Recheck { at: 20, count: 1 });
        assert_eq!(
            state.provider_admission(provider, 10),
            ("waiting", Some(20))
        );
        assert_eq!(
            state.provider_admission(provider, 20),
            ("unavailable", None)
        );
        state.codex.blocker = Some("Retry usage".into());
        assert!(matches!(state.codex.gate(10), Gate::Blocked(text) if text == "Retry usage"));
    }
}
