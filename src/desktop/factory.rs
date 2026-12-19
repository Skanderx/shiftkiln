//! Review files from the selected project, then explicitly enable a snapshot.
//! The preview and replay actions share the CLI's validation and queue locks.
use super::*;
use crate::{Factory, ReplayPlan, Task};
use gpui::Div;

#[derive(Clone, Copy)]
pub(super) enum FactoryAct {
    Open(usize),
    Inspect(usize),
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
    problem: Option<String>,
    inspect: Option<usize>,
    removing: bool,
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
        Self {
            root,
            previous,
            definition,
            problem,
            inspect: None,
            removing: false,
            preview: None,
        }
    }
}

fn action(a: FactoryAct) -> Act {
    Act::Factory(a)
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
                    Disable => page.removing = true,
                    ConfirmDisable if page.removing => {
                        self.store.set_factory(root, None, Some(&page.previous))?;
                        self.pop(w, cx);
                        self.notice = Some("Factory disabled for new tasks.".into());
                    }
                    Back => {
                        page.removing = false;
                        page.preview = None;
                        page.inspect = None;
                    }
                    Inspect(i) => {
                        page.inspect = if page.inspect == Some(i) {
                            None
                        } else {
                            Some(i)
                        }
                    }
                    Import => {
                        let reviewed = page
                            .definition
                            .as_ref()
                            .context("Review the definition first.")?;
                        let file = Factory::load(&root.join(".shiftkiln"))?;
                        ensure!(
                            file.fingerprint == reviewed.fingerprint,
                            "Files changed. Reopen this page before enabling the factory."
                        );
                        self.store
                            .set_factory(root, Some(file), Some(&page.previous))?;
                        page.previous = reviewed.fingerprint.clone();
                        page.inspect = None;
                        self.notice=Some("Factory enabled for new tasks. Existing tasks keep their instructions.".into());
                    }
                    Plan(i) => {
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
                            "Reopen the updated factory."
                        );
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
                            "Reopen the updated factory."
                        );
                        page.preview = Some(one);
                    }
                    Queue => {
                        let plan = page.preview.as_ref().context("Preview a suite first.")?;
                        let run = format!("desktop-{}", jiff::Timestamp::now().as_millisecond());
                        let ids = self.store.queue_replay(plan, &run)?;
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
                if !matches!(a, Inspect(_)) {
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
                            .selected(selected)
                            .aria_toggled(selected.into())
                            .bg(rgb(if selected { TINT } else { WHITE }))
                            .border_color(rgb(if selected { TEAL } else { FIELD }))
                            .when(selected, |b| b.child(icon(CHECK, 14., TEAL)))
                            .child(
                                label(r.name.clone(), 14., if selected { TEAL } else { INK })
                                    .max_w(px(148.))
                                    .truncate(),
                            )
                        })),
                );
        if let Some(r) = f.routes.iter().find(|r| &r.name == chosen) {
            body = body.child(small(format!(
                "{} → local checks → {}",
                r.implement_worker, r.review_worker
            )));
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
        if let (Some(preview), Some(f)) = (&page.preview, &page.definition) {
            return self.replay_preview(preview, f, cx);
        }
        let mut body = col().gap(px(16.)).child(
            row().child(
                button("back", "Back to Settings", Act::Home, cx)
                    .px(px(0.))
                    .child(icon(BACK, 14., TEAL))
                    .child("Settings"),
            ),
        );
        let title = page
            .definition
            .as_ref()
            .map_or("Project workflow", |f| &f.name);
        let status = if page.active() {
            "ACTIVE"
        } else if page.previous.is_empty() {
            "PREVIEW"
        } else {
            "NEW VERSION"
        };
        let mut header = col()
            .gap(px(8.))
            .bg(rgb(NIGHT))
            .rounded(px(12.))
            .p(px(18.))
            .child(eyebrow(format!("OPEN FACTORY   /   {status}"), MINT))
            .child(bold(title.to_owned(), 24., WHITE).font_family("Georgia"));
        if let Some(f) = &page.definition {
            header = header.child(label(
                format!(
                    "{}  ·  v{}  ·  {}",
                    f.repository,
                    f.schema_version,
                    f.fingerprint.get(..10).unwrap_or("unknown")
                ),
                14.,
                MIST,
            ));
        }
        body = body.child(header);
        if let Some(problem) = &page.problem {
            body = body.child(label(problem.clone(), 14., AMBER));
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
                        .child(secondary("keep-factory", "Keep active", action(Back), cx))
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
        if !page.active() {
            let warning = "Review the instructions below. New tasks can send them to your selected provider and to OpenAI for review. Your checks and usage limits stay local.";
            body = body
                .child(label(warning, 14., AMBER))
                .child(row().child(primary(
                    "import-factory",
                    "Use this factory",
                    action(Import),
                    cx,
                )));
        }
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
                    .child(bold(r.name.clone(), 15., INK).flex_1().truncate())
                    .child(small(
                        r.implementer.map_or("Owner default", Provider::label),
                    )),
                )
                .child(small(format!(
                    "{} → checks → {} · Codex",
                    r.implement_worker, r.review_worker
                )));
            if let Some(q) = &r.gate {
                item = item.child(label(format!("Owner approval · {q}"), 14., AMBER));
            }
            if open {
                item = item
                    .child(bold("Implementation", 14., INK))
                    .child(hint(r.implementation.clone()))
                    .child(bold("Independent review", 14., INK))
                    .child(hint(r.review.clone()));
            }
            body = body.child(item).child(line());
        }
        if !f.suites.is_empty() {
            body = body
                .child(section("Benchmarks"))
                .child(hint(if page.active() {
                    "Preview a replay from its original commit. Only queueing starts new work."
                } else {
                    "Enable this factory to preview its cases."
                }));
            let mut i = 0;
            for (id, suite) in &f.suites {
                let mut choices = row().gap(px(7.)).flex_wrap();
                for v in &suite.variants {
                    choices = choices.child(
                        button(
                            ("plan-replay", i),
                            format!("Preview {id} · {}", v.name),
                            action(Plan(i)),
                            cx,
                        )
                        .disabled(!page.active())
                        .bg(rgb(TINT))
                        .text_color(rgb(TEAL))
                        .child(
                            bold(format!("Preview {}", v.name), 14., TEAL)
                                .max_w(px(200.))
                                .truncate(),
                        ),
                    );
                    i += 1;
                }
                body = body.child(
                    col()
                        .gap(px(8.))
                        .child(bold(
                            format!(
                                "{} · {} {}",
                                suite.name,
                                suite.cases.len(),
                                if suite.cases.len() == 1 {
                                    "case"
                                } else {
                                    "cases"
                                }
                            ),
                            15.,
                            INK,
                        ))
                        .child(choices),
                );
            }
        }
        let mut recent = self
            .state
            .tasks
            .iter()
            .rev()
            .filter(|t| t.project.root == page.root)
            .filter_map(|t| t.benchmark.as_ref().map(|b| (t, b)))
            .take(6)
            .peekable();
        if recent.peek().is_some() {
            body = body.child(section("Recent replays"));
            for (i, (t, b)) in recent.enumerate() {
                let label_text = format!("#{} · {} / {}", t.id, b.variant, b.case);
                let calls = b.calls();
                let state = t.status_label(self.state.is_active(t.id));
                body = body.child(
                    col()
                        .gap(px(3.))
                        .child(
                            button(
                                ("open-replay", i),
                                label_text.clone(),
                                Act::Go(Screen::Detail(t.id)),
                                cx,
                            )
                            .w_full()
                            .justify_start()
                            .px(px(0.))
                            .child(bold(label_text, 14., TEAL).flex_1().truncate()),
                        )
                        .child(small(format!(
                            "{state} · {calls} model calls · {} repairs · {}",
                            b.stats.revisions,
                            duration(b.stats.elapsed_ms / 1000)
                        ))),
                );
            }
        }
        if !page.previous.is_empty() {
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
            "Queue this case"
        } else {
            "Queue these cases"
        };
        let back = button("back-factory", "Back to factory", action(Back), cx)
            .child(icon(BACK, 14., TEAL))
            .child("Factory");
        let version = plan.fingerprint.get(..10).unwrap_or("unknown");
        let checks = plan.checks.get(..10).unwrap_or("unknown");
        let mut body = col().gap(px(16.))
            .child(row().child(back))
            .child(heading("Preview replay"))
            .child(bold(format!("{}  /  {}",plan.suite,plan.variant),16.,INK))
            .child(hint("Each case gets a new branch at the saved commit. Your checks and usage limits apply."))
            .child(small(format!("Factory {version}  ·  Checks {checks}")));
        for (i, t) in plan.tasks.iter().enumerate() {
            body = body.child(line()).child(
                col()
                    .gap(px(5.))
                    .child(bold(t.title.clone(), 16., INK))
                    .child(mono(
                        format!("{}  ·  {}", t.base.get(..10).unwrap_or("unknown"), t.route),
                        TEAL,
                    ))
                    .when(t.requires_acceptance, |s| {
                        s.child(label(
                            "Approval required before dependent work.",
                            14.,
                            AMBER,
                        ))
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
        body.child(line())
            .child(label(recipients, 14., AMBER))
            .child(row().child(primary("queue-replay", title, action(Queue), cx)))
    }

    pub(super) fn workflow_detail(&self, t: &Task, cx: &Context<Self>) -> Div {
        let mut body = col().gap(px(7.));
        if let Some(f) = &t.factory {
            body = body.child(mono(
                format!(
                    "{}  /  {}  ·  {}",
                    f.name,
                    f.route.name,
                    f.fingerprint.get(..10).unwrap_or("unknown")
                ),
                TEAL,
            ));
        }
        if let Some(b) = &t.benchmark {
            body = body
                .child(bold(
                    format!("Replay · {} / {} · {}", b.suite, b.case, b.run),
                    15.,
                    INK,
                ))
                .child(small(format!(
                    "{} · {} checks · {} repairs · {} model calls",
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
