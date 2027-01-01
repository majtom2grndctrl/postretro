//! Level-load model sweep: one glTF parse per distinct model, the `ModelSweep` trait and its windowed and
//! prepared forms (commit-side install, miss fallback, over-prediction release), and `ModelClipEntry`.
//! See: context/lib/boot_sequence.md §3

use std::path::Path;
#[cfg(any(test, feature = "observability"))]
use std::path::PathBuf;

#[cfg(any(test, feature = "observability"))]
use postretro_model::gltf_loader;
use postretro_model::gltf_loader::{LoadedModel, ModelLoadError};

use super::lifecycle_commit_stages::StageShare;
use crate::scripting_systems::hit_zones::{HitZoneStore, ModelLoadWarningOwner};
use crate::scripting_systems::mesh_anim::MeshClipTables;

/// One distinct sweep model, parsed once. The renderer upload borrows it and the
/// hit-zone store then consumes it, so the file is read, parsed and its source
/// PNGs hashed once per load rather than once per consumer.
///
/// A failed parse stays in `result`: both consumers see the same error, and the
/// [`ModelLoadWarningOwner`] the upload hook returns decides which of them
/// reports it.
///
/// This sweep and its parse helpers serve the renderer-free installer
/// (`install_world_cpu`: the headless driver and tests) and the main-thread
/// oracle, so they compile only for tests and the `observability` feature.
#[cfg(any(test, feature = "observability"))]
pub(crate) struct ParsedSweepModel {
    /// The verbatim handle: the renderer's cache key and `MeshComponent.model`.
    pub(crate) handle: String,
    /// `content_root.join(handle)`, the file that was opened.
    pub(crate) open_path: PathBuf,
    pub(crate) result: Result<LoadedModel, ModelLoadError>,
}

/// Parse every model in `models`, in order, on the calling thread. Parsing never
/// depends on a renderer, so a headless install runs the same step.
#[cfg(any(test, feature = "observability"))]
pub(crate) fn parse_sweep_models(models: &[String], content_root: &Path) -> Vec<ParsedSweepModel> {
    models
        .iter()
        .map(|handle| parse_sweep_model(handle, content_root))
        .collect()
}

/// Parse one sweep model: the oracle sweep's per-model step. A level load's
/// prep runs the same parse in two halves (`read_model_sources`, then
/// `load_model_from_sources`), so it can key the bytes it read before
/// parsing them. Pure.
#[cfg(any(test, feature = "observability"))]
pub(crate) fn parse_sweep_model(handle: &str, content_root: &Path) -> ParsedSweepModel {
    let open_path = content_root.join(handle);
    let result = gltf_loader::load_model(&open_path);
    ParsedSweepModel {
        handle: handle.to_string(),
        open_path,
        result,
    }
}

/// One model's game-side clip-table entry: its clips' names and durations in
/// glTF order, and its mesh's conservative local bound. A model that failed
/// to parse gets the empty entry, zero bounds, as the renderer reports for a
/// model it never cached.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ModelClipEntry {
    pub(crate) clips: Vec<postretro_model::ClipMetadata>,
    pub(crate) bounds: postretro_render_data::cone_frustum::Aabb,
}

/// The clip-table entry a parse yields. Pure: the windowed sweep builds its
/// tables from it, and prep builds the same entry on its pool.
pub(crate) fn model_clip_entry(result: &Result<LoadedModel, ModelLoadError>) -> ModelClipEntry {
    match result {
        Ok(model) => ModelClipEntry {
            clips: model
                .clips
                .iter()
                .map(|clip| postretro_model::ClipMetadata {
                    name: clip.name.clone(),
                    duration: clip.duration,
                })
                .collect(),
            bounds: model.mesh.bounds(),
        },
        Err(_) => ModelClipEntry::default(),
    }
}

impl ModelClipEntry {
    /// Enter it in `tables` under `handle`.
    pub(crate) fn insert_into(
        &self,
        tables: &mut crate::scripting_systems::mesh_anim::MeshClipTables,
        handle: &str,
    ) {
        tables.insert_with_bounds(
            postretro_model::ModelHandle::from(handle.to_string()),
            &self.clips,
            self.bounds,
        );
    }
}

/// How the install's model sweep turns the real sweep's handles into
/// installed models: each one's renderer entry (windowed only), clip-table
/// entry and hit-zone entry, in the sweep's order. A level load's commit
/// installs its bundle's prepared products ([`WindowedModelSweep`] over
/// [`LevelModels::Prepared`]); the renderer-free installer and the test
/// oracle parse each handle on this thread instead (`ParsedModelSweep`, or
/// `LevelModels::Parse`).
pub(crate) trait ModelSweep {
    /// Install every handle of `models`, recording the sweep's stages into
    /// `timings`. Only a load's prepared models are ever swept in shares.
    fn install_models(
        &mut self,
        models: &[String],
        content_root: &Path,
        clip_tables: &mut MeshClipTables,
        hit_zone_store: &mut HitZoneStore,
        timings: &mut crate::startup::StartupTimings,
        share: StageShare,
    );
}

/// A sweep over parsed models: each handle is parsed here, the closure gets
/// the parses (the renderer upload and clip tables; the headless driver
/// fills the clip tables alone), and the hit zones install from the same parses
/// (`install_parsed_models`). Only `install_world_cpu` builds one.
#[cfg(any(test, feature = "observability"))]
pub(crate) struct ParsedModelSweep<F>(pub(crate) F);

#[cfg(any(test, feature = "observability"))]
impl<F> ModelSweep for ParsedModelSweep<F>
where
    F: FnMut(&[ParsedSweepModel], &mut MeshClipTables) -> ModelLoadWarningOwner,
{
    fn install_models(
        &mut self,
        models: &[String],
        content_root: &Path,
        clip_tables: &mut MeshClipTables,
        hit_zone_store: &mut HitZoneStore,
        timings: &mut crate::startup::StartupTimings,
        _share: StageShare,
    ) {
        install_parsed_models(
            models,
            content_root,
            clip_tables,
            hit_zone_store,
            timings,
            &mut self.0,
        );
    }
}

/// The main-thread sweep: parse each model once, on this thread, then
/// `upload` (the renderer upload and clip-table build, or headless the clip
/// tables alone) and the hit-zone build both read the same parses.
#[cfg(any(test, feature = "observability"))]
pub(crate) fn install_parsed_models(
    models: &[String],
    content_root: &Path,
    clip_tables: &mut MeshClipTables,
    hit_zone_store: &mut HitZoneStore,
    timings: &mut crate::startup::StartupTimings,
    upload: impl FnOnce(&[ParsedSweepModel], &mut MeshClipTables) -> ModelLoadWarningOwner,
) {
    let parsed_models = parse_sweep_models(models, content_root);
    timings.record("model_parse");
    let model_load_warning_owner = upload(&parsed_models, clip_tables);
    timings.record("model_upload");
    install_hit_zones(hit_zone_store, parsed_models, model_load_warning_owner);
    timings.record("hit_zone_build");
}

/// Upload each parsed model into `renderer`'s active set and build its
/// clip-table entry from the same parse (glTF index order), the values the
/// renderer caches. A failed parse warns in the renderer, caches nothing, and
/// gets the empty entry with zero bounds, so the table maps no clips.
#[cfg(any(test, all(feature = "capture", feature = "observability")))]
pub(crate) fn upload_parsed_models(
    renderer: &mut crate::render::Renderer,
    prm_cache_root: &Path,
    parsed: &[ParsedSweepModel],
    clip_tables: &mut MeshClipTables,
) -> ModelLoadWarningOwner {
    // Per-level transient mesh-pass state clears at the model-cache install
    // seam.
    renderer.clear_mesh_pass_for_level_load();
    for model in parsed {
        renderer.upload_parsed_skinned_model(
            &model.handle,
            &model.open_path,
            &model.result,
            prm_cache_root,
        );
        model_clip_entry(&model.result).insert_into(clip_tables, &model.handle);
    }
    if !parsed.is_empty() {
        log::info!(
            "[Model] uploaded {} distinct mesh model(s) for this level",
            parsed.len(),
        );
    }
    ModelLoadWarningOwner::Renderer
}

/// The windowed install's model sweep: each model's renderer entry, its
/// clip-table entry and its hit zones, from one of two sources.
pub(crate) struct WindowedModelSweep<'a> {
    pub(crate) renderer: &'a mut crate::render::Renderer,
    pub(crate) prm_cache_root: &'a Path,
    pub(crate) source: &'a mut LevelModels,
}

/// Where a windowed sweep's models come from.
pub(crate) enum LevelModels {
    /// The main-thread oracle (test-only): parse each model here, upload it
    /// into the renderer and build its clip-table entry from the same parse.
    #[cfg(test)]
    Parse,
    /// A level load's commit: the bundle's prepared models, whose set
    /// already holds their renderer entries.
    Prepared(Box<PreparedModelSweep>),
}

impl LevelModels {
    /// What a commit's sweep loaded and released outside the prediction. The
    /// oracle's has none.
    pub(crate) fn count_into(&self, report: &mut crate::level_load::LevelCommitReport) {
        match self {
            #[cfg(test)]
            Self::Parse => {}
            Self::Prepared(sweep) => {
                report.model_misses = sweep.fallback.misses();
                report.model_miss_created = sweep.fallback_created;
                report.model_over_predictions = sweep.over_predictions.count();
            }
        }
    }
}

/// A commit's model source: the bundle's prepared models (each one's clip
/// entry and hit zones built on the load pool, its renderer entry in the
/// published set), and the synchronous fallback for a handle the prediction
/// missed, with what that fallback created.
pub(crate) struct PreparedModelSweep {
    unswept: UnsweptModels,
    /// The install parameters the load keyed its models by; the miss
    /// fallback keys and builds at them (their build tier is the dispatch
    /// tier, not the live one).
    pub(crate) params: crate::level_load::ModelInstallParams,
    pub(crate) fallback: crate::level_load::ModelMissFallback,
    /// GPU objects the fallback created on this thread, added up: a counted
    /// fallback.
    pub(crate) fallback_created: postretro_renderer::GpuCreationCounts,
    /// The prepared models the real sweep does not draw, released from the
    /// published set once the sweep is installed.
    pub(crate) over_predictions: crate::level_load::ModelOverPredictions,
}

impl ModelSweep for WindowedModelSweep<'_> {
    fn install_models(
        &mut self,
        models: &[String],
        content_root: &Path,
        clip_tables: &mut MeshClipTables,
        hit_zone_store: &mut HitZoneStore,
        timings: &mut crate::startup::StartupTimings,
        share: StageShare,
    ) {
        let Self {
            renderer,
            prm_cache_root,
            source,
        } = self;
        match source {
            #[cfg(test)]
            LevelModels::Parse => install_parsed_models(
                models,
                content_root,
                clip_tables,
                hit_zone_store,
                timings,
                |parsed, clip_tables| {
                    upload_parsed_models(renderer, prm_cache_root, parsed, clip_tables)
                },
            ),
            LevelModels::Prepared(sweep) => sweep.install(
                renderer,
                prm_cache_root,
                models,
                content_root,
                clip_tables,
                hit_zone_store,
                timings,
                share,
            ),
        }
    }
}

impl PreparedModelSweep {
    /// `models` at the dispatch tiers' `params`, nothing installed yet.
    pub(crate) fn new(
        models: crate::level_load::PreparedModels,
        params: crate::level_load::ModelInstallParams,
    ) -> Self {
        Self {
            unswept: UnsweptModels {
                prepared: models,
                ..Default::default()
            },
            params,
            fallback: Default::default(),
            fallback_created: Default::default(),
            over_predictions: Default::default(),
        }
    }

    /// Install `models`, the real sweep, in its order: each handle's
    /// prepared clip entry and hit zones, or, for a handle the prediction
    /// missed, the synchronous fallback's (which loads it into the published
    /// set). Parses nothing a prediction covered. The renderer never saw a
    /// model that failed to parse, so the hit-zone store reports it. Then
    /// every prepared model the sweep does not hold is released from the
    /// published set, creating nothing.
    ///
    /// A swap frame's `share` leaves the unlisted ones published for the sweep
    /// after it, whose list is the level's.
    #[allow(clippy::too_many_arguments)]
    fn install(
        &mut self,
        renderer: &mut crate::render::Renderer,
        prm_cache_root: &Path,
        models: &[String],
        content_root: &Path,
        clip_tables: &mut MeshClipTables,
        hit_zone_store: &mut HitZoneStore,
        timings: &mut crate::startup::StartupTimings,
        share: StageShare,
    ) {
        let (params, fallback) = (self.params, &mut self.fallback);
        let created = &mut self.fallback_created;
        self.unswept
            .install_listed(models, clip_tables, hit_zone_store, |handle| {
                let before = postretro_renderer::gpu_creation_counts();
                let model = fallback.load(renderer, handle, content_root, prm_cache_root, params);
                let loaded = postretro_renderer::gpu_creation_counts().since(before);
                *created = crate::level_load::add_creation_counts(*created, loaded);
                model
            });
        if share == StageShare::SwapFrame {
            return;
        }
        // What the prediction built that nothing in this level draws (pin
        // P26: a model only a hot reload removed after dispatch) leaves the
        // published set now, so the commit's cache sweep after this install
        // frees it once nothing else references it.
        self.over_predictions
            .release(renderer, self.unswept.take_unlisted());
        let installed = self.unswept.installed.len();
        if installed > 0 {
            log::info!(
                "[Model] installed {installed} distinct mesh model(s) for this level, {missed} missed by the prediction",
                missed = self.fallback.misses(),
            );
        }
        // Line C is a loading screen's alone.
        if share == StageShare::Whole {
            timings.record("model_install");
        }
    }
}

/// A load's prepared models no sweep has listed yet, and the handles one has.
#[derive(Default)]
struct UnsweptModels {
    prepared: crate::level_load::PreparedModels,
    installed: std::collections::HashSet<String>,
}

impl UnsweptModels {
    /// Install each of `models` no sweep installed before. `miss` loads one the
    /// prediction left out.
    fn install_listed(
        &mut self,
        models: &[String],
        clip_tables: &mut MeshClipTables,
        hit_zone_store: &mut HitZoneStore,
        mut miss: impl FnMut(&str) -> crate::level_load::PreparedModel,
    ) {
        for handle in models {
            if !self.installed.insert(handle.clone()) {
                continue;
            }
            let model = self.prepared.take(handle).unwrap_or_else(|| miss(handle));
            model.clip_entry.insert_into(clip_tables, handle);
            hit_zone_store.insert_built(
                handle,
                &model.open_path,
                model.parsed.map(|parsed| parsed.hit_zones),
                ModelLoadWarningOwner::GameSide,
            );
        }
    }

    /// The over-predictions, once every sweep ran: what the set holds and none
    /// of them listed.
    fn take_unlisted(&mut self) -> Vec<String> {
        let unlisted = std::mem::take(&mut self.prepared);
        let handles = unlisted.over_predictions(&[]);
        handles.into_iter().map(str::to_string).collect()
    }
}

/// Install each parsed model's hit-zone entry, consuming the parses. Equivalent
/// to calling [`HitZoneStore::insert_from_load`] on every handle, minus the
/// second parse.
#[cfg(any(test, feature = "observability"))]
pub(crate) fn install_hit_zones(
    store: &mut HitZoneStore,
    parsed: Vec<ParsedSweepModel>,
    warning_owner: ModelLoadWarningOwner,
) {
    for model in parsed {
        store.insert_loaded(&model.handle, &model.open_path, model.result, warning_owner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripting_systems::mesh_anim::{MeshClipTables, ModelClipTable};
    use postretro_model::ModelHandle;

    // The second sweep's list holds the first's models: each installs once, from
    // the load, and only what neither listed is left to release.
    #[test]
    fn two_sweeps_take_each_prepared_model_once() {
        const NEAR: &str = "models/pose-modifier-fixture/joint_zones.gltf";
        const FAR: &str = "models/scripted-run/actor.gltf";
        const UNDRAWN: &str = "models/scripted-run/slab.gltf";
        const ABSENT: &str = "models/no-such-model.gltf";
        const MISSED: &str = "models/scripted-run/mast.gltf";
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
        let prepare = |handle: &str| {
            let params = crate::level_load::ModelInstallParams::at_tier(
                postretro_render_cpu::surface_depth::SurfaceDepthQuality::Off.into(),
            );
            crate::level_load::prep_model(handle, &root, Path::new(""), None, params).0
        };
        let prepared = [NEAR, UNDRAWN, ABSENT, FAR].map(prepare);
        let mut unswept = UnsweptModels {
            prepared: crate::level_load::PreparedModels::new(prepared.into()),
            ..Default::default()
        };
        let (mut tables, mut zones) = (MeshClipTables::new(), HitZoneStore::new());
        let mut missed = Vec::new();
        for list in [&[NEAR][..], &[NEAR, FAR, MISSED], &[NEAR, MISSED]] {
            let list: Vec<String> = list.iter().map(|handle| handle.to_string()).collect();
            unswept.install_listed(&list, &mut tables, &mut zones, |handle| {
                missed.push(handle.to_string());
                prepare(handle)
            });
            for handle in list {
                let handle = ModelHandle::from(handle);
                assert!(tables.get(&handle).is_some(), "{handle:?}");
                assert!(zones.get(&handle).is_some(), "{handle:?}");
            }
        }
        assert_eq!(missed, [MISSED], "nothing the load prepared, and once");
        assert_eq!(unswept.installed.len(), 3);
        assert_eq!(
            unswept.take_unlisted(),
            [UNDRAWN],
            "the unreadable one was never published"
        );
    }

    /// Every glTF under `content/dev`: a superset of what any dev map's sweep
    /// uploads (campaign-test's sweep uploads ten of these), as handles relative
    /// to the content root.
    fn dev_models() -> (PathBuf, Vec<String>) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
        let mut found = Vec::new();
        let mut stack = vec![root.join("models")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("dev model directory reads") {
                let path = entry.expect("directory entry reads").path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|ext| ext == "gltf") {
                    let rel = path.strip_prefix(&root).expect("under the content root");
                    found.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        found.sort();
        (root, found)
    }

    /// What the renderer caches and the sweep reads back for the game-side clip
    /// table: the clip name/duration list in glTF order and the mesh's
    /// conservative bound. Both are plain functions of the parse.
    fn clip_table_inputs(
        model: &LoadedModel,
    ) -> (
        Vec<postretro_model::ClipMetadata>,
        postretro_render_data::cone_frustum::Aabb,
    ) {
        let meta = model
            .clips
            .iter()
            .map(|clip| postretro_model::ClipMetadata {
                name: clip.name.clone(),
                duration: clip.duration,
            })
            .collect();
        (meta, model.mesh.bounds())
    }

    /// The old sweep: each consumer parses the file itself.
    fn two_parse_sweep(
        root: &Path,
        models: &[String],
        owner: ModelLoadWarningOwner,
    ) -> (HitZoneStore, MeshClipTables) {
        let mut store = HitZoneStore::new();
        let mut tables = MeshClipTables::new();
        for model in models {
            // Renderer side: its own parse.
            if let Ok(parsed) = gltf_loader::load_model(&root.join(model)) {
                let (meta, bounds) = clip_table_inputs(&parsed);
                tables.insert_with_bounds(ModelHandle::from(model.clone()), &meta, bounds);
            }
            // Game side: its own parse.
            store.insert_from_load(model, root, owner);
        }
        (store, tables)
    }

    /// The new sweep: one parse feeds both.
    fn one_parse_sweep(
        root: &Path,
        models: &[String],
        owner: ModelLoadWarningOwner,
    ) -> (HitZoneStore, MeshClipTables) {
        let mut store = HitZoneStore::new();
        let mut tables = MeshClipTables::new();
        let parsed = parse_sweep_models(models, root);
        for model in &parsed {
            if let Ok(loaded) = &model.result {
                let (meta, bounds) = clip_table_inputs(loaded);
                tables.insert_with_bounds(ModelHandle::from(model.handle.clone()), &meta, bounds);
            }
        }
        install_hit_zones(&mut store, parsed, owner);
        (store, tables)
    }

    /// Compare what the public API of the two stores and clip tables exposes for
    /// one handle. The deep field comparison (sockets, legs, warning set) lives
    /// beside the store, in `hit_zones`' own oracle test.
    fn assert_same_for(
        handle: &str,
        old: &(HitZoneStore, MeshClipTables),
        new: &(HitZoneStore, MeshClipTables),
    ) {
        let key = ModelHandle::from(handle.to_string());
        match (old.0.get(&key), new.0.get(&key)) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                assert_eq!(
                    format!("{:?}", a.skeleton),
                    format!("{:?}", b.skeleton),
                    "{handle}"
                );
                assert_eq!(
                    format!("{:?}", a.clips),
                    format!("{:?}", b.clips),
                    "{handle}"
                );
                assert_eq!(a.joint_zones, b.joint_zones, "{handle}");
                assert_eq!(a.derived_bound, b.derived_bound, "{handle}");
                assert_eq!(
                    format!("{:?}", a.pose_stack),
                    format!("{:?}", b.pose_stack),
                    "{handle}"
                );
                assert_eq!(a.action_mask, b.action_mask, "{handle}");
            }
            (a, b) => panic!(
                "{handle}: entry present in old={} new={}",
                a.is_some(),
                b.is_some()
            ),
        }
        assert_eq!(
            old.0.has_pose_modifiers(&key),
            new.0.has_pose_modifiers(&key),
            "{handle}"
        );
        assert_eq!(
            old.0.has_precise_zones(&key),
            new.0.has_precise_zones(&key),
            "{handle}"
        );
        let a: Option<&ModelClipTable> = old.1.get(&key);
        let b: Option<&ModelClipTable> = new.1.get(&key);
        assert_eq!(a, b, "{handle}: clip table");
        assert_eq!(
            format!("{:?}", old.1.model_bounds(&key)),
            format!("{:?}", new.1.model_bounds(&key)),
            "{handle}: model bounds"
        );
    }

    /// Run the two sweeps over `models` under both warning owners and compare
    /// everything the public API exposes. Returns (models with a hit-zone entry,
    /// models with a non-empty clip table) from the one-parse sweep.
    fn compare_sweeps(root: &Path, models: &[String]) -> (usize, usize) {
        let mut coverage = (0, 0);
        for owner in [
            ModelLoadWarningOwner::Renderer,
            ModelLoadWarningOwner::GameSide,
        ] {
            let old = two_parse_sweep(root, models, owner);
            let new = one_parse_sweep(root, models, owner);
            let mut with_entry = 0;
            let mut with_clips = 0;
            for model in models {
                assert_same_for(model, &old, &new);
                let key = ModelHandle::from(model.clone());
                with_entry += usize::from(new.0.get(&key).is_some());
                with_clips += usize::from(
                    new.1
                        .get(&key)
                        .is_some_and(|table| table.duration(0).is_some()),
                );
            }
            coverage = (with_entry, with_clips);
        }
        coverage
    }

    /// Hit-zone entries, clip tables and bounds from one shared parse equal what
    /// two independent parses produce, for every dev model.
    #[test]
    fn single_parse_sweep_matches_the_two_parse_sweep_on_every_dev_model() {
        let (root, models) = dev_models();
        assert!(
            models.len() >= 20,
            "dev mod should ship its model set, found {}",
            models.len()
        );
        let (with_entry, with_clips) = compare_sweeps(&root, &models);
        eprintln!(
            "[sweep-equivalence] {} dev models: {with_entry} hit-zone entries, {with_clips} with clips",
            models.len(),
        );
        assert!(with_entry >= 20, "most dev models load: {with_entry}");
        assert!(with_clips >= 3, "some dev models animate: {with_clips}");
    }

    /// Models that fail to load (missing file, not glTF, missing buffer, empty
    /// handle) leave the same nothing behind either way.
    #[test]
    fn single_parse_sweep_matches_the_two_parse_sweep_when_loads_fail() {
        let scratch = std::env::temp_dir().join(format!(
            "postretro_single_parse_sweep_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&scratch).expect("scratch directory creates");
        std::fs::write(scratch.join("garbage.gltf"), b"not json").expect("garbage writes");
        std::fs::write(
            scratch.join("missing_buffer.gltf"),
            br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"nope.bin","byteLength":4}]}"#,
        )
        .expect("missing-buffer model writes");
        let models: Vec<String> = ["garbage.gltf", "missing_buffer.gltf", "absent.gltf", ""]
            .iter()
            .map(|m| m.to_string())
            .collect();

        let (with_entry, with_clips) = compare_sweeps(&scratch, &models);
        let _ = std::fs::remove_dir_all(&scratch);
        assert_eq!(
            (with_entry, with_clips),
            (0, 0),
            "every scratch model fails"
        );
    }

    #[test]
    fn parse_sweep_models_keeps_order_handles_and_open_paths() {
        let (root, models) = dev_models();
        let subset: Vec<String> = models.into_iter().take(3).collect();
        let parsed = parse_sweep_models(&subset, &root);
        assert_eq!(parsed.len(), 3);
        for (model, handle) in parsed.iter().zip(&subset) {
            assert_eq!(&model.handle, handle);
            assert_eq!(model.open_path, root.join(handle));
        }
    }
}
