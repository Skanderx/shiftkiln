//! Native, selectable Markdown for untrusted agent text. Queue rows keep a
//! single-line preview. The complete message lives in the task detail.
use super::*;
use gpui::{Div, FontWeight, ImageSource, StyleRefinement, rems};
use gpui_base::{Button, TextView, TextViewStyle};

impl Panel {
    // Scanning a worktree and writing its Git index must stay off the UI thread.
    pub(super) fn prepare_checks(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        self.preparing_checks = Some(id);
        let store = self.store.clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = blocking::unblock(move || store.check_edits(id)).await;
            let _ = this.update_in(cx, |p, w, cx| {
                p.preparing_checks = None;
                if p.closing {
                    if p.work_finished() {
                        w.remove_window();
                    }
                    return;
                }
                p.read();
                if let Err(e) = result {
                    p.error = Some(format!("Could not queue checks for #{id}. {e:#}"));
                    p.scroll.set_offset(point(px(0.), px(0.)));
                } else {
                    if p.screen == Screen::Detail(id) {
                        p.filter = Filter::Current;
                        p.go(Screen::Queue, w, cx);
                    }
                    p.notice = Some(if p.state.paused {
                        format!("Task #{id} queued for checks. Resume when you’re ready.")
                    } else {
                        format!("Task #{id} queued for checks and independent review.")
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }
}

pub(super) fn preview(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or_default()
        .trim_start_matches('#')
        .trim()
        .replace("**", "")
        .replace('`', "")
}

fn copy(id: &'static str, name: &'static str, text: gpui::SharedString) -> Button {
    Button::new(id)
        .accessibility_label(name)
        .min_h(px(26.))
        .min_w(px(42.))
        .rounded(px(5.))
        .px(px(7.))
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(rgb(TEAL))
        .hover(|s| s.bg(rgb(TINT)))
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|s| s.border_color(rgb(FOCUS)).bg(rgb(TINT)))
        .child("Copy")
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            cx.stop_propagation();
        })
}

fn web_link(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

pub(super) fn markdown(id: impl Into<gpui::ElementId>, text: &str) -> Div {
    let style = TextViewStyle::default()
        .with_foreground(rgb(INK).into())
        .with_muted_foreground(rgb(MUTED).into())
        .with_link(rgb(TEAL).into())
        .with_code_background(rgb(PAPER).into())
        .with_border(rgb(LINE).into())
        .with_paragraph_gap(rems(0.65))
        .with_heading(|level| {
            let size = match level {
                1 => 20.,
                2 => 18.,
                3 => 16.,
                _ => 15.,
            };
            StyleRefinement::default()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(size))
                .line_height(px(size * 1.4))
        })
        .with_inline_code_style(
            StyleRefinement::default()
                .font_family("Menlo")
                .text_size(px(13.))
                .bg(rgb(0xeceeea))
                .rounded(px(4.))
                .px(px(4.))
                .py(px(1.)),
        )
        .with_code_block(
            StyleRefinement::default()
                .font_family("Menlo")
                .text_size(px(13.))
                .line_height(px(20.))
                .bg(rgb(PAPER))
                .rounded(px(7.))
                .pt(px(36.)),
        );
    let content = TextView::markdown(id, text.to_owned())
        .style(style)
        .selectable(true)
        .markdown_raw_html(false)
        // Even data URLs, local paths and reference-style images must never
        // be fetched by merely opening a task or sizing a paragraph.
        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| None)))
        .link(|link, _| web_link(&link.url).then(|| link.clone()))
        .code_block_actions(|block, _, _| {
            row()
                .gap(px(8.))
                .when_some(block.lang(), |s, lang| s.child(mono(lang, MUTED)))
                .child(copy("copy-code", "Copy code", block.code()))
        });
    col()
        .w_full()
        .text_size(px(15.))
        .line_height(px(24.))
        .text_color(rgb(INK))
        .child(content)
}

pub(super) fn report(title: &str, text: &str, legacy_limit: usize) -> impl IntoElement + use<> {
    col()
        .gap(px(6.))
        .id(gpui::SharedString::from(title.to_owned()))
        .child(
            row()
                .flex_wrap()
                .gap(px(6.))
                .justify_between()
                .child(bold(title.to_owned(), 15., INK))
                .child(copy("copy-report", "Copy Markdown", text.to_owned().into())),
        )
        .child(markdown("body", text))
        .when(text.chars().count() == legacy_limit, |s| {
            s.child(small(
                "This older report reached the previous length limit and may be incomplete.",
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_local_or_command_links() {
        assert!(web_link("https://example.org"));
        for url in [
            "file:///tmp/a",
            "command:run",
            "javascript:alert(1)",
            "/private/path",
            "data:image/svg+xml,abc",
        ] {
            assert!(!web_link(url));
        }
    }
}
