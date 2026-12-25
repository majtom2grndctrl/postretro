// One light's reach as its patch-direct layer reads it: the patches in its range in
// stable order, each named by a digest of everything shading reads from it, and the
// light's reach geometry.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use glam::DVec3;
use rayon::prelude::*;

use super::patches::{Patch, PatchSet};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::geometry::GeometryResult;
use crate::lightmap_layer::{geometry_world_aabb, influence_box_f32};
use crate::map_data::MapLight;
use crate::reach_geometry::{TriangleBox, reach_digest, reach_triangles};
use crate::surface_materials::stats::BounceMaterials;

/// Patches one governed digest work item covers.
const DIGEST_CHUNK: usize = 4096;

/// Host bytes [`PatchKeys`] holds per patch: its digest and stable rank.
pub(crate) const PATCH_KEY_BYTES_PER_PATCH: u64 = (size_of::<u128>() + size_of::<u32>()) as u64;

/// Host bytes [`PatchKeys::new`] holds per face beside the keys while it
/// builds: the faces in stable order.
pub(crate) const PATCH_KEY_BUILD_BYTES_PER_FACE: u64 = size_of::<u32>() as u64;

/// Every patch's digest and stable rank in one patch set, and the world
/// bounds a reach query reads. Built once by a bake that has a cache,
/// before its layers resolve.
pub(crate) struct PatchKeys {
    /// Per patch, by index: [`patch_digest`].
    digests: Vec<u128>,
    /// Per patch, by index: its position in stable order, faces by stable
    /// id and then each face's cells ascending.
    ranks: Vec<u32>,
    world_aabb: (DVec3, DVec3),
    #[cfg(test)]
    _held: crate::live_bytes::Held,
}

impl PatchKeys {
    /// Digest every patch in fixed chunks, each under one of `control`'s
    /// governor permits. Never call it from inside a layer's rayon task:
    /// a worker waiting on its result could steal a task that waits on it.
    pub(crate) fn new(
        patches: &PatchSet,
        geometry: &GeometryResult,
        materials: Option<&BounceMaterials>,
        control: &BakeControl,
    ) -> Self {
        let mut digests = vec![0u128; patches.len()];
        digests
            .par_chunks_mut(DIGEST_CHUNK)
            .zip(patches.patches().par_chunks(DIGEST_CHUNK))
            .for_each(|(out, chunk)| {
                let _permit = control.governor().enter();
                for (digest, patch) in out.iter_mut().zip(chunk) {
                    *digest = patch_digest(patch, geometry, materials);
                }
            });
        // Faces in stable order; equal ids hold equal content, so their
        // relative order moves no digest the key folds.
        let mut faces: Vec<u32> = (0..patches.face_count() as u32).collect();
        #[cfg(test)]
        let faces_held = crate::live_bytes::hold_vec("patch keys build", &faces);
        faces.sort_unstable_by_key(|&face| (geometry.face_id(face as usize), face));
        let mut ranks = vec![0u32; patches.len()];
        let mut next = 0u32;
        for &face in &faces {
            for slot in &mut ranks[patches.face_range(face)] {
                *slot = next;
                next += 1;
            }
        }
        #[cfg(test)]
        drop(faces_held);
        Self {
            #[cfg(test)]
            _held: crate::live_bytes::hold(
                "patch keys",
                (digests.capacity() * size_of::<u128>() + ranks.capacity() * size_of::<u32>())
                    as u64,
            ),
            digests,
            ranks,
            world_aabb: geometry_world_aabb(geometry),
        }
    }

    /// Patch `patch`'s digest.
    pub(crate) fn digest(&self, patch: u32) -> u128 {
        self.digests[patch as usize]
    }

    /// The reach of `light` over the ascending patch indices `in_reach`
    /// ([`super::PatchReachIndex::in_reach`]), reordered in place into
    /// stable order.
    pub(crate) fn light_reach(
        &self,
        light: &MapLight,
        mut in_reach: Vec<u32>,
        geometry: &GeometryResult,
        primitives: &[BvhPrimitive],
    ) -> LightReach {
        in_reach.sort_unstable_by_key(|&patch| self.ranks[patch as usize]);
        let (min, max) = influence_box_f32(light, self.world_aabb, 0.0);
        let triangles = reach_triangles(geometry, primitives, min, max);
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"sh patch layer reach v1\0");
        hasher.update(&(in_reach.len() as u64).to_le_bytes());
        for &patch in &in_reach {
            hasher.update(&self.digest(patch).to_le_bytes());
        }
        hasher.update(&reach_digest(&triangles));
        LightReach {
            stable: in_reach,
            triangles,
            digest: *hasher.finalize().as_bytes(),
        }
    }
}

/// What one light's layer reads beside the light itself.
pub(crate) struct LightReach {
    /// The patches in the light's range, in stable order.
    pub(crate) stable: Vec<u32>,
    /// Every triangle a segment from those patches toward the light can be
    /// offered, sorted by stable id: occlusion is local to the light's
    /// influence bound, so the layer depends on no triangle outside it.
    pub(crate) triangles: Vec<TriangleBox>,
    /// blake3 over the patch digests in stable order and the reach
    /// geometry's ids: what the layer key folds.
    pub(crate) digest: [u8; 32],
}

/// blake3, cut to 128 bits, over exactly what a layer reads from `patch`:
/// its face's stable geometry id and its cell, which name it, and its
/// centroid, front normal, seed and resolved bounce albedo, which shade it.
/// Two patches of one digest shade alike under one light; a patch whose
/// digest a baseline holds shades as it did there wherever no segment meets
/// a changed triangle. The texture part of the face id stays out, as it does
/// from the seed: only the albedo it resolves to shades.
pub(crate) fn patch_digest(
    patch: &Patch,
    geometry: &GeometryResult,
    materials: Option<&BounceMaterials>,
) -> u128 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sh patch v1\0");
    hasher.update(&geometry.face_id(patch.face as usize).geometry.to_le_bytes());
    for c in patch.cell {
        hasher.update(&c.to_le_bytes());
    }
    for v in patch
        .centroid
        .to_array()
        .into_iter()
        .chain(patch.normal.to_array())
    {
        hasher.update(&v.to_bits().to_le_bytes());
    }
    hasher.update(&patch.seed.to_le_bytes());
    match materials.and_then(|materials| materials.resolved_albedo(patch.texture_index)) {
        Some(albedo) => {
            hasher.update(&[1]);
            for v in albedo.to_array() {
                hasher.update(&v.to_bits().to_le_bytes());
            }
        }
        None => {
            hasher.update(&[0]);
        }
    }
    u128::from_le_bytes(
        hasher.finalize().as_bytes()[..16]
            .try_into()
            .expect("sixteen bytes"),
    )
}

/// An upper bound on each light's reach-geometry triangle count, for the SH
/// base gate to price before any layer resolves: the triangles of every face
/// whose exact box, grown by twice the bake tree's pad, overlaps the light's
/// influence bound. The bake tree's primitive box is the face's box grown by
/// one pad, so this holds every triangle [`reach_triangles`] returns. A
/// see-through brush's faces are in no bake tree, so they count nothing.
pub(crate) fn reach_triangle_bounds(geometry: &GeometryResult, lights: &[&MapLight]) -> Vec<u64> {
    let section = &geometry.geometry;
    let extent = section
        .vertices
        .iter()
        .flat_map(|vertex| vertex.position)
        .fold(0.0f32, |extent, c| extent.max(c.abs()));
    let pad = 2.0 * crate::ray_traversal::box_pad(extent);
    let faces: Vec<([f32; 3], [f32; 3], u64)> = geometry
        .occluding_faces()
        .map(|(_, range)| range)
        .filter(|range| range.index_count > 0)
        .map(|range| {
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for &index in &section.indices
                [range.index_offset as usize..(range.index_offset + range.index_count) as usize]
            {
                let p = section.vertices[index as usize].position;
                for axis in 0..3 {
                    min[axis] = min[axis].min(p[axis]);
                    max[axis] = max[axis].max(p[axis]);
                }
            }
            let (min, max) = crate::ray_traversal::pad_box(min, max, pad);
            (min, max, u64::from(range.index_count / 3))
        })
        .collect();
    #[cfg(test)]
    let _faces = crate::live_bytes::hold_vec("reach triangle bounds", &faces);
    let world_aabb = geometry_world_aabb(geometry);
    lights
        .par_iter()
        .map(|light| {
            let (lo, hi) = influence_box_f32(light, world_aabb, 0.0);
            faces
                .iter()
                .filter(|(min, max, _)| {
                    (0..3).all(|axis| min[axis] <= hi[axis] && max[axis] >= lo[axis])
                })
                .map(|&(_, _, triangles)| triangles)
                .sum()
        })
        .collect()
}

/// Host bytes [`reach_triangle_bounds`] holds per face.
pub(crate) const REACH_BOUND_BYTES_PER_FACE: u64 = size_of::<([f32; 3], [f32; 3], u64)>() as u64;
