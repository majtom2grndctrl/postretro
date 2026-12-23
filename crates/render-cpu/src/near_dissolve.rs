// Near-camera dissolve reference: the CPU twin of `near_dissolve.wgsl`.
// See: context/lib/rendering_pipeline.md §9

use crate::ghost_instance::screen_door_threshold;

/// View depth in metres at and inside which a world mesh draws nothing. Past
/// the camera's near plane, so the plane never cuts a surface still drawn.
pub const NEAR_DISSOLVE_GONE: f32 = 0.11;

/// View depth in metres from which a world mesh draws whole. Below touching
/// distance, so a character in melee range never dissolves.
pub const NEAR_DISSOLVE_WHOLE: f32 = 0.2;

/// Share of a 4×4 screen-door tile a surface at `view_depth` keeps.
pub fn near_dissolve_keep_share(view_depth: f32) -> f32 {
    ((view_depth - NEAR_DISSOLVE_GONE) / (NEAR_DISSOLVE_WHOLE - NEAR_DISSOLVE_GONE)).clamp(0.0, 1.0)
}

/// Whether the dissolve discards the pixel at `(x, y)` of a surface at
/// `view_depth`.
pub fn near_dissolve_cuts(x: u32, y: u32, view_depth: f32) -> bool {
    near_dissolve_keep_share(view_depth) <= screen_door_threshold(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept_in_tile(view_depth: f32) -> usize {
        (0..16)
            .filter(|i| !near_dissolve_cuts(i % 4, i / 4, view_depth))
            .count()
    }

    #[test]
    fn dissolve_is_gone_at_the_near_plane_and_whole_past_its_band() {
        // The camera's near plane, and anything the clipper could still pass.
        for depth in [0.0, 0.1, NEAR_DISSOLVE_GONE] {
            assert_eq!(kept_in_tile(depth), 0, "depth {depth}");
        }
        for depth in [NEAR_DISSOLVE_WHOLE, 0.24, 1.0, 1000.0] {
            assert_eq!(kept_in_tile(depth), 16, "depth {depth}");
        }
    }

    #[test]
    fn dissolve_coverage_never_falls_as_depth_grows() {
        let kept: Vec<usize> = (0..=300)
            .map(|step| kept_in_tile(step as f32 * 0.001))
            .collect();
        assert!(kept.is_sorted(), "{kept:?}");
        assert!(kept.contains(&8), "the band has intermediate coverage");
    }
}
