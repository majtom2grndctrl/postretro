//! Per-pose walk work and drawn surface on the uncapped camera walk, as the
//! study harness reads them: every pose's whole walk, step cap or not.
//! See: context/lib/rendering_pipeline.md §2

use glam::{Mat4, Vec3};
use postretro_level_loader::LevelWorld;
use postretro_visibility::{PortalWalkScratch, extract_frustum_planes, portal_traverse_uncapped};

use super::is_interior;
use super::samples::SurfaceSamples;

/// The pose fields the uncapped walk adds, in record order. A pose whose eye
/// locates outside the interior is skipped, as the harness skips it, and
/// carries `uncapped=skip` alone.
pub(super) fn fields(
    world: &LevelWorld,
    samples: Option<&SurfaceSamples>,
    eye: Vec3,
    view_proj: Mat4,
    scratch: &mut PortalWalkScratch,
) -> Vec<(String, String)> {
    let camera_cell = world.locate_cell(eye);
    if !is_interior(world, camera_cell) {
        return vec![("uncapped".to_string(), "skip".to_string())];
    }
    let walk = portal_traverse_uncapped(eye, view_proj, camera_cell, world, scratch);
    let mut out = vec![
        ("uncapped".to_string(), "walk".to_string()),
        (
            "uncapped_considered".to_string(),
            walk.considered.to_string(),
        ),
        ("uncapped_accepted".to_string(), walk.accepted.to_string()),
        ("uncapped_reach".to_string(), walk.reached.len().to_string()),
    ];
    if let Some(samples) = samples {
        let drawn = drawn_surface(samples, walk.reached, view_proj);
        out.push(("drawn_surface".to_string(), drawn.to_string()));
    }
    out
}

/// Surface samples in `reached` cells inside the frustum of `view_proj`, its
/// near plane unslid: the harness's drawn-surface count.
pub(super) fn drawn_surface(samples: &SurfaceSamples, reached: &[u32], view_proj: Mat4) -> u64 {
    let frustum = extract_frustum_planes(view_proj);
    reached
        .iter()
        .flat_map(|&cell| samples.in_cell(cell as usize))
        .filter(|&&point| {
            frustum
                .planes
                .iter()
                .all(|plane| plane.normal.dot(point) + plane.dist >= 0.0)
        })
        .count() as u64
}
