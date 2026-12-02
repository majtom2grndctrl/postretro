// The mover memos' whole-world key: everything id 34's multi-bounce field reads,
// by stable identity, never by face, patch or probe index.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// A mover pose re-bakes posed bounce one over every patch in its lights' reach,
// its posed later bounces over every static patch, and its gather over every valid
// probe, and stores full posed values: its output reads the whole static field. So
// its key spans the whole world, as id 34's volume key does, but folds only content:
// each static face by stable id with its triangles and its texture's albedo, the
// valid probes by world-lattice coordinate, the lights by content. An edit that
// moves no geometry, material or light (plane-point, side or brush reorders, a
// re-clone) keeps it; any other edit re-keys every pose.

use super::bounce::{BOUNCE_RAYS_PER_PATCH, LATER_BOUNCE_COUNT};
use super::gather::PatchLookup;
use super::layer::{LayerKeys, SH_PATCH_LAYER_STAGE_VERSION};
use super::layer_set::LayerPlan;
use super::patches::{Patch, PatchSet};
use super::volume::SH_BASE_VOLUME_STAGE_VERSION;
use crate::geometry::{GeometryResult, StableFaceId};
use crate::sh_bake::{ProbeGridLayout, fold_depth_tile_constants, fold_gather_constants};
use crate::surface_materials::stats::BounceMaterials;

/// What the mover memos' whole-world key reads beside the layer plan.
pub(crate) struct WorldKeyInputs<'a> {
    pub(crate) geometry: &'a GeometryResult,
    pub(crate) materials: Option<&'a BounceMaterials>,
    pub(crate) layer_keys: &'a LayerKeys,
    pub(crate) plan: &'a LayerPlan,
    pub(crate) layout: &'a ProbeGridLayout,
    pub(crate) probe_spacing: f32,
    pub(crate) bounce_fill: f32,
    pub(crate) tile_cap: u32,
}

/// The stable-content digest of everything id 34's field reads: the layer
/// plan's lights by content, every static face by stable identity with its
/// triangles' corners and its texture's name and resolved albedo, the bounce
/// materials' saturation, the patch and shading constants with the tracer
/// epoch, id 34's layer and volume stage versions, the probe spacing and
/// every valid probe's world-lattice coordinate, the fill and the bounce,
/// gather and depth-tile constants.
/// Faces fold in stable-id order and probes in lattice order, so a
/// renumbering that changes no content keeps it.
pub(crate) fn mover_world_key(inputs: &WorldKeyInputs<'_>) -> [u8; 32] {
    let WorldKeyInputs {
        geometry,
        materials,
        layer_keys,
        plan,
        layout,
        probe_spacing,
        bounce_fill,
        tile_cap,
    } = *inputs;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"mover stable world v1\0");
    hasher.update(&layer_keys.constants());
    // Id 34's own epochs: what its layers and its gather compute that no key
    // input names, which every pose's bars and later bounces read.
    hasher.update(&SH_PATCH_LAYER_STAGE_VERSION.to_le_bytes());
    hasher.update(&SH_BASE_VOLUME_STAGE_VERSION.to_le_bytes());
    hasher.update(&(plan.layers.len() as u64).to_le_bytes());
    for planned in &plan.layers {
        hasher.update(planned.digest.as_bytes());
        hasher.update(&[u8::from(planned.embedded)]);
        hasher.update(&planned.occurrences.to_le_bytes());
    }

    fold_stable_faces(&mut hasher, geometry, materials);

    hasher.update(&probe_spacing.to_bits().to_le_bytes());
    for size in layout.cell_size {
        hasher.update(&size.to_bits().to_le_bytes());
    }
    hasher.update(&layout.far_sentinel.to_bits().to_le_bytes());
    let valid: Vec<_> = layout
        .probe_set()
        .filter(|&(_, valid)| valid)
        .map(|(coord, _)| coord)
        .collect();
    hasher.update(&(valid.len() as u64).to_le_bytes());
    for coord in valid {
        for c in coord.0 {
            hasher.update(&c.to_le_bytes());
        }
    }

    let fill = if bounce_fill == 0.0 { 0.0 } else { bounce_fill };
    hasher.update(&fill.to_bits().to_le_bytes());
    hasher.update(&LATER_BOUNCE_COUNT.to_le_bytes());
    hasher.update(&BOUNCE_RAYS_PER_PATCH.to_le_bytes());
    hasher.update(&[PatchLookup::PRODUCTION.key_tag()]);
    fold_gather_constants(&mut hasher);
    fold_depth_tile_constants(&mut hasher, tile_cap);
    *hasher.finalize().as_bytes()
}

/// Every static face in stable-id order: its id, its triangles' corners in
/// emission order (a canonical fan), its texture's name and, with bounce
/// materials, that texture's resolved albedo, after the saturation the
/// materials apply.
fn fold_stable_faces(
    hasher: &mut blake3::Hasher,
    geometry: &GeometryResult,
    materials: Option<&BounceMaterials>,
) {
    match materials {
        Some(materials) => {
            hasher.update(&[1]);
            hasher.update(&materials.saturation().to_bits().to_le_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
    let section = &geometry.geometry;
    let mut faces: Vec<(StableFaceId, usize)> = (0..geometry.face_index_ranges.len())
        .map(|face| (geometry.face_id(face), face))
        .collect();
    faces.sort_unstable();
    hasher.update(&(faces.len() as u64).to_le_bytes());
    for (id, face) in faces {
        hasher.update(&id.geometry.to_le_bytes());
        hasher.update(&id.variant.to_le_bytes());
        let range = geometry.face_index_ranges[face];
        hasher.update(&range.index_count.to_le_bytes());
        let first = range.index_offset as usize;
        for &index in &section.indices[first..first + range.index_count as usize] {
            for c in section.vertices[index as usize].position {
                hasher.update(&c.to_bits().to_le_bytes());
            }
        }
        let texture = section.faces[face].texture_index;
        let name = geometry
            .texture_names
            .names
            .get(texture as usize)
            .map_or("", String::as_str);
        hasher.update(&(name.len() as u64).to_le_bytes());
        hasher.update(name.as_bytes());
        if let Some(materials) = materials {
            match materials.resolved_albedo(texture) {
                Some(albedo) => {
                    hasher.update(&[1]);
                    for c in albedo.to_array() {
                        hasher.update(&c.to_bits().to_le_bytes());
                    }
                }
                None => {
                    hasher.update(&[0]);
                }
            }
        }
    }
}

/// A static patch's identity: its face's stable id and its cell on the
/// face's plane grid. Distinct within one patch set, and kept by every
/// renumbering that keeps the face.
pub(crate) type PatchIdentity = (StableFaceId, [i32; 2]);

/// Patch `patch`'s identity.
pub(crate) fn patch_identity(geometry: &GeometryResult, patch: &Patch) -> PatchIdentity {
    (geometry.face_id(patch.face as usize), patch.cell)
}

/// The patches of `patches` by identity rank: entry `k` is the index of the
/// patch whose identity sorts `k`th. A payload written in this order reads
/// back under any numbering that keeps every patch.
pub(crate) fn patch_identity_order(patches: &PatchSet, geometry: &GeometryResult) -> Vec<u32> {
    let all = patches.patches();
    let mut order: Vec<u32> = (0..all.len() as u32).collect();
    order.sort_by_cached_key(|&patch| patch_identity(geometry, &all[patch as usize]));
    order
}
