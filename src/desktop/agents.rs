//! Agent defaults, the recipient preview, and the on-demand status brief.
use super::*;
use gpui::{Div, Role};

impl Panel {
    pub(super) fn changed_agents(&self) -> bool {
        self.state.implementer != self.implementer || self.agents != self.state.agents
    }

    pub(super) fn draft_review(&self, cx: &App) -> ReviewMode {
        let selected = self
            .selected_factory()
            .and_then(|f| f.routes.iter().find(|r| r.name == self.factory_ui.route));
        let combined = self.form.after.read(cx).value().contains(',');
        self.agents.review_for(selected, combined)
    }

    pub(super) fn disclosure(&self, cx: &App) -> String {
        let mode = self.draft_review(cx);
        let fallback = self.state.claude_review_fallback && mode != ReviewMode::SameSession;
        let recipients = match (self.implementer, mode) {
            _ if fallback => "Anthropic and OpenAI",
            (Provider::Claude, ReviewMode::SameSession) => "Anthropic",
            (Provider::Claude, _) => "Anthropic and OpenAI",
            _ => "OpenAI",
        };
        let reviewer = if fallback { "Codex or Claude" } else { "Codex" };
        let plan = match mode {
            ReviewMode::SameSession => {
                format!("{} implements and self-reviews", self.implementer.label())
            }
            ReviewMode::Independent => {
                format!(
                    "{} implements · {reviewer} reviews",
                    self.implementer.label()
                )
            }
            ReviewMode::ByRisk => format!(
                "{} implements · {reviewer} reviews larger or non-doc changes",
                self.implementer.label()
            ),
        };
        let scan = if self.task_research.unwrap_or(self.agents.research) {
            format!("{} research · ", self.implementer.light_model())
        } else {
            String::new()
        };
        let calls = mode.first_pass(self.task_research.unwrap_or(self.agents.research));
        format!("{calls} · {scan}{plan}. Task and project context may go to {recipients}.")
    }

    pub(super) fn foreman_panel(&self, cx: &Context<Self>) -> Div {
        let Ok(brief) = self.state.brief(self.online, None, now()) else {
            return col().child(hint("Unable to load status."));
        };
        let header = row()
            .flex_wrap()
            .gap(px(10.))
            .justify_between()
            .child(heading("Foreman"))
            .child(secondary("brief-back", "Back to queue", Act::Home, cx));
        let mut body = col().w_full().max_w(px(730.)).gap(px(16.)).child(header)
            .child(col().gap(px(7.)).p(px(16.)).bg(rgb(NIGHT)).rounded(px(9.))
                .child(eyebrow("LIVE BRIEF",MIST))
                .children(brief.lines().into_iter().map(|line| bold(line,15.,WHITE))))
            .child(row().flex_wrap().gap(px(10.))
                .child(secondary("copy-brief","Copy brief",Act::CopyBrief,cx))
                .when_some(brief.focus.as_ref(), |s,t|s.child(
                    secondary("brief-focus","Open task",Act::Go(Screen::Detail(t.id)),cx))))
            .child(hint("Local status updates while work continues. The brief omits task text, paths and logs."))
            .child(line());
        if let Some(provider) = self.foreman.provider() {
            let ready = self.state.can_ask(provider, now());
            let blocked = self.asking
                || !self.live
                || ready.is_err()
                || self.form.question.read(cx).value().trim().is_empty();
            let recipient = match provider {
                Provider::Claude => "Anthropic",
                Provider::Codex => "OpenAI",
            };
            body = body.child(field("Ask about the queue",&self.form.question,cx))
                .child(hint(format!("Sends your question and this status snapshot to {recipient} through {}. One call per question. No chat history.", provider.light_model())))
                .child(row().flex_wrap().gap(px(8.))
                    .child(primary("ask-foreman", if self.asking { "Asking…" } else { "Ask foreman" },Act::AskForeman(provider),cx)
                        .disabled_when(blocked))
                    .when_some(ready.err(), |s,e|s.child(label(e.to_string(),14.,AMBER))));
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
            body = body.child(section("Ask a question"))
                .child(hint("Select Claude or Codex in Settings to ask about this queue. The local brief never uses your subscription."))
                .child(row().child(secondary("brief-settings","Agent settings",Act::Go(Screen::Settings),cx)));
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
        let question = self.form.question.read(cx).value().trim().to_owned();
        ensure!(
            !question.is_empty() && question.len() <= 1024,
            "Enter a question up to 1,024 bytes."
        );
        self.state.can_ask(p, now())?;
        self.asking = true;
        self.answer = None;
        self.form
            .question
            .update(cx, |s, cx| s.set_value("", w, cx));
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let result = blocking::unblock(move || store.ask_foreman(p, None, &question)).await;
            let _ = this.update(cx, |panel, cx| {
                panel.asking = false;
                panel.answer = Some(match result {
                    Ok(a) => format!(
                        "{} · {}{}\n{}",
                        a.provider.light_model(),
                        local_time(a.at),
                        a.tokens.map_or_else(String::new, |n| format!(
                            " · {} in · {} out",
                            n.input, n.output
                        )),
                        a.answer
                    ),
                    Err(e) => format!("{e:#}"),
                });
                panel.read();
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
