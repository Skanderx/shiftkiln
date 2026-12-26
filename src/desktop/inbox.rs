//! Cache local Git ancestry on open and explicit inbox visits. Never spawn
//! Git from layout or take the worker lease to answer a display question.
use super::*;
use crate::{Decision, MainHistory, Task};
use gpui::Div;

#[derive(Default)]
pub(super) struct Inbox {
    pub(super) rows: Vec<Decision>,
    pub(super) later: bool,
    main: MainHistory,
    generation: u64,
    creating: Option<u64>,
}

impl Inbox {
    pub(super) fn update(&mut self, state: &State) {
        self.rows = state.decisions(&self.main);
    }

    pub(super) fn count(&self) -> usize {
        self.rows.iter().take_while(|r| !r.later).count()
    }

    pub(super) fn visible(&self) -> impl Iterator<Item = &Decision> {
        self.rows.iter().filter(|r| !r.later || self.later)
    }

    pub(super) fn merged(&self, t: &Task) -> bool {
        self.main.contains(t)
    }
}

impl Panel {
    pub(super) fn scan_main(&mut self, cx: &mut Context<Self>) {
        let roots = MainHistory::roots(&self.state);
        self.inbox.generation += 1;
        let version = self.inbox.generation;
        if roots.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let history = blocking::unblock(move || MainHistory::for_roots(roots)).await;
            let _ = this.update(cx, |panel, cx| {
                if panel.inbox.generation == version {
                    panel.inbox.main = history;
                    panel.inbox.update(&panel.state);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn create_regression(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.inbox.creating.is_some() {
            return;
        }
        let store = self.store.clone();
        self.inbox.creating = Some(id);
        cx.spawn(async move |this, cx| {
            let result = blocking::unblock(move || store.draft_regression(id)).await;
            let _ = this.update(cx, |panel, cx| {
                panel.inbox.creating = None;
                match result {
                    Ok(dir) => {
                        panel.notice =
                            Some(format!("Private case saved for #{id}. No replay queued."));
                        if panel.live {
                            cx.reveal_path(&dir);
                        }
                    }
                    Err(e) => panel.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn evidence_panel(&self, t: &Task, cx: &Context<Self>) -> Option<Div> {
        let v = &t.verification;
        let can_save = matches!(t.status, Status::Done | Status::Held)
            && !t.base.is_empty()
            && self.state.factories.contains_key(&t.project.root);
        let mut panel = col().gap(px(7.)).child(section("Verification"));
        if let Some(reason) = t.repeated_failure() {
            panel = panel.child(bold(
                if reason == "unchanged_failure" {
                    "Same check failed again on unchanged files."
                } else {
                    "Same failure after a revision. Compare the two attempts."
                },
                14.,
                AMBER,
            ));
        }
        if v.recent.is_empty() {
            if let Some(result) = self.state.last_local_check(t) {
                panel = panel.child(small(result));
            } else if can_save || v.legacy_order {
                panel = panel.child(small("No retained check details. Inspect the local logs."));
            } else {
                return None;
            }
        } else {
            for (index, record) in v.recent.iter().enumerate().rev().take(3) {
                let result = record.summary().replace(" · ", "  ");
                panel = panel.child(
                    row()
                        .flex_wrap()
                        .gap(px(7.))
                        .justify_between()
                        .child(label(
                            result,
                            14.,
                            if record.exit == Some(0) { INK } else { AMBER },
                        ))
                        .when(record.files > 0, |s| {
                            s.child(
                                button(
                                    ("proof", index),
                                    format!("Show files for {}", record.summary()),
                                    Act::RevealProof(t.id, index, record.at),
                                    cx,
                                )
                                .text_color(rgb(TEAL))
                                .child(format!("Show files ({})", record.files)),
                            )
                        }),
                );
            }
            if v.self_reviewed && v.full_ms.is_none() {
                panel = panel.child(small(
                    "Same-session review recorded. Full verification is still pending.",
                ));
            }
            if v.reviewed && v.full_ms.is_none() {
                panel = panel.child(small(format!(
                    "{} approved this diff. Full verification is still pending.",
                    t.reviewer().unwrap_or(crate::REVIEWER).label()
                )));
            }
            if let (Some(implementation), Some(quick)) = (v.implementation_ms, v.quick_ms)
                && quick > implementation
            {
                let times = format!(
                    "The quick check took {:.1}s and implementation took {:.1}s. Consider moving slower work to the full check.",
                    quick as f64 / 1000.,
                    implementation as f64 / 1000.
                );
                panel = panel.child(small(times));
            }
        }
        if can_save {
            panel = panel
                .child(
                    row().child(
                        secondary(
                            "regression",
                            "Save regression draft",
                            Act::Regression(t.id),
                            cx,
                        )
                        .disabled_when(self.inbox.creating.is_some()),
                    ),
                )
                .child(small(
                    "Saves a local case at the starting commit. You choose whether to run it.",
                ));
        }
        Some(panel)
    }
}
