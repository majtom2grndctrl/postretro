// Staged mod-init manifest builds for debug hot reload.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use postretro_foundation::SCRIPT_STACK_LIMIT_BYTES;
use rquickjs::{
    Array as JsArray, Context as JsContext, Object as JsObject, Runtime as JsRuntime,
    Value as JsValue,
};

use super::data_descriptors::{
    HitDeclarations, PlayerEventSite, drain_attack_budgets_js, drain_attack_budgets_lua,
    drain_audio_profile_js, drain_audio_profile_lua, drain_default_viewmodel_motion_js,
    drain_default_viewmodel_motion_lua, drain_default_weapon_placement_js,
    drain_default_weapon_placement_lua, drain_defense_vocabulary_js, drain_defense_vocabulary_lua,
    drain_dropped_wieldables_js, drain_dropped_wieldables_lua, drain_faction_sentiment_decay_js,
    drain_faction_sentiment_decay_lua, drain_faction_sentiments_js, drain_faction_sentiments_lua,
    drain_factions_js, drain_factions_lua, drain_fluids_js, drain_fluids_lua, drain_fonts_js,
    drain_fonts_lua, drain_friendly_fire_js, drain_friendly_fire_lua, drain_frontend_js,
    drain_frontend_lua, drain_ghost_styles_js, drain_ghost_styles_lua, drain_global_crossings_js,
    drain_global_crossings_lua, drain_global_reactions_js, drain_global_reactions_lua,
    drain_impact_events_js, drain_impact_events_lua, drain_input_block_js, drain_input_block_lua,
    drain_item_spawns_js, drain_item_spawns_lua, drain_loading_js, drain_loading_lua,
    drain_maps_js, drain_maps_lua, drain_mod_trigger_events_js, drain_mod_trigger_events_lua,
    drain_mover_defaults_js, drain_mover_defaults_lua, drain_player_events_js,
    drain_player_events_lua, drain_player_requests_js, drain_player_requests_lua,
    drain_presentation_overlays_js, drain_presentation_overlays_lua,
    drain_presentation_templates_js, drain_presentation_templates_lua, drain_render_profile_js,
    drain_render_profile_lua, drain_resources_js, drain_resources_lua, drain_saves_js,
    drain_saves_lua, drain_switching_js, drain_switching_lua, drain_theme_js, drain_theme_lua,
    drain_transactions_js, drain_transactions_lua, drain_trigger_pools_js, drain_trigger_pools_lua,
    drain_ui_images_js, drain_ui_images_lua, drain_ui_trees_js, drain_ui_trees_lua,
    entity_descriptor_from_js, entity_faction_name_from_js, entity_faction_name_from_lua,
};
use super::error::ScriptError;
use super::luau::LuauConfig;
use super::luau_require::LuauRequireTracker;
use super::quickjs::{QuickJsConfig, run_script};
use super::runtime::{
    IncomingTransactions, ModManifestResult, validate_mod_manifest_id,
    validate_mod_manifest_version,
};
use super::store_bridge::{drain_store_declarations_js, drain_store_declarations_lua};

mod transfer;

pub use transfer::{
    StagedManifest, StagedManifestBuildResult, StagedManifestBuildStatus, StagedManifestDiagnostic,
    StagedManifestDiagnosticSeverity,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct StagedManifestBuildConfig {
    pub quickjs: QuickJsConfig,
    pub luau: LuauConfig,
}

#[derive(Clone, Debug)]
struct BuildRequest {
    generation: u64,
    mod_root: PathBuf,
    cfg: StagedManifestBuildConfig,
}

enum LaneRequest {
    Build(BuildRequest),
    Shutdown,
}

pub struct StagedManifestBuildLane {
    request_tx: Sender<LaneRequest>,
    result_rx: Receiver<StagedManifestBuildResult>,
    next_generation: u64,
    latest_requested_generation: u64,
    worker: Option<JoinHandle<()>>,
}

impl StagedManifestBuildLane {
    pub fn new() -> Self {
        let (request_tx, request_rx) = mpsc::channel();
        let (result_tx, result_rx) = mpsc::channel();
        let worker = thread::spawn(move || worker_loop(request_rx, result_tx));
        Self {
            request_tx,
            result_rx,
            next_generation: 0,
            latest_requested_generation: 0,
            worker: Some(worker),
        }
    }

    #[cfg(test)]
    pub fn new_for_test_latest(generation: u64) -> Self {
        let mut lane = Self::new();
        lane.next_generation = generation;
        lane.latest_requested_generation = generation;
        lane
    }

    pub fn enqueue(
        &mut self,
        mod_root: impl Into<PathBuf>,
        cfg: StagedManifestBuildConfig,
    ) -> Result<u64, ScriptError> {
        self.next_generation = self.next_generation.saturating_add(1);
        let generation = self.next_generation;
        self.latest_requested_generation = generation;
        self.request_tx
            .send(LaneRequest::Build(BuildRequest {
                generation,
                mod_root: mod_root.into(),
                cfg,
            }))
            .map_err(|e| ScriptError::InvalidArgument {
                reason: format!("staged manifest lane is not available: {e}"),
            })?;
        Ok(generation)
    }

    pub fn latest_requested_generation(&self) -> u64 {
        self.latest_requested_generation
    }

    pub fn poll_completed(&mut self) -> Vec<StagedManifestBuildResult> {
        let mut completed = Vec::new();
        while let Ok(result) = self.result_rx.try_recv() {
            completed.push(result);
        }
        completed
    }
}

impl Default for StagedManifestBuildLane {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for StagedManifestBuildLane {
    fn drop(&mut self) {
        let _ = self.request_tx.send(LaneRequest::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn worker_loop(request_rx: Receiver<LaneRequest>, result_tx: Sender<StagedManifestBuildResult>) {
    while let Ok(msg) = request_rx.recv() {
        let mut request = match msg {
            LaneRequest::Build(request) => request,
            LaneRequest::Shutdown => break,
        };

        while let Ok(msg) = request_rx.try_recv() {
            match msg {
                LaneRequest::Build(next) => request = next,
                LaneRequest::Shutdown => return,
            }
        }

        let result = build_staged_manifest(&request.mod_root, request.generation, &request.cfg);
        if result_tx.send(result).is_err() {
            break;
        }
    }
}

pub fn build_staged_manifest(
    mod_root: &Path,
    generation: u64,
    cfg: &StagedManifestBuildConfig,
) -> StagedManifestBuildResult {
    let mut diagnostics = Vec::new();

    match run_staged_manifest_build(mod_root, cfg, &mut diagnostics) {
        Ok(Some(manifest)) => StagedManifestBuildResult {
            generation,
            mod_root: mod_root.to_path_buf(),
            status: StagedManifestBuildStatus::Built(Box::new(manifest)),
            diagnostics,
        },
        Ok(None) => StagedManifestBuildResult {
            generation,
            mod_root: mod_root.to_path_buf(),
            status: StagedManifestBuildStatus::NoStartScript,
            diagnostics,
        },
        Err(err) => {
            diagnostics.push(StagedManifestDiagnostic::error(err.to_string()));
            StagedManifestBuildResult {
                generation,
                mod_root: mod_root.to_path_buf(),
                status: StagedManifestBuildStatus::Failed,
                diagnostics,
            }
        }
    }
}

fn run_staged_manifest_build(
    mod_root: &Path,
    cfg: &StagedManifestBuildConfig,
    diagnostics: &mut Vec<StagedManifestDiagnostic>,
) -> Result<Option<StagedManifest>, ScriptError> {
    let js_path = mod_root.join("start-script.js");
    let ts_path = mod_root.join("start-script.ts");
    let luau_path = mod_root.join("start-script.luau");

    let has_luau = luau_path.is_file();
    let has_ts_or_js_source = js_path.is_file() || {
        #[cfg(debug_assertions)]
        {
            ts_path.is_file()
        }
        #[cfg(not(debug_assertions))]
        {
            false
        }
    };

    if has_ts_or_js_source && has_luau {
        #[cfg(debug_assertions)]
        let js_source_hint = if ts_path.is_file() && !js_path.is_file() {
            "`start-script.ts`".to_string()
        } else if ts_path.is_file() {
            "`start-script.js` (compiled from `start-script.ts`)".to_string()
        } else {
            "`start-script.js`".to_string()
        };
        #[cfg(not(debug_assertions))]
        let js_source_hint = "`start-script.js`".to_string();

        return Err(ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: both {js_source_hint} and `start-script.luau` exist at `{}`; \
                 pick one (delete the unwanted file; the TS->JS path is preferred)",
                mod_root.display(),
            ),
        });
    }

    #[cfg(debug_assertions)]
    let mut ts_dependency_paths: Option<Vec<PathBuf>> = None;
    #[cfg(debug_assertions)]
    {
        if ts_path.is_file() {
            let compiler = super::watcher::TsCompilerPath::detect().ok_or_else(|| {
                ScriptError::InvalidArgument {
                    reason: "mod-init: failed to compile start-script.ts: scripts-build not found; place scripts-build on PATH or next to the engine, then reload"
                        .to_string(),
                }
            })?;
            compiler.warn_if_stale();
            let report = super::watcher::run_ts_compiler_with_dependency_report(
                &compiler, &ts_path, &js_path,
            )
            .map_err(|e| ScriptError::InvalidArgument {
                reason: format!("mod-init: failed to compile `{}`: {e}", ts_path.display()),
            })?;
            let output = canonical_or_original(&report.output);
            let mut dependencies = report.dependencies;
            dependencies.push(report.entry);
            dependencies.retain(|path| canonical_or_original(path) != output);
            dependencies.sort();
            dependencies.dedup();
            ts_dependency_paths = Some(dependencies);
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = ts_path;

    let has_js = js_path.is_file();
    if !has_js && !has_luau {
        #[cfg(debug_assertions)]
        {
            diagnostics.push(StagedManifestDiagnostic::info(format!(
                "[Mod-init] no start-script at `{}` - skipping (debug)",
                mod_root.display(),
            )));
            return Ok(None);
        }
        #[cfg(not(debug_assertions))]
        {
            return Err(ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: no `start-script.{{js,luau}}` found at `{}`; \
                     release builds require a pre-compiled start-script",
                    mod_root.display(),
                ),
            });
        }
    }

    let (manifest, dependency_paths) = if has_js {
        let source = fs::read_to_string(&js_path).map_err(|e| ScriptError::InvalidArgument {
            reason: format!("mod-init: failed to read `{}`: {e}", js_path.display()),
        })?;
        let manifest =
            run_staged_mod_init_quickjs(&source, &js_path.to_string_lossy(), &cfg.quickjs)?;
        #[cfg(debug_assertions)]
        let entry = if mod_root.join("start-script.ts").is_file() {
            mod_root.join("start-script.ts")
        } else {
            js_path.clone()
        };
        #[cfg(not(debug_assertions))]
        let entry = js_path.clone();
        #[cfg(debug_assertions)]
        let dependencies =
            ts_dependency_paths.unwrap_or_else(|| vec![canonical_or_original(&entry)]);
        #[cfg(not(debug_assertions))]
        let dependencies = vec![canonical_or_original(&entry)];
        (manifest, dependencies)
    } else {
        let source = fs::read_to_string(&luau_path).map_err(|e| ScriptError::InvalidArgument {
            reason: format!("mod-init: failed to read `{}`: {e}", luau_path.display()),
        })?;
        let tracker = LuauRequireTracker::new(mod_root)?;
        let manifest = run_staged_mod_init_luau(
            &source,
            &luau_path.to_string_lossy(),
            mod_root,
            &cfg.luau,
            Some(&tracker),
        )?;
        let mut dependencies = tracker.dependency_paths();
        dependencies.push(canonical_or_original(&luau_path));
        dependencies.sort();
        dependencies.dedup();
        (manifest, dependencies)
    };

    diagnostics.push(StagedManifestDiagnostic::info(format!(
        "[Mod-init] staged mod `{}`",
        manifest.name,
    )));

    Ok(Some(StagedManifest {
        name: manifest.name,
        id: manifest.id,
        version: manifest.version,
        render: manifest.render,
        movers: manifest.movers,
        audio: manifest.audio,
        input: manifest.input,
        switching: manifest.switching,
        default_weapon_placement: manifest.default_weapon_placement,
        dropped_wieldables: manifest.dropped_wieldables,
        item_spawns: manifest.item_spawns,
        default_viewmodel_motion: manifest.default_viewmodel_motion,
        default_npc_life_states: manifest.default_npc_life_states,
        corpse_budget: manifest.corpse_budget,
        npc_events: manifest.npc_events,
        entities: manifest.entities,
        factions: manifest.factions,
        sentiment: manifest.sentiment,
        faction_sentiment_decay: manifest.faction_sentiment_decay,
        entity_faction_names: manifest.entity_faction_names,
        fluids: manifest.fluids,
        ghost_styles: manifest.ghost_styles,
        particles: manifest.particles,
        surfaces: manifest.surfaces,
        impact_defaults: manifest.impact_defaults,
        maps: manifest.maps,
        reactions: manifest.reactions,
        crossings: manifest.crossings,
        events: manifest.events,
        trigger_events: manifest.trigger_events,
        trigger_pools: manifest.trigger_pools,
        player_events: manifest.player_events,
        ui_trees: manifest.ui_trees,
        presentation_templates: manifest.presentation_templates,
        presentation_overlays: manifest.presentation_overlays,
        theme: manifest.theme,
        frontend: manifest.frontend,
        ui_images: manifest.ui_images,
        loading: manifest.loading,
        saves: manifest.saves,
        store_declarations: manifest.store_declarations,
        defense: manifest.defense,
        attack_budgets: manifest.attack_budgets,
        resources: manifest.resources,
        transactions: manifest.transactions,
        player_requests: manifest.player_requests,
        dependency_paths,
    }))
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn run_staged_mod_init_quickjs(
    source: &str,
    source_path: &str,
    cfg: &QuickJsConfig,
) -> Result<ModManifestResult, ScriptError> {
    // One mod load: a stance below the co-op floor warns once across every entity.
    let _floor_warnings = crate::data_descriptors::stance_floor_warning_scope();
    let runtime = JsRuntime::new().map_err(|e| ScriptError::InvalidArgument {
        reason: format!("mod-init: failed to create runtime: {e}"),
    })?;
    runtime.set_memory_limit(cfg.memory_limit_bytes);
    runtime.set_max_stack_size(SCRIPT_STACK_LIMIT_BYTES);

    let ctx = JsContext::full(&runtime).map_err(|e| ScriptError::InvalidArgument {
        reason: format!("mod-init: failed to create context: {e}"),
    })?;
    let mut out: Result<ModManifestResult, ScriptError> = Err(ScriptError::InvalidArgument {
        reason: "mod-init: default mod manifest export did not produce a manifest".to_string(),
    });

    ctx.with(|ctx| {
        if let Err(e) = super::quickjs::evaluate_prelude(&ctx) {
            out = Err(e);
            return;
        }

        let globals = ctx.globals();
        if let Err(e) = globals.remove("__postretroModManifest") {
            out = Err(ScriptError::InvalidArgument {
                reason: format!("mod-init: failed to clear default mod manifest export slot: {e}"),
            });
            return;
        }

        if let Err(e) = run_script::<()>(&ctx, source, source_path) {
            out = Err(match e {
                ScriptError::ScriptThrew { msg, source_name } => ScriptError::ScriptThrew {
                    msg: format!("default mod manifest export initialization failed: {msg}"),
                    source_name,
                },
                other => other,
            });
            return;
        }

        match globals.contains_key("__postretroModManifest") {
            Ok(false) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` missing default mod manifest export"
                    ),
                });
                return;
            }
            Ok(true) => {}
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export presence check failed: {e}"
                    ),
                });
                return;
            }
        }

        let returned: JsValue = match globals.get::<_, JsValue>("__postretroModManifest") {
            Ok(value) => value,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export lookup failed: {e}"
                    ),
                });
                return;
            }
        };

        out = manifest_from_js_value(&ctx, source_path, returned);
    });

    out
}

fn manifest_from_js_value<'js>(
    ctx: &rquickjs::Ctx<'js>,
    source_path: &str,
    returned: JsValue<'js>,
) -> Result<ModManifestResult, ScriptError> {
    let obj = JsObject::from_value(returned).map_err(|_| ScriptError::InvalidArgument {
        reason: format!("mod-init: `{source_path}` default mod manifest export must be an object"),
    })?;

    let name: String = obj.get("name").map_err(|e| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` default mod manifest export missing `name`: {e}"
        ),
    })?;
    let id: String = obj
        .get("id")
        .map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export missing `id`: {error}"
            ),
        })?;
    validate_mod_manifest_id(&id).map_err(|error| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` default mod manifest export `id` invalid: {error}"
        ),
    })?;
    let version: String = obj
        .get("version")
        .map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export missing `version`: {error}"
            ),
        })?;
    validate_mod_manifest_version(&version).map_err(|error| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` default mod manifest export `version` invalid: {error}"
        ),
    })?;

    let factions = drain_factions_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `factions` invalid: {e}"
            ),
        }
    })?;
    let faction_sentiment_decay =
        drain_faction_sentiment_decay_js(&obj, "default mod manifest export").map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `factionSentimentDecay` invalid: {e}"
                ),
            }
        })?;
    let factions = factions
        .with_sentiment_decay(faction_sentiment_decay)
        .map_err(|reason| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `factionSentimentDecay` invalid: {reason}"
            ),
        })?;
    let (factions, sentiment) =
        drain_faction_sentiments_js(&obj, factions, "default mod manifest export").map_err(
            |e| ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `sentiment` invalid: {e}"
                ),
            },
        )?;
    let (mut entities, mut entity_faction_names) = match obj.contains_key("entities") {
        Ok(false) => (Vec::new(), Vec::new()),
        Ok(true) => match obj.get::<_, JsArray>("entities") {
            Ok(arr) => {
                let mut parsed = Vec::with_capacity(arr.len());
                let mut faction_names = Vec::with_capacity(arr.len());
                for i in 0..arr.len() {
                    let v: JsValue = arr.get(i).map_err(|e| ScriptError::InvalidArgument {
                        reason: format!(
                            "mod-init: `{source_path}` default mod manifest export `entities[{i}]` could not be read: {e}"
                        ),
                    })?;
                    let faction_name = entity_faction_name_from_js(v.clone()).map_err(|e| {
                        ScriptError::InvalidArgument {
                            reason: format!(
                                "mod-init: `{source_path}` default mod manifest export `entities[{i}].components.faction` invalid: {e}"
                            ),
                        }
                    })?;
                    if let Some(name) = faction_name.as_deref()
                        && factions.resolve_name(name).is_none()
                    {
                        return Err(ScriptError::InvalidArgument {
                            reason: format!(
                                "mod-init: `{source_path}` default mod manifest export `entities[{i}].components.faction` references undeclared faction `{name}`"
                            ),
                        });
                    }
                    let descriptor = entity_descriptor_from_js(ctx, v).map_err(|e| {
                        ScriptError::InvalidArgument {
                            reason: format!(
                                "mod-init: `{source_path}` default mod manifest export `entities[{i}]` invalid: {e}"
                            ),
                        }
                    })?;
                    parsed.push(descriptor);
                    faction_names.push(faction_name);
                }
                (parsed, faction_names)
            }
            Err(e) => {
                return Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `entities` field must be an array: {e}"
                    ),
                });
            }
        },
        Err(e) => {
            return Err(ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `entities` lookup failed: {e}"
                ),
            });
        }
    };

    let (default_npc_life_states, corpse_budget, npc_events) =
        crate::data_descriptors::npc_manifest::drain_npc_mod_js(ctx, &obj).map_err(|error| {
            ScriptError::InvalidArgument {
                reason: error.to_string(),
            }
        })?;
    crate::data_descriptors::validate_life_state_name_limit(
        &entities,
        default_npc_life_states.as_ref(),
    )
    .map_err(|error| ScriptError::InvalidArgument {
        reason: format!("mod-init: `{source_path}` invalid life-state names: {error}"),
    })?;

    // UI fields drain via the G1a bridge fns; malformed entries log+skip inside
    // the drains (ui.md §1.1). This is the hot-reload twin of `run_mod_init_quickjs`.
    let ui_trees = drain_ui_trees_js(ctx, &obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `uiTrees` invalid: {e}"
            ),
        }
    })?;
    let presentation_templates =
        drain_presentation_templates_js(ctx, &obj, "default mod manifest export").map_err(
            |e| ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `presentationTemplates` invalid: {e}"
                ),
            },
        )?;
    let presentation_overlays =
        drain_presentation_overlays_js(ctx, &obj, "default mod manifest export").map_err(
            |e| ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `presentationOverlays` invalid: {e}"
                ),
            },
        )?;
    let theme = drain_theme_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `theme` invalid: {e}"
            ),
        }
    })?;
    let render = drain_render_profile_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `render` invalid: {e}"
            ),
        }
    })?;
    let movers = drain_mover_defaults_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `movers` invalid: {e}"
            ),
        }
    })?;
    let audio = drain_audio_profile_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `audio` invalid: {e}"
            ),
        }
    })?;
    let input = drain_input_block_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `input` invalid: {e}"
            ),
        }
    })?;
    let switching = drain_switching_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `switching` invalid: {e}"
            ),
        }
    })?;
    let dropped_wieldables =
        drain_dropped_wieldables_js(ctx, &obj).map_err(|e| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` default mod manifest export invalid: {e}"),
        })?;
    let item_spawns =
        drain_item_spawns_js(ctx, &obj).map_err(|e| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` default mod manifest export invalid: {e}"),
        })?;
    let default_weapon_placement =
        drain_default_weapon_placement_js(ctx, &obj, "default mod manifest export").map_err(
            |e| ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `defaultWeaponPlacement` invalid: {e}"
                ),
            },
        )?;
    let default_viewmodel_motion =
        drain_default_viewmodel_motion_js(&obj).map_err(|e| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` default mod manifest export invalid: {e}"),
        })?;
    let frontend = drain_frontend_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `frontend` invalid: {e}"
            ),
        }
    })?;
    let ui_images = drain_ui_images_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `uiImages` invalid: {e}"
            ),
        }
    })?;
    let loading = drain_loading_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `loading` invalid: {e}"
            ),
        }
    })?;
    let saves = drain_saves_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `saves` invalid: {e}"
            ),
        }
    })?;
    let fonts = drain_fonts_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `fonts` invalid: {e}"
            ),
        }
    })?;
    let maps = drain_maps_js(&obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `maps` invalid: {e}"
            ),
        }
    })?;
    let fluids = drain_fluids_js(ctx, &obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `fluids` invalid: {e}"
            ),
        }
    })?;
    let ghost_styles = drain_ghost_styles_js(ctx, &obj, "default mod manifest export").map_err(
        |e| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `ghostStyles` invalid: {e}"
            ),
        },
    )?;
    let reactions =
        drain_global_reactions_js(ctx, &obj, "default mod manifest export").map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `reactions` invalid: {e}"
                ),
            }
        })?;
    let crossings =
        drain_global_crossings_js(ctx, &obj, "default mod manifest export").map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `crossings` invalid: {e}"
                ),
            }
        })?;
    let events = drain_impact_events_js(ctx, &obj, "default mod manifest export").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `events` invalid: {e}"
            ),
        }
    })?;
    let store_declarations =
        drain_store_declarations_js(ctx, &obj).map_err(|e| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export `stores` invalid: {e}"
            ),
        })?;
    let trigger_events =
        drain_mod_trigger_events_js(&obj, "default mod manifest export").map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!("mod-init: `{source_path}` triggerEvents invalid: {e}"),
            }
        })?;
    let trigger_pools =
        drain_trigger_pools_js(&obj, "default mod manifest export").map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!("mod-init: `{source_path}` triggerPools invalid: {e}"),
            }
        })?;
    let player_events = drain_player_events_js(
        ctx,
        &obj,
        PlayerEventSite::Mod,
        "default mod manifest export",
    )
    .map_err(|e| ScriptError::InvalidArgument {
        reason: format!("mod-init: `{source_path}` playerEvents invalid: {e}"),
    })?;

    let defense = drain_defense_vocabulary_js(ctx, &obj).map_err(|error| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` default mod manifest export damage vocabulary invalid: {error}"
        ),
    })?;
    let attack_budgets =
        drain_attack_budgets_js(ctx, &obj).map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export attack budget invalid: {error}"
            ),
        })?;
    let resources =
        drain_resources_js(ctx, &obj).map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export resources invalid: {error}"
            ),
        })?;
    let transactions =
        drain_transactions_js(ctx, &obj).map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export invalid: {error}"
            ),
        })?;
    let player_requests =
        drain_player_requests_js(ctx, &obj).map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export invalid: {error}"
            ),
        })?;
    let factions = drain_friendly_fire_js(
        ctx,
        &obj,
        factions,
        &defense,
        "default mod manifest export",
    )
    .map_err(|error| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` default mod manifest export friendly fire invalid: {error}"
        ),
    })?;
    crate::runtime::register_engine_weapons(&mut entities, &mut entity_faction_names)
        .and_then(|()| {
            crate::runtime::check_entity_defense_references(
                &entities,
                &defense,
                &attack_budgets,
                &resources,
            )
        })
        .and_then(|()| {
            crate::runtime::check_manifest_resource_references(&reactions, &events, &resources)
        })
        .and_then(|()| {
            IncomingTransactions {
                transactions: &transactions,
                entities: &entities,
                defense: &defense,
                resources: &resources,
                reactions: &reactions,
                player_events: &player_events,
            }
            .check()
        })
        .map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export invalid: {error}"
            ),
        })?;
    crate::runtime::check_fluid_status_references(&fluids, &defense).map_err(|error| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` default mod manifest export invalid: {error}"
            ),
        }
    })?;

    let HitDeclarations {
        particles,
        surfaces,
        impact_defaults,
    } = HitDeclarations::drain_js(
        ctx,
        &obj,
        "default mod manifest export",
        &defense,
        &mut entities,
    )
    .map_err(|e| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` default mod manifest export `particles`, `surfaces` or `impact` invalid: {e}"
        ),
    })?;

    Ok(ModManifestResult {
        name,
        id,
        version,
        render,
        movers,
        audio,
        input,
        switching,
        default_weapon_placement,
        dropped_wieldables,
        item_spawns,
        default_viewmodel_motion,
        default_npc_life_states,
        corpse_budget,
        npc_events,
        entities,
        factions,
        sentiment,
        faction_sentiment_decay,
        entity_faction_names,
        ui_trees,
        presentation_templates,
        presentation_overlays,
        theme,
        frontend,
        ui_images,
        loading,
        saves,
        fonts,
        maps,
        fluids,
        ghost_styles,
        particles,
        surfaces,
        impact_defaults,
        reactions,
        crossings,
        events,
        trigger_events,
        trigger_pools,
        player_events,
        store_declarations,
        defense,
        attack_budgets,
        resources,
        transactions,
        player_requests,
    })
}

fn run_staged_mod_init_luau(
    source: &str,
    source_path: &str,
    mod_root: &Path,
    _cfg: &LuauConfig,
    require_tracker: Option<&LuauRequireTracker>,
) -> Result<ModManifestResult, ScriptError> {
    // One mod load: a stance below the co-op floor warns once across every entity.
    let _floor_warnings = crate::data_descriptors::stance_floor_warning_scope();
    let lua = super::luau::build_lua_state_with_require_tracking(
        &[],
        None,
        Some(mod_root),
        require_tracker,
    )?;

    let bytecode =
        mlua::chunk::Compiler::new()
            .compile(source)
            .map_err(|e| ScriptError::ScriptThrew {
                msg: e.to_string(),
                source_name: source_path.to_string(),
            })?;
    let returned = lua
        .load(&bytecode)
        .set_name(source_path)
        .set_mode(mlua::chunk::ChunkMode::Binary)
        .eval::<mlua::Value>()
        .map_err(|e| ScriptError::ScriptThrew {
            msg: format!("returned mod manifest initialization failed: {e}"),
            source_name: source_path.to_string(),
        })?;

    let table = match returned {
        mlua::Value::Table(t) => t,
        mlua::Value::Nil => {
            return Err(ScriptError::InvalidArgument {
                reason: format!("mod-init: `{source_path}` missing returned mod manifest"),
            });
        }
        other => {
            return Err(ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` returned mod manifest must be a table, got {}",
                    other.type_name()
                ),
            });
        }
    };

    let name: String = table
        .get("name")
        .map_err(|e| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest missing `name`: {e}"),
        })?;
    let id: String = table
        .get("id")
        .map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest missing `id`: {error}"
            ),
        })?;
    validate_mod_manifest_id(&id).map_err(|error| ScriptError::InvalidArgument {
        reason: format!("mod-init: `{source_path}` returned mod manifest `id` invalid: {error}"),
    })?;
    let version: String = table
        .get("version")
        .map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest missing `version`: {error}"
            ),
        })?;
    validate_mod_manifest_version(&version).map_err(|error| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` returned mod manifest `version` invalid: {error}"
        ),
    })?;

    let factions = drain_factions_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `factions` invalid: {e}"
            ),
        }
    })?;
    let faction_sentiment_decay = drain_faction_sentiment_decay_lua(
        &table,
        "returned mod manifest",
    )
    .map_err(|e| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` returned mod manifest `factionSentimentDecay` invalid: {e}"
        ),
    })?;
    let factions = factions
        .with_sentiment_decay(faction_sentiment_decay)
        .map_err(|reason| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `factionSentimentDecay` invalid: {reason}"
            ),
        })?;
    let (factions, sentiment) =
        drain_faction_sentiments_lua(&table, factions, "returned mod manifest").map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` returned mod manifest `sentiment` invalid: {e}"
                ),
            }
        })?;
    let (mut entities, mut entity_faction_names) = if table.contains_key("entities").map_err(
        |e| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `entities` lookup failed: {e}"
            ),
        },
    )? {
        let raw: mlua::Value = table
            .get("entities")
            .map_err(|e| ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` returned mod manifest `entities` field could not be read: {e}"
                ),
            })?;
        match raw {
            mlua::Value::Nil => (Vec::new(), Vec::new()),
            mlua::Value::Table(arr) => {
                let len = arr.raw_len();
                let mut out = Vec::with_capacity(len);
                let mut faction_names = Vec::with_capacity(len);
                for i in 1..=(len as i64) {
                    let item: mlua::Value =
                        arr.get(i).map_err(|e| ScriptError::InvalidArgument {
                            reason: format!(
                                "mod-init: `{source_path}` returned mod manifest `entities[{i}]` could not be read: {e}"
                            ),
                        })?;
                    let faction_name = entity_faction_name_from_lua(item.clone()).map_err(|e| {
                        ScriptError::InvalidArgument {
                            reason: format!(
                                "mod-init: `{source_path}` returned mod manifest `entities[{i}].components.faction` invalid: {e}"
                            ),
                        }
                    })?;
                    if let Some(name) = faction_name.as_deref()
                        && factions.resolve_name(name).is_none()
                    {
                        return Err(ScriptError::InvalidArgument {
                            reason: format!(
                                "mod-init: `{source_path}` returned mod manifest `entities[{i}].components.faction` references undeclared faction `{name}`"
                            ),
                        });
                    }
                    let descriptor = super::data_descriptors::entity_descriptor_from_lua(item)
                        .map_err(|e| ScriptError::InvalidArgument {
                            reason: format!(
                                "mod-init: `{source_path}` returned mod manifest `entities[{i}]` invalid: {e}"
                            ),
                    })?;
                    out.push(descriptor);
                    faction_names.push(faction_name);
                }
                (out, faction_names)
            }
            other => {
                return Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` returned mod manifest `entities` field must be an array, got {}",
                        other.type_name()
                    ),
                });
            }
        }
    } else {
        (Vec::new(), Vec::new())
    };

    let (default_npc_life_states, corpse_budget, npc_events) =
        crate::data_descriptors::npc_manifest::drain_npc_mod_lua(&table).map_err(|error| {
            ScriptError::InvalidArgument {
                reason: error.to_string(),
            }
        })?;
    crate::data_descriptors::validate_life_state_name_limit(
        &entities,
        default_npc_life_states.as_ref(),
    )
    .map_err(|error| ScriptError::InvalidArgument {
        reason: format!("mod-init: `{source_path}` invalid life-state names: {error}"),
    })?;

    // UI fields drain via the G1a bridge fns; malformed entries log+skip inside
    // the drains (ui.md §1.1). This is the hot-reload twin of `run_mod_init_luau`.
    let ui_trees = drain_ui_trees_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `uiTrees` invalid: {e}"
            ),
        }
    })?;
    let presentation_templates =
        drain_presentation_templates_lua(&table, "returned mod manifest").map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` returned mod manifest `presentationTemplates` invalid: {e}"
                ),
            }
        })?;
    let presentation_overlays =
        drain_presentation_overlays_lua(&table, "returned mod manifest").map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` returned mod manifest `presentationOverlays` invalid: {e}"
                ),
            }
        })?;
    let theme = drain_theme_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest `theme` invalid: {e}"),
        }
    })?;
    let render = drain_render_profile_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `render` invalid: {e}"
            ),
        }
    })?;
    let movers = drain_mover_defaults_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `movers` invalid: {e}"
            ),
        }
    })?;
    let audio = drain_audio_profile_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest `audio` invalid: {e}"),
        }
    })?;
    let input = drain_input_block_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest `input` invalid: {e}"),
        }
    })?;
    let switching = drain_switching_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `switching` invalid: {e}"
            ),
        }
    })?;
    let dropped_wieldables =
        drain_dropped_wieldables_lua(&table).map_err(|e| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {e}"),
        })?;
    let item_spawns = drain_item_spawns_lua(&table).map_err(|e| ScriptError::InvalidArgument {
        reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {e}"),
    })?;
    let default_weapon_placement = drain_default_weapon_placement_lua(
        &table,
        "returned mod manifest",
    )
    .map_err(|e| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` returned mod manifest `defaultWeaponPlacement` invalid: {e}"
        ),
    })?;
    let default_viewmodel_motion =
        drain_default_viewmodel_motion_lua(&table).map_err(|e| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {e}"),
        })?;
    let frontend = drain_frontend_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `frontend` invalid: {e}"
            ),
        }
    })?;
    let ui_images = drain_ui_images_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `uiImages` invalid: {e}"
            ),
        }
    })?;
    let loading = drain_loading_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `loading` invalid: {e}"
            ),
        }
    })?;
    let saves = drain_saves_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest `saves` invalid: {e}"),
        }
    })?;
    let fonts = drain_fonts_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest `fonts` invalid: {e}"),
        }
    })?;
    let maps = drain_maps_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest `maps` invalid: {e}"),
        }
    })?;
    let fluids = drain_fluids_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `fluids` invalid: {e}"
            ),
        }
    })?;
    let ghost_styles = drain_ghost_styles_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `ghostStyles` invalid: {e}"
            ),
        }
    })?;
    let reactions = drain_global_reactions_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `reactions` invalid: {e}"
            ),
        }
    })?;
    let crossings = drain_global_crossings_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `crossings` invalid: {e}"
            ),
        }
    })?;
    let events = drain_impact_events_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `events` invalid: {e}"
            ),
        }
    })?;
    let store_declarations =
        drain_store_declarations_lua(&table).map_err(|e| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `stores` invalid: {e}"
            ),
        })?;
    let trigger_events =
        drain_mod_trigger_events_lua(&table, "returned mod manifest").map_err(|e| {
            ScriptError::InvalidArgument {
                reason: format!("mod-init: `{source_path}` triggerEvents invalid: {e}"),
            }
        })?;
    let trigger_pools = drain_trigger_pools_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` triggerPools invalid: {e}"),
        }
    })?;
    let player_events =
        drain_player_events_lua(&table, PlayerEventSite::Mod, "returned mod manifest").map_err(
            |e| ScriptError::InvalidArgument {
                reason: format!("mod-init: `{source_path}` playerEvents invalid: {e}"),
            },
        )?;

    let defense =
        drain_defense_vocabulary_lua(&table).map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest damage vocabulary invalid: {error}"
            ),
        })?;
    let attack_budgets =
        drain_attack_budgets_lua(&table).map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest attack budget invalid: {error}"
            ),
        })?;
    let resources = drain_resources_lua(&table).map_err(|error| ScriptError::InvalidArgument {
        reason: format!(
            "mod-init: `{source_path}` returned mod manifest resources invalid: {error}"
        ),
    })?;
    let transactions =
        drain_transactions_lua(&table).map_err(|error| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {error}"),
        })?;
    let player_requests =
        drain_player_requests_lua(&table).map_err(|error| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {error}"),
        })?;
    let factions = drain_friendly_fire_lua(&table, factions, &defense, "returned mod manifest")
        .map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest friendly fire invalid: {error}"
            ),
        })?;
    crate::runtime::register_engine_weapons(&mut entities, &mut entity_faction_names)
        .and_then(|()| {
            crate::runtime::check_entity_defense_references(
                &entities,
                &defense,
                &attack_budgets,
                &resources,
            )
        })
        .and_then(|()| {
            crate::runtime::check_manifest_resource_references(&reactions, &events, &resources)
        })
        .and_then(|()| {
            IncomingTransactions {
                transactions: &transactions,
                entities: &entities,
                defense: &defense,
                resources: &resources,
                reactions: &reactions,
                player_events: &player_events,
            }
            .check()
        })
        .map_err(|error| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {error}"),
        })?;
    crate::runtime::check_fluid_status_references(&fluids, &defense).map_err(|error| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {error}"),
        }
    })?;

    let HitDeclarations {
        particles,
        surfaces,
        impact_defaults,
    } = HitDeclarations::drain_lua(&table, "returned mod manifest", &defense, &mut entities)
        .map_err(|e| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `particles`, `surfaces` or `impact` invalid: {e}"
            ),
        })?;

    Ok(ModManifestResult {
        name,
        id,
        version,
        render,
        movers,
        audio,
        input,
        switching,
        default_weapon_placement,
        dropped_wieldables,
        item_spawns,
        default_viewmodel_motion,
        default_npc_life_states,
        corpse_budget,
        npc_events,
        entities,
        factions,
        sentiment,
        faction_sentiment_decay,
        entity_faction_names,
        ui_trees,
        presentation_templates,
        presentation_overlays,
        theme,
        frontend,
        ui_images,
        loading,
        saves,
        fonts,
        maps,
        fluids,
        ghost_styles,
        particles,
        surfaces,
        impact_defaults,
        reactions,
        crossings,
        events,
        trigger_events,
        trigger_pools,
        player_events,
        store_declarations,
        defense,
        attack_budgets,
        resources,
        transactions,
        player_requests,
    })
}

#[cfg(test)]
#[path = "staged_manifest/defense_manifest_tests.rs"]
mod defense_manifest_tests;
#[cfg(test)]
#[path = "staged_manifest/status_manifest_tests.rs"]
mod status_manifest_tests;

#[cfg(test)]
#[path = "staged_manifest/attack_budget_manifest_tests.rs"]
mod attack_budget_manifest_tests;

#[cfg(test)]
#[path = "staged_manifest/attack_turn_read_tests.rs"]
mod attack_turn_read_tests;

#[cfg(test)]
#[path = "staged_manifest/surface_example_tests.rs"]
mod surface_example_tests;

#[cfg(test)]
#[path = "staged_manifest/seam_surface_example_tests.rs"]
mod seam_surface_example_tests;

#[cfg(test)]
#[path = "staged_manifest/attack_handle_tests.rs"]
mod attack_handle_tests;

#[cfg(test)]
#[path = "staged_manifest/attack_mode_surface_tests.rs"]
mod attack_mode_surface_tests;

#[cfg(test)]
#[path = "staged_manifest/weapon_mount_manifest_tests.rs"]
mod weapon_mount_manifest_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_descriptors::{FontFamilyFiles, ModThemeTokens};
    use crate::runtime::{ModBloomProfile, ModBloomResolution, ModLoading, ModRenderProfile};
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    pub(super) struct TempModRoot(PathBuf);

    impl std::ops::Deref for TempModRoot {
        type Target = Path;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl Drop for TempModRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub(super) fn temp_mod_root(name: &str) -> TempModRoot {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "postretro_staged_manifest_test_{}_{}_{name}",
            std::process::id(),
            n,
        ));
        fs::create_dir_all(&p).unwrap();
        TempModRoot(p)
    }

    fn staged_render_profile(name: &str, entry: &str, source: &str) -> ModRenderProfile {
        let dir = temp_mod_root(name);
        fs::write(dir.join(entry), source).unwrap();
        let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
        let StagedManifestBuildStatus::Built(manifest) = result.status else {
            panic!("expected built staged manifest, got {:?}", result.status);
        };
        manifest.render
    }

    fn assert_send<T: Send>() {}

    #[test]
    fn staged_manifest_output_is_send() {
        assert_send::<StagedManifest>();
        assert_send::<StagedManifestBuildResult>();
    }

    #[test]
    fn staged_manifest_render_profile_snapshot_matches_in_both_runtimes() {
        let js = staged_render_profile(
            "js_render_profile",
            "start-script.js",
            r#"
                globalThis.__postretroModManifest = {
                    name: "RenderMod",
                    id: "render-mod",
                    version: "1",
                    render: {
                        bloom: { resolution: "eighth", pixelated: true },
                        reflections: { style: "smooth" },
                        specular: { style: "smooth" },
                        ghosts: "dither",
                        particles: { pixelsPerMeter: 48 },
                    },
                };
            "#,
        );
        let luau = staged_render_profile(
            "luau_render_profile",
            "start-script.luau",
            r#"
                return {
                    name = "RenderMod",
                    id = "render-mod",
                    version = "1",
                    render = {
                        bloom = { resolution = "eighth", pixelated = true },
                        reflections = { style = "smooth" },
                        specular = { style = "smooth" },
                        ghosts = "dither",
                        particles = { pixelsPerMeter = 48 },
                    },
                }
            "#,
        );
        let expected = ModRenderProfile {
            bloom: ModBloomProfile {
                resolution: ModBloomResolution::Eighth,
                pixelated: true,
            },
            reflections: crate::runtime::ModReflectionProfile {
                style: crate::runtime::ModReflectionStyle::Smooth,
            },
            specular: crate::runtime::ModSpecularProfile {
                style: crate::runtime::ModSpecularStyle::Smooth,
            },
            ghosts: crate::runtime::ModGhostTransparency::Dither,
            particles: crate::runtime::ModParticleProfile {
                pixels_per_meter: 48.0,
            },
        };
        assert_eq!(js, expected);
        assert_eq!(luau, expected);
    }

    #[test]
    fn staged_manifest_malformed_render_fields_degrade_equally() {
        let js = staged_render_profile(
            "js_bad_render_profile",
            "start-script.js",
            r#"
                globalThis.__postretroModManifest = {
                    name: "RenderMod",
                    id: "render-mod",
                    version: "1",
                    render: { bloom: { resolution: "third", pixelated: true } },
                };
            "#,
        );
        let luau = staged_render_profile(
            "luau_bad_render_profile",
            "start-script.luau",
            r#"
                return {
                    name = "RenderMod",
                    id = "render-mod",
                    version = "1",
                    render = { bloom = { resolution = "third", pixelated = true } },
                }
            "#,
        );
        let expected = ModRenderProfile {
            bloom: ModBloomProfile {
                resolution: ModBloomResolution::Half,
                pixelated: true,
            },
            ..ModRenderProfile::default()
        };
        assert_eq!(js, expected);
        assert_eq!(luau, expected);
    }

    fn staged_input_block(
        name: &str,
        entry: &str,
        source: &str,
    ) -> Option<crate::runtime::ModInputBlock> {
        let dir = temp_mod_root(name);
        fs::write(dir.join(entry), source).unwrap();
        let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
        let StagedManifestBuildStatus::Built(manifest) = result.status else {
            panic!("expected built staged manifest, got {:?}", result.status);
        };
        manifest.input
    }

    #[test]
    fn staged_manifest_input_block_snapshot_matches_in_both_runtimes() {
        use crate::runtime::{ModInputBinding, ModInputBlock, ModInputCommand, ModInputGlyphs};

        // The brief's Scripting-surface example through the SDK builders. The
        // entries are listed `jump`, `dash`, `alt_fire`: not command-ID
        // order, so a by-ID sort fails this snapshot.
        let js = staged_input_block(
            "js_input_block",
            "start-script.js",
            r#"
                const altFireHidden = configureCommand("alt_fire", { show: false });
                const dash = configureCommand("dash", {
                    label: "Dash", category: "MOVEMENT", order: 31,
                    keyboardMouse: [{ input: "ShiftLeft", activator: "tap", threshold: 0.2 }],
                    gamepad: [{ input: "left_stick_press", activator: "tap", threshold: 0.2 }],
                });
                const jump = configureCommand("jump", { label: "Jump", category: "MOVEMENT", order: 20 });
                globalThis.__postretroModManifest = defineMod({
                    name: "Neon", id: "acme.neon", version: "1.0.0",
                    input: {
                        commands: [jump, dash, altFireHidden],
                        glyphs: { keyboardMouse: "ui/glyphs/kbm", xbox: "ui/glyphs/xbox",
                                  playstation: "ui/glyphs/ps", nintendo: "ui/glyphs/nx" },
                    },
                });
            "#,
        );
        let luau = staged_input_block(
            "luau_input_block",
            "start-script.luau",
            r#"
                local Postretro = require("postretro")
                local altFireHidden = Postretro.configureCommand("alt_fire", { show = false })
                local dash = Postretro.configureCommand("dash", {
                  label = "Dash", category = "MOVEMENT", order = 31,
                  keyboardMouse = { { input = "ShiftLeft", activator = "tap", threshold = 0.2 } },
                  gamepad = { { input = "left_stick_press", activator = "tap", threshold = 0.2 } },
                })
                local jump = Postretro.configureCommand("jump", { label = "Jump", category = "MOVEMENT", order = 20 })

                return Postretro.defineMod({
                  name = "Neon", id = "acme.neon", version = "1.0.0",
                  input = {
                    commands = { jump, dash, altFireHidden },
                    glyphs = { keyboardMouse = "ui/glyphs/kbm", xbox = "ui/glyphs/xbox",
                               playstation = "ui/glyphs/ps", nintendo = "ui/glyphs/nx" },
                  },
                })
            "#,
        );
        let tap = |input: &str| ModInputBinding {
            input: input.to_string(),
            activator: Some("tap".to_string()),
            threshold: Some(0.2),
        };
        let expected = Some(ModInputBlock {
            commands: vec![
                ModInputCommand {
                    id: "jump".to_string(),
                    position: 1,
                    label: Some("Jump".to_string()),
                    category: Some("MOVEMENT".to_string()),
                    order: Some(20.0),
                    ..ModInputCommand::default()
                },
                ModInputCommand {
                    id: "dash".to_string(),
                    position: 2,
                    label: Some("Dash".to_string()),
                    category: Some("MOVEMENT".to_string()),
                    order: Some(31.0),
                    keyboard_mouse: Some(vec![tap("ShiftLeft")]),
                    gamepad: Some(vec![tap("left_stick_press")]),
                    ..ModInputCommand::default()
                },
                ModInputCommand {
                    id: "alt_fire".to_string(),
                    position: 3,
                    show: Some(false),
                    ..ModInputCommand::default()
                },
            ],
            glyphs: ModInputGlyphs {
                keyboard_mouse: Some("ui/glyphs/kbm".to_string()),
                xbox: Some("ui/glyphs/xbox".to_string()),
                playstation: Some("ui/glyphs/ps".to_string()),
                nintendo: Some("ui/glyphs/nx".to_string()),
            },
        });
        assert_eq!(js, expected);
        assert_eq!(luau, expected);
    }

    #[test]
    fn configure_command_lowers_exactly_the_settings_given_to_the_command_named_first() {
        use crate::runtime::{ModInputBinding, ModInputBlock, ModInputCommand};

        // A visibility-only call, a bindings-only call, and a settings value
        // carrying its own `command` key (past the type checker in TS; any
        // table in Luau), which loses to the first argument. `unlisted` is
        // built and never listed, so it configures nothing. Settings that are
        // not a table degrade to none, and a positional item is dropped, in
        // both runtimes (the drain ignores the keys a TS spread leaves).
        let js = staged_input_block(
            "js_configure_command",
            "start-script.js",
            r#"
                const hidden = configureCommand("alt_fire", { show: false });
                const bound = configureCommand("sprint", { gamepad: [{ input: "left_stick_press" }] });
                const settings = { command: "jump", label: "Use" };
                const renamed = configureCommand("use", settings);
                const unlisted = configureCommand("reload", { label: "Never listed", show: false });
                const bare = configureCommand("crouch");
                const primitive = configureCommand("dash", "ShiftLeft");
                const positional = configureCommand("fire", Object.assign(["oops"], { label: "Fire" }));
                globalThis.__postretroModManifest = defineMod({
                    name: "Builder", id: "builder", version: "1",
                    input: { commands: [hidden, bound, renamed, bare, primitive, positional] },
                });
            "#,
        );
        let luau = staged_input_block(
            "luau_configure_command",
            "start-script.luau",
            r#"
                local Postretro = require("postretro")
                local hidden = Postretro.configureCommand("alt_fire", { show = false })
                local bound = Postretro.configureCommand("sprint", { gamepad = { { input = "left_stick_press" } } })
                local renamed = Postretro.configureCommand("use", { command = "jump", label = "Use" })
                local unlisted = Postretro.configureCommand("reload", { label = "Never listed", show = false })
                local bare = Postretro.configureCommand("crouch")
                local primitive = Postretro.configureCommand("dash", "ShiftLeft" :: any)
                local positional = Postretro.configureCommand("fire", { "oops", label = "Fire" } :: any)
                return Postretro.defineMod({
                  name = "Builder", id = "builder", version = "1",
                  input = { commands = { hidden, bound, renamed, bare, primitive, positional } },
                })
            "#,
        );
        let expected = Some(ModInputBlock {
            commands: vec![
                ModInputCommand {
                    id: "alt_fire".to_string(),
                    position: 1,
                    show: Some(false),
                    ..ModInputCommand::default()
                },
                ModInputCommand {
                    id: "sprint".to_string(),
                    position: 2,
                    gamepad: Some(vec![ModInputBinding {
                        input: "left_stick_press".to_string(),
                        ..ModInputBinding::default()
                    }]),
                    ..ModInputCommand::default()
                },
                ModInputCommand {
                    id: "use".to_string(),
                    position: 3,
                    label: Some("Use".to_string()),
                    ..ModInputCommand::default()
                },
                ModInputCommand {
                    id: "crouch".to_string(),
                    position: 4,
                    ..ModInputCommand::default()
                },
                ModInputCommand {
                    id: "dash".to_string(),
                    position: 5,
                    ..ModInputCommand::default()
                },
                ModInputCommand {
                    id: "fire".to_string(),
                    position: 6,
                    label: Some("Fire".to_string()),
                    ..ModInputCommand::default()
                },
            ],
            ..ModInputBlock::default()
        });
        assert_eq!(js, expected);
        assert_eq!(luau, expected);
    }

    #[test]
    fn staged_manifest_audio_profile_snapshot_matches_in_both_runtimes() {
        use crate::runtime::{ModAttenuation, ModAttenuationCurve, ModAudioProfile, ModGhostAudio};

        let staged_audio = |name: &str, entry: &str, source: &str| {
            let dir = temp_mod_root(name);
            fs::write(dir.join(entry), source).unwrap();
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
            let StagedManifestBuildStatus::Built(manifest) = result.status else {
                panic!("expected built staged manifest, got {:?}", result.status);
            };
            manifest.audio
        };
        let js = staged_audio(
            "js_audio_profile",
            "start-script.js",
            r#"
                globalThis.__postretroModManifest = {
                    name: "AudioMod",
                    id: "audio-mod",
                    version: "1",
                    audio: {
                        attenuation: { minDistance: 1, maxDistance: 25, curve: "quadratic" },
                        ghost: { volume: 0.7, highPassHz: 250, lowPassHz: 3000, drive: 0.3 },
                    },
                };
            "#,
        );
        let luau = staged_audio(
            "luau_audio_profile",
            "start-script.luau",
            r#"
                return {
                    name = "AudioMod",
                    id = "audio-mod",
                    version = "1",
                    audio = {
                        attenuation = { minDistance = 1, maxDistance = 25, curve = "quadratic" },
                        ghost = { volume = 0.7, highPassHz = 250, lowPassHz = 3000, drive = 0.3 },
                    },
                }
            "#,
        );
        let expected = ModAudioProfile {
            attenuation: ModAttenuation {
                min_distance: 1.0,
                max_distance: 25.0,
                curve: ModAttenuationCurve::Quadratic,
            },
            ghost: ModGhostAudio {
                volume: 0.7,
                high_pass_hz: 250.0,
                low_pass_hz: 3000.0,
                drive: 0.3,
            },
        };
        assert_eq!(js, expected);
        assert_eq!(luau, expected);
    }

    #[test]
    fn staged_manifest_build_quickjs_returns_owned_descriptor_data() {
        let dir = temp_mod_root("js_success");
        fs::write(
            dir.join("start-script.js"),
            r#"
            const discarded = defineStore("discarded", {
                value: { type: "number", default: 0 },
            });
            const staged = defineStore("staged", {
                count: { type: "number", default: 1 },
                state: { type: "boolean", default: false },
                declaration: { type: "string", default: "ready" },
            });
            if (staged.count.slot !== "staged.count" || staged.count.kind !== "number") throw new Error("bad count ref");
            if (staged.state.slot !== "staged.state" || staged.state.kind !== "boolean") throw new Error("bad state ref");
            if (staged.declaration.slot !== "staged.declaration" || staged.declaration.kind !== "string") throw new Error("bad declaration ref");
            globalThis.__postretroModManifest = defineMod({
                name: "StagedMod",
                id: "staged-mod",
                version: "1",
                entities: [{ canonicalName: "smoke_pillar" }],
                maps: [{ id: "e1m1", path: "maps/e1m1.prl", name: "Entryway", tags: ["campaign"] }],
                stores: [staged, {
                    namespace: "explicit",
                    schema: { passthrough: { type: "number", default: 0 } },
                }],
            });
            "#,
        )
        .unwrap();

        let result = build_staged_manifest(&dir, 7, &StagedManifestBuildConfig::default());
        assert_eq!(result.generation, 7);
        let StagedManifestBuildStatus::Built(manifest) = result.status else {
            panic!("expected built result, got {:?}", result.status);
        };
        assert_eq!(manifest.name, "StagedMod");
        assert_eq!(manifest.id, "staged-mod");
        assert_eq!(manifest.version, "1");
        assert_eq!(manifest.entities.len(), 2, "its own, and `fists`");
        assert_eq!(manifest.maps.len(), 1);
        assert_eq!(manifest.maps[0].id, "e1m1");
        assert_eq!(manifest.maps[0].path, "maps/e1m1.prl");
        assert!(manifest.ui_trees.is_empty());
        assert_eq!(manifest.theme, ModThemeTokens::default());
        assert_eq!(manifest.store_declarations.len(), 2);
        let staged_store = manifest
            .store_declarations
            .iter()
            .find(|declaration| declaration.namespace == "staged")
            .expect("registered handle resolves to its declaration");
        assert_eq!(
            staged_store.records.len(),
            3,
            "schema keys named `state` and `declaration` remain store slots"
        );
        assert!(
            manifest
                .store_declarations
                .iter()
                .any(|declaration| declaration.namespace == "explicit"),
            "an explicit declaration passes through defineMod unchanged"
        );
        assert!(
            manifest
                .store_declarations
                .iter()
                .all(|declaration| declaration.namespace != "discarded"),
            "an unreturned store handle does not register a declaration"
        );
        assert_eq!(
            manifest.entities[0].canonical_name.as_deref(),
            Some("smoke_pillar")
        );
        assert_eq!(manifest.dependency_paths.len(), 1);
    }

    #[test]
    fn staged_manifest_parses_named_factions_in_both_runtimes() {
        for (runtime, entry, source) in [
            (
                "QuickJS",
                "start-script.js",
                r#"
                    globalThis.__postretroModManifest = {
                        name: "Factions",
                        id: "factions",
                        version: "1",
                        factions: [{ name: "cabal" }, { name: "resistance" }],
                        entities: [
                            { canonicalName: "cabal_grunt", components: { faction: "cabal" } },
                            { canonicalName: "resistance_guard", components: { faction: "resistance" } },
                        ],
                    };
                "#,
            ),
            (
                "Luau",
                "start-script.luau",
                r#"
                    return {
                        name = "Factions",
                        id = "factions",
                        version = "1",
                        factions = {{ name = "cabal" }, { name = "resistance" }},
                        entities = {
                            { canonicalName = "cabal_grunt", components = { faction = "cabal" } },
                            { canonicalName = "resistance_guard", components = { faction = "resistance" } },
                        },
                    }
                "#,
            ),
        ] {
            let dir = temp_mod_root(&format!("named_factions_{runtime}"));
            fs::write(dir.join(entry), source).expect("faction fixture should be written");
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
            let StagedManifestBuildStatus::Built(manifest) = result.status else {
                panic!(
                    "expected {runtime} faction manifest to build: {:?}",
                    result.diagnostics
                );
            };

            assert_eq!(manifest.factions.index_for_name("cabal"), Some(2.0));
            assert_eq!(manifest.factions.index_for_name("resistance"), Some(3.0));
            assert!(manifest.faction_sentiment_decay.abs() <= f32::EPSILON);
            assert!(manifest.factions.faction_sentiment_decay().abs() <= f32::EPSILON);
            let named = |name: &str| Some(name.to_string());
            assert_eq!(
                manifest.entity_faction_names,
                [named("cabal"), named("resistance"), None],
                "one row an entity, the engine's `fists` last"
            );
            assert!(
                manifest
                    .entities
                    .iter()
                    .all(|descriptor| descriptor.faction.is_none()),
                "{runtime} parsing must retain names until atomic manifest commit"
            );
        }
    }

    #[test]
    fn staged_manifest_resolves_directional_faction_sentiment_in_both_runtimes() {
        for (runtime, entry, source) in [
            (
                "QuickJS",
                "start-script.js",
                r#"
                    globalThis.__postretroModManifest = {
                        name: "Sentiment", id: "sentiment", version: "1",
                        factions: [{ name: "cabal" }, { name: "resistance" }],
                        factionSentimentDecay: 0.1,
                        sentiment: [sentiment("cabal", "resistance", {
                            sentiment: -0.75, tolerance: 0.25, decay: 0.25,
                        })],
                    };
                "#,
            ),
            (
                "Luau",
                "start-script.luau",
                r#"
                    local Combat = require("postretro/combat")
                    return {
                        name = "Sentiment", id = "sentiment", version = "1",
                        factions = {{ name = "cabal" }, { name = "resistance" }},
                        factionSentimentDecay = 0.1,
                        sentiment = {Combat.sentiment("cabal", "resistance", {
                            sentiment = -0.75, tolerance = 0.25, decay = 0.25,
                        })},
                    }
                "#,
            ),
        ] {
            let dir = temp_mod_root(&format!("directional_sentiment_{runtime}"));
            fs::write(dir.join(entry), source).expect("sentiment fixture should be written");
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
            let StagedManifestBuildStatus::Built(manifest) = result.status else {
                panic!(
                    "expected {runtime} sentiment manifest to build: {:?}",
                    result.diagnostics
                );
            };

            assert_eq!(manifest.factions.sentiment(2.0, 3.0), -0.75);
            assert_eq!(manifest.factions.tolerance(2.0, 3.0), Some(0.25));
            assert!((manifest.faction_sentiment_decay - 0.1).abs() <= f32::EPSILON);
            assert!((manifest.factions.faction_sentiment_decay() - 0.1).abs() <= f32::EPSILON);
            assert!((manifest.factions.sentiment_decay(2.0, 3.0) - 0.25).abs() <= f32::EPSILON);
            assert!((manifest.factions.sentiment_decay(3.0, 2.0) - 0.1).abs() <= f32::EPSILON);
            assert_eq!(manifest.sentiment.len(), 1);
            assert_eq!(manifest.sentiment[0].from_faction, "cabal");
            assert_eq!(manifest.sentiment[0].to_faction, "resistance");
            assert_eq!(manifest.sentiment[0].sentiment, -0.75);
            assert_eq!(manifest.sentiment[0].tolerance, Some(0.25));
            let decay = manifest.sentiment[0]
                .decay
                .expect("fixture authors a per-pair decay override");
            assert!((decay - 0.25).abs() <= f32::EPSILON);
            assert_eq!(
                manifest.factions.sentiment(3.0, 2.0),
                -1.0,
                "the unlisted reverse pair keeps the compatibility default"
            );
        }
    }

    #[test]
    fn staged_manifest_carries_archetype_tolerance_in_both_runtimes() {
        for (runtime, entry, source) in [
            (
                "QuickJS",
                "start-script.js",
                r#"
                    globalThis.__postretroModManifest = {
                        name: "Tolerance", id: "tolerance", version: "1",
                        entities: [{ canonicalName: "low_tolerance_grunt", components: { tolerance: 2.5 } }],
                    };
                "#,
            ),
            (
                "Luau",
                "start-script.luau",
                r#"
                    return {
                        name = "Tolerance", id = "tolerance", version = "1",
                        entities = {{ canonicalName = "low_tolerance_grunt", components = { tolerance = 2.5 } }},
                    }
                "#,
            ),
        ] {
            let dir = temp_mod_root(&format!("archetype_tolerance_{runtime}"));
            fs::write(dir.join(entry), source).expect("tolerance fixture should be written");
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
            let StagedManifestBuildStatus::Built(manifest) = result.status else {
                panic!(
                    "expected {runtime} tolerance manifest to build: {:?}",
                    result.diagnostics
                );
            };
            let tolerance = manifest.entities[0]
                .tolerance
                .expect("archetype tolerance survives manifest parsing");
            assert!(
                (tolerance - 2.5).abs() <= f32::EPSILON,
                "expected 2.5, got {tolerance}"
            );
        }
    }

    #[test]
    fn staged_manifest_carries_friendly_fire_rows_in_both_runtimes() {
        for (runtime, entry, source) in [
            (
                "QuickJS",
                "start-script.js",
                r#"
                    globalThis.__postretroModManifest = {
                        name: "Allegiance", id: "allegiance", version: "1",
                        factions: [{ name: "drones" }, { name: "raiders" }],
                        friendlyFire: [{ fromFaction: "drones", toFaction: "raiders", damage: 0.5 }],
                        friendlyFireDefaults: { sameFaction: { damage: 1 } },
                    };
                "#,
            ),
            (
                "Luau",
                "start-script.luau",
                r#"
                    return {
                        name = "Allegiance", id = "allegiance", version = "1",
                        factions = { { name = "drones" }, { name = "raiders" } },
                        friendlyFire = { { fromFaction = "drones", toFaction = "raiders", damage = 0.5 } },
                        friendlyFireDefaults = { sameFaction = { damage = 1 } },
                    }
                "#,
            ),
        ] {
            let dir = temp_mod_root(&format!("friendly_fire_{runtime}"));
            fs::write(dir.join(entry), source).expect("friendly-fire fixture should be written");
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
            let StagedManifestBuildStatus::Built(manifest) = result.status else {
                panic!(
                    "expected {runtime} friendly-fire manifest to build: {:?}",
                    result.diagnostics
                );
            };
            assert_eq!(manifest.factions.friendly_fire_row(2.0, 3.0).damage(), 0.5);
            assert_eq!(manifest.factions.friendly_fire_row(2.0, 2.0).damage(), 1.0);
        }
    }

    #[test]
    fn staged_manifest_rejects_undeclared_sentiment_factions_in_both_runtimes() {
        for (runtime, entry, source) in [
            (
                "QuickJS",
                "start-script.js",
                r#"
                    globalThis.__postretroModManifest = {
                        name: "Sentiment", id: "sentiment", version: "1",
                        factions: [{ name: "cabal" }],
                        sentiment: [{
                            fromFaction: "cabal", toFaction: "missing",
                            sentiment: -1, tolerance: 0,
                        }],
                    };
                "#,
            ),
            (
                "Luau",
                "start-script.luau",
                r#"
                    return {
                        name = "Sentiment", id = "sentiment", version = "1",
                        factions = {{ name = "cabal" }},
                        sentiment = {{
                            fromFaction = "cabal", toFaction = "missing",
                            sentiment = -1, tolerance = 0,
                        }},
                    }
                "#,
            ),
        ] {
            let dir = temp_mod_root(&format!("undeclared_sentiment_{runtime}"));
            fs::write(dir.join(entry), source)
                .expect("invalid sentiment fixture should be written");
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());

            assert_eq!(result.status, StagedManifestBuildStatus::Failed);
            assert!(
                result.diagnostics.iter().any(|diagnostic| {
                    diagnostic
                        .message
                        .contains("sentiment references undeclared to faction `missing`")
                }),
                "{runtime} must reject unresolved sentiment names: {:?}",
                result.diagnostics
            );
        }
    }

    #[test]
    fn staged_manifest_rejects_undeclared_entity_faction_in_both_runtimes() {
        for (runtime, entry, source) in [
            (
                "QuickJS",
                "start-script.js",
                r#"
                    globalThis.__postretroModManifest = {
                        name: "Factions", id: "factions", version: "1",
                        entities: [{ canonicalName: "missing", components: { faction: "missing" } }],
                    };
                "#,
            ),
            (
                "Luau",
                "start-script.luau",
                r#"
                    return {
                        name = "Factions", id = "factions", version = "1",
                        entities = {{ canonicalName = "missing", components = { faction = "missing" } }},
                    }
                "#,
            ),
        ] {
            let dir = temp_mod_root(&format!("undeclared_faction_{runtime}"));
            fs::write(dir.join(entry), source).expect("invalid faction fixture should be written");
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());

            assert_eq!(result.status, StagedManifestBuildStatus::Failed);
            assert!(
                result
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains("undeclared faction `missing`")),
                "{runtime} must reject unresolved faction names: {:?}",
                result.diagnostics
            );
        }
    }

    #[test]
    fn staged_manifest_requires_define_mod_for_flat_store_handles() {
        for (runtime, entry, source) in [
            (
                "QuickJS",
                "start-script.js",
                r#"
                const store = defineStore("raw", { value: { type: "number", default: 0 } });
                globalThis.__postretroModManifest = {
                    name: "Raw Store",
                    id: "raw-store",
                    version: "1",
                    stores: [store],
                };
                "#,
            ),
            (
                "Luau",
                "start-script.luau",
                r#"
                local store = defineStore("raw", { value = { type = "number", default = 0 } })
                return {
                    name = "Raw Store",
                    id = "raw-store",
                    version = "1",
                    stores = { store },
                }
                "#,
            ),
        ] {
            let dir = temp_mod_root(&format!("flat_store_without_define_mod_{runtime}"));
            fs::write(dir.join(entry), source).unwrap();

            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
            assert_eq!(result.status, StagedManifestBuildStatus::Failed);
            assert!(
                result
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.severity
                        == StagedManifestDiagnosticSeverity::Error
                        && diagnostic.message.contains("requires `namespace`")),
                "raw {runtime} store handle should reach the declaration drain unresolved: {:?}",
                result.diagnostics
            );
        }
    }

    #[test]
    fn staged_manifest_worker_builds_successful_snapshot() {
        let dir = temp_mod_root("worker_success");
        fs::write(
            dir.join("start-script.js"),
            r#"
            globalThis.__postretroModManifest = {
                name: "WorkerBuilt",
                id: "worker-built",
                version: "1",
                entities: [{ canonicalName: "worker_grunt" }],
            };
            "#,
        )
        .unwrap();

        let mut lane = StagedManifestBuildLane::new();
        let generation = lane
            .enqueue(dir.0.clone(), StagedManifestBuildConfig::default())
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut result = None;
        while Instant::now() < deadline {
            result = lane
                .poll_completed()
                .into_iter()
                .find(|r| r.generation == generation);
            if result.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let result = result.expect("worker should complete successful staged build");
        let StagedManifestBuildStatus::Built(manifest) = result.status else {
            panic!("expected worker built result, got {:?}", result.status);
        };
        assert_eq!(manifest.name, "WorkerBuilt");
        assert_eq!(manifest.entities.len(), 2, "its own, and `fists`");
        assert_eq!(
            manifest.entities[0].canonical_name.as_deref(),
            Some("worker_grunt")
        );
    }

    #[test]
    fn staged_manifest_build_luau_reports_entry_and_required_dependencies() {
        let dir = temp_mod_root("luau_dependencies");
        fs::create_dir_all(dir.join("actors")).unwrap();
        fs::create_dir_all(dir.join("data")).unwrap();
        fs::write(
            dir.join("actors/player.luau"),
            "return { descriptor = { canonicalName = 'player' } }\n",
        )
        .unwrap();
        fs::write(
            dir.join("actors/weapons.luau"),
            "return { descriptor = { canonicalName = 'pulse_rifle' } }\n",
        )
        .unwrap();
        fs::write(
            dir.join("data/level.luau"),
            "local ignored = require('../actors/player')\nreturn {}\n",
        )
        .unwrap();
        fs::write(
            dir.join("start-script.luau"),
            r#"
            local player = require("./actors/player")
            local player_again = require("./actors/player.luau")
            local weapons = require("actors/weapons")
            local staged = defineStore("staged", {
                count = { type = "number", default = 1 },
            })
            assert(staged.count.slot == "staged.count")
            assert(staged.count.kind == "number")
            return defineMod({
                name = "LuauDeps",
                id = "luau-deps",
                version = "1",
                stores = { staged },
                entities = {
                    player.descriptor,
                    player_again.descriptor,
                    weapons.descriptor,
                },
            })
            "#,
        )
        .unwrap();

        let result = build_staged_manifest(&dir, 11, &StagedManifestBuildConfig::default());
        let StagedManifestBuildStatus::Built(manifest) = result.status else {
            panic!("expected built result, got {:?}", result.status);
        };

        let expected = vec![
            dir.join("actors/player.luau").canonicalize().unwrap(),
            dir.join("actors/weapons.luau").canonicalize().unwrap(),
            dir.join("start-script.luau").canonicalize().unwrap(),
        ];
        assert_eq!(manifest.name, "LuauDeps");
        assert_eq!(manifest.id, "luau-deps");
        assert_eq!(manifest.version, "1");
        assert_eq!(manifest.store_declarations.len(), 1);
        assert_eq!(manifest.dependency_paths, expected);
        assert!(
            !manifest
                .dependency_paths
                .contains(&dir.join("data/level.luau").canonicalize().unwrap()),
            "data-script files must not enter mod-init dependency output"
        );
    }

    #[test]
    fn staged_manifest_build_luau_excludes_virtual_sdk_modules_from_dependencies() {
        let dir = temp_mod_root("luau_virtual_dependencies");
        fs::create_dir_all(dir.join("helpers")).unwrap();
        fs::create_dir_all(dir.join("postretro")).unwrap();
        fs::write(
            dir.join("helpers/entity.luau"),
            "return { descriptor = { canonicalName = 'virtual_dep_entity' } }\n",
        )
        .unwrap();
        fs::write(
            dir.join("postretro.luau"),
            r#"error("shadow postretro.luau was read")"#,
        )
        .unwrap();
        fs::write(
            dir.join("postretro/ui.luau"),
            r#"error("shadow postretro/ui.luau was read")"#,
        )
        .unwrap();
        fs::write(
            dir.join("postretro/audio.luau"),
            r#"error("shadow postretro/audio.luau was read")"#,
        )
        .unwrap();
        fs::write(
            dir.join("postretro/combat.luau"),
            r#"error("shadow postretro/combat.luau was read")"#,
        )
        .unwrap();
        fs::write(
            dir.join("start-script.luau"),
            r#"
            local root = require("postretro")
            local UI = require("postretro/ui")
            local Audio = require("postretro/audio")
            local Combat = require("postretro/combat")
            assert(Audio.setGhostAudio({ volume = 0.5 }).primitive == "setGhostAudio", "Audio.setGhostAudio must be the SDK builder")
            assert(root.setGhostAudio == nil, "root module must not expose setGhostAudio")
            local helper = require("./helpers/entity")
            assert(root.shadow == nil, "mod-root postretro.luau shadowed the engine module")
            assert(UI.shadow == nil, "mod-root postretro/ui.luau shadowed the engine module")
            assert(UI.Text({ content = "staged" }).kind == "text", "UI.Text must be the SDK factory")
            assert(UI.getGameState().player.health.slot == "player.health", "UI getGameState must expose refs")
            assert(root.Text == nil, "root module must not expose UI factories")
            assert(root.showDialog == nil, "root module must not expose UI reactions")
            assert(root.defineFaction == nil, "root module must not expose defineFaction")
            local stagedFaction = Combat.defineFaction("staged")
            assert(stagedFaction.name == "staged", "Combat.defineFaction must build a faction descriptor")
            return {
                name = "VirtualDeps",
                id = "virtual-deps",
                version = "1",
                factions = { stagedFaction },
                entities = { helper.descriptor },
            }
            "#,
        )
        .unwrap();

        let result = build_staged_manifest(&dir, 13, &StagedManifestBuildConfig::default());
        let StagedManifestBuildStatus::Built(manifest) = result.status else {
            panic!("expected built result, got {:?}", result.status);
        };

        let expected = vec![
            dir.join("helpers/entity.luau").canonicalize().unwrap(),
            dir.join("start-script.luau").canonicalize().unwrap(),
        ];
        assert_eq!(manifest.name, "VirtualDeps");
        assert_eq!(manifest.factions.index_for_name("staged"), Some(2.0));
        assert_eq!(manifest.entities.len(), 2, "its own, and `fists`");
        assert_eq!(
            manifest.entities[0].canonical_name.as_deref(),
            Some("virtual_dep_entity")
        );
        assert_eq!(
            manifest.dependency_paths, expected,
            "staged Luau deps must include authored files only"
        );
        assert!(
            !manifest
                .dependency_paths
                .iter()
                .any(|path| path.ends_with("postretro")
                    || path.ends_with("postretro/ui")
                    || path.ends_with("postretro/audio")
                    || path.ends_with("postretro/combat")),
            "virtual module names must not be recorded as dependency paths"
        );
        assert!(
            !manifest
                .dependency_paths
                .contains(&dir.join("postretro/ui.luau").canonicalize().unwrap()),
            "shadow file for postretro/ui must not enter dependency output"
        );
        assert!(
            !manifest
                .dependency_paths
                .contains(&dir.join("postretro/audio.luau").canonicalize().unwrap()),
            "shadow file for postretro/audio must not enter dependency output"
        );
        assert!(
            !manifest
                .dependency_paths
                .contains(&dir.join("postretro/combat.luau").canonicalize().unwrap()),
            "shadow file for postretro/combat must not enter dependency output"
        );
        assert!(
            !manifest
                .dependency_paths
                .contains(&dir.join("postretro.luau").canonicalize().unwrap()),
            "shadow file for postretro must not enter dependency output"
        );
    }

    #[test]
    fn staged_manifest_build_retains_ui_trees_and_theme_snapshot() {
        let dir = temp_mod_root("js_ui_theme_snapshot");
        fs::write(
            dir.join("start-script.js"),
            r#"
            globalThis.__postretroModManifest = {
                name: "UiSnapshot",
                id: "ui-snapshot",
                version: "1",
                uiTrees: [
                    { name: "hud", alwaysOn: true,
                      tree: { anchor: "topLeft", offset: [0.0, 0.0],
                              root: { kind: "spacer", flexGrow: 1.0 } } },
                ],
                theme: {
                    colors: { critical: [0.2, 0.3, 0.4, 1.0] },
                    spacing: { m: 12.0 },
                },
                frontend: {
                    menuTree: "mainMenu",
                    backgroundLevel: "menu_backdrop",
                    camera: { position: [4.0, 2.0, 8.0], yaw: -0.6, pitch: -0.1 },
                },
            };
            "#,
        )
        .unwrap();

        let result = build_staged_manifest(&dir, 17, &StagedManifestBuildConfig::default());
        let StagedManifestBuildStatus::Built(manifest) = result.status else {
            panic!("expected built result, got {:?}", result.status);
        };
        assert_eq!(manifest.ui_trees.len(), 1);
        assert_eq!(manifest.ui_trees[0].name, "hud");
        assert!(manifest.ui_trees[0].always_on);
        assert_eq!(manifest.theme.colors["critical"], [0.2, 0.3, 0.4, 1.0]);
        assert_eq!(manifest.theme.spacing["m"], 12.0);
        let frontend = manifest.frontend.as_ref().expect("frontend snapshot");
        assert_eq!(frontend.menu_tree, "mainMenu");
        assert_eq!(frontend.background_level.as_deref(), Some("menu_backdrop"));
        assert_eq!(frontend.camera.position, [4.0, 2.0, 8.0]);
        assert_eq!(frontend.camera.yaw, -0.6);
        assert_eq!(frontend.camera.pitch, -0.1);
    }

    /// Build one staged manifest from `source` and return its loading-screen
    /// fields, so each VM's staged path is checked against the same values.
    fn staged_loading_fields(
        name: &str,
        file: &str,
        source: &str,
    ) -> (BTreeMap<String, String>, ModLoading, Vec<Vec<String>>) {
        let dir = temp_mod_root(name);
        fs::write(dir.join(file), source).unwrap();
        let result = build_staged_manifest(&dir, 3, &StagedManifestBuildConfig::default());
        let StagedManifestBuildStatus::Built(manifest) = result.status else {
            panic!("expected built result, got {:?}", result.status);
        };
        let manifest = *manifest;
        let pools = manifest
            .maps
            .into_iter()
            .map(|map| map.loading_tree)
            .collect();
        (manifest.ui_images, manifest.loading, pools)
    }

    #[test]
    fn staged_manifest_build_carries_loading_and_ui_images_in_both_vms() {
        let js = staged_loading_fields(
            "js_loading_fields",
            "start-script.js",
            r#"
                globalThis.__postretroModManifest = {
                    name: "LoadingMod",
                    id: "loading-mod",
                    version: "1",
                    uiImages: { "art/logo": "ui/logo.png", "engine/splashLogo": "ui/x.png" },
                    loading: { tree: ["loadA", "loadB"] },
                    maps: [
                        { id: "e1m1", path: "maps/e1m1.prl", name: "Entry", loadingTree: "loadC" },
                    ],
                };
            "#,
        );
        let luau = staged_loading_fields(
            "luau_loading_fields",
            "start-script.luau",
            r#"
                return {
                    name = "LoadingMod",
                    id = "loading-mod",
                    version = "1",
                    uiImages = { ["art/logo"] = "ui/logo.png", ["engine/splashLogo"] = "ui/x.png" },
                    loading = { tree = { "loadA", "loadB" } },
                    maps = {
                        { id = "e1m1", path = "maps/e1m1.prl", name = "Entry", loadingTree = "loadC" },
                    },
                }
            "#,
        );
        let expected = (
            BTreeMap::from([("art/logo".to_string(), "ui/logo.png".to_string())]),
            ModLoading {
                tree: vec!["loadA".to_string(), "loadB".to_string()],
            },
            vec![vec!["loadC".to_string()]],
        );
        assert_eq!(js, expected);
        assert_eq!(luau, expected);
    }

    // The run-scope rule through the SDK builders in both VMs: `persist: "run"`
    // lands in the declaration's run-scoped set on a global slot and fails the
    // build on a per-owner one, naming the slot. The `saves` block rides the
    // same manifest drain.
    #[test]
    fn staged_manifest_carries_run_scope_and_saves_in_both_vms() {
        let accepted = [
            (
                "start-script.js",
                r#"
                const run = defineStore("run", {
                    generatorOn: { type: "boolean", default: false, persist: "run" },
                    episode2: { type: "boolean", default: false, persist: true },
                    xp: { type: "number", default: 0, perOwner: true, persist: true },
                });
                globalThis.__postretroModManifest = defineMod({
                    name: "Saves", id: "saves", version: "1",
                    saves: { characterSlots: 4, runSlots: 3 },
                    stores: [run],
                });
                "#,
            ),
            (
                "start-script.luau",
                r#"
                local run = defineStore("run", {
                    generatorOn = { type = "boolean", default = false, persist = "run" },
                    episode2 = { type = "boolean", default = false, persist = true },
                    xp = { type = "number", default = 0, perOwner = true, persist = true },
                })
                return defineMod({
                    name = "Saves", id = "saves", version = "1",
                    saves = { characterSlots = 4, runSlots = 3 },
                    stores = { run },
                })
                "#,
            ),
        ];
        for (file, source) in accepted {
            let dir = temp_mod_root(&format!("run_scope_accepted_{file}"));
            fs::write(dir.join(file), source).unwrap();
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
            let StagedManifestBuildStatus::Built(manifest) = result.status else {
                panic!(
                    "{file}: expected built result, got {:?}",
                    result.diagnostics
                );
            };
            assert_eq!(
                crate::store_identity::run_scoped_slot_names(&manifest.store_declarations),
                std::collections::BTreeSet::from(["run.generatorOn".to_string()]),
                "{file}"
            );
            assert_eq!(
                manifest.saves,
                Some(crate::runtime::SavesManifest {
                    character_slots: 4,
                    run_slots: 3,
                }),
                "{file}"
            );
        }

        let refused = [
            (
                "start-script.js",
                r#"
                const hero = defineStore("hero", {
                    runXp: { type: "number", default: 0, perOwner: true, persist: "run" },
                });
                globalThis.__postretroModManifest = defineMod({
                    name: "Saves", id: "saves", version: "1", stores: [hero],
                });
                "#,
            ),
            (
                "start-script.luau",
                r#"
                local hero = defineStore("hero", {
                    runXp = { type = "number", default = 0, perOwner = true, persist = "run" },
                })
                return defineMod({ name = "Saves", id = "saves", version = "1", stores = { hero } })
                "#,
            ),
        ];
        for (file, source) in refused {
            let dir = temp_mod_root(&format!("run_scope_refused_{file}"));
            fs::write(dir.join(file), source).unwrap();
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
            assert_eq!(result.status, StagedManifestBuildStatus::Failed, "{file}");
            assert!(
                result.diagnostics.iter().any(|diagnostic| {
                    diagnostic.severity == StagedManifestDiagnosticSeverity::Error
                        && diagnostic.message.contains("runXp")
                        && diagnostic.message.contains("`persist: \"run\"`")
                }),
                "{file}: per-owner run scope must be refused naming the slot: {:?}",
                result.diagnostics
            );
        }
    }

    #[test]
    fn staged_manifest_build_failure_returns_diagnostics() {
        let dir = temp_mod_root("js_failure");
        fs::write(
            dir.join("start-script.js"),
            "globalThis.__postretroModManifest = {};\n",
        )
        .unwrap();

        let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
        assert_eq!(result.status, StagedManifestBuildStatus::Failed);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.severity == StagedManifestDiagnosticSeverity::Error
                    && d.message.contains("name")),
            "expected missing-name diagnostic, got {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn staged_manifest_identity_accepts_bare_id_and_arbitrary_nonempty_version_in_both_runtimes() {
        for (runtime, entry, source) in [
            (
                "QuickJS",
                "start-script.js",
                "globalThis.__postretroModManifest = { name: 'Dev', id: 'dev', version: 'build 4 / not semver' };",
            ),
            (
                "Luau",
                "start-script.luau",
                "return { name = 'Dev', id = 'dev', version = 'build 4 / not semver' }",
            ),
        ] {
            let dir = temp_mod_root(&format!("identity_valid_{runtime}"));
            fs::write(dir.join(entry), source).unwrap();
            let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());

            let StagedManifestBuildStatus::Built(manifest) = result.status else {
                panic!(
                    "expected valid {runtime} staged manifest, got {:?}",
                    result.diagnostics
                );
            };
            assert_eq!(manifest.id, "dev");
            assert_eq!(manifest.version, "build 4 / not semver");
        }
    }

    #[test]
    fn staged_manifest_identity_rejects_required_field_errors_in_both_runtimes() {
        for (label, js_manifest, luau_manifest, expected_field) in [
            (
                "missing id",
                "{ name: 'Dev', version: '1' }".to_string(),
                "{ name = 'Dev', version = '1' }".to_string(),
                "missing `id`",
            ),
            (
                "missing version",
                "{ name: 'Dev', id: 'dev' }".to_string(),
                "{ name = 'Dev', id = 'dev' }".to_string(),
                "missing `version`",
            ),
            (
                "empty id",
                "{ name: 'Dev', id: '', version: '1' }".to_string(),
                "{ name = 'Dev', id = '', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "65-byte id",
                format!("{{ name: 'Dev', id: '{}', version: '1' }}", "a".repeat(65)),
                format!(
                    "{{ name = 'Dev', id = '{}', version = '1' }}",
                    "a".repeat(65)
                ),
                "`id` invalid",
            ),
            (
                "non-ascii id",
                "{ name: 'Dev', id: 'déf', version: '1' }".to_string(),
                "{ name = 'Dev', id = 'déf', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "disallowed id character",
                "{ name: 'Dev', id: 'bad/id', version: '1' }".to_string(),
                "{ name = 'Dev', id = 'bad/id', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "empty version",
                "{ name: 'Dev', id: 'dev', version: '' }".to_string(),
                "{ name = 'Dev', id = 'dev', version = '' }".to_string(),
                "`version` invalid",
            ),
        ] {
            for (runtime, entry, source) in [
                (
                    "QuickJS",
                    "start-script.js",
                    format!("globalThis.__postretroModManifest = {js_manifest};"),
                ),
                (
                    "Luau",
                    "start-script.luau",
                    format!("return {luau_manifest}"),
                ),
            ] {
                let dir = temp_mod_root(&format!("identity_{label}_{runtime}"));
                fs::write(dir.join(entry), source).unwrap();
                let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());

                assert_eq!(result.status, StagedManifestBuildStatus::Failed);
                assert!(
                    result
                        .diagnostics
                        .iter()
                        .any(|diagnostic| diagnostic.severity
                            == StagedManifestDiagnosticSeverity::Error
                            && diagnostic.message.contains(expected_field)),
                    "{label} {runtime} staged diagnostic must name the invalid field: {:?}",
                    result.diagnostics
                );
            }
        }
    }

    #[test]
    fn staged_manifest_build_quickjs_undefined_default_export_is_non_object() {
        let dir = temp_mod_root("js_undefined_manifest");
        fs::write(
            dir.join("start-script.js"),
            "globalThis.__postretroModManifest = undefined;\n",
        )
        .unwrap();

        let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
        assert_eq!(result.status, StagedManifestBuildStatus::Failed);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.severity == StagedManifestDiagnosticSeverity::Error
                    && d.message.contains("object")
                    && !d.message.contains("missing")),
            "expected non-object diagnostic, got {:?}",
            result.diagnostics
        );
    }

    // Regression: the staged runtime kept the QuickJS default stack limit, which
    // overflows the main thread before the script can throw. The thread here has
    // what the engine leaves of the 1 MiB on Windows.
    #[test]
    fn staged_manifest_build_reports_recursive_start_script() {
        let dir = temp_mod_root("js_recursive_manifest");
        fs::write(
            dir.join("start-script.js"),
            "function f() { return f(); }\nglobalThis.__postretroModManifest = f();\n",
        )
        .unwrap();

        let mod_root = dir.0.clone();
        let result = thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || {
                build_staged_manifest(&mod_root, 1, &StagedManifestBuildConfig::default())
            })
            .unwrap()
            .join()
            .expect("staged build returns after recursion");
        assert_eq!(result.status, StagedManifestBuildStatus::Failed);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.message.contains("Maximum call stack size exceeded")),
            "expected a stack-limit diagnostic, got {:?}",
            result.diagnostics
        );
    }

    #[cfg(unix)]
    #[test]
    fn staged_manifest_build_luau_fails_when_require_resolves_outside_mod_root() {
        use std::os::unix::fs::symlink;

        let dir = temp_mod_root("luau_outside_root");
        let outside = temp_mod_root("luau_outside_target");
        fs::write(outside.join("module.luau"), "return {}\n").unwrap();
        symlink(outside.join("module.luau"), dir.join("linked.luau")).unwrap();
        fs::write(
            dir.join("start-script.luau"),
            r#"
            local linked = require("./linked")
            return { name = "Escaped" }
            "#,
        )
        .unwrap();

        let result = build_staged_manifest(&dir, 12, &StagedManifestBuildConfig::default());
        assert_eq!(result.status, StagedManifestBuildStatus::Failed);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.severity == StagedManifestDiagnosticSeverity::Error
                    && d.message.contains("outside mod root")),
            "expected outside-root diagnostic, got {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn staged_manifest_lane_coalesces_pending_generations() {
        let first = temp_mod_root("lane_first");
        fs::write(
            first.join("start-script.js"),
            "globalThis.__postretroModManifest = { name: 'First', id: 'first', version: '1' };\n",
        )
        .unwrap();
        let latest = temp_mod_root("lane_latest");
        fs::write(
            latest.join("start-script.js"),
            "globalThis.__postretroModManifest = { name: 'Latest', id: 'latest', version: '1' };\n",
        )
        .unwrap();

        // Regression: the worker could start generation 2 before generation 3
        // was queued, so that generation was never actually pending to coalesce.
        let (request_tx, request_rx) = mpsc::channel();
        let (result_tx, result_rx) = mpsc::channel();
        let mut lane = StagedManifestBuildLane {
            request_tx,
            result_rx,
            next_generation: 0,
            latest_requested_generation: 0,
            worker: None,
        };
        let first_generation = lane
            .enqueue(first.0.clone(), StagedManifestBuildConfig::default())
            .unwrap();
        let second_generation = lane
            .enqueue(latest.0.clone(), StagedManifestBuildConfig::default())
            .unwrap();
        let third_generation = lane
            .enqueue(latest.0.clone(), StagedManifestBuildConfig::default())
            .unwrap();
        assert_eq!(first_generation, 1);
        assert_eq!(second_generation, 2);
        assert_eq!(third_generation, 3);
        assert_eq!(lane.latest_requested_generation(), 3);

        // All three requests are pending before the real worker drains them.
        lane.worker = Some(thread::spawn(move || worker_loop(request_rx, result_tx)));

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut completed = Vec::new();
        while Instant::now() < deadline {
            completed.extend(lane.poll_completed());
            if completed.iter().any(|r| r.generation == 3) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(
            completed.iter().any(|r| r.generation == 3),
            "expected latest generation to complete, got {completed:?}"
        );
        assert_eq!(
            completed.iter().map(|r| r.generation).collect::<Vec<_>>(),
            vec![3],
            "only the newest pending generation should build"
        );
    }

    // --- G1b Task 1: hot-reload mod-init UI field drains --------------------

    /// Hot-reload JS parser (`manifest_from_js_value`) drains `uiTrees` / `theme`
    /// / `fonts` via the G1a bridge fns, the twin of the cold-boot path.
    #[test]
    fn manifest_from_js_value_drains_ui_fields() {
        let rt = JsRuntime::new().unwrap();
        let ctx = JsContext::full(&rt).unwrap();
        ctx.with(|ctx| {
            let returned: JsValue = ctx
                .eval(
                    r#"({
                        name: "UiMod",
                        id: "ui-mod",
                        version: "1",
                        uiTrees: [
                            { name: "hud", alwaysOn: true,
                              tree: { anchor: "topLeft", offset: [0.0, 0.0],
                                      root: { kind: "spacer", flexGrow: 1.0 } } },
                        ],
                        theme: { colors: { critical: [1.0, 0.0, 0.0, 1.0] } },
                        fonts: { primary: "fonts/inter.ttf" },
                    })"#,
                )
                .unwrap();
            let manifest = manifest_from_js_value(&ctx, "/mod/start-script.js", returned)
                .expect("hot-reload JS parser must drain UI fields");
            assert_eq!(manifest.ui_trees.len(), 1);
            assert_eq!(manifest.ui_trees[0].name, "hud");
            assert!(manifest.ui_trees[0].always_on);
            assert_eq!(manifest.theme.colors["critical"], [1.0, 0.0, 0.0, 1.0]);
            assert_eq!(
                manifest.fonts.families["primary"],
                FontFamilyFiles::single("fonts/inter.ttf")
            );
        });
    }

    /// Hot-reload JS parser skips a malformed `uiTrees` entry rather than failing.
    #[test]
    fn manifest_from_js_value_skips_malformed_ui_tree() {
        let rt = JsRuntime::new().unwrap();
        let ctx = JsContext::full(&rt).unwrap();
        ctx.with(|ctx| {
            let returned: JsValue = ctx
                .eval(
                    r#"({
                        name: "UiMod",
                        id: "ui-mod",
                        version: "1",
                        uiTrees: [
                            { name: "bad", tree: { anchor: "topLeft", offset: [0.0, 0.0], root: { kind: "carousel" } } },
                            { name: "good", tree: { anchor: "topLeft", offset: [0.0, 0.0], root: { kind: "spacer", flexGrow: 1.0 } } },
                        ],
                    })"#,
                )
                .unwrap();
            let manifest = manifest_from_js_value(&ctx, "/mod/start-script.js", returned)
                .expect("malformed UI tree must not abort the hot-reload parse");
            assert_eq!(manifest.ui_trees.len(), 1);
            assert_eq!(manifest.ui_trees[0].name, "good");
        });
    }

    #[test]
    fn staged_mod_init_switching_is_strict_and_matches_both_runtimes() {
        let rt = JsRuntime::new().unwrap();
        let ctx = JsContext::full(&rt).unwrap();
        ctx.with(|ctx| {
            let returned: JsValue = ctx
                .eval(
                    r#"({
                        name: "Switch", id: "switch", version: "1",
                        switching: {
                            commitOnDirectSelect: false,
                            cycleCommitDwellMs: 125,
                            blockDuringReload: true,
                        },
                    })"#,
                )
                .unwrap();
            let manifest = manifest_from_js_value(&ctx, "/mod/start-script.js", returned)
                .expect("staged QuickJS switching manifest should parse");
            assert!(!manifest.switching.commit_on_direct_select);
            assert_eq!(manifest.switching.cycle_commit_dwell_ms, 125.0);
            assert!(manifest.switching.block_during_reload);

            let invalid: JsValue = ctx
                .eval(
                    r#"({
                        name: "Bad", id: "bad", version: "1",
                        switching: {
                            commitOnDirectSelect: true,
                            cycleCommitDwellMs: -1,
                            blockDuringReload: false,
                        },
                    })"#,
                )
                .unwrap();
            let error = manifest_from_js_value(&ctx, "/mod/start-script.js", invalid)
                .expect_err("staged QuickJS invalid dwell must reject the manifest");
            assert!(error.to_string().contains("cycleCommitDwellMs"));
        });

        let dir = temp_mod_root("staged_luau_switching");
        let manifest = run_staged_mod_init_luau(
            "return { name = 'Switch', id = 'switch', version = '1', switching = { commitOnDirectSelect = false, cycleCommitDwellMs = 125, blockDuringReload = true } }",
            &dir.join("start-script.luau").to_string_lossy(),
            &dir,
            &LuauConfig::default(),
            None,
        )
        .expect("staged Luau switching manifest should parse");
        assert!(!manifest.switching.commit_on_direct_select);
        assert_eq!(manifest.switching.cycle_commit_dwell_ms, 125.0);
        assert!(manifest.switching.block_during_reload);

        let error = run_staged_mod_init_luau(
            "return { name = 'Bad', id = 'bad', version = '1', switching = { commitOnDirectSelect = true, cycleCommitDwellMs = 0/0, blockDuringReload = false } }",
            &dir.join("start-script.luau").to_string_lossy(),
            &dir,
            &LuauConfig::default(),
            None,
        )
        .expect_err("staged Luau nonfinite dwell must reject the manifest");
        assert!(error.to_string().contains("cycleCommitDwellMs"));
    }

    #[test]
    fn staged_mod_default_weapon_placement_helper_parses_in_both_runtimes() {
        let js = run_staged_mod_init_quickjs(
            "globalThis.__postretroModManifest = defineMod({ name: 'Placement', id: 'placement', version: '1', defaultWeaponPlacement: defineWeaponPlacement({ positionFromCenter: { right: 0.4, up: -0.2, forward: 0.7 }, rotation: { yaw: 15 } }) });",
            "/mod/start-script.js",
            &QuickJsConfig::default(),
        )
        .expect("staged QuickJS placement helper should parse");

        let dir = temp_mod_root("staged_luau_default_weapon_placement");
        let luau = run_staged_mod_init_luau(
            "return defineMod({ name = 'Placement', id = 'placement', version = '1', defaultWeaponPlacement = defineWeaponPlacement({ positionFromCenter = { right = 0.4, up = -0.2, forward = 0.7 }, rotation = { yaw = 15 } }) })",
            &dir.join("start-script.luau").to_string_lossy(),
            &dir,
            &LuauConfig::default(),
            None,
        )
        .expect("staged Luau placement helper should parse");

        assert_eq!(js.default_weapon_placement, luau.default_weapon_placement);
        let placement = js
            .default_weapon_placement
            .expect("the authored default must survive manifest parsing");
        assert_eq!(placement.offset.right, 0.4);
        assert_eq!(placement.offset.up, -0.2);
        assert_eq!(placement.offset.forward, 0.7);
        assert_eq!(placement.rotation.yaw, 15.0);

        let invalid = run_staged_mod_init_quickjs(
            "globalThis.__postretroModManifest = { name: 'Bad', id: 'bad', version: '1', defaultWeaponPlacement: { positionFromCenter: { right: Infinity } } };",
            "/mod/start-script.js",
            &QuickJsConfig::default(),
        )
        .expect_err("non-finite default placement must reject the manifest");
        assert!(invalid.to_string().contains("defaultWeaponPlacement"));
    }

    /// Hot-reload Luau parser (`run_staged_mod_init_luau`) drains the UI fields,
    /// the twin of the cold-boot Luau path.
    #[test]
    fn run_staged_mod_init_luau_drains_ui_fields() {
        let dir = temp_mod_root("staged_luau_ui");
        let source = r#"
            return {
                name = "UiMod",
                id = "ui-mod",
                version = "1",
                uiTrees = {
                    { name = "hud", alwaysOn = true,
                      tree = { anchor = "topLeft", offset = { 0, 0 },
                               root = { kind = "spacer", flexGrow = 1 } } },
                },
                theme = { colors = { critical = {1, 0, 0, 1} } },
                fonts = { primary = "fonts/inter.ttf" },
            }
        "#;
        let manifest = run_staged_mod_init_luau(
            source,
            &dir.join("start-script.luau").to_string_lossy(),
            &dir,
            &LuauConfig::default(),
            None,
        )
        .expect("hot-reload Luau parser must drain UI fields");
        assert_eq!(manifest.ui_trees.len(), 1);
        assert_eq!(manifest.ui_trees[0].name, "hud");
        assert!(manifest.ui_trees[0].always_on);
        assert_eq!(manifest.theme.colors["critical"], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(
            manifest.fonts.families["primary"],
            FontFamilyFiles::single("fonts/inter.ttf")
        );
    }

    /// Hot-reload Luau parser skips a malformed `uiTrees` entry.
    #[test]
    fn run_staged_mod_init_luau_skips_malformed_ui_tree() {
        let dir = temp_mod_root("staged_luau_ui_bad");
        let source = r#"
            return {
                name = "UiMod",
                id = "ui-mod",
                version = "1",
                uiTrees = {
                    { name = "bad", tree = { anchor = "topLeft", offset = { 0, 0 }, root = { kind = "carousel" } } },
                    { name = "good", tree = { anchor = "topLeft", offset = { 0, 0 }, root = { kind = "spacer", flexGrow = 1 } } },
                },
            }
        "#;
        let manifest = run_staged_mod_init_luau(
            source,
            &dir.join("start-script.luau").to_string_lossy(),
            &dir,
            &LuauConfig::default(),
            None,
        )
        .expect("malformed UI tree must not abort the hot-reload parse");
        assert_eq!(manifest.ui_trees.len(), 1);
        assert_eq!(manifest.ui_trees[0].name, "good");
    }
}
