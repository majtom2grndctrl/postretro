//! The static world's draw buffers and cull tables, and the movers' geometry.

use super::LevelLoad;
use crate::bvh::{BvhSection, LEAF_STRIDE, NODE_STRIDE};
use crate::geometry::GeometrySection;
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

/// Vertices and indices a level draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeshLoad {
    pub vertices: u64,
    pub indices: u64,
}

impl MeshLoad {
    /// The mover meshes that draw, together. One missing vertices or indices
    /// draws nothing and adds nothing.
    pub fn of_movers(movers: impl IntoIterator<Item = MeshLoad>) -> Self {
        movers
            .into_iter()
            .filter(|mover| mover.vertices > 0 && mover.indices > 0)
            .fold(Self::default(), |all, mover| Self {
                vertices: all.vertices + mover.vertices,
                indices: all.indices + mover.indices,
            })
    }
}

impl From<&GeometrySection> for MeshLoad {
    fn from(geometry: &GeometrySection) -> Self {
        Self {
            vertices: geometry.vertices.len() as u64,
            indices: geometry.indices.len() as u64,
        }
    }
}

impl From<&KinematicGeometrySection> for MeshLoad {
    fn from(section: &KinematicGeometrySection) -> Self {
        Self::of_movers(section.movers.iter().map(|mover| Self {
            vertices: mover.vertices.len() as u64,
            indices: mover.indices.len() as u64,
        }))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BvhLoad {
    pub nodes: u64,
    pub leaves: u64,
}

impl From<&BvhSection> for BvhLoad {
    fn from(bvh: &BvhSection) -> Self {
        Self {
            nodes: bvh.nodes.len() as u64,
            leaves: bvh.leaves.len() as u64,
        }
    }
}

pub(super) fn bytes(level: &LevelLoad<'_>) -> u64 {
    world_buffer_bytes(level.geometry) + cull_bytes(level.bvh) + mover_bytes(level.movers)
}

fn world_buffer_bytes(MeshLoad { vertices, indices }: MeshLoad) -> u64 {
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

fn cull_bytes(BvhLoad { nodes, leaves }: BvhLoad) -> u64 {
    if leaves == 0 {
        return 0;
    }
    nodes * NODE_STRIDE as u64 + leaves * (LEAF_STRIDE as u64 + CULL_LEAF_BYTES) + CULL_FIXED_BYTES
}

/// The movers' meshes in one vertex and one index buffer, each of which holds
/// one item with no mover to draw.
fn mover_bytes(movers: MeshLoad) -> u64 {
    movers.vertices.max(1) * WORLD_VERTEX_BYTES + movers.indices.max(1) * INDEX_BYTES
}
