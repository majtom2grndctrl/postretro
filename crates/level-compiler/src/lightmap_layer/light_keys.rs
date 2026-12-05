// Per-light partition keys: the light's identity and content key, each layer's
// chart-relative partition key, its directory key, and the derived layer hashes
// the downstream memos fold.
// See: context/lib/build_pipeline.md §Build Cache (Lightmap — per-light, per-atlas-layer partitions)

use glam::{DVec3, Vec3};

use super::chart_records::chart_frame_digest;
use super::{
    LAYER_FORMAT_VERSION, SharedAtlas, atlas_layer_count, atlas_layout_fingerprint,
    chart_texel_bounds, geometry_world_aabb, influence_box_f32, light_may_reach,
};
use crate::area_light::emitter::AreaEmitter;
use crate::bvh_build::BvhPrimitive;
use crate::cache::{CacheKey, EntryIdentity};
use crate::geometry::{GeometryResult, StableFaceId};
use crate::map_data::{FalloffModel, LightType, MapLight};
use crate::reach_geometry::{TriangleBox, reach_digest};
use crate::texel_footprint::TexelFrame;

/// Stage id of a per-light partition entry: one light's chart-relative
/// records for the charts it reaches on one bake layer.
pub const PARTITION_STAGE: &str = "lightmap_layer";
/// Stage id of a light's directory entry: its reach geometry, its
/// embedded-emitter flag and which partition holds each chart. Filed under
/// the light's identity, it is the baseline a warm miss diffs against.
pub const DIRECTORY_STAGE: &str = "lightmap_light";

/// The light fields the static texel bake reads: everything but intensity
/// and colour, which reach a partition only through record presence at
/// remap.
#[derive(serde::Serialize)]
struct GeometricFields<'a> {
    origin: [f64; 3],
    light_type: LightType,
    falloff_model: FalloffModel,
    falloff_range: f32,
    light_size: f32,
    angular_diameter: f32,
    cone_angle_inner: Option<f32>,
    cone_angle_outer: Option<f32>,
    cone_direction: Option<[f32; 3]>,
    area: &'a Option<AreaEmitter>,
}

/// blake3 over the light's geometric fields.
pub(crate) fn geometric_digest(light: &MapLight) -> [u8; 32] {
    let fields = GeometricFields {
        origin: light.origin.to_array(),
        light_type: light.light_type,
        falloff_model: light.falloff_model,
        falloff_range: light.falloff_range,
        light_size: light.light_size,
        angular_diameter: light.angular_diameter,
        cone_angle_inner: light.cone_angle_inner,
        cone_angle_outer: light.cone_angle_outer,
        cone_direction: light.cone_direction,
        area: &light.area,
    };
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro lightmap light geometry v1\0");
    hasher.update(&postcard::to_allocvec(&fields).expect("postcard serialize light fields"));
    *hasher.finalize().as_bytes()
}

/// Each light's identity, in order: its geometric digest and its occurrence
/// among the lights before it with the same digest. Content-derived, as a
/// face's is: never file order or entity index, so a light added or removed
/// elsewhere moves no other light's identity, and a moved light is a new
/// light. Coincident duplicates differ only by their occurrence.
pub(crate) fn light_identities<'l>(lights: impl Iterator<Item = &'l MapLight>) -> Vec<[u8; 32]> {
    let mut seen: std::collections::HashMap<[u8; 32], u32> = std::collections::HashMap::new();
    lights
        .map(|light| {
            let digest = geometric_digest(light);
            let occurrence = seen.entry(digest).or_insert(0);
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"postretro lightmap light identity v1\0");
            hasher.update(&digest);
            hasher.update(&occurrence.to_le_bytes());
            *occurrence += 1;
            *hasher.finalize().as_bytes()
        })
        .collect()
}

/// One bake layer's partition for one light: its entry key input and the
/// charts it holds, by face index, in stable-id order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PartitionKey {
    pub(crate) input: [u8; 32],
    pub(crate) charts: Vec<u32>,
}

impl PartitionKey {
    pub(crate) fn cache_key(&self) -> CacheKey {
        partition_cache_key(&self.input)
    }
}

/// The partition entry key for input hash `input`.
pub(crate) fn partition_cache_key(input: &[u8; 32]) -> CacheKey {
    CacheKey::new(PARTITION_STAGE, LAYER_FORMAT_VERSION, input)
}

/// Everything one bake keys for one light.
pub(crate) struct LightKeys {
    /// The derived layer hash's prefix: the light key, the light's colour,
    /// intensity and exact reach, and the atlas layout. Finished per layer by
    /// [`LayerKeyContext::layer_hash`]; the section, ShadowmaskAtlas and
    /// mover-gate memos fold it.
    pub(crate) prefix: blake3::Hasher,
    /// Per bake layer: the light's partition there, or `None` when it
    /// reaches no chart of that layer.
    pub(crate) partitions: Vec<Option<PartitionKey>>,
    /// The directory entry's key input: the light key and every partition
    /// key, sorted, so it names exactly the partition set it lists.
    pub(crate) directory: [u8; 32],
}

impl LightKeys {
    pub(crate) fn directory_cache_key(&self) -> CacheKey {
        CacheKey::new(DIRECTORY_STAGE, LAYER_FORMAT_VERSION, &self.directory)
    }

    /// The partition keys, each once, in layer order.
    pub(crate) fn partition_keys(&self) -> impl Iterator<Item = &PartitionKey> {
        self.partitions.iter().flatten()
    }
}

/// The identity a light's directory is filed under: its identity and the
/// bake parameters, under this layer version and tracer epoch. A sample
/// count or floor change is another identity, so no baseline baked under
/// other parameters serves.
pub(crate) fn directory_identity(
    identity: &[u8; 32],
    area_sample_count: u32,
    penumbra_floor: bool,
    tracer_epoch: u32,
) -> EntryIdentity {
    let mut stable = identity.to_vec();
    stable.extend_from_slice(&area_sample_count.to_le_bytes());
    stable.push(u8::from(penumbra_floor));
    stable.extend_from_slice(&super::light_directory::DIRECTORY_FORMAT.to_le_bytes());
    EntryIdentity::new(DIRECTORY_STAGE, LAYER_FORMAT_VERSION, tracer_epoch, &stable)
}

/// One chart as the keys read it.
struct ChartKey {
    layer: u32,
    id: StableFaceId,
    frame: u128,
    bounds: Option<(Vec3, Vec3)>,
}

/// The light- and layer-independent parts of every layer key in one bake.
pub struct LayerKeyContext {
    world_aabb: (DVec3, DVec3),
    atlas_fingerprint: Vec<u8>,
    lightmap_density: f32,
    area_sample_count: u32,
    penumbra_floor: bool,
    tracer_epoch: u32,
    layer_count: u32,
    charts: Vec<ChartKey>,
    /// With the floor on, each chart's padded texel bounds and footprint
    /// radius, largest radius first; empty with it off.
    footprint_reach: Vec<(Option<(Vec3, Vec3)>, f32)>,
}

impl LayerKeyContext {
    /// Computes the world AABB, the atlas layout fingerprint and every
    /// chart's identity and frame once per bake; per-light keys come from
    /// [`Self::light_keys`].
    pub fn new(
        atlas: &SharedAtlas<'_>,
        geometry: &GeometryResult,
        lightmap_density: f32,
        area_sample_count: u32,
        penumbra_floor: bool,
        tracer_epoch: u32,
    ) -> Self {
        let mut footprint_reach: Vec<_> = if penumbra_floor {
            atlas
                .charts
                .iter()
                .map(|chart| {
                    (
                        chart_texel_bounds(chart),
                        TexelFrame::for_chart(chart).radius(),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        // Only the radius is ever read, so ties need no order.
        footprint_reach.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        let charts = atlas
            .charts
            .iter()
            .zip(atlas.placements)
            .enumerate()
            .map(|(face, (chart, placement))| ChartKey {
                layer: placement.layer,
                id: geometry.face_id(face),
                frame: chart_frame_digest(chart),
                bounds: chart_texel_bounds(chart),
            })
            .collect();
        Self {
            world_aabb: geometry_world_aabb(geometry),
            atlas_fingerprint: atlas_layout_fingerprint(atlas),
            lightmap_density,
            area_sample_count,
            penumbra_floor,
            tracer_epoch,
            layer_count: atlas_layer_count(atlas),
            charts,
            footprint_reach,
        }
    }

    /// The largest footprint radius among the charts `light` may reach, or
    /// zero with the floor off. Taken per light, not per bake, so one coarse
    /// region widens only the lights that reach it. "Reach" is range only
    /// (`light_may_reach`), never the static bake's coverage cull
    /// (`chart_may_cover`), so keys do not move with that cull.
    pub(super) fn footprint_radius(&self, light: &MapLight) -> f32 {
        self.footprint_reach
            .iter()
            .find(|(bounds, _)| light_may_reach(light, *bounds))
            .map_or(0.0, |&(_, radius)| radius)
    }

    /// The box holding every segment `light`'s texels trace (its influence
    /// bound, `layer_influence_aabb`), rounded outward to `f32`.
    pub(crate) fn reach_box(&self, light: &MapLight) -> ([f32; 3], [f32; 3]) {
        influence_box_f32(light, self.world_aabb, self.footprint_radius(light))
    }

    /// `light`'s reach geometry: every triangle of a face whose bake-tree box
    /// overlaps its influence bound, sorted by stable id. Occlusion is local
    /// to that bound (any occluder on a texel's segment lies inside it), so
    /// a partition's records depend on no triangle outside it.
    pub(crate) fn reach_geometry(
        &self,
        light: &MapLight,
        primitives: &[BvhPrimitive],
        geometry: &GeometryResult,
    ) -> Vec<TriangleBox> {
        let (min, max) = self.reach_box(light);
        crate::reach_geometry::reach_triangles(geometry, primitives, min, max)
    }

    /// Every key for a light whose stage embedded-emitter flag is
    /// `embedded`. `light` is the light as its partitions are traced: its
    /// reach tier's view where it has one (`pipeline::lightmap_stage::light_tier`).
    /// The light key, reach geometry, chart sets, partitions and directory
    /// read it. `exact` is the same light at its exact reach: the derived
    /// layer prefix folds its colour, intensity and the reach its remap
    /// applies, so the memos folding the prefix see an exact reach change
    /// that the tier hides from the partitions.
    pub(crate) fn light_keys(
        &self,
        light: &MapLight,
        exact: &MapLight,
        embedded: bool,
        primitives: &[BvhPrimitive],
        geometry: &GeometryResult,
    ) -> LightKeys {
        let reach = self.reach_geometry(light, primitives, geometry);
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro lightmap light key v1\0");
        hasher.update(&geometric_digest(light));
        hasher.update(&reach_digest(&reach));
        hasher.update(&[u8::from(embedded)]);
        hasher.update(&self.area_sample_count.to_le_bytes());
        hasher.update(&[u8::from(self.penumbra_floor)]);
        hasher.update(&self.tracer_epoch.to_le_bytes());
        let light_key = *hasher.finalize().as_bytes();

        let mut by_layer: Vec<Vec<u32>> = vec![Vec::new(); self.layer_count as usize];
        for (face, chart) in self.charts.iter().enumerate() {
            if light_may_reach(light, chart.bounds) {
                by_layer[chart.layer as usize].push(face as u32);
            }
        }
        let partitions: Vec<Option<PartitionKey>> = by_layer
            .into_iter()
            .map(|mut charts| {
                if charts.is_empty() {
                    return None;
                }
                charts.sort_unstable_by_key(|&face| self.charts[face as usize].id);
                let mut hasher = blake3::Hasher::new();
                hasher.update(b"postretro lightmap partition v1\0");
                hasher.update(&light_key);
                hasher.update(&(charts.len() as u32).to_le_bytes());
                for &face in &charts {
                    let chart = &self.charts[face as usize];
                    hasher.update(&chart.id.geometry.to_le_bytes());
                    hasher.update(&chart.id.variant.to_le_bytes());
                    hasher.update(&chart.frame.to_le_bytes());
                }
                Some(PartitionKey {
                    input: *hasher.finalize().as_bytes(),
                    charts,
                })
            })
            .collect();

        let mut inputs: Vec<[u8; 32]> = partitions.iter().flatten().map(|p| p.input).collect();
        inputs.sort_unstable();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro lightmap light directory v1\0");
        hasher.update(&super::light_directory::DIRECTORY_FORMAT.to_le_bytes());
        hasher.update(&light_key);
        hasher.update(&(inputs.len() as u32).to_le_bytes());
        for input in &inputs {
            hasher.update(input);
        }
        let directory = *hasher.finalize().as_bytes();

        let mut prefix = blake3::Hasher::new();
        prefix.update(b"postretro lightmap derived layer v2\0");
        prefix.update(&light_key);
        for c in exact.color {
            prefix.update(&c.to_bits().to_le_bytes());
        }
        prefix.update(&exact.intensity.to_bits().to_le_bytes());
        prefix.update(&exact.falloff_range.to_bits().to_le_bytes());
        prefix.update(&self.lightmap_density.to_le_bytes());
        prefix.update(&self.atlas_fingerprint);
        LightKeys {
            prefix,
            partitions,
            directory,
        }
    }

    /// The derived layer hash prefix for `light`, keyed at its exact reach:
    /// [`LightKeys::prefix`].
    pub fn light_prefix(
        &self,
        light: &MapLight,
        embedded: bool,
        primitives: &[BvhPrimitive],
        geometry: &GeometryResult,
    ) -> blake3::Hasher {
        self.light_keys(light, light, embedded, primitives, geometry)
            .prefix
    }

    /// The charts a partition key lists, as the stable ids its entry holds.
    pub(crate) fn chart_id(&self, face: u32) -> StableFaceId {
        self.charts[face as usize].id
    }

    /// Chart `face`'s frame digest.
    pub(crate) fn chart_frame(&self, face: u32) -> u128 {
        self.charts[face as usize].frame
    }

    /// Fold chart `face` into a layer memo key: its stable id, its frame and
    /// where it sits on its layer. The layer index is left out, so a layer
    /// whose contents move to another index whole still hits.
    pub(crate) fn fold_placed_chart(
        &self,
        hasher: &mut blake3::Hasher,
        face: usize,
        placement: &crate::chart_raster::ChartPlacement,
    ) {
        let chart = &self.charts[face];
        hasher.update(&chart.id.geometry.to_le_bytes());
        hasher.update(&chart.id.variant.to_le_bytes());
        hasher.update(&chart.frame.to_le_bytes());
        for word in [placement.x, placement.y] {
            hasher.update(&word.to_le_bytes());
        }
        hasher.update(&[u8::from(placement.transposed)]);
    }

    /// Fold cut face `cut` into a layer memo key by content: each sub-face
    /// in cut order (its stable id, frame, and own segment on the parent
    /// grid). Never its pre-cut or sub-face indices, which only name it.
    pub(crate) fn fold_cut(
        &self,
        hasher: &mut blake3::Hasher,
        cut: &crate::lightmap_bake::CutParent,
    ) {
        hasher.update(&(cut.own.len() as u32).to_le_bytes());
        for (face, [u, v]) in cut.faces.clone().zip(&cut.own) {
            let chart = &self.charts[face];
            hasher.update(&chart.id.geometry.to_le_bytes());
            hasher.update(&chart.id.variant.to_le_bytes());
            hasher.update(&chart.frame.to_le_bytes());
            for word in [u.start, u.end, v.start, v.end] {
                hasher.update(&word.to_le_bytes());
            }
        }
    }

    /// Finish a light's prefix for one target layer: the hash of the
    /// atlas-layer partition the fold reads there.
    pub fn layer_hash(prefix: &blake3::Hasher, target_layer: u32) -> [u8; 32] {
        let mut hasher = prefix.clone();
        hasher.update(&target_layer.to_le_bytes());
        *hasher.finalize().as_bytes()
    }
}

/// The derived layer hash of `light` on `target_layer`, for a light the
/// embedded-emitter test leaves unflagged and with no reach tier (any light
/// but an area light whose reach derives from its intensity): what the
/// section, ShadowmaskAtlas and mover-gate memos fold for it.
#[allow(clippy::too_many_arguments)]
pub fn layer_input_hash(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    lightmap_density: f32,
    area_sample_count: u32,
    penumbra_floor: bool,
    tracer_epoch: u32,
    target_layer: u32,
) -> [u8; 32] {
    let context = LayerKeyContext::new(
        atlas,
        geometry,
        lightmap_density,
        area_sample_count,
        penumbra_floor,
        tracer_epoch,
    );
    LayerKeyContext::layer_hash(
        &context.light_prefix(light, false, primitives, geometry),
        target_layer,
    )
}

/// The partition entry key the stage writes for an unflagged `light` on
/// `target_layer`, or `None` when its range reaches no chart there (the
/// stage then writes no entry).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn test_partition_key(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    lightmap_density: f32,
    area_sample_count: u32,
    penumbra_floor: bool,
    target_layer: u32,
) -> Option<CacheKey> {
    let context = LayerKeyContext::new(
        atlas,
        geometry,
        lightmap_density,
        area_sample_count,
        penumbra_floor,
        crate::ray_traversal::TRACER_EPOCH,
    );
    context
        .light_keys(light, light, false, primitives, geometry)
        .partitions[target_layer as usize]
        .as_ref()
        .map(PartitionKey::cache_key)
}

/// The atlas-layer partition the stage would fold for an unflagged `light`
/// on `target_layer`, read back from `cache` and remapped as the stage
/// remaps it: empty where the light reaches no chart, `None` when the
/// entry is missing or does not decode. Either embedded-emitter flag's
/// entry serves.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn test_stored_layer(
    cache: &crate::cache::StageCache,
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    lightmap_density: f32,
    area_sample_count: u32,
    penumbra_floor: bool,
    target_layer: u32,
) -> Option<super::LightmapLayer> {
    let context = LayerKeyContext::new(
        atlas,
        geometry,
        lightmap_density,
        area_sample_count,
        penumbra_floor,
        crate::ray_traversal::TRACER_EPOCH,
    );
    // The stage keys a light under its embedded-emitter flag, which this
    // helper does not test: take whichever flag's entry the stage wrote.
    let mut found = None;
    for embedded in [false, true] {
        let keys = context.light_keys(light, light, embedded, primitives, geometry);
        let Some(partition) = keys.partitions[target_layer as usize].clone() else {
            return Some(super::assemble_layer(
                light,
                atlas,
                target_layer,
                std::iter::empty(),
            ));
        };
        if let Some(bytes) = cache.get(&partition.cache_key()) {
            found = Some((partition, bytes));
            break;
        }
    }
    let (partition, bytes) = found?;
    let stored = super::decode_partition(&bytes)?;
    Some(super::assemble_layer(
        light,
        atlas,
        target_layer,
        stored
            .iter()
            .zip(&partition.charts)
            .map(|(chart, &face)| (face as usize, chart.records.texels.as_slice())),
    ))
}
