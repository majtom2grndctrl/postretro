// postretro-level-compiler: level compiler entry point.
// See: context/lib/build_pipeline.md §PRL Compilation

pub mod affinity_grid;
pub mod animated_atlas_layout;
pub mod animated_block_ids;
pub mod animated_direct_sh_bake;
pub mod animated_light_chunks;
pub mod animated_light_weight_maps;
pub(crate) mod area_light;
pub(crate) mod bake_content_keys;
pub mod bake_control;
pub(crate) mod bake_fidelity;
pub mod bc5;
pub mod bc6h;
pub mod billboard_direct_scatter_bake;
pub mod buried_lights;
pub mod bvh_build;
pub mod cache;
pub mod cell_draw_index_bake;
pub mod cell_residency_bake;
pub mod cell_visibility_bake;
pub mod chart_dump;
pub mod chart_raster;
pub mod chunk_light_list_bake;
mod cli;
pub mod cluster_directory_bake;
#[cfg(test)]
#[allow(dead_code)] // Shared fixture appearances are also used by CLI integration targets.
mod coloured_bounce_test_fixtures;
pub mod coverage_proof;
pub mod delta_drop_policy;
pub mod delta_sections;
pub mod delta_sh_bake;
pub mod delta_sh_cache;
pub mod direct_sh_bake;
pub(crate) mod emissive_membership;
pub(crate) mod emissive_textures;
pub mod entity_shadow_select;
pub mod environment_volumes;
#[cfg(test)]
pub mod fixture_pipeline;
pub mod fog_cell_masks;
pub mod format;
#[cfg(test)]
mod gate_map_geometry;
pub mod geometry;
pub mod geometry_utils;
pub mod governor;
pub mod kinematic_geometry;
pub mod light_namespaces;
pub(crate) mod light_seed_axis;
pub mod lightmap_bake;
pub mod lightmap_layer;
pub mod lightmap_reach;
#[cfg(test)]
mod lightmap_residency_dry_run;
pub mod logger;
pub mod map_data;
pub mod map_format;
pub(crate) mod materials_toml;
pub(crate) mod mover_light_gate;
pub(crate) mod mover_pose;
pub(crate) mod mover_probe_channel;
pub mod navmesh_bake;
pub mod pack;
pub mod parse;
pub mod partition;
pub mod pipeline;
pub mod portals;
pub(crate) mod probe_light_memo;
pub(crate) mod probe_reach;
pub mod ray_traversal;
pub(crate) mod reach_geometry;
pub mod reflection_probes;
pub mod reporter;
pub mod script_light_membership;
pub mod sdf_bake;
pub mod sh_analyze;
pub mod sh_bake;
pub mod sh_coarsen;
pub mod sh_density;
pub mod sh_hierarchy;
pub mod sh_runtime_envelope;
pub mod shadowmask_bake;
pub mod size_options;
pub mod streaming_hints;
pub(crate) mod surface_materials;
pub(crate) mod surface_radiance;
mod telemetry;
pub mod texel_footprint;
pub mod texel_step_detector;
pub mod texture_mips;
pub mod texture_validation;
pub mod trigger_volumes;
pub mod tui;
pub mod visibility;
mod working_set;

#[cfg(test)]
mod area_light_bounce_tests;
#[cfg(test)]
mod area_light_probe_tests;
#[cfg(test)]
mod bake_counters;
#[cfg(test)]
mod binary_tests;
#[cfg(test)]
mod cache_cross_bake_tests;
#[cfg(test)]
mod cache_prune_tests;
#[cfg(test)]
mod embedded_emitter_probe_tests;
#[cfg(test)]
mod face_identity_map_tests;
#[cfg(test)]
mod live_bytes;
#[cfg(test)]
mod probe_entry_locality_tests;

use std::collections::HashSet;
use std::fmt::Display;
use std::io::IsTerminal as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use anyhow::Context as _;
#[cfg(test)]
use cli::default_jobs_for;
use cli::{
    ReporterMode, TerminalStreams, TuiPreference, default_jobs, parse_protect_aabb,
    select_reporter_mode,
};
use map_format::{DEFAULT_MAP_FORMAT, MapFormat};
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::light_membership::LightMembershipManifest;
use texture_mips::{SidecarSlots, StageTextureBytes};

static DATA_SCRIPT_TEMP_DIR_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Resolve the root used by content-relative model handles.
///
/// Mirrors the runtime derivation for `content/<mod>/maps/<map>`:
/// model handles resolve from `content/<mod>`.
fn resolve_content_root(map_path: &Path) -> PathBuf {
    let map_dir = map_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    map_dir
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Resolve the textures directory from a map input path.
///
/// Mirrors the runtime resolver `content_root_from_map` in
/// `crates/postretro/src/main.rs`: `<content_root>/textures/`, where
/// `<content_root>` is the parent of the map's directory (typically
/// `content/<mod>/maps/`). For a map outside this layout the path is still
/// constructed; the validator is a no-op if the directory does not exist.
fn resolve_texture_root(map_path: &Path) -> PathBuf {
    resolve_content_root(map_path).join("textures")
}

/// Resolve the compiled-material output root from a map input path.
///
/// `.prm` mip sidecars are runtime-*required* compiled output, not a disposable
/// cache, so they live in `<workspace>/baked/materials/` — a top-level
/// compiled-output tree, sibling to the disposable `.build-caches/` stage cache.
/// The runtime reader (`derive_prm_root_dev_layout` in
/// `crates/postretro/src/startup/worker.rs`) must resolve to this same directory
/// in the dev layout; if they diverge, every texture silently degrades to a
/// placeholder.
///
/// Falls back to `<map parent>/baked/materials/` when no `Cargo.toml` ancestor
/// is found — covers standalone layouts that omit the workspace manifest. The
/// runtime's analogous fallback uses `content_root`, so the two fallbacks need
/// not coincide outside the dev layout.
///
/// A distribution payload never reaches either fallback: the bake runs against
/// workspace sources (so this resolver takes the `Cargo.toml` branch and writes
/// `<workspace>/baked/materials`), and the payload copies that tree to
/// `<payload>/baked/materials`, which is what the runtime's grandparent
/// derivation resolves for a mod rooted at `<payload>/content/<mod>`. The two
/// paths agree because of that layout, not because either function enforces it.
///
/// This is the derivation used when `--baked-root` is absent. Content outside a
/// Cargo workspace has no layout to agree by, which is what the flag is for; see
/// [`resolve_prm_root`].
fn resolve_prm_root_via_cargo(map_path: &Path) -> PathBuf {
    cache::find_workspace_root(map_path)
        .unwrap_or_else(|| {
            map_path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf()
        })
        .join("baked")
        .join("materials")
}

/// Resolve the compiled-material output root, honouring `--baked-root`.
///
/// `baked_root` names the directory that *contains* `materials/` — the same
/// thing `<workspace>/baked` is in the in-repo layout — so `--baked-root
/// /p/baked` writes `/p/baked/materials/<hex>.prm`. The engine's `--baked-root`
/// reads that identical parent-of-`materials/` directory; the two flags are one
/// contract, and reading the flag as `materials/` itself on either side puts
/// writer and reader in different directories, which is the silent
/// every-texture-is-a-placeholder failure this override exists to prevent.
/// `baked_root_agrees_with_the_runtime_reader` asserts that agreement.
///
/// `None` keeps the `Cargo.toml` ancestor walk untouched, so every in-workspace
/// bake resolves exactly the directory it resolved before the flag existed.
fn resolve_prm_root(map_path: &Path, baked_root: Option<&Path>) -> PathBuf {
    match baked_root {
        Some(root) => root.join("materials"),
        None => resolve_prm_root_via_cargo(map_path),
    }
}

fn prop_mesh_model_handles(entities: &[map_data::MapEntityRecord]) -> Vec<&str> {
    let mut seen = HashSet::new();
    let mut handles = Vec::new();

    for entity in entities {
        if entity.classname != "prop_mesh" {
            continue;
        }
        // Runtime KVP conversion is last-value-wins, so bake the same model.
        let Some(model) = entity
            .key_values
            .iter()
            .rev()
            .find_map(|(key, value)| (key == "model").then_some(value.as_str()))
        else {
            continue;
        };
        if !model.trim().is_empty() && seen.insert(model) {
            handles.push(model);
        }
    }

    handles
}

fn bake_model_textures_with<Resolve, ResolveError, Bake, BakeError>(
    entities: &[map_data::MapEntityRecord],
    content_root: &Path,
    prm_root: &Path,
    mut resolve_base_color_paths: Resolve,
    mut bake_diffuse: Bake,
) where
    Resolve: FnMut(&Path) -> Result<Vec<PathBuf>, ResolveError>,
    ResolveError: Display,
    Bake: FnMut(&Path, &Path) -> Result<[u8; 32], BakeError>,
    BakeError: Display,
{
    let mut seen_textures = HashSet::new();

    for model_handle in prop_mesh_model_handles(entities) {
        let model_path = content_root.join(model_handle);
        let texture_paths = match resolve_base_color_paths(&model_path) {
            Ok(paths) => paths,
            Err(error) => {
                log::warn!(
                    "[prl-build] failed to resolve model textures for {}: {error}",
                    model_path.display()
                );
                continue;
            }
        };

        for texture_path in texture_paths {
            if !seen_textures.insert(texture_path.clone()) {
                continue;
            }
            if let Err(error) = bake_diffuse(&texture_path, prm_root) {
                log::warn!(
                    "[prl-build] failed to bake model texture {}: {error}",
                    texture_path.display()
                );
            }
        }
    }
}

/// Bake every model base-color texture the map's props name, and count each
/// texture's unit: served by a stored sidecar, or baked (a failed bake ran).
fn bake_model_textures(
    entities: &[map_data::MapEntityRecord],
    content_root: &Path,
    prm_root: &Path,
    byte_summary: &mut StageTextureBytes,
) -> texture_mips::TextureUnits {
    let mut units = texture_mips::TextureUnits::default();
    bake_model_textures_with(
        entities,
        content_root,
        prm_root,
        postretro_level_format::gltf_resolve::resolve_document_base_color_paths,
        |texture_path, cache_root| {
            let baked = texture_mips::bake_diffuse_texture_served(texture_path, cache_root);
            match baked {
                Ok((_, true)) => units.served += 1,
                _ => units.baked += 1,
            }
            let (key, _) = baked?;
            // Name the texture relative to the content root. The report is
            // pinned deterministic for identical inputs, and an absolute
            // prefix both varies by machine and pushes the part that
            // identifies the texture off the end of the `largest:` lines.
            //
            // Separators are normalized to `/` for the same reason the prefix
            // is stripped: the report name is the only thing identifying a
            // bundle across runs, and `models\base-color.png` on Windows versus
            // `models/base-color.png` elsewhere makes two machines' reports
            // incomparable — and sorts differently, since the name is the
            // report's sort key. The name is a reporting key only; no cache
            // key, `.prm` filename, or filesystem path is derived from it.
            // Matches `level_identity` in
            // `crates/postretro/src/startup/lifecycle.rs`.
            let relative = texture_path
                .strip_prefix(content_root)
                .unwrap_or(texture_path);
            byte_summary.account_baked_sidecar(
                format!("model:{}", relative.to_string_lossy().replace('\\', "/")),
                cache_root,
                &key,
                // Model rendering binds the diffuse slot and substitutes
                // placeholders for the rest, and `bake_diffuse_texture` may
                // hand back a richer world bundle parked at the diffuse-only
                // address.
                SidecarSlots::DiffuseOnly,
            );
            anyhow::Ok(key)
        },
    );
    units
}

/// Return the sprite collections referenced by map-visible billboard emitters.
///
/// This mirrors the runtime's map-KVP conversion: `sprite` is last-value-wins,
/// and an absent or empty value keeps the emitter's documented `smoke` default.
/// The returned order follows map entity order so bake diagnostics are stable.
fn billboard_sprite_collections(entities: &[map_data::MapEntityRecord]) -> Vec<&str> {
    let mut seen = HashSet::new();
    let mut collections = Vec::new();

    for entity in entities {
        if entity.classname != "billboard_emitter" {
            continue;
        }
        let sprite = entity
            .key_values
            .iter()
            .rev()
            .find_map(|(key, value)| (key == "sprite").then_some(value.as_str()))
            .filter(|sprite| !sprite.is_empty())
            .unwrap_or("smoke");
        if seen.insert(sprite) {
            collections.push(sprite);
        }
    }

    collections
}

fn bake_sprite_textures_with<Bake>(
    entities: &[map_data::MapEntityRecord],
    texture_root: &Path,
    prm_cache_root: &Path,
    mut bake_collection: Bake,
) where
    Bake: FnMut(&Path, &str, &Path) -> Option<[u8; 32]>,
{
    for collection in billboard_sprite_collections(entities) {
        let _ = bake_collection(texture_root, collection, prm_cache_root);
    }
}

/// Bake layered sprite sidecars for the collections referenced by map emitters.
///
/// A failed or missing sidecar is intentionally non-fatal: the runtime retains
/// its PNG decode fallback for billboard sprites.
///
/// Each collection is one fresh unit: `bake_sprite_collection` has no
/// stored-sidecar path and decodes and encodes every frame every build.
fn bake_sprite_textures(
    entities: &[map_data::MapEntityRecord],
    texture_root: &Path,
    prm_cache_root: &Path,
    byte_summary: &mut StageTextureBytes,
) -> texture_mips::TextureUnits {
    let mut units = texture_mips::TextureUnits::default();
    bake_sprite_textures_with(
        entities,
        texture_root,
        prm_cache_root,
        |root, collection, cache_root| {
            units.baked += 1;
            let key = texture_mips::bake_sprite_collection(root, collection, cache_root)?;
            byte_summary.account_baked_sidecar(
                format!("sprite:{collection}"),
                cache_root,
                &key,
                SidecarSlots::All,
            );
            Some(key)
        },
    );
    units
}

/// Whether the SDF occluder atlas must bake — true iff any light carries the
/// `sdf` shadow type.
///
/// Content-driven, exactly like the lightmap bakes because lights exist: the
/// atlas follows from the map's content, not a CLI flag. So an `sdf`-typed
/// light can never ship without the atlas it needs (the no-atlas-silent-no-
/// shadow footgun is removed by construction). A map with zero `sdf` lights
/// emits no atlas section, which the runtime handles gracefully — `sdf_factor`
/// defaults to a no-op multiply.
fn map_needs_sdf_atlas(lights: &[map_data::MapLight]) -> bool {
    lights
        .iter()
        .any(|l| l.shadow_type == map_data::ShadowType::Sdf)
}

/// Resolve the effective lightmap density from the CLI flag and the
/// worldspawn `_lightmap_density` KVP.
///
/// Precedence (highest first):
///   1. `--lightmap-density` CLI flag (already validated by the CLI parser:
///      finite, > 0; non-conforming values hard-reject at arg parse).
///   2. `_lightmap_density` worldspawn KVP (validated in `parse_map_file`:
///      non-finite/≤0 values are warned-and-discarded so they arrive as `None`).
///   3. `lightmap_bake::DEFAULT_TEXEL_DENSITY_METERS`.
fn resolve_lightmap_density(cli: Option<f32>, kvp: Option<f32>) -> f32 {
    cli.or(kvp)
        .unwrap_or(lightmap_bake::DEFAULT_TEXEL_DENSITY_METERS)
}

/// The static lightmap bake's configuration: the CLI's settings over the
/// worldspawn `_lightmap_density` KVP.
fn lightmap_config(args: &Args, kvp_density: Option<f32>) -> lightmap_bake::LightmapConfig {
    lightmap_bake::LightmapConfig {
        lightmap_density: resolve_lightmap_density(args.lightmap_density, kvp_density),
        area_sample_count: args.soft_shadow_samples,
        uncompressed_irradiance: args.uncompressed_irradiance,
        direction_texel_scale: args.direction_texel_scale,
        penumbra_floor: args.penumbra_floor,
        section_codec: args.section_codec,
    }
}

/// Resolve the base-SH classifier fidelity multiplier from its CLI override,
/// worldspawn KVP, then the shipped operating point. This controls only the
/// base stored-density classifier; id-41 retains its independently settled
/// coarsening gates.
fn resolve_sh_density_fidelity(cli: Option<f32>, kvp: Option<f32>) -> f32 {
    cli.or(kvp)
        .unwrap_or(sh_density::DEFAULT_SH_DENSITY_FIDELITY)
}

/// What the output-directory precheck decided to do for a parsed answer.
///
/// `Create` carries the directory to create; `Abort` ends the run before any
/// bake; `Reprompt` means the answer was unrecognized and the caller should
/// ask again. The `Proceed`/`Create`/`Abort` split is kept pure so the
/// terminal-I/O wrapper (`precheck_output_dir`) stays a thin shell.
#[derive(Debug, PartialEq, Eq)]
enum DirAnswer {
    Create,
    Abort,
    Reprompt,
}

/// Decide whether the output's parent directory must be created.
///
/// Pure: callers pass the result of `parent.exists()` so this needs no
/// filesystem. Returns `Some(parent)` when the parent is a non-empty path that
/// does not exist (so it must be created); `None` when the parent is empty /
/// the current directory, or already exists — the common case, zero prompts.
fn output_dir_to_create(output: &Path, parent_exists: bool) -> Option<PathBuf> {
    match output.parent() {
        // No parent or an empty parent (e.g. a bare filename) means the
        // current directory, which always exists. Nothing to create.
        Some(parent) if !parent.as_os_str().is_empty() && !parent_exists => {
            Some(parent.to_path_buf())
        }
        _ => None,
    }
}

/// Parse a user's terminal answer to the create-directory prompt.
///
/// Pure. `answer` is `None` on EOF (no answer available — non-interactive
/// stdin, closed pipe), which aborts. A bare Enter (empty trimmed line) is the
/// `[Y/n]` default → `Create`. Recognized yes/no map to `Create`/`Abort`;
/// anything else is `Reprompt` so the caller loops rather than guessing.
fn parse_dir_answer(answer: Option<&str>) -> DirAnswer {
    match answer {
        None => DirAnswer::Abort,
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "" | "y" | "yes" => DirAnswer::Create,
            "n" | "no" => DirAnswer::Abort,
            _ => DirAnswer::Reprompt,
        },
    }
}

/// Fail-fast precheck for the output directory, run before any bake work.
///
/// If the resolved output `.prl` path's parent directory is missing, prompt on
/// the terminal to create it. This is a CLI tool, so interactive prompting plus
/// a non-zero exit on user-abort is appropriate (unlike subsystem library
/// code). EOF on stdin (CI, `</dev/null`, closed pipe) returns `Ok(0)` from
/// `read_line` and is treated as "no answer" → abort, so this never hangs.
fn precheck_output_dir(output: &Path) -> anyhow::Result<()> {
    let parent = match output_dir_to_create(output, output.parent().is_some_and(Path::exists)) {
        Some(parent) => parent,
        None => return Ok(()),
    };

    use std::io::Write as _;
    let stdin = std::io::stdin();
    let mut stderr = std::io::stderr();
    let mut line = String::new();
    loop {
        write!(
            stderr,
            "Output directory '{}' does not exist. Create it? [Y/n] ",
            parent.display()
        )?;
        stderr.flush()?;

        line.clear();
        let answer = if stdin.read_line(&mut line)? == 0 {
            // EOF: no answer available. Don't loop on repeated EOF — abort.
            None
        } else {
            Some(line.as_str())
        };

        match parse_dir_answer(answer) {
            DirAnswer::Create => {
                std::fs::create_dir_all(&parent).map_err(|e| {
                    anyhow::anyhow!(
                        "[Compiler] failed to create output directory '{}': {e}",
                        parent.display()
                    )
                })?;
                return Ok(());
            }
            DirAnswer::Abort => {
                anyhow::bail!(
                    "[Compiler] aborted: output directory '{}' does not exist. \
                     Re-run with an existing folder in -o (or create '{}' first).",
                    parent.display(),
                    parent.display()
                );
            }
            DirAnswer::Reprompt => continue,
        }
    }
}

fn stage_cache_is_enabled(args: &Args) -> bool {
    !args.release && !args.no_cache
}

/// Derive the cache handle from the final build arguments.
///
/// The pipeline treats `Some` as the warm cached path and `None` as the
/// ship path, which reads and writes no cache. Keep this after the optional TUI configuration screen so
/// its build-mode choice has the same effect as equivalent CLI flags.
fn construct_stage_cache(args: &Args) -> Option<cache::StageCache> {
    if !stage_cache_is_enabled(args) {
        if args.release {
            log::info!("[prl-build] release bake: exact lighting, cache bypassed");
        } else {
            log::info!("[prl-build] cache disabled via --no-cache");
        }
        return None;
    }

    let dir = args.cache_dir.clone().unwrap_or_else(|| {
        cache::find_workspace_root(args.input.as_ref())
            .unwrap_or_else(|| {
                args.input
                    .parent()
                    .unwrap_or(std::path::Path::new("."))
                    .to_path_buf()
            })
            .join(".build-caches")
            .join("prl-cache")
    });
    // Bound the cache before this build writes a fresh generation: content
    // addressing never reclaims orphaned generations, so the build-start prune
    // is what keeps the directory from growing without limit. It spares every live
    // map's use record, so a stopped or failed build, or a build of another
    // map, never costs this map's work. Off the bake path (one readdir, the
    // records, a few unlinks); best-effort, never fails the build.
    match cache::StageCache::open_for_build(&dir, &args.input, args.cache_max_bytes) {
        Ok(cache) => {
            log::info!("[prl-build] cache directory: {}", dir.display());
            Some(cache)
        }
        Err(error) => {
            log::warn!(
                "[prl-build] cache disabled: failed to create {}: {error}",
                dir.display()
            );
            None
        }
    }
}

// Successful pipelines report immediately before reporter finalization. Keep
// the outer handle only so early errors retain the same cache-budget warning.
fn run_with_failure_cache_report<T>(
    stage_cache: Option<cache::StageCache>,
    budget_bytes: u64,
    run: impl FnOnce(Option<cache::StageCache>) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let report_handle = stage_cache.clone();
    let result = run(stage_cache);
    if result.is_err()
        && let Some(cache) = report_handle
    {
        cache.warn_if_live_set_exceeds(budget_bytes);
    }
    result
}

fn should_run_config_screen(reporter_mode: ReporterMode, args: &Args) -> bool {
    reporter_mode == ReporterMode::Tui && !args.quality_flag_supplied
}

fn main() -> anyhow::Result<()> {
    let started = Instant::now();
    let args = parse_args()?;
    // Telemetry starts once arguments parse: `--help` and a rejected argument
    // exit inside parsing and write nothing. A panic unwinding out of the bake
    // writes `run_end` from the guard, under either reporter.
    let telemetry = telemetry::start(std::env::args().collect());
    let bake_events = telemetry::BakeEvents::new(&args.input, &args.output);
    let result = postretro_telemetry::run_guarded(|| {
        bake_main(
            started,
            args,
            telemetry,
            std::sync::Arc::clone(&bake_events),
        )
    });
    bake_events.end(&result);
    result
}

fn bake_main(
    started: Instant,
    mut args: Args,
    telemetry: bool,
    bake_events: std::sync::Arc<telemetry::BakeEvents>,
) -> anyhow::Result<()> {
    // Install capture first in the bake body so every subsequent early exit
    // can emit the same exactly-once warning summary as a bake.
    let log_sink = logger::install(args.verbose, telemetry)?;
    telemetry::log_startup_warning();
    let reporter_mode = select_reporter_mode(
        args.tui,
        TerminalStreams {
            stdin: std::io::stdin().is_terminal(),
            stdout: std::io::stdout().is_terminal(),
            stderr: std::io::stderr().is_terminal(),
        },
    )
    .inspect_err(|_| {
        log_sink.print_warning_summary();
    })?;

    // Fail fast: if the output directory is missing, prompt to create it now —
    // before parsing the map or running any bake — so a missing folder never
    // wastes a multi-minute bake that only fails at the final write.
    precheck_output_dir(&args.output).inspect_err(|_| {
        log_sink.print_warning_summary();
    })?;

    if args.verbose {
        log::info!("Input: {}", args.input.display());
        log::info!("Output: {}", args.output.display());
        log::info!("Map format: {:?}", args.format);
    }

    if !args.format.is_supported() {
        log_sink.print_warning_summary();
        anyhow::bail!("map format '{:?}' is not yet supported", args.format);
    }

    let governor = std::sync::Arc::new(governor::Governor::new(args.jobs, false));
    match reporter_mode {
        ReporterMode::Plain => {
            let stage_cache = construct_stage_cache(&args);
            let reporter = std::sync::Arc::new(
                reporter::PlainReporter::new(started, log_sink)
                    .with_governor(std::sync::Arc::clone(&governor)),
            );
            let pipeline_reporter =
                telemetry::TelemetryReporter::wrap(reporter.clone(), &bake_events);
            let result =
                run_with_failure_cache_report(stage_cache, args.cache_max_bytes, |stage_cache| {
                    pipeline::run(&args, stage_cache, started, pipeline_reporter, governor)
                });
            if result.is_err() {
                reporter::Reporter::finalize_failure(reporter.as_ref());
            }
            result
        }
        ReporterMode::Tui => {
            // The planned list is content-dependent. Parse once before entering
            // the alternate screen, then pass that parsed map to the worker.
            // Its measured duration remains the Parsing Build Summary row.
            let prepared = match pipeline::prepare(&args) {
                Ok(prepared) => prepared,
                Err(error) => {
                    // No reporter exists yet: the failed Parsing stage begins
                    // here so the bake writes it and its failed summary, as
                    // the plain reporter's does.
                    bake_events.begin(pipeline::StageId::Parsing, false);
                    log_sink.print_warning_summary();
                    return Err(error);
                }
            };
            // P9: quality choices are intentionally absent from this call.
            // Stage presence is content-driven from map lights, so the plan
            // stays valid when the subsequent screen edits bake parameters.
            let planned = pipeline::planned_stages(&prepared.map_data);
            let tui_session = if should_run_config_screen(reporter_mode, &args) {
                match tui::run_config_screen(
                    &mut args,
                    prepared.map_data.lightmap_density,
                    prepared.map_data.sh_density_fidelity,
                    &log_sink,
                ) {
                    Ok(tui::ConfigOutcome::Start(session)) => Some(session),
                    Ok(tui::ConfigOutcome::Cancel) => {
                        println!("Configuration cancelled — no bake started.");
                        log_sink.print_warning_summary();
                        return Ok(());
                    }
                    Err(error) => {
                        log_sink.print_warning_summary();
                        return Err(error);
                    }
                }
            } else {
                None
            };
            match tui_session {
                Some(session) => tui::run_tui_after_config(session, log_sink.clone(), move || {
                    let stage_cache = construct_stage_cache(&args);
                    let cache_max_bytes = args.cache_max_bytes;
                    let bake = move |reporter, governor| {
                        let reporter = telemetry::TelemetryReporter::wrap(reporter, &bake_events);
                        run_with_failure_cache_report(stage_cache, cache_max_bytes, |stage_cache| {
                            pipeline::run_prepared(
                                &args,
                                stage_cache,
                                started,
                                reporter,
                                governor,
                                prepared,
                            )
                        })
                    };
                    (planned, log_sink, governor, bake)
                }),
                None => {
                    let stage_cache = construct_stage_cache(&args);
                    let cache_max_bytes = args.cache_max_bytes;
                    tui::run_tui(planned, log_sink, governor, move |reporter, governor| {
                        let reporter = telemetry::TelemetryReporter::wrap(reporter, &bake_events);
                        run_with_failure_cache_report(stage_cache, cache_max_bytes, |stage_cache| {
                            pipeline::run_prepared(
                                &args,
                                stage_cache,
                                started,
                                reporter,
                                governor,
                                prepared,
                            )
                        })
                    })
                }
            }
        }
    }
}

#[derive(Debug)]
pub struct Args {
    input: PathBuf,
    output: PathBuf,
    verbose: bool,
    format: MapFormat,
    probe_spacing: f32,
    /// Fixed lightmap texel size in meters. The multi-bin packer opens new
    /// array layers instead of failing on atlas area, so there is no
    /// density-coarsening retry. `None` means the flag was not passed — the
    /// effective bake density falls through to the worldspawn
    /// `_lightmap_density` KVP, then to
    /// `lightmap_bake::DEFAULT_TEXEL_DENSITY_METERS`. Passing the flag
    /// overrides any KVP (`--lightmap-density` keeps its hard-reject posture
    /// on non-finite/≤0 values in the CLI parser).
    lightmap_density: Option<f32>,
    /// Multiplier for the base-SH classifier's relative error gates. `None`
    /// falls through to worldspawn `_sh_density_fidelity`, then the default.
    /// The CLI parser hard-rejects non-finite/non-positive values; map KVP
    /// validation happens in the source-format parse layer.
    sh_density_fidelity: Option<f32>,
    /// Soft-shadow area-sample count (penumbra escalation target). Raising it
    /// invalidates cached lightmap layers, any shadowmask memo keyed through
    /// eligible layer hashes, and the cached animated weight-map stage,
    /// triggering a re-bake/rebuild of each affected stage. Default
    /// `lightmap_bake::DEFAULT_AREA_SAMPLE_COUNT`.
    soft_shadow_samples: u32,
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
    penumbra_floor: bool,
    /// SDF occluder-atlas voxel edge length in meters. Overrides
    /// `sdf_bake::DEFAULT_VOXEL_SIZE_METERS` for this run.
    voxel_size: f32,
    /// Override cache directory. None = use the workspace-root default.
    cache_dir: Option<PathBuf>,
    /// Override for the directory that *contains* `materials/`. `Some(dir)`
    /// writes `.prm` sidecars to `<dir>/materials/`; `None` keeps the
    /// `Cargo.toml` ancestor walk. The engine takes the same flag naming the
    /// same directory — see `resolve_prm_root`.
    baked_root: Option<PathBuf>,
    /// Size budget for the stage cache, in bytes. The build-start prune spares
    /// every live map's use record (its last successful build's entries plus
    /// any later build's; a record retires a day after its map file goes
    /// missing) and evicts the rest, oldest first, down to this. Defaults
    /// to `cache::DEFAULT_MAX_BYTES`; ignored when the cache is disabled.
    cache_max_bytes: u64,
    /// Per-stage host-RAM ceiling, shared by the SH base, SH-delta and lightmap gates.
    working_set_max_bytes: u64,
    /// Cap on the mover probe channel's bounce and depth blocks (id 57),
    /// checked as each mover's blocks join; the SH base gate prices the
    /// blocks at it.
    mover_payload_max_bytes: u64,
    /// Compiler-only payload cap for the three baked delta sections.
    delta_section_config: delta_sections::DeltaSectionConfig,
    /// When true, bypass cache reads and writes entirely.
    no_cache: bool,
    /// When true, produce a shippable map: the exact ship path (exact monolithic
    /// lightmap + exact whole-volume SH). Named for intent ("I am producing a
    /// shippable map") rather than cache mechanics; it implies `--no-cache`, so
    /// the warm/cold branches need no change — both flags route the stage cache
    /// to `None`. Passing both is fine (identical effect, no conflict).
    release: bool,
    /// `--bake-fidelity` as typed; `None` when not named. The parser refuses
    /// it beside `--release`, and the TUI's Production mode clears it.
    bake_fidelity: Option<bake_fidelity::BakeFidelity>,
    /// True when any quality-setting flag was supplied explicitly. The TUI
    /// configuration screen only appears for the unqualified interactive path.
    quality_flag_supplied: bool,
    /// When true, store the baked lightmap irradiance atlas uncompressed as
    /// `Rgba16Float` instead of the default BC6H. BC6H is the default (smaller
    /// on disk and in VRAM); the uncompressed form is larger and exists for
    /// debugging and quality comparison against the compressed path.
    uncompressed_irradiance: bool,
    /// When true, write the bodies of ids 27, 34, 35, 41 and 45 (the SH
    /// atlases and delta tiles), which only `POSTRETRO_SH_STREAMING=off`
    /// reads. Off by default: id 50 carries the payload streaming reads, so
    /// the bodies are omitted whenever id 50 is emitted; a pack without id 50
    /// always writes them. Packing only — no stage key
    /// folds it, and `--release` does not imply it.
    whole_load_sh: bool,
    /// When true, glossy world faces of every facing take reflection probes,
    /// derived or claimed by a `reflection_volume` (id 54 world bindings). Off
    /// by default until large-map probe support lands. Without it id 54 equals
    /// the build before glossy placement field for field in the version-3
    /// layout: −Y share zero, one colour mip, no world binding. A probe-stage
    /// input, so it keys that stage.
    glossy_reflections: bool,
    /// The probe depth tile range id 59 and the mover probe channel's live
    /// tiles share: the 15-bit tile reference's, or less to test the trim
    /// and the range error on a small map.
    probe_depth_tile_cap: u32,
    /// The resident byte bar both of id 57's payload blocks are held
    /// against, when lowered from level-format's 8 MiB bars: a test seam
    /// for streamed placement on a small map.
    mover_payload_resident_bar: Option<u64>,
    /// Per-axis reduction for the static dominant-direction atlas. Must be a
    /// positive power of two no larger than the minimum atlas dimension.
    direction_texel_scale: u32,
    /// Maximum concurrent governed bake work items.
    jobs: usize,
    /// Interactive reporter selection policy.
    tui: TuiPreference,
    /// When true, run the output-preserving SH coarsenability analysis pass
    /// after all base + delta SH bakes are available. Measurement only — it
    /// emits log/JSON diagnostics and changes no emitted `.prl` bytes.
    sh_analyze: bool,
    /// Destination path for the machine-readable per-brick, per-node, and
    /// aggregate SH analysis JSON. `None` with `sh_analyze` set defaults to
    /// `<output>.sh-analysis.json`. Ignored when `sh_analyze` is false.
    sh_analyze_out: Option<PathBuf>,
    /// Protection-volume stand-in for SH coarsening and analysis. Each entry is a
    /// world-space AABB `[minx, miny, minz, maxx, maxy, maxz]`; any 4×4×4 brick
    /// intersecting any AABB is forced to keep full L0 density in the
    /// id-41 classifier and the analysis's protected projection. Repeatable.
    /// Compiler-only measurement input; never stored.
    sh_protect_aabbs: Vec<[f32; 6]>,
    /// Compiler-only debug override for base SH stored density. Delta,
    /// protection, partial-brick, and seam constraints still apply.
    sh_density_force_level: Option<postretro_level_format::sh_reconstruct::Level>,
    /// Compiler-only hierarchy scale override. Analysis consumes it without
    /// changing output; without analysis it forces emitted nodes subject to
    /// the same storage/protection constraints as production classification.
    sh_density_force_scale: Option<u8>,
    /// `--dump-chart-texels` / `--dump-chart-hashes`: write every chart's
    /// pre-BC texels (or only their hashes) for an A/B comparison. Requires
    /// an uncached bake; never changes the PRL.
    chart_dump: Option<chart_dump::ChartDumpConfig>,
    /// `--pack-heuristic`: pack every cell's lightmap blocks with this one
    /// heuristic instead of keeping the smallest of all. A diagnostic that
    /// forces a second layout for A/B comparisons.
    pack_heuristic: Option<lightmap_bake::PackHeuristic>,
    /// `--section-codec`: how ids 22 and 42 store each plane, id 50 each
    /// chunk and id 51 its body. `raw` is a
    /// diagnostic that writes an uncoded build of the same layout, never the
    /// default.
    section_codec: postretro_level_format::coded_plane::BlockCodec,
}

impl Args {
    /// What the build bakes: the stages read this, never whether a stage
    /// cache opened (a cache directory that cannot be created bakes the
    /// interactive fidelity, not the ship bake).
    pub(crate) fn bake_mode(&self) -> bake_fidelity::BakeMode {
        bake_fidelity::BakeMode::of(self.release, self.bake_fidelity)
    }
}

fn parse_args() -> anyhow::Result<Args> {
    parse_args_from(std::env::args().skip(1))
}

/// Usage text for `-h`/`--help`. Built from the live default constants so the
/// printed defaults never drift from the values the parser actually applies.
fn help_text() -> String {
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
         --cache-max-size <SIZE>    Stage-cache budget: the build-start prune keeps every map's last-build entries and evicts the rest, oldest first, down to this; accepts e.g. 2GiB, 512MiB, or a byte count (default: {cache_max})\n    \
         --sh-delta-max-size <SIZE> Aggregate raw payload cap for ids 27, 41, and 45 after the compiler delta policy; accepts e.g. 256MiB or a byte count (default: {delta_max})\n    \
         --mover-payload-max-size <SIZE> Cap on the mover probe channel's per-mover lighting blocks (id 57); past it the build fails by name, never dropping or coarsening; accepts e.g. 512MiB or a byte count (default: {mover_payload_max})\n    \
         --working-set-max-size <SIZE> Per-stage host-RAM ceiling for the SH base, SH-delta and lightmap bakes; accepts e.g. 16GiB or a byte count (default: {delta_working_set_max})\n    \
         --no-cache                 Disable the stage cache entirely; wins over --cache-dir (default: off)\n    \
         --release                  Produce a shippable map: the stage cache is neither read nor written (implies --no-cache) and movers bake high fidelity. The interactive default is a fast warm build that reuses cached stages; ship only --release artifacts (default: off)\n    \
         --bake-fidelity <low|high> Interactive mover lighting fidelity: low is fast and the Build Summary marks each mover it shortens; high bakes every mover as --release does; not allowed with --release, which always bakes high (default: low)\n    \
         --uncompressed-irradiance  Store the lightmap irradiance atlas uncompressed as Rgba16Float instead of BC6H — larger; for debugging/quality comparison (default: off, BC6H)\n    \
         --whole-load-sh            Write the SH bodies of ids 27/34/35/41/45 beside id 50 so POSTRETRO_SH_STREAMING=off can load the level; larger, a dev and test seam (default: off, streaming reads only their metadata)\n    \
         --glossy-reflections       Give glossy world faces reflection probes: floors, walls, ceilings and slopes, derived or in a reflection_volume. A material reflects only where some texel has `_s` above 0 and `_p` sharpness above exponent {glossy_floor}; a dev seam until large-map probe support lands (default: off, only water binds probes)\n    \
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
    )
}

/// The highest `--mover-payload-resident-bar` accepted: the lower of the
/// owner's two resident bars, so the flag only ever lowers a bar.
fn mover_payload_resident_bar_max() -> u64 {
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
fn flag_value<I>(args: &mut I, flag: &str) -> anyhow::Result<String>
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

fn parse_args_from<I>(mut args: I) -> anyhow::Result<Args>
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
    let mut glossy_reflections = false;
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
            "--glossy-reflections" => {
                glossy_reflections = true;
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
             [--soft-shadow-samples <N>] [--sdf-voxel-size <METERS>] [--cache-dir <PATH>] [--baked-root <DIR>] [--cache-max-size <SIZE>] [--sh-delta-max-size <SIZE>] [--mover-payload-max-size <SIZE>] [--working-set-max-size <SIZE>] [--no-cache] [--release] [--bake-fidelity <low|high>]\n\
             (run `prl-build --help` for the full flag list)"
        )
    })?;

    // Read from the flags as typed, before the TUI can change either, so a
    // ship bake never reads as low and no build fails on a pair the author
    // did not type.
    if release && bake_fidelity.is_some() {
        anyhow::bail!("--release always bakes high fidelity; remove --bake-fidelity or --release");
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
    })
}

/// True when a source `scripts-build` compiles from is newer than the binary.
/// Without a checkout, as in a bundle, nothing is stale.
fn is_compiler_stale(binary_path: &Path) -> bool {
    let source_dirs = compiler_freshness_roots();
    if source_dirs.iter().all(|source_dir| !source_dir.is_dir()) {
        return false;
    }
    let sidecar_mtime = match std::fs::metadata(binary_path).and_then(|m| m.modified()) {
        Ok(m) => m,
        Err(_) => return false,
    };

    // Find newest source mtime recursively
    let mut newest: Option<std::time::SystemTime> = None;
    let mut stack = source_dirs;
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(metadata) = std::fs::metadata(&path)
                && let Ok(mtime) = metadata.modified()
            {
                newest = Some(newest.map_or(mtime, |cur| cur.max(mtime)));
            }
        }
    }

    match newest {
        Some(newest_mtime) => newest_mtime > sidecar_mtime,
        None => false,
    }
}

/// The checkout this binary was built from. A bundle runs where it is absent,
/// so every use must tolerate a missing path.
fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("level compiler lives two directories below the workspace")
        .to_path_buf()
}

fn compiler_freshness_roots() -> Vec<PathBuf> {
    let workspace_root = workspace_root();
    vec![
        workspace_root.join("crates/script-compiler/src"),
        // scripts-build embeds and evaluates this SDK source during manifest
        // derivation. An SDK edit must invalidate the production sidecar even
        // when the Rust crate itself is unchanged.
        workspace_root.join("sdk/lib"),
        // The `LightTable` / `MapMember` sidecar contract scripts-build reads
        // lives here; a wire or version change must rebuild the sidecar.
        workspace_root.join("crates/level-format/src"),
        // scripts-build links the shared consequential-step validator from
        // here; a rule change alters which steps reserve a light.
        workspace_root.join("crates/foundation/src"),
    ]
}

/// Return the non-empty streams captured from a child process.
fn captured_command_output(stdout: &[u8], stderr: &[u8]) -> Vec<(&'static str, String)> {
    [("stdout", stdout), ("stderr", stderr)]
        .into_iter()
        .filter_map(|(stream, bytes)| {
            let output = String::from_utf8_lossy(bytes);
            (!output.trim().is_empty()).then(|| (stream, output.into_owned()))
        })
        .collect()
}

/// Send captured child-process streams through the compiler logger.
///
/// A data-script sidecar rebuild may run while the TUI owns the alternate
/// screen. Child processes must therefore never inherit the terminal: their
/// output is captured, then the active reporter renders it in its log pane.
fn log_captured_command_output(label: &str, stdout: &[u8], stderr: &[u8], level: log::Level) {
    for (stream, output) in captured_command_output(stdout, stderr) {
        log::log!(level, "[prl-build] {label} {stream}:\n{output}");
    }
}

/// The executable Cargo reports building for the `bin` target, read from
/// `--message-format=json` output. Cargo names the path it wrote, so the
/// caller never guesses the profile, target, target directory or build
/// directory layout.
fn built_executable(messages: &[u8], bin: &str) -> Option<PathBuf> {
    String::from_utf8_lossy(messages)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact" && message["target"]["name"] == bin
        })
        .filter_map(|message| message["executable"].as_str().map(PathBuf::from))
        .next_back()
}

/// Locate the `scripts-build` sidecar for compiling and evaluating worldspawn
/// data scripts: beside this executable, then on `PATH`. With the checkout
/// present, Cargo rebuilds it when missing or stale, and always in tests.
///
// TODO(scripting-tools-dedup): the first two steps repeat
// `TsCompilerPath::detect` in `crates/scripting-core/src/watcher.rs`, and
// `compile_worldspawn_data_script` mirrors its `run_ts_compiler`. That module is
// debug-only and its crate links both script VMs, so prl-build cannot reuse
// it. Consolidate into a shared `postretro-scripts-tools` crate when the
// level-compiler gains more scripting integration. See:
// context/plans/drafts/scripting-tools-dedup/index.md
fn find_scripts_build() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "scripts-build.exe"
    } else {
        "scripts-build"
    };

    let path = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .filter(|binary| binary.is_file());

    let path = path.or_else(|| {
        std::env::var_os("PATH").and_then(|path_var| {
            for dir in std::env::split_paths(&path_var) {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            None
        })
    });

    // Cargo does not wire `scripts-build` into this binary test target as a
    // `CARGO_BIN_EXE_*` dependency. A previous `cargo build` can therefore
    // leave an older binary on the lookup path even though the tests exercise
    // newly compiled `prl-build` code. Rebuild in test builds so the
    // subprocess has the CLI contract the test target expects. Normal
    // development and release builds retain the source-mtime freshness check.
    let needs_build = cfg!(test)
        || match &path {
            None => true,
            Some(p) => is_compiler_stale(p),
        };

    let workspace = workspace_root();
    if needs_build && !workspace.join("Cargo.toml").is_file() {
        log::warn!(
            "[prl-build] cannot rebuild scripts-build: no checkout at {}",
            workspace.display()
        );
    } else if needs_build {
        log::info!("[prl-build] scripts-build is missing or stale. Rebuilding via cargo...");
        let mut cmd = std::process::Command::new("cargo");
        // Run from the checkout, not the caller's directory (`postretro-tool`
        // uses the project root): Cargo finds `.cargo/config.toml`, and rustup
        // `rust-toolchain.toml`, from the working directory, not the manifest.
        cmd.current_dir(&workspace)
            .arg("build")
            .arg("-p")
            .arg("postretro-script-compiler")
            .arg("--bin")
            .arg("scripts-build")
            .arg("--message-format=json-render-diagnostics");
        if !cfg!(debug_assertions) {
            cmd.arg("--release");
        }
        // stdout carries Cargo's JSON messages; rendered diagnostics go to
        // stderr, which is the only stream worth logging.
        match cmd.output() {
            Ok(output) if output.status.success() => {
                log_captured_command_output("cargo build", &[], &output.stderr, log::Level::Info);
                if let Some(built) = built_executable(&output.stdout, "scripts-build") {
                    log::info!("[prl-build] scripts-build compiled successfully.");
                    return Some(built);
                }
                log::warn!(
                    "[prl-build] cargo build reported no scripts-build executable; using {:?}",
                    path
                );
            }
            Ok(output) => {
                log::error!(
                    "[prl-build] Failed to compile scripts-build: exit code {}",
                    output.status
                );
                log_captured_command_output("cargo build", &[], &output.stderr, log::Level::Error);
            }
            Err(err) => {
                log::error!("[prl-build] Failed to spawn cargo build: {}", err);
            }
        }
    }

    path
}

/// The compiled PRL payload paired with the sidecar that determined its
/// compiler-only light membership. The manifest is never serialized into PRL;
/// it has already been applied before the bake namespaces are formed.
#[derive(Debug)]
pub(crate) struct CompiledDataScript {
    pub(crate) section: DataScriptSection,
    pub(crate) membership_manifest: LightMembershipManifest,
}

/// Private staging directory for the JSON sidecars and compiled/pass-through
/// script output. A directory, rather than predictable filenames in the map
/// folder, prevents stale sidecars from one build being mistaken for another.
struct DataScriptTempDir {
    path: PathBuf,
    light_table_path: PathBuf,
    manifest_path: PathBuf,
    script_output_path: PathBuf,
    cleaned: bool,
}

impl DataScriptTempDir {
    fn create() -> anyhow::Result<Self> {
        let base = std::env::temp_dir();
        let process_id = std::process::id();
        for _ in 0..64 {
            let sequence = DATA_SCRIPT_TEMP_DIR_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("postretro-prl-build-{process_id}-{sequence}"));
            match std::fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        light_table_path: path.join("light-table.json"),
                        manifest_path: path.join("light-membership.json"),
                        script_output_path: path.join("data-script.out"),
                        path,
                        cleaned: false,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(anyhow::anyhow!(
                        "[prl-build] failed to create data-script temporary directory {}: {error}",
                        path.display()
                    ));
                }
            }
        }
        anyhow::bail!(
            "[prl-build] could not allocate a unique data-script temporary directory under {}",
            base.display()
        );
    }

    fn write_light_table(
        &self,
        table: &postretro_level_format::light_membership::LightTable,
    ) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec(table)
            .context("[prl-build] failed to serialize light table for scripts-build")?;
        std::fs::write(&self.light_table_path, bytes).map_err(|error| {
            anyhow::anyhow!(
                "[prl-build] failed to write light table {}: {error}",
                self.light_table_path.display()
            )
        })
    }

    fn read_manifest(&self) -> anyhow::Result<LightMembershipManifest> {
        let bytes = std::fs::read(&self.manifest_path).map_err(|error| {
            anyhow::anyhow!(
                "[prl-build] scripts-build did not produce light-membership manifest {}: {error}",
                self.manifest_path.display()
            )
        })?;
        let manifest =
            serde_json::from_slice::<LightMembershipManifest>(&bytes).map_err(|error| {
                anyhow::anyhow!(
                    "[prl-build] malformed light-membership manifest {}: {error}",
                    self.manifest_path.display()
                )
            })?;
        manifest.validate_version().map_err(|error| {
            anyhow::anyhow!(
                "[prl-build] stale or unsupported light-membership manifest {}: {error}",
                self.manifest_path.display()
            )
        })?;
        Ok(manifest)
    }

    fn cleanup(mut self) -> anyhow::Result<()> {
        self.cleaned = true;
        std::fs::remove_dir_all(&self.path).map_err(|error| {
            anyhow::anyhow!(
                "[prl-build] failed to remove data-script temporary directory {}: {error}",
                self.path.display()
            )
        })
    }
}

impl Drop for DataScriptTempDir {
    fn drop(&mut self) {
        if !self.cleaned
            && let Err(error) = std::fs::remove_dir_all(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!(
                "[prl-build] failed to remove data-script temporary directory {} after an error: {error}",
                self.path.display()
            );
        }
    }
}

/// Resolve the worldspawn `data_script` KVP beside the map and check that the
/// file exists with a supported extension. `None` means the map has no script.
/// It needs nothing from later stages, so the pipeline runs it right after
/// parse: a bad path fails before partitioning, not after it.
fn resolve_data_script_source(
    map_path: &Path,
    data_script_path: Option<&str>,
) -> anyhow::Result<Option<PathBuf>> {
    let Some(rel) = data_script_path else {
        return Ok(None);
    };

    let map_dir = map_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let source_path = map_dir.join(rel);

    if !source_path.is_file() {
        anyhow::bail!(
            "[prl-build] data_script = {rel} resolves to {} which does not exist",
            source_path.display()
        );
    }

    let extension = source_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());

    match extension.as_deref() {
        Some("ts") | Some("js") | Some("luau") => {}
        Some(other) => anyhow::bail!(
            "[prl-build] data_script = {rel} has unsupported extension '.{other}' (expected .ts, .js, or .luau)"
        ),
        None => anyhow::bail!(
            "[prl-build] data_script = {rel} has no file extension (expected .ts, .js, or .luau)"
        ),
    }

    Ok(Some(source_path))
}

/// Compile and evaluate the worldspawn `data_script`, if present.
///
/// The same `scripts-build --in/--out` invocation produces the PRL's script
/// bytes and a mandatory, versioned membership sidecar. An absent KVP remains
/// the normal no-script path; once a script is present, a missing or malformed
/// sidecar is a build error rather than a silently unanimated static light.
/// `map_members` rides in the light table so the script's mover, trigger and
/// spawner queries answer what runtime answers. `buried_lights` are left out of
/// the light table for the same reason: they have no runtime entity.
fn compile_worldspawn_data_script(
    map_path: &Path,
    data_script_path: Option<&str>,
    lights: &[map_data::MapLight],
    buried_lights: &buried_lights::BuriedLights,
    map_members: Vec<postretro_level_format::light_membership::MapMember>,
) -> anyhow::Result<Option<CompiledDataScript>> {
    let Some(source_path) = resolve_data_script_source(map_path, data_script_path)? else {
        return Ok(None);
    };

    let temporary = DataScriptTempDir::create()?;
    let light_table =
        crate::script_light_membership::light_table_from_lights(lights, buried_lights)?
            .with_map_members(map_members);
    temporary.write_light_table(&light_table)?;

    // Always stage emitted bytes away from authored content. In particular, a
    // `.js` input must never select itself as `--out` and be truncated while
    // scripts-build is still deriving the manifest.
    let output_path = temporary.script_output_path.clone();
    let compiler = find_scripts_build().ok_or_else(|| {
        anyhow::anyhow!(
            "[prl-build] data_script {} requires scripts-build to derive light membership, but scripts-build was not found or could not be built",
            source_path.display()
        )
    })?;
    log::info!(
        "[prl-build] compiling data_script {} -> {} with light-membership sidecar via {}",
        source_path.display(),
        output_path.display(),
        compiler.display()
    );
    let output = std::process::Command::new(&compiler)
        .arg("--in")
        .arg(&source_path)
        .arg("--out")
        .arg(&output_path)
        .arg("--light-table")
        .arg(&temporary.light_table_path)
        .arg("--manifest-out")
        .arg(&temporary.manifest_path)
        .arg("--mod-root")
        .arg(resolve_content_root(map_path))
        .output()
        .map_err(|error| {
            anyhow::anyhow!(
                "[prl-build] failed to spawn scripts-build at {} for data_script {}: {error}",
                compiler.display(),
                source_path.display()
            )
        })?;
    if !output.status.success() {
        log_captured_command_output(
            "scripts-build",
            &output.stdout,
            &output.stderr,
            log::Level::Error,
        );
        let diagnostic = captured_command_output(&output.stdout, &output.stderr)
            .into_iter()
            .map(|(stream, text)| format!("{stream}: {text}"))
            .collect::<Vec<_>>()
            .join("\n");
        anyhow::bail!(
            "[prl-build] scripts-build failed for data_script {}: exit status {}; {}",
            source_path.display(),
            output.status,
            diagnostic
        );
    }

    let membership_manifest = temporary.read_manifest()?;
    let compiled_bytes = std::fs::read(&output_path).map_err(|error| {
        anyhow::anyhow!(
            "[prl-build] failed to read compiled data_script {}: {error}",
            output_path.display()
        )
    })?;
    temporary.cleanup()?;

    let absolute_source_path = std::fs::canonicalize(&source_path)
        .unwrap_or(source_path.clone())
        .to_string_lossy()
        .into_owned();

    log::info!(
        "[prl-build] data_script embedded: {} bytes from {}",
        compiled_bytes.len(),
        absolute_source_path
    );

    Ok(Some(CompiledDataScript {
        section: pack::encode_data_script(compiled_bytes, absolute_source_path),
        membership_manifest,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_command_output_preserves_both_streams_without_terminal_writes() {
        // Regression: Cargo inherited stdout/stderr while the TUI owned the
        // alternate screen, corrupting the rendered interface.
        let output = captured_command_output(b"build note\n", b"build warning\n");
        assert_eq!(
            output,
            vec![
                ("stdout", "build note\n".to_owned()),
                ("stderr", "build warning\n".to_owned()),
            ]
        );
    }

    #[test]
    fn captured_command_output_omits_blank_streams() {
        assert!(captured_command_output(b"  \n", b"").is_empty());
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "prl-build-main-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn built_executable_reads_the_path_cargo_reports() {
        // Regression: guessing the path from the test executable's directory
        // missed Cargo's `build/<package>/<hash>/out/` test layout, failing
        // every data_script test.
        let messages = concat!(
            r#"{"reason":"compiler-artifact","target":{"name":"postretro-script-compiler","kind":["lib"]},"executable":null}"#,
            "\n",
            "not json\n",
            r#"{"reason":"compiler-artifact","target":{"name":"scripts-build","kind":["bin"]},"executable":"/elsewhere/release/scripts-build"}"#,
            "\n",
            r#"{"reason":"build-finished","success":true}"#,
            "\n",
        );
        assert_eq!(
            built_executable(messages.as_bytes(), "scripts-build"),
            Some(PathBuf::from("/elsewhere/release/scripts-build"))
        );
        assert_eq!(built_executable(messages.as_bytes(), "other"), None);
        assert_eq!(built_executable(b"", "scripts-build"), None);
    }

    #[test]
    fn scripts_build_freshness_tracks_embedded_sdk_sources() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace root");
        let roots = compiler_freshness_roots();
        assert!(roots.contains(&workspace.join("crates/script-compiler/src")));
        assert!(
            roots.contains(&workspace.join("sdk/lib")),
            "SDK sources embedded by scripts-build must participate in production freshness"
        );
        assert!(
            roots.contains(&workspace.join("crates/level-format/src")),
            "the light-table sidecar contract must participate in production freshness"
        );
        assert!(
            roots.contains(&workspace.join("crates/foundation/src")),
            "the consequential-step validator scripts-build links must participate in production freshness"
        );
    }

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([
                (x * 37 + y * 11) as u8,
                (x * 13 + y * 29) as u8,
                (x * 7 + y * 43) as u8,
                255,
            ])
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    fn map_entity(classname: &str, key_values: &[(&str, &str)]) -> map_data::MapEntityRecord {
        map_data::MapEntityRecord {
            classname: classname.to_string(),
            origin: glam::DVec3::ZERO,
            angles: [0.0; 3],
            key_values: key_values
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            tags: Vec::new(),
        }
    }

    #[test]
    fn resolve_content_root_uses_map_directory_grandparent() {
        assert_eq!(
            resolve_content_root(Path::new("content/example/maps/test.map")),
            PathBuf::from("content/example")
        );
        assert_eq!(
            resolve_texture_root(Path::new("content/example/maps/test.map")),
            PathBuf::from("content/example/textures")
        );
    }

    #[test]
    fn prop_mesh_model_handles_use_final_value_and_deduplicate_in_map_order() {
        let entities = vec![
            map_entity("light", &[("model", "models/ignored.gltf")]),
            map_entity("prop_mesh", &[("other", "value")]),
            map_entity("prop_mesh", &[("model", "")]),
            map_entity("prop_mesh", &[("model", "models/first.gltf")]),
            map_entity("prop_mesh", &[("model", "models/first.gltf")]),
            map_entity(
                "prop_mesh",
                &[
                    ("model", "models/ignored-overwritten.gltf"),
                    ("model", "models/second.gltf"),
                ],
            ),
            map_entity(
                "prop_mesh",
                &[
                    ("model", "models/ignored-overwritten.gltf"),
                    ("model", "models/first.gltf"),
                ],
            ),
            map_entity(
                "prop_mesh",
                &[("model", "models/ignored-overwritten.gltf"), ("model", "")],
            ),
        ];

        assert_eq!(
            prop_mesh_model_handles(&entities),
            vec!["models/first.gltf", "models/second.gltf"]
        );
    }

    #[test]
    fn billboard_sprite_collections_use_last_value_default_and_map_order_deduplication() {
        let entities = vec![
            map_entity("prop_mesh", &[("sprite", "ignored")]),
            map_entity("billboard_emitter", &[]),
            map_entity("billboard_emitter", &[("sprite", "sparks")]),
            map_entity("billboard_emitter", &[("sprite", "smoke")]),
            map_entity(
                "billboard_emitter",
                &[("sprite", "ignored"), ("sprite", "flame")],
            ),
            map_entity("billboard_emitter", &[("sprite", "")]),
            map_entity(
                "billboard_emitter",
                &[("sprite", "flame"), ("sprite", "sparks")],
            ),
        ];

        assert_eq!(
            billboard_sprite_collections(&entities),
            vec!["smoke", "sparks", "flame"]
        );
    }

    #[test]
    fn sprite_texture_bake_continues_after_a_collection_has_no_sidecar() {
        use log::Level;
        use postretro_test_log_capture::LogCapture;

        let entities = vec![
            map_entity("billboard_emitter", &[("sprite", "missing")]),
            map_entity("billboard_emitter", &[("sprite", "smoke")]),
        ];
        let texture_root = Path::new("content/example/textures");
        let cache_root = Path::new("baked/materials");
        let mut baked = Vec::new();
        let capture = LogCapture::start();

        bake_sprite_textures_with(
            &entities,
            texture_root,
            cache_root,
            |observed_texture_root, collection, observed_cache_root| {
                assert_eq!(observed_texture_root, texture_root);
                assert_eq!(observed_cache_root, cache_root);
                baked.push(collection.to_string());
                if collection == "missing" {
                    log::warn!(
                        "[prl-build] sprite collection 'missing' has no diffuse frames — skipping .prm bake"
                    );
                }
                (collection == "smoke").then_some([1; 32])
            },
        );

        assert_eq!(baked, vec!["missing", "smoke"]);
        capture.assert_logged_once(Level::Warn, "has no diffuse frames");
        capture.assert_not_logged(Level::Warn, "failed to bake sprite collection");
    }

    #[test]
    fn model_texture_bake_deduplicates_paths_and_continues_after_errors() {
        let entities = vec![
            map_entity("prop_mesh", &[("model", "models/first.gltf")]),
            map_entity("prop_mesh", &[("model", "models/first.gltf")]),
            map_entity("prop_mesh", &[("model", "models/malformed.gltf")]),
            map_entity("prop_mesh", &[("model", "models/second.gltf")]),
        ];
        let content_root = Path::new("content/example");
        let cache_root = Path::new("baked/materials");
        let shared = PathBuf::from("content/example/models/shared.png");
        let first_only = PathBuf::from("content/example/models/first.png");
        let unreadable = PathBuf::from("content/example/models/unreadable.png");
        let mut resolved_models = Vec::new();
        let mut baked_textures = Vec::new();

        bake_model_textures_with(
            &entities,
            content_root,
            cache_root,
            |model_path| -> Result<Vec<PathBuf>, &'static str> {
                resolved_models.push(model_path.to_path_buf());
                match model_path.file_name().and_then(|name| name.to_str()) {
                    Some("first.gltf") => {
                        Ok(vec![shared.clone(), first_only.clone(), shared.clone()])
                    }
                    Some("malformed.gltf") => Err("malformed glTF"),
                    Some("second.gltf") => Ok(vec![shared.clone(), unreadable.clone()]),
                    _ => Ok(Vec::new()),
                }
            },
            |texture_path, observed_cache_root| -> Result<[u8; 32], &'static str> {
                assert_eq!(observed_cache_root, cache_root);
                baked_textures.push(texture_path.to_path_buf());
                if texture_path == unreadable {
                    Err("unreadable PNG")
                } else {
                    Ok([1; 32])
                }
            },
        );

        assert_eq!(
            resolved_models,
            vec![
                content_root.join("models/first.gltf"),
                content_root.join("models/malformed.gltf"),
                content_root.join("models/second.gltf"),
            ]
        );
        assert_eq!(baked_textures, vec![shared, first_only, unreadable]);
    }

    /// The byte report is pinned deterministic for identical inputs, and its
    /// world and sprite entries are short names. A model entry carrying the
    /// absolute filesystem path makes two machines' reports incomparable and
    /// pushes the identifying part of the name off the end of a `largest:`
    /// line, so it is named relative to the content root.
    #[test]
    fn model_byte_report_names_textures_relative_to_the_content_root() {
        let root = unique_temp_dir("model-texture-report-name");
        let content_root = root.join("content/example");
        let models_root = content_root.join("models");
        let cache_root = root.join("prm-cache");
        std::fs::create_dir_all(&models_root).unwrap();

        std::fs::write(models_root.join("base-color.png"), png_bytes(2, 2)).unwrap();
        std::fs::write(
            models_root.join("fixture.gltf"),
            r#"{
                "asset": {"version": "2.0"},
                "images": [{"uri": "base-color.png"}],
                "textures": [{"source": 0}],
                "materials": [{
                    "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}
                }]
            }"#,
        )
        .unwrap();

        let entities = vec![map_entity("prop_mesh", &[("model", "models/fixture.gltf")])];
        let mut byte_summary = StageTextureBytes::new();
        bake_model_textures(&entities, &content_root, &cache_root, &mut byte_summary);

        let names: Vec<&str> = byte_summary
            .summary()
            .entries()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, vec!["model:models/base-color.png"]);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn model_texture_bake_creates_and_regenerates_blake3_named_sidecar() {
        let root = unique_temp_dir("model-texture-boundary");
        let content_root = root.join("content/example");
        let models_root = content_root.join("models");
        let cache_root = root.join("prm-cache");
        std::fs::create_dir_all(&models_root).unwrap();

        let texture_bytes = png_bytes(2, 2);
        std::fs::write(models_root.join("base-color.png"), &texture_bytes).unwrap();
        std::fs::write(
            models_root.join("fixture.gltf"),
            r#"{
                "asset": {"version": "2.0"},
                "images": [{"uri": "base-color.png"}],
                "textures": [{"source": 0}],
                "materials": [{
                    "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}
                }]
            }"#,
        )
        .unwrap();

        let entities = vec![map_entity("prop_mesh", &[("model", "models/fixture.gltf")])];
        let expected_sidecar =
            cache_root.join(format!("{}.prm", blake3::hash(&texture_bytes).to_hex()));

        bake_model_textures(
            &entities,
            &content_root,
            &cache_root,
            &mut StageTextureBytes::new(),
        );
        assert!(expected_sidecar.is_file());

        std::fs::remove_file(&expected_sidecar).unwrap();
        bake_model_textures(
            &entities,
            &content_root,
            &cache_root,
            &mut StageTextureBytes::new(),
        );
        assert!(expected_sidecar.is_file());

        let no_prop_cache_root = root.join("no-prop-prm-cache");
        let no_prop_entities = vec![map_entity("light", &[("model", "models/fixture.gltf")])];
        bake_model_textures(
            &no_prop_entities,
            &content_root,
            &no_prop_cache_root,
            &mut StageTextureBytes::new(),
        );
        assert!(!no_prop_cache_root.exists());

        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The compiler (writer) and runtime (reader) derive the `.prm` root by two
    /// different walks — the compiler finds the workspace via a `Cargo.toml`
    /// ancestor, the runtime goes two parents up from `content_root`. In the dev
    /// layout both MUST land on `<workspace>/baked/materials`; if they diverge,
    /// every world texture silently degrades to a placeholder. This guards that
    /// invariant by reproducing the runtime's two-parent walk inline (its
    /// function lives in the `postretro` crate and is not importable here).
    #[test]
    fn prm_root_writer_and_reader_agree_in_dev_layout() {
        let workspace = unique_temp_dir("prm-root-agreement");
        let content_root = workspace.join("content").join("base");
        let maps_dir = content_root.join("maps");
        std::fs::create_dir_all(&maps_dir).unwrap();
        // The compiler resolver walks up to the nearest `Cargo.toml`.
        std::fs::write(workspace.join("Cargo.toml"), "[workspace]\n").unwrap();

        let map_path = maps_dir.join("level.map");
        let expected = workspace.join("baked").join("materials");

        // Writer side: prl-build.
        let writer_root = resolve_prm_root_via_cargo(&map_path);
        assert_eq!(writer_root, expected);

        // Reader side: mirror of `derive_prm_root_dev_layout`
        // (crates/postretro/src/startup/worker.rs) — two parents up from
        // `content_root`, then `baked/materials`.
        let reader_root = content_root
            .parent()
            .and_then(|c| c.parent())
            .unwrap_or(content_root.as_path())
            .join("baked")
            .join("materials");
        assert_eq!(reader_root, expected);
        assert_eq!(writer_root, reader_root);

        std::fs::remove_dir_all(&workspace).unwrap();
    }

    /// `--baked-root` names the parent of `materials/`. The engine's flag of the
    /// same name reads that same parent, so this is the one place the two
    /// binaries' readings of the value are compared: writer and reader must land
    /// on the same `materials/` directory for one `--baked-root` value. Reading
    /// the value as `materials/` itself on either side reproduces the silent
    /// every-texture-is-a-placeholder defect the flag exists to close.
    ///
    /// The runtime side is reproduced inline — `resolve_prm_root` lives in the
    /// `postretro` binary crate and is not importable here — exactly as
    /// `prm_root_writer_and_reader_agree_in_dev_layout` reproduces the default
    /// walk. The matching engine-side assertion is `prm_root_override_agrees_
    /// with_the_compiler_writer` in `crates/postretro/src/startup/worker.rs`.
    #[test]
    fn baked_root_agrees_with_the_runtime_reader() {
        let baked_root = Path::new("/project/baked");
        // A content repository with no `Cargo.toml` anywhere above the map: the
        // default walk is exactly what cannot be relied on here.
        let map_path = Path::new("/project/levels/maps/e1m1.map");

        let writer_root = resolve_prm_root(map_path, Some(baked_root));
        // Reader side: the engine joins `materials` onto the same flag value,
        // ignoring its own content-root grandparent walk.
        let reader_root = baked_root.join("materials");

        assert_eq!(writer_root, reader_root);
        assert_eq!(writer_root, Path::new("/project/baked/materials"));
    }

    /// The flag value is the parent of `materials/`, so a sidecar lands at
    /// `<flag>/materials/<hex>.prm` — and never at `<flag>/<hex>.prm` or
    /// `<flag>/materials/materials/<hex>.prm`.
    #[test]
    fn baked_root_is_the_parent_of_the_materials_directory() {
        let resolved = resolve_prm_root(
            Path::new("/project/levels/maps/e1m1.map"),
            Some(Path::new("/project/baked")),
        );
        assert_eq!(resolved.file_name().unwrap(), "materials");
        assert_eq!(resolved.parent().unwrap(), Path::new("/project/baked"));
        assert_eq!(
            resolved.join("deadbeef.prm"),
            Path::new("/project/baked/materials/deadbeef.prm"),
        );
    }

    /// With the flag absent the resolver must be the pre-flag `Cargo.toml` walk,
    /// byte for byte — every in-workspace bake keeps resolving the directory it
    /// resolved before the override existed.
    #[test]
    fn absent_baked_root_keeps_the_cargo_walk() {
        let workspace = unique_temp_dir("baked-root-default");
        let maps_dir = workspace.join("content").join("dev").join("maps");
        std::fs::create_dir_all(&maps_dir).unwrap();
        std::fs::write(workspace.join("Cargo.toml"), "[workspace]\n").unwrap();

        let map_path = maps_dir.join("level.map");
        assert_eq!(
            resolve_prm_root(&map_path, None),
            resolve_prm_root_via_cargo(&map_path),
        );
        assert_eq!(
            resolve_prm_root(&map_path, None),
            workspace.join("baked").join("materials"),
        );

        std::fs::remove_dir_all(&workspace).unwrap();
    }

    #[test]
    fn baked_root_flag_parses_and_defaults_to_absent() {
        let without = parse_args_from(["input.map".to_string()].into_iter()).unwrap();
        assert_eq!(without.baked_root, None);

        let with = parse_args_from(
            [
                "input.map".to_string(),
                "--baked-root".to_string(),
                "/project/baked".to_string(),
            ]
            .into_iter(),
        )
        .unwrap();
        assert_eq!(with.baked_root, Some(PathBuf::from("/project/baked")));

        // A value is required: a bare flag must not silently swallow the input
        // path or resolve to the current directory.
        assert!(
            parse_args_from(["input.map".to_string(), "--baked-root".to_string()].into_iter())
                .is_err()
        );
    }

    #[test]
    fn mover_payload_resident_bar_only_lowers_the_owners_bars() {
        let bar = |value: &str| {
            parse_args_from(
                [
                    "input.map".to_string(),
                    "--mover-payload-resident-bar".to_string(),
                    value.to_string(),
                ]
                .into_iter(),
            )
        };
        let max = mover_payload_resident_bar_max();
        assert_eq!(max, 8 * 1024 * 1024);
        assert_eq!(bar("0").unwrap().mover_payload_resident_bar, Some(0));
        assert_eq!(bar("8MiB").unwrap().mover_payload_resident_bar, Some(max));
        for above in [(max + 1).to_string(), "9MiB".to_string()] {
            let err = bar(&above).unwrap_err().to_string();
            assert!(
                err.contains("--mover-payload-resident-bar must be a size from 0 through")
                    && err.contains(&above),
                "`{above}`: {err}"
            );
        }
        let without = parse_args_from(["input.map".to_string()].into_iter()).unwrap();
        assert_eq!(without.mover_payload_resident_bar, None);
    }

    #[test]
    fn value_flag_rejects_a_following_option_as_its_value() {
        // A value-taking flag whose next token looks like another option is a
        // missing-value error, not a silent capture — the engine's own parser
        // rejects this shape (`path_flag_value` in
        // `crates/postretro/src/startup/session.rs`). `--baked-root` and every
        // sibling value-taking flag must agree.
        let err = parse_args_from(
            [
                "input.map".to_string(),
                "--baked-root".to_string(),
                "--release".to_string(),
                "-o".to_string(),
                "out.prl".to_string(),
            ]
            .into_iter(),
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("--baked-root") && err.contains("--release"),
            "error should name the flag and the offending token, got: {err}"
        );

        // A sibling path flag: `-o` must not swallow the following option.
        assert!(
            parse_args_from(
                [
                    "input.map".to_string(),
                    "-o".to_string(),
                    "--no-cache".to_string(),
                ]
                .into_iter(),
            )
            .is_err()
        );

        // A sibling non-path value flag behaves identically.
        assert!(
            parse_args_from(
                [
                    "input.map".to_string(),
                    "--cache-dir".to_string(),
                    "--release".to_string(),
                ]
                .into_iter(),
            )
            .is_err()
        );
        assert!(
            parse_args_from(
                [
                    "input.map".to_string(),
                    "--jobs".to_string(),
                    "--verbose".to_string(),
                ]
                .into_iter(),
            )
            .is_err()
        );
    }

    #[test]
    fn value_flag_accepts_real_values_including_single_dash_and_dashed_paths() {
        // A real path that merely contains dashes — or is relative — must still
        // be accepted; only a leading `--` marks a token as an option.
        let parsed = parse_args_from(
            [
                "input.map".to_string(),
                "--baked-root".to_string(),
                "/project/my-baked-dir".to_string(),
                "-o".to_string(),
                "out-01.prl".to_string(),
            ]
            .into_iter(),
        )
        .unwrap();
        assert_eq!(
            parsed.baked_root,
            Some(PathBuf::from("/project/my-baked-dir"))
        );
        assert_eq!(parsed.output, PathBuf::from("out-01.prl"));

        // A single-dash-leading value (e.g. a negative AABB coordinate) is not
        // an option and is still consumed by its flag.
        let parsed = parse_args_from(
            [
                "input.map".to_string(),
                "--sh-protect-aabb".to_string(),
                "-1,-2,-3,4,5,6".to_string(),
            ]
            .into_iter(),
        )
        .unwrap();
        assert_eq!(
            parsed.sh_protect_aabbs,
            vec![[-1.0, -2.0, -3.0, 4.0, 5.0, 6.0]]
        );
    }

    #[test]
    fn parse_args_basic() {
        let args = vec!["input.map".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.input, PathBuf::from("input.map"));
        assert_eq!(parsed.output, PathBuf::from("input.prl"));
        assert!(!parsed.verbose);
        assert_eq!(parsed.format, MapFormat::IdTech2);
        assert_eq!(parsed.probe_spacing, sh_bake::DEFAULT_PROBE_SPACING);
        assert_eq!(parsed.voxel_size, sdf_bake::DEFAULT_VOXEL_SIZE_METERS);
        assert_eq!(
            parsed.delta_section_config.max_payload_bytes,
            delta_sections::DEFAULT_MAX_PAYLOAD_BYTES
        );
        assert_eq!(parsed.working_set_max_bytes, working_set::DEFAULT_MAX_BYTES);
        assert_eq!(parsed.jobs, default_jobs());
        assert_eq!(parsed.tui, TuiPreference::Auto);
    }

    #[test]
    fn default_jobs_leaves_headroom() {
        assert_eq!(default_jobs_for(0), 1);
        assert_eq!(default_jobs_for(1), 1);
        assert_eq!(default_jobs_for(2), 1);
        assert_eq!(default_jobs_for(8), 7);
        assert_eq!(default_jobs_for(9), 7);
        assert_eq!(default_jobs_for(16), 14);
    }

    #[test]
    fn parse_args_jobs_accepts_both_spellings_and_rejects_invalid_values() {
        let parsed =
            parse_args_from(["input.map", "-j", "3"].into_iter().map(str::to_owned)).unwrap();
        assert_eq!(parsed.jobs, 3);

        let parsed =
            parse_args_from(["input.map", "--jobs", "5"].into_iter().map(str::to_owned)).unwrap();
        assert_eq!(parsed.jobs, 5);

        for value in ["0", "-1", "many"] {
            assert!(
                parse_args_from(
                    ["input.map", "--jobs", value]
                        .into_iter()
                        .map(str::to_owned)
                )
                .is_err()
            );
        }
        assert!(parse_args_from(["input.map", "--jobs"].into_iter().map(str::to_owned)).is_err());
    }

    #[test]
    fn parse_args_tui_preferences_are_mutually_exclusive() {
        let forced =
            parse_args_from(["input.map", "--tui"].into_iter().map(str::to_owned)).unwrap();
        assert_eq!(forced.tui, TuiPreference::Force);

        let disabled =
            parse_args_from(["input.map", "--no-tui"].into_iter().map(str::to_owned)).unwrap();
        assert_eq!(disabled.tui, TuiPreference::Disable);

        for flags in [["--tui", "--no-tui"], ["--no-tui", "--tui"]] {
            assert!(
                parse_args_from(
                    ["input.map", flags[0], flags[1]]
                        .into_iter()
                        .map(str::to_owned)
                )
                .is_err()
            );
        }
    }

    #[test]
    fn reporter_selection_uses_all_three_terminal_streams() {
        let terminals = TerminalStreams {
            stdin: true,
            stdout: true,
            stderr: true,
        };
        assert_eq!(
            select_reporter_mode(TuiPreference::Auto, terminals).unwrap(),
            ReporterMode::Tui
        );
        assert_eq!(
            select_reporter_mode(TuiPreference::Disable, terminals).unwrap(),
            ReporterMode::Plain
        );

        for streams in [
            TerminalStreams {
                stdin: false,
                ..terminals
            },
            TerminalStreams {
                stdout: false,
                ..terminals
            },
            TerminalStreams {
                stderr: false,
                ..terminals
            },
        ] {
            assert_eq!(
                select_reporter_mode(TuiPreference::Auto, streams).unwrap(),
                ReporterMode::Plain
            );
            assert_eq!(
                select_reporter_mode(TuiPreference::Disable, streams).unwrap(),
                ReporterMode::Plain
            );
            assert!(select_reporter_mode(TuiPreference::Force, streams).is_err());
        }
    }

    #[test]
    fn help_lists_jobs_and_tui_flags() {
        let help = help_text();
        assert!(help.contains("-j, --jobs <N>"));
        assert!(help.contains("--tui"));
        assert!(help.contains("--no-tui"));
        assert!(help.contains("--sh-delta-max-size <SIZE>"));
        assert!(help.contains("--mover-payload-max-size <SIZE>"));
        let line = help
            .lines()
            .find(|line| line.contains("--mover-payload-max-size <SIZE>"))
            .expect("the payload cap's help line");
        assert!(line.contains("(default: 256 MiB)"), "{line}");
    }

    // The modder docs list the flag, its default and its error.
    #[test]
    fn level_design_docs_list_the_mover_payload_cap() {
        let docs = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/level_design.md"),
        )
        .expect("read docs/level_design.md");
        assert!(docs.contains("| `--mover-payload-max-size <SIZE>` | `256MiB` |"));
        assert!(docs.contains("past --mover-payload-max-size"));
    }

    #[test]
    fn parse_args_mover_payload_max_size_defaults_to_256_mib() {
        let parsed = parse_args_from(["input.map"].into_iter().map(str::to_owned)).unwrap();
        assert_eq!(parsed.mover_payload_max_bytes, 256 * 1024 * 1024);
    }

    #[test]
    fn parse_args_mover_payload_max_size_accepts_the_cache_size_syntax() {
        for (raw, bytes) in [
            ("1.5GiB", 1536 * 1024 * 1024),
            ("512MiB", 512 * 1024 * 1024),
            ("4096", 4096),
            ("0", 0),
        ] {
            let parsed = parse_args_from(
                ["input.map", "--mover-payload-max-size", raw]
                    .into_iter()
                    .map(str::to_owned),
            )
            .unwrap();
            assert_eq!(parsed.mover_payload_max_bytes, bytes, "{raw}");
        }
    }

    // A value past `u64`, a malformed size and a missing value refuse,
    // naming the flag (C1).
    #[test]
    fn parse_args_mover_payload_max_size_rejects_past_u64_and_malformed_sizes() {
        for raw in ["18446744073709551616", "20000000000TiB", "12XB", "MiB", ""] {
            let error = parse_args_from(
                ["input.map", "--mover-payload-max-size", raw]
                    .into_iter()
                    .map(str::to_owned),
            )
            .expect_err(raw)
            .to_string();
            assert!(error.contains("--mover-payload-max-size"), "{raw}: {error}");
        }
        assert!(
            parse_args_from(
                ["input.map", "--mover-payload-max-size"]
                    .into_iter()
                    .map(str::to_owned),
            )
            .is_err()
        );
    }

    #[test]
    fn parse_args_voxel_size() {
        let args = vec![
            "input.map".to_string(),
            "--sdf-voxel-size".to_string(),
            "0.25".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.voxel_size, 0.25);
    }

    #[test]
    fn parse_args_voxel_size_rejects_non_positive() {
        let args = vec![
            "input.map".to_string(),
            "--sdf-voxel-size".to_string(),
            "0".to_string(),
        ];
        assert!(parse_args_from(args.into_iter()).is_err());

        let args = vec![
            "input.map".to_string(),
            "--sdf-voxel-size".to_string(),
            "-1".to_string(),
        ];
        assert!(parse_args_from(args.into_iter()).is_err());
    }

    #[test]
    fn parse_args_voxel_size_rejects_non_finite() {
        let args = vec![
            "input.map".to_string(),
            "--sdf-voxel-size".to_string(),
            "nan".to_string(),
        ];
        assert!(parse_args_from(args.into_iter()).is_err());
    }

    #[test]
    fn parse_args_voxel_size_requires_value() {
        let args = vec!["input.map".to_string(), "--sdf-voxel-size".to_string()];
        assert!(parse_args_from(args.into_iter()).is_err());
    }

    #[test]
    fn parse_args_verbose_flag() {
        let args = vec!["input.map".to_string(), "-v".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(parsed.verbose);

        let args = vec!["input.map".to_string(), "--verbose".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(parsed.verbose);
    }

    #[test]
    fn parse_args_uncompressed_irradiance_flag() {
        let args = vec!["input.map".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(
            !parsed.uncompressed_irradiance,
            "irradiance should default to compressed (BC6H)"
        );

        let args = vec![
            "input.map".to_string(),
            "--uncompressed-irradiance".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(
            parsed.uncompressed_irradiance,
            "--uncompressed-irradiance should set the flag"
        );
    }

    #[test]
    fn parse_args_direction_texel_scale_defaults_and_rejects_invalid_values() {
        let default = parse_args_from(vec!["input.map".to_string()].into_iter()).unwrap();
        assert_eq!(
            default.direction_texel_scale,
            lightmap_bake::DIRECTION_TEXEL_SCALE
        );

        let unit_scale = parse_args_from(
            vec![
                "input.map".to_string(),
                "--direction-texel-scale".to_string(),
                "1".to_string(),
            ]
            .into_iter(),
        )
        .unwrap();
        assert_eq!(unit_scale.direction_texel_scale, 1);

        for invalid in ["0", "3", "128"] {
            let result = parse_args_from(
                vec![
                    "input.map".to_string(),
                    "--direction-texel-scale".to_string(),
                    invalid.to_string(),
                ]
                .into_iter(),
            );
            assert!(
                result.is_err(),
                "{invalid} must not produce zero or partial direction dimensions"
            );
        }
    }

    #[test]
    fn parse_args_probe_spacing() {
        let args = vec![
            "input.map".to_string(),
            "--sh-probe-spacing".to_string(),
            "0.5".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.probe_spacing, 0.5);
    }

    #[test]
    fn parse_args_probe_spacing_rejects_non_positive() {
        let args = vec![
            "input.map".to_string(),
            "--sh-probe-spacing".to_string(),
            "0".to_string(),
        ];
        assert!(parse_args_from(args.into_iter()).is_err());

        let args = vec![
            "input.map".to_string(),
            "--sh-probe-spacing".to_string(),
            "-1".to_string(),
        ];
        assert!(parse_args_from(args.into_iter()).is_err());
    }

    #[test]
    fn parse_args_probe_spacing_requires_value() {
        let args = vec!["input.map".to_string(), "--sh-probe-spacing".to_string()];
        assert!(parse_args_from(args.into_iter()).is_err());
    }

    #[test]
    fn parse_args_with_output() {
        let args = vec![
            "input.map".to_string(),
            "-o".to_string(),
            "out.prl".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.output, PathBuf::from("out.prl"));
    }

    // resolve_lightmap_density precedence: CLI > KVP > default. The CLI flag's
    // own validation lives in `parse_args_from`; the KVP's lives in
    // `parse_map_file`. This resolver only composes the two precedences.

    #[test]
    fn resolve_lightmap_density_uses_default_when_neither_set() {
        let d = resolve_lightmap_density(None, None);
        assert_eq!(d, lightmap_bake::DEFAULT_TEXEL_DENSITY_METERS);
    }

    #[test]
    fn resolve_lightmap_density_uses_kvp_when_cli_absent() {
        let d = resolve_lightmap_density(None, Some(0.02));
        assert_eq!(d, 0.02);
    }

    #[test]
    fn resolve_lightmap_density_cli_overrides_kvp() {
        let d = resolve_lightmap_density(Some(0.01), Some(0.02));
        assert_eq!(
            d, 0.01,
            "CLI --lightmap-density must override the worldspawn `_lightmap_density` KVP"
        );
    }

    #[test]
    fn resolve_lightmap_density_cli_overrides_default() {
        let d = resolve_lightmap_density(Some(0.08), None);
        assert_eq!(d, 0.08);
    }

    #[test]
    fn sh_density_fidelity_uses_cli_then_map_then_default() {
        assert_eq!(
            resolve_sh_density_fidelity(None, None),
            sh_density::DEFAULT_SH_DENSITY_FIDELITY
        );
        assert_eq!(resolve_sh_density_fidelity(None, Some(0.5)), 0.5);
        assert_eq!(resolve_sh_density_fidelity(Some(2.0), Some(0.5)), 2.0);
    }

    #[test]
    fn parse_args_sh_density_fidelity_requires_positive_finite_multiplier() {
        let parsed = parse_args_from(
            ["input.map", "--sh-density-fidelity", "0.5"]
                .into_iter()
                .map(str::to_owned),
        )
        .unwrap();
        assert_eq!(parsed.sh_density_fidelity, Some(0.5));
        for invalid in ["0", "-1", "nan", "not-a-number"] {
            assert!(
                parse_args_from(
                    ["input.map", "--sh-density-fidelity", invalid]
                        .into_iter()
                        .map(str::to_owned),
                )
                .is_err(),
                "{invalid} must be rejected by the CLI"
            );
        }
    }

    #[test]
    fn parse_args_lightmap_density_unset_is_none() {
        // Without --lightmap-density on the command line, Args carries None so
        // the resolver can fall through to the KVP / default.
        let args = vec!["input.map".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.lightmap_density, None);
    }

    #[test]
    fn parse_args_lightmap_density_set_is_some() {
        let args = vec![
            "input.map".to_string(),
            "--lightmap-density".to_string(),
            "0.03".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.lightmap_density, Some(0.03));
    }

    #[test]
    fn parser_marks_every_quality_flag_as_explicitly_supplied() {
        let cases: &[&[&str]] = &[
            &["--sh-probe-spacing", "0.5"],
            &["--lightmap-density", "0.03"],
            &["--sh-density-fidelity", "0.5"],
            &["--soft-shadow-samples", "8"],
            &["--sdf-voxel-size", "0.25"],
            &["--direction-texel-scale", "4"],
            &["--release"],
            &["--no-cache"],
            &["--bake-fidelity", "high"],
        ];

        for quality_args in cases {
            let parsed = parse_args_from(
                std::iter::once("input.map".to_owned())
                    .chain(quality_args.iter().map(|argument| (*argument).to_owned())),
            )
            .unwrap();
            assert!(
                parsed.quality_flag_supplied,
                "{quality_args:?} must suppress the pre-bake screen"
            );
        }
    }

    fn parse(args: &[&str]) -> anyhow::Result<Args> {
        parse_args_from(
            std::iter::once("input.map")
                .chain(args.iter().copied())
                .map(str::to_owned),
        )
    }

    // `--release` beside `--bake-fidelity`, either value and either
    // order, fails at parse, before any stage, naming both flags.
    #[test]
    fn release_beside_bake_fidelity_is_a_usage_error_naming_both_flags() {
        use bake_fidelity::{BakeFidelity, BakeMode};
        for value in ["low", "high"] {
            for args in [
                ["--release", "--bake-fidelity", value],
                ["--bake-fidelity", value, "--release"],
            ] {
                let error = parse(&args).expect_err("a usage error").to_string();
                assert!(
                    error.contains("--release") && error.contains("--bake-fidelity"),
                    "{args:?}: {error}"
                );
            }
        }
        assert_eq!(
            parse(&["--release"]).unwrap().bake_mode(),
            BakeMode::Release
        );
        assert_eq!(
            parse(&["--release", "--no-cache"]).unwrap().bake_mode(),
            BakeMode::Release
        );
        for (args, fidelity) in [
            (&["--bake-fidelity", "low"][..], BakeFidelity::Low),
            (&["--bake-fidelity", "high"][..], BakeFidelity::High),
            (
                &["--no-cache", "--bake-fidelity", "high"][..],
                BakeFidelity::High,
            ),
        ] {
            assert_eq!(
                parse(args).unwrap().bake_mode(),
                BakeMode::Interactive(fidelity),
                "{args:?}"
            );
        }
        for invalid in [&["--bake-fidelity", "medium"][..], &["--bake-fidelity"][..]] {
            assert!(parse(invalid).is_err(), "{invalid:?}");
        }
        assert!(help_text().contains("--bake-fidelity <low|high>"));
    }

    // With no fidelity named, an interactive build bakes low, whether
    // or not its cache is read: `--no-cache` alone, a cache directory, or
    // none named. The mode reads the flags, never the cache handle, so a
    // cache directory that cannot be created (`construct_stage_cache`
    // returns `None`, as for `--release`) still bakes low.
    #[test]
    fn an_interactive_build_with_no_fidelity_named_bakes_low_whatever_its_cache() {
        use bake_fidelity::{BakeFidelity, BakeMode};
        for args in [
            &[][..],
            &["--no-cache"][..],
            &["--cache-dir", "/nonexistent/prl-cache"][..],
        ] {
            let parsed = parse(args).unwrap();
            assert_eq!(
                parsed.bake_mode(),
                BakeMode::Interactive(BakeFidelity::Low),
                "{args:?}"
            );
            assert!(!parsed.release, "{args:?}");
        }
    }

    #[test]
    fn only_tui_without_quality_flags_runs_the_configuration_screen() {
        let default_args = parse_args_from(["input.map"].into_iter().map(str::to_owned)).unwrap();
        assert!(should_run_config_screen(ReporterMode::Tui, &default_args));
        assert!(!should_run_config_screen(
            ReporterMode::Plain,
            &default_args
        ));

        let quality_args =
            parse_args_from(["input.map", "--release"].into_iter().map(str::to_owned)).unwrap();
        assert!(!should_run_config_screen(ReporterMode::Tui, &quality_args));

        let non_quality_args = parse_args_from(
            ["input.map", "--cache-dir", "cache"]
                .into_iter()
                .map(str::to_owned),
        )
        .unwrap();
        assert!(should_run_config_screen(
            ReporterMode::Tui,
            &non_quality_args
        ));
    }

    #[test]
    fn parse_args_pvs_flag_rejected() {
        let args = vec!["input.map".to_string(), "--pvs".to_string()];
        assert!(
            parse_args_from(args.into_iter()).is_err(),
            "--pvs is retired and must be rejected"
        );
    }

    #[test]
    fn parse_args_rejects_unknown_flags() {
        let args = vec!["input.map".to_string(), "--bsp".to_string()];
        let result = parse_args_from(args.into_iter());
        assert!(result.is_err());
    }

    #[test]
    fn parse_args_format_idtech2() {
        let args = vec![
            "input.map".to_string(),
            "--format".to_string(),
            "idtech2".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.format, MapFormat::IdTech2);
    }

    #[test]
    fn parse_args_format_idtech3() {
        let args = vec![
            "input.map".to_string(),
            "--format".to_string(),
            "idtech3".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.format, MapFormat::IdTech3);
    }

    #[test]
    fn parse_args_format_rejects_unknown() {
        let args = vec![
            "input.map".to_string(),
            "--format".to_string(),
            "bogus".to_string(),
        ];
        let result = parse_args_from(args.into_iter());
        assert!(result.is_err());
        let msg = result.unwrap_err().to_string();
        assert!(msg.contains("unknown map format"), "got: {msg}");
    }

    #[test]
    fn parse_args_format_requires_value() {
        let args = vec!["input.map".to_string(), "--format".to_string()];
        let result = parse_args_from(args.into_iter());
        assert!(result.is_err());
    }

    #[test]
    fn parse_args_sh_analyze_defaults_off() {
        let parsed = parse_args_from(vec!["input.map".to_string()].into_iter()).unwrap();
        assert!(!parsed.sh_analyze);
        assert!(parsed.sh_analyze_out.is_none());
        assert!(parsed.sh_protect_aabbs.is_empty());
        assert!(parsed.sh_density_force_level.is_none());
        assert!(parsed.sh_density_force_scale.is_none());
    }

    #[test]
    fn parse_args_sh_density_force_level_accepts_only_the_three_stored_levels() {
        use postretro_level_format::sh_reconstruct::Level;

        for (value, expected) in [("0", Level::L0), ("1", Level::L1), ("2", Level::L2)] {
            let parsed = parse_args_from(
                [
                    "input.map".to_owned(),
                    "--sh-density-force-level".to_owned(),
                    value.to_owned(),
                ]
                .into_iter(),
            )
            .unwrap();
            assert_eq!(parsed.sh_density_force_level, Some(expected));
        }
        for value in ["3", "-1", "coarse"] {
            assert!(
                parse_args_from(
                    [
                        "input.map".to_owned(),
                        "--sh-density-force-level".to_owned(),
                        value.to_owned()
                    ]
                    .into_iter(),
                )
                .is_err()
            );
        }
    }

    #[test]
    fn parse_args_sh_density_force_scale_accepts_only_zero_through_three() {
        for value in 0..=3u8 {
            let parsed = parse_args_from(
                [
                    "input.map".to_owned(),
                    "--sh-density-force-scale".to_owned(),
                    value.to_string(),
                ]
                .into_iter(),
            )
            .unwrap();
            assert_eq!(parsed.sh_density_force_scale, Some(value));
        }
        for value in ["4", "-1", "coarse"] {
            assert!(
                parse_args_from(
                    [
                        "input.map".to_owned(),
                        "--sh-density-force-scale".to_owned(),
                        value.to_owned(),
                    ]
                    .into_iter(),
                )
                .is_err()
            );
        }
    }

    #[test]
    fn sh_density_force_scale_has_no_mapper_or_player_surface() {
        let fgd = include_str!("../../../sdk/TrenchBroom/postretro.fgd");
        let player_options = include_str!("../../../context/lib/player_options.md");
        for spelling in ["sh_density_force_scale", "sh-density-force-scale"] {
            assert!(!fgd.contains(spelling));
            assert!(!player_options.contains(spelling));
        }
    }

    #[test]
    fn parse_args_rejects_retired_sh_coarsen_flag() {
        let error =
            parse_args_from(vec!["input.map".to_string(), "--sh-coarsen".to_string()].into_iter())
                .expect_err("the pre-release flag has no compatibility shim");
        assert!(
            error
                .to_string()
                .contains("unexpected argument: --sh-coarsen")
        );
    }

    #[test]
    fn parse_args_sh_analyze_flags() {
        let args = vec![
            "input.map".to_string(),
            "--sh-analyze".to_string(),
            "--sh-analyze-out".to_string(),
            "/tmp/out.json".to_string(),
            "--sh-protect-aabb".to_string(),
            "-1,-2,-3,4,5,6".to_string(),
            "--sh-protect-aabb".to_string(),
            "10,10,10,20,20,20".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(parsed.sh_analyze);
        assert_eq!(parsed.sh_analyze_out, Some(PathBuf::from("/tmp/out.json")));
        assert_eq!(parsed.sh_protect_aabbs.len(), 2);
        assert_eq!(
            parsed.sh_protect_aabbs[0],
            [-1.0, -2.0, -3.0, 4.0, 5.0, 6.0]
        );
        assert_eq!(
            parsed.sh_protect_aabbs[1],
            [10.0, 10.0, 10.0, 20.0, 20.0, 20.0]
        );
    }

    #[test]
    fn parse_protect_aabb_rejects_bad_field_count() {
        assert!(parse_protect_aabb("1,2,3").is_err());
        assert!(parse_protect_aabb("1,2,3,4,5,6,7").is_err());
    }

    #[test]
    fn parse_protect_aabb_rejects_inverted_bounds() {
        // max.x < min.x.
        let err = parse_protect_aabb("5,0,0,1,10,10").unwrap_err();
        assert!(err.to_string().contains("must be >="), "got: {err}");
    }

    #[test]
    fn parse_protect_aabb_rejects_non_number() {
        assert!(parse_protect_aabb("1,2,x,4,5,6").is_err());
    }

    #[test]
    fn parse_args_no_cache_flag() {
        let args = vec!["input.map".to_string(), "--no-cache".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(parsed.no_cache);
    }

    #[test]
    fn parse_args_cache_dir_flag() {
        let args = vec![
            "input.map".to_string(),
            "--cache-dir".to_string(),
            "/tmp/my-cache".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.cache_dir, Some(PathBuf::from("/tmp/my-cache")));
    }

    #[test]
    fn parse_args_cache_dir_requires_value() {
        let args = vec!["input.map".to_string(), "--cache-dir".to_string()];
        assert!(parse_args_from(args.into_iter()).is_err());
    }

    #[test]
    fn parse_args_no_cache_defaults() {
        let args = vec!["input.map".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(!parsed.no_cache);
        assert!(parsed.cache_dir.is_none());
    }

    #[test]
    fn parse_args_cache_max_size_default_is_two_gib() {
        let args = vec!["input.map".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.cache_max_bytes, cache::DEFAULT_MAX_BYTES);
        assert_eq!(parsed.cache_max_bytes, 2 * 1024 * 1024 * 1024);
    }

    #[test]
    fn parse_args_cache_max_size_accepts_units() {
        let args = vec![
            "input.map".to_string(),
            "--cache-max-size".to_string(),
            "512MiB".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.cache_max_bytes, 512 * 1024 * 1024);
    }

    #[test]
    fn parse_args_cache_max_size_requires_value() {
        let args = vec!["input.map".to_string(), "--cache-max-size".to_string()];
        assert!(parse_args_from(args.into_iter()).is_err());
    }

    #[test]
    fn parse_args_sh_delta_max_size_defaults_to_unconditional_256_mib_cap() {
        let parsed = parse_args_from(["input.map"].into_iter().map(str::to_owned)).unwrap();

        assert_eq!(
            parsed.delta_section_config.max_payload_bytes,
            256 * 1024 * 1024
        );
    }

    #[test]
    fn parse_args_sh_delta_max_size_accepts_existing_size_syntax() {
        let parsed = parse_args_from(
            ["input.map", "--sh-delta-max-size", "1.5GiB"]
                .into_iter()
                .map(str::to_owned),
        )
        .unwrap();

        assert_eq!(
            parsed.delta_section_config.max_payload_bytes,
            1536 * 1024 * 1024
        );
    }

    #[test]
    fn parse_args_sh_delta_max_size_requires_a_valid_value() {
        assert!(
            parse_args_from(
                ["input.map", "--sh-delta-max-size"]
                    .into_iter()
                    .map(str::to_owned),
            )
            .is_err()
        );
        assert!(
            parse_args_from(
                ["input.map", "--sh-delta-max-size", "12XB"]
                    .into_iter()
                    .map(str::to_owned),
            )
            .is_err()
        );
    }

    #[test]
    fn parse_args_release_flag() {
        let args = vec!["input.map".to_string(), "--release".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(parsed.release);
    }

    #[test]
    fn parse_args_release_defaults_unset() {
        let args = vec!["input.map".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(!parsed.release);
    }

    /// `--release` routes the stage cache to `None` exactly like `--no-cache`,
    /// selecting the exact ship path. The cache-selection predicate is
    /// `args.release || args.no_cache`; assert release alone satisfies it.
    #[test]
    fn parse_args_release_implies_no_cache_selection() {
        let args = vec!["input.map".to_string(), "--release".to_string()];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        // `--release` need not set `no_cache` itself; the cache predicate keys on
        // either flag, so the observable (cache bypassed) holds.
        assert!(
            parsed.release || parsed.no_cache,
            "release must bypass the stage cache like no-cache"
        );
    }

    #[test]
    fn final_build_mode_selects_exact_or_warm_stage_cache_path() {
        let mut args = parse_args_from(["input.map"].into_iter().map(str::to_owned)).unwrap();

        args.release = true;
        args.no_cache = true;
        assert!(
            !stage_cache_is_enabled(&args),
            "production must derive stage_cache == None for the exact path"
        );

        args.release = false;
        args.no_cache = false;
        assert!(
            stage_cache_is_enabled(&args),
            "rapid iteration must derive a warm Some(stage_cache) path"
        );
    }

    #[test]
    fn exact_build_cache_report_seam_is_silent() {
        use log::Level;
        use postretro_test_log_capture::LogCapture;

        let capture = LogCapture::start();
        run_with_failure_cache_report(None, 0, |_| Ok(())).unwrap();
        capture.assert_not_logged(Level::Warn, "[cache] spared set");
    }

    #[test]
    fn failed_build_cache_report_seam_retains_over_budget_warning() {
        use log::Level;
        use postretro_test_log_capture::LogCapture;

        let dir = unique_temp_dir("failed-cache-report");
        let cache = cache::StageCache::new(&dir).expect("create failed-build cache");
        cache.put(&cache::CacheKey::new("test", 1, b"failure"), b"payload");
        let capture = LogCapture::start();

        let result: anyhow::Result<()> =
            run_with_failure_cache_report(Some(cache), 0, |_| anyhow::bail!("expected failure"));

        assert!(result.is_err());
        capture.assert_logged_once(Level::Warn, "[cache] spared set");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `--release` and `--no-cache` together parse without error (identical
    /// effect, no conflict).
    #[test]
    fn parse_args_release_and_no_cache_coexist() {
        let args = vec![
            "input.map".to_string(),
            "--release".to_string(),
            "--no-cache".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert!(parsed.release);
        assert!(parsed.no_cache);
    }

    #[test]
    fn parse_args_soft_shadow_samples() {
        // At-floor value is accepted.
        let floor = lightmap_bake::SOFT_PROBE_SAMPLES;
        let args = vec![
            "input.map".to_string(),
            "--soft-shadow-samples".to_string(),
            floor.to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.soft_shadow_samples, floor);

        // Above-floor value is accepted.
        let args = vec![
            "input.map".to_string(),
            "--soft-shadow-samples".to_string(),
            "16".to_string(),
        ];
        let parsed = parse_args_from(args.into_iter()).unwrap();
        assert_eq!(parsed.soft_shadow_samples, 16);

        // Below-floor values (1–3) are rejected.
        for below in 1..floor {
            let args = vec![
                "input.map".to_string(),
                "--soft-shadow-samples".to_string(),
                below.to_string(),
            ];
            assert!(
                parse_args_from(args.into_iter()).is_err(),
                "--soft-shadow-samples {below} should be rejected (below probe floor {floor})"
            );
        }
    }

    // With no flag the bake is floored; the switch reaches the lightmap
    // config and `--help` lists it.
    #[test]
    fn penumbra_floor_is_on_by_default_and_the_switch_disables_it() {
        let default = parse_args_from(["input.map"].into_iter().map(str::to_owned)).unwrap();
        assert!(default.penumbra_floor);
        assert!(lightmap_config(&default, None).penumbra_floor);

        let disabled = parse_args_from(
            ["input.map", "--no-penumbra-floor"]
                .into_iter()
                .map(str::to_owned),
        )
        .unwrap();
        assert!(!disabled.penumbra_floor);
        assert!(!lightmap_config(&disabled, None).penumbra_floor);

        assert!(help_text().contains("--no-penumbra-floor"));
    }

    // Off by default, and `--release` does not imply it: the body choice is
    // its own flag.
    #[test]
    fn whole_load_sh_is_off_by_default_and_only_the_flag_sets_it() {
        let parse =
            |args: &[&str]| parse_args_from(args.iter().map(|arg| (*arg).to_owned())).unwrap();
        assert!(!parse(&["input.map"]).whole_load_sh);
        assert!(!parse(&["input.map", "--release"]).whole_load_sh);
        assert!(parse(&["input.map", "--whole-load-sh"]).whole_load_sh);
        let release = parse(&["input.map", "--release", "--whole-load-sh"]);
        assert!(release.whole_load_sh && release.release);
    }

    // The glossy gate stays off unless named; no other flag implies it.
    #[test]
    fn glossy_reflections_is_off_by_default_and_only_the_flag_sets_it() {
        let parse =
            |args: &[&str]| parse_args_from(args.iter().map(|arg| (*arg).to_owned())).unwrap();
        assert!(!parse(&["input.map"]).glossy_reflections);
        assert!(!parse(&["input.map", "--release"]).glossy_reflections);
        assert!(parse(&["input.map", "--glossy-reflections"]).glossy_reflections);
        assert!(help_text().contains("--glossy-reflections"));
    }

    #[test]
    fn data_script_absent_kvp_emits_no_section() {
        let result = compile_worldspawn_data_script(
            Path::new("/dev/null/fake.map"),
            None,
            &[],
            &buried_lights::BuriedLights::none(),
            Vec::new(),
        )
        .expect("None KVP must succeed");
        assert!(
            result.is_none(),
            "absent data_script KVP must not emit a DataScript section"
        );
    }

    #[test]
    fn data_script_sidecar_supports_light_membership_flags() {
        // Regression: a stale sibling `scripts-build` previously accepted the
        // old CLI but rejected the paired manifest arguments that prl-build
        // now always supplies for a data script.
        let compiler =
            find_scripts_build().expect("scripts-build must resolve for data-script tests");
        let output = std::process::Command::new(&compiler)
            .arg("--help")
            .output()
            .expect("run resolved scripts-build");
        assert!(
            output.status.success(),
            "resolved scripts-build should print help: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let help = String::from_utf8_lossy(&output.stderr);
        assert!(
            help.contains("--light-table"),
            "resolved scripts-build must support --light-table: {help}"
        );
        assert!(
            help.contains("--manifest-out"),
            "resolved scripts-build must support --manifest-out: {help}"
        );
        assert!(
            help.contains("--mod-root"),
            "resolved scripts-build must support runtime-parity Luau module resolution: {help}"
        );
    }

    #[test]
    fn data_script_missing_file_is_hard_error() {
        let tmp_dir = std::env::temp_dir().join("postretro_data_script_missing");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let map_path = tmp_dir.join("test.map");
        let _ = std::fs::write(&map_path, "");
        let result = compile_worldspawn_data_script(
            &map_path,
            Some("does-not-exist.ts"),
            &[],
            &buried_lights::BuriedLights::none(),
            Vec::new(),
        );
        assert!(
            result.is_err(),
            "missing data_script file must be a compile error"
        );
        let msg = result.unwrap_err().to_string();
        assert!(
            msg.contains("does not exist"),
            "error should mention the missing file, got: {msg}"
        );
    }

    #[test]
    fn data_script_luau_passes_through() {
        let tmp_dir = unique_temp_dir("data-script-luau");
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let map_path = tmp_dir.join("test.map");
        std::fs::write(&map_path, "").unwrap();
        let luau_path = tmp_dir.join("level-data.luau");
        let luau_source = "function setupLevel(_)\n  return { reactions = { defineReaction(\"noop\", { primitive = \"noop\" }) } }\nend\n";
        std::fs::write(&luau_path, luau_source).unwrap();

        let compiled = compile_worldspawn_data_script(
            &map_path,
            Some("level-data.luau"),
            &[],
            &buried_lights::BuriedLights::none(),
            Vec::new(),
        )
        .expect("luau data_script should compile")
        .expect("section must be emitted");

        assert_eq!(compiled.section.compiled_bytes, luau_source.as_bytes());
        assert!(
            compiled.section.source_path.ends_with("level-data.luau"),
            "source_path should reference the .luau file, got: {}",
            compiled.section.source_path
        );
        assert!(compiled.membership_manifest.lights.is_empty());
        std::fs::remove_dir_all(&tmp_dir).unwrap();
    }

    #[test]
    fn data_script_javascript_source_is_never_used_as_staged_output() {
        let tmp_dir = unique_temp_dir("data-script-js-source");
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let map_path = tmp_dir.join("test.map");
        std::fs::write(&map_path, "").unwrap();
        let source_path = tmp_dir.join("level-data.js");
        let source = "globalThis.setupLevel = function() { return { reactions: [] }; };\n";
        std::fs::write(&source_path, source).unwrap();

        let compiled = compile_worldspawn_data_script(
            &map_path,
            Some("level-data.js"),
            &[],
            &buried_lights::BuriedLights::none(),
            Vec::new(),
        )
        .expect("JavaScript data script should compile")
        .expect("section must be emitted");

        assert_eq!(
            std::fs::read_to_string(&source_path).expect("read authored source after compile"),
            source,
            "scripts-build output must never overwrite the authored .js input"
        );
        assert!(!compiled.section.compiled_bytes.is_empty());
        std::fs::remove_dir_all(&tmp_dir).unwrap();
    }

    #[test]
    fn fixture_keeps_script_and_kvp_animated_lights_distinct() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("level compiler lives two directories below the workspace")
            .to_path_buf();
        let map_path = workspace.join("content/dev/maps/script_light_membership_fixture.map");
        let mut map_data = parse::parse_map_file(&map_path, MapFormat::IdTech2)
            .expect("parse script-membership fixture");

        // Acceptance row 57: light 0 is a static point light with
        // `_start_inactive 1` and no `_animated` key or curve. With no script
        // step it gains no animated reservation and bakes lit, at its full
        // authored intensity, into the static namespace: point lights keep
        // their own rule, unlike an area light.
        assert_eq!(
            map_data.lights[0].light_type,
            crate::map_data::LightType::Point
        );
        assert!(!map_data.lights[0].is_animated);
        assert!(map_data.lights[0].animation.is_none());
        let unscripted = map_data.lights.clone();
        let static_lights = light_namespaces::StaticBakedLights::from_lights(&unscripted);
        assert!(
            static_lights
                .entries()
                .iter()
                .any(|entry| entry.source_index == 0
                    && entry.light.intensity == unscripted[0].intensity),
            "with no script step the `_start_inactive` point light bakes lit"
        );
        assert!(
            light_namespaces::AnimatedBakedLights::from_lights(&unscripted)
                .slot_for_source_lights(unscripted.len())[0]
                == postretro_level_format::sh_volume::ANIMATED_SLOT_NONE,
            "and gains no animated reservation"
        );

        let compiled = compile_worldspawn_data_script(
            &map_path,
            map_data.data_script.as_deref(),
            &map_data.lights,
            &buried_lights::BuriedLights::none(),
            script_light_membership::map_members_from_map(
                &map_data.kinematic_movers,
                &map_data.trigger_volumes,
                &map_data.map_entities,
            ),
        )
        .expect("compile fixture data script")
        .expect("fixture has data_script KVP");

        let inventory = script_light_membership::apply_manifest(
            &mut map_data.lights,
            &map_data.light_start_active_defaults,
            &compiled.membership_manifest,
        )
        .expect("apply fixture membership manifest");

        assert_eq!(map_data.light_start_active_defaults, [false, true, true]);
        assert_eq!(inventory.derived_static_indices, vec![0]);
        assert!(
            map_data.lights[0]
                .animation
                .as_ref()
                .expect("script target receives an animation placeholder")
                .start_active,
            "a levelLoad animation defaults to active, overriding the authored _start_inactive fallback"
        );
        assert_eq!(
            light_namespaces::StaticBakedLights::from_lights(&map_data.lights).len(),
            1,
            "the steady-light control must remain in the ordinary static namespace"
        );
        assert_eq!(
            light_namespaces::AnimatedBakedLights::from_lights(&map_data.lights).len(),
            2,
            "the KVP curve and script target must each reserve animated bake output"
        );
        assert!(!compiled.section.compiled_bytes.is_empty());
    }

    // Acceptance rows 55 and 56, build side (research.md O3, O15): two
    // `_start_inactive 1` area lights with no `_animated` key each take the
    // animated reservation. A `levelLoad` pulse on one starts it lit; the
    // other's only `levelLoad` step is a `sweep`, which the runtime refuses
    // on an area light, so it keeps its authored dark start.
    #[test]
    fn a_level_load_pulse_lights_a_start_inactive_area_light_and_a_sweep_does_not() {
        let tmp_dir = unique_temp_dir("area-start-state");
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let glass = |x: i32| {
            let (x0, x1) = (x - 32, x + 32);
            format!(
                "{{\n( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) wall/plain 0 0 0 1 1\n\
                 ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) wall/plain 0 0 0 1 1\n\
                 ( 0 96 0 ) ( 0 96 1 ) ( 1 96 0 ) wall/plain 0 0 0 1 1\n\
                 ( 0 160 0 ) ( 1 160 0 ) ( 0 160 1 ) wall/plain 0 0 0 1 1\n\
                 ( 0 0 120 ) ( 1 0 120 ) ( 0 1 120 ) neon/glow_panel 0 0 0 1 1\n\
                 ( 0 0 124 ) ( 0 1 124 ) ( 1 0 124 ) wall/plain 0 0 0 1 1\n}}\n"
            )
        };
        let area = |tag: &str, x: i32| {
            format!(
                "{{\n\"classname\" \"light_area\"\n\"_start_inactive\" \"1\"\n\
                 \"_tags\" \"{tag}\"\n{}}}\n",
                glass(x)
            )
        };
        let map = format!(
            "{{\n\"classname\" \"worldspawn\"\n\"data_script\" \"level.ts\"\n}}\n{}{}",
            area("lit_at_load", 128),
            area("swept", 384)
        );
        let map_path = tmp_dir.join("area-start-state.map");
        std::fs::write(&map_path, map).unwrap();
        std::fs::write(
            tmp_dir.join("level.ts"),
            r#"import { defineReaction, getMapEntities } from "postretro";
export function setupLevel(_ctx: unknown) {
  const lit = getMapEntities("light", { tag: "lit_at_load" });
  const swept = getMapEntities("light", { tag: "swept" });
  return { reactions: [defineReaction("levelLoad", { sequence: [
    ...lit.flatMap((p) => p.pulse({ min: 0.3, max: 1.0, periodMs: 900 })),
    ...swept.flatMap((p) => p.sweep({ values: [{ x: 0, y: -1, z: 0 }], periodMs: 900 })),
  ] })] };
}
"#,
        )
        .unwrap();

        let mut map_data =
            parse::parse_map_file(&map_path, MapFormat::IdTech2).expect("parse the area map");
        let types: Vec<_> = map_data.lights.iter().map(|l| l.light_type).collect();
        assert_eq!(types, [map_data::LightType::Area; 2]);
        assert_eq!(map_data.light_start_active_defaults, [false, false]);
        for light in &map_data.lights {
            let animation = light
                .animation
                .as_ref()
                .expect("`_start_inactive` reserves the animated bake");
            assert!(!animation.start_active, "authored dark");
        }

        let compiled = compile_worldspawn_data_script(
            &map_path,
            map_data.data_script.as_deref(),
            &map_data.lights,
            &buried_lights::BuriedLights::none(),
            Vec::new(),
        )
        .expect("compile the data script")
        .expect("the map has a data_script");
        let records: Vec<_> = compiled
            .membership_manifest
            .lights
            .iter()
            .map(|record| (record.index, record.start_active))
            .collect();
        assert_eq!(
            records,
            [(0, Some(true))],
            "the pulse starts light 0; the refused sweep records nothing"
        );
        script_light_membership::apply_manifest(
            &mut map_data.lights,
            &map_data.light_start_active_defaults,
            &compiled.membership_manifest,
        )
        .expect("apply the membership");
        let starts: Vec<bool> = map_data
            .lights
            .iter()
            .map(|light| light.animation.as_ref().unwrap().start_active)
            .collect();
        assert_eq!(
            starts,
            [true, false],
            "lit by its pulse; dark under its sweep"
        );
        assert_eq!(
            light_namespaces::AnimatedBakedLights::from_lights(&map_data.lights).len(),
            2,
            "both keep their animated reservation"
        );
        std::fs::remove_dir_all(&tmp_dir).unwrap();
    }

    #[test]
    fn output_dir_existing_parent_proceeds() {
        // Parent exists → nothing to create (the common case, zero prompts).
        let out = PathBuf::from("/some/existing/out.prl");
        assert_eq!(output_dir_to_create(&out, true), None);
    }

    #[test]
    fn output_dir_bare_filename_proceeds() {
        // No parent component → current directory, which always exists.
        let out = PathBuf::from("out.prl");
        assert_eq!(output_dir_to_create(&out, false), None);
    }

    #[test]
    fn output_dir_missing_parent_returns_dir() {
        // Missing parent → returns the directory that must be created.
        let out = PathBuf::from("/some/missing/out.prl");
        assert_eq!(
            output_dir_to_create(&out, false),
            Some(PathBuf::from("/some/missing"))
        );
    }

    #[test]
    fn dir_answer_yes_variants_create() {
        for yes in ["y", "yes", "Y", "YES", "  yes  ", "Yes\n"] {
            assert_eq!(
                parse_dir_answer(Some(yes)),
                DirAnswer::Create,
                "answer {yes:?} should map to Create"
            );
        }
    }

    #[test]
    fn dir_answer_bare_enter_is_default_create() {
        // `[Y/n]` means Enter == Yes. A bare newline (empty trimmed) creates.
        assert_eq!(parse_dir_answer(Some("\n")), DirAnswer::Create);
        assert_eq!(parse_dir_answer(Some("")), DirAnswer::Create);
    }

    #[test]
    fn dir_answer_no_variants_abort() {
        for no in ["n", "no", "N", "NO", "  no  ", "No\n"] {
            assert_eq!(
                parse_dir_answer(Some(no)),
                DirAnswer::Abort,
                "answer {no:?} should map to Abort"
            );
        }
    }

    #[test]
    fn dir_answer_eof_aborts() {
        // None models EOF (read_line returned 0 bytes) → abort, never hang/loop.
        assert_eq!(parse_dir_answer(None), DirAnswer::Abort);
    }

    #[test]
    fn dir_answer_garbage_reprompts() {
        for junk in ["maybe", "q", "1", "y e s"] {
            assert_eq!(
                parse_dir_answer(Some(junk)),
                DirAnswer::Reprompt,
                "answer {junk:?} should re-prompt rather than guess"
            );
        }
    }

    // The per-light lightmap-layer and SH base cache wiring is exercised by
    // the unit tests in `lightmap_layer.rs` and `surface_radiance` (round-trip
    // skip, light-edit locality, corruption recovery). These remaining tests cover the
    // CLI surface and the content-driven SDF gating predicate.

    use crate::map_data::{FalloffModel, LightType, MapLight};
    use glam::DVec3;

    fn baseline_point_light() -> MapLight {
        MapLight {
            origin: DVec3::new(0.5, 1.0, 0.5),
            carrier: String::new(),
            light_type: LightType::Point,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 5.0,
            light_size: 0.0,
            angular_diameter: 0.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            animation: None,
            bake_only: false,
            is_dynamic: false,
            casts_entity_shadows: false,
            is_animated: false,
            tags: vec![],
            shadow_type: crate::map_data::ShadowType::StaticLightMap,
            area: None,
        }
    }

    /// Content-driven SDF gating: a map with any `sdf`-typed light bakes the
    /// occluder atlas; a map with none does not. Pins the predicate that
    /// replaced the retired `--bake-sdf` flag.
    #[test]
    fn sdf_atlas_gated_on_sdf_typed_light_presence() {
        // No lights → no atlas.
        assert!(!map_needs_sdf_atlas(&[]));

        // Only `static_light_map` lights → no atlas.
        let static_only = vec![baseline_point_light(), baseline_point_light()];
        assert!(
            !map_needs_sdf_atlas(&static_only),
            "a map with no sdf-typed light must not bake the SDF atlas",
        );

        // At least one `sdf` light → atlas bakes.
        let mut sdf_light = baseline_point_light();
        sdf_light.shadow_type = crate::map_data::ShadowType::Sdf;
        let mixed = vec![baseline_point_light(), sdf_light];
        assert!(
            map_needs_sdf_atlas(&mixed),
            "a map with any sdf-typed light must bake the SDF atlas",
        );
    }
}

#[cfg(test)]
mod working_set_cli_tests;
