use super::*;
use crate::Task;
use gpui::{Div, KeyDownEvent, Role};
use gpui_base::{ScrollBounce, Scrollbar, TestSupportExt as _};

pub(super) fn grouped(n: u64) -> String {
    let mut text = n.to_string();
    let mut i = text.len();
    while i > 3 {
        i -= 3;
        text.insert(i, ',');
    }
    text
}

pub(super) fn duration(s: u64) -> String {
    match s {
        0 => "<1s".into(),
        1..60 => format!("{s}s"),
        60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, (s % 3600) / 60),
    }
}

fn scrollable(id: &'static str, handle: &ScrollHandle, content: Div) -> Div {
    let viewport = div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .track_scroll(handle)
        .child(col().w_full().items_center().child(content))
        .test_support();
    div()
        .relative()
        .min_h_0()
        .min_w_0()
        .flex_1()
        .child(ScrollBounce::new(format!("{id}-scroll"), handle, viewport).enabled(false))
        .child(Scrollbar::vertical(handle))
}

fn category(status: Status) -> Filter {
    match status {
        Status::Queued => Filter::Current,
        Status::Held => Filter::Decisions,
        _ => Filter::Finished,
    }
}

pub(super) fn form_width(screen: Screen, width: f32) -> f32 {
    width.min(if matches!(screen, Screen::Settings | Screen::Add) {
        1100.
    } else {
        838.
    })
}

pub(super) fn page_pad(width: f32) -> f32 {
    if width < 320. {
        8.
    } else if width < 530. {
        12.
    } else if width < 920. {
        16.
    } else {
        24.
    }
}

impl Panel {
    fn navigation(&self, width: f32, short: bool, cx: &Context<Self>) -> Div {
        use super::brick::{Finish, key};
        let compact = width < 650.;
        let screen = match self.screen {
            Screen::Detail(_) | Screen::Feedback | Screen::Launcher => self.origin(),
            Screen::Repository | Screen::Factory | Screen::Memory => Screen::Settings,
            Screen::Add | Screen::Foreman => Screen::Queue,
            s => s,
        };
        let choices = [
            ("queue", "Queue", QUEUE, Screen::Queue),
            ("activity", "Activity", ACTIVITY, Screen::Activity),
            ("settings", "Settings", SETTINGS, Screen::Settings),
        ];
        let pad = page_pad(width);
        let tabs = row()
            .gap(px(6.))
            .when(compact, |s| s.w_full().px(px(pad)))
            .when(!compact, |s| s.w(px(372.)))
            .children(choices.into_iter().map(|(id, title, path, target)| {
                nav(
                    id,
                    title,
                    path,
                    screen == target,
                    compact,
                    Act::Go(target),
                    cx,
                )
                .min_h(px(if short {
                    38.
                } else if compact {
                    44.
                } else {
                    48.
                }))
            }));
        let show_toggle = !self.state.projects.is_empty() || !self.state.paused;
        let mode = self.state.overview(self.online, now()).mode;
        let mark = row()
            .gap(px(8.))
            .min_w_0()
            .child(print::mark(if short { 28. } else { 32. }))
            .child(
                col()
                    .child(
                        display_title("Shiftkiln", if compact { 17. } else { 19. }, PAPER)
                            .line_height(px(if short { 19. } else { 21. })),
                    )
                    .when(!short || compact, |s| {
                        s.child(
                            row()
                                .gap(px(6.))
                                .child(div().flex_none().size(px(6.)).rounded(px(1.5)).bg(rgb(
                                    if matches!(mode, Mode::Running | Mode::Ready) {
                                        MINT
                                    } else {
                                        ACCENT
                                    },
                                )))
                                .child(
                                    label(
                                        match (compact, mode) {
                                            (true, Mode::Paused) => "Queue paused",
                                            (true, Mode::Attention) => "Needs attention",
                                            _ => mode.label(),
                                        },
                                        12.,
                                        MIST,
                                    )
                                    .line_height(px(16.)),
                                ),
                        )
                    }),
            );
        let name = if self.state.paused { "Resume" } else { "Pause" };
        let toggle = key(
            button(
                "pause",
                format!("{name} the queue"),
                Act::SetPaused(!self.state.paused),
                cx,
            ),
            if self.state.paused {
                Finish::Honey
            } else {
                Finish::Clay
            },
            short,
        )
        .aria_keyshortcuts("Meta+Shift+P")
        .gap(px(6.))
        .px(px(16.))
        .text_size(px(14.))
        .when(!compact, |s| {
            s.child(icon(if self.state.paused { PLAY } else { WAIT }, 15., INK))
        })
        .child(name);
        if compact {
            col()
                .w_full()
                .flex_none()
                .pt(px(if short { 6. } else { 12. }))
                .gap(px(if short { 6. } else { 12. }))
                .child(
                    row()
                        .px(px(pad))
                        .justify_between()
                        .child(mark)
                        .when(show_toggle, |s| s.child(toggle)),
                )
                .child(tabs)
        } else {
            row()
                .w_full()
                .flex_none()
                .items_end()
                .pt(px(if short { 8. } else { 14. }))
                .px(px(pad))
                .child(row().flex_1().pb(px(9.)).child(mark))
                .child(tabs)
                .child(
                    row()
                        .flex_1()
                        .justify_end()
                        .pb(px(9.))
                        .when(show_toggle, |s| s.child(toggle)),
                )
        }
    }

    fn welcome(&self, width: f32, cx: &Context<Self>) -> Div {
        let narrow = width < 680.;
        let title = if self.state.paused {
            "Start your first shift"
        } else {
            "Connect your first project"
        };
        let description = "Choose a Git repository you trust. You’ll set the check command before adding your first task.";
        let intro = col()
            .flex_1()
            .gap(px(12.))
            .child(display_title(title, if narrow { 27. } else { 35. }, WHITE))
            .child(label(description, 15., MIST).max_w(px(450.)))
            .child(
                row().pt(px(5.)).child(
                    super::brick::key(
                        button(
                            "first-project",
                            "Connect repository",
                            Act::Go(Screen::Repository),
                            cx,
                        ),
                        super::brick::Finish::Honey,
                        false,
                    )
                    .px(px(16.))
                    .child(icon(FOLDER, 17., INK))
                    .child("Connect repository"),
                ),
            );
        let hero = if narrow {
            col()
                .items_center()
                .p(px(21.))
                .gap(px(8.))
                .child(print::workshop(width.min(280.) * 0.74, Mode::Idle))
                .child(intro)
        } else {
            row()
                .gap(px(15.))
                .p(px(32.))
                .child(intro)
                .child(print::workshop((width * 0.46).min(475.), Mode::Idle))
        };
        let steps = [
            (
                "01",
                "Connect a repository",
                "Choose the commands Shiftkiln can run locally.",
            ),
            (
                "02",
                "Describe the work",
                "Add a task here or use shiftkiln add in Terminal.",
            ),
            (
                "03",
                if self.state.paused {
                    "Resume when ready"
                } else {
                    "Review the result"
                },
                "Shiftkiln checks and reviews edits before committing locally. You choose what to merge.",
            ),
        ];
        let journey = if narrow { col() } else { row().items_start() }
            .gap(px(if narrow { 16. } else { 28. }))
            .children(steps.into_iter().map(|(n, title, text)| {
                row()
                    .items_start()
                    .gap(px(11.))
                    .when(!narrow, |s| s.flex_1())
                    .child(
                        div()
                            .flex_none()
                            .relative()
                            .mt(px(5.))
                            .w(px(34.))
                            .h(px(30.))
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgb(match n {
                                "01" => BLUE,
                                "02" => RUST,
                                _ => TEAL,
                            }))
                            .shadow(lip(BLUE_EDGE, 3.))
                            .child(eyebrow(n, WHITE)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(px(4.))
                            .child(bold(title, 16., INK))
                            .child(hint(text)),
                    )
            }));
        col()
            .gap(px(if narrow { 18. } else { 30. }))
            .child(
                hero.rounded(px(10.))
                    .bg(rgb(NIGHT))
                    .shadow(lip(super::brick::EDGE, 4.)),
            )
            .child(journey)
            .child(
                col()
                    .gap(px(7.))
                    .child(section("Provider usage"))
                    .child(self.usage_bar(width, cx).rounded_t(px(10.)).border_t_1()),
            )
    }

    fn filters(&self, width: f32, cx: &Context<Self>) -> Div {
        use super::brick::{Finish, key};
        let compact = width < 465.;
        let items = [
            ("current", "Queue", Filter::Current),
            ("held", "Needs you", Filter::Decisions),
            ("finished", "Finished", Filter::Finished),
        ];
        // Reserve space for multi-digit counts before shortening the action.
        let items = items.map(|(id, title, filter)| {
            let count = if filter == Filter::Decisions {
                self.inbox.count()
            } else {
                self.state
                    .tasks
                    .iter()
                    .filter(|t| category(t.status) == filter)
                    .count()
            };
            (id, title, filter, count)
        });
        let extra_digits: usize = items
            .iter()
            .map(|(_, _, _, n)| n.to_string().len() - 1)
            .sum();
        let room = width - 29. - 8. * extra_digits as f32;
        let tight = room < 305.;
        let stacked = room < 264.;
        let height = if stacked {
            52.
        } else if compact {
            36.
        } else {
            42.
        };
        let abbreviated = room < 328.;
        let tabs = row()
            .flex_wrap()
            .gap(px(if room < 272. && !stacked { 5. } else { 6. }))
            .children(items.into_iter().map(|(id, title, filter, count)| {
                let active = self.filter == filter;
                let finish = if active {
                    Finish::Active
                } else {
                    Finish::Cream
                };
                key(
                    button(id, format!("{title}, {count} tasks"), Act::Pick(filter), cx),
                    finish,
                    true,
                )
                .selected(active)
                .aria_toggled(active.into())
                .px(px(if room < 272. {
                    8.
                } else if tight {
                    9.
                } else if compact {
                    11.
                } else {
                    14.
                }))
                .min_h(px(height))
                .gap(px(if room < 272. {
                    3.
                } else if tight {
                    4.
                } else {
                    5.
                }))
                .when(stacked, |s| s.flex_col().gap_0().px(px(12.)))
                .child(bold(
                    title,
                    if compact { 12. } else { 14. },
                    finish.colors()[4],
                ))
                .child(mono(
                    count.to_string(),
                    if active {
                        PAPER
                    } else if filter == Filter::Decisions && count > 0 {
                        AMBER
                    } else {
                        MUTED
                    },
                ))
            }));
        let copy = if abbreviated { "New" } else { "New task" };
        let add = key(
            button("new-task", "New task", Act::Go(Screen::Add), cx),
            Finish::Sage,
            compact,
        )
        .min_h(px(height))
        .aria_keyshortcuts("Meta+N")
        .gap(px(4.))
        .px(px(if tight {
            9.
        } else if compact {
            11.
        } else {
            16.
        }))
        .text_size(px(if compact { 13. } else { 14. }))
        .when(room >= 420., |s| s.child(icon(ADD, 14., WHITE)))
        .child(copy);
        row()
            .w_full()
            .flex_wrap()
            .gap(px(if abbreviated { 6. } else { 10. }))
            .justify_between()
            .child(tabs)
            .child(add)
    }

    // Keep names stable across filters and show only the parents needed
    // to distinguish this checkout from other registered projects.
    pub(super) fn queue_project(&self, task: &Task) -> String {
        let root = &task.project.root;
        for parent in root.ancestors().skip(1) {
            let suffix = root.strip_prefix(parent).unwrap();
            if !self
                .state
                .projects
                .iter()
                .any(|other| other.root != *root && other.root.ends_with(suffix))
            {
                return suffix.display().to_string();
            }
        }
        root.display().to_string()
    }

    // One shortcut, including when the queue is paused. Prefer a question
    // with a direct answer, then the most recently held step.
    fn attention_task(&self) -> Option<&Task> {
        self.state
            .tasks
            .iter()
            .filter(|t| t.status == Status::Held)
            .max_by_key(|t| (t.needs_input(), t.updated_at))
    }

    fn attention(&self, width: f32, cx: &Context<Self>) -> Option<gpui_base::Button> {
        let t = self.attention_task()?;
        let compact = width < 640.;
        let (id, name, reason, action, symbol) =
            if let Some(b) = t.blocker.as_ref().filter(|_| t.needs_input()) {
                (
                    "question",
                    format!("{} asks  ·  #{}", b.provider.label(), t.id),
                    b.message(),
                    "Answer",
                    ANSWER,
                )
            } else if t.can_check_edits() {
                (
                    "attention",
                    format!("Awaiting checks  ·  #{}", t.id),
                    "Shiftkiln can test the edits.",
                    "Inspect",
                    ALERT,
                )
            } else {
                (
                    "attention",
                    format!("{} held  ·  #{}", t.phase.step_label(), t.id),
                    t.blocker
                        .as_ref()
                        .map_or(t.note.as_str(), |b| b.message())
                        .lines()
                        .next()
                        .filter(|l| !l.is_empty())
                        .unwrap_or(&t.title),
                    "Inspect",
                    ALERT,
                )
            };
        let name = if self.state.projects.len() > 1 {
            format!("{name}  ·  {}", self.queue_project(t))
        } else {
            name
        };
        let reason = replies::preview(reason);
        let summary = bold(reason.clone(), 14., INK).truncate();
        let link = row()
            .gap(px(6.))
            .flex_none()
            .child(bold(action, 14., AMBER))
            .child(icon(ARROW, 16., AMBER));
        let copy = if compact {
            col()
                .gap(px(3.))
                .child(
                    row()
                        .justify_between()
                        .gap(px(6.))
                        .child(bold(name.clone(), 13., AMBER).truncate())
                        .child(link),
                )
                .child(summary)
        } else {
            row()
                .gap(px(15.))
                .child(icon(symbol, 20., AMBER))
                .child(
                    bold(name.clone(), 14., AMBER)
                        .max_w(px(width * 0.4))
                        .truncate(),
                )
                .child(summary.flex_1())
                .child(link)
        };
        Some(
            button(
                id,
                format!("{name}. {reason} {action} task #{}", t.id),
                Act::Inspect(t.id, 0),
                cx,
            )
            .track_focus(&self.list_focus[0])
            .when(self.screen == Screen::Detail(t.id), |s| {
                s.anchor_scroll(self.reveal.clone())
            })
            .selected(self.screen == Screen::Detail(t.id))
            .aria_expanded(self.screen == Screen::Detail(t.id))
            .w_full()
            .px(px(if compact { 9. } else { 15. }))
            .py(px(if compact { 8. } else { 12. }))
            .bg(rgb(WARM))
            .hover(|s| s.bg(rgb(0xffddb7)))
            .child(copy.flex_1()),
        )
    }

    fn wait_reason(&self, task: &Task, at: i64) -> Option<String> {
        if self.state.is_active(task.id) {
            return None;
        }
        if let Some((parent, reason)) = self.state.dependency_wait(task) {
            return Some(match reason {
                "approval" => format!("Approve #{parent}"),
                "integration" => "Combine branches".into(),
                _ if self
                    .state
                    .task(parent)
                    .is_ok_and(|t| t.status == Status::Held) =>
                {
                    format!("After #{parent} (held)")
                }
                _ => format!("After #{parent}"),
            });
        }
        let provider = self.state.waiting_on(task, at)?;
        let quota = self.state.quota(provider);
        let name = provider.label();
        Some(if quota.blocker.is_some() {
            format!("Retry {name} usage")
        } else if quota.recheck.as_ref().is_some_and(|r| r.at > at) {
            format!("Awaiting {name} usage")
        } else if quota
            .usage
            .as_ref()
            .is_some_and(|u| u.wait_until(quota.limit, at).is_err())
        {
            format!("Check {name} usage")
        } else {
            format!("{name} usage limit")
        })
    }

    fn filtered_tasks(&self) -> Vec<&Task> {
        if self.filter == Filter::Decisions {
            return self
                .inbox
                .visible()
                .filter_map(|d| self.state.task(d.id).ok())
                .collect();
        }
        let mut tasks = self
            .state
            .tasks
            .iter()
            .filter(|t| category(t.status) == self.filter)
            .collect::<Vec<_>>();
        if self.filter == Filter::Finished {
            tasks.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
        }
        tasks
    }

    fn task_list(&self, width: f32, cx: &Context<Self>) -> Div {
        let decisions = self.filter == Filter::Decisions;
        let tasks = self.filtered_tasks();
        let mut list = col().w_full();
        if decisions {
            let later = self.inbox.rows.len() - self.inbox.count();
            if later > 0 {
                let caption = format!(
                    "{} {later} in main or deferred",
                    if self.inbox.later { "Hide" } else { "Show" }
                );
                list = list.child(
                    row().pb(px(7.)).child(
                        button("toggle-later", caption.clone(), Act::ToggleLater, cx)
                            .aria_expanded(self.inbox.later)
                            .text_color(rgb(TEAL))
                            .child(caption),
                    ),
                );
            }
        }
        let attention = if self.filter == Filter::Current {
            self.attention(width, cx)
        } else {
            None
        };
        let offset = usize::from(attention.is_some());
        let at = now();
        // Jump within the loaded page without sorting by a changing quota.
        let mut jump = None;
        if width < 465.
            && self.screen == Screen::Queue
            && self.filter == Filter::Current
            && !tasks.is_empty()
        {
            let (index, caption) = tasks
                .iter()
                .take(self.per_page)
                .enumerate()
                .find_map(|(i, task)| {
                    self.wait_reason(task, at)
                        .map(|why| (i, format!("#{} waiting · {why}", task.id)))
                })
                .unwrap_or_else(|| (0, "Show tasks".into()));
            let anchor = gpui::ScrollAnchor::for_handle(self.scroll.clone());
            jump = Some((index, anchor.clone()));
            let focus = self.list_focus[index + offset].clone();
            list = list
                .child(
                    gpui_base::Button::new("show-queue-row")
                        .accessibility_label(format!(
                            "{caption}. Jump to task #{}",
                            tasks[index].id
                        ))
                        .flex()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .min_h(px(32.))
                        .cursor_pointer()
                        .px(px(9.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(LINE))
                        .bg(rgb(WHITE))
                        .hover(|s| s.bg(rgb(TINT)))
                        .focus_visible(|s| s.border_color(rgb(FOCUS)))
                        .child(bold(caption, 13., TEAL).truncate())
                        .child(bold("↓", 15., TEAL))
                        .on_click(move |_, w, cx| {
                            w.focus(&focus, cx);
                            anchor.scroll_to(w, cx);
                        }),
                )
                .child(div().h(px(6.)));
        }
        if let Some(q) = attention {
            list = list.child(q).child(div().h(px(8.)));
        }
        let view = self.state.overview(self.online, at);
        let compact = width < 800.;
        for (i, t) in tasks.iter().take(self.per_page).enumerate() {
            let active = self.state.is_active(t.id) && self.online;
            let waiting = self.wait_reason(t, at);
            let delayed = waiting.is_some();
            let (status, ink) = match t.status {
                Status::Queued if active => ("Running", RUST),
                Status::Queued if self.state.is_active(t.id) => ("Stopped", RED),
                Status::Queued if delayed => ("Waiting", AMBER),
                Status::Queued if view.mode == Mode::Ready && view.task_id == Some(t.id) => {
                    ("Ready", TEAL)
                }
                Status::Queued => ("Queued", MUTED),
                Status::Done if t.commit.is_some() => (
                    t.human.status().label(),
                    if t.human.draft.is_some() { AMBER } else { TEAL },
                ),
                Status::Done => ("Done", TEAL),
                Status::Cancelled => ("Cancelled", MUTED),
                Status::Held if t.blocker.is_some() => (t.status_label(false), AMBER),
                Status::Held => ("Held", RED),
            };
            let decision = decisions
                .then(|| self.inbox.rows.get(i))
                .flatten()
                .filter(|d| d.id == t.id);
            let status = decision.map_or(status, |d| d.action.label());
            let detail = if t.status == Status::Done && t.finished_commit().is_err() {
                "Commit unavailable".into()
            } else if self.inbox.merged(t) {
                if t.human.deferred {
                    "In main · Deferred".into()
                } else {
                    "In local main".into()
                }
            } else if t.human.deferred {
                "Deferred".into()
            } else if let Some(reason) = waiting {
                reason
            } else if t.can_check_edits() {
                "Check existing edits".into()
            } else if t.status == Status::Held {
                replies::preview(t.blocker.as_ref().map_or(t.note.as_str(), |b| b.message()))
            } else if let Some(fix) = t.human.fix_id {
                format!("Fix #{fix}")
            } else if t.status == Status::Done
                && let Some(sha) = &t.commit
            {
                sha.chars().take(8).collect()
            } else if active {
                self.state
                    .active_for(t.id)
                    .map_or("", |a| {
                        if a.probing {
                            "Checking usage"
                        } else {
                            a.phase.step_label()
                        }
                    })
                    .to_owned()
            } else {
                t.implementer.label().to_string()
            };
            let detail = if let Some(d) = decision
                && !d.downstream.is_empty()
            {
                format!("{} downstream · {detail}", d.downstream.len())
            } else {
                detail
            };
            let project = self.queue_project(t);
            let selected = self.screen == Screen::Detail(t.id);
            let id = format!("#{}", t.id);
            let title = bold(t.title.clone(), 15., INK).truncate();
            let secondary = if compact && (active || delayed || decisions) {
                format!("{id}  ·  {detail}  ·  {project}")
            } else if compact {
                format!("{id}  ·  {project}  ·  {detail}")
            } else {
                detail.clone()
            };
            let mut b = button(
                ("task", t.id),
                format!("{id} {}. {status}. {project}. {detail}", t.title),
                Act::Inspect(t.id, i + offset),
                cx,
            )
            .track_focus(&self.list_focus[i + offset])
            .when(selected, |s| s.anchor_scroll(self.reveal.clone()))
            .when_some(
                jump.as_ref().filter(|(index, _)| *index == i),
                |s, (_, anchor)| s.anchor_scroll(Some(anchor.clone())),
            )
            .w_full()
            .justify_start()
            .gap(px(if compact { 9. } else { 15. }))
            .px(px(if compact { 5. } else { 12. }))
            .py(px(11.))
            .selected(selected)
            .aria_expanded(selected)
            .when(selected, |s| s.bg(rgb(TINT)))
            .child(
                div()
                    .flex_none()
                    .w(px(3.))
                    .h(px(if compact { 30. } else { 20. }))
                    .rounded(px(1.5))
                    .when(
                        active || selected || t.status == Status::Held || status == "Ready",
                        |s| s.bg(rgb(ink)),
                    ),
            );
            if compact || t.status == Status::Held || delayed || decisions {
                b = b.child(
                    col().flex_1().gap(px(3.)).child(title).child(
                        small(if compact {
                            secondary
                        } else {
                            format!("{id}  ·  {project}  ·  {secondary}")
                        })
                        .truncate(),
                    ),
                );
            } else {
                b = b
                    .child(mono(id, MUTED).min_w(px(40.)).flex_none())
                    .child(title.flex_1())
                    .child(small(project).w(px(width.min(1200.) * 0.16)).truncate())
                    .child(small(detail).w(px(130.)).truncate());
            }
            list = list.child(line()).child(
                b.child(
                    row()
                        .justify_end()
                        .flex_none()
                        .when(!compact, |s| s.w(px(if decisions { 124. } else { 85. })))
                        .child(bold(status, 13., ink)),
                ),
            );
        }
        if tasks.is_empty() && offset == 0 {
            let waiting = self
                .inbox
                .rows
                .iter()
                .filter(|r| {
                    !r.later
                        && self
                            .state
                            .task(r.id)
                            .is_ok_and(|t| t.status == Status::Done)
                })
                .count();
            if self.filter == Filter::Current && waiting > 0 {
                let label = if waiting == 1 {
                    "1 result ready to review".to_string()
                } else {
                    format!("{waiting} results ready to review")
                };
                return list
                    .child(line())
                    .child(
                        row()
                            .flex_wrap()
                            .gap(px(10.))
                            .py(px(16.))
                            .justify_between()
                            .child(section(label))
                            .child(secondary(
                                "see-finished",
                                "Review results",
                                Act::Pick(Filter::Decisions),
                                cx,
                            )),
                    )
                    .child(line());
            }
            let (title, guide) = match self.filter {
                Filter::Current => (
                    "No tasks queued",
                    "Choose New task or run shiftkiln add in Terminal.",
                ),
                Filter::Decisions => (
                    "Nothing needs your attention",
                    "Questions, reviews and integrations appear here.",
                ),
                Filter::Finished => (
                    "No finished tasks",
                    "Completed and cancelled tasks will appear here.",
                ),
            };
            list = list.child(line()).child(
                col()
                    .py(px(26.))
                    .gap(px(6.))
                    .items_center()
                    .child(section(title))
                    .child(hint(guide)),
            );
        }
        list.child(line()).when(tasks.len() > self.per_page, |s| {
            s.child(
                row()
                    .pt(px(9.))
                    .child(secondary("more", "Show more", Act::More, cx)),
            )
        })
    }

    fn queue_panel(&self, width: f32, split: bool, cx: &Context<Self>) -> Div {
        if self.state.projects.is_empty() {
            return self.welcome(width, cx);
        }
        col()
            .gap(px(if width < 465. { 9. } else { 14. }))
            .when(!split, |s| {
                s.child(
                    self.shift(width, cx)
                        .mb(px(if width < 465. { 3. } else { 8. })),
                )
            })
            .child(self.filters(width, cx))
            .child(self.task_list(width, cx))
    }

    pub(super) fn flash(&self, cx: &Context<Self>) -> Option<Div> {
        if self.screen == Screen::Add && self.changed_agents() {
            return None;
        }
        let text = self.error.as_ref().or(self.notice.as_ref())?;
        let reload = self.screen == Screen::Settings
            && self.error.is_some()
            && self.settings_start != self.state.preferences();
        let (ink, bg, role) = if self.error.is_some() {
            (RED, WARN, Role::Alert)
        } else {
            (TEAL, TINT, Role::Status)
        };
        Some(
            row()
                .px(px(12.))
                .py(px(6.))
                .rounded(px(7.))
                .bg(rgb(bg))
                .gap(px(8.))
                .child(
                    col()
                        .flex_1()
                        .when(reload || self.review_ui.failed_launch.is_some(), |s| {
                            s.min_w(px(210.))
                        })
                        .child(label(text.clone(), 14., ink))
                        .id("feedback")
                        .role(role)
                        .aria_label(text.clone())
                        .test_support(),
                )
                .when_some(self.review_ui.failed_launch, |s, id| {
                    s.flex_wrap().child(secondary(
                        "show-try-log",
                        "Show Try log",
                        Act::Review(ReviewAct::ShowLog(id)),
                        cx,
                    ))
                })
                .when(reload, |s| {
                    s.flex_wrap().child(secondary(
                        "reload",
                        "Reload settings",
                        Act::ReloadSettings,
                        cx,
                    ))
                })
                .child(
                    button("dismiss", "Dismiss", Act::Dismiss, cx)
                        .px(px(6.))
                        .child("Dismiss"),
                ),
        )
    }

    fn discard_prompt(&self, width: f32, cx: &Context<Self>) -> Div {
        let what = match self.screen {
            Screen::Settings => "Discard your settings changes?",
            Screen::Repository => "Discard the repository details?",
            Screen::Memory => "Discard these edits to project memory?",
            Screen::Detail(_) => "Discard your reply?",
            Screen::Feedback => "Discard this feedback edit?",
            Screen::Launcher => "Discard the Try command change?",
            _ => "Discard this task draft?",
        };
        col()
            .size_full()
            .items_center()
            .justify_center()
            .p(px(18.))
            .child(
                col()
                    .w_full()
                    .max_w(px(460.))
                    .gap(px(14.))
                    .child(icon(ALERT, 28., AMBER))
                    .child(
                        section(what)
                            .id("leave-warning")
                            .role(Role::Alert)
                            .aria_label(what),
                    )
                    .child(hint(
                        "These edits haven’t been saved. You can keep editing or discard them.",
                    ))
                    .child(
                        row()
                            .flex_wrap()
                            .gap(px(9.))
                            .child(
                                primary("stay", "Keep editing", Act::Stay, cx)
                                    .track_focus(&self.keep_focus),
                            )
                            .child(
                                super::brick::key(
                                    button("discard", "Discard changes", Act::Discard, cx),
                                    super::brick::Finish::Clay,
                                    true,
                                )
                                .child(if width < 400. {
                                    "Discard"
                                } else {
                                    "Discard changes"
                                }),
                            ),
                    ),
            )
    }

    fn closing_panel(&self, width: f32) -> Div {
        let detail = self
            .state
            .running()
            .map(|a| {
                let stage = if a.probing {
                    "Checking usage"
                } else {
                    a.phase.step_label()
                };
                format!(
                    "{stage}  ·  Task #{}  ·  {}",
                    a.id,
                    duration((now() - a.since).max(0) as u64)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let detail = if detail.is_empty() {
            "Saving queue state…".into()
        } else {
            detail
        };
        col()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(9.))
            .p(px(20.))
            .bg(rgb(NIGHT))
            .child(print::workshop((width - 60.).min(310.), Mode::Offline))
            .child(display_title("Finishing this step", 24., WHITE))
            .child(label(detail, 15., MIST))
            .child(label(
                "Shiftkiln will close before the next step.",
                14.,
                MIST,
            ))
    }

    fn list_keys(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen, Screen::Queue | Screen::Activity)
            || self.pending.is_some()
            || e.keystroke.modifiers != gpui::Modifiers::default()
            || !matches!(e.keystroke.key.as_str(), "up" | "down")
        {
            return;
        }
        let n = if self.screen == Screen::Activity {
            self.state.events.len().min(self.per_page)
        } else {
            self.filtered_tasks().len().min(self.per_page)
                + usize::from(self.filter == Filter::Current && self.attention_task().is_some())
        };
        if n == 0 {
            return;
        }
        let focused = self.list_focus.iter().take(n).position(|f| f.is_focused(w));
        let to = if e.keystroke.key == "down" {
            focused.map_or(0, |i| (i + 1).min(n - 1))
        } else {
            focused.map_or(n - 1, |i| i.saturating_sub(1))
        };
        if let Some(handle) = self.list_focus.get(to) {
            cx.stop_propagation();
            w.focus(handle, cx);
        }
    }

    fn content(&self, width: f32, wide: bool, cx: &Context<Self>) -> Div {
        let split = matches!(self.screen, Screen::Detail(_)) && wide;
        let mut center = row().flex_1().min_h_0().w_full().items_stretch();
        let mut page_width = width;
        if split {
            let left = (width * 0.39).clamp(364., 500.);
            page_width = (width - left).min(880.);
            let interior = left - 36.;
            let list = if self.origin() == Screen::Activity {
                self.activity_panel(interior, true, cx)
            } else {
                self.queue_panel(interior, true, cx)
            };
            center = center.child(
                col()
                    .w(px(left))
                    .flex_none()
                    .border_r_1()
                    .border_color(rgb(LINE))
                    .child(scrollable(
                        "rack",
                        &self.left_scroll,
                        col().w_full().p(px(18.)).child(list),
                    )),
            );
        } else if matches!(
            self.screen,
            Screen::Detail(_)
                | Screen::Repository
                | Screen::Factory
                | Screen::Memory
                | Screen::Add
                | Screen::Settings
                | Screen::Launcher
                | Screen::Feedback
        ) {
            page_width = form_width(self.screen, page_width);
        }
        let pad = page_pad(page_width);
        let inner = page_width - 2. * pad;
        let body = match self.screen {
            Screen::Queue => self.queue_panel(inner, false, cx),
            Screen::Foreman => self.foreman_panel(cx),
            Screen::Activity => self.activity_panel(inner, false, cx),
            Screen::Settings => self.settings(inner, cx),
            Screen::Factory => self.factory_page(cx),
            Screen::Memory => self.memory_page(cx),
            Screen::Repository => self.connect(inner, cx),
            Screen::Launcher => self.launcher_form(cx),
            Screen::Feedback => self.feedback_form(cx),
            Screen::Add => self.add(inner, cx),
            Screen::Detail(id) => self.detail(id, inner, cx),
        };
        let page = col()
            .w_full()
            .max_w(px(page_width))
            .gap(px(14.))
            .px(px(pad))
            .py(px(pad.min(24.)))
            .when(self.invalid_repo_field.is_none(), |s| {
                s.children(self.flash(cx))
            })
            .child(body);
        center.child(
            col()
                .flex_1()
                .min_h_0()
                .when(split, |s| s.bg(rgb(WHITE)))
                .child(scrollable("main", &self.scroll, page)),
        )
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = w.viewport_size();
        let width = f32::from(viewport.width);
        let wide = width >= 920.;
        while self.list_focus.len() < self.per_page + 1 {
            self.list_focus.push(cx.focus_handle());
        }
        let app = col()
            .id("app")
            .size_full()
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            .font_family(".SystemUIFont")
            .text_size(px(15.))
            .line_height(px(21.))
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Hide, _, cx| cx.hide()))
            .on_action(cx.listener(|p, _: &Quit, w, cx| p.act(Act::Close, w, cx)))
            .on_action(cx.listener(|p, _: &Close, w, cx| p.act(Act::Close, w, cx)))
            .on_action(cx.listener(|p, _: &Back, w, cx| p.act(Act::Home, w, cx)))
            .on_action(cx.listener(|p, _: &NewTask, w, cx| p.act(Act::Go(Screen::Add), w, cx)))
            .on_action(
                cx.listener(|p, _: &Settings, w, cx| p.act(Act::Go(Screen::Settings), w, cx)),
            )
            .on_action(cx.listener(|p, _: &Queue, w, cx| p.act(Act::Go(Screen::Queue), w, cx)))
            .on_action(
                cx.listener(|p, _: &Activity, w, cx| p.act(Act::Go(Screen::Activity), w, cx)),
            )
            .on_action(
                cx.listener(|p, _: &ProjectMemory, w, cx| p.act(Act::Go(Screen::Memory), w, cx)),
            )
            .on_action(cx.listener(|p, _: &Submit, w, cx| p.act(Act::Save, w, cx)))
            .on_action(cx.listener(|p, _: &Refresh, w, cx| p.act(Act::Refresh(None), w, cx)))
            .on_action(cx.listener(|p, _: &TogglePause, w, cx| {
                p.act(Act::SetPaused(!p.state.paused), w, cx)
            }))
            .on_key_down(cx.listener(Self::list_keys));
        if self.closing {
            return app.child(self.closing_panel(width));
        }
        if self.pending.is_some() {
            return app.child(self.discard_prompt(width, cx));
        }
        // A refresh can dismiss the dialog outside an input action.
        if let Some(handle) = self.return_focus.take() {
            w.focus(&handle, cx);
        }
        // Keyboard traversal can move focus before an input emits Focus.
        // Only reveal on a transition, so scrolling by hand still works.
        let repo_field = if self.screen == Screen::Repository {
            use gpui::Focusable;
            self.form
                .repository_fields()
                .into_iter()
                .find(|field| field.focus_handle(cx).is_focused(w))
                .map(|field| field.entity_id())
        } else if self.screen == Screen::Memory {
            use gpui::Focusable;
            let f = &self.form;
            [&f.lookup, &f.memory_title, &f.reference, &f.citations]
                .into_iter()
                .find(|field| field.focus_handle(cx).is_focused(w))
                .map(|field| field.entity_id())
                .or_else(|| {
                    f.body
                        .focus_handle(cx)
                        .is_focused(w)
                        .then_some(f.body.entity_id())
                })
        } else {
            None
        };
        if repo_field != self.focused_repo_field {
            self.focused_repo_field = repo_field;
            if repo_field.is_some() {
                self.reveal_input.set(repo_field);
            }
        }
        let content = self.content(width, wide, cx);
        if wide && let Some(anchor) = self.reveal.take() {
            anchor.scroll_to(w, cx);
        }
        let paper = col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .when_some(self.review_ui.running_task(), |s, id| {
                s.child(
                    row()
                        .flex_none()
                        .px(px(14.))
                        .py(px(4.))
                        .gap(px(9.))
                        .justify_center()
                        .bg(rgb(TINT))
                        .child(bold(format!("Trying task #{id}"), 14., TEAL))
                        .child(secondary(
                            "stop-try",
                            "Stop command",
                            Act::Review(ReviewAct::Stop),
                            cx,
                        )),
                )
            })
            .child(content)
            .when(
                matches!(
                    self.screen,
                    Screen::Settings
                        | Screen::Repository
                        | Screen::Add
                        | Screen::Launcher
                        | Screen::Feedback
                ),
                |s| s.child(self.form_footer(width, cx)),
            );
        app.child(
            self.navigation(width, viewport.height < px(570.), cx)
                .bg(rgb(NIGHT)),
        )
        .child(paper)
    }
}
