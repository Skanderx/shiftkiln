//! Forms keep the release action, recipient and cancellation in view.
use super::*;
use crate::Project;
use gpui::{Div, Role};

fn columns(width: f32, left: Div, right: Div) -> Div {
    if width >= 820. {
        row()
            .items_start()
            .gap(px(35.))
            .child(left.flex_1())
            .child(right.w(px((width * 0.38).min(375.))).flex_none())
    } else {
        col().gap(px(22.)).child(left).child(right)
    }
}

fn section_title(number: &'static str, title: &'static str) -> Div {
    row()
        .gap(px(10.))
        .child(eyebrow(number, RUST))
        .child(section(title))
}

fn repo_summary(p: &Project) -> Div {
    col()
        .gap(px(4.))
        .child(
            row()
                .gap(px(7.))
                .child(icon(FOLDER, 16., TEAL))
                .child(bold(p.name(), 15., INK).flex_1()),
        )
        .child(small(p.root.display().to_string()))
        .when_some(p.quick.as_ref(), |s, q| {
            s.child(small(format!("Quick check · {q}")))
        })
        .child(small(format!("Full check · {}", p.check)))
        .when(p.share_check_hints, |s| {
            s.child(label(
                "The implementer can receive failure hints.",
                13.,
                AMBER,
            ))
        })
}

fn connected_project(
    p: &Project,
    index: usize,
    active: Option<&crate::Factory>,
    cx: &Context<Panel>,
) -> Div {
    repo_summary(p)
        .when_some(p.try_command.as_ref(), |s, cmd| {
            s.child(small(format!("Try · {cmd}")))
        })
        .child(
            row()
                .flex_wrap()
                .gap(px(14.))
                .child(
                    button(
                        ("configure-try", index),
                        format!("Set Try command for {}", p.name()),
                        Act::Review(ReviewAct::Configure(index)),
                        cx,
                    )
                    .text_color(rgb(TEAL))
                    .px(px(0.))
                    .child(icon(PLAY, 14., TEAL))
                    .child(if p.try_command.is_some() {
                        "Edit Try command"
                    } else {
                        "Set up Try"
                    }),
                )
                .child(
                    button(
                        ("factory", index),
                        format!("Open factory for {}", p.name()),
                        Act::Factory(FactoryAct::Open(index)),
                        cx,
                    )
                    .text_color(rgb(TEAL))
                    .px(px(0.))
                    .child(icon(BRANCH, 14., TEAL))
                    .child(if active.is_some() {
                        "View factory"
                    } else {
                        "Review factory"
                    }),
                ),
        )
        .when_some(active, |s, f| {
            s.child(small(format!("{} · {} workflows", f.name, f.routes.len())))
        })
}

impl Panel {
    pub(super) fn form_footer(&self, width: f32, cx: &Context<Self>) -> Div {
        let title = match self.screen {
            Screen::Add => "Add to queue",
            Screen::Feedback => "Preview fix",
            Screen::Launcher => "Save command",
            Screen::Repository => "Connect repository",
            _ => "Save settings",
        };
        let compact = width < 745.;
        let changed = self.screen == Screen::Add && self.implementer != self.state.implementer;
        let pad = if width < 530. {
            14.
        } else if width < 920. {
            22.
        } else {
            32.
        };
        let mut content = col()
            .w_full()
            .max_w(px(
                if matches!(
                    self.screen,
                    Screen::Repository | Screen::Feedback | Screen::Launcher
                ) {
                    838.
                } else {
                    1100.
                },
            ))
            .gap(px(9.))
            .px(px(pad))
            .py(px(if compact { 10. } else { 14. }));
        let cancel = button("back", "Cancel", Act::CancelForm, cx)
            .px(px(9.))
            .child("Cancel");
        let buttons = row().gap(px(8.)).flex_none().child(cancel).child(
            primary("save", title, Act::Save, cx)
                .disabled(changed)
                .aria_keyshortcuts("Meta+Enter")
                .when(!compact, |s| s.child(label("⌘↩", 13., WHITE))),
        );
        if changed {
            let provider = self.state.implementer.label();
            let text = format!(
                "This draft uses {}. The default changed to {provider}.",
                self.implementer.label()
            );
            let adopt = format!("Use {provider} for this draft");
            content = content.child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .justify_between()
                    .child(
                        label(text.clone(), 14., AMBER)
                            .id("recipient-change")
                            .role(Role::Alert)
                            .aria_label(text),
                    )
                    .child(
                        button(
                            "adopt-implementer",
                            adopt.clone(),
                            Act::Implementer(self.state.implementer),
                            cx,
                        )
                        .bg(rgb(WHITE))
                        .border_color(rgb(AMBER))
                        .child(adopt),
                    ),
            );
        }
        if self.screen == Screen::Add {
            let disclosure = match self.implementer {
                Provider::Claude => {
                    "Claude implements. Codex reviews. Task and project context may go to Anthropic and OpenAI."
                }
                Provider::Codex => {
                    "Codex implements and reviews separately. Task and project context may go to OpenAI."
                }
            };
            content = content.child(if compact {
                col()
                    .gap(px(7.))
                    .child(small(disclosure))
                    .child(row().justify_end().child(buttons))
            } else {
                row()
                    .gap(px(18.))
                    .justify_between()
                    .child(col().flex_1().child(hint(disclosure)))
                    .child(buttons)
            });
        } else {
            content = content.child(row().justify_end().child(buttons));
        }
        col()
            .flex_none()
            .bg(rgb(if changed { WARM } else { WHITE }))
            .items_center()
            .child(line())
            .child(content)
    }

    fn limit_field(&self, provider: Provider, cx: &Context<Self>) -> Div {
        let (name, input) = if provider == Provider::Claude {
            ("Claude (%)", &self.form.claude_limit)
        } else {
            ("Codex (%)", &self.form.codex_limit)
        };
        let limit = input
            .read(cx)
            .value()
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=100).contains(n));
        let peak = self.state.quota(provider).usage.as_ref().and_then(|u| {
            u.windows
                .iter()
                .filter(|m| m.resets_at.is_none_or(|t| t > now()))
                .map(|m| m.used)
                .max()
        });
        let body = col().flex_1().gap(px(6.)).child(field(name, input, cx));
        match (limit, peak) {
            (Some(limit), Some(used)) => {
                let ink = if used >= limit { AMBER } else { TEAL };
                let text = if used >= limit {
                    format!("{used}% · limit hit")
                } else {
                    format!("{used}% peak")
                };
                body.child(
                    row()
                        .gap(px(6.))
                        .child(print::cone(used, limit, ink))
                        .child(label(text, 13., ink)),
                )
            }
            (None, _) => body.child(label("Enter 1 to 100", 13., RED)),
            _ => body,
        }
    }

    pub(super) fn settings(&self, width: f32, cx: &Context<Self>) -> Div {
        let policy = "A provider waits when any window reaches its limit. Calls already running can go over. The worker checks again after reset.";
        let left = col()
            .gap(px(if width < 430. { 8. } else { 12. }))
            .child(section_title("01", "Who implements new tasks?"))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(choice(
                        "implement-claude",
                        "Claude Code",
                        self.implementer == Provider::Claude,
                        Act::Implementer(Provider::Claude),
                        cx,
                    ))
                    .child(choice(
                        "implement-codex",
                        "Codex",
                        self.implementer == Provider::Codex,
                        Act::Implementer(Provider::Codex),
                        cx,
                    )),
            )
            .child(hint(
                "Codex reviews every change. Queued tasks keep their implementer.",
            ))
            .child(bold("Independent tasks", 14., INK))
            .child(row().flex_wrap().gap(px(8.))
                .child(choice("serial-tasks", "One at a time", !self.parallel, Act::Parallel(false), cx))
                .child(choice("parallel-tasks", "Up to two", self.parallel, Act::Parallel(true), cx)))
            .child(hint("Each task has its own Git branch. An agent can work while another branch runs checks. Each provider handles one call at a time."))
            .child(line())
            .child(section_title("02", "Usage limits"))
            .child(
                row()
                    .items_start()
                    .gap(px(14.))
                    .max_w(px(465.))
                    .child(self.limit_field(Provider::Claude, cx))
                    .child(self.limit_field(Provider::Codex, cx)),
            )
            .child(hint(policy));
        let range = if self.custom {
            format!(
                "{}-{}",
                self.form.start.read(cx).value().trim(),
                self.form.end.read(cx).value().trim()
            )
            .parse::<Schedule>()
            .ok()
        } else {
            None
        };
        let guidance = if self.custom {
            "Use local 24-hour time. Overnight shifts are supported. Keep the app or worker running and your Mac awake."
        } else {
            "Keep the app or worker running and your Mac awake. Steps in progress can finish after hours."
        };
        let right = col()
            .gap(px(12.))
            .child(section_title("03", "Work hours"))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(choice(
                        "always",
                        "All hours",
                        !self.custom,
                        Act::Hours(false),
                        cx,
                    ))
                    .child(choice(
                        "hours",
                        "Set hours",
                        self.custom,
                        Act::Hours(true),
                        cx,
                    )),
            )
            .when(self.custom, |s| {
                s.child(
                    row()
                        .items_start()
                        .gap(px(12.))
                        .max_w(px(420.))
                        .child(field("Start time", &self.form.start, cx))
                        .child(field("End time", &self.form.end, cx)),
                )
            })
            .child(if self.custom && range.is_none() {
                label(
                    "Use different start and end times, like 22:00 and 07:00.",
                    14.,
                    RED,
                )
            } else {
                shift::preview(&self.hours, range.as_ref())
            })
            .child(hint(guidance));
        let changed = self.settings_start != self.state.preferences() && self.error.is_none();
        col()
            .gap(px(if width < 430. { 14. } else { 22. }))
            .child(heading("Settings"))
            .when(changed, |s| {
                let why = "Settings changed elsewhere. Saving keeps outside changes to fields you didn’t edit.";
                let note = label(why, 14., AMBER)
                    .id("changed-settings")
                    .role(Role::Status)
                    .aria_label(why);
                let banner = row()
                    .flex_wrap()
                    .gap(px(9.))
                    .p(px(12.))
                    .bg(rgb(WARM))
                    .rounded(px(7.))
                    .child(note)
                    .child(secondary("reload", "Reload settings", Act::ReloadSettings, cx));
                s.child(banner)
            })
            .child(columns(width, left, right))
            .child(line())
            .child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .justify_between()
                    .child(section("Repositories"))
                    .child(
                        secondary(
                            "settings-repo",
                            "Connect repository",
                            Act::Go(Screen::Repository),
                            cx,
                        )
                        .child(icon(ADD, 15., TEAL)),
                    ),
            )
            .when(self.state.projects.is_empty(), |s| {
                s.child(hint(
                    "Connect a local Git project to queue your first task.",
                ))
            })
            .children(self.state.projects.iter().enumerate().map(|(i,p)| connected_project(p,i,self.state.factories.get(&p.root),cx)))
    }

    pub(super) fn connect(&self, width: f32, cx: &Context<Self>) -> Div {
        let trust = "Checks and Try run with your permissions and can execute agent-edited code.";
        let hints = "If enabled, a failed check can send up to 1 KiB from SHIFTKILN_HINT_FILE to the implementer. Keep secrets out of this file.";
        let warning = row()
            .items_start()
            .gap(px(10.))
            .p(px(13.))
            .rounded(px(8.))
            .bg(rgb(WARM))
            .child(icon(ALERT, 19., AMBER))
            .child(
                col()
                    .flex_1()
                    .gap(px(3.))
                    .child(bold("Choose a repository you trust", 14., AMBER))
                    .child(label(trust, 14., AMBER)),
            );
        let path = row()
            .items_end()
            .gap(px(9.))
            .child(field("Repository folder (required)", &self.form.path, cx))
            .child(
                secondary("browse", "Browse…", Act::Browse, cx)
                    .min_h(px(42.))
                    .when(width >= 500., |s| s.child(icon(FOLDER, 15., TEAL))),
            );
        let entered = self.form.path.read(cx).value();
        let folder = col()
            .gap(px(5.))
            .child(path)
            .when(!entered.is_empty(), |s| s.child(label(entered, 14., INK)))
            .child(small(
                "Choose a Git checkout with at least one commit. Tasks start from committed files.",
            ));
        // Measure after the path and feedback banner have wrapped. Only reveal
        // on a focus or validation request so manual scrolling stays possible.
        let reveal = self.reveal_command.take();
        let command = |name: &'static str, input: &Entity<InputState>| {
            let id = input.entity_id();
            let group = col().gap(px(5.)).child(field(name, input, cx)).when(
                self.invalid_command == Some(id),
                |s| {
                    s.when_some(self.error.clone(), |s, error| {
                        s.child(label(error, 14., RED).debug_selector(|| "command-error".into()))
                    })
                },
            );
            let scroll = self.scroll.clone();
            let anchor =
                (reveal == Some(id)).then(|| gpui::ScrollAnchor::for_handle(scroll.clone()));
            div()
                .min_w_0()
                .flex_1()
                .child(group.id(name).anchor_scroll(anchor.clone()))
                .when_some(anchor, |s, anchor| {
                    s.on_children_prepainted(move |children, w, cx| {
                        let viewport = scroll.bounds();
                        let bounds = children[0];
                        if bounds.top() < viewport.top() || bounds.bottom() > viewport.bottom() {
                            anchor.scroll_to(w, cx);
                            w.on_next_frame(|w, _| w.refresh());
                        }
                    })
                })
        };
        let check = command("Full check (required)", &self.form.check);
        let quick = command("Quick check (optional)", &self.form.quick);
        let checks = if width >= 620. {
            row().gap(px(16.)).child(check).child(quick)
        } else {
            col().gap(px(15.)).child(check).child(quick)
        };
        let checks = col()
            .gap(px(6.))
            .child(checks)
            .when(self.suggested_check, |s| {
                s.child(bold("Review the suggested full check for this folder.", 14., INK))
            })
            .child(small(
                "Quick check runs first if set. Use one command per field or a trusted script for multiple steps.",
            ));
        let launcher = col()
            .gap(px(6.))
            .child(command("Try command (optional)", &self.form.launcher))
            .child(small(
                "Runs in the finished task’s folder only when you choose Try during review.",
            ));
        let share = button(
            "share-hints",
            "Share failure hints with the implementer",
            Act::ShareHints(!self.share_hints),
            cx,
        )
        .selected(self.share_hints)
        .aria_toggled(self.share_hints.into())
        .border_color(rgb(FIELD))
        .when(self.share_hints, |s| {
            s.bg(rgb(TINT)).child(icon(CHECK, 15., TEAL))
        })
        .child(if self.share_hints {
            "Share failure hints · On"
        } else {
            "Share failure hints · Off"
        });
        col()
            .gap(px(13.))
            .child(heading("Connect repository"))
            .child(warning)
            .child(folder)
            .child(checks)
            .child(launcher)
            .child(line())
            .child(
                col()
                    .gap(px(6.))
                    .child(
                        row()
                            .gap(px(10.))
                            .flex_wrap()
                            .child(share)
                            .child(hint("Check logs stay local.")),
                    )
                    .child(label(
                        hints,
                        13.,
                        if self.share_hints { AMBER } else { MUTED },
                    )),
            )
    }

    fn selected_repository(&self, cx: &Context<Self>) -> Div {
        let project = self
            .state
            .projects
            .iter()
            .find(|p| Some(&p.root) == self.project.as_ref());
        let name = project.map_or_else(|| "Choose a repository".to_owned(), Project::name);
        let choices = self.state.projects.iter().enumerate().map(|(i, p)| {
            let selected = Some(&p.root) == self.project.as_ref();
            button(
                ("select", i),
                format!("Select {}", p.root.display()),
                Act::Project(i),
                cx,
            )
            .selected(selected)
            .aria_toggled(selected.into())
            .w_full()
            .justify_start()
            .when(selected, |s| s.bg(rgb(TINT)))
            .child(
                col()
                    .flex_1()
                    .gap(px(3.))
                    .child(bold(p.name(), 14., INK))
                    .child(small(p.root.display().to_string())),
            )
            .when(selected, |s| s.child(icon(CHECK, 16., TEAL)))
        });
        let multiple = self.state.projects.len() > 1;
        let ambiguous = self
            .state
            .projects
            .iter()
            .filter(|p| p.name() == name)
            .count()
            > 1;
        let path = project
            .map(|p| p.root.display().to_string())
            .unwrap_or_default();
        col()
            .gap(px(8.))
            .child(
                button(
                    "repositories",
                    format!("Repository {name}. {path}. Show repository details"),
                    Act::Repositories,
                    cx,
                )
                .w_full()
                .gap(px(7.))
                .justify_start()
                .px(px(8.))
                .selected(self.repositories)
                .aria_expanded(self.repositories)
                .border_color(rgb(FIELD))
                .child(icon(FOLDER, 17., TEAL))
                .child(bold(name, 15., INK).truncate().flex_1())
                .child(
                    small(if self.repositories {
                        "Close"
                    } else if multiple {
                        "Change"
                    } else {
                        "Details"
                    })
                    .flex_none(),
                )
                .child(icon(if self.repositories { UP } else { DOWN }, 14., TEAL)),
            )
            .when(self.repositories && multiple, |s| s.children(choices))
            .when(self.repositories && !multiple, |s| {
                s.when_some(project, |s, p| s.child(repo_summary(p)))
            })
            .when(ambiguous && !self.repositories, |s| s.child(small(path)))
    }

    pub(super) fn add(&self, width: f32, cx: &Context<Self>) -> Div {
        let fields = col()
            .gap(px(15.))
            .child(field("Task title", &self.form.title, cx))
            .child(area("Task context (optional)", &self.form.instructions, cx))
            .child(area(
                "Acceptance criteria (optional)",
                &self.form.acceptance,
                cx,
            ));
        let has_workflow =
            self.selected_factory().is_some() || !self.factory_ui.expected.is_empty();
        let repository = self
            .selected_repository(cx)
            .when(has_workflow, |s| s.child(self.route_picker(cx)));
        let value = self.form.after.read(cx).value();
        let title = if self.dependency || value.trim().is_empty() {
            "Build on an earlier task".to_string()
        } else {
            format!("Build on #{}", value.trim().trim_start_matches('#'))
        };
        let after = col().gap(px(7.)).when(!self.state.tasks.is_empty(), |s| {
            s.child(
                button("dependency", title.clone(), Act::Dependency, cx)
                    .w_full()
                    .justify_start()
                    .gap(px(7.))
                    .px(px(6.))
                    .aria_expanded(self.dependency)
                    .child(icon(BRANCH, 16., TEAL))
                    .child(bold(title, 14., TEAL).flex_1().truncate())
                    .child(icon(if self.dependency { UP } else { DOWN }, 14., TEAL)),
            )
            .when(self.dependency, |s| {
                s.child(field("Task numbers (optional)", &self.form.after, cx))
                    .child(small(
                        "Separate task numbers with commas. Multiple branches need a combined commit before work starts.",
                    ))
            })
            .when(!self.dependency && value.trim().is_empty(), |s| {
                s.child(small(if self.state.parallel {
                    "Starts on its own branch and can run alongside independent work."
                } else {
                    "Starts on its own branch. Choose a task only if you need its changes."
                }))
            })
        });
        let mut content = col().gap(px(19.)).child(heading("New task"));
        if width >= 820. {
            let aside = col()
                .gap(px(10.))
                .child(bold("Repository", 14., INK))
                .child(repository)
                .when(!self.state.tasks.is_empty(), |s| {
                    s.child(line()).child(after)
                })
                .child(self.guide_options(cx));
            content = content.child(columns(width, fields, aside));
        } else {
            content = content
                .child(repository)
                .child(fields)
                .child(after)
                .child(self.guide_options(cx));
        }
        content
    }
}
