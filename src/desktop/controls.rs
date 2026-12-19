use super::{Act, Panel};
use gpui::{
    Context, Div, ElementId, Entity, Focusable, FontWeight, SharedString, Svg, div, prelude::*, px,
    rgb, svg,
};
use gpui_base::{
    Button, Input, Textarea,
    input::{IndentInline, InputState, OutdentInline, TextareaState},
};

pub const RAIL: u32 = 0x192b30;
pub const NAV: u32 = 0x2b4145;
pub const NAV_TEXT: u32 = 0xd4e1df;
pub const NAV_DIM: u32 = 0xa9bfbe;
pub const PAPER: u32 = 0xf8f9f6;
pub const WHITE: u32 = 0xffffff;
pub const INK: u32 = 0x192e30;
pub const MUTED: u32 = 0x526665;
pub const LINE: u32 = 0xdbe1dd;
pub const FIELD: u32 = 0x81918d;
pub const TINT: u32 = 0xe5efeb;
pub const TEAL: u32 = 0x076653;
pub const ACCENT: u32 = 0xffaa70;
pub const AMBER: u32 = 0x864209;
pub const WARM: u32 = 0xffefdf;
pub const RED: u32 = 0x9f3129;
pub const WARN: u32 = 0xfbe9e5;
const FOCUS: u32 = 0x2071c3;

pub fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
pub fn row() -> Div {
    div().flex().flex_row().items_center().min_w_0()
}
pub fn label(t: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.4).ceil()))
        .text_color(rgb(color))
        .child(t.into())
}
pub fn bold(t: impl Into<SharedString>, size: f32, color: u32) -> Div {
    label(t, size, color).font_weight(FontWeight::SEMIBOLD)
}
pub fn heading(t: impl Into<SharedString>) -> Div {
    bold(t, 27., INK)
}
pub fn hint(t: impl Into<SharedString>) -> Div {
    label(t, 14., MUTED)
}
pub fn small(t: impl Into<SharedString>) -> Div {
    label(t, 13., MUTED)
}
pub fn section(t: impl Into<SharedString>) -> Div {
    bold(t, 17., INK)
}
pub fn line() -> Div {
    div().w_full().flex_none().h(px(1.)).bg(rgb(LINE))
}
pub fn block() -> Div {
    col()
        .w_full()
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(13.))
}
pub fn tag(t: impl Into<SharedString>, ink: u32, bg: u32) -> Div {
    bold(t, 12., ink)
        .whitespace_nowrap()
        .px(px(9.))
        .py(px(3.))
        .rounded(px(6.))
        .bg(rgb(bg))
}
pub fn button(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    act: Act,
    cx: &Context<Panel>,
) -> Button {
    Button::new(id)
        .accessibility_label(name)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .min_h(px(36.))
        .px(px(12.))
        .py(px(6.))
        .gap(px(7.))
        .rounded(px(8.))
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(INK))
        .line_height(px(20.))
        .border_1()
        .border_color(gpui::transparent_black())
        .hover(|s| s.bg(rgb(TINT)))
        .active(|s| s.bg(rgb(0xd2e4dd)))
        .focus_visible(|s| {
            s.border_color(rgb(FOCUS))
                .bg(rgb(0xe3f2ff))
                .text_color(rgb(INK))
        })
        .styles(|s| s.disabled(|s| s.opacity(0.58).cursor_default()))
        .on_click(cx.listener(move |p, _, w, cx| p.act(act, w, cx)))
}
pub fn primary(id: &'static str, name: &'static str, act: Act, cx: &Context<Panel>) -> Button {
    button(id, name, act, cx)
        .min_h(px(39.))
        .px(px(15.))
        .bg(rgb(TEAL))
        .text_color(rgb(WHITE))
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|s| s.bg(rgb(0x085846)))
        .active(|s| s.bg(rgb(0x104639)))
        .focus_visible(|s| {
            s.bg(rgb(0x154d8d))
                .border_color(rgb(0x83beff))
                .text_color(rgb(WHITE))
        })
        .child(name)
}
pub fn secondary(id: &'static str, name: &'static str, act: Act, cx: &Context<Panel>) -> Button {
    button(id, name, act, cx)
        .bg(rgb(WHITE))
        .border_color(rgb(FIELD))
        .child(name)
}
pub fn nav(
    id: &'static str,
    name: &'static str,
    path: &'static str,
    active: bool,
    act: Act,
    cx: &Context<Panel>,
) -> Button {
    button(id, name, act, cx)
        .selected(active)
        .min_h(px(40.))
        .gap(px(11.))
        .justify_start()
        .w_full()
        .when(active, |s| s.bg(rgb(NAV)).font_weight(FontWeight::SEMIBOLD))
        .text_color(rgb(if active { WHITE } else { NAV_TEXT }))
        .hover(|s| s.bg(rgb(0x354e51)))
        .active(|s| s.bg(rgb(0x466163)))
        .focus_visible(|s| {
            s.bg(rgb(NAV))
                .border_color(rgb(ACCENT))
                .text_color(rgb(WHITE))
        })
        .child(icon(path, 18., if active { ACCENT } else { NAV_TEXT }))
        .child(name)
}

// The input already registers its handle as a tab stop. Tracking the same
// handle on its frame would put it in the tab order twice and trap Shift-Tab.
#[derive(IntoElement)]
struct FieldFrame {
    handle: gpui::FocusHandle,
    input: gpui::AnyElement,
}

impl RenderOnce for FieldFrame {
    fn render(self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let handle = self.handle;
        col()
            .w_full()
            .py(px(10.))
            .px(px(12.))
            .bg(rgb(WHITE))
            .text_color(rgb(INK))
            .text_size(px(15.))
            .line_height(px(22.))
            .border_1()
            .rounded(px(8.))
            .border_color(rgb(FIELD))
            .when(handle.is_focused(window), |s| {
                s.border_color(rgb(FOCUS)).bg(rgb(0xf3f9ff))
            })
            .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| handle.focus(w, cx))
            .child(self.input)
    }
}
pub fn field(name: &'static str, f: &Entity<InputState>, cx: &Context<Panel>) -> Div {
    col()
        .gap(px(7.))
        .flex_1()
        .child(bold(name, 14., INK))
        .child(FieldFrame {
            handle: f.focus_handle(cx),
            input: Input::new(f).into_any_element(),
        })
}
pub fn area(name: &'static str, f: &Entity<TextareaState>, cx: &Context<Panel>) -> Div {
    col()
        .gap(px(7.))
        .child(bold(name, 14., INK))
        // In a form, Tab moves focus. Keep Return available for paragraphs.
        .capture_action(|_: &IndentInline, w, cx| {
            cx.stop_propagation();
            w.focus_next(cx);
        })
        .capture_action(|_: &OutdentInline, w, cx| {
            cx.stop_propagation();
            w.focus_prev(cx);
        })
        .child(FieldFrame {
            handle: f.focus_handle(cx),
            input: Textarea::new(f).into_any_element(),
        })
}

// Small line icons share a 24-unit grid and inherit the control's contrast.
pub const QUEUE: &str = "M4 4h6v6H4z M14 4h6v6h-6z M4 14h6v6H4z M14 14h6v6h-6z";
pub const ACTIVITY: &str = "M3 12h4l3-8 4 16 3-8h4";
pub const SETTINGS: &str =
    "M4 7h8m4 0h4M4 17h4m4 0h8M16 7a2 2 0 1 1-4 0 2 2 0 1 1 4 0M12 17a2 2 0 1 1-4 0 2 2 0 1 1 4 0";
pub const REFRESH: &str = "M20 4v6h-6M4 20v-6h6M5 9a8 8 0 0 1 14-2l1 3M4 14l1 3a8 8 0 0 0 14-2";
pub const CLOCK: &str = "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M12 7v5l3 2";
pub const FOLDER: &str =
    "M3 6a2 2 0 0 1 2-2h4l3 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z M4 10h16";
pub const CHECK: &str = "M4 12l5 5L20 6";
pub const NEXT: &str = "M9 5l7 7-7 7";
pub const BACK: &str = "M15 5l-7 7 7 7";
pub const WAIT: &str = "M8 5v14M16 5v14";
pub const ALERT: &str = "M12 7v6m0 4v.01M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0";
pub const ADD: &str = "M12 5v14M5 12h14";
pub const BRANCH: &str =
    "M6 3v12a3 3 0 1 0 3 3 3 3 0 0 0-3-3m0 0c0-5 12 0 12-6a3 3 0 1 1 3-3 3 3 0 0 1-3 3";
pub fn icon(path: &'static str, d: f32, color: u32) -> Svg {
    let xml = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"#
    );
    svg()
        .data(xml.as_bytes())
        .size(px(d))
        .flex_none()
        .text_color(rgb(color))
}
pub fn mark(d: f32) -> Svg {
    svg()
        .data(include_bytes!("../../assets/mark.svg"))
        .size(px(d))
        .flex_none()
        .text_color(rgb(ACCENT))
}
