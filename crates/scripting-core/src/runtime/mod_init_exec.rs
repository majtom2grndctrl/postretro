// Short-lived VM execution for mod-init: evaluates the start-script and parses
// the returned `ModManifest` for QuickJS and Luau.
// See: context/lib/scripting.md §2 (Mod-init context lifecycle)

use std::path::Path;

use rquickjs::{Array as JsArray, Context as JsContext, Object as JsObject, Value as JsValue};

use crate::data_descriptors::{
    EntityTypeDescriptor, HitDeclarations, PlayerEventSite, drain_attack_budgets_js,
    drain_attack_budgets_lua, drain_audio_profile_js, drain_audio_profile_lua,
    drain_default_viewmodel_motion_js, drain_default_viewmodel_motion_lua,
    drain_default_weapon_placement_js, drain_default_weapon_placement_lua,
    drain_defense_vocabulary_js, drain_defense_vocabulary_lua, drain_dropped_wieldables_js,
    drain_dropped_wieldables_lua, drain_faction_sentiment_decay_js,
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
    entity_descriptor_from_js, entity_descriptor_from_lua, entity_faction_name_from_js,
    entity_faction_name_from_lua,
};
use crate::error::ScriptError;
use crate::primitives_registry::ScriptPrimitive;
use crate::quickjs::{QuickJsSubsystem, run_script};
use crate::store_bridge::{drain_store_declarations_js, drain_store_declarations_lua};

use super::engine_weapons::register_engine_weapons;
use super::entity_checks::{check_entity_defense_references, check_manifest_resource_references};
use super::transaction_checks::IncomingTransactions;
use super::types::{ModManifestResult, validate_mod_manifest_id, validate_mod_manifest_version};

pub(super) fn run_mod_init_quickjs(
    subsys: &QuickJsSubsystem,
    source: &str,
    source_path: &str,
) -> Result<ModManifestResult, ScriptError> {
    // One mod load: a stance below the co-op floor warns once across every entity.
    let _floor_warnings = crate::data_descriptors::stance_floor_warning_scope();
    let ctx = JsContext::full(subsys.runtime()).map_err(|e| ScriptError::InvalidArgument {
        reason: format!("mod-init: failed to create context: {e}"),
    })?;

    let primitives = subsys.primitives();
    let mut out: Result<ModManifestResult, ScriptError> = Err(ScriptError::InvalidArgument {
        reason: "mod-init: default mod manifest export did not produce a manifest".to_string(),
    });

    ctx.with(|ctx| {
        for p in primitives {
            if let Err(e) = (p.quickjs_installer)(&ctx) {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: failed to install primitive `{}`: {e}", p.name),
                });
                return;
            }
        }

        if let Err(e) = crate::quickjs::evaluate_prelude(&ctx) {
            out = Err(e);
            return;
        }

        let globals = ctx.globals();
        if let Err(e) = globals.remove("__postretroModManifest") {
            out = Err(ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: failed to clear default mod manifest export slot: {e}"
                ),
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

        let manifest: JsValue = match globals.get::<_, JsValue>("__postretroModManifest") {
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

        let obj = match JsObject::from_value(manifest) {
            Ok(o) => o,
            Err(_) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export must be an object"
                    ),
                });
                return;
            }
        };

        let name: String = match obj.get("name") {
            Ok(s) => s,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export missing `name`: {e}"
                    ),
                });
                return;
            }
        };
        let id: String = match obj.get("id") {
            Ok(value) => value,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export missing `id`: {error}"
                    ),
                });
                return;
            }
        };
        if let Err(error) = validate_mod_manifest_id(&id) {
            out = Err(ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `id` invalid: {error}"
                ),
            });
            return;
        }
        let version: String = match obj.get("version") {
            Ok(value) => value,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export missing `version`: {error}"
                    ),
                });
                return;
            }
        };
        if let Err(error) = validate_mod_manifest_version(&version) {
            out = Err(ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export `version` invalid: {error}"
                ),
            });
            return;
        }

        let factions = match drain_factions_js(&obj, "default mod manifest export") {
            Ok(factions) => factions,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `factions` invalid: {error}"
                    ),
                });
                return;
            }
        };
        let faction_sentiment_decay =
            match drain_faction_sentiment_decay_js(&obj, "default mod manifest export") {
                Ok(decay) => decay,
                Err(error) => {
                    out = Err(ScriptError::InvalidArgument {
                        reason: format!(
                            "mod-init: `{source_path}` default mod manifest export `factionSentimentDecay` invalid: {error}"
                        ),
                    });
                    return;
                }
            };
        let factions = match factions.with_sentiment_decay(faction_sentiment_decay) {
            Ok(factions) => factions,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `factionSentimentDecay` invalid: {error}"
                    ),
                });
                return;
            }
        };
        let (factions, sentiment) = match drain_faction_sentiments_js(
            &obj,
            factions,
            "default mod manifest export",
        ) {
            Ok(result) => result,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `sentiment` invalid: {error}"
                    ),
                });
                return;
            }
        };

        let defense = match drain_defense_vocabulary_js(&ctx, &obj) {
            Ok(defense) => defense,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export damage vocabulary invalid: {error}"
                    ),
                });
                return;
            }
        };
        let attack_budgets = match drain_attack_budgets_js(&ctx, &obj) {
            Ok(attack_budgets) => attack_budgets,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export attack budget invalid: {error}"
                    ),
                });
                return;
            }
        };
        let resources = match drain_resources_js(&ctx, &obj) {
            Ok(resources) => resources,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export resources invalid: {error}"
                    ),
                });
                return;
            }
        };
        let transactions = match drain_transactions_js(&ctx, &obj) {
            Ok(transactions) => transactions,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export invalid: {error}"
                    ),
                });
                return;
            }
        };
        let player_requests = match drain_player_requests_js(&ctx, &obj) {
            Ok(player_requests) => player_requests,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export invalid: {error}"
                    ),
                });
                return;
            }
        };
        let factions = match drain_friendly_fire_js(
            &ctx,
            &obj,
            factions,
            &defense,
            "default mod manifest export",
        ) {
            Ok(factions) => factions,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export friendly fire invalid: {error}"
                    ),
                });
                return;
            }
        };

        // Optional `entities` array. Missing key → empty Vec. Present-but-not-
        // array → InvalidArgument. Each element parses via the shared
        // descriptor reader (`entity_descriptor_from_js`).
        let (mut entities, mut entity_faction_names): (Vec<EntityTypeDescriptor>, Vec<Option<String>>) =
            match obj.contains_key("entities") {
            Ok(false) => (Vec::new(), Vec::new()),
            Ok(true) => match obj.get::<_, JsArray>("entities") {
                    Ok(arr) => {
                        let mut parsed = Vec::with_capacity(arr.len());
                        let mut faction_names = Vec::with_capacity(arr.len());
                    let mut err: Option<ScriptError> = None;
                    for i in 0..arr.len() {
                        let v: JsValue = match arr.get(i) {
                            Ok(v) => v,
                            Err(e) => {
                                err = Some(ScriptError::InvalidArgument {
                                    reason: format!(
                                        "mod-init: `{source_path}` default mod manifest export `entities[{i}]` could not be read: {e}"
                                    ),
                                });
                                break;
                            }
                        };
                        let faction_name = match entity_faction_name_from_js(v.clone()) {
                            Ok(name) => name,
                            Err(error) => {
                                err = Some(ScriptError::InvalidArgument {
                                    reason: format!(
                                        "mod-init: `{source_path}` default mod manifest export `entities[{i}].components.faction` invalid: {error}"
                                    ),
                                });
                                break;
                            }
                        };
                        if let Some(name) = faction_name.as_deref()
                            && factions.resolve_name(name).is_none()
                        {
                            err = Some(ScriptError::InvalidArgument {
                                reason: format!(
                                    "mod-init: `{source_path}` default mod manifest export `entities[{i}].components.faction` references undeclared faction `{name}`"
                                ),
                            });
                            break;
                        }
                        match entity_descriptor_from_js(&ctx, v) {
                            Ok(d) => {
                                parsed.push(d);
                                faction_names.push(faction_name);
                            }
                            Err(e) => {
                                err = Some(ScriptError::InvalidArgument {
                                    reason: format!(
                                        "mod-init: `{source_path}` default mod manifest export `entities[{i}]` invalid: {e}"
                                    ),
                                });
                                break;
                            }
                        }
                    }
                    if let Some(e) = err {
                        out = Err(e);
                        return;
                    }
                    (parsed, faction_names)
                }
                Err(e) => {
                    out = Err(ScriptError::InvalidArgument {
                        reason: format!(
                            "mod-init: `{source_path}` default mod manifest export `entities` field must be an array: {e}"
                        ),
                    });
                    return;
                }
            },
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `entities` lookup failed: {e}"
                    ),
                });
                return;
            }
        };
        if let Err(error) = register_engine_weapons(&mut entities, &mut entity_faction_names)
            .and_then(|()| {
                check_entity_defense_references(&entities, &defense, &attack_budgets, &resources)
            })
        {
            out = Err(ScriptError::InvalidArgument {
                reason: format!("mod-init: `{source_path}` default mod manifest export invalid: {error}"),
            });
            return;
        }

        let (default_npc_life_states, corpse_budget, npc_events) = match crate::data_descriptors::npc_manifest::drain_npc_mod_js(&ctx, &obj) {
            Ok(fields) => fields,
            Err(error) => {
                out = Err(ScriptError::InvalidArgument { reason: error.to_string() });
                return;
            }
        };
        if let Err(error) = crate::data_descriptors::validate_life_state_name_limit(&entities, default_npc_life_states.as_ref()) {
            out = Err(ScriptError::InvalidArgument {
                reason: format!("mod-init: `{source_path}` invalid life-state names: {error}"),
            });
            return;
        }

        // UI fields drain via the G1a bridge fns. Malformed entries are logged
        // and skipped inside the drains — a bad UI field never aborts mod-init
        // (ui.md §1.1). A structurally broken read still surfaces as InvalidArgument.
        let ui_trees = match drain_ui_trees_js(&ctx, &obj, "default mod manifest export") {
            Ok(t) => t,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `uiTrees` invalid: {e}"),
                });
                return;
            }
        };
        let presentation_templates = match drain_presentation_templates_js(
            &ctx,
            &obj,
            "default mod manifest export",
        ) {
            Ok(templates) => templates,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `presentationTemplates` invalid: {e}"
                    ),
                });
                return;
            }
        };
        let presentation_overlays = match drain_presentation_overlays_js(
            &ctx,
            &obj,
            "default mod manifest export",
        ) {
            Ok(overlays) => overlays,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `presentationOverlays` invalid: {e}"
                    ),
                });
                return;
            }
        };
        let theme = match drain_theme_js(&obj, "default mod manifest export") {
            Ok(t) => t,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `theme` invalid: {e}"),
                });
                return;
            }
        };
        let render = match drain_render_profile_js(&obj, "default mod manifest export") {
            Ok(profile) => profile,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `render` invalid: {e}"
                    ),
                });
                return;
            }
        };
        let movers = match drain_mover_defaults_js(&obj, "default mod manifest export") {
            Ok(defaults) => defaults,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `movers` invalid: {e}"
                    ),
                });
                return;
            }
        };
        let audio = match drain_audio_profile_js(&obj, "default mod manifest export") {
            Ok(profile) => profile,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `audio` invalid: {e}"
                    ),
                });
                return;
            }
        };
        let input = match drain_input_block_js(&obj, "default mod manifest export") {
            Ok(block) => block,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `input` invalid: {e}"
                    ),
                });
                return;
            }
        };
        let switching = match drain_switching_js(&obj, "default mod manifest export") {
            Ok(switching) => switching,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `switching` invalid: {e}"
                    ),
                });
                return;
            }
        };
        let dropped_wieldables = match drain_dropped_wieldables_js(&ctx, &obj) {
            Ok(rule) => rule,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export invalid: {e}"
                    ),
                });
                return;
            }
        };
        let item_spawns = match drain_item_spawns_js(&ctx, &obj) {
            Ok(rule) => rule,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export invalid: {e}"
                    ),
                });
                return;
            }
        };
        let default_weapon_placement =
            match drain_default_weapon_placement_js(&ctx, &obj, "default mod manifest export") {
                Ok(placement) => placement,
                Err(e) => {
                    out = Err(ScriptError::InvalidArgument {
                        reason: format!(
                            "mod-init: `{source_path}` default mod manifest export `defaultWeaponPlacement` invalid: {e}"
                        ),
                    });
                    return;
                }
            };
        let default_viewmodel_motion = match drain_default_viewmodel_motion_js(&obj) {
            Ok(motion) => motion,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export invalid: {e}"
                    ),
                });
                return;
            }
        };
        let frontend = match drain_frontend_js(&obj, "default mod manifest export") {
            Ok(frontend) => frontend,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `frontend` invalid: {e}"),
                });
                return;
            }
        };
        let ui_images = match drain_ui_images_js(&obj, "default mod manifest export") {
            Ok(images) => images,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `uiImages` invalid: {e}"),
                });
                return;
            }
        };
        let loading = match drain_loading_js(&obj, "default mod manifest export") {
            Ok(loading) => loading,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `loading` invalid: {e}"),
                });
                return;
            }
        };
        let saves = match drain_saves_js(&obj, "default mod manifest export") {
            Ok(saves) => saves,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `saves` invalid: {e}"),
                });
                return;
            }
        };
        let fonts = match drain_fonts_js(&obj, "default mod manifest export") {
            Ok(f) => f,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `fonts` invalid: {e}"),
                });
                return;
            }
        };
        let maps = match drain_maps_js(&obj, "default mod manifest export") {
            Ok(m) => m,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `maps` invalid: {e}"),
                });
                return;
            }
        };
        let fluids = match drain_fluids_js(&ctx, &obj, "default mod manifest export") {
            Ok(fluids) => fluids,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `fluids` invalid: {e}"),
                });
                return;
            }
        };
        if let Err(error) = super::check_fluid_status_references(&fluids, &defense) {
            out = Err(ScriptError::InvalidArgument {
                reason: format!("mod-init: `{source_path}` default mod manifest export invalid: {error}"),
            });
            return;
        }
        let ghost_styles = match drain_ghost_styles_js(&ctx, &obj, "default mod manifest export") {
            Ok(ghost_styles) => ghost_styles,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `ghostStyles` invalid: {e}"),
                });
                return;
            }
        };
        let HitDeclarations {
            particles,
            surfaces,
            impact_defaults,
        } = match HitDeclarations::drain_js(
            &ctx,
            &obj,
            "default mod manifest export",
            &defense,
            &mut entities,
        ) {
            Ok(declarations) => declarations,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `particles`, `surfaces` or `impact` invalid: {e}"),
                });
                return;
            }
        };
        let reactions = match drain_global_reactions_js(&ctx, &obj, "default mod manifest export") {
            Ok(r) => r,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `reactions` invalid: {e}"),
                });
                return;
            }
        };
        let crossings = match drain_global_crossings_js(&ctx, &obj, "default mod manifest export") {
            Ok(c) => c,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `crossings` invalid: {e}"),
                });
                return;
            }
        };
        let events = match drain_impact_events_js(&ctx, &obj, "default mod manifest export") {
            Ok(events) => events,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "mod-init: `{source_path}` default mod manifest export `events` invalid: {e}"
                    ),
                });
                return;
            }
        };
        if let Err(error) = check_manifest_resource_references(&reactions, &events, &resources) {
            out = Err(ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export invalid: {error}"
                ),
            });
            return;
        }
        let store_declarations = match drain_store_declarations_js(&ctx, &obj) {
            Ok(stores) => stores,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument {
                    reason: format!("mod-init: `{source_path}` default mod manifest export `stores` invalid: {e}"),
                });
                return;
            }
        };
        let trigger_events = match drain_mod_trigger_events_js(&obj, "default mod manifest export") {
            Ok(v) => v,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument { reason: format!("mod-init: `{source_path}` triggerEvents invalid: {e}") });
                return;
            }
        };
        let trigger_pools = match drain_trigger_pools_js(&obj, "default mod manifest export") {
            Ok(v) => v,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument { reason: format!("mod-init: `{source_path}` triggerPools invalid: {e}") });
                return;
            }
        };

        let player_events = match drain_player_events_js(&ctx, &obj, PlayerEventSite::Mod, "default mod manifest export") {
            Ok(v) => v,
            Err(e) => {
                out = Err(ScriptError::InvalidArgument { reason: format!("mod-init: `{source_path}` playerEvents invalid: {e}") });
                return;
            }
        };

        let incoming = IncomingTransactions {
            transactions: &transactions,
            entities: &entities,
            defense: &defense,
            resources: &resources,
            reactions: &reactions,
            player_events: &player_events,
        };
        if let Err(error) = incoming.check() {
            out = Err(ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` default mod manifest export invalid: {error}"
                ),
            });
            return;
        }

        out = Ok(ModManifestResult {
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
        });
    });

    out
}

pub(super) fn run_mod_init_luau(
    primitives: &[ScriptPrimitive],
    source: &str,
    source_path: &str,
    mod_root: &Path,
) -> Result<ModManifestResult, ScriptError> {
    // One mod load: a stance below the co-op floor warns once across every entity.
    let _floor_warnings = crate::data_descriptors::stance_floor_warning_scope();
    // The mod-init Luau VM gets a working `require` resolver rooted at the
    // mod root so start-script can pull in domain scripts.
    let lua = crate::luau::build_lua_state(primitives, None, Some(mod_root))?;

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

    let factions = drain_factions_lua(&table, "returned mod manifest").map_err(|error| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `factions` invalid: {error}"
            ),
        }
    })?;
    let faction_sentiment_decay =
        drain_faction_sentiment_decay_lua(&table, "returned mod manifest").map_err(|error| {
            ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` returned mod manifest `factionSentimentDecay` invalid: {error}"
                ),
            }
        })?;
    let factions = factions
        .with_sentiment_decay(faction_sentiment_decay)
        .map_err(|error| ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `factionSentimentDecay` invalid: {error}"
            ),
        })?;
    let (factions, sentiment) =
        drain_faction_sentiments_lua(&table, factions, "returned mod manifest").map_err(
            |error| ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` returned mod manifest `sentiment` invalid: {error}"
                ),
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

    // Optional `entities` array. Missing key → empty Vec. Present-but-not-table
    // → InvalidArgument. Each element parses via the shared descriptor reader
    // (`entity_descriptor_from_lua`).
    let (mut entities, mut entity_faction_names): (Vec<EntityTypeDescriptor>, Vec<Option<String>>) =
        if table
            .contains_key("entities")
            .map_err(|e| ScriptError::InvalidArgument {
                reason: format!(
                    "mod-init: `{source_path}` returned mod manifest `entities` lookup failed: {e}"
                ),
            })?
        {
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
                        let descriptor = entity_descriptor_from_lua(item).map_err(|e| {
                        ScriptError::InvalidArgument {
                            reason: format!(
                                "mod-init: `{source_path}` returned mod manifest `entities[{i}]` invalid: {e}"
                            ),
                        }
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
    register_engine_weapons(&mut entities, &mut entity_faction_names)
        .and_then(|()| {
            check_entity_defense_references(&entities, &defense, &attack_budgets, &resources)
        })
        .map_err(|error| ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {error}"),
        })?;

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
    // the drains (ui.md §1.1). Errors here are structural read failures only.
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
    super::check_fluid_status_references(&fluids, &defense).map_err(|error| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {error}"),
        }
    })?;
    let ghost_styles = drain_ghost_styles_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!(
                "mod-init: `{source_path}` returned mod manifest `ghostStyles` invalid: {e}"
            ),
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
    check_manifest_resource_references(&reactions, &events, &resources).map_err(|error| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {error}"),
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
                reason: format!("mod-init: `{source_path}` returned triggerEvents invalid: {e}"),
            }
        })?;
    let trigger_pools = drain_trigger_pools_lua(&table, "returned mod manifest").map_err(|e| {
        ScriptError::InvalidArgument {
            reason: format!("mod-init: `{source_path}` returned triggerPools invalid: {e}"),
        }
    })?;
    let player_events =
        drain_player_events_lua(&table, PlayerEventSite::Mod, "returned mod manifest").map_err(
            |e| ScriptError::InvalidArgument {
                reason: format!("mod-init: `{source_path}` playerEvents invalid: {e}"),
            },
        )?;

    IncomingTransactions {
        transactions: &transactions,
        entities: &entities,
        defense: &defense,
        resources: &resources,
        reactions: &reactions,
        player_events: &player_events,
    }
    .check()
    .map_err(|error| ScriptError::InvalidArgument {
        reason: format!("mod-init: `{source_path}` returned mod manifest invalid: {error}"),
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
#[path = "reflection_profile_tests.rs"]
mod reflection_profile_tests;

#[cfg(test)]
#[path = "specular_profile_tests.rs"]
mod specular_profile_tests;

#[cfg(test)]
#[path = "ghost_manifest_tests.rs"]
mod ghost_manifest_tests;

#[cfg(test)]
#[path = "particle_manifest_tests.rs"]
mod particle_manifest_tests;

#[cfg(test)]
#[path = "ghost_descriptor_tests.rs"]
mod ghost_descriptor_tests;

#[cfg(test)]
#[path = "allegiance_manifest_tests.rs"]
mod allegiance_manifest_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_descriptors::{SwitchingDescriptor, TriggerPoolArm};
    use crate::primitives_registry::PrimitiveRegistry;
    use crate::runtime::{ModBloomProfile, ModBloomResolution, ModRenderProfile};

    fn cold_render_profiles(
        js_render: &str,
        luau_render: &str,
    ) -> (ModRenderProfile, ModRenderProfile) {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js_source = format!(
            "globalThis.__postretroModManifest = {{ name: 'RenderMod', id: 'render-mod', version: 'any display value', render: {js_render} }};"
        );
        let luau_source = format!(
            "return {{ name = 'RenderMod', id = 'render-mod', version = 'any display value', render = {luau_render} }}"
        );

        let js = run_mod_init_quickjs(&quickjs, &js_source, "render-mod.js")
            .expect("optional QuickJS render profile must not reject the manifest");
        let luau = run_mod_init_luau(&[], &luau_source, "render-mod.luau", Path::new("."))
            .expect("optional Luau render profile must not reject the manifest");
        (js.render, luau.render)
    }

    #[test]
    fn mod_init_render_profile_matches_in_both_runtimes() {
        let (js, luau) = cold_render_profiles(
            "{ bloom: { resolution: 'quarter', pixelated: true } }",
            "{ bloom = { resolution = 'quarter', pixelated = true } }",
        );
        let expected = ModRenderProfile {
            bloom: ModBloomProfile {
                resolution: ModBloomResolution::Quarter,
                pixelated: true,
            },
            ..ModRenderProfile::default()
        };
        assert_eq!(js, expected);
        assert_eq!(luau, expected);
    }

    #[test]
    fn mod_init_render_profile_malformed_fields_degrade_equally() {
        let cases = [
            ("7", "7", ModRenderProfile::default()),
            ("{ bloom: 7 }", "{ bloom = 7 }", ModRenderProfile::default()),
            (
                "{ bloom: { resolution: 'third', pixelated: true } }",
                "{ bloom = { resolution = 'third', pixelated = true } }",
                ModRenderProfile {
                    bloom: ModBloomProfile {
                        resolution: ModBloomResolution::Half,
                        pixelated: true,
                    },
                    ..ModRenderProfile::default()
                },
            ),
            (
                "{ bloom: { resolution: 'eighth', pixelated: 'yes' } }",
                "{ bloom = { resolution = 'eighth', pixelated = 'yes' } }",
                ModRenderProfile {
                    bloom: ModBloomProfile {
                        resolution: ModBloomResolution::Eighth,
                        pixelated: false,
                    },
                    ..ModRenderProfile::default()
                },
            ),
        ];

        for (js_source, luau_source, expected) in cases {
            let (js, luau) = cold_render_profiles(js_source, luau_source);
            assert_eq!(js, expected);
            assert_eq!(luau, expected);
        }
    }

    #[test]
    fn mod_init_ui_images_and_loading_match_in_both_runtimes() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Load', id: 'load', version: '1',              uiImages: { logo: 'ui/logo.png', 'engine/x': 'ui/x.png', bad: 4 },              loading: { tree: 'modLoading' } };",
            "load.js",
        )
        .expect("malformed optional image entries must not reject the manifest");
        let luau = run_mod_init_luau(
            &[],
            "return { name = 'Load', id = 'load', version = '1',              uiImages = { logo = 'ui/logo.png', ['engine/x'] = 'ui/x.png', bad = 4 },              loading = { tree = 'modLoading' } }",
            "load.luau",
            Path::new("."),
        )
        .expect("malformed optional image entries must not reject the manifest");
        let expected_images =
            std::collections::BTreeMap::from([("logo".to_string(), "ui/logo.png".to_string())]);
        assert_eq!(js.ui_images, expected_images);
        assert_eq!(luau.ui_images, expected_images);
        assert_eq!(js.loading.tree, vec!["modLoading".to_string()]);
        assert_eq!(luau.loading, js.loading);
    }

    #[test]
    fn mod_init_saves_match_in_both_runtimes() {
        use crate::runtime::SavesManifest;

        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let cases = [
            ("", "", SavesManifest::default()),
            (
                "saves: { characterSlots: 4, runSlots: 40 },",
                "saves = { characterSlots = 4, runSlots = 40 },",
                SavesManifest::with_slots(4, crate::runtime::MAX_RUN_SLOTS),
            ),
            (
                "saves: { onQuit: 'revert' },",
                "saves = { onQuit = 'revert' },",
                SavesManifest {
                    on_quit: crate::runtime::OnQuit::Revert,
                    ..SavesManifest::default()
                },
            ),
        ];
        for (js_field, luau_field, expected) in cases {
            let js = run_mod_init_quickjs(
                &quickjs,
                &format!(
                    "globalThis.__postretroModManifest = {{ name: 'Saves', id: 'saves', version: '1', {js_field} }};"
                ),
                "saves.js",
            )
            .expect("a saves block never rejects the manifest");
            let luau = run_mod_init_luau(
                &[],
                &format!("return {{ name = 'Saves', id = 'saves', version = '1', {luau_field} }}"),
                "saves.luau",
                Path::new("."),
            )
            .expect("a saves block never rejects the manifest");
            assert_eq!(js.saves, expected, "{js_field}");
            assert_eq!(luau.saves, expected, "{luau_field}");
        }
    }

    #[test]
    fn mod_init_mover_defaults_match_in_both_runtimes_and_degrade_to_off() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Mover', id: 'mover', version: '1', movers: { autoCloseMs: 250 } };",
            "mover.js",
        )
        .expect("QuickJS mover defaults should parse");
        let luau = run_mod_init_luau(
            &[],
            "return { name = 'Mover', id = 'mover', version = '1', movers = { autoCloseMs = 250 } }",
            "mover.luau",
            Path::new("."),
        )
        .expect("Luau mover defaults should parse");
        assert_eq!(js.movers.auto_close_ms, 250.0);
        assert_eq!(luau.movers, js.movers);

        let malformed_js = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Mover', id: 'mover', version: '1', movers: { autoCloseMs: -1 } };",
            "mover-malformed.js",
        )
        .expect("malformed optional QuickJS mover defaults should degrade");
        let malformed_luau = run_mod_init_luau(
            &[],
            "return { name = 'Mover', id = 'mover', version = '1', movers = { autoCloseMs = -1 } }",
            "mover-malformed.luau",
            Path::new("."),
        )
        .expect("malformed optional Luau mover defaults should degrade");
        assert_eq!(malformed_js.movers.auto_close_ms, 0.0);
        assert_eq!(malformed_luau.movers, malformed_js.movers);
    }

    #[test]
    fn mod_init_audio_profile_matches_in_both_runtimes_and_degrades_without_rejecting() {
        use crate::runtime::{ModAttenuation, ModAttenuationCurve, ModAudioProfile, ModGhostAudio};

        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let cold = |js_audio: &str, luau_audio: &str| {
            let js = run_mod_init_quickjs(
                &quickjs,
                &format!(
                    "globalThis.__postretroModManifest = {{ name: 'Audio', id: 'audio', version: '1'{js_audio} }};"
                ),
                "audio.js",
            )
            .expect("an optional QuickJS audio block must not reject the manifest");
            let luau = run_mod_init_luau(
                &[],
                &format!("return {{ name = 'Audio', id = 'audio', version = '1'{luau_audio} }}"),
                "audio.luau",
                Path::new("."),
            )
            .expect("an optional Luau audio block must not reject the manifest");
            (js.audio, luau.audio)
        };

        let authored = cold(
            ", audio: { attenuation: { minDistance: 3, maxDistance: 45, curve: 'quadratic' }, ghost: { lowPassHz: 3000 } }",
            ", audio = { attenuation = { minDistance = 3, maxDistance = 45, curve = 'quadratic' }, ghost = { lowPassHz = 3000 } }",
        );
        let expected = ModAudioProfile {
            attenuation: ModAttenuation {
                min_distance: 3.0,
                max_distance: 45.0,
                curve: ModAttenuationCurve::Quadratic,
            },
            ghost: ModGhostAudio {
                low_pass_hz: 3000.0,
                ..ModGhostAudio::FLOOR
            },
        };
        assert_eq!(authored, (expected, expected));

        assert_eq!(
            cold("", ""),
            (ModAudioProfile::default(), ModAudioProfile::default())
        );
        assert_eq!(
            cold(
                ", audio: { attenuation: { minDistance: 50, maxDistance: 5 }, ghost: { drive: 7 } }",
                ", audio = { attenuation = { minDistance = 50, maxDistance = 5 }, ghost = { drive = 7 } }",
            ),
            (ModAudioProfile::default(), ModAudioProfile::default())
        );
    }

    #[test]
    fn mod_init_input_block_drains_in_both_runtimes_and_degrades_without_rejecting() {
        use crate::runtime::{ModInputBlock, ModInputCommand};

        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let cold = |js_input: &str, luau_input: &str| {
            let js = run_mod_init_quickjs(
                &quickjs,
                &format!(
                    "globalThis.__postretroModManifest = {{ name: 'Input', id: 'input', version: '1'{js_input} }};"
                ),
                "input.js",
            )
            .expect("an optional QuickJS input block must not reject the manifest");
            let luau = run_mod_init_luau(
                &[],
                &format!("return {{ name = 'Input', id = 'input', version = '1'{luau_input} }}"),
                "input.luau",
                Path::new("."),
            )
            .expect("an optional Luau input block must not reject the manifest");
            (js.input, luau.input)
        };

        let expected = Some(ModInputBlock {
            commands: vec![ModInputCommand {
                id: "sprint".to_string(),
                position: 1,
                gamepad: Some(Vec::new()),
                ..ModInputCommand::default()
            }],
            ..ModInputBlock::default()
        });
        assert_eq!(
            cold(
                ", input: { commands: [configureCommand('sprint', { gamepad: [] })] }",
                ", input = { commands = { configureCommand('sprint', { gamepad = {} }) } }",
            ),
            (expected.clone(), expected)
        );
        assert_eq!(cold("", ""), (None, None));
        assert_eq!(cold(", input: 5", ", input = 5"), (None, None));
    }

    #[test]
    fn mod_init_switching_matches_in_both_runtimes_and_omits_to_defaults() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Switch', id: 'switch', version: '1', switching: { commitOnDirectSelect: false, cycleCommitDwellMs: 125, blockDuringReload: true } };",
            "switch.js",
        )
        .expect("QuickJS switching manifest should parse");
        let luau = run_mod_init_luau(
            &[],
            "return { name = 'Switch', id = 'switch', version = '1', switching = { commitOnDirectSelect = false, cycleCommitDwellMs = 125, blockDuringReload = true } }",
            "switch.luau",
            Path::new("."),
        )
        .expect("Luau switching manifest should parse");
        let expected = SwitchingDescriptor {
            commit_on_direct_select: false,
            cycle_commit_dwell_ms: 125.0,
            block_during_reload: true,
        };
        assert_eq!(js.switching, expected);
        assert_eq!(luau.switching, expected);

        let js_default = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Default', id: 'default', version: '1' };",
            "default.js",
        )
        .expect("absent QuickJS switching block should default");
        let luau_default = run_mod_init_luau(
            &[],
            "return { name = 'Default', id = 'default', version = '1' }",
            "default.luau",
            Path::new("."),
        )
        .expect("absent Luau switching block should default");
        assert_eq!(js_default.switching, SwitchingDescriptor::default());
        assert_eq!(luau_default.switching, SwitchingDescriptor::default());
    }

    #[test]
    fn mod_init_commits_valid_fluids_and_keeps_the_manifest_when_one_is_rejected() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Fluids', id: 'fluids', version: '1', fluids: [{ name: 'water', viscosity: 2, viewTint: [0.1, 0.3, 0.4, 0.35], muffle: 0.8, surfaceOpacity: 0.6, enterSound: 'sfx/splash_in' }, { name: 'tar', viscosity: -1, viewTint: [0, 0, 0, 1], muffle: 1, surfaceOpacity: 1 }, { name: 'sludge', viscosity: 6, viewTint: [0.2, 0.3, 0.1, 0.5], muffle: 0.9, surfaceOpacity: 0.9 }], maps: [{ id: 'e1', path: 'maps/e1.prl', name: 'E1' }] };",
            "fluids.js",
        )
        .expect("a rejected fluid never rejects the QuickJS manifest");
        let luau = run_mod_init_luau(
            &[],
            "return defineMod({ name = 'Fluids', id = 'fluids', version = '1', fluids = { defineFluid({ name = 'water', viscosity = 2, viewTint = {0.1, 0.3, 0.4, 0.35}, muffle = 0.8, surfaceOpacity = 0.6, enterSound = 'sfx/splash_in' }), defineFluid({ name = 'tar', viscosity = -1, viewTint = {0, 0, 0, 1}, muffle = 1, surfaceOpacity = 1 }), defineFluid({ name = 'sludge', viscosity = 6, viewTint = {0.2, 0.3, 0.1, 0.5}, muffle = 0.9, surfaceOpacity = 0.9 }) }, maps = {{ id = 'e1', path = 'maps/e1.prl', name = 'E1' }} })",
            "fluids.luau",
            Path::new("."),
        )
        .expect("the Luau defineFluid helper builds a manifest a rejected fluid never rejects");
        assert_eq!(js.fluids, luau.fluids);
        assert_eq!(js.fluids.names(), ["water", "sludge"]);
        assert_eq!(js.fluids.index_of("sludge"), Some(1));
        for manifest in [&js, &luau] {
            assert_eq!(manifest.maps.len(), 1, "the rest of the manifest stands");
        }
    }

    // A bad swim block is dropped with a warning naming the field; the
    // descriptor and the mod still load, and the player wades.
    #[test]
    fn mod_init_drops_a_swim_block_whose_exit_depth_is_not_below_enter_depth_and_loads_the_mod() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let movement_js = "movement: { capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 }, ground: { speed: { walk: 7, run: 11, crouch: 3 }, accel: 10, stepHeight: 0.3 }, air: { forwardSteer: 0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0 }, fall: { terminalVelocity: 40 }, swim: { speed: 4.5, accel: 6, sinkSpeed: 0.8, enterDepth: 0.4, exitDepth: 0.4, fluidJumpVelocity: 6.5 } }";
        let capture = postretro_test_log_capture::LogCapture::start();
        let js = run_mod_init_quickjs(
            &quickjs,
            &format!(
                "globalThis.__postretroModManifest = {{ name: 'Swim', id: 'swim', version: '1', entities: [{{ canonicalName: 'player', components: {{ {movement_js} }} }}], maps: [{{ id: 'e1', path: 'maps/e1.prl', name: 'E1' }}] }};"
            ),
            "swim.js",
        )
        .expect("a bad swim block never rejects the QuickJS manifest");
        let movement_luau = movement_js.replace(": ", " = ");
        let luau = run_mod_init_luau(
            &[],
            &format!(
                "return defineMod({{ name = 'Swim', id = 'swim', version = '1', entities = {{ {{ canonicalName = 'player', components = {{ {movement_luau} }} }} }}, maps = {{{{ id = 'e1', path = 'maps/e1.prl', name = 'E1' }}}} }})"
            ),
            "swim.luau",
            Path::new("."),
        )
        .expect("a bad swim block never rejects the Luau manifest");
        for manifest in [&js, &luau] {
            let player = manifest
                .entities
                .iter()
                .find(|entity| entity.canonical_name.as_deref() == Some("player"))
                .expect("the player descriptor loads");
            let movement = player.movement.as_ref().expect("movement loads");
            assert_eq!(movement.swim, None, "the swim block is dropped");
            assert_eq!(movement.capsule.radius, 0.4, "the rest of movement stands");
            assert_eq!(manifest.maps.len(), 1, "the rest of the manifest stands");
        }
        let dropped: Vec<String> = capture
            .records()
            .into_iter()
            .filter(|record| {
                record.level == log::Level::Warn
                    && record.message.contains("`movement.swim.exitDepth`")
                    && record
                        .message
                        .contains("the movement.swim block was dropped")
            })
            .map(|record| record.message)
            .collect();
        assert_eq!(dropped.len(), 2, "one warning per runtime: {dropped:?}");
        assert_eq!(dropped[0], dropped[1], "the runtimes' diagnostics diverged");
    }

    #[test]
    fn mod_init_parses_named_factions_and_rejects_undeclared_archetype_names() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Factions', id: 'factions', version: '1', factions: [{ name: 'cabal' }, { name: 'resistance' }], sentiment: [{ fromFaction: 'cabal', toFaction: 'resistance', sentiment: -0.75, tolerance: 0.25 }], entities: [{ canonicalName: 'cabal_grunt', components: { faction: 'cabal' } }, { canonicalName: 'resistance_guard', components: { faction: 'resistance' } }] };",
            "factions.js",
        )
        .expect("QuickJS faction manifest should parse");
        let luau = run_mod_init_luau(
            &[],
            "local Combat = require('postretro/combat') return defineMod({ name = 'Factions', id = 'factions', version = '1', factions = { Combat.defineFaction('cabal'), Combat.defineFaction('resistance') }, sentiment = { Combat.sentiment('cabal', 'resistance', { sentiment = -0.75, tolerance = 0.25 }) }, entities = {{ canonicalName = 'cabal_grunt', components = { faction = 'cabal' } }, { canonicalName = 'resistance_guard', components = { faction = 'resistance' } }} })",
            "factions.luau",
            Path::new("."),
        )
        .expect("Luau faction SDK helpers should build a valid manifest");

        for manifest in [&js, &luau] {
            assert_eq!(manifest.factions.index_for_name("cabal"), Some(2.0));
            assert_eq!(manifest.factions.index_for_name("resistance"), Some(3.0));
            assert_eq!(manifest.sentiment.len(), 1);
            assert_eq!(manifest.sentiment[0].from_faction, "cabal");
            assert_eq!(manifest.sentiment[0].to_faction, "resistance");
            assert_eq!(manifest.sentiment[0].sentiment, -0.75);
            assert_eq!(manifest.sentiment[0].tolerance, Some(0.25));
            assert_eq!(manifest.factions.sentiment(2.0, 3.0), -0.75);
            let named = |name: &str| Some(name.to_string());
            assert_eq!(
                manifest.entity_faction_names,
                [named("cabal"), named("resistance"), None],
                "one row an entity, the engine's `fists` last"
            );
        }

        let js_error = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Bad Factions', id: 'bad-factions', version: '1', entities: [{ canonicalName: 'missing', components: { faction: 'missing' } }] };",
            "bad-factions.js",
        )
        .expect_err("undeclared QuickJS faction must reject mod init");
        let luau_error = run_mod_init_luau(
            &[],
            "return { name = 'Bad Factions', id = 'bad-factions', version = '1', entities = {{ canonicalName = 'missing', components = { faction = 'missing' } }} }",
            "bad-factions.luau",
            Path::new("."),
        )
        .expect_err("undeclared Luau faction must reject mod init");
        assert!(
            js_error
                .to_string()
                .contains("undeclared faction `missing`")
        );
        assert!(
            luau_error
                .to_string()
                .contains("undeclared faction `missing`")
        );
    }

    #[test]
    fn mod_init_default_weapon_placement_matches_in_both_runtimes_and_rejects_bad_shapes() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Placement', id: 'placement', version: '1', defaultWeaponPlacement: { positionFromCenter: { right: 0.4, up: -0.2, forward: 0.7 }, rotation: { yaw: 15 } } };",
            "placement.js",
        )
        .expect("QuickJS default weapon placement should parse");
        let luau = run_mod_init_luau(
            &[],
            "return { name = 'Placement', id = 'placement', version = '1', defaultWeaponPlacement = { positionFromCenter = { right = 0.4, up = -0.2, forward = 0.7 }, rotation = { yaw = 15 } } }",
            "placement.luau",
            Path::new("."),
        )
        .expect("Luau default weapon placement should parse");
        assert_eq!(js.default_weapon_placement, luau.default_weapon_placement);
        let placement = js
            .default_weapon_placement
            .expect("the authored default must survive cold manifest parsing");
        assert_eq!(placement.offset.right, 0.4);
        assert_eq!(placement.offset.up, -0.2);
        assert_eq!(placement.offset.forward, 0.7);
        assert_eq!(placement.rotation.yaw, 15.0);

        let absent_js = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Absent', id: 'absent', version: '1' };",
            "absent.js",
        )
        .expect("absent QuickJS placement should remain optional");
        let absent_luau = run_mod_init_luau(
            &[],
            "return { name = 'Absent', id = 'absent', version = '1' }",
            "absent.luau",
            Path::new("."),
        )
        .expect("absent Luau placement should remain optional");
        assert_eq!(absent_js.default_weapon_placement, None);
        assert_eq!(absent_luau.default_weapon_placement, None);

        let js_error = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Bad', id: 'bad', version: '1', defaultWeaponPlacement: 7 };",
            "bad.js",
        )
        .expect_err("non-object QuickJS placement must reject mod init");
        let luau_error = run_mod_init_luau(
            &[],
            "return { name = 'Bad', id = 'bad', version = '1', defaultWeaponPlacement = 7 }",
            "bad.luau",
            Path::new("."),
        )
        .expect_err("non-table Luau placement must reject mod init");
        assert!(js_error.to_string().contains("defaultWeaponPlacement"));
        assert!(luau_error.to_string().contains("defaultWeaponPlacement"));

        let js_function_error = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Bad Function', id: 'bad-function', version: '1', defaultWeaponPlacement: () => {} };",
            "bad-function.js",
        )
        .expect_err("QuickJS function placement must reject mod init");
        assert!(
            js_function_error
                .to_string()
                .contains("defaultWeaponPlacement")
        );
    }

    #[test]
    fn mod_init_switching_rejects_invalid_fields_in_both_runtimes() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        for (label, js_switching, luau_switching, field) in [
            (
                "missing required boolean",
                "{ cycleCommitDwellMs: 10, blockDuringReload: true }",
                "{ cycleCommitDwellMs = 10, blockDuringReload = true }",
                "commitOnDirectSelect",
            ),
            (
                "negative dwell",
                "{ commitOnDirectSelect: true, cycleCommitDwellMs: -1, blockDuringReload: false }",
                "{ commitOnDirectSelect = true, cycleCommitDwellMs = -1, blockDuringReload = false }",
                "cycleCommitDwellMs",
            ),
            (
                "nonfinite dwell",
                "{ commitOnDirectSelect: true, cycleCommitDwellMs: NaN, blockDuringReload: false }",
                "{ commitOnDirectSelect = true, cycleCommitDwellMs = 0/0, blockDuringReload = false }",
                "cycleCommitDwellMs",
            ),
        ] {
            let js_source = format!(
                "globalThis.__postretroModManifest = {{ name: 'Bad', id: 'bad', version: '1', switching: {js_switching} }};"
            );
            let js_error = run_mod_init_quickjs(&quickjs, &js_source, "bad.js")
                .expect_err("invalid QuickJS switching field must abort mod init");
            let luau_source = format!(
                "return {{ name = 'Bad', id = 'bad', version = '1', switching = {luau_switching} }}"
            );
            let luau_error = run_mod_init_luau(&[], &luau_source, "bad.luau", Path::new("."))
                .expect_err("invalid Luau switching field must abort mod init");
            assert!(
                js_error.to_string().contains(field),
                "{label}: QuickJS diagnostic must name {field}: {js_error}"
            );
            assert!(
                luau_error.to_string().contains(field),
                "{label}: Luau diagnostic must name {field}: {luau_error}"
            );
        }
    }

    #[test]
    fn mod_init_manifest_identity_accepts_bare_id_and_arbitrary_nonempty_version_in_both_runtimes()
    {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js = run_mod_init_quickjs(
            &quickjs,
            "globalThis.__postretroModManifest = { name: 'Dev', id: 'dev', version: 'build 4 / not semver' };",
            "identity.js",
        )
        .expect("bare id and arbitrary non-empty version must parse in QuickJS");
        let luau = run_mod_init_luau(
            &[],
            "return { name = 'Dev', id = 'dev', version = 'build 4 / not semver' }",
            "identity.luau",
            Path::new("."),
        )
        .expect("bare id and arbitrary non-empty version must parse in Luau");

        assert_eq!(
            (js.id.as_str(), js.version.as_str()),
            ("dev", "build 4 / not semver")
        );
        assert_eq!(
            (luau.id.as_str(), luau.version.as_str()),
            ("dev", "build 4 / not semver")
        );
    }

    #[test]
    fn mod_init_manifest_identity_rejects_missing_or_invalid_fields_in_both_runtimes() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");

        for (label, js_source, luau_source, expected_field) in [
            (
                "missing id",
                "globalThis.__postretroModManifest = { name: 'Dev', version: '1' };".to_string(),
                "return { name = 'Dev', version = '1' }".to_string(),
                "missing `id`",
            ),
            (
                "missing version",
                "globalThis.__postretroModManifest = { name: 'Dev', id: 'dev' };".to_string(),
                "return { name = 'Dev', id = 'dev' }".to_string(),
                "missing `version`",
            ),
            (
                "empty id",
                "globalThis.__postretroModManifest = { name: 'Dev', id: '', version: '1' };"
                    .to_string(),
                "return { name = 'Dev', id = '', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "65-byte id",
                format!(
                    "globalThis.__postretroModManifest = {{ name: 'Dev', id: '{}', version: '1' }};",
                    "a".repeat(65)
                ),
                format!(
                    "return {{ name = 'Dev', id = '{}', version = '1' }}",
                    "a".repeat(65)
                ),
                "`id` invalid",
            ),
            (
                "non-ascii id",
                "globalThis.__postretroModManifest = { name: 'Dev', id: 'déf', version: '1' };"
                    .to_string(),
                "return { name = 'Dev', id = 'déf', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "disallowed id character",
                "globalThis.__postretroModManifest = { name: 'Dev', id: 'bad/id', version: '1' };"
                    .to_string(),
                "return { name = 'Dev', id = 'bad/id', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "colon id",
                "globalThis.__postretroModManifest = { name: 'Dev', id: 'mod:dev', version: '1' };"
                    .to_string(),
                "return { name = 'Dev', id = 'mod:dev', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "single-dot id",
                "globalThis.__postretroModManifest = { name: 'Dev', id: '.', version: '1' };"
                    .to_string(),
                "return { name = 'Dev', id = '.', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "double-dot id",
                "globalThis.__postretroModManifest = { name: 'Dev', id: '..', version: '1' };"
                    .to_string(),
                "return { name = 'Dev', id = '..', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "three-dot id",
                "globalThis.__postretroModManifest = { name: 'Dev', id: '...', version: '1' };"
                    .to_string(),
                "return { name = 'Dev', id = '...', version = '1' }".to_string(),
                "`id` invalid",
            ),
            (
                "empty version",
                "globalThis.__postretroModManifest = { name: 'Dev', id: 'dev', version: '' };"
                    .to_string(),
                "return { name = 'Dev', id = 'dev', version = '' }".to_string(),
                "`version` invalid",
            ),
        ] {
            let js_error = run_mod_init_quickjs(&quickjs, &js_source, "identity.js")
                .expect_err("invalid QuickJS identity must reject");
            assert!(
                matches!(&js_error, ScriptError::InvalidArgument { .. })
                    && js_error.to_string().contains("identity.js")
                    && js_error.to_string().contains(expected_field),
                "{label} QuickJS error must name source and field: {js_error}"
            );
            let luau_error = run_mod_init_luau(&[], &luau_source, "identity.luau", Path::new("."))
                .expect_err("invalid Luau identity must reject");
            assert!(
                matches!(&luau_error, ScriptError::InvalidArgument { .. })
                    && luau_error.to_string().contains("identity.luau")
                    && luau_error.to_string().contains(expected_field),
                "{label} Luau error must name source and field: {luau_error}"
            );
        }
    }

    #[test]
    fn mod_init_trigger_pools_skip_malformed_entries_in_both_runtimes() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js_manifest = run_mod_init_quickjs(
            &quickjs,
            r#"
                globalThis.__postretroModManifest = {
                    name: "PoolMod",
                    id: "pool-mod",
                    version: "1",
                    triggerPools: [
                        { tag: "valid_pool", arm: 2, levels: ["campaign"] },
                        { tag: "invalid_pool", arm: -1 },
                    ],
                };
            "#,
            "pool-mod.js",
        )
        .expect("malformed pool entry should not abort QuickJS mod init");
        let luau_manifest = run_mod_init_luau(
            &[],
            r#"
                return {
                    name = "PoolMod",
                    id = "pool-mod",
                    version = "1",
                    triggerPools = {
                        { tag = "valid_pool", arm = 2, levels = { "campaign" } },
                        { tag = "invalid_pool", arm = -1 },
                    },
                }
            "#,
            "pool-mod.luau",
            Path::new("."),
        )
        .expect("malformed pool entry should not abort Luau mod init");

        assert_eq!(js_manifest.render, ModRenderProfile::default());
        assert_eq!(luau_manifest.render, ModRenderProfile::default());
        assert_eq!(js_manifest.trigger_pools, luau_manifest.trigger_pools);
        assert_eq!(js_manifest.trigger_pools.len(), 1);
        let pool = &js_manifest.trigger_pools[0];
        assert_eq!(pool.tag, "valid_pool");
        assert_eq!(pool.arm, TriggerPoolArm::Count(2));
        assert_eq!(pool.levels, ["campaign"]);
    }

    #[test]
    fn mod_init_preserves_impact_event_descriptors_in_both_runtimes() {
        let registry = PrimitiveRegistry::new();
        let quickjs = QuickJsSubsystem::new(&registry, &crate::quickjs::QuickJsConfig::default())
            .expect("QuickJS subsystem should initialize");
        let js_manifest = run_mod_init_quickjs(
            &quickjs,
            r#"
                globalThis.__postretroModManifest = {
                    name: "Impact Mod",
                    id: "impact-mod",
                    version: "1",
                    events: [{
                        kind: "impact",
                        id: "crate-break",
                        isOverride: false,
                        levels: ["campaign"],
                        filter: { tag: "crate" },
                        policy: [{
                            primitive: "setState",
                            target: "@impact.target",
                            args: { name: "hits", value: { op: "input", name: "@state.hits" } },
                        }],
                    }],
                };
            "#,
            "impact-mod.js",
        )
        .expect("QuickJS impact event manifest should parse");
        let luau_manifest = run_mod_init_luau(
            &[],
            r#"
                return {
                    name = "Impact Mod",
                    id = "impact-mod",
                    version = "1",
                    events = {{
                        kind = "impact",
                        id = "crate-break",
                        isOverride = false,
                        levels = { "campaign" },
                        filter = { tag = "crate" },
                        policy = {{
                            primitive = "setState",
                            target = "@impact.target",
                            args = { name = "hits", value = { op = "input", name = "@state.hits" } },
                        }},
                    }},
                }
            "#,
            "impact-mod.luau",
            Path::new("."),
        )
        .expect("Luau impact event manifest should parse");

        assert_eq!(js_manifest.events, luau_manifest.events);
        assert_eq!(js_manifest.events.len(), 1);
        let event = &js_manifest.events[0];
        assert_eq!(event.id, "crate-break");
        assert!(!event.is_override);
        assert_eq!(event.levels, ["campaign"]);
        assert_eq!(event.filter_tag.as_deref(), Some("crate"));
        assert_eq!(
            event.policy,
            vec![serde_json::json!({
                "primitive": "setState",
                "target": "@impact.target",
                "args": {
                    "name": "hits",
                    "value": { "op": "input", "name": "@state.hits" },
                },
            })]
        );
    }
}

#[cfg(test)]
#[path = "life_state_manifest_tests.rs"]
mod life_state_manifest_tests;

#[cfg(test)]
#[path = "equipment_surface_tests.rs"]
mod equipment_surface_tests;
