// Reflection-probe stage inputs: everything the stage reads, each entering its cache key.
// See: context/lib/resource_management.md §5 · build_pipeline.md §Compiler pipeline, §Build Cache

// The parent's imports included: the stage reads the same sections and
// stage pieces the module wires.
use super::*;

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
}
