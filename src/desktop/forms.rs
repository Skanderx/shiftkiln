//! Forms keep the release action, recipient and cancellation in view.
use super::*;
use crate::Project;
use gpui::{Div, Role};

/// Reveal on a focus change only, after the labels above the field wrap.
/// Keeping the adjustment in this frame also lets a subsequent Tab win.
pub(super) fn reveal_field(scroll: &ScrollHandle, group: impl IntoElement, reveal: bool) -> Div {
    let scroll = scroll.clone();
    div().min_w_0().child(group).when(reveal, |s| {
        s.on_children_prepainted(move |children, w, _| {
            let viewport = scroll.bounds();
            let bounds = children[0];
            if bounds.top() < viewport.top() || bounds.bottom() > viewport.bottom() {
                let mut offset = scroll.offset();
                offset.y += viewport.top() - bounds.top();
                scroll.set_offset(offset);
                w.on_next_frame(|w, _| w.refresh());
            }
        })
    })
}

pub(super) fn columns(width: f32, left: Div, right: Div) -> Div {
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
    let launch = if p.try_command.is_some() {
        "Edit Try command"
    } else {
        "Set up Try"
    };
    let factory = if active.is_some() {
        "View factory"
    } else {
        "Review factory"
    };
    repo_summary(p)
        .when_some(p.try_command.as_ref(), |s, cmd| {
            s.child(small(format!("Try · {cmd}")))
        })
        .child(
            row()
                .flex_wrap()
                .gap(px(10.))
                .child(
                    button(
                        ("configure-try", index),
                        format!("{launch} for {}", p.name()),
                        Act::Review(ReviewAct::Configure(index)),
                        cx,
                    )
                    .text_color(rgb(TEAL))
                    .px(px(0.))
                    .child(launch),
                )
                .child(
                    button(
                        ("factory", index),
                        format!("{factory} for {}", p.name()),
                        Act::Factory(FactoryAct::Open(index)),
                        cx,
                    )
                    .text_color(rgb(TEAL))
                    .px(px(0.))
                    .child(factory),
                )
                .child(
                    button(
                        ("memory", index),
                        format!("Project memory for {}", p.name()),
                        Act::Memory(MemoryAct::Open(index)),
                        cx,
                    )
                    .text_color(rgb(TEAL))
                    .px(px(0.))
                    .child("Memory"),
                ),
        )
        .when_some(active, |s, f| {
            s.child(small(format!("{} · {} workflows", f.name, f.routes.len())))
        })
}

pub(super) fn prerequisites(input: &str) -> Result<Vec<u64>> {
    if input.trim().is_empty() {
        return Ok(Vec::new());
    }
    input
        .split(',')
        .map(|id| {
            id.trim().trim_start_matches('#').parse::<u64>().context(
                "Separate task numbers with commas, or clear the field for an independent branch.",
            )
        })
        .collect()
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
        let changed = self.screen == Screen::Add && self.changed_agents();
        let width = super::panels::form_width(self.screen, width);
        let pad = super::panels::page_pad(width);
        let mut content = col()
            .w_full()
            .max_w(px(width))
            .gap(px(9.))
            .px(px(pad))
            .py(px(if compact { 8. } else { 12. }));
        let cancel = secondary("back", "Cancel", Act::CancelForm, cx);
        let buttons = row().gap(px(8.)).flex_none().child(cancel).child(
            primary("save", title, Act::Save, cx)
                .disabled_when(changed)
                .aria_keyshortcuts("Meta+Enter")
                .when(!compact, |s| s.child(label("⌘↩", 13., WHITE))),
        );
        if changed {
            let provider = self.state.implementer.label();
            let (text, adopt) = if self.agents != self.state.agents {
                (
                    format!(
                        "New defaults · {provider} · {} · research {}. Confirm before queuing.",
                        self.state.agents.review.label(),
                        if self.state.agents.research {
                            "on"
                        } else {
                            "off"
                        }
                    ),
                    "Use new settings".to_string(),
                )
            } else {
                (
                    format!(
                        "Draft uses {}. Confirm the new default ({provider}) before queuing.",
                        self.implementer.label()
                    ),
                    format!("Use {provider} for this draft"),
                )
            };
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
            let disclosure = self.disclosure(cx);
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
            .bg(rgb(if changed { WARM } else { PAPER }))
            .items_center()
            .child(line())
            .child(content)
    }

    fn draft_limit(input: &Entity<InputState>, cx: &App) -> Option<u8> {
        input
            .read(cx)
            .value()
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=100).contains(n))
    }

    fn draft_hours(
        &self,
        cx: &App,
    ) -> Result<Option<Schedule>, (&Entity<InputState>, &'static str)> {
        if !self.custom {
            return Ok(None);
        }
        let start = self.form.start.read(cx).value();
        let end = self.form.end.read(cx).value();
        let (start, end) = (start.trim(), end.trim());
        // Schedule remains authoritative. Only diagnose the field on failure.
        format!("{start}-{end}")
            .parse::<Schedule>()
            .map(Some)
            .map_err(|_| {
                if start.len() != 5 || jiff::civil::Time::strptime("%H:%M", start).is_err() {
                    (&self.form.start, "Enter a start time from 00:00 to 23:59.")
                } else if start == end {
                    (
                        &self.form.end,
                        "Choose a different end time or select All hours.",
                    )
                } else {
                    (&self.form.end, "Enter an end time from 00:00 to 23:59.")
                }
            })
    }

    pub(super) fn settings_draft(&self, cx: &App) -> Result<Preferences, Entity<InputState>> {
        let limit =
            |input: &Entity<InputState>| Self::draft_limit(input, cx).ok_or_else(|| input.clone());
        Ok(Preferences {
            implementer: self.implementer,
            agents: self.agents,
            claude_review_fallback: self.claude_review_fallback,
            foreman: self.foreman,
            parallel: self.parallel,
            claude_limit: limit(&self.form.claude_limit)?,
            codex_limit: limit(&self.form.codex_limit)?,
            schedule: self.draft_hours(cx).map_err(|(field, _)| field.clone())?,
        })
    }

    fn settings_field(
        &self,
        id: &'static str,
        name: &'static str,
        input: &Entity<InputState>,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let anchor = self
            .settings_validation
            .as_ref()
            .and_then(|(field, anchor)| (field == input).then(|| anchor.clone()));
        field(name, input, cx).id(id).anchor_scroll(anchor)
    }

    fn limit_field(&self, provider: Provider, cx: &Context<Self>) -> Div {
        let (name, id, input) = match provider {
            Provider::Claude => ("Claude (%)", "claude-limit", &self.form.claude_limit),
            Provider::Codex => ("Codex (%)", "codex-limit", &self.form.codex_limit),
        };
        let limit = Self::draft_limit(input, cx);
        let quota = self.state.quota(provider);
        let saved = quota.limit;
        let peak = quota.usage.as_ref().and_then(|u| {
            u.windows
                .iter()
                .filter(|m| m.resets_at.is_none_or(|t| t > now()))
                .map(|m| m.used)
                .max()
        });
        let body = col()
            .flex_1()
            .gap(px(6.))
            .child(self.settings_field(id, name, input, cx))
            .when(limit != Some(saved), |s| {
                s.child(bold(format!("Saved · {saved}%"), 13., INK))
            });
        match (limit, peak) {
            (Some(limit), Some(used)) => {
                let ink = if used >= limit { AMBER } else { TEAL };
                let text = if used >= limit {
                    format!("{used}% peak · at or above {limit}%")
                } else {
                    format!("{used}% peak · below {limit}%")
                };
                body.child(
                    row()
                        .gap(px(6.))
                        .child(print::cone(used, limit, ink))
                        .child(label(text, 13., ink)),
                )
            }
            (None, _) => body.child(
                label("Enter a whole number from 1 to 100.", 13., RED)
                    .id(format!("{id}-error"))
                    .role(Role::Alert)
                    .aria_label(format!(
                        "{} limit. Enter a whole number from 1 to 100.",
                        provider.label()
                    )),
            ),
            _ => body.child(small("No current reading")),
        }
    }

    pub(super) fn settings(&self, width: f32, cx: &Context<Self>) -> Div {
        let saved = self.state.preferences();
        let saved_hours = super::shift::hours(saved.schedule.as_ref());
        let slots = if saved.parallel {
            "Up to two tasks"
        } else {
            "One task at a time"
        };
        let left = col()
            .gap(px(8.))
            .child(section_title("01", "Implementer for new tasks"))
            .child(self.implementer_choices(cx))
            .child(line())
            .child(
                row()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(section_title("02", "Review"))
                    .child(small("Local checks still apply.")),
            )
            .child(self.review_choices(cx))
            .child(self.review_fallback_choices(cx))
            .child(line())
            .child(
                row()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(section_title("03", "Codebase research"))
                    .child(small("You can change this per task.")),
            )
            .child(self.research_choices(cx))
            .child(line())
            .child(section_title("04", "Foreman"))
            .child(self.foreman_choices(cx))
            .when(
                self.compare_settings || self.foreman != Foreman::Local,
                |s| {
                    s.child(small(
                        "Questions need an idle provider. Local status is always available.",
                    ))
                },
            );
        let range = self.draft_hours(cx);
        let right = col()
            .gap(px(8.))
            .child(section_title("05", "Independent tasks"))
            .child(self.parallel_choices(cx))
            .when(self.parallel || self.compare_settings, |s| {
                s.child(small("One check and one call per provider at a time."))
            })
            .child(line())
            .child(section_title("06", "Usage limits"))
            .child(small("Each provider waits if any usage window hits its limit."))
            .child(
                row()
                    .items_start()
                    .gap(px(14.))
                    .max_w(px(465.))
                    .child(self.limit_field(Provider::Claude, cx))
                    .child(self.limit_field(Provider::Codex, cx)),
            )
            .child(self.limit_guidance(
                Self::draft_limit(&self.form.claude_limit, cx),
                Self::draft_limit(&self.form.codex_limit, cx),
            ))
            .child(small("Calls can run over. Shiftkiln rechecks after reset."))
            .child(line())
            .child(section_title("07", "Daily hours"))
            .child(self.hours_choices(cx))
            .when(self.custom, |s| {
                s.child(small(
                    "Use local 24-hour time. A step may finish after closing.",
                ))
                .child(
                    row()
                        .items_start()
                        .gap(px(12.))
                        .max_w(px(420.))
                        .child(self.settings_field(
                            "settings-start",
                            "Start time",
                            &self.form.start,
                            cx,
                        ))
                        .child(self.settings_field("settings-end", "End time", &self.form.end, cx)),
                )
            })
            .when(range.as_ref().ok() != Some(&saved.schedule), |s| {
                s.child(bold(format!("Saved · {saved_hours}"), 13., INK))
            })
            .child(match range {
                Err((_, message)) => col().child(
                    label(message, 14., RED)
                        .id("hours-error")
                        .role(Role::Alert)
                        .aria_label(message),
                ),
                Ok(schedule) => {
                    let overnight = schedule.as_ref().is_some_and(|r| r.start > r.end);
                    let preview = if overnight {
                        "Overnight · ends the next day"
                    } else {
                        "Hours preview"
                    };
                    col()
                        .gap(px(6.))
                        .when(overnight || schedule != saved.schedule, |s| {
                            s.child(bold(preview, 14., INK))
                        })
                        .child(shift::preview(&self.hours, schedule.as_ref()))
                }
            })
            .child(hint(
                "Hours, limits, review fallback and parallel work apply to queued tasks. Keep the Mac and worker running.",
            ));
        let changed = self.settings_start != saved && self.error.is_none();
        let title = row()
            .flex_wrap()
            .gap(px(6.))
            .child(heading("Settings"))
            .when(self.dirty(cx), |s| {
                s.child(
                    bold("Unsaved changes", 14., AMBER)
                        .id("settings-dirty")
                        .role(Role::Status)
                        .aria_label("Unsaved changes"),
                )
            });
        let summary = col()
            .gap(px(4.))
            .child(
                row()
                    .items_start()
                    .gap(px(8.))
                    .justify_between()
                    .child(title)
                    .child(self.compare_button(cx)),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(px(4.))
                    .justify_between()
                    .child(hint(format!(
                        "Saved · {saved_hours} · {slots} · {} implements · {}",
                        saved.implementer.label(),
                        saved.agents.review.label()
                    )))
                    .child(small(
                        "Queued tasks keep their implementer and review mode.",
                    )),
            );
        col()
            .gap(px(if width < 430. { 12. } else { 16. }))
            .child(summary)
            .when(changed, |s| {
                let why = "Settings changed elsewhere. Save keeps changes to fields you left alone. Reload discards your edits.";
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
            .child(self.repository_guide(width))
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
        // Measure the field and its one dismissible alert together, after wrapping.
        // Only reveal on a focus or validation request so manual scrolling still works.
        let reveal = self.reveal_input.take();
        let repo_field = |name: &'static str, input: &Entity<InputState>, controls: Div| {
            let id = input.entity_id();
            let group =
                col()
                    .gap(px(5.))
                    .child(controls)
                    .when(self.invalid_repo_field == Some(id), |s| {
                        s.when_some(self.flash(cx), |s, alert| {
                            s.child(alert.debug_selector(|| "repository-error".into()))
                        })
                    });
            reveal_field(&self.scroll, group.id(name), reveal == Some(id)).flex_1()
        };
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
            .child(repo_field("folder", &self.form.path, path))
            .when(!entered.is_empty(), |s| s.child(label(entered, 14., INK)))
            .child(small(
                "Choose a Git checkout with at least one commit. Tasks start from committed files.",
            ));
        let command = |name: &'static str, input: &Entity<InputState>| {
            repo_field(name, input, field(name, input, cx))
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
                "Use one command per field or a trusted script. Both checks still run with same-session review.",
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
            .when(!self.repositories && project.is_some(), |s| {
                s.child(small(path).truncate())
            })
    }

    pub(super) fn add(&self, width: f32, cx: &Context<Self>) -> Div {
        let fields = col()
            .gap(px(15.))
            .when(width >= 820., |s| {
                s.child(field("Task title", &self.form.title, cx))
            })
            .child(area("Task context (optional)", &self.form.instructions, cx))
            .child(area(
                "Acceptance criteria (optional)",
                &self.form.acceptance,
                cx,
            ))
            .child(self.spec_picker(cx));
        let factory = self.selected_factory();
        let mut repository = self.selected_repository(cx);
        let mut header = row().flex_wrap().gap(px(10.)).child(heading("New task"));
        if factory.is_some() || !self.factory_ui.expected.is_empty() {
            repository = repository.child(self.route_picker(cx));
            if let Some(f) = factory.filter(|f| f.fingerprint == self.factory_ui.expected) {
                let chosen = &self.factory_ui.route;
                header = header.child(small(format!("{} · {chosen}", f.name)));
                let required = f
                    .routes
                    .iter()
                    .find(|r| &r.name == chosen)
                    .and_then(|r| r.implementer);
                if let Some(provider) = required.filter(|p| {
                    *p != self.implementer && self.implementer == self.state.implementer
                }) {
                    let alternative = f
                        .routes
                        .iter()
                        .find(|r| r.implementer.is_none_or(|p| p == self.implementer));
                    let next = match alternative {
                        Some(route) => format!(
                            "Select “{}” to keep {} as the implementer.",
                            route.name,
                            self.implementer.label()
                        ),
                        None => format!(
                            "All workflows require {}. Changing the implementer in Settings requires leaving this draft.",
                            provider.label()
                        ),
                    };
                    repository = repository.child(hint(next));
                }
            }
        } else {
            header = header.child(small("Standard workflow"));
        }

        let value = self.form.after.read(cx).value();
        let parents = value.trim();
        let title = if self.dependency {
            "Branch prerequisites".to_string()
        } else if parents.is_empty() {
            "Independent branch".to_string()
        } else {
            match prerequisites(parents) {
                Ok(ids) => format!(
                    "Build on {}",
                    ids.iter()
                        .map(|id| format!("#{id}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Err(_) => "Check prerequisite numbers".to_string(),
            }
        };
        let branch = col().gap(px(7.));
        let after = if self.state.tasks.is_empty() && parents.is_empty() {
            branch.child(bold("Independent branch", 14., INK))
        } else {
            branch.child(
                button("dependency", title.clone(), Act::Dependency, cx)
                    .w_full()
                    .justify_start()
                    .gap(px(7.))
                    .px(px(6.))
                    .aria_expanded(self.dependency)
                    .border_color(rgb(FIELD))
                    .child(icon(BRANCH, 16., TEAL))
                    .child(bold(title, 14., TEAL).flex_1())
                    .when(!self.dependency && parents.is_empty(), |s| s.child(small("Change")))
                    .child(icon(if self.dependency { UP } else { DOWN }, 14., TEAL)),
            )
            .when(self.dependency, |s| {
                s.child(field("Build on task (optional)", &self.form.after, cx))
                    .child(small(
                        "Enter task numbers from this repository, separated by commas. Leave blank for an independent branch.",
                    ))
            })
            .when(self.dependency || parents.contains(','), |s| {
                s.child(small("Multiple prerequisites need a combined commit before work starts."))
            })
            .when(!self.dependency && parents.is_empty(), |s| {
                s.child(small(if self.state.parallel {
                    "Can run in parallel with independent tasks."
                } else {
                    "Uses the current commit at queue time."
                }))
            })
        };
        let research = self.task_research.unwrap_or(self.agents.research);
        let scan = row()
            .flex_wrap()
            .gap(px(7.))
            .child(choice(
                "task-research",
                "Research first",
                research,
                Act::TaskResearch(!research),
                cx,
            ))
            .child(small(format!(
                "One extra {} call",
                self.implementer.light_model()
            )));
        let mut content = col()
            .gap(px(if width < 530. { 12. } else { 19. }))
            .child(header);
        if width >= 820. {
            let aside = col()
                .gap(px(10.))
                .child(bold("Repository", 14., INK))
                .child(repository)
                .child(after)
                .child(scan)
                .child(self.guide_options(cx));
            content = content.child(columns(width, fields, aside));
        } else {
            // The title receives keyboard focus immediately, even with a long workflow.
            content = content
                .child(field("Task title", &self.form.title, cx))
                .child(repository)
                .child(after)
                .child(fields)
                .child(scan)
                .child(self.guide_options(cx));
        }
        content
    }
}
