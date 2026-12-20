use super::{Act, Panel};
use gpui::{
    Context, Div, ElementId, Entity, Focusable, FontWeight, SharedString, Svg, div, prelude::*, px,
    rgb, svg,
};
use gpui_base::{
    Button, Input, Textarea,
    input::{IndentInline, InputState, OutdentInline, TextareaState},
};

// Pale baseplate, dark enamel and moulded controls. Reserve the hot colours for status.
pub const PAPER: u32 = 0xf4f4ec;
pub const WHITE: u32 = 0xfffefa;
pub const INK: u32 = 0x142844;
pub const MUTED: u32 = 0x4c5f75;
pub const LINE: u32 = 0xd5dce3;
pub const FIELD: u32 = 0x73859e;
pub const TINT: u32 = 0xdeefe9;
pub const TEAL: u32 = 0x006250;
pub const ACCENT: u32 = 0xffce48;
pub const AMBER: u32 = 0x843800;
pub const WARM: u32 = 0xffedbb;
pub const RED: u32 = 0x9e2825;
pub const WARN: u32 = 0xffe8e2;
pub const NIGHT: u32 = 0x142849;
pub const MIST: u32 = 0xd4e4ff;
pub const MINT: u32 = 0x74e4ca;
pub const RUST: u32 = 0xb53d23;
pub const FOCUS: u32 = 0x174da2;

pub const BLUE: u32 = 0x1658ba;
pub const BLUE_EDGE: u32 = 0x0c3889;
pub const HONEY: u32 = 0xc87a0e;

// Paint the lip below the face. Pressing a control changes the relief, never
// the layout or the size of its hit target.
pub fn lip(ink: u32, depth: f32) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow::new(px(0.), px(depth), rgb(ink).into())]
}

// Studs live in the reserved space above the active tab. They are decorative,
// have no focus handles, and never displace the control's name.
fn tab_studs() -> Div {
    row()
        .absolute()
        .top(px(-5.))
        .left(gpui::relative(0.5))
        .ml(px(-15.))
        .gap(px(8.))
        .children((0..2).map(|_| {
            div()
                .w(px(11.))
                .h(px(5.))
                .rounded_t(px(2.))
                .bg(rgb(0xf7a923))
                .border_t_2()
                .border_color(rgb(0xffdf72))
        }))
}

pub fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
pub fn row() -> Div {
    div().flex().flex_row().items_center().min_w_0()
}
pub fn label(t: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        // Labels in a row must wrap before they push a sibling action out
        // of the viewport. Fixed-width value columns opt out on their frame.
        .min_w_0()
        .text_size(px(size))
        .line_height(px((size * 1.4).ceil()))
        .text_color(rgb(color))
        .child(t.into())
}
pub fn bold(t: impl Into<SharedString>, size: f32, color: u32) -> Div {
    label(t, size, color).font_weight(FontWeight::SEMIBOLD)
}
pub fn display_title(t: impl Into<SharedString>, size: f32, color: u32) -> Div {
    label(t, size, color)
        .font_family("Avenir Next")
        .font_weight(FontWeight::BOLD)
}
pub fn heading(t: impl Into<SharedString>) -> Div {
    display_title(t, 29., INK).line_height(px(36.))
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
pub fn mono(t: impl Into<SharedString>, color: u32) -> Div {
    label(t, 12., color).font_family("Menlo")
}

pub fn eyebrow(t: impl Into<SharedString>, color: u32) -> Div {
    mono(t, color).font_weight(FontWeight::SEMIBOLD)
}

pub fn hairline() -> Div {
    div().w(px(1.)).h(px(20.)).bg(rgb(LINE)).flex_none()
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
        .rounded(px(5.))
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
        .min_h(px(40.))
        .px(px(15.))
        .bg(rgb(BLUE))
        .shadow(lip(BLUE_EDGE, 3.))
        .text_color(rgb(WHITE))
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|s| s.bg(rgb(0x104ba8)))
        .active(|s| s.bg(rgb(BLUE_EDGE)).shadow(lip(BLUE_EDGE, 1.)))
        .focus_visible(|s| {
            s.bg(rgb(BLUE_EDGE))
                .border_color(rgb(ACCENT))
                .text_color(rgb(WHITE))
        })
        .child(name)
}
pub fn secondary(id: &'static str, name: &'static str, act: Act, cx: &Context<Panel>) -> Button {
    button(id, name, act, cx)
        .bg(rgb(WHITE))
        .border_color(rgb(FIELD))
        .shadow(lip(0x98a9bd, 2.))
        .active(|s| s.shadow(lip(FIELD, 0.)))
        .child(name)
}
// Selected controls also need explicit AccessKit state. Button::selected
// only affects styles. Use toggle state for choices and expanded for detail.
pub fn nav(
    id: &'static str,
    name: &'static str,
    path: &'static str,
    active: bool,
    compact: bool,
    act: Act,
    cx: &Context<Panel>,
) -> Button {
    let ink = if active { INK } else { MUTED };
    button(id, name, act, cx)
        .selected(active)
        .aria_toggled(active.into())
        .min_h(px(36.))
        .px(px(if compact { 6. } else { 12. }))
        .gap(px(7.))
        .text_size(px(if compact { 13. } else { 14. }))
        .text_color(rgb(ink))
        .when(active, |s| {
            s.bg(rgb(ACCENT))
                .text_color(rgb(INK))
                .shadow(lip(HONEY, 3.))
                .font_weight(FontWeight::BOLD)
                .hover(|s| s.bg(rgb(0xffd85f)))
                .active(|s| s.bg(rgb(0xf6b634)).shadow(lip(HONEY, 1.)))
                .focus_visible(|s| s.border_color(rgb(FOCUS)))
                .child(tab_studs())
        })
        .when(!compact, |s| s.child(icon(path, 17., ink)))
        .child(name)
}

pub fn choice(
    id: &'static str,
    name: &'static str,
    active: bool,
    act: Act,
    cx: &Context<Panel>,
) -> Button {
    button(id, name, act, cx)
        .selected(active)
        .aria_toggled(active.into())
        .border_color(rgb(if active { TEAL } else { FIELD }))
        .bg(rgb(if active { TINT } else { WHITE }))
        .shadow(lip(if active { TEAL } else { 0xa4b2c3 }, 2.))
        .active(|s| s.shadow(lip(FIELD, 0.)))
        .when(active, |s| {
            s.text_color(rgb(TEAL))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon(CHECK, 15., TEAL))
        })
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
            .py(px(9.))
            .px(px(12.))
            .bg(rgb(WHITE))
            .text_color(rgb(INK))
            .text_size(px(15.))
            .line_height(px(22.))
            .border_1()
            .rounded(px(5.))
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
pub const QUEUE: &str = "M3 5h2m4 0h12M3 12h2m4 0h12M3 19h2m4 0h12";
pub const PLAY: &str = "M6 4l13 8L6 20z";
pub const DOWN: &str = "M5 9l7 7 7-7";
pub const UP: &str = "M5 15l7-7 7 7";
pub const ANSWER: &str = "M4 4h16v12H10l-6 5z M9 8a3 3 0 0 1 6 0c0 2-3 2-3 3m0 2v.01";
pub const ARROW: &str = "M3 12h17m-7-7 7 7-7 7";
pub const STOP: &str = "M5 5l14 14M19 5 5 19";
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
#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(value: u32) -> f32 {
        let channel = |shift: u32| {
            let v = ((value >> shift) & 255) as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    fn contrast(ink: u32, face: u32) -> f32 {
        let (a, b) = (luminance(ink), luminance(face));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn focus_borders_contrast_with_brick_faces() {
        for (border, face) in [(FOCUS, ACCENT), (ACCENT, BLUE_EDGE), (ACCENT, FOCUS)] {
            let ratio = contrast(border, face);
            assert!(ratio >= 3., "{border:06x} on {face:06x}: {ratio}");
        }
    }

    #[test]
    fn labels_stay_legible_on_brick_faces() {
        for (ink, face) in [
            (WHITE, BLUE),
            (WHITE, BLUE_EDGE),
            (INK, ACCENT),
            (INK, PAPER),
            (MUTED, WHITE),
            (MUTED, PAPER),
            (TEAL, TINT),
            (AMBER, WARM),
            (RED, WARN),
            (RUST, PAPER),
            (ACCENT, NIGHT),
            (MIST, NIGHT),
        ] {
            let ratio = contrast(ink, face);
            assert!(ratio >= 4.5, "{ink:06x} on {face:06x}: {ratio}");
        }
    }
}
