//! Reflection-probe capture stage (PRL id 54): place authored and derived
//! probes over up-facing fluid faces and, behind `--glossy-reflections`,
//! glossy world faces of every facing; capture each probe's static world
//! into an octahedral colour tile and a distance tile.
//! See: context/lib/resource_management.md §5 · build_pipeline.md §Compiler pipeline, §Build Cache

mod animated_direct;
mod authored;
mod box_fit;
mod capture;
mod capture_bounds;
mod capture_brushes;
mod capture_exclusion;
mod capture_fill;
mod capture_point;
mod capture_visibility;
mod delta_sample;
mod derived;
mod emissive_factor;
mod exclusion;
mod exclusion_underside;
mod facing;
mod fit_frame;
mod front_side;
mod glossy_census;
mod glossy_materials;
mod glossy_placement;
mod hit;
mod lightmap_sample;
pub(crate) mod placement;
mod placement_log;
mod placement_memo;
mod plane_basis;
mod prefilter;
mod prefilter_blocks;
mod probe_cache;
mod probe_capture;
mod probe_log;
mod probe_reach;
mod probe_records;
mod reference;
mod roster;
mod sdf_lights;
mod self_transparency;
mod sh_sample;
mod shading;
mod share;
pub(crate) mod tile;
mod world_reflectors;

#[cfg(test)]
mod area_glow_capture_tests;
#[cfg(test)]
mod box_fit_tests;
#[cfg(test)]
mod capture_exclusion_held_tests;
#[cfg(test)]
mod capture_exclusion_oracle_tests;
#[cfg(test)]
mod capture_exclusion_test_fixtures;
#[cfg(test)]
mod capture_exclusion_tests;
#[cfg(test)]
mod capture_fill_tests;
#[cfg(test)]
mod capture_tests;
#[cfg(test)]
mod distance_tests;
#[cfg(test)]
mod exclusion_glossy_stage_tests;
#[cfg(test)]
mod exclusion_glossy_tests;
#[cfg(test)]
mod exclusion_stage_tests;
#[cfg(test)]
mod exclusion_tests;
#[cfg(test)]
mod glossy_census_prl_tests;
#[cfg(test)]
mod glossy_census_tests;
#[cfg(test)]
mod glossy_facing_tests;
#[cfg(test)]
mod glossy_placement_tests;
#[cfg(test)]
mod placement_cap_tests;
#[cfg(test)]
mod placement_memo_tests;
#[cfg(test)]
pub(crate) mod placement_test_fixtures;
#[cfg(test)]
mod placement_tests;
#[cfg(test)]
mod probe_cache_test_fixtures;
#[cfg(test)]
mod probe_cache_tests;
#[cfg(test)]
mod probe_cap_warm_tests;
#[cfg(test)]
mod probe_identity_tests;
#[cfg(test)]
mod probe_invalidation_tests;
#[cfg(test)]
mod probe_reach_heavy_tests;
#[cfg(test)]
mod probe_scale_heavy_tests;
#[cfg(test)]
mod probe_reach_test_fixtures;
#[cfg(test)]
mod probe_reach_tests;
#[cfg(test)]
mod probe_records_test_fixtures;
#[cfg(test)]
mod probe_records_tests;
#[cfg(test)]
mod progress_tests;
#[cfg(test)]
mod reflection_probes_test_fixtures;
#[cfg(test)]
mod section_tap;
#[cfg(test)]
mod probe_window_tests;
#[cfg(test)]
mod stable_tie_tests;
#[cfg(test)]
mod tile_size_tests;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use bvh::bvh::Bvh;
use postretro_level_format::alpha_lights::AlphaLightsSection;
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::area_glow::AreaGlowSection;
use postretro_level_format::chunk_light_list::ChunkLightListSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::emissive::{EmissiveTexture, EmissiveVolumeRecord};
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
#[cfg(test)]
use postretro_level_format::reflection_probes::MAX_REFLECTION_PROBES;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, ReflectionProbesSection,
    reflection_probe_colour_chain_bytes, reflection_probe_distance_tile_bytes,
};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::StageCache;
use crate::digest::{Digested, GeometryDigests, GeometryState};
use crate::geometry::GeometryResult;
use crate::map_data::{BrushVolume, MapReflectionVolume, ReflectionCapture};
use crate::partition::BspTree;
use crate::reporter::UnitKind;

use box_fit::WorldBounds;
use capture_brushes::{BrushFaces, CaptureBrushes};
use capture_exclusion::ProbeExclusion;
use capture_point::PointClassifier;
use capture_visibility::warn_hidden_reflectors;
use exclusion::{ExclusionConstants, ExclusionScene, classify_probes_within_boxes};
pub(crate) use hit::SceneTracer;
#[cfg(test)]
use placement::fluid_bindings;
use placement::{PlacedProbe, PlacementScene, place_probes, up_facing_faces};
#[cfg(test)]
use placement_log::PlacementLog;
pub(crate) use placement_memo::MemoUse;
use placement_memo::{place_or_replay, placement_key, placement_prefix};
use prefilter::colour_mip_count;
use probe_cache::{DerivedScene, IdentityScene, ProbeCache, entry_bytes};
#[cfg(test)]
use probe_capture::capture_section;
use probe_capture::{CapturedSection, capture_probes, capture_units};
pub(crate) use probe_capture::CapturePhaseTimes;
pub(crate) use tile::ProbeTile;
use probe_log::{log_phase_times, log_probes};
pub(crate) use probe_reach::{CaptureReach, ReachReport};
#[cfg(test)]
pub(crate) use probe_reach::{TexelNotes, file_texel_notes, take_texel_notes};
#[cfg(test)]
pub(crate) use section_tap::tap_section;
use probe_records::{CurrentGeometry, PartTally, RecordAdmission, WorkCounts, log_cache_line};
use roster::{check_roster, references};
use self_transparency::transparent_faces;
use shading::CaptureScene;
use share::log_negative_references;

/// Cache stage identity of every probe's entry and summary.
const STAGE_ID: &str = "reflection_probes";
/// Bump when capture shading, sampling or a probe part's layout changes.
/// Placement enters each probe's key as its output, so a placement change
/// re-keys by itself.
/// 3: animated direct and indirect at reference, sdf lights, light share.
/// 4: the distance tile (mean inverse L1 hit distance per texel).
/// 5, 6: unused; never reuse them, as their entries may sit in local caches.
/// 7: a finite hit never stores distance 0.
/// 8: shares over the upper hemisphere; derived box fit stops at the ceiling;
/// ties within tolerance; SH clamped after the deltas, as the runtime does;
/// the emissive mip from its own texel footprint; a light with a negative
/// reference never stored.
/// 9: a wall past a column's first ceiling hit still tops it when farther
/// out (a sunken pool under an overhanging lip fits the room); the key
/// gains id 45's descriptor table.
/// 10: unreleased build of this feature; never reuse it, as its entries may
/// sit in local caches.
/// 11: capture exclusion: primary rays skip each probe's excluded brushes,
/// with fill and leak guard; the key gains the override table, the rule's
/// constants, each probe's excluded set with its hulls and contacts, and
/// each kept contact candidate's faces, planes and sides.
/// 12: an excluded hull's exit reads the neighbour the ray is inside first,
/// kept solid winning a tie, not the first excluded one in brush order.
/// 13: kept solid passed over at an exit for a nearer excluded neighbour
/// bounds every later read: past its depth the ray takes the leak guard.
/// 14: a probe with a depth tile (id 59) weighs by the tile's moments toward
/// the sample, as the runtime does; the key gains id 59.
/// 15: emissive strength is the baked id-60 value (`materials.toml`, else 1
/// with an `_e` map), not the texture-name prefix, times a member face's
/// emissive volume `max × colour`; the key gains each volume's factor and
/// faces.
/// 16: id 54 version 3: six lobes (−Y appended, zero for water), a colour
/// mip count (1), and a world binding list. Glossy placement added no
/// version: the key gained the gate, each probe's world faces and its
/// transparent faces, so no earlier entry can hit.
/// 17: capture exclusion crosses every excluded hull tied at a skipped hit
/// within τ, not only the one the tracer's triangle-order tie names.
/// 18: the key folds digests, taken once per build, for the geometry and
/// ids 22, 25, 27, 34, 52 and 59, not their serialised bytes.
/// 19: closest-hit, fill and excluded-hull ties break on stable identity
/// (triangle, face and brush), not index.
/// 20: one entry and one hit-face summary per probe, keyed on stable
/// identity and derived inputs, in place of the whole-section entry.
/// 21: primary-ray records; the identity key splits into a ray key and the
/// static triangle set, and the derived inputs gain face UVs, covering-side
/// projections and the shading constants.
/// 22: capture reach at `low`: the ray key folds effective reach, a clipped
/// probe keys on its reach box's triangles and its shadow scope's, and an
/// entry keeps its clip note.
const STAGE_VERSION: u32 = 22;

/// What the stage reads. Everything here enters its cache key.
pub(crate) struct ReflectionProbeInputs<'a> {
    /// The static world: movers and environment volumes are not in it.
    pub bvh: &'a Bvh<f32, 3>,
    pub primitives: &'a [BvhPrimitive],
    pub geometry: &'a GeometryResult,
    /// `geometry`'s digests, the stamped state the capture reads. Without
    /// them a build with a stage cache digests that state here, once a key
    /// reads it, so a map that asks for no probe never hashes it.
    pub geometry_digests: Option<&'a GeometryDigests>,
    /// Id 52, whose up-facing fluid faces bind the probes and whose fluid
    /// brushes drop a capture point inside them.
    pub environment_volumes: &'a Digested<'a, EnvironmentVolumesSection>,
    /// Authored boxes, in map entity order.
    pub reflection_volumes: &'a [MapReflectionVolume],
    /// The static world's brush hulls (`MapData::brush_volumes`) and each
    /// post-cut face's brush, index-aligned with `geometry`'s faces. They
    /// reach the capture only through a probe's excluded set, so they key it
    /// through that set.
    pub brush_volumes: &'a [BrushVolume],
    pub face_brushes: &'a [Option<u32>],
    /// Each brush's resolved capture override, index-aligned with
    /// `brush_volumes` (`MapData::brush_capture_override`).
    pub capture_override: &'a [ReflectionCapture],
    /// The compiler BSP and its exterior leaves: a capture point in a solid
    /// leaf is in solid, one in an exterior leaf is outside the hull.
    pub tree: &'a BspTree,
    pub exterior_leaves: &'a HashSet<usize>,
    /// Id 22 as encoded: the capture decodes the texels it reads.
    pub lightmap: &'a Digested<'a, LightmapSection>,
    /// The packed pre-BC6H base SH volume id 34 encodes. Warm SH differs from
    /// cold, so the key hashes this output, not the SH bake's inputs. Its
    /// animation descriptors are the runtime's, by roster index.
    pub sh_volume: &'a Digested<'a, OctahedralShVolumeSection>,
    /// Id 59 as the level ships it: the probes that weigh by per-direction
    /// depth moments, and their tiles.
    pub depth_tiles: &'a Digested<'a, ProbeDepthTilesSection>,
    /// Id 27 as the level ships it: each animated light's bounce.
    pub delta_sh: &'a Digested<'a, Option<DeltaShVolumesSection>>,
    /// Id 25 as the level ships it: each animated light's direct.
    pub animated_weight_maps: &'a Digested<'a, Option<AnimatedLightWeightMapsSection>>,
    /// Id 45 as the level ships it. The capture reads none of it; the roster
    /// check refuses a descriptor table that is not the identity, as the
    /// loader does, so only that table enters the key.
    pub animated_direct_sh: Option<&'a AnimatedDirectShDeltaVolumesSection>,
    /// Id 18: the runtime's lights, whose non-dynamic records are the spec
    /// lights the forward sdf loop shades.
    pub alpha_lights: &'a AlphaLightsSection,
    /// Id 23: the chunk windows the sdf selection reads.
    pub chunk_light_list: &'a ChunkLightListSection,
    /// Texture name → `.prm` key, from the TextureMips stage.
    pub texture_keys: &'a HashMap<String, [u8; 32]>,
    /// Id 60's per-texture records, index-aligned with the texture names:
    /// the strength the runtime material uniform also packs.
    pub emissive_textures: &'a [EmissiveTexture],
    /// Id 60's volume records: a member face shades at its volume's
    /// no-script reference state, `max × colour`.
    pub emissive_volumes: &'a [EmissiveVolumeRecord],
    /// Id 62, when the map has an area light: each area face shades at its
    /// light's glow, `_glow` keying this stage and no lighting bake.
    pub area_glow: Option<&'a AreaGlowSection>,
    pub prm_root: &'a Path,
    /// `prl-build --glossy-reflections`: glossy world faces take probes,
    /// derived or authored. Off, every map bakes as it did before glossy
    /// placement, its glossy materials included.
    pub glossy_reflections: bool,
    /// The most probes placement keeps: `MAX_REFLECTION_PROBES`, which the
    /// id-54 format and the runtime's texture array bound; tests lower it.
    pub probe_cap: usize,
    /// `prl-build --reflection-probe-tile`: the tile edge every probe
    /// captures at, which the section header carries.
    pub tile: ProbeTile,
    /// `--reflection-probe-reach` under the bake mode: how far each probe's
    /// primary rays read. Full at `high` and `--release`.
    pub reach: CaptureReach,
    /// Whether capture rows keep a note per texel for a test to read back.
    #[cfg(test)]
    pub texel_notes: bool,
}

/// The bindings placement gives `environment` over a compiled static world,
/// as the stage places them: for tests comparing two face sets of one level.
#[cfg(test)]
pub(crate) fn placed_bindings(
    environment: &EnvironmentVolumesSection,
    authored: &[MapReflectionVolume],
    world: &crate::fixture_pipeline::FixturePipeline,
) -> Vec<postretro_level_format::reflection_probes::ReflectionProbeFluidBinding> {
    let bounds =
        WorldBounds::from_positions(world.geometry.geometry.vertices.iter().map(|v| &v.position))
            .expect("the level has static world");
    let tracer = SceneTracer::new(&world.bvh, &world.primitives, &world.geometry);
    let classifier =
        PointClassifier::new(&world.full_tree, &world.full_exterior_leaves, environment);
    let control = BakeControl::unrestricted();
    let probes = place_probes(
        environment,
        authored,
        &[],
        &PlacementScene {
            tracer: &tracer,
            bounds: &bounds,
            classifier: &classifier,
            governor: control.governor(),
            log: &PlacementLog::default(),
        },
        MAX_REFLECTION_PROBES,
    )
    .expect("placement keeps within the cap");
    fluid_bindings(&probes)
}

/// What one run of the stage produced and how its caches served it.
#[derive(Debug, Default)]
pub(crate) struct ReflectionProbeOutcome {
    /// Id 54, or `None` when no probe is kept, so the section is omitted.
    pub(crate) section: Option<ReflectionProbesSection>,
    /// The placement memo: hit on a no-op or a light-only edit. Read by tests
    /// only.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) placement: MemoUse,
    /// The per-probe cache taken as one: a hit when every probe was served
    /// from its entry, a miss when any was captured. Read by tests only.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) capture: MemoUse,
    /// Where a fresh capture's time went; zero when nothing was captured.
    pub(crate) phase_times: CapturePhaseTimes,
    /// What each probe's capture clipped: the Build Summary's reach block.
    pub(crate) reach: ReachReport,
    /// Each probe's effective reach and texel notes, when kept.
    #[cfg(test)]
    pub(crate) texel_notes: TexelNotes,
    /// Primary rays a fresh capture traced; zero when nothing was captured.
    #[cfg(test)]
    pub(crate) primary_rays: u64,
    /// Probes served from their entries.
    #[cfg(test)]
    pub(crate) probes_hit: usize,
    /// Per probe, in placement order, whether its entry served it.
    #[cfg(test)]
    pub(crate) served: Vec<bool>,
    /// Probes captured whole.
    #[cfg(test)]
    pub(crate) captured_whole: usize,
    /// Per probe, in placement order, what its capture cost.
    #[cfg(test)]
    pub(crate) work: Vec<probe_records::ProbeWork>,
    /// Per probe, in placement order, the primary rays traced again from
    /// its records, by index in capture order.
    #[cfg(test)]
    pub(crate) retraced: Vec<Vec<u32>>,
    /// Probes whose records were priced off.
    #[cfg(test)]
    pub(crate) priced_off: usize,
    /// Key and derive operations: identity keys, then each summary face,
    /// lattice probe, delta cell and sdf window derived.
    #[cfg(test)]
    pub(crate) key_work: u64,
}

/// Id 54 for the level, from the cache when its key hits.
pub(crate) fn bake_or_load_reflection_probes(
    inputs: &ReflectionProbeInputs<'_>,
    stage_cache: Option<&StageCache>,
    control: &BakeControl,
) -> anyhow::Result<ReflectionProbeOutcome> {
    bake_or_load_with(
        inputs,
        stage_cache,
        control,
        &ExclusionConstants::PRODUCTION,
        classify_probes_within_boxes,
        Reflectors::SelfTransparent,
    )
}

/// The stage with the rule under `constants`, for tests perturbing them.
#[cfg(test)]
pub(crate) fn bake_or_load_under(
    inputs: &ReflectionProbeInputs<'_>,
    stage_cache: Option<&StageCache>,
    control: &BakeControl,
    constants: &ExclusionConstants,
) -> anyhow::Result<ReflectionProbeOutcome> {
    bake_or_load_with(
        inputs,
        stage_cache,
        control,
        constants,
        classify_probes_within_boxes,
        Reflectors::SelfTransparent,
    )
}

/// The stage with every probe's excluded set forced empty: the unfiltered
/// capture, for tests comparing against it.
#[cfg(test)]
pub(crate) fn bake_or_load_unfiltered(
    inputs: &ReflectionProbeInputs<'_>,
    stage_cache: Option<&StageCache>,
    control: &BakeControl,
) -> anyhow::Result<ReflectionProbeOutcome> {
    bake_or_load_with(
        inputs,
        stage_cache,
        control,
        &ExclusionConstants::PRODUCTION,
        |_, probes, _| vec![Vec::new(); probes.len()],
        Reflectors::SelfTransparent,
    )
}

/// The stage with glossy probes' primary rays under `reflectors`: tests
/// compare the self-transparent capture with the self-occluded ones it
/// exists to avoid.
#[cfg(test)]
pub(crate) fn bake_or_load_with_reflectors(
    inputs: &ReflectionProbeInputs<'_>,
    reflectors: Reflectors,
) -> anyhow::Result<ReflectionProbeOutcome> {
    bake_or_load_with(
        inputs,
        None,
        &BakeControl::unrestricted(),
        &ExclusionConstants::PRODUCTION,
        classify_probes_within_boxes,
        reflectors,
    )
}

/// What a glossy probe's primary rays pass through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reflectors {
    /// Every face in its reflector plane, bound or not: production.
    SelfTransparent,
    /// Nothing: its own floor is in its capture.
    #[cfg(test)]
    Opaque,
    /// Its bound faces alone: a coplanar matte face stays in its capture.
    #[cfg(test)]
    BoundOnly,
}

/// The stage, each placed probe's excluded set from `classify` under
/// `constants`, the instance the key hashes.
fn bake_or_load_with(
    inputs: &ReflectionProbeInputs<'_>,
    stage_cache: Option<&StageCache>,
    control: &BakeControl,
    constants: &ExclusionConstants,
    classify: impl FnOnce(&ExclusionScene<'_>, &[PlacedProbe], &ExclusionConstants) -> Vec<Vec<u32>>,
    reflectors: Reflectors,
) -> anyhow::Result<ReflectionProbeOutcome> {
    // Under the gate alone: without it no sidecar is read and no census logs.
    let world_faces = glossy_placement::glossy_world_faces(inputs, control.governor());
    if inputs.reflection_volumes.is_empty()
        && up_facing_faces(inputs.environment_volumes).is_empty()
        && world_faces.is_empty()
    {
        // Nothing asks for a probe: no unit of work.
        control.publish_total(0);
        return Ok(ReflectionProbeOutcome::default());
    }
    let Some(bounds) = WorldBounds::from_positions(
        inputs
            .geometry
            .geometry
            .vertices
            .iter()
            .map(|v| &v.position),
    ) else {
        log::warn!("[ReflectionProbes] the level has no static world to reflect; no probes");
        control.publish_total(0);
        return Ok(ReflectionProbeOutcome::default());
    };
    let tracer = SceneTracer::new(inputs.bvh, inputs.primitives, inputs.geometry);
    // Placement's memo keys on what placement reads, so a no-op or
    // light-only edit places nothing and replays its drop warnings. Only a
    // build with a cache hashes the geometry placement reads.
    let classifier = PointClassifier::new(
        inputs.tree,
        inputs.exterior_leaves,
        inputs.environment_volumes,
    );
    let stamped;
    let keyed_inputs;
    let inputs = match (stage_cache, inputs.geometry_digests) {
        (Some(_), None) => {
            stamped = GeometryDigests::of(inputs.geometry, GeometryState::Stamped)?;
            keyed_inputs = ReflectionProbeInputs {
                geometry_digests: Some(&stamped),
                ..*inputs
            };
            &keyed_inputs
        }
        _ => inputs,
    };
    let placement_memo = stage_cache
        .map(|cache| {
            let key = placement_key(
                &placement_prefix(inputs)?,
                inputs.reflection_volumes,
                &world_faces,
                inputs.tree,
                inputs.exterior_leaves,
                inputs.probe_cap,
            );
            anyhow::Ok((cache, key))
        })
        .transpose()?;
    let (probes, placement) = place_or_replay(
        placement_memo.as_ref().map(|(cache, key)| (*cache, key)),
        |log| {
            place_probes(
                inputs.environment_volumes,
                inputs.reflection_volumes,
                &world_faces,
                &PlacementScene {
                    tracer: &tracer,
                    bounds: &bounds,
                    classifier: &classifier,
                    governor: control.governor(),
                    log,
                },
                inputs.probe_cap,
            )
        },
    )?;
    // One unit for placement, then each probe's capture rows and prefilter,
    // cached or fresh.
    control.publish_total(1 + capture_units(probes.len(), inputs.tile));
    control.advance(
        if placement == MemoUse::Hit {
            UnitKind::Cached
        } else {
            UnitKind::Fresh
        },
        1,
    );
    if probes.is_empty() {
        return Ok(ReflectionProbeOutcome {
            placement,
            ..ReflectionProbeOutcome::default()
        });
    }

    // References are a cheap function of the descriptors; every build logs
    // the lights no probe stores and checks the roster, as a cold one does.
    let references = references(&inputs.sh_volume.animation_descriptors);
    log_negative_references(&references);
    check_roster(inputs, references.len())?;

    // Classification follows placement and the cap, which never see it, and
    // runs on every build: each probe's excluded set keys its capture.
    anyhow::ensure!(
        inputs.capture_override.len() == inputs.brush_volumes.len()
            && inputs.face_brushes.len() == inputs.geometry.face_index_ranges.len(),
        "{} capture override(s) for {} brush(es), {} face brush(es) for {} face(s)",
        inputs.capture_override.len(),
        inputs.brush_volumes.len(),
        inputs.face_brushes.len(),
        inputs.geometry.face_index_ranges.len(),
    );
    let excluded = classify(
        &ExclusionScene {
            brush_volumes: inputs.brush_volumes,
            capture_override: inputs.capture_override,
            face_brush: inputs.face_brushes,
            geometry: inputs.geometry,
            environment_volumes: inputs.environment_volumes,
            world_faces: &world_faces,
        },
        &probes,
        constants,
    );
    anyhow::ensure!(
        excluded.len() == probes.len(),
        "{} excluded set(s) for {} probe(s)",
        excluded.len(),
        probes.len()
    );
    let brush_faces = BrushFaces::new(inputs.face_brushes, inputs.brush_volumes.len());
    let brush_ids = crate::brush_identity::StableBrushId::of_all(inputs.brush_volumes);
    let brushes = CaptureBrushes {
        volumes: inputs.brush_volumes,
        face_brushes: inputs.face_brushes,
        faces: &brush_faces,
        ids: &brush_ids,
    };
    let transparent = match reflectors {
        Reflectors::SelfTransparent => transparent_faces(inputs.geometry, &probes, &world_faces),
        #[cfg(test)]
        Reflectors::Opaque => vec![Vec::new(); probes.len()],
        #[cfg(test)]
        Reflectors::BoundOnly => probes.iter().map(|p| p.world_faces.clone()).collect(),
    };
    let max_distance = bounds.diagonal() as f32 + 1.0;
    let exclusions: Vec<ProbeExclusion<'_>> = probes
        .iter()
        .zip(&excluded)
        .zip(transparent)
        .map(|((probe, set), faces)| {
            ProbeExclusion::new(&tracer, brushes, set, probe)
                .with_transparent_faces(&tracer, faces)
                .with_reach(inputs.reach.effective(probe, max_distance))
        })
        .collect();
    for (index, exclusion) in exclusions.iter().enumerate() {
        log::info!(
            "[ReflectionProbes] probe {index}: {} brush(es) excluded from its capture",
            exclusion.excluded().len()
        );
    }

    let scene = CaptureScene::of_stage(inputs, tracer, brushes, &references, max_distance)?;
    let mip_count = colour_mip_count(&probes, inputs.tile);
    // Each probe's keys, summary, derived inputs and records are read only
    // by a build with a cache: `--release` and `--no-cache` touch no probe
    // part. Records are priced against the probe budget before any ray.
    let probe_cache = stage_cache.map(|cache| {
        let current = CurrentGeometry::of(inputs.geometry);
        let tile_bytes = reflection_probe_colour_chain_bytes(
            IRRADIANCE_FORMAT_BC6H,
            inputs.tile.dimension(),
            mip_count,
        )
        .unwrap_or(0)
            + reflection_probe_distance_tile_bytes(
                REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
                inputs.tile.dimension(),
            )
            .unwrap_or(0);
        let admission = RecordAdmission::of(
            cache.probe_budget(),
            probes.len(),
            inputs.tile.interior(),
            entry_bytes(tile_bytes) as u64,
            current.triangles(),
        );
        admission.warn();
        ProbeCache::new(
            cache,
            IdentityScene::new(
                inputs.geometry,
                brushes,
                constants,
                inputs.glossy_reflections,
                inputs.tile,
                crate::ray_traversal::TRACER_EPOCH,
            ),
            DerivedScene::new(
                &scene,
                inputs.texture_keys,
                inputs.emissive_textures,
                &references,
            ),
            inputs.tile,
            mip_count,
            current,
            admission,
        )
    });
    let tally_before = stage_cache.map(PartTally::of);
    let captured = capture_probes(
        &scene,
        &probes,
        &exclusions,
        &references,
        probe_cache.as_ref(),
        mip_count,
        control,
    )?;
    let CapturedSection {
        section,
        reports,
        times: phase_times,
        work,
        ..
    } = &captured;
    let counts = WorkCounts::of(work);
    if counts.hit < probes.len() {
        log_phase_times(phase_times);
    }
    if let (Some(cache), Some(before)) = (stage_cache, tally_before) {
        log_cache_line(&counts, probes.len(), &PartTally::of(cache).since(before));
    }
    log_probes(section, reports);
    warn_hidden_reflectors(section, &probes, inputs.environment_volumes, &world_faces);
    let reach = ReachReport::new(inputs.reach, &probes, &exclusions, &captured.clips);
    reach.log();
    Ok(ReflectionProbeOutcome {
        #[cfg(test)]
        primary_rays: captured.primary_rays,
        #[cfg(test)]
        probes_hit: counts.hit,
        #[cfg(test)]
        served: captured
            .work
            .iter()
            .map(|work| {
                matches!(
                    work,
                    probe_records::ProbeWork::Hit | probe_records::ProbeWork::HitJudged
                )
            })
            .collect(),
        #[cfg(test)]
        captured_whole: counts.whole,
        #[cfg(test)]
        work: captured.work.clone(),
        #[cfg(test)]
        retraced: captured.retraced.clone(),
        #[cfg(test)]
        priced_off: probe_cache.as_ref().map_or(0, |cache| cache.admission.priced_off()),
        #[cfg(test)]
        key_work: probe_cache.as_ref().map_or(0, ProbeCache::key_work),
        section: Some(captured.section),
        placement,
        capture: match stage_cache {
            None => MemoUse::Uncached,
            Some(_) if counts.hit == probes.len() => MemoUse::Hit,
            Some(_) => MemoUse::Miss,
        },
        phase_times: captured.times,
        reach,
        #[cfg(test)]
        texel_notes: TexelNotes {
            reach: exclusions.iter().map(ProbeExclusion::reach).collect(),
            notes: captured.notes,
        },
    })
}
