//! Read the local event log. No provider calls or timing inference here.
use super::*;
use crate::{Event, Phase, StepOutcome, Task};
use gpui::{Div, svg};
use gpui_base::TestSupportExt as _;

/// The approval in a summary line, then the title of the report.
fn review_titles(t: &Task) -> (&'static str, &'static str) {
    if t.verification.self_reviewed {
        ("Self-reviewed", "Self-review")
    } else if t.reviewer() == Some(crate::Provider::Claude) {
        ("Claude approved", "Claude review")
    } else {
        ("Codex approved", "Codex review")
    }
}

// Rows count from newest. Match the retained log suffix, including the
// selected event, so same-second attempts and repeated messages stay distinct.
pub(super) fn retained_row(old: &[Event], new: &[Event], row: usize) -> Option<usize> {
    let overlap = (row + 1..=old.len().min(new.len())).rev().find(|&n| {
        (n == old.len() || new.len() == crate::HISTORY_LIMIT) && old[old.len() - n..] == new[..n]
    })?;
    Some(row + (new.len() - overlap))
}

fn outcome(e: &Event, older: &[Event]) -> (&'static str, &'static str, u32) {
    let check = matches!(
        e.phase,
        Phase::QuickCheck | Phase::Check | Phase::Integration
    );
    // Compare attempts without moving intervening tasks out of sequence.
    if check
        && matches!(e.outcome, StepOutcome::Passed)
        && let Some(previous) = older
            .iter()
            .rev()
            .find(|p| p.id == e.id && p.phase == e.phase)
        && matches!(
            previous.outcome,
            StepOutcome::Revision | StepOutcome::RevisionLimit | StepOutcome::Failed
        )
    {
        return ("Passed on retry", CHECK, TEAL);
    }
    match e.outcome {
        StepOutcome::Passed => ("Passed", CHECK, TEAL),
        StepOutcome::SelfReviewed => ("Self-reviewed", CHECK, TEAL),
        StepOutcome::Committed => ("Committed", BRANCH, TEAL),
        StepOutcome::Revision if check => ("Failed · repair requested", REFRESH, RED),
        StepOutcome::RevisionLimit if check => ("Failed · repair limit reached", ALERT, RED),
        StepOutcome::Revision => ("Repair requested", REFRESH, AMBER),
        StepOutcome::RevisionLimit => ("Repair limit", ALERT, RED),
        StepOutcome::NeedsInput => ("Needs input", ANSWER, AMBER),
        StepOutcome::Limited => ("Usage limit", CLOCK, AMBER),
        StepOutcome::Failed => ("Failed", STOP, RED),
        StepOutcome::Interrupted => ("Interrupted", ALERT, RED),
        StepOutcome::Legacy => ("Recorded", CLOCK, MUTED),
    }
}

fn activity_timing(e: &Event) -> (String, String) {
    let elapsed = match e.elapsed_ms {
        Some(ms @ 1..=999) => format!("{ms} ms"),
        Some(ms @ 1000..=59999) if !ms.is_multiple_of(1000) => {
            format!("{}.{:03}s", ms / 1000, ms % 1000)
        }
        Some(ms) => duration(ms / 1000),
        None => duration(e.seconds),
    };
    let mut context = local_time(e.at);
    if let Some(provider) = e.provider {
        let usage = match e.tokens {
            Some(t) => format!("{} in  {} out", grouped(t.input), grouped(t.output)),
            None => "Tokens not reported".to_owned(),
        };
        context.push_str(&format!("  {}  {usage}", provider.label()));
    }
    (elapsed, context)
}

fn count(n: usize, singular: &str) -> String {
    format!("{n} {singular}{}", if n == 1 { "" } else { "s" })
}

fn session_tokens(s: &crate::SessionStats) -> String {
    match &s.tokens {
        Some(t) => format!("Tokens  {} in  {} out", grouped(t.input), grouped(t.output)),
        None => "Tokens not reported".to_owned(),
    }
}

fn phase_rail(t: &Task, active: bool, compact: bool) -> Div {
    // One stage while the owner waits. The exact action remains visible
    // and keeps its own log, timing and retry command.
    let stage = t.phase.stage();
    let mut rail = row().gap(px(5.));
    for item in crate::Stage::ALL {
        let current = item == stage;
        let ink = if !current {
            MUTED
        } else if active {
            RUST
        } else {
            TEAL
        };
        let fill = if current { ink } else { LINE };
        rail = rail.child(
            col()
                .flex_1()
                .gap(px(5.))
                .child(div().h(px(5.)).w_full().bg(rgb(fill)).rounded(px(1.5)))
                .when(!compact, |s| s.child(label(item.label(), 12., ink))),
        );
    }
    let step = t.phase.step_label();
    let status = if compact && step != stage.label() {
        format!("{}  {step}", stage.label())
    } else {
        step.to_owned()
    };
    col().gap(px(8.)).child(bold(status, 14., INK)).child(rail)
}

// Input is newest first. Missing measurements break the line, and every
// measured step has a mark even when neither neighbour was timed.
fn timing_chart(samples: &[Option<u64>]) -> Option<String> {
    let peak = (*samples.iter().flatten().max()?).max(1) as f64;
    let mut chart =
        String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 224 48">"#);
    let mut previous = None;
    for (i, sample) in samples.iter().enumerate() {
        let Some(ms) = sample else {
            previous = None;
            continue;
        };
        let x = 220 - i * 216 / samples.len().saturating_sub(1).max(1);
        let y = 44 - (*ms as f64 / peak * 40.).round() as usize;
        if let Some((left, top)) = previous {
            chart.push_str(&format!(
                r#"<path d="M{left} {top}L{x} {y}" stroke="currentColor" stroke-width="2"/>"#
            ));
        }
        chart.push_str(&format!(
            r#"<rect x="{}" y="{}" width="6" height="6" fill="currentColor"/>"#,
            x - 3,
            y - 3
        ));
        previous = Some((x, y));
    }
    chart.push_str("</svg>");
    Some(chart)
}

impl Panel {
    fn activity_summary(&self, width: f32, cx: &Context<Self>) -> Div {
        let stats = self.state.stats(None);
        let compact = width < 530.;
        let open = self.show_breakdown;
        let title = if open {
            "Hide timing and usage"
        } else {
            "Show timing and usage"
        };
        let toggle = button(
            if compact {
                "activity-breakdown"
            } else {
                "activity-metrics"
            },
            title,
            Act::ToggleBreakdown,
            cx,
        )
        .aria_expanded(open)
        .px(px(4.))
        .text_color(rgb(TEAL))
        .child(icon(if open { UP } else { DOWN }, 14., TEAL))
        .child(title);
        let mut report = col().gap(px(7.)).child(if compact {
            col()
                .gap(px(4.))
                .child(heading("Activity"))
                .child(row().child(toggle))
        } else {
            row()
                .justify_between()
                .child(heading("Activity"))
                .child(toggle)
        });
        if stats.failed_checks > 0 {
            report = report.child(bold(count(stats.failed_checks, "failed check"), 14., RED));
        }
        if !open {
            return report;
        }
        if let Some(verdicts) = stats.verification.description() {
            report = report.child(small(verdicts.replace(" · ", "  ")));
        }
        let samples = self
            .state
            .events
            .iter()
            .rev()
            .take(16)
            .map(|e| {
                e.elapsed_ms
                    .or_else(|| (e.seconds > 0).then(|| e.seconds.saturating_mul(1000)))
            })
            .collect::<Vec<_>>();
        if let Some(chart) = timing_chart(&samples) {
            report = report
                .child(small("Recent step times, newest on the right"))
                .child(
                    svg()
                        .data(chart.as_bytes())
                        .w(px(224.))
                        .h(px(48.))
                        .text_color(rgb(TEAL)),
                );
        }
        let research = stats.providers.codex.research + stats.providers.claude.research;
        let same = stats.providers.codex.self_reviews + stats.providers.claude.self_reviews;
        if research + same > 0 {
            report = report.child(small(format!(
                "{}  {}",
                count(same, "same-session review"),
                count(research, "research call")
            )));
        }
        if stats.checks > 0 || stats.review_ms > 0 || stats.research_ms > 0 {
            let time = |ms| {
                if ms > 0 && ms < 1000 {
                    format!("{ms} ms")
                } else {
                    duration(ms / 1000)
                }
            };
            let parts = [
                ("Research", stats.research_ms),
                ("Implement", stats.implementation_ms),
                ("Quick", stats.quick_check_ms),
                ("Review", stats.review_ms),
                ("Full", stats.full_check_ms),
                ("Integration", stats.integration_ms),
            ]
            .into_iter()
            .filter(|(_, ms)| *ms > 0)
            .map(|(name, ms)| format!("{name} {}", time(ms)))
            .collect::<Vec<_>>();
            if !parts.is_empty() {
                report = report.child(small(parts.join("  ")));
            }
        }
        if stats.legacy_steps > 0 {
            report = report.child(small(format!(
                "Timing only for {}.",
                count(stats.legacy_steps, "older step")
            )));
        }
        let mut labels = if width < 750. {
            col()
        } else {
            row().items_start()
        }
        .gap(px(if compact {
            6.
        } else if width < 750. {
            9.
        } else {
            22.
        }));
        let measures = [
            (
                "Claude",
                stats.providers.claude.elapsed_ms,
                stats.providers.claude.attempts,
                Some(stats.providers.claude.reports),
                session_tokens(&stats.providers.claude),
                TEAL,
            ),
            (
                "Codex",
                stats.providers.codex.elapsed_ms,
                stats.providers.codex.attempts,
                Some(stats.providers.codex.reports),
                session_tokens(&stats.providers.codex),
                RUST,
            ),
            (
                "Checks",
                stats.check_ms,
                stats.checks,
                None,
                count(stats.checks, "check"),
                INK,
            ),
        ];
        for (name, time, attempts, reports, detail, ink) in measures {
            if attempts == 0 {
                continue;
            }
            let elapsed = match time {
                1..=999 => format!("{time} ms"),
                1000..=59999 if reports.is_none() && !time.is_multiple_of(1000) => {
                    format!("{}.{:03}s", time / 1000, time % 1000)
                }
                _ => duration(time / 1000),
            };
            let time_row = row()
                .gap(px(6.))
                .flex_wrap()
                .child(bold(name, 14., ink))
                .child(bold(elapsed, 14., INK))
                .when_some(reports, |s, n| {
                    s.child(small(if n < attempts {
                        format!("Partial usage  {n}/{attempts} token reports")
                    } else {
                        count(n, "token report")
                    }))
                });
            labels = if compact && reports.is_none() {
                labels.child(time_row.child(small(detail)))
            } else {
                labels.child(
                    col()
                        .when(width >= 750., |s| s.flex_1())
                        .gap(px(2.))
                        .child(time_row)
                        .child(small(detail)),
                )
            };
        }
        let other = stats
            .elapsed_ms
            .saturating_sub(stats.providers.claude.elapsed_ms)
            .saturating_sub(stats.providers.codex.elapsed_ms)
            .saturating_sub(stats.check_ms);
        report.child(labels).when(other > 0, |s| {
            s.child(small(format!(
                "Other recorded work  {}",
                duration(other / 1000)
            )))
        })
    }

    pub(super) fn activity_panel(&self, width: f32, split: bool, cx: &Context<Self>) -> Div {
        let events = &self.state.events;
        if events.is_empty() {
            let (id, label, next) = if self.state.projects.is_empty() {
                ("activity-connect", "Connect repository", Screen::Repository)
            } else if self.state.tasks.is_empty() {
                ("activity-add", "New task", Screen::Add)
            } else {
                ("open-queue", "Open queue", Screen::Queue)
            };
            let empty = col()
                .items_center()
                .pt(px(if width < 530. { 12. } else { 75. }))
                .gap(px(10.))
                .child(section("No steps recorded yet"))
                .child(
                    hint("Timing, checks and reviews will appear here after the first step.")
                        .text_center(),
                )
                .child(primary(id, label, Act::Go(next), cx).mt(px(5.)));
            return col()
                .gap(px(13.))
                .child(heading("Activity"))
                .child(line())
                .child(empty);
        }
        let mut body = col()
            .gap(px(if width < 530. { 10. } else { 16. }))
            .when(!split, |s| s.child(self.activity_summary(width, cx)))
            .when(split, |s| s.child(section("Activity")));
        let mut list = col();
        let narrow = width < 640.;
        let mut prior = None;
        for (i, e) in events.iter().rev().take(self.per_page).enumerate() {
            let title = self
                .state
                .task(e.id)
                .map(|t| t.title.as_str())
                .unwrap_or("Task");
            let (status, glyph, ink) = outcome(e, &events[..events.len() - i - 1]);
            let (elapsed, context) = activity_timing(e);
            let name = format!(
                "Open task #{} {title}. {}. {status}. {elapsed}. {context}. {}",
                e.id,
                e.phase.step_label(),
                e.message
            );
            let start = prior != Some(e.id);
            prior = Some(e.id);
            if start {
                list = list.child(
                    row()
                        .py(px(7.))
                        .gap(px(9.))
                        .child(mono(format!("#{}", e.id), RUST))
                        .child(bold(title.to_owned(), 15., INK).when(!split, |s| s.truncate())),
                );
            }
            let id = e.id;
            let same_task = self.inspected_task() == Some(id);
            let selected = same_task && self.selected_row == Some(i);
            list = list.child(line()).child(
                inspect_row(
                    button(("event", i), name, Act::Inspect(id, i), cx),
                    selected,
                )
                // Inspect reuses the detail pane when only the attempt changes.
                .when(self.screen == Screen::Detail(id), |s| {
                    s.on_click(cx.listener(move |panel, _, w, cx| {
                        panel.scroll.set_offset(Default::default());
                        panel.act(Act::Inspect(id, i), w, cx);
                    }))
                })
                .track_focus(&self.list_focus[i])
                .when(selected, |s| s.anchor_scroll(self.reveal.clone()))
                .px(px(6.))
                .py(px(10.))
                .gap(px(if narrow { 6. } else { 11. }))
                .child(icon(glyph, 17., ink))
                .child(
                    col()
                        .flex_1()
                        .gap(px(2.))
                        .child(
                            row()
                                .flex_wrap()
                                .gap_x(px(8.))
                                .child(bold(e.phase.step_label(), 14., INK))
                                .child(label(status.replace(" · ", "  "), 13., ink)),
                        )
                        .child(small(replies::preview(&e.message)).truncate())
                        .when(e.provider.is_some() && e.tokens.is_none(), |s| {
                            s.child(small("Tokens not reported"))
                        }),
                )
                .child(
                    mono(elapsed, TEAL)
                        .flex_none()
                        .min_w(px(if narrow { 34. } else { 72. }))
                        .text_right(),
                ),
            );
        }
        body = body.child(list.child(line()));
        body.when(events.len() > self.per_page, |s| s.child(show_more(cx)))
    }

    fn task_actions(&self, t: &Task, cx: &Context<Self>) -> Div {
        let id = t.id;
        if self.preparing_checks == Some(id) {
            return label("Preparing the edits for checks…", 14., TEAL);
        }
        if self.confirming == Some(id) {
            return col()
                .gap(px(10.))
                .child(bold(
                    format!("Cancel task #{id}? Its files stay on disk."),
                    15.,
                    RED,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(
                            secondary("keep", "Keep task", Act::Home, cx)
                                .track_focus(&self.keep_focus),
                        )
                        .child(
                            button("confirm", "Confirm cancellation", Act::Confirm(id), cx)
                                .text_color(rgb(RED))
                                .bg(rgb(WARN))
                                .child("Confirm cancellation"),
                        ),
                );
        }
        let empty = self.form.retry.read(cx).value().trim().is_empty();
        let needs_answer = t.needs_input();
        let copy = if empty {
            match t.phase {
                Phase::Check => "Retry full check",
                Phase::QuickCheck => "Retry quick check",
                Phase::Research => "Retry research",
                Phase::Implement => "Retry implementation",
                Phase::Review => "Retry agent review",
                Phase::Integration => "Retry integration",
                _ => "Retry this step",
            }
        } else if needs_answer {
            "Send and restart"
        } else {
            "Restart with note"
        };
        row()
            .flex_wrap()
            .gap(px(8.))
            .justify_between()
            .when(t.can_check_edits() && !self.retry_note, |s| {
                s.child(primary(
                    "check-edits",
                    "Check existing edits",
                    Act::CheckEdits(id),
                    cx,
                ))
            })
            .when(
                t.status == Status::Held
                    && (!needs_answer || !empty)
                    && (!t.can_check_edits() || self.retry_note),
                |s| s.child(primary("retry", copy, Act::Retry(id), cx)),
            )
            .when(
                t.status == Status::Held && t.phase != Phase::Integration && !needs_answer && empty,
                |s| {
                    let title = if self.retry_note {
                        "Hide note"
                    } else if t.can_check_edits() {
                        "Add instructions"
                    } else {
                        "Add a note"
                    };
                    s.child(
                        secondary("retry-note", title, Act::RetryNote, cx)
                            .aria_expanded(self.retry_note),
                    )
                },
            )
            .child(
                button("cancel", "Cancel task", Act::Cancel(id), cx)
                    .text_color(rgb(RED))
                    .child("Cancel task"),
            )
    }

    fn held(&self, t: &Task, cx: &Context<Self>) -> Div {
        let mut held = col().gap(px(10.));
        let mut report = None;
        let mut findings = None;
        if let Some(b) = &t.blocker {
            let provider = b.provider.label();
            let (heading, glyph, instruction) = if t.needs_input() {
                let message = self
                    .comparison
                    .as_ref()
                    .map_or_else(|| b.message(), |p| p.notes());
                let (question, context) = message.split_once('\n').unwrap_or((message, ""));
                if self.comparison.is_none() {
                    report = Some((provider, context.trim()));
                }
                (
                    format!("{provider} asks"),
                    ANSWER,
                    replies::markdown("agent-question", question),
                )
            } else if t.can_check_edits() {
                report = Some((provider, b.message()));
                (
                    "Claude stopped before checks".into(),
                    ALERT,
                    label(
                        if self.retry_note {
                            "Retry returns to Claude. Clear and hide the note to check existing edits instead."
                        } else {
                            "Check the current edits without restarting implementation. A separate review follows."
                        },
                        15.,
                        INK,
                    ),
                )
            } else {
                let (issue, context) = b.message().split_once('\n').unwrap_or((b.message(), ""));
                report = Some((provider, context.trim()));
                (
                    format!("{provider}  Technical problem"),
                    ALERT,
                    col()
                        .gap(px(5.))
                        .child(replies::markdown("technical-issue", issue))
                        .child(small("Fix the problem, then retry. No answer needed.")),
                )
            };
            held = held.child(
                col()
                    .p(px(13.))
                    .bg(rgb(WARM))
                    .rounded(px(8.))
                    .gap(px(5.))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(icon(glyph, 17., AMBER))
                            .child(bold(heading, 15., AMBER).flex_1()),
                    )
                    .child(instruction),
            );
        } else {
            // Revision holds reset the task to Implement. The event retains
            // the step that requested changes until history rolls over.
            let last = self.state.events.iter().rev().find(|e| e.id == t.id);
            let limit = last.filter(|e| matches!(e.outcome, StepOutcome::RevisionLimit));
            if limit.is_some()
                || (!t.feedback.is_empty()
                    && t.note.strip_prefix("Revision limit reached. ") == Some(t.feedback.as_str()))
            {
                let reason = limit.map_or_else(
                    || "Revision limit reached".to_owned(),
                    |e| format!("{}  Revision limit reached", e.phase.step_label()),
                );
                // Match the Previous findings prompt in harness.rs without
                // shortening the report displayed below the actions.
                let limited = t.feedback.chars().nth(2400).is_some();
                let consequence = match (self.retry_note, limited) {
                    (true, true) => {
                        "A note replaces the findings. Leave it blank to reuse only the first 2,400 characters."
                    }
                    (true, false) => "A note replaces the findings. Leave it blank to reuse them.",
                    (false, true) => {
                        "The implementer gets only the first 2,400 characters of the findings. Retry keeps the edits and reruns checks after implementation."
                    }
                    (false, false) => {
                        "Retry keeps the edits. The implementer gets another attempt with the findings below, followed by fresh checks."
                    }
                };
                held = held.child(bold(reason, 15., RED)).child(
                    label(consequence, 14., INK)
                        .id("revision-guidance")
                        .role(gpui::Role::Status)
                        .aria_label(consequence)
                        .test_support(),
                );
                findings = Some(t.feedback.as_str());
            } else if t.note.is_empty() {
                held = held.child(label("Inspect this step before retrying.", 14., RED));
            } else {
                held = held.child(label(t.note.clone(), 14., RED));
            }
        }
        if t.phase == Phase::Integration {
            held = held.child(small(
                "Retry checks the same combined commit. To change it, cancel and requeue the task.",
            ));
        } else if t.needs_input() || self.retry_note {
            if t.needs_input()
                && let Some(preview) = &self.comparison
            {
                if let Some((_, notes)) = preview.notes().split_once('\n')
                    && !notes.trim().is_empty()
                {
                    held = held.child(replies::markdown("design-notes", notes.trim()));
                }
                held = held.child(preview.panel(cx));
            }
            let fallback = self.state.claude_review_fallback
                && t.benchmark.is_none()
                && t.review_mode() != crate::ReviewMode::SameSession;
            let (field, instructions) = if t.needs_input() {
                (
                    "Your answer",
                    if fallback {
                        "Your answer may go to OpenAI and Anthropic. Implementation and checks restart."
                    } else if t.review_mode() == crate::ReviewMode::SameSession {
                        if t.implementer == crate::Provider::Claude {
                            "Claude receives your answer. Implementation and checks restart."
                        } else {
                            "Codex receives your answer. Implementation and checks restart."
                        }
                    } else if t.implementer == crate::Provider::Claude {
                        "Claude and Codex receive your answer. Implementation and checks restart."
                    } else {
                        "Codex receives your answer for implementation and review. Checks restart."
                    },
                )
            } else {
                (
                    "Retry note (optional)",
                    if fallback || t.implementer == crate::Provider::Claude {
                        "A note replaces prior guidance for Claude and Codex and restarts implementation and checks. Leave blank to retry this step."
                    } else {
                        "A note replaces prior guidance for Codex and restarts implementation and checks. Leave blank to retry this step."
                    },
                )
            };
            held = held
                .child(area(field, &self.form.retry, cx))
                .child(small(instructions));
        } else if !t.base.is_empty() && !t.can_check_edits() && findings.is_none() {
            held = held.child(small("Retry keeps the edits and queues this step again."));
        }
        held.child(self.task_actions(t, cx))
            .when_some(findings, |s, text| {
                s.child(replies::markdown("findings", text))
            })
            .when_some(
                report.filter(|(_, text)| !text.is_empty()),
                |s, (provider, text)| {
                    s.child(line()).child(replies::report(
                        &format!("{provider} report"),
                        text,
                        1600,
                    ))
                },
            )
            .when(!t.local_failure.is_empty(), |s| {
                s.child(bold("Local check output", 14., INK))
                    .child(small(t.local_failure.clone()))
            })
    }

    pub(super) fn detail(&self, id: u64, width: f32, show_title: bool, cx: &Context<Self>) -> Div {
        let back = match self.history.last().map(|h| h.screen) {
            Some(Screen::Activity) => "Back to Activity",
            Some(Screen::Factory) => "Back to factory",
            Some(Screen::Detail(_)) => "Back to task",
            _ => "Back to queue",
        };
        let mut body = col().gap(px(15.)).child(
            row().child(
                button("back", back, Act::Home, cx)
                    .px(px(3.))
                    .text_color(rgb(TEAL))
                    .child(icon(BACK, 15., TEAL))
                    .child(back),
            ),
        );
        let Ok(t) = self.state.task(id) else {
            return body.child(hint("This task is unavailable. Return to the list."));
        };
        // Activity indices count from the newest event across all tasks.
        let events = &self.state.events;
        let selected = self
            .selected_row
            .filter(|_| self.origin() == Screen::Activity)
            .and_then(|row| events.len().checked_sub(row + 1))
            .filter(|&i| events[i].id == id);
        let attempt = selected.map(|i| {
            let e = &events[i];
            let (status, _, ink) = outcome(e, &events[..i]);
            let (elapsed, context) = activity_timing(e);
            let title = format!("Selected step  #{id}  {}", e.phase.step_label());
            let result = format!("{status} · {elapsed}");
            col()
                .gap(px(4.))
                .p(px(10.))
                .bg(rgb(TINT))
                .child(bold(title.clone(), 14., INK))
                .child(bold(result.replace(" · ", "  "), 14., ink))
                .child(small(context.clone()))
                .child(if e.provider.is_some() {
                    replies::markdown(("activity-message", i), &e.message)
                } else {
                    hint(e.message.clone())
                })
                .id("activity-selected-step")
                .role(gpui::Role::Status)
                .aria_label(format!("{title}. {result}. {context}"))
                .test_support()
        });
        let active = self.state.is_active(id);
        let waiting = self.wait_reason(t, now());
        let state = if waiting.is_some() {
            "Waiting"
        } else if active && !self.online {
            "Stopped"
        } else if t.status == Status::Held && !t.needs_input() && !t.can_check_edits() {
            "Needs you"
        } else {
            t.status_label(active)
        };
        let recovering = t.status == Status::Held && !active;
        body = body.child(
            col()
                .gap(px(6.))
                .child(bold(
                    if recovering {
                        format!("#{id}  {state}  {}", t.phase.step_label())
                    } else {
                        format!("#{id}  {state}  {}", t.project.name())
                    },
                    13.,
                    if t.status == Status::Held {
                        AMBER
                    } else {
                        TEAL
                    },
                ))
                .when(show_title, |s| {
                    s.child(if width < 480. {
                        display_title(t.title.clone(), 22., INK)
                    } else {
                        heading(t.title.clone())
                    })
                })
                .child(small(if recovering && !t.base.is_empty() {
                    format!("{}  {}", t.project.name(), t.branch())
                } else if recovering {
                    t.project.name()
                } else if t.status == Status::Done {
                    if t.verification.self_reviewed {
                        format!("{} implemented and self-reviewed", t.implementer.label())
                    } else if t.verification.reviewed {
                        format!(
                            "{} implemented  {}",
                            t.implementer.label(),
                            review_titles(t).0
                        )
                    } else {
                        "No agent review recorded".into()
                    }
                } else {
                    self.state.role_summary(t, now()).replace(" · ", "  ")
                })),
        );
        if let Some(reason) = waiting
            && (show_title || self.origin() != Screen::Queue)
        {
            body = body.child(bold(reason, 14., AMBER));
        }
        if let Some(risk) = t.verification.risk {
            body = body.child(small(format!(
                "{}  {}",
                risk.explanation(),
                t.review_label_for(self.state.reviewer_for(t, now()))
            )));
        }
        if self.inbox.merged(t) {
            body = body.child(small(if t.human.deferred {
                "In local main  Personal review deferred."
            } else if t.human.status() == crate::HumanStatus::Pending {
                "In local main  Your review is still open."
            } else {
                "Commit found in local main."
            }));
        } else if t.human.deferred {
            body = body.child(small("Personal review deferred."));
        }
        if recovering {
            body = body.gap(px(9.)).child(self.held(t, cx));
        }
        body = body.when_some(attempt, |s, attempt| s.child(attempt));
        if t.factory.is_some()
            || !t.also_after.is_empty()
            || self
                .state
                .dependency_wait(t)
                .is_some_and(|(_, reason)| reason == "approval")
        {
            body = body.child(self.workflow_detail(t, cx));
        }
        if let Ok(commit) = t.finished_commit() {
            body = body
                .child(self.human_panel(t, commit, width, cx))
                .child(line());
        }
        if active
            && self.online
            && let Some(deadline) = self.state.active_for(t.id).and_then(|a| a.deadline_at)
        {
            body = body.child(bold(
                format!("Session deadline  {}", local_time(deadline)),
                14.,
                RUST,
            ));
        }
        if t.status == Status::Queued {
            body = body.child(phase_rail(t, active && self.online, width < 535.));
        }
        if let Some(panel) = self.evidence_panel(t, cx) {
            body = body.child(panel);
        }
        if t.status != Status::Held && !t.note.is_empty() {
            body = body.child(if !t.feedback.is_empty() && t.note.ends_with(&t.feedback) {
                replies::markdown("repair-note", &t.note)
            } else {
                hint(t.note.clone())
            });
        }
        if let Some(parent) = t.after {
            body = body.child(
                row().child(
                    button(
                        "parent",
                        format!("View prerequisite #{parent}"),
                        Act::Go(Screen::Detail(parent)),
                        cx,
                    )
                    .track_focus(&self.parent_focus)
                    .border_color(rgb(FIELD))
                    .child(format!("View prerequisite #{parent}"))
                    .child(icon(NEXT, 14., TEAL)),
                ),
            );
        }
        for (i, &parent) in t.also_after.iter().enumerate() {
            let label = format!("View prerequisite #{parent}");
            body = body.child(
                row().child(
                    button(
                        ("extra-parent", i),
                        label.clone(),
                        Act::Go(Screen::Detail(parent)),
                        cx,
                    )
                    .border_color(rgb(FIELD))
                    .child(label),
                ),
            );
        }
        if !t.base.is_empty() {
            body = body
                .child(line())
                .child(
                    row()
                        .gap(px(8.))
                        .child(icon(BRANCH, 17., MUTED))
                        .child(bold(t.branch(), 14., INK).flex_1()),
                )
                .when_some(t.commit.as_ref(), |s, sha| {
                    s.child(mono(sha.clone(), MUTED))
                })
                .child(
                    row()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(secondary("copy", "Copy branch", Act::Copy(id), cx))
                        .child(secondary("files", "Show files", Act::Reveal(id, false), cx))
                        .when(self.store.logs(id).exists(), |s| {
                            s.child(secondary("logs", "Check logs", Act::Reveal(id, true), cx))
                        }),
                );
        }
        if t.status == Status::Queued && !active {
            body = body.child(self.task_actions(t, cx));
        }
        for (title, text) in [
            (
                "Task context",
                (t.prompt != t.title).then_some(t.prompt.as_str()),
            ),
            ("Acceptance criteria", t.acceptance.as_deref()),
            ("Your clarification", Some(t.guidance.as_str())),
        ] {
            if let Some(text) = text
                && !text.is_empty()
            {
                body = body.child(col().gap(px(5.)).child(bold(title, 14., INK)).child(label(
                    text.to_owned(),
                    14.,
                    INK,
                )));
            }
        }
        body = body.child(
            row().child(
                button(
                    "remember-task",
                    "Save task instructions and acceptance criteria to project memory",
                    Act::Memory(MemoryAct::Capture(t.id)),
                    cx,
                )
                .text_color(rgb(TEAL))
                .px(px(0.))
                .child("Save brief to memory"),
            ),
        );
        for spec in &t.specs {
            body = body.child(
                col()
                    .gap(px(5.))
                    .child(bold(
                        format!("Attached spec #{}  {}", spec.id, spec.title),
                        14.,
                        INK,
                    ))
                    .child(label(spec.text.clone(), 14., INK)),
            );
        }
        if let Some(question) = &t.previous_question {
            if let Some(preview) = &self.comparison
                && !t.needs_input()
            {
                body = body
                    .child(replies::report("Previous question", preview.notes(), 1600))
                    .child(preview.panel(cx));
            } else {
                body = body.child(replies::report("Previous question", question, 1600));
            }
        }
        for (title, text, limit) in [
            ("Implementation", t.implementation.as_str(), 2400),
            (review_titles(t).1, t.review.as_str(), 2400),
        ] {
            if !text.is_empty() {
                body = body.child(replies::report(title, text, limit));
            }
        }
        let mut log = col()
            .gap(px(9.))
            .child(line())
            .child(section("Run history"))
            .when_some(t.project.quick.as_ref(), |s, q| {
                s.child(small(format!("Quick check  {q}")))
            })
            .child(small(format!("Full check  {}", t.project.check)))
            .when(t.project.share_check_hints, |s| {
                s.child(small(
                    "The implementer can receive failure hints from this check.",
                ))
            });
        let mut history = events
            .iter()
            .enumerate()
            .rev()
            .filter(|(i, e)| e.id == id && selected != Some(*i));
        let limit = self.history_rows.get(&id).copied().unwrap_or(6);
        for (i, e) in history.by_ref().take(limit) {
            let (result, glyph, ink) = outcome(e, &events[..i]);
            let (elapsed, context) = activity_timing(e);
            log = log
                .child(line())
                .child(
                    row()
                        .flex_wrap()
                        .justify_between()
                        .gap(px(6.))
                        .child(
                            row()
                                .flex_wrap()
                                .gap(px(7.))
                                .child(icon(glyph, 15., ink))
                                .child(bold(e.phase.step_label(), 14., INK))
                                .child(label(result.replace(" · ", "  "), 13., ink)),
                        )
                        .child(small(format!("{context}  {elapsed}"))),
                )
                .child(if e.provider.is_some() {
                    replies::markdown(("agent-event", i), &e.message)
                } else {
                    hint(e.message.clone())
                });
        }
        if history.next().is_some() {
            log = log.child(row().child(secondary(
                "more-history",
                "Show more",
                Act::MoreHistory(id),
                cx,
            )));
        }
        body.child(log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HISTORY_LIMIT;

    #[test]
    fn isolated_measurements_survive_gaps() {
        assert!(super::timing_chart(&[None]).is_none());
        let single = super::timing_chart(&[Some(0)]).unwrap();
        assert_eq!(single.matches("<rect").count(), 1);
        let chart = super::timing_chart(&[Some(10), None, Some(15), Some(30)]).unwrap();
        assert_eq!(chart.matches("<rect").count(), 3);
        assert_eq!(chart.matches("<path").count(), 1);
    }

    #[test]
    fn selected_attempt_moves_with_the_retained_suffix() {
        let mut old: Vec<Event> = (0..HISTORY_LIMIT)
            .map(|i| Event {
                id: 5,
                at: 42,
                phase: Phase::Check,
                seconds: 0,
                message: format!("Attempt {i}"),
                outcome: StepOutcome::Passed,
                elapsed_ms: Some(850),
                provider: None,
                tokens: None,
            })
            .collect();
        old[2] = old[1].clone();
        assert_eq!(retained_row(&old[..3], &old[..4], 1), Some(2));
        assert_eq!(retained_row(&old[..3], &old[..4], 0), Some(1));
        let mut new = old[2..].to_vec();
        new.extend_from_slice(&old[4..6]);
        assert_eq!(retained_row(&old, &new, HISTORY_LIMIT - 2), None);
        assert_eq!(
            retained_row(&old, &new, HISTORY_LIMIT - 3),
            Some(HISTORY_LIMIT - 1)
        );
        assert_eq!(retained_row(&old, &new, 29), Some(31));
        assert_eq!(retained_row(&old, &[], 0), None);
    }
}
