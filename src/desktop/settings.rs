//! Settings guidance follows the draft. Compare all is a view preference for
//! this visit, so reading an alternative never changes a task or a provider.
use super::*;
use gpui::{Div, Role, SharedString};
use gpui_base::TestSupportExt as _;

struct OptionInfo {
    id: &'static str,
    name: &'static str,
    pro: SharedString,
    con: SharedString,
}

fn option(
    id: &'static str,
    name: &'static str,
    pro: impl Into<SharedString>,
    con: impl Into<SharedString>,
) -> OptionInfo {
    OptionInfo {
        id,
        name,
        pro: pro.into(),
        con: con.into(),
    }
}

impl OptionInfo {
    fn description(&self) -> String {
        format!("Pro. {} Con. {}", self.pro, self.con)
    }

    fn note(&self, heading: bool, selected: bool) -> impl IntoElement {
        let entry = |key, ink, text| {
            row()
                .items_start()
                .gap(px(6.))
                .child(bold(key, 13., ink).w(px(28.)).flex_none())
                .child(small(text).flex_1())
        };
        let title = if heading && selected {
            format!("{} · Selected", self.name)
        } else {
            self.name.to_string()
        };
        col()
            .gap(px(2.))
            .when(heading, |s| s.child(bold(title.clone(), 14., INK)))
            .child(entry("Pro", TEAL, self.pro.clone()))
            .child(entry("Con", AMBER, self.con.clone()))
            .id(format!("guide-{}", self.id))
            .role(Role::Note)
            .aria_label(format!("{title}. {}", self.description()))
            .test_support()
    }
}

impl Panel {
    pub(super) fn compare_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let open = self.compare_settings;
        let name = if open { "Show selected" } else { "Compare all" };
        button("compare-settings", name, Act::CompareSettings, cx)
            .aria_expanded(open)
            .aria_description(
                "Compare the pros and cons of each option without changing your settings.",
            )
            .text_color(rgb(TEAL))
            .px(px(4.))
            .child(icon(if open { UP } else { DOWN }, 14., TEAL))
            .child(name)
    }

    /// Use one source for the button, its accessible description and the
    /// visible comparison. The order stays fixed as the selection changes.
    fn choices<T: Copy + Eq>(
        &self,
        selected: T,
        action: fn(T) -> Act,
        options: &[(T, OptionInfo)],
        cx: &Context<Self>,
    ) -> Div {
        let buttons = options.iter().map(|(value, info)| {
            choice(info.id, info.name, selected == *value, action(*value), cx)
                .aria_description(info.description())
        });
        col()
            .gap(px(8.))
            .child(row().flex_wrap().gap(px(7.)).children(buttons))
            .children(
                options
                    .iter()
                    .filter(|(value, _)| self.compare_settings || selected == *value)
                    .map(|(value, info)| info.note(self.compare_settings, selected == *value)),
            )
    }

    pub(super) fn implementer_choices(&self, cx: &Context<Self>) -> Div {
        self.choices(
            self.implementer,
            Act::Implementer,
            &[
                (
                    Provider::Claude,
                    option(
                        "implement-claude",
                        "Claude Code",
                        "Leaves Codex quota available for independent reviews.",
                        "Claude can’t run shell commands to test its edits.",
                    ),
                ),
                (
                    Provider::Codex,
                    option(
                        "implement-codex",
                        "Codex",
                        "Codex can run local commands to test edits as it works.",
                        "Implementation and independent review share your Codex quota.",
                    ),
                ),
            ],
            cx,
        )
    }

    pub(super) fn review_choices(&self, cx: &Context<Self>) -> Div {
        let mode = self.agents.review;
        let review = self.choices(
            mode,
            Act::ReviewMode,
            &[
                (
                    ReviewMode::Independent,
                    option(
                        "review-independent",
                        "Independent",
                        "A fresh session can catch overlooked mistakes.",
                        "A second call takes time and uses reviewer quota.",
                    ),
                ),
                (
                    ReviewMode::SameSession,
                    option(
                        "review-session",
                        "Same session",
                        "The implementer reviews its edits in the same call.",
                        "The implementer may miss its own mistakes.",
                    ),
                ),
                (
                    ReviewMode::ByRisk,
                    option(
                        "review-risk",
                        "By risk",
                        "Small documentation edits can skip a separate review call.",
                        "Even a one-line code change needs a separate review.",
                    ),
                ),
            ],
            cx,
        );
        let has_workflows = !self.state.factories.is_empty() || self.agents.include_workflows;
        review
            .when(self.compare_settings || mode == ReviewMode::ByRisk, |s| {
                s.child(small(
                    "By risk covers up to 4 eligible documentation files and 80 changed lines.",
                ))
            })
            .when(
                has_workflows && (mode != ReviewMode::Independent || self.compare_settings),
                |s| s.child(self.workflow_choices(cx)),
            )
    }

    pub(super) fn review_fallback_choices(&self, cx: &Context<Self>) -> Div {
        col()
            .gap(px(7.))
            .child(bold("If Codex reaches its usage limit", 15., INK))
            .child(self.choices(
                self.claude_review_fallback,
                Act::ReviewFallback,
                &[
                    (
                        false,
                        option(
                            "fallback-wait",
                            "Wait for Codex",
                            "Keeps separate reviews with Codex.",
                            "Reviews wait until usage resets.",
                        ),
                    ),
                    (
                        true,
                        option(
                            "fallback-claude",
                            "Use Claude",
                            "Claude can take queued and new independent reviews.",
                            "Shares code and task details with Anthropic and uses Claude quota.",
                        ),
                    ),
                ],
                cx,
            ))
    }

    fn workflow_choices(&self, cx: &Context<Self>) -> Div {
        let active = self.agents.review != ReviewMode::Independent;
        let on = active && self.agents.include_workflows;
        let apply = option(
            "workflow-on",
            "Apply to project workflows",
            "Eligible workflow tasks can skip the extra review call.",
            match self.implementer {
                Provider::Claude => "Project review instructions can go to Anthropic.",
                Provider::Codex => {
                    "Codex sees the review rules while editing and may miss its own mistakes."
                }
            },
        );
        let keep = option(
            "workflow-off",
            "Keep independent review",
            "A separate session checks every project workflow.",
            "Even small edits need an extra review call.",
        );
        let info = if on { &apply } else { &keep };
        col()
            .gap(px(7.))
            .when(active, |s| {
                s.child(
                    row().child(
                        choice(
                            "include-workflows",
                            apply.name,
                            on,
                            Act::IncludeWorkflows(!on),
                            cx,
                        )
                        .aria_description(info.description()),
                    ),
                )
            })
            .when(!active, |s| {
                s.child(small(
                    "Project workflows can follow Same session or By risk.",
                ))
            })
            .when(self.compare_settings || !on, |s| {
                s.child(keep.note(self.compare_settings, !on && active))
            })
            .when(self.compare_settings || on, |s| {
                s.child(apply.note(self.compare_settings, on)).child(small(
                    "Approval gates, corrections, replays and combined branches still require a separate review.",
                ))
            })
    }

    pub(super) fn research_choices(&self, cx: &Context<Self>) -> Div {
        let model = self.implementer.light_model();
        self.choices(
            self.agents.research,
            Act::Research,
            &[
                (
                    false,
                    option(
                        "research-off",
                        "Off",
                        "Work starts without an extra model call.",
                        "The implementer has to find relevant files on its own.",
                    ),
                ),
                (
                    true,
                    option(
                        "research-on",
                        "Read-only scan",
                        format!("{model} finds relevant files and tests before editing starts."),
                        "The scan adds one call and can take up to 5 minutes.",
                    ),
                ),
            ],
            cx,
        )
    }

    pub(super) fn foreman_choices(&self, cx: &Context<Self>) -> Div {
        let answer = |id, provider: Provider, other, recipient| {
            let model = provider.light_model();
            option(
                id,
                provider.label(),
                format!("Ask {model} about the queue while {other} works."),
                format!("Each question uses one call and shares queue status with {recipient}."),
            )
        };
        self.choices(
            self.foreman,
            Act::Foreman,
            &[
                (
                    Foreman::Local,
                    option(
                        "foreman-local",
                        "Local only",
                        "Live status stays on this Mac and uses no model calls.",
                        "You can’t ask questions about the queue.",
                    ),
                ),
                (
                    Foreman::Claude,
                    answer("foreman-claude", Provider::Claude, "Codex", "Anthropic"),
                ),
                (
                    Foreman::Codex,
                    answer("foreman-codex", Provider::Codex, "Claude", "OpenAI"),
                ),
            ],
            cx,
        )
    }

    pub(super) fn parallel_choices(&self, cx: &Context<Self>) -> Div {
        self.choices(
            self.parallel,
            Act::Parallel,
            &[
                (
                    false,
                    option(
                        "serial-tasks",
                        "One at a time",
                        "Fewer tasks compete for your Mac’s memory.",
                        "Other tasks wait while checks run.",
                    ),
                ),
                (
                    true,
                    option(
                        "parallel-tasks",
                        "Up to two",
                        "One task can run checks while another edits files.",
                        "Two tasks can use more memory and quota at once.",
                    ),
                ),
            ],
            cx,
        )
    }

    pub(super) fn limit_guidance(&self, claude: Option<u8>, codex: Option<u8>) -> Div {
        let lower = option(
            "lower-limits",
            "Lower limits",
            "Keep more quota for your own sessions.",
            "The worker may need to wait for a reset sooner.",
        );
        if self.compare_settings {
            let higher = option(
                "higher-limits",
                "Higher limits",
                "Let the worker start more calls before a reset.",
                "Less quota remains for your own work.",
            );
            return col()
                .gap(px(8.))
                .child(lower.note(true, false))
                .child(higher.note(true, false));
        }
        // These are targets based on the draft, never live usage estimates.
        let (Some(claude), Some(codex)) = (claude, codex) else {
            return col().child(lower.note(true, false));
        };
        let (pro, con) = match (100 - claude, 100 - codex) {
            (0, 0) => (
                "Use both plans up to their limits.".to_owned(),
                "You leave no quota in reserve for yourself.",
            ),
            (0, c) => (
                format!("Aim to keep {c}% of Codex for yourself."),
                "Claude has no quota set aside.",
            ),
            (c, 0) => (
                format!("Aim to keep {c}% of Claude for yourself."),
                "Codex has no quota set aside.",
            ),
            (c, x) => (
                format!("Aim to keep {c}% of Claude and {x}% of Codex free."),
                "Tasks may wait even when some quota remains.",
            ),
        };
        col().child(option("limits", "Usage limits", pro, con).note(false, false))
    }

    /// Explain commands once for the list, even with many connected projects.
    pub(super) fn repository_guide(&self, width: f32) -> Div {
        let connection = option(
            "connect",
            "Connect repository",
            "Try changes on separate branches without disturbing your checkout.",
            "Checks and Try can run agent-edited code with your permissions.",
        );
        if !self.compare_settings {
            return col().child(connection.note(false, false));
        }
        let checks = [
            connection,
            option(
                "full-check",
                "Full check (required)",
                "The worker verifies the edits before committing.",
                "A slow command delays every successful task.",
            ),
            option(
                "quick-check",
                "Quick check (optional)",
                "A short test can catch a mistake before the full check.",
                "Overlapping checks repeat work on every passing change.",
            ),
        ];
        let review = [
            option(
                "try-command",
                "Try command (optional)",
                "Run the finished change on demand from its own folder.",
                "The command runs with your permissions. Choose one you trust.",
            ),
            option(
                "share-hints",
                "Share failure hints",
                "A short diagnostic can help the implementer fix a failed check.",
                "Up to 1 KiB of hint text can leave your Mac. Keep secrets out.",
            ),
            option(
                "project-factory",
                "Project workflows",
                "Reuse the project’s instructions and approval steps.",
                "You need to review and activate workflow updates.",
            ),
        ];
        let group = |items: &[OptionInfo]| {
            col()
                .gap(px(10.))
                .children(items.iter().map(|item| item.note(true, false)))
        };
        super::forms::columns(width, group(&checks), group(&review))
    }

    pub(super) fn hours_choices(&self, cx: &Context<Self>) -> Div {
        self.choices(
            self.custom,
            Act::Hours,
            &[
                (
                    false,
                    option(
                        "always",
                        "All hours",
                        "Ready tasks can start as soon as quota resets.",
                        "Tasks can compete with you for CPU and quota.",
                    ),
                ),
                (
                    true,
                    option(
                        "hours",
                        "Set hours",
                        "Choose when new steps can start.",
                        "Ready tasks wait until the window opens.",
                    ),
                ),
            ],
            cx,
        )
    }
}
