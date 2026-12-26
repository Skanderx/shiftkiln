//! Host verification is bound to a single staged tree. Never infer a pass
//! from a model summary, a filename, or the (rolling) Activity history.
use crate::{Phase, Status, Task, check, now};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckRecord {
    pub phase: Phase,
    pub attempt: u32,
    pub at: i64,
    pub tree: String,
    pub elapsed_ms: u64,
    /// No exit code means the command or its environment failed.
    pub exit: Option<i32>,
    pub proof: Option<String>,
    pub files: usize,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    signature: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Verification {
    pub(crate) legacy_order: bool,
    pub tree: String,
    pub attempt: u32,
    pub implementation_ms: Option<u64>,
    pub quick_ms: Option<u64>,
    pub full_ms: Option<u64>,
    /// Only an independent reviewer can set this receipt.
    pub reviewed: bool,
    /// Identity of the independent reviewer for this tree, if selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<crate::Provider>,
    /// This tree cannot be represented completely in the file-only review prompt.
    pub(crate) requires_codex: bool,
    pub self_reviewed: bool,
    pub risk: Option<crate::ChangeRisk>,
    pub handoff: bool,
    pub recent: Vec<CheckRecord>,
}

impl Verification {
    pub(crate) fn reset(&mut self) {
        *self = Self {
            recent: std::mem::take(&mut self.recent),
            ..Default::default()
        };
    }

    pub(crate) fn begin(&mut self, tree: &str, attempt: u32) {
        self.reset();
        self.tree = tree.into();
        self.attempt = attempt;
    }

    pub fn last_check(&self) -> Option<&CheckRecord> {
        self.recent.last()
    }

    /// Match only the immediately preceding result of this same check.
    /// A pass breaks the sequence, even when an older failure looks identical.
    pub fn repeat(&self) -> Option<&'static str> {
        self.repeat_at(self.recent.len().checked_sub(1)?)
    }

    fn repeat_at(&self, index: usize) -> Option<&'static str> {
        let last = self.recent.get(index)?;
        let signature = last.signature.as_ref()?;
        let previous = self.recent[..index]
            .iter()
            .rev()
            .find(|e| e.phase == last.phase)?;
        if previous.signature.as_ref()? != signature {
            return None;
        }
        if previous.tree == last.tree {
            Some("unchanged_failure")
        } else {
            Some("recurring_failure")
        }
    }
}

impl Task {
    pub fn review_first(&self) -> bool {
        self.project.quick.is_some() && !self.verification.legacy_order
    }

    pub fn repeated_failure(&self) -> Option<&'static str> {
        if self.status != Status::Held || self.blocker.is_some() || self.tree.is_empty() {
            return None;
        }
        let v = &self.verification;
        let latest = v.last_check()?;
        if latest.attempt != self.attempts || latest.tree != self.tree {
            return None;
        }
        v.repeat()
    }

    pub(crate) fn check_prerequisites(&self) -> Result<()> {
        let proof = &self.verification;
        if proof.legacy_order {
            // A v6 worker may already have run one or both checks. Preserve
            // its phase exactly. Any new candidate resets this exception.
            return Ok(());
        }
        if !matches!(
            self.phase,
            Phase::QuickCheck | Phase::Review | Phase::Check | Phase::Commit
        ) {
            return Ok(());
        }
        ensure!(
            !self.tree.is_empty() && proof.tree == self.tree && proof.attempt == self.attempts,
            "The verification record belongs to a different revision. Inspect the worktree and retry with a note."
        );
        if self.phase != Phase::QuickCheck && self.project.quick.is_some() {
            ensure!(
                proof.quick_ms.is_some(),
                "Missing quick check for this tree."
            );
        }
        if self.phase == Phase::Commit || self.phase == Phase::Review && !self.review_first() {
            ensure!(proof.full_ms.is_some(), "Missing full check for this tree.");
        }
        if self.review_path() == crate::ReviewMode::SameSession {
            ensure!(
                proof.self_reviewed
                    && !proof.reviewed
                    && !self.review.trim().is_empty()
                    && self.phase != Phase::Review,
                "Invalid self-review for this tree."
            );
        } else {
            ensure!(
                !proof.self_reviewed && self.review_path() == crate::ReviewMode::Independent,
                "Missing review decision for this tree."
            );
            if self.phase == Phase::Commit || self.phase == Phase::Check && self.review_first() {
                ensure!(
                    proof.reviewed && !self.review.is_empty(),
                    "Missing independent approval for this tree."
                );
            }
        }
        Ok(())
    }

    pub(crate) fn checked(
        &mut self,
        command: &str,
        elapsed_ms: u64,
        outcome: Option<&check::Outcome>,
    ) {
        let exit = outcome.map(|o| o.exit);
        let signature = outcome
            .filter(|o| {
                o.exit != 0
                    && o.exit != check::TEMPORARY_FAILURE
                    && !o.hint.as_deref().unwrap_or(&o.tail).trim().is_empty()
            })
            .map(|o| {
                let diagnostic = o.hint.as_deref().unwrap_or(&o.tail);
                let key = format!(
                    "{}\0{command}\0{}\0{diagnostic}",
                    self.phase.label(),
                    o.exit
                );
                Sha256::digest(key.as_bytes())
                    .iter()
                    .map(|v| format!("{v:02x}"))
                    .collect::<String>()
            });
        let v = &mut self.verification;
        if exit == Some(0) {
            match self.phase {
                Phase::QuickCheck => v.quick_ms = Some(elapsed_ms),
                Phase::Check => v.full_ms = Some(elapsed_ms),
                _ => {}
            }
        }
        let entry = CheckRecord {
            at: now(),
            phase: self.phase,
            attempt: self.attempts,
            tree: self.tree.clone(),
            elapsed_ms,
            exit,
            signature,
            proof: outcome.and_then(|o| o.proof.clone()),
            files: outcome.map_or(0, |o| o.files),
        };
        v.recent.push(entry);
        v.recent.drain(..v.recent.len().saturating_sub(12));
    }
}

#[derive(Debug, Serialize)]
pub struct CheckAlert {
    pub task: u64,
    pub phase: Phase,
    pub at: i64,
    pub reason: &'static str,
    pub resolved_at: Option<i64>,
}

impl crate::State {
    /// A retained event can explain an older check. It is never used in place
    /// of a verification receipt for the current tree.
    pub fn last_local_check(&self, t: &Task) -> Option<String> {
        if let Some(record) = t.verification.last_check() {
            return Some(record.summary());
        }
        let e = self.events.iter().rev().find(|e| {
            e.id == t.id
                && matches!(
                    e.phase,
                    Phase::QuickCheck | Phase::Check | Phase::Integration
                )
        })?;
        let state = match e.outcome {
            crate::StepOutcome::Passed => "passed",
            crate::StepOutcome::Revision | crate::StepOutcome::RevisionLimit => "failed",
            crate::StepOutcome::Interrupted | crate::StepOutcome::Failed => "stopped",
            _ => "recorded",
        };
        Some(format!(
            "{} {state} · {}s · earlier activity",
            e.phase.step_label(),
            e.elapsed_ms.map_or(e.seconds, |ms| ms / 1000)
        ))
    }
}

impl CheckRecord {
    pub fn outcome(&self) -> &'static str {
        match self.exit {
            Some(0) => "passed",
            None | Some(check::TEMPORARY_FAILURE) => "incomplete",
            _ => "failed",
        }
    }

    pub fn summary(&self) -> String {
        format!(
            "{} {} · {:.1}s · attempt {}",
            self.phase.step_label(),
            self.outcome(),
            self.elapsed_ms as f64 / 1000.,
            self.attempt
        )
    }
}

impl Task {
    /// A short, untrusted suggestion. It never counts as evidence or changes
    /// the owner's acceptance criteria or checklist.
    pub fn review_focus(&self) -> Option<&str> {
        self.review
            .lines()
            .filter_map(|line| line.trim().strip_prefix("VERIFY:"))
            .map(str::trim)
            .find(|line| {
                !line.is_empty() && line.len() <= 336 && !line.chars().any(char::is_control)
            })
    }

    pub fn check_alerts(&self) -> Vec<CheckAlert> {
        let v = &self.verification;
        v.recent
            .iter()
            .enumerate()
            .filter_map(|(index, record)| {
                let reason = v.repeat_at(index)?;
                let resolved_at = v.recent[index + 1..]
                    .iter()
                    .find(|r| r.phase == record.phase && r.exit == Some(0))
                    .map(|r| r.at);
                Some(CheckAlert {
                    task: self.id,
                    phase: record.phase,
                    at: record.at,
                    reason,
                    resolved_at,
                })
            })
            .collect()
    }

    pub fn missing_proof(&self) -> Vec<&'static str> {
        let v = &self.verification;
        let mut missing = Vec::new();
        if v.legacy_order {
            missing.push("legacy_receipts");
        } else {
            if self.project.quick.is_some() && v.quick_ms.is_none() {
                missing.push("quick_check");
            }
            if !v.reviewed && !v.self_reviewed {
                missing.push("approval");
            }
            if v.full_ms.is_none() {
                missing.push("full_check");
            }
        }
        if self.human.status() != crate::HumanStatus::Accepted {
            missing.push("personal_review");
        }
        missing
    }
}

impl crate::Store {
    /// Only ever reveal a direct, real directory created by the host. No
    /// attachment is executed or sent to either CLI.
    pub fn proof_dir(&self, id: u64, record: &CheckRecord) -> Option<std::path::PathBuf> {
        let name = record.proof.as_deref()?;
        if !name.starts_with("proof-")
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return None;
        }
        let dir = self.logs(id).join(name);
        (dir.is_dir() && dir.canonicalize().ok()? == dir).then_some(dir)
    }
}
