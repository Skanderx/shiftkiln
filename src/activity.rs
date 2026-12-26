//! Summarize the same bounded local history used by Activity and show.
//! Missing measurements remain missing. Event descriptions are never parsed.
use crate::{Phase, Provider, State};
use serde::{Deserialize, Serialize};

pub const HISTORY_LIMIT: usize = 256;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Tokens {
    /// All input tokens including cache reads and writes, counted once.
    pub input: u64,
    pub output: u64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepOutcome {
    #[default]
    Legacy,
    Passed,
    SelfReviewed,
    Committed,
    Revision,
    RevisionLimit,
    NeedsInput,
    Limited,
    Failed,
    Interrupted,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Event {
    pub at: i64,
    pub id: u64,
    pub phase: Phase,
    pub seconds: u64,
    pub message: String,
    #[serde(default)]
    pub outcome: StepOutcome,
    pub elapsed_ms: Option<u64>,
    pub provider: Option<Provider>,
    pub tokens: Option<Tokens>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SessionStats {
    pub attempts: usize,
    pub reviews: usize,
    #[serde(default)]
    pub self_reviews: usize,
    #[serde(default)]
    pub research: usize,
    pub elapsed_ms: u64,
    pub reports: usize,
    pub tokens: Option<Tokens>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Providers {
    pub codex: SessionStats,
    pub claude: SessionStats,
}

/// Outcomes are worker decisions. A requested change is not a confirmed bug,
/// and a timeout or a question supplies no verdict about the code.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Verdicts {
    pub passed: usize,
    pub changes_requested: usize,
    pub no_verdict: usize,
}

impl Verdicts {
    fn record(&mut self, outcome: StepOutcome) {
        match outcome {
            StepOutcome::Passed => self.passed += 1,
            StepOutcome::Revision | StepOutcome::RevisionLimit => self.changes_requested += 1,
            _ => self.no_verdict += 1,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VerificationStats {
    pub quick: Verdicts,
    pub review: Verdicts,
    pub full: Verdicts,
}

impl VerificationStats {
    pub fn description(&self) -> Option<String> {
        let mut parts = Vec::new();
        let mut other = 0;
        for (label, verdicts) in [
            ("Quick", &self.quick),
            ("Review", &self.review),
            ("Full", &self.full),
        ] {
            let total = verdicts.passed + verdicts.changes_requested;
            if total > 0 {
                parts.push(format!("{label} {}/{total}", verdicts.changes_requested));
            }
            other += verdicts.no_verdict;
        }
        if parts.is_empty() {
            return (other > 0).then(|| format!("No verdict yet · {other} incomplete"));
        }
        if other > 0 {
            parts.push(format!("{other} without a verdict"));
        }
        Some(format!("Changes requested · {}", parts.join(" · ")))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Stats {
    pub steps: usize,
    pub legacy_steps: usize,
    pub commits: usize,
    pub revisions: usize,
    pub revision_limits: usize,
    pub needs_input: usize,
    pub limits: usize,
    pub failures: usize,
    pub interruptions: usize,
    pub elapsed_ms: u64,
    pub checks: usize,
    pub failed_checks: usize,
    pub check_ms: u64,
    #[serde(default)]
    pub implementation_ms: u64,
    #[serde(default)]
    pub research_ms: u64,
    #[serde(default)]
    pub review_ms: u64,
    #[serde(default)]
    pub quick_check_ms: u64,
    #[serde(default)]
    pub full_check_ms: u64,
    #[serde(default)]
    pub integration_ms: u64,
    #[serde(default)]
    pub verification: VerificationStats,
    pub providers: Providers,
}

impl State {
    pub(crate) fn record(&mut self, event: Event) {
        if let Some(b) = self
            .tasks
            .iter_mut()
            .find(|t| t.id == event.id)
            .and_then(|t| t.benchmark.as_mut())
        {
            b.stats.observe(&event);
        }
        if self.events.len() >= HISTORY_LIMIT {
            self.events.drain(..=self.events.len() - HISTORY_LIMIT);
        }
        self.events.push(event);
    }

    pub fn stats(&self, id: Option<u64>) -> Stats {
        let mut stats = Stats::default();
        for event in self
            .events
            .iter()
            .filter(|e| id.is_none_or(|id| e.id == id))
        {
            stats.observe(event);
        }
        stats
    }
}

impl Stats {
    fn observe(&mut self, event: &Event) {
        let stats = self;
        stats.steps += 1;
        let ms = event
            .elapsed_ms
            .unwrap_or_else(|| event.seconds.saturating_mul(1000));
        stats.elapsed_ms = stats.elapsed_ms.saturating_add(ms);
        match event.outcome {
            StepOutcome::Legacy => {
                stats.legacy_steps += 1;
                return;
            }
            StepOutcome::Committed => stats.commits += 1,
            StepOutcome::Revision => stats.revisions += 1,
            StepOutcome::RevisionLimit => stats.revision_limits += 1,
            StepOutcome::NeedsInput => stats.needs_input += 1,
            StepOutcome::Limited => stats.limits += 1,
            StepOutcome::Failed => stats.failures += 1,
            StepOutcome::Interrupted => stats.interruptions += 1,
            StepOutcome::Passed | StepOutcome::SelfReviewed => {}
        }
        match event.phase {
            Phase::QuickCheck => stats.verification.quick.record(event.outcome),
            Phase::Review => stats.verification.review.record(event.outcome),
            Phase::Check => stats.verification.full.record(event.outcome),
            _ => {}
        }
        let stage = match event.phase {
            Phase::Implement => Some(&mut stats.implementation_ms),
            Phase::Research => Some(&mut stats.research_ms),
            Phase::Review => Some(&mut stats.review_ms),
            Phase::QuickCheck => Some(&mut stats.quick_check_ms),
            Phase::Check => Some(&mut stats.full_check_ms),
            Phase::Integration => Some(&mut stats.integration_ms),
            _ => None,
        };
        if let Some(duration) = stage {
            *duration = duration.saturating_add(ms);
        }
        if matches!(
            event.phase,
            Phase::QuickCheck | Phase::Check | Phase::Integration
        ) {
            stats.checks += 1;
            stats.check_ms = stats.check_ms.saturating_add(ms);
            if matches!(
                event.outcome,
                StepOutcome::Revision | StepOutcome::RevisionLimit | StepOutcome::Failed
            ) {
                stats.failed_checks += 1;
            }
        }
        let sessions = match event.provider {
            Some(Provider::Codex) => &mut stats.providers.codex,
            Some(Provider::Claude) => &mut stats.providers.claude,
            None => return,
        };
        sessions.attempts += 1;
        sessions.reviews += usize::from(event.phase == Phase::Review);
        sessions.research += usize::from(event.phase == Phase::Research);
        sessions.self_reviews += usize::from(event.outcome == StepOutcome::SelfReviewed);
        sessions.elapsed_ms = sessions.elapsed_ms.saturating_add(ms);
        if let Some(tokens) = event.tokens {
            sessions.reports += 1;
            let sum = sessions.tokens.get_or_insert_default();
            sum.input = sum.input.saturating_add(tokens.input);
            sum.output = sum.output.saturating_add(tokens.output);
        }
    }
}
