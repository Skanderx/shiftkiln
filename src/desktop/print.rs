//! The workshop is a full-colour, local vector scene. Render it just once at
//! twice its largest layout size. The small status plates remain tintable.
use super::*;
use gpui::{Div, RenderImage, SvgRenderer, img, svg};
use std::sync::LazyLock;

pub(super) fn raster(bytes: &[u8], scale: f32) -> Option<Arc<RenderImage>> {
    SvgRenderer::new(Arc::new(()))
        .render_single_frame(bytes, scale)
        .ok()
}

static WORKSHOP: LazyLock<Option<Arc<RenderImage>>> =
    LazyLock::new(|| raster(include_bytes!("../../assets/kiln-blocks.svg"), 1.));
static MARK: LazyLock<Option<Arc<RenderImage>>> =
    LazyLock::new(|| raster(include_bytes!("../../assets/mark.svg"), 0.125));

pub(super) fn mark(size: f32) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .when_some(MARK.as_ref(), |s, image| {
            s.child(img(image.clone()).size_full())
        })
}

pub(super) fn workshop(width: f32, mode: Mode) -> Div {
    let height = width * 0.56;
    let lit = matches!(mode, Mode::Running | Mode::Pausing);
    let resting = matches!(mode, Mode::Scheduled | Mode::Limited | Mode::Offline);
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .when_some(WORKSHOP.as_ref(), |s, scene| {
            s.child(img(scene.clone()).w_full().h_full())
        })
        .when(lit || resting, |s| {
            let (data, ink) = if lit {
                (include_str!("../../assets/kiln-light.svg"), ACCENT)
            } else {
                (include_str!("../../assets/kiln-moon.svg"), MIST)
            };
            s.child(
                div().absolute().inset_0().child(
                    svg()
                        .data(data.as_bytes())
                        .w(px(width))
                        .h(px(height))
                        .text_color(rgb(ink)),
                ),
            )
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workshop_rasterizes_with_visible_studs_and_a_transparent_background() {
        assert!(MARK.is_some(), "App icon must render");
        let scene = WORKSHOP
            .as_ref()
            .expect("Bundled workshop illustration must render");
        let pixels = scene.as_bytes(0).unwrap();
        assert_eq!(pixels.len(), 1000 * 560 * 4);
        let alpha = |x: usize, y: usize| pixels[(y * 1000 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0);
        // These samples sit above the blue lintel and in the hot firebox.
        assert_eq!(alpha(378, 166), 255);
        assert_eq!(alpha(436, 420), 255);
    }
}
