//! Front elevations of molded parts. The GPUI button retains the full travel
//! area, its accessible name and its keyboard focus in every visual state.
use super::controls::*;
use gpui::{
    BoxShadow, Div, FontWeight, div, linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba,
};
use gpui_base::Button;

pub(super) const EDGE: u32 = 0x26343a;

fn shadow(y: f32, color: u32) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), rgb(color).into())
}
fn soft(y: f32, blur: f32, color: u32) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), rgba(color).into()).blur_radius(px(blur))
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
    // Upper edge, face, lower face, attached side, label.
    pub(super) fn colors(self) -> [u32; 5] {
        match self {
            Self::Cream => [0xfffaed, 0xf4ecd7, 0xe5d9bc, 0xb1a184, NIGHT],
            Self::Honey => [0xf4d6aa, 0xe5c08f, 0xdbb07c, 0x956d4c, 0x332919],
            Self::Sage => [0x79958a, 0x47685f, 0x3d5f55, 0x233e36, WHITE],
            Self::Clay => [0xf8dfce, 0xf0d8c6, 0xe5c5b2, 0xa67a64, 0x772e24],
            Self::Tab | Self::Active => [0x60747b, 0x44545a, 0x3c4b51, 0x1c2427, PAPER],
            Self::Joined => [0xfff9e6, PAPER, PAPER, PAPER, NIGHT],
        }
    }
}

fn relief(shine: u32, side: u32, depth: f32) -> Vec<BoxShadow> {
    vec![
        shadow(2., shine).inset(),
        soft(-1., 0., 0x2819001e).inset(),
        soft(depth + 2., 3., 0x1d17132b),
        shadow(depth, side),
    ]
}

// A recessed rib is part of the face. It is inset, so no decoration is
// positioned outside the hit area or on top of the neighbouring button.
fn rib(start: bool, dark: bool, small: bool) -> Div {
    let inset = px(if small { 4. } else { 6. });
    div()
        .absolute()
        .when(start, |s| s.left(inset))
        .when(!start, |s| s.right(inset))
        .top(gpui::relative(0.21))
        .bottom(gpui::relative(0.21))
        .w(px(if small { 2. } else { 3. }))
        .rounded(px(1.5))
        .bg(rgba(if dark { 0x14232665 } else { 0x39281028 }))
        .border_r_1()
        .border_color(rgba(0xffffff36))
}

pub(super) fn key(button: Button, finish: Finish, small: bool) -> Button {
    let joined = finish == Finish::Joined;
    let selected = finish == Finish::Active;
    let tab = finish == Finish::Tab || joined;
    let dark = matches!(finish, Finish::Tab | Finish::Active | Finish::Sage);
    let [shine, face, foot, side, ink] = finish.colors();
    let travel = if small { 4. } else { 5. };
    let depth = if joined {
        0.
    } else if selected {
        2.
    } else {
        travel
    };
    let drop = if joined { 0. } else { travel - depth };
    let rest = if joined {
        vec![shadow(2., shine).inset()]
    } else {
        relief(shine, side, depth)
    };
    let surface = div()
        .id("face")
        .absolute()
        .left_0()
        .right_0()
        .top(px(drop))
        .bottom(px(depth))
        .rounded(px(6.))
        .when(tab, |s| {
            s.rounded_t(px(7.))
                .rounded_b(px(if joined { 0. } else { 4. }))
        })
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(face), 0.),
            linear_color_stop(rgb(foot), 1.),
        ))
        .shadow(rest)
        .group_hover("mold", move |s| s.bg(rgb(face)))
        .group_active("mold", move |s| {
            s.top(px(travel))
                .bottom_0()
                .bg(rgb(if joined { 0xe9e0c5 } else { foot }))
                .shadow(vec![
                    soft(1., 1., 0x16232033).inset(),
                    soft(1., 2., 0x17222221),
                ])
        })
        .child(rib(true, dark, small))
        .child(rib(false, dark, small));
    // The sum of top and bottom padding stays constant. This translates all
    // content, including icons, by exactly the distance traveled by the face.
    let shift = drop - travel * 0.5;
    let down = travel * 0.5;
    button
        .group("mold")
        .relative()
        .border_0()
        .rounded(px(6.))
        .min_h(px(if small { 36. } else { 42. }))
        .pt(px(6. + shift))
        .pb(px(6. - shift))
        .text_color(rgb(ink))
        .font_weight(FontWeight::BOLD)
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
