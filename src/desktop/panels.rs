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
    fn resume_primary(&self) -> bool {
        let at = now();
        self.screen == Screen::Queue
            && self.state.paused
            && self.state.active.is_none()
            && self
                .state
                .schedule
                .as_ref()
                .and_then(|s| s.next_open(at))
                .is_none()
            && self
                .state
                .tasks
                .iter()
                .any(|t| self.state.eligible(t) && self.state.waiting_on(t, at).is_none())
    }

    fn navigation(&self, width: f32, short: bool, cx: &Context<Self>) -> Div {
        use super::brick::{Finish, key};
        let compact = width < 650.;
        let screen = self.selected_tab();
        let choices = [
            ("queue", "Queue", Screen::Queue, "Meta+1", "Queue  ⌘1"),
            (
                "activity",
                "Activity",
                Screen::Activity,
                "Meta+2",
                "Activity  ⌘2",
            ),
            (
                "settings",
                "Settings",
                Screen::Settings,
                "Meta+,",
                "Settings  ⌘,",
            ),
        ];
        let height = if short || compact { 38. } else { 48. };
        let tabs = row()
            .gap(px(6.))
            .when(compact, |s| s.flex_1())
            .when(!compact, |s| s.w(px(348.)))
            .children(
                choices
                    .into_iter()
                    .map(|(id, title, target, shortcut, help)| WithHelp {
                        id,
                        help: help.into(),
                        button: nav(id, title, screen == target, compact, target, cx)
                            .aria_keyshortcuts(shortcut)
                            .min_h(px(height)),
                    }),
            );
        let show_toggle = !self.state.projects.is_empty() || !self.state.paused;
        let name = if self.state.paused { "Resume" } else { "Pause" };
        let toggle = WithHelp {
            id: "pause",
            help: if self.state.paused {
                "Resume queue  ⇧⌘P"
            } else {
                "Pause queue  ⇧⌘P"
            }
            .into(),
            button: key(
                button(
                    "pause",
                    format!("{name} the queue"),
                    Act::SetPaused(!self.state.paused),
                    cx,
                ),
                if self.resume_primary() {
                    Finish::Honey
                } else {
                    Finish::Tab
                },
                short || compact,
            )
            .aria_keyshortcuts("Meta+Shift+P")
            .w(px(if compact { 72. } else { 98. }))
            .min_h(px(height))
            .px(px(4.))
            .text_size(px(if compact { 13. } else { 14. }))
            .child(name),
        };
        row()
            .w_full()
            .flex_none()
            .items_end()
            .gap(px(6.))
            .pt(px(if short || compact { 6. } else { 12. }))
            .px(px(page_pad(width)))
            .when(!compact, |s| {
                s.child(
                    row()
                        .flex_none()
                        .w(px(144.))
                        .gap(px(8.))
                        .pb(px(7.))
                        .child(print::mark(26.))
                        .child(display_title("Shiftkiln", 18., PAPER)),
                )
            })
            .child(tabs)
            .when(!compact, |s| s.child(div().flex_1()))
            .when(show_toggle, |s| s.child(toggle))
    }

    fn welcome(&self, width: f32, cx: &Context<Self>) -> Div {
        let narrow = width < 680.;
        let title = "Choose a trusted repository";
        let description = "Shiftkiln runs the check command you set in this repository.";
        let intro = col()
            .gap(px(12.))
            .child(display_title(title, if narrow { 27. } else { 35. }, WHITE))
            .child(label(description, 15., MIST))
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
        let hero = intro.p(px(if narrow { 16. } else { 24. }));
        col()
            .gap(px(if narrow { 18. } else { 30. }))
            .child(hero.rounded(px(6.)).bg(rgb(NIGHT)))
            .child(
                col()
                    .gap(px(7.))
                    .child(section("Provider usage"))
                    .child(self.usage_bar(width, cx).rounded_t(px(6.))),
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
        let tight = width < 365.;
        let height = if compact { 36. } else { 42. };
        let tabs = row()
            .flex_wrap()
            .gap(px(6.))
            .children(items.into_iter().map(|(id, title, filter)| {
                let active = self.filter == filter;
                let finish = if active {
                    Finish::Active
                } else {
                    Finish::Cream
                };
                key(button(id, title, Act::Pick(filter), cx), finish, true)
                    .selected(active)
                    .aria_selected(active)
                    .when(active, |s| s.underline())
                    .aria_toggled(active.into())
                    .px(px(if tight {
                        6.
                    } else if compact {
                        10.
                    } else {
                        14.
                    }))
                    .min_h(px(height))
                    .child(bold(
                        title,
                        if compact { 12. } else { 14. },
                        finish.colors()[3],
                    ))
            }));
        let primary =
            self.screen == Screen::Queue && !self.resume_primary() && self.inbox.count() == 0;
        let add = key(
            button("new-task", "New task", Act::Go(Screen::Add), cx),
            if primary { Finish::Sage } else { Finish::Cream },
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
        .when(width >= 465., |s| {
            s.child(icon(ADD, 14., if primary { WHITE } else { INK }))
        })
        .child("New task");
        row()
            .w_full()
            .flex_wrap()
            .gap(px(if tight { 6. } else { 10. }))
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

    pub(super) fn inspected_task(&self) -> Option<u64> {
        match self.screen {
            Screen::Detail(id) => Some(id),
            Screen::Feedback => self.review_ui.editor.as_ref().map(|editor| editor.task.id),
            _ => None,
        }
    }

    // Following a prerequisite or refreshing a filter can leave the inspected
    // task outside the loaded rows. Keep its title in the inspector then.
    fn list_has_title(&self, id: u64) -> bool {
        if self.origin() == Screen::Activity {
            self.selected_row
                .and_then(|row| self.state.events.iter().rev().take(self.per_page).nth(row))
                .is_some_and(|event| event.id == id)
        } else {
            (self.filter == Filter::Current && self.attention_task().is_some_and(|t| t.id == id))
                || self
                    .filtered_tasks()
                    .iter()
                    .take(self.per_page)
                    .any(|t| t.id == id)
        }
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
        let selected = self.inspected_task() == Some(t.id);
        let (id, name, reason, action, symbol) =
            if let Some(b) = t.blocker.as_ref().filter(|_| t.needs_input()) {
                (
                    "question",
                    format!("{} asks  #{}", b.provider.label(), t.id),
                    b.message(),
                    "Answer",
                    ANSWER,
                )
            } else if t.can_check_edits() {
                (
                    "attention",
                    format!("Awaiting checks  #{}", t.id),
                    "Shiftkiln can test the edits.",
                    "Inspect",
                    ALERT,
                )
            } else {
                (
                    "attention",
                    format!("{} stopped  #{}", t.phase.step_label(), t.id),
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
            format!("{name}  {}", self.queue_project(t))
        } else {
            name
        };
        let reason = replies::preview(reason);
        let summary = if self.inspected_task().is_some() {
            col()
                .gap(px(3.))
                .child(bold(t.title.clone(), 14., INK))
                .when(reason != t.title, |s| {
                    s.child(small(reason.clone()).truncate())
                })
        } else {
            bold(reason.clone(), 14., INK).truncate()
        };
        let link = row()
            .gap(px(6.))
            .flex_none()
            .child(bold(action, 14., AMBER))
            .child(icon(if selected { DOWN } else { ARROW }, 16., AMBER));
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
                .child(bold(name.clone(), 14., AMBER).flex_1().truncate())
                .child(summary.flex_1())
                .child(link)
        };
        Some(
            button(
                id,
                format!("{name}. {}. {reason} {action} task #{}", t.title, t.id),
                Act::Inspect(t.id, 0),
                cx,
            )
            .track_focus(&self.list_focus[0])
            .when(selected, |s| s.anchor_scroll(self.reveal.clone()))
            .selected(selected)
            .aria_selected(selected)
            .aria_expanded(selected)
            .w_full()
            .px(px(if compact { 9. } else { 15. }))
            .py(px(if compact { 8. } else { 12. }))
            .bg(rgb(if selected { TINT } else { WARM }))
            .when(!selected, |s| s.hover(|s| s.bg(rgb(0xffddb7))))
            .child(copy.flex_1()),
        )
    }

    pub(super) fn wait_reason(&self, task: &Task, at: i64) -> Option<String> {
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
                        .child(bold(caption.replace(" · ", "  "), 13., TEAL).truncate())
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
                Status::Held => ("Needs you", RED),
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
                    "In main  Deferred".into()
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
                    .map_or("", |a| a.step_label())
                    .to_owned()
            } else {
                t.implementer.label().to_string()
            };
            let detail = if let Some(d) = decision
                && !d.downstream.is_empty()
            {
                format!("{} downstream  {detail}", d.downstream.len())
            } else {
                detail
            };
            let project = self.queue_project(t);
            let selected = self.inspected_task() == Some(t.id);
            let id = format!("#{}", t.id);
            let title = bold(t.title.clone(), 15., INK)
                .when(self.screen == Screen::Queue, |s| s.truncate());
            let mut b = inspect_row(
                button(
                    ("task", t.id),
                    format!("{id} {}. {status}. {project}. {detail}", t.title),
                    Act::Inspect(t.id, i + offset),
                    cx,
                ),
                selected,
            )
            .track_focus(&self.list_focus[i + offset])
            .when(selected, |s| s.anchor_scroll(self.reveal.clone()))
            .when_some(
                jump.as_ref().filter(|(index, _)| *index == i),
                |s, (_, anchor)| s.anchor_scroll(Some(anchor.clone())),
            )
            .gap(px(if compact { 9. } else { 15. }))
            .px(px(if compact { 5. } else { 12. }))
            .py(px(11.));
            if compact || t.status == Status::Held || delayed || decisions {
                b = b.child(
                    col().flex_1().gap(px(3.)).child(title).child(
                        small(if compact && (active || delayed || decisions) {
                            format!("{id}  ·  {detail}  ·  {project}")
                        } else {
                            format!("{id}  {project}  {detail}")
                        })
                        .when(!delayed, |s| s.truncate()),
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
                        .child(if t.status == Status::Held {
                            exception(status, ink)
                        } else {
                            bold(status, 13., ink)
                        }),
                ),
            );
        }
        if tasks.is_empty() && offset == 0 {
            let waiting = self.inbox.rows.iter().any(|r| {
                !r.later
                    && self
                        .state
                        .task(r.id)
                        .is_ok_and(|t| t.status == Status::Done)
            });
            if self.filter == Filter::Current && waiting {
                let label = "Ready for review";
                return list
                    .child(line())
                    .child(
                        row()
                            .flex_wrap()
                            .gap(px(10.))
                            .py(px(16.))
                            .justify_between()
                            .child(section(label))
                            .child(primary(
                                "see-finished",
                                "Review results",
                                Act::Pick(Filter::Decisions),
                                cx,
                            )),
                    )
                    .child(line());
            }
            if self.filter == Filter::Current {
                list = list.child(section("No tasks queued").py(px(16.)));
            }
        }
        list.when(!tasks.is_empty(), |s| s.child(line()))
            .when(tasks.len() > self.per_page, |s| {
                s.child(show_more(cx).pt(px(9.)))
            })
    }

    fn queue_panel(&self, width: f32, split: bool, cx: &Context<Self>) -> Div {
        if self.state.projects.is_empty() {
            return self.welcome(width, cx);
        }
        col()
            .gap(px(if width < 465. { 9. } else { 14. }))
            .when(split && self.filter == Filter::Current, |s| {
                let view = self.state.overview(self.online, now());
                s.when_some(view.next_at, |s, at| {
                    let label = if view.mode == Mode::Scheduled {
                        "Work hours start"
                    } else {
                        "Next check"
                    };
                    s.child(bold(format!("{label} {}", local_time(at)), 14., TEAL))
                })
            })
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
                                    false,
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

    fn closing_panel(&self) -> Div {
        let detail = self
            .state
            .running()
            .map(|a| {
                let stage = a.step_label();
                format!(
                    "{stage}  Task #{}  {}",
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
        let split = matches!(self.screen, Screen::Detail(_) | Screen::Feedback) && wide;
        let mut center = row().flex_1().min_h_0().w_full().items_stretch();
        let mut page_width = width;
        if split {
            let left = (width * 0.39).clamp(364., 500.);
            page_width = width - left;
            let interior = left - 37.; // Two insets and the pane divider.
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
        }
        let pad = page_pad(page_width);
        let inner = page_width - 2. * pad;
        let show_title = !split
            || !self
                .inspected_task()
                .is_some_and(|id| self.list_has_title(id));
        let body = match self.screen {
            Screen::Queue => self.queue_panel(inner, false, cx),
            Screen::Foreman => self.foreman_panel(cx),
            Screen::Activity => self.activity_panel(inner, false, cx),
            Screen::Settings => self.settings(inner, cx),
            Screen::Factory => self.factory_page(cx),
            Screen::Memory => self.memory_page(cx),
            Screen::Repository => self.connect(inner, cx),
            Screen::Launcher => self.launcher_form(cx),
            Screen::Feedback => self.feedback_form(show_title, cx),
            Screen::Add => self.add(inner, cx),
            Screen::Detail(id) => self.detail(id, inner, show_title, cx),
        };
        let page = col()
            .w_full()
            .gap(px(14.))
            .p(px(pad))
            .when(self.invalid_repo_field.is_none(), |s| {
                s.children(self.flash(cx))
            })
            .child(body);
        center.child(
            col()
                .flex_1()
                .min_h_0()
                .when(split, |s| s.bg(rgb(WHITE)))
                .child(scrollable("main", &self.scroll, page))
                .when(
                    matches!(
                        self.screen,
                        Screen::Settings
                            | Screen::Repository
                            | Screen::Add
                            | Screen::Launcher
                            | Screen::Feedback
                    ),
                    |s| s.child(self.form_footer(page_width, cx)),
                ),
        )
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_preview(w, cx);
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
            .on_action(cx.listener(|p, _: &CopyViewLink, _, cx| p.copy_view_link(cx)))
            .on_action(cx.listener(|p, _: &OpenViewLink, w, cx| p.open_view_link(w, cx)))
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
            return app.child(self.closing_panel());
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
                        .flex_wrap()
                        .child(bold(format!("Trying task #{id}"), 14., TEAL))
                        .child(secondary(
                            "stop-try",
                            "Stop Try",
                            Act::Review(ReviewAct::Stop),
                            cx,
                        )),
                )
            })
            .child(content);
        app.child(
            self.navigation(width, viewport.height < px(570.), cx)
                .bg(rgb(NIGHT)),
        )
        .child(paper)
    }
}
