// Reach geometry of the probe-point bakes (ids 27, 35, 41, 45, 47, 48): a light's
// reach triangles by stable identity, as each per-entry cache key folds them.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// A probe-point term reads only segments between the light's emitter and
// probes the light reaches, and (for the indirect delta) gather hits whose
// light term is non-zero, which lie within the light's falloff reach. Every
// such segment lies inside the light's influence box joined with its probes'
// box, so the triangles whose padded bake-tree boxes meet that box are every
// triangle the tracer's locality contract lets the answer read. A key that
// folds them by stable identity, never the whole world's geometry, hits after
// an edit outside the box and after a renumbering that changes no triangle.

use std::collections::BTreeSet;

use glam::DVec3;

use crate::affinity_grid::AFFINITY_FACTOR;
use crate::bvh_build::BvhPrimitive;
use crate::geometry::GeometryResult;
use crate::lightmap_layer::{geometry_world_aabb, layer_influence_aabb, outward_f32_box};
use crate::map_data::MapLight;
use crate::ray_traversal::AtSky;
use crate::reach_geometry::{TriangleBox, reach_digest, reach_triangles};
use crate::sh_bake::ProbeGridLayout;
use crate::surface_materials::stats::BounceMaterials;

/// The geometry a probe-point bake traces, and the world box a sun's
/// influence spans.
pub(crate) struct ProbeReachScene<'a> {
    geometry: &'a GeometryResult,
    primitives: &'a [BvhPrimitive],
    world: (DVec3, DVec3),
}

impl<'a> ProbeReachScene<'a> {
    pub(crate) fn new(geometry: &'a GeometryResult, primitives: &'a [BvhPrimitive]) -> Self {
        Self {
            geometry,
            primitives,
            world: geometry_world_aabb(geometry),
        }
    }

    /// The triangles `light`'s probe-point terms can read, sorted by stable
    /// id: those whose bake-tree box meets the light's influence box
    /// (falloff reach plus padding, or the whole world for a sun, widened
    /// to hold its emitter) joined with `probes`, the box of every probe it
    /// bakes, when some of them may lie outside that reach.
    pub(crate) fn light_triangles(
        &self,
        light: &MapLight,
        probes: Option<(DVec3, DVec3)>,
    ) -> Vec<TriangleBox> {
        let (mut min, mut max) = layer_influence_aabb(light, self.world, 0.0);
        if let Some((probe_min, probe_max)) = probes {
            min = min.min(probe_min);
            max = max.max(probe_max);
        }
        let (min, max) = outward_f32_box(min, max);
        reach_triangles(self.geometry, self.primitives, min, max)
    }

    /// [`occluder_digest`] of [`Self::light_triangles`]: the reach a direct
    /// probe-point entry's key folds.
    pub(crate) fn light_reach(&self, light: &MapLight, probes: Option<(DVec3, DVec3)>) -> [u8; 32] {
        let triangles = self.light_triangles(light, probes);
        let sky = match AtSky::for_light(light) {
            AtSky::Lit => self.sky_ranks(&triangles),
            AtSky::Blocked => Vec::new(),
        };
        occluder_digest(&triangles, &sky)
    }

    /// The positions in `triangles` of those that show a sky.
    fn sky_ranks(&self, triangles: &[TriangleBox]) -> Vec<u64> {
        if self.geometry.sky.is_empty() {
            return Vec::new();
        }
        (0..)
            .zip(triangles)
            .filter(|(_, triangle)| {
                let face = self.geometry.face_of_triangle(triangle.offset);
                self.geometry.shows_sky(face)
            })
            .map(|(rank, _)| rank)
            .collect()
    }

    /// [`Self::light_reach`] with the bounce albedo a gather hit on a reach
    /// triangle reads: the indirect delta's reach. Each texture the reach
    /// names folds by name with its resolved albedo, so a texture-mean edit
    /// re-keys only the lights whose reach holds that texture.
    pub(crate) fn bounce_reach(
        &self,
        light: &MapLight,
        materials: Option<&BounceMaterials>,
    ) -> [u8; 32] {
        let triangles = self.light_triangles(light, None);
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro probe bounce reach v1\0");
        hasher.update(&reach_digest(&triangles));
        match materials {
            None => {
                hasher.update(&[0]);
            }
            Some(materials) => {
                hasher.update(&[1]);
                let names = &self.geometry.texture_names.names;
                let textures: BTreeSet<(&str, Option<[u32; 3]>)> = triangles
                    .iter()
                    .map(|triangle| {
                        let face = self.geometry.face_of_triangle(triangle.offset);
                        let index = self.geometry.geometry.faces[face].texture_index;
                        let name = names.get(index as usize).map_or("", String::as_str);
                        let albedo = materials
                            .resolved_albedo(index)
                            .map(|albedo| albedo.to_array().map(f32::to_bits));
                        (name, albedo)
                    })
                    .collect();
                hasher.update(&(textures.len() as u64).to_le_bytes());
                for (name, albedo) in textures {
                    hasher.update(&(name.len() as u64).to_le_bytes());
                    hasher.update(name.as_bytes());
                    match albedo {
                        Some(bits) => {
                            hasher.update(&[1]);
                            for bit in bits {
                                hasher.update(&bit.to_le_bytes());
                            }
                        }
                        None => {
                            hasher.update(&[0]);
                        }
                    }
                }
            }
        }
        *hasher.finalize().as_bytes()
    }
}

/// A reach's triangles as a direct probe-point term reads them: occluders
/// only, through `segment_clear`, which never reads a texture. Each folds
/// its geometry and ordinal, never its texture variant, so a retexture keeps
/// the digest, while adding or removing a coincident face still changes the
/// count. `sorted` is in stable-id order; dropping the variant reorders
/// nothing, since faces that differ only by variant fold identical bytes.
/// `sky` names, by position, the triangles a sun shines through; with none
/// the digest is what it was before a texture could show a sky.
fn occluder_digest(sorted: &[TriangleBox], sky: &[u64]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro probe occluder reach v1\0");
    hasher.update(&(sorted.len() as u64).to_le_bytes());
    for triangle in sorted {
        hasher.update(&triangle.id.face.geometry.to_le_bytes());
        hasher.update(&triangle.id.ordinal.to_le_bytes());
    }
    if !sky.is_empty() {
        hasher.update(b"sky\0");
        for rank in sky {
            hasher.update(&rank.to_le_bytes());
        }
    }
    *hasher.finalize().as_bytes()
}

/// The world box of every probe in the affinity cells `cells` (linear,
/// x-fastest over `affinity_dims`), or `None` for no cell: the probes a
/// light's per-cell bake reads, which a cell straddling its reach can hold
/// outside it.
pub(crate) fn cells_probe_bounds(
    layout: &ProbeGridLayout,
    affinity_dims: [u32; 3],
    cells: &[u32],
) -> Option<(DVec3, DVec3)> {
    let [nx, ny, nz] = layout.dims;
    if nx == 0 || ny == 0 || nz == 0 {
        return None;
    }
    let linear =
        |[x, y, z]: [u32; 3]| x as usize + (y as usize + z as usize * ny as usize) * nx as usize;
    let mut bounds: Option<(DVec3, DVec3)> = None;
    for &cell in cells {
        let cell_coord = [
            cell % affinity_dims[0],
            cell / affinity_dims[0] % affinity_dims[1],
            cell / (affinity_dims[0] * affinity_dims[1]),
        ];
        let first = cell_coord.map(|c| c * AFFINITY_FACTOR);
        let last = std::array::from_fn(|axis| {
            (first[axis] + AFFINITY_FACTOR - 1).min(layout.dims[axis] - 1)
        });
        if (0..3).any(|axis| first[axis] >= layout.dims[axis]) {
            continue;
        }
        let low = layout.probe_positions[linear(first)];
        let high = layout.probe_positions[linear(last)];
        bounds = Some(match bounds {
            Some((min, max)) => (min.min(low), max.max(high)),
            None => (low, high),
        });
    }
    bounds
}
