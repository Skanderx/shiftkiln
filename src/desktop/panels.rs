use super::*;
use gpui::{Div, FontWeight, relative};
use gpui_base::Scrollbar;

fn grouped(n: u64) -> String {
    let mut text = n.to_string();
    let mut i = text.len();
    while i > 3 {
        i -= 3;
        text.insert(i, ',');
    }
    text
}

fn duration(s: u64) -> String {
    match s {
        0 => "<1s".into(),
        1..60 => format!("{s}s"),
        60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, (s % 3600) / 60),
    }
}

impl Panel {
    fn usage_panel(&self, cx: &Context<Self>) -> Div {
        col()
            .bg(rgb(RAIL))
            .px(px(20.))
            .py(px(4.))
            .when(self.show_claude(), |s| {
                s.child(self.provider_usage(Provider::Claude, cx))
                    .child(div().h(px(1.)).bg(rgb(0x3b5053)))
            })
            .child(self.provider_usage(Provider::Codex, cx))
    }

    fn provider_usage(&self, provider: Provider, cx: &Context<Self>) -> Div {
        let quota = self.state.quota(provider);
        let (id, measure, sign_in) = match provider {
            Provider::Codex => ("refresh-codex", "measure-codex", "codex login"),
            Provider::Claude => ("refresh-claude", "measure-claude", "claude auth login"),
        };
        let action = Act::Refresh(Some(provider));
        let name = provider.label();
        let current = self.measurements.get(&provider);
        let busy = self.measuring(provider);
        let mut pane = col().gap(px(8.)).py(px(11.)).child(
            row()
                .justify_between()
                .child(bold(name, 15., WHITE))
                .child(label(format!("{}% limit", quota.limit), 12., NAV_DIM))
                .child(
                    button(id, format!("Check {name} usage"), action, cx)
                        .min_h(px(28.))
                        .px(px(7.))
                        .py(px(4.))
                        .disabled(busy)
                        .hover(|s| s.bg(rgb(NAV)))
                        .focus_visible(|s| s.bg(rgb(NAV)).border_color(rgb(ACCENT)))
                        .child(icon(REFRESH, 16., NAV_TEXT)),
                ),
        );
        if let Some(usage) = &quota.usage
            && !usage.windows.is_empty()
        {
            for m in &usage.windows {
                let name = match m.name.as_str() {
                    "5h" => "5 hours",
                    "Sonnet 7d" => "Sonnet weekly",
                    "7d" => "Weekly",
                    name => name,
                };
                let crossed = m.used >= quota.limit;
                let end = m
                    .resets_at
                    .map(|v| {
                        if v <= now() {
                            "Expired · check again".into()
                        } else {
                            format!("Resets {}", local_time(v))
                        }
                    })
                    .unwrap_or_else(|| {
                        if m.used == 0 {
                            "No reset reported".into()
                        } else {
                            "Reset time unknown".into()
                        }
                    });
                let meter = div()
                    .w_full()
                    .h(px(6.))
                    .bg(rgb(0x476065))
                    .rounded(px(3.))
                    .relative()
                    .child(
                        div()
                            .h_full()
                            .w(relative(m.used as f32 / 100.))
                            .rounded(px(3.))
                            .bg(rgb(if crossed { ACCENT } else { 0x79d5be })),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-2.))
                            .left(relative(quota.limit as f32 / 100.))
                            .h(px(10.))
                            .w(px(2.))
                            .bg(rgb(WHITE)),
                    );
                pane = pane.child(
                    col()
                        .gap(px(4.))
                        .child(
                            row()
                                .justify_between()
                                .child(label(name.to_owned(), 14., NAV_TEXT))
                                .child(bold(
                                    format!("{}%", m.used),
                                    14.,
                                    if crossed { ACCENT } else { WHITE },
                                )),
                        )
                        .child(meter)
                        .child(label(end, 12., NAV_DIM)),
                );
            }
            pane = pane.child(label(
                if busy {
                    "Checking usage…".into()
                } else {
                    format!("Checked {}", local_time(usage.checked_at))
                },
                12.,
                NAV_DIM,
            ));
        } else {
            pane = pane
                .child(label(
                    format!("Sign in with {sign_in} in Terminal to check usage."),
                    13.,
                    NAV_TEXT,
                ))
                .child(
                    button(measure, format!("Check {name} usage"), action, cx)
                        .border_color(rgb(0x789491))
                        .text_color(rgb(WHITE))
                        .hover(|s| s.bg(rgb(NAV)))
                        .focus_visible(|s| {
                            s.bg(rgb(NAV))
                                .border_color(rgb(ACCENT))
                                .text_color(rgb(WHITE))
                        })
                        .disabled(busy)
                        .child(if busy { "Checking…" } else { "Check usage" }),
                );
        }
        if let Some(Measurement::Failed(error)) = current {
            pane = pane.child(label(error.clone(), 13., ACCENT));
        } else if let Some(reason) = &quota.blocker {
            pane = pane.child(label(reason.clone(), 13., ACCENT));
        }
        pane
    }

    fn navigation(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let items = [
            ("queue", "Queue", QUEUE, Screen::Queue),
            ("activity", "Activity", ACTIVITY, Screen::Activity),
            ("settings", "Settings", SETTINGS, Screen::Settings),
        ];
        let buttons = items.into_iter().map(|(id, name, glyph, screen)| {
            let active = self.screen == screen
                || screen == Screen::Queue
                    && matches!(self.screen, Screen::Detail(_) | Screen::Add);
            if narrow {
                button(id, name, Act::Go(screen), cx)
                    .selected(active)
                    .px(px(9.))
                    .text_color(rgb(if active { ACCENT } else { NAV_TEXT }))
                    .when(active, |s| s.bg(rgb(NAV)))
                    .hover(|s| s.bg(rgb(NAV)))
                    .focus_visible(|s| {
                        s.bg(rgb(NAV))
                            .border_color(rgb(ACCENT))
                            .text_color(rgb(WHITE))
                    })
                    .child(name)
            } else {
                nav(id, name, glyph, active, Act::Go(screen), cx)
            }
        });
        if narrow {
            return row()
                .flex_none()
                .w_full()
                .bg(rgb(RAIL))
                .p(px(10.))
                .gap(px(5.))
                .justify_between()
                .child(mark(26.))
                .children(buttons);
        }
        let top = col()
            .p(px(14.))
            .gap(px(4.))
            .child(
                row()
                    .gap(px(10.))
                    .px(px(9.))
                    .pt(px(10.))
                    .pb(px(24.))
                    .child(mark(30.))
                    .child(bold("Shiftkiln", 21., WHITE)),
            )
            .children(buttons)
            .child(div().h(px(15.)))
            .child(
                row()
                    .justify_between()
                    .pl(px(10.))
                    .child(bold("Repositories", 13., NAV_DIM))
                    .child(
                        button(
                            "connect",
                            "Connect repository",
                            Act::Go(Screen::Repository),
                            cx,
                        )
                        .px(px(9.))
                        .hover(|s| s.bg(rgb(NAV)))
                        .focus_visible(|s| s.bg(rgb(NAV)).border_color(rgb(ACCENT)))
                        .child(icon(ADD, 17., NAV_TEXT)),
                    ),
            )
            .when(self.state.projects.is_empty(), |s| {
                s.child(label("No repositories yet", 13., NAV_DIM).pl(px(10.)))
            })
            .children(self.state.projects.iter().enumerate().map(|(i, p)| {
                button(
                    ("repo", i),
                    format!("New task in {}", p.root.display()),
                    Act::Project(i),
                    cx,
                )
                .justify_start()
                .gap(px(9.))
                .w_full()
                .px(px(10.))
                .hover(|s| s.bg(rgb(NAV)))
                .focus_visible(|s| s.bg(rgb(NAV)).border_color(rgb(ACCENT)))
                .child(icon(FOLDER, 16., NAV_DIM))
                .child(label(p.name(), 14., NAV_TEXT).truncate().flex_1())
            }));
        col().flex_none().w(px(228.)).h_full().bg(rgb(RAIL)).child(
            div().id("rail-scroll").flex_1().overflow_y_scroll().child(
                col().min_h_full().justify_between().child(top).child(
                    col()
                        .child(div().mx(px(20.)).h(px(1.)).bg(rgb(0x3b5053)))
                        .child(self.usage_panel(cx)),
                ),
            ),
        )
    }

    fn control_panel(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let view = self.state.overview(self.online, now());
        let (glyph, fg, bg) = match view.mode {
            Mode::Running | Mode::Ready => (ACTIVITY, TEAL, TINT),
            Mode::Blocked | Mode::Attention => (ALERT, RED, WARN),
            Mode::Paused | Mode::Pausing => (WAIT, AMBER, WARM),
            Mode::Limited | Mode::Scheduled => (CLOCK, AMBER, WARM),
            Mode::Offline => (ALERT, MUTED, PAPER),
            Mode::Idle => (CHECK, TEAL, TINT),
        };
        let status = if self.closing {
            "Finishing current step"
        } else {
            view.mode.label()
        };
        let action = if self.state.paused {
            secondary("pause", "Resume", Act::SetPaused(false), cx)
        } else {
            secondary("pause", "Pause", Act::SetPaused(true), cx)
        };
        let recovery = if !self.online && self.live && self.worker.is_none() && !self.state.paused {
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
                .disabled(self.measuring(p)),
            )
        } else {
            None
        };
        let mut reason = view.reason;
        if let Some(a) = &self.state.active
            && view.mode == Mode::Running
        {
            reason.push_str(&format!(" · {}", duration((now() - a.since).max(0) as u64)));
            if let Some(at) = a.deadline_at {
                reason.push_str(&format!(" · Due {}", local_time(at)));
            }
        }
        if self.closing {
            reason = "The window will close when the worker stops.".into();
        }
        let left = col()
            .flex_1()
            .gap(px(3.))
            .child(bold(status, 18., INK))
            .when(!narrow, |s| s.child(hint(reason.clone())));
        let schedule = self
            .state
            .schedule
            .as_ref()
            .map_or("All hours".into(), Schedule::label);
        block()
            .p(px(if narrow { 14. } else { 20. }))
            .gap(px(13.))
            .child(
                row()
                    .gap(px(12.))
                    .child(
                        row()
                            .justify_center()
                            .size(px(40.))
                            .rounded(px(12.))
                            .bg(rgb(bg))
                            .flex_none()
                            .child(icon(glyph, 21., fg)),
                    )
                    .child(left)
                    .child(action.disabled(self.closing)),
            )
            .when(narrow, |s| s.child(hint(reason)))
            .when_some(recovery, |s, b| s.child(row().child(b)))
            .child(line())
            .child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .justify_between()
                    .child(
                        row()
                            .gap(px(6.))
                            .child(icon(CLOCK, 15., MUTED))
                            .child(small(if narrow {
                                format!(
                                    "{schedule}  ·  New tasks use {}",
                                    self.state.implementer.label()
                                )
                            } else {
                                format!(
                                    "{schedule}  ·  {} implements new tasks  ·  Codex reviews",
                                    self.state.implementer.label()
                                )
                            })),
                    )
                    .child(
                        button(
                            "edit-schedule",
                            "Edit providers, schedule and usage limits",
                            Act::Go(Screen::Settings),
                            cx,
                        )
                        .px(px(6.))
                        .py(px(3.))
                        .min_h(px(28.))
                        .text_size(px(13.))
                        .text_color(rgb(TEAL))
                        .child("Edit settings")
                        .child(icon(NEXT, 13., TEAL)),
                    ),
            )
    }

    fn queue_panel(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let mut body = col().w_full().gap(px(22.));
        if self.state.projects.is_empty() {
            let steps = [
                (
                    "1",
                    "Connect a repository",
                    "Choose a local Git project and tell Shiftkiln how to test it.",
                ),
                (
                    "2",
                    "Describe a task",
                    "Add work here or send it from an agent through the CLI.",
                ),
                (
                    "3",
                    "Resume the queue",
                    "Work runs on a separate branch. Your checks and a read-only Codex review must pass before a local commit.",
                ),
            ];
            return body
                .child(heading("Task queue"))
                .child(
                    block()
                        .p(px(if narrow { 18. } else { 28. }))
                        .gap(px(23.))
                        .child(
                            col()
                                .gap(px(5.))
                                .child(bold("Set up your first project", 21., INK))
                                .child(hint(
                                    "Your working files stay in place. You decide what to merge.",
                                )),
                        )
                        .children(steps.into_iter().map(|(n, title, text)| {
                            row()
                                .items_start()
                                .gap(px(14.))
                                .child(
                                    row()
                                        .size(px(30.))
                                        .flex_none()
                                        .justify_center()
                                        .rounded(px(9.))
                                        .bg(rgb(TINT))
                                        .child(bold(n, 14., TEAL)),
                                )
                                .child(
                                    col()
                                        .flex_1()
                                        .gap(px(4.))
                                        .child(bold(title, 15., INK))
                                        .child(hint(text)),
                                )
                        }))
                        .child(row().child(primary(
                            "first-project",
                            "Connect repository",
                            Act::Go(Screen::Repository),
                            cx,
                        ))),
                )
                .child(self.control_panel(narrow, cx));
        }
        body = body
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(12.))
                    .child(heading("Task queue"))
                    .child(
                        primary("new-task", "New task", Act::Go(Screen::Add), cx)
                            .child(icon(ADD, 17., WHITE)),
                    ),
            )
            .child(self.control_panel(narrow, cx));
        let category = |s: Status| match s {
            Status::Queued => Filter::Current,
            Status::Held => Filter::Held,
            _ => Filter::Finished,
        };
        let tabs = [
            ("current", "Queue", Filter::Current),
            ("held", "Held", Filter::Held),
            ("finished", "Finished", Filter::Finished),
        ];
        let filters =
            row()
                .gap(px(4.))
                .flex_wrap()
                .children(tabs.into_iter().map(|(id, title, filter)| {
                    let count = self
                        .state
                        .tasks
                        .iter()
                        .filter(|t| category(t.status) == filter)
                        .count();
                    let text = format!("{title}  {count}");
                    button(id, text.clone(), Act::Pick(filter), cx)
                        .selected(filter == self.filter)
                        .px(px(if narrow { 9. } else { 13. }))
                        .text_size(px(14.))
                        .text_color(rgb(MUTED))
                        .when(filter == self.filter, |b| {
                            b.bg(rgb(TINT))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEAL))
                        })
                        .child(text)
                }));
        let mut tasks = self
            .state
            .tasks
            .iter()
            .filter(|t| category(t.status) == self.filter)
            .collect::<Vec<_>>();
        if self.filter != Filter::Current {
            tasks.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
        }
        let mut list = block();
        let next = self.state.overview(self.online, now()).task_id;
        for (i, t) in tasks.iter().take(self.per_page).enumerate() {
            let active = self.state.is_active(t.id);
            let blocked = t
                .after
                .filter(|id| self.state.task(*id).is_ok_and(|p| p.status != Status::Done));
            let waiting = self.state.waiting_on(t, now());
            let (state, fg, bg) = match t.status {
                Status::Queued if active => ("Running", TEAL, TINT),
                Status::Queued if blocked.is_some() || waiting.is_some() => {
                    ("Waiting", AMBER, WARM)
                }
                Status::Queued if next == Some(t.id) => ("Next", TEAL, TINT),
                Status::Queued => ("Queued", MUTED, 0xeef1f0),
                Status::Done => ("Done", TEAL, TINT),
                Status::Cancelled => ("Cancelled", MUTED, 0xeef1f0),
                Status::Held if t.blocker.is_some() => ("Needs input", AMBER, WARM),
                Status::Held => ("Held", RED, WARN),
            };
            let detail = if let Some(id) = blocked {
                format!("After #{id}")
            } else if let Some(provider) = waiting {
                format!(
                    "Waiting for {} {}",
                    provider.label(),
                    if t.phase == crate::Phase::Review {
                        "review"
                    } else {
                        "implementation"
                    }
                )
            } else if t.status == Status::Held {
                t.note.lines().next().unwrap_or("Inspect task").to_owned()
            } else if t.status == Status::Done {
                t.commit
                    .as_ref()
                    .map(|s| s.chars().take(8).collect())
                    .unwrap_or_default()
            } else if let Some(provider) = t.provider() {
                format!("{} · {}", provider.label(), t.phase.label())
            } else if active || !t.base.is_empty() {
                t.phase.label().into()
            } else {
                t.implementer.label().to_owned()
            };
            let meta = format!(
                "#{}  ·  {}{}",
                t.id,
                t.project.name(),
                if detail.is_empty() {
                    String::new()
                } else {
                    format!("  ·  {detail}")
                }
            );
            list = list.when(i > 0, |s| s.child(line())).child(
                button(
                    ("task", t.id),
                    format!("#{} {} {state}", t.id, t.title),
                    Act::Go(Screen::Detail(t.id)),
                    cx,
                )
                .w_full()
                .min_h(px(75.))
                .py(px(13.))
                .px(px(if narrow { 12. } else { 19. }))
                .gap(px(13.))
                .justify_start()
                .child(
                    col()
                        .flex_1()
                        .gap(px(4.))
                        .child(bold(t.title.clone(), 15., INK).truncate())
                        .child(small(meta).truncate()),
                )
                .child(tag(state, fg, bg))
                .child(icon(NEXT, 15., MUTED)),
            );
        }
        if tasks.is_empty() {
            let (title, guide) = match self.filter {
                Filter::Current => (
                    "No tasks in the queue",
                    "Choose New task or use shiftkiln add from your terminal.",
                ),
                Filter::Held => (
                    "Nothing on hold",
                    "Tasks that need your input will appear here.",
                ),
                Filter::Finished => (
                    "No finished tasks",
                    "Completed and cancelled tasks will appear here.",
                ),
            };
            list = list.child(
                col()
                    .p(px(28.))
                    .items_center()
                    .gap(px(7.))
                    .child(section(title))
                    .child(hint(guide)),
            );
        }
        body.child(
            col()
                .gap(px(12.))
                .child(filters)
                .child(list)
                .when(tasks.len() > self.per_page, |s| {
                    s.child(secondary("more", "Show more", Act::More, cx))
                }),
        )
    }

    fn activity_summary(&self, narrow: bool) -> Div {
        let stats = self.state.stats(None);
        let metric = |name: &'static str, n: usize| {
            col()
                .gap(px(2.))
                .child(bold(n.to_string(), 22., TEAL))
                .child(small(name))
        };
        let range = match stats.steps {
            1 => "Last step".to_string(),
            n => format!("Last {n} steps"),
        };
        let mut card = block()
            .p(px(if narrow { 15. } else { 20. }))
            .gap(px(13.))
            .child(
                row()
                    .justify_between()
                    .gap(px(10.))
                    .flex_wrap()
                    .child(section(range))
                    .child(small(format!(
                        "{} active",
                        duration(stats.elapsed_ms / 1000)
                    ))),
            )
            .child(
                row()
                    .justify_between()
                    .gap(px(12.))
                    .flex_wrap()
                    .child(metric("Commits", stats.commits))
                    .child(metric("Repairs", stats.revisions))
                    .child(metric("Input requests", stats.needs_input))
                    .when(!narrow, |s| {
                        s.child(metric("Failed checks", stats.failed_checks))
                    }),
            );
        if stats.legacy_steps > 0 {
            card = card.child(small(format!(
                "Older steps with timing only · {}",
                stats.legacy_steps
            )));
        }
        if stats.checks > 0 {
            card = card.child(line()).child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(bold("Checks", 14., INK))
                    .child(hint(format!(
                        "{} run · {} failed · {}",
                        stats.checks,
                        stats.failed_checks,
                        duration(stats.check_ms / 1000)
                    ))),
            );
        }
        for (name, sessions) in [
            ("Claude", stats.providers.claude),
            ("Codex", stats.providers.codex),
        ] {
            if sessions.attempts == 0 {
                continue;
            }
            let reports = match sessions.tokens {
                Some(tokens) => format!(
                    "Tokens · {} in · {} out · {}/{} reported",
                    grouped(tokens.input),
                    grouped(tokens.output),
                    sessions.reports,
                    sessions.attempts
                ),
                None => "Token counts unavailable".to_owned(),
            };
            let detail = match sessions.attempts {
                1 => "1 attempt".to_owned(),
                n => format!("{n} attempts"),
            };
            let heading = row()
                .justify_between()
                .flex_wrap()
                .gap(px(6.))
                .child(bold(name, 14., INK))
                .child(hint(format!(
                    "{detail} · {}",
                    duration(sessions.elapsed_ms / 1000)
                )));
            card = card
                .child(line())
                .child(col().gap(px(3.)).child(heading).child(small(reports)));
        }
        card
    }

    fn activity_panel(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let events = &self.state.events;
        let mut body = col().gap(px(17.)).child(heading("Activity"));
        if events.is_empty() {
            return body.child(
                block()
                    .p(px(24.))
                    .gap(px(8.))
                    .child(section("No steps recorded yet"))
                    .child(hint(
                        "Resume a queued task to see checks, reviews and outcomes.",
                    )),
            );
        }
        body = body
            .child(self.activity_summary(narrow))
            .child(section("Recent steps"));
        let mut list = block();
        for (i, e) in events.iter().rev().take(self.per_page).enumerate() {
            let title = self
                .state
                .task(e.id)
                .map(|t| t.title.as_str())
                .unwrap_or("Task");
            list = list.when(i > 0, |s| s.child(line())).child(
                button(
                    ("event", i),
                    format!("{} for #{} {}", e.phase.label(), e.id, title),
                    Act::Go(Screen::Detail(e.id)),
                    cx,
                )
                .w_full()
                .gap(px(14.))
                .px(px(17.))
                .py(px(15.))
                .child(
                    col()
                        .flex_1()
                        .gap(px(4.))
                        .child(
                            bold(
                                format!("{}  ·  #{}  {}", e.phase.label(), e.id, title),
                                15.,
                                INK,
                            )
                            .truncate(),
                        )
                        .child(hint(e.message.clone()).truncate())
                        .when(narrow, |s| s.child(small(local_time(e.at)))),
                )
                .child(
                    col()
                        .items_end()
                        .gap(px(3.))
                        .child(bold(duration(e.seconds), 14., TEAL))
                        .when(!narrow, |s| s.child(small(local_time(e.at)))),
                ),
            );
        }
        body = body.child(list);
        body.when(events.len() > self.per_page, |s| {
            s.child(secondary("more", "Show more", Act::More, cx))
        })
    }
    fn form_buttons(&self, label: &'static str, cx: &Context<Self>) -> Div {
        row()
            .gap(px(12.))
            .flex_wrap()
            .child(primary("save", label, Act::Save, cx))
            .child(button("back", "Cancel", Act::Home, cx).child("Cancel"))
    }

    fn settings(&self, cx: &Context<Self>) -> Div {
        let option = |id: &'static str, name: &'static str, selected: bool, act: Act| {
            button(id, name, act, cx)
                .selected(selected)
                .when(selected, |b| {
                    b.bg(rgb(TINT))
                        .text_color(rgb(TEAL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(icon(CHECK, 14., TEAL))
                })
                .when(!selected, |b| b.border_color(rgb(FIELD)))
                .child(name)
        };
        let limits = block()
            .p(px(21.))
            .gap(px(13.))
            .child(section("Implementer for new tasks"))
            .child(row().flex_wrap().gap(px(10.))
                .child(option("implement-claude", "Claude Code", self.implementer == Provider::Claude, Act::Implementer(Provider::Claude)))
                .child(option("implement-codex", "Codex", self.implementer == Provider::Codex, Act::Implementer(Provider::Codex))))
            .child(hint("Codex reviews every change. Tasks already queued keep their implementer."))
            .child(line())
            .child(section("Usage limits"))
            .child(row().max_w(px(386.)).items_start().gap(px(14.))
                .child(field("Claude (% used)", &self.form.claude_limit, cx))
                .child(field("Codex (% used)", &self.form.codex_limit, cx)))
            .child(hint("Each provider waits at its limit and checks again after reset. A call in progress can exceed the limit."))
            .child(line())
            .child(section("Daily schedule"))
            .child(row().flex_wrap().gap(px(10.))
                .child(option("always", "All hours", !self.custom, Act::Hours(false)))
                .child(option("hours", "Set hours", self.custom, Act::Hours(true))))
            .when(self.custom, |s| {
                s.child(row().max_w(px(386.)).items_start().gap(px(14.))
                    .child(field("Start time", &self.form.start, cx))
                    .child(field("End time", &self.form.end, cx)))
            })
            .child(hint(if self.custom {
                "Use local 24-hour time. Overnight hours are supported. Keep the app or worker running."
            } else {
                "Keep the app or worker running and your computer awake. Steps in progress can finish after hours."
            }))
            .child(self.form_buttons("Save settings", cx));
        let projects = self.state.projects.iter().map(|p| {
            col()
                .gap(px(3.))
                .child(bold(p.name(), 15., INK))
                .child(small(p.root.display().to_string()))
                .when_some(p.quick.as_ref(), |row, quick| {
                    row.child(small(format!("Quick check · {quick}")))
                })
                .child(small(format!("Check · {}", p.check)))
                .when(p.share_check_hints, |s| {
                    s.child(small("Failure hints are shared with the implementer."))
                })
        });
        let repositories = block()
            .p(px(21.))
            .gap(px(11.))
            .child(section("Repositories"))
            .children(projects)
            .child(row().child(secondary(
                "settings-repo",
                "Connect repository",
                Act::Go(Screen::Repository),
                cx,
            )));
        col()
            .gap(px(20.))
            .child(heading("Settings"))
            .child(limits)
            .child(repositories)
    }

    fn connect(&self, cx: &Context<Self>) -> Div {
        let path = row()
            .items_end()
            .gap(px(12.))
            .child(field("Repository folder", &self.form.path, cx))
            .child(secondary("browse", "Browse…", Act::Browse, cx).min_h(px(44.)));
        let warning = col()
            .gap(px(5.))
            .p(px(14.))
            .bg(rgb(WARM))
            .rounded(px(8.))
            .child(bold("Connect only projects you trust", 14., AMBER))
            .child(label(
                "Checks run on your computer with your permissions and can execute code changed by the agent.",
                14., AMBER,
            ));
        let form = block()
            .p(px(21.))
            .gap(px(14.))
            .child(path)
            .child(hint("Choose a Git checkout with at least one commit. New tasks start from committed files."))
            .child(field("Check command", &self.form.check, cx))
            .child(field("Quick check (optional)", &self.form.quick, cx))
            .child(hint("Enter one command per field. A quick check runs first. For multiple steps, use a script in the repository."))
            .child(row().gap(px(10.)).flex_wrap().child(
                button("share-hints", "Share failure hints with the implementer", Act::ShareHints(!self.share_hints), cx)
                    .selected(self.share_hints)
                    .border_color(rgb(FIELD))
                    .when(self.share_hints, |s| s.bg(rgb(TINT)).child(icon(CHECK, 14., TEAL)))
                    .child(if self.share_hints { "Failure hints on" } else { "Failure hints off" })
            ).child(small("Optional · Check logs stay local.")))
            .when(self.share_hints, |s| s.child(hint("A failing check may send up to 1 KiB from SHIFTKILN_HINT_FILE to the implementer. Keep secrets out of this file.")))
            .child(warning)
            .child(self.form_buttons("Connect repository", cx));
        col()
            .gap(px(20.))
            .child(heading("Connect repository"))
            .child(form)
    }

    fn add(&self, cx: &Context<Self>) -> Div {
        let choices = self.state.projects.iter().enumerate().map(|(i, p)| {
            let selected = self.project.as_ref() == Some(&p.root);
            button(
                ("select", i),
                format!("Select {}", p.root.display()),
                Act::Project(i),
                cx,
            )
            .selected(selected)
            .max_w_full()
            .when(selected, |b| b.bg(rgb(TINT)).child(icon(CHECK, 15., TEAL)))
            .when(!selected, |b| b.border_color(rgb(FIELD)))
            .child(bold(p.name(), 14., if selected { TEAL } else { INK }).truncate())
        });
        let form = block()
            .p(px(21.))
            .gap(px(13.))
            .child(row().gap(px(10.)).flex_wrap().child(bold("Repository", 14., INK)).children(choices))
            .when_some(self.project.as_ref(), |s, root| s.child(small(root.display().to_string())))
            .child(field("Task title", &self.form.title, cx))
            .child(area("Task context (optional)", &self.form.instructions, cx))
            .child(area("Acceptance criteria (optional)", &self.form.acceptance, cx))
            .when(!self.state.tasks.is_empty(), |s| {
                s.child(field("Build on task (optional)", &self.form.after, cx))
                    .child(small("Enter an earlier task number to start from its approved commit."))
            })
            .child(hint(match self.implementer {
                Provider::Claude => "Claude implements and Codex reviews. Task and project context may be sent to Anthropic and OpenAI.",
                Provider::Codex => "Codex implements and reviews in separate sessions. Task and project context may be sent to OpenAI.",
            }))
            .child(self.form_buttons("Add to queue", cx));
        let selected = self.state.implementer;
        col().gap(px(20.)).child(heading("New task"))
            .when(self.implementer != selected, |s| {
                let adopt = format!("Use {} for this draft", selected.label());
                s.child(col().p(px(15.)).gap(px(9.)).bg(rgb(WARM)).rounded(px(9.))
                    .child(label(format!("This draft uses {}. New tasks now use {}. Confirm the change before submitting.", self.implementer.label(), selected.label()),14.,AMBER))
                    .child(row().child(button("adopt-implementer", adopt.clone(), Act::Implementer(selected), cx)
                        .bg(rgb(WHITE)).border_color(rgb(FIELD)).child(adopt))))
            })
            .child(form)
    }

    fn detail(&self, id: u64, cx: &Context<Self>) -> Div {
        let Ok(t) = self.state.task(id) else {
            return hint("This task is unavailable. Return to the queue.");
        };
        let active = self.state.is_active(id);
        let mut body = col()
            .gap(px(16.))
            .child(
                row().child(
                    button("back", "Back to queue", Act::Home, cx)
                        .px(px(3.))
                        .child(icon(BACK, 15., TEAL))
                        .child("Back to queue"),
                ),
            )
            .child(small(format!(
                "{}  ·  Task #{}  ·  {}",
                t.project.name(),
                id,
                t.status_label(active)
            )))
            .child(heading(t.title.clone()))
            .child(hint(format!(
                "{} implements  ·  Codex reviews",
                t.implementer.label()
            )));
        let mut main = block().p(px(20.)).gap(px(13.));
        if t.prompt != t.title {
            main = main.child(hint(t.prompt.clone()));
        }
        if let Some(text) = &t.acceptance {
            main = main
                .child(bold("Acceptance criteria", 14., INK))
                .child(hint(text.clone()));
        }
        if !t.guidance.is_empty() {
            main = main.child(bold("Your clarification", 14., INK));
            if let Some(question) = &t.previous_question {
                main = main.child(hint(question.clone()));
            }
            main = main.child(label(t.guidance.clone(), 14., INK));
        }
        if active && let Some(at) = self.state.active.as_ref().and_then(|a| a.deadline_at) {
            main = main.child(small(format!("Session deadline · {}", local_time(at))));
        }
        if let Some(parent) = t.after {
            main = main.child(
                row().child(
                    secondary(
                        "parent",
                        "View prerequisite",
                        Act::Go(Screen::Detail(parent)),
                        cx,
                    )
                    .child(format!("#{parent}")),
                ),
            )
        }
        if let Some(blocker) = &t.blocker {
            main = main.child(
                col()
                    .gap(px(5.))
                    .p(px(13.))
                    .bg(rgb(WARM))
                    .rounded(px(8.))
                    .child(bold(
                        format!("{} needs input", blocker.provider.label()),
                        14.,
                        AMBER,
                    ))
                    .child(label(blocker.reason.clone(), 14., AMBER)),
            );
        } else if !t.note.is_empty() {
            main = main.child(label(
                t.note.clone(),
                14.,
                if t.status == Status::Held { RED } else { INK },
            ));
        }
        if !t.base.is_empty() {
            main = main
                .child(
                    row()
                        .gap(px(8.))
                        .child(icon(BRANCH, 17., MUTED))
                        .child(bold(t.branch(), 14., INK)),
                )
                .when_some(t.commit.as_ref(), |p, sha| p.child(small(sha.clone())))
                .child(
                    row()
                        .gap(px(9.))
                        .flex_wrap()
                        .child(secondary("copy", "Copy branch", Act::Copy(id), cx))
                        .child(secondary("files", "Show files", Act::Reveal(id, false), cx))
                        .when(self.store.logs(id).exists(), |r| {
                            r.child(secondary("logs", "Check logs", Act::Reveal(id, true), cx))
                        }),
                );
        }
        if t.status == Status::Held && !t.local_failure.is_empty() {
            main = main
                .child(bold("Local check output", 14., INK))
                .child(small(t.local_failure.clone()));
        }
        if t.status == Status::Held {
            let title = if t.blocker.is_some() {
                "Your answer"
            } else {
                "Retry note (optional)"
            };
            let guide =
                "A note restarts implementation and checks. Leave blank to retry just this step.";
            main = main
                .child(line())
                .child(field(title, &self.form.retry, cx))
                .child(hint(guide));
        }
        if !active && matches!(t.status, Status::Queued | Status::Held) {
            if self.confirming == Some(id) {
                main = main
                    .child(bold(
                        format!("Cancel task #{id}? Its files stay on disk."),
                        14.,
                        RED,
                    ))
                    .child(
                        row()
                            .flex_wrap()
                            .gap(px(12.))
                            .child(secondary("keep", "Keep task", Act::Keep, cx))
                            .child(
                                button("confirm", "Confirm cancellation", Act::Confirm(id), cx)
                                    .bg(rgb(WARN))
                                    .text_color(rgb(RED))
                                    .child("Confirm cancellation"),
                            ),
                    );
            } else {
                main = main.child(
                    row()
                        .flex_wrap()
                        .gap(px(10.))
                        .when(t.status == Status::Held, |r| {
                            r.child(primary("retry", "Retry task", Act::Retry(id), cx))
                        })
                        .child(
                            button("cancel", "Cancel task", Act::Cancel(id), cx)
                                .text_color(rgb(RED))
                                .child("Cancel task"),
                        ),
                );
            }
        }
        body = body.child(main);
        for (title, text) in [("Implementation", &t.implementation), ("Review", &t.review)] {
            if !text.is_empty() {
                body = body.child(
                    block()
                        .p(px(20.))
                        .gap(px(9.))
                        .child(section(title))
                        .child(hint(text.clone())),
                )
            }
        }
        let mut steps = block()
            .p(px(20.))
            .gap(px(10.))
            .child(section("Run history"))
            .child(hint(format!("Check command · {}", t.project.check)))
            .when(t.project.share_check_hints, |s| {
                s.child(small(
                    "The implementer can receive failure hints from this check.",
                ))
            });
        for e in self.state.events.iter().rev().filter(|e| e.id == id) {
            steps = steps
                .child(line())
                .child(
                    row()
                        .flex_wrap()
                        .justify_between()
                        .gap(px(8.))
                        .child(bold(e.phase.label(), 14., INK))
                        .child(small(format!(
                            "{}  ·  {}",
                            local_time(e.at),
                            duration(e.seconds)
                        ))),
                )
                .child(hint(e.message.clone()));
        }
        body.child(steps)
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.closing {
            let detail = self
                .state
                .active
                .as_ref()
                .map(|a| {
                    let title = if a.probing {
                        "Usage check"
                    } else {
                        a.phase.label()
                    };
                    format!(
                        "{} · Task #{} · {}",
                        title,
                        a.id,
                        duration((now() - a.since).max(0) as u64)
                    )
                })
                .unwrap_or_else(|| "Saving queue state…".into());
            return col()
                .size_full()
                .bg(rgb(PAPER))
                .items_center()
                .justify_center()
                .gap(px(12.))
                .p(px(25.))
                .child(section("Finishing the current step"))
                .child(hint(detail))
                .child(hint(
                    "Shiftkiln will close automatically. No new steps will start.",
                ))
                .into_any_element();
        }
        let width = f32::from(w.viewport_size().width);
        let collapsed = width < 765.;
        let narrow = width < 588.;
        let content = match self.screen {
            Screen::Queue => self.queue_panel(narrow, cx),
            Screen::Settings => self.settings(cx),
            Screen::Activity => self.activity_panel(narrow, cx),
            Screen::Repository => self.connect(cx),
            Screen::Add => self.add(cx),
            Screen::Detail(id) => self.detail(id, cx),
        };
        let flash = if self.screen == Screen::Add && self.implementer != self.state.implementer {
            // The draft has a dedicated prompt to confirm the new recipient.
            None
        } else {
            self.error.as_ref().or(self.notice.as_ref())
        };
        let pad = if narrow {
            16.
        } else if width < 906. {
            25.
        } else {
            36.
        };
        let page = col()
            .w_full()
            .max_w(px(920.))
            .gap(px(18.))
            .p(px(pad))
            .when_some(flash, |s, text| {
                let (color, bg) = if self.error.is_some() {
                    (RED, WARN)
                } else {
                    (TEAL, TINT)
                };
                s.child(
                    row()
                        .gap(px(8.))
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(9.))
                        .bg(rgb(bg))
                        .child(label(text.to_owned(), 14., color).flex_1())
                        .child(button("dismiss", "Dismiss", Act::Dismiss, cx).child("Dismiss")),
                )
            })
            .child(content)
            .when(collapsed, |s| {
                s.child(self.usage_panel(cx).rounded(px(12.)))
            });
        let body = div()
            .relative()
            .min_h_0()
            .min_w_0()
            .flex_1()
            .child(
                div()
                    .id("main")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(col().w_full().items_center().child(page)),
            )
            .child(Scrollbar::vertical(&self.scroll));
        div()
            .id("app")
            .size_full()
            .flex()
            .when(collapsed, |s| s.flex_col())
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            .font_family(".SystemUIFont")
            .text_size(px(15.))
            .line_height(px(21.))
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Hide, _, cx| cx.hide()))
            .on_action(cx.listener(|p, _: &Quit, w, cx| {
                if p.close(cx) {
                    w.remove_window()
                }
            }))
            .on_action(cx.listener(|p, _: &Close, w, cx| {
                if p.close(cx) {
                    w.remove_window()
                }
            }))
            .on_action(cx.listener(|p, _: &Back, w, cx| p.act(Act::Home, w, cx)))
            .on_action(cx.listener(|p, _: &NewTask, w, cx| p.act(Act::Go(Screen::Add), w, cx)))
            .on_action(
                cx.listener(|p, _: &Settings, w, cx| p.act(Act::Go(Screen::Settings), w, cx)),
            )
            .on_action(cx.listener(|p, _: &Queue, w, cx| p.act(Act::Go(Screen::Queue), w, cx)))
            .on_action(
                cx.listener(|p, _: &Activity, w, cx| p.act(Act::Go(Screen::Activity), w, cx)),
            )
            .on_action(cx.listener(|p, _: &Submit, w, cx| p.act(Act::Save, w, cx)))
            .on_action(cx.listener(|p, _: &Refresh, w, cx| p.act(Act::Refresh(None), w, cx)))
            .child(self.navigation(collapsed, cx))
            .child(body)
            .into_any_element()
    }
}
