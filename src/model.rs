use anyhow::{Context, Result, ensure};
use jiff::{Timestamp, Zoned, tz::TimeZone};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, str::FromStr};

use crate::Meter;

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

    // Evaluate wall time on the local clock. Searching real minutes also handles
    // a missing hour in spring and two occurrences of an hour in autumn.
    fn next_in(&self, instant: Zoned) -> Option<i64> {
        let (a, b) = (minute(&self.start).ok()?, minute(&self.end).ok()?);
        let open = |t: &Zoned| {
            let m = i16::from(t.hour()) * 60 + i16::from(t.minute());
            if a < b {
                (a..b).contains(&m)
            } else {
                m >= a || m < b
            }
        };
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
    pub fn uses_model(self) -> bool {
        matches!(self, Self::Implement | Self::Review)
    }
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    pub project: Project,
    pub title: String,
    pub prompt: String,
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
    pub implementation: String,
    pub review: String,
    pub feedback: String,
    #[serde(default)]
    pub guidance: String,
    pub(crate) revised: bool,
    pub(crate) interrupted: bool,
}

impl Task {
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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub at: i64,
    pub id: u64,
    pub phase: Phase,
    pub seconds: u64,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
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
            "No usage windows. Check your Codex login and refresh usage."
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
pub struct State {
    pub version: u32,
    pub paused: bool,
    pub schedule: Option<Schedule>,
    pub limit: u8,
    pub projects: Vec<Project>,
    pub tasks: Vec<Task>,
    pub active: Option<Active>,
    pub usage: Option<Usage>,
    pub blocker: Option<String>,
    #[serde(default)]
    pub recheck: Option<Recheck>,
    pub events: Vec<Event>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 1,
            paused: true,
            schedule: None,
            limit: 85,
            projects: vec![],
            tasks: vec![],
            active: None,
            usage: None,
            blocker: None,
            recheck: None,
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
    pub worker_online: bool,
}

impl State {
    pub fn task(&self, id: u64) -> Result<&Task> {
        self.tasks
            .iter()
            .find(|t| t.id == id)
            .context("No task with this ID")
    }
    pub fn next(&self) -> Option<&Task> {
        self.tasks.iter().find(|t| {
            t.status == Status::Queued
                && t.after
                    .is_none_or(|id| self.task(id).is_ok_and(|p| p.status == Status::Done))
        })
    }
    pub fn is_active(&self, id: u64) -> bool {
        self.active.as_ref().is_some_and(|a| a.id == id)
    }
    pub(crate) fn record(
        &mut self,
        id: u64,
        phase: Phase,
        seconds: u64,
        message: impl Into<String>,
    ) {
        if self.events.len() >= 256 {
            self.events.drain(..self.events.len() - 255);
        }
        self.events.push(Event {
            at: now(),
            id,
            phase,
            seconds,
            message: message.into(),
        });
    }
    pub fn overview(&self, online: bool, at: i64) -> Overview {
        let next = self.next();
        let task_id = self
            .active
            .as_ref()
            .map(|a| a.id)
            .or_else(|| next.map(|t| t.id));
        let report = |mode, reason: String, next_at| Overview {
            mode,
            reason,
            next_at,
            task_id,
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
            return report(Mode::Running, format!("{step} · #{}", a.id), None);
        }
        if self.paused {
            return report(Mode::Paused, "Resume to allow new steps.".into(), None);
        }
        if let Some(reason) = &self.blocker {
            return report(Mode::Blocked, reason.clone(), None);
        }
        let Some(task) = next else {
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
        let mut open = self.schedule.as_ref().and_then(|s| s.next_open(at));
        if task.phase.uses_model()
            && let Some(retry) = &self.recheck
            && retry.at > at
        {
            let wake = self
                .schedule
                .as_ref()
                .and_then(|s| s.next_open(retry.at))
                .unwrap_or(retry.at);
            return report(
                Mode::Limited,
                format!("Awaiting fresh usage. Recheck {}.", local_time(wake)),
                Some(wake),
            );
        }
        if task.phase.uses_model()
            && let Some(u) = &self.usage
        {
            match u.wait_until(self.limit, at) {
                Err(e) => return report(Mode::Blocked, e.to_string(), None),
                Ok(Some(end)) => {
                    if let Some(s) = &self.schedule {
                        open = s.next_open(end);
                    }
                    let wake = open.unwrap_or(end);
                    let reached = u
                        .windows
                        .iter()
                        .filter(|m| m.used >= self.limit && m.resets_at.is_some_and(|t| t > at))
                        .map(|m| format!("{} at {}%", m.name, m.used))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    return report(
                        Mode::Limited,
                        format!("{reached} · Next check {}", local_time(wake)),
                        Some(wake),
                    );
                }
                Ok(None) => {}
            }
        }
        if let Some(t) = open {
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
            format!("{} · #{}", task.phase.label(), task.id),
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
