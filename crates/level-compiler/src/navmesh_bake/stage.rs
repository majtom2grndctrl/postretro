// NavMesh stage: the whole-section cache lookup and bake.
// See: context/lib/build_pipeline.md §Build Cache

use glam::DVec3;
use postretro_level_format::blocking_volumes::BlockingVolumeRecord;
use postretro_level_format::navmesh::NavMeshSection;

use super::{NAVMESH_STAGE_VERSION, bake_navmesh_with_movers, blocking_volumes, see_through};
use crate::cache::{CacheKey, StageCache};
use crate::geometry::GeometryResult;
use crate::map_data::{BrushVolume, MapKinematicMover, MapKinematicWaypoint, NavParams};

/// The build cache as the navmesh stage keys it: the cache, and the whole
/// digest of the pre-atlas geometry the bake reads, taken once per build
/// (`crate::digest::GeometryDigests::whole`, `GeometryState::PreAtlas`).
#[derive(Clone, Copy)]
pub struct NavMeshCache<'a> {
    pub cache: &'a StageCache,
    pub geometry: [u8; 32],
}

/// The navmesh for these inputs, and whether the cache served it (its key
/// hit) rather than a bake. `None` when no walkable region survives.
pub fn bake_or_load_navmesh(
    geo: &GeometryResult,
    params: &NavParams,
    movers: &[MapKinematicMover],
    waypoints: &[MapKinematicWaypoint],
    volumes: &[BlockingVolumeRecord],
    see_through: &[&BrushVolume],
    stage_cache: Option<NavMeshCache<'_>>,
) -> (Option<NavMeshSection>, bool) {
    let keyed = stage_cache.map(|NavMeshCache { cache, geometry }| {
        let key = stage_key(&geometry, params, movers, waypoints, volumes, see_through);
        (cache, key)
    });

    // Cache stores the section's `to_bytes()`; an empty payload is the sentinel
    // for a cached "no walkable region" result (no section).
    match keyed.as_ref().and_then(|(cache, key)| cache.get(key)) {
        Some(bytes) if bytes.is_empty() => {
            log::info!("[cache] navmesh hit (no walkable region)");
            return (None, true);
        }
        Some(bytes) => match NavMeshSection::from_bytes(&bytes) {
            Ok(section) => {
                log::info!("[cache] navmesh hit");
                return (Some(section), true);
            }
            Err(e) => log::warn!("[cache] corrupt navmesh entry, re-baking: {e}"),
        },
        None => log::info!("[cache] navmesh miss"),
    }

    let section = bake_navmesh_with_movers(geo, params, movers, waypoints, volumes, see_through);
    if let Some((cache, key)) = &keyed {
        cache.put(
            key,
            &section.as_ref().map(|s| s.to_bytes()).unwrap_or_default(),
        );
    }
    (section, false)
}

/// The stage key over every bake input: the geometry (`geometry`, its
/// digest), nav parameters, each mover's id, origin, path name, spin axis and
/// brushes (planes, bounds, side geometry), every waypoint's name, next link and
/// origin, the brushes of `volumes` that stop NPCs, and each see-through brush's
/// hull (planes, bounds). All waypoints are
/// folded, not just the ones a mover's path walks, so an unrelated waypoint edit
/// misses the cache. Anything the bake does not read (textures, speed, sound)
/// stays out, so those edits still hit.
pub(super) fn stage_key(
    geometry: &[u8; 32],
    params: &NavParams,
    movers: &[MapKinematicMover],
    waypoints: &[MapKinematicWaypoint],
    volumes: &[BlockingVolumeRecord],
    see_through_brushes: &[&BrushVolume],
) -> CacheKey {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"geometry");
    buf.extend_from_slice(geometry);
    buf.extend_from_slice(&postcard::to_allocvec(params).expect("postcard serialize nav params"));
    fold_mover_inputs(&mut buf, movers, waypoints);
    blocking_volumes::fold_key(&mut buf, volumes);
    see_through::fold_key(&mut buf, see_through_brushes);
    let input_hash = blake3::hash(&buf);
    CacheKey::new("navmesh", NAVMESH_STAGE_VERSION, input_hash.as_bytes())
}

fn fold_mover_inputs(
    buf: &mut Vec<u8>,
    movers: &[MapKinematicMover],
    waypoints: &[MapKinematicWaypoint],
) {
    fold_len(buf, movers.len());
    for mover in movers {
        buf.extend_from_slice(&mover.mover_id.to_le_bytes());
        fold_point(buf, mover.origin);
        fold_str(buf, &mover.path);
        for component in mover.spin_axis {
            buf.extend_from_slice(&component.to_le_bytes());
        }
        fold_len(buf, mover.brush_volumes.len());
        for brush in &mover.brush_volumes {
            fold_brush(buf, brush);
        }
    }
    fold_len(buf, waypoints.len());
    for waypoint in waypoints {
        fold_str(buf, &waypoint.name);
        fold_str(buf, &waypoint.next);
        fold_point(buf, waypoint.origin);
    }
}

/// Planes and bounds feed the gate test, sides the link test. Textures stay out:
/// a retexture moves no walkable surface.
fn fold_brush(buf: &mut Vec<u8>, brush: &BrushVolume) {
    fold_hull(buf, brush);
    fold_len(buf, brush.sides.len());
    for side in &brush.sides {
        fold_point(buf, side.normal);
        fold_len(buf, side.vertices.len());
        for &vertex in &side.vertices {
            fold_point(buf, vertex);
        }
    }
}

pub(super) fn fold_hull(buf: &mut Vec<u8>, brush: &BrushVolume) {
    fold_len(buf, brush.planes.len());
    for plane in &brush.planes {
        fold_point(buf, plane.normal);
        buf.extend_from_slice(&plane.distance.to_le_bytes());
    }
    fold_point(buf, brush.aabb.min);
    fold_point(buf, brush.aabb.max);
}

pub(super) fn fold_len(buf: &mut Vec<u8>, len: usize) {
    buf.extend_from_slice(&(len as u64).to_le_bytes());
}

fn fold_str(buf: &mut Vec<u8>, text: &str) {
    fold_len(buf, text.len());
    buf.extend_from_slice(text.as_bytes());
}

fn fold_point(buf: &mut Vec<u8>, point: DVec3) {
    for component in point.to_array() {
        buf.extend_from_slice(&component.to_le_bytes());
    }
}
