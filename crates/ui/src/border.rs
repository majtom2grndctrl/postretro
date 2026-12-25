// A laid-out 9-slice border: corner sizing, texture cuts, and the stand-in for a
// missing texture.
// See: context/lib/ui.md §1

use super::UiInstance;

/// Clamp a near/far inset pair to `extent` so the two never overlap, the near
/// one winning. Matches `axis` in ui_quad.wgsl.
pub(crate) fn clamp_insets(extent: f32, near: f32, far: f32) -> (f32, f32) {
    let extent = extent.max(0.0);
    let near = near.clamp(0.0, extent);
    (near, far.clamp(0.0, extent - near))
}

/// Thinnest side, in device pixels, of the rim drawn for a border whose texture
/// is missing: a zero `slice` must still show the mistake.
const MISSING_BORDER_RIM: f32 = 2.0;

/// Longest side, in device pixels, a corner can ask for before it is fitted to
/// its rect. `slice` and `scale` are each finite, but their product may not be.
const MAX_BORDER_SIDE: f32 = 1.0e9;

/// One authored 9-slice border, laid out but not yet bound to its texture. The
/// texture's size is known only to the image registry, so the renderer turns
/// this into a [`UiInstance`] when it resolves the key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiBorder {
    /// Device-pixel rect: `[x, y, width, height]`.
    pub rect: [f32; 4],
    /// Drawn corner insets in whole device pixels: `[left, top, right, bottom]`.
    pub margin: [f32; 4],
    /// Texture insets in texture pixels: `[left, top, right, bottom]`.
    pub slice: [f32; 4],
    /// Linear RGBA multiplied into every texel.
    pub tint: [f32; 4],
    pub draw_center: bool,
}

impl UiBorder {
    /// Lay a border out on `rect`. `px_per_texel` is device pixels per texture
    /// pixel: the authored scale times the UI scale.
    pub fn new(
        rect: [f32; 4],
        slice: [f32; 4],
        px_per_texel: f32,
        tint: [f32; 4],
        draw_center: bool,
    ) -> Self {
        let px_per_texel = px_per_texel.min(f32::MAX);
        let margin = slice.map(|texels| (texels * px_per_texel).min(MAX_BORDER_SIDE));
        Self {
            rect,
            margin: fit_margin(rect, margin),
            slice,
            tint,
            draw_center,
        }
    }

    /// The drawable instance over a `texture_size` texture.
    pub fn instance(&self, texture_size: [f32; 2]) -> UiInstance {
        let [width, height] = texture_size.map(|extent| extent.max(1.0));
        let (left, right) = clamp_insets(width, self.slice[0], self.slice[2]);
        let (top, bottom) = clamp_insets(height, self.slice[1], self.slice[3]);
        UiInstance {
            rect: self.rect,
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            color: self.tint,
            margin: self.margin,
            uv_margin: [left / width, top / height, right / width, bottom / height],
            draw_center: u32::from(self.draw_center),
        }
    }

    /// What draws when the texture is missing: a magenta rim over the white
    /// texel. Never a centre, so the content stays readable.
    pub fn missing_instance(&self) -> UiInstance {
        UiInstance {
            draw_center: 0,
            ..UiInstance::panel(
                self.rect,
                [1.0, 0.0, 1.0, 1.0],
                fit_margin(
                    self.rect,
                    self.margin.map(|side| side.max(MISSING_BORDER_RIM)),
                ),
            )
        }
    }
}

/// Snap 9-slice margins to whole pixels. When opposite corners overrun the
/// rect, every side shrinks by one common factor, so corners keep their shape.
fn fit_margin(rect: [f32; 4], margin: [f32; 4]) -> [f32; 4] {
    let ratio = |extent: f32, sum: f32| {
        if sum > extent {
            extent.max(0.0) / sum
        } else {
            1.0
        }
    };
    let fit = ratio(rect[2], margin[0] + margin[2]).min(ratio(rect[3], margin[1] + margin[3]));
    let [left, top, right, bottom] = margin.map(|side| (side * fit).round());
    // Rounding both sides up can overrun by a pixel.
    let (left, right) = clamp_insets(rect[2], left, right);
    let (top, bottom) = clamp_insets(rect[3], top, bottom);
    [left, top, right, bottom]
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: [f32; 4] = [8.0, 4.0, 8.0, 4.0];

    #[test]
    fn border_corners_keep_their_size_and_texture_cut_as_the_rect_grows() {
        let small = UiBorder::new([0.0, 0.0, 40.0, 20.0], FRAME, 2.0, [1.0; 4], true);
        let large = UiBorder::new([0.0, 0.0, 400.0, 200.0], FRAME, 2.0, [1.0; 4], true);
        assert_eq!(small.margin, [16.0, 8.0, 16.0, 8.0]);
        assert_eq!(large.margin, small.margin);
        for border in [small, large] {
            assert_eq!(
                border.instance([32.0, 16.0]).uv_margin,
                [0.25, 0.25, 0.25, 0.25],
                "the cut is a fraction of the texture, not of the rect",
            );
        }
    }

    #[test]
    fn border_wider_than_its_rect_shrinks_every_side_by_one_factor() {
        // 16 + 16 px of corner in 16 px: half size on both axes.
        let border = UiBorder::new([0.0, 0.0, 16.0, 100.0], FRAME, 2.0, [1.0; 4], true);
        assert_eq!(border.margin, [8.0, 4.0, 8.0, 4.0]);
        // An odd extent rounds both sides up; the far one gives the pixel back.
        let odd = UiBorder::new([0.0, 0.0, 15.0, 100.0], FRAME, 2.0, [1.0; 4], true);
        assert_eq!(odd.margin[0] + odd.margin[2], 15.0);
        let empty = UiBorder::new([0.0; 4], FRAME, 2.0, [1.0; 4], true);
        assert_eq!(empty.margin, [0.0; 4]);
    }

    /// Each input passes the descriptor checks alone; only the product overflows.
    /// A NaN margin panicked in `clamp_insets`.
    #[test]
    fn border_size_past_f32_range_still_lays_out_inside_its_rect() {
        for (slice, px_per_texel) in [
            ([1e30; 4], 1e30),
            ([f32::MAX; 4], 1.0),
            ([0.0; 4], f32::MAX * 3.0),
        ] {
            let border = UiBorder::new([0.0, 0.0, 40.0, 40.0], slice, px_per_texel, [1.0; 4], true);
            let side = if slice[0] > 0.0 { 20.0 } else { 0.0 };
            assert_eq!(border.margin, [side; 4], "{slice:?} at {px_per_texel}");
        }
    }

    #[test]
    fn border_slice_past_the_texture_clamps_to_it() {
        let border = UiBorder::new(
            [0.0, 0.0, 100.0, 100.0],
            [24.0, 0.0, 24.0, 0.0],
            1.0,
            [1.0; 4],
            true,
        );
        assert_eq!(
            border.instance([32.0, 32.0]).uv_margin,
            [0.75, 0.0, 0.25, 0.0]
        );
    }

    #[test]
    fn missing_border_draws_a_visible_rim_and_no_center_even_with_a_zero_slice() {
        let border = UiBorder::new([0.0, 0.0, 50.0, 50.0], [0.0; 4], 1.0, [1.0; 4], true);
        let rim = border.missing_instance();
        assert_eq!(rim.margin, [2.0; 4]);
        assert_eq!(rim.draw_center, 0);
        assert_eq!(rim.color, [1.0, 0.0, 1.0, 1.0]);
    }
}
