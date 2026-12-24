// What the navmesh bake takes from `blocking_volume` brushes: those that stop
// NPCs, as hulls, and their part of the stage key.
// See: context/lib/build_pipeline.md §Navigation bake

use postretro_level_format::blocking_volumes::BlockingVolumeRecord;
use postretro_level_format::environment_volumes::EnvironmentBrush;

use super::hull_solid::Hull;
use crate::partition::Aabb;

fn npc_brushes(volumes: &[BlockingVolumeRecord]) -> impl Iterator<Item = &EnvironmentBrush> {
    volumes
        .iter()
        .filter(|volume| volume.blocks.stops_npcs())
        .flat_map(|volume| &volume.brushes)
}

/// The brushes that stop NPCs, in map order.
pub(super) fn npc_hulls(volumes: &[BlockingVolumeRecord]) -> Vec<Hull> {
    npc_brushes(volumes)
        .map(|brush| {
            let bounds = Aabb {
                min: glam::Vec3::from(brush.aabb_min).as_dvec3(),
                max: glam::Vec3::from(brush.aabb_max).as_dvec3(),
            };
            let planes = brush.planes.iter().map(|plane| {
                let normal = glam::Vec3::from(plane.normal).as_dvec3();
                (normal, f64::from(plane.distance))
            });
            Hull::new(bounds, planes)
        })
        .collect()
}

/// Every plane and bound of the brushes that stop NPCs. Writes nothing when
/// none does, so a map without them keeps the key it always had, and an edit to
/// a volume that stops only players still hits.
pub(super) fn fold_key(buf: &mut Vec<u8>, volumes: &[BlockingVolumeRecord]) {
    let brushes: Vec<&EnvironmentBrush> = npc_brushes(volumes).collect();
    if brushes.is_empty() {
        return;
    }
    buf.extend_from_slice(b"blocking volumes");
    fold_len(buf, brushes.len());
    for brush in brushes {
        fold_floats(buf, &brush.aabb_min);
        fold_floats(buf, &brush.aabb_max);
        fold_len(buf, brush.planes.len());
        for plane in &brush.planes {
            fold_floats(buf, &plane.normal);
            fold_floats(buf, &[plane.distance]);
        }
    }
}

fn fold_len(buf: &mut Vec<u8>, len: usize) {
    buf.extend_from_slice(&(len as u64).to_le_bytes());
}

fn fold_floats(buf: &mut Vec<u8>, floats: &[f32]) {
    for float in floats {
        buf.extend_from_slice(&float.to_le_bytes());
    }
}
