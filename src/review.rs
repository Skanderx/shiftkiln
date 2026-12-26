//! A review belongs to one finished commit. Only an explicit acceptance
//! gate can make a human decision block dependent tasks.
use crate::{Provider, REVIEWER, Status, Store, Submission, Task, now};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::PathBuf};

const MAX_STEPS: usize = 12;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HumanReview {
    pub revision: u64,
    pub passed: BTreeSet<usize>,
    pub accepted_at: Option<i64>,
    pub saved: bool,
    #[serde(default)]
    pub deferred: bool,
    pub draft: Option<FixDraft>,
    pub fix_id: Option<u64>,
    pub(crate) screenshot: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FixDraft {
    pub step: usize,
    pub note: String,
    pub implementer: Provider,
}

#[derive(Clone, Debug, Serialize)]
pub struct FixPreview {
    pub after: u64,
    pub commit: String,
    pub revision: u64,
    pub failed_step: usize,
    pub title: String,
    pub prompt: String,
    pub steps: Vec<String>,
    pub acceptance: Option<String>,
    pub implementer: Provider,
    pub reviewer: Provider,
    pub has_screenshot: bool,
}

#[derive(Clone, Default)]
pub enum Screenshot {
    #[default]
    Keep,
    Remove,
    Select(PathBuf),
    Pasted(std::sync::Arc<Vec<u8>>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanStatus {
    Pending,
    Accepted,
    Draft,
    ChangesRequested,
}

impl HumanStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "To try",
            Self::Accepted => "Accepted",
            Self::Draft => "Fix drafted",
            Self::ChangesRequested => "Fix requested",
        }
    }
}

impl HumanReview {
    pub fn has_screenshot(&self) -> bool {
        self.screenshot.is_some()
    }

    pub fn status(&self) -> HumanStatus {
        if self.draft.is_some() {
            HumanStatus::Draft
        } else if self.fix_id.is_some() {
            HumanStatus::ChangesRequested
        } else if self.accepted_at.is_some() {
            HumanStatus::Accepted
        } else {
            HumanStatus::Pending
        }
    }
}

pub enum ReviewEdit {
    Step(usize, bool),
    Accept,
    Restart,
    SaveGuide(bool),
    Defer(bool),
    Draft {
        step: usize,
        note: String,
        screenshot: Screenshot,
    },
    Discard,
    QueueFix(u64),
}

fn valid_step(value: &str) -> bool {
    (1..=512).contains(&value.len()) && !value.chars().any(char::is_control)
}

pub(crate) fn validate_steps(steps: &[String]) -> Result<Vec<String>> {
    ensure!(
        steps.len() <= MAX_STEPS,
        "Use up to {MAX_STEPS} review steps"
    );
    steps
        .iter()
        .map(|step| {
            let step = step.trim();
            ensure!(
                valid_step(step),
                "Use one line of 1–512 bytes for each review step"
            );
            Ok(step.to_owned())
        })
        .collect()
}

impl crate::State {
    pub fn to_review(&self) -> usize {
        self.tasks
            .iter()
            .filter(|t| {
                t.status == Status::Done
                    && t.commit.as_deref().is_some_and(|c| !c.is_empty())
                    && matches!(t.human.status(), HumanStatus::Pending | HumanStatus::Draft)
            })
            .count()
    }
}

impl Task {
    pub fn finished_commit(&self) -> Result<&str> {
        ensure!(self.status == Status::Done, "Choose a finished task");
        self.commit
            .as_deref()
            .filter(|s| !s.is_empty())
            .context("No finished commit")
    }

    pub fn fix_preview(&self) -> Result<FixPreview> {
        let draft = self.human.draft.as_ref().context("Draft a fix first")?;
        let commit = self.finished_commit()?;
        let mut title = format!("Fix #{} · {}", self.id, self.title);
        title.truncate(title.floor_char_boundary(240));
        let prompt = format!(
            "Correct the issue in task #{} at commit {commit}.\n\
             Reproduce using the guide through step {}. That step failed.\n\n\
             Observed\n{}\n\n\
             Keep the other steps working. Add regression coverage where practical.",
            self.id, draft.step, draft.note
        );
        Ok(FixPreview {
            after: self.id,
            commit: commit.into(),
            revision: self.human.revision,
            failed_step: draft.step,
            title: title.trim_end().into(),
            prompt,
            steps: self.guide(),
            acceptance: self.acceptance.clone(),
            implementer: draft.implementer,
            reviewer: REVIEWER,
            has_screenshot: self.human.screenshot.is_some(),
        })
    }

    /// Never parse guide text as a program. Explicit steps take precedence
    /// over suggestions from the normal implementation turn.
    pub fn guide(&self) -> Vec<String> {
        if !self.steps.is_empty() {
            return self.steps.clone();
        }
        let suggested: Vec<_> = self
            .implementation
            .lines()
            .filter_map(|line| line.trim().strip_prefix("TRY:"))
            .map(str::trim)
            .filter(|step| valid_step(step))
            .take(3)
            .map(str::to_owned)
            .collect();
        if !suggested.is_empty() {
            return suggested;
        }
        if let Some(text) = &self.acceptance {
            let lines: Vec<_> = text
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            if lines.len() > MAX_STEPS {
                return vec![lines.join(" ")];
            }
            if !lines.is_empty() {
                return lines;
            }
        }
        vec![format!("Verify the result of “{}”", self.title)]
    }
}

impl Store {
    /// Reject a click from an out-of-date view, including an old draft in
    /// another app window. A worker tick on a different task is harmless.
    pub fn record(&self, seen: &Task, edit: ReviewEdit) -> Result<Task> {
        // Copy outside the queue lock. A rejected edit drops the temporary file.
        let image = match &edit {
            ReviewEdit::Draft {
                screenshot: Screenshot::Select(path),
                ..
            } => Some(self.copy_capture(path)?),
            ReviewEdit::Draft {
                screenshot: Screenshot::Pasted(bytes),
                ..
            } => Some(self.save_capture(bytes.as_slice(), bytes.len() as u64)?),
            _ => None,
        };
        let updated = self.update(|state| {
            let pos = state
                .tasks
                .iter()
                .position(|t| t.id == seen.id)
                .context("No task with this ID")?;
            let task = &state.tasks[pos];
            ensure!(
                task.finished_commit()? == seen.finished_commit()?
                    && task.human.revision == seen.human.revision,
                "This review has changed. Reopen it to see the latest version."
            );
            let count = task.guide().len();
            // Prepare the child and update its parent in a single queue write.
            let fix = if let ReviewEdit::QueueFix(revision) = edit {
                let preview = task.fix_preview()?;
                ensure!(
                    revision == preview.revision,
                    "Draft changed. Preview it again before confirming."
                );
                let child = Self::append(
                    state,
                    Submission {
                        title: &preview.title,
                        prompt: &preview.prompt,
                        acceptance: preview.acceptance.as_deref(),
                        expected: Some(preview.implementer),
                        after: Some(preview.after),
                        guide_from: Some(preview.after),
                        ..Default::default()
                    },
                    crate::store::Origin::Correction,
                )?;
                Some(child.id)
            } else {
                None
            };
            let task = &mut state.tasks[pos];
            let optional = task.acceptance_gate().is_none();
            let human = &mut task.human;
            if !matches!(edit, ReviewEdit::SaveGuide(_) | ReviewEdit::Defer(_)) {
                human.deferred = false;
            }
            match edit {
                ReviewEdit::Defer(value) => {
                    ensure!(
                        optional && human.status() == HumanStatus::Pending,
                        "Only optional, pending reviews can be deferred"
                    );
                    human.deferred = value;
                }
                ReviewEdit::Step(n, passed) => {
                    ensure!(
                        human.status() == HumanStatus::Pending,
                        "Restart this review to change the steps"
                    );
                    ensure!((1..=count).contains(&n), "Choose a step from 1 to {count}");
                    if passed {
                        human.passed.insert(n);
                    } else {
                        human.passed.remove(&n);
                    }
                }
                ReviewEdit::Accept => {
                    ensure!(
                        human.status() == HumanStatus::Pending
                            && (1..=count).all(|n| human.passed.contains(&n)),
                        "Check each step before accepting this revision"
                    );
                    human.accepted_at = Some(now());
                }
                ReviewEdit::Restart => {
                    ensure!(
                        human.draft.is_none(),
                        "Queue or discard the draft before restarting"
                    );
                    human.accepted_at = None;
                    human.fix_id = None;
                    human.passed.clear();
                }
                ReviewEdit::Draft {
                    step,
                    note,
                    screenshot,
                } => {
                    ensure!(
                        matches!(human.status(), HumanStatus::Pending | HumanStatus::Draft),
                        "Restart the review before drafting another fix"
                    );
                    ensure!(
                        (1..=count).contains(&step),
                        "Choose a step from 1 to {count}"
                    );
                    let note = note.trim();
                    ensure!(
                        (1..=4096).contains(&note.len())
                            && note
                                .chars()
                                .all(|c| !c.is_control() || matches!(c, '\n' | '\t' | '\r')),
                        "Describe what happened in 1–4096 bytes"
                    );
                    human.passed.remove(&step);
                    human.draft = Some(FixDraft {
                        step,
                        note: note.into(),
                        implementer: state.implementer,
                    });
                    match screenshot {
                        Screenshot::Select(_) | Screenshot::Pasted(_) => {
                            human.screenshot = Some(
                                image
                                    .as_ref()
                                    .and_then(|f| f.path().file_name())
                                    .context("Missing screenshot")?
                                    .to_string_lossy()
                                    .into_owned(),
                            );
                        }
                        Screenshot::Remove => human.screenshot = None,
                        Screenshot::Keep => {}
                    }
                }
                ReviewEdit::Discard => {
                    ensure!(human.draft.take().is_some(), "No draft to discard");
                    human.screenshot = None;
                }
                ReviewEdit::QueueFix(_) => {
                    human.draft = None;
                    human.fix_id = fix;
                }
                ReviewEdit::SaveGuide(saved) => human.saved = saved,
            }
            human.revision = human
                .revision
                .checked_add(1)
                .context("Review revision overflow")?;
            Ok(task.clone())
        })?;
        if let Some(image) = image {
            image.keep()?;
        }
        if seen.human.screenshot != updated.human.screenshot
            && let Some(old) = self.screenshot(seen)
        {
            // A failed cleanup must never cause someone to retry a committed edit.
            let _ = std::fs::remove_file(old);
        }
        Ok(updated)
    }
}
