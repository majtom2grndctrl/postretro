// Runtime LevelWorld data model, shared by slim visibility-only worlds and full PRL loads.
// See: context/lib/build_pipeline.md §PRL Compilation

use std::error::Error as StdError;
use std::fmt;

use glam::Vec3;
#[cfg(feature = "load-prl")]
use postretro_level_format as prl_format;
#[cfg(feature = "load-prl")]
use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::AnimatedBillboardDirectScatterDeltaVolumesSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::area_glow::AreaGlowSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::assemblies::AssembliesSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::billboard_direct_scatter_volume::BillboardDirectScatterVolumeSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::blocking_volumes::BlockingVolumeRecord;
#[cfg(feature = "load-prl")]
use postretro_level_format::cell_draw_index::CellDrawIndexSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::cell_residency_set::CellResidencySetSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::chunk_light_list::ChunkLightListSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::cluster_directory::{ClusterDirectoryError, ClusterDirectorySection};
#[cfg(feature = "load-prl")]
use postretro_level_format::cluster_sh_payloads::ClusterShPayloadsError;
#[cfg(feature = "load-prl")]
use postretro_level_format::data_script::DataScriptSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::emissive::EmissiveSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::fog_volumes::FogVolumeRecord;
#[cfg(feature = "load-prl")]
use postretro_level_format::geometry::Vertex as PrlVertex;
#[cfg(feature = "load-prl")]
use postretro_level_format::ghost_links::GhostLinksSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::kinematic_geometry::{
    KinematicMoverRecord, KinematicPathNode, MemberLight,
};
#[cfg(feature = "load-prl")]
use postretro_level_format::lightmap::LightmapBlockIndex;
#[cfg(feature = "load-prl")]
use postretro_level_format::map_entity::MapEntityRecord;
#[cfg(feature = "load-prl")]
use postretro_level_format::mover_probe_channel::{
    MoverProbeChannelError, MoverProbeChannelSection,
};
#[cfg(feature = "load-prl")]
use postretro_level_format::navmesh::NavMeshSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::reflection_probes::ReflectionProbesSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::sdf_atlas::SdfAtlasSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::seam_windows::SeamWindowsSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::seams::SeamsSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::shadowmask_atlas::{ShadowmaskBlockIndex, SpecOwnerVertex};
#[cfg(feature = "load-prl")]
use postretro_level_format::sky::SkySection;
#[cfg(feature = "load-prl")]
use postretro_level_format::surface_class::SurfaceClassSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::teleporters::TeleportersSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
#[cfg(feature = "load-prl")]
use postretro_level_format::trigger_volumes::TriggerVolumeRecord;
#[cfg(feature = "load-prl")]
use thiserror::Error;

#[cfg(feature = "load-prl")]
use crate::prl_lighting::LoadedLighting;
#[cfg(feature = "load-prl")]
use crate::prl_lightmap::GpuLightingPayloads;
#[cfg(feature = "load-prl")]
use crate::sh_stream::ShStorage;
#[cfg(feature = "load-prl")]
use crate::{lightmap_stream::LightmapStorage, prl_file::PrlReadCounters};
#[cfg(feature = "load-prl")]
use postretro_render_data::geometry::{BvhTree, WorldVertex};
#[cfg(feature = "load-prl")]
use postretro_render_data::influence::LightInfluence;
#[cfg(feature = "load-prl")]
use postretro_render_data::material::Material;

/// Stable runtime cell identifier: an index into the Cells section. One cell
/// can group several compiler BSP leaves.
pub type CellId = usize;

/// One canonical, unordered coupled cell pair with baked graded details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoupledCellPair {
    pub cell_a: CellId,
    pub cell_b: CellId,
    pub distance: u32,
    pub aperture: u32,
}

/// Consumer-neutral cell-to-cell coupling result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CouplingTuple {
    pub perceivable: bool,
    pub distance: Option<u32>,
    pub aperture: Option<u32>,
}

/// Loaded static portal-graph coupling data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellVisibility {
    component_ids: Vec<u32>,
    coupled_pairs: Vec<CoupledCellPair>,
}

impl CellVisibility {
    #[cfg_attr(not(feature = "load-prl"), allow(dead_code))]
    pub(crate) fn new(component_ids: Vec<u32>, coupled_pairs: Vec<CoupledCellPair>) -> Self {
        Self {
            component_ids,
            coupled_pairs,
        }
    }

    /// One conservative portal-reachability component ID per cell.
    pub fn component_ids(&self) -> &[u32] {
        &self.component_ids
    }

    /// Canonically sorted coupled off-diagonal pairs with graded detail.
    pub fn coupled_pairs(&self) -> std::slice::Iter<'_, CoupledCellPair> {
        self.coupled_pairs.iter()
    }

    pub(crate) fn perceivable(&self, a: CellId, b: CellId) -> bool {
        self.component_ids.get(a) == self.component_ids.get(b)
    }

    pub(crate) fn coupled_pair(&self, a: CellId, b: CellId) -> Option<CoupledCellPair> {
        if a == b {
            return None;
        }
        let (cell_a, cell_b) = (a.min(b), a.max(b));
        self.coupled_pairs
            .binary_search_by_key(&(cell_a, cell_b), |pair| (pair.cell_a, pair.cell_b))
            .ok()
            .map(|index| self.coupled_pairs[index])
    }
}

#[cfg(feature = "load-prl")]
#[derive(Debug, Error)]
pub enum PrlLoadError {
    #[error("PRL file not found: {0}")]
    FileNotFound(String),
    #[error("failed to read PRL file: {0}")]
    IoError(#[from] std::io::Error),
    #[error("PRL format error: {0}")]
    FormatError(#[from] prl_format::FormatError),
    #[error(transparent)]
    ClusterDirectory(#[from] ClusterDirectoryError),
    #[error(transparent)]
    ClusterShPayloads(#[from] ClusterShPayloadsError),
    #[error(transparent)]
    MoverProbeChannel(#[from] MoverProbeChannelError),
    #[error("invalid POSTRETRO_SH_STREAMING mode `{value}` (expected off, sync-proof, or async)")]
    InvalidShStreamingMode { value: String },
    #[error(
        "PRL file is missing required {section} section (id {id}) — stale format; recompile with `prl-build`"
    )]
    StaleFormatMissingSection { section: &'static str, id: u32 },
    #[error(
        "PRL file contains modern Cells/CellLocator sections plus legacy runtime BSP section(s) {sections} — ambiguous stale format; recompile with `prl-build`"
    )]
    AmbiguousRuntimeBspSections { sections: String },
    #[error("{section} validation error: {message}")]
    SectionValidation {
        section: &'static str,
        message: String,
    },
    #[error(
        "AnimatedLightWeightMaps (id 25): {message} — recompile the .prl with the current `prl-build`"
    )]
    AnimatedAtlasLayout { message: String },
    /// The whole-load SH path (`POSTRETRO_SH_STREAMING=off`, or a PRL without
    /// id 50) needs every present SH section's body, and these omit theirs.
    #[error("{}", sh_bodies_omitted_message(.section_ids, *.streamable))]
    ShBodiesOmitted {
        /// Ids of the present sections whose body is omitted, in the order
        /// of [`postretro_level_format::sh_body::SH_BODY_SECTIONS`].
        section_ids: Vec<u32>,
        /// Whether the PRL carries id 50, so SH streaming could load it.
        streamable: bool,
    },
    #[error(
        "PRL file has no TextureCacheKeys section (section 32) — file is corrupt or was produced by a writer that omits the section; recompile with `prl-build`"
    )]
    NoTextureCacheKeys,
    #[error(
        "PRL file has no OctahedralShVolume section (section 34) — pre-migration SH volume maps are not supported; recompile with `prl-build`"
    )]
    NoOctahedralShVolume,
    #[error(
        "DeltaShVolumes affinity_factor {found} != engine AFFINITY_FACTOR {expected} — recompile the .prl with the current `prl-build`"
    )]
    DeltaShAffinityFactorMismatch { found: u8, expected: u8 },
    #[error(
        "DeltaShVolumes affinity_dims {found:?} != ceil(base ShVolume dims {base_dims:?} / {factor}) = {expected:?} — recompile the .prl with the current `prl-build`"
    )]
    DeltaShAffinityDimsMismatch {
        found: [u32; 3],
        base_dims: [u32; 3],
        factor: u32,
        expected: [u32; 3],
    },
    #[error(
        "DeltaShVolumes tile geometry {found_dimension}+border {found_border} does not match base OctahedralShVolume tile geometry {base_dimension}+border {base_border} — recompile the .prl with the current `prl-build`"
    )]
    DeltaShTileGeometryMismatch {
        found_dimension: u32,
        found_border: u32,
        base_dimension: u32,
        base_border: u32,
    },
    #[error(
        "PRL file has a DeltaShVolumes section (id 27) but no base OctahedralShVolume section (id 34) — the compose pass cannot derive affinity dims without the base grid; recompile with `prl-build`"
    )]
    DeltaShMissingBaseVolume,
    #[error(
        "DirectShDeltaVolumes affinity_factor {found} != engine AFFINITY_FACTOR {expected} — recompile the .prl with the current `prl-build`"
    )]
    DirectShDeltaAffinityFactorMismatch { found: u8, expected: u8 },
    #[error(
        "DirectShDeltaVolumes affinity_dims {found:?} != ceil(base DirectShVolume dims {base_dims:?} / {factor}) = {expected:?} — recompile the .prl with the current `prl-build`"
    )]
    DirectShDeltaAffinityDimsMismatch {
        found: [u32; 3],
        base_dims: [u32; 3],
        factor: u32,
        expected: [u32; 3],
    },
    #[error(
        "DirectShDeltaVolumes tile geometry {found_dimension}+border {found_border} does not match base DirectShVolume tile geometry {base_dimension}+border {base_border} — recompile the .prl with the current `prl-build`"
    )]
    DirectShDeltaTileGeometryMismatch {
        found_dimension: u32,
        found_border: u32,
        base_dimension: u32,
        base_border: u32,
    },
    #[error(
        "AnimatedDirectShDeltaVolumes valid_probe_masks[{cell}] {found:#018x} disagrees with OctahedralShVolume (id 34) validity {expected:#018x} — recompile the .prl with the current `prl-build`"
    )]
    AnimatedDirectShDeltaValidityMismatch {
        cell: usize,
        found: u64,
        expected: u64,
    },
}

#[cfg(feature = "load-prl")]
/// Section ids as `Name (id N)`, comma-separated, for messages that name them.
pub(crate) fn named_section_ids(section_ids: &[u32]) -> String {
    section_ids
        .iter()
        .map(|&id| match prl_format::SectionId::from_u32(id) {
            Some(section) => format!("{section:?} (id {id})"),
            None => format!("section {id}"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(feature = "load-prl")]
fn sh_bodies_omitted_message(section_ids: &[u32], streamable: bool) -> String {
    let sections = named_section_ids(section_ids);
    if streamable {
        format!(
            "PRL file omits the SH body of {sections}, which the whole-load SH path \
             (POSTRETRO_SH_STREAMING=off) needs — rebake with `prl-build --whole-load-sh` to load it \
             with `off`, or load it with SH streaming (POSTRETRO_SH_STREAMING unset, `async`, or `sync-proof`)"
        )
    } else {
        format!(
            "PRL file omits the SH body of {sections} but has no ClusterShPayloads section (id 50) \
             to stream SH from, so only a whole load could read it — rebake with \
             `prl-build --whole-load-sh`"
        )
    }
}

/// Face → index-range mapping lives on BVH leaves; `FaceMeta` carries only
/// the per-face attributes CPU code still needs (lighting baker, editor diagnostics).
#[cfg(feature = "load-prl")]
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct FaceMeta {
    /// Runtime cell id for this face. Field name preserved from the `Geometry` wire type
    /// (`GeometrySection` uses `leaf_index`); the value is a runtime cell id.
    pub leaf_index: u32,
    pub texture_index: Option<u32>,
    #[allow(dead_code)]
    pub texture_dimensions: (u32, u32), // defaults to (64, 64) for missing textures
    pub texture_name: String,
    pub material: Material,
}

#[derive(Debug, Clone)]
pub struct CellData {
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub face_start: u32,
    pub face_count: u32,
    pub portal_ref_start: u32,
    pub portal_ref_count: u32,
    pub is_solid: bool,
    pub is_exterior: bool,
    pub is_drawable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellLocatorChild {
    Node(usize),
    Cell(usize),
}

#[derive(Debug, Clone)]
pub struct CellLocatorNodeData {
    pub plane_normal: Vec3,
    pub plane_distance: f32,
    pub front: CellLocatorChild,
    pub back: CellLocatorChild,
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(any(feature = "dev-tools", test)), allow(dead_code))]
pub enum CellLocatorSide {
    Front,
    Back,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(any(feature = "dev-tools", test)), allow(dead_code))]
pub struct CellLocatorTraceStep {
    pub node_index: usize,
    pub signed_distance: f32,
    pub selected_side: CellLocatorSide,
    pub selected_child: CellLocatorChild,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(any(feature = "dev-tools", test)), allow(dead_code))]
pub struct CellLocatorTrace {
    pub root: CellLocatorChild,
    pub steps: Vec<CellLocatorTraceStep>,
    pub result_cell: usize,
}

#[derive(Debug, Clone)]
pub struct PortalData {
    pub polygon: Vec<Vec3>, // convex, world space
    pub front_cell: usize,
    pub back_cell: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelWorldValidationError {
    message: String,
}

impl LevelWorldValidationError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for LevelWorldValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl StdError for LevelWorldValidationError {}

/// Mirrors `postretro-level-compiler::map_data::LightType` at the wire boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightType {
    Point,
    Spot,
    Directional,
    /// Polygon area light. Its whole contribution is baked (lightmap, SH,
    /// scatter, mover channel); the runtime record is a placeholder that keeps
    /// the light's index in every light namespace. It is never dynamic, never
    /// promoted, never a shadowmask owner or chunk-list member, and adds no
    /// specular. `origin` is the polygons' area-weighted centroid and
    /// `falloff_range` the resolved reach.
    Area,
}

/// Mirrors `postretro-level-compiler::map_data::FalloffModel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FalloffModel {
    Linear,
    InverseDistance,
    InverseSquared,
}

/// How a baked-tier light's **direct** shadow resolves. Mirrors the
/// compiler-side `ShadowType` and the wire-level `AlphaShadowType`. Two values
/// only — the dynamic tier is NOT a shadow-type value; it reaches the runtime
/// via the separate `is_dynamic` field (set by classname). The direct
/// techniques are disjoint, so the forward pass routes each light's direct
/// shadow to exactly one of lightmap (`StaticLightMap`) / runtime SDF trace
/// (`Sdf`) — no double-count. Legacy PRLs without the wire field decode
/// `StaticLightMap`. See `context/lib/build_pipeline.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShadowType {
    #[default]
    StaticLightMap,
    Sdf,
}

/// From PRL section 18. FGD-authored; script-registered entity types arrive via
/// `ModManifest.entities`, drained into `DataRegistry` at boot.
#[derive(Debug, Clone, PartialEq)]
pub struct MapLight {
    pub origin: [f64; 3],
    pub light_type: LightType,
    pub intensity: f32,
    pub color: [f32; 3],
    pub falloff_model: FalloffModel,
    pub falloff_range: f32,
    pub cone_angle_inner: f32,
    pub cone_angle_outer: f32,
    pub cone_direction: [f32; 3],
    /// Internal/seam-only flag for the geometry-moving light class
    /// (position/aim animation). v1 has no authoring surface — every
    /// authored light parses `false`. Intensity-only animation lives on
    /// the animated-baked descriptor path, not here. Legacy PRLs retain their
    /// stored value on parse.
    pub is_dynamic: bool,
    /// Whether this light casts shadows from dynamic ENTITIES (enemies / moving
    /// meshes). Mirrors FGD `_cast_entity_shadows`. Only ever `true` on
    /// dynamic-tier lights (`is_dynamic`) — the compiler warn-clears it on baked
    /// lights — so it is the second half of the entity-occluder gate
    /// (`entity_occluder_eligible` ≡ `casts_entity_shadows && is_dynamic`). The
    /// light's own WORLD-shadow pool eligibility rides `is_dynamic` alone, so a
    /// dynamic light with this `false` still casts its world shadow, it just
    /// draws no entity occluders.
    pub casts_entity_shadows: bool,
    /// Slot into the SH-volume animated-light descriptor table when the
    /// compiler reserved one for this map light, else `None`. Resolved once
    /// at load from `ShVolumeSection.slot_for_map_light` and cached on the
    /// runtime `LightComponent` so `setLightAnimation` can write the
    /// descriptor through the compose-side buffer without a per-call lookup.
    /// `None` for non-animated lights and for legacy PRLs that lack the slot
    /// table.
    pub animated_slot: Option<u32>,
    /// From LightTags section (ID 26). Space-delimited on wire; split here.
    /// A `{ tag: "t" }` script filter matches when any tag equals `"t"`.
    pub tags: Vec<String>,
    /// Runtime cell id for portal-graph reachability and chunk light lists.
    /// `u32::MAX` (`ALPHA_LIGHT_LEAF_UNASSIGNED` on the legacy wire) means the
    /// compiler/runtime could not assign the light to a non-solid cell.
    pub cell_index: u32,
    /// How this baked-tier light's **direct** shadow resolves (FGD
    /// `_shadow_type`). `Sdf`-typed lights take the runtime per-light SDF
    /// visibility + diffuse path in the forward shader (flagged via
    /// `spec_lights`); `StaticLightMap` is shadowed by the lightmap. The dynamic
    /// tier rides the separate `is_dynamic` field (shadow-map path), not this
    /// value. Legacy PRLs decode `StaticLightMap`.
    pub shadow_type: ShadowType,
}

/// Whether the lightmap section's baked irradiance already includes the
/// static-light visibility (shadow) term.
///
/// Read from the id-22 header in both load modes; a level without id 22
/// loads as `Shadowed`. The compiler bakes only `Shadowed`. `Unshadowed` is a
/// valid header value that is recorded but not honoured: the forward pass
/// never multiplies SDF visibility into the static term, and load warns.
#[cfg(feature = "load-prl")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LightmapMode {
    /// Static-light visibility folded into the bake.
    #[default]
    Shadowed,
    /// Visibility term left out of the bake. Recovering it needs SDF
    /// visibility in the forward pass, which does not exist, so the static
    /// term renders unshadowed.
    Unshadowed,
}

#[cfg(feature = "load-prl")]
impl From<prl_format::lightmap::LightmapMode> for LightmapMode {
    fn from(mode: prl_format::lightmap::LightmapMode) -> Self {
        match mode {
            prl_format::lightmap::LightmapMode::Shadowed => Self::Shadowed,
            prl_format::lightmap::LightmapMode::Unshadowed => Self::Unshadowed,
        }
    }
}

/// Runtime view of the `CellDrawIndex` PRL section (id 37): each cell's owned
/// BVH-leaf spans in CSR layout. Held as the format type after the loader has
/// cross-validated it against the BVH leaf array and loaded Cells section. A
/// stable runtime name so the candidate-cull GPU path consumes one type.
#[cfg(feature = "load-prl")]
pub type CellDrawIndex = CellDrawIndexSection;

#[cfg(feature = "load-prl")]
#[derive(Debug, Clone, Default)]
pub struct KinematicGeometry {
    pub movers: Vec<LoadedKinematicMover>,
}

#[cfg(feature = "load-prl")]
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedKinematicMover {
    pub mover_id: u32,
    pub name: String,
    pub tags: Vec<String>,
    pub origin: Vec3,
    /// The path in travel order, at least one node, the first at `origin`.
    pub nodes: Vec<LoadedPathNode>,
    pub speed_mps: f32,
    pub wait_ms: f32,
    pub move_mode: u8,
    pub start_on_spawn: bool,
    pub vertices: Vec<PrlVertex>,
    pub indices: Vec<u32>,
    pub face_meta: Vec<postretro_level_format::kinematic_geometry::KinematicFaceMeta>,
    pub spin_axis: Vec3,
    pub spin_speed_deg_s: f32,
    pub spin_accel_deg_s2: f32,
    pub carry_yaw: bool,
    pub block_policy: String,
    pub crush_damage: f32,
    pub crush_interval_ms: f32,
    pub auto_close_ms: Option<f32>,
    pub open_event: Option<String>,
    pub close_event: Option<String>,
    pub blocked_event: Option<String>,
    pub crush_event: Option<String>,
    pub sealed_portal_ids: Vec<u32>,
    pub carried_lights: Vec<LoadedMemberLight>,
    /// Presentation-only sound keys; outside the multiplayer content hash.
    pub open_sound: Option<String>,
    pub close_sound: Option<String>,
    pub blocked_sound: Option<String>,
    pub crush_sound: Option<String>,
    /// The crusher's damage-type name, resolved at level install.
    pub crush_damage_type: Option<String>,
    /// The window of travel this mover's light state ramps across. Every mover
    /// loads the identity ramp; a mover the probe channel records carries its
    /// authored `light_ramp_start` and `light_ramp_end`.
    pub light_ramp: MoverLightRamp,
}

/// A mover's author light ramp, as plain numbers: its light state reads
/// `clamp((t - start) / (end - start), 0, 1)` for travel fraction `t`, so the
/// state holds its closed value until `start` and its open value from `end`.
/// Load validation keeps `0 <= start < end <= 1`; the identity ramp is (0, 1).
#[cfg(feature = "load-prl")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoverLightRamp {
    pub start: f32,
    pub end: f32,
}

#[cfg(feature = "load-prl")]
impl MoverLightRamp {
    pub const IDENTITY: Self = Self {
        start: 0.0,
        end: 1.0,
    };
}

#[cfg(feature = "load-prl")]
impl Default for MoverLightRamp {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Runtime copy of a KinematicGeometry member-light relation. Alpha-light
/// indices are positional in the loaded `LevelWorld::lights` table.
#[cfg(feature = "load-prl")]
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedMemberLight {
    pub alpha_light_index: u32,
    pub local_offset: Vec3,
}

#[cfg(feature = "load-prl")]
impl From<MemberLight> for LoadedMemberLight {
    fn from(record: MemberLight) -> Self {
        Self {
            alpha_light_index: record.alpha_light_index,
            local_offset: Vec3::from(record.local_offset),
        }
    }
}

#[cfg(feature = "load-prl")]
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedPathNode {
    pub name: String,
    pub origin: Vec3,
}

#[cfg(feature = "load-prl")]
impl From<KinematicMoverRecord> for LoadedKinematicMover {
    fn from(record: KinematicMoverRecord) -> Self {
        Self {
            mover_id: record.mover_id,
            name: record.name,
            tags: record.tags,
            origin: Vec3::from(record.origin),
            nodes: record.nodes.into_iter().map(Into::into).collect(),
            speed_mps: record.speed,
            wait_ms: record.wait_ms,
            move_mode: record.move_mode,
            start_on_spawn: record.start_on_spawn,
            vertices: record.vertices,
            indices: record.indices,
            face_meta: record.face_meta,
            spin_axis: Vec3::from(record.spin_axis),
            spin_speed_deg_s: record.spin_speed_deg_s,
            spin_accel_deg_s2: record.spin_accel_deg_s2,
            carry_yaw: record.carry_yaw,
            block_policy: record.block_policy,
            crush_damage: record.crush_damage,
            crush_interval_ms: record.crush_interval_ms,
            auto_close_ms: record.auto_close_ms,
            open_event: record.open_event,
            close_event: record.close_event,
            blocked_event: record.blocked_event,
            crush_event: record.crush_event,
            sealed_portal_ids: record.sealed_portal_ids,
            carried_lights: record.carried_lights.into_iter().map(Into::into).collect(),
            open_sound: record.open_sound,
            close_sound: record.close_sound,
            blocked_sound: record.blocked_sound,
            crush_sound: record.crush_sound,
            crush_damage_type: record.crush_damage_type,
            light_ramp: MoverLightRamp::IDENTITY,
        }
    }
}

#[cfg(feature = "load-prl")]
impl From<KinematicPathNode> for LoadedPathNode {
    fn from(record: KinematicPathNode) -> Self {
        Self {
            name: record.name,
            origin: Vec3::from(record.origin),
        }
    }
}

#[derive(Debug)]
pub struct LevelWorld {
    #[cfg(feature = "load-prl")]
    pub vertices: Vec<WorldVertex>,
    #[cfg(feature = "load-prl")]
    pub indices: Vec<u32>,
    #[cfg(feature = "load-prl")]
    pub face_meta: Vec<FaceMeta>,
    /// Preferred spatial contract: runtime cells preserving compiler cell ids.
    pub cells: Vec<CellData>,
    /// Flat portal-index adjacency referenced by `cells[*].portal_ref_*`.
    pub cell_portal_refs: Vec<u32>,
    pub cell_locator_root: CellLocatorChild,
    pub cell_locator_nodes: Vec<CellLocatorNodeData>,
    pub portals: Vec<PortalData>,
    pub has_portals: bool,
    /// Lazily built per-portal planes; read through [`LevelWorld::portal_planes`].
    /// Construct with `Default::default()`.
    pub portal_planes: std::sync::OnceLock<Vec<crate::portal_planes::PortalPlane>>,
    /// Optional baked CellVisibility section. `None` is the conservative
    /// all-perceivable fallback for maps compiled before the section existed.
    pub cell_visibility: Option<CellVisibility>,
    #[cfg(feature = "load-prl")]
    pub texture_names: Vec<String>,
    /// Per-texture blake3 cache keys (PRL section 32), parallel to `texture_names`.
    /// Required — loader rejects files where the section is absent.
    #[cfg(feature = "load-prl")]
    pub texture_cache_keys: TextureCacheKeysSection,
    /// Emissive (PRL section 60): per-texture baked glow strength and mean
    /// glow colour, parallel to `texture_names`, and the emissive volumes.
    /// Required — loader rejects files where the section is absent.
    #[cfg(feature = "load-prl")]
    pub emissive: EmissiveSection,
    /// Area glow (PRL section 62): each area light's glow and emitting
    /// faces. Empty when the section is absent: the map has no area light.
    #[cfg(feature = "load-prl")]
    pub area_glow: AreaGlowSection,
    /// Per-texture see-through class with its shot and sight rules (PRL section
    /// 64), indexed like `texture_names`. The renderer picks each draw bucket's
    /// pass by it. Required: loader rejects files where the section is absent.
    #[cfg(feature = "load-prl")]
    pub surface_classes: SurfaceClassSection,
    /// The level's skies (PRL section 65), images still as stored; `None` for
    /// a level with no sky face. [`crate::decode_skies`] reads the images, and
    /// they are gone once uploaded ([`Self::drop_sky_images`]).
    #[cfg(feature = "load-prl")]
    pub sky: Option<SkySection>,
    /// Always present — loader rejects files without a BVH section.
    #[cfg(feature = "load-prl")]
    pub bvh: BvhTree,
    /// Empty when section 18 is absent (maps predating lighting foundation).
    #[cfg(feature = "load-prl")]
    pub lights: Vec<MapLight>,
    /// Index `i` corresponds to `lights[i]`. Empty → all lights treated as infinite-bound.
    #[cfg(feature = "load-prl")]
    pub light_influences: Vec<LightInfluence>,
    /// Required octahedral irradiance atlas. Empty geometry uses a present
    /// section with zero grid dimensions; missing section means stale PRL.
    #[cfg(feature = "load-prl")]
    pub sh_volume: Option<OctahedralShVolumeSection>,
    /// Explicit legacy-versus-streaming ownership for the SH families. The
    /// legacy fields below remain public during the mechanical migration; new
    /// consumers must use the accessors so streaming never requires bodies for
    /// ids 27/34/35/41/45.
    #[cfg(feature = "load-prl")]
    pub sh_storage: ShStorage,
    /// Optional id 59: per-direction depth tiles for probes beside thin
    /// occluders, validated against id 34's lattice. Whole-resident in both
    /// SH storage modes. `None` and a zero-tile section render alike.
    #[cfg(feature = "load-prl")]
    pub probe_depth_tiles: Option<ProbeDepthTilesSection>,
    /// Optional id 57: what each analysed mover changes in the probe data at
    /// its poses, validated against id 34's grid and validity, id 18's
    /// lights, the animated-baked roster, id 43's movers and id 59's tile
    /// count. Whole-resident in both SH storage modes; its mover records'
    /// ramps already rode into `kinematic_geometry`. `None` composes the mover-absent frame.
    #[cfg(feature = "load-prl")]
    pub mover_probe_channel: Option<MoverProbeChannelSection>,
    /// Id-22 cell-block index: header plus one record per block. `None` or
    /// zero blocks is placeholder mode (no static baked light). The texels
    /// live in `gpu_lighting_payloads` until install.
    #[cfg(feature = "load-prl")]
    pub lightmap: Option<LightmapBlockIndex>,
    /// Whether the lightmap bake includes static-light visibility. Taken from
    /// the id-22 header; `Shadowed` when id 22 is absent. Recorded only:
    /// `Unshadowed` is not honoured (see [`LightmapMode`]).
    #[cfg(feature = "load-prl")]
    pub lightmap_mode: LightmapMode,
    /// `None` → no static-occluder SDF atlas (legacy PRL or empty-geometry
    /// bake). Runtime SDF shadowing is skipped.
    #[cfg(feature = "load-prl")]
    pub sdf_atlas: Option<SdfAtlasSection>,
    /// `None` → full spec-buffer scan fallback. See `ChunkGrid::fallback`.
    #[cfg(feature = "load-prl")]
    pub chunk_light_list: Option<ChunkLightListSection>,
    /// Emitted by `prl-build` for animated-light maps; cross-checked against weight-map chunk count.
    #[cfg(feature = "load-prl")]
    pub animated_light_chunks: Option<AnimatedLightChunksSection>,
    /// `None` when no animated lights — renderer binds a 1×1 zero atlas.
    #[cfg(feature = "load-prl")]
    pub animated_light_weight_maps: Option<AnimatedLightWeightMapsSection>,
    /// Sparse, affinity-cell-indexed (CSR) per-animated-light SH deltas at peak
    /// brightness. `None` when no animated lights — compose pass falls back to
    /// base→total copy.
    #[cfg(feature = "load-prl")]
    pub delta_sh_volumes: Option<DeltaShVolumesSection>,
    /// Metadata-derived node-aware stored-tile direct SH atlas for dynamic objects
    /// (mesh entities + billboards). `None` only when id35 is absent. A present
    /// malformed, stale, geometry-mismatched, or tag-mismatched id35 is a fatal
    /// loader error. Renderer device-limit fallback does not clear this field.
    /// Tile geometry derives from `sh_volume` metadata; runtime reuses its grid
    /// uniform + depth moments.
    #[cfg(feature = "load-prl")]
    pub direct_sh_volume: Option<DirectShVolumeSection>,
    /// Sparse direct-SH deltas for selected static lights. `None` when no
    /// selected lights were emitted, or when deltas are missing/unusable.
    /// Missing or unusable deltas also clear `entity_shadow_lights`.
    #[cfg(feature = "load-prl")]
    pub direct_sh_delta_volumes: Option<DirectShDeltaVolumesSection>,
    /// Sparse direct-SH deltas for animated baked lights. `None` when the map
    /// has no animated baked lights or the optional section is malformed.
    #[cfg(feature = "load-prl")]
    pub animated_direct_sh_delta_volumes: Option<AnimatedDirectShDeltaVolumesSection>,
    /// Normal-free direct-scatter base for billboard shading. RGB may be zero
    /// when it anchors animated-only id-48 deltas. `None` selects legacy
    /// billboard direct lighting. A usable id-48 companion is required whenever
    /// id 45 is present.
    #[cfg(feature = "load-prl")]
    pub billboard_direct_scatter_volume: Option<BillboardDirectScatterVolumeSection>,
    /// Dense animated billboard direct-scatter deltas. This is exposed only
    /// with a usable `billboard_direct_scatter_volume` base.
    #[cfg(feature = "load-prl")]
    pub animated_billboard_direct_scatter_delta_volumes:
        Option<AnimatedBillboardDirectScatterDeltaVolumesSection>,
    /// Runtime level-light indices selected by the compiler for static-light
    /// entity-shadow promotion. Empty for maps without direct SH/static lights,
    /// maps whose compiler selection found no eligible lights, or maps whose
    /// direct-SH deltas are missing/unusable.
    #[cfg(feature = "load-prl")]
    pub entity_shadow_lights: Vec<u32>,
    /// Id 42's index: each id-17 face's up-to-four owner lights (compact static
    /// spec-light indices; owner position = mask channel) and one block record
    /// per id-22 cell block. The BC5 groups live in `gpu_lighting_payloads`
    /// until install. Independent of `entity_shadow_lights`: clearing that
    /// selection never drops id 42.
    #[cfg(feature = "load-prl")]
    pub shadowmask_atlas: Option<ShadowmaskBlockIndex>,
    /// One owner entry per world vertex, stamped from its face's id-42 entry
    /// (owners and mask offset) through the BVH leaves' face index ranges: the
    /// forward pass's owner vertex stream. Always `vertices.len()` long; all
    /// empty when id 42 is absent or the face ranges cannot be recovered, so
    /// no face draws static non-SDF world specular.
    #[cfg(feature = "load-prl")]
    pub vertex_spec_owners: Vec<SpecOwnerVertex>,
    /// One glow table id per world vertex, stamped from id 60's and id 62's
    /// face lists: the volume index + 1, `AREA_GLOW_FIRST_ENTRY` + the face's
    /// area entry, or 0 for neither. The forward pass's slot-2 vertex stream.
    /// Empty when neither lists a face; the renderer then binds a zero-filled
    /// stream.
    #[cfg(feature = "load-prl")]
    pub vertex_emissive_volumes: Vec<u32>,
    /// Id-22 and id-42 block payloads, held only until install moves them
    /// into the GPU upload. See [`LevelWorld::take_gpu_lighting_payloads`].
    #[cfg(feature = "load-prl")]
    pub gpu_lighting_payloads: GpuLightingPayloads,
    /// Id-22/42 block ownership. `AllResident` keeps the texels in
    /// `gpu_lighting_payloads`; `Streaming` keeps only the manifest (indexes,
    /// section offsets, the retained file) and leaves the payloads empty.
    /// Dropping the world drops the manifest and, with its last clone, the
    /// retained file.
    #[cfg(feature = "load-prl")]
    pub lightmap_storage: LightmapStorage,
    /// `None` when level has no `data_script` worldspawn KVP.
    /// See: context/lib/scripting.md §2 (Data context lifecycle)
    #[cfg(feature = "load-prl")]
    pub data_script: Option<DataScriptSection>,
    /// Held as wire type — loader doesn't depend on scripting tree.
    /// Dispatch entry point converts to `scripting::map_entity::MapEntity`.
    #[cfg(feature = "load-prl")]
    pub map_entities: Vec<MapEntityRecord>,
    /// Runtime-loaded kinematic brush mover records (PRL section 43). Empty
    /// when the section is absent or contains no movers.
    #[cfg(feature = "load-prl")]
    pub kinematic_geometry: KinematicGeometry,
    /// Invisible trigger AABBs and declarative command records (section 44).
    #[cfg(feature = "load-prl")]
    pub trigger_volumes: Vec<TriggerVolumeRecord>,
    /// Predictive teleporter regions (id55), empty when absent.
    #[cfg(feature = "load-prl")]
    pub teleporters: TeleportersSection,
    /// Ghost-link regions (id 56), empty when absent. Presentation only.
    #[cfg(feature = "load-prl")]
    pub ghost_links: GhostLinksSection,
    /// Level-seam regions (id 61), empty when absent.
    #[cfg(feature = "load-prl")]
    pub seams: SeamsSection,
    /// Seamless seams' windows (id 63), checked against `seams`, the cells and
    /// id 49's bound. `None` when the section is absent, which a level baked
    /// before windows and a level with none share.
    #[cfg(feature = "load-prl")]
    pub seam_windows: Option<SeamWindowsSection>,
    /// Invisible shapes that stop bodies and nothing else (id 66), in map
    /// order. Empty when absent.
    #[cfg(feature = "load-prl")]
    pub blocking_volumes: Vec<BlockingVolumeRecord>,
    /// The map's groups, and the one around each entity a script can ask for
    /// (id 67). Empty when absent.
    #[cfg(feature = "load-prl")]
    pub assemblies: AssembliesSection,
    /// Empty when section absent or no `fog_volume` brushes authored.
    #[cfg(feature = "load-prl")]
    pub fog_volumes: Vec<FogVolumeRecord>,
    /// Downscale factor (1=full-res, 8=coarsest). Defaults to 4 when absent.
    #[cfg(feature = "load-prl")]
    pub fog_pixel_scale: u32,
    /// Level default gravity (header, seeds the script gravity register before
    /// scripts run) and every static environment volume record in map order
    /// (PRL section 52). Always present in a loaded level.
    #[cfg(feature = "load-prl")]
    pub environment_volumes: EnvironmentVolumesSection,
    /// One current force per `environment_volumes` record (PRL section 53),
    /// validated against them at load. Empty when the section is absent,
    /// which means every force is 1; read through [`LevelWorld::push_force`].
    #[cfg(feature = "load-prl")]
    pub environment_push_forces: Vec<f32>,
    /// Compile-time reflection probes (PRL section 54), validated at load
    /// against `environment_volumes` and the animated-light roster. `None`
    /// when the level has no probes.
    #[cfg(feature = "load-prl")]
    pub reflection_probes: Option<ReflectionProbesSection>,
    /// How `reflection_probes` reside, resolved at load from
    /// `POSTRETRO_REFLECTION_PROBE_STREAMING` and the level
    /// (`select_reflection_probe_residency`): `Stream` exactly when
    /// `reflection_probe_stream` is present; all-resident otherwise, and
    /// without probes.
    #[cfg(feature = "load-prl")]
    pub reflection_probe_streaming: crate::ReflectionProbeStreamingMode,
    /// A streamed level's tile source over the retained file. Its
    /// `reflection_probes` then holds records, bindings and relation and no
    /// tile byte. `None` for an all-resident level.
    #[cfg(feature = "load-prl")]
    pub reflection_probe_stream: Option<std::sync::Arc<crate::ReflectionProbeStreamSource>>,
    /// `masks[C]` has bit `i` set when fog volume `i` overlaps cell `C`.
    /// `None` only when the map has no canonical fog volumes.
    #[cfg(feature = "load-prl")]
    pub fog_cell_masks: Option<Vec<u32>>,
    /// Baked navigation graph (PRL section 36). `None` for maps without a
    /// navmesh bake. Startup builds a runtime `NavGraph` from this section;
    /// pathfinding and the dev-tools overlay consume that graph. A malformed
    /// section warns and decodes to `None` rather than failing the load.
    #[cfg(feature = "load-prl")]
    #[allow(dead_code)]
    pub navmesh: Option<NavMeshSection>,
    /// Per-cell BVH-leaf draw index (PRL section 37), cross-validated against
    /// the BVH leaf array and loaded Cells section. `None` only for empty-BVH
    /// maps, where the section must be omitted.
    #[cfg(feature = "load-prl")]
    pub cell_draw_index: Option<CellDrawIndex>,
    /// Validated cell-cluster metadata (PRL section 49). This is inert CPU
    /// data until the residency slice adds an explicit consumer.
    #[cfg(feature = "load-prl")]
    pub cluster_directory: Option<ClusterDirectorySection>,
    /// Baked per-camera-cell lightmap residency relation (PRL section 51),
    /// validated against the cell count. `None` when the level carries no
    /// usable portals, which runs lightmaps all-resident.
    #[cfg(feature = "load-prl")]
    pub cell_residency_set: Option<CellResidencySetSection>,
    /// Always-on per-section byte counters of the positional reader the
    /// level was read through, shared with its streaming manifests. `None`
    /// for a world not loaded through it.
    #[cfg(feature = "load-prl")]
    pub prl_read_counters: Option<std::sync::Arc<PrlReadCounters>>,
}

impl LevelWorld {
    /// The current force of environment-volume record `index`: how hard its
    /// push shoves a body. 1 when the level carries no PushForces section.
    #[cfg(feature = "load-prl")]
    pub fn push_force(&self, index: usize) -> f32 {
        self.environment_push_forces
            .get(index)
            .copied()
            .unwrap_or(1.0)
    }

    pub fn new_visibility_only(
        cells: Vec<CellData>,
        cell_portal_refs: Vec<u32>,
        cell_locator_root: CellLocatorChild,
        cell_locator_nodes: Vec<CellLocatorNodeData>,
        portals: Vec<PortalData>,
        has_portals: bool,
    ) -> Result<Self, LevelWorldValidationError> {
        validate_visibility_only_world(
            &cells,
            &cell_portal_refs,
            cell_locator_root,
            &cell_locator_nodes,
            &portals,
            has_portals,
        )?;

        #[cfg(feature = "load-prl")]
        let face_meta_count: usize = cells.iter().map(|cell| cell.face_count as usize).sum();
        #[cfg(feature = "load-prl")]
        let lighting = LoadedLighting::default();

        Ok(Self {
            #[cfg(feature = "load-prl")]
            vertices: vec![],
            #[cfg(feature = "load-prl")]
            indices: vec![],
            #[cfg(feature = "load-prl")]
            face_meta: (0..face_meta_count)
                .map(|_| FaceMeta {
                    leaf_index: 0,
                    texture_index: None,
                    texture_dimensions: (64, 64),
                    texture_name: String::new(),
                    material: Material::Default,
                })
                .collect(),
            cells,
            cell_portal_refs,
            cell_locator_root,
            cell_locator_nodes,
            portals,
            has_portals,
            portal_planes: Default::default(),
            cell_visibility: None,
            #[cfg(feature = "load-prl")]
            texture_names: vec![],
            #[cfg(feature = "load-prl")]
            texture_cache_keys: TextureCacheKeysSection { keys: vec![] },
            #[cfg(feature = "load-prl")]
            emissive: EmissiveSection::default(),
            #[cfg(feature = "load-prl")]
            area_glow: AreaGlowSection::default(),
            #[cfg(feature = "load-prl")]
            surface_classes: SurfaceClassSection::default(),
            #[cfg(feature = "load-prl")]
            sky: None,
            #[cfg(feature = "load-prl")]
            bvh: BvhTree {
                nodes: vec![],
                leaves: vec![],
                root_node_index: 0,
            },
            #[cfg(feature = "load-prl")]
            lights: lighting.lights,
            #[cfg(feature = "load-prl")]
            light_influences: lighting.light_influences,
            #[cfg(feature = "load-prl")]
            sh_volume: lighting.sh_volume,
            #[cfg(feature = "load-prl")]
            sh_storage: ShStorage::Legacy,
            #[cfg(feature = "load-prl")]
            probe_depth_tiles: None,
            #[cfg(feature = "load-prl")]
            mover_probe_channel: None,
            #[cfg(feature = "load-prl")]
            lightmap: None,
            #[cfg(feature = "load-prl")]
            lightmap_mode: lighting.lightmap_mode,
            #[cfg(feature = "load-prl")]
            sdf_atlas: lighting.sdf_atlas,
            #[cfg(feature = "load-prl")]
            chunk_light_list: lighting.chunk_light_list,
            #[cfg(feature = "load-prl")]
            animated_light_chunks: lighting.animated_light_chunks,
            #[cfg(feature = "load-prl")]
            animated_light_weight_maps: lighting.animated_light_weight_maps,
            #[cfg(feature = "load-prl")]
            delta_sh_volumes: lighting.delta_sh_volumes,
            #[cfg(feature = "load-prl")]
            direct_sh_volume: lighting.direct_sh_volume,
            #[cfg(feature = "load-prl")]
            direct_sh_delta_volumes: lighting.direct_sh_delta_volumes,
            #[cfg(feature = "load-prl")]
            animated_direct_sh_delta_volumes: lighting.animated_direct_sh_delta_volumes,
            #[cfg(feature = "load-prl")]
            billboard_direct_scatter_volume: lighting.billboard_direct_scatter_volume,
            #[cfg(feature = "load-prl")]
            animated_billboard_direct_scatter_delta_volumes: lighting
                .animated_billboard_direct_scatter_delta_volumes,
            #[cfg(feature = "load-prl")]
            entity_shadow_lights: lighting.entity_shadow_lights,
            #[cfg(feature = "load-prl")]
            shadowmask_atlas: None,
            #[cfg(feature = "load-prl")]
            vertex_spec_owners: Vec::new(),
            #[cfg(feature = "load-prl")]
            vertex_emissive_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            gpu_lighting_payloads: GpuLightingPayloads::default(),
            #[cfg(feature = "load-prl")]
            lightmap_storage: LightmapStorage::AllResident,
            #[cfg(feature = "load-prl")]
            data_script: None,
            #[cfg(feature = "load-prl")]
            map_entities: Vec::new(),
            #[cfg(feature = "load-prl")]
            kinematic_geometry: KinematicGeometry::default(),
            #[cfg(feature = "load-prl")]
            trigger_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            teleporters: TeleportersSection::default(),
            #[cfg(feature = "load-prl")]
            ghost_links: GhostLinksSection::default(),
            #[cfg(feature = "load-prl")]
            seams: SeamsSection::default(),
            #[cfg(feature = "load-prl")]
            seam_windows: None,
            #[cfg(feature = "load-prl")]
            blocking_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            assemblies: AssembliesSection::default(),
            #[cfg(feature = "load-prl")]
            fog_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            fog_pixel_scale: 4,
            #[cfg(feature = "load-prl")]
            environment_volumes: EnvironmentVolumesSection::default(),
            #[cfg(feature = "load-prl")]
            environment_push_forces: Vec::new(),
            #[cfg(feature = "load-prl")]
            reflection_probes: None,
            #[cfg(feature = "load-prl")]
            reflection_probe_streaming: Default::default(),
            #[cfg(feature = "load-prl")]
            reflection_probe_stream: None,
            #[cfg(feature = "load-prl")]
            fog_cell_masks: None,
            #[cfg(feature = "load-prl")]
            navmesh: None,
            #[cfg(feature = "load-prl")]
            cell_draw_index: None,
            #[cfg(feature = "load-prl")]
            cluster_directory: lighting.cluster_directory,
            #[cfg(feature = "load-prl")]
            cell_residency_set: None,
            #[cfg(feature = "load-prl")]
            prl_read_counters: None,
        })
    }

    /// The runtime visibility world (cells, cell locator, portals) built from
    /// the Cells, Portals and CellLocator sections through the conversions
    /// `load_prl` applies. As on load, a Portals section the loader would
    /// reject (empty, or any one portal unusable) is dropped whole and the
    /// world takes the no-portals fallback (`has_portals == false`). Bake-time
    /// consumers build from this so they walk exactly what the runtime walks.
    #[cfg(feature = "load-prl")]
    pub fn visibility_only_from_sections(
        cells: &prl_format::cells::CellsSection,
        portals: &prl_format::portals::PortalsSection,
        locator: &prl_format::cell_locator::CellLocatorSection,
    ) -> Result<Self, LevelWorldValidationError> {
        let (cells, cell_portal_refs) = crate::prl_loader::convert_cells_section(cells.clone());
        let (locator_root, locator_nodes) =
            crate::prl_loader::convert_cell_locator_section(locator.clone());
        let (portals, has_portals) = match crate::prl_loader::convert_usable_portals(portals) {
            Some(portals) => (portals, true),
            None => (Vec::new(), false),
        };
        Self::new_visibility_only(
            cells,
            cell_portal_refs,
            locator_root,
            locator_nodes,
            portals,
            has_portals,
        )
    }
}

fn validate_visibility_only_world(
    cells: &[CellData],
    cell_portal_refs: &[u32],
    cell_locator_root: CellLocatorChild,
    cell_locator_nodes: &[CellLocatorNodeData],
    portals: &[PortalData],
    has_portals: bool,
) -> Result<(), LevelWorldValidationError> {
    validate_visibility_locator(cell_locator_root, cell_locator_nodes, cells.len())?;
    validate_visibility_cell_portal_refs(cells, cell_portal_refs, portals.len(), has_portals)?;

    if has_portals && portals.is_empty() {
        return Err(LevelWorldValidationError::new(
            "has_portals is true but portals is empty",
        ));
    }
    if !has_portals && !portals.is_empty() {
        return Err(LevelWorldValidationError::new(
            "has_portals is false but portals is not empty",
        ));
    }

    if has_portals {
        validate_visibility_portal_adjacency(cells, cell_portal_refs, portals)?;
    }

    Ok(())
}

fn validate_visibility_locator(
    root: CellLocatorChild,
    nodes: &[CellLocatorNodeData],
    cell_count: usize,
) -> Result<(), LevelWorldValidationError> {
    let mut active = vec![false; nodes.len()];
    validate_visibility_locator_child(root, nodes, cell_count, &mut active)
}

fn validate_visibility_locator_child(
    child: CellLocatorChild,
    nodes: &[CellLocatorNodeData],
    cell_count: usize,
    active: &mut [bool],
) -> Result<(), LevelWorldValidationError> {
    match child {
        CellLocatorChild::Cell(cell_idx) => {
            if cell_count == 0 {
                if cell_idx == 0 {
                    return Ok(());
                }
                return Err(LevelWorldValidationError::new(format!(
                    "locator references cell {cell_idx}, but the world has no cells"
                )));
            }
            if cell_idx >= cell_count {
                return Err(LevelWorldValidationError::new(format!(
                    "locator references cell {cell_idx}, but the world has {cell_count} cells"
                )));
            }
            Ok(())
        }
        CellLocatorChild::Node(node_idx) => {
            let node = nodes.get(node_idx).ok_or_else(|| {
                LevelWorldValidationError::new(format!(
                    "locator references node {node_idx}, but the world has {} locator nodes",
                    nodes.len()
                ))
            })?;
            if active[node_idx] {
                return Err(LevelWorldValidationError::new(format!(
                    "locator contains a cycle through node {node_idx}"
                )));
            }
            active[node_idx] = true;
            validate_visibility_locator_child(node.front, nodes, cell_count, active)?;
            validate_visibility_locator_child(node.back, nodes, cell_count, active)?;
            active[node_idx] = false;
            Ok(())
        }
    }
}

fn validate_visibility_cell_portal_refs(
    cells: &[CellData],
    cell_portal_refs: &[u32],
    portal_count: usize,
    has_portals: bool,
) -> Result<(), LevelWorldValidationError> {
    for (cell_idx, cell) in cells.iter().enumerate() {
        let start = cell.portal_ref_start as usize;
        let count = cell.portal_ref_count as usize;
        let end = start.checked_add(count).ok_or_else(|| {
            LevelWorldValidationError::new(format!(
                "cell {cell_idx} portal_ref_start {start} + portal_ref_count {count} overflows usize"
            ))
        })?;
        let refs = cell_portal_refs.get(start..end).ok_or_else(|| {
            LevelWorldValidationError::new(format!(
                "cell {cell_idx} portal ref range [{start}..{end}) exceeds portal_refs length {}",
                cell_portal_refs.len()
            ))
        })?;
        for window in refs.windows(2) {
            if window[1] <= window[0] {
                return Err(LevelWorldValidationError::new(format!(
                    "cell {cell_idx} portal_refs must be sorted ascending and duplicate-free, got {} then {}",
                    window[0], window[1]
                )));
            }
        }
        if has_portals {
            for &portal_ref in refs {
                if portal_ref as usize >= portal_count {
                    return Err(LevelWorldValidationError::new(format!(
                        "cell {cell_idx} portal_ref {portal_ref} out of range for {portal_count} portals"
                    )));
                }
            }
        }
    }

    Ok(())
}

fn validate_visibility_portal_adjacency(
    cells: &[CellData],
    cell_portal_refs: &[u32],
    portals: &[PortalData],
) -> Result<(), LevelWorldValidationError> {
    let mut front_seen = vec![0u8; portals.len()];
    let mut back_seen = vec![0u8; portals.len()];

    for (portal_idx, portal) in portals.iter().enumerate() {
        if portal.front_cell == portal.back_cell {
            return Err(LevelWorldValidationError::new(format!(
                "portal {portal_idx} has identical endpoints {}",
                portal.front_cell
            )));
        }
        for (label, cell_idx) in [("front", portal.front_cell), ("back", portal.back_cell)] {
            let cell = cells.get(cell_idx).ok_or_else(|| {
                LevelWorldValidationError::new(format!(
                    "portal {portal_idx} {label} endpoint cell {cell_idx} out of range for {} cells",
                    cells.len()
                ))
            })?;
            if cell.is_solid {
                return Err(LevelWorldValidationError::new(format!(
                    "portal {portal_idx} {label} endpoint cell {cell_idx} is solid"
                )));
            }
        }
    }

    for (cell_idx, cell) in cells.iter().enumerate() {
        let start = cell.portal_ref_start as usize;
        let end = start + cell.portal_ref_count as usize;
        for &portal_ref in &cell_portal_refs[start..end] {
            let portal_idx = portal_ref as usize;
            let portal = &portals[portal_idx];
            if portal.front_cell == cell_idx {
                front_seen[portal_idx] += 1;
            } else if portal.back_cell == cell_idx {
                back_seen[portal_idx] += 1;
            } else {
                return Err(LevelWorldValidationError::new(format!(
                    "cell {cell_idx} adjacency lists portal {portal_idx}, but the portal endpoints are {} and {}",
                    portal.front_cell, portal.back_cell
                )));
            }
        }
    }

    for portal_idx in 0..portals.len() {
        if front_seen[portal_idx] != 1 || back_seen[portal_idx] != 1 {
            let portal = &portals[portal_idx];
            return Err(LevelWorldValidationError::new(format!(
                "portal {portal_idx} must appear exactly once in endpoint cells {} and {}; saw front {} and back {}",
                portal.front_cell, portal.back_cell, front_seen[portal_idx], back_seen[portal_idx]
            )));
        }
    }

    Ok(())
}

#[cfg(test)]
mod visibility_only_validation_tests {
    use super::*;

    fn cell(portal_ref_start: u32, portal_ref_count: u32) -> CellData {
        CellData {
            bounds_min: Vec3::ZERO,
            bounds_max: Vec3::ONE,
            face_start: 0,
            face_count: 0,
            portal_ref_start,
            portal_ref_count,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        }
    }

    #[test]
    fn new_visibility_only_rejects_missing_portal_for_portal_ref() {
        let err = LevelWorld::new_visibility_only(
            vec![cell(0, 1)],
            vec![99],
            CellLocatorChild::Cell(0),
            vec![],
            vec![],
            true,
        )
        .unwrap_err();

        assert!(
            err.to_string().contains("portal_ref 99 out of range"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn new_visibility_only_rejects_missing_locator_node() {
        let err = LevelWorld::new_visibility_only(
            vec![cell(0, 0)],
            vec![],
            CellLocatorChild::Node(0),
            vec![],
            vec![],
            false,
        )
        .unwrap_err();

        assert!(
            err.to_string().contains("references node 0"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn cell_coupling_falls_back_conservatively_when_section_is_missing() {
        let world = LevelWorld::new_visibility_only(
            vec![cell(0, 0), cell(0, 0)],
            vec![],
            CellLocatorChild::Cell(0),
            vec![],
            vec![],
            false,
        )
        .unwrap();

        assert!(world.perceivable(0, 1));
        assert_eq!(
            world.coupling(0, 1),
            CouplingTuple {
                perceivable: true,
                distance: None,
                aperture: None,
            }
        );
    }

    #[test]
    fn cell_coupling_uses_loaded_components_and_canonical_pair_lookup() {
        let mut world = LevelWorld::new_visibility_only(
            vec![cell(0, 0), cell(0, 0), cell(0, 0)],
            vec![],
            CellLocatorChild::Cell(0),
            vec![],
            vec![],
            false,
        )
        .unwrap();
        world.cell_visibility = Some(CellVisibility::new(
            vec![0, 0, 1],
            vec![CoupledCellPair {
                cell_a: 0,
                cell_b: 1,
                distance: 42,
                aperture: 7,
            }],
        ));

        assert!(world.perceivable(0, 1));
        assert!(!world.perceivable(0, 2));
        assert_eq!(
            world.coupling(1, 0),
            CouplingTuple {
                perceivable: true,
                distance: Some(42),
                aperture: Some(7),
            }
        );
        assert_eq!(
            world.coupling(0, 2),
            CouplingTuple {
                perceivable: false,
                distance: None,
                aperture: None,
            }
        );

        let visibility = world.cell_visibility.as_ref().unwrap();
        assert_eq!(visibility.component_ids(), &[0, 0, 1]);
        assert_eq!(visibility.coupled_pairs().count(), 1);
    }

    #[cfg(feature = "load-prl")]
    #[test]
    fn visibility_only_world_exposes_empty_legacy_lighting_through_the_view() {
        let world = LevelWorld::new_visibility_only(
            vec![cell(0, 0)],
            vec![],
            CellLocatorChild::Cell(0),
            vec![],
            vec![],
            false,
        )
        .unwrap();

        let lighting = world.lighting();
        assert!(lighting.lights.is_empty());
        assert!(lighting.sh_volume.is_none());
        assert!(lighting.direct_sh_volume.is_none());
        assert!(lighting.entity_shadow_lights.is_empty());
        assert!(lighting.cluster_directory.is_none());
    }
}

#[cfg(all(test, not(feature = "load-prl")))]
mod slim_tests {
    use super::*;

    fn cell(face_start: u32, face_count: u32) -> CellData {
        CellData {
            bounds_min: Vec3::ZERO,
            bounds_max: Vec3::ONE,
            face_start,
            face_count,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: face_count > 0,
        }
    }

    #[test]
    fn total_face_count_sums_cell_face_counts_without_full_prl_loader() {
        let world = LevelWorld {
            cells: vec![cell(0, 2), cell(2, 0), cell(2, 3)],
            cell_portal_refs: vec![],
            cell_locator_root: CellLocatorChild::Cell(0),
            cell_locator_nodes: vec![],
            portals: vec![],
            has_portals: false,
            portal_planes: Default::default(),
            cell_visibility: None,
        };

        assert_eq!(world.total_face_count(), 5);
    }
}

#[cfg(all(test, feature = "load-prl"))]
mod tests {
    use super::*;
    use crate::load_prl;
    use crate::prl_loader::{
        convert_alpha_lights, expected_affinity_dims, load_prl_with_scatter_pack_limit,
        valid_probe_mask_for_affinity_cell,
        validate_animated_billboard_direct_scatter_against_metadata,
        validate_animated_billboard_direct_scatter_delta_volumes, validate_cell_draw_index,
        validate_delta_sh, validate_direct_sh_delta, validate_entity_shadow_light_selection,
    };
    use crate::sh_stream::ShStreamSparseMetadata;
    use postretro_level_format::SectionId;
    use postretro_level_format::alpha_lights::{
        ALPHA_LIGHT_LEAF_UNASSIGNED, AlphaFalloffModel, AlphaLightType, AlphaLightsSection,
        AlphaShadowType,
    };
    use postretro_level_format::bvh::{
        BVH_NODE_FLAG_LEAF, BVH_NODE_FLAG_NO_SHADOW, BvhLeaf as FormatBvhLeaf,
        BvhNode as FormatBvhNode, BvhSection,
    };
    use postretro_level_format::cell_locator::{
        CellLocatorChild as FormatCellLocatorChild, CellLocatorNodeRecord, CellLocatorSection,
    };
    use postretro_level_format::cells::{
        CELL_FLAG_DRAWABLE, CELL_FLAG_EXTERIOR, CELL_FLAG_SOLID, CellRecord, CellsSection,
    };
    use postretro_level_format::cluster_directory::{
        CLUSTER_DIRECTORY_CONTAINER_VERSION, ClusterRangeRecord, ClusterRecord,
        ClusterResourceDomain, ClusterResourceRecord,
    };
    use postretro_level_format::fog_volumes::{
        FogVolumeRecord, FogVolumesSection, MAX_FOG_VOLUMES,
    };
    use postretro_level_format::geometry::{FaceMeta as FormatFaceMeta, GeometrySection, Vertex};
    use postretro_level_format::geometry::{GEOMETRY_CONTAINER_VERSION, NO_TEXTURE};
    use postretro_level_format::navmesh::{HEADER_SIZE, NAVMESH_VERSION, NavRegion, REGION_STRIDE};
    use postretro_level_format::portals::{PortalRecord, PortalsSection};
    use postretro_level_format::reflection_probes::{
        REFLECTION_DISTANCE_METRES, REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_LOBE_COUNT,
        REFLECTION_PROBE_NO_LIGHT, REFLECTION_PROBE_NO_TILE, ReflectionProbeClassTiles,
        ReflectionProbeFluidBinding, ReflectionProbeLightShare, ReflectionProbeRecord,
        ReflectionProbeRelation, ReflectionProbeWorldBinding,
    };
    use postretro_render_data::geometry::BvhLeaf;
    use postretro_test_log_capture::LogCapture;

    use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::AnimatedBillboardDirectScatterDeltaVolumesSection;
    use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
    use postretro_level_format::billboard_direct_scatter_volume::BillboardDirectScatterVolumeSection;
    use postretro_level_format::delta_sh_volumes::{
        AFFINITY_FACTOR, DEFAULT_DELTA_PROBE_F16_STRIDE, DeltaShVolumesSection, PROBES_PER_CELL,
    };
    use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
    use postretro_level_format::octahedral::{
        DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
    };

    /// A minimal valid delta section for `base_dims`, with one CSR entry.
    fn delta_section_for(affinity_dims: [u32; 3]) -> DeltaShVolumesSection {
        let cell_count = (affinity_dims[0] * affinity_dims[1] * affinity_dims[2]) as usize;
        let mut offsets = vec![0u32; cell_count + 1];
        // One light touching cell 0.
        for o in offsets.iter_mut().skip(1) {
            *o = 1;
        }
        DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![u64::MAX; cell_count],
            cell_levels: vec![0u8; cell_count],
            affinity_offsets: offsets,
            affinity_lights: vec![0],
            delta_subblocks: vec![0u16; PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE],
        }
    }

    fn direct_delta_section_for(
        affinity_dims: [u32; 3],
        affinity_lights: Vec<u32>,
    ) -> DirectShDeltaVolumesSection {
        let cell_count = (affinity_dims[0] * affinity_dims[1] * affinity_dims[2]) as usize;
        let mut offsets = vec![0u32; cell_count + 1];
        for o in offsets.iter_mut().skip(1) {
            *o = affinity_lights.len() as u32;
        }
        DirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            // Regression: the node-aware stored-atlas fixture has one valid probe;
            // id 41 must carry the same validity and one tile per CSR entry.
            valid_probe_masks: vec![1; cell_count],
            cell_levels: vec![0u8; cell_count],
            affinity_offsets: offsets,
            delta_subblocks: vec![0; affinity_lights.len() * DEFAULT_DELTA_PROBE_F16_STRIDE],
            affinity_lights,
        }
    }

    fn animated_direct_delta_section_for(
        affinity_dims: [u32; 3],
    ) -> AnimatedDirectShDeltaVolumesSection {
        let cell_count = (affinity_dims[0] * affinity_dims[1] * affinity_dims[2]) as usize;
        let mut offsets = vec![0u32; cell_count + 1];
        for offset in offsets.iter_mut().skip(1) {
            *offset = 1;
        }
        AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            // The shared fixture base volume marks every probe invalid, so a
            // retained zero-length id-45 entry is its matching compact form.
            animation_descriptor_indices: vec![u32::MAX],
            valid_probe_masks: vec![0; cell_count],
            cell_levels: vec![0u8; cell_count],
            affinity_offsets: offsets,
            affinity_lights: vec![0],
            delta_subblocks: Vec::new(),
        }
    }

    fn billboard_direct_scatter_section_for(
        base: &OctahedralShVolumeSection,
    ) -> BillboardDirectScatterVolumeSection {
        let mut scatter_rgba = vec![0; base.total_probes() * 4];
        for (probe, metadata) in base.probes.iter().enumerate() {
            scatter_rgba[probe * 4 + 3] = if metadata.validity == 0 { 0 } else { 0x3c00 };
        }
        BillboardDirectScatterVolumeSection {
            grid_origin: base.grid_origin,
            cell_size: base.cell_size,
            grid_dimensions: base.grid_dimensions,
            scatter_rgba,
        }
    }

    fn animated_billboard_direct_scatter_delta_section_for(
        animated_direct: &AnimatedDirectShDeltaVolumesSection,
    ) -> AnimatedBillboardDirectScatterDeltaVolumesSection {
        AnimatedBillboardDirectScatterDeltaVolumesSection {
            animation_descriptor_indices: animated_direct.animation_descriptor_indices.clone(),
            affinity_factor: animated_direct.affinity_factor,
            affinity_dims: animated_direct.affinity_dims,
            affinity_offsets: animated_direct.affinity_offsets.clone(),
            affinity_lights: animated_direct.affinity_lights.clone(),
            delta_rgba: vec![0; animated_direct.affinity_lights.len() * 64 * 4],
        }
    }

    fn base_octahedral_section(grid_dimensions: [u32; 3]) -> OctahedralShVolumeSection {
        let probe_count =
            grid_dimensions[0] as usize * grid_dimensions[1] as usize * grid_dimensions[2] as usize;
        OctahedralShVolumeSection {
            grid_origin: [0.0; 3],
            cell_size: [1.0; 3],
            grid_dimensions,
            probe_stride: postretro_level_format::sh_volume::OCTAHEDRAL_PROBE_STRIDE,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions: [0, 0],
            layer_count: 0,
            tiles_per_layer: 0,
            atlas_tiles_per_row: 0,
            probes: vec![
                postretro_level_format::sh_volume::OctahedralShProbe::default();
                probe_count
            ],
            irradiance_format: postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H,
            compact_atlas: Vec::new(),
            animation_descriptors: Vec::new(),
            slot_for_map_light: Vec::new(),
        }
    }

    fn valid_empty_animated_cluster_directory() -> ClusterDirectorySection {
        ClusterDirectorySection {
            runtime_cell_count: 2,
            primitive_limit: 64,
            cell_limit: 64,
            clusters: vec![
                ClusterRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    member_start: 0,
                    member_count: 1,
                    range_start: 0,
                    range_count: 0,
                    primitive_count: 1,
                    flags: 0,
                },
                ClusterRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    member_start: 1,
                    member_count: 1,
                    range_start: 0,
                    range_count: 0,
                    primitive_count: 1,
                    flags: 0,
                },
            ],
            resources: [
                (
                    SectionId::OctahedralShVolume,
                    ClusterResourceDomain::DenseProbe,
                ),
                (
                    SectionId::AnimatedDirectShDeltaVolumes,
                    ClusterResourceDomain::AffinityCell,
                ),
                (
                    SectionId::BillboardDirectScatterVolume,
                    ClusterResourceDomain::DenseProbe,
                ),
                (
                    SectionId::AnimatedBillboardDirectScatterDeltaVolumes,
                    ClusterResourceDomain::AffinityCell,
                ),
            ]
            .into_iter()
            .map(|(section, domain)| ClusterResourceRecord {
                section_id: section as u32,
                domain,
                dimensions: [1, 1, 1],
            })
            .collect(),
            members: vec![0, 1],
            ranges: Vec::new(),
            seam_portal_ids: Vec::new(),
            cluster_hints: Vec::new(),
            mandatory_bound: Vec::new(),
        }
    }

    fn direct_sh_cluster_directory() -> ClusterDirectorySection {
        let mut directory = valid_empty_animated_cluster_directory();
        directory.resources = [
            (
                SectionId::OctahedralShVolume,
                ClusterResourceDomain::DenseProbe,
            ),
            (SectionId::DirectShVolume, ClusterResourceDomain::DenseProbe),
            (
                SectionId::DirectShDeltaVolumes,
                ClusterResourceDomain::AffinityCell,
            ),
        ]
        .into_iter()
        .map(|(section, domain)| ClusterResourceRecord {
            section_id: section as u32,
            domain,
            dimensions: [1, 1, 1],
        })
        .collect();
        directory.ranges = vec![
            ClusterRangeRecord {
                resource_index: 0,
                start: 0,
                count: 1,
            },
            ClusterRangeRecord {
                resource_index: 1,
                start: 0,
                count: 1,
            },
            ClusterRangeRecord {
                resource_index: 2,
                start: 0,
                count: 1,
            },
        ];
        directory.clusters[0].range_count = 3;
        directory
    }

    /// One complete affinity brick at L2: valid metadata but only one stored
    /// tile. This is the smallest fixture that can violate I2 against an L0
    /// delta cell while preserving id-34's current node-aware stored-geometry contract.
    fn l2_storage_ceiling_base() -> OctahedralShVolumeSection {
        use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
        use postretro_level_format::octahedral::irradiance_atlas_array_layout;

        let mut base = base_octahedral_section([4, 4, 4]);
        for probe in &mut base.probes {
            probe.validity = 1;
            probe.density_level = 2;
        }
        let stored_layout =
            irradiance_atlas_array_layout([1, 1, 1], DEFAULT_IRRADIANCE_TILE_DIMENSION, 8192)
                .expect("one L2 brick stores exactly one tile");
        base.atlas_dimensions = [stored_layout.atlas_width, stored_layout.atlas_height];
        base.atlas_tiles_per_row = stored_layout.atlas_tiles_per_row;
        base.tiles_per_layer = stored_layout.tiles_per_layer;
        base.layer_count = stored_layout.layer_count;
        base.irradiance_format = IRRADIANCE_FORMAT_RGBA16F;
        base.compact_atlas = vec![
            0;
            (stored_layout.atlas_width * stored_layout.atlas_height * stored_layout.layer_count * 8)
                as usize
        ];
        base
    }

    fn scaled_node_base(density_level: u8) -> OctahedralShVolumeSection {
        use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
        use postretro_level_format::octahedral::irradiance_atlas_array_layout;

        assert!(matches!(density_level, 1 | 2));
        let mut base = base_octahedral_section([8, 8, 8]);
        for probe in &mut base.probes {
            probe.validity = 1;
            probe.density_level = density_level;
            probe.node_scale = 1;
        }
        let stored_tile_count = if density_level == 1 { 8 } else { 1 };
        let stored_layout = irradiance_atlas_array_layout(
            [stored_tile_count, 1, 1],
            DEFAULT_IRRADIANCE_TILE_DIMENSION,
            8192,
        )
        .expect("one scaled node has valid stored geometry");
        base.atlas_dimensions = [stored_layout.atlas_width, stored_layout.atlas_height];
        base.atlas_tiles_per_row = stored_layout.atlas_tiles_per_row;
        base.tiles_per_layer = stored_layout.tiles_per_layer;
        base.layer_count = stored_layout.layer_count;
        base.irradiance_format = IRRADIANCE_FORMAT_RGBA16F;
        base.compact_atlas = vec![
            0;
            (stored_layout.atlas_width * stored_layout.atlas_height * stored_layout.layer_count * 8)
                as usize
        ];
        base
    }

    fn base_octahedral_section_for_direct(
        direct: &DirectShVolumeSection,
    ) -> OctahedralShVolumeSection {
        let probe_count = direct.total_probes();
        OctahedralShVolumeSection {
            grid_origin: direct.grid_origin,
            cell_size: direct.cell_size,
            grid_dimensions: direct.grid_dimensions,
            probe_stride: postretro_level_format::sh_volume::OCTAHEDRAL_PROBE_STRIDE,
            tile_dimension: direct.tile_dimension,
            tile_border: direct.tile_border,
            atlas_dimensions: direct.atlas_dimensions,
            layer_count: direct.layer_count,
            tiles_per_layer: direct.tiles_per_layer,
            atlas_tiles_per_row: direct.atlas_tiles_per_row,
            probes: vec![
                postretro_level_format::sh_volume::OctahedralShProbe {
                    validity: 1,
                    ..Default::default()
                };
                probe_count
            ],
            irradiance_format: direct.irradiance_format,
            compact_atlas: direct.atlas.clone(),
            animation_descriptors: Vec::new(),
            slot_for_map_light: Vec::new(),
        }
    }

    #[test]
    fn expected_affinity_dims_ceil_divides_per_axis() {
        // factor 4: 8→2, 9→3, 1→1, 4→1, 5→2.
        assert_eq!(expected_affinity_dims([8, 9, 1], 4), [2, 3, 1]);
        assert_eq!(expected_affinity_dims([4, 5, 16], 4), [1, 2, 4]);
    }

    #[test]
    fn validate_animated_billboard_scatter_requires_id45_factor_and_dimensions() {
        let direct = animated_direct_delta_section_for([2, 1, 1]);
        let mut scatter = animated_billboard_direct_scatter_delta_section_for(&direct);
        assert!(
            validate_animated_billboard_direct_scatter_delta_volumes(&scatter, &direct).is_ok()
        );

        scatter.affinity_factor = direct.affinity_factor + 1;
        assert!(
            validate_animated_billboard_direct_scatter_delta_volumes(&scatter, &direct).is_err()
        );
        scatter.affinity_factor = direct.affinity_factor;
        scatter.affinity_dims = [1, 2, 1];
        assert!(
            validate_animated_billboard_direct_scatter_delta_volumes(&scatter, &direct).is_err()
        );
    }

    #[test]
    fn streamed_animated_billboard_scatter_requires_id45_factor() {
        let direct = animated_direct_delta_section_for([2, 1, 1]);
        let metadata = ShStreamSparseMetadata {
            section_id: SectionId::AnimatedDirectShDeltaVolumes as u32,
            internal_version: u32::from(
                postretro_level_format::animated_direct_sh_delta_volumes::ANIMATED_DIRECT_SH_DELTA_VOLUMES_VERSION,
            ),
            affinity_dims: direct.affinity_dims,
            tile_dimension: direct.tile_dimension,
            tile_border: direct.tile_border,
            valid_probe_masks: direct.valid_probe_masks.clone(),
            cell_levels: direct.cell_levels.clone(),
            affinity_offsets: direct.affinity_offsets.clone(),
            affinity_lights: direct.affinity_lights.clone(),
            animation_descriptor_indices: direct.animation_descriptor_indices.clone(),
        };
        let mut scatter = animated_billboard_direct_scatter_delta_section_for(&direct);
        assert!(
            validate_animated_billboard_direct_scatter_against_metadata(&scatter, &metadata)
                .is_ok()
        );

        scatter.affinity_factor = direct.affinity_factor + 1;
        assert!(
            validate_animated_billboard_direct_scatter_against_metadata(&scatter, &metadata)
                .is_err()
        );
    }

    #[test]
    fn validate_delta_sh_accepts_matching_dims() {
        let base_dims = [8u32, 5, 1];
        let mut section = delta_section_for(expected_affinity_dims(base_dims, AFFINITY_FACTOR));
        let mut base = base_octahedral_section(base_dims);
        for probe in &mut base.probes {
            probe.validity = 1;
        }
        section.valid_probe_masks = (0..section.affinity_cell_count())
            .map(|cell| valid_probe_mask_for_affinity_cell(&base, section.affinity_dims, cell))
            .collect();
        assert!(validate_delta_sh(&section, Some(&base)).is_ok());
    }

    #[test]
    fn validate_delta_sh_rejects_descriptor_that_disagrees_with_id34_validity() {
        let base_dims = [4u32, 4, 4];
        let mut section = delta_section_for(expected_affinity_dims(base_dims, AFFINITY_FACTOR));
        // The descriptor and payload agree with one another (one compact tile),
        // but not with the all-valid id-34 metadata. This must fail before any
        // renderer buffer sizing can derive a tail from the wrong mask.
        section.valid_probe_masks = vec![1];
        section.delta_subblocks = vec![0; DEFAULT_DELTA_PROBE_F16_STRIDE];
        let mut base = base_octahedral_section(base_dims);
        for probe in &mut base.probes {
            probe.validity = 1;
        }

        let error = validate_delta_sh(&section, Some(&base)).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("DeltaShVolumes"));
        assert!(message.contains("id 34"));
        assert!(message.contains("recompile"));
    }

    #[test]
    fn validate_direct_sh_delta_accepts_selection_indices() {
        let direct = minimal_direct_sh_volume_section();
        let section = direct_delta_section_for(
            expected_affinity_dims(direct.grid_dimensions, AFFINITY_FACTOR),
            vec![0, 1],
        );
        let base = base_octahedral_section_for_direct(&direct);

        assert!(validate_direct_sh_delta(&section, &direct, &base, 2).is_ok());
    }

    #[test]
    fn validate_direct_sh_delta_rejects_alpha_light_indices() {
        let direct = minimal_direct_sh_volume_section();
        let section = direct_delta_section_for(
            expected_affinity_dims(direct.grid_dimensions, AFFINITY_FACTOR),
            vec![0, 2],
        );
        let base = base_octahedral_section_for_direct(&direct);

        let err = validate_direct_sh_delta(&section, &direct, &base, 2).unwrap_err();

        assert!(
            err.to_string().contains("selection index 2 out of range"),
            "expected selection-index validation error, got {err:?}",
        );
    }

    #[test]
    fn validate_direct_sh_delta_rejects_missing_selected_light_coverage() {
        let direct = minimal_direct_sh_volume_section();
        let section = direct_delta_section_for(
            expected_affinity_dims(direct.grid_dimensions, AFFINITY_FACTOR),
            vec![0],
        );
        let base = base_octahedral_section_for_direct(&direct);

        let err = validate_direct_sh_delta(&section, &direct, &base, 2).unwrap_err();

        assert!(
            err.to_string()
                .contains("missing usable delta entry for selected light index 1"),
            "expected missing selected-light coverage error, got {err:?}",
        );
    }

    /// An AlphaLights record as the compiler writes an area light: centroid
    /// origin, reach as range, InverseSquared, zero cone fields, baked only.
    fn area_alpha_light_record() -> postretro_level_format::alpha_lights::AlphaLightRecord {
        postretro_level_format::alpha_lights::AlphaLightRecord {
            origin: [2.0, 3.5, -1.25],
            light_type: AlphaLightType::Area,
            intensity: 300.0,
            color: [1.0, 0.5, 0.25],
            falloff_model: AlphaFalloffModel::InverseSquared,
            falloff_range: 16.0,
            cone_angle_inner: 0.0,
            cone_angle_outer: 0.0,
            cone_direction: [0.0, 0.0, 0.0],
            is_dynamic: false,
            casts_entity_shadows: false,
            leaf_index: ALPHA_LIGHT_LEAF_UNASSIGNED,
            shadow_type: AlphaShadowType::StaticLightMap,
        }
    }

    #[test]
    fn convert_alpha_lights_keeps_an_area_record_as_a_placeholder_at_its_index() {
        let mut alpha = sample_alpha_lights();
        alpha.lights.insert(1, area_alpha_light_record());
        let lights = convert_alpha_lights(alpha).expect("an area record loads");
        let types: Vec<LightType> = lights.iter().map(|l| l.light_type).collect();
        assert_eq!(
            types,
            [
                LightType::Point,
                LightType::Area,
                LightType::Spot,
                LightType::Directional
            ]
        );
        let area = &lights[1];
        assert_eq!(area.origin, [2.0, 3.5, -1.25]);
        assert_eq!(area.falloff_range, 16.0);
        assert_eq!(area.falloff_model, FalloffModel::InverseSquared);
        assert!(!area.is_dynamic && !area.casts_entity_shadows);
        assert_eq!(area.cell_index, ALPHA_LIGHT_LEAF_UNASSIGNED);
    }

    #[test]
    fn convert_alpha_lights_rejects_a_dynamic_sdf_or_shadow_casting_area_record() {
        let corrupt: [fn(&mut postretro_level_format::alpha_lights::AlphaLightRecord); 3] = [
            |r| r.is_dynamic = true,
            |r| r.shadow_type = AlphaShadowType::Sdf,
            |r| r.casts_entity_shadows = true,
        ];
        for corrupt in corrupt {
            let mut alpha = sample_alpha_lights();
            let mut area = area_alpha_light_record();
            corrupt(&mut area);
            alpha.lights.insert(1, area);
            let err = convert_alpha_lights(alpha).unwrap_err().to_string();
            assert!(
                err.contains("light 1 is an area light"),
                "expected a rejection naming the area light, got {err}",
            );
        }
    }

    #[test]
    fn validate_entity_shadow_lights_rejects_an_area_light() {
        let mut alpha = sample_alpha_lights();
        alpha.lights.insert(1, area_alpha_light_record());
        let lights = convert_alpha_lights(alpha).expect("an area record loads");
        let err = validate_entity_shadow_light_selection(&[1], &lights).unwrap_err();
        assert!(
            err.to_string().contains("references an area light"),
            "expected an area-light rejection, got {err:?}",
        );
        assert!(validate_entity_shadow_light_selection(&[0], &lights).is_ok());
    }

    #[test]
    fn validate_entity_shadow_lights_accepts_static_lightmap_point_or_spot() {
        let lights = convert_alpha_lights(sample_alpha_lights()).expect("no area records");

        assert!(validate_entity_shadow_light_selection(&[0], &lights).is_ok());
    }

    #[test]
    fn validate_entity_shadow_lights_rejects_dynamic_directional_and_sdf_lights() {
        let mut alpha = sample_alpha_lights();
        alpha.lights[0].shadow_type = AlphaShadowType::Sdf;
        let lights = convert_alpha_lights(alpha).expect("no area records");

        let sdf = validate_entity_shadow_light_selection(&[0], &lights).unwrap_err();
        assert!(
            sdf.to_string().contains("static_light_map"),
            "expected SDF contributor rejection, got {sdf:?}",
        );

        let dynamic = validate_entity_shadow_light_selection(&[1], &lights).unwrap_err();
        assert!(
            dynamic.to_string().contains("dynamic-tier"),
            "expected dynamic-tier rejection, got {dynamic:?}",
        );

        let directional = validate_entity_shadow_light_selection(&[2], &lights).unwrap_err();
        assert!(
            directional.to_string().contains("directional"),
            "expected directional rejection, got {directional:?}",
        );
    }

    #[test]
    fn validate_delta_sh_rejects_wrong_affinity_factor() {
        let base_dims = [8u32, 8, 8];
        let mut section = delta_section_for(expected_affinity_dims(base_dims, AFFINITY_FACTOR));
        section.affinity_factor = AFFINITY_FACTOR + 1;
        let base = base_octahedral_section(base_dims);
        let err = validate_delta_sh(&section, Some(&base)).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::DeltaShAffinityFactorMismatch { .. }),
            "expected affinity-factor error, got {err:?}"
        );
    }

    #[test]
    fn validate_delta_sh_rejects_affinity_dims_mismatch() {
        let base_dims = [8u32, 8, 8]; // expected affinity dims [2,2,2]
        // Build a section whose affinity_dims disagree with the base grid.
        let section = delta_section_for([3, 2, 2]);
        let base = base_octahedral_section(base_dims);
        let err = validate_delta_sh(&section, Some(&base)).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::DeltaShAffinityDimsMismatch { .. }),
            "expected affinity-dims error, got {err:?}"
        );
    }

    #[test]
    fn validate_delta_sh_rejects_tile_geometry_mismatch() {
        let base_dims = [8u32, 5, 1];
        let mut section = delta_section_for(expected_affinity_dims(base_dims, AFFINITY_FACTOR));
        section.tile_dimension += 2;
        let base = base_octahedral_section(base_dims);
        let err = validate_delta_sh(&section, Some(&base)).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::DeltaShTileGeometryMismatch { .. }),
            "expected tile-geometry error, got {err:?}"
        );
    }

    #[test]
    fn validate_delta_sh_rejects_missing_base_volume() {
        let section = delta_section_for([2, 2, 2]);
        let err = validate_delta_sh(&section, None).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::DeltaShMissingBaseVolume),
            "expected missing-base error, got {err:?}"
        );
    }

    fn simple_face_meta() -> FaceMeta {
        FaceMeta {
            leaf_index: 0,
            texture_index: None,
            texture_dimensions: (64, 64),
            texture_name: String::new(),
            material: Material::Default,
        }
    }

    fn empty_bvh() -> BvhTree {
        BvhTree {
            nodes: vec![],
            leaves: vec![],
            root_node_index: 0,
        }
    }

    fn simple_cell(
        bounds_min: Vec3,
        bounds_max: Vec3,
        face_start: u32,
        face_count: u32,
        is_solid: bool,
    ) -> CellData {
        CellData {
            bounds_min,
            bounds_max,
            face_start,
            face_count,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid,
            is_exterior: false,
            is_drawable: !is_solid && face_count > 0,
        }
    }

    fn two_leaf_world() -> LevelWorld {
        LevelWorld {
            vertices: vec![],
            indices: vec![],
            face_meta: vec![],
            cells: vec![
                simple_cell(
                    Vec3::new(0.0, -100.0, -100.0),
                    Vec3::new(100.0, 100.0, 100.0),
                    0,
                    1,
                    false,
                ),
                simple_cell(
                    Vec3::new(-100.0, -100.0, -100.0),
                    Vec3::new(0.0, 100.0, 100.0),
                    1,
                    1,
                    false,
                ),
            ],
            cell_portal_refs: vec![],
            cell_locator_root: CellLocatorChild::Node(0),
            cell_locator_nodes: vec![CellLocatorNodeData {
                plane_normal: Vec3::X,
                plane_distance: 0.0,
                front: CellLocatorChild::Cell(0),
                back: CellLocatorChild::Cell(1),
            }],
            portals: vec![],
            has_portals: false,
            portal_planes: Default::default(),
            cell_visibility: None,
            texture_names: vec![],
            texture_cache_keys: TextureCacheKeysSection { keys: vec![] },
            emissive: EmissiveSection::default(),
            area_glow: AreaGlowSection::default(),
            surface_classes: SurfaceClassSection::default(),
            sky: None,
            bvh: empty_bvh(),
            lights: vec![],
            light_influences: vec![],
            sh_volume: None,
            sh_storage: ShStorage::Legacy,
            probe_depth_tiles: None,
            mover_probe_channel: None,
            lightmap: None,
            lightmap_mode: LightmapMode::Shadowed,
            sdf_atlas: None,
            chunk_light_list: None,
            animated_light_chunks: None,
            animated_light_weight_maps: None,
            delta_sh_volumes: None,
            direct_sh_volume: None,
            direct_sh_delta_volumes: None,
            animated_direct_sh_delta_volumes: None,
            billboard_direct_scatter_volume: None,
            animated_billboard_direct_scatter_delta_volumes: None,
            entity_shadow_lights: Vec::new(),
            shadowmask_atlas: None,
            vertex_spec_owners: Vec::new(),
            vertex_emissive_volumes: Vec::new(),
            gpu_lighting_payloads: Default::default(),
            lightmap_storage: Default::default(),
            data_script: None,
            map_entities: Vec::new(),
            kinematic_geometry: KinematicGeometry::default(),
            trigger_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            teleporters: TeleportersSection::default(),
            #[cfg(feature = "load-prl")]
            ghost_links: GhostLinksSection::default(),
            #[cfg(feature = "load-prl")]
            seams: SeamsSection::default(),
            #[cfg(feature = "load-prl")]
            seam_windows: None,
            #[cfg(feature = "load-prl")]
            blocking_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            assemblies: AssembliesSection::default(),
            fog_volumes: Vec::new(),
            fog_pixel_scale: 4,
            environment_volumes: EnvironmentVolumesSection::default(),
            environment_push_forces: Vec::new(),
            reflection_probes: None,
            reflection_probe_streaming: Default::default(),
            reflection_probe_stream: None,
            fog_cell_masks: None,
            navmesh: None,
            cell_draw_index: None,
            cluster_directory: None,
            cell_residency_set: None,
            prl_read_counters: None,
        }
    }

    #[test]
    fn locate_cell_front_side() {
        let world = two_leaf_world();
        assert_eq!(world.locate_cell(Vec3::new(10.0, 0.0, 0.0)), 0);
    }

    #[test]
    fn locate_cell_back_side() {
        let world = two_leaf_world();
        assert_eq!(world.locate_cell(Vec3::new(-10.0, 0.0, 0.0)), 1);
    }

    #[test]
    fn locate_cell_on_plane_goes_front() {
        let world = two_leaf_world();
        assert_eq!(world.locate_cell(Vec3::ZERO), 0);
    }

    #[test]
    fn locate_cell_returns_expected_probe_cells() {
        let world = two_leaf_world();
        for (probe, expected) in [
            (Vec3::new(10.0, 0.0, 0.0), 0),
            (Vec3::new(-10.0, 0.0, 0.0), 1),
            (Vec3::ZERO, 0),
        ] {
            assert_eq!(world.locate_cell(probe), expected);
        }
    }

    #[test]
    fn trace_locate_cell_reports_descent_path_and_result() {
        let world = two_leaf_world();
        let trace = world.trace_locate_cell(Vec3::new(-10.0, 0.0, 0.0));

        assert_eq!(trace.root, CellLocatorChild::Node(0));
        assert_eq!(trace.result_cell, 1);
        assert_eq!(trace.steps.len(), 1);
        assert_eq!(trace.steps[0].node_index, 0);
        assert!(trace.steps[0].signed_distance < 0.0);
        assert_eq!(trace.steps[0].selected_side, CellLocatorSide::Back);
        assert_eq!(trace.steps[0].selected_child, CellLocatorChild::Cell(1));
    }

    #[test]
    fn locate_cell_single_cell_tree() {
        let world = LevelWorld {
            vertices: vec![],
            indices: vec![],
            face_meta: vec![],
            cells: vec![simple_cell(
                Vec3::splat(-100.0),
                Vec3::splat(100.0),
                0,
                0,
                false,
            )],
            cell_portal_refs: vec![],
            cell_locator_root: CellLocatorChild::Cell(0),
            cell_locator_nodes: vec![],
            portals: vec![],
            has_portals: false,
            portal_planes: Default::default(),
            cell_visibility: None,
            texture_names: vec![],
            texture_cache_keys: TextureCacheKeysSection { keys: vec![] },
            emissive: EmissiveSection::default(),
            area_glow: AreaGlowSection::default(),
            surface_classes: SurfaceClassSection::default(),
            sky: None,
            bvh: empty_bvh(),
            lights: vec![],
            light_influences: vec![],
            sh_volume: None,
            sh_storage: ShStorage::Legacy,
            probe_depth_tiles: None,
            mover_probe_channel: None,
            lightmap: None,
            lightmap_mode: LightmapMode::Shadowed,
            sdf_atlas: None,
            chunk_light_list: None,
            animated_light_chunks: None,
            animated_light_weight_maps: None,
            delta_sh_volumes: None,
            direct_sh_volume: None,
            direct_sh_delta_volumes: None,
            animated_direct_sh_delta_volumes: None,
            billboard_direct_scatter_volume: None,
            animated_billboard_direct_scatter_delta_volumes: None,
            entity_shadow_lights: Vec::new(),
            shadowmask_atlas: None,
            vertex_spec_owners: Vec::new(),
            vertex_emissive_volumes: Vec::new(),
            gpu_lighting_payloads: Default::default(),
            lightmap_storage: Default::default(),
            data_script: None,
            map_entities: Vec::new(),
            kinematic_geometry: KinematicGeometry::default(),
            trigger_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            teleporters: TeleportersSection::default(),
            #[cfg(feature = "load-prl")]
            ghost_links: GhostLinksSection::default(),
            #[cfg(feature = "load-prl")]
            seams: SeamsSection::default(),
            #[cfg(feature = "load-prl")]
            seam_windows: None,
            #[cfg(feature = "load-prl")]
            blocking_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            assemblies: AssembliesSection::default(),
            fog_volumes: Vec::new(),
            fog_pixel_scale: 4,
            environment_volumes: EnvironmentVolumesSection::default(),
            environment_push_forces: Vec::new(),
            reflection_probes: None,
            reflection_probe_streaming: Default::default(),
            reflection_probe_stream: None,
            fog_cell_masks: None,
            navmesh: None,
            cell_draw_index: None,
            cluster_directory: None,
            cell_residency_set: None,
            prl_read_counters: None,
        };
        assert_eq!(world.locate_cell(Vec3::new(50.0, 50.0, 50.0)), 0);
    }

    #[test]
    fn spawn_position_centers_non_solid_cells() {
        let world = LevelWorld {
            vertices: vec![],
            indices: vec![],
            face_meta: vec![simple_face_meta()],
            cells: vec![
                simple_cell(Vec3::ZERO, Vec3::splat(10.0), 0, 1, false),
                simple_cell(Vec3::ZERO, Vec3::ZERO, 0, 0, true),
            ],
            cell_portal_refs: vec![],
            cell_locator_root: CellLocatorChild::Cell(0),
            cell_locator_nodes: vec![],
            portals: vec![],
            has_portals: false,
            portal_planes: Default::default(),
            cell_visibility: None,
            texture_names: vec![],
            texture_cache_keys: TextureCacheKeysSection { keys: vec![] },
            emissive: EmissiveSection::default(),
            area_glow: AreaGlowSection::default(),
            surface_classes: SurfaceClassSection::default(),
            sky: None,
            bvh: empty_bvh(),
            lights: vec![],
            light_influences: vec![],
            sh_volume: None,
            sh_storage: ShStorage::Legacy,
            probe_depth_tiles: None,
            mover_probe_channel: None,
            lightmap: None,
            lightmap_mode: LightmapMode::Shadowed,
            sdf_atlas: None,
            chunk_light_list: None,
            animated_light_chunks: None,
            animated_light_weight_maps: None,
            delta_sh_volumes: None,
            direct_sh_volume: None,
            direct_sh_delta_volumes: None,
            animated_direct_sh_delta_volumes: None,
            billboard_direct_scatter_volume: None,
            animated_billboard_direct_scatter_delta_volumes: None,
            entity_shadow_lights: Vec::new(),
            shadowmask_atlas: None,
            vertex_spec_owners: Vec::new(),
            vertex_emissive_volumes: Vec::new(),
            gpu_lighting_payloads: Default::default(),
            lightmap_storage: Default::default(),
            data_script: None,
            map_entities: Vec::new(),
            kinematic_geometry: KinematicGeometry::default(),
            trigger_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            teleporters: TeleportersSection::default(),
            #[cfg(feature = "load-prl")]
            ghost_links: GhostLinksSection::default(),
            #[cfg(feature = "load-prl")]
            seams: SeamsSection::default(),
            #[cfg(feature = "load-prl")]
            seam_windows: None,
            #[cfg(feature = "load-prl")]
            blocking_volumes: Vec::new(),
            #[cfg(feature = "load-prl")]
            assemblies: AssembliesSection::default(),
            fog_volumes: Vec::new(),
            fog_pixel_scale: 4,
            environment_volumes: EnvironmentVolumesSection::default(),
            environment_push_forces: Vec::new(),
            reflection_probes: None,
            reflection_probe_streaming: Default::default(),
            reflection_probe_stream: None,
            fog_cell_masks: None,
            navmesh: None,
            cell_draw_index: None,
            cluster_directory: None,
            cell_residency_set: None,
            prl_read_counters: None,
        };

        let spawn = world.spawn_position();
        assert!((spawn - Vec3::splat(5.0)).length() < 0.01);
    }

    #[test]
    fn load_prl_missing_file_returns_file_not_found() {
        let result = load_prl("nonexistent/path/to/map.prl");
        assert!(matches!(result.unwrap_err(), PrlLoadError::FileNotFound(_)));
    }

    // --- Round-trip helpers ---

    fn sample_vertex(x: f32) -> Vertex {
        Vertex::new(
            [x, 0.0, 0.0],
            [0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            true,
            [0.0, 0.0],
            0,
        )
    }

    fn sample_geometry() -> GeometrySection {
        GeometrySection {
            vertices: vec![
                sample_vertex(0.0),
                sample_vertex(1.0),
                sample_vertex(1.5),
                sample_vertex(10.0),
                sample_vertex(11.0),
                sample_vertex(11.5),
            ],
            indices: vec![0, 1, 2, 3, 4, 5],
            faces: vec![
                FormatFaceMeta {
                    leaf_index: 0,
                    texture_index: NO_TEXTURE,
                },
                FormatFaceMeta {
                    leaf_index: 1,
                    texture_index: NO_TEXTURE,
                },
            ],
        }
    }

    fn empty_geometry() -> GeometrySection {
        GeometrySection {
            vertices: Vec::new(),
            indices: Vec::new(),
            faces: Vec::new(),
        }
    }

    fn sample_bvh_section() -> BvhSection {
        // Minimal valid BVH: one internal root + two leaves.
        BvhSection {
            nodes: vec![
                FormatBvhNode {
                    aabb_min: [0.0, 0.0, 0.0],
                    skip_index: 3,
                    aabb_max: [12.0, 2.0, 2.0],
                    left_child_or_leaf_index: 0,
                    flags: 0,
                    _padding: 0,
                },
                FormatBvhNode {
                    aabb_min: [0.0, 0.0, 0.0],
                    skip_index: 2,
                    aabb_max: [2.0, 2.0, 2.0],
                    left_child_or_leaf_index: 0,
                    flags: BVH_NODE_FLAG_LEAF,
                    _padding: 0,
                },
                FormatBvhNode {
                    aabb_min: [9.0, 0.0, 0.0],
                    skip_index: 3,
                    aabb_max: [12.0, 2.0, 2.0],
                    left_child_or_leaf_index: 1,
                    flags: BVH_NODE_FLAG_LEAF,
                    _padding: 0,
                },
            ],
            leaves: vec![
                FormatBvhLeaf {
                    aabb_min: [0.0, 0.0, 0.0],
                    material_bucket_id: 0,
                    aabb_max: [2.0, 2.0, 2.0],
                    index_offset: 0,
                    index_count: 3,
                    cell_id: 0,
                    chunk_range_start: 0,
                    chunk_range_count: 0,
                },
                FormatBvhLeaf {
                    aabb_min: [9.0, 0.0, 0.0],
                    material_bucket_id: 0,
                    aabb_max: [12.0, 2.0, 2.0],
                    index_offset: 3,
                    index_count: 3,
                    cell_id: 1,
                    chunk_range_start: 0,
                    chunk_range_count: 0,
                },
            ],
            root_node_index: 0,
        }
    }

    /// `sections` as written, plus Emissive (id 60) and SurfaceClass (id 64)
    /// when they name none: a fixture that omits another required section still
    /// reaches its check.
    fn write_prl_fixture_raw(
        mut sections: Vec<prl_format::SectionBlob>,
        name: &str,
    ) -> std::path::PathBuf {
        crate::prl_load_test_fixtures::complete_texture_table_sections(&mut sections);
        let tmp = std::env::temp_dir().join(name);
        let mut file = std::fs::File::create(&tmp).unwrap();
        prl_format::write_prl(&mut file, &sections).unwrap();
        tmp
    }

    fn write_prl_fixture(sections: Vec<prl_format::SectionBlob>, name: &str) -> std::path::PathBuf {
        write_prl_fixture_raw(complete_prl_fixture_sections(sections), name)
    }

    /// Fill in every section a current PRL always carries and the fixture
    /// did not supply.
    fn complete_prl_fixture_sections(
        mut sections: Vec<prl_format::SectionBlob>,
    ) -> Vec<prl_format::SectionBlob> {
        if !sections
            .iter()
            .any(|section| section.section_id == SectionId::EnvironmentVolumes as u32)
        {
            sections.push(environment_volumes_blob(
                &EnvironmentVolumesSection::default(),
            ));
        }
        if !sections
            .iter()
            .any(|section| section.section_id == SectionId::Cells as u32)
        {
            sections.push(default_cells_blob());
        }
        if !sections
            .iter()
            .any(|section| section.section_id == SectionId::CellLocator as u32)
        {
            sections.push(default_cell_locator_blob());
        }
        let fixture_bvh_has_leaves = sections
            .iter()
            .find(|section| section.section_id == SectionId::Bvh as u32)
            .and_then(|section| BvhSection::from_bytes(&section.data).ok())
            .is_some_and(|section| !section.leaves.is_empty());
        if fixture_bvh_has_leaves
            && !sections
                .iter()
                .any(|section| section.section_id == SectionId::CellDrawIndex as u32)
        {
            sections.push(default_cell_draw_index_blob());
        }
        if !sections
            .iter()
            .any(|section| section.section_id == SectionId::OctahedralShVolume as u32)
        {
            if let Some(direct) = sections
                .iter()
                .find(|section| section.section_id == SectionId::DirectShVolume as u32)
                .and_then(|section| DirectShVolumeSection::from_bytes(&section.data).ok())
            {
                sections.push(octahedral_sh_volume_blob(
                    base_octahedral_section_for_direct(&direct),
                ));
            } else {
                sections.push(default_octahedral_sh_volume_blob());
            }
        }
        sections
    }

    fn environment_volumes_blob(section: &EnvironmentVolumesSection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::EnvironmentVolumes as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn geometry_blob(section: GeometrySection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::Geometry as u32,
            version: GEOMETRY_CONTAINER_VERSION,
            data: section.to_bytes(),
        }
    }

    fn bvh_blob(section: BvhSection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::Bvh as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn default_cells_blob() -> prl_format::SectionBlob {
        let section = CellsSection {
            cells: vec![
                CellRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 0,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
                CellRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 1,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
            ],
            portal_refs: Vec::new(),
        };
        cells_blob(section)
    }

    fn cells_blob(section: CellsSection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::Cells as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn default_cell_locator_blob() -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::CellLocator as u32,
            version: 1,
            data: two_leaf_locator_section(5.0).to_bytes(),
        }
    }

    fn default_cell_draw_index_blob() -> prl_format::SectionBlob {
        let section = postretro_level_format::cell_draw_index::CellDrawIndexSection {
            cell_count: 2,
            span_count: 2,
            cell_span_offset: vec![0, 1, 2],
            spans: vec![
                postretro_level_format::cell_draw_index::Span {
                    leaf_start: 0,
                    leaf_count: 1,
                },
                postretro_level_format::cell_draw_index::Span {
                    leaf_start: 1,
                    leaf_count: 1,
                },
            ],
        };
        prl_format::SectionBlob {
            section_id: SectionId::CellDrawIndex as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn default_octahedral_sh_volume_blob() -> prl_format::SectionBlob {
        let section = OctahedralShVolumeSection {
            grid_origin: [0.0; 3],
            cell_size: [1.0; 3],
            grid_dimensions: [0, 0, 0],
            probe_stride: postretro_level_format::sh_volume::OCTAHEDRAL_PROBE_STRIDE,
            tile_dimension: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions: [0, 0],
            layer_count: 0,
            tiles_per_layer: 0,
            atlas_tiles_per_row: 0,
            probes: Vec::new(),
            irradiance_format: postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H,
            compact_atlas: Vec::new(),
            animation_descriptors: Vec::new(),
            slot_for_map_light: Vec::new(),
        };
        octahedral_sh_volume_blob(section)
    }

    fn octahedral_sh_volume_blob(section: OctahedralShVolumeSection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::OctahedralShVolume as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn minimal_direct_sh_volume_section() -> DirectShVolumeSection {
        use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
        use postretro_level_format::octahedral::irradiance_atlas_array_layout;

        let grid = [1, 1, 1];
        let tile_dimension = DEFAULT_IRRADIANCE_TILE_DIMENSION;
        let layout = irradiance_atlas_array_layout(grid, tile_dimension, 8192).unwrap();
        let atlas_dimensions = [layout.atlas_width, layout.atlas_height];
        let padded_w = atlas_dimensions[0].div_ceil(4) * 4;
        let padded_h = atlas_dimensions[1].div_ceil(4) * 4;
        let atlas_len = layout.layer_count as usize * (padded_w / 4 * padded_h / 4) as usize * 16;

        DirectShVolumeSection {
            grid_origin: [0.0; 3],
            cell_size: [1.0; 3],
            grid_dimensions: grid,
            tile_dimension,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions,
            layer_count: layout.layer_count,
            tiles_per_layer: layout.tiles_per_layer,
            atlas_tiles_per_row: layout.atlas_tiles_per_row,
            irradiance_format: IRRADIANCE_FORMAT_BC6H,
            atlas: vec![0; atlas_len],
        }
    }

    fn direct_sh_volume_blob(section: DirectShVolumeSection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::DirectShVolume as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn entity_shadow_lights_blob(indices: Vec<u32>) -> prl_format::SectionBlob {
        let section = postretro_level_format::entity_shadow_lights::EntityShadowLightsSection {
            light_indices: indices,
        };
        prl_format::SectionBlob {
            section_id: SectionId::EntityShadowLights as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    /// An id-22 section of `Rgba16Float` cell blocks at these extents (each a
    /// multiple of 4), one per cell in order, with distinct bytes per block.
    fn lightmap_section(
        extents: &[(u16, u16)],
    ) -> postretro_level_format::lightmap::LightmapSection {
        use postretro_level_format::lightmap::{
            DIRECTION_TEXEL_BYTES, IRRADIANCE_FORMAT_RGBA16F, IRRADIANCE_TEXEL_BYTES,
            LightmapBlock, LightmapMode, LightmapSection,
        };
        LightmapSection {
            direction_texel_scale: 2,
            irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
            mode: LightmapMode::Shadowed,
            blocks: extents
                .iter()
                .enumerate()
                .map(|(cell, &(width, height))| {
                    let texels = usize::from(width) * usize::from(height);
                    LightmapBlock {
                        codec: postretro_level_format::coded_plane::BlockCodec::Raw,
                        cell_id: cell as u32,
                        width,
                        height,
                        irradiance: vec![cell as u8; texels * IRRADIANCE_TEXEL_BYTES],
                        direction: vec![255 - cell as u8; texels / 4 * DIRECTION_TEXEL_BYTES],
                    }
                })
                .collect(),
        }
    }

    fn lightmap_blob(extents: &[(u16, u16)]) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::Lightmap as u32,
            version: 1,
            data: lightmap_section(extents).to_bytes(),
        }
    }

    /// An id-42 section pairing [`lightmap_section`] of the same extents, with
    /// one owner entry per face of the Geometry it loads beside.
    fn shadowmask_section(
        extents: &[(u16, u16)],
        owners: Vec<postretro_level_format::shadowmask_atlas::FaceOwners>,
    ) -> postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection {
        use postretro_level_format::shadowmask_atlas::{ShadowmaskAtlasSection, group_plane_len};
        let blocks = extents
            .iter()
            .enumerate()
            .map(|(block, &(width, height))| {
                let len = group_plane_len(u32::from(width), u32::from(height)).unwrap() as usize;
                [
                    (0..len).map(|t| (t + block) as u8).collect(),
                    (0..len).map(|t| (t * 3 + block) as u8).collect(),
                ]
            })
            .collect();
        ShadowmaskAtlasSection::whole_block(owners, blocks, extents.iter().copied())
    }

    /// [`sample_geometry`]'s two faces, owned by [`sample_alpha_lights`]'s two
    /// static lights (spec indices 0 and 1; the dynamic spot has none).
    fn sample_face_owners() -> Vec<postretro_level_format::shadowmask_atlas::FaceOwners> {
        use postretro_level_format::shadowmask_atlas::SHADOWMASK_OWNER_EMPTY as E;
        vec![[0, 1, E, E], [1, E, E, E]]
    }

    fn shadowmask_blob(
        section: postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection,
    ) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::ShadowmaskAtlas as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn delta_sh_volume_blob(section: DeltaShVolumesSection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::DeltaShVolumes as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn direct_sh_delta_blob(section: DirectShDeltaVolumesSection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::DirectShDeltaVolumes as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn animated_direct_sh_delta_blob(
        section: AnimatedDirectShDeltaVolumesSection,
    ) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::AnimatedDirectShDeltaVolumes as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn billboard_direct_scatter_blob(
        section: BillboardDirectScatterVolumeSection,
    ) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::BillboardDirectScatterVolume as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn animated_billboard_direct_scatter_delta_blob(
        section: AnimatedBillboardDirectScatterDeltaVolumesSection,
    ) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::AnimatedBillboardDirectScatterDeltaVolumes as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn cluster_directory_blob(section: ClusterDirectorySection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::ClusterDirectory as u32,
            version: CLUSTER_DIRECTORY_CONTAINER_VERSION,
            data: section.try_to_bytes().unwrap(),
        }
    }

    fn default_fog_volumes_blob() -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::FogVolumes as u32,
            version: 1,
            data: FogVolumesSection::default().to_bytes(),
        }
    }

    fn fog_volumes_blob_with_count(count: usize) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::FogVolumes as u32,
            version: 1,
            data: FogVolumesSection {
                pixel_scale: 4,
                volumes: vec![FogVolumeRecord::default(); count],
            }
            .to_bytes(),
        }
    }

    fn default_texture_cache_keys_blob() -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::TextureCacheKeys as u32,
            version: 1,
            data: TextureCacheKeysSection::default().to_bytes(),
        }
    }

    fn two_leaf_locator_section(plane_distance: f32) -> CellLocatorSection {
        CellLocatorSection {
            root: FormatCellLocatorChild::Node(0),
            nodes: vec![CellLocatorNodeRecord {
                plane_normal: [1.0, 0.0, 0.0],
                plane_distance,
                front: FormatCellLocatorChild::Cell(0),
                back: FormatCellLocatorChild::Cell(1),
            }],
        }
    }

    #[test]
    fn load_prl_takes_level_gravity_and_volume_records_from_environment_section() {
        use postretro_level_format::environment_volumes::{
            EnvironmentBrush, EnvironmentPlane, EnvironmentVolumeRecord,
        };
        let plane = |normal: [f32; 3], distance: f32| EnvironmentPlane { normal, distance };
        let environment = EnvironmentVolumesSection {
            level_gravity: 4.0,
            ai_wake_lead: None,
            corpse_budget: None,
            volumes: vec![EnvironmentVolumeRecord {
                source_entity: 3,
                priority: 2,
                gravity: Some(-2.0),
                push: None,
                fluid: "water".to_string(),
                brushes: vec![EnvironmentBrush {
                    aabb_min: [0.0; 3],
                    aabb_max: [1.0; 3],
                    planes: vec![
                        plane([1.0, 0.0, 0.0], 1.0),
                        plane([-1.0, 0.0, 0.0], 0.0),
                        plane([0.0, 1.0, 0.0], 1.0),
                        plane([0.0, -1.0, 0.0], 0.0),
                        plane([0.0, 0.0, 1.0], 1.0),
                        plane([0.0, 0.0, -1.0], 0.0),
                    ],
                }],
                surface_faces: Vec::new(),
            }],
        };
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            environment_volumes_blob(&environment),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_environment_volumes_section.prl");

        let world = load_prl(tmp.to_str().unwrap()).expect("a current PRL loads");

        assert_eq!(world.environment_volumes, environment);
        assert_eq!(world.environment_volumes.level_gravity, 4.0);
        let _ = std::fs::remove_file(&tmp);
    }

    fn push_and_fluid_environment() -> EnvironmentVolumesSection {
        use postretro_level_format::environment_volumes::{
            EnvironmentBrush, EnvironmentPlane, EnvironmentVolumeRecord,
        };
        let plane = |normal: [f32; 3], distance: f32| EnvironmentPlane { normal, distance };
        let brush = EnvironmentBrush {
            aabb_min: [0.0; 3],
            aabb_max: [1.0; 3],
            planes: vec![
                plane([1.0, 0.0, 0.0], 1.0),
                plane([-1.0, 0.0, 0.0], 0.0),
                plane([0.0, 1.0, 0.0], 1.0),
                plane([0.0, -1.0, 0.0], 0.0),
                plane([0.0, 0.0, 1.0], 1.0),
                plane([0.0, 0.0, -1.0], 0.0),
            ],
        };
        let record = |push: Option<[f32; 3]>, fluid: &str| EnvironmentVolumeRecord {
            source_entity: 1,
            priority: 0,
            gravity: None,
            push,
            fluid: fluid.to_string(),
            brushes: vec![brush.clone()],
            surface_faces: Vec::new(),
        };
        EnvironmentVolumesSection {
            level_gravity: -9.81,
            ai_wake_lead: None,
            corpse_budget: None,
            volumes: vec![
                record(None, "water"),
                record(Some([6.0, 0.0, 0.0]), ""),
                record(Some([0.0, 8.0, 0.0]), ""),
            ],
        }
    }

    fn load_with_push_forces(
        forces: Option<prl_format::SectionBlob>,
        name: &str,
    ) -> Result<LevelWorld, PrlLoadError> {
        let mut sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            environment_volumes_blob(&push_and_fluid_environment()),
        ];
        sections.extend(forces);
        let tmp = write_prl_fixture(sections, name);
        let world = load_prl(tmp.to_str().unwrap());
        let _ = std::fs::remove_file(&tmp);
        world
    }

    fn push_forces_blob(data: Vec<u8>) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::PushForces as u32,
            version: 1,
            data,
        }
    }

    fn reflection_probe_environment() -> EnvironmentVolumesSection {
        use postretro_level_format::environment_volumes::{
            EnvironmentSurfaceFace, EnvironmentSurfaceVertex,
        };
        let mut environment = push_and_fluid_environment();
        let vertex = |x: f32, z: f32| EnvironmentSurfaceVertex {
            position: [x, 1.0, z],
            uv: [x, z],
        };
        environment.volumes[0].surface_faces = vec![EnvironmentSurfaceFace {
            texture_index: 0,
            vertices: vec![vertex(0.0, 0.0), vertex(0.0, 1.0), vertex(1.0, 1.0)],
        }];
        environment
    }

    fn reflection_probes_section(
        binding: ReflectionProbeFluidBinding,
        roster_index: u32,
    ) -> ReflectionProbesSection {
        let mut lights = [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE];
        if roster_index != REFLECTION_PROBE_NO_LIGHT {
            lights[0] = ReflectionProbeLightShare {
                roster_index,
                reference: [1.0; 3],
                shares: [[0.5; 3]; REFLECTION_PROBE_LOBE_COUNT],
            };
        }
        ReflectionProbesSection {
            tile_border: 1,
            atlas_format: postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H,
            distance_format:
                postretro_level_format::reflection_probes::REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
            water: one_tile_class(),
            world: ReflectionProbeClassTiles::EMPTY,
            water_pool_bound: 0,
            world_pool_bound: 0,
            reflection_distance: REFLECTION_DISTANCE_METRES,
            probes: vec![ReflectionProbeRecord {
                source_entity: 1,
                box_min: [0.0; 3],
                box_max: [1.0, 2.0, 1.0],
                capture_point: [0.5, 1.002, 0.5],
                water_tile: 0,
                world_tile: REFLECTION_PROBE_NO_TILE,
                lights,
            }],
            fluid_bindings: vec![binding],
            world_bindings: Vec::new(),
            relation: ReflectionProbeRelation::default(),
        }
    }

    /// One 4² BC6H tile, mip 0 alone, with its distance tile.
    fn one_tile_class() -> ReflectionProbeClassTiles {
        ReflectionProbeClassTiles {
            tile_dimension: 4,
            colour_mip_count: 1,
            colour: vec![0; 16],
            distances: postretro_level_format::reflection_probes::reflection_probe_zero_distances(
                1, 4,
            ),
        }
    }

    /// `section` with its probe binding world `faces` too, through a
    /// world-face tile of its own.
    fn binding_world_faces(
        mut section: ReflectionProbesSection,
        faces: &[u32],
    ) -> ReflectionProbesSection {
        section.world_bindings = faces
            .iter()
            .map(|&face| ReflectionProbeWorldBinding { face, probe: 0 })
            .collect();
        section.probes[0].world_tile = 0;
        section.world = one_tile_class();
        section
    }

    fn load_with_reflection_probes(
        probes: Option<&ReflectionProbesSection>,
        name: &str,
    ) -> Result<LevelWorld, PrlLoadError> {
        let mut sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            environment_volumes_blob(&reflection_probe_environment()),
        ];
        sections.extend(probes.map(|section| prl_format::SectionBlob {
            section_id: SectionId::ReflectionProbes as u32,
            version: 1,
            data: section.to_bytes(),
        }));
        let tmp = write_prl_fixture(sections, name);
        let world = load_prl(tmp.to_str().unwrap());
        let _ = std::fs::remove_file(&tmp);
        world
    }

    const FIRST_FACE: ReflectionProbeFluidBinding = ReflectionProbeFluidBinding {
        volume: 0,
        face: 0,
        probe: 0,
    };

    fn reflection_probe_refusal(section: &ReflectionProbesSection, name: &str) -> String {
        match load_with_reflection_probes(Some(section), name) {
            Err(PrlLoadError::SectionValidation { section, message }) => {
                assert_eq!(section, "ReflectionProbes");
                message
            }
            other => panic!("expected a ReflectionProbes refusal, got {other:?}"),
        }
    }

    // A map built before section 54 existed, or one with no reflecting water,
    // loads with no probes.
    #[test]
    fn load_prl_without_a_reflection_probe_section_has_no_probes() {
        let world = load_with_reflection_probes(None, "postretro_test_no_reflection_probes.prl")
            .expect("a PRL without probes loads");
        assert!(world.reflection_probes.is_none());
    }

    #[test]
    fn load_prl_keeps_a_valid_reflection_probe_section_with_a_reserved_share_entry() {
        let section = reflection_probes_section(FIRST_FACE, REFLECTION_PROBE_NO_LIGHT);
        let world =
            load_with_reflection_probes(Some(&section), "postretro_test_reflection_probes.prl")
                .expect("a valid probe section loads");
        assert_eq!(world.reflection_probes, Some(section));
    }

    #[test]
    fn load_prl_refuses_a_reflection_probe_binding_past_the_volumes_or_faces() {
        let volume = reflection_probes_section(
            ReflectionProbeFluidBinding {
                volume: 3,
                ..FIRST_FACE
            },
            REFLECTION_PROBE_NO_LIGHT,
        );
        let message = reflection_probe_refusal(&volume, "postretro_test_probe_volume_past.prl");
        assert!(
            message.contains("volume 3, past the 3 environment volumes"),
            "{message}"
        );

        let face = reflection_probes_section(
            ReflectionProbeFluidBinding {
                face: 1,
                ..FIRST_FACE
            },
            REFLECTION_PROBE_NO_LIGHT,
        );
        let message = reflection_probe_refusal(&face, "postretro_test_probe_face_past.prl");
        assert!(
            message.contains("volume 0 face 1, past its 1 surface faces"),
            "{message}"
        );
    }

    // World bindings index Geometry (id 17), whose fixture holds two
    // faces; face 1 loads, face 2 refuses the level by name.
    #[test]
    fn load_prl_refuses_a_world_binding_past_the_geometry_faces() {
        let inside = binding_world_faces(
            reflection_probes_section(FIRST_FACE, REFLECTION_PROBE_NO_LIGHT),
            &[0, 1],
        );
        let world =
            load_with_reflection_probes(Some(&inside), "postretro_test_probe_world_faces.prl")
                .expect("world bindings inside id 17 load");
        assert_eq!(world.reflection_probes, Some(inside.clone()));

        let mut past = inside;
        past.world_bindings
            .push(ReflectionProbeWorldBinding { face: 2, probe: 0 });
        let message = reflection_probe_refusal(&past, "postretro_test_probe_world_face_past.prl");
        assert!(
            message.starts_with(
                "ReflectionProbesWorldFacePastGeometry: world binding 2 names face 2, past \
                 Geometry (id 17)'s 2 faces"
            ),
            "{message}"
        );
    }

    #[test]
    fn load_prl_refuses_a_reflection_probe_share_past_the_animated_light_roster() {
        let section = reflection_probes_section(FIRST_FACE, 0);
        let message = reflection_probe_refusal(&section, "postretro_test_probe_roster_past.prl");
        assert!(
            message.contains("animated light 0, past the 0-light roster"),
            "{message}"
        );
    }

    // A version-2 section (before six lobes, colour mips and world
    // bindings) and a version-3 one (before the per-class tiles and the cell
    // relation) are each refused by the named version error, naming a
    // re-bake.
    #[test]
    fn load_prl_refuses_a_version_two_or_three_reflection_probe_section() {
        for version in [2u16, 3] {
            load_prl_refuses_a_reflection_probe_section_at_version(version);
        }
    }

    fn load_prl_refuses_a_reflection_probe_section_at_version(version: u16) {
        let mut bytes = reflection_probes_section(FIRST_FACE, REFLECTION_PROBE_NO_LIGHT).to_bytes();
        bytes[0..2].copy_from_slice(&version.to_le_bytes());
        let mut sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            environment_volumes_blob(&reflection_probe_environment()),
        ];
        sections.push(prl_format::SectionBlob {
            section_id: SectionId::ReflectionProbes as u32,
            version: 1,
            data: bytes,
        });
        let tmp = write_prl_fixture(
            sections,
            &format!("postretro_test_probe_version_{version}.prl"),
        );
        let result = load_prl(tmp.to_str().unwrap());
        let _ = std::fs::remove_file(&tmp);
        match result {
            Err(PrlLoadError::SectionValidation { section, message }) => {
                assert_eq!(section, "ReflectionProbes");
                assert!(
                    message.starts_with(&format!(
                        "ReflectionProbesVersionMismatch: version {version}, expected 4"
                    )) && message.contains("re-bake the level"),
                    "{message}"
                );
            }
            other => panic!("expected a ReflectionProbes refusal, got {other:?}"),
        }
    }

    // Loader half: the relation names runtime cells, so the loader
    // checks it against Cells. A relation within the cell count loads; one
    // naming a cell at or past it fails the load naming the section.
    #[test]
    fn load_prl_refuses_a_reflection_probe_relation_naming_a_cell_past_the_cells() {
        let world = load_with_reflection_probes(None, "postretro_test_probe_relation_cells.prl")
            .expect("the fixture loads");
        let cell_count = world.cells.len();
        assert!(cell_count > 0, "the fixture has cells");
        let mut inside = reflection_probes_section(FIRST_FACE, REFLECTION_PROBE_NO_LIGHT);
        inside.relation = ReflectionProbeRelation {
            offsets: vec![0, 1],
            cells: vec![cell_count as u32 - 1],
        };
        let world =
            load_with_reflection_probes(Some(&inside), "postretro_test_probe_relation_inside.prl")
                .expect("a relation inside the cells loads");
        assert_eq!(world.reflection_probes, Some(inside.clone()));

        let mut past = inside;
        past.relation.cells = vec![cell_count as u32];
        let message = reflection_probe_refusal(&past, "postretro_test_probe_relation_past.prl");
        assert!(
            message.starts_with(&format!(
                "ReflectionProbesRelationCellPastCount: probe 0 names cell {cell_count}, past \
                 the {cell_count} cells"
            )),
            "{message}"
        );
    }

    // Acceptance row 2: a distance payload whose length mismatches the
    // header's tile dimension and probe count, one texel short or one texel
    // long, fails the load naming the section.
    #[test]
    fn load_prl_refuses_a_reflection_probe_distance_payload_of_the_wrong_length() {
        let section = reflection_probes_section(FIRST_FACE, REFLECTION_PROBE_NO_LIGHT);
        let expected = section.water.distances.len();
        assert_eq!(expected, 4 * 4 * 2, "one 4² f16 distance tile");
        for (length, name, says) in [
            (
                expected - 2,
                "postretro_test_probe_distance_short.prl",
                "water distance region",
            ),
            (
                expected + 2,
                "postretro_test_probe_distance_long.prl",
                "trailing bytes",
            ),
        ] {
            let mut wrong = section.clone();
            wrong.water.distances.resize(length, 0);
            let mut sections = vec![
                geometry_blob(sample_geometry()),
                bvh_blob(sample_bvh_section()),
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
                environment_volumes_blob(&reflection_probe_environment()),
            ];
            // The section encoder writes what it is given; the decoder refuses.
            sections.push(prl_format::SectionBlob {
                section_id: SectionId::ReflectionProbes as u32,
                version: 1,
                data: wrong.to_bytes(),
            });
            let tmp = write_prl_fixture(sections, name);
            let result = load_prl(tmp.to_str().unwrap());
            let _ = std::fs::remove_file(&tmp);
            match result {
                Err(PrlLoadError::SectionValidation { section, message }) => {
                    assert_eq!(section, "ReflectionProbes", "{name}: {message}");
                    assert!(message.contains(says), "{name}: {message}");
                }
                other => panic!("{name}: expected a ReflectionProbes refusal, got {other:?}"),
            }
        }
    }

    // Pin P10, loader half: a share entry's roster index reads descriptor
    // `r` directly, so section 54 refuses a level whose roster-to-descriptor
    // table is not the identity the compiler writes, naming the section. The
    // id-45 fixture maps animated light 0 to the reserved descriptor.
    #[test]
    fn load_prl_refuses_reflection_probes_over_a_non_identity_roster_table() {
        let base = base_octahedral_section([1, 1, 1]);
        let animated_direct = animated_direct_delta_section_for(expected_affinity_dims(
            base.grid_dimensions,
            AFFINITY_FACTOR,
        ));
        assert_eq!(animated_direct.animation_descriptor_indices, [u32::MAX]);
        let blobs = |probes: bool| {
            let mut sections = vec![
                geometry_blob(sample_geometry()),
                bvh_blob(sample_bvh_section()),
                octahedral_sh_volume_blob(base.clone()),
                animated_direct_sh_delta_blob(animated_direct.clone()),
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
                environment_volumes_blob(&reflection_probe_environment()),
            ];
            if probes {
                sections.push(prl_format::SectionBlob {
                    section_id: SectionId::ReflectionProbes as u32,
                    version: 1,
                    data: reflection_probes_section(FIRST_FACE, REFLECTION_PROBE_NO_LIGHT)
                        .to_bytes(),
                });
            }
            sections
        };

        // Without section 54 the same table loads.
        let tmp = write_prl_fixture(blobs(false), "postretro_test_probe_roster_table_absent.prl");
        let result = load_prl(tmp.to_str().unwrap());
        let _ = std::fs::remove_file(&tmp);
        let world = result.expect("a level without probes keeps its id-45 table");
        assert_eq!(world.animated_direct_descriptor_indices(), [u32::MAX]);

        let tmp = write_prl_fixture(blobs(true), "postretro_test_probe_roster_table.prl");
        let result = load_prl(tmp.to_str().unwrap());
        let _ = std::fs::remove_file(&tmp);
        match result {
            Err(PrlLoadError::SectionValidation { section, message }) => {
                assert_eq!(section, "ReflectionProbes");
                assert!(
                    message.contains(
                        "AnimatedDirectShDeltaVolumes (id 45) maps animated light 0 to descriptor"
                    ) && message.contains("need the identity roster"),
                    "{message}"
                );
            }
            other => panic!("expected a ReflectionProbes refusal, got {other:?}"),
        }
    }

    // Pin P10, the table the shares flow through: the compiler numbers shares
    // in DeltaShVolumes' (id 27) roster, so an identity id 45 does not save a
    // level whose id-27 table maps animated light 0 to the reserved
    // descriptor. Without section 54 the same tables load.
    #[test]
    fn load_prl_refuses_reflection_probes_over_a_non_identity_indirect_delta_table() {
        let base = base_octahedral_section([1, 1, 1]);
        let affinity_dims = expected_affinity_dims(base.grid_dimensions, AFFINITY_FACTOR);
        let mut animated_direct = animated_direct_delta_section_for(affinity_dims);
        animated_direct.animation_descriptor_indices = vec![0];
        // The fixture base marks every probe invalid, so the id-27 entry is
        // zero-length, as id 45's is.
        let mut delta = delta_section_for(affinity_dims);
        delta.animation_descriptor_indices = vec![u32::MAX];
        delta.valid_probe_masks = vec![0; delta.valid_probe_masks.len()];
        delta.delta_subblocks = Vec::new();
        let blobs = |probes: bool| {
            let mut sections = vec![
                geometry_blob(sample_geometry()),
                bvh_blob(sample_bvh_section()),
                octahedral_sh_volume_blob(base.clone()),
                delta_sh_volume_blob(delta.clone()),
                animated_direct_sh_delta_blob(animated_direct.clone()),
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
                environment_volumes_blob(&reflection_probe_environment()),
            ];
            if probes {
                sections.push(prl_format::SectionBlob {
                    section_id: SectionId::ReflectionProbes as u32,
                    version: 1,
                    data: reflection_probes_section(FIRST_FACE, REFLECTION_PROBE_NO_LIGHT)
                        .to_bytes(),
                });
            }
            sections
        };

        let tmp = write_prl_fixture(
            blobs(false),
            "postretro_test_probe_indirect_table_absent.prl",
        );
        let result = load_prl(tmp.to_str().unwrap());
        let _ = std::fs::remove_file(&tmp);
        let world = result.expect("a level without probes keeps its id-27 table");
        assert_eq!(world.animated_direct_descriptor_indices(), [0]);
        assert_eq!(
            world
                .delta_sh_volumes()
                .map(|section| section.animation_descriptor_indices.clone()),
            Some(vec![u32::MAX])
        );

        let tmp = write_prl_fixture(blobs(true), "postretro_test_probe_indirect_table.prl");
        let result = load_prl(tmp.to_str().unwrap());
        let _ = std::fs::remove_file(&tmp);
        match result {
            Err(PrlLoadError::SectionValidation { section, message }) => {
                assert_eq!(section, "ReflectionProbes");
                assert!(
                    message.contains("DeltaShVolumes (id 27) maps animated light 0 to descriptor")
                        && message.contains("need the identity roster"),
                    "{message}"
                );
            }
            other => panic!("expected a ReflectionProbes refusal, got {other:?}"),
        }
    }

    // Rows 2 and 61, through the loader: the format's own refusals (a
    // binding past the probe count, a face bound twice, a list out of order,
    // in either list) fail the load naming the section and the refusal.
    #[test]
    fn load_prl_refuses_a_probe_past_its_count_or_a_face_bound_twice_naming_the_section() {
        let past = reflection_probes_section(
            ReflectionProbeFluidBinding {
                probe: 1,
                ..FIRST_FACE
            },
            REFLECTION_PROBE_NO_LIGHT,
        );
        let twice = ReflectionProbesSection {
            fluid_bindings: vec![FIRST_FACE, FIRST_FACE],
            ..reflection_probes_section(FIRST_FACE, REFLECTION_PROBE_NO_LIGHT)
        };
        let world = |faces: [u32; 2]| {
            binding_world_faces(
                reflection_probes_section(FIRST_FACE, REFLECTION_PROBE_NO_LIGHT),
                &faces,
            )
        };
        for (section, name, refusal) in [
            (
                past,
                "postretro_test_probe_index_past.prl",
                "ReflectionProbesBindingProbePastCount",
            ),
            (
                twice,
                "postretro_test_probe_face_twice.prl",
                "ReflectionProbesFluidFaceBoundTwice",
            ),
            (
                world([1, 1]),
                "postretro_test_probe_world_face_twice.prl",
                "ReflectionProbesWorldFaceBoundTwice",
            ),
            (
                world([1, 0]),
                "postretro_test_probe_world_order.prl",
                "ReflectionProbesWorldBindingOrder",
            ),
        ] {
            let mut sections = vec![
                geometry_blob(sample_geometry()),
                bvh_blob(sample_bvh_section()),
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
                environment_volumes_blob(&reflection_probe_environment()),
            ];
            // The section encoder writes what it is given; the decoder refuses.
            sections.push(prl_format::SectionBlob {
                section_id: SectionId::ReflectionProbes as u32,
                version: 1,
                data: section.to_bytes(),
            });
            let tmp = write_prl_fixture(sections, name);
            let result = load_prl(tmp.to_str().unwrap());
            let _ = std::fs::remove_file(&tmp);
            match result {
                Err(PrlLoadError::SectionValidation { section, message }) => {
                    assert_eq!(section, "ReflectionProbes", "{name}: {message}");
                    assert!(message.starts_with(refusal), "{name}: {message}");
                }
                other => panic!("{name}: expected a ReflectionProbes refusal, got {other:?}"),
            }
        }
    }

    // A map authoring no force, and a map built before the force section
    // existed, load with every force at 1.
    #[test]
    fn load_prl_without_a_push_force_section_reads_every_force_as_one() {
        let world = load_with_push_forces(None, "postretro_test_no_push_forces.prl")
            .expect("a PRL without PushForces loads");
        assert!(world.environment_push_forces.is_empty());
        for index in 0..3 {
            assert_eq!(world.push_force(index), 1.0);
        }
    }

    #[test]
    fn load_prl_round_trips_one_authored_force_and_reads_the_rest_as_one() {
        use postretro_level_format::push_forces::PushForcesSection;
        let section = PushForcesSection {
            forces: vec![1.0, 0.0, 1.0],
        };
        let world = load_with_push_forces(
            Some(push_forces_blob(section.to_bytes())),
            "postretro_test_push_forces_round_trip.prl",
        )
        .expect("a PRL with one authored force loads");
        assert_eq!(world.push_force(0), 1.0);
        assert_eq!(world.push_force(1), 0.0);
        assert_eq!(world.push_force(2), 1.0);
    }

    // A hand-edited `-0.0` force loads as `+0.0` bits, so the digest sees one zero.
    #[test]
    fn load_prl_canonicalizes_a_negative_zero_force() {
        use postretro_level_format::push_forces::PushForcesSection;
        let section = PushForcesSection {
            forces: vec![1.0, -0.0, 1.0],
        };
        let world = load_with_push_forces(
            Some(push_forces_blob(section.to_bytes())),
            "postretro_test_push_forces_negative_zero.prl",
        )
        .expect("a PRL with a -0.0 force loads");
        assert_eq!(world.push_force(1).to_bits(), 0.0f32.to_bits());
    }

    #[test]
    fn load_prl_rejects_a_malformed_or_mismatched_push_force_section() {
        use postretro_level_format::push_forces::PushForcesSection;
        let bytes = |forces: Vec<f32>| PushForcesSection { forces }.to_bytes();
        let mut wrong_version = bytes(vec![1.0, 1.0, 1.0]);
        wrong_version[0] = 2;
        let mut short_payload = bytes(vec![1.0, 1.0, 1.0]);
        short_payload.pop();
        let mut negative = bytes(vec![1.0, 1.0, 1.0]);
        negative[6 + 4..6 + 8].copy_from_slice(&(-1.0f32).to_le_bytes());
        let mut infinite = bytes(vec![1.0, 1.0, 1.0]);
        infinite[6 + 8..6 + 12].copy_from_slice(&f32::INFINITY.to_le_bytes());
        for (label, data, expected) in [
            (
                "count",
                bytes(vec![1.0, 1.0]),
                "2 forces for 3 environment volumes",
            ),
            ("version", wrong_version, "unsupported version 2"),
            ("payload", short_payload, "need 18 bytes"),
            ("negative", negative, "force 1"),
            ("non-finite", infinite, "force 2"),
            (
                "pushless",
                bytes(vec![0.5, 1.0, 1.0]),
                "volume 0 sets no push",
            ),
        ] {
            let error = load_with_push_forces(
                Some(push_forces_blob(data)),
                &format!("postretro_test_push_forces_{label}.prl"),
            )
            .expect_err("a malformed PushForces section fails the load");
            let message = error.to_string();
            assert!(
                message.contains("PushForces") && message.contains(expected),
                "{label}: {message}"
            );
        }
    }

    // A PRL built before level gravity left FogVolumes carries no
    // EnvironmentVolumes section and the unversioned FogVolumes layout
    // (`u32 pixel_scale, f32 initial_gravity, u32 count`).
    #[test]
    fn load_prl_without_environment_section_fails_with_recompile_message() {
        let mut legacy_fog = Vec::new();
        legacy_fog.extend_from_slice(&4u32.to_le_bytes());
        legacy_fog.extend_from_slice(&(-9.81f32).to_le_bytes());
        legacy_fog.extend_from_slice(&0u32.to_le_bytes());
        let mut sections = complete_prl_fixture_sections(vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            default_texture_cache_keys_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::FogVolumes as u32,
                version: 1,
                data: legacy_fog,
            },
        ]);
        sections.retain(|section| section.section_id != SectionId::EnvironmentVolumes as u32);
        let tmp = write_prl_fixture_raw(sections, "postretro_test_pre_environment_prl.prl");

        let err = load_prl(tmp.to_str().unwrap()).expect_err("a pre-environment PRL is stale");

        assert!(
            matches!(
                err,
                PrlLoadError::StaleFormatMissingSection {
                    section: "EnvironmentVolumes",
                    id: 52,
                }
            ),
            "{err:?}"
        );
        let message = err.to_string();
        assert!(
            message.contains("recompile with `prl-build`"),
            "message must tell the user to recompile: {message}"
        );
        let _ = std::fs::remove_file(&tmp);
    }

    fn single_cell_navmesh(slope_deg: f32) -> NavMeshSection {
        NavMeshSection {
            version: NAVMESH_VERSION,
            origin: [0.0, 0.0, 0.0],
            cell_size: 0.25,
            dim_x: 1,
            dim_z: 1,
            agent_radius: 0.4,
            agent_height: 1.8,
            step_height: 0.5,
            max_slope_deg: 45.0,
            regions: vec![NavRegion {
                x0: 0,
                z0: 0,
                x1: 1,
                z1: 1,
                floor_y_min: 0.0,
                floor_y_max: 0.0,
                slope_deg,
            }],
            portals: Vec::new(),
            gates: Vec::new(),
            links: Vec::new(),
        }
    }

    fn navmesh_fixture(navmesh_bytes: Vec<u8>, name: &str) -> std::path::PathBuf {
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::NavMesh as u32,
                version: 1,
                data: navmesh_bytes,
            },
        ];
        write_prl_fixture(sections, name)
    }

    // Regression: version-1 navmesh portals used the wrong handedness at runtime.
    #[test]
    fn load_prl_stale_navmesh_version_warns_and_disables_navigation() {
        const STALE_NAVMESH_VERSION: u16 = 1;

        // `to_bytes` always writes the current version.
        let mut stale_bytes = single_cell_navmesh(0.0).to_bytes();
        stale_bytes[0..2].copy_from_slice(&STALE_NAVMESH_VERSION.to_le_bytes());
        let tmp = navmesh_fixture(stale_bytes, "postretro_test_stale_navmesh_version.prl");
        let capture = LogCapture::start();

        let world = load_prl(tmp.to_str().unwrap())
            .expect("stale navmesh must degrade without failing the level load");

        assert!(
            world.navmesh.is_none(),
            "stale navmesh must not reach runtime navigation"
        );
        capture.assert_logged_once(
            log::Level::Warn,
            &format!(
                "navmesh section version {STALE_NAVMESH_VERSION}, expected 2 to {NAVMESH_VERSION} — recompile the map"
            ),
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_navmesh_baked_before_slopes_loads_level_with_one_rebake_warning() {
        const SLOPE_FIELD: std::ops::Range<usize> = HEADER_SIZE + 24..HEADER_SIZE + REGION_STRIDE;

        // Version 3 is version 4 without the f32 that closes each region.
        let mut version_3_bytes = single_cell_navmesh(60.0).to_bytes();
        version_3_bytes.drain(SLOPE_FIELD);
        version_3_bytes[0..2].copy_from_slice(&3u16.to_le_bytes());
        let tmp = navmesh_fixture(version_3_bytes, "postretro_test_navmesh_before_slopes.prl");
        let capture = LogCapture::start();

        let world = load_prl(tmp.to_str().unwrap()).expect("an older navmesh still loads");

        assert_eq!(world.navmesh, Some(single_cell_navmesh(0.0)));
        capture.assert_logged_once(log::Level::Warn, "rebake the map");
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_round_trip_with_cells_and_locator() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::CellLocator as u32,
                version: 1,
                data: two_leaf_locator_section(5.0).to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_bvh_round_trip.prl");
        let world = load_prl(tmp.to_str().unwrap()).unwrap();

        assert_eq!(world.vertices.len(), 6);
        assert_eq!(world.indices.len(), 6);
        assert_eq!(world.face_meta.len(), 2);
        assert_eq!(world.bvh.nodes.len(), 3);
        assert_eq!(world.bvh.leaves.len(), 2);
        assert_eq!(world.cells.len(), 2);
        assert_eq!(world.cell_locator_root, CellLocatorChild::Node(0));
        assert_eq!(world.cell_locator_nodes.len(), 1);
        for (probe, expected) in [
            (Vec3::new(10.0, 0.0, 0.0), 0),
            (Vec3::new(0.0, 0.0, 0.0), 1),
            (Vec3::new(5.0, 0.0, 0.0), 0),
        ] {
            assert_eq!(world.locate_cell(probe), expected);
        }

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_decodes_cells_section_into_level_world() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();

        let cells = CellsSection {
            cells: vec![
                CellRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 0,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 2,
                },
                CellRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 1,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
            ],
            portal_refs: vec![4, 7],
        };

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_cells_load.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("should load");

        assert_eq!(world.cells.len(), 2);
        assert_eq!(world.cell_portal_refs, vec![4, 7]);
        assert!(world.cells[0].is_drawable);
        assert!(!world.cells[0].is_solid);
        assert_eq!(world.cells[0].portal_ref_count, 2);
        assert!(!world.cells[1].is_solid);
        assert!(world.cells[1].is_drawable);

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_malformed_portals_use_no_portals_fallback() {
        let portals = PortalsSection {
            vertices: Vec::new(),
            portals: vec![PortalRecord {
                vertex_start: 0,
                vertex_count: 3,
                front_leaf: 0,
                back_leaf: 1,
            }],
        };
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Portals as u32,
                version: 1,
                data: portals.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_malformed_portals_fallback.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("malformed portals should fall back");
        assert!(!world.has_portals);
        assert!(world.portals.is_empty());
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_portals_trailing_bytes_use_no_portals_fallback() {
        let mut portals = PortalsSection {
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            portals: vec![PortalRecord {
                vertex_start: 0,
                vertex_count: 3,
                front_leaf: 0,
                back_leaf: 1,
            }],
        }
        .to_bytes();
        portals.extend_from_slice(&[0xab, 0xcd]);
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Portals as u32,
                version: 1,
                data: portals,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_portals_trailing_fallback.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("malformed portals should fall back");
        assert!(!world.has_portals);
        assert!(world.portals.is_empty());
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_degenerate_two_vertex_portal_uses_no_portals_fallback() {
        let portals = PortalsSection {
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            portals: vec![PortalRecord {
                vertex_start: 0,
                vertex_count: 2,
                front_leaf: 0,
                back_leaf: 1,
            }],
        };
        let cells = CellsSection {
            cells: vec![
                CellRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 0,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 1,
                },
                CellRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 1,
                    face_count: 1,
                    portal_ref_start: 1,
                    portal_ref_count: 1,
                },
            ],
            portal_refs: vec![0, 0],
        };
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Portals as u32,
                version: 1,
                data: portals.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_two_vertex_portal_fallback.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("degenerate portal should fall back");
        assert!(!world.has_portals);
        assert!(world.portals.is_empty());
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_collapsed_portal_polygon_uses_no_portals_fallback() {
        let portals = PortalsSection {
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            portals: vec![PortalRecord {
                vertex_start: 0,
                vertex_count: 3,
                front_leaf: 0,
                back_leaf: 1,
            }],
        };
        let cells = CellsSection {
            cells: vec![
                CellRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 0,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 1,
                },
                CellRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 1,
                    face_count: 1,
                    portal_ref_start: 1,
                    portal_ref_count: 1,
                },
            ],
            portal_refs: vec![0, 0],
        };
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Portals as u32,
                version: 1,
                data: portals.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_collapsed_portal_fallback.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("collapsed portal should fall back");
        assert!(!world.has_portals);
        assert!(world.portals.is_empty());
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_same_endpoint_portal_when_graph_is_usable() {
        let portals = PortalsSection {
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            portals: vec![PortalRecord {
                vertex_start: 0,
                vertex_count: 3,
                front_leaf: 0,
                back_leaf: 0,
            }],
        };
        let cells = CellsSection {
            cells: vec![
                CellRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 0,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 1,
                },
                CellRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 1,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
            ],
            portal_refs: vec![0],
        };
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Portals as u32,
                version: 1,
                data: portals.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_same_endpoint_portal.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Portals",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_portal_adjacency_mismatch_when_graph_is_usable() {
        let portals = PortalsSection {
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            portals: vec![PortalRecord {
                vertex_start: 0,
                vertex_count: 3,
                front_leaf: 0,
                back_leaf: 1,
            }],
        };
        let cells = CellsSection {
            cells: vec![
                CellRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 0,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 1,
                },
                CellRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 1,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
            ],
            portal_refs: vec![0],
        };
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Portals as u32,
                version: 1,
                data: portals.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_portal_adjacency_mismatch.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Portals",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_missing_geometry_section_as_stale_format() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_cell_draw_index_blob(),
            default_texture_cache_keys_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_missing_geometry.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::StaleFormatMissingSection {
                    section: "Geometry",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_malformed_geometry_section_as_section_validation() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: vec![0],
            },
            default_texture_cache_keys_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_malformed_geometry.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Geometry",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_geometry_trailing_bytes_as_section_validation() {
        let mut geometry = sample_geometry().to_bytes();
        geometry.extend_from_slice(&[0xab, 0xcd]);
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geometry,
            },
            default_texture_cache_keys_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_geometry_trailing.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Geometry",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_geometry_index_past_vertex_count() {
        let mut geometry = sample_geometry();
        geometry.indices[2] = 999;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geometry.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_geometry_bad_index.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Geometry",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_face_meta_cell_id_out_of_range() {
        let mut geometry = sample_geometry();
        geometry.faces[1].leaf_index = 99;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geometry.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_face_meta_cell_oob.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Geometry",
                    ..
                }
            ),
            "got {err:?}"
        );
        assert!(err.to_string().contains("leaf_index"), "got {err}");
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_cell_face_range_with_wrong_face_owner() {
        let mut geometry = sample_geometry();
        geometry.faces[1].leaf_index = 0;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geometry.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_cell_face_wrong_owner.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Cells",
                    ..
                }
            ),
            "got {err:?}"
        );
        assert!(
            err.to_string().contains("face range includes face"),
            "got {err}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_face_missing_from_owning_cell_range() {
        let cells = CellsSection {
            cells: vec![
                CellRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 0,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
                CellRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    flags: 0,
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
            ],
            portal_refs: Vec::new(),
        };
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            cells_blob(cells),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_face_missing_from_owner.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Cells",
                    ..
                }
            ),
            "got {err:?}"
        );
        assert!(err.to_string().contains("owning cell range"), "got {err}");
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_duplicate_cell_face_ownership() {
        let mut geometry = sample_geometry();
        geometry.faces[1].leaf_index = 0;
        let cells = CellsSection {
            cells: vec![
                CellRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 0,
                    face_count: 2,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
                CellRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    flags: CELL_FLAG_DRAWABLE,
                    face_start: 1,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
            ],
            portal_refs: Vec::new(),
        };
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geometry.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            cells_blob(cells),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_duplicate_face_owner.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Cells",
                    ..
                }
            ),
            "got {err:?}"
        );
        assert!(err.to_string().contains("claimed by both"), "got {err}");
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_non_finite_geometry_position() {
        let mut geometry = sample_geometry();
        geometry.vertices[0].position[1] = f32::INFINITY;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geometry.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_geometry_non_finite.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Geometry",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_missing_bvh_section_as_stale_format() {
        let geom = sample_geometry();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            default_texture_cache_keys_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_missing_bvh.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::StaleFormatMissingSection { section: "Bvh", .. }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_malformed_bvh_section_as_section_validation() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: vec![0],
            },
            default_texture_cache_keys_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_malformed_bvh.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_non_finite_aabb() {
        let mut bvh = sample_bvh_section();
        bvh.nodes[0].aabb_max[2] = f32::NAN;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_non_finite_aabb.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_inverted_leaf_aabb() {
        let mut bvh = sample_bvh_section();
        bvh.leaves[1].aabb_min[0] = 20.0;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_inverted_aabb.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_nonzero_node_padding() {
        let mut bvh = sample_bvh_section().to_bytes();
        let node_0_padding_offset = postretro_level_format::bvh::HEADER_SIZE + 36;
        bvh[node_0_padding_offset..node_0_padding_offset + 4].copy_from_slice(&1u32.to_le_bytes());
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_node_padding.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_skip_index_at_current_node_as_section_validation() {
        let mut bvh = sample_bvh_section().to_bytes();
        let node_1_skip_offset = postretro_level_format::bvh::HEADER_SIZE
            + postretro_level_format::bvh::NODE_STRIDE
            + 12;
        bvh[node_1_skip_offset..node_1_skip_offset + 4].copy_from_slice(&1u32.to_le_bytes());
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_bad_skip.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_leaves_without_nodes_as_section_validation() {
        let mut bvh = Vec::new();
        bvh.extend_from_slice(&0u32.to_le_bytes());
        bvh.extend_from_slice(&1u32.to_le_bytes());
        bvh.extend_from_slice(&0u32.to_le_bytes());
        bvh.extend_from_slice(&0u32.to_le_bytes());
        bvh.extend_from_slice(&[0u8; postretro_level_format::bvh::LEAF_STRIDE]);
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_leaves_without_nodes.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_leaf_index_range_past_geometry_indices() {
        let mut bvh = sample_bvh_section();
        // Regression: a mid-triangle offset rejected on alignment before bounds.
        bvh.leaves[0].index_offset = 6;
        bvh.leaves[0].index_count = 3;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_leaf_index_oob.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(&err, PrlLoadError::SectionValidation { section: "Bvh", message }
                if message == "BVH leaf 0 index range [6..9) exceeds Geometry index count 6"),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_accepts_bvh_leaf_index_range_at_geometry_boundary() {
        let bvh = sample_bvh_section();
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(bvh),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_leaf_index_boundary.prl");
        let world = load_prl(tmp.to_str().unwrap()).unwrap();
        let last = world.bvh.leaves.last().unwrap();
        assert_eq!(last.index_offset, 3);
        assert_eq!(last.index_count, 3);
        assert_eq!(world.indices.len(), 6);
        assert_eq!(
            (last.index_offset + last.index_count) as usize,
            world.indices.len()
        );
        std::fs::remove_file(&tmp).ok();
    }

    fn sample_bvh_with_empty_leaf(index_offset: u32) -> BvhSection {
        let mut bvh = sample_bvh_section();
        // Keep both drawable cells covered; the empty leaf needs no CSR span.
        let mut empty_leaf = bvh.leaves[1];
        empty_leaf.index_offset = index_offset;
        empty_leaf.index_count = 0;
        bvh.leaves.push(empty_leaf);
        let mut branch = bvh.nodes[0];
        branch.skip_index = 5;
        bvh.nodes.insert(2, branch);
        bvh.nodes[0].skip_index = 5;
        bvh.nodes[3].skip_index = 4;
        let mut empty_node = bvh.nodes[3];
        empty_node.skip_index = 5;
        empty_node.left_child_or_leaf_index = 2;
        bvh.nodes.push(empty_node);
        bvh
    }

    #[test]
    fn load_prl_accepts_empty_bvh_leaf_at_geometry_boundary() {
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_with_empty_leaf(6)),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_empty_leaf_boundary.prl");
        let world = load_prl(tmp.to_str().unwrap()).unwrap();
        assert_eq!(world.bvh.leaves[2].index_offset, 6);
        assert_eq!(world.bvh.leaves[2].index_count, 0);
        assert_eq!(world.indices.len(), 6);
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_empty_bvh_leaf_past_geometry_boundary() {
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_with_empty_leaf(9)),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_empty_leaf_past_boundary.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(&err, PrlLoadError::SectionValidation { section: "Bvh", message }
                if message == "BVH leaf 2 index range [9..9) exceeds Geometry index count 6"),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_leaf_index_offset_inside_triangle() {
        let mut bvh = sample_bvh_section();
        bvh.leaves[0].index_offset = 1;
        bvh.leaves[0].index_count = 3;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(
            sections,
            "postretro_test_bvh_leaf_index_offset_mid_triangle.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_leaf_partial_triangle_index_count() {
        let mut bvh = sample_bvh_section();
        bvh.leaves[0].index_offset = 0;
        bvh.leaves[0].index_count = 2;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(
            sections,
            "postretro_test_bvh_leaf_partial_triangle_count.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_leaf_index_range_overflow() {
        let mut bvh = sample_bvh_section();
        // u32::MAX is divisible by 3, so alignment cannot mask overflow.
        bvh.leaves[0].index_offset = u32::MAX;
        bvh.leaves[0].index_count = 3;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_leaf_index_overflow.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(&err, PrlLoadError::SectionValidation { section: "Bvh", message }
                if message == "BVH leaf 0 index_offset 4294967295 + index_count 3 overflows u32"),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_leaf_node_reference_out_of_range() {
        let mut bvh = sample_bvh_section();
        bvh.nodes[1].left_child_or_leaf_index = 99;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_leaf_node_ref.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_duplicate_bvh_leaf_node_reference() {
        let mut bvh = sample_bvh_section();
        bvh.nodes[2].left_child_or_leaf_index = 0;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_duplicate_leaf_node_ref.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    /// Load the sample level with `flags` on BVH node `node`.
    fn load_with_bvh_node_flags(
        node: usize,
        flags: u32,
        name: &str,
    ) -> Result<LevelWorld, PrlLoadError> {
        let mut bvh = sample_bvh_section();
        bvh.nodes[node].flags = flags;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, name);
        let loaded = load_prl(tmp.to_str().unwrap());
        std::fs::remove_file(&tmp).ok();
        loaded
    }

    #[test]
    fn load_prl_rejects_bvh_node_unknown_flags() {
        for (node, flags) in [
            (0, 1 << 2),
            (1, BVH_NODE_FLAG_LEAF | 1 << 2),
            (1, BVH_NODE_FLAG_LEAF | BVH_NODE_FLAG_NO_SHADOW | 1 << 31),
        ] {
            let err = load_with_bvh_node_flags(node, flags, "postretro_test_bvh_node_flags.prl")
                .unwrap_err();
            assert!(
                matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
                "node {node} flags {flags:#x}: got {err:?}"
            );
            assert!(err.to_string().contains("unsupported flags"), "{err}");
        }
    }

    #[test]
    fn load_prl_rejects_the_no_shadow_flag_on_an_internal_bvh_node() {
        let err = load_with_bvh_node_flags(
            0,
            BVH_NODE_FLAG_NO_SHADOW,
            "postretro_test_bvh_internal_no_shadow.prl",
        )
        .unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        assert!(err.to_string().contains("BVH internal node 0"), "{err}");
    }

    #[test]
    fn load_prl_carries_the_no_shadow_flag_of_a_bvh_leaf() {
        let world = load_with_bvh_node_flags(
            2,
            BVH_NODE_FLAG_LEAF | BVH_NODE_FLAG_NO_SHADOW,
            "postretro_test_bvh_leaf_no_shadow.prl",
        )
        .expect("a leaf may cast no shadow");
        let flags: Vec<u32> = world.bvh.nodes.iter().map(|node| node.flags).collect();
        assert_eq!(
            flags,
            [
                0,
                BVH_NODE_FLAG_LEAF,
                BVH_NODE_FLAG_LEAF | BVH_NODE_FLAG_NO_SHADOW
            ]
        );
    }

    #[test]
    fn load_prl_rejects_unsorted_bvh_material_buckets() {
        let mut bvh = sample_bvh_section();
        bvh.leaves[0].material_bucket_id = 1;
        bvh.leaves[1].material_bucket_id = 0;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_bvh_unsorted_buckets.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        assert!(err.to_string().contains("material_bucket_id"), "got {err}");
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_missing_cells_section_as_stale_format() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_cell_locator_blob(),
            default_cell_draw_index_blob(),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            default_octahedral_sh_volume_blob(),
        ];
        let tmp = write_prl_fixture_raw(sections, "postretro_test_missing_cells.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::StaleFormatMissingSection {
                    section: "Cells",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    fn texture_names_blob(names: &[&str]) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::TextureNames as u32,
            version: 1,
            data: postretro_level_format::texture_names::TextureNamesSection {
                names: names.iter().map(|name| (*name).to_owned()).collect(),
            }
            .to_bytes(),
        }
    }

    fn emissive_blob(section: &EmissiveSection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::Emissive as u32,
            version: postretro_level_format::emissive::EMISSIVE_VERSION,
            data: section.to_bytes(),
        }
    }

    /// A two-face, two-texture level whose Emissive section is `emissive`.
    fn emissive_level(emissive: &EmissiveSection, name: &str) -> std::path::PathBuf {
        write_prl_fixture(
            vec![
                geometry_blob(sample_geometry()),
                bvh_blob(sample_bvh_section()),
                texture_names_blob(&["signs/bar", "metal/plate"]),
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
                emissive_blob(emissive),
            ],
            name,
        )
    }

    fn baked_emissive() -> EmissiveSection {
        use postretro_level_format::emissive::{EmissiveTexture, EmissiveVolumeRecord};
        EmissiveSection {
            textures: vec![
                EmissiveTexture {
                    strength: 4.0,
                    glow_color: [0.43, 0.2, 0.1],
                },
                EmissiveTexture::DARK,
            ],
            volumes: vec![EmissiveVolumeRecord {
                min: 0.0,
                max: 1.0,
                color: [1.0, 0.5, 0.0],
                origin: [0.5, 0.5, 0.5],
                faces: vec![1],
                tags: vec!["bar_sign".to_owned()],
            }],
        }
    }

    #[test]
    fn load_prl_carries_the_emissive_section_into_the_world() {
        let emissive = baked_emissive();
        let tmp = emissive_level(&emissive, "postretro_test_emissive_loads.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("a level with id 60 loads");
        assert_eq!(world.emissive, emissive);
        assert_eq!(world.emissive.texture_strength(0), 4.0);
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_a_level_without_the_emissive_section_as_stale() {
        let sections: Vec<_> = complete_prl_fixture_sections(vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ])
        .into_iter()
        .filter(|section| section.section_id != SectionId::Emissive as u32)
        .collect();
        let tmp = std::env::temp_dir().join("postretro_test_missing_emissive.prl");
        let mut file = std::fs::File::create(&tmp).unwrap();
        prl_format::write_prl(&mut file, &sections).unwrap();
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::StaleFormatMissingSection {
                    section: "Emissive",
                    id: 60,
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    /// A two-face, two-texture level whose SurfaceClass bytes are `table`.
    fn surface_class_level(table: Vec<u8>, name: &str) -> std::path::PathBuf {
        write_prl_fixture(
            vec![
                geometry_blob(sample_geometry()),
                bvh_blob(sample_bvh_section()),
                texture_names_blob(&["signs/bar", "metal/plate"]),
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
                prl_format::SectionBlob {
                    section_id: SectionId::SurfaceClass as u32,
                    version: postretro_level_format::surface_class::SURFACE_CLASS_VERSION,
                    data: table,
                },
            ],
            name,
        )
    }

    #[test]
    fn load_prl_carries_each_textures_class_and_rules_into_the_world() {
        use postretro_level_format::surface_class::{
            SeeThroughRules, SurfaceClass, SurfaceRule, TextureSurface,
        };
        let table = SurfaceClassSection {
            textures: vec![
                TextureSurface::Cutout(SeeThroughRules {
                    shots: SurfaceRule::Stop,
                    sight: SurfaceRule::Pass,
                }),
                TextureSurface::Opaque,
            ],
        };
        let tmp = surface_class_level(table.to_bytes(), "postretro_test_surface_class_loads.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("a level with id 64 loads");
        let fence = world.surface_classes.texture(0);
        assert_eq!(fence.class(), SurfaceClass::Cutout);
        assert_eq!(
            (fence.shots(), fence.sight()),
            (SurfaceRule::Stop, SurfaceRule::Pass)
        );
        assert_eq!(world.surface_classes.texture(1), TextureSurface::Opaque);
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_accepts_an_all_zero_surface_class_table() {
        let table = SurfaceClassSection::opaque(2).to_bytes();
        assert!(table[6..].iter().all(|&byte| byte == 0) && table.len() == 6 + 2 * 2);
        let tmp = surface_class_level(table, "postretro_test_surface_class_opaque.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("an opaque level loads");
        assert_eq!(world.surface_classes, SurfaceClassSection::opaque(2));
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_a_level_without_the_surface_class_section_as_stale() {
        let sections: Vec<_> = complete_prl_fixture_sections(vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            emissive_blob(&EmissiveSection::default()),
        ]);
        let tmp = std::env::temp_dir().join("postretro_test_missing_surface_class.prl");
        let mut file = std::fs::File::create(&tmp).unwrap();
        prl_format::write_prl(&mut file, &sections).unwrap();
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::StaleFormatMissingSection {
                    section: "SurfaceClass",
                    id: 64,
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_refuses_a_surface_class_table_that_does_not_fit_the_level() {
        let mut unknown_class = SurfaceClassSection::opaque(2).to_bytes();
        unknown_class[6] = 4;
        let mut opaque_with_rule = SurfaceClassSection::opaque(2).to_bytes();
        opaque_with_rule[9] = 1;
        let mut unused_rule_bit = SurfaceClassSection::opaque(2).to_bytes();
        unused_rule_bit[6..8].copy_from_slice(&[1, 0b100]);
        let mut another_version = SurfaceClassSection::opaque(2).to_bytes();
        another_version[0] += 1;
        for (case, table, expected) in [
            (
                "texture count",
                SurfaceClassSection::opaque(1).to_bytes(),
                "1 texture records for 2 texture names",
            ),
            ("class", unknown_class, "texture 0 class 4 is unknown"),
            (
                "opaque rule",
                opaque_with_rule,
                "texture 1 class 0 stops everything but holds rule bits 0x01",
            ),
            (
                "unused rule bit",
                unused_rule_bit,
                "texture 0 rules 0x04 set an unused bit",
            ),
            (
                "version",
                another_version,
                "SurfaceClass version 3 is unknown",
            ),
        ] {
            let tmp = surface_class_level(table, "postretro_test_surface_class_refused.prl");
            match load_prl(tmp.to_str().unwrap()).unwrap_err() {
                PrlLoadError::SectionValidation { section, message } => {
                    assert_eq!(section, "SurfaceClass", "{case}");
                    assert!(message.contains(expected), "{case}: {message}");
                }
                other => panic!("{case}: got {other:?}"),
            }
            std::fs::remove_file(&tmp).ok();
        }
    }

    fn area_glow_level(area_glow: &[u8], name: &str) -> std::path::PathBuf {
        write_prl_fixture(
            vec![
                geometry_blob(sample_geometry()),
                bvh_blob(sample_bvh_section()),
                texture_names_blob(&["signs/bar", "metal/plate"]),
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
                emissive_blob(&EmissiveSection::dark(2)),
                prl_format::SectionBlob {
                    section_id: SectionId::AreaGlow as u32,
                    version: postretro_level_format::area_glow::AREA_GLOW_VERSION,
                    data: area_glow.to_vec(),
                },
            ],
            name,
        )
    }

    fn area_glow_light(faces: Vec<u32>) -> postretro_level_format::area_glow::AreaGlowLight {
        postretro_level_format::area_glow::AreaGlowLight {
            glow: 4.0,
            color: [1.0, 0.0, 0.0],
            intensity: 1.0,
            compose_slot: Some(0),
            faces,
        }
    }

    // Acceptance row 60 (research.md O5) and row 45 (loader half): id 62
    // reaches the world and stamps its face's vertices from entry 257; a
    // table past the glow table's cap, or a face outside the level, refuses
    // the load by name.
    #[test]
    fn load_prl_carries_area_glow_and_refuses_an_over_cap_table() {
        use postretro_level_format::area_glow::{AreaGlowSection, MAX_AREA_GLOW_FACES};
        let section = AreaGlowSection {
            lights: vec![area_glow_light(vec![1])],
        };
        let tmp = area_glow_level(&section.to_bytes(), "postretro_test_area_glow_loads.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("a level with id 62 loads");
        assert_eq!(world.area_glow, section);
        assert!(world.vertex_emissive_volumes.contains(&257));
        assert!(world.vertex_emissive_volumes.contains(&0));
        std::fs::remove_file(&tmp).ok();

        let over_cap = AreaGlowSection {
            lights: vec![area_glow_light((0..=MAX_AREA_GLOW_FACES as u32).collect())],
        };
        let outside = AreaGlowSection {
            lights: vec![area_glow_light(vec![2])],
        };
        for (case, section, expected) in [
            ("over cap", over_cap, "more than 3839 emitting faces"),
            ("face range", outside, "outside the level's 2 faces"),
        ] {
            let tmp = area_glow_level(&section.to_bytes(), "postretro_test_area_glow_refused.prl");
            match load_prl(tmp.to_str().unwrap()).unwrap_err() {
                PrlLoadError::SectionValidation { section, message } => {
                    assert_eq!(section, "AreaGlow", "{case}");
                    assert!(message.contains(expected), "{case}: {message}");
                }
                other => panic!("{case}: got {other:?}"),
            }
            std::fs::remove_file(&tmp).ok();
        }
    }

    #[test]
    fn load_prl_refuses_emissive_records_that_do_not_fit_the_level() {
        let mut short = baked_emissive();
        short.textures.pop();
        let mut past_faces = baked_emissive();
        past_faces.volumes[0].faces = vec![2];
        let mut inverted = baked_emissive();
        inverted.volumes[0].min = 2.0;
        for (case, emissive, expected) in [
            (
                "texture count",
                short,
                "1 texture records for 2 texture names",
            ),
            ("face range", past_faces, "outside the level's 2 faces"),
            ("min above max", inverted, "above its max"),
        ] {
            let tmp = emissive_level(&emissive, "postretro_test_emissive_refused.prl");
            let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
            match err {
                PrlLoadError::SectionValidation { section, message } => {
                    assert_eq!(section, "Emissive", "{case}");
                    assert!(message.contains(expected), "{case}: {message}");
                }
                other => panic!("{case}: got {other:?}"),
            }
            std::fs::remove_file(&tmp).ok();
        }
    }

    /// Two one-triangle faces meeting along an edge, as the compiler writes
    /// them: each owns its vertices, and face 1's first and second vertices
    /// sit exactly where face 0's first and third do.
    fn edge_sharing_geometry(indices: Vec<u32>) -> GeometrySection {
        let at = |x: f32, y: f32| {
            let mut vertex = sample_vertex(x);
            vertex.position[1] = y;
            vertex
        };
        GeometrySection {
            vertices: vec![
                at(0.0, 0.0),
                at(1.0, 0.0),
                at(1.0, 1.0),
                at(0.0, 0.0),
                at(1.0, 1.0),
                at(0.0, 1.0),
            ],
            indices,
            ..sample_geometry()
        }
    }

    fn emissive_edge_level(indices: Vec<u32>, name: &str) -> std::path::PathBuf {
        write_prl_fixture(
            vec![
                geometry_blob(edge_sharing_geometry(indices)),
                bvh_blob(sample_bvh_section()),
                texture_names_blob(&["signs/bar", "metal/plate"]),
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
                emissive_blob(&baked_emissive()),
            ],
            name,
        )
    }

    // A8 first slice: one volume around face 1. Its vertices carry volume 0's
    // id; face 0's vertices at the same positions along the shared edge carry
    // none, so the glow never bleeds across the edge.
    #[test]
    fn load_prl_stamps_member_vertices_and_leaves_the_adjacent_face_unstamped() {
        let tmp = emissive_edge_level(
            vec![0, 1, 2, 3, 4, 5],
            "postretro_test_emissive_vertex_stream.prl",
        );
        let world = load_prl(tmp.to_str().unwrap()).expect("the level loads");
        assert_eq!(world.vertices[0].position, world.vertices[3].position);
        assert_eq!(world.vertices[2].position, world.vertices[4].position);
        assert_eq!(world.vertex_emissive_volumes, vec![0, 0, 0, 1, 1, 1]);
        std::fs::remove_file(&tmp).ok();
    }

    // A value the compiler never writes: face 1 reuses face 0's vertex 0, so
    // the vertex belongs to a member and a non-member face. The load fails.
    #[test]
    fn load_prl_refuses_a_vertex_shared_across_differing_membership() {
        let tmp = emissive_edge_level(
            vec![0, 1, 2, 0, 4, 5],
            "postretro_test_emissive_shared_vertex.prl",
        );
        match load_prl(tmp.to_str().unwrap()).unwrap_err() {
            PrlLoadError::SectionValidation { section, message } => {
                assert_eq!(section, "Emissive");
                assert!(
                    message.contains("faces 0 and 1 share vertex 0 but carry different glow ids"),
                    "{message}"
                );
            }
            other => panic!("got {other:?}"),
        }
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_malformed_cells_section_as_section_validation() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: vec![0],
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            default_octahedral_sh_volume_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_malformed_cells.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "Cells",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_missing_cell_locator_section_as_stale_format() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_cells_blob(),
            default_cell_draw_index_blob(),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            default_octahedral_sh_volume_blob(),
        ];
        let tmp = write_prl_fixture_raw(sections, "postretro_test_missing_cell_locator.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::StaleFormatMissingSection {
                    section: "CellLocator",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_missing_cell_locator_before_missing_octahedral_sh_volume() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_cells_blob(),
            default_cell_draw_index_blob(),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture_raw(
            sections,
            "postretro_test_missing_cell_locator_before_sh.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::StaleFormatMissingSection {
                    section: "CellLocator",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_malformed_cell_locator_section_as_section_validation() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_cells_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::CellLocator as u32,
                version: 1,
                data: vec![0],
            },
            default_cell_draw_index_blob(),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            default_octahedral_sh_volume_blob(),
        ];
        let tmp = write_prl_fixture_raw(sections, "postretro_test_malformed_cell_locator.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "CellLocator",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_malformed_cell_locator_before_missing_octahedral_sh_volume() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_cells_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::CellLocator as u32,
                version: 1,
                data: vec![0],
            },
            default_cell_draw_index_blob(),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture_raw(
            sections,
            "postretro_test_malformed_cell_locator_before_sh.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "CellLocator",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_modern_prl_with_legacy_bsp_nodes_as_ambiguous() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_cells_blob(),
            default_cell_locator_blob(),
            default_cell_draw_index_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::BspNodes as u32,
                version: 1,
                data: vec![0],
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            environment_volumes_blob(&EnvironmentVolumesSection::default()),
            default_octahedral_sh_volume_blob(),
        ];
        let tmp = write_prl_fixture_raw(sections, "postretro_test_ambiguous_bsp_nodes.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::AmbiguousRuntimeBspSections { .. }),
            "got {err:?}"
        );
        assert!(err.to_string().contains("BspNodes"));
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_modern_prl_with_legacy_bsp_leaves_as_ambiguous() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_cells_blob(),
            default_cell_locator_blob(),
            default_cell_draw_index_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::BspLeaves as u32,
                version: 1,
                data: vec![0],
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            environment_volumes_blob(&EnvironmentVolumesSection::default()),
            default_octahedral_sh_volume_blob(),
        ];
        let tmp = write_prl_fixture_raw(sections, "postretro_test_ambiguous_bsp_leaves.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::AmbiguousRuntimeBspSections { .. }),
            "got {err:?}"
        );
        assert!(err.to_string().contains("BspLeaves"));
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_missing_octahedral_sh_volume_section() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_cells_blob(),
            default_cell_locator_blob(),
            default_cell_draw_index_blob(),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture_raw(sections, "postretro_test_missing_oct_sh.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::NoOctahedralShVolume),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_invalid_magic_produces_clear_error() {
        let tmp = std::env::temp_dir().join("postretro_test_bad_magic.prl");
        std::fs::write(&tmp, b"NOPE extra data for length").unwrap();
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(err.to_string().contains("magic"));
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_truncated_file_produces_clear_error() {
        let tmp = std::env::temp_dir().join("postretro_test_truncated.prl");
        std::fs::write(&tmp, [0x50, 0x52, 0x4C]).unwrap();
        assert!(load_prl(tmp.to_str().unwrap()).is_err());
        std::fs::remove_file(&tmp).ok();
    }

    fn sample_alpha_lights() -> AlphaLightsSection {
        use postretro_level_format::alpha_lights::AlphaLightRecord;
        AlphaLightsSection {
            lights: vec![
                AlphaLightRecord {
                    origin: [1.0, 2.0, 3.0],
                    light_type: AlphaLightType::Point,
                    intensity: 300.0,
                    color: [1.0, 0.8, 0.5],
                    falloff_model: AlphaFalloffModel::InverseSquared,
                    falloff_range: 50.0,
                    cone_angle_inner: 0.0,
                    cone_angle_outer: 0.0,
                    cone_direction: [0.0, 0.0, 0.0],
                    is_dynamic: false,
                    casts_entity_shadows: false,
                    leaf_index: 0,
                    shadow_type: AlphaShadowType::StaticLightMap,
                },
                AlphaLightRecord {
                    origin: [-4.0, 5.5, 6.0],
                    light_type: AlphaLightType::Spot,
                    intensity: 220.0,
                    color: [0.7, 0.9, 1.0],
                    falloff_model: AlphaFalloffModel::Linear,
                    falloff_range: 25.0,
                    cone_angle_inner: std::f32::consts::FRAC_PI_6,
                    cone_angle_outer: std::f32::consts::FRAC_PI_4,
                    cone_direction: [0.0, -1.0, 0.0],
                    is_dynamic: true,
                    casts_entity_shadows: true,
                    leaf_index: 1,
                    shadow_type: AlphaShadowType::StaticLightMap,
                },
                AlphaLightRecord {
                    origin: [0.0, 10.0, 0.0],
                    light_type: AlphaLightType::Directional,
                    intensity: 180.0,
                    color: [0.9, 0.95, 1.0],
                    falloff_model: AlphaFalloffModel::Linear,
                    falloff_range: 0.0,
                    cone_angle_inner: 0.0,
                    cone_angle_outer: 0.0,
                    cone_direction: [0.0, -0.70710677, -0.70710677],
                    is_dynamic: false,
                    casts_entity_shadows: false,
                    leaf_index: ALPHA_LIGHT_LEAF_UNASSIGNED,
                    shadow_type: AlphaShadowType::StaticLightMap,
                },
            ],
        }
    }

    #[test]
    fn load_prl_parses_alpha_lights_section() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let alpha_lights = sample_alpha_lights();

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: alpha_lights.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_alpha_lights.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("should load");

        assert_eq!(world.lights.len(), 3);

        assert_eq!(world.lights[0].light_type, LightType::Point);
        assert_eq!(world.lights[0].origin, [1.0, 2.0, 3.0]);
        assert_eq!(world.lights[0].intensity, 300.0);
        assert_eq!(world.lights[0].falloff_model, FalloffModel::InverseSquared);
        assert!((world.lights[0].falloff_range - 50.0).abs() < 1e-5);
        assert_eq!(world.lights[0].cell_index, 0);

        assert_eq!(world.lights[1].light_type, LightType::Spot);
        assert_eq!(world.lights[1].falloff_model, FalloffModel::Linear);
        assert!((world.lights[1].cone_angle_inner - std::f32::consts::FRAC_PI_6).abs() < 1e-4);
        assert!((world.lights[1].cone_angle_outer - std::f32::consts::FRAC_PI_4).abs() < 1e-4);
        assert_eq!(world.lights[1].cone_direction, [0.0, -1.0, 0.0]);
        assert_eq!(world.lights[1].cell_index, 1);

        assert_eq!(world.lights[2].light_type, LightType::Directional);
        assert_eq!(world.lights[2].cell_index, ALPHA_LIGHT_LEAF_UNASSIGNED);

        std::fs::remove_file(&tmp).ok();
    }

    fn alpha_lights_fixture_sections(alpha_lights_bytes: Vec<u8>) -> Vec<prl_format::SectionBlob> {
        vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: alpha_lights_bytes,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ]
    }

    // AC 38: a v5 AlphaLights section with an area light between a point and
    // a spot loads, and the area light keeps its index.
    #[test]
    fn load_prl_loads_an_area_light_at_its_authored_index() {
        let mut alpha_lights = sample_alpha_lights();
        alpha_lights.lights.insert(1, area_alpha_light_record());
        let tmp = write_prl_fixture(
            alpha_lights_fixture_sections(alpha_lights.to_bytes()),
            "postretro_test_alpha_lights_area.prl",
        );
        let world = load_prl(tmp.to_str().unwrap()).expect("an area-light map loads");
        std::fs::remove_file(&tmp).ok();

        let types: Vec<LightType> = world.lights.iter().map(|l| l.light_type).collect();
        assert_eq!(
            types,
            [
                LightType::Point,
                LightType::Area,
                LightType::Spot,
                LightType::Directional
            ]
        );
        assert_eq!(world.lights[1].origin, [2.0, 3.5, -1.25]);
        assert_eq!(world.lights[1].falloff_range, 16.0);
    }

    // AC 38: a v4 AlphaLights section, written before area lights existed,
    // fails the load rather than being read as v5.
    #[test]
    fn load_prl_rejects_a_v4_alpha_lights_section() {
        let mut bytes = sample_alpha_lights().to_bytes();
        bytes[..4].copy_from_slice(&4u32.to_le_bytes());
        let tmp = write_prl_fixture(
            alpha_lights_fixture_sections(bytes),
            "postretro_test_alpha_lights_v4.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).expect_err("a v4 section is refused");
        std::fs::remove_file(&tmp).ok();
        assert!(
            err.to_string()
                .contains("unsupported AlphaLights section version 4"),
            "unexpected error: {err}",
        );
    }

    fn empty_bvh_blob() -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::Bvh as u32,
            version: 1,
            data: BvhSection {
                nodes: Vec::new(),
                leaves: Vec::new(),
                root_node_index: 0,
            }
            .to_bytes(),
        }
    }

    fn cells_with_second_flag(second_flags: u32) -> CellsSection {
        CellsSection {
            cells: vec![
                CellRecord {
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [2.0, 2.0, 2.0],
                    flags: 0,
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
                CellRecord {
                    bounds_min: [9.0, 0.0, 0.0],
                    bounds_max: [12.0, 2.0, 2.0],
                    flags: second_flags,
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                },
            ],
            portal_refs: Vec::new(),
        }
    }

    #[test]
    fn load_prl_allows_light_in_exterior_cell() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: empty_geometry().to_bytes(),
            },
            empty_bvh_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells_with_second_flag(CELL_FLAG_EXTERIOR).to_bytes(),
            },
            default_cell_locator_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_exterior_light.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("exterior light placement is valid");
        assert_eq!(world.lights[1].cell_index, 1);
        assert!(world.cells[1].is_exterior);
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_light_in_solid_cell() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: empty_geometry().to_bytes(),
            },
            empty_bvh_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells_with_second_flag(CELL_FLAG_SOLID).to_bytes(),
            },
            default_cell_locator_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_solid_light.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "AlphaLights",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_zero_leaf_bvh_with_drawable_geometry() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            empty_bvh_blob(),
            default_cells_blob(),
            default_cell_locator_blob(),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_empty_bvh_with_geometry.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_bvh_leaf_without_indices_for_drawable_cell() {
        let geometry = GeometrySection {
            vertices: vec![sample_vertex(0.0), sample_vertex(1.0), sample_vertex(1.5)],
            indices: vec![0, 1, 2],
            faces: vec![FormatFaceMeta {
                leaf_index: 0,
                texture_index: NO_TEXTURE,
            }],
        };
        let bvh = BvhSection {
            nodes: vec![FormatBvhNode {
                aabb_min: [0.0, 0.0, 0.0],
                skip_index: 1,
                aabb_max: [2.0, 2.0, 2.0],
                left_child_or_leaf_index: 0,
                flags: BVH_NODE_FLAG_LEAF,
                _padding: 0,
            }],
            leaves: vec![FormatBvhLeaf {
                aabb_min: [0.0, 0.0, 0.0],
                material_bucket_id: 0,
                aabb_max: [2.0, 2.0, 2.0],
                index_offset: 0,
                index_count: 0,
                cell_id: 0,
                chunk_range_start: 0,
                chunk_range_count: 0,
            }],
            root_node_index: 0,
        };
        let cells = CellsSection {
            cells: vec![CellRecord {
                bounds_min: [0.0, 0.0, 0.0],
                bounds_max: [2.0, 2.0, 2.0],
                flags: CELL_FLAG_DRAWABLE,
                face_start: 0,
                face_count: 1,
                portal_ref_start: 0,
                portal_ref_count: 0,
            }],
            portal_refs: Vec::new(),
        };
        let locator = CellLocatorSection {
            root: FormatCellLocatorChild::Cell(0),
            nodes: Vec::new(),
        };
        let cell_draw_index = CellDrawIndexSection {
            cell_count: 1,
            span_count: 0,
            cell_span_offset: vec![0, 0],
            spans: Vec::new(),
        };
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geometry.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::CellLocator as u32,
                version: 1,
                data: locator.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            default_octahedral_sh_volume_blob(),
            cell_draw_index_blob(&cell_draw_index),
        ];

        // Regression: a drawable cell with real Geometry but only zero-index BVH
        // leaves used to load, leaving the renderer with no drawable work.
        let tmp = write_prl_fixture_raw(
            sections,
            "postretro_test_zero_index_bvh_leaf_for_drawable_cell.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(err, PrlLoadError::SectionValidation { section: "Bvh", .. }),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_absent_light_influence_falls_back_to_empty() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let alpha_lights = sample_alpha_lights();

        // AlphaLights present, LightInfluence absent — should warn but load.
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: alpha_lights.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_no_light_influence.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("should load");

        assert_eq!(world.lights.len(), 3, "lights should still parse");
        assert!(
            world.light_influences.is_empty(),
            "missing LightInfluence section should give empty vec"
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_light_influence_short_section_loads_available_records() {
        use postretro_level_format::light_influence::{InfluenceRecord, LightInfluenceSection};

        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let alpha_lights = sample_alpha_lights(); // 3 lights

        // Only 2 influence records — the missing tail light degrades to
        // uncullable downstream instead of rejecting the map.
        let influence = LightInfluenceSection {
            records: vec![
                InfluenceRecord {
                    center: [1.0, 2.0, 3.0],
                    radius: 50.0,
                },
                InfluenceRecord {
                    center: [-4.0, 5.5, 6.0],
                    radius: 25.0,
                },
            ],
        };

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: alpha_lights.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::LightInfluence as u32,
                version: 1,
                data: influence.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_influence_short.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("short LightInfluence should load");
        assert_eq!(world.lights.len(), 3, "lights should still parse");
        assert_eq!(
            world.light_influences.len(),
            2,
            "only available records are loaded; missing tail entries stay absent"
        );
        assert!(
            (world.light_influences[0].center - glam::Vec3::new(1.0, 2.0, 3.0)).length() <= 1.0e-5
        );
        assert!((world.light_influences[0].radius - 50.0).abs() <= 1.0e-5);
        assert!(
            (world.light_influences[1].center - glam::Vec3::new(-4.0, 5.5, 6.0)).length() <= 1.0e-5
        );
        assert!((world.light_influences[1].radius - 25.0).abs() <= 1.0e-5);

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_light_influence_extra_records_are_error() {
        use postretro_level_format::light_influence::{InfluenceRecord, LightInfluenceSection};

        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let alpha_lights = sample_alpha_lights(); // 3 lights

        // Four influence records for three lights cannot be paired safely.
        let influence = LightInfluenceSection {
            records: vec![
                InfluenceRecord {
                    center: [1.0, 2.0, 3.0],
                    radius: 50.0,
                },
                InfluenceRecord {
                    center: [-4.0, 5.5, 6.0],
                    radius: 25.0,
                },
                InfluenceRecord {
                    center: [0.0, 0.0, 0.0],
                    radius: 10.0,
                },
                InfluenceRecord {
                    center: [8.0, 9.0, 10.0],
                    radius: 5.0,
                },
            ],
        };

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: alpha_lights.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::LightInfluence as u32,
                version: 1,
                data: influence.to_bytes(),
            },
            default_texture_cache_keys_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_influence_extra.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("exceeds AlphaLights count"),
            "expected extra-record count error, got: {msg}"
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_parses_map_entity_section_into_world() {
        use postretro_level_format::map_entity::{MapEntityRecord, MapEntitySection};

        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let me = MapEntitySection {
            entries: vec![MapEntityRecord {
                classname: "billboard_emitter".to_string(),
                origin: [4.0, 1.0, -2.0],
                angles: [0.0, std::f32::consts::FRAC_PI_2, 0.0],
                key_values: vec![
                    ("rate_scale".to_string(), "12".to_string()),
                    ("wave".to_string(), "3".to_string()),
                ],
                tags: vec!["fx".to_string()],
            }],
        };

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::MapEntity as u32,
                version: 1,
                data: me.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_map_entity.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("should load");

        assert_eq!(world.map_entities.len(), 1);
        let e = &world.map_entities[0];
        assert_eq!(e.classname, "billboard_emitter");
        assert!((e.origin[0] - 4.0).abs() < 1e-5);
        assert!((e.angles[1] - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        let rate = e
            .key_values
            .iter()
            .find(|(k, _)| k == "rate_scale")
            .map(|(_, v)| v.as_str());
        let wave = e
            .key_values
            .iter()
            .find(|(k, _)| k == "wave")
            .map(|(_, v)| v.as_str());
        assert_eq!(rate, Some("12"));
        assert_eq!(wave, Some("3"));
        assert_eq!(e.tags, vec!["fx".to_string()]);

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_absent_map_entity_section_yields_empty_vec() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_no_map_entity.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("should load");
        assert!(world.map_entities.is_empty());
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_falls_back_to_empty_lights_when_section_absent() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_no_alpha_lights.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("should load");
        assert!(world.lights.is_empty());

        std::fs::remove_file(&tmp).ok();
    }

    fn kinematic_section_blob(
        section: postretro_level_format::kinematic_geometry::KinematicGeometrySection,
    ) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::KinematicGeometry as u32,
            version: 1,
            data: section.to_bytes(),
        }
    }

    fn sample_kinematic_section()
    -> postretro_level_format::kinematic_geometry::KinematicGeometrySection {
        use postretro_level_format::kinematic_geometry::{
            KinematicFaceMeta, KinematicGeometrySection, KinematicMoverRecord, KinematicPathNode,
        };

        KinematicGeometrySection {
            movers: vec![KinematicMoverRecord {
                mover_id: 7,
                name: "lift".to_string(),
                tags: vec!["platform".to_string()],
                origin: [1.0, 2.0, 3.0],
                nodes: vec![
                    KinematicPathNode {
                        name: "a".to_string(),
                        origin: [1.0, 2.0, 3.0],
                    },
                    KinematicPathNode {
                        name: "b".to_string(),
                        origin: [3.0, 2.0, 3.0],
                    },
                ],
                speed: 2.0,
                wait_ms: 125.0,
                move_mode: 1,
                start_on_spawn: true,
                vertices: vec![sample_vertex(0.0), sample_vertex(1.0), sample_vertex(2.0)],
                indices: vec![0, 1, 2],
                face_meta: vec![KinematicFaceMeta {
                    leaf_index: 0,
                    texture_index: 0,
                    source_brush: 0,
                }],
                spin_axis: [0.0; 3],
                spin_speed_deg_s: 0.0,
                spin_accel_deg_s2: 0.0,
                carry_yaw: false,
                block_policy: "displace".to_string(),
                crush_damage: 0.0,
                crush_interval_ms: 0.0,
                auto_close_ms: None,
                open_event: None,
                close_event: None,
                blocked_event: None,
                crush_event: None,
                sealed_portal_ids: Vec::new(),
                carried_lights: Vec::new(),
                open_sound: None,
                close_sound: None,
                blocked_sound: None,
                crush_sound: None,
                crush_damage_type: None,
            }],
        }
    }

    #[test]
    fn loaded_kinematic_mover_preserves_rotation_authoring_values() {
        let mut record = sample_kinematic_section().movers.remove(0);
        record.spin_axis = [0.0, 3.0, 4.0];
        record.spin_speed_deg_s = -90.0;
        record.spin_accel_deg_s2 = 180.0;
        record.carry_yaw = true;
        record.block_policy = "crush".to_string();
        record.crush_damage = 25.0;
        record.crush_interval_ms = 150.0;
        record.auto_close_ms = Some(900.0);
        record.open_event = Some("opened".to_string());
        record.close_event = Some("closed".to_string());
        record.blocked_event = Some("blocked".to_string());
        record.crush_event = Some("crushed".to_string());
        record.open_sound = Some("sfx/opened".to_string());
        record.crush_sound = Some("sfx/crushed".to_string());

        let mover = LoadedKinematicMover::from(record);

        assert!((mover.spin_axis - Vec3::new(0.0, 3.0, 4.0)).length() <= 1.0e-6);
        assert!((mover.spin_speed_deg_s + 90.0).abs() <= 1.0e-6);
        assert!((mover.spin_accel_deg_s2 - 180.0).abs() <= 1.0e-6);
        assert!(mover.carry_yaw);
        assert_eq!(mover.block_policy, "crush");
        assert!((mover.crush_damage - 25.0).abs() <= 1.0e-6);
        assert!((mover.crush_interval_ms - 150.0).abs() <= 1.0e-6);
        assert_eq!(mover.auto_close_ms, Some(900.0));
        assert_eq!(mover.open_event.as_deref(), Some("opened"));
        assert_eq!(mover.close_event.as_deref(), Some("closed"));
        assert_eq!(mover.blocked_event.as_deref(), Some("blocked"));
        assert_eq!(mover.crush_event.as_deref(), Some("crushed"));
        assert_eq!(mover.open_sound.as_deref(), Some("sfx/opened"));
        assert_eq!(mover.close_sound, None);
        assert_eq!(mover.blocked_sound, None);
        assert_eq!(mover.crush_sound.as_deref(), Some("sfx/crushed"));
    }

    fn minimal_sections_with_kinematic(
        section: Option<postretro_level_format::kinematic_geometry::KinematicGeometrySection>,
    ) -> Vec<prl_format::SectionBlob> {
        let mut sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        if let Some(section) = section {
            sections.push(kinematic_section_blob(section));
        }
        sections
    }

    #[test]
    fn load_prl_absent_kinematic_geometry_section_yields_no_movers() {
        let tmp = write_prl_fixture(
            minimal_sections_with_kinematic(None),
            "postretro_test_kinematic_absent.prl",
        );
        let world = load_prl(tmp.to_str().unwrap()).expect("should load without movers");

        assert!(world.kinematic_geometry.movers.is_empty());
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_empty_kinematic_geometry_section_yields_no_movers() {
        let tmp = write_prl_fixture(
            minimal_sections_with_kinematic(Some(Default::default())),
            "postretro_test_kinematic_empty.prl",
        );
        let world = load_prl(tmp.to_str().unwrap()).expect("empty mover section should load");

        assert!(world.kinematic_geometry.movers.is_empty());
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_reads_kinematic_geometry_mover_and_its_path() {
        let tmp = write_prl_fixture(
            minimal_sections_with_kinematic(Some(sample_kinematic_section())),
            "postretro_test_kinematic_one_mover.prl",
        );
        let world = load_prl(tmp.to_str().unwrap()).expect("kinematic mover should load");

        assert_eq!(world.kinematic_geometry.movers.len(), 1);
        let mover = &world.kinematic_geometry.movers[0];
        assert_eq!(mover.mover_id, 7);
        assert_eq!(mover.name, "lift");
        assert_eq!(mover.tags, vec!["platform".to_string()]);
        assert_eq!(mover.origin, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(
            mover.nodes,
            vec![
                LoadedPathNode {
                    name: "a".to_string(),
                    origin: Vec3::new(1.0, 2.0, 3.0),
                },
                LoadedPathNode {
                    name: "b".to_string(),
                    origin: Vec3::new(3.0, 2.0, 3.0),
                },
            ]
        );
        assert_eq!(mover.vertices.len(), 3);
        assert_eq!(mover.indices, vec![0, 1, 2]);
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_refuses_an_older_kinematic_geometry_and_names_a_recompile() {
        let mut blob = kinematic_section_blob(sample_kinematic_section());
        blob.data[..2].copy_from_slice(&8u16.to_le_bytes());
        let mut sections = minimal_sections_with_kinematic(None);
        sections.push(blob);
        let tmp = write_prl_fixture(sections, "postretro_test_kinematic_older.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err().to_string();
        assert!(err.contains("KinematicGeometry"), "{err}");
        assert!(err.contains("unsupported version 8"), "{err}");
        assert!(err.contains("recompile"), "{err}");
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_refuses_a_mover_whose_source_brushes_skip_one_and_names_a_recompile() {
        let mut section = sample_kinematic_section();
        let faces = &mut section.movers[0].face_meta;
        let mut skipping = faces[0];
        skipping.source_brush = 2;
        faces.push(skipping);
        let tmp = write_prl_fixture(
            minimal_sections_with_kinematic(Some(section)),
            "postretro_test_kinematic_brush_gap.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err().to_string();
        std::fs::remove_file(&tmp).ok();
        for part in [
            "KinematicGeometry",
            "mover 0",
            "source_brush 2",
            "recompile",
        ] {
            assert!(err.contains(part), "`{part}` is missing: {err}");
        }
    }

    #[test]
    fn load_prl_rejects_a_mover_with_a_malformed_path() {
        let mut short = sample_kinematic_section();
        short.movers[0].nodes.truncate(1);
        let tmp = write_prl_fixture(
            minimal_sections_with_kinematic(Some(short)),
            "postretro_test_kinematic_short.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err().to_string();
        assert!(err.contains("at least 2 required"), "{err}");
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_parses_fog_cell_masks_section() {
        use postretro_level_format::fog_cell_masks::FogCellMasksSection;

        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let masks = FogCellMasksSection {
            masks: vec![0x0000_0001, 0x0000_0001],
        };

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::FogCellMasks as u32,
                version: 1,
                data: masks.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            fog_volumes_blob_with_count(1),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_fog_cell_masks.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("should load");

        assert_eq!(
            world.fog_cell_masks,
            Some(vec![0x0000_0001u32, 0x0000_0001])
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_fog_cell_masks_when_length_mismatches_cells() {
        use postretro_level_format::fog_cell_masks::FogCellMasksSection;

        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        // Two cells but only one mask: validate against Cells.cell_count,
        // not removed runtime BSP sections.
        let masks = FogCellMasksSection {
            masks: vec![0x0000_0001],
        };

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::FogCellMasks as u32,
                version: 1,
                data: masks.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            fog_volumes_blob_with_count(1),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_fog_cell_masks_truncated.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "FogCellMasks",
                    ..
                }
            ),
            "got {err:?}"
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_malformed_fog_cell_masks_as_section_validation() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::FogCellMasks as u32,
                version: 1,
                data: vec![0],
            },
            default_texture_cache_keys_blob(),
            fog_volumes_blob_with_count(1),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_malformed_fog_cell_masks.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "FogCellMasks",
                    ..
                }
            ),
            "got {err:?}"
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_fog_cell_masks_when_masks_longer_than_cells() {
        use postretro_level_format::fog_cell_masks::FogCellMasksSection;

        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        // Two cells but three masks: validate against Cells.cell_count,
        // not removed runtime BSP sections.
        let masks = FogCellMasksSection {
            masks: vec![0x0000_0001, 0x0000_0001, 0x0000_0001],
        };

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::FogCellMasks as u32,
                version: 1,
                data: masks.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            fog_volumes_blob_with_count(1),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_fog_cell_masks_oversized.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "FogCellMasks",
                    ..
                }
            ),
            "got {err:?}"
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_fog_cell_masks_bits_outside_canonical_slots() {
        use postretro_level_format::fog_cell_masks::FogCellMasksSection;

        let masks = FogCellMasksSection {
            // One canonical fog slot means bit 1 is outside all_slots_mask.
            masks: vec![0x0000_0001, 0x0000_0002],
        };
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::FogCellMasks as u32,
                version: 1,
                data: masks.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            fog_volumes_blob_with_count(1),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_fog_cell_masks_extra_bits.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "FogCellMasks",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_fog_volume_count_over_renderer_slot_cap() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_texture_cache_keys_blob(),
            fog_volumes_blob_with_count(MAX_FOG_VOLUMES + 1),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_too_many_fog_volumes.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "FogVolumes",
                    ..
                }
            ),
            "got {err:?}"
        );
        assert!(err.to_string().contains("MAX_FOG_VOLUMES"), "got {err}");
        std::fs::remove_file(&tmp).ok();
    }

    /// AC [T3]: an old `.prl` without the SDF section loads without error;
    /// the parsed `LevelWorld` reports `sdf_atlas == None` so the renderer
    /// can degrade to the "no SDF atlas" state and skip the shadow pass.
    #[test]
    fn load_prl_absent_sdf_atlas_section_yields_none() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_no_sdf_atlas.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("legacy PRL without SDF must load");
        assert!(
            world.sdf_atlas.is_none(),
            "absent SDF atlas section should yield None (legacy / no-bake degrade path)"
        );
        // Legacy PRLs without a lightmap-mode marker decode as `Shadowed`.
        assert_eq!(world.lightmap_mode, LightmapMode::Shadowed);

        std::fs::remove_file(&tmp).ok();
    }

    /// AC [T3]: an SDF section that round-trips through the PRL container
    /// is parsed by the loader and surfaced on `LevelWorld`.
    #[test]
    fn load_prl_parses_sdf_atlas_section() {
        use postretro_level_format::sdf_atlas::{
            BRICK_SLOT_EMPTY, BRICK_SLOT_INTERIOR, SDF_ATLAS_VERSION, SdfAtlasSection,
        };

        let brick_size = 4u32;
        // v2 layout: each surface brick stores an apron'd `(brick_size + 2)^3`
        // block. The fixture must satisfy the loader's per-brick invariant
        // (atlas_len == (brick_size + 2)^3 * surface_brick_count).
        let stored_edge = brick_size + 2;
        let voxels_per_brick = (stored_edge * stored_edge * stored_edge) as usize;
        let section = SdfAtlasSection {
            world_min: [-1.0, -1.0, -1.0],
            world_max: [1.0, 1.0, 1.0],
            voxel_size_m: 0.125,
            brick_size_voxels: brick_size,
            grid_dims: [1, 1, 1],
            atlas_bricks_per_axis: [1, 1, 1],
            surface_brick_count: 1,
            // One brick cell, marked as a surface brick.
            top_level: vec![0],
            atlas: vec![0i16; voxels_per_brick],
            coarse_distances: vec![0.5],
        };
        // Spot-check the sentinels round-trip — separate cell with sentinel
        // marker isn't needed for this loader test, but confirm the const
        // imports compile.
        let _: u32 = BRICK_SLOT_EMPTY;
        let _: u32 = BRICK_SLOT_INTERIOR;

        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::SdfAtlas as u32,
                version: SDF_ATLAS_VERSION as u16,
                data: section.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_with_sdf_atlas.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("PRL with SDF atlas must load");
        let parsed = world
            .sdf_atlas
            .as_ref()
            .expect("SDF atlas section must round-trip into LevelWorld");
        assert_eq!(parsed.grid_dims, [1, 1, 1]);
        assert_eq!(parsed.brick_size_voxels, brick_size);
        assert_eq!(parsed.surface_brick_count, 1);
        assert_eq!(parsed.atlas.len(), voxels_per_brick);

        std::fs::remove_file(&tmp).ok();
    }

    /// A map without static direct SH/static lights loads and surfaces
    /// `direct_sh_volume = None` (dynamic objects fall back to indirect-only;
    /// the renderer binds the 4×4 BC6H dummy).
    #[test]
    fn load_prl_absent_direct_sh_volume_section_yields_none() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_no_direct_sh_volume.prl");
        let world = load_prl(tmp.to_str().unwrap())
            .expect("PRL without static direct SH/static lights must load");
        assert!(
            world.direct_sh_volume.is_none(),
            "absent DirectShVolume section should yield None (indirect-only fallback)"
        );

        std::fs::remove_file(&tmp).ok();
    }

    /// A DirectShVolume section round-trips through the PRL container and is
    /// surfaced on `LevelWorld`, BC6H tag preserved.
    #[test]
    fn load_prl_parses_direct_sh_volume_section() {
        use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
        use postretro_level_format::octahedral::{
            DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
            irradiance_atlas_array_layout,
        };

        let grid = [3u32, 2, 4];
        let tile_dimension = DEFAULT_IRRADIANCE_TILE_DIMENSION;
        let layout = irradiance_atlas_array_layout(grid, tile_dimension, 8192).unwrap();
        let atlas_dimensions = [layout.atlas_width, layout.atlas_height];
        // BC6H blob length for the 4-aligned padded atlas (the emitter rounds
        // each axis up to a multiple of 4 before encoding).
        let padded_w = atlas_dimensions[0].div_ceil(4) * 4;
        let padded_h = atlas_dimensions[1].div_ceil(4) * 4;
        let block_count =
            layout.layer_count as usize * (padded_w / 4) as usize * (padded_h / 4) as usize;
        let section = DirectShVolumeSection {
            grid_origin: [1.0, 2.0, 3.0],
            cell_size: [0.5, 0.5, 0.5],
            grid_dimensions: grid,
            tile_dimension,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions,
            layer_count: layout.layer_count,
            tiles_per_layer: layout.tiles_per_layer,
            atlas_tiles_per_row: layout.atlas_tiles_per_row,
            irradiance_format: IRRADIANCE_FORMAT_BC6H,
            atlas: vec![0u8; block_count * 16],
        };

        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::DirectShVolume as u32,
                version: 1,
                data: section.to_bytes(),
            },
            octahedral_sh_volume_blob(base_octahedral_section_for_direct(&section)),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_with_direct_sh_volume.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("PRL with DirectShVolume must load");
        let parsed = world
            .direct_sh_volume
            .as_ref()
            .expect("DirectShVolume section must round-trip into LevelWorld");
        assert_eq!(parsed.grid_dimensions, grid);
        assert_eq!(parsed.atlas_dimensions, atlas_dimensions);
        assert_eq!(parsed.irradiance_format, IRRADIANCE_FORMAT_BC6H);
        assert_eq!(parsed.atlas.len(), block_count * 16);

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_present_direct_sh_volume_when_layout_mismatches_base_sh_volume() {
        // id-35 shares id-34's stored-slot geometry. A present mismatch is
        // malformed PRL, not an optional direct-light downgrade.
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let direct_sh = minimal_direct_sh_volume_section();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            octahedral_sh_volume_blob(base_octahedral_section([2, 1, 1])),
            direct_sh_volume_blob(direct_sh),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_direct_sh_volume_layout_mismatch.prl",
        );
        let error = load_prl(tmp.to_str().unwrap())
            .expect_err("mismatched present DirectShVolume must reject the PRL");
        assert!(
            error
                .to_string()
                .contains("DirectShVolume validation error"),
            "expected named id-35 validation failure, got {error}"
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_stale_present_direct_sh_volume() {
        let direct = minimal_direct_sh_volume_section();
        let base = base_octahedral_section_for_direct(&direct);
        let mut stale_bytes = direct.to_bytes();
        stale_bytes[0..4].copy_from_slice(
            &(postretro_level_format::direct_sh_volume::DIRECT_SH_VOLUME_VERSION - 1).to_le_bytes(),
        );
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base),
            prl_format::SectionBlob {
                section_id: SectionId::DirectShVolume as u32,
                version: 1,
                data: stale_bytes,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_stale_direct_sh_previous.prl");
        let error =
            load_prl(tmp.to_str().unwrap()).expect_err("stale present id-35 must reject the PRL");
        assert!(
            error
                .to_string()
                .contains("DirectShVolume validation error")
                && error.to_string().contains("v5 body-presence format"),
            "expected named id-35 stale-format error, got {error}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_stale_present_octahedral_sh_volume() {
        let mut stale_bytes = base_octahedral_section([2, 1, 1]).to_bytes();
        stale_bytes[0..4].copy_from_slice(
            &(postretro_level_format::sh_volume::SH_VOLUME_VERSION - 1).to_le_bytes(),
        );
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            prl_format::SectionBlob {
                section_id: SectionId::OctahedralShVolume as u32,
                version: 1,
                data: stale_bytes,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_stale_octahedral_sh_previous.prl");
        let error =
            load_prl(tmp.to_str().unwrap()).expect_err("stale present id-34 must reject the PRL");
        assert!(
            error.to_string().contains("PRL format error")
                && error.to_string().contains("octahedral sh volume")
                && error.to_string().contains("v12 body-presence format"),
            "expected named id-34 stale-format error, got {error}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    // Regression: validity is a binary wire field, not a truthy byte.
    #[test]
    fn load_prl_rejects_non_binary_octahedral_probe_validity() {
        let mut malformed_bytes = base_octahedral_section([1, 1, 1]).to_bytes();
        malformed_bytes[OctahedralShVolumeSection::HEADER_SIZE] = 2;
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            prl_format::SectionBlob {
                section_id: SectionId::OctahedralShVolume as u32,
                version: 1,
                data: malformed_bytes,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(
            sections,
            "postretro_test_non_binary_octahedral_validity.prl",
        );
        let error = load_prl(tmp.to_str().unwrap())
            .expect_err("non-binary id-34 probe validity must reject the PRL");
        assert!(
            error.to_string().contains("PRL format error")
                && error.to_string().contains("validity 2 out of range")
                && error.to_string().contains("binary 0 or 1"),
            "expected named id-34 binary-validity error, got {error}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    // Regression: an empty origin brick left a scaled node's elected compose
    // writer without a valid metadata word, so its allocated slot stayed stale.
    #[test]
    fn load_prl_rejects_scaled_node_with_an_empty_origin_brick() {
        for (density_level, label) in [(1, "l1"), (2, "l2")] {
            let mut malformed_bytes = scaled_node_base(density_level).to_bytes();
            let probe_stride = postretro_level_format::sh_volume::OCTAHEDRAL_PROBE_STRIDE as usize;
            for z in 0..4usize {
                for y in 0..4usize {
                    for x in 0..4usize {
                        let probe = x + y * 8 + z * 64;
                        let record = OctahedralShVolumeSection::HEADER_SIZE + probe * probe_stride;
                        malformed_bytes[record] = 0;
                    }
                }
            }
            let sections = vec![
                geometry_blob(sample_geometry()),
                bvh_blob(sample_bvh_section()),
                prl_format::SectionBlob {
                    section_id: SectionId::OctahedralShVolume as u32,
                    version: 1,
                    data: malformed_bytes,
                },
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
            ];
            let fixture_name = format!("postretro_test_scaled_{label}_node_empty_origin_brick.prl");
            let tmp = write_prl_fixture(sections, &fixture_name);
            let error = load_prl(tmp.to_str().unwrap())
                .expect_err("a scaled node without an origin-brick writer must reject the PRL");
            assert!(
                error.to_string().contains("PRL format error")
                    && error
                        .to_string()
                        .contains("has no valid probe in its origin affinity brick"),
                "expected named id-34 {label} origin-writer error, got {error}"
            );
            std::fs::remove_file(&tmp).ok();
        }
    }

    #[test]
    fn load_prl_rejects_delta_storage_level_coarser_than_present_delta_cell() {
        let base = l2_storage_ceiling_base();

        // id-27 L0 still has one CSR entry, so I2 requires base L0 here.
        let delta = delta_section_for([1, 1, 1]);
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base),
            delta_sh_volume_blob(delta),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_i2_storage_ceiling.prl");
        let error = load_prl(tmp.to_str().unwrap())
            .expect_err("I2 storage-level violation must reject the PRL");
        assert!(
            error
                .to_string()
                .contains("DeltaShVolumes validation error")
                && error
                    .to_string()
                    .contains("density_level 2 exceeds delta cell_level 0"),
            "expected named I2 malformed-PRL error, got {error}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_i2_violation_in_grid_matched_animated_direct_delta() {
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(l2_storage_ceiling_base()),
            animated_direct_sh_delta_blob(animated_direct_delta_section_for([1, 1, 1])),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_i2_id45_storage_ceiling.prl");
        let error = load_prl(tmp.to_str().unwrap())
            .expect_err("a grid-matched id-45 I2 violation must reject the PRL");
        assert!(
            error
                .to_string()
                .contains("AnimatedDirectShDeltaVolumes validation error")
                && error
                    .to_string()
                    .contains("density_level 2 exceeds delta cell_level 0"),
            "expected named id-45 I2 malformed-PRL error, got {error}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_i2_violation_in_grid_matched_direct_delta_without_selection() {
        // No EntityShadowLights are selected, which normally soft-disables
        // id-41. I2 is stronger: a grid-matched present section must still be
        // rejected before that optional-path decision.
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(l2_storage_ceiling_base()),
            direct_sh_delta_blob(direct_delta_section_for([1, 1, 1], vec![0])),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(sections, "postretro_test_i2_id41_storage_ceiling.prl");
        let error = load_prl(tmp.to_str().unwrap())
            .expect_err("a grid-matched id-41 I2 violation must reject the PRL");
        assert!(
            error
                .to_string()
                .contains("DirectShDeltaVolumes validation error")
                && error
                    .to_string()
                    .contains("density_level 2 exceeds delta cell_level 0"),
            "expected named id-41 I2 malformed-PRL error, got {error}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_parses_animated_direct_sh_deltas_without_static_direct_sh() {
        let base_dims = [1, 1, 1];
        let section =
            animated_direct_delta_section_for(expected_affinity_dims(base_dims, AFFINITY_FACTOR));
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base_octahedral_section(base_dims)),
            animated_direct_sh_delta_blob(section.clone()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_animated_direct_sh_delta_round_trip.prl",
        );
        let world =
            load_prl(tmp.to_str().unwrap()).expect("valid AnimatedDirectShDeltaVolumes must load");

        assert_eq!(
            world.animated_direct_sh_delta_volumes,
            Some(section),
            "the animated direct delta must load independently of DirectShVolume"
        );
        assert!(world.direct_sh_volume.is_none());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_animated_direct_delta_descriptor_that_disagrees_with_id34() {
        let base_dims = [1, 1, 1];
        let mut section =
            animated_direct_delta_section_for(expected_affinity_dims(base_dims, AFFINITY_FACTOR));
        section.valid_probe_masks[0] = 1;
        section.delta_subblocks = vec![0; DEFAULT_DELTA_PROBE_F16_STRIDE];
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base_octahedral_section(base_dims)),
            animated_direct_sh_delta_blob(section),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_animated_direct_sh_delta_validity_mismatch.prl",
        );
        let error = load_prl(tmp.to_str().unwrap())
            .expect_err("an id-45/id-34 descriptor mismatch must reject the entire load");

        assert!(
            matches!(
                error,
                PrlLoadError::AnimatedDirectShDeltaValidityMismatch {
                    cell: 0,
                    found: 1,
                    expected: 0,
                }
            ),
            "expected the named id-45 validity mismatch error, got {error:?}"
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_treats_empty_animated_direct_sh_delta_csr_as_absent() {
        let base_dims = [1, 1, 1];
        let mut section =
            animated_direct_delta_section_for(expected_affinity_dims(base_dims, AFFINITY_FACTOR));
        section.affinity_offsets.fill(0);
        section.affinity_lights.clear();
        section.delta_subblocks.clear();
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base_octahedral_section(base_dims)),
            animated_direct_sh_delta_blob(section),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_empty_animated_direct_sh_delta.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("valid empty AnimatedDirectShDeltaVolumes must load");

        assert!(
            world.animated_direct_sh_delta_volumes.is_none(),
            "an empty CSR cannot contribute and must not select renderer Case 2"
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_soft_drops_malformed_animated_direct_sh_deltas() {
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            prl_format::SectionBlob {
                section_id: SectionId::AnimatedDirectShDeltaVolumes as u32,
                version: 1,
                data: vec![0],
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_animated_direct_sh_delta_malformed.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("malformed AnimatedDirectShDeltaVolumes must not fail level load");

        assert!(world.animated_direct_sh_delta_volumes.is_none());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_soft_drops_partial_animated_direct_sh_deltas() {
        let base_dims = [1, 1, 1];
        let mut section =
            animated_direct_delta_section_for(expected_affinity_dims(base_dims, AFFINITY_FACTOR));
        section.valid_probe_masks[0] = 1;
        section.delta_subblocks = vec![0; DEFAULT_DELTA_PROBE_F16_STRIDE];
        let mut partial_data = section.to_bytes();
        partial_data.truncate(partial_data.len() - 2);
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base_octahedral_section(base_dims)),
            prl_format::SectionBlob {
                section_id: SectionId::AnimatedDirectShDeltaVolumes as u32,
                version: 1,
                data: partial_data,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_animated_direct_sh_delta_partial.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("partial AnimatedDirectShDeltaVolumes must not fail level load");

        assert!(world.animated_direct_sh_delta_volumes.is_none());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_keeps_static_billboard_direct_scatter_without_animated_sections() {
        let base = base_octahedral_section([2, 1, 1]);
        let scatter = billboard_direct_scatter_section_for(&base);
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base),
            billboard_direct_scatter_blob(scatter.clone()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_static_billboard_direct_scatter.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("static-only billboard scatter must load without animated companions");

        assert_eq!(world.billboard_direct_scatter_volume, Some(scatter));
        assert!(
            world
                .animated_billboard_direct_scatter_delta_volumes
                .is_none()
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_exposes_billboard_direct_scatter_only_with_matching_animated_pair() {
        let base = base_octahedral_section([1, 1, 1]);
        let animated_direct = animated_direct_delta_section_for(expected_affinity_dims(
            base.grid_dimensions,
            AFFINITY_FACTOR,
        ));
        let animated_scatter =
            animated_billboard_direct_scatter_delta_section_for(&animated_direct);
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base.clone()),
            billboard_direct_scatter_blob(billboard_direct_scatter_section_for(&base)),
            animated_direct_sh_delta_blob(animated_direct),
            animated_billboard_direct_scatter_delta_blob(animated_scatter.clone()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_animated_billboard_direct_scatter_pair.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("matching billboard scatter companions must load");

        assert!(world.billboard_direct_scatter_volume.is_some());
        assert_eq!(
            world.animated_billboard_direct_scatter_delta_volumes,
            Some(animated_scatter)
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_accepts_zero_base_as_animated_scatter_anchor() {
        // Regression: all-zero RGB is valid for id 47 only when it anchors a
        // structurally valid animated id-45/id-48 pair.
        let mut base = base_octahedral_section([1, 1, 1]);
        base.probes[0].validity = 1;
        let compact_layout = postretro_level_format::octahedral::irradiance_atlas_array_layout(
            [1, 1, 1],
            base.tile_dimension,
            8192,
        )
        .expect("one valid probe must have a compact atlas layout");
        base.atlas_dimensions = [compact_layout.atlas_width, compact_layout.atlas_height];
        base.atlas_tiles_per_row = compact_layout.atlas_tiles_per_row;
        base.tiles_per_layer = compact_layout.tiles_per_layer;
        base.layer_count = compact_layout.layer_count;
        base.irradiance_format = postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
        base.compact_atlas = vec![
            0;
            compact_layout.atlas_width as usize
                * compact_layout.atlas_height as usize
                * compact_layout.layer_count as usize
                * 8
        ];
        let base_scatter = billboard_direct_scatter_section_for(&base);
        assert_eq!(base_scatter.scatter_rgba[0..4], [0, 0, 0, 0x3c00]);

        let mut animated_direct = animated_direct_delta_section_for(expected_affinity_dims(
            base.grid_dimensions,
            AFFINITY_FACTOR,
        ));
        animated_direct.valid_probe_masks[0] = 1;
        animated_direct.delta_subblocks =
            vec![0; postretro_level_format::delta_sh_volumes::DEFAULT_DELTA_PROBE_F16_STRIDE];
        let mut animated_scatter =
            animated_billboard_direct_scatter_delta_section_for(&animated_direct);
        animated_scatter.delta_rgba[0] = 0x3c00;
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base),
            billboard_direct_scatter_blob(base_scatter.clone()),
            animated_direct_sh_delta_blob(animated_direct),
            animated_billboard_direct_scatter_delta_blob(animated_scatter.clone()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_animated_only_billboard_direct_scatter_pair.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("an animated-only zero base plus matching delta companion must load");

        assert_eq!(world.billboard_direct_scatter_volume, Some(base_scatter));
        assert_eq!(
            world.animated_billboard_direct_scatter_delta_volumes,
            Some(animated_scatter),
            "the zero base is a valid anchor, not a request for legacy fallback"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_retains_scatter_for_valid_empty_animated_pair() {
        let base = base_octahedral_section([1, 1, 1]);
        let affinity_dims = expected_affinity_dims(base.grid_dimensions, AFFINITY_FACTOR);
        let cell_count = affinity_dims.iter().product::<u32>() as usize;
        let animated_direct = AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: Vec::new(),
            valid_probe_masks: vec![0; cell_count],
            cell_levels: vec![0; cell_count],
            affinity_offsets: vec![0; cell_count + 1],
            affinity_lights: Vec::new(),
            delta_subblocks: Vec::new(),
        };
        let animated_scatter =
            animated_billboard_direct_scatter_delta_section_for(&animated_direct);
        let directory = valid_empty_animated_cluster_directory();
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base.clone()),
            billboard_direct_scatter_blob(billboard_direct_scatter_section_for(&base)),
            animated_direct_sh_delta_blob(animated_direct),
            animated_billboard_direct_scatter_delta_blob(animated_scatter.clone()),
            cluster_directory_blob(directory.clone()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_empty_animated_billboard_direct_scatter_pair.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("a valid empty id-45/id-48 pair must keep billboard scatter");

        assert!(world.billboard_direct_scatter_volume.is_some());
        assert_eq!(world.cluster_directory, Some(directory));
        assert_eq!(
            world.animated_billboard_direct_scatter_delta_volumes,
            Some(animated_scatter),
            "the animated compose path keeps an empty pair to seed the base with an empty sum"
        );
        assert!(
            world.animated_direct_sh_delta_volumes.is_none(),
            "an empty id-45 section carries pair validity but no direct-SH runtime work"
        );
        std::fs::remove_file(&tmp).ok();
    }

    // Regression: a structurally valid dense id-48 payload could be retained
    // until renderer allocation even when it exceeded the scatter size policy.
    #[test]
    fn load_prl_soft_drops_oversized_id48_before_dense_decode() {
        let base = base_octahedral_section([1, 1, 1]);
        let animated_direct = animated_direct_delta_section_for(expected_affinity_dims(
            base.grid_dimensions,
            AFFINITY_FACTOR,
        ));
        let animated_scatter =
            animated_billboard_direct_scatter_delta_section_for(&animated_direct);
        let animated_scatter_bytes = animated_scatter.to_bytes();
        let directory = valid_empty_animated_cluster_directory();
        let test_cap = u64::try_from(animated_scatter_bytes.len() - 1)
            .expect("fixture size must fit the scatter-cap type");
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base.clone()),
            billboard_direct_scatter_blob(billboard_direct_scatter_section_for(&base)),
            animated_direct_sh_delta_blob(animated_direct),
            prl_format::SectionBlob {
                section_id: SectionId::AnimatedBillboardDirectScatterDeltaVolumes as u32,
                version: 1,
                data: animated_scatter_bytes,
            },
            cluster_directory_blob(directory),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];
        let tmp = write_prl_fixture(
            sections,
            "postretro_test_oversized_animated_billboard_scatter.prl",
        );

        let world = load_prl_with_scatter_pack_limit(tmp.to_str().unwrap(), test_cap)
            .expect("oversized optional id 48 must preserve level load");
        assert!(world.billboard_direct_scatter_volume.is_none());
        assert!(world.cluster_directory.is_none());
        assert!(
            world
                .animated_billboard_direct_scatter_delta_volumes
                .is_none()
        );
        assert!(
            world.animated_direct_sh_delta_volumes.is_some(),
            "the independent id-48 cap must not change id-45 availability"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_soft_drops_billboard_scatter_with_invalid_version_or_base_dimensions() {
        let base = base_octahedral_section([1, 1, 1]);
        let valid_scatter = billboard_direct_scatter_section_for(&base);
        let mut stale_version = valid_scatter.to_bytes();
        stale_version[0] = 0;
        let mut truncated_payload = valid_scatter.to_bytes();
        truncated_payload.pop();
        let wrong_dimensions =
            billboard_direct_scatter_section_for(&base_octahedral_section([2, 1, 1])).to_bytes();

        for (name, scatter_data) in [
            (
                "postretro_test_billboard_scatter_stale_version.prl",
                stale_version,
            ),
            (
                "postretro_test_billboard_scatter_short_payload.prl",
                truncated_payload,
            ),
            (
                "postretro_test_billboard_scatter_wrong_dimensions.prl",
                wrong_dimensions,
            ),
        ] {
            let sections = vec![
                geometry_blob(sample_geometry()),
                bvh_blob(sample_bvh_section()),
                octahedral_sh_volume_blob(base.clone()),
                prl_format::SectionBlob {
                    section_id: SectionId::BillboardDirectScatterVolume as u32,
                    version: 1,
                    data: scatter_data,
                },
                default_texture_cache_keys_blob(),
                default_fog_volumes_blob(),
            ];
            let tmp = write_prl_fixture(sections, name);
            let world = load_prl(tmp.to_str().unwrap())
                .expect("invalid optional billboard scatter must not reject the map");
            assert!(world.billboard_direct_scatter_volume.is_none());
            assert!(
                world
                    .animated_billboard_direct_scatter_delta_volumes
                    .is_none()
            );
            std::fs::remove_file(&tmp).ok();
        }
    }

    #[test]
    fn load_prl_soft_drops_billboard_scatter_with_invalid_animated_csr_shape() {
        let base = base_octahedral_section([1, 1, 1]);
        let animated_direct = animated_direct_delta_section_for(expected_affinity_dims(
            base.grid_dimensions,
            AFFINITY_FACTOR,
        ));
        let mut malformed_scatter =
            animated_billboard_direct_scatter_delta_section_for(&animated_direct).to_bytes();
        // Header (18 bytes) + one descriptor mapping (4 bytes) → CSR's
        // leading offset. A nonzero start invalidates the optional CSR shape.
        malformed_scatter[22..26].copy_from_slice(&1u32.to_le_bytes());
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base.clone()),
            billboard_direct_scatter_blob(billboard_direct_scatter_section_for(&base)),
            animated_direct_sh_delta_blob(animated_direct),
            prl_format::SectionBlob {
                section_id: SectionId::AnimatedBillboardDirectScatterDeltaVolumes as u32,
                version: 1,
                data: malformed_scatter,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_billboard_scatter_bad_csr.prl");
        let world = load_prl(tmp.to_str().unwrap())
            .expect("malformed optional animated scatter CSR must not reject the map");
        assert!(world.billboard_direct_scatter_volume.is_none());
        assert!(
            world
                .animated_billboard_direct_scatter_delta_volumes
                .is_none()
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_soft_drops_billboard_scatter_when_descriptor_mapping_disagrees_with_id45() {
        let base = base_octahedral_section([1, 1, 1]);
        let animated_direct = animated_direct_delta_section_for(expected_affinity_dims(
            base.grid_dimensions,
            AFFINITY_FACTOR,
        ));
        let mut animated_scatter =
            animated_billboard_direct_scatter_delta_section_for(&animated_direct);
        animated_scatter.animation_descriptor_indices[0] = 0;
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base.clone()),
            billboard_direct_scatter_blob(billboard_direct_scatter_section_for(&base)),
            animated_direct_sh_delta_blob(animated_direct),
            animated_billboard_direct_scatter_delta_blob(animated_scatter),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_billboard_scatter_descriptor_mapping_mismatch.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("descriptor disagreement must fall back without rejecting the map");
        assert!(world.billboard_direct_scatter_volume.is_none());
        assert!(
            world
                .animated_billboard_direct_scatter_delta_volumes
                .is_none()
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_soft_drops_billboard_scatter_with_invalid_dense_payload_length() {
        let base = base_octahedral_section([1, 1, 1]);
        let animated_direct = animated_direct_delta_section_for(expected_affinity_dims(
            base.grid_dimensions,
            AFFINITY_FACTOR,
        ));
        let mut truncated_payload =
            animated_billboard_direct_scatter_delta_section_for(&animated_direct).to_bytes();
        truncated_payload.pop();
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base.clone()),
            billboard_direct_scatter_blob(billboard_direct_scatter_section_for(&base)),
            animated_direct_sh_delta_blob(animated_direct),
            prl_format::SectionBlob {
                section_id: SectionId::AnimatedBillboardDirectScatterDeltaVolumes as u32,
                version: 1,
                data: truncated_payload,
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_billboard_scatter_bad_payload_length.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("bad optional animated scatter payload must not reject the map");
        assert!(world.billboard_direct_scatter_volume.is_none());
        assert!(
            world
                .animated_billboard_direct_scatter_delta_volumes
                .is_none()
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_disables_billboard_scatter_when_id45_lacks_id48() {
        let base = base_octahedral_section([1, 1, 1]);
        let animated_direct = animated_direct_delta_section_for(expected_affinity_dims(
            base.grid_dimensions,
            AFFINITY_FACTOR,
        ));
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            octahedral_sh_volume_blob(base.clone()),
            billboard_direct_scatter_blob(billboard_direct_scatter_section_for(&base)),
            animated_direct_sh_delta_blob(animated_direct),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_billboard_scatter_missing_animated_companion.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("missing optional id-48 companion must not reject the map");
        assert!(world.billboard_direct_scatter_volume.is_none());
        assert!(
            world
                .animated_billboard_direct_scatter_delta_volumes
                .is_none()
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_parses_entity_shadow_lights_when_direct_sh_is_present() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let direct_sh = minimal_direct_sh_volume_section();
        let direct_sh_delta = direct_delta_section_for(
            expected_affinity_dims(direct_sh.grid_dimensions, AFFINITY_FACTOR),
            vec![0],
        );
        let directory = direct_sh_cluster_directory();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(direct_sh),
            entity_shadow_lights_blob(vec![0]),
            direct_sh_delta_blob(direct_sh_delta),
            prl_format::SectionBlob {
                section_id: SectionId::CellLocator as u32,
                version: 1,
                data: CellLocatorSection {
                    root: FormatCellLocatorChild::Cell(0),
                    nodes: Vec::new(),
                }
                .to_bytes(),
            },
            cluster_directory_blob(directory.clone()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_entity_shadow_lights.prl");
        let world = load_prl(tmp.to_str().unwrap())
            .expect("PRL with DirectShVolume and EntityShadowLights must load");

        assert_eq!(world.entity_shadow_lights, vec![0]);
        assert!(world.direct_sh_delta_volumes.is_some());
        assert_eq!(world.cluster_directory, Some(directory));
        assert!(
            world.shadowmask_atlas.is_none(),
            "missing ShadowmaskAtlas must not clear EntityShadowLights or direct SH deltas"
        );

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_joins_shadowmask_groups_into_each_block_payload() {
        let extents = [(4, 4), (8, 4)];
        let lightmap = lightmap_section(&extents);
        let shadowmask = shadowmask_section(&extents, sample_face_owners());
        let direct_sh = minimal_direct_sh_volume_section();
        let direct_sh_delta = direct_delta_section_for(
            expected_affinity_dims(direct_sh.grid_dimensions, AFFINITY_FACTOR),
            vec![0],
        );
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(direct_sh),
            entity_shadow_lights_blob(vec![0]),
            direct_sh_delta_blob(direct_sh_delta),
            lightmap_blob(&extents),
            shadowmask_blob(shadowmask.clone()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_shadowmask_atlas.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("PRL with ShadowmaskAtlas must load");
        std::fs::remove_file(&tmp).ok();

        assert_eq!(world.lightmap, Some(lightmap.index()));
        assert_eq!(world.shadowmask_atlas, Some(shadowmask.index()));
        let payloads = &world.gpu_lighting_payloads.blocks;
        assert_eq!(payloads.len(), extents.len(), "one payload per cell block");
        for (block, payload) in payloads.iter().enumerate() {
            assert_eq!(payload.irradiance, lightmap.blocks[block].irradiance);
            assert_eq!(payload.direction, lightmap.blocks[block].direction);
            assert_eq!(
                payload.shadowmask.as_ref(),
                Some(&shadowmask.blocks[block]),
                "block {block}'s groups wait beside its texels for the GPU upload"
            );
        }
    }

    // The owner table reaches the forward pass as a per-vertex stream: each
    // face's entry on every vertex its triangles reference, recovered through
    // the BVH leaves because id 17 keeps no face index ranges.
    #[test]
    fn load_prl_stamps_each_faces_owners_and_mask_offset_onto_its_vertices() {
        use postretro_level_format::shadowmask_atlas::SpecOwnerVertex;
        let owners = sample_face_owners();
        let mut section = shadowmask_section(&[(4, 4)], owners.clone());
        section.mask_offsets = vec![[4, -8], [-12, 0]];
        let tmp = write_prl_fixture(
            selected_light_sections_with(shadowmask_blob(section.clone())),
            "postretro_test_shadowmask_vertex_owners.prl",
        );
        let world = load_prl(tmp.to_str().unwrap()).expect("fixture loads");
        std::fs::remove_file(&tmp).ok();

        assert_eq!(world.vertex_spec_owners.len(), world.vertices.len());
        let stamped = |face: usize| SpecOwnerVertex {
            owners: owners[face],
            mask_offset: section.mask_offsets[face],
        };
        // `sample_geometry`: face 0 draws vertices 0..3, face 1 vertices 3..6.
        assert_eq!(&world.vertex_spec_owners[..3], &[stamped(0); 3]);
        assert_eq!(&world.vertex_spec_owners[3..], &[stamped(1); 3]);
    }

    // A missing id 42: every vertex carries the empty entry, at full vertex
    // count, so no face draws static non-SDF world specular.
    #[test]
    fn load_prl_without_shadowmask_gives_every_vertex_no_owners() {
        use postretro_level_format::shadowmask_atlas::SpecOwnerVertex;
        let sections: Vec<_> = selected_light_sections_with(default_fog_volumes_blob())
            .into_iter()
            .take(9)
            .collect();
        assert!(
            sections
                .iter()
                .all(|blob| blob.section_id != SectionId::ShadowmaskAtlas as u32)
        );
        let tmp = write_prl_fixture(sections, "postretro_test_shadowmask_absent_owners.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("id 42 is optional");
        std::fs::remove_file(&tmp).ok();

        assert!(world.shadowmask_atlas.is_none());
        assert!(!world.vertices.is_empty());
        assert_eq!(
            world.vertex_spec_owners,
            vec![SpecOwnerVertex::EMPTY; world.vertices.len()]
        );
    }

    // Id 42 pairs with id 22 block for block, so a malformed section fails the
    // load rather than degrading to fully lit.
    #[test]
    fn load_prl_rejects_malformed_shadowmask() {
        let mut malformed = shadowmask_blob(shadowmask_section(&[(4, 4)], sample_face_owners()));
        malformed
            .data
            .pop()
            .expect("fixture shadowmask payload must be non-empty");
        let tmp = write_prl_fixture(
            selected_light_sections_with(malformed),
            "postretro_test_malformed_shadowmask_atlas.prl",
        );
        let error = load_prl(tmp.to_str().unwrap())
            .expect_err("a malformed ShadowmaskAtlas must fail the load");
        std::fs::remove_file(&tmp).ok();
        assert!(
            error
                .to_string()
                .contains("ShadowmaskAtlas validation error"),
            "{error}"
        );
    }

    // The owner table is checked against the level it
    // loads beside — id 17's face count and the static spec-light count — and
    // the retired per-light-slot layout asks for a rebake.
    #[test]
    fn load_prl_rejects_owners_the_level_contradicts_and_the_retired_slot_layout() {
        use postretro_level_format::shadowmask_atlas::SHADOWMASK_OWNER_EMPTY as E;
        let mut smb6 = shadowmask_blob(shadowmask_section(&[(4, 4)], sample_face_owners()));
        smb6.data[..4].copy_from_slice(b"SMB6");
        for (label, blob, expected) in [
            (
                "face-count",
                shadowmask_blob(shadowmask_section(&[(4, 4)], vec![[0, E, E, E]])),
                "shadowmask face count 1 does not match id 17's 2",
            ),
            (
                // Two static lights, so spec index 2 names no spec light: it
                // is the directional light's global index (its compact
                // index is 1).
                "owner-past-static-count",
                shadowmask_blob(shadowmask_section(
                    &[(4, 4)],
                    vec![[0, 2, E, E], [E, E, E, E]],
                )),
                "owner 2 is not below the static spec-light count 2",
            ),
            ("smb6", smb6, "re-bake the level"),
        ] {
            let tmp = write_prl_fixture(
                selected_light_sections_with(blob),
                &format!("postretro_test_shadowmask_reject_{label}.prl"),
            );
            let error = load_prl(tmp.to_str().unwrap()).expect_err("the load must fail");
            std::fs::remove_file(&tmp).ok();
            let message = error.to_string();
            assert!(
                message.contains("ShadowmaskAtlas validation error"),
                "{label}: {message}"
            );
            assert!(message.contains(expected), "{label}: {message}");
        }
    }

    /// The selected-light fixture, with `shadowmask` last. Nine sections
    /// precede it.
    fn selected_light_sections_with(
        shadowmask: prl_format::SectionBlob,
    ) -> Vec<prl_format::SectionBlob> {
        let direct_sh = minimal_direct_sh_volume_section();
        let direct_sh_delta = direct_delta_section_for(
            expected_affinity_dims(direct_sh.grid_dimensions, AFFINITY_FACTOR),
            vec![0],
        );
        vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(direct_sh),
            entity_shadow_lights_blob(vec![0]),
            direct_sh_delta_blob(direct_sh_delta),
            lightmap_blob(&[(4, 4)]),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            shadowmask,
        ]
    }

    /// A ShadowmaskAtlas payload in the retired untagged raw `Rgba8Unorm` layout.
    fn pre_bc5_shadowmask_blob(
        width: u32,
        height: u32,
        layer_count: u32,
    ) -> prl_format::SectionBlob {
        let mut data = Vec::new();
        for word in [width, height, layer_count, 1] {
            data.extend_from_slice(&word.to_le_bytes());
        }
        data.extend_from_slice(&[0, 0, 0, 0]);
        data.resize(
            data.len() + width as usize * height as usize * layer_count as usize * 4,
            255,
        );
        prl_format::SectionBlob {
            section_id: SectionId::ShadowmaskAtlas as u32,
            version: 1,
            data,
        }
    }

    // Lifecycle: the loaded world keeps the id-42 owner table and both block
    // indices; the payloads leave in one take and cannot be taken twice.
    #[test]
    fn taking_gpu_lighting_payloads_leaves_indices_and_nothing_to_take_twice() {
        let section = shadowmask_section(&[(4, 4)], sample_face_owners());
        let tmp = write_prl_fixture(
            selected_light_sections_with(shadowmask_blob(section.clone())),
            "postretro_test_take_gpu_lighting_payloads.prl",
        );
        let mut world = load_prl(tmp.to_str().unwrap()).expect("fixture loads");
        std::fs::remove_file(&tmp).ok();

        let lightmap_index = world.lightmap.clone().expect("fixture has id 22");
        let taken = world.take_gpu_lighting_payloads();
        assert_eq!(taken.blocks.len(), 1, "id-22 payloads move out");
        assert_eq!(
            taken.blocks[0].irradiance.len(),
            4 * 4 * postretro_level_format::lightmap::IRRADIANCE_TEXEL_BYTES
        );
        assert_eq!(taken.blocks[0].shadowmask, Some(section.blocks[0].clone()));

        assert_eq!(world.lightmap, Some(lightmap_index), "id-22 index stays");
        let kept = world.shadowmask_atlas.as_ref().expect("id-42 index stays");
        assert_eq!(kept.records.len(), 1);
        assert_eq!(
            kept.owners,
            sample_face_owners(),
            "the owner table stays with the level"
        );
        assert_eq!(world.lighting().shadowmask_atlas, Some(kept));
        assert_eq!(
            world.take_gpu_lighting_payloads(),
            GpuLightingPayloads::default(),
            "nothing remains to upload twice"
        );
    }

    // Pins: stale-payload, stale-payload-tag-collision. A pre-change id 42
    // fails the load; bytes that read as a valid tag must fail too.
    #[test]
    fn load_prl_rejects_a_pre_bc5_shadowmask_layout() {
        use postretro_level_format::shadowmask_atlas::SHADOWMASK_FORMAT_OWNED_BC5_RG_BLOCKS;
        for (label, blob) in [
            ("raw", pre_bc5_shadowmask_blob(4, 4, 2)),
            (
                "tag-collision",
                pre_bc5_shadowmask_blob(SHADOWMASK_FORMAT_OWNED_BC5_RG_BLOCKS, 0, 2),
            ),
        ] {
            let tmp = write_prl_fixture(
                selected_light_sections_with(blob),
                &format!("postretro_test_pre_bc5_shadowmask_{label}.prl"),
            );
            let error =
                load_prl(tmp.to_str().unwrap()).expect_err("a stale id 42 must fail the load");
            std::fs::remove_file(&tmp).ok();
            assert!(
                error
                    .to_string()
                    .contains("ShadowmaskAtlas validation error"),
                "{label}: {error}"
            );
        }
    }

    // A section whose faces all have no owner is valid: it still carries the
    // block planes, and every vertex reads the empty entry.
    #[test]
    fn load_prl_keeps_a_shadowmask_section_whose_faces_have_no_owners() {
        use postretro_level_format::shadowmask_atlas::NO_FACE_OWNERS;
        let section = shadowmask_section(&[(4, 4)], vec![NO_FACE_OWNERS; 2]);
        let tmp = write_prl_fixture(
            selected_light_sections_with(shadowmask_blob(section.clone())),
            "postretro_test_ownerless_shadowmask.prl",
        );
        let world = load_prl(tmp.to_str().unwrap()).expect("an ownerless id 42 must load");
        std::fs::remove_file(&tmp).ok();
        assert_eq!(world.shadowmask_atlas, Some(section.index()));
        assert_eq!(
            world.gpu_lighting_payloads.blocks[0].shadowmask,
            Some(section.blocks[0].clone())
        );
        assert_eq!(
            world.vertex_spec_owners,
            vec![
                postretro_level_format::shadowmask_atlas::SpecOwnerVertex::EMPTY;
                world.vertices.len()
            ]
        );
    }

    // Id 41 disagreeing with id 34 clears the promotion set (ids 40 and
    // 41), but id 42 belongs to static specular, not promotion: it stays,
    // owners unchanged.
    #[test]
    fn load_prl_clears_direct_selection_set_when_id41_validity_disagrees_with_id34() {
        let direct_sh = minimal_direct_sh_volume_section();
        let mut direct_sh_delta = direct_delta_section_for(
            expected_affinity_dims(direct_sh.grid_dimensions, AFFINITY_FACTOR),
            vec![0],
        );
        // The section validates its own compact length, but id 34 marks the
        // fixture probe valid. This must clear ids 40 and 41 before renderer
        // buffer construction rather than letting the mask misalign later CSR entries.
        direct_sh_delta.valid_probe_masks[0] = 0;
        direct_sh_delta.delta_subblocks.clear();
        let shadowmask = shadowmask_section(&[(4, 4)], sample_face_owners());
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(direct_sh),
            entity_shadow_lights_blob(vec![0]),
            direct_sh_delta_blob(direct_sh_delta),
            lightmap_blob(&[(4, 4)]),
            shadowmask_blob(shadowmask.clone()),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_direct_delta_validity_mismatch.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("an id-41/id-34 validity mismatch should degrade only promotion");
        std::fs::remove_file(&tmp).ok();

        assert!(world.entity_shadow_lights.is_empty());
        assert!(world.direct_sh_delta_volumes.is_none());
        assert_eq!(world.shadowmask_atlas, Some(shadowmask.index()));
        assert_eq!(
            world.gpu_lighting_payloads.blocks[0].shadowmask,
            Some(shadowmask.blocks[0].clone()),
            "id 42's groups still wait for the GPU upload"
        );
    }

    // A level whose id 40 is cleared at load because id 41 is
    // missing keeps id 42 whole. Formerly promoted owners keep their owner
    // entries, so they keep shadowed specular; with id 40 empty they have no
    // promoted record, so they subtract nothing.
    #[test]
    fn load_prl_keeps_shadowmask_owners_when_missing_direct_deltas_clear_the_selection() {
        let shadowmask = shadowmask_section(&[(4, 4)], sample_face_owners());
        let sections: Vec<_> = selected_light_sections_with(shadowmask_blob(shadowmask.clone()))
            .into_iter()
            .filter(|blob| blob.section_id != SectionId::DirectShDeltaVolumes as u32)
            .collect();
        let tmp = write_prl_fixture(sections, "postretro_test_shadowmask_without_id41.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("missing id 41 degrades promotion only");
        std::fs::remove_file(&tmp).ok();

        assert!(
            world.entity_shadow_lights.is_empty(),
            "no id 41 clears id 40"
        );
        assert!(world.direct_sh_delta_volumes.is_none());
        let kept = world
            .shadowmask_atlas
            .as_ref()
            .expect("clearing id 40 never drops id 42");
        assert_eq!(kept, &shadowmask.index(), "owners and records unchanged");
        assert_eq!(kept.owners, sample_face_owners());
        let owners = sample_face_owners();
        let stamped: Vec<_> = world.vertex_spec_owners.iter().map(|v| v.owners).collect();
        assert_eq!(&stamped[..3], &[owners[0]; 3]);
        assert_eq!(&stamped[3..], &[owners[1]; 3]);
        assert_eq!(
            world.gpu_lighting_payloads.blocks[0].shadowmask,
            Some(shadowmask.blocks[0].clone())
        );
    }

    // Id 42 has no frame without id 22's blocks, so the pair is malformed.
    #[test]
    fn load_prl_rejects_shadowmask_atlas_without_lightmap() {
        let direct_sh = minimal_direct_sh_volume_section();
        let direct_sh_delta = direct_delta_section_for(
            expected_affinity_dims(direct_sh.grid_dimensions, AFFINITY_FACTOR),
            vec![0],
        );
        let sections = vec![
            geometry_blob(sample_geometry()),
            bvh_blob(sample_bvh_section()),
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(direct_sh),
            entity_shadow_lights_blob(vec![0]),
            direct_sh_delta_blob(direct_sh_delta),
            shadowmask_blob(shadowmask_section(&[(4, 4)], sample_face_owners())),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_shadowmask_atlas_without_lightmap.prl",
        );
        let error = load_prl(tmp.to_str().unwrap())
            .expect_err("ShadowmaskAtlas without Lightmap must fail the load");
        std::fs::remove_file(&tmp).ok();
        assert!(
            error
                .to_string()
                .contains("present without a Lightmap section"),
            "{error}"
        );
    }

    #[test]
    fn load_prl_degrades_malformed_entity_shadow_lights_to_empty() {
        // A malformed EntityShadowLights section (non-ascending indices) must warn
        // and degrade to empty — not brick the whole level load — mirroring the
        // sibling DirectShDeltaVolumes degradation path.
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(minimal_direct_sh_volume_section()),
            entity_shadow_lights_blob(vec![2, 1]),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_entity_shadow_lights_malformed.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("malformed EntityShadowLights must degrade to empty, not fail load");

        assert!(world.entity_shadow_lights.is_empty());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_degrades_invalid_entity_shadow_light_selection_to_empty() {
        // A structurally valid section that selects an ineligible light (index 1
        // is dynamic-tier in `sample_alpha_lights`) must warn and degrade to
        // empty, not fail the whole load.
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(minimal_direct_sh_volume_section()),
            entity_shadow_lights_blob(vec![1]),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_entity_shadow_lights_invalid_selection.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("invalid EntityShadowLights selection must degrade to empty, not fail load");

        assert!(world.entity_shadow_lights.is_empty());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_clears_entity_shadow_lights_without_direct_sh_deltas() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(minimal_direct_sh_volume_section()),
            entity_shadow_lights_blob(vec![0]),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_entity_shadow_lights_no_delta.prl");
        let world = load_prl(tmp.to_str().unwrap())
            .expect("EntityShadowLights without DirectShDeltaVolumes must degrade to empty");

        assert!(world.entity_shadow_lights.is_empty());
        assert!(world.direct_sh_delta_volumes.is_none());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_ignores_direct_sh_deltas_without_entity_shadow_lights() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let direct_sh = minimal_direct_sh_volume_section();
        let direct_sh_delta = direct_delta_section_for(
            expected_affinity_dims(direct_sh.grid_dimensions, AFFINITY_FACTOR),
            Vec::new(),
        );
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(direct_sh),
            direct_sh_delta_blob(direct_sh_delta),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_direct_sh_deltas_no_entity_shadow_lights.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("DirectShDeltaVolumes without EntityShadowLights must load as no promotion");

        assert!(world.entity_shadow_lights.is_empty());
        assert!(world.direct_sh_delta_volumes.is_none());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_clears_entity_shadow_lights_when_direct_sh_deltas_are_unusable() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let direct_sh = minimal_direct_sh_volume_section();
        let direct_sh_delta = direct_delta_section_for(
            expected_affinity_dims(direct_sh.grid_dimensions, AFFINITY_FACTOR),
            vec![1],
        );
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            direct_sh_volume_blob(direct_sh),
            entity_shadow_lights_blob(vec![0]),
            direct_sh_delta_blob(direct_sh_delta),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_entity_shadow_lights_bad_delta.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("unusable DirectShDeltaVolumes must degrade to no promotion");

        assert!(world.entity_shadow_lights.is_empty());
        assert!(world.direct_sh_delta_volumes.is_none());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_clears_entity_shadow_lights_when_direct_sh_deltas_are_partial() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let direct_sh = minimal_direct_sh_volume_section();
        let direct_sh_delta = direct_delta_section_for(
            expected_affinity_dims(direct_sh.grid_dimensions, AFFINITY_FACTOR),
            vec![0],
        );
        let mut alpha_lights = sample_alpha_lights();
        alpha_lights.lights[1].is_dynamic = false;
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: alpha_lights.to_bytes(),
            },
            direct_sh_volume_blob(direct_sh),
            entity_shadow_lights_blob(vec![0, 1]),
            direct_sh_delta_blob(direct_sh_delta),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_entity_shadow_lights_partial_delta.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("partial DirectShDeltaVolumes must degrade to no promotion");

        assert!(world.entity_shadow_lights.is_empty());
        assert!(world.direct_sh_delta_volumes.is_none());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_ignores_entity_shadow_lights_without_direct_sh() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::AlphaLights as u32,
                version: 1,
                data: sample_alpha_lights().to_bytes(),
            },
            entity_shadow_lights_blob(vec![0, 2]),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(
            sections,
            "postretro_test_entity_shadow_lights_no_direct.prl",
        );
        let world = load_prl(tmp.to_str().unwrap())
            .expect("EntityShadowLights without DirectShVolume must degrade to empty");

        assert!(world.entity_shadow_lights.is_empty());

        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_absent_fog_cell_masks_yields_none() {
        let geom = sample_geometry();
        let bvh = sample_bvh_section();

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geom.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
        ];

        let tmp = write_prl_fixture(sections, "postretro_test_no_fog_cell_masks.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("should load");
        assert!(
            world.fog_cell_masks.is_none(),
            "absent FogCellMasks section should yield None"
        );

        std::fs::remove_file(&tmp).ok();
    }

    // --- CellDrawIndex (section 37) cross-validation + load ---

    use postretro_level_format::cell_draw_index::{
        CELL_DRAW_INDEX_VERSION, CellDrawIndexSection, Span,
    };

    /// A runtime BVH leaf with the fields the cross-validation reads. Other
    /// fields are filler; the validator only inspects `material_bucket_id`,
    /// `index_count`, and `cell_id`.
    fn rt_bvh_leaf(material_bucket_id: u32, index_count: u32, cell_id: u32) -> BvhLeaf {
        BvhLeaf {
            aabb_min: [0.0; 3],
            material_bucket_id,
            aabb_max: [1.0; 3],
            index_offset: 0,
            index_count,
            cell_id,
            chunk_range_start: 0,
            chunk_range_count: 0,
        }
    }

    /// Cell with only the drawability-relevant flags set.
    fn draw_index_cell(is_solid: bool, face_count: u32) -> CellData {
        simple_cell(Vec3::ZERO, Vec3::splat(1.0), 0, face_count, is_solid)
    }

    /// Two drawable cells, one drawable BVH leaf each, all in bucket 0.
    /// cell 0 → bvh leaf 0, cell 1 → bvh leaf 1.
    fn two_cell_setup() -> (Vec<BvhLeaf>, Vec<CellData>) {
        let bvh_leaves = vec![rt_bvh_leaf(0, 3, 0), rt_bvh_leaf(0, 3, 1)];
        let cells = vec![draw_index_cell(false, 1), draw_index_cell(false, 1)];
        (bvh_leaves, cells)
    }

    fn valid_two_cell_section() -> CellDrawIndexSection {
        CellDrawIndexSection {
            cell_count: 2,
            span_count: 2,
            cell_span_offset: vec![0, 1, 2],
            spans: vec![
                Span {
                    leaf_start: 0,
                    leaf_count: 1,
                },
                Span {
                    leaf_start: 1,
                    leaf_count: 1,
                },
            ],
        }
    }

    #[test]
    fn validate_cell_draw_index_accepts_valid_section() {
        let (bvh_leaves, leaves) = two_cell_setup();
        let section = valid_two_cell_section();
        assert!(
            validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
                .is_ok()
        );
    }

    #[test]
    fn validate_cell_draw_index_rejects_unsupported_version() {
        let (bvh_leaves, leaves) = two_cell_setup();
        let section = valid_two_cell_section();
        let err =
            validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION + 1)
                .unwrap_err();
        assert!(err.contains("version"), "got: {err}");
    }

    #[test]
    fn validate_cell_draw_index_rejects_wrong_cell_count() {
        let (bvh_leaves, _) = two_cell_setup();
        // Only one cell but the section declares two cells.
        let leaves = vec![draw_index_cell(false, 1)];
        let section = valid_two_cell_section();
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(err.contains("cell_count"), "got: {err}");
    }

    #[test]
    fn validate_cell_draw_index_rejects_span_out_of_bounds() {
        let (bvh_leaves, leaves) = two_cell_setup();
        let mut section = valid_two_cell_section();
        // cell 1's span runs past the 2-leaf BVH array.
        section.spans[1] = Span {
            leaf_start: 1,
            leaf_count: 5,
        };
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(err.contains("exceeds total BVH leaves"), "got: {err}");
    }

    #[test]
    fn validate_cell_draw_index_rejects_wrong_cell_span() {
        // bvh leaf 1 belongs to cell 1, but here cell 0 claims [0,2).
        let bvh_leaves = vec![rt_bvh_leaf(0, 3, 0), rt_bvh_leaf(0, 3, 1)];
        let leaves = vec![draw_index_cell(false, 1), draw_index_cell(false, 1)];
        let section = CellDrawIndexSection {
            cell_count: 2,
            span_count: 1,
            cell_span_offset: vec![0, 1, 1],
            spans: vec![Span {
                leaf_start: 0,
                leaf_count: 2,
            }],
        };
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(err.contains("wrong cell"), "got: {err}");
    }

    #[test]
    fn validate_cell_draw_index_rejects_non_drawable_leaf_coverage() {
        // cell 1's BVH leaf has zero indices — not drawable, but the index
        // tries to cover it.
        let bvh_leaves = vec![rt_bvh_leaf(0, 3, 0), rt_bvh_leaf(0, 0, 1)];
        let leaves = vec![draw_index_cell(false, 1), draw_index_cell(false, 1)];
        let section = valid_two_cell_section();
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(err.contains("non-drawable BVH leaf"), "got: {err}");
    }

    #[test]
    fn validate_cell_draw_index_rejects_span_on_non_drawable_cell() {
        // cell 1 is solid (non-drawable) but the index gives it a span.
        let bvh_leaves = vec![rt_bvh_leaf(0, 3, 0), rt_bvh_leaf(0, 3, 1)];
        let leaves = vec![draw_index_cell(false, 1), draw_index_cell(true, 0)];
        let section = valid_two_cell_section();
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(err.contains("non-drawable BVH leaf"), "got: {err}");
    }

    // Regression guard for the review question: a span covering a leaf with
    // `index_count > 0` whose cell is non-drawable BECAUSE it is zero-face (but
    // NOT solid). `rejects_span_on_non_drawable_cell` covers the solid+zero-face
    // case; this isolates the other non-drawable sub-case so both halves of
    // `cell_is_drawable = !is_solid && face_count > 0` are pinned. The validator
    // already enforces this via the in-span `!leaf_is_drawable` check (a leaf is
    // drawable only if its cell is), so it must return Err.
    #[test]
    fn validate_cell_draw_index_rejects_index_count_leaf_on_zero_face_cell() {
        // cell 1: non-solid but zero faces → non-drawable. Its BVH leaf has
        // index_count == 3 (> 0), yet the index tries to cover it.
        let bvh_leaves = vec![rt_bvh_leaf(0, 3, 0), rt_bvh_leaf(0, 3, 1)];
        let leaves = vec![draw_index_cell(false, 1), draw_index_cell(false, 0)];
        let section = valid_two_cell_section();
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(err.contains("non-drawable BVH leaf"), "got: {err}");
    }

    #[test]
    fn validate_cell_draw_index_rejects_bucket_crossing_span() {
        // cell 0 owns two BVH leaves in different buckets; one span can't cover
        // both.
        let bvh_leaves = vec![rt_bvh_leaf(0, 3, 0), rt_bvh_leaf(1, 3, 0)];
        let leaves = vec![draw_index_cell(false, 1)];
        let section = CellDrawIndexSection {
            cell_count: 1,
            span_count: 1,
            cell_span_offset: vec![0, 1],
            spans: vec![Span {
                leaf_start: 0,
                leaf_count: 2,
            }],
        };
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(err.contains("material bucket"), "got: {err}");
    }

    #[test]
    fn validate_cell_draw_index_rejects_non_maximal_run() {
        // cell 0 owns leaves 0,1 in the same bucket but splits them into two
        // abutting spans that should have been one.
        let bvh_leaves = vec![rt_bvh_leaf(0, 3, 0), rt_bvh_leaf(0, 3, 0)];
        let leaves = vec![draw_index_cell(false, 1)];
        let section = CellDrawIndexSection {
            cell_count: 1,
            span_count: 2,
            cell_span_offset: vec![0, 2],
            spans: vec![
                Span {
                    leaf_start: 0,
                    leaf_count: 1,
                },
                Span {
                    leaf_start: 1,
                    leaf_count: 1,
                },
            ],
        };
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(err.contains("non-maximal"), "got: {err}");
    }

    #[test]
    fn validate_cell_draw_index_rejects_missing_drawable_leaf() {
        // cell 1's drawable leaf is never covered (cell 1 row is empty).
        let (bvh_leaves, leaves) = two_cell_setup();
        let section = CellDrawIndexSection {
            cell_count: 2,
            span_count: 1,
            cell_span_offset: vec![0, 1, 1],
            spans: vec![Span {
                leaf_start: 0,
                leaf_count: 1,
            }],
        };
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(err.contains("missing from the draw index"), "got: {err}");
    }

    #[test]
    fn validate_cell_draw_index_rejects_non_drawable_cell_with_nonempty_row() {
        // cell 0 drawable; cell 1 solid (non-drawable) yet carries a span over a
        // bvh leaf that names cell 1. The leaf is non-drawable (solid cell), so
        // the in-span drawability check fires first — both surface the
        // "non-drawable cell shouldn't have a row" intent.
        let bvh_leaves = vec![rt_bvh_leaf(0, 3, 0), rt_bvh_leaf(0, 0, 1)];
        let leaves = vec![draw_index_cell(false, 1), draw_index_cell(true, 0)];
        let section = valid_two_cell_section();
        let err = validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
            .unwrap_err();
        assert!(
            err.contains("non-drawable") || err.contains("non-empty CSR row"),
            "got: {err}"
        );
    }

    #[test]
    fn validate_cell_draw_index_rejects_overlapping_coverage() {
        // Two cells, but both spans cover bvh leaf 0 (cell 1's span re-covers).
        // Construct directly to bypass structural CSR checks at this layer.
        let bvh_leaves = vec![rt_bvh_leaf(0, 3, 0), rt_bvh_leaf(0, 3, 1)];
        let leaves = vec![draw_index_cell(false, 1), draw_index_cell(false, 1)];
        // cell 0 → [0,1); cell 1 → also [0,1) (wrong + overlap). The wrong-cell
        // check trips first, which is itself a rejection — assert it fails.
        let section = CellDrawIndexSection {
            cell_count: 2,
            span_count: 2,
            cell_span_offset: vec![0, 1, 2],
            spans: vec![
                Span {
                    leaf_start: 0,
                    leaf_count: 1,
                },
                Span {
                    leaf_start: 0,
                    leaf_count: 1,
                },
            ],
        };
        assert!(
            validate_cell_draw_index(&section, &bvh_leaves, &leaves, CELL_DRAW_INDEX_VERSION)
                .is_err()
        );
    }

    fn cell_draw_index_blob(section: &CellDrawIndexSection) -> prl_format::SectionBlob {
        prl_format::SectionBlob {
            section_id: SectionId::CellDrawIndex as u32,
            version: CELL_DRAW_INDEX_VERSION as u16,
            data: section.to_bytes(),
        }
    }

    fn base_cell_draw_index_sections() -> Vec<prl_format::SectionBlob> {
        vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: sample_geometry().to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: sample_bvh_section().to_bytes(),
            },
            default_cells_blob(),
            default_cell_locator_blob(),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            environment_volumes_blob(&EnvironmentVolumesSection::default()),
        ]
    }

    #[test]
    fn load_prl_absent_cell_draw_index_for_nonempty_bvh_is_error() {
        let mut sections = base_cell_draw_index_sections();
        sections.push(default_octahedral_sh_volume_blob());
        let tmp = write_prl_fixture_raw(sections, "postretro_test_no_cell_draw_index.prl");
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "CellDrawIndex",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_rejects_cell_draw_index_for_empty_bvh() {
        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: empty_geometry().to_bytes(),
            },
            empty_bvh_blob(),
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells_with_second_flag(0).to_bytes(),
            },
            default_cell_locator_blob(),
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            cell_draw_index_blob(&valid_two_cell_section()),
        ];
        let tmp = write_prl_fixture(
            sections,
            "postretro_test_empty_bvh_with_cell_draw_index.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "CellDrawIndex",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }

    #[test]
    fn load_prl_parses_valid_cell_draw_index() {
        let mut sections = base_cell_draw_index_sections();
        sections.push(cell_draw_index_blob(&valid_two_cell_section()));
        let tmp = write_prl_fixture(sections, "postretro_test_valid_cell_draw_index.prl");
        let world = load_prl(tmp.to_str().unwrap()).expect("PRL with valid index must load");
        let index = world
            .cell_draw_index
            .as_ref()
            .expect("valid CellDrawIndex must round-trip into LevelWorld");
        assert_eq!(index.cell_count, 2);
        assert_eq!(index.span_count, 2);
        std::fs::remove_file(&tmp).ok();
    }

    /// Every representative invalid section is fatal once the BVH is non-empty.
    #[test]
    fn load_prl_invalid_cell_draw_index_is_error() {
        // (label, section) pairs covering the representative reject cases.
        let cases: Vec<(&str, CellDrawIndexSection)> = vec![
            (
                "wrong cell_count",
                CellDrawIndexSection {
                    cell_count: 3, // topology has 2 cells
                    span_count: 2,
                    cell_span_offset: vec![0, 1, 2, 2],
                    spans: vec![
                        Span {
                            leaf_start: 0,
                            leaf_count: 1,
                        },
                        Span {
                            leaf_start: 1,
                            leaf_count: 1,
                        },
                    ],
                },
            ),
            (
                "span out of bounds",
                CellDrawIndexSection {
                    cell_count: 2,
                    span_count: 2,
                    cell_span_offset: vec![0, 1, 2],
                    spans: vec![
                        Span {
                            leaf_start: 0,
                            leaf_count: 1,
                        },
                        Span {
                            leaf_start: 1,
                            leaf_count: 9, // runs past the 2-leaf array
                        },
                    ],
                },
            ),
            (
                "wrong-cell span",
                CellDrawIndexSection {
                    cell_count: 2,
                    span_count: 1,
                    cell_span_offset: vec![0, 1, 1],
                    spans: vec![Span {
                        leaf_start: 0,
                        leaf_count: 2, // cell 0 claiming leaf 1 (cell 1's)
                    }],
                },
            ),
            (
                "missing drawable leaf",
                CellDrawIndexSection {
                    cell_count: 2,
                    span_count: 1,
                    cell_span_offset: vec![0, 1, 1],
                    spans: vec![Span {
                        leaf_start: 0,
                        leaf_count: 1, // cell 1's leaf never covered
                    }],
                },
            ),
        ];

        for (i, (label, section)) in cases.into_iter().enumerate() {
            let mut sections = base_cell_draw_index_sections();
            sections.push(cell_draw_index_blob(&section));
            let tmp = write_prl_fixture(
                sections,
                &format!("postretro_test_invalid_cell_draw_index_{i}.prl"),
            );
            let err = load_prl(tmp.to_str().unwrap())
                .err()
                .unwrap_or_else(|| panic!("[{label}] load should fail"));
            assert!(
                matches!(
                    err,
                    PrlLoadError::SectionValidation {
                        section: "CellDrawIndex",
                        ..
                    }
                ),
                "[{label}] expected CellDrawIndex validation error, got {err:?}"
            );
            std::fs::remove_file(&tmp).ok();
        }
    }

    /// A bucket-crossing span is fatal at the load layer too.
    #[test]
    fn load_prl_bucket_crossing_cell_draw_index_is_error() {
        // Build a BVH whose two leaves for cell 0 sit in different buckets, then
        // hand the index a single span covering both.
        let bvh = BvhSection {
            nodes: sample_bvh_section().nodes,
            leaves: vec![
                FormatBvhLeaf {
                    aabb_min: [0.0, 0.0, 0.0],
                    material_bucket_id: 0,
                    aabb_max: [2.0, 2.0, 2.0],
                    index_offset: 0,
                    index_count: 3,
                    cell_id: 0,
                    chunk_range_start: 0,
                    chunk_range_count: 0,
                },
                FormatBvhLeaf {
                    aabb_min: [9.0, 0.0, 0.0],
                    material_bucket_id: 1,
                    aabb_max: [12.0, 2.0, 2.0],
                    index_offset: 3,
                    index_count: 3,
                    cell_id: 0,
                    chunk_range_start: 0,
                    chunk_range_count: 0,
                },
            ],
            root_node_index: 0,
        };
        let section = CellDrawIndexSection {
            cell_count: 1,
            span_count: 1,
            cell_span_offset: vec![0, 1],
            spans: vec![Span {
                leaf_start: 0,
                leaf_count: 2, // crosses bucket 0 → 1
            }],
        };
        let cells = CellsSection {
            cells: vec![CellRecord {
                bounds_min: [0.0, 0.0, 0.0],
                bounds_max: [12.0, 2.0, 2.0],
                flags: CELL_FLAG_DRAWABLE,
                face_start: 0,
                face_count: 2,
                portal_ref_start: 0,
                portal_ref_count: 0,
            }],
            portal_refs: Vec::new(),
        };
        let locator = CellLocatorSection {
            root: FormatCellLocatorChild::Cell(0),
            nodes: Vec::new(),
        };
        let mut geometry = sample_geometry();
        for face in &mut geometry.faces {
            face.leaf_index = 0;
        }

        let sections = vec![
            prl_format::SectionBlob {
                section_id: SectionId::Geometry as u32,
                version: GEOMETRY_CONTAINER_VERSION,
                data: geometry.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Bvh as u32,
                version: 1,
                data: bvh.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::Cells as u32,
                version: 1,
                data: cells.to_bytes(),
            },
            prl_format::SectionBlob {
                section_id: SectionId::CellLocator as u32,
                version: 1,
                data: locator.to_bytes(),
            },
            default_texture_cache_keys_blob(),
            default_fog_volumes_blob(),
            cell_draw_index_blob(&section),
        ];
        let tmp = write_prl_fixture(
            sections,
            "postretro_test_bucket_crossing_cell_draw_index.prl",
        );
        let err = load_prl(tmp.to_str().unwrap()).unwrap_err();
        assert!(
            matches!(
                err,
                PrlLoadError::SectionValidation {
                    section: "CellDrawIndex",
                    ..
                }
            ),
            "got {err:?}"
        );
        std::fs::remove_file(&tmp).ok();
    }
}
