// Compiler data types shared across parse, partition, and pack stages.
// See: context/lib/build_pipeline.md §PRL Compilation

use glam::DVec3;
use postretro_foundation::SlopeParams;
use serde::{Deserialize, Serialize};

use crate::area_light::emitter::AreaEmitter;
use crate::member_groups::MemberGroups;
use postretro_level_format::trigger_volumes::TargetScope;

impl Default for TextureProjection {
    fn default() -> Self {
        TextureProjection::Standard {
            u_offset: 0.0,
            v_offset: 0.0,
            angle: 0.0,
            scale_u: 1.0,
            scale_v: 1.0,
        }
    }
}

/// Texture projection extracted from the .map file.
///
/// Stored in Quake-space coordinates because the projection math depends on
/// matching the original axis convention. UV computation in `geometry.rs`
/// converts engine-space vertices back to Quake space before applying these.
#[derive(Debug, Clone)]
pub enum TextureProjection {
    /// Standard (idTech2) format: project onto closest axis-aligned plane,
    /// then apply rotation, scale, and offset.
    Standard {
        u_offset: f64,
        v_offset: f64,
        angle: f64,
        scale_u: f64,
        scale_v: f64,
    },
    /// Valve 220 format: explicit U/V projection axes with per-axis offset.
    Valve {
        u_axis: DVec3,
        u_offset: f64,
        v_axis: DVec3,
        v_offset: f64,
        scale_u: f64,
        scale_v: f64,
    },
}

/// A convex world face polygon emitted by brush-side projection.
///
/// Produced by clipping each brush side against the BSP tree and routing
/// surviving fragments into empty leaves. Carries source-brush attribution for
/// the coplanar tiebreaker at leaf emission.
#[derive(Debug, Clone)]
pub struct Face {
    /// Vertex positions in winding order (engine space, Y-up, meters).
    pub vertices: Vec<DVec3>,
    /// Face plane normal (unit length, engine space). Points outward from the source brush.
    pub normal: DVec3,
    /// Face plane distance from origin (engine space).
    pub distance: f64,
    pub texture: String,
    pub tex_projection: TextureProjection,
    /// Index of the source brush in `MapData::brush_volumes`. Used by the
    /// coplanar dedup rule: when two brushes share the same oriented plane
    /// in the same leaf, the lower index wins. Also feeds the reflection-probe
    /// face-to-brush table (`geometry::extract_geometry_with_brushes`).
    pub brush_index: usize,
    /// The source brush side's polygon as stable identity reads it: every
    /// fragment of one side carries the same digest, whatever brush or side
    /// index it came from (`geometry::StableFaceId`).
    pub source_side: crate::geometry::SourceSideDigest,
}

/// A convex brush volume defined by its bounding half-planes.
///
/// A point is inside the brush when it lies on the back side of every plane
/// (`dot(point, normal) - distance <= 0` for all planes). Brush-volume BSP
/// construction partitions space using these planes; brush-side projection
/// reads the textured `sides` to emit world faces.
#[derive(Debug, Clone)]
pub struct BrushVolume {
    pub planes: Vec<BrushPlane>,
    /// Textured polygons bounding this brush, one per non-degenerate face
    /// the parser emitted. The `sides` and `planes` lists are not index-
    /// aligned: degenerate sides are skipped while their planes survive.
    pub sides: Vec<BrushSide>,
    /// Axis-aligned bounding box of the volume in engine space. Used for
    /// candidate-brush pruning during BSP descent and as one input to the
    /// world AABB derivation in `partition::brush_bsp`.
    pub aabb: crate::partition::Aabb,
}

/// A single bounding half-plane of a brush volume.
#[derive(Debug, Clone)]
pub struct BrushPlane {
    pub normal: DVec3,
    pub distance: f64,
}

/// A textured polygon on one of a brush's bounding planes; input to brush-side projection.
#[derive(Debug, Clone)]
pub struct BrushSide {
    /// Vertex positions in winding order (engine space, Y-up, meters).
    pub vertices: Vec<DVec3>,
    /// Outward-facing plane normal (unit length, engine space).
    pub normal: DVec3,
    /// Plane distance from origin (engine space).
    pub distance: f64,
    pub texture: String,
    pub tex_projection: TextureProjection,
}

/// A brush's resolved reflection-probe capture override, in canonical terms.
/// The input adapter translates its own vocabulary into this; the probe stage
/// reads it per brush (`resource_management.md` §5.2, Exclusion).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ReflectionCapture {
    /// Follow the per-probe size, thinness and underside rule.
    #[default]
    Auto,
    /// Keep in every probe's capture.
    Always,
    /// Exclude from every probe's capture.
    Never,
}

#[derive(Debug, Clone)]
pub struct EntityInfo {
    pub classname: String,
    pub origin: Option<DVec3>,
}

/// Where a brush stands in the source file, written by the source-format
/// adapter. Shared stages hand it back to the adapter and read nothing in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrushSource {
    /// The entity's position among the source file's entities.
    pub entity: usize,
    /// The brush's position among that entity's brushes.
    pub brush: usize,
}

/// One point the leak test starts from: a point entity the build keeps,
/// written by the source-format adapter. Shared stages test `point`, print
/// `source_label` verbatim, and hand `entity` and `authored` back to the
/// adapter, which reports them in its own units.
#[derive(Debug, Clone, PartialEq)]
pub struct LeakSeed {
    /// The entity's position among the source file's entities.
    pub entity: usize,
    pub classname: String,
    /// The canonical point the entity means, engine metres: where it is
    /// tested.
    pub point: DVec3,
    /// The position as authored, engine metres, before the classname's
    /// canonical point (`format/quake_map/entity_origin.rs`).
    pub authored: DVec3,
    /// How an author finds the entity, in the source's vocabulary.
    pub source_label: String,
}

/// One non-light, non-worldspawn map entity collected for the runtime
/// classname dispatch. `angles` is engine-convention Euler radians (pitch,
/// yaw, roll) — the format adapter (`format/quake_map.rs`) converts at the
/// translation boundary so downstream stages and the runtime see no
/// source-format axis convention.
///
/// `key_values` has the reserved authoring keys stripped (`classname`,
/// `origin`, `_tags`, `angle`, `angles`, `mangle`); their data is hoisted into
/// dedicated fields. `tags` is the pre-split `_tags` list.
#[derive(Debug, Clone)]
pub struct MapEntityRecord {
    pub classname: String,
    pub origin: DVec3,
    pub angles: [f32; 3],
    // Vec preserves authoring order and allows duplicate keys (Quake .map format permits them).
    // Converted to HashMap at the scripting boundary; last occurrence wins on duplicates.
    pub key_values: Vec<(String, String)>,
    pub tags: Vec<String>,
}

/// Compiler-only assembly identity translated from source-format grouping.
///
/// The format adapter owns source metadata recognition; downstream compiler
/// stages use this engine-shaped record for diagnostics and later assembly
/// consumers without seeing editor-specific keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MapAssembly {
    /// Human-readable diagnostic label. Uses the authored group name when it
    /// exists, otherwise a stable label derived from the adapter-local id.
    pub(crate) provenance: String,
    /// Adapter-local identity for sibling member association. A linked-group
    /// sync renumbers groups nested in an instance, so anything that must
    /// read the same across re-saves uses [`Self::address`] instead.
    pub(crate) group_id: String,
    /// Captured normalized linked-group identifier. It decides where
    /// [`Self::address`] starts and is folded into brush digests; it does not
    /// imply an instance relation here.
    pub(crate) linked_group_id: Option<String>,
    /// Identity that survives an editor's linked-group sync, for anything
    /// that must read the same across re-saves (brush digests, diagnostics).
    /// Outside any linked group it is `[group_id]`. A group inside a linked
    /// instance (or that instance itself) is the outermost linked instance's
    /// `group_id` followed by the group names from below it down to this
    /// group: a sync renumbers every group nested in an instance but keeps
    /// names and the outermost instance's id. A parent loop falls back to
    /// `[group_id]`; a missing or duplicated parent id ends the chain there.
    /// Diagnostics print it joined by `/`.
    pub(crate) address: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KinematicMoveMode {
    Once,
    PingPong,
}

impl KinematicMoveMode {
    pub fn to_wire(self) -> u8 {
        match self {
            Self::Once => 0,
            Self::PingPong => 1,
        }
    }
}

/// Brush-entity mover extracted from authored `kinematic_mover` entities.
///
/// `origin` is the first waypoint in the path. `authored_origin` is the
/// optional brush-entity origin KVP, retained only for diagnostics.
#[derive(Debug, Clone)]
pub struct MapKinematicMover {
    pub mover_id: u32,
    pub name: String,
    pub tags: Vec<String>,
    pub origin: DVec3,
    pub authored_origin: Option<DVec3>,
    /// The path in travel order, at least one node, the first at `origin`. A
    /// node's index is the runtime's `segment_index`.
    pub nodes: Vec<MapPathNode>,
    pub speed: f32,
    pub wait_ms: f32,
    pub spin_axis: [f32; 3],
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
    /// Presentation-only sound keys; outside the multiplayer content hash.
    pub open_sound: Option<String>,
    pub close_sound: Option<String>,
    pub blocked_sound: Option<String>,
    pub crush_sound: Option<String>,
    /// FGD `crush_damage_type`: the registered damage-type name a crush deals.
    pub crush_damage_type: Option<String>,
    /// FGD `light_ramp_start` and `light_ramp_end`: the travel window, as path
    /// fractions with `0 <= start < end <= 1`, that the mover's light state
    /// ramps across (defaults 0 and 1). They reach runtime through the probe
    /// channel's mover record (id 57), never through id 43.
    pub light_ramp_start: f32,
    pub light_ramp_end: f32,
    /// FGD `light_bounces`: how many static bounces the mover probe channel
    /// re-bakes with this mover posed, bounce one first; later bounces keep
    /// the SH base's. `None` (absent) re-bakes every bounce; 0 re-bakes none
    /// and keeps only the posed probe depth.
    pub light_bounces: Option<u32>,
    /// FGD `light_poses`: how many even poses the mover probe channel bakes
    /// along the path, termini included, at least 2, and no geometry poses.
    /// `None` (absent) places even poses about one probe spacing apart, up to
    /// a cap, plus geometry poses where the mover meets probes.
    pub light_poses: Option<u32>,
    pub move_mode: KinematicMoveMode,
    pub start_on_spawn: bool,
    pub brush_volumes: Vec<BrushVolume>,
}

/// One stop on a mover's path, from the `kinematic_waypoint` its name lookup
/// reached. The name is unique within the path.
#[derive(Debug, Clone)]
pub struct MapPathNode {
    pub name: String,
    pub origin: DVec3,
}

/// Invisible brush trigger resolved to an engine-space AABB. It intentionally
/// retains no brush volume, so static BSP/collision/light/nav inputs cannot see it.
#[derive(Debug, Clone)]
pub struct MapTriggerVolume {
    pub name: String,
    pub tags: Vec<String>,
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub activation: u8,
    pub target_tag: String,
    pub command: u8,
    pub command_arg: String,
    pub fire_mode: u8,
    pub rearm_ms: f32,
    pub enabled_on_spawn: bool,
    pub on_fire: String,
    pub on_exit: String,
    /// Whether `target_tag` stays inside the trigger's own map group. A trigger
    /// that says so is in one, and the group holds a target.
    pub target_scope: TargetScope,
}

/// One authored reflection-probe box. Compiler-only: no static BSP, geometry,
/// collision or runtime entity input sees it; only the reflection-probe stage
/// reads it (`resource_management.md` §5.1).
#[derive(Debug, Clone, PartialEq)]
pub struct MapReflectionVolume {
    /// Source map entity index; the probe's `source_entity` in id 54.
    pub source_entity: u32,
    /// Adapter-written diagnostic name, in the source format's vocabulary.
    /// Shared stages print it verbatim and never parse it.
    pub source_label: String,
    /// Engine-space AABB of every brush: the projection box and the
    /// influence region.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Horizontal capture-point offset in engine meters, `[x, z]`.
    pub capture_offset: Option<[f32; 2]>,
}

/// One `emissive_volume` brush entity in canonical terms: the multiplier range
/// and tint it gives the glow of the static world faces it holds, and the
/// convex hulls that select them. Like [`MapEnvironmentVolume`], it retains no
/// [`BrushVolume`] in the static world set, so its brushes never render,
/// collide or bake. Membership is per BSP fragment, listed on the final faces
/// after the atlas cut (`emissive_membership`).
#[derive(Debug, Clone, PartialEq)]
pub struct MapEmissiveVolume {
    /// Source map entity index, for diagnostics.
    pub source_entity: u32,
    /// Adapter-written diagnostic name, in the source format's vocabulary.
    /// Shared stages print it verbatim and never parse it.
    pub source_label: String,
    /// Multiplier range, after the adapter's per-key fixes and swap:
    /// finite, in `[0, EMISSIVE_VALUE_CEILING]`, `min <= max`.
    pub min: f32,
    pub max: f32,
    /// Linear tint, each channel in `[0, 1]`.
    pub color: [f32; 3],
    /// One convex hull per authored brush. A face joins when its BSP
    /// fragment's centroid lies in any of them.
    pub hulls: Vec<MapEmissiveHull>,
    /// Sum of the hulls' volumes, m³: the overlap rule's size.
    pub summed_volume: f64,
    /// Centre of the hulls' union AABB, engine meters: the co-op binding
    /// check, kept even when the volume ends with no member face.
    pub origin: [f32; 3],
    /// Author-supplied script tags (FGD `_tags`, pre-split on whitespace).
    pub tags: Vec<String>,
}

/// One brush of an [`MapEmissiveVolume`], engine space.
#[derive(Debug, Clone, PartialEq)]
pub struct MapEmissiveHull {
    pub min: DVec3,
    pub max: DVec3,
    /// Outward planes: `p` is inside when `normal · p - distance <= 0` for
    /// every plane.
    pub planes: Vec<(DVec3, f64)>,
}

/// One canonical environment volume: a static region that overrides gravity,
/// adds a push, or holds a fluid. Format adapters translate their authoring
/// vocabulary into this record with only the fields the source entity sets;
/// no downstream stage sees which source entity kind produced it. Like
/// [`MapTriggerVolume`], it retains no [`BrushVolume`], so the static BSP,
/// collision, lightmap, SDF and navmesh inputs never see it.
#[derive(Debug, Clone)]
pub struct MapEnvironmentVolume {
    /// Source map entity index, so every diagnostic can name the entity.
    pub source_entity: u32,
    /// Overlap-rule priority; higher wins.
    pub priority: i32,
    /// Gravity override, m/s², signed vertical (negative = downward).
    pub gravity: Option<f32>,
    /// Push acceleration, m/s², engine axes (Y-up): the nominal current, its
    /// direction and look.
    pub push: Option<glam::Vec3>,
    /// How hard the push shoves a body: bodies feel `push × force`. Finite and
    /// ≥ 0; 1 unless a `push_volume` authors `force`.
    pub force: f32,
    /// Fluid name the mod manifest resolves.
    pub fluid: Option<String>,
    /// One convex leaf per authored brush, in authored order.
    pub brushes: Vec<MapEnvironmentBrush>,
}

/// One convex environment-volume leaf in engine space (Y-up, meters).
#[derive(Debug, Clone)]
pub struct MapEnvironmentBrush {
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Convex hull planes `[nx, ny, nz, d]`. A point `p` is inside when
    /// `dot(p, n) - d <= 0` for every plane.
    pub planes: Vec<[f32; 4]>,
    /// Textured sides, the input to the fluid surface. Only a fluid volume
    /// draws a surface, so a dry volume's brushes carry none.
    pub sides: Vec<BrushSide>,
}

/// Light shape. Governs which fields of `MapLight` are meaningful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightType {
    /// Omnidirectional point light.
    Point,
    /// Spot light: uses `cone_angle_inner`, `cone_angle_outer`, `cone_direction`.
    Spot,
    /// Parallel directional light (e.g., sunlight). Ignores `falloff_range`;
    /// uses `cone_direction` as the aim vector.
    Directional,
    /// Polygon area light: emits one-sided from the convex polygons in
    /// `MapLight::area`. `origin` is their area-weighted centroid and
    /// `falloff_range` the resolved reach. Last, so postcard's variant indices
    /// for the other types, and every cache key over them, are unchanged.
    Area,
}

/// How intensity falls off with distance. Directional lights ignore this.
///
/// `falloff_range` is the zero-intensity distance (Linear) or the clamp
/// distance (InverseDistance / InverseSquared).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FalloffModel {
    /// `brightness = 1 - (distance / falloff_range)`, clamped at 0.
    Linear,
    /// `brightness = 1 / distance`, clamped at `falloff_range`.
    InverseDistance,
    /// `brightness = 1 / (distance^2)`, clamped at `falloff_range`.
    InverseSquared,
}

/// How a baked-tier light's **direct** shadow resolves (FGD `_shadow_type`,
/// default `StaticLightMap`). Two values only — the dynamic tier is selected by
/// classname (sets `is_dynamic`), NOT by a shadow-type value. The direct
/// techniques are disjoint, so no contribution is double-counted.
/// See `context/lib/rendering_pipeline.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ShadowType {
    /// Direct light + shadow baked into the lightmap; bounce baked into SH.
    /// The default.
    #[default]
    StaticLightMap,
    /// Direct shadow traced at runtime against the baked static-occluder atlas;
    /// bounce still baked into SH.
    Sdf,
}

/// Curve-based animation over a repeating cycle.
///
/// Each channel holds uniform samples over `period`; runtime linearly
/// interpolates between adjacent samples. `None` channels are constant.
///
/// Format-agnostic: Quake light styles, Doom sector effects, UDMF curves,
/// and hand-authored data all translate to this shape. Translators own their
/// format's preset vocabulary and expand presets into sample curves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightAnimation {
    pub period: f32,
    /// 0-1 offset within the cycle — desync otherwise-identical presets.
    pub phase: f32,
    pub brightness: Option<Vec<f32>>,
    pub color: Option<Vec<[f32; 3]>>,
    /// Animated spot-light aim vectors, uniformly spaced over `period`.
    /// Each sample must be unit length — the authoring seam (either the
    /// `direction_curve` FGD key or the `set_light_animation` scripting
    /// primitive) normalizes at write time. The GPU evaluator does not
    /// re-normalize. `None` means the light keeps its static `cone_direction`.
    pub direction: Option<Vec<[f32; 3]>>,
    /// Initial on/off state at map load. Authored via `_start_inactive` FGD key
    /// (absent/0 → true, 1 → false). Scripts toggle the GPU mirror at runtime;
    /// only this initial value is baked.
    pub start_active: bool,
}

/// Empty compose-side reservation for a baked-tier light whose curve arrives
/// later through `setLightAnimation`. Both FGD `_animated` and script-derived
/// membership use this one compiler-side placeholder so their bake structure
/// stays identical while runtime remains the sole curve authority.
pub fn animated_light_placeholder(start_active: bool) -> LightAnimation {
    LightAnimation {
        period: 1.0,
        phase: 0.0,
        brightness: None,
        color: None,
        direction: None,
        start_active,
    }
}

/// Default emitter radius (world units / meters) applied when `_light_size` is
/// absent, so existing maps gain soft shadows on recompile. An explicit `0`
/// authored value is preserved (a point emitter, whose baked edge is as crisp as
/// the lightmap lattice allows). See `MapLight::light_size`.
pub const DEFAULT_LIGHT_SIZE: f32 = 0.25;

/// Default directional angular diameter (degrees) applied when
/// `_angular_diameter` is absent. An explicit `0` is preserved (parallel rays,
/// whose baked edge is as crisp as the lightmap lattice allows). See
/// `MapLight::angular_diameter`.
pub const DEFAULT_ANGULAR_DIAMETER_DEG: f32 = 0.5;

pub const DEFAULT_ENTITY_SHADOW_MIN_INTENSITY_RATIO: f32 = 0.5;
pub const DEFAULT_ENTITY_SHADOW_MIN_RANGE: f32 = 4.0;

/// Format-agnostic light record. The SH baker and runtime direct path both
/// consume `Vec<MapLight>`; neither sees source-format vocabulary.
///
/// See `context/lib/build_pipeline.md` §Custom FGD and §PRL Compilation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapLight {
    /// Position in engine space (Y-up), meters. Directional lights still
    /// carry a position for probe/debug purposes but it is not used for
    /// lighting math.
    pub origin: DVec3,
    pub light_type: LightType,
    /// Canonical name of the kinematic mover this dynamic light follows.
    /// Resolved after parsing; never reaches a runtime light record directly.
    pub carrier: String,

    /// Linear brightness multiplier, 0–1+ (InverseSquared close-range can
    /// legitimately exceed 1.0). Format-specific scales (e.g. Quake's 0–300)
    /// are normalized at the translator boundary; no further scaling downstream.
    pub intensity: f32,
    pub color: [f32; 3],

    /// Falloff model for Point and Spot lights. Ignored for Directional.
    pub falloff_model: FalloffModel,
    /// Distance at which the light reaches zero (Linear) or the clamp
    /// distance (InverseDistance / InverseSquared). Meters. Must be `> 0`
    /// for Point and Spot lights; unused for Directional.
    pub falloff_range: f32,

    /// World-unit (meter) radius of the emitter, driving bake-time area-light
    /// soft shadows for Point and Spot lights. Authored FGD `_light_size`;
    /// absent → [`DEFAULT_LIGHT_SIZE`], an authored `0` is preserved (a point
    /// emitter). The baked edge ramps over a one-texel footprint at the face's
    /// texel pitch, so `0` is the crispest edge the lattice shows without
    /// stair-steps, not a hard step. Clamped non-negative. Bake-only — consumed by the
    /// lightmap baker, never serialized to a runtime PRL section. Unused for
    /// Directional (which uses `angular_diameter`).
    pub light_size: f32,

    /// Angular diameter in **degrees** of a Directional (sun) source, driving
    /// bake-time soft shadows. Authored FGD `_angular_diameter`; absent →
    /// [`DEFAULT_ANGULAR_DIAMETER_DEG`], an authored `0` is preserved (parallel
    /// rays). The baked edge ramps over a one-texel footprint at the face's
    /// texel pitch, so `0` is the crispest edge the lattice shows without
    /// stair-steps, not a hard step. Clamped non-negative. Bake-only. Unused for
    /// Point/Spot (which use `light_size`).
    pub angular_diameter: f32,

    /// Inner cone half-angle in radians. `Some` only for Spot lights.
    pub cone_angle_inner: Option<f32>,
    /// Outer cone half-angle in radians. `Some` only for Spot lights.
    pub cone_angle_outer: Option<f32>,
    /// Normalized aim vector in engine space. `Some` for Spot and
    /// Directional lights; `None` for Point.
    pub cone_direction: Option<[f32; 3]>,

    pub animation: Option<LightAnimation>,

    /// When true, participates only in the SH irradiance bake; excluded from
    /// the runtime direct-lighting path (AlphaLights and LightInfluence PRL
    /// sections). Defaults to false.
    pub bake_only: bool,

    /// Marker for the dynamic (shadow-map) tier. Set `true` by the parser from
    /// the dynamic-tier CLASSNAME (`light_dynamic` / `light_dynamic_spot`), NOT
    /// from a shadow-type value. Dynamic-tier lights bake into nothing and route
    /// to the shadow-map path. Baked-tier static lights may still be compiler-
    /// selected for runtime moving-entity shadows.
    ///
    /// The namespace filters (`StaticBakedLights` / `AnimatedBakedLights` in
    /// `light_namespaces.rs`) key on this position axis (`!is_dynamic`) — never
    /// on shadow type — because they also feed the SH/delta bakes, which need
    /// every baked-tier light. `is_dynamic` composes with `bake_only` as
    /// orthogonal axes.
    pub is_dynamic: bool,

    /// Whether this light casts shadows from dynamic ENTITIES (enemies /
    /// moving meshes). FGD `_cast_entity_shadows`. Valid only on dynamic-tier
    /// lights (`is_dynamic`), where it defaults `true`; the translator
    /// warn-clears the authored KVP on baked-tier lights. Static baked lights
    /// may still be compiler-selected for runtime moving-entity shadows.
    /// Pool-slot eligibility for the light's own WORLD shadow rides `is_dynamic`
    /// alone — a dynamic light with this `false` still casts its world shadow,
    /// it just draws no entity occluders.
    pub casts_entity_shadows: bool,

    /// Declarative authoring: the light has **static geometry** but its
    /// intensity arrives from script at runtime. Authored as FGD `_animated`.
    /// Default `false`. Reserves a baked animated-lightmap weight map (so the
    /// runtime compose path can radiance-weight the light's contribution) and
    /// a slot in the SH-volume animation-descriptor table — but the GPU
    /// curves stay empty until the bridge writes them on a `setLightAnimation`
    /// call. (Task 2c of `sdf-static-occluder-shadows`.)
    ///
    /// Mutually compatible with `bake_only` — both can be true for a light
    /// that bakes its weight map but has no forward runtime presence. Mutually
    /// orthogonal to `is_dynamic` (which is geometry-motion only and stays
    /// `false` in v1 for authored content).
    pub is_animated: bool,

    /// Author-supplied script tags (FGD `_tags`, space-delimited). Carried
    /// through the PRL `LightTags` section so the runtime can register each
    /// light with the scripting entity registry. An entity matches
    /// `getMapEntities("light", { tag: "t" })` when any of its tags
    /// equals `"t"`. Empty means untagged.
    pub tags: Vec<String>,

    /// How this baked-tier light's **direct** shadow resolves (FGD
    /// `_shadow_type`, default `StaticLightMap`). `StaticLightMap` → direct
    /// shadow baked into the lightmap; `Sdf` → direct shadow traced at runtime.
    /// Both bake their bounce into SH (shadow type never gates indirect). The
    /// direct lightmap consumers (static lightmap bake, animated weight-map
    /// bake) drop `Sdf` so `lm_irr`/`lm_anim` stay disjoint from the runtime
    /// SDF set; the namespace filters key on the position axis (`!is_dynamic`),
    /// not on this field. The dynamic tier rides `is_dynamic` (set by
    /// classname), not a shadow-type value.
    pub shadow_type: ShadowType,

    /// The emitter of an `Area` light, resolved from its emitting faces after
    /// partitioning; `None` for every other type. Last and skipped when
    /// `None`, so a Point, Spot or Directional light encodes to the same
    /// postcard bytes as before the field existed. No reader decodes a
    /// `MapLight` from postcard; its bytes only feed hashes and seeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<AreaEmitter>,
}

impl MapLight {
    /// The ball holding every point this light can light: (centre, radius).
    /// For a resolved `Area` light, its reach sphere (centroid, circumradius
    /// + `falloff_range`); otherwise the origin and `falloff_range`.
    pub fn reach_sphere(&self) -> (DVec3, f64) {
        let range = f64::from(self.falloff_range.max(0.0));
        match &self.area {
            Some(emitter) => emitter.reach_sphere(range),
            None => (self.origin, range),
        }
    }

    /// The ball holding every shadow-ray target the bake aims at this light,
    /// before any reader's slack: (centre, radius). For a resolved `Area`
    /// light, its emitter sphere (centroid, circumradius), whose readers' 1 mm
    /// slack also holds each target's lift off its polygon; otherwise the
    /// origin and `light_size`. A sun has no such ball: its readers decline it.
    pub fn emitter_sphere(&self) -> (DVec3, f64) {
        match &self.area {
            Some(emitter) => emitter.emitter_sphere(),
            None => (self.origin, f64::from(self.light_size.max(0.0))),
        }
    }
}

/// An area light's compiler-side facts beside its `MapLight`.
#[derive(Debug, Clone, PartialEq)]
pub struct MapAreaLight {
    /// Its record's index in `MapData::lights`.
    pub light_index: usize,
    /// Its brushes' indices in `MapData::brush_volumes`, which is what
    /// `Face::brush_index` counts: only their faces may emit.
    pub brush_indices: Vec<usize>,
    /// Authored reach in metres; `None` derives it from the emitter.
    pub reach_override: Option<f32>,
    /// The emitting faces' visible glow strength (`_glow`, fixed). Kept off
    /// `MapLight` so it enters no lighting bake key.
    pub glow: f32,
}

/// Compiler-resolved relation between a dynamic light and one mover. The
/// source-light index is translated into the AlphaLights index space at pack.
#[derive(Debug, Clone, PartialEq)]
pub struct CarriedLightLink {
    pub source_light_index: usize,
    pub mover_id: u32,
    pub local_offset: [f32; 3],
}

// ---------------------------------------------------------------------------
// Keyframe resampling
//
// Authored `*_curve` FGD values carry timestamped keyframes. The canonical
// `LightAnimation` stores uniform samples along `period_ms`. `resample_keyframes`
// converts the former to the latter via Catmull-Rom over authored timestamps,
// so the wire format and GPU evaluator stay unchanged.

pub const KEYFRAME_RESAMPLE_RATE_HZ: u32 = 32;

/// Maximum number of samples in the resampled uniform curve regardless of
/// period. Bounds descriptor buffer growth as authored maps scale.
pub const KEYFRAME_RESAMPLE_MAX_SAMPLES: usize = 256;

/// Catmull-Rom resampling composes four scalar lerps; implementors supply the lerp.
pub trait Lerp: Sized + Clone {
    fn lerp(a: &Self, b: &Self, t: f32) -> Self;
}

impl Lerp for f32 {
    fn lerp(a: &f32, b: &f32, t: f32) -> f32 {
        a + (b - a) * t
    }
}

impl Lerp for [f32; 3] {
    fn lerp(a: &[f32; 3], b: &[f32; 3], t: f32) -> [f32; 3] {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    }
}

/// Catmull-Rom (uniform, tension 0.5) evaluated from four control values at
/// parameter `t ∈ [0, 1]` between `p1` and `p2`.
fn catmull_rom<T: Lerp>(p0: &T, p1: &T, p2: &T, p3: &T, t: f32) -> T {
    // Standard uniform Catmull-Rom basis, expanded into four lerps so the
    // implementation reuses the trait rather than requiring arithmetic ops.
    //   P(t) = 0.5 * ( (2 p1)
    //                + (-p0 + p2) t
    //                + (2 p0 - 5 p1 + 4 p2 - p3) t^2
    //                + (-p0 + 3 p1 - 3 p2 + p3) t^3 )
    // Factored form (Barry–Goldman pyramid) using only lerps.
    // `lerp(p0, p1, t + 1.0)` matches the standard basis coefficient for p0
    // in uniform Catmull-Rom: at t=0 the weight is 1·p1, consistent with the
    // polynomial above. See de Boor / Barry–Goldman §3 for derivation.
    let a1 = T::lerp(p0, p1, t + 1.0);
    let a2 = T::lerp(p1, p2, t);
    let a3 = T::lerp(p2, p3, t - 1.0);
    let b1 = T::lerp(&a1, &a2, (t + 1.0) * 0.5);
    let b2 = T::lerp(&a2, &a3, t * 0.5);
    T::lerp(&b1, &b2, t)
}

/// Resample timestamped keyframes into a uniformly-spaced sample buffer.
///
/// `keyframes` must be non-empty with monotonically increasing timestamps.
/// Output is capped at `KEYFRAME_RESAMPLE_MAX_SAMPLES`. Endpoints are reflected
/// (first/last keyframe duplicated) so Catmull-Rom is defined at the boundaries.
/// Times outside the authored range clamp to the nearest keyframe.
pub fn resample_keyframes<T: Lerp>(
    keyframes: &[(f32, T)],
    period_ms: f32,
    samples_per_second: u32,
) -> Vec<T> {
    debug_assert!(!keyframes.is_empty(), "keyframes must not be empty");
    debug_assert!(period_ms > 0.0, "period_ms must be positive");

    let raw_count = (period_ms / 1000.0 * samples_per_second as f32).round() as usize;
    let sample_count = raw_count.clamp(1, KEYFRAME_RESAMPLE_MAX_SAMPLES);

    let mut out = Vec::with_capacity(sample_count);
    for i in 0..sample_count {
        let t_ms = i as f32 * period_ms / sample_count as f32;
        out.push(sample_catmull_rom_at(keyframes, t_ms));
    }
    out
}

fn sample_catmull_rom_at<T: Lerp>(keyframes: &[(f32, T)], t_ms: f32) -> T {
    // Single-keyframe curve is constant.
    if keyframes.len() == 1 {
        return keyframes[0].1.clone();
    }

    // Clamp outside the authored range.
    if t_ms <= keyframes[0].0 {
        return keyframes[0].1.clone();
    }
    if t_ms >= keyframes[keyframes.len() - 1].0 {
        return keyframes[keyframes.len() - 1].1.clone();
    }

    // Find the segment [i, i+1] containing t_ms.
    let mut i = 0;
    while i + 1 < keyframes.len() && keyframes[i + 1].0 < t_ms {
        i += 1;
    }

    let (t1, p1) = (&keyframes[i].0, &keyframes[i].1);
    let (t2, p2) = (&keyframes[i + 1].0, &keyframes[i + 1].1);

    let segment_len = (t2 - t1).max(1e-6);
    let t = ((t_ms - t1) / segment_len).clamp(0.0, 1.0);

    // Reflect boundaries: when there's no neighbor on one side, duplicate the
    // endpoint. This produces a tangent of zero at the boundary, matching the
    // typical "held endpoint" convention.
    let p0 = if i == 0 { p1 } else { &keyframes[i - 1].1 };
    let p3 = if i + 2 >= keyframes.len() {
        p2
    } else {
        &keyframes[i + 2].1
    };

    catmull_rom(p0, p1, p2, p3, t)
}

/// Parsed and classified .map data for downstream compiler stages.
#[derive(Debug)]
pub struct MapData {
    /// Convex static brush volumes from worldspawn brushes plus flattened
    /// editor groups. BSP partition, face extraction, and portal stages all
    /// consume this representation.
    pub brush_volumes: Vec<BrushVolume>,
    /// Compiler-only source-group identities, retained after the input adapter
    /// has flattened static group brushes into canonical world geometry.
    // `prl-build` consumes this compiler-only seam; the library target exposes
    // geometry helpers but does not run the compile pipeline, test build included.
    #[allow(dead_code)]
    pub(crate) assemblies: Vec<MapAssembly>,
    /// One entry per retained [`Self::brush_volumes`] item. An entry names the
    /// assembly which supplied the brush, or is `None` for ungrouped geometry.
    // Read by the `prl-build` target only; the library target compiles
    // `map_data` without the pipeline.
    #[allow(dead_code)]
    pub(crate) brush_assembly: Vec<Option<usize>>,
    /// One entry per retained [`Self::brush_volumes`] item: the brush's
    /// resolved reflection-probe capture override. `Auto` unless its source
    /// entity authored one.
    // Read by the `prl-build` target only; the library target compiles
    // `map_data` without the pipeline.
    #[allow(dead_code)]
    pub(crate) brush_capture_override: Vec<ReflectionCapture>,
    /// One entry per retained [`Self::brush_volumes`] item: the brush's place
    /// in the source map, `None` when the adapter cannot say. The leak report
    /// names see-through brushes by it.
    // Read by the `prl-build` target only; the library target compiles
    // `map_data` without the pipeline.
    #[allow(dead_code)]
    pub(crate) brush_sources: Vec<Option<BrushSource>>,
    /// One entry per retained [`Self::brush_volumes`] item: how an author
    /// finds the brush in the source map, its entity and its position among
    /// that entity's brushes. Read by the Build Summary's cost lines and the
    /// leak warning.
    // Read by the `prl-build` target only; the library target compiles
    // `map_data` without the pipeline.
    #[allow(dead_code)]
    pub(crate) brush_source_labels: Vec<String>,
    /// One entry per retained [`Self::brush_volumes`] item: a digest of its
    /// owning entity's classname and brush-affecting keys. Read by the Build
    /// Summary's re-partition line, which tells an edited brush from a
    /// re-cut one.
    // Read by the `prl-build` target only; the library target compiles
    // `map_data` without the pipeline.
    #[allow(dead_code)]
    pub(crate) brush_owner_digests: Vec<u128>,
    /// The map's groups, and the one around each record a level script can
    /// reach.
    // Read by the `prl-build` target only; the library target compiles
    // `map_data` without the pipeline.
    #[allow(dead_code)]
    pub(crate) member_groups: MemberGroups,
    /// Brush count per non-worldspawn entity. Diagnostic only; editor-group
    /// brushes are flattened into static brush volumes, while semantic brush
    /// entities are resolved by their owning subsystems.
    pub entity_brushes: Vec<(String, usize)>,
    pub entities: Vec<EntityInfo>,
    /// Every point entity the build keeps whose origin parses, in source
    /// entity order: the leak test's seeds. Map-tooling markers are not
    /// among them.
    pub leak_seeds: Vec<LeakSeed>,
    pub lights: Vec<MapLight>,
    /// Dynamic-light carrier links resolved after both lights and movers exist.
    pub carried_light_links: Vec<CarriedLightLink>,
    /// Authored initial state for each `lights` entry, retained even when the
    /// light has no parse-time animation. Script-derived membership uses this
    /// fallback when no levelLoad reaction resolves `startActive`.
    pub light_start_active_defaults: Vec<bool>,
    /// Diagnostic name for each `lights` entry, written by the source-format
    /// adapter in its own vocabulary so a mapper can find the light in the
    /// editor. Shared stages print it verbatim and never parse it.
    pub light_source_labels: Vec<String>,
    /// One entry per area light, in `lights` order: what its emitter
    /// resolves from after partitioning, and its `_glow`.
    pub area_lights: Vec<MapAreaLight>,
    /// Optional path to a data-script source file (`.ts`/`.js`/`.luau`), taken
    /// verbatim from the `data_script` worldspawn KVP. Resolved relative to the
    /// `.map` file's directory by the compile pipeline; the compiled output is
    /// embedded as the PRL `DataScript` section. `None` when the worldspawn
    /// entity has no `data_script` property. See `context/lib/scripting.md`
    /// §Data context.
    pub data_script: Option<String>,
    /// Non-light, non-worldspawn map entities collected for the runtime
    /// classname dispatch. Brush entities (e.g. `fog_volume`) are excluded
    /// — they are resolved separately during BSP construction. Point fog
    /// entities (`fog_lamp`, `fog_tube`) are also excluded — they are resolved
    /// into `fog_volumes` during parsing rather than emitted here. See the
    /// MapEntity PRL section in `context/lib/build_pipeline.md`.
    pub map_entities: Vec<MapEntityRecord>,
    /// Kinematic brush movers, each with its path resolved, for the PRL
    /// `KinematicGeometry` section. Movers and the waypoints behind their paths
    /// are compiler-owned special entities: neither flows through generic
    /// runtime classname dispatch.
    pub kinematic_movers: Vec<MapKinematicMover>,
    /// Invisible `trigger_volume` brush entities, emitted as PRL AABBs only.
    pub trigger_volumes: Vec<MapTriggerVolume>,
    /// Static regional gravity, push and fluid volumes in source map entity
    /// order, which is the overlap rule's final tiebreak.
    pub environment_volumes: Vec<MapEnvironmentVolume>,
    /// `blocking_volume` brush entities in source map entity order. They stop
    /// bodies in the engine and are no part of the world the compiler bakes.
    pub blocking_volumes: Vec<postretro_level_format::blocking_volumes::BlockingVolumeRecord>,
    /// Authored reflection-probe boxes in source map entity order, the
    /// binding tiebreak and id 54's authored probe order.
    pub reflection_volumes: Vec<MapReflectionVolume>,
    /// `emissive_volume` brush entities in source map entity order: id 60's
    /// volume order, and the overlap rule's tie-break (the later wins).
    pub emissive_volumes: Vec<MapEmissiveVolume>,
    /// Predictive teleporter records, in source entity order.
    pub teleporters: postretro_level_format::teleporters::TeleportersSection,
    /// Ghost-link records (id 56), in source entity order. Presentation only.
    pub ghost_links: postretro_level_format::ghost_links::GhostLinksSection,
    /// Level-seam records (id 61), in source entity order, landmarks resolved.
    pub seams: postretro_level_format::seams::SeamsSection,
    /// `level_seam_prefetch` brush entities in source entity order, at most one
    /// per seam and none for a classic one. Not emitted: the seam-window step
    /// turns each into its seam's region cells.
    pub seam_prefetch_regions: Vec<MapSeamPrefetchRegion>,
    /// Mapper-authored SH probe-coarsening protection volumes: world-space AABBs
    /// `[minx,miny,minz,maxx,maxy,maxz]` in engine meters (Y-up), one per
    /// `sh_protect_volume` brush entity, already dilated by its `dilation` KVP.
    /// Unioned with the `--sh-protect-aabb` CLI stand-in and fed to
    /// `sh_coarsen::classify_direct_levels` so intersecting id-41 bricks stay L0
    /// (dense). Not emitted to the PRL — consumed only during the coarsen bake.
    pub sh_protect_aabbs: Vec<[f32; 6]>,
    /// Worldspawn `_sh_coarsen "0"` requests the uniform-grid fallback for
    /// direct SH deltas. Absent or any other value keeps production id-41
    /// coarsening enabled. Consumed at bake time; not emitted to the PRL.
    pub uniform_grid_optout: bool,
    /// The front end's cell-grid pitch in metres: the largest step of its
    /// authoring grid at or under the engine's cell ceiling
    /// (`partition::CELL_CEILING_M`). `None` for a format with no grid; the
    /// shared stage then takes the ceiling. Validated at partition entry.
    pub cell_grid_pitch_m: Option<f64>,
    /// Per-region volumetric fog volumes resolved from `fog_volume` brush
    /// entities and `fog_lamp` / `fog_tube` point entities. AABBs are in engine
    /// space (Y-up, meters). See `context/lib/build_pipeline.md`.
    pub fog_volumes: Vec<MapFogVolume>,
    /// Per-surface lightmap-density overrides resolved from `lightmap_scale_region`
    /// brush entities. The parser preserves entity iteration order so chart
    /// planning can apply the documented last-containing-region precedence.
    /// Compiler-only: the regions shape chart dimensions but emit no PRL section.
    pub lightmap_scale_regions: Vec<MapLightmapScaleRegion>,
    /// Compiler-only SH streaming split regions (`stream_split_volume`). The parser retains the engine-space
    /// convex hulls for the later portal-resolution stage; they are never part
    /// of the static world brush set or a runtime map-entity section.
    pub streaming_split_regions: Vec<MapStreamingHintRegion>,
    /// Compiler-only SH residency pins. The later cluster-resolution stage
    /// matches their engine-space AABBs against runtime cells.
    pub stream_resident_regions: Vec<MapStreamingHintRegion>,
    /// Compiler-only SH optional-work priorities. A zero priority is retained
    /// as authored metadata here; later resolution omits its no-op hint record.
    pub stream_priority_regions: Vec<MapStreamingPriorityRegion>,
    /// Worldspawn `fog_pixel_scale` (1=full-res, 8=coarsest); clamped to 1..=8.
    /// Default 4 when the worldspawn entity does not author the key.
    pub fog_pixel_scale: u32,
    /// Worldspawn `initialGravity` (m/s², negative = downward). When absent,
    /// `parse_map_file` uses `DEFAULT_WORLD_GRAVITY_MPS2`.
    pub initial_gravity: f32,
    /// Worldspawn `ai_wake_lead` (metres, finite, >= 0). `None` when absent;
    /// the runtime then uses its default AI lead.
    pub ai_wake_lead: Option<f32>,
    /// Worldspawn `corpse_budget` overrides the mod's budget when present.
    pub corpse_budget: Option<u32>,
    /// Worldspawn `_lightmap_density` (meters per texel). `None` when the KVP
    /// is absent or invalid (non-finite/≤0 are logged and discarded at parse
    /// time per `build_pipeline.md` §Built-in Classname Routing). The compiler
    /// resolves the effective bake density from this plus the `--lightmap-density`
    /// CLI flag (CLI overrides the KVP; KVP overrides `DEFAULT_TEXEL_DENSITY_METERS`).
    pub lightmap_density: Option<f32>,
    /// Worldspawn `_sh_density_fidelity` multiplier for the base-SH composed
    /// error classifier. `None` when absent or invalid; the compiler resolves
    /// it with `--sh-density-fidelity` and the default multiplier at bake time.
    /// This is compiler-only authoring metadata and is not emitted to the PRL.
    pub sh_density_fidelity: Option<f32>,
    /// Worldspawn `_bounce_fill` ∈ [0, 1]: the weight of the SH base's later
    /// bounces (0 single bounce, 1 full physical fill). Resolved at parse:
    /// absent or invalid (warned there) bakes `DEFAULT_BOUNCE_FILL`. No
    /// compiler flag overrides it; compiler-only, never emitted to the PRL.
    pub bounce_fill: f32,
    /// Resolved navigation-bake agent and grid parameters. Each field is taken
    /// from its `nav_*` worldspawn KVP when authored and valid, else the engine
    /// default in [`NavParams::default`]. These ride the map-data struct into
    /// the navmesh bake stage (no CLI override). See
    /// `context/lib/build_pipeline.md` §Navigation bake.
    pub nav_params: NavParams,
    /// Compiler-owned static-light entity-shadow selection thresholds resolved
    /// from worldspawn KVPs.
    pub entity_shadow_params: EntityShadowParams,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityShadowParams {
    pub min_intensity_ratio: f32,
    pub min_range: f32,
}

impl Default for EntityShadowParams {
    fn default() -> Self {
        Self {
            min_intensity_ratio: DEFAULT_ENTITY_SHADOW_MIN_INTENSITY_RATIO,
            min_range: DEFAULT_ENTITY_SHADOW_MIN_RANGE,
        }
    }
}

/// Navigation-bake parameters resolved from worldspawn `nav_*` KVPs (or engine
/// defaults). The navmesh bake stage consumes these to size the grid and apply
/// the slope / clearance / step / radius filters. `Serialize` so the bake can
/// fold them into its stage cache key alongside the geometry hash.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NavParams {
    /// Canonical agent radius (meters). Walkable cells within this distance of
    /// a true non-walkable boundary are eroded. KVP `nav_agent_radius`.
    pub agent_radius: f32,
    /// Canonical agent standing height (meters). A span is walkable only when
    /// its vertical clearance is at least this. KVP `nav_agent_height`.
    pub agent_height: f32,
    /// Maximum climbable floor delta between adjacent spans (meters). KVP
    /// `nav_step_height`. Default matches the player descriptor's authored
    /// `stepHeight` (0.5 m) so the canonical AI agent traverses the same stepped
    /// geometry the player can — the M10 north star (enemies flow up stairs
    /// toward the player). Covers standard 16–18 unit Quake stairs.
    pub step_height: f32,
    /// The map's slope ceiling (degrees): no steeper face is baked as walkable.
    /// Each NPC's own slopes narrow it further at run time. Defaults to where the
    /// default slopes end footing. KVP `nav_max_slope`.
    pub max_slope_deg: f32,
    /// Navigation grid column edge length (meters). KVP `nav_cell_size`.
    pub cell_size: f32,
}

impl Default for NavParams {
    fn default() -> Self {
        Self {
            agent_radius: 0.4,
            agent_height: 1.8,
            step_height: 0.5,
            max_slope_deg: SlopeParams::default().footing_deg(),
            cell_size: 0.25,
        }
    }
}

/// One fog volume entity, resolved to an AABB (and optionally a convex plane
/// set) in engine space. Carries the per-volume density/falloff parameters
/// authored on the entity. See `parse::parse_map_file`.
#[derive(Debug, Clone, PartialEq)]
pub struct MapFogVolume {
    /// AABB minimum corner (engine space, meters). Conservative bound used by
    /// per-leaf mask computation and runtime culling.
    pub min: [f32; 3],
    /// AABB maximum corner (engine space, meters).
    pub max: [f32; 3],
    pub density: f32,
    /// World-unit fade band along brush face normals (primitive `fog_volume`
    /// brushes only). Carried straight to `FogVolumeRecord::edge_softness` and
    /// then to the GPU `FogVolume.edge_softness` slot. Semantic / zero-plane
    /// volumes (`fog_lamp`, `fog_tube`) ignore this and use `radial_falloff`.
    pub edge_softness: f32,
    pub glow: f32,
    pub radial_falloff: f32,
    /// Convex bounding planes (engine space). A point `p` is inside the volume
    /// iff `dot(p, n) <= d` for every `(nx, ny, nz, d)` plane. Empty means the
    /// AABB is the only bound (semantic-entity / box case).
    pub planes: Vec<[f32; 4]>,
    /// Author-supplied script tags (FGD `_tags`, pre-split on whitespace).
    pub tags: Vec<String>,
    /// Scatter tint multiplier. `[1, 1, 1]` = no tint (default).
    pub tint: [f32; 3],
    /// Scatter saturation. 0 = greyscale, 1 = natural (default), >1 = boosted.
    pub saturation: f32,
    /// Minimum scatter brightness floor. `0.0` = no floor (default).
    pub min_brightness: f32,
    /// Per-volume light range multiplier. `1.0` = same reach as open air (default).
    pub light_range: f32,
    /// Henyey-Greenstein anisotropy `g`. The compiler translates the author-facing
    /// `scatter_bias` KVP (range 0–100) into this value (range 0–0.9 = HG_MAX_G);
    /// `scatter_bias` does not appear in the PRL wire format.
    pub anisotropy: f32,
    /// Static SH ambient scatter scale. `1.0` = full ambient contribution.
    pub ambient_scatter: f32,
    /// When `true`, the level compiler bakes `shape_mode = 1.0` into the
    /// `FogVolumeRecord` so the raymarch shader fades against an ellipsoid
    /// derived from `inv_half_ext`. When `false` (default for every existing
    /// producer), the shader uses the legacy radial sphere/capsule fade.
    ///
    /// Kept as a typed `bool` rather than `shape_mode: f32` so the conversion
    /// to a float discriminant happens exactly once, in `pack::encode_fog_volumes`,
    /// rather than in every resolver that produces a `MapFogVolume`.
    pub is_ellipsoid: bool,
}

/// One mapper-authored per-surface lightmap-density override. The region is
/// represented in engine space as both an AABB (the chart-origin membership
/// classifier) and its source brush's bounding planes, retained with the other
/// parsed brush-region data even though chart planning currently needs the AABB.
#[derive(Debug, Clone, PartialEq)]
pub struct MapLightmapScaleRegion {
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Convex source-brush planes in engine space. Every plane uses the
    /// inside-when-`dot(point, normal) <= distance` convention.
    pub planes: Vec<[f32; 4]>,
    /// Positive multiplier applied to the global lightmap density. Values below
    /// one make charts coarser; values above one make them finer.
    pub scale: f32,
}

/// One `level_seam_prefetch` entity: the region that replaces the generated one
/// for its seam.
#[derive(Debug, Clone, PartialEq)]
pub struct MapSeamPrefetchRegion {
    /// The seamless seam it names, as an index into [`MapData::seams`].
    pub seam_index: u32,
    /// Convex leaves in engine metres; the region is their union.
    pub brushes: Vec<postretro_level_format::environment_volumes::EnvironmentBrush>,
}

/// One convex compiler-only region used to resolve an SH streaming hint after
/// the static BSP has yielded runtime portals and cells. Coordinates are engine
/// meters (Y-up); `source_location` is the authored entity origin when present,
/// otherwise the resolved hull center for diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct MapStreamingHintRegion {
    /// Conservative engine-space AABB used for later broad-phase tests.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Convex hull planes. A point `p` is inside when
    /// `dot(p, normal) <= distance` for every plane.
    pub planes: Vec<[f32; 4]>,
    /// Stable mapper-facing diagnostic location in engine meters.
    pub source_location: [f32; 3],
}

/// A compiler-only SH priority region. Priority is deliberately kept separate
/// from the generic hull because seam and resident hints have no priority.
#[derive(Debug, Clone, PartialEq)]
pub struct MapStreamingPriorityRegion {
    pub region: MapStreamingHintRegion,
    /// Optional-work priority from 0 (no hint) through 3 (highest).
    pub priority: u8,
}

#[cfg(test)]
mod keyframe_resample_tests {
    use super::*;

    fn sample_at(samples: &[f32], period_ms: f32, t_ms: f32) -> f32 {
        let idx = ((t_ms / period_ms) * samples.len() as f32).round() as usize;
        samples[idx.min(samples.len() - 1)]
    }

    #[test]
    fn scalar_resample_count_matches_32hz_rate() {
        let keyframes = vec![(0.0_f32, 0.0_f32), (1000.0, 1.0)];
        let out = resample_keyframes(&keyframes, 1000.0, 32);
        assert_eq!(out.len(), 32);
    }

    #[test]
    fn resample_capped_at_256_samples() {
        // 10-second period at 32 Hz would want 320 samples; cap at 256.
        let keyframes = vec![(0.0_f32, 0.0_f32), (10_000.0, 1.0)];
        let out = resample_keyframes(&keyframes, 10_000.0, 32);
        assert_eq!(out.len(), KEYFRAME_RESAMPLE_MAX_SAMPLES);
    }

    #[test]
    fn scalar_resample_matches_authored_keyframes_within_one_percent() {
        // Authored keyframes at 0/500/1000 ms over a 1 s period. Sampling at
        // 32 Hz gives 32 uniform samples covering [0, 1000) (the last sample
        // is at t = 31 * 1000/32 ≈ 968.75 ms; t=1000 ms wraps to t=0 at
        // runtime). Check keyframes that fall within the sampled interior.
        let keyframes = vec![(0.0_f32, 0.1_f32), (500.0, 1.0), (1000.0, 0.3)];
        let period_ms = 1000.0;
        let out = resample_keyframes(&keyframes, period_ms, 32);

        // Interior keyframes land exactly on a sample index or between two;
        // Catmull-Rom passes through control points, so the nearest sample
        // must be within 1% of the authored value.
        for (t_ms, expected) in [(0.0_f32, 0.1_f32), (500.0, 1.0)] {
            let got = sample_at(&out, period_ms, t_ms);
            let tolerance = 0.01_f32;
            assert!(
                (got - expected).abs() < tolerance,
                "at t={t_ms} ms: got {got}, expected {expected} (tol {tolerance})"
            );
        }
    }

    #[test]
    fn vec3_resample_interpolates_between_endpoints() {
        let keyframes = vec![
            (0.0_f32, [0.0_f32, 0.0, 0.0]),
            (1000.0, [1.0_f32, 1.0, 1.0]),
        ];
        let out = resample_keyframes(&keyframes, 1000.0, 32);
        // First sample is the first keyframe (t=0 clamps to keyframe[0]).
        assert_eq!(out[0], [0.0, 0.0, 0.0]);
        // Midpoint should be roughly halfway (Catmull-Rom with reflected
        // endpoints on a linear ramp reproduces the linear midpoint).
        let mid = out[out.len() / 2];
        for (c, value) in mid.iter().enumerate() {
            assert!(
                (value - 0.5).abs() < 0.1,
                "midpoint channel {c} = {value}, expected ~0.5"
            );
        }
    }

    #[test]
    fn single_keyframe_produces_constant_curve() {
        let keyframes = vec![(0.0_f32, 0.42_f32)];
        let out = resample_keyframes(&keyframes, 1000.0, 32);
        for v in out {
            assert!((v - 0.42).abs() < 1e-6);
        }
    }
}

// Guards bake cache keys and the id-27 seed axis for maps with no area light:
// every lighting key hashes a light's postcard bytes, and the delta bounce seeds
// from them, so a Point or Spot record must encode exactly as before
// `LightType::Area` and `MapLight::area` existed.
#[cfg(test)]
mod light_wire_drift_tests {
    use super::*;

    fn point_light() -> MapLight {
        MapLight {
            origin: DVec3::new(1.25, -2.5, 3.75),
            light_type: LightType::Point,
            carrier: "lift_a".to_owned(),
            intensity: 1.5,
            color: [0.25, 0.5, 0.75],
            falloff_model: FalloffModel::InverseSquared,
            falloff_range: 12.5,
            light_size: 0.125,
            angular_diameter: 0.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            animation: Some(LightAnimation {
                period: 2.0,
                phase: 0.25,
                brightness: Some(vec![0.0, 0.5, 1.0]),
                color: Some(vec![[1.0, 0.5, 0.25]]),
                direction: None,
                start_active: false,
            }),
            bake_only: true,
            is_dynamic: false,
            casts_entity_shadows: false,
            is_animated: true,
            tags: vec!["warm".to_owned(), "fill".to_owned()],
            shadow_type: ShadowType::Sdf,
            area: None,
        }
    }

    fn spot_light() -> MapLight {
        MapLight {
            origin: DVec3::new(-4.0, 8.5, 0.125),
            light_type: LightType::Spot,
            carrier: String::new(),
            intensity: 0.75,
            color: [1.0, 0.0, 0.5],
            falloff_model: FalloffModel::Linear,
            falloff_range: 6.0,
            light_size: 0.25,
            angular_diameter: 0.5,
            cone_angle_inner: Some(0.5),
            cone_angle_outer: Some(0.75),
            cone_direction: Some([0.0, -1.0, 0.0]),
            animation: None,
            bake_only: false,
            is_dynamic: true,
            casts_entity_shadows: true,
            is_animated: false,
            tags: Vec::new(),
            shadow_type: ShadowType::StaticLightMap,
            area: None,
        }
    }

    fn hex(light: &MapLight) -> String {
        postcard::to_allocvec(light)
            .expect("a light encodes")
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    #[test]
    fn point_and_spot_postcard_bytes_match_the_pre_area_encoding() {
        // Captured from the encoder before area lights existed.
        const POINT: &str = concat!(
            "000000000000f43f00000000000004c00000000000000e4000066c6966745f610000c03f",
            "0000803e0000003f0000403f02000048410000003e0000000000000001000000400000803e01030000",
            "00000000003f0000803f01010000803f0000003f0000803e00000100000102047761726d0466696c6c01",
        );
        const SPOT: &str = concat!(
            "00000000000010c00000000000002140000000000000c03f01000000403f0000803f0000",
            "00000000003f000000c0400000803e0000003f010000003f010000403f0100000000000080bf00000000",
            "00000101000000",
        );
        assert_eq!(hex(&point_light()), POINT);
        assert_eq!(hex(&spot_light()), SPOT);
    }
}
