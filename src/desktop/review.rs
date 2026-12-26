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
        .when(!checked, |s| s.child(eyebrow(n.to_string(), ink)))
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
                "Saved. Clear and save to turn Try off."
            }
            _ => "Unsaved. Saving won’t run this command.",
        };
        let warning = col()
            .bg(rgb(WARM))
            .rounded(px(8.))
            .p(px(12.))
            .gap(px(3.))
            .child(bold("Only use a command you trust", 14., AMBER))
            .child(label(
                "Try runs with your permissions and can execute code changed by the agent.",
                14.,
                AMBER,
            ));
        let examples = self
            .review_ui
            .examples
            .iter()
            .enumerate()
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
            .child(field("Try command", &self.form.launcher, cx))
            .child(
                hint(status)
                    .id("try-command-status")
                    .role(Role::Status)
                    .aria_label(status),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        secondary("clear-command", "Clear command", action(ClearCommand), cx)
                            .disabled_when(command.is_empty()),
                    )
                    .child(small("⌘Z to undo")),
            );
        let repository = col()
            .gap(px(4.))
            .child(bold("Project repository", 14., INK))
            .child(mono(project.root.display().to_string(), MUTED))
            .child(hint("When you choose Try, Shiftkiln verifies the finished commit and runs the command in the task folder."));
        let choices = col()
            .gap(px(6.))
            .child(section("Examples"))
            .child(hint("An example replaces the field without running it. Edit it before saving or cancel to discard changes."))
            .children(examples)
            .child(small("For iOS, check the Xcode scheme and simulator name or UDID. Try will install the app on that simulator."));
        col()
            .gap(px(12.))
            .child(
                col()
                    .gap(px(3.))
                    .child(heading("Set up Try"))
                    .child(section(project.name())),
            )
            .child(editor)
            .child(warning)
            .child(repository)
            .child(small(
                "Use one program with arguments or a trusted script. Saving never runs it.",
            ))
            .child(choices)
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
                    let name = format!("#{} · {}", t.id, t.title);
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

    pub(super) fn feedback_form(&self, cx: &Context<Self>) -> Div {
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
            .child(eyebrow(n.to_string(), if active { AMBER } else { MUTED }))
            .child(label(text, 15., if active { AMBER } else { INK }).flex_1())
            .when(active, |s| s.child(bold("Failed", 13., AMBER)))
        });
        let info = format!(
            "#{}  ·  {}  ·  {}",
            t.id,
            t.title,
            short(t.commit.as_deref().unwrap_or_default())
        );
        let evidence = col()
            .gap(px(5.))
            .child(bold(
                match &editor.screenshot {
                    Screenshot::Remove if t.human.has_screenshot() => {
                        "Preview fix will remove the saved copy."
                    }
                    _ if attached.is_some() => "Local screenshot · Never sent",
                    _ => "Optional screenshot · Local only",
                },
                14.,
                INK,
            ))
            .when_some(attached, |s, name| s.child(small(name)))
            .child(small(
                "PNG or JPEG up to 12 MB. Screenshots stay on this Mac.",
            ))
            .child(images);
        col()
            .gap(px(12.))
            .child(
                col()
                    .gap(px(4.))
                    .child(heading("What went wrong?"))
                    .child(small(info)),
            )
            .child(hint("Preview fix saves a private draft."))
            .child(
                col()
                    .gap(px(6.))
                    .child(bold("Which step failed?", 14., INK))
                    .children(steps),
            )
            .child(
                col()
                    .gap(px(4.))
                    .child(area("What happened?", &self.form.problem, cx))
                    .child(small(
                        "Queue fix shares this description. Leave out secrets.",
                    )),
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
        let copy = if self.review_ui.running_task() == Some(t.id) {
            "Trying…"
        } else if configured {
            "Try"
        } else {
            "Set up Try"
        };
        let play = super::brick::key(
            button(id, copy, action(target), cx),
            super::brick::Finish::Honey,
            false,
        )
        .disabled_when(configured && self.review_ui.running())
        .child(icon(PLAY, 16., INK))
        .child(bold(copy, 15., INK));
        let caption = if !configured {
            "Choose how to open it"
        } else if self.review_ui.running_task() == Some(t.id) {
            "Running Try command"
        } else if self.review_ui.failed_launch == Some(t.id) {
            "Launch failed"
        } else {
            match t.human.status() {
                HumanStatus::Pending if t.human.passed.is_empty() => "Ready to try",
                HumanStatus::Pending => "Review in progress",
                status => status.label(),
            }
        };
        let info = col()
            .gap(px(2.))
            .flex_1()
            .child(eyebrow(format!("REV  {}", short(commit)), MINT))
            .when(width >= 365., |s| s.child(bold(caption, 15., WHITE)));
        col()
            .rounded(px(10.))
            .p(px(if width >= 380. { 14. } else { 10. }))
            .gap(px(8.))
            .bg(rgb(NIGHT))
            .child(
                row()
                    .gap(px(8.))
                    .child(info)
                    .when(configured, |s| {
                        s.child(
                            button("edit-try", "Edit Try command", action(Configure(index)), cx)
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
        let mut body = col()
            .gap(px(12.))
            .child(self.try_strip(t, commit, width, cx));
        if let Ok(preview) = t.fix_preview() {
            return body.child(self.preview_fix(t, &preview, cx));
        }
        let status = t.human.status();
        if status == HumanStatus::Accepted {
            body = body.child(
                row()
                    .gap(px(9.))
                    .bg(rgb(TINT))
                    .rounded(px(8.))
                    .p(px(12.))
                    .child(icon(CHECK, 22., TEAL))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(3.))
                            .child(bold("You accepted this revision", 15., TEAL))
                            .child(label(
                                "The branch remains local. Nothing was merged or pushed.",
                                13.,
                                TEAL,
                            )),
                    ),
            );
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
                    .child(bold(format!("Fix #{fix} · {status}"), 15., TEAL))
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
        let pin = if saved { "Saved" } else { "Save guide" };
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
                    .when(saved, |s| s.child(icon(CHECK, 14., TEAL)))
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
                .border_color(rgb(if checked { TINT } else { LINE }))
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
                        .child(secondary("report", "Needs a fix", action(Edit), cx))
                        .when(t.acceptance_gate().is_none(), |s| {
                            s.child(secondary(
                                "defer-review",
                                if t.human.deferred {
                                    "Restore review"
                                } else {
                                    "Later"
                                },
                                action(Defer),
                                cx,
                            ))
                        })
                        .child(
                            primary("accept", "Accept", action(Accept), cx)
                                .disabled_when(done != count),
                        ),
                )
                .child(small(if done == count {
                    "Accept records your decision locally. It won’t merge or push."
                } else {
                    "Check each step to accept this revision."
                }));
        } else {
            body = body.child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(secondary("restart", "Check again", action(Restart), cx))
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
                    .child(secondary("edit-draft", "Edit feedback", action(Edit), cx)),
            )
            .child(bold(
                format!("Step {} failed · Fix not queued", p.failed_step),
                14.,
                AMBER,
            ))
            .child(hint(recipients))
            .child(line())
            .child(eyebrow("Fix details", TEAL))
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
                    .child(eyebrow(n.to_string(), ink))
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
                    .child(bold("Local screenshot · Never sent", 14., INK))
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
                    .child(
                        row()
                            .gap(px(8.))
                            .flex_wrap()
                            .child(secondary(
                                "show-image",
                                "Show screenshot",
                                action(RevealImage),
                                cx,
                            ))
                            .child(small("Stays on this Mac.")),
                    )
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
                        .child(secondary(
                            "keep-fix",
                            "Keep draft",
                            action(CancelDiscard),
                            cx,
                        ))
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
            body = body.child(hint(format!(
                "Queue fix creates one task for {}. Leave this page to keep the draft private.",
                p.implementer.label()
            )));
        }
        body.child(
            row()
                .gap(px(8.))
                .justify_between()
                .flex_wrap()
                .child(
                    button("discard-fix", "Discard draft", action(DiscardDraft), cx)
                        .text_color(rgb(RED))
                        .child("Discard draft"),
                )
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
