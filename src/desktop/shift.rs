//! One view of the worker, its local clock and the provider readings.
use super::*;
use crate::Overview;
use gpui::{Div, Role, relative};
use gpui_base::TestSupportExt as _;
use jiff::{Timestamp, tz::TimeZone};

fn clock(at: i64) -> String {
    Timestamp::from_second(at)
        .map(|t| t.to_zoned(TimeZone::system()).strftime("%H:%M").to_string())
        .unwrap_or_else(|_| "Unknown".into())
}

fn hours(schedule: Option<&Schedule>) -> String {
    schedule.map_or_else(|| "All hours".into(), Schedule::label)
}

#[derive(Clone, Copy)]
enum Mark {
    Reset,
    Check,
    Deadline,
}

/// Real elapsed time runs from left to right. Minutes, not clock labels,
/// determine positions even if a clock hour is repeated or missing.
fn position(at: i64, when: i64) -> Option<f32> {
    let offset = when.saturating_sub(at);
    (1..=86400)
        .contains(&offset)
        .then_some(offset as f32 / 86400.)
}

// Only one clock is visible in a window. Pointer movement and the active
// session's second-by-second timer should never rescan the next 1,440 minutes.
#[derive(Default)]
pub(super) struct Hours(std::cell::RefCell<Option<Day>>);
struct Day {
    minute: i64,
    zone: TimeZone,
    schedule: Schedule,
    spans: Vec<std::ops::Range<u16>>,
}
impl Hours {
    fn spans(&self, schedule: &Schedule, at: i64) -> Vec<std::ops::Range<u16>> {
        let minute = at.div_euclid(60);
        let zone = TimeZone::system();
        let mut entry = self.0.borrow_mut();
        if let Some(day) = entry.as_ref()
            && day.minute == minute
            && day.zone == zone
            && day.schedule == *schedule
        {
            return day.spans.clone();
        }
        let Ok(timestamp) = Timestamp::from_second(at) else {
            return vec![];
        };
        let spans = schedule.open_minutes(&timestamp.to_zoned(zone.clone()));
        *entry = Some(Day {
            minute,
            zone,
            schedule: schedule.clone(),
            spans: spans.clone(),
        });
        spans
    }
}

fn strip(
    cache: &Hours,
    schedule: Option<&Schedule>,
    at: i64,
    marks: &[(i64, Mark)],
    dark: bool,
) -> Div {
    let (off, on, ink, dim, stroke) = if dark {
        (CLOSED_HOURS, MINT, WHITE, MIST, NIGHT)
    } else {
        (PREVIEW_CLOSED_HOURS, TEAL, INK, MUTED, PAPER)
    };
    let mut bar = div().relative().w_full().h(px(14.)).bg(rgb(off));
    if let Some(schedule) = schedule {
        for span in cache.spans(schedule, at) {
            bar = bar.child(
                div()
                    .absolute()
                    .left(relative(f32::from(span.start) / 1440.))
                    .w(relative(f32::from(span.end - span.start) / 1440.))
                    .h_full()
                    .bg(rgb(on)),
            );
        }
    } else {
        bar = bar.bg(rgb(on));
    }
    for i in 1..24 {
        bar = bar.child(
            div()
                .absolute()
                .left(relative(i as f32 / 24.))
                .w(px(1.))
                .bottom_0()
                .h(px(if i % 6 == 0 { 14. } else { 5. }))
                .bg(rgb(stroke)),
        );
    }
    for &(time, kind) in marks {
        let Some(x) = position(at, time) else {
            continue;
        };
        let (color, h, w) = match kind {
            Mark::Reset => (WHITE, 9., 2.),
            Mark::Deadline => (ACCENT, 22., 3.),
            Mark::Check => (ACCENT, 22., 3.),
        };
        bar = bar.child(
            div()
                .absolute()
                .left(relative(x))
                .top(px(7. - h / 2.))
                .ml(px(-w / 2. - 1.))
                .h(px(h))
                .w(px(w + 2.))
                .border_x_1()
                .border_color(rgb(stroke))
                .bg(rgb(color)),
        );
    }
    col()
        .w_full()
        .gap(px(7.))
        .child(bar)
        .child(row().justify_between().children((0..=4).map(|i| {
            let text = match i {
                0 => "Now".to_owned(),
                4 => "+24h".to_owned(),
                _ => clock(at + i * 21600),
            };
            mono(text, if i == 0 { ink } else { dim })
        })))
}

pub(super) fn preview(cache: &Hours, schedule: Option<&Schedule>) -> Div {
    let name = hours(schedule);
    col()
        .gap(px(10.))
        .child(
            row()
                .justify_between()
                .child(small("Next 24 hours"))
                .child(eyebrow(name, TEAL)),
        )
        .child(strip(cache, schedule, now(), &[], false))
}

fn meter_name(name: &str) -> &str {
    match name {
        "5h" => "5 hours",
        "7d" => "Weekly",
        "Sonnet 7d" => "Sonnet weekly",
        _ => name,
    }
}

fn reading_age(now: i64, checked: i64) -> String {
    match now.saturating_sub(checked) {
        ..0 => "Check clock".into(),
        0..60 => "Checked now".into(),
        n @ 60..3600 => format!("{}m ago", n / 60),
        n @ 3600..86400 => format!("{}h ago", n / 3600),
        n => format!("{}d ago", n / 86400),
    }
}

impl Panel {
    fn shift_title(&self, view: &Overview, at: i64) -> (String, String) {
        let count = self
            .state
            .tasks
            .iter()
            .filter(|t| t.status == Status::Queued)
            .count();
        let queued = match count {
            0 => "No queued tasks".to_string(),
            1 => "1 task queued".to_string(),
            n => format!("{n} tasks queued"),
        };
        let new = self.state.implementer.label();
        let provider = view.provider.map_or("Provider", Provider::label);
        match view.mode {
            Mode::Running | Mode::Pausing if self.state.active.is_some() => {
                if self.state.second.is_some() {
                    let title = if view.mode == Mode::Pausing {
                        "Finishing both steps"
                    } else {
                        "Two tasks running"
                    };
                    let detail = if self.state.projects.len() > 1 {
                        self.state
                            .running()
                            .map(|a| {
                                let step = if a.probing {
                                    "Checking usage"
                                } else {
                                    a.phase.label()
                                };
                                let project = self
                                    .state
                                    .task(a.id)
                                    .map(|t| self.queue_project(t))
                                    .unwrap_or_default();
                                format!("#{} {step} · {project}", a.id)
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        view.reason.clone()
                    };
                    return (title.into(), detail);
                }
                let a = self.state.active.as_ref().unwrap();
                let title = if view.mode == Mode::Pausing {
                    "Pausing after this step".into()
                } else if a.probing {
                    format!("Checking {provider} usage")
                } else {
                    match a.phase {
                        crate::Phase::Implement => format!("{provider} is implementing"),
                        crate::Phase::Review => format!("{provider} is reviewing"),
                        crate::Phase::Prepare => "Preparing the worktree".into(),
                        crate::Phase::Integration => "Checking the combined commit".into(),
                        crate::Phase::QuickCheck => "Running a quick check".into(),
                        crate::Phase::Check => "Running checks".into(),
                        crate::Phase::Commit => "Committing changes".into(),
                    }
                };
                let mut detail = format!(
                    "Task #{}  ·  {} elapsed",
                    a.id,
                    duration(at.saturating_sub(a.since).max(0) as u64)
                );
                if let Some(deadline) = a.deadline_at {
                    let remaining = deadline.saturating_sub(at);
                    let caption = match remaining {
                        ..=0 => "Deadline reached".into(),
                        1..=300 => format!("{} left", duration(remaining as u64)),
                        _ => format!("Due {}", clock(deadline)),
                    };
                    detail.push_str(&format!("  ·  {caption}"));
                }
                if self.state.projects.len() > 1
                    && let Ok(task) = self.state.task(a.id)
                {
                    detail.push_str(&format!("  ·  {}", self.queue_project(task)));
                }
                (title, detail)
            }
            Mode::Limited => (
                format!("Waiting for {provider}"),
                view.reason
                    .strip_prefix(&format!("{provider} · "))
                    .unwrap_or(&view.reason)
                    .to_owned(),
            ),
            Mode::Scheduled => ("Outside work hours".into(), view.reason.clone()),
            Mode::Paused => (
                "Queue paused".into(),
                format!("{queued}  ·  New tasks use {new}"),
            ),
            Mode::Ready => ("Ready to start".into(), view.reason.clone()),
            Mode::Blocked => (format!("Check {provider} usage"), view.reason.clone()),
            Mode::Idle => (
                "Ready for work".into(),
                format!("Queue empty  ·  New tasks use {new}"),
            ),
            Mode::Attention => (
                "Needs attention".into(),
                if self.state.tasks.iter().any(|t| t.needs_input()) {
                    "Answer a question to restart held work.".into()
                } else {
                    view.reason.clone()
                },
            ),
            _ => (view.mode.label().into(), view.reason.clone()),
        }
    }

    fn timeline(
        &self,
        view: &Overview,
        at: i64,
        compact: bool,
        cx: &Context<Self>,
    ) -> gpui_base::Button {
        let schedule = self.state.schedule.as_ref();
        let mut marks = Vec::new();
        let mut resets = Vec::new();
        let mut description = format!(
            "Edit work hours. {} local time. Next 24 hours.",
            hours(schedule)
        );
        for provider in [Provider::Claude, Provider::Codex] {
            if provider == Provider::Claude && !self.show_claude() {
                continue;
            }
            if let Some(usage) = &self.state.quota(provider).usage {
                for m in &usage.windows {
                    if let Some(t) = m.resets_at
                        && position(at, t).is_some()
                    {
                        marks.push((t, Mark::Reset));
                        resets.push((t, provider.label()));
                        description.push_str(&format!(
                            " {} {} resets {}.",
                            provider.label(),
                            meter_name(&m.name),
                            local_time(t)
                        ));
                    }
                }
            }
        }
        let mut checkpoint = None;
        if let Some(time) = view.next_at {
            if position(at, time).is_some() {
                let label = if view.mode == Mode::Scheduled {
                    "Opens"
                } else {
                    "Next check"
                };
                checkpoint = Some(format!("{label} {}", clock(time)));
                marks.push((time, Mark::Check));
            }
            description.push_str(&format!(" {}.", view.reason));
        } else if self.online
            && let Some(t) = self.state.running().filter_map(|a| a.deadline_at).min()
        {
            if position(at, t).is_some() {
                checkpoint = Some(format!("Due {}", clock(t)));
                marks.push((t, Mark::Deadline));
            }
            description.push_str(&format!(" Deadline {}.", local_time(t)));
        }
        resets.sort_unstable();
        let nearest = resets
            .first()
            .map(|(time, p)| format!("{p} reset {}", clock(*time)));
        let next_reset = if checkpoint.is_none() {
            resets
                .get(1)
                .map(|(time, p)| format!("{p} reset {}", clock(*time)))
        } else {
            None
        };
        let legend = row()
            .flex_wrap()
            .justify_between()
            .gap(px(6.))
            .when_some(nearest, |r, t| {
                r.child(
                    row()
                        .gap(px(5.))
                        .child(div().bg(rgb(WHITE)).w(px(2.)).h(px(9.)))
                        .child(label(t, 12., MIST)),
                )
            })
            .when_some(next_reset, |r, t| {
                r.child(
                    row()
                        .gap(px(5.))
                        .child(div().bg(rgb(WHITE)).w(px(2.)).h(px(9.)))
                        .child(label(t, 12., MIST)),
                )
            })
            .when_some(checkpoint, |r, t| {
                r.child(
                    row()
                        .gap(px(5.))
                        .child(div().bg(rgb(ACCENT)).w(px(3.)).h(px(14.)))
                        .child(label(t, 12., ACCENT)),
                )
            });
        button("edit-schedule", description, Act::Go(Screen::Settings), cx)
            .w_full()
            .px(px(7.))
            .py(px(if compact { 4. } else { 6. }))
            .hover(|s| s.bg(rgb(SCHEDULE_HOVER)))
            .active(|s| s.bg(rgb(NIGHT_PRESSED)))
            .focus_visible(|s| s.bg(rgb(NIGHT)).border_color(rgb(ACCENT)))
            .child(
                col()
                    .flex_1()
                    .gap(px(if compact { 4. } else { 7. }))
                    .child(
                        row()
                            .justify_between()
                            .child(label("Work hours", 13., MIST))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(bold(hours(schedule), 13., WHITE))
                                    .child(icon(NEXT, 13., MIST)),
                            ),
                    )
                    .when(!compact, |s| {
                        s.child(strip(&self.hours, schedule, at, &marks, true))
                    })
                    .when(!marks.is_empty(), |s| s.child(legend)),
            )
    }

    pub(super) fn shift(&self, width: f32, cx: &Context<Self>) -> Div {
        let at = now();
        let view = self.state.overview(self.online, at);
        let (title, mut detail) = self.shift_title(&view, at);
        let stacked = width < 670.;
        if stacked && view.mode == Mode::Paused {
            detail = detail
                .replace(" tasks queued", " queued")
                .replace("1 task queued", "1 queued");
        }
        let show_art = width >= 845. || (stacked && width >= 465.);
        let art = if stacked {
            104.
        } else {
            (width * 0.21).min(232.)
        };
        let stalled = !self.online && self.live && self.worker.is_none() && !self.state.paused;
        let time_critical = self
            .state
            .running()
            .filter_map(|a| a.deadline_at)
            .any(|t| t.saturating_sub(at) <= 300);
        let recovery = if stalled {
            Some(secondary("start", "Start worker", Act::Start, cx))
        } else if view.mode == Mode::Blocked
            && let Some(p) = view.provider
        {
            Some(
                if self.state.quota(p).blocker.is_some() {
                    secondary("retry-usage", "Retry usage", Act::RetryUsage(p), cx)
                } else {
                    secondary("remeasure", "Check usage", Act::Refresh(Some(p)), cx)
                }
                .disabled_when(self.measuring(p)),
            )
        } else {
            None
        };
        // The compact header already identifies the state. Keep
        // the counts and recipient in the card, and leave room for an answer.
        let concise = width < 465. && matches!(view.mode, Mode::Paused | Mode::Attention);
        let state = col()
            .flex_1()
            .gap(px(4.))
            .when(concise, |s| s.child(bold(detail.clone(), 14., WHITE)))
            .when(!concise, |s| {
                s.child(display_title(
                    title.clone(),
                    if stacked { 21. } else { 26. },
                    WHITE,
                ))
                .child(label(
                    detail.clone(),
                    if stacked { 13. } else { 14. },
                    if time_critical { ACCENT } else { MIST },
                ))
            })
            .when_some(recovery, |s, b| s.child(row().pt(px(5.)).child(b)));
        let status = row()
            .flex_1()
            .gap(px(if stacked { 6. } else { 12. }))
            .when(show_art, |s| s.child(print::workshop(art, view.mode)))
            .child(
                col().flex_1().when(!show_art, |s| s.pl(px(8.))).child(
                    state
                        .id("worker")
                        .role(Role::Status)
                        .aria_label(format!("{title}. {detail}"))
                        .test_support(),
                ),
            );
        let top = if stacked {
            col()
                .gap(px(2.))
                .px(px(9.))
                .py(px(5.))
                .child(status)
                .child(self.timeline(&view, at, width < 465. && !self.state.tasks.is_empty(), cx))
        } else {
            row()
                .gap(px(20.))
                .p(px(12.))
                .pr(px(22.))
                .child(status)
                .child(
                    col()
                        .w(px((width * 0.37).min(430.)))
                        .child(self.timeline(&view, at, false, cx)),
                )
        };
        col()
            .w_full()
            .child(top.bg(rgb(NIGHT)).rounded_t(px(10.)))
            .child(self.usage_bar(width, cx))
    }

    fn usage_summary(
        &self,
        provider: Provider,
        width: f32,
        at: i64,
        separate_limit: bool,
        cx: &Context<Self>,
    ) -> Div {
        let quota = self.state.quota(provider);
        let name = provider.label();
        let id = if provider == Provider::Claude {
            "usage-claude"
        } else {
            "usage-codex"
        };
        let expanded = self.usage == Some(provider);
        let failed = matches!(
            self.measurements.get(&provider),
            Some(Measurement::Failed(_))
        ) || quota.blocker.is_some();
        let mut summary = format!("{name} usage. Limit {}%.", quota.limit);
        let compact = width < 400.;
        let mut readings = row()
            .flex_wrap()
            .gap_x(px(if width < 155. {
                5.
            } else if compact {
                9.
            } else {
                13.
            }))
            .gap_y(px(3.));
        let mut crossed = false;
        let mut checked = "No reading".to_string();
        if let Some(usage) = &quota.usage
            && !usage.windows.is_empty()
        {
            checked = reading_age(at, usage.checked_at);
            summary.push_str(&format!(" Last checked {}.", local_time(usage.checked_at)));
            for m in &usage.windows {
                let expired = m.resets_at.is_some_and(|t| t <= at);
                let high = m.used >= quota.limit;
                crossed |= high && !expired;
                let value = if expired {
                    "Expired".into()
                } else {
                    format!("{}%", m.used)
                };
                summary.push_str(&format!(" {} {value}.", meter_name(&m.name)));
                let period = m.name.clone();
                let ink = if expired || high { AMBER } else { TEAL };
                readings = readings.child(
                    row()
                        .flex_none()
                        .gap(px(4.))
                        .when(!compact && !expired, |r| {
                            r.child(print::cone(m.used, quota.limit, ink))
                        })
                        .child(small(period))
                        .child(bold(value, 13., ink)),
                );
            }
        } else {
            readings = readings.child(small("Check usage"));
        }
        if self.measuring(provider) {
            readings = row().child(bold("Checking…", 13., TEAL));
        } else if failed {
            readings = row().child(bold("Unavailable", 13., RED));
        }
        let limit = label(
            if crossed {
                format!("{}% limit hit", quota.limit)
            } else {
                format!("{}% limit", quota.limit)
            },
            12.,
            if crossed { AMBER } else { MUTED },
        );
        let toggle = button(id, summary, Act::Usage(provider), cx)
            .w_full()
            .justify_between()
            .px(px(if compact { 3. } else { 7. }))
            .py(px(if width < 350. { 3. } else { 5. }))
            .gap(px(6.))
            .selected(expanded)
            .aria_expanded(expanded)
            .when(expanded, |s| s.bg(rgb(TINT)));
        let arrow = icon(
            if expanded { UP } else { DOWN },
            if width < 140. { 12. } else { 14. },
            TEAL,
        );
        let provider = bold(name, if width < 140. { 13. } else { 14. }, INK).flex_none();
        let age = label(checked, 12., MUTED);
        let toggle = if compact {
            // Keep both providers and the first task visible together, even
            // at the smallest Mac window. Every actual reading stays named.
            let headline = if separate_limit {
                col()
                    .child(row().justify_between().child(provider).child(arrow))
                    .child(limit)
            } else {
                row()
                    .justify_between()
                    .gap(px(if width < 140. { 2. } else { 4. }))
                    .child(provider)
                    .child(limit)
                    .child(arrow)
            };
            toggle.child(
                col()
                    .flex_1()
                    .gap(px(2.))
                    .child(headline)
                    .child(readings)
                    .child(age),
            )
        } else {
            toggle
                .child(col().flex_none().child(provider).child(age))
                .child(readings)
                .child(limit.flex_none())
                .child(arrow)
        };
        row().child(toggle)
    }

    pub(super) fn usage_bar(&self, width: f32, cx: &Context<Self>) -> Div {
        let dual = self.show_claude();
        let inset = if width < 350. { 5. } else { 10. };
        let inner = width - 2. * (inset + 1.);
        let available = if dual {
            (inner - 2. * inset - 1.) / 2.
        } else {
            inner
        };
        // A limit warning can occupy a second line. Give both providers
        // the same arrangement so their names and readings line up.
        let at = now();
        let separate_limit = dual
            && available < 170.
            && [Provider::Claude, Provider::Codex].into_iter().any(|p| {
                let quota = self.state.quota(p);
                quota.usage.as_ref().is_some_and(|u| {
                    u.windows
                        .iter()
                        .any(|m| m.used >= quota.limit && m.resets_at.is_none_or(|end| end > at))
                })
            });
        let reading = |provider| {
            col()
                .flex_1()
                .child(self.usage_summary(provider, available, at, separate_limit, cx))
        };
        let mut readings = row().items_start().gap(px(inset));
        if dual {
            readings = readings.child(reading(Provider::Claude)).child(
                hairline()
                    .self_center()
                    .h(px(if available < 400. { 48. } else { 20. })),
            );
        }
        readings = readings.child(reading(Provider::Codex));
        let mut result = col()
            .bg(rgb(WHITE))
            .rounded_b(px(13.))
            .border_1()
            .border_t_0()
            .border_color(rgb(LINE))
            .px(px(inset))
            .py(px(if width < 465. { 1. } else { 5. }))
            .child(readings);
        if let Some(p) = self.usage
            && (dual || p == Provider::Codex)
        {
            result = result.child(self.reading_details(p, cx));
        }
        result
    }

    fn reading_details(&self, provider: Provider, cx: &Context<Self>) -> Div {
        let quota = self.state.quota(provider);
        let name = provider.label();
        let mut details = col()
            .px(px(8.))
            .py(px(10.))
            .gap(px(8.))
            .child(line())
            .child(bold(format!("{name}  ·  {}% limit", quota.limit), 14., INK));
        if let Some(usage) = &quota.usage
            && !usage.windows.is_empty()
        {
            let at = now();
            for m in &usage.windows {
                let reset = match m.resets_at {
                    Some(t) if t > at => format!("Resets {}", local_time(t)),
                    Some(_) => "Expired · check usage again".into(),
                    None => "Reset time unknown".into(),
                };
                let expired = m.resets_at.is_some_and(|t| t <= at);
                let exceeded = m.used >= quota.limit;
                let (color, reading) = if expired {
                    (MUTED, format!("Last reading {}%", m.used))
                } else if exceeded {
                    (AMBER, format!("{}% used · limit hit", m.used))
                } else {
                    (TEAL, format!("{}% used", m.used))
                };
                let label = format!("{}  ·  {reading}", meter_name(&m.name));
                details = details.child(
                    row()
                        .gap(px(6.))
                        .flex_wrap()
                        .justify_between()
                        .child(
                            row()
                                .gap(px(6.))
                                .when(!expired, |s| {
                                    s.child(print::cone(m.used, quota.limit, color))
                                })
                                .child(bold(label, 14., color)),
                        )
                        .child(small(reset)),
                );
            }
            details = details.child(small(format!(
                "Last checked {}",
                local_time(usage.checked_at)
            )));
        } else {
            let login = if provider == Provider::Claude {
                "claude auth login"
            } else {
                "codex login"
            };
            details = details.child(hint(format!(
                "Sign in with {login} in Terminal, then check usage."
            )));
        }
        if let Some(Measurement::Failed(reason)) = self.measurements.get(&provider) {
            details = details.child(label(reason.clone(), 14., RED));
        } else if let Some(reason) = &quota.blocker {
            details = details.child(label(reason.clone(), 14., RED));
        }
        let busy = self.measuring(provider);
        details.child(
            row().child(
                secondary(
                    if provider == Provider::Claude {
                        "refresh-claude"
                    } else {
                        "refresh-codex"
                    },
                    if busy { "Checking…" } else { "Check usage" },
                    Act::Refresh(Some(provider)),
                    cx,
                )
                .accessibility_label(format!("Check {name} usage"))
                .child(icon(REFRESH, 15., TEAL))
                .disabled_when(busy),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::Zoned;
    #[test]
    fn cache_refreshes_on_an_edit_and_the_next_minute() {
        let hours = Hours::default();
        let t = 1_800_000_000;
        let a = "01:00-03:00".parse::<Schedule>().unwrap();
        let b = "04:00-10:00".parse::<Schedule>().unwrap();
        assert_eq!(hours.spans(&a, t), hours.spans(&a, t + 20));
        assert_ne!(hours.spans(&a, t), hours.spans(&b, t));
        assert_ne!(hours.spans(&b, t), hours.spans(&b, t + 60));
    }

    #[test]
    fn ages_change_without_new_measurements() {
        for (age, label) in [
            (-10, "Check clock"),
            (0, "Checked now"),
            (60, "1m ago"),
            (7100, "1h ago"),
            (86400, "1d ago"),
        ] {
            assert_eq!(reading_age(age, 0), label);
        }
    }

    #[test]
    fn marks_only_cover_the_next_real_day() {
        assert_eq!(position(60, 60), None);
        assert_eq!(position(60, 59), None);
        assert_eq!(position(60, 60 + 43200), Some(0.5));
        assert_eq!(position(60, 60 + 86400), Some(1.));
        assert_eq!(position(60, 60 + 86401), None);
    }
    #[test]
    fn printed_hours_match_the_worker_across_clock_changes() {
        for (date, range, expected) in [
            (
                "2024-01-21T00:00[UTC]",
                "22:00-07:00",
                vec![0..420, 1320..1440],
            ),
            (
                "2024-01-21T06:45[UTC]",
                "08:10-08:40",
                std::iter::once(85..115).collect(),
            ),
            (
                "2024-03-10T00:00[America/New_York]",
                "01:00-04:00",
                std::iter::once(60..180).collect(),
            ),
            (
                "2024-11-03T00:00[America/New_York]",
                "01:00-01:30",
                vec![60..90, 120..150],
            ),
        ] {
            let start: Zoned = date.parse().unwrap();
            assert_eq!(
                range.parse::<Schedule>().unwrap().open_minutes(&start),
                expected
            );
        }
    }
}
