//! Review files from the selected project, then explicitly enable a snapshot.
//! The preview and replay actions share the CLI's validation and queue locks.
use super::{Act::Factory as action, *};
use crate::{Factory, ReplayPlan, Task};
use gpui::Div;

#[derive(Clone, Copy)]
pub(super) enum FactoryAct {
    Open(usize),
    Reload,
    SwitchVersion,
    Inspect(usize),
    MoreReplays,
    Import,
    Disable,
    ConfirmDisable,
    UseLatest,
    Route(usize),
    Plan(usize),
    Pick(usize),
    Queue,
    Back,
    Integrate(u64),
}

#[derive(Default)]
pub(super) struct FactoryUi {
    page: Option<Page>,
    pub route: String,
    pub expected: String,
}

impl FactoryUi {
    pub fn nested(&self) -> bool {
        self.page
            .as_ref()
            .is_some_and(|p| p.removing || p.preview.is_some() || p.inspect.is_some())
    }
}

struct Page {
    root: PathBuf,
    previous: String,
    definition: Option<Factory>,
    alternate: Option<Factory>,
    problem: Option<String>,
    inspect: Option<usize>,
    recent_limit: usize,
    removing: bool,
    replay_origin: Option<(usize, FocusHandle, gpui::Point<gpui::Pixels>)>,
    preview: Option<ReplayPlan>,
}

impl Page {
    fn active(&self) -> bool {
        self.definition
            .as_ref()
            .is_some_and(|f| f.fingerprint == self.previous)
    }

    fn open(root: PathBuf, current: Option<&Factory>) -> Self {
        let previous = current.map_or_else(String::new, |f| f.fingerprint.clone());
        let dir = root.join(".shiftkiln");
        let (definition, problem) = match Factory::load(&dir) {
            Ok(file) => (Some(file), None),
            Err(_) if !dir.exists() => {
                let message = "No .shiftkiln folder here. To create one, run shiftkiln factory init --repository owner/project.";
                (current.cloned(), Some(message.into()))
            }
            Err(error) => (current.cloned(), Some(format!("{error:#}"))),
        };
        let alternate = current
            .filter(|active| {
                definition
                    .as_ref()
                    .is_some_and(|f| f.fingerprint != active.fingerprint)
            })
            .cloned();
        Self {
            alternate,
            root,
            previous,
            definition,
            problem,
            inspect: None,
            recent_limit: 6,
            replay_origin: None,
            removing: false,
            preview: None,
        }
    }
}

fn workflow_roles(route: &crate::Route, default: Provider) -> Div {
    let provider = route.implementer.unwrap_or(default);
    col()
        .gap(px(3.))
        .child(hint(format!(
            "Implementer  {} ({})",
            route.implement_worker,
            provider.label()
        )))
        .child(hint(format!(
            "Reviewer  {} ({})",
            route.review_worker,
            route.reviewer.label()
        )))
        .when(provider != default, |s| {
            s.child(label(
                format!(
                    "Select {} in Settings to use this workflow.",
                    provider.label()
                ),
                14.,
                AMBER,
            ))
        })
        .when_some(route.gate.as_ref(), |s, q| {
            s.child(label(
                format!("Approval required before dependent work. {q}"),
                14.,
                AMBER,
            ))
        })
}

impl Panel {
    pub(super) fn selected_factory(&self) -> Option<&Factory> {
        self.state.factories.get(self.project.as_ref()?)
    }

    pub(super) fn reset_route(&mut self) {
        self.factory_ui.expected = self
            .selected_factory()
            .map_or_else(String::new, |f| f.fingerprint.clone());
        self.factory_ui.route = "default".into();
    }

    pub(super) fn handle_factory(
        &mut self,
        a: FactoryAct,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use FactoryAct::*;
        match a {
            Open(i) => {
                let root = self
                    .state
                    .projects
                    .get(i)
                    .context("Choose a repository again.")?
                    .root
                    .clone();
                let current = self.state.factories.get(&root);
                self.factory_ui.page = Some(Page::open(root, current));
                self.go(Screen::Factory, w, cx);
            }
            UseLatest => self.reset_route(),
            Route(i) => {
                let route = self
                    .selected_factory()
                    .and_then(|f| f.routes.get(i))
                    .context("Choose a workflow again.")?;
                self.factory_ui.route = route.name.clone();
            }
            Integrate(id) => {
                let task = self.state.task(id)?;
                let sha = crate::worktree::source_commit(&task.project.root)?;
                self.store.integrate(id, &sha)?;
                self.notice = Some(format!(
                    "Checking the combined commit {} before implementation.",
                    &sha[..9]
                ));
            }
            _ => {
                let page = self
                    .factory_ui
                    .page
                    .as_mut()
                    .context("Open the project factory first.")?;
                let root = &page.root;
                match a {
                    Reload => {
                        let state = self.store.read()?;
                        *page = Page::open(root.clone(), state.factories.get(root));
                    }
                    SwitchVersion if page.alternate.is_some() => {
                        std::mem::swap(&mut page.definition, &mut page.alternate);
                        page.inspect = None;
                        page.preview = None;
                        page.replay_origin = None;
                        page.removing = false;
                    }
                    Disable if page.active() => page.removing = true,
                    ConfirmDisable if page.removing => {
                        self.store.set_factory(root, None, Some(&page.previous))?;
                        self.pop(w, cx);
                        self.notice = Some("Factory disabled for new tasks.".into());
                    }
                    Back => {
                        page.removing = false;
                        if page.preview.take().is_some()
                            && let Some((_, focus, offset)) = &page.replay_origin
                        {
                            self.scroll.set_offset(*offset);
                            w.focus(focus, cx);
                            return Ok(());
                        }
                        page.inspect = None;
                    }
                    MoreReplays => page.recent_limit += 6,
                    Inspect(i) => {
                        page.inspect = if page.inspect == Some(i) {
                            None
                        } else {
                            Some(i)
                        }
                    }
                    Import if !page.active() => {
                        let reviewed = page
                            .definition
                            .as_ref()
                            .context("Review the definition first.")?;
                        let file = Factory::load(&root.join(".shiftkiln"))
                            .context("Check the project files, then choose Reload files.")?;
                        ensure!(
                            file.fingerprint == reviewed.fingerprint,
                            "Files changed. Choose Reload files and review the new version."
                        );
                        self.store
                            .set_factory(root, Some(file), Some(&page.previous))?;
                        page.previous = reviewed.fingerprint.clone();
                        page.alternate = None;
                        page.inspect = None;
                        self.notice = Some("Existing tasks keep their instructions.".into());
                    }
                    Plan(i) if page.active() => {
                        let f = page
                            .definition
                            .as_ref()
                            .context("Review the definition first.")?;
                        let (id, v) = f
                            .suites
                            .iter()
                            .flat_map(|(id, s)| s.variants.iter().map(move |v| (id, v)))
                            .nth(i)
                            .context("Choose a configuration again.")?;
                        let plan = self.store.plan_replay(root, id, Some(&v.name), None)?;
                        ensure!(
                            plan.fingerprint == page.previous,
                            "The active factory changed. Choose Reload files."
                        );
                        page.replay_origin = Some((i, cx.focus_handle(), self.scroll.offset()));
                        page.preview = Some(plan);
                    }
                    Pick(i) => {
                        let plan = page.preview.as_ref().context("Preview a suite first.")?;
                        let item = plan.tasks.get(i).context("Choose a case again.")?;
                        let one = self.store.plan_replay(
                            root,
                            &plan.suite,
                            Some(&plan.variant),
                            Some(&item.case),
                        )?;
                        ensure!(
                            one.fingerprint == plan.fingerprint,
                            "The active factory changed. Choose Reload files."
                        );
                        page.preview = Some(one);
                    }
                    Queue => {
                        let plan = page.preview.as_ref().context("Preview a suite first.")?;
                        let run = format!("desktop-{}", jiff::Timestamp::now().as_millisecond());
                        let ids = self
                            .store
                            .queue_replay(plan, &run)
                            .context("Check the active version and preview the replay again.")?;
                        page.preview = None;
                        self.filter = Filter::Current;
                        self.go(Screen::Queue, w, cx);
                        self.notice = Some(format!(
                            "Added {} benchmark {}. Queue controls are unchanged.",
                            ids.len(),
                            if ids.len() == 1 { "case" } else { "cases" }
                        ));
                    }
                    _ => anyhow::bail!("Reopen the factory to make this change."),
                }
                if self.screen == Screen::Factory && !matches!(a, Inspect(_) | MoreReplays) {
                    w.focus(
                        if matches!(a, Disable) {
                            &self.keep_focus
                        } else {
                            &self.focus
                        },
                        cx,
                    );
                    self.scroll.set_offset(point(px(0.), px(0.)));
                }
            }
        }
        Ok(())
    }

    pub(super) fn route_picker(&self, cx: &Context<Self>) -> Div {
        use FactoryAct::*;
        let mut body = col().gap(px(7.));
        let current = self.selected_factory();
        if current.map_or("", |f| &*f.fingerprint) != self.factory_ui.expected {
            return body.child(label("The workflow changed while you were writing. Review it before adding this task.",14.,AMBER))
                .child(row().child(secondary("reload-route","Use latest workflow",action(UseLatest),cx)));
        }
        let Some(f) = current else {
            return body;
        };
        let chosen = &self.factory_ui.route;
        body =
            body.child(bold("Workflow", 14., INK))
                .child(
                    row()
                        .flex_wrap()
                        .gap(px(7.))
                        .children(f.routes.iter().enumerate().map(|(i, r)| {
                            let selected = chosen == &r.name;
                            button(
                                ("route", i),
                                format!("Use workflow {}", r.name),
                                action(Route(i)),
                                cx,
                            )
                            .max_w_full()
                            .selected(selected)
                            .aria_toggled(selected.into())
                            .bg(rgb(if selected { TINT } else { WHITE }))
                            .border_color(rgb(if selected { TEAL } else { FIELD }))
                            .when(selected, |b| b.underline())
                            .child(label(
                                r.name.clone(),
                                14.,
                                if selected { TEAL } else { INK },
                            ))
                        })),
                );
        if let Some(r) = f.routes.iter().find(|r| &r.name == chosen) {
            let review = self.draft_review(cx);
            body = body.child(small(format!(
                "{}  {}  Local checks",
                r.implement_worker,
                review.label()
            )));
            if review != ReviewMode::Independent {
                body = body.child(small(
                    "The implementer receives this workflow’s review instructions.",
                ));
            }
            if let Some(p) = r.implementer.filter(|p| *p != self.implementer) {
                body = body.child(label(
                    format!(
                        "This workflow requires {}. Review Settings before adding it.",
                        p.label()
                    ),
                    14.,
                    RED,
                ));
            }
            if let Some(question) = &r.gate {
                body = body.child(label(format!("Approval required · {question}"), 14., AMBER));
            }
        }
        body
    }

    pub(super) fn factory_page(&self, cx: &Context<Self>) -> Div {
        use FactoryAct::*;
        let Some(page) = &self.factory_ui.page else {
            return col().child(hint("Reopen this factory from Settings."));
        };
        let current = self.state.factories.get(&page.root);
        let stale = current.map_or("", |f| f.fingerprint.as_str()) != page.previous;
        if !stale && let (Some(preview), Some(f)) = (&page.preview, &page.definition) {
            return self.replay_preview(preview, f, cx);
        }
        let nested = self.factory_ui.nested();
        let back = if nested {
            "Back to factory"
        } else {
            "Back to Settings"
        };
        let mut body = col().gap(px(16.)).child(
            row()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    button("back", back, Act::Home, cx)
                        .px(px(0.))
                        .child(icon(BACK, 14., TEAL))
                        .child(if nested { "Factory" } else { "Settings" }),
                )
                .child(secondary(
                    "reload-factory",
                    "Reload files",
                    action(Reload),
                    cx,
                )),
        );
        if stale {
            return body.child(section("Active factory changed")).child(hint(
                "Choose Reload files to compare the latest versions before continuing.",
            ));
        }
        let status = if page.active() {
            "Active"
        } else if page.definition.is_none() {
            "Unavailable"
        } else {
            "Local preview"
        };
        let mut header = col()
            .gap(px(5.))
            .child(heading("Project factory"))
            .child(bold(status, 15., TEAL));
        if let Some(f) = &page.definition {
            header = header
                .child(section(f.name.clone()))
                .child(mono(f.repository.clone(), MUTED));
        }
        body = body.child(header);
        if let Some(problem) = &page.problem {
            body = body.child(
                col()
                    .gap(px(4.))
                    .child(bold(
                        if page.active() {
                            "Local files unavailable. Active version retained."
                        } else {
                            "No active factory"
                        },
                        15.,
                        AMBER,
                    ))
                    .child(hint(problem.clone()))
                    .child(hint("Check .shiftkiln and choose Reload files.")),
            );
        } else if !page.removing
            && let Some(other) = &page.alternate
        {
            let version = other.fingerprint.get(..10).unwrap_or("unknown");
            let (status, switch) = if page.active() {
                (
                    format!("Inactive local version {version}"),
                    "View local edits",
                )
            } else {
                (
                    format!("New tasks still use active version {version}"),
                    "View active version",
                )
            };
            body = body.child(col().gap(px(6.)).child(bold(status, 14., AMBER)).child(
                row().child(secondary(
                    "switch-factory",
                    switch,
                    action(SwitchVersion),
                    cx,
                )),
            ));
        } else if !page.active() {
            body = body.child(hint("Inspect the workflows before activation."));
        }
        if page.removing {
            return body
                .child(section("Disable this factory?"))
                .child(hint(
                    "Existing tasks keep their workflow. The repository files stay in place.",
                ))
                .child(
                    row()
                        .gap(px(8.))
                        .flex_wrap()
                        .child(
                            secondary("keep-factory", "Keep active", action(Back), cx)
                                .track_focus(&self.keep_focus),
                        )
                        .child(
                            button(
                                "confirm-disable",
                                "Disable factory",
                                action(ConfirmDisable),
                                cx,
                            )
                            .text_color(rgb(RED))
                            .child("Disable factory"),
                        ),
                );
        }
        let Some(f) = page.definition.as_ref() else {
            return body;
        };
        body = body.child(section("Workflows"));
        for (i, r) in f.routes.iter().enumerate() {
            let open = page.inspect == Some(i);
            let mut item = col()
                .gap(px(6.))
                .child(
                    button(
                        ("inspect-route", i),
                        format!("Inspect {} workflow", r.name),
                        action(Inspect(i)),
                        cx,
                    )
                    .aria_expanded(open)
                    .w_full()
                    .justify_start()
                    .px(px(2.))
                    .child(icon(if open { UP } else { DOWN }, 14., TEAL))
                    .child(bold(r.name.clone(), 15., INK).flex_1()),
                )
                .child(workflow_roles(r, self.state.implementer));
            if open {
                item = item
                    .child(bold("Implementation", 14., INK))
                    .child(hint(r.implementation.clone()))
                    .child(bold("Independent review", 14., INK))
                    .child(hint(r.review.clone()));
            }
            body = body.child(item).child(line());
        }
        if !page.active() {
            let warning = "New tasks can send these instructions to the selected provider and to OpenAI for review. Existing tasks keep their instructions. Checks and usage limits stay local.";
            body = body.child(col().gap(px(8.)).child(label(warning, 14., AMBER)).child(
                row().child(primary(
                    "import-factory",
                    "Activate for new tasks",
                    action(Import),
                    cx,
                )),
            ));
        }
        if page.active() && !f.suites.is_empty() {
            body = body.child(section("Replays")).child(hint(
                "Preview cases locally before using your subscription.",
            ));
            let single = f.suites.len() == 1
                && f.suites
                    .values()
                    .next()
                    .is_some_and(|suite| suite.variants.len() == 1);
            let mut i = 0;
            for (id, suite) in &f.suites {
                let mut choices = row().gap(px(7.)).flex_wrap();
                for v in &suite.variants {
                    let preview = button(
                        ("plan-replay", i),
                        format!("Preview {} for {id}", v.name),
                        action(Plan(i)),
                        cx,
                    )
                    .when_some(
                        page.replay_origin
                            .as_ref()
                            .filter(|(index, _, _)| *index == i),
                        |s, (_, handle, _)| s.track_focus(handle),
                    );
                    let finish = if single {
                        super::brick::Finish::Sage
                    } else {
                        super::brick::Finish::Cream
                    };
                    choices = choices.child(
                        super::brick::key(preview, finish, false)
                            .max_w_full()
                            .child(label(
                                format!("Preview {}", v.name),
                                14.,
                                if single { WHITE } else { INK },
                            )),
                    );
                    i += 1;
                }
                body = body.child(
                    col()
                        .gap(px(8.))
                        .child(bold(suite.name.clone(), 15., INK))
                        .child(choices),
                );
            }
        }
        body = body.child(
            col()
                .gap(px(4.))
                .child(bold("Factory fingerprint", 14., INK))
                .child(mono(
                    f.fingerprint
                        .as_bytes()
                        .chunks(16)
                        .map(String::from_utf8_lossy)
                        .collect::<Vec<_>>()
                        .join(" "),
                    TEAL,
                )),
        );
        let mut recent = self
            .state
            .tasks
            .iter()
            .rev()
            .filter(|t| t.project.root == page.root)
            .filter_map(|t| t.benchmark.as_ref().map(|b| (t, b)))
            .peekable();
        if recent.peek().is_some() {
            body = body.child(section("Recent replays"));
            for (i, (t, b)) in recent.by_ref().take(page.recent_limit).enumerate() {
                let name = format!("Open replay #{} {} {}", t.id, b.variant, b.case);
                let status = t.status_label(self.state.is_active(t.id));
                body = body.child(
                    button(("open-replay", i), name, Act::Go(Screen::Detail(t.id)), cx)
                        .w_full()
                        .justify_start()
                        .bg(rgb(WHITE))
                        .child(mono(format!("#{}", t.id), TEAL))
                        .child(label(format!("{}  {}", b.variant, b.case), 14., INK).flex_1())
                        .child(small(status))
                        .child(icon(NEXT, 14., TEAL)),
                );
            }
        }
        if recent.peek().is_some() {
            body = body.child(row().child(secondary(
                "more-replays",
                "Show more replays",
                action(MoreReplays),
                cx,
            )));
        }
        if page.active() {
            body = body.child(
                row().child(
                    button("disable-factory", "Disable factory", action(Disable), cx)
                        .px(px(0.))
                        .text_color(rgb(RED))
                        .child("Disable factory"),
                ),
            );
        }
        body
    }

    fn replay_preview(&self, plan: &ReplayPlan, f: &Factory, cx: &Context<Self>) -> Div {
        use FactoryAct::*;
        let count = plan.tasks.len();
        let title = if count == 1 {
            "Queue replay"
        } else {
            "Queue all cases"
        };
        let back = button("back-factory", "Back to factory", action(Back), cx)
            .child(icon(BACK, 14., TEAL))
            .child("Back to factory");
        let version = plan.fingerprint.get(..10).unwrap_or("unknown");
        let checks = plan.checks.get(..10).unwrap_or("unknown");
        let branches =
            "Each case gets a new branch at the saved commit. Your checks and usage limits apply.";
        let mut body = col()
            .gap(px(16.))
            .child(row().child(back))
            .child(heading("Replay preview"))
            .child(mono(format!("{}  {}", plan.suite, plan.variant), INK))
            .child(hint(branches))
            .child(mono(format!("Factory {version}  Checks {checks}"), MUTED));
        for (i, t) in plan.tasks.iter().enumerate() {
            body = body.child(line()).child(
                col()
                    .gap(px(5.))
                    .child(bold(t.title.clone(), 16., INK))
                    .child(mono(
                        format!(
                            "Workflow {}  {}",
                            t.route,
                            t.base.get(..10).unwrap_or("unknown")
                        ),
                        TEAL,
                    ))
                    .when_some(f.routes.iter().find(|r| r.name == t.route), |s, r| {
                        s.child(workflow_roles(r, plan.implementer))
                    })
                    .when(count > 1, |s| {
                        s.child(
                            row().child(
                                button(
                                    ("only-case", i),
                                    format!("Select only {}", t.title),
                                    action(Pick(i)),
                                    cx,
                                )
                                .px(px(0.))
                                .text_color(rgb(TEAL))
                                .child("Only this case"),
                            ),
                        )
                    }),
            );
            if let Some(case) = f
                .suites
                .get(&plan.suite)
                .and_then(|s| s.cases.iter().find(|c| c.id == t.case))
            {
                body = body.child(
                    col()
                        .gap(px(6.))
                        .child(hint(case.prompt.clone()))
                        .child(bold("What must pass", 14., INK))
                        .child(hint(case.acceptance.clone()))
                        .children(
                            case.steps
                                .iter()
                                .enumerate()
                                .map(|(index, step)| small(format!("{}. {step}", index + 1))),
                        ),
                );
            }
        }
        let recipients = if plan.implementer == Provider::Claude {
            "Claude implements and Codex reviews. Case text and project context may go to Anthropic and OpenAI."
        } else {
            "Codex implements and reviews separately. Case text and project context may go to OpenAI."
        };
        body.child(line()).child(
            col()
                .gap(px(8.))
                .child(section(if count == 1 {
                    "Running this case uses your subscription".to_string()
                } else {
                    format!("Running {count} cases uses your subscription")
                }))
                .child(label(recipients, 14., AMBER))
                .when(plan.implementer != self.state.implementer, |s| {
                    s.child(label(
                        "The recipient changed. Go back and preview again.",
                        14.,
                        RED,
                    ))
                })
                .child(
                    row()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(secondary(
                            "cancel-replay",
                            "Cancel replay",
                            action(Back),
                            cx,
                        ))
                        .child(
                            primary("queue-replay", title, action(Queue), cx)
                                .disabled_when(plan.implementer != self.state.implementer),
                        ),
                ),
        )
    }

    pub(super) fn workflow_detail(&self, t: &Task, cx: &Context<Self>) -> Div {
        let mut body = col().gap(px(7.));
        if let Some(f) = &t.factory {
            body = body.child(mono(
                format!(
                    "{}  {}  {}",
                    f.name,
                    f.route.name,
                    f.fingerprint.get(..10).unwrap_or("unknown")
                ),
                TEAL,
            ));
        }
        if let Some(b) = &t.benchmark {
            body = body
                .child(mono(
                    format!("Replay  {}  {}  {}", b.suite, b.case, b.run),
                    INK,
                ))
                .child(small(format!(
                    "{}  {} checks  {} repairs  {} model calls",
                    b.variant,
                    b.stats.checks,
                    b.stats.revisions,
                    b.calls()
                )));
            if let Some(first) = b.score(t)["first_pass"].as_bool() {
                body = body.child(label(
                    if first {
                        "Verified on the first pass"
                    } else {
                        "Verified after another attempt"
                    },
                    14.,
                    TEAL,
                ));
            }
        }
        if let Some(q) = t.acceptance_gate() {
            body = body.child(label(
                q.to_owned(),
                14.,
                if t.human.accepted_at.is_some() {
                    TEAL
                } else {
                    AMBER
                },
            ));
        }
        if let Some((id, reason)) = self.state.dependency_wait(t) {
            if reason == "approval" {
                body = body
                    .child(label(
                        format!("Waiting for your approval of #{id}."),
                        14.,
                        AMBER,
                    ))
                    .child(row().child(secondary(
                        "try-parent",
                        "Review prerequisite",
                        Act::Go(Screen::Detail(id)),
                        cx,
                    )));
            } else if reason == "integration" {
                let guidance = "Combine the approved branches in your repository. Shiftkiln verifies that HEAD contains every prerequisite and tests it before implementation.";
                let pin = action(FactoryAct::Integrate(t.id));
                body = body.child(hint(guidance)).child(row().child(secondary(
                    "pin-combined",
                    "Check combined HEAD",
                    pin,
                    cx,
                )));
            }
        }
        body
    }
}
