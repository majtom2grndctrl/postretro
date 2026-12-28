// prl-build's command line: the `Args` it bakes under, `--help`, and the parser that fills one.
// See: context/lib/build_pipeline.md §Build Cache, CLI flags · development_guide.md §Build and run (Command-line flags)

use std::path::PathBuf;

use crate::cli::{TuiPreference, default_jobs, parse_protect_aabb};
use crate::map_format::{DEFAULT_MAP_FORMAT, MapFormat};
use crate::reflection_probes::ProbeTile;
use crate::{
    bake_fidelity, cache, chart_dump, delta_sections, lightmap_bake, mover_probe_channel, sdf_bake,
    sh_bake, sh_density, size_options, texel_footprint, working_set,
};

#[derive(Debug)]
pub(crate) struct Args {
    pub(crate) input: PathBuf,
    pub(crate) output: PathBuf,
    pub(crate) verbose: bool,
    pub(crate) format: MapFormat,
    pub(crate) probe_spacing: f32,
    /// Fixed lightmap texel size in meters. The multi-bin packer opens new
    /// array layers instead of failing on atlas area, so there is no
    /// density-coarsening retry. `None` means the flag was not passed — the
    /// effective bake density falls through to the worldspawn
    /// `_lightmap_density` KVP, then to
    /// `lightmap_bake::DEFAULT_TEXEL_DENSITY_METERS`. Passing the flag
    /// overrides any KVP (`--lightmap-density` keeps its hard-reject posture
    /// on non-finite/≤0 values in the CLI parser).
    pub(crate) lightmap_density: Option<f32>,
    /// Multiplier for the base-SH classifier's relative error gates. `None`
    /// falls through to worldspawn `_sh_density_fidelity`, then the default.
    /// The CLI parser hard-rejects non-finite/non-positive values; map KVP
    /// validation happens in the source-format parse layer.
    pub(crate) sh_density_fidelity: Option<f32>,
    /// Soft-shadow area-sample count (penumbra escalation target). Raising it
    /// invalidates cached per-light lightmap partitions, any shadowmask memo keyed through
    /// eligible layer hashes, and the cached animated weight-map stage,
    /// triggering a re-bake/rebuild of each affected stage. Default
    /// `lightmap_bake::DEFAULT_AREA_SAMPLE_COUNT`.
    pub(crate) soft_shadow_samples: u32,
    /// Receiver footprint floor on static lightmap texels and on the animated
    /// weight maps (`LightmapConfig::penumbra_floor`). On unless
    /// `--no-penumbra-floor`, which bakes centre-point visibility for
    /// before/after comparison. Off also drops the probe-point embedded-emitter
    /// rule: no light is flagged, so direct SH, entity-shadow direct deltas,
    /// animated direct SH and billboard scatter keep the 4-probe early-out for
    /// every light, matching the pre-floor bake. Folds into every
    /// lightmap-layer key and the `animated_lm_weight_maps` key, so toggling
    /// it re-bakes both. The direct-SH and billboard-scatter keys fold the
    /// flagged-light set, so toggling re-keys those only when some light is
    /// flagged.
    pub(crate) penumbra_floor: bool,
    /// SDF occluder-atlas voxel edge length in meters. Overrides
    /// `sdf_bake::DEFAULT_VOXEL_SIZE_METERS` for this run.
    pub(crate) voxel_size: f32,
    /// Override cache directory. None = use the workspace-root default.
    pub(crate) cache_dir: Option<PathBuf>,
    /// Override for the directory that *contains* `materials/`. `Some(dir)`
    /// writes `.prm` sidecars to `<dir>/materials/`; `None` keeps the
    /// `Cargo.toml` ancestor walk. The engine takes the same flag naming the
    /// same directory — see `resolve_prm_root`.
    pub(crate) baked_root: Option<PathBuf>,
    /// The engine's `core/` folder, whose `textures/` holds its own sprites.
    /// `None` is `core/` under the working directory, the engine's own default.
    pub(crate) core_root: Option<PathBuf>,
    /// Size budget for the stage cache, in bytes. The build-start prune spares
    /// every live map's use record (its last successful build's entries plus
    /// any later build's; a record retires a day after its map file goes
    /// missing) and evicts the rest, oldest first, down to this. If still over
    /// budget, the sweep then evicts the oldest referenced ray-record chunks,
    /// costing that map one full SH re-bake. Defaults
    /// to `cache::DEFAULT_MAX_BYTES`; ignored when the cache is disabled.
    pub(crate) cache_max_bytes: u64,
    /// Per-stage host-RAM budget, shared by the SH base and SH-delta gates
    /// (which refuse past it) and the lightmap stage (which admits its
    /// partition window within it and reports an overrun).
    pub(crate) working_set_max_bytes: u64,
    /// Cap on the mover probe channel's bounce and depth blocks (id 57),
    /// checked as each mover's blocks join; the SH base gate prices the
    /// blocks at it.
    pub(crate) mover_payload_max_bytes: u64,
    /// Compiler-only payload cap for the three baked delta sections.
    pub(crate) delta_section_config: delta_sections::DeltaSectionConfig,
    /// When true, bypass cache reads and writes entirely.
    pub(crate) no_cache: bool,
    /// When true, produce a shippable map: the exact ship path (exact monolithic
    /// lightmap + exact whole-volume SH). Named for intent ("I am producing a
    /// shippable map") rather than cache mechanics; it implies `--no-cache`, so
    /// the warm/cold branches need no change — both flags route the stage cache
    /// to `None`. Passing both is fine (identical effect, no conflict).
    pub(crate) release: bool,
    /// `--bake-fidelity` as typed; `None` when not named. The parser refuses
    /// it beside `--release`, and the TUI's Production mode clears it.
    pub(crate) bake_fidelity: Option<bake_fidelity::BakeFidelity>,
    /// True when any quality-setting flag was supplied explicitly. The TUI
    /// configuration screen only appears for the unqualified interactive path.
    pub(crate) quality_flag_supplied: bool,
    /// When true, store the baked lightmap irradiance atlas uncompressed as
    /// `Rgba16Float` instead of the default BC6H. BC6H is the default (smaller
    /// on disk and in VRAM); the uncompressed form is larger and exists for
    /// debugging and quality comparison against the compressed path.
    pub(crate) uncompressed_irradiance: bool,
    /// When true, write the bodies of ids 27, 34, 35, 41 and 45 (the SH
    /// atlases and delta tiles), which only `POSTRETRO_SH_STREAMING=off`
    /// reads. Off by default: id 50 carries the payload streaming reads, so
    /// the bodies are omitted whenever id 50 is emitted; a pack without id 50
    /// always writes them. Packing only — no stage key
    /// folds it, and `--release` does not imply it.
    pub(crate) whole_load_sh: bool,
    /// When true, glossy world faces of every facing take reflection probes,
    /// derived or claimed by a `reflection_volume` (id 54 world bindings). On
    /// by default; `--no-glossy-reflections` sets it false, and then only water
    /// binds probes and id 54 keeps the pre-glossy shape: −Y share zero, water
    /// tiles at mip 0 only, no world class and no world binding; the relation,
    /// pool bounds and reflection distance are still written. A probe-stage
    /// input, so it keys that stage.
    pub(crate) glossy_reflections: bool,
    /// The reflection-probe cap placement keeps within on a level without a
    /// usable id 51: the format's `LEVEL_PROBE_CAP`. No flag sets it; an
    /// in-process test lowers it below a map's probe count to change which
    /// probes the cap keeps.
    pub(crate) reflection_probe_cap: usize,
    /// Each probe class's slot ceiling the per-cell fit holds every camera
    /// cell's fit set within: the pools' ceilings. No flag sets them; an
    /// in-process test lowers them to make the fit drop.
    pub(crate) reflection_probe_ceilings: crate::reflection_probes::ClassCeilings,
    /// The engine's reflection distance the fit and the section header
    /// carry: `REFLECTION_DISTANCE_METRES`. No flag sets it; an in-process
    /// test moves it.
    pub(crate) reflection_distance: f32,
    /// `--reflection-probe-tile`: the tile edge every reflection probe
    /// captures at, one of [`ProbeTile::AUTHORED`]. Interactive and
    /// `--release` builds both honour it, so a recipe sets a game's ship
    /// size. A probe-stage input, so it keys that stage.
    pub(crate) reflection_probe_tile: ProbeTile,
    /// `--reflection-probe-cache-max-size`: the reflection-probe category's
    /// budget, swept at build start apart from `cache_max_bytes`.
    pub(crate) reflection_probe_cache_max_bytes: u64,
    /// The probe depth tile range id 59 and the mover probe channel's live
    /// tiles share: the 15-bit tile reference's, or less to test the trim
    /// and the range error on a small map.
    pub(crate) probe_depth_tile_cap: u32,
    /// The resident byte bar both of id 57's payload blocks are held
    /// against, when lowered from level-format's 8 MiB bars: a test seam
    /// for streamed placement on a small map.
    pub(crate) mover_payload_resident_bar: Option<u64>,
    /// Per-axis reduction for the static dominant-direction atlas. Must be a
    /// positive power of two no larger than the minimum atlas dimension.
    pub(crate) direction_texel_scale: u32,
    /// Maximum concurrent governed bake work items.
    pub(crate) jobs: usize,
    /// Interactive reporter selection policy.
    pub(crate) tui: TuiPreference,
    /// When true, run the output-preserving SH coarsenability analysis pass
    /// after all base + delta SH bakes are available. Measurement only — it
    /// emits log/JSON diagnostics and changes no emitted `.prl` bytes.
    pub(crate) sh_analyze: bool,
    /// Destination path for the machine-readable per-brick, per-node, and
    /// aggregate SH analysis JSON. `None` with `sh_analyze` set defaults to
    /// `<output>.sh-analysis.json`. Ignored when `sh_analyze` is false.
    pub(crate) sh_analyze_out: Option<PathBuf>,
    /// Protection-volume stand-in for SH coarsening and analysis. Each entry is a
    /// world-space AABB `[minx, miny, minz, maxx, maxy, maxz]`; any 4×4×4 brick
    /// intersecting any AABB is forced to keep full L0 density in the
    /// id-41 classifier and the analysis's protected projection. Repeatable.
    /// Compiler-only measurement input; never stored.
    pub(crate) sh_protect_aabbs: Vec<[f32; 6]>,
    /// Compiler-only debug override for base SH stored density. Delta,
    /// protection, partial-brick, and seam constraints still apply.
    pub(crate) sh_density_force_level: Option<postretro_level_format::sh_reconstruct::Level>,
    /// Compiler-only hierarchy scale override. Analysis consumes it without
    /// changing output; without analysis it forces emitted nodes subject to
    /// the same storage/protection constraints as production classification.
    pub(crate) sh_density_force_scale: Option<u8>,
    /// `--dump-chart-texels` / `--dump-chart-hashes`: write every chart's
    /// pre-BC texels (or only their hashes) for an A/B comparison. A cached
    /// build dumps through the warm path (per-light layers composed, section
    /// memos bypassed); never changes the PRL.
    pub(crate) chart_dump: Option<chart_dump::ChartDumpConfig>,
    /// `--pack-heuristic`: pack every cell's lightmap blocks with this one
    /// heuristic instead of keeping the smallest of all. A diagnostic that
    /// forces a second layout for A/B comparisons.
    pub(crate) pack_heuristic: Option<lightmap_bake::PackHeuristic>,
    /// `--section-codec`: how ids 22 and 42 store each plane, id 50 each
    /// chunk and id 51 its body. `raw` is a
    /// diagnostic that writes an uncoded build of the same layout, never the
    /// default.
    pub(crate) section_codec: postretro_level_format::coded_plane::BlockCodec,
    /// `--fail-on-leak`: a build whose leak test finds a leaking point
    /// entity, or cannot run because its outside probe lands in solid,
    /// fails. Without it a leak warns.
    pub(crate) fail_on_leak: bool,
    /// `--leaks`: the leak-only mode. Parse, partition and flood, print the
    /// leak records as one JSON object on stdout, and stop: no bake, no
    /// output, no cache (`leak_report.rs`).
    pub(crate) leaks: bool,
    /// `--leak-from`: extra seeds for `--leaks`, in map units as typed.
    pub(crate) leak_from: Vec<glam::DVec3>,
}

impl Args {
    /// What the build bakes: the stages read this, never whether a stage
    /// cache opened (a cache directory that cannot be created bakes the
    /// interactive fidelity, not the ship bake).
    pub(crate) fn bake_mode(&self) -> bake_fidelity::BakeMode {
        bake_fidelity::BakeMode::of(self.release, self.bake_fidelity)
    }
}

pub(crate) fn parse_args() -> anyhow::Result<Args> {
    parse_args_from(std::env::args().skip(1))
}

/// The authored tile edges, as `--help` and the flag's error list them.
fn authored_tiles() -> String {
    let edges: Vec<String> = ProbeTile::AUTHORED.iter().map(u32::to_string).collect();
    edges.join(", ")
}

/// Usage text for `-h`/`--help`. Built from the live default constants so the
/// printed defaults never drift from the values the parser actually applies.
pub(crate) fn help_text() -> String {
    format!(
        "prl-build — Postretro level compiler (.map -> .prl)\n\
         \n\
         USAGE:\n    \
         prl-build <input.map> [-o <output.prl>] [OPTIONS]\n\
         \n\
         ARGS:\n    \
         <input.map>    Input TrenchBroom/Quake-style .map file to compile (required)\n\
         \n\
         OPTIONS:\n    \
         -o <output.prl>            Output PRL path (default: input path with a .prl extension)\n    \
         -j, --jobs <N>             Initial compiler worker permits, >= 1 (default: {jobs})\n    \
         --tui                      Force the interactive UI (requires terminal stdin/stdout/stderr)\n    \
         --no-tui                   Disable the interactive UI and print line-oriented progress\n    \
         -v, --verbose              Verbose stage logging to stderr (default: off)\n    \
         --format <FORMAT>          Map source format: idtech2 | idtech3 | idtech4 (default: idtech2)\n    \
         --sh-probe-spacing <METERS> SH irradiance probe spacing in meters, > 0 (default: {probe})\n    \
         --lightmap-density <METERS> Fixed lightmap texel size in meters, > 0 (default: {density})\n    \
         --sh-density-fidelity <MULTIPLIER> Base SH density fidelity multiplier, > 0 (default: {sh_density_fidelity})\n    \
         --soft-shadow-samples <N>  Soft-shadow penumbra area-sample count, >= {probe_floor} (default: {samples})\n    \
         --no-penumbra-floor        Bake lightmap shadow visibility at texel centres instead of over the one-texel receiver footprint, so sharp edges show texel steps, and skip the extra probe tracing for lights embedded in geometry in the SH and billboard bakes; for comparison (default: off, floored)\n    \
         --sdf-voxel-size <METERS>  SDF occluder-atlas voxel edge length in meters, > 0 (default: {voxel})\n    \
         --cache-dir <PATH>         Override the stage-cache directory (default: <workspace>/.build-caches/prl-cache)\n    \
         --baked-root <DIR>         Directory that CONTAINS materials/; .prm sidecars are written to <DIR>/materials/. Pass the engine the same directory. (default: <workspace>/baked)\n    \
         --core-root <DIR>          The engine's core folder, whose textures/ holds its own sprites; they bake beside the mod's. Pass the engine the same directory. (default: core)\n    \
         --cache-max-size <SIZE>    Stage-cache budget: the build-start prune keeps every map's last-build entries and evicts the rest, oldest first, down to this, then, if still over, the oldest referenced ray-record chunks (that map re-bakes SH in full); accepts e.g. 2GiB, 512MiB, or a byte count (default: {cache_max})\n    \
         --reflection-probe-cache-max-size <SIZE> Reflection-probe cache budget, apart from --cache-max-size: each probe's entry, face summary and ray records; the build-start sweep evicts records first, then entries and summaries, least recently used first; same size syntax (default: {probe_cache_max})\n    \
         --sh-delta-max-size <SIZE> Aggregate raw payload cap for ids 27, 41, and 45 after the compiler delta policy; accepts e.g. 256MiB or a byte count (default: {delta_max})\n    \
         --mover-payload-max-size <SIZE> Cap on the mover probe channel's per-mover lighting blocks (id 57); past it the build fails by name, never dropping or coarsening; accepts e.g. 512MiB or a byte count (default: {mover_payload_max})\n    \
         --working-set-max-size <SIZE> Per-stage host-RAM budget: the SH base and SH-delta gates refuse past it; the lightmap bake admits work within it and reports an overrun; accepts e.g. 16GiB or a byte count (default: {delta_working_set_max})\n    \
         --no-cache                 Disable the stage cache entirely; wins over --cache-dir (default: off)\n    \
         --release                  Produce a shippable map: the stage cache is neither read nor written (implies --no-cache) and movers bake high fidelity. The interactive default is a fast warm build that reuses cached stages; ship only --release artifacts (default: off)\n    \
         --bake-fidelity <low|high> Interactive mover lighting fidelity: low is fast and the Build Summary marks each mover it shortens; high bakes every mover as --release does; not allowed with --release, which always bakes high (default: low)\n    \
         --uncompressed-irradiance  Store the lightmap irradiance atlas uncompressed as Rgba16Float instead of BC6H — larger; for debugging/quality comparison (default: off, BC6H)\n    \
         --whole-load-sh            Write the SH bodies of ids 27/34/35/41/45 beside id 50 so POSTRETRO_SH_STREAMING=off can load the level; larger, a dev and test seam (default: off, streaming reads only their metadata)\n    \
         --no-glossy-reflections    Give no glossy world face a reflection probe: only water binds probes, and id 54 keeps its pre-glossy shape. By default glossy floors, walls, ceilings and slopes take probes, derived or in a reflection_volume; a material reflects only where some texel has `_s` above 0 and `_p` sharpness above exponent {glossy_floor} (default: off, glossy faces reflect)\n    \
         --reflection-probe-tile <N> Reflection probe tile edge in texels: {probe_tiles} (default: {probe_tile}). Interactive and --release builds both honour it\n    \
         --probe-depth-tile-cap <N> Probe depth tiles (id 59's and the movers' live tiles together) a level may hold, at most {probe_depth_tile_max}; lower only to test the tile trim and range error (default: {probe_depth_tile_max})\n    \
         --mover-payload-resident-bar <SIZE> Bytes of each mover probe channel payload block kept resident in id 57 before it streams with id 50's cells, at most {mover_payload_bar}; lower only to test streamed placement (default: {mover_payload_bar})\n    \
         --direction-texel-scale <N> Per-axis static-direction atlas reduction, power of two in 1..={direction_texel_scale_max} (default: {direction_texel_scale})\n    \
         --sh-analyze               Run the output-preserving SH coarsenability analysis pass (measurement only; emits summary + JSON, changes no emitted bytes) (default: off)\n    \
         --sh-analyze-out <PATH>    Destination for the SH analysis JSON (default: <output>.sh-analysis.json when --sh-analyze is set)\n    \
         --sh-protect-aabb <AABB>   Force L0 for id-41 bricks intersecting a world-space AABB minx,miny,minz,maxx,maxy,maxz; repeatable (default: none)\n    \
         --sh-density-force-level <0|1|2> Debug base SH brick level override; storage/protection ceilings still apply (default: none)\n    \
         --sh-density-force-scale <0..3> Debug base SH hierarchy scale override; with --sh-analyze it affects analysis only, otherwise it affects emitted nodes after storage/protection clamping (default: none)\n    \
         --dump-chart-texels <DIR>  Diagnostic: write every chart's lightmap, shadow-mask and animated weight-map texels before BC encoding to <DIR>, for an A/B comparison; a cached build composes from its per-light layers instead of the section memos, so it dumps the warm path; the PRL is unchanged (default: off)\n    \
         --dump-chart-hashes <DIR>  As --dump-chart-texels, but only per-chart hashes: small enough for a large map, though a difference cannot be located to a texel (default: off)\n    \
         --pack-heuristic <NAME>    Diagnostic: pack every cell's lightmap blocks with one heuristic, one of {pack_heuristics}, instead of keeping the smallest of all (default: all)\n    \
         --section-codec <zstd|raw> Diagnostic: store lightmap and shadow-mask planes, SH payload chunks and the cell residency set raw instead of as checksummed zstd frames, for an uncoded A/B build of the same layout (default: zstd)\n    \
         --fail-on-leak             Fail the build when the outside reaches a point entity through an opening to the void, or when the outside probe lands in solid so the build cannot tell; without it each leaking point entity warns (default: off)\n    \
         --leaks                    Leak-only mode for `postretro map leaks`: parse, partition and flood, print the leak records as one JSON object on stdout, and stop. Writes no PRL, no baked material and no cache entry, and reads no stdin (default: off)\n    \
         --leak-from <X,Y,Z>        With --leaks, also test this point, in map units; repeatable (default: none)\n    \
         -h, --help                 Print this help and exit\n",
        probe = sh_bake::DEFAULT_PROBE_SPACING,
        density = lightmap_bake::DEFAULT_TEXEL_DENSITY_METERS,
        sh_density_fidelity = sh_density::DEFAULT_SH_DENSITY_FIDELITY,
        samples = lightmap_bake::DEFAULT_AREA_SAMPLE_COUNT,
        probe_floor = lightmap_bake::SOFT_PROBE_SAMPLES,
        voxel = sdf_bake::DEFAULT_VOXEL_SIZE_METERS,
        cache_max = size_options::format_size_for_help(cache::DEFAULT_MAX_BYTES),
        delta_max = size_options::format_size_for_help(delta_sections::DEFAULT_MAX_PAYLOAD_BYTES),
        delta_working_set_max = size_options::format_size_for_help(working_set::DEFAULT_MAX_BYTES),
        mover_payload_max =
            size_options::format_size_for_help(mover_probe_channel::DEFAULT_PAYLOAD_MAX_BYTES),
        jobs = default_jobs(),
        direction_texel_scale = lightmap_bake::DIRECTION_TEXEL_SCALE,
        direction_texel_scale_max = lightmap_bake::MIN_ATLAS_DIMENSION,
        probe_depth_tile_max = postretro_level_format::probe_depth_tiles::MAX_PROBE_DEPTH_TILES,
        mover_payload_bar = size_options::format_size_for_help(mover_payload_resident_bar_max()),
        pack_heuristics = lightmap_bake::PackHeuristic::names().join(", "),
        glossy_floor = postretro_level_format::glossy_opt_in::GLOSSY_SHARPNESS_FLOOR_EXPONENT,
        probe_tiles = authored_tiles(),
        probe_cache_max = size_options::format_size_for_help(cache::DEFAULT_PROBE_MAX_BYTES),
        probe_tile = ProbeTile::DEFAULT.dimension(),
    )
}

/// The highest `--mover-payload-resident-bar` accepted: the lower of the
/// owner's two resident bars, so the flag only ever lowers a bar.
pub(crate) fn mover_payload_resident_bar_max() -> u64 {
    use postretro_level_format::mover_probe_channel::{
        MOVER_BOUNCE_RESIDENT_BYTE_BAR, MOVER_DIRECT_RESIDENT_BYTE_BAR,
    };
    MOVER_BOUNCE_RESIDENT_BYTE_BAR.min(MOVER_DIRECT_RESIDENT_BYTE_BAR)
}

/// Consume the value token that must follow a value-taking flag `flag`.
///
/// Mirrors the engine's path-flag rule (`path_flag_value` / `resolve_map_path`
/// in `crates/postretro/src/startup/session.rs`, which guard on
/// `!value.starts_with("--")`): a token that begins with `--` is another
/// option, never this flag's value, so a value-taking flag immediately
/// followed by one is a missing-value error rather than a silent capture. This
/// keeps the compiler consistent with the engine, which rejects
/// `--baked-root --release` instead of taking `--release` as the path, and
/// keeps every value-taking flag here consistent with its siblings.
///
/// `-o out.prl` and real paths containing single dashes are unaffected — only a
/// leading `--` marks a token as an option. There is no `--` end-of-options
/// terminator in this parser, so none is special-cased.
pub(crate) fn flag_value<I>(args: &mut I, flag: &str) -> anyhow::Result<String>
where
    I: Iterator<Item = String>,
{
    match args.next() {
        None => anyhow::bail!("{flag} requires a value"),
        Some(value) if value.starts_with("--") => {
            anyhow::bail!("{flag} requires a value, found the flag '{value}'")
        }
        Some(value) => Ok(value),
    }
}

pub(crate) fn parse_args_from<I>(mut args: I) -> anyhow::Result<Args>
where
    I: Iterator<Item = String>,
{
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut verbose = false;
    let mut format = DEFAULT_MAP_FORMAT;
    let mut probe_spacing = sh_bake::DEFAULT_PROBE_SPACING;
    let mut lightmap_density: Option<f32> = None;
    let mut sh_density_fidelity: Option<f32> = None;
    let mut soft_shadow_samples = lightmap_bake::DEFAULT_AREA_SAMPLE_COUNT;
    let mut penumbra_floor = texel_footprint::PENUMBRA_FLOOR_DEFAULT;
    let mut voxel_size = sdf_bake::DEFAULT_VOXEL_SIZE_METERS;
    let mut cache_dir: Option<PathBuf> = None;
    let mut baked_root: Option<PathBuf> = None;
    let mut core_root: Option<PathBuf> = None;
    let mut cache_max_bytes = cache::DEFAULT_MAX_BYTES;
    let mut delta_section_config = delta_sections::DeltaSectionConfig::default();
    let mut working_set_max_bytes = working_set::DEFAULT_MAX_BYTES;
    let mut mover_payload_max_bytes = mover_probe_channel::DEFAULT_PAYLOAD_MAX_BYTES;
    let mut no_cache = false;
    let mut release = false;
    let mut bake_fidelity = None;
    let mut quality_flag_supplied = false;
    let mut uncompressed_irradiance = false;
    let mut whole_load_sh = false;
    let mut glossy_reflections = true;
    let mut reflection_probe_tile = ProbeTile::DEFAULT;
    let mut reflection_probe_cache_max_bytes = cache::DEFAULT_PROBE_MAX_BYTES;
    let mut probe_depth_tile_cap = postretro_level_format::probe_depth_tiles::MAX_PROBE_DEPTH_TILES;
    let mut mover_payload_resident_bar: Option<u64> = None;
    let mut direction_texel_scale = lightmap_bake::DIRECTION_TEXEL_SCALE;
    let mut jobs = default_jobs();
    let mut tui = TuiPreference::Auto;
    let mut sh_analyze = false;
    let mut sh_analyze_out: Option<PathBuf> = None;
    let mut sh_protect_aabbs: Vec<[f32; 6]> = Vec::new();
    let mut sh_density_force_level = None;
    let mut sh_density_force_scale = None;
    let mut chart_dump: Option<chart_dump::ChartDumpConfig> = None;
    let mut pack_heuristic = None;
    let mut section_codec = postretro_level_format::coded_plane::BlockCodec::default();
    let mut fail_on_leak = false;
    let mut leaks = false;
    let mut leak_from: Vec<glam::DVec3> = Vec::new();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{}", help_text());
                std::process::exit(0);
            }
            "-o" => {
                let path = flag_value(&mut args, "-o")?;
                output = Some(PathBuf::from(path));
            }
            "-j" | "--jobs" => {
                let jobs_str = flag_value(&mut args, &arg)?;
                jobs = jobs_str
                    .parse::<usize>()
                    .map_err(|_| anyhow::anyhow!("{arg} must be an integer >= 1"))?;
                if jobs == 0 {
                    anyhow::bail!("{arg} must be an integer >= 1");
                }
            }
            "--tui" => {
                if tui == TuiPreference::Disable {
                    anyhow::bail!("--tui and --no-tui are mutually exclusive");
                }
                tui = TuiPreference::Force;
            }
            "--no-tui" => {
                if tui == TuiPreference::Force {
                    anyhow::bail!("--tui and --no-tui are mutually exclusive");
                }
                tui = TuiPreference::Disable;
            }
            "-v" | "--verbose" => {
                verbose = true;
            }
            "--format" => {
                let fmt_str = flag_value(&mut args, "--format")?;
                format = fmt_str
                    .parse::<MapFormat>()
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
            }
            "--sh-probe-spacing" => {
                quality_flag_supplied = true;
                let spacing_str = flag_value(&mut args, "--sh-probe-spacing")?;
                let parsed: f32 = spacing_str.parse().map_err(|_| {
                    anyhow::anyhow!("--sh-probe-spacing must be a positive number of meters")
                })?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    anyhow::bail!("--sh-probe-spacing must be a positive number of meters");
                }
                probe_spacing = parsed;
            }
            "--lightmap-density" => {
                quality_flag_supplied = true;
                let density_str = flag_value(&mut args, "--lightmap-density")?;
                let parsed: f32 = density_str.parse().map_err(|_| {
                    anyhow::anyhow!("--lightmap-density must be a positive number of meters")
                })?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    anyhow::bail!("--lightmap-density must be a positive number of meters");
                }
                lightmap_density = Some(parsed);
            }
            "--sh-density-fidelity" => {
                quality_flag_supplied = true;
                let fidelity_str = flag_value(&mut args, "--sh-density-fidelity")?;
                let parsed: f32 = fidelity_str.parse().map_err(|_| {
                    anyhow::anyhow!("--sh-density-fidelity must be a positive multiplier")
                })?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    anyhow::bail!("--sh-density-fidelity must be a positive multiplier");
                }
                sh_density_fidelity = Some(parsed);
            }
            "--soft-shadow-samples" => {
                quality_flag_supplied = true;
                let samples_str = flag_value(&mut args, "--soft-shadow-samples")?;
                let parsed: u32 = samples_str.parse().map_err(|_| {
                    anyhow::anyhow!("--soft-shadow-samples must be a positive integer")
                })?;
                if parsed < lightmap_bake::SOFT_PROBE_SAMPLES {
                    anyhow::bail!(
                        "--soft-shadow-samples must be >= {} (the probe-set floor)",
                        lightmap_bake::SOFT_PROBE_SAMPLES
                    );
                }
                soft_shadow_samples = parsed;
            }
            "--no-penumbra-floor" => {
                penumbra_floor = false;
            }
            "--sdf-voxel-size" => {
                quality_flag_supplied = true;
                let voxel_str = flag_value(&mut args, "--sdf-voxel-size")?;
                let parsed: f32 = voxel_str.parse().map_err(|_| {
                    anyhow::anyhow!("--sdf-voxel-size must be a positive number of meters")
                })?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    anyhow::bail!("--sdf-voxel-size must be a positive number of meters");
                }
                voxel_size = parsed;
            }
            "--cache-dir" => {
                let path = flag_value(&mut args, "--cache-dir")?;
                cache_dir = Some(PathBuf::from(path));
            }
            "--baked-root" => {
                // The value is the parent of `materials/`, never `materials/`
                // itself. The engine's flag of the same name reads the same
                // directory.
                let path = flag_value(&mut args, "--baked-root")?;
                if path.is_empty() {
                    anyhow::bail!("--baked-root requires the directory that contains materials/");
                }
                baked_root = Some(PathBuf::from(path));
            }
            "--core-root" => {
                let path = flag_value(&mut args, "--core-root")?;
                if path.is_empty() {
                    anyhow::bail!("--core-root requires the engine's core folder");
                }
                core_root = Some(PathBuf::from(path));
            }
            "--cache-max-size" => {
                let size_str = flag_value(&mut args, "--cache-max-size")?;
                cache_max_bytes = size_options::parse_size("--cache-max-size", &size_str)?;
            }
            "--sh-delta-max-size" => {
                let size_str = flag_value(&mut args, "--sh-delta-max-size")?;
                delta_section_config.max_payload_bytes =
                    size_options::parse_size("--sh-delta-max-size", &size_str)?;
            }
            "--mover-payload-max-size" => {
                let size_str = flag_value(&mut args, "--mover-payload-max-size")?;
                mover_payload_max_bytes =
                    size_options::parse_size("--mover-payload-max-size", &size_str)?;
            }
            "--working-set-max-size" => {
                let size_str = flag_value(&mut args, "--working-set-max-size")?;
                working_set_max_bytes =
                    size_options::parse_size("--working-set-max-size", &size_str)?;
            }
            "--no-cache" => {
                no_cache = true;
                quality_flag_supplied = true;
            }
            "--release" => {
                release = true;
                quality_flag_supplied = true;
            }
            "--bake-fidelity" => {
                let value = flag_value(&mut args, "--bake-fidelity")?;
                bake_fidelity = Some(bake_fidelity::BakeFidelity::parse(&value)?);
                quality_flag_supplied = true;
            }
            "--uncompressed-irradiance" => {
                uncompressed_irradiance = true;
            }
            "--whole-load-sh" => {
                whole_load_sh = true;
            }
            "--no-glossy-reflections" => {
                glossy_reflections = false;
            }
            "--reflection-probe-cache-max-size" => {
                let size_str = flag_value(&mut args, "--reflection-probe-cache-max-size")?;
                reflection_probe_cache_max_bytes =
                    size_options::parse_size("--reflection-probe-cache-max-size", &size_str)?;
            }
            "--reflection-probe-tile" => {
                quality_flag_supplied = true;
                let value = flag_value(&mut args, "--reflection-probe-tile")?;
                reflection_probe_tile = value
                    .parse::<u32>()
                    .ok()
                    .and_then(ProbeTile::authored)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "--reflection-probe-tile must be one of {}, got `{value}`",
                            authored_tiles()
                        )
                    })?;
            }
            "--probe-depth-tile-cap" => {
                let value = flag_value(&mut args, "--probe-depth-tile-cap")?;
                let max = postretro_level_format::probe_depth_tiles::MAX_PROBE_DEPTH_TILES;
                probe_depth_tile_cap = value
                    .parse::<u32>()
                    .ok()
                    .filter(|&cap| cap <= max)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "--probe-depth-tile-cap must be a tile count from 0 through {max}, got `{value}`"
                        )
                    })?;
            }
            "--mover-payload-resident-bar" => {
                let size_str = flag_value(&mut args, "--mover-payload-resident-bar")?;
                let max = mover_payload_resident_bar_max();
                let bar = size_options::parse_size("--mover-payload-resident-bar", &size_str)?;
                anyhow::ensure!(
                    bar <= max,
                    "--mover-payload-resident-bar must be a size from 0 through {max} bytes, \
                     got `{size_str}`"
                );
                mover_payload_resident_bar = Some(bar);
            }
            "--direction-texel-scale" => {
                quality_flag_supplied = true;
                let scale_str = flag_value(&mut args, "--direction-texel-scale")?;
                let parsed: u32 = scale_str.parse().map_err(|_| {
                    anyhow::anyhow!(
                        "--direction-texel-scale must be a positive power of two no larger than {}",
                        lightmap_bake::MIN_ATLAS_DIMENSION
                    )
                })?;
                if parsed == 0
                    || !parsed.is_power_of_two()
                    || parsed > lightmap_bake::MIN_ATLAS_DIMENSION
                {
                    anyhow::bail!(
                        "--direction-texel-scale must be a positive power of two no larger than {}",
                        lightmap_bake::MIN_ATLAS_DIMENSION
                    );
                }
                direction_texel_scale = parsed;
            }
            "--sh-analyze" => {
                sh_analyze = true;
            }
            "--sh-analyze-out" => {
                let path = flag_value(&mut args, "--sh-analyze-out")?;
                sh_analyze_out = Some(PathBuf::from(path));
            }
            "--sh-protect-aabb" => {
                let spec = flag_value(&mut args, "--sh-protect-aabb")?;
                sh_protect_aabbs.push(parse_protect_aabb(&spec)?);
            }
            "--sh-density-force-level" => {
                let value = flag_value(&mut args, "--sh-density-force-level")?;
                let parsed: u8 = value.parse().map_err(|_| {
                    anyhow::anyhow!("--sh-density-force-level must be one of 0, 1, or 2")
                })?;
                let level = postretro_level_format::sh_reconstruct::Level::from_u8(parsed)
                    .ok_or_else(|| {
                        anyhow::anyhow!("--sh-density-force-level must be one of 0, 1, or 2")
                    })?;
                sh_density_force_level = Some(level);
            }
            "--sh-density-force-scale" => {
                let value = flag_value(&mut args, "--sh-density-force-scale")?;
                let parsed: u8 = value.parse().map_err(|_| {
                    anyhow::anyhow!("--sh-density-force-scale must be a value from 0 through 3")
                })?;
                if parsed > 3 {
                    anyhow::bail!("--sh-density-force-scale must be a value from 0 through 3");
                }
                sh_density_force_scale = Some(parsed);
            }
            "--dump-chart-texels" | "--dump-chart-hashes" => {
                let dir = flag_value(&mut args, &arg)?;
                if chart_dump.is_some() {
                    anyhow::bail!(
                        "--dump-chart-texels and --dump-chart-hashes name one dump; pass only one"
                    );
                }
                chart_dump = Some(chart_dump::ChartDumpConfig {
                    dir: PathBuf::from(dir),
                    texels: arg == "--dump-chart-texels",
                });
            }
            "--pack-heuristic" => {
                let name = flag_value(&mut args, "--pack-heuristic")?;
                pack_heuristic =
                    Some(lightmap_bake::PackHeuristic::parse(&name).ok_or_else(|| {
                        anyhow::anyhow!(
                            "--pack-heuristic must be one of: {}",
                            lightmap_bake::PackHeuristic::names().join(", ")
                        )
                    })?);
            }
            "--section-codec" => {
                use postretro_level_format::coded_plane::BlockCodec;
                let name = flag_value(&mut args, "--section-codec")?;
                section_codec = [BlockCodec::Zstd, BlockCodec::Raw]
                    .into_iter()
                    .find(|codec| codec.name() == name)
                    .ok_or_else(|| anyhow::anyhow!("--section-codec must be zstd or raw"))?;
            }
            "--fail-on-leak" => {
                fail_on_leak = true;
            }
            "--leaks" => {
                leaks = true;
            }
            "--leak-from" => {
                let value = flag_value(&mut args, "--leak-from")?;
                leak_from.push(parse_point(&value).ok_or_else(|| {
                    anyhow::anyhow!("--leak-from must be three numbers x,y,z, got `{value}`")
                })?);
            }
            _ if input.is_none() && !arg.starts_with('-') => {
                input = Some(PathBuf::from(arg));
            }
            _ => {
                anyhow::bail!("unexpected argument: {arg}");
            }
        }
    }

    let input = input.ok_or_else(|| {
        anyhow::anyhow!(
            "usage: prl-build <input.map> [-o <output.prl>] [-v|--verbose] \
             [--format <FORMAT>] [--sh-probe-spacing <METERS>] [--lightmap-density <METERS>] \
             [--sh-density-fidelity <MULTIPLIER>] \
             [--soft-shadow-samples <N>] [--sdf-voxel-size <METERS>] [--cache-dir <PATH>] [--baked-root <DIR>] [--core-root <DIR>] [--cache-max-size <SIZE>] [--sh-delta-max-size <SIZE>] [--mover-payload-max-size <SIZE>] [--working-set-max-size <SIZE>] [--no-cache] [--release] [--bake-fidelity <low|high>]\n\
             (run `prl-build --help` for the full flag list)"
        )
    })?;

    // Read from the flags as typed, before the TUI can change either, so a
    // ship bake never reads as low and no build fails on a pair the author
    // did not type.
    if release && bake_fidelity.is_some() {
        anyhow::bail!("--release always bakes high fidelity; remove --bake-fidelity or --release");
    }

    if !leak_from.is_empty() && !leaks {
        anyhow::bail!("--leak-from seeds the leak-only mode; pass --leaks with it");
    }
    if leaks && fail_on_leak {
        anyhow::bail!(
            "--fail-on-leak gates a build; --leaks reports leaks without building, so pass one"
        );
    }

    let output = output.unwrap_or_else(|| input.with_extension("prl"));

    Ok(Args {
        input,
        output,
        verbose,
        format,
        probe_spacing,
        lightmap_density,
        sh_density_fidelity,
        soft_shadow_samples,
        penumbra_floor,
        voxel_size,
        cache_dir,
        baked_root,
        core_root,
        cache_max_bytes,
        delta_section_config,
        working_set_max_bytes,
        mover_payload_max_bytes,
        no_cache,
        release,
        bake_fidelity,
        quality_flag_supplied,
        uncompressed_irradiance,
        whole_load_sh,
        glossy_reflections,
        reflection_probe_cap: postretro_level_format::reflection_probes::LEVEL_PROBE_CAP,
        reflection_probe_ceilings: crate::reflection_probes::ClassCeilings::PRODUCTION,
        reflection_distance: postretro_level_format::reflection_probes::REFLECTION_DISTANCE_METRES,
        reflection_probe_tile,
        reflection_probe_cache_max_bytes,
        probe_depth_tile_cap,
        mover_payload_resident_bar,
        direction_texel_scale,
        jobs,
        tui,
        sh_analyze,
        sh_analyze_out,
        sh_protect_aabbs,
        sh_density_force_level,
        sh_density_force_scale,
        chart_dump,
        pack_heuristic,
        section_codec,
        fail_on_leak,
        leaks,
        leak_from,
    })
}

/// `x,y,z`: three finite numbers.
fn parse_point(value: &str) -> Option<glam::DVec3> {
    let parts: Vec<f64> = value
        .split(',')
        .map(|part| part.trim().parse::<f64>().ok().filter(|n| n.is_finite()))
        .collect::<Option<_>>()?;
    match parts.as_slice() {
        &[x, y, z] => Some(glam::DVec3::new(x, y, z)),
        _ => None,
    }
}
