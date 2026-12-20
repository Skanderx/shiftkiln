//! Front elevations of molded parts. The GPUI button retains the full travel
//! area, its accessible name and its keyboard focus in every visual state.
use super::{controls::*, print::raster};
use gpui::{
    Bounds, BoxShadow, Canvas, Div, FontWeight, RenderImage, canvas, div, linear_color_stop,
    linear_gradient, point, prelude::*, px, rgb, rgba, size,
};
use gpui_base::Button;
use std::sync::{Arc, LazyLock};

pub(super) const SLATE: u32 = 0x34454c;
pub(super) const EDGE: u32 = 0x26343a;

static WALL: LazyLock<Option<Arc<RenderImage>>> =
    LazyLock::new(|| raster(include_bytes!("../../assets/wall.svg"), 1.));

// Search outwards by at most one module. Test both edges so a joint
// can land flush even when the window spans a fractional number of points.
// Break ties towards the left consistently as the window grows.
fn wall_origin(view: f32) -> f32 {
    let center = view * 0.5;
    let fits = |origin: f32| {
        [
            0., 48., 120., 168., 216., 264., 288., 336., 384., 456., 504.,
        ]
        .iter()
        .all(|joint| {
            let x = origin + joint;
            [x, view - x].into_iter().all(|edge| {
                let cut = edge.rem_euclid(576.);
                cut == 0. || cut >= 24.
            })
        })
    };
    for i in 0..=24 {
        let left = center.floor() - i as f32;
        let right = center.ceil() + i as f32;
        for origin in [left, view - right, view - left, right] {
            if fits(origin) {
                return origin;
            }
        }
    }
    center.floor()
}

pub(super) fn wall(foot: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), w, _| {
            let Some(tile) = WALL.as_ref() else { return };
            let pixels = tile.size(0);
            let pitch = size(
                px(pixels.width.0 as f32 / 2.),
                px(pixels.height.0 as f32 / 2.),
            );
            let mut first = bounds.left() + px(wall_origin(f32::from(bounds.size.width)));
            while first > bounds.left() {
                first -= pitch.width;
            }
            // The dark lower edge of the housing meets a horizontal joint.
            let mut y = bounds.bottom() - px(foot);
            while y > bounds.top() {
                y -= pitch.height;
            }
            let mut cursor = point(first, y);
            while cursor.y < bounds.bottom() {
                cursor.x = first;
                while cursor.x < bounds.right() {
                    let rect = Bounds::new(cursor, pitch);
                    if w.paint_image(bounds, rect, Default::default(), tile.clone(), 0, false)
                        .is_err()
                    {
                        return;
                    }
                    cursor.x += pitch.width;
                }
                cursor.y += pitch.height;
            }
        },
    )
    .absolute()
    .inset_0()
}

fn shadow(y: f32, color: u32) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), rgb(color).into())
}
fn soft(y: f32, blur: f32, color: u32) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), rgba(color).into()).blur_radius(px(blur))
}

// Widths include the housing. Reserve the plinth's depth outside the paper.
pub(super) struct Layout {
    pub rim: f32,
    pub gutter: f32,
    pub top: f32,
    pub width: f32,
    pub short: bool,
}
impl Layout {
    pub fn new(view: f32, height: f32) -> Self {
        let short = height < 570.;
        let (gutter, rim) = if view < 360. {
            (10., 6.)
        } else if view < 530. {
            (12., 8.)
        } else if view < 840. {
            (20., 10.)
        } else {
            (36., 12.)
        };
        let top = (8. + ((height - 520.) / 55.).round() * 4.).clamp(6., 48.);
        let width = (view - 2. * gutter).min(1104.) - 2. * rim;
        Self {
            rim,
            gutter,
            top,
            width,
            short,
        }
    }
    pub fn frame(&self) -> Div {
        col()
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(px(1104.))
            .bg(rgb(SLATE))
            .px(px(self.rim))
            .pb(px(self.rim + 3.))
            .rounded(px(14.))
            .shadow(vec![
                shadow(2., 0x4b5c63).inset(),
                shadow(-1., 0x1e292c).inset(),
                soft(11., 16., 0x291a0d59),
                soft(6., 5., 0x291a0d4d),
                shadow(5., EDGE),
            ])
    }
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
            Self::Cream => [0xfffaed, 0xf4ecd7, 0xe5d9bc, 0xb1a184, SLATE],
            Self::Honey => [0xf4d6aa, 0xe5c08f, 0xdbb07c, 0x956d4c, 0x332919],
            Self::Sage => [0x79958a, 0x47685f, 0x3d5f55, 0x233e36, WHITE],
            Self::Clay => [0xf8dfce, 0xf0d8c6, 0xe5c5b2, 0xa67a64, 0x772e24],
            Self::Tab | Self::Active => [0x60747b, 0x44545a, 0x3c4b51, 0x1c2427, PAPER],
            Self::Joined => [0xfff9e6, PAPER, PAPER, PAPER, SLATE],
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_wall_centers_without_edge_slivers() {
        assert_eq!(wall_origin(1000.), 500.);
        for view in [
            320., 360., 375., 390., 396., 530., 650., 675., 740., 768., 919., 920., 936., 1024.,
            1280., 1440.,
        ] {
            let origin = wall_origin(view);
            assert!((origin - view / 2.).abs() <= 25.);
            for pos in [
                0., 48., 120., 168., 216., 264., 288., 336., 384., 456., 504.,
            ] {
                for edge in [origin + pos, view - origin - pos] {
                    let cut = edge.rem_euclid(576.);
                    assert!(cut == 0. || cut >= 24., "sliver at {view}");
                }
            }
        }
    }
    // Moving each edge through one full tile covers all repeat phases.
    #[test]
    fn resize_keeps_joints_close_to_center_on_both_display_scales() {
        for scale in [1., 2.] {
            let mut previous = wall_origin(320.);
            for i in 1..=1152 * scale as i32 {
                let view = 320. + i as f32 / scale;
                let origin = wall_origin(view);
                assert!((origin - previous).abs() <= 24., "jump at {view}");
                assert!((origin - view * 0.5).abs() <= 24., "off center at {view}");
                for joint in [0., 2., 5., 7., 9., 11., 12., 14., 16., 19., 21.] {
                    let x = origin + 24. * joint;
                    for edge in [x, view - x] {
                        let cut = edge.rem_euclid(576.);
                        assert!(cut == 0. || cut >= 24., "sliver at {view}");
                    }
                }
                previous = origin;
            }
        }
    }
    #[test]
    fn wall_has_four_opaque_courses() {
        let img = WALL.as_ref().expect("The local wall must render");
        let bytes = img.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 1152 * 384 * 4);
        assert!(bytes.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        // All faces are lighter than the grout. Test the repeat and each
        // joint independently, including the two clipped end pieces.
        for (y, joints) in [
            [0, 7, 11, 16, 19].as_slice(),
            &[2, 9, 14, 21],
            &[0, 5, 12, 16, 19],
            &[2, 9, 14, 21],
        ]
        .into_iter()
        .enumerate()
        {
            let seam = |x: usize| bytes[((y * 96 + 48) * 1152 + x) * 4 + 1] < 125;
            for x in 0..24 {
                assert_eq!(seam(x * 48), joints.contains(&x));
                assert!(!seam(x * 48 + 24));
            }
        }
    }
}
