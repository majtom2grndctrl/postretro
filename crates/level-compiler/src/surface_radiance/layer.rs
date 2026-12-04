// One static light's patch direct: its sparse layer of bounced outgoing radiance, keyed on
// the light's content and what its reach reads.
// See: context/lib/build_pipeline.md §Build Cache

use glam::Vec3;
use rayon::prelude::*;

use super::layer_entry::{baseline_bytes, entry_bytes_bound};
use super::light_reach::LightReach;
use super::patches::{MIN_PATCH_AREA_M2, PATCH_SIZE_M, Patch, PatchSet, Side};
use crate::area_light::AreaEmitter;
use crate::bake_content_keys::{bounce_material_hash, fold_bounce_hash};
use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, EntryIdentity};
use crate::geometry::GeometryResult;
use crate::lightmap_bake::{
    DEFAULT_AREA_SAMPLE_COUNT, fold_soft_visibility_constants, soft_visibility_early_out,
};
use crate::map_data::{FalloffModel, LightType, MapLight};
use crate::reach_geometry::TriangleBox;
use crate::sh_bake::{
    RaytracingCtx, bounce_contribution, reflected_radiance, segment_clear, soft_visibility_seed,
};
use crate::surface_materials::stats::BounceMaterials;
use crate::texel_footprint::ProbeEarlyOut;

/// Build-cache stage id of one light's layer.
pub(crate) const SH_PATCH_LAYER_STAGE_ID: &str = "sh_patch_layer";
/// Epoch of the layer's shading and payload; bump when either changes.
/// 3: patch seeds key on the face's stable id, not its index.
/// 4: the key folds the light's reach (its patches by digest and its reach
/// geometry) in place of the whole geometry; the entry stores radiance by
/// patch digest with the reach geometry, the baseline a warm miss diffs.
pub(crate) const SH_PATCH_LAYER_STAGE_VERSION: u32 = 4;

/// Patches one governed work item shades. Chunks split a layer's reach in a
/// fixed way, so the layer does not depend on which worker ran which chunk.
pub(super) const PATCHES_PER_CHUNK: usize = 256;

/// Progress units one light's layer advances: one per patch of its reach,
/// so a re-shaded patch counts fresh alone.
pub(super) fn layer_progress_units(patches_in_reach: usize) -> usize {
    patches_in_reach
}

/// Work items one light's layer shades in: one per chunk of its reach.
#[cfg(test)]
pub(super) fn layer_chunk_count(patches_in_reach: usize) -> usize {
    patches_in_reach.div_ceil(PATCHES_PER_CHUNK)
}

/// Host bytes a layer over `reach` patches holds once shaded or decoded:
/// at most an entry for each side of every patch. `None` on overflow.
pub(super) fn layer_bytes(reach: u64) -> Option<u64> {
    reach.checked_mul((Side::BOTH.len() * size_of::<LayerEntry>()) as u64)
}

/// A baseline a layer over `reach` patches and `triangles` reach triangles
/// diffs against holds at most this many patches and triangles: twice its
/// own, plus a margin for a small reach. A larger one is not read, so the
/// layer re-shades whole; that costs locality, never bytes.
pub(super) fn baseline_cap(count: u64) -> u64 {
    count.saturating_mul(2).saturating_add(64)
}

/// Host bytes [`crate::reach_geometry::ChangedTriangles`] holds over at
/// most `boxes` changed triangles, building and built: both id sets, the
/// padded boxes, their tree and the added offsets. `None` on overflow.
pub(super) fn changed_triangle_bytes(boxes: u64) -> Option<u64> {
    let id_sets = 2 * 2 * (size_of::<crate::geometry::StableTriangleId>() + size_of::<u64>());
    let per_box = id_sets
        + 2 * size_of::<&TriangleBox>()
        + size_of::<[[f32; 3]; 2]>()
        + size_of::<usize>()
        + 2 * size_of::<bvh::bvh::BvhNode<f32, 3>>()
        + size_of::<u32>();
    boxes.checked_mul(per_box as u64)
}

/// The most a layer over `reach` patches with at most `triangles` reach
/// triangles holds beside itself while it resolves. Throughout: its reach
/// list in stable order and its reach geometry. Then, by step: a hit's raw
/// entry; or, on a miss, a baseline's raw entry and its decode, then that
/// decode, the reach diff and shading's chunk scratch (exact, both sides
/// per patch), then a cache write's stream buffer. A cold bake's shading
/// scratch is under the miss's. `None` on overflow.
pub(super) fn layer_transient_bytes(reach: u64, triangles: u64) -> Option<u64> {
    let chunks = reach.div_ceil(PATCHES_PER_CHUNK as u64);
    let scratch_per_chunk = size_of::<ChunkEntries>().max(super::layer_diff::CHUNK_BYTES) as u64;
    let shading = layer_bytes(reach)?.checked_add(chunks.checked_mul(scratch_per_chunk)?)?;
    let keyed = reach
        .checked_mul(size_of::<u32>() as u64)?
        .checked_add(triangles.checked_mul(size_of::<TriangleBox>() as u64)?)?;
    let payload = entry_bytes_bound(reach, triangles)?;
    let stream = crate::cache::StageCache::stream_buffer_bytes(payload);
    let (cap_patches, cap_triangles) = (baseline_cap(reach), baseline_cap(triangles));
    let baseline_raw = entry_bytes_bound(cap_patches, cap_triangles)?;
    let baseline = baseline_bytes(cap_patches, cap_triangles)?;
    let changed = changed_triangle_bytes(cap_triangles.checked_add(triangles)?)?;
    let read = baseline_raw.checked_add(baseline)?;
    let diff = baseline.checked_add(changed)?.checked_add(shading)?;
    keyed.checked_add(shading.max(stream).max(payload).max(read).max(diff))
}

/// The raw entry size a warm miss reads a baseline up to, for a layer over
/// `reach` patches and `triangles` reach triangles.
pub(super) fn baseline_entry_cap(reach: u64, triangles: u64) -> u64 {
    entry_bytes_bound(baseline_cap(reach), baseline_cap(triangles)).unwrap_or(u64::MAX)
}

/// One lit side of one patch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LayerEntry {
    pub(crate) patch: u32,
    pub(crate) side: Side,
    /// Outgoing radiance: the light's colour and intensity, its Lambert
    /// term and visibility at the patch, and the patch's albedo over π.
    pub(crate) radiance: [f32; 3],
}

/// One light's patch direct over the patches in its reach, ascending by
/// (patch, side). A side the light does not reach has no entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SparseLayer {
    pub(crate) entries: Vec<LayerEntry>,
    #[cfg(test)]
    pub(crate) held: crate::live_bytes::Held,
}

/// blake3 over exactly the fields that shape a light's patch shading: its
/// kind, position, colour, intensity, falloff, range, emitter size and cone
/// or aim, and an area light's polygons. No list position, source index,
/// label, tag or tier field enters, so two lights of equal content share a
/// digest wherever they stand in the entity list. The embedded-emitter flag is
/// folded beside it in the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LightDigest([u8; 32]);

impl LightDigest {
    pub(crate) fn of(light: &MapLight) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"sh patch layer light\0");
        hasher.update(&[match light.light_type {
            LightType::Point => 0,
            LightType::Spot => 1,
            LightType::Directional => 2,
            LightType::Area => 3,
        }]);
        // An area light's emitter is its polygons, which this digest, unlike
        // the postcard-keyed ones, must fold by hand. No other light reaches
        // this, so their digests keep their bytes.
        if light.light_type == LightType::Area {
            fold_area_emitter(&mut hasher, light.area.as_ref());
        }
        for v in light.origin.to_array() {
            hasher.update(&v.to_le_bytes());
        }
        for v in light.color {
            hasher.update(&v.to_le_bytes());
        }
        hasher.update(&light.intensity.to_le_bytes());
        hasher.update(&[match light.falloff_model {
            FalloffModel::Linear => 0,
            FalloffModel::InverseDistance => 1,
            FalloffModel::InverseSquared => 2,
        }]);
        hasher.update(&light.falloff_range.to_le_bytes());
        hasher.update(&light.light_size.to_le_bytes());
        hasher.update(&light.angular_diameter.to_le_bytes());
        for angle in [light.cone_angle_inner, light.cone_angle_outer] {
            fold_optional(&mut hasher, angle.map(|a| a.to_le_bytes()));
        }
        fold_optional(
            &mut hasher,
            light.cone_direction.map(|d| {
                let mut bytes = [0u8; 12];
                for (chunk, v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(d) {
                    *chunk = v.to_le_bytes();
                }
                bytes
            }),
        );
        Self(*hasher.finalize().as_bytes())
    }

    /// The digest's bytes, for the gathered volume's key to fold.
    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The layer's soft-visibility seed axis: the digest's first eight
    /// bytes, so a light's lattice rotation moves only with its content.
    pub(crate) fn seed_axis(&self) -> u64 {
        let mut axis = [0u8; 8];
        axis.copy_from_slice(&self.0[..8]);
        u64::from_le_bytes(axis)
    }
}

/// Every polygon's vertices and front normal, in order, behind its count;
/// `None` folds as no polygon.
fn fold_area_emitter(hasher: &mut blake3::Hasher, emitter: Option<&AreaEmitter>) {
    let polygons = emitter.map_or(&[][..], |emitter| emitter.polygons.as_slice());
    hasher.update(&(polygons.len() as u64).to_le_bytes());
    for polygon in polygons {
        hasher.update(&(polygon.vertices.len() as u64).to_le_bytes());
        for v in polygon.vertices.iter().chain([&polygon.normal]) {
            for c in v.to_array() {
                hasher.update(&c.to_le_bytes());
            }
        }
    }
}

fn fold_optional<const N: usize>(hasher: &mut blake3::Hasher, value: Option<[u8; N]>) {
    match value {
        Some(bytes) => {
            hasher.update(&[1]);
            hasher.update(&bytes);
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

/// What one bake's layer keys and the gathered volume's key share. A layer
/// key folds the constants that shape patches and their shading and the
/// tracer epoch, then the light, its flag and its reach
/// ([`LightReach::digest`]): never the whole geometry, so an edit outside a
/// light's reach keeps its key. The volume's key reads every patch, so it
/// folds the whole geometry ([`layer_geometry_digest`]) and the bounce
/// materials beside the constants.
pub(crate) struct LayerKeys {
    /// The volume's share: geometry, bounce materials, constants, epoch.
    shared: blake3::Hasher,
    /// Every layer key's share: constants and epoch.
    constants: [u8; 32],
    tracer_epoch: u32,
    /// [`Self::face_id_fingerprint`], which no layer key folds.
    face_ids: [u8; 32],
}

impl LayerKeys {
    /// Digests the geometry once. Built whenever the bake has a cache, for
    /// its reads and its writes alike. `tracer_epoch` is
    /// `ray_traversal::TRACER_EPOCH`: soft visibility traces every layer.
    pub(crate) fn new(
        geometry: &GeometryResult,
        materials: Option<&BounceMaterials>,
        tracer_epoch: u32,
    ) -> Self {
        let mut constants = blake3::Hasher::new();
        constants.update(&PATCH_SIZE_M.to_le_bytes());
        constants.update(&MIN_PATCH_AREA_M2.to_le_bytes());
        // Patch direct samples the default lattice whatever
        // `--soft-shadow-samples` says, so that flag stays out.
        constants.update(&DEFAULT_AREA_SAMPLE_COUNT.to_le_bytes());
        // An unresolved texture reflects this grey, so it shapes layer bytes.
        constants.update(&crate::surface_materials::stats::GREY_BOUNCE_ALBEDO.to_le_bytes());
        // The patch seed's avalanche offset and the occlusion segment's
        // self-intersection step, both the SH bake's.
        constants.update(&crate::sh_bake::SAMPLING_LATTICE_OFFSET.to_le_bytes());
        constants.update(&crate::sh_bake::RAY_EPSILON.to_le_bytes());
        // Soft visibility's own lift, lattice rotation, sun ray length,
        // probe count and sampling epoch.
        fold_soft_visibility_constants(&mut constants);
        constants.update(&tracer_epoch.to_le_bytes());

        // The volume's share keeps its bytes: the whole geometry, the bounce
        // materials, then the same constants in the same order.
        let mut shared = blake3::Hasher::new();
        shared.update(&layer_geometry_digest(geometry));
        fold_bounce_hash(
            &mut shared,
            bounce_material_hash(materials, geometry).as_ref(),
        );
        shared.update(&PATCH_SIZE_M.to_le_bytes());
        shared.update(&MIN_PATCH_AREA_M2.to_le_bytes());
        shared.update(&DEFAULT_AREA_SAMPLE_COUNT.to_le_bytes());
        shared.update(&crate::surface_materials::stats::GREY_BOUNCE_ALBEDO.to_le_bytes());
        shared.update(&crate::sh_bake::SAMPLING_LATTICE_OFFSET.to_le_bytes());
        shared.update(&crate::sh_bake::RAY_EPSILON.to_le_bytes());
        fold_soft_visibility_constants(&mut shared);
        shared.update(&tracer_epoch.to_le_bytes());
        Self {
            shared,
            constants: *constants.finalize().as_bytes(),
            tracer_epoch,
            face_ids: face_id_digest(geometry),
        }
    }

    /// Every layer key's share: the patch and shading constants and the
    /// tracer epoch, with no geometry. The mover memos' whole-world key
    /// folds it beside its own stable-content geometry.
    pub(crate) fn constants(&self) -> [u8; 32] {
        self.constants
    }

    /// The digest of what the gathered volume's key shares with the layers:
    /// the whole geometry, the bounce materials, the constants and epoch.
    pub(crate) fn shared_fingerprint(&self) -> [u8; 32] {
        *self.shared.finalize().as_bytes()
    }

    /// Every face's whole stable id, in face order, for the gathered volume's
    /// key: a later-bounce or gather ray's closest-hit tie breaks by it, and
    /// between coincident faces by the texture part no layer reads. A layer's
    /// occlusion is any-hit and its seeds read only the geometry part, so no
    /// layer key folds this.
    pub(crate) fn face_id_fingerprint(&self) -> [u8; 32] {
        self.face_ids
    }

    /// The key input of the layer of a light with content `digest` over
    /// `reach`. `embedded` is that light's effective flag: set only with the
    /// penumbra floor on and the light classified, so an unflagged light
    /// keys the same either way and no other light's flag reaches this key.
    pub(crate) fn input(
        &self,
        digest: LightDigest,
        embedded: bool,
        reach: &LightReach,
    ) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"sh patch layer key v2\0");
        hasher.update(&self.constants);
        hasher.update(&digest.0);
        hasher.update(&[u8::from(embedded)]);
        hasher.update(&reach.digest);
        *hasher.finalize().as_bytes()
    }

    /// The key of the layer of a light with content `digest` over `reach`.
    #[cfg(test)]
    pub(crate) fn key(&self, digest: LightDigest, embedded: bool, reach: &LightReach) -> CacheKey {
        layer_cache_key(&self.input(digest, embedded, reach))
    }

    /// The identity a layer is filed under, the baseline a later miss of
    /// the same light content diffs against: the content digest and the
    /// shading constants, under this stage version and tracer epoch. The
    /// content is the whole light, colour and intensity included, since a
    /// layer stores radiance: a re-tinted or dimmed light finds no baseline
    /// and re-shades whole. Never a list position.
    pub(crate) fn identity(&self, digest: LightDigest) -> EntryIdentity {
        let mut stable = Vec::with_capacity(64);
        stable.extend_from_slice(&digest.0);
        stable.extend_from_slice(&self.constants);
        EntryIdentity::new(
            SH_PATCH_LAYER_STAGE_ID,
            SH_PATCH_LAYER_STAGE_VERSION,
            self.tracer_epoch,
            &stable,
        )
    }
}

/// The key a bake writes `light`'s layer under, flag `embedded`, over
/// `geometry` and its bake tree's `primitives`, keyed at the shipped tracer
/// epoch.
#[cfg(test)]
pub(crate) fn test_layer_key(
    geometry: &GeometryResult,
    primitives: &[crate::bvh_build::BvhPrimitive],
    materials: Option<&BounceMaterials>,
    light: &MapLight,
    embedded: bool,
) -> CacheKey {
    let patches = PatchSet::build(geometry);
    let in_reach = super::PatchReachIndex::new(patches.patches()).in_reach(light);
    let reach = super::light_reach::PatchKeys::new(
        &patches,
        geometry,
        materials,
        &BakeControl::unrestricted(),
    )
    .light_reach(light, in_reach, geometry, primitives);
    LayerKeys::new(geometry, materials, crate::ray_traversal::TRACER_EPOCH).key(
        LightDigest::of(light),
        embedded,
        &reach,
    )
}

/// The layer entry key for key input `input` ([`LayerKeys::input`]).
pub(crate) fn layer_cache_key(input: &[u8; 32]) -> CacheKey {
    CacheKey::new(SH_PATCH_LAYER_STAGE_ID, SH_PATCH_LAYER_STAGE_VERSION, input)
}

/// blake3 over exactly the geometry the patch set reads, for the gathered
/// volume's key: every vertex position, the index buffer, and each face's
/// index range and texture index. Patches build from those, their normals
/// from the positions; bounces and the gather trace those triangles; albedo
/// follows the texture index. Each face's stable geometry id too: patch
/// seeds read it, and it covers the face's source side, which no other
/// folded byte carries. A face's cell id (`leaf_index`) stays out: it only
/// orders BVH primitives. The texture-name table stays out too: albedo
/// enters through the bounce-material fold, by index, and the pipeline
/// appends mover-only names before this stage.
fn layer_geometry_digest(geometry: &GeometryResult) -> [u8; 32] {
    let section = &geometry.geometry;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sh patch layer geometry\0");
    hasher.update(&(section.vertices.len() as u64).to_le_bytes());
    fold_words(
        &mut hasher,
        section
            .vertices
            .iter()
            .flat_map(|vertex| vertex.position.map(f32::to_le_bytes)),
    );
    hasher.update(&(section.indices.len() as u64).to_le_bytes());
    fold_words(
        &mut hasher,
        section.indices.iter().map(|index| index.to_le_bytes()),
    );
    hasher.update(&(section.faces.len() as u64).to_le_bytes());
    fold_words(
        &mut hasher,
        section
            .faces
            .iter()
            .zip(&geometry.face_index_ranges)
            .flat_map(|(face, range)| {
                [face.texture_index, range.index_offset, range.index_count].map(u32::to_le_bytes)
            }),
    );
    for face in 0..section.faces.len() {
        hasher.update(&geometry.face_id(face).geometry.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

/// blake3 over every face's whole stable id, in face order.
fn face_id_digest(geometry: &GeometryResult) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sh base face ids\0");
    let faces = geometry.geometry.faces.len();
    hasher.update(&(faces as u64).to_le_bytes());
    for face in 0..faces {
        let id = geometry.face_id(face);
        hasher.update(&id.geometry.to_le_bytes());
        hasher.update(&id.variant.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

/// Feed 4-byte words to `hasher` through a fixed buffer, so a large
/// geometry hashes in a few large updates rather than one per word.
fn fold_words(hasher: &mut blake3::Hasher, words: impl Iterator<Item = [u8; 4]>) {
    let mut buffer = [0u8; 4096];
    let mut len = 0;
    for word in words {
        buffer[len..len + 4].copy_from_slice(&word);
        len += 4;
        if len == buffer.len() {
            hasher.update(&buffer);
            len = 0;
        }
    }
    hasher.update(&buffer[..len]);
}

/// Shade `light`'s layer over `in_reach`, the ascending indices of the
/// patches its range reaches ([`super::PatchReachIndex::in_reach`]): at each
/// patch centroid, for each side whose normal the light reaches, the
/// bounce's own Lambert term ([`bounce_contribution`]: range, cone and `n·l`
/// early-outs) times soft visibility times the patch's albedo over π, the
/// same terms the per-hit estimator takes at a gather hit. An `embedded`
/// light (its emitter sphere reaches into geometry) traces its full sample
/// set with no early-out; every other light takes the probe-and-escalate
/// set. The visibility seed mixes the patch's seed id, the side and
/// `light_axis` ([`LightDigest::seed_axis`]). Each chunk takes a governor
/// permit and advances `control`'s progress by one.
pub(crate) fn shade_light_layer(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    in_reach: &[u32],
    light: &MapLight,
    light_axis: u64,
    embedded: bool,
    control: &BakeControl,
) -> SparseLayer {
    let early_out = ProbeEarlyOut::for_probe_point(embedded);
    let trace = |from, to| segment_clear(ctx, from, to);
    #[cfg(test)]
    let _chunks_held = crate::live_bytes::hold(
        "patch layer chunk scratch",
        (layer_chunk_count(in_reach.len()) * size_of::<ChunkEntries>()) as u64,
    );
    let chunks: Vec<ChunkEntries> = in_reach
        .par_chunks(PATCHES_PER_CHUNK)
        .map(|slice| {
            let _permit = control.governor().enter();
            // At most both sides of every patch: exact, so no growth.
            let mut entries = Vec::with_capacity(Side::BOTH.len() * slice.len());
            #[cfg(test)]
            let held = crate::live_bytes::hold_vec("patch layer chunk scratch", &entries);
            for &index in slice {
                #[cfg(test)]
                crate::bake_counters::bump(|counts| counts.patch_light_evaluations += 1);
                let patch = &patches.patches()[index as usize];
                for side in Side::BOTH {
                    let Some(radiance) =
                        shade_patch_side(ctx, patch, side, light, light_axis, early_out, trace)
                    else {
                        continue;
                    };
                    entries.push(LayerEntry {
                        patch: index,
                        side,
                        radiance: radiance.to_array(),
                    });
                }
            }
            control.advance_fresh(slice.len());
            ChunkEntries {
                entries,
                #[cfg(test)]
                _held: held,
            }
        })
        .collect();
    // Exact, so a layer holds no growth slack beside its priced entries.
    let mut entries = Vec::with_capacity(chunks.iter().map(|chunk| chunk.entries.len()).sum());
    #[cfg(test)]
    let held = crate::live_bytes::hold_vec("patch layers", &entries);
    for chunk in chunks {
        entries.extend(chunk.entries);
    }
    SparseLayer {
        entries,
        #[cfg(test)]
        held,
    }
}

/// One side of one patch under one light, as its layer shades it: the
/// bounce's Lambert term times soft visibility traced by `trace` times the
/// patch's albedo over π; `None` where the light does not reach the side or
/// every sample is blocked. The mover probe channel's posed bake shades
/// through this too, with the posed brushes added to `trace`.
pub(crate) fn shade_patch_side(
    ctx: &RaytracingCtx<'_>,
    patch: &Patch,
    side: Side,
    light: &MapLight,
    light_axis: u64,
    early_out: ProbeEarlyOut,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> Option<Vec3> {
    let normal = side.normal(patch.normal);
    let contribution = bounce_contribution(light, patch.centroid, normal)?;
    let seed = soft_visibility_seed(patch.seed_id(), side as u64, light_axis);
    let visibility = soft_visibility_early_out(
        patch.centroid,
        normal,
        light,
        seed,
        DEFAULT_AREA_SAMPLE_COUNT,
        early_out,
        trace,
    );
    if visibility <= 0.0 {
        return None;
    }
    Some(reflected_radiance(
        ctx.bounce_materials,
        patch.texture_index,
        contribution * visibility,
    ))
}

/// Visit every segment [`shade_patch_side`] can trace for `side` of
/// `patch` under `light`, whatever its probes find: the full lattice with no
/// early-out, a superset of what either early-out rule traces. A side whose
/// segments meet no changed triangle shades as it did. Call only for a side
/// the light's Lambert term reaches.
pub(super) fn for_each_side_segment(
    patch: &Patch,
    side: Side,
    light: &MapLight,
    light_axis: u64,
    mut visit: impl FnMut(Vec3, Vec3),
) {
    let normal = side.normal(patch.normal);
    let seed = soft_visibility_seed(patch.seed_id(), side as u64, light_axis);
    let visit = std::cell::RefCell::new(&mut visit);
    soft_visibility_early_out(
        patch.centroid,
        normal,
        light,
        seed,
        DEFAULT_AREA_SAMPLE_COUNT,
        ProbeEarlyOut::Off,
        |from, to| {
            (visit.borrow_mut())(from, to);
            true
        },
    );
}

/// One work item's entries, waiting for the layer to take them.
struct ChunkEntries {
    entries: Vec<LayerEntry>,
    #[cfg(test)]
    _held: crate::live_bytes::Held,
}

#[cfg(test)]
mod tests {
    use super::super::test_scene::{Scene, room_lights};
    use super::*;
    use crate::texel_footprint::NO_EMBEDDED_EMITTERS;

    /// Every layer key of `lights` over `scene`, and the gathered volume's.
    fn keys(scene: &Scene, lights: &[MapLight]) -> (Vec<String>, String) {
        let layers = lights
            .iter()
            .map(|light| scene.key(light).as_filename())
            .collect();
        (layers, scene.volume_key(lights).as_filename())
    }

    // A face's cell id and the texture-name table reach no layer and no
    // gathered volume, so a brush edit that only renumbers cells, or a
    // mover-only texture the pipeline appends to the name table, leaves every
    // key: closest-hit ties break by stable triangle id, not by the BVH order
    // a cell id sorts. A moved vertex, or a face's texture index whose
    // albedo differs, re-keys the layer of every light whose reach holds the
    // face and keeps the annex light's, whose reach does not.
    #[test]
    fn a_cell_renumber_or_a_texture_name_append_leaves_every_layer_and_volume_key() {
        let base = Scene::new();
        let lights = room_lights();
        let (layers, volume) = keys(&base, &lights);

        let mut renumbered = base.geometry.clone();
        for face in &mut renumbered.geometry.faces {
            face.leaf_index += 3;
        }
        let renumbered_scene = Scene::of(renumbered);
        let (renumbered_layers, renumbered_volume) = keys(&renumbered_scene, &lights);
        assert_eq!(
            renumbered_layers, layers,
            "a cell renumber re-keyed a layer"
        );
        assert_eq!(
            renumbered_volume, volume,
            "a cell renumber re-keyed the volume"
        );
        // An unchanged key serves cached bytes, so shading and the gather must
        // not depend on the cell id: the renumbered scene's BVH is rebuilt
        // with the new ids.
        assert_eq!(
            renumbered_scene.bake(&lights, None, 1).0,
            base.bake(&lights, None, 1).0,
            "a cell renumber changed the gathered volume under an unchanged key"
        );
        let bytes = |scene: &Scene| -> Vec<Vec<u8>> {
            scene
                .cold_layers(&lights, &NO_EMBEDDED_EMITTERS)
                .into_iter()
                .map(|(_, bytes)| bytes)
                .collect()
        };
        assert_eq!(
            bytes(&renumbered_scene),
            bytes(&base),
            "a cell renumber changed a layer's bytes under an unchanged key"
        );

        let mut appended = base.geometry.clone();
        appended
            .texture_names
            .names
            .push("bounce/mover_only".to_owned());
        let (appended_layers, appended_volume) = keys(&Scene::of(appended), &lights);
        assert_eq!(appended_layers, layers, "a name append re-keyed a layer");
        assert_eq!(appended_volume, volume, "a name append re-keyed the volume");

        // The floor is face 0; the annex light is the last and reaches only
        // the annex floor.
        let materials = || {
            crate::surface_materials::stats::BounceMaterials::new(
                vec![
                    crate::surface_materials::stats::MaterialStats::with_snapped_mean([255; 3]),
                    crate::surface_materials::stats::MaterialStats::with_snapped_mean([
                        40, 90, 200,
                    ]),
                ],
                1.0,
            )
            .expect("two materials")
        };
        let mut moved = base.geometry.clone();
        moved.geometry.vertices[0].position[1] += 0.01;
        let mut retextured = base.geometry.clone();
        retextured.geometry.faces[0].texture_index += 1;
        let coloured = |geometry| Scene::of(geometry).with_materials(materials());
        for (edit, before, after) in [
            (
                "moved vertex",
                keys(&base, &lights).0,
                keys(&Scene::of(moved), &lights).0,
            ),
            (
                "texture index",
                keys(&coloured(base.geometry.clone()), &lights).0,
                keys(&coloured(retextured.clone()), &lights).0,
            ),
        ] {
            let annex = lights.len() - 1;
            for (light, (before, after)) in before.iter().zip(&after).enumerate() {
                if light == annex {
                    assert_eq!(before, after, "{edit} re-keyed the annex light's layer");
                } else {
                    assert_ne!(before, after, "{edit} kept light {light}'s layer key");
                }
            }
        }
        // With no material table every index bounces the same grey, so the
        // index alone re-keys no layer.
        assert_eq!(keys(&Scene::of(retextured), &lights).0, layers);
    }

    #[test]
    fn sh_patch_layer_key_changes_with_tracer_epoch() {
        let scene = Scene::new();
        let lights = room_lights();
        let patches = PatchSet::build(&scene.geometry);
        let in_reach = super::super::PatchReachIndex::new(patches.patches()).in_reach(&lights[0]);
        let reach = super::super::light_reach::PatchKeys::new(
            &patches,
            &scene.geometry,
            None,
            &BakeControl::unrestricted(),
        )
        .light_reach(&lights[0], in_reach, &scene.geometry, &scene.primitives);
        let key = |tracer_epoch| {
            scene
                .keys_at(tracer_epoch)
                .key(LightDigest::of(&lights[0]), false, &reach)
                .as_filename()
        };

        let epoch = crate::ray_traversal::TRACER_EPOCH;
        assert_eq!(key(epoch), scene.key(&lights[0]).as_filename());
        assert_ne!(key(epoch), key(epoch + 1));
    }
}
