use super::{
    Act, Panel,
    brick::{self, Finish},
};
use gpui::{
    Context, Div, ElementId, Entity, Focusable, FontWeight, SharedString, Svg, div, prelude::*, px,
    rgb, svg,
};
use gpui_base::{
    Button, Input, Textarea,
    input::{IndentInline, InputState, OutdentInline, TextareaState},
};

// Wada 167 and 296. Slate navigation and cream reading surface.
pub const PAPER: u32 = 0xf3ebd2;
pub const WHITE: u32 = 0xfcf8ec;
pub const INK: u32 = 0x253338;
pub const MUTED: u32 = 0x66513b;
pub const LINE: u32 = 0xccc0a4;
pub const FIELD: u32 = 0x8c806b;
pub const TINT: u32 = 0xdce7dc;
pub const TEAL: u32 = 0x26574d;
pub const ACCENT: u32 = 0xe6be8a;
pub const AMBER: u32 = 0x76431e;
pub const WARM: u32 = 0xf0debc;
pub const RED: u32 = 0x8a3d33;
pub const WARN: u32 = 0xf5dfd1;
pub const NIGHT: u32 = 0x34454c;
pub const SCHEDULE_HOVER: u32 = 0x3e555b;
pub const NIGHT_PRESSED: u32 = 0x20383c;
pub const CLOSED_HOURS: u32 = 0x56676d;
pub const PREVIEW_CLOSED_HOURS: u32 = 0xe0d5b8;
pub const MIST: u32 = 0xe8e4d8;
pub const MINT: u32 = 0xb4cdc2;
pub const RUST: u32 = 0x864332;
pub const FOCUS: u32 = 0x064f6e;

pub const BLUE: u32 = 0x3b5964;
pub const BLUE_EDGE: u32 = 0x243f48;

// Paint the lip below the face. Pressing a control changes the relief, never
// the layout or the size of its hit target.
pub fn lip(ink: u32, depth: f32) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow::new(px(0.), px(depth), rgb(ink).into())]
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

// Keep the measured content in layout, including wrapped meter lines.
// The temporary status is painted inside the same bounds.
pub fn loading(content: Div, status: Div) -> Div {
    row()
        .relative()
        .child(content.opacity(0.))
        .child(status.absolute().left_0().top_0())
}

pub fn exception(name: &'static str, ink: u32) -> Div {
    bold(name, 13., ink)
        .px(px(5.))
        .rounded(px(3.))
        .bg(rgb(if ink == RED { WARN } else { WARM }))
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
        .flex_none()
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
/// GPUI suppresses a disabled button's own interaction styles. Its decorative
/// child also needs to stop observing the active group.
pub(super) trait KeyState {
    fn disabled_when(self, disabled: bool) -> Self;
}
impl KeyState for Button {
    fn disabled_when(self, disabled: bool) -> Self {
        self.disabled(disabled)
            .when(disabled, |b| b.group("inactive-key"))
    }
}

pub fn primary(id: &'static str, name: &'static str, act: Act, cx: &Context<Panel>) -> Button {
    brick::key(button(id, name, act, cx).px(px(16.)), Finish::Sage, false).child(name)
}
pub fn secondary(id: &'static str, name: &'static str, act: Act, cx: &Context<Panel>) -> Button {
    brick::key(button(id, name, act, cx).px(px(14.)), Finish::Cream, false).child(name)
}
struct HelpTip(SharedString);
impl Render for HelpTip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        label(self.0.clone(), 13., WHITE)
            .id("shortcut")
            .role(gpui::Role::Tooltip)
            .max_w(px(280.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(rgb(INK))
    }
}

// GPUI's pointer tooltip and keyboard focus share the same popup and text.
// The canvas only supplies an anchor and never takes a tab stop.
#[derive(IntoElement)]
pub struct WithHelp {
    pub button: Button,
    pub id: &'static str,
    pub help: SharedString,
}

impl RenderOnce for WithHelp {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let help = self.help;
        let pointer = help.clone();
        let handle = window
            .use_keyed_state(self.id, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        self.button
            .track_focus(&handle)
            .aria_description(help.clone())
            .tooltip(move |_, cx| cx.new(|_| HelpTip(pointer.clone())).into())
            .when(
                handle.is_focused(window) && window.last_input_was_keyboard(),
                |s| {
                    s.child(
                        gpui::canvas(
                            move |bounds, window, cx| {
                                window.set_tooltip(gpui::AnyTooltip {
                                    view: cx.new(|_| HelpTip(help.clone())).into(),
                                    mouse_position: bounds.bottom_left(),
                                    check_visible_and_update: std::rc::Rc::new(|_, _, _| true),
                                });
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                },
            )
    }
}

pub fn inspect_row(button: Button, selected: bool) -> Button {
    button
        .w_full()
        .justify_start()
        .selected(selected)
        .aria_selected(selected)
        .aria_expanded(selected)
        .when(selected, |s| s.bg(rgb(TINT)))
        .child(icon(if selected { DOWN } else { NEXT }, 15., TEAL))
}

pub fn show_more(cx: &Context<Panel>) -> Div {
    row().child(secondary("more", "Show more", Act::More, cx))
}

pub fn nav(
    id: &'static str,
    name: &'static str,
    active: bool,
    compact: bool,
    target: super::Screen,
    cx: &Context<Panel>,
) -> Button {
    let finish = if active { Finish::Joined } else { Finish::Tab };
    brick::key(button(id, name, Act::Go(target), cx), finish, false)
        .selected(active)
        .aria_selected(active)
        .aria_toggled(active.into())
        .flex_1()
        .min_w_0()
        .px(px(if compact { 3. } else { 13. }))
        .text_size(px(if compact { 13. } else { 15. }))
        .font_weight(FontWeight::MEDIUM)
        .child(name)
}
pub fn choice(
    id: &'static str,
    name: &'static str,
    active: bool,
    act: Act,
    cx: &Context<Panel>,
) -> Button {
    let finish = if active {
        Finish::Active
    } else {
        Finish::Cream
    };
    brick::key(button(id, name, act, cx), finish, true)
        .selected(active)
        .aria_toggled(active.into())
        .aria_selected(active)
        .when(active, |s| s.underline())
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
fn field_label(name: &'static str, handle: gpui::FocusHandle) -> Div {
    bold(name, 14., INK)
        .cursor_text()
        .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| handle.focus(w, cx))
}

pub fn field(name: &'static str, f: &Entity<InputState>, cx: &Context<Panel>) -> Div {
    input_field(name, f, Input::new(f), cx)
}

pub fn command_field(name: &'static str, f: &Entity<InputState>, cx: &Context<Panel>) -> Div {
    input_field(
        name,
        f,
        div().w_full().font_family("Menlo").child(Input::new(f)),
        cx,
    )
}

fn input_field(
    name: &'static str,
    f: &Entity<InputState>,
    input: impl IntoElement,
    cx: &Context<Panel>,
) -> Div {
    col()
        .gap(px(7.))
        .flex_1()
        .child(field_label(name, f.focus_handle(cx)))
        .child(FieldFrame {
            handle: f.focus_handle(cx),
            input: input.into_any_element(),
        })
}
pub fn area(name: &'static str, f: &Entity<TextareaState>, cx: &Context<Panel>) -> Div {
    col()
        .gap(px(7.))
        .child(field_label(name, f.focus_handle(cx)))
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
pub const SETTINGS: &str =
    "M4 7h8m4 0h4M4 17h4m4 0h8M16 7a2 2 0 1 1-4 0 2 2 0 1 1 4 0M12 17a2 2 0 1 1-4 0 2 2 0 1 1 4 0";
pub const PLAY: &str = "M6 4l13 8L6 20z";
pub const DOWN: &str = "M5 9l7 7 7-7";
pub const UP: &str = "M5 15l7-7 7 7";
pub const ANSWER: &str = "M4 4h16v12H10l-6 5z M9 8a3 3 0 0 1 6 0c0 2-3 2-3 3m0 2v.01";
pub const ARROW: &str = "M3 12h17m-7-7 7 7-7 7";
pub const STOP: &str = "M5 5l14 14M19 5 5 19";
pub const REFRESH: &str = "M20 4v6h-6M4 20v-6h6M5 9a8 8 0 0 1 14-2l1 3M4 14l1 3a8 8 0 0 0 14-2";
pub const CLOCK: &str = "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M12 7v5l3 2";
pub const FOLDER: &str =
    "M3 6a2 2 0 0 1 2-2h4l3 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z M4 10h16";
pub const CHECK: &str = "M4 12l5 5L20 6";
pub const NEXT: &str = "M9 5l7 7-7 7";
pub const BACK: &str = "M15 5l-7 7 7 7";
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
    fn schedule_spans_and_markers_have_graphical_contrast() {
        // The dark strip carries marks. Their outline separates them from open hours.
        for (a, b) in [
            (MINT, CLOSED_HOURS),
            (TEAL, PREVIEW_CLOSED_HOURS),
            (ACCENT, CLOSED_HOURS),
            (WHITE, CLOSED_HOURS),
            (NIGHT, MINT),
        ] {
            let ratio = contrast(a, b);
            assert!(ratio >= 3., "{a:06x} against {b:06x}: {ratio}");
        }
    }

    #[test]
    fn focus_borders_contrast_with_brick_faces() {
        for (border, face) in [(FOCUS, ACCENT), (ACCENT, BLUE_EDGE), (ACCENT, FOCUS)] {
            let ratio = contrast(border, face);
            assert!(ratio >= 3., "{border:06x} on {face:06x}: {ratio}");
        }
    }

    #[test]
    fn the_two_focus_rings_cover_light_and_dark_materials() {
        use Finish::*;
        assert!(contrast(FOCUS, WHITE) >= 3.);
        assert!(contrast(FIELD, WHITE) >= 3.);
        assert!(contrast(FOCUS, PAPER) >= 3.);
        assert!(contrast(WHITE, NIGHT) >= 3.);
        for finish in [Cream, Honey, Sage, Clay, Active, Tab, Joined] {
            let [face, foot, _, _] = finish.colors();
            for color in [face, foot] {
                let ratio = contrast(FOCUS, color).max(contrast(WHITE, color));
                assert!(ratio >= 3., "focus ring on {color:06x}: {ratio}");
            }
        }
    }

    #[test]
    fn contrast_across_the_entire_button_travel() {
        use Finish::*;
        for material in [Cream, Honey, Sage, Clay, Active, Tab, Joined] {
            let [face, foot, _, ink] = material.colors();
            for color in [face, foot] {
                let ratio = contrast(ink, color);
                assert!(ratio >= 4.5, "{ink:06x} on {color:06x}: {ratio}");
            }
        }
    }

    #[test]
    fn labels_stay_legible_on_brick_faces() {
        for (ink, face) in [
            (INK, WHITE),
            (WHITE, INK),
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
            (ACCENT, SCHEDULE_HOVER),
            (ACCENT, NIGHT_PRESSED),
            (MIST, NIGHT_PRESSED),
            (MIST, NIGHT),
        ] {
            let ratio = contrast(ink, face);
            assert!(ratio >= 4.5, "{ink:06x} on {face:06x}: {ratio}");
        }
    }
}
