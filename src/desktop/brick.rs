//! Front elevations of molded parts. The GPUI button retains the full travel
//! area, its accessible name and its keyboard focus in every visual state.
use super::controls::*;
use gpui::{BoxShadow, FontWeight, div, prelude::*, px, rgb};
use gpui_base::Button;

fn shadow(y: f32, color: u32) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), rgb(color).into())
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Finish {
    Cream,
    Honey,
    Sage,
    Clay,
    Active,
    Tab,
    Joined,
}

impl Finish {
    // Solid face, depressed face, lower side and label.
    pub(super) fn colors(self) -> [u32; 4] {
        match self {
            Self::Cream => [WHITE, 0xe5d9bc, 0xb1a184, NIGHT],
            Self::Honey => [0xe5c08f, 0xdbb07c, 0x956d4c, 0x332919],
            Self::Sage => [0x47685f, 0x3d5f55, 0x233e36, WHITE],
            Self::Clay => [0xf0d8c6, 0xe5c5b2, 0xa67a64, 0x772e24],
            Self::Active => [BLUE, BLUE_EDGE, 0x1c2427, WHITE],
            Self::Tab => [0x44545a, NIGHT_PRESSED, 0x1c2427, PAPER],
            Self::Joined => [PAPER, 0xe9e0c5, PAPER, NIGHT],
        }
    }
}

pub(super) fn key(button: Button, finish: Finish, small: bool) -> Button {
    let joined = finish == Finish::Joined;
    let [face, pressed, side, ink] = finish.colors();
    let travel = if small { 2. } else { 3. };
    let surface = div()
        .id("face")
        .absolute()
        .left_0()
        .right_0()
        .top_0()
        .bottom(px(if joined { 0. } else { travel }))
        .rounded(px(4.))
        .when(joined, |s| s.rounded_b(px(0.)))
        .when(!joined, |s| s.shadow(lip(side, travel)))
        .bg(rgb(face))
        .group_hover("mold", move |s| s.bg(rgb(pressed)))
        .group_active("mold", move |s| {
            s.top(px(travel)).bottom_0().bg(rgb(pressed)).shadow_none()
        });
    // Equal and opposite padding changes keep the target and line box fixed.
    let down = travel * 0.5;
    button
        .group("mold")
        .relative()
        .border_0()
        .rounded(px(4.))
        .min_h(px(if small { 36. } else { 42. }))
        .pt(px(6. - down))
        .pb(px(6. + down))
        .text_color(rgb(ink))
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|s| s.bg(gpui::transparent_black()))
        .active(move |s| {
            s.bg(gpui::transparent_black())
                .pt(px(6. + down))
                .pb(px(6. - down))
        })
        .focus_visible(move |s| {
            s.bg(gpui::transparent_black())
                .text_color(rgb(ink))
                .shadow(vec![
                    shadow(0., FOCUS).spread_radius(px(3.)),
                    shadow(0., WHITE).spread_radius(px(1.5)),
                ])
        })
        .child(surface)
}
