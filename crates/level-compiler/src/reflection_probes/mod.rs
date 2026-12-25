//! Reflection-probe capture stage (PRL id 54): place authored and derived
//! probes over up-facing fluid faces and, unless `--no-glossy-reflections`
//! opts out, glossy world faces of every facing; capture each probe's static world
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
mod cell_fit;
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
mod pool_report;
mod prefilter;
mod prefilter_blocks;
mod probe_cache;
mod probe_capture;
mod probe_log;
mod probe_records;
mod reference;
mod roster;
mod sdf_lights;
mod section_assembly;
mod self_transparency;
mod sh_sample;
mod shading;
mod share;
mod stage;
mod stage_inputs;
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
mod facing_order_tests;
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
mod probe_fidelity_tests;
#[cfg(test)]
mod probe_fit_pipeline_tests;
#[cfg(test)]
mod probe_identity_tests;
#[cfg(test)]
mod probe_invalidation_tests;
#[cfg(test)]
mod probe_records_test_fixtures;
#[cfg(test)]
mod probe_records_tests;
#[cfg(test)]
mod probe_scale_heavy_tests;
#[cfg(test)]
mod probe_window_tests;
#[cfg(test)]
mod progress_tests;
#[cfg(test)]
mod reflection_probes_test_fixtures;
#[cfg(test)]
mod section_tap;
#[cfg(test)]
mod stable_tie_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tile_size_tests;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use bvh::bvh::Bvh;
use postretro_level_format::alpha_lights::AlphaLightsSection;
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::area_glow::AreaGlowSection;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::chunk_light_list::ChunkLightListSection;
use postretro_level_format::cluster_directory::CanonicalCellPartition;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::emissive::{EmissiveTexture, EmissiveVolumeRecord};
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
#[cfg(test)]
use postretro_level_format::reflection_probes::LEVEL_PROBE_CAP;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, ReflectionProbesSection,
    reflection_probe_colour_chain_bytes, reflection_probe_distance_tile_bytes,
};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_level_format::surface_class::SurfaceClassSection;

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
pub(crate) use cell_fit::ClassCeilings;
#[cfg(test)]
pub(crate) use cell_fit::census_tap::{CensusWorld, file_fit_census_world};
use cell_fit::{CellFitScene, section_fit};
use exclusion::{ExclusionConstants, ExclusionScene, classify_probes_within_boxes};
pub(crate) use hit::SceneTracer;
#[cfg(test)]
use placement::fluid_bindings;
use placement::{PlacedProbe, PlacementScene, ProbeLimit, place_probes, up_facing_faces};
#[cfg(test)]
use placement_log::PlacementLog;
pub(crate) use placement_memo::MemoUse;
use placement_memo::{place_or_replay, placement_key, placement_prefix};
pub(crate) use pool_report::ProbePoolReport;
use prefilter::colour_mip_count;
use probe_cache::{DerivedScene, IdentityScene, ProbeCache, entry_bytes};
pub(crate) use probe_capture::CapturePhaseTimes;
#[cfg(test)]
use probe_capture::capture_section;
use probe_capture::{CapturedSection, capture_probes, capture_units};
use probe_log::{log_phase_times, log_probes};
use probe_records::{CurrentGeometry, PartTally, RecordAdmission, WorkCounts, log_cache_line};
use roster::{check_roster, references};
#[cfg(test)]
pub(crate) use section_tap::tap_section;
use self_transparency::transparent_faces;
use shading::CaptureScene;
use share::log_negative_references;
pub(crate) use stage::bake_or_load_reflection_probes;
#[cfg(test)]
pub(crate) use stage::{
    ReflectionProbeOutcome, Reflectors, bake_or_load_under, bake_or_load_unfiltered,
    bake_or_load_with_reflectors, placed_bindings,
};
pub(crate) use stage_inputs::{ProbeFitInputs, ReflectionProbeInputs};
pub(crate) use tile::ProbeTile;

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
/// 22: capture reach at `low`, since retired; never reuse it, as its
/// entries may sit in local caches.
/// 23: capture reach retired: every probe keys on the whole static
/// triangle set at every fidelity, and an entry drops its clip note.
/// 24: id 54 version 4: each probe carries the colour mips its classes read
/// (mip 0 alone for a water-only probe on a glossy level), and the section
/// slices them into water and world-face classes, the world class's distance
/// tile resampled to its halved edge.
/// 25: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
const STAGE_VERSION: u32 = 25;
