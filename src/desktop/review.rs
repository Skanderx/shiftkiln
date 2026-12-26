//! Review is part of the finished task, directly above its technical history.
use super::{Act::Review as action, *};
use crate::{FixPreview, HumanStatus, Screenshot, Task};
use ReviewAct::*;
use gpui::{Div, Role};

fn number(n: usize, checked: bool, ink: u32) -> Div {
    row()
        .size(px(24.))
        .flex_none()
        .justify_center()
        .rounded(px(12.))
        .border_1()
        .border_color(rgb(if checked { ink } else { FIELD }))
        .when(checked, |s| s.bg(rgb(ink)).child(icon(CHECK, 15., WHITE)))
        .when(!checked, |s| s.child(bold(n.to_string(), 13., ink)))
}

impl Panel {
    pub(super) fn launcher_form(&self, cx: &Context<Self>) -> Div {
        let Some(project) = &self.review_ui.launcher else {
            return col();
        };
        let command = self.form.launcher.read(cx).value();
        let stale = self.state.projects.iter().any(|current| {
            current.root == project.root && current.try_command != project.try_command
        });
        let status = match (project.try_command.as_deref(), command.trim()) {
            _ if stale => "The saved command changed. Cancel and reopen Try setup.",
            (None, "") => "Try is off. Type or choose an example.",
            (Some(_), "") => "Field cleared. Save to turn Try off.",
            (Some(saved), draft) if saved == draft && saved == command.as_str() => {
                "Try command saved."
            }
            _ => "Unsaved. Saving won’t run this command.",
        };
        let examples = self
            .review_ui
            .examples
            .iter()
            .enumerate()
            .filter(|(_, (_, _, cmd))| cmd.as_str() != command.as_str())
            .map(|(i, (id, name, cmd))| {
                button(
                    *id,
                    format!("Use {name} example. Fill Try command with {cmd}"),
                    action(Example(i)),
                    cx,
                )
                .w_full()
                .justify_start()
                .border_color(rgb(LINE))
                .bg(rgb(WHITE))
                .child(
                    col()
                        .flex_1()
                        .gap(px(2.))
                        .child(bold(format!("Use {name} example"), 14., INK))
                        .child(mono(cmd.clone(), TEAL)),
                )
                .child(icon(UP, 15., TEAL))
            });
        let editor = col()
            .gap(px(6.))
            .child(command_field("Try command", &self.form.launcher, cx))
            .child(
                hint(status)
                    .id("try-command-status")
                    .role(Role::Status)
                    .aria_label(status),
            )
            .when(!command.is_empty() || project.try_command.is_some(), |s| {
                s.child(
                    row()
                        .flex_wrap()
                        .gap(px(8.))
                        .when(!command.is_empty(), |s| {
                            s.child(secondary(
                                "clear-command",
                                "Clear command",
                                action(ClearCommand),
                                cx,
                            ))
                        })
                        .child(small("⌘Z to undo")),
                )
            });
        let warning =
            "Try runs code changed by the agent with your permissions. Use a trusted command.";
        col()
            .gap(px(12.))
            .child(heading("Set up Try"))
            .child(mono(project.root.display().to_string(), MUTED))
            .child(label(warning, 14., AMBER))
            .child(editor)
            .child(
                col()
                    .gap(px(6.))
                    .child(section("Examples"))
                    .children(examples),
            )
            .child(small(
                "For iOS, check the scheme and simulator. Try installs the app there.",
            ))
    }

    pub(super) fn guide_options(&self, cx: &Context<Self>) -> Div {
        let open = self.review_ui.guide_open;
        let source = self.review_ui.guide_from;
        let name = if let Some(id) = source {
            format!("Guide from #{id}")
        } else {
            let count = self
                .form
                .steps
                .read(cx)
                .value()
                .lines()
                .filter(|s| !s.trim().is_empty())
                .count();
            match count {
                0 => "How to try it".into(),
                1 => "1 review step".into(),
                _ => format!("{count} review steps"),
            }
        };
        let mut body = col().gap(px(8.)).child(
            button("guide-options", name.clone(), action(Options), cx)
                .w_full()
                .justify_start()
                .px(px(6.))
                .aria_expanded(open)
                .child(icon(QUEUE, 16., TEAL))
                .child(bold(name, 14., TEAL).flex_1().truncate())
                .child(icon(if open { UP } else { DOWN }, 14., TEAL)),
        );
        if !open {
            return body;
        }
        if let Some(id) = source
            && let Ok(task) = self.state.task(id)
        {
            return body
                .child(bold(task.title.clone(), 14., INK))
                .children(
                    task.guide()
                        .iter()
                        .enumerate()
                        .map(|(i, text)| hint(format!("{}. {text}", i + 1))),
                )
                .child(small(
                    "This copies the steps. The starting commit stays the same.",
                ))
                .child(row().child(secondary(
                    "clear-guide",
                    "Choose another guide",
                    action(Reuse(None)),
                    cx,
                )));
        }
        body = body
            .child(area("Review steps (optional)", &self.form.steps, cx))
            .child(small(
                "Write one action and expected result per line, or leave blank for suggestions.",
            ));
        let mut guides = self
            .state
            .tasks
            .iter()
            .rev()
            .filter(|t| {
                t.human.saved
                    && t.finished_commit().is_ok()
                    && self.project.as_ref() == Some(&t.project.root)
            })
            .peekable();
        if guides.peek().is_some() {
            body = body
                .child(bold("Use a saved guide", 14., INK))
                .children(guides.map(|t| {
                    let name = format!("#{}  {}", t.id, t.title);
                    button(
                        ("reuse-guide", t.id),
                        name.clone(),
                        action(Reuse(Some(t.id))),
                        cx,
                    )
                    .w_full()
                    .justify_start()
                    .border_color(rgb(FIELD))
                    .child(label(name, 14., INK).flex_1())
                    .child(icon(NEXT, 14., TEAL))
                }));
        }
        body
    }

    pub(super) fn feedback_form(&self, show_title: bool, cx: &Context<Self>) -> Div {
        let Some(editor) = &self.review_ui.editor else {
            return col();
        };
        let t = &editor.task;
        let attached = match &editor.screenshot {
            Screenshot::Keep if t.human.has_screenshot() => Some("Screenshot attached".to_owned()),
            Screenshot::Pasted(_) => Some("Pasted screenshot".into()),
            Screenshot::Select(path) => path.file_name().map(|f| f.to_string_lossy().into_owned()),
            _ => None,
        };
        let mut images = row()
            .flex_wrap()
            .gap(px(8.))
            .child(secondary(
                "pick-screenshot",
                if attached.is_some() {
                    "Replace screenshot"
                } else {
                    "Add screenshot…"
                },
                action(PickImage),
                cx,
            ))
            .child(secondary(
                "paste-screenshot",
                "Paste image",
                action(PasteImage),
                cx,
            ));
        if attached.is_some() {
            images = images.child(
                button(
                    "clear-screenshot",
                    "Remove screenshot",
                    action(ClearImage),
                    cx,
                )
                .text_color(rgb(RED))
                .child("Remove"),
            );
        }
        let steps = t.guide().into_iter().enumerate().map(|(i, text)| {
            let n = i + 1;
            let active = editor.step == n;
            button(
                ("failed-step", n),
                format!("Step {n}. {text}"),
                action(Step(n)),
                cx,
            )
            .w_full()
            .justify_start()
            .selected(active)
            .aria_toggled(active.into())
            .border_color(rgb(if active { AMBER } else { LINE }))
            .when(active, |s| s.bg(rgb(WARM)))
            .child(bold(n.to_string(), 13., if active { AMBER } else { MUTED }))
            .child(label(text, 15., if active { AMBER } else { INK }).flex_1())
            .child(exception("Failed", AMBER).when(!active, |s| s.opacity(0.)))
        });
        let info = format!(
            "#{}  {}",
            t.id,
            short(t.commit.as_deref().unwrap_or_default())
        );
        let evidence = col()
            .gap(px(5.))
            .child(bold(
                match &editor.screenshot {
                    Screenshot::Remove if t.human.has_screenshot() => {
                        "Preview fix will remove the saved copy."
                    }
                    _ if attached.is_some() => "Screenshot stays on this Mac",
                    _ => "Optional screenshot on this Mac",
                },
                14.,
                INK,
            ))
            .when_some(attached, |s, name| s.child(small(name)))
            .child(small("PNG or JPEG up to 12 MB."))
            .child(images);
        col()
            .gap(px(12.))
            .child(
                col()
                    .gap(px(4.))
                    .child(heading("Feedback"))
                    .when(show_title, |s| s.child(section(t.title.clone())))
                    .child(mono(info, MUTED)),
            )
            .child(hint("Preview fix saves a private note. Leave out secrets."))
            .child(area("What happened?", &self.form.problem, cx))
            .child(
                col()
                    .gap(px(6.))
                    .child(bold("Which step failed?", 14., INK))
                    .children(steps),
            )
            .child(evidence)
    }

    fn try_strip(&self, t: &Task, commit: &str, width: f32, cx: &Context<Self>) -> Div {
        let Some((index, project)) = self
            .state
            .projects
            .iter()
            .enumerate()
            .find(|(_, p)| p.root == t.project.root)
        else {
            return hint("Reconnect the repository to set up Try.");
        };
        let configured = project.try_command.is_some();
        let target = if configured {
            Launch(t.id)
        } else {
            Configure(index)
        };
        let id = if configured { "try" } else { "setup-try" };
        let trying = self.review_ui.running_task() == Some(t.id);
        let copy = if configured { "Try" } else { "Set up Try" };
        let play = super::brick::key(
            button(
                id,
                if trying { "Trying…" } else { copy },
                action(target),
                cx,
            ),
            super::brick::Finish::Cream,
            false,
        )
        .when(!configured, |s| s.track_focus(&self.try_focus))
        .disabled_when(configured && self.review_ui.running())
        .child(icon(PLAY, 16., INK))
        .child({
            let label = bold(copy, 15., INK).min_w(px(58.)).text_center();
            if trying {
                loading(label, bold("Trying…", 15., INK))
            } else {
                label
            }
        });
        let caption = if !configured {
            Some("Try is off")
        } else if trying {
            Some("Running Try command")
        } else if self.review_ui.failed_launch == Some(t.id) {
            Some("Launch failed")
        } else if t.human.status() == HumanStatus::Pending {
            Some(if t.human.passed.is_empty() {
                "Ready to try"
            } else {
                "Review in progress"
            })
        } else {
            None
        };
        let info = col()
            .gap(px(2.))
            .flex_1()
            .child(mono(format!("Revision {}", short(commit)), MINT))
            .when_some(caption, |s, text| s.child(bold(text, 15., WHITE)));
        col()
            .rounded(px(10.))
            .p(px(if width >= 380. { 14. } else { 10. }))
            .gap(px(8.))
            .bg(rgb(NIGHT))
            .child(
                row()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(info.min_w(px(125.)))
                    .when(configured, |s| {
                        s.child(
                            button("edit-try", "Edit Try command", action(Configure(index)), cx)
                                .track_focus(&self.try_focus)
                                .px(px(7.))
                                .hover(|s| s.bg(rgb(0x2a5250)))
                                .active(|s| s.bg(rgb(NIGHT_PRESSED)))
                                .focus_visible(|s| s.bg(rgb(NIGHT)).border_color(rgb(ACCENT)))
                                .child(icon(SETTINGS, 16., MIST)),
                        )
                    })
                    .child(play),
            )
            .when_some(project.try_command.as_ref(), |s, cmd| {
                s.child(mono(cmd.clone(), MIST))
            })
    }

    pub(super) fn human_panel(
        &self,
        t: &Task,
        commit: &str,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let saved = t.human.saved;
        if let Ok(preview) = t.fix_preview() {
            return col()
                .gap(px(16.))
                .child(self.preview_fix(t, &preview, cx))
                .child(self.try_strip(t, commit, width, cx));
        }
        let mut body = col()
            .gap(px(12.))
            .child(self.try_strip(t, commit, width, cx));
        let status = t.human.status();
        if status == HumanStatus::Accepted {
            body = body.child(bold("Revision accepted locally", 15., TEAL));
        }
        if let Some(fix) = t.human.fix_id {
            let status = self.state.task(fix).map_or("Unavailable", |child| {
                child.status_label(self.state.is_active(fix))
            });
            let view = format!("View fix #{fix}");
            body = body.child(
                row()
                    .gap(px(8.))
                    .flex_wrap()
                    .justify_between()
                    .bg(rgb(TINT))
                    .rounded(px(8.))
                    .p(px(10.))
                    .child(bold(status, 15., TEAL))
                    .child(
                        button("view-fix", view.clone(), Act::Go(Screen::Detail(fix)), cx)
                            .bg(rgb(WHITE))
                            .child(view)
                            .child(icon(NEXT, 14., TEAL)),
                    ),
            );
        }
        let guide = t.guide();
        let done = t.human.passed.len();
        let count = guide.len();
        let pending = status == HumanStatus::Pending;
        if let Some(focus) = t.review_focus() {
            body = body.child(
                col()
                    .gap(px(3.))
                    .child(bold(
                        format!(
                            "{} suggests checking",
                            t.reviewer().unwrap_or(crate::REVIEWER).label()
                        ),
                        13.,
                        TEAL,
                    ))
                    .child(label(focus.to_owned(), 14., INK)),
            );
        }
        let pin = if saved { "Unsave guide" } else { "Save guide" };
        body = body.child(
            row()
                .gap(px(6.))
                .flex_wrap()
                .justify_between()
                .child(
                    row()
                        .gap(px(9.))
                        .child(section("Your review"))
                        .child(mono(format!("{done}/{count}"), TEAL)),
                )
                .child(
                    button(
                        "save-guide",
                        if saved {
                            "Remove from saved guides"
                        } else {
                            "Save guide for future tasks"
                        },
                        action(Pin),
                        cx,
                    )
                    .selected(saved)
                    .aria_toggled(saved.into())
                    .text_color(rgb(TEAL))
                    .px(px(6.))
                    .min_w(px(110.))
                    .child(pin),
                ),
        );
        let rows = guide.into_iter().enumerate().map(|(i, text)| {
            let n = i + 1;
            let checked = t.human.passed.contains(&n);
            let ink = if checked { TEAL } else { INK };
            let contents = row()
                .w_full()
                .gap(px(11.))
                .child(number(n, checked, ink))
                .child(label(text.clone(), 15., ink).flex_1());
            if pending {
                button(
                    ("guide-step", n),
                    format!("Step {n}. {text}"),
                    action(Toggle(n)),
                    cx,
                )
                .w_full()
                .justify_start()
                .px(px(9.))
                .py(px(9.))
                .selected(checked)
                .aria_toggled(checked.into())
                .bg(rgb(if checked { TINT } else { WHITE }))
                .child(contents)
                .into_any_element()
            } else {
                contents.px(px(8.)).py(px(5.)).into_any_element()
            }
        });
        body = body.child(col().gap(px(6.)).children(rows));
        if pending {
            body = body
                .child(
                    row()
                        .gap(px(8.))
                        .flex_wrap()
                        .justify_between()
                        .child(
                            secondary("report", "Report a problem", action(Edit), cx)
                                .track_focus(&self.feedback_focus),
                        )
                        .when(t.acceptance_gate().is_none(), |s| {
                            s.child(secondary(
                                "defer-review",
                                if t.human.deferred {
                                    "Restore review"
                                } else {
                                    "Defer review"
                                },
                                action(Defer),
                                cx,
                            ))
                        })
                        .child(
                            primary("accept", "Accept revision", action(Accept), cx)
                                .disabled_when(done != count),
                        ),
                )
                .child(small(if done == count {
                    "Acceptance stays local."
                } else {
                    "Check each step to accept this revision."
                }));
        } else {
            body = body.child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(secondary("restart", "Restart review", action(Restart), cx))
                    .when(t.human.has_screenshot(), |s| {
                        s.child(secondary(
                            "show-image",
                            "Show screenshot",
                            action(RevealImage),
                            cx,
                        ))
                    }),
            );
        }
        body
    }

    fn preview_fix(&self, task: &Task, p: &FixPreview, cx: &Context<Self>) -> Div {
        let changed = p.implementer != self.state.implementer;
        let recipients = match p.implementer {
            _ if self.state.claude_review_fallback => {
                "Codex reviews first. Claude can review at the Codex limit. Task and project context may go to OpenAI and Anthropic."
            }
            Provider::Claude => {
                "Claude implements and Codex reviews. Task and project context may go to Anthropic and OpenAI."
            }
            Provider::Codex => {
                "Codex implements and reviews separately. Task and project context may go to OpenAI."
            }
        };
        let mut body = col()
            .gap(px(10.))
            .child(
                row()
                    .gap(px(9.))
                    .flex_wrap()
                    .justify_between()
                    .child(section("Private draft"))
                    .child(
                        secondary("edit-draft", "Edit feedback", action(Edit), cx)
                            .track_focus(&self.feedback_focus),
                    ),
            )
            .child(bold(p.title.clone(), 16., INK))
            .child(label(p.prompt.clone(), 14., INK))
            .child(bold("How to reproduce", 14., INK))
            .children(p.steps.iter().enumerate().map(|(i, text)| {
                let n = i + 1;
                let failed = n == p.failed_step;
                let ink = if failed { AMBER } else { INK };
                row()
                    .gap(px(9.))
                    .p(px(7.))
                    .rounded(px(6.))
                    .when(failed, |s| s.bg(rgb(WARM)))
                    .child(bold(n.to_string(), 13., ink))
                    .child(label(text.clone(), 14., ink).flex_1())
                    .when(failed, |s| s.child(bold("Failed", 13., AMBER)))
            }))
            .when_some(p.acceptance.as_ref(), |s, text| {
                s.child(bold("Acceptance criteria", 14., INK))
                    .child(hint(text.clone()))
            })
            .when_some(self.store.screenshot(task), |s, path| {
                use gpui::StyledImage;
                s.child(line())
                    .child(bold("Screenshot stays on this Mac", 14., INK))
                    .child(
                        gpui::img(path)
                            .object_fit(gpui::ObjectFit::Contain)
                            .w_full()
                            .h(px(142.))
                            .bg(rgb(PAPER))
                            .rounded(px(6.))
                            .with_fallback(|| {
                                small("Preview unavailable. Edit feedback to replace the image.")
                                    .into_any_element()
                            }),
                    )
                    .child(row().gap(px(8.)).flex_wrap().child(secondary(
                        "show-image",
                        "Show screenshot",
                        action(RevealImage),
                        cx,
                    )))
            })
            .child(line());
        if self.review_ui.discarding {
            return body
                .child(bold(
                    if p.has_screenshot {
                        "Discard this private draft and its screenshot copy?"
                    } else {
                        "Discard this private draft?"
                    },
                    14.,
                    RED,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(
                            secondary("keep-fix", "Keep draft", action(CancelDiscard), cx)
                                .track_focus(&self.keep_focus),
                        )
                        .child(
                            button(
                                "confirm-discard-fix",
                                "Discard draft",
                                action(RemoveDraft(p.after, p.revision)),
                                cx,
                            )
                            .bg(rgb(WARN))
                            .text_color(rgb(RED))
                            .child("Discard draft"),
                        ),
                );
        }
        if changed {
            let message = format!(
                "The default changed to {}. Choose Edit feedback, then Preview fix to review the new recipient.",
                self.state.implementer.label()
            );
            body = body.child(
                label(message.clone(), 14., AMBER)
                    .id("draft-provider")
                    .role(Role::Alert)
                    .aria_label(message),
            );
        } else {
            body = body
                .child(bold(
                    "Queue fix creates one task using your subscription.",
                    14.,
                    INK,
                ))
                .child(label(recipients, 14., AMBER));
        }
        body.child(
            row()
                .gap(px(8.))
                .justify_between()
                .flex_wrap()
                .child(
                    button("discard-fix", "Discard draft", action(DiscardDraft), cx)
                        .track_focus(&self.discard_focus)
                        .text_color(rgb(RED))
                        .child("Discard draft"),
                )
                .child(secondary("keep-private", "Keep private", Act::Home, cx))
                .child(
                    primary(
                        "queue-fix",
                        "Queue fix",
                        action(Confirm(p.after, p.revision)),
                        cx,
                    )
                    .disabled_when(changed),
                ),
        )
    }
}

fn short(commit: &str) -> String {
    commit.chars().take(8).collect()
}
