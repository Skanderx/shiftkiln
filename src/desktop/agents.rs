//! Agent defaults, the recipient preview, and the on-demand status brief.
use super::*;
use gpui::{Div, Role};

impl Panel {
    pub(super) fn changed_agents(&self) -> bool {
        self.state.implementer != self.implementer || self.agents != self.state.agents
    }

    pub(super) fn draft_review(&self, cx: &App) -> ReviewMode {
        self.review_for(self.agents, cx)
    }

    fn review_for(&self, agents: AgentSettings, cx: &App) -> ReviewMode {
        let selected = self
            .selected_factory()
            .and_then(|f| f.routes.iter().find(|r| r.name == self.factory_ui.route));
        let combined = self.form.after.read(cx).value().contains(',');
        agents.review_for(selected, combined)
    }

    pub(super) fn disclosure(&self, cx: &App) -> String {
        // Preview the proposed recipients before adoption. Submission still
        // uses the pinned draft and the store checks it again under lock.
        let provider = self.state.implementer;
        let agents = self.state.agents;
        let mode = self.review_for(agents, cx);
        let fallback = self.state.claude_review_fallback && mode != ReviewMode::SameSession;
        let recipients = match (provider, mode) {
            _ if fallback => "Anthropic and OpenAI",
            (Provider::Claude, ReviewMode::SameSession) => "Anthropic",
            (Provider::Claude, _) => "Anthropic and OpenAI",
            _ => "OpenAI",
        };
        let reviewer = if fallback { "Codex or Claude" } else { "Codex" };
        let plan = match mode {
            ReviewMode::SameSession => {
                format!("{} implements and self-reviews", provider.label())
            }
            ReviewMode::Independent => {
                format!("{} implements. {reviewer} reviews", provider.label())
            }
            ReviewMode::ByRisk => format!(
                "{} implements. {reviewer} reviews larger or non-doc changes",
                provider.label()
            ),
        };
        let scan = if self.task_research.unwrap_or(agents.research) {
            format!("{} research. ", provider.light_model())
        } else {
            String::new()
        };
        let calls = mode.first_pass(self.task_research.unwrap_or(agents.research));
        let prefix = if self.changed_agents() {
            "Proposed: "
        } else {
            ""
        };
        format!("{prefix}{calls}. {scan}{plan}. Task and project context may go to {recipients}.")
    }

    pub(super) fn foreman_panel(&self, cx: &Context<Self>) -> Div {
        let Ok(brief) = self.state.brief(self.online, None, now()) else {
            return col()
                .child(hint(
                    "Unable to load status. Return to Queue and reopen Foreman.",
                ))
                .child(row().child(secondary("brief-back", "Back to queue", Act::Home, cx)));
        };
        let header = row()
            .flex_wrap()
            .gap(px(10.))
            .justify_between()
            .child(heading("Foreman"))
            .child(secondary("brief-back", "Back to queue", Act::Home, cx));
        let status = match brief.mode {
            Mode::Attention => "Needs you",
            Mode::Limited => "Waiting for usage",
            mode => mode.label(),
        };
        let mut body = col()
            .w_full()
            .gap(px(12.))
            .child(header)
            .child(
                col()
                    .gap(px(7.))
                    .p(px(16.))
                    .bg(rgb(NIGHT))
                    .rounded(px(9.))
                    .child(label("Local brief uses no subscription", 14., MIST))
                    .child(bold(status, 17., WHITE))
                    // The first CLI line repeats the mode and queue totals.
                    .children(
                        brief
                            .lines()
                            .into_iter()
                            .skip(1)
                            .map(|line| label(line.replace(" · ", "  "), 15., WHITE)),
                    ),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(secondary("copy-brief", "Copy brief", Act::CopyBrief, cx))
                    .when_some(brief.focus.as_ref(), |s, t| {
                        s.child(secondary(
                            "brief-focus",
                            "Open task",
                            Act::Go(Screen::Detail(t.id)),
                            cx,
                        ))
                    }),
            )
            .child(line());
        if let Some(provider) = self.foreman.provider() {
            let ready = self.state.can_ask(provider, now());
            let reason = if self.asking {
                Some(format!("Waiting for {} to answer.", provider.label()))
            } else if let Err(error) = ready {
                Some(error.to_string())
            } else if !self.live {
                Some("Questions are unavailable offline.".into())
            } else {
                None
            };
            let blocked = reason.is_some() || self.form.question.read(cx).value().trim().is_empty();
            let recipient = match provider {
                Provider::Claude => "Anthropic",
                Provider::Codex => "OpenAI",
            };
            let disclosure = format!(
                "One subscription call sends your question and queue status to {recipient} through {}. The brief excludes task text, paths, logs and chat history.",
                provider.light_model()
            );
            let ask = primary(
                "ask-foreman",
                if self.asking {
                    "Asking…"
                } else {
                    "Ask Foreman"
                },
                Act::AskForeman(provider),
                cx,
            )
            .aria_description(disclosure.clone())
            .min_w(px(132.))
            .disabled_when(blocked);
            body = body
                .child(hint(disclosure))
                .child(field("Ask about the queue", &self.form.question, cx))
                .child(
                    row()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(ask)
                        .when_some(reason, |s, e| s.child(label(e, 14., AMBER))),
                );
            if let Some(text) = &self.answer {
                body = body.child(
                    col()
                        .gap(px(6.))
                        .p(px(13.))
                        .bg(rgb(TINT))
                        .rounded(px(8.))
                        .id("brief-answer")
                        .role(Role::Status)
                        .aria_label(text.clone())
                        .child(label(text.clone(), 15., INK)),
                );
            }
        } else {
            body = body
                .child(hint(
                    "Local only. Choose Claude or Codex in Settings to ask a question.",
                ))
                .child(row().child(secondary(
                    "brief-settings",
                    "Open Settings",
                    Act::Go(Screen::Settings),
                    cx,
                )));
        }
        col().items_center().child(body)
    }

    pub(super) fn ask_foreman(
        &mut self,
        p: Provider,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.live && self.screen == Screen::Foreman && !self.asking,
            "A question is already pending."
        );
        let draft = self.form.question.read(cx).value();
        let question = draft.trim().to_owned();
        ensure!(
            !question.is_empty() && question.len() <= 1024,
            "Enter a question up to 1,024 bytes."
        );
        self.state.can_ask(p, now())?;
        self.asking = true;
        self.answer = None;
        let store = self.store.clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = blocking::unblock(move || store.ask_foreman(p, None, &question)).await;
            let _ = this.update_in(cx, |panel, w, cx| {
                // Preserve failed questions and edits made during the request.
                if result.is_ok() && panel.form.question.read(cx).value() == draft {
                    panel
                        .form
                        .question
                        .update(cx, |s, cx| s.set_value("", w, cx));
                }
                panel.asking = false;
                panel.answer = Some(match result {
                    Ok(a) => format!("{}\n{}", a.provider.light_model(), a.answer),
                    Err(e) => {
                        format!("Question failed. Check the brief before trying again.\n{e:#}")
                    }
                });
                panel.read();
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
