//! Small screen prints. Each ink is a single GPUI mask, cached at the display
//! scale. No external fonts, image downloads or continuously animated surfaces.
use super::*;
use gpui::{Div, svg};

// A kiln and sawtooth workshop in the hills. The same plate is used for the
// frontispiece, the small queue panorama and the end-of-shift view.
pub(super) fn workshop(width: f32, mode: Mode) -> Div {
    let firing = matches!(mode, Mode::Running | Mode::Pausing);
    let sky = if matches!(mode, Mode::Scheduled | Mode::Limited | Mode::Offline) {
        (0xaedace, include_str!("../../assets/kiln-moon.svg"))
    } else {
        (ACCENT, include_str!("../../assets/kiln-sun.svg"))
    };
    let height = width * 0.56;
    let plates = [
        (0x618780, include_str!("../../assets/kiln-sky.svg")),
        sky,
        (0x42716b, include_str!("../../assets/kiln-hills.svg")),
        (NIGHT, include_str!("../../assets/kiln-workshop.svg")),
        (
            if firing { 0xffc469 } else { MIST },
            include_str!("../../assets/kiln-light.svg"),
        ),
    ];
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .children(plates.into_iter().map(|(ink, plate)| {
            div().absolute().inset_0().child(
                svg()
                    .data(plate.as_bytes())
                    .w(px(width))
                    .h(px(height))
                    .text_color(rgb(ink)),
            )
        }))
}

// A pyrometric cone leans as the *configured* limit approaches. The percentage
// and threshold are always printed alongside. Only five cache keys are needed.
pub(super) fn cone(used: u8, limit: u8, ink: u32) -> gpui::Svg {
    let proportion = u16::from(used) * 100 / u16::from(limit.max(1));
    let outline = match proportion {
        0..60 => "M2 18 6 1 10 18Z",
        60..75 => "M2 18Q6 6 10 2L10 18Z",
        75..90 => "M2 18Q6 5 15 4Q10 11 10 18Z",
        90..100 => "M2 18Q6 4 18 9Q10 10 10 18Z",
        _ => "M2 18Q7 5 19 17L10 18Z",
    };
    let data = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 22"><path fill="currentColor" d="{outline} M1 19H19V21H1Z"/></svg>"#
    );
    svg()
        .data(data.as_bytes())
        .flex_none()
        .w(px(16.))
        .h(px(18.))
        .text_color(rgb(ink))
}
