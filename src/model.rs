use anyhow::{Context, Result, ensure};
use jiff::{Timestamp, Zoned, tz::TimeZone};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, str::FromStr};

use crate::{Event, Meter};

pub(crate) const QUEUE_VERSION: u32 = 3;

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
    Implement,
    QuickCheck,
    Check,
    Review,
    Commit,
}
impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Prepare => "Prepare",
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
    pub project: Project,
    pub title: String,
    pub prompt: String,
    #[serde(default)]
    pub acceptance: Option<String>,
    pub key: Option<String>,
    pub after: Option<u64>,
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
    pub fn status_label(&self, active: bool) -> &'static str {
        if active {
            "Running"
        } else if self.blocker.is_some() {
            "Needs input"
        } else {
            self.status.label()
        }
    }

    pub fn provider(&self) -> Option<Provider> {
        self.role().map(|role| role.provider)
    }
    // Avoid creating idle worktrees when an implementer is known to be unavailable.
    fn required_provider(&self) -> Option<Provider> {
        if self.phase == Phase::Prepare {
            Some(self.implementer)
        } else {
            self.provider()
        }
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub checked_at: i64,
    pub windows: Vec<Meter>,
}

impl Usage {
    // Unknown resets never grant capacity. A past reset grants permission
    // only to *measure again*, never to start work using a cached result.
    pub fn wait_until(&self, limit: u8, at: i64) -> Result<Option<i64>> {
        ensure!(
            !self.windows.is_empty(),
            "No usage windows. Check your login and refresh usage."
        );
        let mut reset = None;
        for w in &self.windows {
            ensure!(w.used <= 100, "Invalid usage reading. Refresh usage.");
            if w.used >= limit {
                let end = w.resets_at.context(
                    "Usage reached the limit with no reset time. Refresh usage before resuming.",
                )?;
                if end > at {
                    reset = Some(reset.unwrap_or(0).max(end));
                }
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

enum Gate {
    Ready,
    Wait(i64, String),
    Blocked(String),
}

impl Quota {
    fn gate(&self, at: i64) -> Gate {
        if let Some(reason) = &self.blocker {
            return Gate::Blocked(reason.clone());
        }
        if let Some(retry) = &self.recheck
            && retry.at > at
        {
            return Gate::Wait(retry.at, "Awaiting fresh usage".into());
        }
        let Some(usage) = &self.usage else {
            return Gate::Ready;
        };
        match usage.wait_until(self.limit, at) {
            Ok(None) => Gate::Ready,
            Err(e) => Gate::Blocked(e.to_string()),
            Ok(Some(end)) => {
                let reached = usage
                    .windows
                    .iter()
                    .filter(|m| m.used >= self.limit && m.resets_at.is_some_and(|t| t > at))
                    .map(|m| format!("{} at {}%", m.name, m.used))
                    .collect::<Vec<_>>()
                    .join(" · ");
                Gate::Wait(end, reached)
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    pub paused: bool,
    pub schedule: Option<Schedule>,
    pub implementer: Provider,
    // Keep Codex's original on-disk field names when upgrading a v1 queue.
    #[serde(flatten)]
    pub codex: Quota,
    pub claude: Quota,
    pub projects: Vec<Project>,
    pub tasks: Vec<Task>,
    pub active: Option<Active>,
    pub events: Vec<Event>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: QUEUE_VERSION,
            paused: true,
            schedule: None,
            implementer: Provider::Codex,
            codex: Quota::default(),
            claude: Quota::default(),
            projects: vec![],
            tasks: vec![],
            active: None,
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
    pub implementer: Provider,
    pub codex_limit: u8,
    pub claude_limit: u8,
    pub schedule: Option<Schedule>,
}

impl State {
    pub fn preferences(&self) -> Preferences {
        Preferences {
            implementer: self.implementer,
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
        self.implementer == Provider::Claude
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
    fn eligible(&self, task: &Task) -> bool {
        task.status == Status::Queued
            && task
                .after
                .is_none_or(|id| self.task(id).is_ok_and(|p| p.status == Status::Done))
    }

    /// A pause or unfinished dependency is distinct from a provider wait.
    pub fn waiting_on(&self, task: &Task, at: i64) -> Option<Provider> {
        if self.is_active(task.id) || !self.eligible(task) {
            return None;
        }
        let provider = task.required_provider()?;
        (!matches!(self.quota(provider).gate(at), Gate::Ready)).then_some(provider)
    }

    /// Oldest ready task first. An unavailable provider must not stall
    /// independent tasks. With no ready task, wake on the earliest known reset.
    fn select(&self, at: i64) -> Option<(&Task, Gate)> {
        let mut waiting = None;
        let mut earliest = i64::MAX;
        for task in self.tasks.iter().filter(|t| self.eligible(t)) {
            let gate = task
                .required_provider()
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
    pub fn is_active(&self, id: u64) -> bool {
        self.active.as_ref().is_some_and(|a| a.id == id)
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
                Gate::Ready => task.provider(),
                _ => task.required_provider(),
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
                        a.phase.label()
                    ),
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
            let step = if a.probing {
                "Checking usage"
            } else {
                a.phase.label()
            };
            let name = provider.map_or(String::new(), |p| format!("{} · ", p.label()));
            return report(Mode::Running, format!("{name}{step} · #{}", a.id), None);
        }
        if self.paused {
            return report(Mode::Paused, "Resume to allow new steps.".into(), None);
        }
        let Some((task, gate)) = next else {
            if let Some(t) = self.tasks.iter().find(|t| t.blocker.is_some()) {
                return report(
                    Mode::Attention,
                    format!("Task #{} needs input. Open it in Held to reply.", t.id),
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
            format!("{name}{} · #{}", task.phase.label(), task.id),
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
}
