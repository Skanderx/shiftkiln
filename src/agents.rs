//! Owner preferences are copied on enqueue. A workflow can require more
//! scrutiny, but neither task text nor a model response can opt out of it.
use crate::{Provider, REVIEWER, Task};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewMode {
    #[default]
    Independent,
    SameSession,
    ByRisk,
}

impl ReviewMode {
    pub fn reviewer(self, implementer: Provider) -> Option<Provider> {
        match self {
            Self::Independent => Some(REVIEWER),
            Self::SameSession => Some(implementer),
            Self::ByRisk => None,
        }
    }

    /// Successful first attempt. Excludes optional questions and later repairs.
    pub fn first_pass(self, research: bool) -> &'static str {
        match (self, research) {
            (Self::SameSession, false) => "1 planned call",
            (Self::SameSession, true) | (Self::Independent, false) => "2 planned calls",
            (Self::Independent, true) => "3 planned calls",
            (Self::ByRisk, false) => "1–2 planned calls",
            (Self::ByRisk, true) => "2–3 planned calls",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Independent => "Independent",
            Self::SameSession => "Same session",
            Self::ByRisk => "By risk",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    pub review: ReviewMode,
    pub research: bool,
    /// Explicit consent to include a project's review text in implementation.
    pub include_workflows: bool,
}

impl Provider {
    pub fn light_model(self) -> &'static str {
        match self {
            Self::Claude => "Haiku",
            Self::Codex => "GPT-6 Luna",
        }
    }
}

impl AgentSettings {
    pub fn review_for(self, route: Option<&crate::Route>, combined: bool) -> ReviewMode {
        if combined || route.is_some_and(|r| r.gate.is_some() || !self.include_workflows) {
            ReviewMode::Independent
        } else {
            self.review
        }
    }

    pub fn summary(self) -> String {
        format!(
            "{} · Research {} · Project review {}",
            self.review.label(),
            if self.research { "on" } else { "off" },
            if self.include_workflows {
                "follows preference"
            } else {
                "independent"
            }
        )
    }
}

/// Local, conservative routing on the exact candidate Git tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChangeRisk {
    SmallDocs,
    OtherChange,
    LargeDiff,
    Unknown,
}

impl ChangeRisk {
    pub fn explanation(self) -> &'static str {
        match self {
            Self::SmallDocs => "Small documentation change",
            Self::OtherChange => "Outside the documentation-only rule",
            Self::LargeDiff => "Above the small-change limit",
            Self::Unknown => "Could not classify the diff",
        }
    }
}

impl Task {
    pub(crate) fn first_model_phase(&self) -> crate::Phase {
        if self.agents.research {
            crate::Phase::Research
        } else {
            crate::Phase::Implement
        }
    }

    pub fn review_mode(&self) -> ReviewMode {
        if self.correction || self.benchmark.is_some() {
            ReviewMode::Independent
        } else {
            self.agents.review_for(
                self.factory.as_ref().map(|f| &f.route),
                !self.also_after.is_empty(),
            )
        }
    }

    /// A blocked implementation can be handed to the independent reviewer
    /// only through an explicit owner action. Never count it as self-reviewed.
    pub fn review_path(&self) -> ReviewMode {
        if self.verification.handoff {
            return ReviewMode::Independent;
        }
        match (self.review_mode(), self.verification.risk) {
            (ReviewMode::ByRisk, Some(ChangeRisk::SmallDocs)) => ReviewMode::SameSession,
            (ReviewMode::ByRisk, Some(_)) => ReviewMode::Independent,
            (mode, _) => mode,
        }
    }

    pub fn reviewer(&self) -> Option<Provider> {
        if self.review_path() == ReviewMode::Independent {
            self.verification.reviewer.or(Some(REVIEWER))
        } else {
            self.review_path().reviewer(self.implementer)
        }
    }

    pub fn review_label(&self) -> &'static str {
        self.review_label_for(self.reviewer())
    }

    pub(crate) fn review_label_for(&self, reviewer: Option<Provider>) -> &'static str {
        match self.review_path() {
            ReviewMode::Independent if reviewer == Some(Provider::Claude) => {
                "Independent Claude review"
            }
            ReviewMode::Independent => "Independent Codex review",
            ReviewMode::ByRisk => "Review decided by the diff",
            ReviewMode::SameSession => "Same-session review",
        }
    }

    /// Plain completion, suggested test steps and blocked turns are never a verdict.
    pub(crate) fn split_report<'a>(&self, text: &'a str) -> Result<(Option<&'a str>, &'a str)> {
        if self.review_path() == ReviewMode::Independent {
            let summary =
                if self.review_mode() == ReviewMode::ByRisk && text.starts_with("SELF_REVIEW:") {
                    text.split_once('\n').map_or(text, |(_, body)| body)
                } else {
                    text
                };
            return Ok((None, summary));
        }
        let missing = "Missing self-review. Inspect the edits and retry for a review in the implementation session.";
        let (first, summary) = text.trim().split_once('\n').context(missing)?;
        let evidence = first.strip_prefix("SELF_REVIEW:").context(missing)?.trim();
        let summary = summary.trim();
        ensure!(
            !evidence.is_empty()
                && !evidence.chars().any(char::is_control)
                && !summary.is_empty()
                && !summary
                    .lines()
                    .any(|l| l.trim_start().starts_with("SELF_REVIEW:")),
            "{missing}"
        );
        Ok((Some(evidence), summary))
    }
}
