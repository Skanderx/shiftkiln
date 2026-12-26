//! One offline document per open design question. The queue retains only
//! ordinary agent text. Closing the detail releases the native view.
mod document;

use super::*;
use crate::{Task, design};
use gpui::{Div, NativeView, Role};
use gpui_base::TestSupportExt as _;

#[cfg(target_os = "macos")]
fn embed(html: &str, window: &mut Window, cx: &mut App) -> Option<NativeView> {
    use std::{ffi::c_void, ptr::NonNull};
    unsafe extern "C" {
        fn sk_design_view(bytes: *const u8, length: usize) -> *mut c_void;
        fn sk_release_design_view(view: *mut c_void);
    }
    // SAFETY: AppKit's main thread copies the UTF-8 bytes before returning a
    // retained, unattached WKWebView. GPUI takes its own reference on success.
    // Release our reference in either case. No Rust pointer escapes this call.
    let view = unsafe {
        let raw = NonNull::new(sk_design_view(html.as_ptr(), html.len()))?;
        let attached = NativeView::new(raw, window, cx);
        sk_release_design_view(raw.as_ptr());
        attached.ok()?
    };
    view.reserve_action::<Back>();
    view.reserve_action::<TogglePause>();
    view.set_background(rgb(WHITE), cx);
    Some(view)
}

#[cfg(not(target_os = "macos"))]
fn embed(_: &str, _: &mut Window, _: &mut App) -> Option<NativeView> {
    None
}

pub(super) struct Comparison {
    id: u64,
    text: Arc<str>,
    notes: String,
    content: Content,
    viewport: f32,
    pub(super) open: bool,
    pub(super) large: bool,
}

enum Content {
    Loading,
    Page(NativeView),
    Unavailable,
}

impl Comparison {
    pub(super) fn notes(&self) -> &str {
        &self.notes
    }

    pub(super) fn panel(&self, cx: &Context<Panel>) -> Div {
        let toggle = if self.open { "Hide" } else { "Show" };
        let zoom = if self.large { "Reduce" } else { "Expand" };
        let height = if self.large {
            (self.viewport * 0.73).max(302.)
        } else {
            (self.viewport * 0.38).clamp(196., 420.)
        };
        let controls = row()
            .gap(px(2.))
            .flex_wrap()
            .child(bold("Design preview", 15., INK).flex_1())
            .when(self.open, |s| {
                s.child(
                    button(
                        "resize-design",
                        format!("{zoom} design preview"),
                        Act::ResizeDesign,
                        cx,
                    )
                    .text_color(rgb(TEAL))
                    .px(px(7.))
                    .child(zoom),
                )
            })
            .child(
                button(
                    "toggle-design",
                    format!("{toggle} design preview"),
                    Act::ToggleDesign,
                    cx,
                )
                .aria_expanded(self.open)
                .text_color(rgb(TEAL))
                .px(px(7.))
                .child(toggle),
            );
        col().gap(px(4.)).child(controls).when(self.open, |s| {
            let frame = div()
                .id("design-preview")
                .w_full()
                .h(px(height))
                .flex_none()
                .overflow_hidden()
                .bg(rgb(WHITE))
                .role(Role::Group)
                .aria_label("Design comparison")
                .test_support();
            s.child(match &self.content {
                Content::Loading => frame,
                Content::Page(view) => frame.child(view.clone()),
                Content::Unavailable => frame.p(px(12.)).child(small(
                    "Preview unavailable. You can still answer the question.",
                )),
            })
        })
    }
}

pub(super) fn question(task: &Task) -> Option<&str> {
    if task.needs_input() {
        Some(task.blocker.as_ref()?.message())
    } else {
        task.previous_question.as_deref()
    }
}

impl Panel {
    pub(super) fn sync_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = match self.screen {
            Screen::Detail(id) if !self.closing => self
                .state
                .task(id)
                .ok()
                .and_then(question)
                .map(|text| (id, text)),
            _ => None,
        };
        let Some((id, text)) = active else {
            self.comparison = None;
            return;
        };
        let viewport = f32::from(window.viewport_size().height);
        if let Some(current) = self.comparison.as_mut()
            && current.id == id
            && current.text.as_ref() == text
        {
            current.viewport = viewport;
            return;
        }
        let Some((_, notes)) = design::split(text) else {
            self.comparison = None;
            return;
        };
        let text: Arc<str> = Arc::from(text);
        self.comparison = Some(Comparison {
            id,
            text: text.clone(),
            notes,
            content: Content::Loading,
            viewport,
            open: true,
            large: false,
        });
        let root = self.store.worktree(id);
        cx.spawn_in(window, async move |this, cx| {
            let source = text.clone();
            let html = blocking::unblock(move || {
                let (source, _) = design::split(&source)?;
                document::load(&root, source)
            })
            .await;
            let _ = this.update_in(cx, |panel, w, cx| {
                if let Some(current) = panel.comparison.as_mut()
                    && Arc::ptr_eq(&current.text, &text)
                    && !panel.closing
                {
                    current.content = html
                        .as_deref()
                        .and_then(|doc| embed(doc, w, cx))
                        .map_or(Content::Unavailable, Content::Page);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
