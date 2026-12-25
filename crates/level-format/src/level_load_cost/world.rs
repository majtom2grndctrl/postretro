//! The static world's draw buffers and cull tables, and the movers' geometry.

use super::LevelLoad;
use crate::bvh::{LEAF_STRIDE, NODE_STRIDE};
use crate::kinematic_geometry::KinematicGeometrySection;

/// One world vertex, on disk and on the GPU.
pub const WORLD_VERTEX_BYTES: u64 = 36;
/// One vertex of the specular owner stream.
pub const SPEC_OWNER_BYTES: u64 = 12;
/// One vertex of the emissive volume stream.
pub const EMISSIVE_ID_BYTES: u64 = 4;
/// The table those ids index, at its full size on every level.
pub const GLOW_TABLE_BYTES: u64 = 65_536;
const INDEX_BYTES: u64 = 4;
/// A triangle's three edges as line-list indices.
const WIREFRAME_TRIANGLE_BYTES: u64 = 6 * INDEX_BYTES;
/// What each BVH leaf adds to the culls: an indirect draw, its status word and
/// its candidate word.
pub const CULL_LEAF_BYTES: u64 = 20 + 4 + 4;
/// The culls' buffers no leaf count sizes: the visible-cell bitmask, both
/// passes' uniforms, and the candidate pass's parameters and counter.
pub const CULL_FIXED_BYTES: u64 = 16_384 + 2 * 96 + 16 + 4;

pub(super) fn bytes(level: &LevelLoad<'_>) -> u64 {
    world_buffer_bytes(level) + cull_bytes(level) + mover_bytes(level.kinematic_geometry)
}

fn world_buffer_bytes(level: &LevelLoad<'_>) -> u64 {
    let (vertices, indices) = level.geometry.map_or((0, 0), |geometry| {
        (
            geometry.vertices.len() as u64,
            geometry.indices.len() as u64,
        )
    });
    let per_vertex_streams = vertices.max(1) * (SPEC_OWNER_BYTES + EMISSIVE_ID_BYTES);
    let drawn = if vertices > 0 && indices > 0 {
        vertices * WORLD_VERTEX_BYTES
            + indices * INDEX_BYTES
            + indices / 3 * WIREFRAME_TRIANGLE_BYTES
    } else {
        WORLD_VERTEX_BYTES + 2 * INDEX_BYTES
    };
    per_vertex_streams + GLOW_TABLE_BYTES + drawn
}

fn cull_bytes(level: &LevelLoad<'_>) -> u64 {
    let Some(bvh) = level.bvh.filter(|bvh| !bvh.leaves.is_empty()) else {
        return 0;
    };
    let leaves = bvh.leaves.len() as u64;
    bvh.nodes.len() as u64 * NODE_STRIDE as u64
        + leaves * (LEAF_STRIDE as u64 + CULL_LEAF_BYTES)
        + CULL_FIXED_BYTES
}

/// Every mover's mesh in one vertex and one index buffer; a mover missing
/// either draws nothing and adds nothing.
fn mover_bytes(section: Option<&KinematicGeometrySection>) -> u64 {
    let drawn: u64 = section
        .into_iter()
        .flat_map(|section| &section.movers)
        .filter(|mover| !mover.vertices.is_empty() && !mover.indices.is_empty())
        .map(|mover| {
            mover.vertices.len() as u64 * WORLD_VERTEX_BYTES
                + mover.indices.len() as u64 * INDEX_BYTES
        })
        .sum();
    match drawn {
        0 => WORLD_VERTEX_BYTES + INDEX_BYTES,
        _ => drawn,
    }
}
