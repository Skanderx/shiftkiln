//! A report that work stopped is not necessarily a request for a decision.
//! Keep the existing wire format so earlier reports can be inspected in place.
use crate::{AgentBlocker, Phase, Provider, Status, Store, Task, now, worktree};
use anyhow::{Context, Result, ensure};

impl AgentBlocker {
    pub fn message(&self) -> &str {
        let raw = self.reason.trim();
        raw.strip_prefix("QUESTION:")
            .or_else(|| raw.strip_prefix("TECHNICAL:"))
            .or_else(|| raw.strip_prefix("CHECKS:"))
            .unwrap_or(raw)
            .trim()
    }

    fn question(&self) -> bool {
        let first = self.reason.trim().lines().next().unwrap_or_default();
        if first.starts_with("TECHNICAL:")
            || first.starts_with("CHECKS:")
            || self.message().is_empty()
        {
            return false;
        }
        if first.starts_with("QUESTION:") {
            return true;
        }
        // Older workers only asked for BLOCKED. Restrict the fallback to
        // the lead request, never a question quoted later in a report.
        let lead = first.trim_matches('*').to_ascii_lowercase();
        lead.ends_with('?')
            || lead.contains("? ")
            || (lead.starts_with("missing ") && lead.contains(" decision"))
            || ["choose ", "please choose ", "need the "]
                .iter()
                .any(|prefix| lead.starts_with(prefix))
    }
}

impl Task {
    pub fn needs_input(&self) -> bool {
        self.status == Status::Held && self.blocker.as_ref().is_some_and(AgentBlocker::question)
    }

    /// Offer a manual hand-off for a file-only implementer that stopped
    /// because it couldn't run the host's commands. This never starts work.
    pub fn can_check_edits(&self) -> bool {
        let Some(b) = &self.blocker else { return false };
        if self.status != Status::Held
            || self.phase != Phase::Implement
            || self.implementer != Provider::Claude
            || b.provider != self.implementer
            || self.base.is_empty()
            || self.commit.is_some()
            || self.needs_input()
        {
            return false;
        }
        // A current, explicit request always wins over legacy prose.
        let raw = b.reason.trim();
        if raw.starts_with("CHECKS:") {
            return !b.message().is_empty();
        }
        if raw.starts_with("TECHNICAL:") {
            return false;
        }
        let lead = b
            .message()
            .lines()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .replace('’', "'");
        [
            "can't run",
            "cannot run",
            "couldn't run",
            "unable to run",
            "can't execute",
            "cannot execute",
        ]
        .iter()
        .any(|s| lead.contains(s))
            && ["command", "test", "check", "shell"]
                .iter()
                .any(|s| lead.contains(s))
    }

    pub(crate) fn first_check(&self) -> Phase {
        if self.project.quick.is_some() {
            Phase::QuickCheck
        } else {
            Phase::Check
        }
    }

    /// Apply the same snapshot and revision checks to model completion and
    /// explicit owner hand-offs. Both still require all checks and review.
    pub(crate) fn stage_edits(&mut self, dir: &std::path::Path) -> Result<()> {
        let candidate = worktree::snapshot(dir, self.id, &self.base)?;
        ensure!(
            !self.revised || candidate != self.tree,
            "The revision left the failed change untouched. Inspect the findings and retry with a note."
        );
        self.review.clear();
        self.local_failure.clear();
        self.verification.begin(&candidate, self.attempts);
        self.tree = candidate;
        Ok(())
    }
}

impl Store {
    pub fn check_edits(&self, id: u64) -> Result<Task> {
        self.update(|state| {
            ensure!(!state.is_active(id), "Wait for the current step to finish");
            let task = state
                .tasks
                .iter_mut()
                .find(|t| t.id == id)
                .context("No task with this ID")?;
            ensure!(
                task.can_check_edits(),
                "Only a file-only implementation waiting on host checks can hand off its edits"
            );
            task.stage_edits(&self.worktree(id))?;
            task.verification.handoff = true;
            let report = task
                .blocker
                .take()
                .context("Missing implementation report")?;
            task.implementation = report.message().to_owned();
            task.phase = task.first_check();
            task.review.clear();
            task.interrupted = false;
            task.status = Status::Queued;
            task.note = "Existing edits queued for checks and independent review.".into();
            task.updated_at = now();
            Ok(task.clone())
        })
    }
}
