// Postretro engine entry point, boot state machine, and level-load orchestration.
// See: context/lib/boot_sequence.md §3 · context/lib/index.md

// Per-tick navigation-agent steering: replan budget, waypoint following, and
// separation, built on the agent controller and `nav::find_path_from_in`.
#[cfg(feature = "dev-tools")]
mod agent_diagnostics;
mod app;
mod camera;
mod local_eye;
use local_eye::{
    PresentedAimPose, apply_authoritative_mover_corrections, apply_mover_yaw_carry,
    follow_camera_to_local_pawn, local_pawn_eye_position, local_player_ground, pawn_eye_position,
};
#[cfg(test)]
use local_eye::{
    effective_render_yaw, mover_yaw_render_residual, world_up_yaw_delta, yaw_after_mover_carry,
};
mod client_assist;
#[cfg(test)]
mod coop_fixture_tests;
#[cfg(test)]
mod defense_layer_write_gate_tests;
mod fluid_presentation;
mod frame_eye;
mod frame_loop;
mod host_activations;
mod host_overlays;
mod life_state_clock;
mod life_state_display;
mod life_state_eye;
#[cfg(test)]
mod presentation_budget_measurement_tests;
#[cfg(test)]
mod press_camera_tests;
mod respawn_placements;
mod spawn_pose;
#[cfg(test)]
mod candidate_cull {
    pub use postretro_renderer::{GatherStatus, gather_candidate_leaves};
}
#[cfg(test)]
mod candidate_cull_mirror;
#[cfg(test)]
mod candidate_cull_probes;
use postretro_physics::collision;
mod content_hash;
// Per-stage CPU frame timing (`POSTRETRO_CPU_TIMING`).
mod cpu_timing;
// App-side diagnostics for baked door-to-portal occluder associations. Keeps
// the render-only blocked portal buffer inspectable without changing gameplay.
#[cfg(feature = "dev-tools")]
mod door_occluder_diagnostics;
pub(crate) use postretro_sim::frame_timing;
use postretro_sim::{impact_effects, impact_policy};
mod client_weapon;
mod input;
mod sim_intents;
mod weapon_observers;
// Level-load stages on the engine load pool: prep from the staged parse.
mod level_load;
// App-side lightmap cell-block residency: demand from the baked set, block
// reads through the shared issuer, and bounded renderer drain batches.
mod lightmap_streaming;
// The engine load pool: the one place level-load CPU work runs.
mod load_pool;
use postretro_physics::kinematic_mover;
use postretro_sim::mover_commands;
mod mod_digest;
// The core count every engine thread pool sizes from; tests emulate fewer.
mod parallelism;
use postretro_physics::movement;
// App-side debug-line geometry for rotating kinematic movers. This owns no GPU
// state; the renderer only consumes its emitted lines.
#[cfg(feature = "dev-tools")]
mod mover_diagnostics;
// App-side bridge from the net endpoint's dev lag proxy to the Network tab.
#[cfg(feature = "dev-tools")]
mod network_diagnostics;
// The runtime nav graph is built in every build whenever a level carries a
// baked navmesh; pathfinding consumes its query surface.
use postretro_sim::nav;
#[cfg(feature = "dev-tools")]
use postretro_sim::set_debug_agent_destination;
// Engine-side netcode glue: role selection, the optional endpoint held by `App`,
// game-logic-owned serialize/apply, interpolation, prediction, and reconciliation.
// The ONLY engine code that touches the registry on behalf of replication.
// See `context/lib/entity_model.md` §6.
use postretro_netcode as netcode;
// Localhost-only, bytes-only transport for windowed live introspection. The
// main-thread service that parses requests is added separately.
#[cfg(feature = "observe-live")]
mod observe_live;
// Shared batch/live observability vocabulary: dump filters, entity documents,
// and deterministic JSON output. The headless driver remains observability-only.
// See: context/plans/done/agentic-observability
#[cfg(any(feature = "observability", feature = "observe-live"))]
mod observability;
// Static offscreen frame-capture scene parser and renderer driver. It exits
// before boot constructs winit state, so this remains independent of UI.
#[cfg(feature = "capture")]
mod capture;
mod options;
mod os_preferences;
// Camera-route playback: flies the windowed camera along a pose file and
// writes a per-frame record.
#[cfg(feature = "dev-tools")]
mod playback;
use postretro_sim::weapon;
pub(crate) use postretro_sim::{
    presentation_pool, resolve_mesh_entity_bindings, resolve_mesh_entity_bindings_for_entities,
};

mod ghost_links;
// App-side reflection-probe residency policy: per-class pools filled from
// cell-graph demand. It never owns GPU objects.
mod probe_streaming;
mod projectile_emergence;
mod render;
mod render_preparation;
mod runtime_movers;
mod runtime_seams;
mod runtime_teleporters;
mod seam_crossing;
use postretro_sim::scripting;
// Live session-lifetime container: all session-lifetime state (scripting core,
// audio, net endpoint, input/UI/modal group, and their bridges and registries),
// held on `App` as `Option<Session>` and built after the first visible frame.
// See: context/lib/boot_sequence.md §1
mod session;
// App-side session policy for streamed SH targets, bounded loader batches, and
// renderer outcomes. It never owns GPU objects.
mod sh_streaming;
mod sound_events;
mod status_presentation;
// Resource-neutral read issuer, drain budget, and id-49 hint decode shared by
// every streamed resource.
mod streaming;
use postretro_sim::{sim, spawner, sprite_collection};
mod startup;
mod telemetry;
use postretro_sim::trigger_bindings;
#[cfg(test)]
use postretro_sim::trigger_commands;
#[cfg(feature = "dev-tools")]
mod trigger_diagnostics;
use postretro_sim::{trigger_pools, trigger_system};
mod view_feel;

#[cfg(test)]
use postretro_sim::alloc_probe;

// Rooted here (not under `scripting/`) so `gen_script_types.rs` can reuse the
// `scripting` tree via `#[path]` without pulling in wgpu/engine-dependent code.
mod scripting_systems;

// Test-only counting global allocator. `#[global_allocator]` must annotate a
// crate-root static, so the static lives here; the allocator type and its
// counter live in `alloc_probe`. Gated on `#[cfg(test)]` so it never touches
// the production binary. This binary's zero-allocation tests (CPU timing,
// lightmap streaming, emitter bridge) arm the probe against it.
// See: context/lib/testing_guide.md §Resource bounds
#[cfg(test)]
#[global_allocator]
static COUNTING_ALLOCATOR: alloc_probe::CountingAllocator = alloc_probe::CountingAllocator;

use std::collections::{HashMap, VecDeque};
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(feature = "observe-live")]
use std::sync::mpsc;
#[cfg(feature = "observe-live")]
use std::thread::JoinHandle;
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use anyhow::{Context, Result};
use glam::{Quat, Vec3};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, KeyEvent, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey, PhysicalKey};
use winit::window::{Window, WindowAttributes};

#[cfg(test)]
use crate::app::ui_actions::{
    UiButtonAction, apply_pause_menu_nav_policy, apply_running_cancel_policy,
    classify_ui_button_action, focused_button_on_press, route_ui_button_action,
};
use crate::camera::Camera;
use crate::frame_timing::{FrameRateMeter, FrameTiming, InterpolableState};
use crate::input::{Action, ButtonState, DiagnosticAction, InputFocus};
// Owns the apply-before-detect stage order of the frame's replicated-state path.
// See: context/lib/networking.md
use crate::netcode::frame_order;
use crate::render::Renderer;
use crate::scripting::state_persistence::{
    overlay_client_local_per_owner_state, sync_client_per_owner_projection,
};
pub(crate) use crate::session::store_saves::{
    answer_final_character_requests, apply_host_join_seed,
    maybe_save_connected_client_per_owner_state, save_connected_client_per_owner_state,
};
// Session-owned types referenced in `main.rs` only by `#[cfg(test)]` code, so
// they are gated test-only to keep the bin build warning-free.
use crate::startup::{
    BootState, FRONTEND_CLEAR_COLOR, InFlightLevelLoad, LevelRequest, LevelSource, SplashSource,
    StartupTimings,
};
#[cfg(test)]
use postretro_scripting_core::reaction_dispatch::ProgressTracker;
#[cfg(test)]
use postretro_scripting_core::runtime::ScriptRuntime;
// Positional-map-path recovery lives with boot construction; re-exported at the
// crate root so `crate::resolve_map_path` keeps resolving for the netcode CLI
// tests. Test-only: the boot path calls it through `startup::session`.
#[cfg(test)]
pub(crate) use crate::startup::session::resolve_map_path;
#[cfg(test)]
use postretro_entities::Transform;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::{ComponentKind, ComponentValue, ScriptCtx, SystemReactionCommand};
#[cfg(test)]
use postretro_foundation::LEGACY_WEAPON_PLACEMENT;
#[cfg(test)]
use postretro_foundation::resolve_weapon_placement;
use postretro_foundation::{ModThemeTokens, SwitchingDescriptor, WeaponPlacementDescriptor};
use postretro_net::wire::{ClosingCause, DivergenceReason, ServerControlMessage};
use postretro_scripting_core::data_descriptors::RegisteredUiTree;
#[cfg(test)]
use postretro_scripting_core::reaction_dispatch::fire_named_event;
use postretro_scripting_core::reaction_dispatch::{
    dispatch_deferred_named_events_with_sequences, fire_named_event_with_sequences,
};
use postretro_scripting_core::runtime::{
    Frontend, MenuCamera, ReloadSummary, StagedManifestCommitOutcome,
};
use postretro_scripting_core::staged_manifest::{
    StagedManifestBuildResult, StagedManifestBuildStatus,
};
#[cfg(any(test, feature = "dev-tools"))]
use postretro_visibility::VisibleCells;

/// Fraction of a vignette reaction's single `durationMs` spent ramping in. The
/// author supplies one duration (mirroring `flashScreen`); the drain splits it
/// into a short rise so the vignette eases in rather than snapping to peak, with
/// the remainder spent decaying back to rest. See `dispatch_system_commands`.
const VIGNETTE_RISE_FRACTION: f32 = 0.2;

/// Queue one tick's weapon events for the frame drain: fire, dry fire, impact
/// and spawn first, then that tick's reload outcomes. Each was stamped at its
/// tick with its emitter and weapon, so the drain never re-resolves either.
fn append_tick_weapon_script_events(
    pending: &mut Vec<postretro_sim::emission::WeaponEmission>,
    weapon_events: Vec<postretro_sim::emission::WeaponEmission>,
    reload_events: Vec<postretro_sim::emission::WeaponEmission>,
) {
    pending.extend(weapon_events);
    pending.extend(reload_events);
}

/// Route client Control messages through App-owned composition. Netcode owns
/// transport state and registry replication; level following, input latches,
/// presentation pools, and client-local UI state remain above that boundary.
fn client_drain_control(app: &mut App, controls: Vec<ServerControlMessage>) {
    // A spawn-pose hint the reveal frame held moves a Running, unarmed
    // stand-in before this drain and its snapshots.
    app.apply_held_spawn_pose_hint();
    app.client_left_in_control_drain = false;
    for control in controls {
        // A host-side ending lands this client where a leave does; nothing
        // after it in the batch, such as a relevel, may steer it.
        if app.client_left_in_control_drain {
            log::debug!("[Net] {control:?} dropped: the session already ended");
            continue;
        }
        app.observe_client_control(&control);
        match control {
            ServerControlMessage::Relevel {
                catalog_id,
                level_life,
            } => app.follow_relevel_catalog(catalog_id, level_life),
            // The client arm owns the next-step hint: `DivergenceReason`'s
            // `Display` also feeds the host's rejection log. `--mod` names a
            // folder under `content/`, which can differ from the declared id.
            ServerControlMessage::Divergence(DivergenceReason::Closing(ClosingCause::ModId {
                expected,
                received,
                expected_version,
                received_version,
            })) => {
                log::error!(
                    "[Net] incompatible host: host runs mod {expected} ({expected_version}), this client runs {received} ({received_version}); relaunch with --mod <folder>, where content/<folder> declares mod id {expected}"
                );
                app.client_left_in_control_drain =
                    app.leave_session(startup::lifecycle::session_membership::LeaveCause::Refused(
                        startup::lifecycle::session_entry::EndCause::RefusedMod,
                    ));
            }
            ServerControlMessage::Divergence(DivergenceReason::Closing(ClosingCause::Password)) => {
                log::warn!("[Net] the host refused this session password");
                app.client_left_in_control_drain =
                    app.leave_session(startup::lifecycle::session_membership::LeaveCause::Refused(
                        startup::lifecycle::session_entry::EndCause::RefusedPassword,
                    ));
            }
            ServerControlMessage::Divergence(DivergenceReason::Closing(
                ClosingCause::SessionEnded,
            )) => {
                app.client_left_in_control_drain = app.leave_session(
                    startup::lifecycle::session_membership::LeaveCause::SessionEnded,
                );
            }
            ServerControlMessage::Divergence(DivergenceReason::Closing(cause)) => {
                log::error!(
                    "[Net] incompatible host: {}",
                    DivergenceReason::Closing(cause)
                );
                // A different engine build reads as a failed connect: naming
                // a version mismatch is its own roadmap item.
                app.client_left_in_control_drain =
                    app.leave_session(startup::lifecycle::session_membership::LeaveCause::Refused(
                        startup::lifecycle::session_entry::EndCause::ConnectFailed,
                    ));
            }
            ServerControlMessage::Divergence(DivergenceReason::Holding(cause)) => {
                if cause.is_revealed_hold() {
                    log::info!(
                        "[Net] host is holding this client until both peers reveal the level: {cause:?}"
                    );
                } else {
                    log::warn!("[Net] host is holding this client for content parity: {cause:?}");
                }
                if let Some(session) = app.session.as_mut()
                    && let Some(endpoint) = session.net_endpoint.as_mut()
                {
                    let mut registry = session.scripting.script_ctx.registry.borrow_mut();
                    endpoint.demote_client_state(&mut registry);
                    registry.clear_presentation_spawns();
                    drop(registry);
                    app.client_weapon
                        .suspend(&session.scripting.script_ctx.registry.borrow());
                    session.gameplay_input_latch.clear();
                    session.presentation_pool.clear_world_instances();
                    session.client_overlay_facts.clear();
                }
                app.client_fire_resolutions.clear();
                app.client_predicted_shots.clear();
                app.client_weapon.clear();
                app.active_slot_resync.reset();
                app.client_assist.reset();
                app.observer_weapon_cues.clear();
                // Received link state is dropped with every other replicated
                // state; links ramp back to local spawn state.
                app.ghost_links.reset_received_state();
                // So are the Ghost bus script fields: the bus returns to this
                // peer's manifest profile, and the ghost voices that state
                // admitted are released, as unload releases them.
                app.drop_script_ghost_audio();
                if let Some(audio) = app
                    .session
                    .as_mut()
                    .and_then(|session| session.audio.as_mut())
                {
                    audio.fade_out_ghost_voices();
                }
                // Demotion dropped the host's tuning: until the next one
                // installs, this client's volumes keep gravity and push but
                // every fluid is dry.
                app.refresh_environment_fluids();
            }
            ServerControlMessage::Tuning(bytes) => {
                let script_ctx = app
                    .session
                    .as_ref()
                    .map(|session| session.scripting.script_ctx.clone());
                let descriptors = script_ctx
                    .as_ref()
                    .map(|script_ctx| script_ctx.data_registry.borrow().entities.clone())
                    .unwrap_or_default();
                if let Some(session) = app.session.as_mut()
                    && let Some(endpoint) = session.net_endpoint.as_mut()
                {
                    let mut registry = session.scripting.script_ctx.registry.borrow_mut();
                    endpoint.install_tuning_payload(&bytes, &mut registry, &descriptors);
                }
                // The host's fluid table rides this payload. Re-resolve the
                // installed volumes against it before any prediction or replay
                // this frame reads them with the payload's viscosities.
                app.refresh_environment_fluids();
            }
            ServerControlMessage::SpawnPoseHint(hint) => app.receive_spawn_pose_hint(hint),
            // Held until the leave saves it: a snapshot the host sent before
            // its end may still apply after this, and must not win.
            ServerControlMessage::FinalCharacter { slots, loadout } => {
                app.received_final_character =
                    Some(crate::session::store_saves::ReceivedFinalCharacter { slots, loadout });
            }
            // The latest loadout this client's host returned, at a level
            // start or checkpoint: what its character saves carry.
            ServerControlMessage::CharacterLoadout { loadout } => {
                if let Some(session) = app.session.as_mut() {
                    crate::session::store_saves::save_client_character_loadout(session, &loadout);
                }
                app.received_host_loadout = Some(loadout);
            }
            // The transport answers a challenge itself and never surfaces one.
            ServerControlMessage::PasswordChallenge { .. } => {}
            ServerControlMessage::SessionRoster(roster) => {
                let Some(session) = app.session.as_mut() else {
                    continue;
                };
                let (changed, open_seats, newly_assigned_seat) = {
                    let Some(netcode::NetEndpoint::Client { session_status, .. }) =
                        session.net_endpoint.as_mut()
                    else {
                        continue;
                    };
                    let previous_seat = session_status.local_seat();
                    let previous_open_seats = session_status.open_seats();
                    let (_, open_seats) = netcode::apply_client_session_roster(
                        session_status,
                        &mut session.scripting.script_ctx.slot_table.borrow_mut(),
                        roster,
                    );
                    let local_seat = session_status.local_seat();
                    session.session_players.apply_roster(
                        session_status,
                        &mut session.scripting.script_ctx.slot_table.borrow_mut(),
                    );
                    let newly_assigned_seat = (previous_seat != local_seat)
                        .then_some(local_seat)
                        .flatten();
                    // Status and name changes republish the roster; only a
                    // changed seat count is worth a log line.
                    let changed = previous_open_seats != Some(open_seats);
                    (changed, open_seats, newly_assigned_seat)
                };
                if let (Some(local_seat), Some(persisted)) =
                    (newly_assigned_seat, session.persisted_state.as_ref())
                {
                    let identity = session.scripting.script_runtime.store_identity().cloned();
                    let membership = session
                        .scripting
                        .script_runtime
                        .committed_store_slots()
                        .clone();
                    for warning in overlay_client_local_per_owner_state(
                        &mut session.scripting.script_ctx.slot_table.borrow_mut(),
                        persisted,
                        identity.as_ref(),
                        &membership,
                        session.character_claim().0,
                        local_seat,
                    ) {
                        log::warn!("[State] {warning}");
                    }
                }
                if let Some(local_seat) = newly_assigned_seat {
                    sync_client_per_owner_projection(
                        &mut session.scripting.script_ctx.slot_table.borrow_mut(),
                        local_seat,
                    );
                }
                if changed {
                    log::info!("[Net] {open_seats} session seats remain open");
                }
            }
        }
    }
    // The reveal frame drains Control once, after the reveal edge, so a hint
    // that drain brought waits for the next one.
    app.end_reveal_frame_spawn_pose_hold();
    app.client_left_in_control_drain = false;
    // Participation is read once the batch has drained: a hold then a
    // re-promotion in one update publishes `waiting`, then `playing`.
    app.publish_client_participation();
    // A connection that ended without a cause in this drain (a lost host,
    // or a connect whose attempts all failed) takes the leave path too.
    app.follow_client_connection_end();
}

/// Rebuild the render-only blocked-portal input from the final post-tick mover
/// phase. It is intentionally cleared before every refill so a prior map or
/// phase can never leave a portal latched closed.
fn rebuild_blocked_portals(
    blocked_portals: &mut Vec<bool>,
    world: Option<&postretro_level_loader::LevelWorld>,
    registry: &postretro_entities::EntityRegistry,
) {
    blocked_portals.clear();
    let Some(world) = world else {
        return;
    };
    blocked_portals.resize(world.portals.len(), false);

    for (_, value) in registry.iter_with_kind(ComponentKind::KinematicMover) {
        let ComponentValue::KinematicMover(mover) = value else {
            continue;
        };
        if !kinematic_mover::mover_is_docked_closed(mover) {
            continue;
        }
        for &portal_id in &mover.sealed_portal_ids {
            if let Some(blocked) = blocked_portals.get_mut(portal_id as usize) {
                *blocked = true;
            }
        }
    }
}

/// Execute a batch of post-tick named events through the sequence-aware path.
/// Plain `fire_named_event` only collects primitive `on_complete` names; it does
/// not execute primitive or sequence bodies. An event carrying an emitter
/// publishes it, so a reaction's `playSound` can play `at: on.emitter`; an
/// event without one (deaths, follow-ups) publishes none.
fn drain_named_events_with_sequences<I, S>(
    events: I,
    origin: postretro_entities::FireOrigin,
    data_registry: &postretro_entities::DataRegistry,
    sequence_registry: &postretro_scripting_core::sequence::SequencedPrimitiveRegistry,
    reaction_registry: &postretro_scripting_core::reaction_registry::ReactionPrimitiveRegistry,
    system_registry: &postretro_scripting_core::reaction_registry::SystemReactionRegistry,
    script_ctx: &postretro_entities::ScriptCtx,
) -> Vec<(String, postretro_entities::FireOrigin)>
where
    I: IntoIterator<Item = (S, Option<postretro_entities::Emitter>)>,
    S: AsRef<str>,
{
    let mut chained = Vec::new();
    for (event_name, emitter) in events {
        let event_name = event_name.as_ref();
        let context = Some(
            postretro_scripting_core::reaction_dispatch::NamedEventDispatchContext {
                source: format!("named:{event_name}"),
                values: &[],
                emitter,
                origin: origin.clone(),
            },
        );
        chained.extend(fire_named_event_with_sequences(
            event_name,
            data_registry,
            sequence_registry,
            reaction_registry,
            system_registry,
            script_ctx,
            context,
        ));
    }
    chained
}

fn staged_ui_commit_payload(
    result: &StagedManifestBuildResult,
    outcome: &StagedManifestCommitOutcome,
) -> Option<(Vec<RegisteredUiTree>, ModThemeTokens, Option<Frontend>)> {
    if !matches!(outcome, StagedManifestCommitOutcome::Committed { .. }) {
        return None;
    }

    match &result.status {
        StagedManifestBuildStatus::Built(manifest) => Some((
            manifest.ui_trees.clone(),
            manifest.theme.clone(),
            manifest.frontend.clone(),
        )),
        StagedManifestBuildStatus::NoStartScript => {
            Some((Vec::new(), ModThemeTokens::default(), None))
        }
        StagedManifestBuildStatus::Failed => None,
    }
}

fn apply_menu_camera_pose(
    camera: &mut Camera,
    frame_timing: &mut FrameTiming,
    menu_camera: &MenuCamera,
) {
    let position = Vec3::from_array(menu_camera.position);
    camera.position = position;
    camera.yaw = menu_camera.yaw;
    camera.pitch = menu_camera.pitch;
    frame_timing.hold_state(InterpolableState::new(position));
}

fn frontend_root_is_pushed(
    modal_stack: &postretro_ui::modal_stack::ModalStack,
    preferred_name: &str,
) -> bool {
    modal_stack.contains_pushed(preferred_name)
        || modal_stack.contains_pushed(postretro_ui::demo::FRONTEND_MENU_NAME)
}

/// Collect the distinct, non-empty holder and attachment model handles currently
/// in the registry, preserving first-seen order. GPU-free: this is the pure half
/// of the level-load model sweep — the renderer's GPU upload happens in the
/// caller, once per returned handle, so each distinct model is uploaded exactly
/// once.
///
/// Empty handles are skipped: a `prop_mesh` with an absent/empty `model` logs a
/// warning at spawn time and renders nothing; there is nothing to upload for it.
/// Each returned string is the VERBATIM renderer cache key — it matches the
/// per-frame draw planner's `ModelHandle` (built from the same `mesh.model`).
/// `load_skinned_model` caches under this string but opens the glTF from
/// `content_root.join(handle)`, so the caller passes both the handle and the
/// content root (open path and cache key are deliberately decoupled).
fn distinct_mesh_models(registry: &postretro_entities::EntityRegistry) -> Vec<String> {
    use postretro_entities::{ComponentKind, ComponentValue};

    let mut seen = std::collections::HashSet::new();
    let mut ordered = Vec::new();
    let mut add_model = |model: &str| {
        if !model.is_empty() && seen.insert(model.to_string()) {
            ordered.push(model.to_string());
        }
    };
    for (_id, value) in registry.iter_with_kind(ComponentKind::Mesh) {
        let ComponentValue::Mesh(mesh) = value else {
            continue;
        };
        add_model(&mesh.model);
        for attachment in &mesh.attachments {
            add_model(&attachment.model);
        }
    }
    ordered
}

/// Resolve presentation attached by the listen-host accept lifecycle after the
/// install-time model sweep. Kept as a named seam so acceptance cannot depend on
/// a later weapon-attachment change to make the body animation usable.
fn resolve_accepted_host_pawn_presentation(
    registry: &mut postretro_entities::EntityRegistry,
    tables: &scripting_systems::mesh_anim::MeshClipTables,
    hit_zone_store: &scripting_systems::hit_zones::HitZoneStore,
    pawn: postretro_entities::EntityId,
) {
    resolve_mesh_entity_bindings_for_entities(registry, tables, hit_zone_store, [pawn]);
}

/// Level-load cross-check: for every archetype that declares both a mesh model
/// and `health.zoneMultipliers`, warn ONCE per archetype per declared tag that
/// names no zone on the spawned model. The unknown set is computed by the pure,
/// unit-tested `unknown_zone_multiplier_tags`; this is a thin warn-only caller,
/// modeled on `resolve_mesh_entity_bindings`. An archetype whose model has no
/// hit-zone entry (load failed, or an AABB-only model) treats every declared tag
/// as unknown — the model carries no zones to satisfy them.
fn warn_unknown_zone_multipliers(
    descriptors: &[postretro_entities::EntityTypeDescriptor],
    store: &scripting_systems::hit_zones::HitZoneStore,
) {
    for desc in descriptors {
        let (Some(mesh), Some(health)) = (desc.mesh.as_ref(), desc.health.as_ref()) else {
            continue;
        };
        if health.zone_multipliers.is_empty() {
            continue;
        }
        let handle = postretro_model::ModelHandle::from(mesh.model.clone());
        let declared = health.zone_multipliers.keys().map(String::as_str);
        // A model with no hit-zone entry carries no zones: every declared tag is
        // unknown. Pass an empty zone table so the cross-check reports them all.
        let empty_zones: Vec<Option<postretro_model::gltf_loader::JointZone>> = Vec::new();
        let joint_zones = store
            .get(&handle)
            .map(|m| m.joint_zones.as_slice())
            .unwrap_or(&empty_zones);
        let unknown =
            scripting_systems::hit_zones::unknown_zone_multiplier_tags(declared, joint_zones);
        let archetype = desc.canonical_name.as_deref().unwrap_or("<unnamed>");
        for tag in &unknown {
            log::warn!(
                "[HitZones] archetype '{archetype}' declares health.zoneMultipliers tag '{tag}' \
                 absent from model '{}' — that multiplier never applies",
                mesh.model,
            );
        }
    }
}

// Policy chokepoint: the frame loop queues a staged build only when a changed
// path matched the active mod-init dependency set (classified by ScriptRuntime).
fn reload_summary_requires_mod_init(summary: ReloadSummary) -> bool {
    summary.mod_init
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    // Help and unknown flags exit before anything else: no telemetry run, no
    // logger, no capture or headless branch, no window.
    startup::cli_flags::exit_on_help_or_unknown_flag(&args);
    // Telemetry's `run_start` precedes every log record, so the hub starts
    // before the logger. Every exit main returns through writes `run_end`;
    // a panic unwinding out of the body writes it from the guard.
    let consumer = telemetry::start_engine_run(&args);
    telemetry::install_engine_logger(consumer);
    let result = postretro_telemetry::run_guarded(run_engine);
    telemetry::end_engine_run(&result);
    result
}

fn run_engine() -> Result<()> {
    log::info!("[Engine] Postretro starting");
    // No-op unless built with the `tracy` feature.
    postretro_stage_timing::start_external_profiler();

    // Build boot-lifetime `App` state (args, content root, camera, frame
    // timing, the `pending_session` bundle) and the event loop. The entire
    // `Session` (options I/O, audio, scripting core, input/UI/modal group,
    // net endpoint) is constructed post-first-pixel by `Session::build` via
    // `install_pending_session`. Mod init and the first level load are
    // deferred to the splash loop. See: context/lib/boot_sequence.md §1.
    let startup::BootSession {
        event_loop,
        mut app,
    } = startup::build_session()?;

    event_loop
        .run_app(&mut app)
        .context("event loop terminated with error")?;

    app.exit_result
}

fn window_attributes() -> WindowAttributes {
    // The window is created VISIBLE (winit default). A "create hidden, reveal
    // after first present" scheme was tried to suppress the Windows
    // pre-first-present white flash but caused a boot HANG on Windows: winit's
    // `request_redraw()` uses `RedrawWindow(.., RDW_INTERNALPAINT)`, and Windows
    // does not deliver `WM_PAINT`/`RedrawRequested` to an invisible window — so
    // the redraw-driven splash loop (default `ControlFlow::Wait`, blocking in
    // `MsgWaitForMultipleObjectsEx`) never advanced past frame 0 and never
    // revealed the window. A booting engine with a brief cosmetic flash is
    // strictly better than a hang. A proper flash fix needs a platform approach
    // that does not gate the first frame on an OS paint event delivered to a
    // hidden window (e.g. a Win32 class background brush matching the splash
    // color). See: context/lib/boot_sequence.md §1 (Splash state machine).
    Window::default_attributes()
        .with_title("Postretro")
        .with_inner_size(winit::dpi::LogicalSize::new(1280, 720))
}

/// Resolve the per-tick crouch intent bit from `crouch_mode` and the current
/// `Action::Crouch` button state, advancing the persistent toggle `latch`.
///
/// This is the input-layer toggle-vs-hold resolution (extracted as a free
/// function so the latch/edge logic is unit-testable; the call site in the
/// movement-tick assembly calls it with `&mut self.crouch_toggle_active`):
///   - `Hold`: the intent tracks the button LEVEL (`Pressed | Held`); the latch
///     is left untouched and is inert in this mode.
///   - `Toggle`: a `ButtonState::Pressed` RISING EDGE flips the latch; the
///     latched value is returned. One press latches on, the next latches off.
///
/// The returned bit is the only thing the movement intent ever sees — never the
/// raw button or the mode (the toggle-vs-hold ownership rule).
fn resolve_crouch_intent(mode: options::CrouchMode, button: ButtonState, latch: &mut bool) -> bool {
    match mode {
        options::CrouchMode::Hold => button.is_active(),
        options::CrouchMode::Toggle => {
            if matches!(button, ButtonState::Pressed) {
                *latch = !*latch;
            }
            *latch
        }
    }
}

/// The sprint twin of [`resolve_crouch_intent`]: in toggle mode each press edge
/// of the resolved command (a hold binding's edge comes when its threshold
/// passes) flips the latch.
fn resolve_sprint_intent(mode: options::SprintMode, button: ButtonState, latch: &mut bool) -> bool {
    match mode {
        options::SprintMode::Hold => button.is_active(),
        options::SprintMode::Toggle => {
            if matches!(button, ButtonState::Pressed) {
                *latch = !*latch;
            }
            *latch
        }
    }
}

/// What one frame's gamepad poll asks of the App once the session borrow ends.
#[derive(Debug, Default, Clone, Copy)]
struct GamepadPollVotes {
    /// A gamepad nav intent arrived: a `focus`-mode signal.
    nav_seen: bool,
    /// `nav.menu` (gamepad Start) was pressed.
    menu_toggle: bool,
    /// A pad disconnect or switch lifted Shoot or AltFire to neutral.
    weapon_lifted: bool,
}

/// Poll the gamepad once in the Input stage, before the `UiDispatch`
/// `take_ready`/`advance_frame` pair, so pad nav intents ride the keyboard's
/// N→N+1 contract. Feeds the pad into the input system, hands presses to an
/// open capture prompt, releases the focus engine's repeat clocks, and queues
/// text shortcuts and nav intents only while a capturing tree owns input.
/// See: context/lib/input.md §7
fn poll_gamepad(
    session: &mut session::Session,
    nav_sticks: &mut input::StickNavTrackers,
    frame_dt: f32,
) -> GamepadPollVotes {
    let mut votes = GamepadPollVotes::default();
    let context = session.ui_nav_context();
    let capture_prompt = session.capture_prompt_is_active();
    let Some(gp) = session.gamepad_system.as_mut() else {
        return votes;
    };
    let mut gp_nav = gp.update(
        &mut session.input_system,
        nav_sticks,
        session.bindings.ui_nav(),
        context,
    );
    if !gp_nav.presses.is_empty() {
        session.device_family.note_pad(gp_nav.vendor_id);
    }
    votes.weapon_lifted = gp_nav
        .lifted_commands
        .iter()
        .any(|command| matches!(command, input::Action::Shoot | input::Action::AltFire));
    if capture_prompt {
        // The capture prompt takes the pad's presses; a captured press neither
        // navigates nor opens the menu.
        for press in std::mem::take(&mut gp_nav.presses) {
            session.controls.offer_press(press);
        }
        gp_nav.nav_intents.clear();
    }
    // Advance any active rumble's timeout and stop it once its duration
    // elapses (started by a drained `Rumble` command on a prior frame).
    gp.tick_rumble(frame_dt);
    // A confirm RELEASE stops the activation-repeat clock — the gamepad twin of
    // the keyboard Enter-release.
    if gp_nav.confirm_released {
        session.ui_focus.release_confirm_repeat();
    }
    if gp_nav.text_shortcut_released {
        session.ui_focus.release_shortcut_repeat();
    }
    // No directional input held releases the directional hold-to-repeat clock,
    // mirroring the arrow-key-up path.
    if gp_nav.directional_released {
        session.ui_focus.release_repeat();
    }
    votes.nav_seen = !gp_nav.nav_intents.is_empty();
    let capture = session.ui_dispatch.mode() == input::UiCaptureMode::Capture;
    if capture {
        for command in gp_nav.text_shortcuts {
            session
                .ui_dispatch
                .enqueue_intent(input::UiIntentPayload::TextShortcut(command));
        }
    }
    for intent in gp_nav.nav_intents {
        if intent == input::NavIntent::Menu {
            votes.menu_toggle = true;
            continue;
        }
        if capture {
            session
                .ui_dispatch
                .enqueue_intent(input::UiIntentPayload::Nav(intent));
        }
    }
    votes
}

/// Client-side tick path for static PRL-loaded movers. The host replicates
/// mover *phase*, not a transform or carried-light pose; render consumers read
/// the transform reconstructed here through the same interpolation accessor.
/// Movers in `held` stand still this tick, published at rest: each holds a
/// first-bound sample the predicted tick has not reached
/// (`netcode::client_held_mover_entities`).
fn client_predict_loaded_movers_tick(
    registry: &mut postretro_entities::EntityRegistry,
    mover_tick_states: &mut kinematic_mover::MoverTickStateTable,
    held: &[postretro_entities::EntityId],
    tick_dt: f32,
) {
    let mover_entities: Vec<_> = registry
        .iter_with_kind(postretro_entities::ComponentKind::KinematicMover)
        .map(|(id, _)| id)
        .collect();
    for entity in mover_entities {
        registry.snapshot_transform(entity);
    }
    kinematic_mover::run_kinematic_mover_tick_holding(registry, mover_tick_states, tick_dt, held);
}

// --- Application state ---

pub(crate) struct App {
    renderer: Option<Renderer>,

    window_state: Option<WindowState>,
    window_modes: app::window_modes::WindowModes,
    level: Option<postretro_level_loader::LevelWorld>,
    /// `level`'s host row while a level is installed (`lifecycle_level_data`).
    level_data_row: Option<postretro_memory::HostRow>,
    /// Runtime navigation graph, built once when a level with a baked navmesh
    /// loads. `None` when the map has no navmesh bake. Pathfinding reads this in
    /// every build; the `Alt+Shift+N` debug overlay (dev-tools-only) also
    /// consumes it.
    nav_graph: Option<nav::NavGraph>,
    /// The NPC tick scheduler for the loaded level: perception (AI lead,
    /// ghost-link cells, perceived cells, each NPC's cell) and each NPC's tier.
    /// Built with the level; `None` without one, which runs every NPC every
    /// tick.
    npc_scheduler: Option<postretro_sim::npc_tiers::NpcScheduler>,

    /// Optional map path resolved from CLI args. When absent, boot lands in
    /// Frontend after the splash instead of requesting a boot level load.
    map_path: Option<PathBuf>,

    /// Derived from the map path at startup. `textures/` and `scripts/`
    /// sibling directories are resolved relative to this root.
    content_root: PathBuf,

    /// `--baked-root` when supplied: the directory that *contains* `materials/`,
    /// so `.prm` sidecars are read from `<baked_root>/materials/`. `None` — the
    /// normal case — leaves the grandparent derivation alone. Read into each
    /// load's prep inputs at dispatch; `prl-build` takes the same flag with
    /// the same meaning.
    baked_root: Option<PathBuf>,

    /// Where the engine's own `ui/` and `textures/` trees live, from
    /// `--core-root` or, absent it, `core/` under the working directory. Two
    /// boot-phase consumers read it: the splash decode on the first splash frame
    /// and the built-in tree registration inside `Session::build`. Engine-owned
    /// and independent of `content_root` — `--mod` never redirects it.
    core_root: postretro_ui::CoreRoot,

    exit_result: Result<()>,
    /// The telemetry level a load becomes once it commits: captured when it
    /// can no longer be cancelled, because nothing else keeps its generation
    /// past the commit. See: context/lib/development_guide.md §6.5
    telemetry_commit_level: Option<postretro_telemetry::Level>,

    camera: Camera,

    /// Live session-lifetime container: all post-first-pixel subsystems
    /// (scripting core, audio, net endpoint, input/UI/modal group, and their
    /// bridges and registries), built by `Session::build` and installed through
    /// `PendingSessionInit::install`. `None` during boot (Booting/Splash before
    /// the install redraw) — boot-phase code physically cannot name a session
    /// field. Becomes `Some` for the rest of the run; a failed build exits boot.
    /// See: context/lib/boot_sequence.md §1.
    session: Option<session::Session>,

    /// Localhost live-introspection transport, created only for
    /// `--observe-live <PORT>`. The daemon handle is retained but never joined:
    /// it can be blocked in `accept` or a socket read during shutdown.
    #[cfg(feature = "observe-live")]
    observe_live: Option<(mpsc::Receiver<observe_live::ServiceRequest>, JoinHandle<()>)>,

    /// Current-frame interpolation-derived remote-avatar inputs. These are kept on
    /// the App between the interpolation and presentation assembly stages so remote
    /// aim/heading follows the exact transform the renderer receives.
    remote_player_presentation: netcode::ClientPresentationInputs,

    /// Persistent crouch toggle latch for `CrouchMode::Toggle`. Flipped on each
    /// `Action::Crouch` press rising edge by the input layer; fed into
    /// `MovementInput::crouch_intent`. Lives on `App` (the input layer), NEVER on
    /// the movement component. Inert in `CrouchMode::Hold` (hold tracks the
    /// button level directly). See: context/lib/input.md, context/lib/player_options.md
    crouch_toggle_active: bool,
    /// Sprint's toggle-mode latch, the crouch latch's twin.
    sprint_toggle_active: bool,

    /// Warn-once state for the enemy-AI tick. Content-keyed diagnostics (e.g.
    /// `anim:<name>` for an animation state that fails to switch,
    /// `UnknownState`/`NotAnimated`, prior animation kept) fire exactly once
    /// across the run via a `HashSet<String>` latch; the blocked-chase warning
    /// (a chasing enemy whose agent found no path) is separate, keyed by a
    /// typed `HashSet<EntityId>` rather than a formatted string so the
    /// per-tick check never allocates, and pruned each tick against the live
    /// brain set. Lives on `App` (the AI tick owner), bound into simulation's
    /// injected callback via `postretro_ai::tick_runner`.
    ai_runtime: postretro_ai::AiRuntime,

    /// Last cursor position in device pixels, tracked from winit `CursorMoved`
    /// while the cursor is released (UI mode). Tracked *state*, never queued:
    /// hover never enqueues an intent — the focus engine (Task 3) reads this
    /// position for hit-testing, and a mouse *click* pairs it into a
    /// `PointerClick` intent. `None` until the first `CursorMoved`.
    /// See: context/lib/input.md §7
    cursor_pos: Option<input::PointerPos>,

    /// Pointer wheel a capturing UI tree consumed since the last UI snapshot,
    /// at the cursor. Taken onto the next snapshot, where the top tree scrolls
    /// the scroll container under the cursor. See: context/lib/ui.md §4
    ui_wheel: Option<postretro_ui::UiWheelScroll>,

    /// Edge detector turning the gamepad nav stick (left stick) into discrete
    /// D-pad-style nav intents: one intent per push past the dead zone. Polled
    /// in the input stage before the `take_ready`/`advance_frame` pair so
    /// gamepad nav shares the keyboard's N→N+1 contract. See: context/lib/input.md §7
    nav_stick_tracker: input::StickNavTrackers,

    frame_timing: FrameTiming,

    /// Per-camera view-feel integrator (head-bob phase, strafe-tilt spring,
    /// ambient-sway clock). Read AND updated each render frame by
    /// `view_feel::evaluate`; deliberately render-rate state, not on the
    /// fixed-tick `InterpolableState` (movement.md D5). Inert until a pawn
    /// carries `view_feel`. See: context/lib/movement.md
    view_feel_state: view_feel::ViewFeelState,
    /// Render-only eye-height easing across authoritative life-state posture
    /// corrections. See: context/lib/movement.md §2
    life_state_eye: life_state_eye::LifeStateEye,
    /// Pawn currently owning the app-level view-feel integrator. A change
    /// clears all state so no motion continuity leaks between camera drivers.
    view_feel_followed_pawn: Option<postretro_entities::EntityId>,
    /// Last descriptor used by the render integrator. A hot-reloaded change
    /// invalidates movement-state effects while preserving independent bob,
    /// tilt, and sway continuity for the same followed pawn.
    view_feel_descriptor: Option<postretro_foundation::ViewFeelParams>,

    /// Parallel to `input_system`; same key events, debug actions only.
    /// See: context/lib/input.md §8
    diagnostic_inputs: input::DiagnosticInputs,

    /// One-shot flag: set by `DumpPortalWalk`, consumed and cleared on the
    /// next redraw. Visibility emits per-portal traces under
    /// `postretro::portal_trace` for that one frame only.
    capture_portal_walk_next_frame: bool,

    /// Walk state reused across frames; also lends each frame's draw-set
    /// buffer, handed back after the frame.
    portal_walk_scratch: postretro_visibility::PortalWalkScratch,
    /// Render-only portal blockers rebuilt from live mover phase every frame.
    blocked_portals: Vec<bool>,

    /// Ring buffer of per-frame CPU durations. Reports min/avg/max so
    /// hitches don't vanish into the average.
    frame_rate_meter: FrameRateMeter,

    /// Per-stage CPU frame timing; inert unless `POSTRETRO_CPU_TIMING=1`.
    cpu_timer: cpu_timing::CpuFrameTimer,

    /// Reused across frames to avoid a per-frame `format!` allocation.
    title_buffer: String,

    /// Rate-limits title writes to ~4Hz — at 60fps rapid `set_title` is
    /// unreadable and the OS may throttle it.
    last_title_update: Instant,

    /// The currently committed mod theme override. Successful staged mod-init
    /// commits replace this complete snapshot before a fresh merge over engine
    /// defaults reaches the renderer.
    mod_theme_override: ModThemeTokens,

    /// Current mod-global switching policy. This remains App-owned because
    /// input policy is not replicated state; the local weapon commit gate is
    /// the sole simulation consumer of its reload-interrupt rule.
    switching: SwitchingDescriptor,

    /// The mode signal observed during THIS frame's input phase, resolved into
    /// `input_mode_tracker` at the head of the game-logic phase. Mouse motion
    /// (`CursorMoved`) votes `Pointer`; any nav input (stick edge / D-pad / nav
    /// key) votes `Focus`. Nav wins when both occur in one frame (a deliberate
    /// nav press dominates incidental cursor drift). Cleared each frame after the
    /// tracker consumes it. See: context/lib/input.md §7.
    pending_mode_signal: Option<scripting_systems::input_mode::ModeSignal>,

    /// Punch-through `nav.menu` toggle: set when a `nav.menu`
    /// intent (gamepad Start, or keyboard Escape-from-gameplay) is produced in the
    /// input phase, then consumed in the game-logic phase to push (open) or pop
    /// (close) the registered `pauseMenu` via the engine push/pop API. `nav.menu` opens
    /// the menu from gameplay where the UI-dispatch seam is `Passthrough` and so
    /// queues nothing — hence the dedicated punch-through, mirroring how
    /// `ToggleDebugPanel` bypasses the capture gate. See: context/lib/input.md §5.
    pending_menu_toggle: bool,

    /// Whether the engine accessibility panel was on the stack at the last
    /// options update, so any close path is noticed once.
    accessibility_panel_was_open: bool,

    /// App-local quit request raised by the reserved `ui.exitToDesktop` button
    /// action. The UI action classifier is generic, but only the event-loop owner
    /// actually exits, so this flag is drained in the redraw/game-logic phase
    /// where `ActiveEventLoop` is available.
    pending_exit_to_desktop: bool,

    /// The focused node id the focus engine resolved THIS frame's game-logic
    /// phase, published on this frame's snapshot so the UI pass draws the focus
    /// ring around it. `None` when nothing is focused.
    ui_focused_id: Option<String>,

    /// World-space static-geometry collider built from PRL static geometry.
    /// See: context/lib/entity_model.md §7
    collision_world: collision::CollisionWorld,
    /// The level's environment volumes (gravity, push, fluid regions). Empty until
    /// a level installs volumes and after unload; every movement and agent step
    /// resolves against it beside the level gravity.
    environment_volumes: postretro_collision::EnvironmentVolumes,
    /// The fluid table `environment_volumes` resolved its fluid names against:
    /// the host's own registry offline or hosting, the host's table from the
    /// installed tuning on a connected client (empty before one installs).
    /// Fluid indices in the volumes, and every view's viscosities, index it.
    environment_fluids: postretro_combat_model::FluidMovementTable,
    /// Where `environment_fluids` came from. A connected client awaiting the
    /// host's table builds every volume with its fluid dry, so gravity and
    /// push still hold; the host's table re-resolves the fluids on arrival.
    environment_fluid_source: startup::environment_install::FluidTableSource,
    /// Each installed fluid surface face's world drift, one per surface face of
    /// every environment record in record order; empty with no level. Resolved
    /// at level install and on every fluid-table or tuning refresh, then handed
    /// to the renderer.
    fluid_surface_drift: Vec<glam::Vec3>,
    /// Local-space collider payloads for PRL-loaded kinematic movers.
    kinematic_mover_colliders: Vec<collision::moving::MoverCollider>,
    /// Live fixed-tick mover poses, published before player movement consumes
    /// the combined collision query.
    kinematic_mover_tick_states: kinematic_mover::MoverTickStateTable,
    /// Each mover's tick state at the pose this frame draws it, for rider
    /// foot probes on every seat. Refreshed once per frame.
    presented_mover_poses: sim::PresentedMoverPoses,
    /// Render-only view yaw handed off a gliding carry_yaw deck, decaying to
    /// zero; the settled yaw movement commands read never takes it.
    view_yaw_handoff: f32,
    /// The carry_yaw glide yaw the view drew last frame, and its mover.
    drawn_glide_yaw: (Option<u32>, f32),
    /// Owning pawn ground reference captured at the start of the exact tick
    /// that consumed the pending mover pose delta. The next Input stage uses
    /// it to gate that delta's yaw carry.
    mover_yaw_carry_ground: postretro_foundation::GroundRef,
    /// Render-stage CPU collector for loaded kinematic mover brush instances.
    kinematic_mover_render: runtime_movers::KinematicMoverRenderCollector,
    /// Render-stage CPU collector for the level's visible fluid surfaces.
    fluid_surface_render: postretro_render_cpu::fluid_surface::FluidSurfaceRenderCollector,
    /// The camera eye's fluid presentation: view tint and world muffle.
    fluid_eye: fluid_presentation::FluidEye,
    /// Eased `player.lifeStateMs` HUD projection, applied at the frozen UI
    /// boundary. See: context/lib/scripting.md §5; context/lib/networking.md (life-state HUD time)
    life_state_display: life_state_display::LifeStateDisplay,
    /// The connected client's predicted assist bar and its correction;
    /// projected into the UI display map only. See: context/lib/networking.md
    /// §What gates, and what replicates instead
    client_assist: client_assist::ClientAssist,
    /// The planar water mirror: candidate planes installed with the level's
    /// fluids, this frame's selection, the mirror's own walk state, and the
    /// cell sets its demand joins.
    planar_render: render_preparation::PlanarRenderPreparation,
    /// Per-level trigger event bindings resolved from the final composed
    /// reaction set during install. The fixed-tick seam borrows this table.
    trigger_bindings: trigger_bindings::TriggerBindingTable,
    /// Per-level `teleport` event bindings, rebuilt with the trigger bindings from
    /// the composed reaction set. The authoritative fixed tick dispatches each
    /// teleport's reactions through it, and the frame-end residual drain reads it.
    teleporter_bindings: postretro_sim::teleporter_system::TeleporterBindingTable,
    /// The installed level's seams: inside test, latches, activations and
    /// queued `arrive` events. Host-side; level-scoped.
    seam_stage: postretro_sim::seam_stage::SeamStage,
    /// The installed level's `arrive` bindings: brush `on_arrive` and script
    /// `seamEvents`, host-only.
    seam_bindings: postretro_sim::seam_system::SeamBindingTable,
    /// Arrivals a seam load's unload harvested, for the next level's first
    /// spawns. Cleared by the next unload, suspend, and a failed, cancelled
    /// or superseded load.
    seam_crossing: Option<crate::seam_crossing::SeamCrossing>,
    /// A script level verb or a frontend return ran this frame; the frame-end
    /// seam pick drops every seam activation.
    script_level_request_this_frame: bool,
    /// The level's ghost links: link-state history and this frame's ghosts,
    /// built at level install and dropped at unload. Render collection reads it.
    ghost_links: ghost_links::GhostLinks,
    /// The Ghost bus profile this peer presents: the manifest profile, the
    /// host's level-scoped `setGhostAudio` fields and their queued calls.
    ghost_bus: ghost_links::GhostBus,
    /// This frame's ghost draws and each ghost's flash window. Cleared at
    /// unload with the links.
    ghost_render: scripting_systems::ghost_render::GhostRenderCollector,
    /// This frame's mover ghost draws and their flash windows.
    mover_ghost_render: scripting_systems::mover_ghost_render::MoverGhostRenderCollector,
    /// This frame's projectile billboard ghost draws and their flash windows.
    billboard_ghost_render:
        scripting_systems::billboard_ghost_render::BillboardGhostRenderCollector,
    /// Host-only player events bound from the composed active set, with their
    /// per-player edge memory. Rebuilt with the trigger bindings.
    player_events: postretro_sim::player_events::PlayerEventTable,
    /// Host-local outcome of the most recent trigger-pool install. Connected
    /// clients retain the default empty report because they never run the pass.
    trigger_pool_report: trigger_pools::TriggerPoolInstallReport,

    client_weapon: client_weapon::ClientWeaponFrame,
    /// Connected-client safety net re-declaring the local active slot when the
    /// host's projection persistently names another one.
    active_slot_resync: client_weapon::ActiveSlotResync,
    observer_weapon_cues: Vec<netcode::weapon_cues::ObserverWeaponCueDelivery>,
    /// This frame's teleport arrival cues at fixed points: the local traveller's
    /// (forward prediction, adoption, or the host seat's own crossing) and every
    /// observed remote arrival. Played and cleared by the frame's audio step.
    pending_teleport_sounds: Vec<postretro_audio::SoundRequest>,
    /// Status presentation on this machine: attached emitters and tick sounds
    /// from each entity's status presence.
    status_presentation: status_presentation::StatusPresentation,
    client_fire_resolutions: Vec<weapon::ClientFireResolution>,
    client_predicted_shots: weapon::ClientPredictedShots,
    /// Connected-client reload edges derived from replicated slots.
    client_reload_edges: sound_events::ClientReloadEdges,
    /// Connected-client overheat cue derived from the replicated latch.
    client_overheat_edge: sound_events::ClientOverheatEdge,

    /// Boot state machine: drives the splash → first-level-frame transition.
    /// Subsumes the previous `level_load_fired` one-shot flag.
    boot_state: BootState,

    /// Counts splash frames since `resumed()`. The state machine uses this to
    /// schedule the deferred `mod_init` and boot load request after the first
    /// visible splash frame; Loading owns the load's progress polling.
    splash_frame: u32,

    /// When deferred mod init finished this boot. Whatever follows mod init
    /// waits for the OS preference reader's first reply up to
    /// `os_preferences::OS_REPLY_WAIT` from here. `None` outside that wait.
    os_wait_from: Option<Instant>,

    /// When the App last handed the renderer a resolve frame's limiter input;
    /// the channel clamp ages its window by presented-frame time measured from
    /// here, splash frames included. A frame whose acquire fails still advances
    /// it: the renderer merges that frame's unconsumed input into the next.
    last_resolve_at: Option<Instant>,

    /// Where boot continues when the first-launch hold ends. `Some` only
    /// during the hold.
    boot_destination: Option<crate::startup::BootDestination>,

    /// Set at the Settling → Running reveal; consumed at the bottom of the
    /// reveal frame after `render_frame_indirect` returns. Ensures log line C
    /// ends with `first_level_frame` covering the cost of the frame the user
    /// actually sees.
    pending_level_log: bool,

    /// The level identity install published as parity, which the reveal
    /// publishes again; `None` without an installed level or without a net
    /// endpoint.
    published_level_identity: Option<String>,

    /// The current level entry's Settling stretch; `Some` only in Settling.
    settle: Option<crate::startup::settling::SettleState>,

    /// The revealed entry's Settling record, set at the reveal edge and
    /// logged at the end of the reveal frame, once its misses are counted.
    settle_summary: Option<crate::startup::settle_log::SettleSummary>,

    /// Set during `mod_init` if a mod registers a `SplashSource` override.
    /// The consume path in `run_splash_frame` frame 1 is wired; today the field
    /// stays `None` because no mod system yet calls the setter.
    /// See: context/lib/boot_sequence.md §9 (Planned).
    #[allow(dead_code)]
    pending_splash_override: Option<SplashSource>,

    /// A retained copy of the level's `player_spawn` placements for the host's
    /// runtime net-slot accept path (M15 Phase 3 Task 4), so each accepted
    /// client's descriptor-backed remote pawn can be spawned from its
    /// deterministically assigned placement. Populated from segment B's returned
    /// spawn points at install. Empty before level load and on maps with no
    /// player_spawn. The install-internal classname/archetype partition
    /// (spawn-point / built-in-handled / remaining-entity bookkeeping) now lives
    /// as locals inside `install_world_cpu`; only this host copy outlives install.
    host_spawn_points: Vec<crate::scripting::map_entity::MapEntity>,
    /// Every `player_spawn` of the installed level; `host_spawn_points` is the
    /// active set drawn from it.
    level_spawn_points: Vec<crate::scripting::map_entity::MapEntity>,
    /// Each remote seat's resolved spawn pose on the installed level.
    spawn_poses: crate::spawn_pose::SpawnPoseResolver,

    /// Seconds since level load, not wall clock. Resets to zero on level unload
    /// and during level install. Maintained for future engine consumers that need a
    /// level-relative monotonic clock.
    script_time: f64,

    /// Game-layer animation clock: accumulates `frame_dt × anim_time_scale` each
    /// render frame, advanced beside `script_time` at the same site and gated by
    /// the same dev-tools `freeze_time()` flag. All skeletal-animation timing
    /// (entry stamps, clip-local times, fade windows, the pending-stamp resolve)
    /// reads this clock. Accumulation — not scaling of absolute time — so
    /// changing `anim_time_scale` never jumps existing poses. Resets to zero on
    /// level unload and during level install. See: context/lib/scripting.md §10.3.
    anim_time: f64,

    /// Per-frame multiplier on the animation clock's advancement. `1.0` is
    /// real-time; `0.5` half-rate; `0.0` holds every clip and fade (pause). The
    /// slow-motion seam — no script surface yet (engine-side field only).
    anim_time_scale: f64,

    /// Per-stage durations for the boot log line, in record order: args_parsed,
    /// event_loop_created, window_created, wgpu_init, first_black_frame,
    /// splash_decoded, splash_uploaded, first_splash_frame, then the
    /// post-first-pixel deferred-session marks (audio_init_complete,
    /// script_runtime_ctor, net_endpoint_complete, session_init_complete),
    /// renderer_full_init_complete, and (CLI-map boot) boot_worker_dispatch,
    /// which records the boot level load request being enqueued (its stages
    /// dispatch later, in `try_dispatch_level_load`). The script runtime is
    /// constructed inside `Session::build`, so its mark fires after the logo
    /// frame — not in early engine boot.
    /// See: context/lib/boot_sequence.md §1.
    boot_timings: StartupTimings,

    /// Parsed once before either the windowed or headless entry path. The
    /// install sites resolve it into their two-variant per-install policy.
    session_boot_config: startup::session::SessionBootConfig,

    /// Per-stage durations for log line B — mod init (mod_init,
    /// mod_splash_swap [conditional]).
    mod_timings: StartupTimings,

    /// Per-stage durations for log line C — level load. Prep and parse marks
    /// sit inside `bundle_ready` (an `incl.` group), the commit's sub-marks
    /// inside `commit_frame`; see the `StartupTimings` doc comment.
    level_timings: StartupTimings,

    /// Metadata for the active Loading-state request. Catalog loads retain the
    /// resolved catalog entry here; raw dev-path loads synthesize a non-catalog
    /// entry so install code can read consistent map metadata before data
    /// scripts run.
    level_load: Option<InFlightLevelLoad>,

    /// Catalog classification tags for the installed level. Catalog loads copy
    /// these from the resolved map entry; raw path/dev loads keep this empty.
    active_level_tags: Vec<String>,

    /// Source for the installed level, retained after `level_load` is consumed so
    /// `restartLevel()` can requeue the same catalog id or raw dev path.
    active_level_source: Option<LevelSource>,

    /// The installed level is a connected client's host-named level: its
    /// load was requested or adopted by the host's relevel. Set at install
    /// with `active_level_source`, cleared with it.
    active_level_host_named: bool,

    /// A client's session ended with a level still installed: from that
    /// moment the level runs no tick, crossing or command drain, and the
    /// frame returns before them, until the leave's queued unload drains.
    /// Cleared by `unload_level`.
    level_stopped_by_session_end: bool,
    /// The installed level is the frontend backdrop, whose pawn is never
    /// harvested. Set at install, cleared at unload.
    backdrop_installed: bool,

    /// A `hostSession` or `joinSession` press waiting for a left level's
    /// unload or an ended host's close, with what it captured when pressed.
    pending_entry: Option<startup::lifecycle::session_entry::PendingEntry>,

    /// The field an open text-entry tree commits into, and the modal depth
    /// it opened at.
    text_entry_field: Option<app::ui_actions::TextEntryField>,

    /// What this client has learned of the session it joined: admission, the
    /// latest hold, whether its catalog lacks the host's level, and the
    /// address its join dialed. The password goes to the endpoint, never here.
    join_facts: startup::lifecycle::session_entry::JoinFacts,

    /// The port an in-app host binds. Choosing one in-app is a non-goal:
    /// `--host <port>` covers it.
    in_app_host_port: u16,

    /// A connected client has participated on this connection, so the host
    /// has sent it a character. Cleared by the leave.
    client_participated: bool,

    /// Set while a client's Control drain runs once a host-side ending in it
    /// left the session, so the rest of that batch is dropped.
    client_left_in_control_drain: bool,

    /// The final character a closing host returned to this client (its
    /// per-owner values and loadout), held until its leave saves it. Cleared
    /// by the leave.
    received_final_character: Option<crate::session::store_saves::ReceivedFinalCharacter>,

    /// The loadout this client's host last sent at a level start or
    /// checkpoint, retained for the client's character saves. Cleared by the
    /// leave, so a later session never reads a previous host's.
    received_host_loadout: Option<postretro_net::wire::CarriedLoadoutWire>,

    /// Before boot left the splash or the first-launch hold, the host named
    /// a catalog level this client lacks. The boot-destination step consumes
    /// it: a frontend boot presents the menu with no backdrop load.
    boot_host_level_missing: bool,

    /// The level load in flight, if any: its generation, whether its stages
    /// were dispatched, and its progress. See: `startup::level_loads`.
    level_loads: startup::level_loads::LevelLoads,

    /// A connected client's last `Relevel` naming a known catalog id: the id
    /// and the host level life. A later life naming the active map reinstalls
    /// it; the same life again changes nothing. The reveal declares this life
    /// when its id is the revealed map. Recorded even when the boot-load guard
    /// drops the request. `None` until the first such relevel; the session's
    /// one endpoint never reconnects, so nothing resets it.
    last_relevel: Option<(String, u64)>,

    /// Every stage still winding down: cancelled or ended loads' stages and
    /// the upload threads of renderers torn down at suspend. One list, polled
    /// at the top of every redraw in every boot state and joined only once
    /// each has finished. Boot lifetime.
    stage_retirements: app::stage_retirements::StageRetirements,

    /// The engine load pool, built on first use and kept for the process
    /// lifetime, suspend and resume included. Shut down without waiting at
    /// exit. See: `load_pool`.
    load_pool: load_pool::EngineLoadPool,

    /// Runtime level lifecycle requests drained by `startup::lifecycle` at the
    /// redraw boundary, before gameplay/world work for the frame runs.
    level_requests: VecDeque<LevelRequest>,

    /// One-shot marker for the CLI boot map load. Runtime load failures fall
    /// back to Frontend; a boot load that fails at any stage (dispatch, parse,
    /// prep, upload, commit check) exits non-zero through `finish_level_failure`.
    boot_load: bool,

    /// Deferred-startup owner: the raw inputs (`argv`) needed to construct the
    /// entire `Session` AFTER the first visible logo frame. `Some` from boot
    /// construction until `install_pending_session` consumes it on the first logo
    /// splash frame; `None` afterward. The `Option::take` is the single-commit
    /// guard so a suspend/resume re-entering the splash loop never runs deferred
    /// init twice. See: context/lib/boot_sequence.md §1, §5.
    pending_session: Option<startup::PendingSessionInit>,

    /// The dev-tools "chase me" demo agent (spawned by `Alt+Shift+G`). `None`
    /// until first spawned; spawned at most once per level (cleared on level
    /// unload). Each tick the agent re-targets the player pawn's `Transform`
    /// (or the camera when no pawn exists) so it pathfinds toward the player.
    #[cfg(feature = "dev-tools")]
    debug_chase_agent: Option<postretro_entities::EntityId>,

    /// `--camera-route` playback: inactive unless the launch named a pose file.
    #[cfg(feature = "dev-tools")]
    playback: playback::Playback,
}

struct WindowState {
    window: Arc<Window>,
}

fn frontend_background_level_source(frontend: Option<&Frontend>) -> Option<LevelSource> {
    frontend
        .and_then(|frontend| frontend.background_level.as_ref())
        .map(|background_level| LevelSource::Catalog(background_level.clone()))
}

fn frontend_return_requests(frontend: Option<&Frontend>) -> Vec<LevelRequest> {
    let mut requests = vec![LevelRequest::Unload];
    if let Some(source) = frontend_background_level_source(frontend) {
        requests.push(LevelRequest::Load(source));
    }
    requests
}

fn gameplay_snapshot_for_capture_state(
    latch: &mut input::GameplayInputLatch,
    frame_snapshot: &input::ActionSnapshot,
    ticks: u32,
    ui_captures_gameplay: bool,
) -> Option<input::ActionSnapshot> {
    if ui_captures_gameplay {
        latch.clear();
        return (ticks > 0).then(input::ActionSnapshot::neutral);
    }

    latch.snapshot_for_ticks(frame_snapshot, ticks)
}

fn gameplay_capture_gate_for_frame(
    ui_captured_gameplay_at_frame_start: bool,
    modal_stack: &postretro_ui::modal_stack::ModalStack,
) -> bool {
    ui_captured_gameplay_at_frame_start
        || modal_stack.top_capture_mode() == postretro_ui::descriptor::CaptureMode::Capture
}

fn camera_right_for_yaw(yaw: f32) -> Vec3 {
    Vec3::new(yaw.cos(), 0.0, -yaw.sin())
}

/// Snapshot the local pawn's inventory at the input phase. On a single-player
/// or listen-host role this reflects the last completed local tick; on a
/// connected client it reflects the last applied local-inventory snapshot. The
/// incoming snapshot for this frame applies later in game logic, so the cursor
/// can be one frame stale but never reads a wire-only mirror or simulation-only
/// preference state.
fn local_wieldable_occupancy(
    registry: &postretro_entities::EntityRegistry,
) -> (
    [bool; postretro_entities::components::inventory::WIELDABLE_SLOT_CAPACITY],
    Option<usize>,
) {
    let Some(inventory) = registry.local_player_movement_pawn().and_then(|pawn| {
        registry
            .get_component::<postretro_entities::components::inventory::Inventory>(pawn)
            .ok()
    }) else {
        return (
            [false; postretro_entities::components::inventory::WIELDABLE_SLOT_CAPACITY],
            None,
        );
    };
    let occupied = inventory.wieldables.map(|wieldable| {
        wieldable.is_some_and(|id| {
            registry.exists(id)
                && registry.has_component_kind(id, postretro_entities::ComponentKind::Weapon)
                    == Ok(true)
        })
    });
    let active = occupied
        .get(inventory.active_slot)
        .copied()
        .unwrap_or(false)
        .then_some(inventory.active_slot);
    (occupied, active)
}

fn build_sim_command(
    snapshot: &input::ActionSnapshot,
    camera: &Camera,
    intents: sim_intents::SimIntents,
) -> sim::SimCommand {
    let jump_pressed = snapshot.button(Action::Jump).is_active();
    let sim_intents::SimIntents {
        crouch: crouch_intent,
        sprint,
        dash: dash_pressed,
        shoot: shoot_pressed,
        select: select_pressed,
        use_: use_pressed,
        drop: drop_pressed,
        assist: assist_held,
    } = intents;
    let shoot = snapshot.button(Action::Shoot);
    let reload = snapshot.button(Action::Reload);
    let select_slot = select_pressed
        .then(|| {
            [
                Action::SelectWieldable1,
                Action::SelectWieldable2,
                Action::SelectWieldable3,
                Action::SelectWieldable4,
                Action::SelectWieldable5,
                Action::SelectWieldable6,
                Action::SelectWieldable7,
                Action::SelectWieldable8,
                Action::SelectWieldable9,
                Action::SelectWieldable10,
            ]
            .into_iter()
            .position(|action| matches!(snapshot.button(action), ButtonState::Pressed))
        })
        .flatten();

    sim::SimCommand {
        attack_mode_selector: Default::default(),
        attack_mode_press: None,
        input_tick: 0,
        secondary_button: postretro_sim::weapon::FireButtonState {
            pressed: snapshot.button(Action::AltFire) == ButtonState::Pressed,
            active: snapshot.button(Action::AltFire).is_active(),
        },
        activation: postretro_foundation::ActivationInput::default(),
        movement: movement::MovementInput {
            wish_dir: glam::Vec2::new(
                snapshot.axis_value(Action::MoveRight),
                snapshot.axis_value(Action::MoveForward),
            ),
            jump_pressed,
            dash_pressed,
            running: sprint,
            crouch_intent,
            facing_yaw: camera.yaw,
            facing_pitch: camera.pitch,
            use_pressed,
            drop_pressed,
        },
        fire_button: weapon::FireButtonState {
            pressed: shoot_pressed,
            active: shoot.is_active(),
        },
        reload: reload.is_active(),
        firing_slot: 0,
        select_slot,
        use_pressed,
        drop_pressed,
        assist_held,
    }
}

fn build_post_movement_command(camera: &Camera) -> sim::PostMovementCommand {
    let (aim_origin, aim_direction) = camera.aim_ray();
    sim::PostMovementCommand {
        aim_origin,
        aim_direction,
    }
}

fn client_weapon_cooldown_from_slot_table(
    slot_table: &postretro_entities::SlotTable,
) -> Option<f32> {
    match slot_table
        .get("player.weaponCooldownMs")
        .and_then(|record| record.value.as_ref())
    {
        Some(postretro_entities::SlotValue::Number(value)) => Some(*value),
        _ => None,
    }
}

fn reconcile_client_weapon_cooldown_from_slot_table(
    predicted: &mut weapon::ClientPredictedShots,
    registry: &mut postretro_entities::EntityRegistry,
    slot_table: &postretro_entities::SlotTable,
    authoritative_slot: Option<usize>,
) -> bool {
    let Some(authoritative_slot) = authoritative_slot else {
        return false;
    };
    let Some(cooldown_ms) = client_weapon_cooldown_from_slot_table(slot_table) else {
        return false;
    };
    let Some(pawn) = registry.local_player_movement_pawn() else {
        return false;
    };
    let Some(weapon_id) = registry
        .get_component::<postretro_entities::components::inventory::Inventory>(pawn)
        .ok()
        .and_then(|inventory| inventory.wieldables.get(authoritative_slot))
        .copied()
        .flatten()
        .filter(|weapon| registry.exists(*weapon))
    else {
        return false;
    };
    let Ok(mut component) = registry
        .get_component::<postretro_entities::components::weapon::WeaponComponent>(weapon_id)
        .cloned()
    else {
        return false;
    };
    // Slot snapshots have no activation identity. After this instance begins
    // fixed prediction, only correlated activation outcomes may change recovery.
    // The replicated slot remains available to presentation/HUD independently.
    if component.last_activation_tick.is_some() {
        return false;
    }
    predicted.reconcile_cooldown(weapon_id, &mut component, cooldown_ms);
    let _ = registry.set_component(weapon_id, component);
    true
}

fn local_active_wieldable(
    registry: &postretro_entities::EntityRegistry,
) -> Option<(usize, postretro_entities::EntityId)> {
    let pawn = registry.local_player_movement_pawn()?;
    let inventory = registry
        .get_component::<postretro_entities::components::inventory::Inventory>(pawn)
        .ok()?;
    let weapon = inventory.active_wieldable()?;
    if !registry.exists(weapon)
        || registry.has_component_kind(weapon, postretro_entities::ComponentKind::Weapon)
            != Ok(true)
    {
        return None;
    }
    Some((inventory.active_slot, weapon))
}

#[derive(Debug, Clone, PartialEq)]
struct ClientFireMuzzleTerms {
    placement: WeaponPlacementDescriptor,
    muzzle_offset: Option<Vec3>,
}

/// Select both authoritative fire-origin terms from one host tuning row. The
/// local weapon component is intentionally absent: a Control-only replacement
/// can make it stale until the next local-pawn snapshot applies.
fn client_fire_muzzle_terms(
    tuning: &postretro_combat_model::TuningPayload,
    active_slot: usize,
) -> Option<ClientFireMuzzleTerms> {
    let row = tuning.wieldables.get(active_slot)?.as_ref()?;
    Some(ClientFireMuzzleTerms {
        placement: row.placement.clone(),
        muzzle_offset: tuning
            .muzzle_for_slot(active_slot)
            .copied()
            .map(Vec3::from_array),
    })
}

fn has_player_pawn(registry: &postretro_entities::EntityRegistry) -> bool {
    use postretro_entities::ComponentKind;

    registry
        .iter_with_kind(ComponentKind::PlayerMovement)
        .next()
        .is_some()
}

/// Resolve the pawn followed by local camera and input consumers. Identity follows
/// the registry's movement-pawn policy; callers apply camera-specific component gates.
fn followed_player_pawn(
    registry: &postretro_entities::EntityRegistry,
) -> Option<postretro_entities::EntityId> {
    registry.local_player_movement_pawn()
}

/// Reconcile render-rate view-feel state with the camera's current driver.
/// Descriptor refresh on the same pawn invalidates only movement-state
/// effects; a different pawn or no driver invalidates all evaluator state.
fn sync_view_feel_driver(
    state: &mut view_feel::ViewFeelState,
    followed_pawn: &mut Option<postretro_entities::EntityId>,
    descriptor: &mut Option<postretro_foundation::ViewFeelParams>,
    driver: Option<(
        postretro_entities::EntityId,
        &postretro_foundation::ViewFeelParams,
    )>,
) {
    let Some((pawn, params)) = driver else {
        *state = view_feel::ViewFeelState::default();
        *followed_pawn = None;
        *descriptor = None;
        return;
    };

    if *followed_pawn != Some(pawn) {
        *state = view_feel::ViewFeelState::default();
    } else if descriptor.as_ref() != Some(params) {
        state.clear_state_effects();
    }

    *followed_pawn = Some(pawn);
    *descriptor = Some(params.clone());
}

/// Resolve a local first-person asset strictly through the pawn's live weapon
/// ownership relationship. Model selection remains local descriptor content;
/// connected-client placement is replaced with host tuning at the caller.
fn local_viewmodel_asset<'a>(
    registry: &postretro_entities::EntityRegistry,
    local_pawn: postretro_entities::EntityId,
    descriptors: &'a [postretro_entities::EntityTypeDescriptor],
) -> Option<(
    postretro_entities::EntityId,
    &'a str,
    Option<WeaponPlacementDescriptor>,
    usize,
)> {
    let inventory = registry.get_component::<Inventory>(local_pawn).ok()?;
    let active_slot = inventory.active_slot;
    let weapon = inventory.active_wieldable()?;
    let provenance = registry
        .get_component::<postretro_entities::provenance::DescriptorProvenance>(weapon)
        .ok()?;
    let archetype = provenance.canonical_name.as_str();
    let (viewmodel, placement) = viewmodel_asset_for_archetype(archetype, descriptors)?;
    Some((weapon, viewmodel, placement, active_slot))
}

/// Resolve optional first-person presentation from a shared weapon archetype.
/// Connected clients use this without constructing a host-only weapon entity.
fn viewmodel_asset_for_archetype<'a>(
    archetype: &str,
    descriptors: &'a [postretro_entities::EntityTypeDescriptor],
) -> Option<(&'a str, Option<WeaponPlacementDescriptor>)> {
    let weapon = descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(archetype))?
        .weapon
        .as_ref()?;
    let viewmodel = weapon.viewmodel.as_deref()?.trim();
    (!viewmodel.is_empty()).then_some((viewmodel, weapon.placement.clone()))
}

/// Camera-space placement of the first-person model. World camera yaw/pitch
/// intentionally do not appear here: [`viewmodel_world_transform`] applies the
/// render camera afterward. Render-rate bob, sway, and tilt are composed at this
/// game-side assembly seam before the instance crosses into the renderer.
fn viewmodel_camera_space_transform(
    camera_right: Vec3,
    view_feel_eye_offset: Vec3,
    view_feel_roll: f32,
    view_feel_yaw: f32,
    view_feel_pitch: f32,
    placement: &WeaponPlacementDescriptor,
) -> glam::Mat4 {
    let bob_offset = Vec3::new(
        view_feel_eye_offset.dot(camera_right),
        view_feel_eye_offset.y,
        0.0,
    );
    let sway_rotation = Quat::from_rotation_y(view_feel_yaw)
        * Quat::from_rotation_x(view_feel_pitch)
        * Quat::from_rotation_z(view_feel_roll);
    let (placement_offset, placement_rotation) = placement.camera_space();
    glam::Mat4::from_scale_rotation_translation(
        Vec3::ONE,
        sway_rotation * placement_rotation,
        placement_offset + bob_offset,
    )
}

/// Convert camera-relative weapon placement to a world transform. The dedicated
/// viewmodel camera later applies the same view matrix with its tight projection,
/// preserving camera-space clip placement while shared mesh shading receives a
/// genuine world position.
fn viewmodel_world_transform(
    view_matrix: glam::Mat4,
    camera_right: Vec3,
    view_feel_eye_offset: Vec3,
    view_feel_roll: f32,
    view_feel_yaw: f32,
    view_feel_pitch: f32,
    placement: &WeaponPlacementDescriptor,
) -> glam::Mat4 {
    view_matrix.inverse()
        * viewmodel_camera_space_transform(
            camera_right,
            view_feel_eye_offset,
            view_feel_roll,
            view_feel_yaw,
            view_feel_pitch,
            placement,
        )
}

#[cfg(feature = "dev-tools")]
fn update_debug_chase_agent_destination(
    registry: &mut postretro_entities::EntityRegistry,
    debug_chase_agent: Option<postretro_entities::EntityId>,
    fallback_target: Vec3,
) {
    use postretro_entities::Transform;

    let Some(agent) = debug_chase_agent else {
        return;
    };
    let target = followed_player_pawn(registry)
        .and_then(|id| registry.get_component::<Transform>(id).ok())
        .map(|t| t.position)
        .unwrap_or(fallback_target);
    set_debug_agent_destination(registry, agent, target);
}

impl App {
    /// The platform suspend: everything `suspended` does, which needs no
    /// event loop, so tests drive it too. The renderer, its window and every
    /// renderer-held level resource go; the session survives. Harvest runs
    /// while live bindings exist; parity then demotes remote slots for the
    /// resumed lifecycle drain. Held seats, `pending_respawns` and
    /// `respawn_placements` stay intact.
    pub(crate) fn suspend_platform(&mut self) {
        self.apply_display_mode_action(postretro_ui::actions::DisplayModeAction::Revert);
        // Audit which boot phase a suspend interrupts. The resume path resets to
        // `Booting` and re-drives the splash loop; the single-commit guards
        // (`pending_session.take`, renderer full-ready idempotence) keep session
        // init and renderer completion from re-running. See: boot_sequence §1, §5.
        log::info!(
            "[Engine] Suspended during boot phase {:?}",
            self.boot_phase()
        );
        self.window_state = None;
        // Cancel the level load in flight while its renderer still exists:
        // a set it already received is released, every builder clone drops,
        // and its stages join through the retirement list, polled on later
        // frames (Booting and Splash included) before the resumed load may
        // dispatch. A cancelled load reports nothing, so a suspended boot
        // load resumes and installs instead of exiting.
        self.cancel_level_load_for_suspend();
        // A crossing client's arrival offer clears with the suspend (pin P6),
        // not only at the next install.
        self.spawn_poses.set_seam_offers(Default::default());
        // Hand off the upload thread before the renderer drops: a job still
        // running on the old device finishes into dropped receivers, and the
        // redraw poll joins the thread once it has.
        self.retire_renderer_upload_thread();
        self.renderer = None;
        // Session-owned debug UI is reset here (it borrows the window and reads
        // the renderer's device limits); `ensure_debug_ui` rebuilds it on the next
        // resumed splash loop. The rest of the session survives suspend.
        #[cfg(feature = "dev-tools")]
        if let Some(session) = self.session.as_mut() {
            session.debug_ui = None;
        }
        // Only a played level's pawns are harvested: a backdrop's never is, and
        // a pawn left bound by an earlier suspend (a suspend does not unload)
        // is not one the selected character holds.
        let harvest = self.played_level_present();
        if let Some(session) = self.session.as_mut().filter(|_| harvest) {
            let registry = session.scripting.script_ctx.registry.borrow();
            if let Some(seats) = session.seat_table.as_mut() {
                // Harvest state but retain bindings until lifecycle events drain
                // after resume; their durable fallback resolves the old pawn.
                seats.harvest_bound_pawns(
                    &registry,
                    &session
                        .scripting
                        .script_ctx
                        .data_registry
                        .borrow()
                        .life_state_names,
                );
            }
        }
        self.clear_net_level_parity();
        self.discard_pending_system_commands();
        self.clear_surface_lifetime_level_state();
        self.clear_fluid_eye_presentation();
        // On resume the splash state machine starts over from frame 0 and
        // dispatches a fresh load; the cancelled one is only retiring.
        self.level_load = None;
        // The installed level stops running here, with no unload: its
        // streaming sessions close their partial windows while it is still
        // the running level, then later events name no level until the
        // resumed load commits.
        if let Some(session) = self.session.as_mut() {
            session.clear_level_streaming();
        }
        postretro_telemetry::set_level(None);
        self.reset_boot_state_after_suspend();
    }
}

// --- ApplicationHandler ---

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // On desktop, winit fires resumed() exactly once at startup
        // (Booting → Splash). Guard against the Suspended → Resumed path that
        // some platforms issue during normal operation — re-entering from
        // Running would corrupt the boot state by resetting `splash_frame`,
        // re-installing the splash, and stalling with no level load.
        if self.boot_state != BootState::Booting {
            return;
        }
        let window = match event_loop.create_window(window_attributes()) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                self.exit_result = Err(anyhow::anyhow!("failed to create window: {err}"));
                event_loop.exit();
                return;
            }
        };
        // The window is created VISIBLE (winit default). The redraw-driven
        // splash loop relies on the OS delivering `RedrawRequested` after the
        // `request_redraw()` below, which on Windows only happens for a visible
        // window (a hidden window gets no `WM_PAINT`). This path also runs on
        // resume (resume resets to Booting and recreates the window).
        // See: context/lib/boot_sequence.md §1.
        self.boot_timings.record("window_created");
        let options = self
            .session
            .as_ref()
            .map(|session| &session.player_options)
            .or_else(|| {
                self.pending_session
                    .as_ref()
                    .map(|pending| pending.player_options())
            });
        if let Some(options) = options {
            self.window_modes.apply_boot(&window, event_loop, options);
        }

        let mut renderer = match Renderer::new(&window, self.launch_present_choice()) {
            Ok(r) => r,
            Err(err) => {
                self.exit_result = Err(err);
                event_loop.exit();
                return;
            }
        };
        self.boot_timings.record("wgpu_init");
        // The adapter exists: GPU timing is no longer pending.
        telemetry::settle_gpu_timing(renderer.gpu_timing_support());
        // A saved exclusive mode may wait for the surface (window_modes).
        if let Some(options) = options {
            self.window_modes.finish_boot(&window, options);
        }
        renderer.set_cpu_timing(self.cpu_timer.gate());

        // Splash decode + upload is deferred to the first Splash frame's
        // post-paint window so the OS window opens and presents its first frame
        // as fast as possible. See `run_splash_frame` and
        // `context/lib/boot_sequence.md` §1 (Splash state machine).

        // Provisional: the renderer read the window's size and scale factor at
        // build, but the player's render resolution is applied at full init.
        // Every frame's `commit_render_extents` sets the aspect that projects.
        let scene = renderer.scene_extent();
        self.camera.update_aspect(scene.width, scene.height);

        self.renderer = Some(renderer);
        self.window_state = Some(WindowState { window });
        // NOTE: the committed mod theme is NOT applied here. `Renderer::new`
        // returns a boot-ready renderer with `full: None`, and `set_ui_theme`
        // (reached via `apply_mod_ui_theme_to_renderer`) is a full-ready path
        // that touches `Renderer::full` — calling it now would panic on the
        // full-ready guard (renderer_splash.rs). The full renderer is built
        // later this boot in `run_splash_frame_one::finish_renderer_full_init`,
        // and the committed theme (engine-default or mod override) is installed
        // right after, inside `run_deferred_mod_init`. That path also re-runs on
        // resume (the splash loop replays from frame 0), so the rebuilt full
        // renderer re-receives the theme there — making an apply here redundant
        // as well as unsafe. A no-mod-theme boot needs no apply at all: the
        // full renderer is constructed with `UiTheme::engine_default()`.

        // Audio init, net-endpoint setup, and dev debug-UI creation are deferred
        // out of this pre-redraw path: audio + net build inside `Session::build`
        // (via `install_pending_session`) and the debug UI lazy-builds via
        // `ensure_debug_ui`, all on the first visible logo frame (or the fallback
        // black frame) in `run_splash_frame_one`, so the OS window opens as fast
        // as practical. See: context/lib/boot_sequence.md §1.

        // Input focus is now session-owned: the session is built later this boot
        // (post-first-pixel) with `InputFocus::Gameplay`, and the cursor is
        // captured by the first `reconcile_ui_focus` once gameplay runs. Boot /
        // splash needs no pointer lock, so nothing to set here pre-install.
        self.frame_timing.last_frame = Instant::now();
        self.enter_splash_state();

        // Drive the redraw loop so `RedrawRequested` fires the first splash
        // frame and the boot state machine can advance.
        if let Some(ws) = self.window_state.as_ref() {
            ws.window.request_redraw();
        }

        log::info!("[Engine] Window ready");
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.suspend_platform();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        // Feed every window event to egui-winit to keep its internal state
        // current (scale factor, modifier state, cursor position) regardless
        // of focus. `response.consumed` is honored only in DevTools/Menu
        // focus — gameplay ignores it. ToggleDebugPanel punches through
        // regardless so the panel can always be closed.
        #[cfg(feature = "dev-tools")]
        let egui_consumed: bool = {
            let mut consumed = false;
            // `input_focus` is session-owned; before the session installs it is
            // effectively `Gameplay` (no UI consumer), so egui consumption is
            // ignored. The debug UI itself only exists post-install.
            let focus = self
                .session
                .as_ref()
                .map(|session| session.input_focus)
                .unwrap_or(InputFocus::Gameplay);
            // `debug_ui` is session-owned; borrow the session for it and the
            // window (a disjoint `self` field) together.
            if let (Some(session), Some(ws)) = (self.session.as_mut(), self.window_state.as_ref())
                && let Some(debug_ui) = session.debug_ui.as_mut()
            {
                let response = debug_ui.on_window_event(&ws.window, &event);
                if focus != InputFocus::Gameplay {
                    consumed = response.consumed;
                }
            }
            consumed
        };
        #[cfg(not(feature = "dev-tools"))]
        let egui_consumed: bool = false;

        match event {
            // Size and scale only record here. macOS can deliver both in one
            // dispatch; the frame's `commit_render_extents` rebuilds once from
            // the final values. egui-winit received this event above.
            WindowEvent::Resized(size) => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.record_surface_size(size.width, size.height);
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.record_scale_factor(scale_factor);
                }
            }
            WindowEvent::CloseRequested => {
                self.release_cursor_for_exit();
                log::info!("[Engine] Shutting down");
                event_loop.exit();
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::Escape),
                        ..
                    },
                ..
            } if input::escape_is_dev_quit_chord(self.diagnostic_inputs.shift_held()) => {
                // Escape routing rule: `Shift+Esc` is the dev quit chord (this arm) and
                // takes precedence — even while text entry is open, Shift makes it the
                // developer's unambiguous quit, never a stray menu/cancel. PLAIN `Esc`
                // (no Shift) is NOT a quit: it falls through to the general keyboard arm,
                // which routes Escape-from-gameplay to `nav.menu` (toggles the pause menu,
                // exactly like gamepad Start) and Escape inside a capturing tree —
                // including an open text-entry modal — to `nav.cancel`. The Shift state is
                // the diagnostic resolver's modifier tracking (the Shift key-down was seen
                // by the general arm before this Esc). See: context/lib/input.md §5.
                self.release_cursor_for_exit();
                log::info!("[Engine] Shutting down");
                event_loop.exit();
            }
            WindowEvent::KeyboardInput {
                event: key_event, ..
            } => {
                self.handle_keyboard_input(&key_event, egui_consumed);
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if egui_consumed {
                    return;
                }
                // Same UI-dispatch seam as the keyboard path: a captured event
                // is consumed by the UI layer and not forwarded to the action
                // system this frame. A *press* (not release) at the tracked
                // cursor position queues a `PointerClick` for hit-testing; a
                // release captures with no payload (suppresses the gameplay
                // forward, queues nothing).
                let click_intent = match (state.is_pressed(), self.cursor_pos) {
                    (true, Some(pos)) => Some(input::UiIntentPayload::PointerClick { pos }),
                    _ => None,
                };
                // Boot phase ignores mouse input until the session installs.
                let Some(session) = self.session.as_mut() else {
                    return;
                };
                if state.is_pressed() {
                    session.device_family.note_keyboard_mouse();
                }
                // The capture prompt takes mouse buttons too; a captured click
                // activates nothing.
                if session.capture_prompt_is_active() {
                    if state.is_pressed() {
                        session.offer_capture_press(input::PhysicalInput::MouseButton(button));
                    }
                    return;
                }
                if !session
                    .ui_dispatch
                    .dispatch_event(click_intent)
                    .forwards_to_gameplay()
                {
                    return;
                }
                // Same focus gate as the keyboard path: mouse-button actions
                // (fire, alt-fire) must not fire while DevTools/Menu owns
                // input. See: context/lib/input.md §5
                if session.input_focus == InputFocus::Gameplay {
                    session
                        .input_system
                        .handle_mouse_button(button, state.is_pressed());
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if input::wheel_diagnostics_enabled() {
                    log::info!(
                        "[Input] wheel diagnostic: WindowEvent::MouseWheel received ({delta:?})"
                    );
                }
                if egui_consumed {
                    if input::wheel_diagnostics_enabled() {
                        log::info!(
                            "[Input] wheel diagnostic: WindowEvent::MouseWheel dropped because egui consumed it"
                        );
                    }
                    return;
                }
                let Some(session) = self.session.as_mut() else {
                    if input::wheel_diagnostics_enabled() {
                        log::info!(
                            "[Input] wheel diagnostic: WindowEvent::MouseWheel dropped before session install"
                        );
                    }
                    return;
                };
                // The capture prompt takes a whole wheel notch as `wheel_up`
                // or `wheel_down` and scrolls nothing. Partial travel, such as
                // trackpad momentum, neither binds the wheel nor cancels.
                if session.capture_prompt_is_active() {
                    if let Some(notch) = session.input_system.capture_wheel_notch(delta) {
                        session.offer_capture_press(notch);
                    }
                    return;
                }
                let forwards_to_gameplay = session
                    .ui_dispatch
                    .dispatch_event(None)
                    .forwards_to_gameplay();
                if !forwards_to_gameplay {
                    // A capturing tree consumed the wheel: it scrolls the scroll
                    // container under the cursor on the next UI snapshot.
                    if let Some(pos) = self.cursor_pos {
                        let (lines, pixels) = match delta {
                            winit::event::MouseScrollDelta::LineDelta(_, y) => (y, 0.0),
                            winit::event::MouseScrollDelta::PixelDelta(p) => (0.0, p.y as f32),
                        };
                        self.ui_wheel.get_or_insert_default().accumulate(
                            [pos.x as f32, pos.y as f32],
                            lines,
                            pixels,
                        );
                    }
                }
                if forwards_to_gameplay && session.input_focus == InputFocus::Gameplay {
                    session.input_system.handle_mouse_wheel(delta);
                } else if input::wheel_diagnostics_enabled() {
                    log::info!(
                        "[Input] wheel diagnostic: WindowEvent::MouseWheel dropped; forwards_to_gameplay={forwards_to_gameplay}, focus={:?}",
                        session.input_focus,
                    );
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                // Track cursor *position* (not delta) for UI hit-testing while
                // the cursor is released. This is tracked state, never queued —
                // hover never enqueues an intent. A later mouse click pairs this
                // position into a `PointerClick`. Gameplay look uses raw deltas
                // from `device_event`, not this position, so tracking here is
                // independent of the focus gate. See: context/lib/input.md §7
                self.cursor_pos = Some(input::PointerPos {
                    x: position.x,
                    y: position.y,
                });
                // Mouse motion is the `pointer`-mode signal. Recorded as tracked
                // state (resolved into `input.mode` at the game-logic phase head);
                // a same-frame nav press still wins (see `record_mode_signal`).
                self.record_mode_signal(scripting_systems::input_mode::ModeSignal::MouseMotion);
            }
            WindowEvent::CursorLeft { .. } => {
                // Cursor left the window: drop the tracked position so a stale
                // coordinate can't seed a click after re-entry.
                self.cursor_pos = None;
            }
            WindowEvent::Focused(focused) => {
                if focused {
                    // Re-acquire the cursor for whichever focus mode the user
                    // chose; the stored focus is untouched on focus loss so
                    // this restores the pre-blur state.
                    self.reapply_focus();
                } else {
                    // Release the cursor while unfocused but leave
                    // `input_focus` alone — the user's chosen focus mode
                    // outlives transient OS focus loss. Input clears are
                    // session-owned; nothing to clear before install.
                    if let Some(ws) = self.window_state.as_ref() {
                        input::cursor::release_cursor(&ws.window);
                    }
                    if let Some(session) = self.session.as_mut() {
                        // Leaving the window abandons a capture unchanged.
                        session.abandon_capture();
                        session.input_system.clear_all();
                        self.client_weapon
                            .suspend(&session.scripting.script_ctx.registry.borrow());
                        session.gameplay_input_latch.clear();
                    }
                    self.diagnostic_inputs.clear_modifiers();
                }
            }
            WindowEvent::RedrawRequested => frame_loop::redraw(self, event_loop),
            // A hidden window's gap marks the playback rows that span it.
            #[cfg(feature = "dev-tools")]
            WindowEvent::Occluded(occluded) => self.playback.note_occluded(occluded),
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if input::wheel_diagnostics_enabled()
            && let DeviceEvent::MouseWheel { delta } = &event
        {
            log::info!(
                "[Input] wheel diagnostic: DeviceEvent::MouseWheel received ({delta:?}); raw-device wheel input is not yet routed to gameplay"
            );
        }
        // Boot phase ignores device input until the session is installed.
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if let DeviceEvent::MouseMotion { delta } = event {
            session.offer_capture_mouse_motion(delta.0, delta.1);
        }
        // UI-dispatch seam, ahead of the gameplay forward: a captured raw
        // delta is consumed by the UI layer and must not reach the look path.
        // Mirrors the `window_event` seam; the decision is the mode flag. A raw
        // delta carries no queueable intent (hover/look is not nav), so the
        // capture suppresses the forward but queues nothing.
        if !session
            .ui_dispatch
            .dispatch_event(None)
            .forwards_to_gameplay()
        {
            return;
        }
        // Raw mouse deltas only rotate the camera while gameplay owns input.
        // When the debug panel (DevTools) or a menu is open, the cursor is
        // released and raw deltas must not leak into the look path.
        if session.input_focus != InputFocus::Gameplay {
            return;
        }
        if let DeviceEvent::MouseMotion { delta } = event {
            session.input_system.handle_mouse_delta(delta.0, delta.1);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // A camera route exits here once it ends, and fails a stalled run:
        // a hidden window gets no redraw to check it from.
        #[cfg(feature = "dev-tools")]
        if self.playback_about_to_wait(event_loop) {
            return;
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = event_loop;
        if let Some(ws) = self.window_state.as_ref() {
            ws.window.request_redraw();
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // Every exit route reaches here: a camera-route recording not yet
        // written is written once, and an unfinished playback run writes its
        // record, while the level and renderer still exist.
        #[cfg(feature = "dev-tools")]
        self.playback_session_exits();
        self.exit_saves_and_teardown();
    }
}

impl App {
    /// Leave or end any session, then save. A played level's seat-0 pawn is
    /// harvested first, so the character saves the gear it holds now.
    /// Saving before declarations commit and restore completes could replace
    /// valid saves with defaults, which the save entry point refuses. The
    /// leave or end makes every role single-player, and a client's leave
    /// restored its own world, so this save never writes a host's values.
    pub(crate) fn leave_end_and_save_for_exit(&mut self) {
        self.harvest_bound_pawns_for_save();
        self.leave_or_end_for_exit();
        if let Some(session) = self.session.as_mut() {
            session
                .options_bridge
                .flush_on_clean_exit(&session.player_options, session.settings_path.as_deref());
            let _ = crate::session::progress_save::save_world_and_character(session);
        }
    }

    fn exit_saves_and_teardown(&mut self) {
        // Every exit path reaches here, `ui.exitToDesktop`, window close and
        // the quit chord alike: a client leaves and a host ends first, so
        // peers learn now rather than at their keepalive timeout, and the
        // saves below run as single-player.
        self.leave_end_and_save_for_exit();

        // Release the level's sound registry at teardown too, mirroring the
        // runtime level-unload path. Audio is session-owned.
        if let Some(audio) = self
            .session
            .as_mut()
            .and_then(|session| session.audio.as_mut())
        {
            audio.release_level_sounds();
        }
        self.load_pool.shutdown();
        self.renderer = None;
        self.window_state = None;
        log::info!("[Engine] Exited");
        // The level's streaming sessions close their partial windows here,
        // before any `run_end`.
        if let Some(session) = self.session.as_mut() {
            session.clear_level_streaming();
        }
        // On Apple platforms the app menu's Quit ends the process inside this
        // callback, so the run ends here too. Elsewhere the loop returns and
        // main writes `run_end`, which then also sees a loop error or a
        // teardown panic.
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        telemetry::end_engine_run(&self.exit_result);
    }
}

/// The production frame's two replicated-state stages. `netcode::frame_order` owns
/// their order (apply, then detect); this impl supplies only the bodies. The headless
/// co-op harness implements the same trait, so neither site invents its own sequencing.
/// See: context/lib/networking.md
impl frame_order::ReplicatedStateFrame for App {
    fn apply_received_snapshots(&mut self, frame_dt: f32) {
        self.net_poll_and_apply(frame_dt);
        // UI targets advance on every client frame, including frames without an
        // accepted snapshot. The store remains the host's sampled state.
        if let Some(netcode::NetEndpoint::Client {
            state_slots,
            time_sync,
            ..
        }) = self.session.as_mut().and_then(|s| s.net_endpoint.as_mut())
        {
            let sample_tick = time_sync
                .estimated_server_tick()
                .zip(time_sync.rtt_micros())
                .map(|(tick, rtt)| {
                    tick - rtt / (2.0 * postretro_net::timesync::DEFAULT_MICROS_PER_TICK as f64)
                });
            state_slots.advance_timed_slot_targets(sample_tick, f64::from(frame_dt));
        }
    }

    fn dispatch_state_crossings(&mut self) -> Vec<String> {
        // Clone the `ScriptCtx` handle (cheap `Rc` bump) so the slot-table /
        // data-registry reads borrow nothing of `self` while the disjoint
        // `session` borrow below holds the detector and the reaction registries.
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return Vec::new();
        };
        let Some(session) = self.session.as_mut() else {
            return Vec::new();
        };
        let crossing_events = {
            let slot_table = script_ctx.slot_table.borrow();
            if let Some(netcode::NetEndpoint::Client { state_slots, .. }) =
                session.net_endpoint.as_mut()
            {
                state_slots.detect_state_crossings(&mut session.crossing_detector, &slot_table)
            } else {
                session.crossing_detector.detect(&slot_table)
            }
        };
        crate::scripting::reactions::dispatch_crossing_fires_with_sequences(
            crossing_events,
            &script_ctx.data_registry.borrow(),
            &session.scripting.sequence_registry,
            &session.scripting.reaction_registry,
            &session.scripting.system_registry,
            &script_ctx,
        )
    }
}

impl App {
    /// Service queued localhost reads at the head of every windowed Input stage.
    #[cfg(feature = "observe-live")]
    fn drain_observe_live_requests(&self) {
        let Some((requests, _daemon)) = self.observe_live.as_ref() else {
            return;
        };

        let _ = observe_live::run_observe_ingress_stage(requests, |payload| {
            let has_installed_level = self.has_installed_level();
            let world = self.level.as_ref().filter(|_| has_installed_level);
            let map = world.and_then(|_| {
                self.active_level_source.as_ref().map(|source| {
                    crate::startup::lifecycle::level_identity(source, &self.content_root)
                })
            });
            let registry = world.and_then(|_| {
                self.session
                    .as_ref()
                    .map(|session| session.scripting.script_ctx.registry.borrow())
            });
            observe_live::service_observe_request(
                payload,
                has_installed_level,
                map.as_deref().unwrap_or_default(),
                registry.as_deref(),
                world,
                self.camera.yaw,
                observe_live::LiveReads::of(
                    &self.cpu_timer,
                    self.renderer.as_ref(),
                    self.session.as_ref(),
                ),
            )
        });
    }

    /// Advance the host-local seat hold clock once for this rendered frame.
    ///
    /// Poll drains only evaluate expiry; they must not consume `frame_dt`, since
    /// one frame can perform multiple drains while the boot state changes.
    fn advance_seat_hold_clock(&mut self, frame_dt: f32) {
        if !frame_dt.is_finite() || frame_dt <= 0.0 {
            return;
        }
        let Some(seats) = self
            .session
            .as_mut()
            .and_then(|session| session.seat_table.as_mut())
        else {
            return;
        };
        seats.advance_hold_clock(std::time::Duration::from_secs_f32(frame_dt));
    }

    /// Advance a session-owned endpoint on a frame with no installed world.
    ///
    /// The endpoint-presence predicate deliberately has no boot-state branch:
    /// Frontend, Loading, and resumed Splash all use this same path. Its result
    /// preserves the Task 4 Control-router and Task 7 host-lifecycle
    /// handoff; this task only opens the bounded transport seam.
    pub(crate) fn poll_world_less_transport(
        &mut self,
        frame_dt: f32,
    ) -> Option<netcode::WorldLessPoll> {
        let script_ctx = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())?;
        let (poll, client_connected) = {
            let endpoint = self.session.as_mut()?.net_endpoint.as_mut()?;
            let mut registry = script_ctx.registry.borrow_mut();
            let poll = endpoint
                .poll_world_less(std::time::Duration::from_secs_f32(frame_dt), &mut registry);
            endpoint.warn_once_if_mod_identity_missing();
            let client_connected = endpoint
                .client_per_owner_save_context()
                .map(|(connected, _, _)| connected);
            (poll, client_connected)
        };
        if let Some(connected) = client_connected
            && let Some(session) = self.session.as_mut()
        {
            // Loading and frontend frames have no periodic save, but still
            // observe a transport reconnection so the resumed cadence starts
            // from zero rather than carrying pre-disconnect elapsed time.
            session.per_owner_save_timer.observe_connection(connected);
        }
        if let netcode::WorldLessPoll::Client(controls) = &poll {
            client_drain_control(self, controls.clone());
        }
        if matches!(poll, netcode::WorldLessPoll::Failed) {
            self.follow_client_connection_end();
        }
        if matches!(poll, netcode::WorldLessPoll::Failed)
            && let Some(session) = self.session.as_mut()
            && let (Some(netcode::NetEndpoint::Host { server, .. }), Some(seats)) =
                (session.net_endpoint.as_mut(), session.seat_table.as_mut())
        {
            // Hold expiry is session-clock work, not successful socket-I/O work.
            netcode::clear_released_seat_slot_values(
                &mut script_ctx.slot_table.borrow_mut(),
                netcode::finish_host_poll(server, seats),
            );
        }
        if matches!(poll, netcode::WorldLessPoll::Host(_))
            && let Some(session) = self.session.as_mut()
            && let Some(seats) = session.seat_table.as_ref()
        {
            // A host at its frontend lists who is joining for its lobby.
            session.session_players.publish_lobby(
                seats,
                &script_ctx.registry.borrow(),
                &mut script_ctx.slot_table.borrow_mut(),
            );
        }
        if let netcode::WorldLessPoll::Host(host_poll) = &poll {
            let Some(session) = self.session.as_mut() else {
                return Some(poll);
            };
            let join_seed_identity = session.scripting.script_runtime.store_identity().cloned();
            let join_seed_membership = session
                .scripting
                .script_runtime
                .committed_store_slots()
                .clone();
            let mut seat_table = session.seat_table.as_mut();
            let Some(netcode::NetEndpoint::Host {
                server,
                allocator,
                replicable,
                replication,
                state_slots,
                slot_pawns,
                command_queues,
                owners,
                weapon_owners,
                open_shots,
                pending_hit_declarations,
                weaponless_fire_logged,
                last_sent_tuning,
                join_seeds: join_seed_state,
                client_pawn_presentation,
                ..
            }) = session.net_endpoint.as_mut()
            else {
                return Some(poll);
            };
            let mut registry = script_ctx.registry.borrow_mut();
            for client_id in &host_poll.disconnects {
                join_seed_state.remove_client(*client_id);
                let durable_pawn = seat_table
                    .as_deref()
                    .and_then(|seats| seats.pawn_for_client(*client_id));
                let forgotten_net_id = netcode::host_handle_transport_disconnect(
                    &mut registry,
                    allocator,
                    replicable,
                    replication,
                    state_slots,
                    slot_pawns,
                    command_queues,
                    owners,
                    weapon_owners,
                    open_shots,
                    pending_hit_declarations,
                    weaponless_fire_logged,
                    last_sent_tuning,
                    seat_table.as_deref_mut(),
                    *client_id,
                    durable_pawn,
                    &script_ctx.data_registry.borrow().life_state_names,
                );
                // Mirror the client's per-despawn buffer forget: drop the disconnected
                // pawn's delayed presentation samples so they do not leak across the
                // session (a per-level sample leak otherwise).
                if let Some(net_id) = forgotten_net_id {
                    client_pawn_presentation.forget(net_id);
                }
                if let Some(seats) = seat_table.as_deref_mut() {
                    seats.hold_disconnected_client(&mut registry, *client_id);
                }
            }
            for outcome in &host_poll.handshakes {
                let postretro_net::transport::HandshakeOutcome::Admitted { client_id } = outcome
                else {
                    continue;
                };
                if server.is_closed(*client_id) {
                    continue;
                }
                let claim = server.connect_claim(*client_id).cloned();
                let Some(seats) = seat_table.as_deref_mut() else {
                    log::warn!("[Net] admitted client {client_id} has no host seat table");
                    continue;
                };
                let Some(admission) = seats.admit_or_reclaim(*client_id, claim, false) else {
                    log::warn!(
                        "[Net] admitted client {client_id} could not receive a seat: namespace exhausted"
                    );
                    continue;
                };
                netcode::clear_released_seat_slot_values(
                    &mut script_ctx.slot_table.borrow_mut(),
                    admission.released_seats,
                );
                if admission.keeps_live_state {
                    join_seed_state.mark_reclaimed(*client_id);
                }
                // Admission while a level is installed (the host Settling)
                // names it to the seat: Relevel went out in the transport's
                // handshake, so the hint follows. With no level installed,
                // the next install's send covers the seat.
                let data_registry = script_ctx.data_registry.borrow();
                if let Some(level_identity) = self.published_level_identity.as_deref()
                    && let Some(placements) = crate::spawn_pose::SpawnPlacements::of_level(
                        &self.host_spawn_points,
                        &data_registry.entities,
                        self.nav_graph.as_ref().map(|graph| graph.agent_params()),
                    )
                {
                    let placements = placements.with_arrival_world(
                        crate::collision::moving::CombinedCollisionWorld::new(
                            &self.collision_world,
                            &self.kinematic_mover_colliders,
                            &self.kinematic_mover_tick_states,
                        ),
                    );
                    self.spawn_poses.resolve_and_hint(
                        &crate::spawn_pose::NamedLevel {
                            placements: &placements,
                            level_identity,
                            script_ctx: &script_ctx,
                        },
                        server,
                        seats,
                        &registry,
                        admission.seat,
                        *client_id,
                    );
                }
            }
            for (client_id, arrival) in
                join_seed_state.route_poll(host_poll, |id| server.is_participating(id))
            {
                match arrival {
                    netcode::JoinSeedArrival::Buffered => {}
                    netcode::JoinSeedArrival::Apply(seed) => {
                        let Some(seat) = seat_table
                            .as_deref()
                            .and_then(|seats| seats.seat_for_client(client_id))
                        else {
                            log::warn!(
                                "[Net] join seed for participating client {client_id} has no admitted seat; dropping it"
                            );
                            continue;
                        };
                        apply_host_join_seed(
                            &script_ctx,
                            &mut registry,
                            join_seed_identity.as_ref(),
                            &join_seed_membership,
                            seat,
                            seed.slots,
                        );
                        crate::session::store_saves::apply_host_join_loadout(
                            &script_ctx,
                            &registry,
                            seat_table.as_deref_mut(),
                            &self.host_spawn_points,
                            seat,
                            seed.loadout,
                        );
                    }
                    netcode::JoinSeedArrival::DroppedConsumed => log::warn!(
                        "[Net] dropping post-consumption join seed from client {client_id}"
                    ),
                    netcode::JoinSeedArrival::DroppedReclaimed => log::info!(
                        "[Net] dropping join seed from client {client_id}; reclaimed seat keeps live per-owner values"
                    ),
                }
            }
            for event in &host_poll.lifecycle {
                let forgotten_net_ids = netcode::host_handle_lifecycle(
                    &mut registry,
                    allocator,
                    replicable,
                    replication,
                    state_slots,
                    slot_pawns,
                    command_queues,
                    owners,
                    weapon_owners,
                    open_shots,
                    pending_hit_declarations,
                    weaponless_fire_logged,
                    last_sent_tuning,
                    seat_table.as_deref_mut(),
                    std::slice::from_ref(event),
                    &script_ctx.data_registry.borrow().life_state_names,
                );
                // Mirror the client's per-despawn buffer forget: drop each closed
                // pawn's delayed presentation samples so they do not leak across the
                // session (a per-level sample leak otherwise).
                for net_id in forgotten_net_ids {
                    client_pawn_presentation.forget(net_id);
                }
                match event {
                    postretro_net::slots::SlotEvent::Closed { client_id, .. } => {
                        join_seed_state.remove_client(*client_id);
                    }
                    // Only the Running poll's demotion re-resolves a seat: here
                    // unload and suspend have cleared the level identity, and a
                    // Settling host promotes no one.
                    postretro_net::slots::SlotEvent::Demoted { .. } => {}
                    postretro_net::slots::SlotEvent::Participating { client_id } => {
                        if !server.is_current_participation_entry(event) {
                            continue;
                        }
                        let Some(seat) = seat_table
                            .as_deref()
                            .and_then(|seats| seats.seat_for_client(*client_id))
                        else {
                            continue;
                        };
                        match join_seed_state.on_participating(*client_id) {
                            netcode::ParticipationSeed::None => {}
                            netcode::ParticipationSeed::Apply(seed) => {
                                apply_host_join_seed(
                                    &script_ctx,
                                    &mut registry,
                                    join_seed_identity.as_ref(),
                                    &join_seed_membership,
                                    seat,
                                    seed.slots,
                                );
                                crate::session::store_saves::apply_host_join_loadout(
                                    &script_ctx,
                                    &registry,
                                    seat_table.as_deref_mut(),
                                    &self.host_spawn_points,
                                    seat,
                                    seed.loadout,
                                );
                            }
                            netcode::ParticipationSeed::DroppedReclaimed => log::info!(
                                "[Net] dropping join seed from client {client_id}; reclaimed seat keeps live per-owner values"
                            ),
                        }
                    }
                }
            }
            if let Some(seats) = seat_table {
                answer_final_character_requests(
                    &script_ctx,
                    server,
                    join_seed_state,
                    seats,
                    &registry,
                    join_seed_identity.as_ref(),
                    &join_seed_membership,
                    &host_poll.final_character_requests,
                );
                netcode::clear_released_seat_slot_values(
                    &mut script_ctx.slot_table.borrow_mut(),
                    netcode::finish_host_poll(server, seats),
                );
            }
        }
        Some(poll)
    }

    /// Finish deferred session startup on the first visible logo frame. Takes
    /// (and thereby consumes) `pending_session` so the install commits at most
    /// once — a suspend/resume that re-enters the splash loop finds it `None`
    /// and skips re-init. Builds and installs the entire `Session` (options
    /// I/O, audio, scripting core, input/UI/modal group, net endpoint) behind
    /// the logo pixels, via `PendingSessionInit::install` → `Session::build`.
    ///
    /// Returns `true` on success (or when nothing was pending). On a `Session`
    /// build failure it stores the error in `exit_result`, logs it, exits the
    /// event loop, and returns `false`, so the caller early-returns from the
    /// install frame before any later step runs against a `None` session —
    /// mirroring `finish_renderer_full_init`'s failure handling. A failed build
    /// also consumes `pending_session`, so a resumed boot does not retry.
    /// See: context/lib/boot_sequence.md §1, §5; development_guide.md §6.2.
    pub(crate) fn install_pending_session(&mut self, event_loop: &ActiveEventLoop) -> bool {
        // The build-result → action decision is the pure `classify_session_install`
        // classifier; this method only performs the side effects it names, so the
        // boot-abort contract stays testable without a window/GPU/`Session`.
        let build_result = crate::startup::take_once(&mut self.pending_session)
            .map(|pending| pending.install(self));
        let had_pending = build_result.is_some();
        let build_succeeded = !matches!(build_result, Some(Err(_)));
        match crate::startup::classify_session_install(had_pending, build_succeeded) {
            crate::startup::SessionInstallStep::NothingPending
            | crate::startup::SessionInstallStep::Installed => true,
            crate::startup::SessionInstallStep::AbortBoot => {
                // SAFETY of the unwraps: `AbortBoot` is only produced when
                // `had_pending && !build_succeeded`, i.e. `Some(Err(_))`.
                let err = match build_result {
                    Some(Err(err)) => err,
                    _ => unreachable!("AbortBoot implies a failed build result"),
                };
                log::error!("[Engine] session init failed: {err:#}");
                self.exit_result = Err(err);
                event_loop.exit();
                false
            }
        }
    }

    /// Current boot phase for the suspend/resume contract (boot_sequence §1, §5).
    /// Derived purely from the splash schedule, whether the deferred session
    /// bundle is installed (`pending_session` consumed), and renderer full-ready.
    /// Used to log/audit which phase a suspend interrupts; the resume path itself
    /// resets to `Booting` and re-drives the splash loop, where the single-commit
    /// guards keep session init from re-running.
    pub(crate) fn boot_phase(&self) -> crate::startup::BootPhase {
        crate::startup::classify_boot_phase(
            self.splash_frame,
            self.pending_session.is_none(),
            self.renderer.as_ref().is_some_and(Renderer::is_full_ready),
        )
    }

    /// Lazily build the (dev-tools-only) session-owned debug-UI state once the
    /// renderer/window are available, after the session is installed. The
    /// constructor needs the boot-ready device's `max_texture_dimension_2d` limit
    /// and the window — neither is available at `Session::build` time, so this
    /// runs on the first visible logo frame right after `install_pending_session`
    /// and again on resume (which drops the window-derived state).
    ///
    /// The audio subsystem and net endpoint, which used to build alongside this,
    /// now build inside `Session::build` (the sole session construction site), so
    /// the only work left here is the genuinely renderer-dependent debug UI.
    ///
    /// Idempotent across suspend/resume: rebuilt only when absent. `suspended()`
    /// drops `session.debug_ui` (and resets the boot state to `Booting`), so the
    /// re-run of the splash loop on resume reconstructs it here.
    /// See: context/lib/boot_sequence.md §1, §5.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn ensure_debug_ui(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.debug_ui.is_some() {
            return;
        }
        if let (Some(renderer), Some(ws)) = (self.renderer.as_ref(), self.window_state.as_ref()) {
            let max_texture = renderer.max_texture_dimension_2d();
            session.debug_ui = Some(render::debug_ui::DebugUi::new(&ws.window, max_texture));
        }
    }

    /// No-op in non-dev-tools builds: debug UI does not exist, audio and net are
    /// built inside `Session::build`.
    #[cfg(not(feature = "dev-tools"))]
    pub(crate) fn ensure_debug_ui(&mut self) {}

    /// Drain the hot-reload watcher's changed-path channel and queue a staged
    /// mod-init build when an active dependency changed. Extracted from the
    /// redraw path so the splash logo frame can gate it behind deferred-session
    /// commit (`pending_session` consumed). See: context/lib/boot_sequence.md §1.
    fn drain_script_reload_requests(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.scripting.script_runtime.drain_reload_requests() {
            Ok(summary) => {
                if reload_summary_requires_mod_init(summary) {
                    match session
                        .scripting
                        .script_runtime
                        .enqueue_staged_manifest_build(&self.content_root)
                    {
                        Ok(Some(generation)) => log::info!(
                            "[Scripting] active mod-init dependency changed - queued staged generation {generation}",
                        ),
                        Ok(None) => {}
                        Err(err) => {
                            log::error!("[Scripting] failed to queue staged mod-init: {err}");
                        }
                    }
                }
            }
            Err(err) => {
                log::error!("[Scripting] drain_reload_requests failed: {err}");
            }
        }
    }

    /// Commit staged UI trees and theme only after the matching staged script
    /// manifest has already passed descriptor/store reconciliation.
    fn commit_staged_ui_manifest(
        &mut self,
        result: &StagedManifestBuildResult,
        outcome: &StagedManifestCommitOutcome,
    ) {
        self.commit_staged_loading_manifest(result, outcome);
        let Some((ui_trees, theme, frontend)) = staged_ui_commit_payload(result, outcome) else {
            return;
        };
        let frontend_was_top = self.frontend_menu_is_top();
        let tree_count = ui_trees.len();
        if let Some(session) = self.session.as_mut() {
            session
                .modal_stack
                .replace_script_tree_tier(ui_trees, postretro_ui::modal_stack::ScopeTier::Mod);
        }
        self.commit_mod_ui_theme(theme);
        if let Some(session) = self.session.as_mut() {
            session.frontend = frontend;
        }
        if let Some(session) = self.session.as_mut() {
            session.check_accessibility_entry();
        }
        if frontend_was_top || self.boot_state == BootState::Frontend {
            self.present_frontend_menu();
        }
        log::info!(
            "[UI] committed staged mod-init generation {} UI snapshot: {} tree(s)",
            result.generation,
            tree_count,
        );
    }

    fn commit_mod_ui_theme(&mut self, theme: ModThemeTokens) {
        self.mod_theme_override = theme;
        self.apply_mod_ui_theme_to_renderer();
    }

    fn apply_mod_ui_theme_to_renderer(&mut self) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let descriptor = postretro_ui::theme::ThemeDescriptor {
            colors: self.mod_theme_override.colors.clone(),
            fonts: self.mod_theme_override.fonts.clone(),
            spacing: self.mod_theme_override.spacing.clone(),
        };
        let merged = postretro_ui::theme::UiTheme::engine_default().with_override(&descriptor);
        renderer.set_ui_theme(merged);
    }

    fn frontend_menu_tree_name(&self) -> &str {
        self.session
            .as_ref()
            .and_then(|session| session.frontend.as_ref())
            .map(|frontend| frontend.menu_tree.as_str())
            .unwrap_or(postretro_ui::demo::FRONTEND_MENU_NAME)
    }

    fn present_frontend_menu(&mut self) -> bool {
        let menu_tree = self.frontend_menu_tree_name().to_string();
        let presented = self.session.as_mut().and_then(|session| {
            session
                .modal_stack
                .replace_with_frontend_menu(&menu_tree, postretro_ui::demo::FRONTEND_MENU_NAME)
        });
        self.apply_frontend_menu_camera_pose_if_present();
        self.reconcile_ui_focus();
        presented.is_some()
    }

    fn populate_frontend(&mut self) {
        let presented = self.present_frontend_menu();
        let source = self
            .session
            .as_ref()
            .and_then(|session| frontend_background_level_source(session.frontend.as_ref()));
        if presented && let Some(source) = source {
            self.enqueue_level_request(LevelRequest::Load(source));
        }
    }

    /// Present the frontend menu and queue the unload, then the declared
    /// backdrop: navigation alone, which changes no membership, noted as a
    /// level request so a seam on the same frame yields. The
    /// `returnToFrontend` verb reaches it only in single-player; a leave and
    /// `ui.quitToMenu` reach it through their own membership change.
    fn navigate_to_frontend(&mut self) {
        // Every frontend return (a verb, quit to menu, a session ending)
        // beats a seam activated on the same frame.
        self.note_script_level_request();
        self.cancel_pending_entry("navigation");
        self.present_frontend_menu();
        let requests = self
            .session
            .as_ref()
            .map(|session| frontend_return_requests(session.frontend.as_ref()))
            .unwrap_or_else(|| frontend_return_requests(None));
        for request in requests {
            self.enqueue_level_request(request);
        }
    }

    fn frontend_menu_is_top(&self) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        session.modal_stack.active_name().is_some_and(|active| {
            active == self.frontend_menu_tree_name()
                || active == postretro_ui::demo::FRONTEND_MENU_NAME
        })
    }

    fn frontend_menu_is_present(&self) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        frontend_root_is_pushed(&session.modal_stack, self.frontend_menu_tree_name())
    }

    fn apply_frontend_menu_camera_pose_if_present(&mut self) {
        let Some(frontend) = self
            .session
            .as_ref()
            .and_then(|session| session.frontend.clone())
        else {
            return;
        };
        if !self.frontend_menu_is_present() {
            return;
        }

        apply_menu_camera_pose(&mut self.camera, &mut self.frame_timing, &frontend.camera);
    }

    #[allow(clippy::too_many_arguments)]
    fn build_ui_read_snapshot(
        modal_stack: &postretro_ui::modal_stack::ModalStack,
        presentation_cells: &mut scripting_systems::presentation_cells::PresentationCellStore,
        slot_table: &postretro_entities::SlotTable,
        net_endpoint: Option<&netcode::NetEndpoint>,
        script_time: f64,
        ui_input_mode: input::InputMode,
        ui_focused_id: Option<String>,
        frontend_menu_is_present: bool,
        life_state_projection: Option<life_state_display::UiProjection<'_>>,
        assist_projection: Option<client_assist::UiProjection>,
    ) -> postretro_ui::UiReadSnapshot {
        let slot_values = Self::build_ui_display_slot_snapshot(
            slot_table,
            net_endpoint,
            life_state_projection,
            assist_projection,
        );
        let base_layers: Vec<postretro_ui::UiTreeEntry> = if frontend_menu_is_present {
            Vec::new()
        } else {
            modal_stack.always_on_layers()
        };
        let retained_trees: Vec<&postretro_ui::descriptor::AnchoredTree> = base_layers
            .iter()
            .map(|entry| &entry.descriptor)
            .chain(modal_stack.retained_descriptors())
            .collect();
        presentation_cells.reconcile(&retained_trees);
        let cell_values = presentation_cells.snapshot();

        let mut trees = base_layers;
        trees.extend(modal_stack.visible_entries());

        let ring_id = if modal_stack.top_capture_mode()
            == postretro_ui::descriptor::CaptureMode::Capture
            && !ui_input_mode.ring_visible()
        {
            None
        } else {
            ui_focused_id
        };

        let reduce_motion = options::reduce_motion_from_slots(&slot_values);
        let mut snapshot = postretro_ui::UiReadSnapshot::with_trees(
            trees,
            slot_values,
            cell_values,
            script_time,
            ring_id,
        );
        snapshot.reduce_motion = reduce_motion;
        snapshot
    }

    /// Install a mod manifest's theme tokens and font assets into the live UI
    /// runtime, at the mod-init drain (before the authoring VM context drops). G1b
    /// Task 4. Both halves degrade per `ui.md` §5: a missing/unreadable font file
    /// or a non-registering face produces a named load-time diagnostic and is
    /// skipped; the theme merge tolerates unknown tokens (they degrade visibly at
    /// widget-resolution time — magenta/`primary`/zero, warn-once — never here).
    /// Theme commit is snapshot-style: an empty override resets to engine default.
    fn install_mod_ui_theme_and_fonts(
        &mut self,
        theme: ModThemeTokens,
        fonts: postretro_foundation::ModFontAssets,
    ) {
        self.commit_mod_ui_theme(theme);

        // Fonts: family → TTF path. Resolve each path against the mod content root
        // (itself cwd-relative at runtime per ui.md §5), read the bytes, and
        // register the face. A missing/unreadable file or a non-registering face is
        // logged and skipped — the `font` token then degrades to a system fallback
        // at shape time, but boot never aborts.
        let content_root = self.content_root.clone();
        let (Some(renderer), Some(session)) = (self.renderer.as_mut(), self.session.as_mut())
        else {
            return;
        };
        for (family, rel_path) in fonts.families {
            let path = content_root.join(&rel_path);
            let bytes = match postretro_ui::text::read_font_file(&path) {
                Ok(bytes) => bytes,
                Err(err) => {
                    log::warn!(
                        "[UI] mod font '{family}' file '{}' could not be read ({err}); \
                         skipping — the font token falls back to a system face",
                        path.display(),
                    );
                    continue;
                }
            };
            if renderer.register_ui_font(&mut session.font_system, &family, bytes) {
                log::info!(
                    "[UI] registered mod font '{family}' from '{}'",
                    path.display()
                );
            } else {
                log::warn!(
                    "[UI] mod font '{family}' from '{}' registered no matching face \
                     (malformed file or family-name mismatch); skipping",
                    path.display(),
                );
            }
        }
    }

    /// Presented-frame time for the frame about to resolve. Time runs from the
    /// previous resolve frame, so a stretch of splash frames (a load) ages the
    /// flash window by its whole length. If the frame then fails to acquire,
    /// the renderer keeps its time for the next resolve
    /// (`Renderer::set_limiter_frame`).
    fn next_limiter_frame(
        last_resolve_at: &mut Option<Instant>,
        now: Instant,
    ) -> postretro_render_cpu::flash_limiter::LimiterFrameInput {
        use postretro_render_cpu::flash_limiter::{DEFAULT_FRAME_SECONDS, LimiterFrameInput};
        let elapsed_seconds = last_resolve_at.map_or(DEFAULT_FRAME_SECONDS, |previous| {
            now.saturating_duration_since(previous).as_secs_f32()
        });
        *last_resolve_at = Some(now);
        LimiterFrameInput { elapsed_seconds }
    }

    /// Paint a single boot-splash frame through the renderer-owned splash pass:
    /// clear to black, then draw the logo quad once one is installed. The boot
    /// splash is independent of the UI system — `paint_splash` publishes no UI
    /// snapshot and does not query the renderer for a capture mode (the input
    /// seam stays passthrough during boot). Returns true only after presentation
    /// so the splash schedule advances on a visible frame; a transient surface
    /// failure requests another redraw without advancing.
    fn paint_splash(&mut self, event_loop: &ActiveEventLoop) -> bool {
        match self.renderer.as_mut() {
            // Splash requires only boot-ready (surface/device/queue/boot-splash).
            Some(renderer) if renderer.is_boot_ready() => match renderer.render_splash_frame() {
                Ok(Some(handle)) => {
                    renderer.present(handle);
                    #[cfg(feature = "dev-tools")]
                    self.playback.note_any_present();
                    true
                }
                Ok(None) => false,
                Err(err) => {
                    self.exit_result = Err(err);
                    event_loop.exit();
                    false
                }
            },
            // Surface not yet configured: nothing presented, ask to redraw.
            _ => false,
        }
    }

    fn run_frontend_ui_logic(
        &mut self,
        event_loop: &ActiveEventLoop,
        frame_dt: f32,
        options_menu_was_open: bool,
    ) -> bool {
        // Defensive guard: session is present for all normal frontend calls
        // post-install, but a pre-install re-entry edge case could reach here
        // before the session is built. Return a neutral `true` in that case.
        if self.session.is_none() {
            return true;
        }
        self.refresh_effective_bindings();

        // Gamepad poll: disjoint borrows of the session group and the
        // non-session `nav_stick_tracker`. A nav intent votes `focus` mode;
        // recorded after the borrow ends. The frontend has no pause menu, so a
        // `nav.menu` vote is dropped.
        let gamepad_votes = {
            let App {
                session,
                nav_stick_tracker,
                ..
            } = self;
            let session = session.as_mut().expect("frontend session installed");
            let votes = poll_gamepad(session, nav_stick_tracker, frame_dt);
            // No snapshot reads gameplay input on these frames, so the pad's
            // gameplay edges are cancelled every frame instead of replaying as
            // presses on the first Running frame. A pad input still held then
            // stays inert until pressed again.
            session.input_system.suspend_gameplay();
            votes
        };
        if gamepad_votes.nav_seen {
            self.record_mode_signal(scripting_systems::input_mode::ModeSignal::NavInput);
        }

        let mode_signal = self.pending_mode_signal.take();

        let ui_intents = {
            let session = self.session.as_mut().expect("frontend session installed");
            let ui_input_mode = session
                .scripting
                .input_mode_tracker
                .update(mode_signal, frame_dt);
            if ui_input_mode == input::InputMode::Pointer
                && session.ui_input_mode != input::InputMode::Pointer
            {
                session.device_family.note_keyboard_mouse();
            }
            session.ui_input_mode = ui_input_mode;
            session.device_family.end_frame();
            let ui_intents = session.ui_dispatch.take_ready();
            session.ui_dispatch.advance_frame();
            ui_intents
        };
        let text_entry_consumed_nav = self.resolve_text_entry_intents(&ui_intents);
        self.apply_text_shortcuts(&ui_intents, frame_dt);

        let mut nav_intents: Vec<input::NavIntent> = Vec::new();
        let mut click_positions: Vec<input::PointerPos> = Vec::new();
        for intent in &ui_intents {
            match &intent.payload {
                input::UiIntentPayload::Nav(nav) => {
                    if text_entry_consumed_nav
                        && matches!(nav, input::NavIntent::Confirm | input::NavIntent::Cancel)
                    {
                        continue;
                    }
                    nav_intents.push(*nav);
                }
                input::UiIntentPayload::PointerClick { pos } => click_positions.push(*pos),
                input::UiIntentPayload::Text(_)
                | input::UiIntentPayload::Backspace
                | input::UiIntentPayload::Enter
                | input::UiIntentPayload::TextShortcut(_) => {}
            }
        }
        self.apply_slider_nav_capture(&mut nav_intents);

        let frontend_menu_tree_name = self.frontend_menu_tree_name().to_string();
        let cursor_pos = self.cursor_pos;
        let focus_result = {
            let session = self.session.as_mut().expect("frontend session installed");
            let (active_key, active_name) = session.ui_focus_target(&frontend_menu_tree_name);
            session.prune_ui_focus();
            let rects =
                crate::session::focus_rects_for(session.ui_focus_rects.as_ref(), &active_name);
            session.ui_focus.tick(
                Some(active_key.as_str()),
                rects,
                &nav_intents,
                cursor_pos,
                &click_positions,
                session.ui_input_mode,
                frame_dt,
            )
        };
        self.ui_focused_id = focus_result.focused.clone();
        self.apply_slider_repeat_steps(focus_result.slider_steps);
        for tab in &focus_result.activations {
            self.fire_focused_button_activation(Some(tab));
        }
        if focus_result.confirmed {
            self.fire_focused_button_activation(focus_result.focused.as_deref());
        }
        if focus_result.cancelled
            && !text_entry_consumed_nav
            && !self.frontend_menu_is_top()
            && let Some(session) = self.session.as_mut()
            && !session.capture_prompt_is_active()
        {
            session.modal_stack.pop();
        }
        self.pending_menu_toggle = false;
        // After the frame's activations: resolve a capture and refresh the
        // controls panel.
        self.update_controls_panel();
        self.sync_glyph_art();

        if self.pending_exit_to_desktop {
            self.pending_exit_to_desktop = false;
            self.release_cursor_for_exit();
            log::info!("[Engine] Shutting down");
            event_loop.exit();
            return false;
        }

        let has_system_commands = self
            .session
            .as_ref()
            .is_some_and(|session| !session.scripting.script_ctx.system_commands.is_empty());
        if has_system_commands {
            self.dispatch_system_commands();
        }
        // Commit reloads before options stage uploads for the upcoming frame.
        self.poll_staged_manifest_results();
        self.update_player_options(frame_dt, options_menu_was_open);
        self.commit_render_extents();
        self.reconcile_ui_focus();
        self.apply_frontend_menu_camera_pose_if_present();
        true
    }

    fn render_frontend_frame(&mut self, event_loop: &ActiveEventLoop, frame_start: Instant) {
        self.apply_frontend_menu_camera_pose_if_present();
        self.reconcile_ui_focus();
        // The first-launch hold shows the panel alone: no HUD beneath it.
        let frontend_menu_is_present =
            self.frontend_menu_is_present() || self.boot_state == BootState::FirstLaunchHold;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let mut ui_snapshot = Self::build_ui_read_snapshot(
            &session.modal_stack,
            &mut session.presentation_cells,
            &session.scripting.script_ctx.slot_table.borrow(),
            session.net_endpoint.as_ref(),
            self.script_time,
            session.ui_input_mode,
            self.ui_focused_id.clone(),
            frontend_menu_is_present,
            None,
            None,
        );
        ui_snapshot.wheel = self.ui_wheel.take();
        crate::app::glyph_art::resolve_snapshot_glyphs(&mut ui_snapshot, session);
        self.present_world_less_frame(
            event_loop,
            frame_start,
            ui_snapshot,
            FRONTEND_CLEAR_COLOR,
            true,
        );
    }

    fn request_redraw(&self) {
        if let Some(ws) = self.window_state.as_ref() {
            ws.window.request_redraw();
        }
    }

    /// Snapshot the live slot table into a frozen dotted-name → value map for the
    /// frame's UI read snapshot. Cloning here decouples the renderer from the live
    /// `SlotTable`: game logic mutates the store, the renderer reads this copy, so
    /// the renderer never borrows engine-side state (renderer/game-logic boundary).
    /// Built once per frame after game logic and before render. Slots without a
    /// current value are skipped, so every entry carries a resolved value.
    ///
    /// Takes the table directly rather than `&self`: the call site holds a mutable
    /// borrow of `self.renderer`, and a `&self` receiver here would conflict with
    /// it. Borrowing only the script slot table keeps the two field borrows disjoint.
    ///
    /// Raw snapshot helper shared by store-isolation tests and the display snapshot
    /// builder below, which substitutes connected-client timer targets for the UI.
    pub(crate) fn build_ui_slot_snapshot(
        slot_table: &postretro_entities::SlotTable,
    ) -> std::collections::HashMap<String, postretro_entities::SlotValue> {
        slot_table
            .iter()
            .filter_map(|(name, record)| {
                record.value.clone().map(|value| (name.to_string(), value))
            })
            .collect()
    }

    /// Resolve the UI's display targets at the store-to-UI boundary. Every UI
    /// consumer (bindings, predicates, focus, hit-testing and accessibility) sees
    /// this same map; gameplay and crossing detection keep reading the store.
    pub(crate) fn build_ui_display_slot_snapshot(
        slot_table: &postretro_entities::SlotTable,
        net_endpoint: Option<&netcode::NetEndpoint>,
        life_state_projection: Option<life_state_display::UiProjection<'_>>,
        assist_projection: Option<client_assist::UiProjection>,
    ) -> std::collections::HashMap<String, postretro_entities::SlotValue> {
        let mut values = Self::build_ui_slot_snapshot(slot_table);
        if let Some(netcode::NetEndpoint::Client { state_slots, .. }) = net_endpoint {
            state_slots.apply_timed_slot_targets(&mut values);
        }
        if let Some(projection) = life_state_projection {
            projection
                .display
                .project(&mut values, projection.sample, projection.frame_dt);
        }
        if let Some(projection) = assist_projection {
            projection.project(&mut values);
        }
        values
    }

    /// Drain the system-reaction command queue and route each typed command to
    /// its subsystem consumer. Runs once per frame after the post-tick event
    /// drains (and again after the crossing detector fires), so audio / input /
    /// UI services stay out of the scripting surface — the queue is the seam.
    /// See: context/lib/scripting.md §10.4.
    ///
    /// - `PlaySound` → the M12 audio module `play()` on the named bus (default
    ///   `sfx`); silent when audio init failed.
    /// - `Rumble` → gilrs force feedback on the active gamepad; warn-once no-op
    ///   when force feedback is unavailable.
    /// - `FlashScreen` → starts the App-side flash-decay state, which writes
    ///   `screen.flash` each game-logic tick.
    /// - `PushTree` / `PopTree` → push/pop the gameplay-UI modal stack, resolving
    ///   `PushTree`'s name through the stack's registry (unknown name warns +
    ///   no-op, never a panic). The top tree's capture mode is reconciled with the
    ///   input seam + focus afterward by `reconcile_ui_focus`.
    /// - `SetState` → only a queue with no state sink queues one; a session's
    ///   reactions write at dispatch. A literal takes the readonly-gated JSON
    ///   write; an install-bound runtime value evaluates against live slots
    ///   (invalid/readonly/non-projectable IR warns and no-ops).
    /// - `SetSentiment` / `AdjustSentiment` / `SetFriendlyFire` → resolve
    ///   faction names (reserved ones included) against immutable content and
    ///   mutate the live overlay after the tick; unknown names, undeclared
    ///   `dispatch` types and malformed values warn and no-op.
    /// - `AppendText` / `BackspaceText` / `ClearText` → the text-entry
    ///   surface's keystrokes (a reaction's text edit writes at dispatch).
    ///   Readonly-gated edits to a writable String slot, through the same
    ///   writable-slot gate as `SetState` (readonly warns + no-ops; empty
    ///   backspace is a silent no-op; unknown/non-String slot logs).
    /// - The save verbs and `Checkpoint` → `App::handle_save_verb`
    ///   (`startup/save_verbs.rs`). Unlike a session entry press, none
    ///   survives a leave earlier in the same drain.
    fn dispatch_system_commands(&mut self) {
        // `dispatch_system_commands` stays on `App` (it calls App-bound lifecycle
        // methods). The script tranche, audio, and the decay/presentation systems
        // are all session-owned; clone the `ScriptCtx` handle so the queue drain +
        // the store-write arms borrow nothing of `self`, and route the audio and
        // decay/presentation arms through scoped `self.session.as_mut()` borrows.
        // See: context/lib/boot_sequence.md §1.
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        // Presentation a player event fired for one player goes to that
        // player's machine; whatever stays here joins this drain. It routes
        // before the drain, so a step queued after an `endSession` in this
        // frame still reaches its player: on Control ahead of the cause.
        if let Some(session) = self.session.as_mut() {
            let server = match session.net_endpoint.as_mut() {
                Some(netcode::NetEndpoint::Host { server, .. }) => Some(server.as_mut()),
                _ => None,
            };
            netcode::presentation_commands::route_player_presentation(
                &script_ctx.system_commands,
                server,
                session.seat_table.as_ref(),
            );
        }
        // A text-entry field whose tree closed since last frame goes first.
        self.reap_text_entry_field();
        // Once a leave lands, the rest of this drain drops: the steps queued
        // after it, the `fire` targets they reach, and whatever else this
        // frame queued in the level the leave is unloading. Store writes and
        // grants applied at dispatch, ahead of the leave.
        let mut left_this_drain = false;
        for command in script_ctx.system_commands.take() {
            // A host or join press belongs to the next session, not the world
            // being left: it survives the leave and waits for the unload.
            let enters_next_session = matches!(
                command,
                SystemReactionCommand::HostSession { .. }
                    | SystemReactionCommand::JoinSession { .. }
            );
            if left_this_drain && !enters_next_session {
                // A text edit, or a name captured from the text entry, can carry
                // a password being typed: name only the slot or the row.
                let shown = match &command {
                    SystemReactionCommand::AppendText { slot, .. } => {
                        format!("AppendText {{ slot: {slot:?}, .. }}")
                    }
                    SystemReactionCommand::CreateCharacter { index, .. } => {
                        format!("CreateCharacter {{ index: {index}, .. }}")
                    }
                    other => format!("{other:?}"),
                };
                log::debug!(
                    "[Scripting] {shown} dropped: this machine left its session earlier in this drain"
                );
                continue;
            }
            match command {
                SystemReactionCommand::PlaySound { sound, bus, at, .. } => {
                    // Place an `at: on.emitter` anchor now, at fire time, so an
                    // emitter removed before the audio step still has a position.
                    // Name the listener's pawn with it: own-pawn treatment is
                    // decided at `play`, ahead of this frame's audio step.
                    let anchor = at.map(|emitter| {
                        let registry = script_ctx.registry.borrow();
                        let mut scene = sound_events::AnchorScene {
                            registry: &registry,
                            world: self.level.as_ref(),
                            movers: &mut self.kinematic_mover_render,
                        };
                        (
                            scene.sound_anchor(&emitter),
                            sound_events::listener_attached_key(&registry),
                        )
                    });
                    let (anchor, listener_attached) = match anchor {
                        Some((anchor, listener_attached)) => {
                            (Some(anchor), Some(listener_attached))
                        }
                        None => (None, None),
                    };
                    // The reaction surface has no per-voice volume or looping
                    // yet (deferred); a one-shot on the named bus is the whole
                    // contract. Default to the SFX bus when none is named.
                    let sound = ghost_links::LocalSound::from(postretro_audio::SoundRequest {
                        bus: bus.unwrap_or_else(|| "sfx".to_string()),
                        sound,
                        looping: false,
                        anchor,
                    });
                    // A sound at a ghost member echoes on the Ghost bus, judged
                    // before it plays and started only if it is admitted. An
                    // unanchored sound plans nothing.
                    let ghost_voices = self.plan_ghost_voices_for(&sound);
                    if let Some(audio) = self
                        .session
                        .as_mut()
                        .and_then(|session| session.audio.as_mut())
                    {
                        if let Some(listener_attached) = listener_attached {
                            audio.set_listener_attached(listener_attached);
                        }
                        // `play` warns-and-drops on an unknown bus or sound, so an
                        // unregistered sound name never panics. The script names
                        // its sound's bus, so that voice plays through
                        // `play_script`, which refuses the engine-only Ghost bus;
                        // the ghost voices beside it are the engine's own.
                        ghost_voices.play_beside([sound], |request, ghost| {
                            let played = if ghost {
                                audio.play(request)
                            } else {
                                audio.play_script(request)
                            };
                            played.is_some()
                        });
                    }
                    // Audio init failed ⇒ silent (the game runs without sound).
                }
                SystemReactionCommand::Rumble {
                    strong,
                    weak,
                    duration_ms,
                    ..
                } => {
                    if let Some(gp) = self
                        .session
                        .as_mut()
                        .and_then(|session| session.gamepad_system.as_mut())
                    {
                        gp.rumble(strong, weak, duration_ms);
                    }
                    // No gamepad subsystem ⇒ nothing to vibrate.
                }
                SystemReactionCommand::FlashScreen {
                    color, duration_ms, ..
                } => {
                    if let Some(session) = self.session.as_mut() {
                        session.scripting.flash_decay.start(color, duration_ms);
                    }
                }
                SystemReactionCommand::Vignette {
                    color,
                    strength,
                    duration_ms,
                    ..
                } => {
                    // Absent color ⇒ black: a pure strength-only edge-darken. The
                    // single `durationMs` splits into a short rise (so the vignette
                    // ramps in rather than snapping) and the remaining decay,
                    // matching the flash precedent of one author-facing duration.
                    let tint = color.unwrap_or([0.0, 0.0, 0.0]);
                    let rise_ms = duration_ms * VIGNETTE_RISE_FRACTION;
                    let decay_ms = duration_ms - rise_ms;
                    if let Some(session) = self.session.as_mut() {
                        session
                            .scripting
                            .vignette_decay
                            .start(tint, strength, rise_ms, decay_ms);
                    }
                }
                SystemReactionCommand::ScreenShake {
                    amplitude,
                    duration_ms,
                    frequency,
                    ..
                } => {
                    // Pass the optional frequency straight through: the driver
                    // applies its 18 Hz default when it is `None`.
                    if let Some(session) = self.session.as_mut() {
                        session
                            .scripting
                            .shake_decay
                            .start(amplitude, duration_ms, frequency);
                    }
                }
                SystemReactionCommand::PushTree {
                    tree,
                    on_commit,
                    commit_target,
                } => {
                    // Resolve the registered tree by name onto the modal stack.
                    // An unknown name warns and is a no-op (no panic). The carried
                    // `on_commit` rides the stack entry; the App fires it from the
                    // text-entry commit path, then pops the entry. The capture mode
                    // lives on the registered tree's envelope (read after the drain by
                    // `reconcile_ui_focus`), not on the command.
                    if tree == options::OPTIONS_MENU_TREE_NAME {
                        self.seed_options_menu_slots();
                    }
                    let pushed = self.session.as_mut().is_some_and(|session| {
                        let before = session.modal_stack.len();
                        session.modal_stack.push_named(&tree, on_commit);
                        session.modal_stack.len() > before
                    });
                    if pushed && let Some(slot) = commit_target {
                        self.open_text_entry_field(slot);
                    }
                }
                SystemReactionCommand::LoadLevel {
                    map,
                    dispatch_source,
                } => {
                    if self.refuse_client_level_verb("loadLevel", dispatch_source) {
                        continue;
                    }
                    if let Some(session) = self.session.as_mut() {
                        session.modal_stack.clear_pushed();
                    }
                    self.note_script_level_request();
                    self.enqueue_level_request(LevelRequest::Load(LevelSource::Catalog(map)));
                }
                SystemReactionCommand::RestartLevel { dispatch_source } => {
                    if self.refuse_client_level_verb("restartLevel", dispatch_source) {
                        continue;
                    }
                    if let Some(source) = self.active_level_source.clone() {
                        if let Some(session) = self.session.as_mut() {
                            session.modal_stack.clear_pushed();
                        }
                        self.note_script_level_request();
                        self.enqueue_level_request(LevelRequest::Load(source));
                    }
                }
                SystemReactionCommand::ReturnToFrontend {
                    dispatch_source,
                    origin,
                } => self.run_return_to_frontend_verb(dispatch_source, origin),
                SystemReactionCommand::LeaveSession {
                    dispatch_source, ..
                } => {
                    left_this_drain = self.run_leave_session_verb(dispatch_source);
                }
                SystemReactionCommand::EndSession {
                    dispatch_source,
                    origin,
                } => self.run_end_session_verb(dispatch_source, origin),
                SystemReactionCommand::HostSession {
                    dispatch_source,
                    origin,
                } => self.run_host_session_verb(dispatch_source, origin),
                SystemReactionCommand::JoinSession {
                    dispatch_source,
                    origin,
                } => self.run_join_session_verb(dispatch_source, origin),
                command @ (SystemReactionCommand::ContinueRun { .. }
                | SystemReactionCommand::NewRun { .. }
                | SystemReactionCommand::DeleteRun { .. }
                | SystemReactionCommand::SelectCharacter { .. }
                | SystemReactionCommand::CreateCharacter { .. }
                | SystemReactionCommand::DeleteCharacter { .. }
                | SystemReactionCommand::Checkpoint { .. }) => self.handle_save_verb(command),
                SystemReactionCommand::PopTree => {
                    if let Some(session) = self.session.as_mut() {
                        session.modal_stack.pop();
                    }
                }
                SystemReactionCommand::SetState {
                    slot,
                    value,
                    dispatch_source,
                    dispatch_values,
                } => {
                    // The no-sink path: a session's reactions write at dispatch
                    // through the installed sink, so a queued write only comes
                    // from a queue without one. It applies under the same rule.
                    if let Some(session) = self.session.as_ref() {
                        session
                            .scripting
                            .system_reaction_ir_bindings
                            .borrow()
                            .apply_set_state(
                                &script_ctx,
                                &slot,
                                &value,
                                &dispatch_source,
                                &dispatch_values,
                            );
                    }
                }
                SystemReactionCommand::SetSentiment { from, to, value } => {
                    // This explicit frame-end arm is deliberately separate from
                    // trigger_bindings' in-tick `setState` route. The overlay is
                    // live session state rather than a tick-context slot table,
                    // so every source (including trigger `on_fire`) becomes
                    // visible to AI on the next tick.
                    // Connected clients still evaluate presentation-side reactions.
                    // The helper validates their faction names, then its authority
                    // gate suppresses the local overlay write and v1 uplink.
                    if let Err(error) = scripting_systems::system_reactions::apply_set_sentiment(
                        &script_ctx,
                        &from,
                        &to,
                        value,
                    ) {
                        log::warn!(
                            "[Scripting] setSentiment from `{from}` to `{to}` failed: {error}; skipping"
                        );
                    }
                }
                SystemReactionCommand::SetGhostAudio(targets) => {
                    // Host consequence: applied at the next authoritative tick,
                    // dropped on a connected client (the host's fields replicate).
                    self.queue_ghost_audio(targets);
                }
                SystemReactionCommand::AdjustSentiment { from, to, delta } => {
                    if let Err(error) = scripting_systems::system_reactions::apply_adjust_sentiment(
                        &script_ctx,
                        &from,
                        &to,
                        delta,
                    ) {
                        log::warn!(
                            "[Scripting] adjustSentiment from `{from}` to `{to}` failed: {error}; skipping"
                        );
                    }
                }
                SystemReactionCommand::SetFriendlyFire { from, to, row } => {
                    // Same frame-end route and host-only gate as `setSentiment`.
                    if let Err(error) = scripting_systems::system_reactions::apply_set_friendly_fire(
                        &script_ctx,
                        &from,
                        &to,
                        &row,
                    ) {
                        log::warn!(
                            "[Scripting] setFriendlyFire from `{from}` to `{to}` failed: {error}; skipping"
                        );
                    }
                }
                SystemReactionCommand::CellWrite { scope, cell, value } => {
                    // Presentation-cell write at the game-logic stage (M13 G1b,
                    // Task 5): routes into the app-side `PresentationCellStore`,
                    // NEVER the slot table. A value of an unusable shape is skipped
                    // with a warn — never a panic, never a store write.
                    match scripting_systems::presentation_cells::json_to_cell_value(&value) {
                        Some(cell_value) => {
                            if let Some(session) = self.session.as_mut() {
                                session.presentation_cells.write(scope, cell, cell_value);
                            }
                        }
                        None => log::warn!(
                            "[Scripting] cellWrite to `{scope}.{cell}` carried an unusable value; skipped"
                        ),
                    }
                }
                // Text-entry keystrokes, and a reaction's text edit on a queue
                // with no state sink. Same write and warnings as the sink.
                SystemReactionCommand::AppendText { slot, text } => {
                    scripting_systems::system_reactions::apply_text_edit_command(
                        &script_ctx,
                        &slot,
                        &postretro_entities::TextEditCommand::Append(text),
                    );
                }
                SystemReactionCommand::BackspaceText { slot } => {
                    scripting_systems::system_reactions::apply_text_edit_command(
                        &script_ctx,
                        &slot,
                        &postretro_entities::TextEditCommand::Backspace,
                    );
                }
                SystemReactionCommand::ClearText { slot } => {
                    scripting_systems::system_reactions::apply_text_edit_command(
                        &script_ctx,
                        &slot,
                        &postretro_entities::TextEditCommand::Clear,
                    );
                }
            }
        }
        // Slider steps land after this frame's queued writes.
        self.apply_pending_slider_steps(&script_ctx);
    }

    /// Net poll plus client apply (M15 Phase 1). Thin delegation to
    /// `crate::netcode`. Drives the endpoint's transport (`update`) once per
    /// frame, then, on the client, applies received host snapshots into the
    /// registry through the game-logic-owned `netcode::apply`. The mutable
    /// registry borrow is threaded in here, so `crate::netcode` never reaches
    /// into `App`. This is a no-op for single-player and for the host, which
    /// serializes post-loop instead.
    fn net_poll_and_apply(&mut self, frame_dt: f32) {
        self.observer_weapon_cues.clear();
        let dt = std::time::Duration::from_secs_f32(frame_dt);
        // `net_poll_and_apply` stays on `App` (it drives `net_endpoint`, now
        // session-owned). Clone the `ScriptCtx` handle up front so the
        // registry/data-registry/gravity reads borrow nothing of `self`; the
        // `session` re-borrow for `net_endpoint` happens after these owned/disjoint
        // captures. See: context/lib/boot_sequence.md §1.
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        // Capture the host's descriptor-spawn inputs before the `net_endpoint` borrow:
        // participation entry materializes each client's descriptor-backed remote
        // pawn (M15 Phase 3 Task 4), and these reads alias the session script context /
        // `self.nav_graph` / `self.host_spawn_points`, which the endpoint borrow would
        // otherwise lock out. Cheap on the non-accept path (descriptors clone is the
        // only cost, paid once per frame on the host).
        // Both host participation entry and client apply need the shared descriptor
        // table: the host materializes each client's descriptor-backed pawn
        // (Task 4), and the client materializes its LOCAL pawn's descriptor-backed
        // `PlayerMovementComponent` from the wire `entity_class` (Task 7). Both peers
        // load the same content, so the same descriptor table serves both roles — clone
        // it for either networked role before the `net_endpoint` borrow.
        let is_networked = matches!(
            self.session
                .as_ref()
                .and_then(|session| session.net_endpoint.as_ref()),
            Some(netcode::NetEndpoint::Host { .. } | netcode::NetEndpoint::Client { .. })
        );
        let (net_descriptors, net_default_weapon_placement) = if is_networked {
            let registry = script_ctx.data_registry.borrow();
            (
                registry.entities.clone(),
                registry.default_weapon_placement.clone(),
            )
        } else {
            (Vec::new(), None)
        };
        // Apply reliable lifecycle controls before draining Snapshot. A same-drain
        // hold for epoch N followed by the marker for N+1 must clear N's engine
        // state first; transport epoch filtering can then admit N+1 snapshots into
        // the clean replication state during this frame.
        let client_controls = {
            let endpoint = self
                .session
                .as_mut()
                .and_then(|session| session.net_endpoint.as_mut());
            match endpoint {
                Some(netcode::NetEndpoint::Client { client, .. }) => {
                    // `NetClient::update` reports the failure once, naming the host.
                    let _ = client.update(dt);
                    client.drain_control()
                }
                _ => Vec::new(),
            }
        };
        client_drain_control(self, client_controls);
        let host_agent_params = self.nav_graph.as_ref().map(|g| g.agent_params());
        let host_spawn_points = std::mem::take(&mut self.host_spawn_points);
        // M15 Phase 3 Task 5: the client reconcile replay threads collision and the
        // environment through `client_receive_and_apply`, which takes the level
        // gravity from the host's installed tuning, never this process's own. The
        // collision world and the environment volumes are read by-reference inside
        // the client arm (disjoint `self` fields from `self.session`).
        let environment_volumes = &self.environment_volumes;
        let collision_world = &self.collision_world;
        let spawn_poses = &mut self.spawn_poses;
        let seam_stage = &mut self.seam_stage;
        let arrival_world = crate::collision::moving::CombinedCollisionWorld::new(
            &self.collision_world,
            &self.kinematic_mover_colliders,
            &self.kinematic_mover_tick_states,
        );
        let published_level_identity = self.published_level_identity.as_deref();
        // `net_endpoint` and `mesh_clip_tables` are both session-owned but distinct
        // fields; bind the session once and reach each as a disjoint field borrow,
        // so the client arm's `mesh_clip_tables` read does not re-borrow the
        // session while the `net_endpoint` match holds it.
        let Some(session) = self.session.as_mut() else {
            self.host_spawn_points = host_spawn_points;
            return;
        };
        let hit_zone_store = &session.hit_zone_store;
        let mesh_clip_tables = &session.mesh_clip_tables;
        let mut seat_table = session.seat_table.as_mut();
        let presentation_templates = matches!(
            session.net_endpoint.as_ref(),
            Some(netcode::NetEndpoint::Client { .. })
        )
        .then(|| session.scripting.presentation_template_registry());
        let client_overlay_config = session
            .scripting
            .impact_policy_runtime
            .client_overlay_config();
        let presentation_anim_time = self.anim_time;
        let script_runtime = &session.scripting.script_runtime;
        let replication_identity = netcode::ReplicatedSlotIdentity::borrowed(
            script_runtime.committed_mod_identity().map(|(id, _)| id),
            script_runtime.store_identity(),
            script_runtime.committed_store_slots(),
        );
        let join_seed_identity = script_runtime.store_identity().cloned();
        let join_seed_membership = script_runtime.committed_store_slots().clone();
        match session.net_endpoint.as_mut() {
            None => {}
            Some(netcode::NetEndpoint::Host {
                server,
                allocator,
                replication,
                replicable,
                slot_pawns,
                command_queues,
                owners,
                weapon_owners,
                open_shots,
                pending_hit_declarations,
                weaponless_fire_logged,
                tick,
                last_emitted_snapshot_tick: _,
                host_pawn: _,
                descriptor_entities: _,
                loaded_movers: _,
                loaded_teleporters: _,
                loaded_ghost_links: _,
                demo_mover: _,
                state_slots,
                last_sent_tuning,
                join_seeds: join_seed_state,
                missing_identity_warned: _,
                client_pawn_presentation,
                projectile_presentations: _,
            }) => {
                // Drive the listen server (accept handshakes, drain the socket).
                // Snapshots are sent post-loop in `net_serialize_and_send`.
                match server.update(dt) {
                    // Drive this frame's ordered participation transitions through
                    // the game-logic-owned registry borrow.
                    Ok(poll) => {
                        use postretro_net::transport::HandshakeOutcome;
                        // Gate verdicts log diagnostics. Ordered lifecycle edges own
                        // participation state: entry registers/spawns, while either exit
                        // cleans up. Both paths mutate the registry, so take one
                        // game-logic-owned borrow when either has work.
                        if !poll.disconnects.is_empty()
                            || !poll.handshakes.is_empty()
                            || !poll.lifecycle.is_empty()
                            || !poll.join_seeds.is_empty()
                            || !poll.final_character_requests.is_empty()
                        {
                            let mut registry = script_ctx.registry.borrow_mut();
                            // A transport disconnect ends the short-lived client-id
                            // binding before the same poll's admission outcomes are
                            // considered. A closed admitted slot therefore cannot mint
                            // a durable seat from historical control traffic.
                            for client_id in &poll.disconnects {
                                join_seed_state.remove_client(*client_id);
                                let durable_pawn = seat_table
                                    .as_deref()
                                    .and_then(|seats| seats.pawn_for_client(*client_id));
                                let forgotten_net_id = netcode::host_handle_transport_disconnect(
                                    &mut registry,
                                    allocator,
                                    replicable,
                                    replication,
                                    state_slots,
                                    slot_pawns,
                                    command_queues,
                                    owners,
                                    weapon_owners,
                                    open_shots,
                                    pending_hit_declarations,
                                    weaponless_fire_logged,
                                    last_sent_tuning,
                                    seat_table.as_deref_mut(),
                                    *client_id,
                                    durable_pawn,
                                    &script_ctx.data_registry.borrow().life_state_names,
                                );
                                // Mirror the client's per-despawn buffer forget: drop
                                // the disconnected pawn's delayed presentation samples
                                // so they do not leak across the session (a per-level
                                // sample leak otherwise).
                                if let Some(net_id) = forgotten_net_id {
                                    client_pawn_presentation.forget(net_id);
                                }
                                if let Some(seats) = seat_table.as_deref_mut() {
                                    seats.hold_disconnected_client(&mut registry, *client_id);
                                }
                            }
                            for outcome in &poll.handshakes {
                                match outcome {
                                    HandshakeOutcome::Admitted { client_id } => {
                                        if server.is_closed(*client_id) {
                                            continue;
                                        }
                                        let claim = server.connect_claim(*client_id).cloned();
                                        let Some(seats) = seat_table.as_deref_mut() else {
                                            log::warn!(
                                                "[Net] admitted client {client_id} has no host seat table"
                                            );
                                            continue;
                                        };
                                        let Some(admission) =
                                            seats.admit_or_reclaim(*client_id, claim, false)
                                        else {
                                            log::warn!(
                                                "[Net] admitted client {client_id} could not receive a seat: namespace exhausted"
                                            );
                                            continue;
                                        };
                                        netcode::clear_released_seat_slot_values(
                                            &mut script_ctx.slot_table.borrow_mut(),
                                            admission.released_seats,
                                        );
                                        if admission.keeps_live_state {
                                            join_seed_state.mark_reclaimed(*client_id);
                                        }
                                        // Admission names the installed level to
                                        // the seat: the transport's handshake
                                        // sent its Relevel, so the hint follows.
                                        if let Some(level_identity) = published_level_identity
                                            && let Some(placements) =
                                                crate::spawn_pose::SpawnPlacements::of_level(
                                                    &host_spawn_points,
                                                    &net_descriptors,
                                                    host_agent_params,
                                                )
                                        {
                                            let placements =
                                                placements.with_arrival_world(arrival_world);
                                            spawn_poses.resolve_and_hint(
                                                &crate::spawn_pose::NamedLevel {
                                                    placements: &placements,
                                                    level_identity,
                                                    script_ctx: &script_ctx,
                                                },
                                                server,
                                                seats,
                                                &registry,
                                                admission.seat,
                                                *client_id,
                                            );
                                        }
                                        log::info!(
                                            "[Net] client {client_id} admitted; awaiting content parity and both reveals"
                                        );
                                    }
                                    HandshakeOutcome::Rejected { client_id, cause } => {
                                        log::warn!("[Net] client {client_id} rejected: {cause:?}");
                                    }
                                    HandshakeOutcome::ParityHeld { client_id, cause } => {
                                        if cause.is_revealed_hold() {
                                            log::info!(
                                                "[Net] client {client_id} held until both peers reveal the level: {cause:?}"
                                            );
                                        } else {
                                            log::info!(
                                                "[Net] client {client_id} held for content parity: {cause:?}"
                                            );
                                        }
                                    }
                                }
                            }
                            for (client_id, arrival) in
                                join_seed_state.route_poll(&poll, |id| server.is_participating(id))
                            {
                                match arrival {
                                    netcode::JoinSeedArrival::Buffered => {}
                                    netcode::JoinSeedArrival::Apply(seed) => {
                                        let Some(seat) = seat_table
                                            .as_deref()
                                            .and_then(|seats| seats.seat_for_client(client_id))
                                        else {
                                            log::warn!(
                                                "[Net] join seed for participating client {client_id} has no admitted seat; dropping it"
                                            );
                                            continue;
                                        };
                                        apply_host_join_seed(
                                            &script_ctx,
                                            &mut registry,
                                            join_seed_identity.as_ref(),
                                            &join_seed_membership,
                                            seat,
                                            seed.slots,
                                        );
                                        crate::session::store_saves::apply_host_join_loadout(
                                            &script_ctx,
                                            &registry,
                                            seat_table.as_deref_mut(),
                                            &host_spawn_points,
                                            seat,
                                            seed.loadout,
                                        );
                                    }
                                    netcode::JoinSeedArrival::DroppedConsumed => log::warn!(
                                        "[Net] dropping post-consumption join seed from client {client_id}"
                                    ),
                                    netcode::JoinSeedArrival::DroppedReclaimed => log::info!(
                                        "[Net] dropping join seed from client {client_id}; reclaimed seat keeps live per-owner values"
                                    ),
                                }
                            }
                            // Preserve edge order. One poll can contain entry followed
                            // by demotion; batch-cleaning every exit before batch-spawning
                            // every entry would leave a pawn for a finally-admitted slot.
                            for event in &poll.lifecycle {
                                let forgotten_net_ids = netcode::host_handle_lifecycle(
                                    &mut registry,
                                    allocator,
                                    replicable,
                                    replication,
                                    state_slots,
                                    slot_pawns,
                                    command_queues,
                                    owners,
                                    weapon_owners,
                                    open_shots,
                                    pending_hit_declarations,
                                    weaponless_fire_logged,
                                    last_sent_tuning,
                                    seat_table.as_deref_mut(),
                                    std::slice::from_ref(event),
                                    &script_ctx.data_registry.borrow().life_state_names,
                                );
                                // Mirror the client's per-despawn buffer forget: drop
                                // each closed pawn's delayed presentation samples so
                                // they do not leak across the session (a per-level
                                // sample leak otherwise).
                                for net_id in forgotten_net_ids {
                                    client_pawn_presentation.forget(net_id);
                                }
                                match event {
                                    postretro_net::slots::SlotEvent::Closed {
                                        client_id, ..
                                    } => {
                                        join_seed_state.remove_client(*client_id);
                                    }
                                    postretro_net::slots::SlotEvent::Demoted {
                                        client_id, ..
                                    } => {
                                        // A seat whose spawn consumed its
                                        // single-use pose is hinted its next
                                        // spawn now, before any re-promotion.
                                        if let Some(seats) = seat_table.as_deref_mut()
                                            && let Some(seat) = seats.seat_for_client(*client_id)
                                            && let Some(level_identity) = published_level_identity
                                            && let Some(placements) =
                                                crate::spawn_pose::SpawnPlacements::of_level(
                                                    &host_spawn_points,
                                                    &net_descriptors,
                                                    host_agent_params,
                                                )
                                        {
                                            spawn_poses.demoted(
                                                &crate::spawn_pose::NamedLevel {
                                                    placements: &placements,
                                                    level_identity,
                                                    script_ctx: &script_ctx,
                                                },
                                                server,
                                                seats,
                                                &registry,
                                                seat,
                                                *client_id,
                                            );
                                        }
                                    }
                                    postretro_net::slots::SlotEvent::Participating { .. } => {}
                                }
                                let postretro_net::slots::SlotEvent::Participating { client_id } =
                                    event
                                else {
                                    continue;
                                };
                                // A poll can contain a complete promote-then-demote
                                // history. Do not materialize a historical entry for
                                // a slot whose final participation predicate is false.
                                if !server.is_current_participation_entry(event) {
                                    continue;
                                }
                                let Some(seat) = seat_table
                                    .as_deref()
                                    .and_then(|seats| seats.seat_for_client(*client_id))
                                else {
                                    log::warn!(
                                        "[Net] participating client {client_id} has no admitted seat; closing inconsistent slot"
                                    );
                                    let _ = server.close_relay_connection(
                                        *client_id,
                                        postretro_net::slots::CloseCause::Disconnect,
                                    );
                                    continue;
                                };
                                match join_seed_state.on_participating(*client_id) {
                                    netcode::ParticipationSeed::None => {}
                                    netcode::ParticipationSeed::Apply(seed) => {
                                        apply_host_join_seed(
                                            &script_ctx,
                                            &mut registry,
                                            join_seed_identity.as_ref(),
                                            &join_seed_membership,
                                            seat,
                                            seed.slots,
                                        );
                                        crate::session::store_saves::apply_host_join_loadout(
                                            &script_ctx,
                                            &registry,
                                            seat_table.as_deref_mut(),
                                            &host_spawn_points,
                                            seat,
                                            seed.loadout,
                                        );
                                    }
                                    netcode::ParticipationSeed::DroppedReclaimed => log::info!(
                                        "[Net] dropping join seed from client {client_id}; reclaimed seat keeps live per-owner values"
                                    ),
                                }
                                let placements = crate::spawn_pose::SpawnPlacements::of_level(
                                    &host_spawn_points,
                                    &net_descriptors,
                                    host_agent_params,
                                )
                                .map(|placements| placements.with_arrival_world(arrival_world));
                                let mut promotion = None;
                                let pawn = match placements.as_ref() {
                                    None => {
                                        netcode::host_handle_accept(
                                            &mut registry,
                                            allocator,
                                            replicable,
                                            slot_pawns,
                                            *client_id,
                                        );
                                        slot_pawns.pawn_for(*client_id)
                                    }
                                    // Promotion spawns at the seat's recorded
                                    // pose, the one its hint named.
                                    Some(placements) => {
                                        let Some(promoted) =
                                            seat_table.as_deref_mut().and_then(|seats| {
                                                let promoted = spawn_poses.resolve_for_promotion(
                                                    seat, seats, &registry, placements,
                                                );
                                                crate::respawn_placements::publish(
                                                    &script_ctx,
                                                    &host_spawn_points,
                                                    &net_descriptors,
                                                    Some(seats),
                                                    None,
                                                );
                                                promoted
                                            })
                                        else {
                                            log::warn!(
                                                "[Net] participating client {client_id} could not receive a player_spawn placement; closing inconsistent slot"
                                            );
                                            let _ = server.close_relay_connection(
                                                *client_id,
                                                postretro_net::slots::CloseCause::Disconnect,
                                            );
                                            continue;
                                        };
                                        let carried_loadout = seat_table
                                            .as_deref()
                                            .and_then(|seats| seats.carried_state(seat))
                                            .cloned();
                                        let pawn = promoted
                                            .spawn
                                            .spawn_placement(
                                                &host_spawn_points,
                                                &net_descriptors,
                                                host_agent_params,
                                            )
                                            .and_then(|placement| {
                                                netcode::host_handle_accept_descriptor_at_placement(
                                                    &mut registry,
                                                    allocator,
                                                    replicable,
                                                    slot_pawns,
                                                    command_queues,
                                                    owners,
                                                    weapon_owners,
                                                    open_shots,
                                                    pending_hit_declarations,
                                                    weaponless_fire_logged,
                                                    *client_id,
                                                    std::slice::from_ref(placement.as_ref()),
                                                    0,
                                                    &net_descriptors,
                                                    host_agent_params,
                                                    carried_loadout.as_ref(),
                                                )
                                            });
                                        promotion = Some(promoted);
                                        pawn
                                    }
                                };
                                let Some(pawn) = pawn else {
                                    log::warn!(
                                        "[Net] participating client {client_id} could not materialize a pawn; closing inconsistent slot"
                                    );
                                    let _ = server.close_relay_connection(
                                        *client_id,
                                        postretro_net::slots::CloseCause::Disconnect,
                                    );
                                    continue;
                                };
                                // A seam arrival's motion, and every spawn's
                                // latch, before any trigger tick sees the pawn.
                                if let Some(crate::spawn_pose::PromotionSpawn {
                                    spawn:
                                        crate::spawn_pose::ResolvedSpawn::Unbacked(
                                            crate::spawn_pose::UnbackedSpawn {
                                                arrival: Some(arrival),
                                                ..
                                            },
                                        ),
                                    ..
                                }) = promotion.as_ref()
                                {
                                    match crate::seam_crossing::apply_spawn_arrival(
                                        &mut registry,
                                        &arrival_world,
                                        pawn,
                                        arrival,
                                    ) {
                                        Ok(_) => seam_stage.queue_arrival(arrival.seam_index, pawn),
                                        Err(fallback) => crate::seam_crossing::warn_fallback(
                                            &arrival.seam,
                                            fallback,
                                            &format!("seat {}", seat.0),
                                        ),
                                    }
                                }
                                seam_stage.latch_spawned_in(&registry, pawn);
                                replication.register_client(*client_id);
                                state_slots.register_client(*client_id);
                                if let Some(seats) = seat_table.as_deref_mut() {
                                    seats.bind_pawn(&mut registry, seat, pawn);
                                    if let Some(promotion) = promotion.as_ref() {
                                        let level = placements
                                            .as_ref()
                                            .zip(published_level_identity)
                                            .map(|(placements, level_identity)| {
                                                crate::spawn_pose::NamedLevel {
                                                    placements,
                                                    level_identity,
                                                    script_ctx: &script_ctx,
                                                }
                                            });
                                        spawn_poses.finish_promotion(
                                            promotion,
                                            level.as_ref(),
                                            server,
                                            seat,
                                            *client_id,
                                        );
                                    }
                                }
                                resolve_accepted_host_pawn_presentation(
                                    &mut registry,
                                    mesh_clip_tables,
                                    hit_zone_store,
                                    pawn,
                                );
                                // The materialization send reads the level
                                // gravity live, so a pawn gained after a
                                // mid-level `setGravity` predicts with it.
                                let payload = netcode::tuning_payload_for_pawn(
                                    &registry,
                                    pawn,
                                    &net_descriptors,
                                    net_default_weapon_placement.as_ref(),
                                    &netcode::host_environment_tuning(&script_ctx),
                                    &script_ctx.data_registry.borrow().life_state_names,
                                    script_ctx.data_registry.borrow().life_state_table_revision,
                                );
                                netcode::host_send_tuning_if_changed(
                                    server,
                                    last_sent_tuning,
                                    *client_id,
                                    payload,
                                );
                            }
                            if let Some(seats) = seat_table.as_deref_mut() {
                                answer_final_character_requests(
                                    &script_ctx,
                                    server,
                                    join_seed_state,
                                    seats,
                                    &registry,
                                    join_seed_identity.as_ref(),
                                    &join_seed_membership,
                                    &poll.final_character_requests,
                                );
                            }
                        }
                        if let Some(seats) = seat_table {
                            netcode::clear_released_seat_slot_values(
                                &mut script_ctx.slot_table.borrow_mut(),
                                netcode::finish_host_poll(server, seats),
                            );
                        }
                    }
                    Err(err) => {
                        log::error!("[Net] host update failed: {err}");
                        if let Some(seats) = seat_table {
                            // A persistently failing socket must not freeze
                            // session-clock hold expiry or its roster update.
                            netcode::clear_released_seat_slot_values(
                                &mut script_ctx.slot_table.borrow_mut(),
                                netcode::finish_host_poll(server, seats),
                            );
                        }
                    }
                }
                // Changed tuning for already-pawned slots is resent in
                // `net_serialize_and_send`, just before the snapshot send.
                // Drain each participating client's reliable Channel::Input: apply
                // replication acks and baseline-refresh requests into the tracker,
                // retain switch declarations in the switch lane, and echo
                // time-sync probes with the current server tick. The echo
                // microseconds are telemetry only, derived from the monotonic tick.
                let server_tick = *tick;
                let server_now_us = u64::from(server_tick) * netcode::SERVER_TICK_MICROS;
                let participating_clients = server.participating_clients();
                for client_id in participating_clients {
                    netcode::host_handle_client_messages(
                        server,
                        replication,
                        state_slots,
                        command_queues,
                        owners,
                        pending_hit_declarations,
                        open_shots,
                        client_id,
                        server_tick,
                        server_now_us,
                    );
                }
            }
            Some(netcode::NetEndpoint::Client {
                client,
                replication,
                time_sync,
                prediction,
                state_slots,
                tuning,
                life_state_tables,
                tuning_generation,
                applied_movement_tuning_generation,
                session_status,
                pending_switch_declarations,
                ..
            }) => {
                // Drive the 5 Hz time-sync send loop + echo ingest. The client's
                // local sim tick is the engine frame counter; the estimator reads
                // its own monotonic clock for send/receive microseconds.
                let client_tick = script_ctx.frame.get() as u32;
                let shot_facts = netcode::client_drive_time_sync(client, time_sync, client_tick);
                let presentation_messages = client.drain_presentation();
                // Decode + apply every snapshot received this frame through the
                // Phase 2 client state machine, arm prediction off any `local_player`
                // baseline, apply replicated state-slot records through the store-write
                // path, send the resulting acks + baseline-refresh requests, and advance
                // the pending-repair 5 Hz cadence. The registry and slot table are
                // disjoint RefCells; both borrows coexist for the duration of the apply.
                let mut registry = script_ctx.registry.borrow_mut();
                // Connected clients skip authoritative `simulate_tick`, whose
                // fixed-tick queue boundary normally advances transient impact
                // lights. Advance their predicted/observed presentation effects
                // once per rendered frame before this frame can spawn new ones.
                sim::advance_client_presentation_effects(&mut registry, frame_dt);
                let mut slot_table = script_ctx.slot_table.borrow_mut();
                // Switch outcomes settle before activation outcomes, as the host
                // applies a released switch before that tick's simulation. The
                // Control drain above already ran, so a Holding in this frame
                // cleared the chain these resolve against.
                for resolution in
                    netcode::client_resolve_switch_outcomes(time_sync, pending_switch_declarations)
                {
                    client_weapon::settle_switch_resolution(
                        &mut registry,
                        &mut session.gameplay_input_latch,
                        resolution,
                    );
                }
                // The host's answers to this owner's selection presses: once it
                // has processed the newest, the owner takes the host's mode.
                time_sync.attack_mode_selections.resolve(&mut registry);
                for outcome in time_sync.drain_activation_outcomes() {
                    if let Some(effect) = self.client_weapon.records.outcome(&mut registry, outcome)
                    {
                        if effect.terminal {
                            session
                                .gameplay_input_latch
                                .activation
                                .terminal(effect.token);
                        }
                        if let Some(recovery) = effect.recovery_ms
                            && let Ok(postretro_entities::ComponentValue::Weapon(component)) =
                                registry.get_component_value_mut(
                                    effect.weapon,
                                    postretro_entities::ComponentKind::Weapon,
                                )
                        {
                            self.client_predicted_shots.reconcile_cooldown(
                                effect.weapon,
                                component,
                                recovery,
                            );
                        }
                        if effect.rejected {
                            self.client_weapon.retract_rejected_activation(
                                &mut registry,
                                &mut self.client_predicted_shots,
                                effect.token,
                                effect.weapon,
                            );
                        }
                    }
                }
                for fact in shot_facts {
                    match fact {
                        netcode::ClientShotFact::Verdict(verdict) => {
                            let _ = self.client_predicted_shots.apply_verdict(
                                &mut registry,
                                netcode::wire_convert::shot_id_from_wire(verdict.shot_id),
                                verdict.accept,
                                verdict.hit_accepted,
                            );
                        }
                        netcode::ClientShotFact::HitRefused(shot_id) => {
                            let _ = self.client_predicted_shots.refuse_hit(shot_id);
                        }
                    }
                }
                // The eye this frame would draw before the snapshot lands, so a
                // glide the apply drops under it hands off instead of stepping.
                let eye_before = local_eye::frame_presented_eye(&self.frame_timing, &registry);
                let apply_outcome = {
                    let combined_collision = collision::moving::CombinedCollisionWorld::new(
                        collision_world,
                        &self.kinematic_mover_colliders,
                        &self.kinematic_mover_tick_states,
                    );
                    let mut presentation_bindings =
                        scripting_systems::presentation_bindings::PresentationBindingsMut {
                            lights: &mut session.light_bridge,
                            fog: &mut session.fog_volume_bridge,
                            emissive: &mut session.emissive_volume_bridge,
                            emitters: &mut session.emitter_bridge,
                            map_entities: self
                                .level
                                .as_ref()
                                .map_or(&[], |level| level.map_entities.as_slice()),
                        };
                    netcode::client_receive_and_apply(
                        &mut registry,
                        &mut slot_table,
                        &script_ctx.data_registry.borrow().factions,
                        script_ctx.faction_sentiment.as_ref(),
                        script_ctx.friendly_fire.as_ref(),
                        &script_ctx.data_registry.borrow().defense,
                        &replication_identity,
                        client,
                        replication,
                        state_slots,
                        prediction,
                        &net_descriptors,
                        hit_zone_store,
                        mesh_clip_tables,
                        host_agent_params,
                        &combined_collision,
                        environment_volumes,
                        crate::frame_timing::TICK_DURATION.as_secs_f32(),
                        dt,
                        tuning
                            .as_deref()
                            .and_then(|payload| payload.movement.as_ref()),
                        tuning.as_deref(),
                        *applied_movement_tuning_generation != *tuning_generation,
                        &mut presentation_bindings,
                        script_ctx.presentation_script_time.get(),
                        time_sync.rtt_micros(),
                        life_state_tables,
                    )
                };
                crate::runtime_teleporters::apply_local_adoptions(
                    &mut self.camera,
                    &mut self.frame_timing,
                    &mut self.mover_yaw_carry_ground,
                    &mut self.pending_teleport_sounds,
                    &self.collision_world.teleporters,
                    &registry,
                    prediction.presentation_offset(),
                    &apply_outcome.local_teleport_adoptions,
                    apply_outcome.local_first_record_hold,
                );
                sound_events::observed_arrival_sounds(
                    &self.collision_world.teleporters,
                    &apply_outcome.observed_teleports,
                    &mut self.pending_teleport_sounds,
                );
                // This owner projection can arrive on a zero-tick frame. Death
                // clears charge feedback/input immediately, without changing
                // the local health simulation or previously produced flights.
                self.client_weapon.apply_owner_liveness(
                    &mut registry,
                    &slot_table,
                    &mut session.gameplay_input_latch.activation,
                );
                // Cues present when the render tick reaches their host tick;
                // `release_observer_weapon_cues` materializes them after remote
                // sampling, so each anchor resolves on its presentation frame.
                replication.hold_observer_weapon_cues(time_sync.drain_weapon_cues());
                let (presentation_commands, presentation_messages) =
                    netcode::presentation_commands::split_presentation_commands(
                        presentation_messages,
                    );
                netcode::presentation_commands::ingest_presentation_commands(
                    presentation_commands,
                    &script_ctx.system_commands,
                );
                netcode::ingest_client_presentation_messages(
                    &mut registry,
                    presentation_messages,
                    &net_descriptors,
                    presentation_templates
                        .expect("client presentation ingest has a borrowed template registry"),
                    &mut session.client_overlay_facts,
                    replication,
                    &mut session.presentation_pool,
                    client_overlay_config.as_ref(),
                    hit_zone_store,
                    host_agent_params,
                    presentation_anim_time,
                    script_ctx.presentation_script_time.get(),
                    time_sync.rtt_micros(),
                );
                if apply_outcome.replicated_state_changed
                    && let Some(local_seat) = session_status.local_seat()
                {
                    // State replication publishes only this client's scalar
                    // owner-private projection. Keep the local seat cache in
                    // sync so persistence reads the same seat-addressed source
                    // as an authoritative host without learning other seats.
                    sync_client_per_owner_projection(&mut slot_table, local_seat);
                }
                self.client_assist.consume_receive(
                    apply_outcome
                        .armed_local_pawn
                        .as_ref()
                        .map(|armed| armed.entity_id),
                    &apply_outcome.assist_progress_samples,
                    replication,
                );
                if apply_outcome.armed_local_pawn.is_some()
                    && tuning
                        .as_deref()
                        .and_then(|payload| payload.movement.as_ref())
                        .is_some()
                {
                    *applied_movement_tuning_generation = *tuning_generation;
                }
                apply_authoritative_mover_corrections(
                    &mut self.camera,
                    self.mover_yaw_carry_ground,
                    &mut self.kinematic_mover_tick_states,
                    &apply_outcome.mover_corrections,
                );
                let snapped = netcode::settle_mover_correction_snaps(
                    &mut registry,
                    &apply_outcome.mover_corrections,
                    &self.kinematic_mover_colliders,
                );
                let eye_after = local_eye::frame_presented_eye(&self.frame_timing, &registry);
                local_eye::hand_off_eye_across_apply(
                    &mut self.frame_timing,
                    prediction,
                    eye_before,
                    eye_after,
                    &snapped,
                );
                if let Some(cooldown) = apply_outcome.owner_private_weapon.cooldown {
                    let _ = reconcile_client_weapon_cooldown_from_slot_table(
                        &mut self.client_predicted_shots,
                        &mut registry,
                        &slot_table,
                        Some(cooldown.slot),
                    );
                }
                if apply_outcome.materialized_remote_entity_presentation {
                    // `mesh_clip_tables` is a disjoint field of the same `session`
                    // bound for the `net_endpoint` match above.
                    resolve_mesh_entity_bindings(
                        &mut registry,
                        &session.mesh_clip_tables,
                        hit_zone_store,
                    );
                }
                // The interpolation-buffer sampling that writes presented remote poses
                // runs in `net_sample_remote_interpolation`, AFTER the catch-up tick
                // loop's stage-0 `snapshot_transforms` — so its previous/current
                // remote-presentation write is the final word before render and is not
                // clobbered by the snapshot pass.
            }
        }
        if let Some(endpoint) = session.net_endpoint.as_mut() {
            endpoint.warn_once_if_mod_identity_missing();
        }
        // Restore the spawn-point cache taken before the endpoint borrow. The host
        // needs it on every future accept; `mem::take` only borrowed it for this call.
        self.host_spawn_points = host_spawn_points;
    }

    /// Derive the local pawn's reload edges and overheat cue from its
    /// replicated owner-private weapon slots, and queue the sounds its weapon
    /// names. A connected client runs no host weapon machine, so this is how
    /// it hears its own reloads and overheats, one round trip late
    /// (`audio.md` §4). Each value names the host wieldable slot it describes,
    /// so edges and sounds follow the weapon the host projects rather than a
    /// local switch the host has not yet performed.
    fn observe_client_weapon_edges(
        &mut self,
        client_sounds: &mut Vec<postretro_audio::SoundRequest>,
    ) {
        use postretro_entities::components::weapon::WeaponComponent;

        let Some(session) = self.session.as_ref() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        let registry = script_ctx.registry.borrow();
        let projection = netcode::client_weapon_projection(session.net_endpoint.as_ref());
        let held_at = |slot: usize| {
            let pawn = registry.local_player_movement_pawn()?;
            let inventory = registry.get_component::<Inventory>(pawn).ok()?;
            let weapon = inventory.wieldables.get(slot).copied().flatten()?;
            let component = registry.get_component::<WeaponComponent>(weapon).ok()?;
            Some((inventory, weapon, component))
        };
        let reading = sound_events::ReloadReading::from_projection(&projection, |slot| {
            let (inventory, weapon, component) = held_at(slot)?;
            let ammo_stats = component.effective().ammo?;
            Some(sound_events::ProjectedWeapon {
                weapon,
                wielded: inventory.active_slot == slot && inventory.switch_target.is_none(),
                style: ammo_stats.reload_style,
                capacity: ammo_stats.capacity,
            })
        });
        let reload_weapon = match reading {
            sound_events::ReloadReading::Sample(sample) => Some(sample.weapon),
            _ => None,
        };
        let overheat = sound_events::OverheatReading::from_projection(&projection, |slot| {
            let (inventory, weapon, component) = held_at(slot)?;
            component.heat?;
            Some(sound_events::ProjectedHeatWeapon {
                weapon,
                wielded: inventory.active_slot == slot,
            })
        });
        let overheat_weapon = match overheat {
            sound_events::OverheatReading::Sample(sample) => Some(sample.weapon),
            _ => None,
        };
        // Edges come only from a sample, which names its weapon.
        let mut cues = Vec::new();
        let reload_addresses = self.client_reload_edges.observe_reading(reading);
        if let Some(weapon) = reload_weapon {
            cues.extend(
                reload_addresses
                    .into_iter()
                    .map(|address| (weapon, address)),
            );
        }
        if self.client_overheat_edge.observe_reading(overheat)
            && let Some(weapon) = overheat_weapon
        {
            cues.push((weapon, "overheat"));
        }
        if cues.is_empty() {
            return;
        }
        let Some(pawn) = registry.local_player_movement_pawn() else {
            return;
        };
        let emitter = postretro_sim::emission::entity_emitter(&registry, pawn);
        let mut scene = sound_events::AnchorScene {
            registry: &registry,
            world: self.level.as_ref(),
            movers: &mut self.kinematic_mover_render,
        };
        for (weapon, address) in cues {
            let weapon_name = postretro_sim::emission::descriptor_name(&registry, weapon);
            if let Some(request) = sound_events::weapon_sound(
                &session.scripting.descriptor_sounds,
                address,
                weapon_name.as_deref(),
                &emitter,
                &mut scene,
            ) {
                client_sounds.push(request);
            }
        }
    }

    fn advance_client_predicted_projectiles(
        &mut self,
        frame_dt: f32,
        frame_anim_time: f64,
        pending_weapon_script_events: &mut Vec<postretro_sim::emission::WeaponEmission>,
    ) {
        let mut declarations = Vec::new();
        {
            let Some(session) = self.session.as_ref() else {
                return;
            };
            let data_registry = session.scripting.script_ctx.data_registry.borrow();
            let friendly_fire = session.scripting.script_ctx.friendly_fire.borrow();
            sim::advance_predicted(
                &session.scripting.script_ctx.registry,
                postretro_entities::LiveFriendlyFire::new(&data_registry.factions, &friendly_fire),
                // Predicted projectiles meet movers where this client's
                // movement prediction has them, never the presented pose.
                &collision::moving::CombinedCollisionWorld::new(
                    &self.collision_world,
                    &self.kinematic_mover_colliders,
                    &self.kinematic_mover_tick_states,
                ),
                &session.hit_zone_store,
                frame_anim_time,
                frame_dt,
                &mut |resolution| match resolution {
                    sim::PredictedProjectileResolution::Impact {
                        shot_id,
                        impact,
                        source_weapon,
                        source_action,
                        source_sounds,
                        visible,
                    } => {
                        // The client hears its own predicted projectile land.
                        if visible {
                            pending_weapon_script_events.push(
                                postretro_sim::emission::WeaponEmission {
                                    sounds: source_sounds,
                                    action: source_action,
                                    shot_id: Some(shot_id),
                                    address: "impact",
                                    emitter: postretro_sim::emission::Emitter::Contacts(vec![
                                        postretro_sim::emission::ImpactContact::new(
                                            impact.point,
                                            impact.normal,
                                            impact.target,
                                        ),
                                    ]),
                                    weapon: source_weapon,
                                },
                            );
                        }
                        declarations.push((shot_id, Some(impact), visible));
                    }
                    sim::PredictedProjectileResolution::Expired { shot_id } => {
                        declarations.push((shot_id, None, false));
                    }
                },
            );
        }

        for (shot_id, impact, visible) in declarations {
            let predicted_entity_hit = impact
                .as_ref()
                .is_some_and(|impact| impact.target.is_some());
            let sent_records = netcode::client_send_projectile_resolution_declaration(
                self.session
                    .as_mut()
                    .and_then(|session| session.net_endpoint.as_mut()),
                shot_id,
                impact.as_ref(),
            );
            if visible
                && predicted_entity_hit
                && sent_records.is_some_and(|record_count| record_count > 0)
            {
                self.client_predicted_shots.mark_hitmarker(shot_id);
            }
        }
    }

    /// Host Phase 2 replication step. Thin delegation to `crate::netcode`. Ingests
    /// the settled replicable set from the registry (immutable borrow) and, when
    /// this redraw completed a 30 Hz cadence tick, sends each accepted client a
    /// per-client delta snapshot over the snapshot channel. No-op for single-player
    /// and the client.
    fn net_serialize_and_send(
        &mut self,
        snapshot_due: bool,
        server_script_time: f64,
    ) -> Vec<postretro_entities::EntityId> {
        let host_aim_pitch = self.camera.pitch;
        // Session-owned `ScriptCtx` cloned before the `net_endpoint` borrow (this
        // method stays on `App`). See: context/lib/boot_sequence.md §1.
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return Vec::new();
        };
        let Some(session) = self.session.as_mut() else {
            return Vec::new();
        };
        let script_runtime = &session.scripting.script_runtime;
        let replication_identity = netcode::ReplicatedSlotIdentity::borrowed(
            script_runtime.committed_mod_identity().map(|(id, _)| id),
            script_runtime.store_identity(),
            script_runtime.committed_store_slots(),
        );
        let mesh_clip_tables = &session.mesh_clip_tables;
        let hit_zone_store = &session.hit_zone_store;
        // The host timeline clients land `levelLoad` tails on: the fixed ticks
        // this host's scheduler counted this level, clamped as its own are.
        // Serialization runs after this frame's fixed ticks and landing drain,
        // so the stamp is the level tick as this snapshot was assembled: every
        // host tail due by it has already landed here.
        let level_tick =
            u32::try_from(session.scripting.scheduler.level_tick()).unwrap_or(u32::MAX);
        let Some(netcode::NetEndpoint::Host {
            server,
            allocator,
            tick,
            last_emitted_snapshot_tick,
            replication,
            replicable,
            slot_pawns,
            command_queues,
            owners,
            weapon_owners,
            open_shots: _,
            pending_hit_declarations: _,
            weaponless_fire_logged: _,
            host_pawn,
            descriptor_entities: _,
            loaded_movers: _,
            loaded_teleporters: _,
            loaded_ghost_links: _,
            demo_mover,
            state_slots,
            last_sent_tuning,
            join_seeds: _,
            missing_identity_warned: _,
            client_pawn_presentation: _,
            projectile_presentations,
        }) = session.net_endpoint.as_mut()
        else {
            return Vec::new();
        };

        // Demo path only (POSTRETRO_NET_DEMO_MOVER=1): spawn-and-drive the
        // deterministic Phase 2 net-demo mover for this tick before snapshotting, so
        // its pose is in the replicable set when `host_replicate` ingests below. A
        // no-op on an ordinary host.
        {
            let mut registry = script_ctx.registry.borrow_mut();
            netcode::route_host_presentation_spawns(&mut registry, server);
            netcode::host_drive_demo_mover(&mut registry, demo_mover, allocator, replicable, *tick);
            if weapon_owners.has_attachment_changes() {
                let descriptors = script_ctx.data_registry.borrow();
                let changed_pawns = netcode::synchronize_weapon_owner_attachments(
                    &mut registry,
                    weapon_owners,
                    &descriptors.entities,
                    hit_zone_store,
                );
                crate::resolve_mesh_entity_bindings_for_entities(
                    &mut registry,
                    mesh_clip_tables,
                    hit_zone_store,
                    changed_pawns,
                );
            }
        }

        {
            // M15 Phase 3.5: borrow the slot table (immutable) alongside the registry so
            // `host_replicate` can collect this frame's replicated-state source values
            // and splice the per-client state records into the snapshot envelope. The
            // two RefCells are disjoint, so both borrows coexist. HUD slot publication
            // and crossing reactions have settled before this point. Owner-private
            // projections read the live components directly, so replication observes
            // this frame's settled authoritative state.
            let registry = script_ctx.registry.borrow();
            // Tuning changed by any of this frame's ticks (inventory, a host
            // `setGravity`) is queued ahead of the snapshot that first reflects
            // it, so a catch-up frame cannot deliver that snapshot a flush early.
            {
                let data_registry = script_ctx.data_registry.borrow();
                netcode::host_resend_changed_tuning(
                    server,
                    slot_pawns,
                    last_sent_tuning,
                    &registry,
                    &data_registry.entities,
                    data_registry.default_weapon_placement.as_ref(),
                    &netcode::host_environment_tuning(&script_ctx),
                    &data_registry.life_state_names,
                    data_registry.life_state_table_revision,
                );
            }
            let slot_table = script_ctx.slot_table.borrow();
            let faction_sentiment = script_ctx.faction_sentiment.borrow();
            let friendly_fire = script_ctx.friendly_fire.borrow();
            let data_registry = script_ctx.data_registry.borrow();
            let bindings = crate::scripting_systems::presentation_bindings::PresentationBindings {
                lights: &session.light_bridge,
                fog: &session.fog_volume_bridge,
                emissive: &session.emissive_volume_bridge,
                map_entities: self
                    .level
                    .as_ref()
                    .map_or(&[], |world| world.map_entities.as_slice()),
            };
            netcode::host_register_presentation_overrides(
                &registry,
                &mut script_ctx.presentation_overrides.borrow_mut(),
                &bindings,
                allocator,
                replicable,
                replication,
            );
            let sampled_weapons = netcode::host_replicate(
                &registry,
                &slot_table,
                &faction_sentiment,
                &friendly_fire,
                &data_registry.defense,
                self.ghost_bus.script_fields(),
                &replication_identity,
                server,
                allocator,
                replication,
                state_slots,
                replicable,
                owners,
                weapon_owners,
                command_queues,
                (*host_pawn).map(|pawn| (pawn, host_aim_pitch)),
                tick.wrapping_add(1),
                server_script_time,
                level_tick,
                snapshot_due,
                last_emitted_snapshot_tick,
                &script_ctx.presentation_overrides.borrow(),
                &session.assist_state,
            );
            // Ingesting the current presentation pose establishes which baseline
            // must eventually be acknowledged; it does not imply snapshot delivery.
            projectile_presentations.mark_current_poses_ingested();
            sampled_weapons
        }
    }

    /// Refresh each mover's presented pose for this frame's rider foot probes,
    /// then, on single-player and the host, probe every rider's feet from its
    /// presented pose. A connected client probes its riders in its own
    /// presentation pose pass; the host seat re-probes client pawns after it
    /// presents them.
    fn present_rider_feet(&mut self, alpha: f32, anim_time: f64) {
        let connected_client = self.is_connected_client();
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        self.presented_mover_poses
            .refresh(&self.kinematic_mover_tick_states, &registry, alpha);
        if connected_client {
            return;
        }
        sim::update_rider_foot_probes(
            &mut registry,
            &self.collision_world,
            &self.kinematic_mover_colliders,
            &self.presented_mover_poses,
            &session.hit_zone_store,
            anim_time,
            alpha,
        );
    }

    /// Advance connected-client mover correction glides by this frame's
    /// presented time. Runs once per frame, after the fixed ticks and before the
    /// first reader of a mover's presented pose. A no-op without glides, which
    /// single-player and the host never seed.
    fn advance_mover_correction_glides(&mut self, frame_dt: f32) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        netcode::advance_mover_correction_glides(&mut registry, frame_dt);
    }

    /// Client remote-interpolation sampling step (M15 Phase 2 Task 6). Thin delegation
    /// to `crate::netcode`. Samples each remote entity's interpolation buffer at the
    /// adaptive render target tick (jitter delay plus held-newest starvation
    /// feedback) and writes the presented pose through the
    /// registry's remote-presentation helper. That pose is already resolved at the
    /// correct server-time target, so the write is alpha-agnostic (previous ==
    /// current); the render-stage `interpolated_transform` blend reproduces it
    /// verbatim rather than re-blending it by the unrelated sim sub-tick alpha. A
    /// rider whose samples stand on one mover is placed through that mover's
    /// presented pose at the frame `alpha` before the write.
    ///
    /// Runs after the catch-up tick loop so the stage-0 `snapshot_transforms` cannot
    /// clobber the presented pose, and before the render stage reads entities.
    /// No-op for single-player and the host (no client interpolation buffers).
    fn net_sample_remote_interpolation(&mut self, frame_dt: f32, frame_anim_time: f64, alpha: f32) {
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        let presentation = {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            let Some(netcode::NetEndpoint::Client {
                replication,
                time_sync,
                interpolation_delay,
                ..
            }) = session.net_endpoint.as_mut()
            else {
                return;
            };
            let mut registry = script_ctx.registry.borrow_mut();
            let presentation = netcode::client_sample_interpolation(
                &mut registry,
                replication,
                time_sync,
                interpolation_delay,
                f64::from(frame_dt),
                frame_anim_time,
                alpha,
            );
            // An NPC's hand swap or equip queued with its snapshot tick draws
            // on the frame the render tick just sampled reaches it.
            netcode::client_present_due_npc_equipment(
                &mut registry,
                replication,
                &script_ctx.data_registry.borrow().entities,
                &session.hit_zone_store,
                &session.mesh_clip_tables,
            );
            presentation
        };
        self.remote_player_presentation = presentation;
    }

    /// Resolve client overlay anchors after remote interpolation and local pose
    /// selection have written the exact transforms and animation state rendered
    /// this frame. Fact ingestion remains in the earlier snapshot-apply seam.
    fn update_client_overlay_anchors(&mut self, script_ctx: &ScriptCtx, anim_time: f64) {
        let agent_params = self.nav_graph.as_ref().map(|graph| graph.agent_params());
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(netcode::NetEndpoint::Client {
            replication,
            time_sync,
            ..
        }) = session.net_endpoint.as_ref()
        else {
            return;
        };
        let config = session
            .scripting
            .impact_policy_runtime
            .client_overlay_config();
        let descriptors = script_ctx.data_registry.borrow();
        let registry = script_ctx.registry.borrow();
        netcode::update_client_overlay_anchors(
            &registry,
            &descriptors.entities,
            &mut session.client_overlay_facts,
            replication,
            &mut session.presentation_pool,
            config.as_ref(),
            &session.hit_zone_store,
            agent_params,
            anim_time,
            script_ctx.presentation_script_time.get(),
            time_sync.rtt_micros(),
        );
    }

    fn update_client_presentation_pose_inputs(
        &mut self,
        frame_anim_time: f64,
        render_camera_yaw: f32,
        alpha: f32,
    ) {
        if !self.is_connected_client() {
            return;
        }
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let replication = session
            .net_endpoint
            .as_ref()
            .and_then(|endpoint| match endpoint {
                netcode::NetEndpoint::Client { replication, .. } => Some(replication),
                netcode::NetEndpoint::Host { .. } => None,
            });
        let remote_network_ids = replication
            .map(|replication| replication.entity_network_ids())
            .unwrap_or_default();
        let remote_riders = replication.map_or(&[][..], |replication| replication.rebased_riders());
        let camera_aim = (self.camera.pitch, render_camera_yaw);
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        sim::update_presentation_pose_inputs(
            &mut registry,
            &self.collision_world,
            &self.kinematic_mover_colliders,
            &self.kinematic_mover_tick_states,
            &session.hit_zone_store,
            frame_anim_time,
            sim::PresentationPoseInputs {
                camera_aim,
                remote_player_aims: &HashMap::new(),
                remote_aim_pitches: &self.remote_player_presentation.aim_pitches,
                remote_heading_yaws: &self.remote_player_presentation.heading_yaws,
                remote_network_ids: &remote_network_ids,
                local_pawn_owns_direction: true,
                riders: sim::RiderFeet::Presented {
                    poses: &self.presented_mover_poses,
                    alpha,
                    remote_riders,
                },
            },
        );
    }

    /// Whether this process is a connected client (M15 Phase 3). The connected
    /// client predicts its own movement pawn instead of running the full local
    /// `sim::simulate_tick`; the host and single-player keep the full sim path.
    fn is_connected_client(&self) -> bool {
        matches!(
            self.session
                .as_ref()
                .and_then(|session| session.net_endpoint.as_ref()),
            Some(netcode::NetEndpoint::Client { .. })
        )
    }

    /// Whether this app drops a host-only level verb: true on a client role.
    /// Warns once per `(firing source, verb)` for the current role. The gate
    /// follows the session's client role, not live connection state.
    /// See: context/lib/scripting.md §10.4.
    fn refuse_client_level_verb(&mut self, verb: &'static str, dispatch_source: String) -> bool {
        if !self.is_connected_client() {
            return false;
        }
        if let Some(session) = self.session.as_mut()
            && session
                .scripting
                .refused_verb_warnings
                .insert((dispatch_source.clone(), verb))
        {
            log::warn!(
                "[Scripting] {verb} from `{dispatch_source}` ignored on a connected client: \
                 only the host changes level"
            );
        }
        true
    }

    /// Fix B — restore each connected-client pawn's authoritative `Transform` from the
    /// host presentation buffer before the fixed-tick loop, undoing the previous frame's
    /// delayed presentation write so movement and snapshot serialization read the true
    /// authoritative pose. Thin delegation to `netcode::host_presentation`; a no-op for
    /// single-player, the client, and a host with no connected-client pawns.
    fn host_restore_client_pawn_authoritative_poses(&mut self) {
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        let Some(netcode::NetEndpoint::Host {
            client_pawn_presentation,
            owners,
            allocator,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        let mut registry = script_ctx.registry.borrow_mut();
        netcode::host_restore_client_pawn_authoritative_poses(
            client_pawn_presentation,
            owners,
            allocator,
            &mut registry,
        );
    }

    /// Fix B — record each connected-client pawn's authoritative `Transform` for the
    /// current fixed tick into the host presentation buffer. Called after the tick's
    /// movement has written the authoritative pose and before the tick stamp advances,
    /// so the sample carries the correct end-of-tick pose. Thin delegation.
    fn host_record_client_pawn_poses(&mut self) {
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        let Some(netcode::NetEndpoint::Host {
            client_pawn_presentation,
            owners,
            allocator,
            tick,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        let current_tick = *tick;
        let registry = script_ctx.registry.borrow();
        netcode::host_record_client_pawn_poses(
            client_pawn_presentation,
            owners,
            allocator,
            &registry,
            &self.kinematic_mover_tick_states,
            current_tick,
        );
    }

    /// Fix B — sample each connected-client pawn's buffer at a delayed fractional target
    /// (`current_tick − 1 − delay + alpha`) and write the smoothed pose through the
    /// registry's presentation helper. Called once per render frame after snapshot
    /// serialization (which reads the authoritative pose) and before the render collectors
    /// read entities. `alpha` is the render sub-tick accumulator, so the presented pose
    /// varies smoothly per render frame rather than stepping once per 60 Hz tick. Thin
    /// delegation; a no-op for single-player and the client. The pawns' feet are then
    /// re-probed from that presented pose at `anim_time`, so contacts match the drawn body.
    fn host_present_client_pawns(&mut self, alpha: f32, anim_time: f64) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let Some(netcode::NetEndpoint::Host {
            client_pawn_presentation,
            owners,
            allocator,
            tick,
            ..
        }) = session.net_endpoint.as_ref()
        else {
            return;
        };
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        netcode::host_present_client_pawns(
            client_pawn_presentation,
            owners,
            allocator,
            &mut registry,
            *tick,
            alpha,
        );
        netcode::host_probe_presented_client_pawn_feet(
            owners,
            &mut registry,
            &self.collision_world,
            &self.kinematic_mover_colliders,
            &self.presented_mover_poses,
            &session.hit_zone_store,
            anim_time,
        );
    }

    /// Seed and advance each observed player projectile's emergence offset, after
    /// every avatar writer (`host_present_client_pawns`, the client's remote
    /// sampling and pose-input pass) and before ghost links and the draw
    /// collectors, so its launch point reads the shooter as drawn this frame.
    /// `update_client_overlay_anchors` reads the surface earlier; its anchors
    /// are damaged enemies, which never carry an offset.
    fn seed_emergence_offsets(&mut self, alpha: f32) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(endpoint) = session.net_endpoint.as_mut() else {
            return;
        };
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        netcode::seed_emergence_offsets(
            endpoint,
            &mut registry,
            alpha,
            projectile_emergence::drawn_launch_point,
        );
    }

    /// Host authoritative remote-pawn command resolution. Resolves one full command
    /// per OWNED remote pawn through the deterministic gap policy. Movement consumes
    /// only the movement subset; host FIRE/reload consumes the same resolved command
    /// later in the sim weapon stage.
    ///
    /// Weapon switches the resolution released apply here, before the tick's
    /// simulation, so each reaches the inventory ahead of the starts and presses
    /// the client stamped after it.
    fn host_resolve_remote_commands(&mut self, tick_dt: f32) -> Vec<netcode::ResolvedPawnCommand> {
        let mod_block_during_reload = self.switching.block_during_reload;
        let Some(session) = self.session.as_mut() else {
            return Vec::new();
        };
        let Some(netcode::NetEndpoint::Host {
            command_queues,
            owners,
            server,
            weapon_owners,
            ..
        }) = session.net_endpoint.as_mut()
        else {
            return Vec::new();
        };
        netcode::host_resolve_remote_commands_with_switches(
            &mut session.scripting.script_ctx.registry.borrow_mut(),
            server,
            owners,
            command_queues,
            weapon_owners,
            mod_block_during_reload,
            tick_dt,
        )
    }

    fn host_settle_switches(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(netcode::NetEndpoint::Host {
            command_queues,
            owners,
            server,
            weapon_owners,
            ..
        }) = session.net_endpoint.as_mut()
        else {
            return;
        };
        netcode::host_settle_switches(
            &mut session.scripting.script_ctx.registry.borrow_mut(),
            server,
            owners,
            command_queues,
            weapon_owners,
        );
        // After the tick's weapon stage applied this tick's selection presses.
        netcode::host_acknowledge_attack_mode_selections(
            &session.scripting.script_ctx.registry.borrow(),
            server,
            owners,
            command_queues,
        );
    }

    fn host_prepare_remote_pawn_commands(
        &mut self,
        resolved: &[netcode::ResolvedPawnCommand],
    ) -> Vec<sim::RemotePawnCommand> {
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return Vec::new();
        };
        let Some(netcode::NetEndpoint::Host {
            allocator,
            weaponless_fire_logged,
            command_queues,
            server,
            tick,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return Vec::new();
        };

        let mut registry = script_ctx.registry.borrow_mut();
        resolved
            .iter()
            .map(|resolved| {
                let fire_blocked =
                    host_activations::stamp_start_fire_gate(&registry, command_queues, resolved);
                host_activations::observe_lifecycle(
                    &mut registry,
                    allocator,
                    command_queues,
                    server,
                    resolved,
                    fire_blocked,
                    *tick,
                );
                let mut command = Self::prepare_remote_pawn_command(
                    allocator,
                    &registry,
                    weaponless_fire_logged,
                    *tick,
                    resolved,
                );
                host_activations::guard_initiation(
                    &mut registry,
                    allocator,
                    command_queues,
                    server,
                    &mut command,
                );
                command
            })
            .collect()
    }

    fn prepare_remote_pawn_command(
        allocator: &netcode::NetworkIdAllocator,
        registry: &postretro_entities::EntityRegistry,
        weaponless_fire_logged: &mut std::collections::HashSet<postretro_entities::EntityId>,
        fire_tick: u32,
        resolved: &netcode::ResolvedPawnCommand,
    ) -> sim::RemotePawnCommand {
        let firing_slot = usize::from(resolved.command.firing_slot);
        let weapon = registry
            .get_component::<postretro_entities::components::inventory::Inventory>(resolved.pawn)
            .ok()
            .and_then(|inventory| inventory.wieldables.get(firing_slot).copied().flatten());
        let wants_fire = resolved.command.fire_button.pressed
            || resolved.command.fire_button.active
            || resolved.command.secondary_button.pressed
            || resolved.command.secondary_button.active
            || resolved.command.activation.initiation.is_some();
        if weapon.is_none() && wants_fire && weaponless_fire_logged.insert(resolved.pawn) {
            log::warn!(
                "[Net] pawn {} declared unowned firing slot {}; rejecting remote fire",
                resolved.pawn,
                resolved.command.firing_slot,
            );
        }
        // The remote machine reads only this identity's pawn. It derives each
        // actual shot from the admitted initiation and authored ordinal.
        let shot_id = allocator
            .network_id_for_entity(resolved.pawn)
            .map(|network_id| {
                postretro_combat_model::ShotId::from_parts(
                    (network_id).0,
                    resolved.client_tick,
                    postretro_foundation::ActivationLane::Primary,
                    0,
                )
            });
        sim::RemotePawnCommand {
            reload_press_tick: resolved.reload_press_tick,
            equip: Default::default(),
            real_command: resolved.source == netcode::ResolutionSource::Real,
            rejected_activation: resolved.rejected_activation,
            pawn: resolved.pawn,
            owner_client_id: resolved.client_id,
            weapon,
            shot_id,
            fire_tick,
            client_tick: resolved.client_tick,
            aim_pitch: resolved.aim_pitch,
            start_aim: None,
            command: resolved.command.clone(),
        }
    }

    fn host_record_authorized_shots(
        &mut self,
        shots: &[postretro_combat_model::OpenAuthorizedShot],
    ) {
        let Some(netcode::NetEndpoint::Host { open_shots, .. }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        for shot in shots {
            open_shots.record(shot.shot.clone(), shot.owner_client_id);
        }
    }

    fn host_spawn_projectile_presentations(
        &mut self,
        registry: &std::rc::Rc<std::cell::RefCell<postretro_entities::EntityRegistry>>,
        remote_launches: &[sim::RemoteProjectilePresentationLaunch],
        local_projectile_spawns: &[postretro_entities::EntityId],
        enemy_projectile_spawns: &[sim::EnemyProjectilePresentationSpawn],
        trap_projectile_spawns: &[sim::EnemyProjectilePresentationSpawn],
    ) {
        let Some(netcode::NetEndpoint::Host {
            allocator,
            tick,
            replication,
            replicable,
            projectile_presentations,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        let mut registry = registry.borrow_mut();
        for launch in remote_launches {
            projectile_presentations.spawn_remote(
                &mut registry,
                allocator,
                replicable,
                replication,
                launch,
                tick.wrapping_add(1),
            );
        }
        for &projectile in local_projectile_spawns {
            projectile_presentations.mirror_local_gameplay_projectile(
                &mut registry,
                allocator,
                replicable,
                replication,
                projectile,
                *tick,
            );
        }
        projectile_presentations.mirror_enemy_gameplay_projectiles(
            &mut registry,
            allocator,
            replicable,
            replication,
            enemy_projectile_spawns,
            *tick,
        );
        // A trap's shot mirrors exactly as an enemy's, classed by its weapon.
        projectile_presentations.mirror_enemy_gameplay_projectiles(
            &mut registry,
            allocator,
            replicable,
            replication,
            trap_projectile_spawns,
            *tick,
        );
    }

    /// Advance the host's projectile presentations one fixed tick, then hold
    /// or release this tick's remote impacts by whether their flight reached
    /// the contact, so a client direct shot's burst, impact sound and named
    /// events present on its arrival frame.
    fn host_advance_projectile_presentations(
        &mut self,
        registry: &std::rc::Rc<std::cell::RefCell<postretro_entities::EntityRegistry>>,
        tick_dt: f32,
        remote_impacts: &mut Vec<postretro_sim::emission::WeaponEmission>,
    ) {
        let Some(netcode::NetEndpoint::Host {
            allocator,
            replication,
            replicable,
            open_shots,
            projectile_presentations,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        let mut registry = registry.borrow_mut();
        projectile_presentations.advance(
            &mut registry,
            allocator,
            replicable,
            replication,
            open_shots,
            tick_dt,
        );
        projectile_presentations.present_impacts_on_arrival(&mut registry, remote_impacts);
    }

    fn host_note_local_projectile_contacts(&mut self, contacts: &[sim::ProjectileContactEvent]) {
        let Some(netcode::NetEndpoint::Host {
            projectile_presentations,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        for contact in contacts {
            projectile_presentations.note_gameplay_contact(contact.projectile, contact.point);
        }
    }

    fn host_flush_pending_hit_declarations(
        &mut self,
        remote_impacts: &mut Vec<postretro_sim::emission::WeaponEmission>,
    ) -> bool {
        let tick_dt = self.frame_timing.tick_dt();
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return false;
        };
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        let scripting = &mut session.scripting;
        let overlay_config = scripting.impact_policy_runtime.client_overlay_config();
        let overlay_tracker = &mut session.host_overlay_fact_tracker;
        let Some(netcode::NetEndpoint::Host {
            server,
            allocator,
            replicable,
            descriptor_entities,
            tick,
            command_queues,
            owners,
            open_shots,
            pending_hit_declarations,
            projectile_presentations,
            ..
        }) = session.net_endpoint.as_mut()
        else {
            return false;
        };

        let mut registry = script_ctx.registry.borrow_mut();
        let ready = netcode::host_take_ready_hit_declarations(
            command_queues,
            open_shots,
            pending_hit_declarations,
            *tick,
        );
        if ready.is_empty() {
            return false;
        }
        let identities = crate::host_overlays::HostOverlayIdentities::new(
            allocator,
            replicable,
            descriptor_entities,
        );
        if overlay_config.is_some() {
            identities.register_before_remote_hits(
                &registry,
                &mut script_ctx.presentation_overrides.borrow_mut(),
            );
        }
        // Hits that waited on this tick's fire authorization are in-tick
        // producers of it: a status they apply counts on this tick.
        registry.set_status_applications_immediate(true);
        let data_registry = script_ctx.data_registry.borrow();
        let friendly_fire = script_ctx.friendly_fire.borrow();
        let ingested = netcode::host_ingest_ready_hit_declarations(
            server,
            &mut registry,
            postretro_entities::LiveFriendlyFire::new(&data_registry.factions, &friendly_fire),
            &self.collision_world,
            &identities.allocator(),
            owners,
            open_shots,
            ready,
            *tick,
            |registry| {
                scripting.evaluate_pending_in_tick_impacts_with_overlay_sink(
                    registry,
                    |registry, damage| {
                        if let Some(config) = overlay_config.as_ref() {
                            identities.record_damage(
                                registry,
                                damage,
                                &mut script_ctx.presentation_overrides.borrow_mut(),
                                overlay_tracker,
                                config,
                            );
                        }
                    },
                );
            },
            |registry, shot_id, point| {
                projectile_presentations.note_contact(registry, shot_id, point, tick_dt)
            },
            |impact| remote_impacts.push(impact),
        );
        registry.set_status_applications_immediate(false);
        ingested
    }

    /// Evaluate script impacts pending outside a fixed tick, in landing order:
    /// at tick start and at frame end (`scripting.md` §2, Impact-policy
    /// evaluation). A networked host streams overlay edges exactly as its
    /// in-tick hits do; a connected client discards them unevaluated.
    fn evaluate_pending_script_impacts(&mut self) {
        let connected_client = self.is_connected_client();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let script_ctx = session.scripting.script_ctx.clone();
        let scripting = &mut session.scripting;
        let Some(netcode::NetEndpoint::Host {
            allocator,
            replicable,
            descriptor_entities,
            ..
        }) = session.net_endpoint.as_mut()
        else {
            scripting.settle_frame_end_impacts(connected_client);
            return;
        };
        let overlay_config = scripting.impact_policy_runtime.client_overlay_config();
        let overlay_tracker = &mut session.host_overlay_fact_tracker;
        let identities = crate::host_overlays::HostOverlayIdentities::new(
            allocator,
            replicable,
            descriptor_entities,
        );
        let mut registry = script_ctx.registry.borrow_mut();
        scripting.evaluate_pending_in_tick_impacts_with_overlay_sink(
            &mut registry,
            |registry, damage| {
                if let Some(config) = overlay_config.as_ref() {
                    identities.record_damage(
                        registry,
                        damage,
                        &mut script_ctx.presentation_overrides.borrow_mut(),
                        overlay_tracker,
                        config,
                    );
                }
            },
        );
    }

    fn host_take_ready_hit_declarations(&mut self) -> Vec<netcode::PendingHitDeclaration> {
        let Some(netcode::NetEndpoint::Host {
            tick,
            command_queues,
            open_shots,
            pending_hit_declarations,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return Vec::new();
        };
        netcode::host_take_ready_hit_declarations(
            command_queues,
            open_shots,
            pending_hit_declarations,
            *tick,
        )
    }

    fn host_run_remote_hit_death_sweep(&mut self) -> (Vec<String>, Vec<String>) {
        let Some(session) = self.session.as_mut() else {
            return (Vec::new(), Vec::new());
        };
        let registry = session.scripting.script_ctx.registry.clone();
        let schedule = self
            .level
            .as_ref()
            .zip(self.npc_scheduler.as_mut())
            .map(|(level, scheduler)| postretro_sim::npc_tiers::ScheduleInput { level, scheduler });
        sim::run_death_sweep_with_progress(&registry, &mut session.progress_tracker, schedule)
    }

    /// Advance the listen host's authoritative fixed-simulation tick after one
    /// completed fixed tick. Snapshot stamps and time-sync echoes read this value, so
    /// mover replay deltas are measured in simulation ticks rather than render/network
    /// frames. `snapshot_due` retains cadence edges crossed earlier in the same
    /// catch-up redraw for the post-loop serializer.
    fn host_advance_fixed_sim_tick(&mut self, snapshot_due: &mut bool) {
        let Some(netcode::NetEndpoint::Host { tick, .. }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        netcode::complete_host_fixed_tick(tick, snapshot_due);
    }

    /// Register the listen host's OWN player pawn for outbound replication after a
    /// level install (M15 Phase 3, issue 3b). The host's boot pawn is spawned by
    /// level install's segment B via `spawn_from_player_starts` and marked the
    /// `local_player_pawn`; without registering it in the `ReplicableSet` it never
    /// reaches `produce_owned_snapshots`, so clients draw no host capsule.
    ///
    /// Thin delegation: reads `local_player_pawn` from the registry and hands it to
    /// `netcode::host_register_own_pawn`, which stamps a `NetworkId`, registers it for
    /// replication with NO owner mapping (never `local_player` on any recipient), and
    /// tracks it so a level reload unregisters the stale pawn. Single-player and the
    /// client are inert; a host map with no `player_spawn` clears any prior host-pawn
    /// replication and weapon ownership. The host pawn stays driven locally by
    /// `simulate_tick` — this only replicates its Transform + PlayerMovementState
    /// outbound.
    fn host_register_own_pawn_after_install(&mut self) {
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        let Some(netcode::NetEndpoint::Host {
            allocator,
            replicable,
            host_pawn,
            weapon_owners,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        let pawn = {
            let registry = script_ctx.registry.borrow();
            registry.local_player_pawn()
        };
        let Some(pawn) = pawn else {
            // A host on a map with no player_spawn has no own pawn to replicate.
            netcode::host_unregister_own_pawn(allocator, replicable, host_pawn, weapon_owners);
            return;
        };
        netcode::host_register_own_pawn(allocator, replicable, host_pawn, weapon_owners, pawn);
    }

    /// Route committed inventory repoints to third-person presentation. Hosts queue
    /// the change for their pre-snapshot attachment pass; single player updates its
    /// pawn immediately. A connected client leaves its own pawn's mount alone: it
    /// follows the replicated active weapon, as every peer's does, so a predicted
    /// switch or a refusal never re-mounts it.
    fn update_repointed_weapon_attachments(
        &mut self,
        script_ctx: &postretro_entities::ScriptCtx,
        repointed_pawns: &[postretro_entities::EntityId],
    ) {
        if repointed_pawns.is_empty() {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.net_endpoint.as_mut() {
            Some(netcode::NetEndpoint::Host { weapon_owners, .. }) => {
                for &pawn in repointed_pawns {
                    weapon_owners.mark_attachment_dirty(pawn);
                }
                return;
            }
            Some(netcode::NetEndpoint::Client { .. }) => return,
            None => {}
        }

        let descriptors = script_ctx.data_registry.borrow().entities.clone();
        let mut registry = script_ctx.registry.borrow_mut();
        for &pawn in repointed_pawns {
            if netcode::synchronize_weapon_attachment_for_pawn(
                &mut registry,
                pawn,
                &descriptors,
                &session.hit_zone_store,
            ) {
                crate::resolve_mesh_entity_bindings_for_entities(
                    &mut registry,
                    &session.mesh_clip_tables,
                    &session.hit_zone_store,
                    [pawn],
                );
            }
        }
    }

    /// Register unheld descriptor-world entities after install and every host tick.
    /// The shared classifier also removes acquired items and stale level entities.
    fn host_register_descriptor_entities_after_install(&mut self) {
        self.host_register_descriptor_entities();
    }

    fn host_register_descriptor_entities_after_fixed_sim_tick(&mut self) {
        self.host_register_descriptor_entities();
    }

    fn host_register_descriptor_entities(&mut self) {
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        let Some(netcode::NetEndpoint::Host {
            allocator,
            replicable,
            descriptor_entities,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        let registry = script_ctx.registry.borrow();
        netcode::host_register_descriptor_entities(
            &registry,
            allocator,
            replicable,
            descriptor_entities,
            &mut script_ctx.presentation_overrides.borrow_mut(),
        );
    }

    /// Register PRL-loaded kinematic movers, teleporters and ghost links for
    /// outbound replication after level install. Host-gated and reload-safe;
    /// connected clients have already installed the same entities from PRL and
    /// bind incoming baselines by `mover_id` or by map-order index and source.
    fn host_register_loaded_movers_after_install(&mut self) {
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        let Some(netcode::NetEndpoint::Host {
            allocator,
            replicable,
            loaded_movers,
            loaded_teleporters,
            loaded_ghost_links,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        let registry = script_ctx.registry.borrow();
        netcode::host_register_loaded_movers(&registry, allocator, replicable, loaded_movers);
        netcode::host_register_loaded_teleporters(
            &registry,
            allocator,
            replicable,
            loaded_teleporters,
        );
        netcode::host_register_loaded_ghost_links(
            &registry,
            allocator,
            replicable,
            loaded_ghost_links,
        );
    }

    /// Connected-client predicted fixed tick (M15 Phase 3 Task 3). Thin delegation
    /// to `crate::netcode`: sends one `ClientMessage::Input` for `command`, then
    /// advances the local pawn through the movement-only replay helper and writes the
    /// predicted state back to the registry. Returns the sent `client_tick` and its
    /// forward-predicted movement events; `None` means this process was not a
    /// connected client at the call site. The
    /// caller skips `simulate_tick`'s local gameplay movement when this path runs —
    /// AI / weapons / death stay host-authoritative and arrive via snapshots.
    fn client_predict_movement_tick(
        &mut self,
        command: &sim::SimCommand,
        tick_dt: f32,
    ) -> Option<netcode::ClientPredictionTickResult> {
        let script_ctx = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())?;
        let Some(netcode::NetEndpoint::Client {
            client,
            prediction,
            replication,
            tuning,
            ..
        }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return None;
        };
        let mut registry = script_ctx.registry.borrow_mut();
        let mut command = command.clone();
        command.firing_slot = registry
            .local_player_movement_pawn()
            .and_then(|pawn| {
                registry
                    .get_component::<postretro_entities::components::inventory::Inventory>(pawn)
                    .ok()
            })
            .and_then(|inventory| u8::try_from(inventory.active_slot).ok())
            .unwrap_or_default();
        let combined_collision = collision::moving::CombinedCollisionWorld::new(
            &self.collision_world,
            &self.kinematic_mover_colliders,
            &self.kinematic_mover_tick_states,
        );
        Some(netcode::client_predict_tick(
            &mut registry,
            client,
            prediction,
            netcode::ClientPredictionTickContext {
                command: &command,
                collision: &combined_collision,
                replication,
                environment_volumes: &self.environment_volumes,
                host_tuning: tuning.as_deref(),
                tick_dt,
            },
        ))
    }

    /// Send a switch already accepted by the local wieldable machine to the host,
    /// stamped with `client_tick`, the tick of the command it was made on.
    /// Occupancy and reload policy were checked before the immediate local lower,
    /// including a zero-duration lower that may already have repointed.
    fn client_declare_switch(&mut self, slot: usize, client_tick: u32) {
        let Ok(slot) = u8::try_from(slot) else {
            return;
        };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let rollback_slot = {
            let registry = session.scripting.script_ctx.registry.borrow();
            let Some(pawn) = registry.local_player_movement_pawn() else {
                return;
            };
            let Ok(inventory) = registry.get_component::<Inventory>(pawn) else {
                return;
            };
            let Some(rollback_slot) = inventory.switch_origin else {
                return;
            };
            rollback_slot
        };
        let rollback_last_weapon_slot = session
            .gameplay_input_latch
            .wieldable_selection()
            .last_weapon_slot_before_latest_declaration();
        if let Some(endpoint) = session.net_endpoint.as_mut() {
            endpoint.send_client_switch_declaration(
                slot,
                client_tick,
                rollback_slot,
                rollback_last_weapon_slot,
                postretro_net::wire::SwitchDeclarationKind::Switch,
            );
        }
    }

    fn client_predict_loaded_movers_tick(&mut self, tick_dt: f32) {
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        let mut registry = script_ctx.registry.borrow_mut();
        let held = netcode::client_held_mover_entities(
            self.session
                .as_ref()
                .and_then(|session| session.net_endpoint.as_ref()),
        );
        client_predict_loaded_movers_tick(
            &mut registry,
            &mut self.kinematic_mover_tick_states,
            &held,
            tick_dt,
        );
        // A sample that waited ahead of the clock takes over once the movers
        // reach its tick, before the pawn predicts against them. Samples wait
        // only before an entry's first ack, so the eye reads are skipped
        // unless one does.
        if !netcode::client_has_waiting_mover_samples(
            self.session
                .as_ref()
                .and_then(|session| session.net_endpoint.as_ref()),
        ) {
            return;
        }
        // The eye hands off across the reseed as across a snapshot apply. Only
        // still-bound movers reseed, so a snapped ridden deck cuts the eye and
        // a glided correction hands any residual at the eye's point to the
        // offset; no mover is lost or rebound here.
        //
        // Known limitation: the cut puts the eye on the snapped deck, but
        // nothing carries the pawn with it (only a snapshot apply reconciles
        // the pawn), so the presented interval blends back toward the pawn
        // over one tick. Reachable only before an entry's first ack, with a
        // correction at or past the teleport floor. The deck has also already
        // stepped to this tick, so the hold point is off by up to α(1−α) ticks
        // of deck motion.
        let eye_before = local_eye::frame_presented_eye(&self.frame_timing, &registry);
        let corrections = netcode::client_reseed_reached_movers(
            self.session
                .as_mut()
                .and_then(|session| session.net_endpoint.as_mut()),
            &mut registry,
            tick_dt,
        );
        if corrections.is_empty() {
            return;
        }
        apply_authoritative_mover_corrections(
            &mut self.camera,
            self.mover_yaw_carry_ground,
            &mut self.kinematic_mover_tick_states,
            &corrections,
        );
        let snapped = netcode::settle_mover_correction_snaps(
            &mut registry,
            &corrections,
            &self.kinematic_mover_colliders,
        );
        let eye_after = local_eye::frame_presented_eye(&self.frame_timing, &registry);
        if let Some(netcode::NetEndpoint::Client { prediction, .. }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        {
            local_eye::hand_off_eye_across_apply(
                &mut self.frame_timing,
                prediction,
                eye_before,
                eye_after,
                &snapped,
            );
        }
    }

    /// Close a connected client's frame after its fixed ticks, before the
    /// mover glides advance and anything presents a mover. At the end of an
    /// unacked participation entry's first frame the predicted-tick clock
    /// rebases past the frame's own commands and every bound mover lands
    /// whole on the rebased tick (`netcode::client_end_frame`); the
    /// corrections publish, settle and hand the eye off as an apply's do. A
    /// no-op on every other frame.
    ///
    /// Known limitation, shared with the live tick's reseed: nothing carries
    /// the pawn with a deck that landed under it. Only a snapshot apply
    /// reconciles the pawn, and before the first ack each one resets it to
    /// the host's record, so a pawn spawned on a moving deck stands off it by
    /// the frame's catch-up ticks of deck motion until the next snapshot.
    pub(crate) fn client_end_frame(&mut self, tick_dt: f32) {
        // Skipping the close on every other frame changes nothing: it would
        // leave the clock as it is, and the next receive pass starts a new
        // frame's entry flag anyway.
        if !netcode::client_end_frame_rebases(
            self.session
                .as_ref()
                .and_then(|session| session.net_endpoint.as_ref()),
        ) {
            return;
        }
        let Some(script_ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        let mut registry = script_ctx.registry.borrow_mut();
        let eye_before = local_eye::frame_presented_eye(&self.frame_timing, &registry);
        let corrections = netcode::client_end_frame(
            self.session
                .as_mut()
                .and_then(|session| session.net_endpoint.as_mut()),
            &mut registry,
            tick_dt,
        );
        if corrections.is_empty() {
            return;
        }
        apply_authoritative_mover_corrections(
            &mut self.camera,
            self.mover_yaw_carry_ground,
            &mut self.kinematic_mover_tick_states,
            &corrections,
        );
        // The movers landed whole, so nothing glides and nothing snaps; settled
        // anyway, as every mover write is, so the hand-off reads the same way.
        let snapped = netcode::settle_mover_correction_snaps(
            &mut registry,
            &corrections,
            &self.kinematic_mover_colliders,
        );
        let eye_after = local_eye::frame_presented_eye(&self.frame_timing, &registry);
        if let Some(netcode::NetEndpoint::Client { prediction, .. }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        {
            local_eye::hand_off_eye_across_apply(
                &mut self.frame_timing,
                prediction,
                eye_before,
                eye_after,
                &snapped,
            );
        }
    }

    /// Accumulate one frame onto the animation clock: `prev + dt × scale`.
    /// Pure so the accumulation contract (scale 0.5 halves advancement; a
    /// mid-accumulation scale change never jumps the clock because we add scaled
    /// deltas rather than scaling absolute time) is unit-verifiable without the
    /// event loop. The freeze gate lives at the call site. See scripting.md §10.3.
    fn advance_anim_clock(prev: f64, frame_dt: f64, scale: f64) -> f64 {
        prev + frame_dt * scale
    }

    /// The animation clock value every pose consumer should use for one render
    /// frame: either the held clock while time is frozen, or the post-advance
    /// clock the visible frame will sample.
    fn frame_anim_time(prev: f64, frame_dt: f64, scale: f64, frozen: bool) -> f64 {
        if frozen {
            prev
        } else {
            Self::advance_anim_clock(prev, frame_dt, scale)
        }
    }

    /// Transition input focus, acquiring or releasing the cursor as required
    /// and clearing carry-over input state so keys/mouse held during the
    /// transition do not stick in the new mode.
    fn set_input_focus(&mut self, focus: InputFocus) {
        // Disjoint field borrows: the session group plus the non-session window
        // and diagnostic state all mutate here. No-op if the session is not yet
        // installed (focus transitions only happen post-install).
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.input_focus = focus;
        if let Some(ws) = self.window_state.as_ref() {
            match focus {
                InputFocus::Gameplay => {
                    input::cursor::capture_cursor(&ws.window);
                }
                InputFocus::DevTools | InputFocus::Menu => {
                    input::cursor::release_cursor(&ws.window);
                }
            }
        }
        // Both directions clear: returning to Gameplay must not see keys that
        // were "held" by a UI consumer; entering UI must not leak gameplay
        // chords into the overlay.
        //
        // Known minor UX gap: on Gameplay → DevTools, modifiers are cleared
        // even if Alt+Shift are still physically held (the chord that opened
        // the panel). Closing the panel without releasing requires re-pressing
        // those modifiers. Accepted because the symmetric stale-state
        // protection is worth more than the one-keystroke regression.
        session.input_system.clear_all();
        self.client_weapon
            .suspend(&session.scripting.script_ctx.registry.borrow());
        session
            .gameplay_input_latch
            .activation
            .set_active(self.client_weapon.suppressed.map(|(_, token)| token));
        session.gameplay_input_latch.clear();
        self.diagnostic_inputs.clear_modifiers();
    }

    /// Record this frame's input-mode signal, with nav input dominating mouse
    /// motion when both occur in one frame: a deliberate nav press should win
    /// over incidental cursor drift, so a `NavInput` vote overwrites a pending
    /// `MouseMotion` but not vice-versa. Cleared each frame after the tracker
    /// consumes it. See: context/lib/input.md §7.
    fn record_mode_signal(&mut self, signal: scripting_systems::input_mode::ModeSignal) {
        use scripting_systems::input_mode::ModeSignal;
        self.pending_mode_signal = match (self.pending_mode_signal, signal) {
            // Nav always wins (overwrite a pending pointer vote; keep nav).
            (_, ModeSignal::NavInput) => Some(ModeSignal::NavInput),
            (Some(ModeSignal::NavInput), ModeSignal::MouseMotion) => Some(ModeSignal::NavInput),
            (_, ModeSignal::MouseMotion) => Some(ModeSignal::MouseMotion),
        };
    }

    /// Release pointer lock as part of the exit path. Does not mutate
    /// `input_focus` — exiting is not a UI state and future menu code that
    /// inspects `input_focus == Menu` should not see a false positive here.
    fn release_cursor_for_exit(&self) {
        if let Some(ws) = self.window_state.as_ref() {
            input::cursor::release_cursor(&ws.window);
        }
    }

    /// Re-apply the current focus's cursor state without changing the stored
    /// focus. Called on window re-focus so the cursor mode matches the user's
    /// chosen focus after transient OS focus loss.
    fn reapply_focus(&mut self) {
        let Some(focus) = self.session.as_ref().map(|session| session.input_focus) else {
            return;
        };
        let Some(ws) = self.window_state.as_ref() else {
            return;
        };
        match focus {
            InputFocus::Gameplay => input::cursor::capture_cursor(&ws.window),
            InputFocus::DevTools | InputFocus::Menu => input::cursor::release_cursor(&ws.window),
        }
    }

    fn handle_diagnostic_action(&mut self, action: DiagnosticAction) {
        match action {
            DiagnosticAction::ToggleWireframe => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.toggle_wireframe();
                }
            }
            DiagnosticAction::DumpPortalWalk => {
                self.capture_portal_walk_next_frame = true;
                log::info!(
                    target: "postretro::portal_trace",
                    "[portal_trace] capture armed for next frame",
                );
            }
            DiagnosticAction::ToggleVsync => {
                if let Some(renderer) = self.renderer.as_mut() {
                    let enabled = renderer.toggle_vsync();
                    // Stale frametime samples would keep the title pinned
                    // to pre-toggle numbers for up to two seconds — exactly
                    // when the user is staring at it to see what changed.
                    self.frame_rate_meter.clear();
                    self.cpu_timer.discard_partial();
                    #[cfg(feature = "dev-tools")]
                    self.playback
                        .note_change(crate::playback::ChangeKind::Vsync);
                    log::info!("[Renderer] vsync {}", if enabled { "on" } else { "off" },);
                }
            }
            // Real-device audio smoke check: play the test tone on the SFX bus
            // so an operator can confirm output reaches the OS. Guarded for the
            // silent (init-failed) case; needs a level loaded for the sound
            // registry to hold the fixture, otherwise `play` warns gracefully.
            DiagnosticAction::PlayTestSfx => {
                if let Some(audio) = self
                    .session
                    .as_mut()
                    .and_then(|session| session.audio.as_mut())
                {
                    audio.play(postretro_audio::SoundRequest {
                        bus: "sfx".to_string(),
                        sound: "sfx/test_tone".to_string(),
                        looping: false,
                        anchor: None,
                    });
                    log::info!("[Audio] smoke check: played sfx/test_tone on SFX bus");
                }
            }
            // Toggle just flips visibility and shifts InputFocus to gate
            // game input. Lazy GPU init happens inside `render_debug_ui` on
            // the renderer the first time the panel paints; no explicit init
            // call is needed here.
            #[cfg(feature = "dev-tools")]
            DiagnosticAction::ToggleDebugPanel => {
                let now_visible = if let Some(debug_ui) = self
                    .session
                    .as_mut()
                    .and_then(|session| session.debug_ui.as_mut())
                {
                    let v = !debug_ui.is_visible();
                    debug_ui.set_visible(v);
                    v
                } else {
                    return;
                };
                self.set_input_focus(if now_visible {
                    InputFocus::DevTools
                } else {
                    InputFocus::Gameplay
                });
            }
            #[cfg(feature = "dev-tools")]
            DiagnosticAction::ToggleNavOverlay => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.toggle_navmesh_overlay();
                }
            }
            #[cfg(feature = "dev-tools")]
            DiagnosticAction::ToggleAgentOverlay => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.toggle_agent_overlay();
                }
            }
            #[cfg(feature = "dev-tools")]
            DiagnosticAction::CycleDevLevel => {
                self.enqueue_dev_level_cycle();
            }
            #[cfg(feature = "dev-tools")]
            DiagnosticAction::SpawnChaseAgent => {
                self.spawn_debug_chase_agent();
            }
        }
    }

    /// Spawn the dev-tools "chase me" demo agent at the camera position, seeded
    /// from the loaded navmesh's baked agent params. Idempotent per level: a
    /// second press re-targets the existing agent instead of stacking spawns.
    /// No-op when the map carries no navmesh (`agent_params` needs the graph).
    ///
    /// The `NavGraph::agent_params()` read and `attach_agent` happen HERE at the
    /// spawn call site (not inside the component constructor): the baked params
    /// describe the capsule the floor was eroded for. The per-tick destination
    /// is then driven by `run_agent_tick`.
    #[cfg(feature = "dev-tools")]
    fn spawn_debug_chase_agent(&mut self) {
        use postretro_entities::Transform;
        use postretro_entities::components::agent::attach_agent;

        let Some(nav_graph) = self.nav_graph.as_ref() else {
            log::warn!("[dev-tools] chase agent: map has no navmesh; cannot spawn");
            return;
        };
        if self.debug_chase_agent.is_some() {
            log::info!("[dev-tools] chase agent already spawned; re-targeting each tick");
            return;
        }

        // Top speed for the demo pursuer (world-units/sec). A brisk-but-readable
        // chase; the capsule itself comes from the baked params below.
        const CHASE_MOVE_SPEED: f32 = 4.0;

        let params = nav_graph.agent_params();
        let spawn_pos = self.camera.position;

        let script_ctx = self
            .session
            .as_ref()
            .expect("running session installed")
            .scripting
            .script_ctx
            .clone();
        let mut registry = script_ctx.registry.borrow_mut();
        let entity = registry.spawn(Transform {
            position: spawn_pos,
            ..Transform::default()
        });
        match attach_agent(&mut registry, entity, &params, CHASE_MOVE_SPEED) {
            Ok(()) => {
                drop(registry);
                self.debug_chase_agent = Some(entity);
                log::info!(
                    "[dev-tools] spawned chase agent {:?} at {:?} (chasing player/camera)",
                    entity,
                    spawn_pos,
                );
            }
            Err(err) => {
                log::warn!("[dev-tools] chase agent attach failed: {err:?}");
            }
        }
    }
}

#[cfg(feature = "dev-tools")]
fn drawable_visible_cell_mask(
    leaf_count: usize,
    visible_cells: &VisibleCells,
) -> Option<Vec<bool>> {
    match visible_cells {
        VisibleCells::DrawAll => None,
        VisibleCells::Culled(cells) => {
            let mut mask = vec![false; leaf_count];
            for &cell in cells {
                if let Some(slot) = mask.get_mut(cell as usize) {
                    *slot = true;
                }
            }
            Some(mask)
        }
    }
}

// --- Tests ---
//
// Pins for the render-rate look / tick-rate sim split:
//
// - On a frame with `ticks == 0`, mouse delta accumulated this frame must
//   still rotate the camera *and* change the rendered view-projection
//   matrix. Yaw/pitch reach the matrix through `RenderCamera::new`, not as
//   fields of `InterpolableState`, so a yaw assertion alone does
//   not cover the rendering path — a matrix assertion is required.
// - On a multi-tick frame, look rotation applies once at render rate,
//   not once per tick.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_timing::TICK_DURATION;
    use crate::input::{InputSystem, default_bindings};
    use crate::options::CrouchMode;
    use crate::scripting::primitives::register_all;
    use postretro_foundation::{
        AirParams, CapsuleParams, FallParams, ForgivenessParams, GroundParams,
        PlayerMovementDescriptor, SpeedParams,
    };
    use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
    use postretro_scripting_core::runtime::ScriptRuntimeConfig;

    // Regression: a streamed compose encode failure used to be hidden behind
    // a successful surface acquisition and incorrectly published the install.
    // The renderer now names each cluster sampleable in its drain outcome,
    // once its promotion lands, so no frame path publishes SH residency from
    // a frame signal of its own.
    #[test]
    fn windowed_app_publishes_sh_residency_only_through_the_drain_outcome() {
        let source = include_str!("main.rs");
        let production = source
            .split_once("#[cfg(test)]\nmod tests")
            .expect("main test module marker remains present")
            .0;
        // The gameplay frame lives in `App::redraw`; frontend,
        // first-launch-hold, and Loading frames share the world-less
        // presenter.
        let frame_loop = include_str!("frame_loop/mod.rs");
        let world_less = include_str!("app/world_less_frame.rs");
        for source in [production, frame_loop, world_less] {
            assert!(
                !source.contains("compose_submitted"),
                "SH residency follows the drain outcome, not a frame's compose signal"
            );
        }
        assert_eq!(
            [frame_loop, world_less]
                .iter()
                .map(|source| source.matches("apply_sh_streaming_outcome(").count())
                .sum::<usize>(),
            2,
            "gameplay and world-less paths apply the renderer's outcome"
        );
    }

    #[test]
    fn client_prediction_keeps_carried_light_on_its_reconstructed_mover_pose() {
        use postretro_entities::components::light::{LightCarrier, LightComponent};
        use postretro_entities::{EntityRegistry, KinematicMoverComponent, KinematicMoverConfig};
        use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};

        let mut registry = EntityRegistry::new();
        let mut bridge = scripting_systems::light_bridge::LightBridge::new();
        let light = MapLight {
            origin: [0.0, 2.0, 0.0],
            light_type: LightType::Point,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 12.0,
            cone_angle_inner: 0.0,
            cone_angle_outer: 0.0,
            cone_direction: [0.0, 0.0, 0.0],
            is_dynamic: true,
            casts_entity_shadows: false,
            animated_slot: None,
            tags: Vec::new(),
            cell_index: 0,
            shadow_type: ShadowType::StaticLightMap,
        };
        bridge.populate_from_level(&[light], &mut registry, 0);

        let mover = registry.spawn(Transform::default());
        registry
            .set_component(
                mover,
                KinematicMoverComponent::new(
                    41,
                    KinematicMoverConfig {
                        waypoints: vec![Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0)],
                        waypoint_names: vec!["start".to_string(), "finish".to_string()],
                        speed_mps: 4.0,
                        wait_ms: 0.0,
                        mode: postretro_entities::KinematicMoverMode::Once,
                        started: true,
                        spin_axis: Vec3::ZERO,
                        initial_spin_rate_rad_s: 0.0,
                        spin_accel_rad_s2: 0.0,
                        carry_yaw: false,
                    },
                ),
            )
            .unwrap();
        let light_entity = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(light_entity)
            .unwrap()
            .clone();
        component.carrier = Some(LightCarrier {
            mover_entity: mover,
            local_offset: Vec3::new(0.0, 2.0, 0.0),
        });
        registry.set_component(light_entity, component).unwrap();

        let mut mover_tick_states = kinematic_mover::MoverTickStateTable::default();
        client_predict_loaded_movers_tick(&mut registry, &mut mover_tick_states, &[], 0.25);
        let alpha = 0.4;
        let expected_mover = registry.interpolated_transform(mover, alpha).unwrap();
        let expected_light = expected_mover.position + Vec3::new(0.0, 2.0, 0.0);

        assert!(
            bridge.update(&mut registry, 0.0, alpha).is_some(),
            "the client bridge packs the hand-bound carrier after client prediction"
        );
        let packed_origin = bridge.collect_all_as_map_lights(&registry, 0.0)[0].0.origin;
        let observed_light = Vec3::from_array(packed_origin.map(|value| value as f32));
        assert!(
            observed_light.distance(expected_light) <= 1.0e-6,
            "client light and geometry must share client-local interpolated mover pose"
        );
    }

    #[test]
    fn blocked_portal_buffer_rebuilds_from_live_docked_movers_without_latching() {
        use postretro_entities::{EntityRegistry, KinematicMoverComponent, KinematicMoverConfig};
        use postretro_level_loader::{CellData, CellLocatorChild, LevelWorld, PortalData};

        let world = LevelWorld::new_visibility_only(
            vec![
                CellData {
                    bounds_min: Vec3::new(0.0, 0.0, 0.0),
                    bounds_max: Vec3::new(1.0, 1.0, 1.0),
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 0,
                    portal_ref_count: 1,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
                CellData {
                    bounds_min: Vec3::new(1.0, 0.0, 0.0),
                    bounds_max: Vec3::new(2.0, 1.0, 1.0),
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 1,
                    portal_ref_count: 1,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
            ],
            vec![0, 0],
            CellLocatorChild::Cell(0),
            Vec::new(),
            vec![PortalData {
                polygon: vec![Vec3::ZERO, Vec3::Y, Vec3::Z],
                front_cell: 0,
                back_cell: 1,
            }],
            true,
        )
        .expect("two-cell portal world must be valid");
        let mut registry = EntityRegistry::new();
        let entity = registry.spawn(Transform::default());
        let mut mover = KinematicMoverComponent::new(
            7,
            KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO, Vec3::X],
                waypoint_names: vec!["closed".to_string(), "open".to_string()],
                speed_mps: 1.0,
                wait_ms: 0.0,
                mode: postretro_entities::KinematicMoverMode::Once,
                started: false,
                spin_axis: Vec3::ZERO,
                initial_spin_rate_rad_s: 0.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        );
        mover.sealed_portal_ids = vec![0];
        registry.set_component(entity, mover.clone()).unwrap();

        let mut blocked = vec![true, true];
        rebuild_blocked_portals(&mut blocked, Some(&world), &registry);
        assert_eq!(blocked, vec![true]);

        mover.segment_elapsed_ms = 1.0;
        registry.set_component(entity, mover).unwrap();
        rebuild_blocked_portals(&mut blocked, Some(&world), &registry);
        assert_eq!(blocked, vec![false]);
    }

    #[test]
    fn blocked_portal_buffer_ors_closed_sealers_and_one_mover_can_seal_many_portals() {
        use postretro_entities::{EntityRegistry, KinematicMoverComponent, KinematicMoverConfig};
        use postretro_level_loader::{CellData, CellLocatorChild, LevelWorld, PortalData};

        let world = LevelWorld::new_visibility_only(
            vec![
                CellData {
                    bounds_min: Vec3::ZERO,
                    bounds_max: Vec3::ONE,
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 0,
                    portal_ref_count: 2,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
                CellData {
                    bounds_min: Vec3::X,
                    bounds_max: Vec3::new(2.0, 1.0, 1.0),
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 2,
                    portal_ref_count: 2,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
            ],
            vec![0, 1, 0, 1],
            CellLocatorChild::Cell(0),
            Vec::new(),
            vec![
                PortalData {
                    polygon: vec![Vec3::ZERO, Vec3::Y, Vec3::Z],
                    front_cell: 0,
                    back_cell: 1,
                },
                PortalData {
                    polygon: vec![Vec3::X, Vec3::X + Vec3::Y, Vec3::X + Vec3::Z],
                    front_cell: 0,
                    back_cell: 1,
                },
            ],
            true,
        )
        .expect("two-portal world must be valid");
        let mut registry = EntityRegistry::new();
        let primary = registry.spawn(Transform::default());
        let secondary = registry.spawn(Transform::default());
        let sealer = |mover_id, sealed_portal_ids| {
            let mut mover = KinematicMoverComponent::new(
                mover_id,
                KinematicMoverConfig {
                    waypoints: vec![Vec3::ZERO, Vec3::X],
                    waypoint_names: vec!["closed".to_string(), "open".to_string()],
                    speed_mps: 1.0,
                    wait_ms: 0.0,
                    mode: postretro_entities::KinematicMoverMode::Once,
                    started: false,
                    spin_axis: Vec3::ZERO,
                    initial_spin_rate_rad_s: 0.0,
                    spin_accel_rad_s2: 0.0,
                    carry_yaw: false,
                },
            );
            mover.sealed_portal_ids = sealed_portal_ids;
            mover
        };
        registry
            .set_component(primary, sealer(1, vec![0, 1]))
            .expect("primary sealer installs");
        registry
            .set_component(secondary, sealer(2, vec![0]))
            .expect("secondary sealer installs");

        let mut blocked = Vec::new();
        rebuild_blocked_portals(&mut blocked, Some(&world), &registry);
        assert_eq!(blocked, vec![true, true]);

        let mut leaving = registry
            .get_component::<KinematicMoverComponent>(primary)
            .expect("primary sealer remains installed")
            .clone();
        leaving.was_active_this_tick = true;
        leaving.current_linear_velocity = Vec3::X;
        registry
            .set_component(primary, leaving)
            .expect("primary departure phase writes");
        rebuild_blocked_portals(&mut blocked, Some(&world), &registry);
        assert_eq!(
            blocked,
            vec![true, false],
            "the second closed door still seals portal zero, while portal one opens"
        );

        let mut second_leaving = registry
            .get_component::<KinematicMoverComponent>(secondary)
            .expect("secondary sealer remains installed")
            .clone();
        second_leaving.was_active_this_tick = true;
        second_leaving.current_linear_velocity = Vec3::X;
        registry
            .set_component(secondary, second_leaving)
            .expect("secondary departure phase writes");
        rebuild_blocked_portals(&mut blocked, Some(&world), &registry);
        assert_eq!(blocked, vec![false, false]);
    }

    #[test]
    fn blocked_portal_buffer_clears_on_map_replacement_and_when_no_movers_remain() {
        use postretro_entities::{EntityRegistry, KinematicMoverComponent, KinematicMoverConfig};
        use postretro_level_loader::{CellData, CellLocatorChild, LevelWorld, PortalData};

        let world_with_two_portals = LevelWorld::new_visibility_only(
            vec![
                CellData {
                    bounds_min: Vec3::ZERO,
                    bounds_max: Vec3::ONE,
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 0,
                    portal_ref_count: 2,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
                CellData {
                    bounds_min: Vec3::X,
                    bounds_max: Vec3::new(2.0, 1.0, 1.0),
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 2,
                    portal_ref_count: 2,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
            ],
            vec![0, 1, 0, 1],
            CellLocatorChild::Cell(0),
            Vec::new(),
            vec![
                PortalData {
                    polygon: vec![Vec3::ZERO, Vec3::Y, Vec3::Z],
                    front_cell: 0,
                    back_cell: 1,
                },
                PortalData {
                    polygon: vec![Vec3::X, Vec3::X + Vec3::Y, Vec3::X + Vec3::Z],
                    front_cell: 0,
                    back_cell: 1,
                },
            ],
            true,
        )
        .expect("two-portal world must be valid");
        let world_with_one_portal = LevelWorld::new_visibility_only(
            vec![
                CellData {
                    bounds_min: Vec3::ZERO,
                    bounds_max: Vec3::ONE,
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 0,
                    portal_ref_count: 1,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
                CellData {
                    bounds_min: Vec3::X,
                    bounds_max: Vec3::new(2.0, 1.0, 1.0),
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 1,
                    portal_ref_count: 1,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
            ],
            vec![0, 0],
            CellLocatorChild::Cell(0),
            Vec::new(),
            vec![PortalData {
                polygon: vec![Vec3::ZERO, Vec3::Y, Vec3::Z],
                front_cell: 0,
                back_cell: 1,
            }],
            true,
        )
        .expect("one-portal world must be valid");
        let mut registry = EntityRegistry::new();
        let entity = registry.spawn(Transform::default());
        let mut sealer = KinematicMoverComponent::new(
            7,
            KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO, Vec3::X],
                waypoint_names: vec!["closed".to_string(), "open".to_string()],
                speed_mps: 1.0,
                wait_ms: 0.0,
                mode: postretro_entities::KinematicMoverMode::Once,
                started: false,
                spin_axis: Vec3::ZERO,
                initial_spin_rate_rad_s: 0.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        );
        sealer.sealed_portal_ids = vec![1];
        registry
            .set_component(entity, sealer)
            .expect("map-A sealer installs");

        let mut blocked = vec![true, true, true];
        rebuild_blocked_portals(&mut blocked, Some(&world_with_two_portals), &registry);
        assert_eq!(blocked, vec![false, true]);

        rebuild_blocked_portals(&mut blocked, Some(&world_with_one_portal), &registry);
        assert_eq!(
            blocked,
            vec![false],
            "a reused buffer starts map B false before its movers are rebuilt"
        );

        let no_movers = EntityRegistry::new();
        rebuild_blocked_portals(&mut blocked, Some(&world_with_two_portals), &no_movers);
        assert_eq!(blocked, vec![false, false]);

        rebuild_blocked_portals(&mut blocked, None, &no_movers);
        assert!(
            blocked.is_empty(),
            "an unloaded map retains no stale portal slots"
        );
    }

    /// Exercise the shipped closet fixture's door payload all the way through
    /// the host-only presentation path: section-43 bytes -> loader-shaped
    /// geometry -> spawned mover -> per-frame blocked portal input -> public
    /// visible-cell result. The compact two-cell world is the fixture's main
    /// room / closet doorway, using the authored closed-door waypoint and
    /// doorway dimensions; it keeps this regression CPU-only.
    #[test]
    fn closet_reveal_closed_loaded_door_hides_interior_until_it_moves() {
        use crate::scripting_systems::mesh_anim::MeshClipTables;
        use crate::scripting_systems::mesh_render::MeshRenderCollector;
        use postretro_entities::{EntityRegistry, Transform, components::mesh::MeshComponent};
        use postretro_level_format::geometry::Vertex;
        use postretro_level_format::kinematic_geometry::{
            KINEMATIC_GEOMETRY_VERSION, KinematicGeometrySection, KinematicMoverRecord,
            KinematicWaypointRecord,
        };
        use postretro_level_loader::{
            CellData, CellLocatorChild, CellLocatorNodeData, KinematicGeometry, LevelWorld,
            PortalData,
        };

        let fixture = include_str!("../../../content/dev/maps/closet-reveal.map");
        assert!(fixture.contains("\"classname\" \"kinematic_mover\""));
        assert!(fixture.contains("\"name\" \"closet_door\""));
        assert!(fixture.contains("\"path\" \"closet_door_closed\""));
        assert!(fixture.contains("\"origin\" \"168 -16 48\""));

        let mover_section = KinematicGeometrySection {
            version: KINEMATIC_GEOMETRY_VERSION,
            movers: vec![KinematicMoverRecord {
                mover_id: 3,
                name: "closet_door".to_string(),
                tags: vec!["closet_door".to_string()],
                origin: [168.0, -16.0, 48.0],
                path: "closet_door_closed".to_string(),
                speed: 4.0,
                wait_ms: 0.0,
                move_mode: 0,
                start_on_spawn: false,
                vertices: vec![
                    Vertex::new(
                        [160.0, -112.0, 0.0],
                        [0.0, 0.0],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    ),
                    Vertex::new(
                        [176.0, -112.0, 0.0],
                        [1.0, 0.0],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    ),
                    Vertex::new(
                        [176.0, -112.0, 96.0],
                        [1.0, 1.0],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    ),
                ],
                indices: vec![0, 1, 2],
                face_meta: Vec::new(),
                spin_axis: [0.0, 0.0, 0.0],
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
                open_sound: None,
                close_sound: None,
                blocked_sound: None,
                crush_sound: None,
                sealed_portal_ids: vec![0],
                carried_lights: Vec::new(),
                crush_damage_type: None,
            }],
            waypoints: vec![
                KinematicWaypointRecord {
                    name: "closet_door_closed".to_string(),
                    next: "closet_door_open".to_string(),
                    origin: [168.0, -16.0, 48.0],
                },
                KinematicWaypointRecord {
                    name: "closet_door_open".to_string(),
                    next: String::new(),
                    origin: [168.0, -16.0, -64.0],
                },
            ],
        };
        let decoded = KinematicGeometrySection::from_bytes(&mover_section.to_bytes())
            .expect("closet door v5 section must load");

        let mut world = LevelWorld::new_visibility_only(
            vec![
                CellData {
                    bounds_min: Vec3::new(0.0, -128.0, 0.0),
                    bounds_max: Vec3::new(176.0, 0.0, 96.0),
                    face_start: 0,
                    face_count: 1,
                    portal_ref_start: 0,
                    portal_ref_count: 1,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: true,
                },
                CellData {
                    bounds_min: Vec3::new(176.0, -128.0, 0.0),
                    bounds_max: Vec3::new(272.0, 0.0, 96.0),
                    face_start: 1,
                    face_count: 1,
                    portal_ref_start: 1,
                    portal_ref_count: 1,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: true,
                },
            ],
            vec![0, 0],
            CellLocatorChild::Node(0),
            vec![CellLocatorNodeData {
                plane_normal: Vec3::X,
                plane_distance: 176.0,
                front: CellLocatorChild::Cell(1),
                back: CellLocatorChild::Cell(0),
            }],
            vec![PortalData {
                polygon: vec![
                    Vec3::new(176.0, -112.0, 0.0),
                    Vec3::new(176.0, -48.0, 0.0),
                    Vec3::new(176.0, -48.0, 96.0),
                    Vec3::new(176.0, -112.0, 96.0),
                ],
                front_cell: 0,
                back_cell: 1,
            }],
            true,
        )
        .expect("closet doorway visibility world must be valid");
        world.kinematic_geometry = KinematicGeometry {
            movers: decoded.movers.into_iter().map(Into::into).collect(),
            waypoints: decoded.waypoints.into_iter().map(Into::into).collect(),
        };

        let mut registry = EntityRegistry::new();
        let spawned = runtime_movers::spawn_loaded_kinematic_movers(
            &mut registry,
            &world,
            runtime_movers::ENGINE_AUTO_CLOSE_MS,
        )
        .expect("loaded closet mover must spawn");
        assert_eq!(spawned.len(), 1);
        let closet_enemy = registry.spawn(Transform {
            position: Vec3::new(220.0, -80.0, 48.0),
            ..Transform::default()
        });
        registry
            .set_component(
                closet_enemy,
                MeshComponent::stateless("closet_enemy".to_string()),
            )
            .expect("closet enemy mesh installs");

        let camera_position = Vec3::new(40.0, -80.0, 48.0);
        let view = glam::camera::rh::view::look_at_mat4(
            camera_position,
            camera_position + Vec3::X,
            Vec3::Y,
        );
        let view_proj = glam::camera::rh::proj::directx::perspective(
            std::f32::consts::FRAC_PI_2,
            1.0,
            0.1,
            512.0,
        ) * view;
        let visibility = |blocked_portals: &[bool]| {
            let (result, _) = postretro_visibility::determine_visible_cells(
                camera_position,
                view_proj,
                &world,
                blocked_portals,
                false,
                &mut postretro_visibility::PortalWalkScratch::new(),
                postretro_visibility::TimingGate::OFF,
            );
            result
        };
        let drawable_ids = |visible_cells: &VisibleCells| match visible_cells {
            VisibleCells::Culled(ids) => ids.clone(),
            VisibleCells::DrawAll => panic!("closet world must use portal visibility"),
        };
        fn closet_enemy_collected(
            registry: &EntityRegistry,
            world: &LevelWorld,
            visible_cells: &VisibleCells,
            camera_position: Vec3,
        ) -> bool {
            let mut collector = MeshRenderCollector::new();
            collector.collect(
                registry,
                world,
                visible_cells,
                1.0,
                0.0,
                &MeshClipTables::new(),
                camera_position,
            );
            collector
                .instances()
                .iter()
                .any(|instance| instance.model.as_str() == "closet_enemy")
        }

        let mut blocked_portals = Vec::new();
        rebuild_blocked_portals(&mut blocked_portals, Some(&world), &registry);
        assert_eq!(blocked_portals, vec![true]);
        let closed_visibility = visibility(&blocked_portals);
        assert_eq!(drawable_ids(&closed_visibility.visible_cells), vec![0]);
        assert_eq!(
            closed_visibility.fog_reachable,
            vec![0],
            "fog isolated behind the closed door must not be marched"
        );
        assert!(
            !closet_enemy_collected(
                &registry,
                &world,
                &closed_visibility.visible_cells,
                camera_position,
            ),
            "the visible-cell gate drops closet entities from the forward collection"
        );

        let entity = spawned[0];
        let mut moving = registry
            .get_component::<postretro_entities::KinematicMoverComponent>(entity)
            .expect("spawned closet mover must have a component")
            .clone();
        moving.was_active_this_tick = true;
        registry
            .set_component(entity, moving)
            .expect("moving closet mover phase must be writable");
        rebuild_blocked_portals(&mut blocked_portals, Some(&world), &registry);
        assert_eq!(blocked_portals, vec![false]);
        let open_visibility = visibility(&blocked_portals);
        assert_eq!(drawable_ids(&open_visibility.visible_cells), vec![0, 1]);
        assert_eq!(open_visibility.fog_reachable, vec![0, 1]);
        assert!(
            closet_enemy_collected(
                &registry,
                &world,
                &open_visibility.visible_cells,
                camera_position,
            ),
            "opening restores closet entities through the same VisibleCells seam"
        );

        // A map with no door association takes the unchanged portal baseline.
        let no_door_visibility = visibility(&[]);
        assert_eq!(
            drawable_ids(&no_door_visibility.visible_cells),
            drawable_ids(&open_visibility.visible_cells)
        );
    }

    fn mover_yaw_states(
        carry_yaw: bool,
        tick_rotation_delta: Quat,
    ) -> kinematic_mover::MoverTickStateTable {
        use postretro_entities::Transform;

        let mut mover_states = kinematic_mover::MoverTickStateTable::default();
        mover_states.publish(
            7,
            kinematic_mover::MoverTickState {
                entity: postretro_entities::EntityId::from_raw(0),
                transform: Transform::default(),
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::Y,
                tick_rotation_delta,
                carry_yaw,
                tick_dt: 1.0 / 60.0,
            },
        );
        mover_states
    }

    // Regression: rotating-mover carry held the camera until the next tick while the
    // platform slerped immediately, producing a periodic camera/platform yaw jitter.
    #[test]
    fn mover_yaw_render_residual_tracks_platform_slerp_through_tick_boundaries() {
        const EPS: f32 = 1.0e-6;
        let tick_yaw = 0.25;
        let mover_states = mover_yaw_states(true, Quat::from_rotation_y(tick_yaw));
        let settled_yaw = 0.8;

        for (alpha, expected) in [
            (0.0, settled_yaw),
            (0.25, settled_yaw + tick_yaw * 0.25),
            (0.5, settled_yaw + tick_yaw * 0.5),
            (0.75, settled_yaw + tick_yaw * 0.75),
            (1.0, settled_yaw + tick_yaw),
        ] {
            let render_yaw = effective_render_yaw(
                settled_yaw,
                postretro_foundation::GroundRef::Mover(7),
                &mover_states,
                alpha,
            );
            assert!(
                (render_yaw - expected).abs() <= EPS,
                "alpha {alpha} should keep the camera locked to the interpolated platform"
            );
        }

        let yaw_at_tick_end = effective_render_yaw(
            settled_yaw,
            postretro_foundation::GroundRef::Mover(7),
            &mover_states,
            1.0,
        );
        let yaw_at_next_tick_start = effective_render_yaw(
            settled_yaw + tick_yaw,
            postretro_foundation::GroundRef::Mover(7),
            &mover_states,
            0.0,
        );
        assert!(
            (yaw_at_tick_end - yaw_at_next_tick_start).abs() <= EPS,
            "the next fixed-tick carry must absorb the full prior residual"
        );
        assert!(
            (settled_yaw - 0.8).abs() <= EPS,
            "render presentation must not mutate fixed-tick camera yaw"
        );

        let render_right = camera_right_for_yaw(yaw_at_tick_end);
        let expected_right = Vec3::new(yaw_at_tick_end.cos(), 0.0, -yaw_at_tick_end.sin());
        assert!(
            (render_right - expected_right).length() <= EPS,
            "view-facing render calculations must use the same carry-adjusted yaw"
        );

        let raw_view = camera::RenderCamera::new(
            Vec3::ZERO,
            16.0 / 9.0,
            settled_yaw,
            0.0,
            0.0,
            Vec3::ZERO,
            0.0,
        )
        .view_projection;
        let carried_view = camera::RenderCamera::new(
            Vec3::ZERO,
            16.0 / 9.0,
            yaw_at_tick_end,
            0.0,
            0.0,
            Vec3::ZERO,
            0.0,
        )
        .view_projection;
        assert!(
            raw_view
                .to_cols_array()
                .iter()
                .zip(carried_view.to_cols_array())
                .any(|(raw, carried)| (raw - carried).abs() > EPS),
            "the carry-adjusted yaw must reach render-camera construction"
        );
    }

    #[test]
    fn mover_yaw_render_residual_excludes_disabled_and_non_upright_rotation() {
        const EPS: f32 = 1.0e-6;
        let disabled = mover_yaw_states(false, Quat::from_rotation_y(0.5));
        let tilted = mover_yaw_states(true, Quat::from_rotation_x(0.5));

        for mover_states in [&disabled, &tilted] {
            assert!(
                mover_yaw_render_residual(
                    postretro_foundation::GroundRef::Mover(7),
                    mover_states,
                    0.75,
                )
                .abs()
                    <= EPS
            );
        }
    }

    #[test]
    fn mover_yaw_render_residual_uses_only_the_current_catch_up_tick() {
        const EPS: f32 = 1.0e-6;
        let prior_carry = 0.1 + 0.2;
        let current_tick_yaw = 0.4;
        let mover_states = mover_yaw_states(true, Quat::from_rotation_y(current_tick_yaw));

        let render_yaw = effective_render_yaw(
            0.3 + prior_carry,
            postretro_foundation::GroundRef::Mover(7),
            &mover_states,
            0.5,
        );
        assert!(
            (render_yaw - (0.3 + prior_carry + current_tick_yaw * 0.5)).abs() <= EPS,
            "a catch-up frame must retain only the final current-tick residual"
        );
    }

    // Regression: mover reconciliation replaced phase/Transform but left the live
    // carry table stale, permanently offsetting an owning camera from its platform.
    #[test]
    fn authoritative_mover_correction_refreshes_zero_tick_yaw_and_commits_once() {
        use postretro_entities::{EntityId, Transform};
        use postretro_foundation::GroundRef;

        const EPS: f32 = 1.0e-6;
        let entity = EntityId::from_raw(0);
        let mut mover_states = kinematic_mover::MoverTickStateTable::default();
        mover_states.publish(
            7,
            kinematic_mover::MoverTickState {
                entity,
                transform: Transform {
                    rotation: Quat::from_rotation_y(0.6),
                    ..Transform::default()
                },
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::Y * 0.2,
                tick_rotation_delta: Quat::from_rotation_y(0.2),
                carry_yaw: true,
                tick_dt: 1.0,
            },
        );
        let authoritative = kinematic_mover::MoverTickState {
            entity,
            transform: Transform {
                rotation: Quat::from_rotation_y(0.35),
                ..Transform::default()
            },
            linear_velocity: Vec3::ZERO,
            tick_delta: Vec3::ZERO,
            angular_velocity: Vec3::Y * 0.25,
            tick_rotation_delta: Quat::from_rotation_y(0.25),
            carry_yaw: true,
            tick_dt: 1.0,
        };
        let correction = netcode::MoverCorrection {
            pre_correction: Default::default(),
            applied: None,
            network_id: postretro_net::wire::NetworkId(70),
            mover_id: 7,
            magnitude: 0.0,
            angle: 0.0,
            position_ticks: None,
            angle_ticks: None,
            authoritative_state: authoritative,
        };
        let mut camera = Camera::new(Vec3::ZERO, 1.0, 0.0);

        apply_authoritative_mover_corrections(
            &mut camera,
            GroundRef::Mover(7),
            &mut mover_states,
            &[correction],
        );

        assert!(
            (camera.yaw - 0.7).abs() <= EPS,
            "the -0.3 rad authoritative start-phase correction applies once"
        );
        assert!(
            (effective_render_yaw(camera.yaw, GroundRef::Mover(7), &mover_states, 0.5,) - 0.825)
                .abs()
                <= EPS,
            "a zero-tick render must use the refreshed authoritative residual"
        );

        apply_mover_yaw_carry(&mut camera, GroundRef::Mover(7), &mover_states);
        assert!(
            (camera.yaw - 0.95).abs() <= EPS,
            "the ordinary input seam commits only the authoritative tick delta"
        );
        apply_authoritative_mover_corrections(
            &mut camera,
            GroundRef::Mover(7),
            &mut mover_states,
            &[correction],
        );
        assert!(
            (camera.yaw - 0.95).abs() <= EPS,
            "reapplying the same authority cannot duplicate its correction"
        );
    }

    #[test]
    fn authoritative_mover_correction_preserves_carry_yaw_off_camera_authority() {
        use postretro_entities::{EntityId, Transform};
        use postretro_foundation::GroundRef;

        let entity = EntityId::from_raw(0);
        let mut mover_states = mover_yaw_states(false, Quat::from_rotation_y(0.2));
        let correction = netcode::MoverCorrection {
            pre_correction: Default::default(),
            applied: None,
            network_id: postretro_net::wire::NetworkId(70),
            mover_id: 7,
            magnitude: 0.0,
            angle: 0.0,
            position_ticks: None,
            angle_ticks: None,
            authoritative_state: kinematic_mover::MoverTickState {
                entity,
                transform: Transform {
                    rotation: Quat::from_rotation_y(1.0),
                    ..Transform::default()
                },
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::Y,
                tick_rotation_delta: Quat::from_rotation_y(0.4),
                carry_yaw: false,
                tick_dt: 1.0,
            },
        };
        let mut camera = Camera::new(Vec3::ZERO, 0.6, -0.2);

        apply_authoritative_mover_corrections(
            &mut camera,
            GroundRef::Mover(7),
            &mut mover_states,
            &[correction],
        );

        assert!((camera.yaw - 0.6).abs() <= 1.0e-6);
        assert!((camera.pitch + 0.2).abs() <= 1.0e-6);
        assert!(mover_yaw_render_residual(GroundRef::Mover(7), &mover_states, 1.0).abs() <= 1.0e-6);
    }

    #[test]
    fn mover_yaw_carry_uses_only_world_up_rotation_when_enabled() {
        const EPS: f32 = 1.0e-6;
        let camera_yaw = 0.4;
        let world_up_spin = glam::Quat::from_rotation_y(0.25);

        assert!(
            (yaw_after_mover_carry(camera_yaw, true, world_up_spin) - 0.65).abs() <= EPS,
            "carry_yaw should add the mover's upright rotation"
        );
        assert!(
            (world_up_yaw_delta(glam::Quat::from_rotation_x(0.25))).abs() <= EPS
                && (world_up_yaw_delta(glam::Quat::from_rotation_z(-0.25))).abs() <= EPS,
            "pitch and roll must never tilt or yaw the upright FPS camera"
        );
    }

    #[test]
    fn mover_yaw_carry_disabled_leaves_view_and_aim_unchanged() {
        const EPS: f32 = 1.0e-6;
        let mut camera = Camera::new(Vec3::new(2.0, 3.0, 4.0), 0.4, -0.2);
        let before_aim = camera.aim_ray();
        let before_pitch = camera.pitch;

        camera.yaw = yaw_after_mover_carry(camera.yaw, false, glam::Quat::from_rotation_y(0.75));

        assert!((camera.yaw - 0.4).abs() <= EPS);
        assert!((camera.pitch - before_pitch).abs() <= EPS);
        assert!((camera.aim_ray().0 - before_aim.0).length() <= EPS);
        assert!((camera.aim_ray().1 - before_aim.1).length() <= EPS);
    }

    #[test]
    fn mover_yaw_carry_reads_the_captured_tick_start_ground_and_prior_pose() {
        use postretro_entities::{EntityRegistry, Transform};
        use postretro_foundation::{GroundRef, PlayerMovementComponent};

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let mut movement = PlayerMovementComponent::from_descriptor(&minimal_player_descriptor());
        movement.ground = GroundRef::Mover(7);
        registry
            .set_component(pawn, movement)
            .expect("test pawn accepts movement state");
        registry
            .mark_local_player_pawn(pawn)
            .expect("test pawn is the camera owner");

        let mut mover_states = kinematic_mover::MoverTickStateTable::default();
        mover_states.publish(
            7,
            kinematic_mover::MoverTickState {
                entity: pawn,
                transform: Transform::default(),
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::Y,
                tick_rotation_delta: glam::Quat::from_rotation_y(0.25),
                carry_yaw: true,
                tick_dt: 1.0 / 60.0,
            },
        );
        let mut camera = Camera::new(Vec3::ZERO, 0.4, -0.2);

        apply_mover_yaw_carry(&mut camera, GroundRef::Mover(7), &mover_states);

        assert!((camera.yaw - 0.65).abs() <= 1.0e-6);
        assert!(
            (camera.pitch - -0.2).abs() <= 1.0e-6,
            "yaw carry keeps the camera upright"
        );
    }

    // Regression: settled post-tick ground incorrectly granted landing carry
    // and dropped the final carry on a jump/detach tick.
    #[test]
    fn mover_yaw_carry_eligibility_uses_the_position_carry_ticks_start_ground() {
        use postretro_entities::{EntityRegistry, Transform};
        use postretro_foundation::{GroundRef, PlayerMovementComponent};

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let mut movement = PlayerMovementComponent::from_descriptor(&minimal_player_descriptor());
        movement.ground = GroundRef::Mover(7);
        registry.set_component(pawn, movement).unwrap();
        registry.mark_local_player_pawn(pawn).unwrap();

        let mut mover_states = kinematic_mover::MoverTickStateTable::default();
        mover_states.publish(
            7,
            kinematic_mover::MoverTickState {
                entity: pawn,
                transform: Transform::default(),
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::Y,
                tick_rotation_delta: glam::Quat::from_rotation_y(0.25),
                carry_yaw: true,
                tick_dt: 1.0 / 60.0,
            },
        );

        let mut landing_camera = Camera::new(Vec3::ZERO, 0.4, 0.0);
        assert_eq!(local_player_ground(&registry), GroundRef::Mover(7));
        apply_mover_yaw_carry(&mut landing_camera, GroundRef::Airborne, &mover_states);
        assert!(
            (landing_camera.yaw - 0.4).abs() <= 1.0e-6,
            "landing must not gain rotation produced before contact"
        );

        let mut detached = registry
            .get_component::<PlayerMovementComponent>(pawn)
            .unwrap()
            .clone();
        detached.ground = GroundRef::Airborne;
        registry.set_component(pawn, detached).unwrap();
        let mut detach_camera = Camera::new(Vec3::ZERO, 0.4, 0.0);
        assert_eq!(local_player_ground(&registry), GroundRef::Airborne);
        apply_mover_yaw_carry(&mut detach_camera, GroundRef::Mover(7), &mover_states);
        assert!(
            (detach_camera.yaw - 0.65).abs() <= 1.0e-6,
            "jump/detach must retain the final rotation consumed while planted"
        );
    }

    fn weapon_viewmodel_descriptor(
        canonical_name: &str,
        viewmodel: Option<&str>,
        placement: Option<WeaponPlacementDescriptor>,
    ) -> postretro_entities::EntityTypeDescriptor {
        postretro_entities::EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(canonical_name.to_owned()),
            inventory: None,
            light: None,
            emitter: None,
            movement: None,
            weapon: Some(postretro_foundation::WeaponDescriptor {
                secondary_route: None,
                sounds: None,
                knockback: None,
                damage: 1.0,
                pellet_count: 1,
                spread_degrees: 0.0,
                bloom_per_shot_degrees: 0.0,
                bloom_max_degrees: 0.0,
                bloom_decay_degrees_per_second: 0.0,
                bloom_decay_delay_ms: 0.0,
                movement_spread_degrees: 0.0,
                spread_vertical_bias: 0.0,
                range: 1.0,
                primary: postretro_foundation::WeaponActivationDescriptor::single(
                    postretro_foundation::ActivationTrigger::Press,
                    1.0,
                ),
                secondary: None,
                resolution: postretro_foundation::ResolutionMode::Hitscan,
                projectile: None,
                splash: None,
                credit_source: None,
                viewmodel: viewmodel.map(str::to_owned),
                placement,
                muzzle_offset: None,
                resource: None,
                lower_ms: 0,
                raise_ms: 0,
                block_during_reload: None,
                damage_type: None,
                modes: Vec::new(),
                default_mode: None,
                mode_switch_ms: 0,
            }),
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
        }
    }

    fn placement(right: f32, up: f32, forward: f32, yaw: f32) -> WeaponPlacementDescriptor {
        WeaponPlacementDescriptor {
            offset: postretro_foundation::PlacementOffset { right, up, forward },
            rotation: postretro_foundation::PlacementRotation {
                yaw,
                ..Default::default()
            },
        }
    }

    #[test]
    fn weapon_placement_resolver_uses_whole_value_precedence() {
        let mod_default = placement(0.10, -0.10, 0.50, 10.0);
        let character = placement(0.20, -0.20, 0.60, 20.0);
        let weapon = placement(0.30, -0.30, 0.70, 30.0);
        let instance = placement(0.40, -0.40, 0.80, 40.0);

        assert_eq!(
            resolve_weapon_placement(Some(&mod_default), None, None, None),
            mod_default,
            "an unauthored weapon falls back to the mod default"
        );
        assert_eq!(
            resolve_weapon_placement(Some(&mod_default), Some(&character), None, None),
            character,
            "the reserved character tier outranks the mod default"
        );
        assert_eq!(
            resolve_weapon_placement(Some(&mod_default), Some(&character), Some(&weapon), None,),
            weapon,
            "a weapon placement wholly overrides lower tiers"
        );
        assert_eq!(
            resolve_weapon_placement(
                Some(&mod_default),
                Some(&character),
                Some(&weapon),
                Some(&instance),
            ),
            instance,
            "the reserved instance tier has highest precedence"
        );

        let sparse_weapon = placement(0.90, 0.0, 0.0, 0.0);
        assert_eq!(
            resolve_weapon_placement(Some(&mod_default), None, Some(&sparse_weapon), None),
            sparse_weapon,
            "resolution never merges sparse weapon fields with the mod default"
        );
    }

    #[test]
    fn local_viewmodel_paths_resolve_live_mod_default_and_weapon_placement() {
        let default_a = placement(0.15, -0.25, 0.55, 5.0);
        let default_b = placement(0.45, -0.35, 0.75, -5.0);
        let shared_weapon_placement = placement(0.25, -0.15, 0.65, 12.0);
        let unauthored = vec![weapon_viewmodel_descriptor(
            "reference_pistol",
            Some("models/pistol/view.gltf"),
            None,
        )];
        let authored = vec![weapon_viewmodel_descriptor(
            "reference_pistol",
            Some("models/pistol/view.gltf"),
            Some(shared_weapon_placement.clone()),
        )];

        let local_raw = viewmodel_asset_for_archetype("reference_pistol", &unauthored)
            .expect("local archetype lookup must find the viewmodel")
            .1;
        assert_eq!(
            resolve_weapon_placement(Some(&default_a), None, local_raw.as_ref(), None),
            default_a,
            "a mod default applies when the archetype omits placement"
        );

        let host_raw = viewmodel_asset_for_archetype("reference_pistol", &authored)
            .expect("local archetype lookup must find the viewmodel")
            .1;
        assert_eq!(
            resolve_weapon_placement(Some(&default_a), None, host_raw.as_ref(), None),
            shared_weapon_placement,
            "the shared per-weapon placement wholly overrides the mod default"
        );

        let mut data_registry = postretro_entities::DataRegistry::new();
        data_registry.set_default_weapon_placement(Some(default_a));
        let first_frame = resolve_weapon_placement(
            data_registry.default_weapon_placement.as_ref(),
            None,
            None,
            None,
        );
        data_registry.set_default_weapon_placement(Some(default_b.clone()));
        let next_frame = resolve_weapon_placement(
            data_registry.default_weapon_placement.as_ref(),
            None,
            None,
            None,
        );
        assert_ne!(first_frame, next_frame);
        assert_eq!(
            next_frame, default_b,
            "the next render lookup sees a re-drained default"
        );
    }

    #[test]
    fn client_fire_muzzle_terms_use_the_replaced_host_payload_row() {
        let host_placement = placement(0.3, -0.2, 0.7, 15.0);
        let replacement_placement = placement(-0.4, 0.1, 0.5, -20.0);
        let host_muzzle = [0.2, -0.1, -0.8];
        let replacement_muzzle = [-0.3, 0.4, -1.2];
        let local_component_muzzle = Vec3::new(9.0, 8.0, 7.0);
        let local_data_placement = placement(8.0, 7.0, 6.0, 45.0);
        let local_data_registry = [weapon_viewmodel_descriptor(
            "reference_pistol",
            Some("models/local/view.gltf"),
            Some(local_data_placement),
        )];
        let mut slots = std::array::from_fn(|_| None);
        slots[0] = Some(postretro_combat_model::WieldableTuningPayload {
            canonical_name: "reference_pistol".to_string(),
            placement: host_placement.clone(),
            muzzle_offset: Some(host_muzzle),
            range: 64.0,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                100.0,
            ),
            secondary: None,
            damage: 10.0,
            knockback: None,
            projectile: None,
            splash: None,
            resource: None,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            resolution: postretro_foundation::ResolutionMode::Projectile,
            lower_ms: 0,
            raise_ms: 0,
            block_during_reload: None,
            secondary_route: None,
            modes: Vec::new(),
            mode_numbers: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
            instance: 0,
            applied_mode: 0,
        });
        let initial = postretro_combat_model::TuningPayload::new(
            None,
            slots.clone(),
            postretro_combat_model::EnvironmentTuning {
                level_gravity: -9.81,
                fluids: Default::default(),
                status_names: Vec::new(),
            },
        );
        let terms = client_fire_muzzle_terms(&initial, 0).expect("host row exists");
        assert_eq!(terms.placement, host_placement);
        assert_eq!(terms.muzzle_offset, Some(Vec3::from_array(host_muzzle)));
        assert_ne!(
            terms.placement,
            local_data_registry[0]
                .weapon
                .as_ref()
                .unwrap()
                .placement
                .clone()
                .unwrap()
        );
        assert_ne!(terms.muzzle_offset, Some(local_component_muzzle));

        // A reliable Control replacement updates this payload before any local
        // snapshot refresh. The old component/data values remain irrelevant.
        slots[0].as_mut().unwrap().placement = replacement_placement.clone();
        slots[0].as_mut().unwrap().muzzle_offset = Some(replacement_muzzle);
        let replacement = postretro_combat_model::TuningPayload::new(
            None,
            slots,
            postretro_combat_model::EnvironmentTuning {
                level_gravity: -9.81,
                fluids: Default::default(),
                status_names: Vec::new(),
            },
        );
        let terms = client_fire_muzzle_terms(&replacement, 0).expect("replacement row exists");
        assert_eq!(terms.placement, replacement_placement);
        assert_eq!(
            terms.muzzle_offset,
            Some(Vec3::from_array(replacement_muzzle))
        );
        assert_ne!(terms.muzzle_offset, Some(local_component_muzzle));
    }

    #[test]
    fn local_viewmodel_asset_uses_inventory_weapon_and_weapon_provenance() {
        use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
        use postretro_entities::{EntityRegistry, Transform};

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        registry
            .set_component(
                weapon,
                DescriptorProvenance {
                    canonical_name: "reference_pistol".to_owned(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        let mut inventory = postretro_entities::components::inventory::Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(pawn, inventory).unwrap();
        let descriptors = vec![weapon_viewmodel_descriptor(
            "reference_pistol",
            Some("models/pistol/view.gltf"),
            Some(WeaponPlacementDescriptor {
                offset: postretro_foundation::PlacementOffset {
                    right: 0.4,
                    up: -0.2,
                    forward: 0.7,
                },
                rotation: postretro_foundation::PlacementRotation {
                    yaw: 15.0,
                    pitch: 0.0,
                    roll: 0.0,
                },
            }),
        )];

        let local = local_viewmodel_asset(&registry, pawn, &descriptors)
            .expect("host inventory lookup must find the viewmodel");
        assert_eq!(local.0, weapon);
        assert_eq!(local.1, "models/pistol/view.gltf");
        assert_eq!(local.3, 0);
        assert_eq!(
            local.2,
            Some(WeaponPlacementDescriptor {
                offset: postretro_foundation::PlacementOffset {
                    right: 0.4,
                    up: -0.2,
                    forward: 0.7,
                },
                rotation: postretro_foundation::PlacementRotation {
                    yaw: 15.0,
                    pitch: 0.0,
                    roll: 0.0,
                },
            }),
        );

        let client = viewmodel_asset_for_archetype("reference_pistol", &descriptors)
            .expect("client archetype lookup must find the same descriptor");
        let mod_default = placement(0.3, -0.1, 0.5, 2.0);
        assert_eq!(
            resolve_weapon_placement(Some(&mod_default), None, local.2.as_ref(), None),
            resolve_weapon_placement(Some(&mod_default), None, client.1.as_ref(), None),
            "host and client resolve the raw placement from their shared descriptor lookup",
        );
    }

    #[test]
    fn missing_viewmodel_descriptor_drops_local_presentation_without_stale_asset() {
        use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
        use postretro_entities::{EntityRegistry, Transform};

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        registry
            .set_component(
                weapon,
                DescriptorProvenance {
                    canonical_name: "reference_pistol".to_owned(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        let mut inventory = postretro_entities::components::inventory::Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(pawn, inventory).unwrap();

        assert!(
            local_viewmodel_asset(
                &registry,
                pawn,
                &[weapon_viewmodel_descriptor("reference_pistol", None, None)],
            )
            .is_none()
        );
    }

    #[test]
    fn replicated_weapon_archetype_resolves_viewmodel_without_weapon_entity() {
        let descriptors = vec![weapon_viewmodel_descriptor(
            "reference_pistol",
            Some("models/pistol/view.gltf"),
            Some(WeaponPlacementDescriptor {
                offset: postretro_foundation::PlacementOffset {
                    right: 0.1,
                    up: 0.2,
                    forward: 0.3,
                },
                rotation: postretro_foundation::PlacementRotation::default(),
            }),
        )];
        assert_eq!(
            viewmodel_asset_for_archetype("reference_pistol", &descriptors),
            Some((
                "models/pistol/view.gltf",
                Some(WeaponPlacementDescriptor {
                    offset: postretro_foundation::PlacementOffset {
                        right: 0.1,
                        up: 0.2,
                        forward: 0.3,
                    },
                    rotation: postretro_foundation::PlacementRotation::default(),
                }),
            ))
        );
        assert!(viewmodel_asset_for_archetype("missing", &descriptors).is_none());
        assert!(
            viewmodel_asset_for_archetype(
                "reference_pistol",
                &[weapon_viewmodel_descriptor("reference_pistol", None, None)],
            )
            .is_none()
        );
    }

    #[test]
    fn viewmodel_transform_applies_view_feel_offsets_without_world_camera_rotation() {
        let placement = resolve_weapon_placement(None, None, None, None);
        let transform = viewmodel_camera_space_transform(
            Vec3::X,
            Vec3::new(0.1, 0.2, 0.3),
            0.1,
            0.2,
            -0.3,
            &placement,
        );
        let translation = transform.w_axis.truncate();

        assert_eq!(translation, Vec3::new(0.42, -0.08, -0.62));
        assert_ne!(
            transform.x_axis.truncate(),
            Vec3::X,
            "view-feel tilt must rotate the camera-space model"
        );
    }

    #[test]
    fn viewmodel_placement_preserves_legacy_default_and_applies_continuous_authored_offsets() {
        let camera_right = Vec3::X;
        let eye_offset = Vec3::new(0.1, 0.2, 0.3);
        let roll = 0.1;
        let yaw = 0.2;
        let pitch = -0.3;
        let bob_offset = Vec3::new(eye_offset.dot(camera_right), eye_offset.y, 0.0);
        let legacy = glam::Mat4::from_scale_rotation_translation(
            Vec3::ONE,
            Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch) * Quat::from_rotation_z(roll),
            LEGACY_WEAPON_PLACEMENT.camera_space().0 + bob_offset,
        );
        let absent_placement = resolve_weapon_placement(None, None, None, None);
        let absent = viewmodel_camera_space_transform(
            camera_right,
            eye_offset,
            roll,
            yaw,
            pitch,
            &absent_placement,
        );
        assert_eq!(absent, legacy, "unauthored placement stays byte-identical");

        let base = WeaponPlacementDescriptor {
            offset: postretro_foundation::PlacementOffset {
                right: 0.32,
                up: -0.28,
                forward: 0.62,
            },
            rotation: postretro_foundation::PlacementRotation {
                yaw: 15.0,
                pitch: -10.0,
                roll: 5.0,
            },
        };
        let higher = WeaponPlacementDescriptor {
            offset: postretro_foundation::PlacementOffset {
                up: base.offset.up + 0.12,
                ..base.offset.clone()
            },
            rotation: base.rotation.clone(),
        };
        let base_transform =
            viewmodel_camera_space_transform(camera_right, eye_offset, roll, yaw, pitch, &base);
        let higher_transform =
            viewmodel_camera_space_transform(camera_right, eye_offset, roll, yaw, pitch, &higher);

        assert_ne!(
            base_transform, absent,
            "authored placement changes the transform"
        );
        assert_eq!(
            base_transform.w_axis, absent.w_axis,
            "right/up/forward map to +X/+Y/-Z without sway rotating the placement offset"
        );
        assert_eq!(
            base_transform,
            glam::Mat4::from_scale_rotation_translation(
                Vec3::ONE,
                (Quat::from_rotation_y(yaw)
                    * Quat::from_rotation_x(pitch)
                    * Quat::from_rotation_z(roll))
                    * (Quat::from_rotation_y(15_f32.to_radians())
                        * Quat::from_rotation_x((-10_f32).to_radians())
                        * Quat::from_rotation_z(5_f32.to_radians())),
                Vec3::new(0.32, -0.28, -0.62) + bob_offset,
            ),
            "placement rotation is yaw × pitch × roll below render-only sway"
        );
        assert_ne!(base_transform, higher_transform);
        assert!(
            (higher_transform.w_axis.y - base_transform.w_axis.y - 0.12).abs() <= 1.0e-6,
            "vertical placement changes camera-space height continuously",
        );
        assert_ne!(
            base_transform.x_axis.truncate(),
            absent.x_axis.truncate(),
            "authored placement rotation composes under sway"
        );
    }

    #[test]
    fn viewmodel_world_transform_keeps_shared_shader_positions_in_world_space() {
        let view = glam::camera::rh::view::look_at_mat4(
            Vec3::new(6.0, 2.0, 4.0),
            Vec3::new(5.0, 2.5, 3.0),
            Vec3::Y,
        );
        let placement = resolve_weapon_placement(None, None, None, None);
        let camera_space =
            viewmodel_camera_space_transform(Vec3::X, Vec3::ZERO, 0.0, 0.0, 0.0, &placement);
        let world = viewmodel_world_transform(view, Vec3::X, Vec3::ZERO, 0.0, 0.0, 0.0, &placement);
        let model_point = Vec3::new(0.1, 0.2, -0.3).extend(1.0);

        assert!(
            (view * world * model_point).distance(camera_space * model_point) < 1.0e-5,
            "world-space instance data must map back to authored camera-relative placement",
        );
        assert!(
            (world.w_axis.truncate() - camera_space.w_axis.truncate()).length() > 1.0,
            "shared shader world_position must not receive raw camera-space coordinates",
        );
    }

    #[test]
    fn stale_weapon_cooldown_slot_does_not_overwrite_local_decay() {
        let mut table = postretro_entities::SlotTable::new();
        table
            .get_mut("player.weaponCooldownMs")
            .expect("default player weapon cooldown slot exists")
            .value = Some(postretro_entities::SlotValue::Number(100.0));
        let mut registry = postretro_entities::EntityRegistry::new();
        let pawn = registry.spawn(postretro_entities::Transform::default());
        registry
            .set_component(
                pawn,
                postretro_foundation::PlayerMovementComponent::from_descriptor(
                    &minimal_player_descriptor(),
                ),
            )
            .unwrap();
        let weapon_id = registry.spawn(postretro_entities::Transform::default());
        let mut component = weapon::test_fixtures::weapon_component(
            postretro_foundation::ActivationTrigger::Press,
            100.0,
        );
        component.cooldown_remaining_ms = 72.0;
        registry.set_component(weapon_id, component).unwrap();
        let mut inventory = postretro_entities::components::inventory::Inventory::default();
        inventory.wieldables[0] = Some(weapon_id);
        registry.set_component(pawn, inventory).unwrap();
        let mut predicted = weapon::ClientPredictedShots::new();

        assert!(!reconcile_client_weapon_cooldown_from_slot_table(
            &mut predicted,
            &mut registry,
            &table,
            None
        ));
        assert_eq!(
            registry
                .get_component::<postretro_entities::components::weapon::WeaponComponent>(
                    weapon_id,
                )
                .unwrap()
                .cooldown_remaining_ms,
            72.0,
            "stale slot value must not reset locally-decayed cooldown"
        );

        assert!(reconcile_client_weapon_cooldown_from_slot_table(
            &mut predicted,
            &mut registry,
            &table,
            Some(0)
        ));
        assert_eq!(
            registry
                .get_component::<postretro_entities::components::weapon::WeaponComponent>(
                    weapon_id,
                )
                .unwrap()
                .cooldown_remaining_ms,
            100.0
        );
    }

    // Regression: an authoritative cooldown for A arrived after the client had
    // locally repointed to B and overwrote B's independent prediction state.
    #[test]
    fn correlated_cooldown_updates_pending_shot_weapon_after_local_switch() {
        let mut table = postretro_entities::SlotTable::new();
        table.get_mut("player.weaponCooldownMs").unwrap().value =
            Some(postretro_entities::SlotValue::Number(64.0));
        let mut registry = postretro_entities::EntityRegistry::new();
        let pawn = registry.spawn(postretro_entities::Transform::default());
        registry
            .set_component(
                pawn,
                postretro_foundation::PlayerMovementComponent::from_descriptor(
                    &minimal_player_descriptor(),
                ),
            )
            .unwrap();
        let weapon_a = registry.spawn(postretro_entities::Transform::default());
        let weapon_b = registry.spawn(postretro_entities::Transform::default());
        let mut component_a = weapon::test_fixtures::weapon_component(
            postretro_foundation::ActivationTrigger::Press,
            100.0,
        );
        component_a.cooldown_remaining_ms = 80.0;
        let mut component_b = weapon::test_fixtures::weapon_component(
            postretro_foundation::ActivationTrigger::Press,
            100.0,
        );
        component_b.cooldown_remaining_ms = 11.0;
        registry.set_component(weapon_a, component_a).unwrap();
        registry.set_component(weapon_b, component_b).unwrap();
        let mut inventory = postretro_entities::components::inventory::Inventory::default();
        inventory.wieldables[0] = Some(weapon_a);
        inventory.wieldables[1] = Some(weapon_b);
        inventory.active_slot = 1;
        registry.set_component(pawn, inventory).unwrap();

        let mut predicted = weapon::ClientPredictedShots::new();
        let shot_id = postretro_foundation::ShotId::from_parts(
            4,
            7,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        predicted.predict(
            shot_id,
            weapon_a,
            &weapon::ClientFireResolution {
                world_contacts: Vec::new(),
                fluid_splashes: Vec::new(),
                client_tick: 3,
                hits: Vec::new(),
                projectile_launch: None,
            },
            0.0,
            80.0,
            weapon::ClientPullPresentation::Fire,
        );

        assert!(reconcile_client_weapon_cooldown_from_slot_table(
            &mut predicted,
            &mut registry,
            &table,
            Some(0),
        ));
        assert_eq!(
            registry
                .get_component::<postretro_entities::components::weapon::WeaponComponent>(weapon_a,)
                .unwrap()
                .cooldown_remaining_ms,
            64.0
        );
        assert_eq!(
            registry
                .get_component::<postretro_entities::components::weapon::WeaponComponent>(weapon_b,)
                .unwrap()
                .cooldown_remaining_ms,
            11.0,
            "A's authoritative sample must not overwrite locally-active B"
        );

        let _ = predicted.apply_verdict(&mut registry, shot_id, false, false);
        assert_eq!(
            registry
                .get_component::<postretro_entities::components::weapon::WeaponComponent>(weapon_a,)
                .unwrap()
                .cooldown_remaining_ms,
            64.0,
            "A's fresh authority must also block its older predicted-shot rollback"
        );
    }

    pub(crate) fn minimal_player_descriptor() -> PlayerMovementDescriptor {
        PlayerMovementDescriptor {
            sounds: None,
            knockback: Default::default(),
            capsule: CapsuleParams {
                radius: 0.4,
                half_height: 0.8,
                eye_height: 0.5,
                spacing_radius: None,
            },
            ground: GroundParams {
                speed: SpeedParams {
                    walk: 7.0,
                    run: 11.0,
                    crouch: 3.0,
                },
                accel: 10.0,
                step_height: 0.3,
                max_slope: 45.0,
                friction: GroundParams::DEFAULT_FRICTION,
                stop_speed: GroundParams::DEFAULT_STOP_SPEED,
            },
            air: AirParams {
                forward_steer: 0.0,
                accel: 0.7,
                max_control_speed: 0.5,
                bunny_hop: false,
                jumps: 0,
                jump_velocity: 5.5,
                jump_ceiling: 0.0,
            },
            fall: FallParams {
                terminal_velocity: 40.0,
            },
            stuck_stop_enabled: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_ENABLED,
            stuck_stop_threshold: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_THRESHOLD,
            dash: None,
            forgiveness: Some(ForgivenessParams {
                coyote_ms: 0.0,
                jump_buffer_ms: 0.0,
            }),
            crouch: None,
            slide: None,
            swim: None,
            vault: None,
            view_feel: None,
        }
    }

    #[test]
    fn o45_cursor_occupancy_reads_the_local_inventory_from_the_prior_frame() {
        use postretro_entities::components::inventory::Inventory;
        use postretro_entities::{EntityRegistry, Transform};
        use postretro_foundation::PlayerMovementComponent;

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        registry
            .set_component(
                pawn,
                PlayerMovementComponent::from_descriptor(&minimal_player_descriptor()),
            )
            .unwrap();
        registry.mark_local_player_pawn(pawn).unwrap();
        let first = registry.spawn(Transform::default());
        let third = registry.spawn(Transform::default());
        registry
            .set_component(
                first,
                weapon::test_fixtures::weapon_component(
                    postretro_foundation::ActivationTrigger::Press,
                    100.0,
                ),
            )
            .unwrap();
        registry
            .set_component(
                third,
                weapon::test_fixtures::weapon_component(
                    postretro_foundation::ActivationTrigger::Press,
                    100.0,
                ),
            )
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(first);
        inventory.wieldables[2] = Some(third);
        registry.set_component(pawn, inventory).unwrap();

        let (occupied, active) = local_wieldable_occupancy(&registry);
        assert_eq!(active, Some(0));
        assert_eq!(
            occupied,
            [
                true, false, true, false, false, false, false, false, false, false
            ]
        );
    }

    #[test]
    fn ui_button_action_classifier_reserves_ui_actions_before_named_reactions() {
        assert_eq!(
            classify_ui_button_action(postretro_ui::actions::COMMIT_TEXT_ENTRY_ACTION),
            UiButtonAction::CommitTextEntry
        );
        assert_eq!(
            classify_ui_button_action(postretro_ui::actions::CLOSE_DIALOG_ACTION),
            UiButtonAction::CloseDialog
        );
        assert_eq!(
            classify_ui_button_action(postretro_ui::actions::EXIT_TO_DESKTOP_ACTION),
            UiButtonAction::ExitToDesktop
        );
        assert_eq!(
            classify_ui_button_action(postretro_ui::actions::QUIT_TO_MENU_ACTION),
            UiButtonAction::QuitToMenu
        );
        assert_eq!(
            classify_ui_button_action("resumeGame"),
            UiButtonAction::NamedReaction,
            "ordinary button names must keep the named-reaction route",
        );
    }

    #[test]
    fn frontend_return_requests_enqueue_unload_then_optional_backdrop_load() {
        assert_eq!(frontend_return_requests(None), vec![LevelRequest::Unload]);

        let frontend = Frontend {
            menu_tree: "mainMenu".to_string(),
            background_level: Some("menuBackdrop".to_string()),
            camera: MenuCamera {
                position: [0.0, 0.0, 0.0],
                yaw: 0.0,
                pitch: 0.0,
            },
        };
        assert_eq!(
            frontend_return_requests(Some(&frontend)),
            vec![
                LevelRequest::Unload,
                LevelRequest::Load(LevelSource::Catalog("menuBackdrop".to_string())),
            ]
        );
    }

    #[test]
    fn gameplay_snapshot_uses_neutral_input_while_ui_captures() {
        let mut latch = input::GameplayInputLatch::new();

        let mut keyboard = InputSystem::new(default_bindings());
        keyboard.handle_keyboard_event(winit::keyboard::KeyCode::Space, true);
        let pressed_before_capture = keyboard.snapshot();
        assert!(
            latch
                .snapshot_for_ticks(&pressed_before_capture, 0)
                .is_none(),
            "zero-tick frame latches a jump press for the next gameplay tick",
        );

        let mut gamepad = InputSystem::new(default_bindings());
        gamepad.set_gamepad_axis(gilrs::Axis::LeftStickY, -1.0);
        gamepad.set_physical_input(
            input::PhysicalInput::GamepadButton(gilrs::Button::South),
            true,
        );
        let captured_raw_snapshot = gamepad.snapshot();

        let captured_snapshot =
            gameplay_snapshot_for_capture_state(&mut latch, &captured_raw_snapshot, 1, true)
                .expect("simulation still ticks while UI captures");
        assert_eq!(
            captured_snapshot.axis_value(Action::MoveForward),
            0.0,
            "capturing UI gates gamepad movement from gameplay",
        );
        assert_eq!(
            captured_snapshot.button(Action::Jump),
            ButtonState::Inactive,
            "capturing UI gates gamepad confirm from gameplay jump",
        );

        let after_capture = gameplay_snapshot_for_capture_state(
            &mut latch,
            &input::ActionSnapshot::neutral(),
            1,
            false,
        )
        .expect("gameplay resumes with a tick");
        assert_eq!(
            after_capture.button(Action::Jump),
            ButtonState::Inactive,
            "capture clears any previously latched button edge so it cannot replay after close",
        );
    }

    #[test]
    fn gameplay_snapshot_stays_neutral_on_gamepad_pause_close_frame() {
        use postretro_ui::descriptor::{
            Align, AnchoredTree, CaptureMode, ContainerWidget, SpacingValue, Widget,
        };
        use postretro_ui::layout::Anchor;
        use postretro_ui::modal_stack::{ModalStack, ScopeTier};

        fn capturing_tree() -> AnchoredTree {
            AnchoredTree {
                anchor: Anchor::Center,
                offset: [0.0, 0.0],
                root: Widget::VStack(ContainerWidget {
                    gap: SpacingValue::Literal(0.0),
                    padding: SpacingValue::Literal(0.0),
                    align: Align::Start,
                    width: None,
                    scroll: None,
                    fill: None,
                    border: None,
                    id: None,
                    focus_neighbors: Default::default(),
                    focus: None,
                    local_state: None,
                    visible_when: None,
                    role: None,
                    children: Vec::new(),
                }),
                capture_mode: CaptureMode::Capture,
                initial_focus: Some("pauseResume".to_string()),
                text_entry_target: None,
                accessible_name: None,
                role: None,
                restore_on_return: None,
                background: None,
            }
        }

        let mut stack = ModalStack::new();
        stack.registry_mut().register(
            postretro_ui::demo::PAUSE_MENU_NAME,
            capturing_tree(),
            ScopeTier::Engine,
            false,
        );
        stack.push_named(postretro_ui::demo::PAUSE_MENU_NAME, None);
        let ui_captured_gameplay_at_frame_start =
            stack.top_capture_mode() == postretro_ui::descriptor::CaptureMode::Capture;

        let routed = route_ui_button_action(postretro_ui::actions::CLOSE_DIALOG_ACTION, &mut stack);
        assert_eq!(routed, UiButtonAction::CloseDialog);
        assert!(
            stack.is_empty(),
            "Resume closes the pause menu before gameplay snapshots are selected",
        );
        assert_ne!(
            stack.top_capture_mode(),
            postretro_ui::descriptor::CaptureMode::Capture,
            "the post-pop stack alone would no longer gate gameplay",
        );

        let mut input_system = InputSystem::new(default_bindings());
        input_system.set_gamepad_axis(gilrs::Axis::LeftStickY, -1.0);
        input_system.set_physical_input(
            input::PhysicalInput::GamepadButton(gilrs::Button::South),
            true,
        );
        input_system.set_physical_input(
            input::PhysicalInput::GamepadButton(gilrs::Button::East),
            true,
        );

        let mut latch = input::GameplayInputLatch::new();
        let frame_snapshot = input_system.snapshot();
        let gameplay_snapshot = gameplay_snapshot_for_capture_state(
            &mut latch,
            &frame_snapshot,
            1,
            gameplay_capture_gate_for_frame(ui_captured_gameplay_at_frame_start, &stack),
        )
        .expect("simulation still ticks on the pause-menu close frame");

        // Regression: gamepad Resume/Cancel that closed a capturing pause menu
        // leaked through as Jump/Dash on the same gameplay frame.
        assert_eq!(gameplay_snapshot.axis_value(Action::MoveForward), 0.0);
        assert_eq!(
            gameplay_snapshot.button(Action::Jump),
            ButtonState::Inactive
        );
        assert_eq!(
            gameplay_snapshot.button(Action::Dash),
            ButtonState::Inactive
        );
    }

    #[test]
    fn menu_camera_pose_hold_replaces_interpolation_endpoints() {
        let mut camera = Camera::new(Vec3::new(10.0, 20.0, 30.0), 1.0, 0.5);
        let mut frame_timing =
            FrameTiming::new(InterpolableState::new(Vec3::new(10.0, 20.0, 30.0)));
        frame_timing.push_state(InterpolableState::new(Vec3::new(100.0, 200.0, 300.0)));
        let pose = MenuCamera {
            position: [4.0, 2.0, 8.0],
            yaw: -0.6,
            pitch: -0.1,
        };

        apply_menu_camera_pose(&mut camera, &mut frame_timing, &pose);

        assert_eq!(camera.position, Vec3::new(4.0, 2.0, 8.0));
        assert_eq!(camera.yaw, -0.6);
        assert_eq!(camera.pitch, -0.1);
        assert_eq!(
            frame_timing.interpolated_state().position,
            Vec3::new(4.0, 2.0, 8.0),
            "render interpolation must not blend from the player spawn after the menu pose is reapplied",
        );
    }

    #[test]
    fn frontend_root_remains_active_for_camera_hold_under_a_submenu() {
        use postretro_ui::modal_stack::{ModalStack, ScopeTier};

        let mut stack = ModalStack::new();
        let tree = postretro_ui::demo::build_frontend_menu_descriptor();
        stack
            .registry_mut()
            .register("frontend.menuTree", tree.clone(), ScopeTier::Mod, false);
        stack
            .registry_mut()
            .register("frontend.options", tree, ScopeTier::Mod, false);
        stack.push_named("frontend.menuTree", None);
        stack.push_named("frontend.options", None);

        assert_eq!(stack.active_name(), Some("frontend.options"));
        assert!(
            frontend_root_is_pushed(&stack, "frontend.menuTree"),
            "a pushed frontend submenu must not release the frontend camera hold",
        );

        stack.clear_pushed();
        assert!(!frontend_root_is_pushed(&stack, "frontend.menuTree"));
    }

    // Regression: a late frontend camera hold inherited the prior rider's mover yaw residual.
    #[test]
    fn frontend_render_eye_uses_authored_camera_without_retained_mover_yaw() {
        use postretro_ui::modal_stack::ScopeTier;

        let mut app = crate::startup::lifecycle::tests::test_app();
        app.camera.yaw = 0.3;
        app.mover_yaw_carry_ground = postretro_foundation::GroundRef::Mover(7);
        app.kinematic_mover_tick_states = mover_yaw_states(true, Quat::from_rotation_y(0.4));
        let gameplay_aim = app.presented_aim_pose(0.5);
        assert!((app.render_aim_pose(gameplay_aim).yaw - 0.5).abs() < 1.0e-5);

        let menu_position = Vec3::new(4.0, 2.0, 8.0);
        {
            let session = app.session.as_mut().unwrap();
            session.frontend = Some(Frontend {
                menu_tree: "frontend.menuTree".to_string(),
                background_level: None,
                camera: MenuCamera {
                    position: menu_position.to_array(),
                    yaw: -0.6,
                    pitch: -0.1,
                },
            });
            let tree = postretro_ui::demo::build_frontend_menu_descriptor();
            session.modal_stack.registry_mut().register(
                "frontend.menuTree",
                tree.clone(),
                ScopeTier::Mod,
                false,
            );
            session.modal_stack.registry_mut().register(
                "frontend.options",
                tree,
                ScopeTier::Mod,
                false,
            );
            session.modal_stack.push_named("frontend.menuTree", None);
            session.modal_stack.push_named("frontend.options", None);
        }
        // Same late App boundary as rendering after post-loop reaction drains.
        app.apply_frontend_menu_camera_pose_if_present();
        let held_aim = app.render_aim_pose(gameplay_aim);
        let eye = frame_eye::assemble_frame_eye(
            held_aim.frame_eye_inputs(
                app.camera.aspect(),
                crate::camera::HFOV,
                None,
                &[],
                0.0,
                1.0,
            ),
            frame_eye::ViewFeelTracking {
                state: &mut app.view_feel_state,
                followed_pawn: &mut app.view_feel_followed_pawn,
                descriptor: &mut app.view_feel_descriptor,
            },
        );
        let (authored_eye, authored_forward) = Camera::new(menu_position, -0.6, -0.1).aim_ray();
        assert!(eye.camera.eye_position.distance(authored_eye) < 1.0e-5);
        assert!(eye.camera.forward.distance(authored_forward) < 1.0e-5);
        assert_eq!(
            app.mover_yaw_carry_ground,
            postretro_foundation::GroundRef::Mover(7)
        );
        assert!(
            (app.presented_aim_pose(0.5).yaw - held_aim.yaw).abs() > 0.1,
            "retained mover carry would visibly rotate the held frontend camera"
        );
    }

    #[test]
    fn sim_catchup_pushes_interpolation_state_per_tick() {
        use std::cell::RefCell;

        use std::rc::Rc;

        use crate::collision::CollisionWorld;
        use postretro_entities::{EntityRegistry, Transform};
        use postretro_foundation::PlayerMovementComponent;

        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let descriptor = minimal_player_descriptor();
        let start_position = Vec3::new(
            0.0,
            descriptor.capsule.half_height + descriptor.capsule.radius + 0.5,
            0.0,
        );
        {
            let mut registry = registry.borrow_mut();
            let player = registry.spawn(Transform {
                position: start_position,
                ..Transform::default()
            });
            registry
                .set_component(
                    player,
                    PlayerMovementComponent::from_descriptor(&descriptor),
                )
                .expect("player movement component attaches to spawned entity");
        }

        let mut camera = Camera::new(
            start_position + Vec3::new(0.0, descriptor.capsule.eye_height, 0.0),
            0.0,
            0.0,
        );
        let mut frame_timing = FrameTiming::new(InterpolableState::new(camera.position));
        let initial = frame_timing.current_state.position;
        let world = CollisionWorld::new();
        let hit_zones = scripting_systems::hit_zones::HitZoneStore::new();
        let mut progress = ProgressTracker::new();
        let mut ai_runtime = postretro_ai::AiRuntime::new();
        let mover_colliders = Vec::new();
        let mut mover_states = kinematic_mover::MoverTickStateTable::default();
        let remote_inputs = Vec::new();
        let command = sim::SimCommand {
            attack_mode_selector: Default::default(),
            attack_mode_press: None,
            assist_held: false,
            input_tick: 0,
            secondary_button: postretro_sim::weapon::FireButtonState {
                pressed: false,
                active: false,
            },
            activation: postretro_foundation::ActivationInput::default(),
            movement: movement::MovementInput {
                wish_dir: glam::Vec2::ZERO,
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                facing_yaw: 0.0,
                facing_pitch: 0.0,
                use_pressed: false,
                drop_pressed: false,
            },
            fire_button: weapon::FireButtonState {
                pressed: false,
                active: false,
            },
            reload: false,
            firing_slot: 0,
            select_slot: None,
            use_pressed: false,
            drop_pressed: false,
        };

        let mut pushed_states = Vec::new();
        for input_tick in 0..2 {
            let command = sim::SimCommand {
                input_tick,
                ..command.clone()
            };
            let _events = sim::simulate_tick(
                registry.clone(),
                &world,
                &hit_zones,
                None,
                postretro_collision::EnvironmentView::level_only(-9.81),
                None,
                0.0,
                &mut progress,
                postretro_ai::tick_runner!(&mut ai_runtime),
                &mover_colliders,
                &mut mover_states,
                &remote_inputs,
                &command,
                |registry| {
                    follow_camera_to_local_pawn(&mut camera, &registry.borrow(), Vec3::ZERO);
                    build_post_movement_command(&camera)
                },
                TICK_DURATION.as_secs_f32(),
                None,
                |_| {},
            );
            frame_timing.push_state(InterpolableState::new(camera.position));
            pushed_states.push(frame_timing.current_state.position);
        }

        assert_eq!(pushed_states.len(), 2);
        assert_ne!(pushed_states[0], initial);
        assert_ne!(
            pushed_states[1], pushed_states[0],
            "catch-up frames must push interpolation state after each simulated tick",
        );
        assert_eq!(
            frame_timing.previous_state.position, pushed_states[0],
            "the second push must shift the first tick's camera state into previous_state",
        );
    }

    // Regression: separate frame accumulators reordered catch-up weapon and reload events.
    #[test]
    fn catch_up_weapon_script_events_preserve_tick_order_and_same_tick_fire_order() {
        let pawn = postretro_entities::EntityId::from_raw(1);
        let from_pawn = |address| postretro_sim::emission::WeaponEmission {
            sounds: None,
            action: None,
            shot_id: None,
            address,
            emitter: postretro_sim::emission::Emitter::Entity {
                id: pawn,
                origin: Vec3::ZERO,
            },
            weapon: None,
        };
        let mut pending = Vec::new();

        append_tick_weapon_script_events(
            &mut pending,
            Vec::new(),
            vec![from_pawn("reload_started")],
        );
        append_tick_weapon_script_events(
            &mut pending,
            vec![from_pawn("activate")],
            vec![from_pawn("reload_cancelled")],
        );

        assert_eq!(
            pending
                .iter()
                .map(|emission| emission.address)
                .collect::<Vec<_>>(),
            vec!["reload_started", "activate", "reload_cancelled"],
        );
    }

    #[test]
    fn mover_sound_event_drain_maps_authored_name_and_executes_play_sound() {
        use crate::scripting_systems::system_reactions::register_system_reaction_primitives;
        use postretro_entities::{
            DataRegistry, EntityRegistry, KinematicMoverComponent, KinematicMoverConfig,
            KinematicMoverMode, NamedReaction, PrimitiveDescriptor, ReactionDescriptor,
        };
        use postretro_scripting_core::reaction_registry::{
            ReactionPrimitiveRegistry, SystemReactionRegistry,
        };
        use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;

        let mut registry = EntityRegistry::new();
        let mover_entity = registry.spawn(Transform::default());
        let mut mover = KinematicMoverComponent::new(
            17,
            KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO, Vec3::X],
                waypoint_names: vec!["closed".to_string(), "open".to_string()],
                speed_mps: 1.0,
                wait_ms: 0.0,
                mode: KinematicMoverMode::PingPong,
                started: true,
                spin_axis: Vec3::ZERO,
                initial_spin_rate_rad_s: 0.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        );
        mover.open_event = Some("door.open".to_string());
        registry
            .set_component(mover_entity, mover)
            .expect("mover fixture attaches");

        let mut movers = runtime_movers::KinematicMoverRenderCollector::new();
        let mut scene = sound_events::AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let event_names: Vec<String> = sound_events::resolve_mover_edges(
            &[
                (kinematic_mover::MoverEventKind::Opened, 17),
                (kinematic_mover::MoverEventKind::Closed, 17),
            ],
            &mut scene,
        )
        .into_iter()
        .filter_map(|edge| edge.address)
        .collect();
        assert_eq!(event_names, vec!["door.open"]);

        let script_ctx = ScriptCtx::new();
        let mut data_registry = DataRegistry::new();
        data_registry.populate_level(
            vec![NamedReaction {
                name: "door.open".to_string(),
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: "playSound".to_string(),
                    target: None,
                    kind: None,
                    tag: None,
                    on_complete: None,
                    args: serde_json::json!({ "sound": "door_open", "bus": "sfx" }),
                }),
            }],
            Vec::new(),
            &[],
        );
        let sequence_registry = SequencedPrimitiveRegistry::new();
        let reaction_registry = ReactionPrimitiveRegistry::new();
        let mut system_registry = SystemReactionRegistry::new();
        register_system_reaction_primitives(&mut system_registry);

        // Regression: the ordinary post-tick drain only collects chained names;
        // it does not execute the `playSound` primitive.
        assert!(fire_named_event("door.open", &data_registry).is_empty());
        assert!(script_ctx.system_commands.take().is_empty());

        drain_named_events_with_sequences(
            event_names.iter().map(|name| (name, None)),
            postretro_entities::FireOrigin::EveryMachine(
                postretro_entities::MachineSource::HostMirrored,
            ),
            &data_registry,
            &sequence_registry,
            &reaction_registry,
            &system_registry,
            &script_ctx,
        );
        assert_eq!(
            script_ctx.system_commands.take(),
            vec![SystemReactionCommand::PlaySound {
                audience: None,
                sound: "door_open".to_string(),
                bus: Some("sfx".to_string()),
                at: None,
            }],
            "mover events must use the executing dispatch path so the audio drain receives playSound"
        );
    }

    // The post-tick drain publishes each event's emitter, so an anchored
    // reaction plays there; the same address fired with no emitter plays nothing.
    #[test]
    fn named_event_drain_publishes_emitters_to_anchored_reactions() {
        use crate::scripting_systems::system_reactions::register_system_reaction_primitives;
        use postretro_entities::{
            DataRegistry, NamedReaction, PrimitiveDescriptor, ReactionDescriptor,
        };
        use postretro_scripting_core::reaction_registry::{
            ReactionPrimitiveRegistry, SystemReactionRegistry,
        };
        use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;

        let script_ctx = ScriptCtx::new();
        let mut data_registry = DataRegistry::new();
        data_registry.populate_level(
            vec![NamedReaction {
                name: "activate".to_string(),
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: "playSound".to_string(),
                    target: None,
                    kind: None,
                    tag: None,
                    on_complete: None,
                    args: serde_json::json!({
                        "sound": "sfx/shot",
                        "at": postretro_entities::EMITTER_AT_TOKEN,
                    }),
                }),
            }],
            Vec::new(),
            &[],
        );
        let mut system_registry = SystemReactionRegistry::new();
        register_system_reaction_primitives(&mut system_registry);
        let emitter = postretro_entities::Emitter::Entity {
            id: postretro_entities::EntityId::from_raw(9),
            origin: Vec3::new(0.0, 1.5, 0.0),
        };

        drain_named_events_with_sequences(
            [("activate", Some(emitter.clone())), ("activate", None)],
            postretro_entities::FireOrigin::EveryMachine(
                postretro_entities::MachineSource::HostMirrored,
            ),
            &data_registry,
            &SequencedPrimitiveRegistry::new(),
            &ReactionPrimitiveRegistry::new(),
            &system_registry,
            &script_ctx,
        );
        assert_eq!(
            script_ctx.system_commands.take(),
            vec![SystemReactionCommand::PlaySound {
                audience: None,
                sound: "sfx/shot".to_string(),
                bus: None,
                at: Some(emitter),
            }],
            "only the emitter-bearing fire plays",
        );
    }

    // Row 27: the fixture's `door.open` (`playSound("fixtures/door_open", { at:
    // on.emitter })`, lowered as its scripting-core test pins) hands audio one
    // request, anchored at the door's bounds center.
    #[test]
    fn door_open_fixture_hands_audio_one_request_at_the_bounds_center() {
        use crate::runtime_movers::tests::{mover, single_cell_world};
        use crate::scripting_systems::system_reactions::register_system_reaction_primitives;
        use postretro_entities::{
            DataRegistry, KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode,
            NamedReaction, PrimitiveDescriptor, ReactionDescriptor,
        };
        use postretro_level_loader::KinematicGeometry;
        use postretro_scripting_core::reaction_registry::{
            ReactionPrimitiveRegistry, SystemReactionRegistry,
        };
        use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;

        let script_ctx = ScriptCtx::new();
        let door = {
            let mut registry = script_ctx.registry.borrow_mut();
            let door = registry.spawn(Transform {
                position: Vec3::new(10.0, 0.0, 0.0),
                ..Transform::default()
            });
            let mut component = KinematicMoverComponent::new(
                7,
                KinematicMoverConfig {
                    waypoints: vec![Vec3::ZERO, Vec3::X],
                    waypoint_names: vec!["closed".to_string(), "open".to_string()],
                    speed_mps: 1.0,
                    wait_ms: 0.0,
                    mode: KinematicMoverMode::PingPong,
                    started: true,
                    spin_axis: Vec3::ZERO,
                    initial_spin_rate_rad_s: 0.0,
                    spin_accel_rad_s2: 0.0,
                    carry_yaw: false,
                },
            );
            component.open_event = Some("door.open".to_string());
            registry.set_component(door, component).unwrap();
            door
        };
        let mut data_registry = DataRegistry::new();
        data_registry.populate_level(
            vec![NamedReaction {
                name: "door.open".to_string(),
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: "playSound".to_string(),
                    target: None,
                    kind: None,
                    tag: None,
                    on_complete: None,
                    args: serde_json::json!({ "sound": "fixtures/door_open", "at": "@emitter" }),
                }),
            }],
            Vec::new(),
            &[],
        );
        let mut system_registry = SystemReactionRegistry::new();
        register_system_reaction_primitives(&mut system_registry);
        let world = single_cell_world(KinematicGeometry {
            movers: vec![mover(1)],
            waypoints: Vec::new(),
        });
        let mut movers = runtime_movers::KinematicMoverRenderCollector::new();

        // The frame resolves the door edge to its address and emitter.
        let edges = {
            let registry = script_ctx.registry.borrow();
            let mut scene = sound_events::AnchorScene {
                registry: &registry,
                world: Some(&world),
                movers: &mut movers,
            };
            sound_events::resolve_mover_edges(
                &[(kinematic_mover::MoverEventKind::Opened, 7)],
                &mut scene,
            )
        };
        let [edge] = edges.as_slice() else {
            panic!("one door edge, got {edges:?}");
        };
        drain_named_events_with_sequences(
            [(
                edge.address.clone().unwrap(),
                Some(postretro_entities::Emitter::Entity {
                    id: edge.emitter,
                    origin: edge.point.unwrap_or_default(),
                }),
            )],
            postretro_entities::FireOrigin::EveryMachine(
                postretro_entities::MachineSource::HostMirrored,
            ),
            &data_registry,
            &SequencedPrimitiveRegistry::new(),
            &ReactionPrimitiveRegistry::new(),
            &system_registry,
            &script_ctx,
        );
        let commands = script_ctx.system_commands.take();
        let [
            SystemReactionCommand::PlaySound {
                sound,
                bus,
                at: Some(emitter),
                ..
            },
        ] = commands.as_slice()
        else {
            panic!("one anchored playSound, got {commands:?}");
        };
        assert_eq!(
            (sound.as_str(), bus.as_deref()),
            ("fixtures/door_open", None)
        );

        // The drain places the anchor as `dispatch_system_commands` does.
        let registry = script_ctx.registry.borrow();
        let mut scene = sound_events::AnchorScene {
            registry: &registry,
            world: Some(&world),
            movers: &mut movers,
        };
        assert_eq!(
            scene.sound_anchor(emitter),
            postretro_audio::SoundAnchor::Entity {
                key: u64::from(door.to_raw()),
                point: [10.5, 0.5, 0.0],
            },
            "anchored at the door's world bounds center",
        );
    }

    // A descriptor sound and a reaction addressed to the same event both play;
    // neither suppresses the other.
    #[test]
    fn descriptor_sound_and_reaction_both_play_for_one_event() {
        use crate::scripting_systems::system_reactions::register_system_reaction_primitives;
        use postretro_entities::{
            DataRegistry, NamedReaction, PrimitiveDescriptor, ReactionDescriptor,
        };
        use postretro_scripting_core::reaction_registry::{
            ReactionPrimitiveRegistry, SystemReactionRegistry,
        };
        use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;

        let script_ctx = ScriptCtx::new();
        let pawn = script_ctx.registry.borrow_mut().spawn(Transform::default());
        let weapon: postretro_foundation::WeaponDescriptor = serde_json::from_value(serde_json::json!({
            "damage": 5.0, "range": 50.0, "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },  "resolution": "hitscan",
            "sounds": { "fire": "sfx/pistol_fire" }
        }))
        .expect("weapon parses");
        let table = sound_events::DescriptorSoundTable::build(&[
            postretro_entities::EntityTypeDescriptor {
                life_states: None,
                ghost: false,
                faction: None,
                tolerance: None,
                canonical_name: Some("pistol".to_string()),
                inventory: None,
                light: None,
                emitter: None,
                movement: None,
                weapon: Some(weapon),
                touchable: None,
                mesh: None,
                health: None,
                behavior: None,
                equipment: None,
            },
        ]);
        let emission = postretro_sim::emission::WeaponEmission {
            sounds: None,
            action: None,
            shot_id: None,
            address: "activate",
            emitter: postretro_sim::emission::entity_emitter(&script_ctx.registry.borrow(), pawn),
            weapon: Some("pistol".to_string()),
        };

        let descriptor_sound = {
            let registry = script_ctx.registry.borrow();
            let mut movers = runtime_movers::KinematicMoverRenderCollector::new();
            let mut scene = sound_events::AnchorScene {
                registry: &registry,
                world: None,
                movers: &mut movers,
            };
            sound_events::weapon_emission_sound(&table, &emission, &mut scene)
        };
        assert_eq!(
            descriptor_sound.map(|request| request.sound).as_deref(),
            Some("sfx/pistol_fire"),
        );

        let mut data_registry = DataRegistry::new();
        data_registry.populate_level(
            vec![NamedReaction {
                name: "activate".to_string(),
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: "playSound".to_string(),
                    target: None,
                    kind: None,
                    tag: None,
                    on_complete: None,
                    args: serde_json::json!({ "sound": "sfx/brass" }),
                }),
            }],
            Vec::new(),
            &[],
        );
        let mut system_registry = SystemReactionRegistry::new();
        register_system_reaction_primitives(&mut system_registry);
        drain_named_events_with_sequences(
            [(emission.address, Some(emission.emitter.clone()))],
            postretro_entities::FireOrigin::EveryMachine(
                postretro_entities::MachineSource::HostMirrored,
            ),
            &data_registry,
            &SequencedPrimitiveRegistry::new(),
            &ReactionPrimitiveRegistry::new(),
            &system_registry,
            &script_ctx,
        );
        assert_eq!(
            script_ctx.system_commands.take(),
            vec![SystemReactionCommand::PlaySound {
                audience: None,
                sound: "sfx/brass".to_string(),
                bus: None,
                at: None,
            }],
            "the reaction plays as well",
        );
    }

    // Regression: movement, AI, and weapon event drains used the legacy named
    // dispatcher, which did not execute Sequence bodies at all.
    #[test]
    fn post_tick_named_event_batch_executes_waits_and_returns_fire_chains() {
        use crate::scripting_systems::reaction_scheduler::{
            ReactionScheduler, register_reaction_control_primitives,
        };
        use crate::scripting_systems::system_reactions::register_system_reaction_primitives;
        use postretro_entities::{
            DataRegistry, NamedReaction, PrimitiveDescriptor, ReactionDescriptor, SequenceStep,
            SequenceTarget,
        };
        use postretro_scripting_core::reaction_registry::{
            ReactionPrimitiveRegistry, SystemReactionRegistry,
        };
        use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;

        let script_ctx = ScriptCtx::new();
        let scheduler = ReactionScheduler::default();
        scheduler.set_role(crate::scripting_systems::reaction_scheduler::SchedulerRole::Host);
        let mut sequence_registry = SequencedPrimitiveRegistry::new();
        register_reaction_control_primitives(&mut sequence_registry, scheduler.clone());
        let reaction_registry = ReactionPrimitiveRegistry::new();
        let mut system_registry = SystemReactionRegistry::new();
        register_system_reaction_primitives(&mut system_registry);

        let source_reactions =
            ["movementEvent", "aiEvent", "weaponEvent"]
                .into_iter()
                .map(|name| NamedReaction {
                    name: name.to_string(),
                    descriptor: ReactionDescriptor::Sequence(vec![
                        SequenceStep {
                            id: SequenceTarget::Fire,
                            primitive: "fire".to_string(),
                            args: serde_json::json!({ "event": "postTickTarget" }),
                        },
                        SequenceStep {
                            id: SequenceTarget::Wait,
                            primitive: "wait".to_string(),
                            args: serde_json::json!({
                                "durationMs": 17.0,
                                "interruptible": false
                            }),
                        },
                    ]),
                });
        let mut reactions: Vec<_> = source_reactions.collect();
        reactions.push(NamedReaction {
            name: "postTickTarget".to_string(),
            descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                primitive: "playSound".to_string(),
                target: None,
                kind: None,
                tag: None,
                on_complete: None,
                args: serde_json::json!({ "sound": "event_chain", "bus": "sfx" }),
            }),
        });
        let mut data_registry = DataRegistry::new();
        data_registry.populate_level(reactions, Vec::new(), &[]);

        let chained = drain_named_events_with_sequences(
            ["movementEvent", "aiEvent", "weaponEvent"].map(|name| (name, None)),
            postretro_entities::FireOrigin::EveryMachine(
                postretro_entities::MachineSource::HostMirrored,
            ),
            &data_registry,
            &sequence_registry,
            &reaction_registry,
            &system_registry,
            &script_ctx,
        );
        assert_eq!(
            scheduler.pending_len(),
            3,
            "all three named sources reach the shared wait enrollment arm"
        );
        assert_eq!(
            chained,
            vec![
                (
                    "postTickTarget".to_string(),
                    postretro_entities::FireOrigin::EveryMachine(
                        postretro_entities::MachineSource::HostMirrored
                    )
                ),
                (
                    "postTickTarget".to_string(),
                    postretro_entities::FireOrigin::EveryMachine(
                        postretro_entities::MachineSource::HostMirrored
                    )
                ),
                (
                    "postTickTarget".to_string(),
                    postretro_entities::FireOrigin::EveryMachine(
                        postretro_entities::MachineSource::HostMirrored
                    )
                ),
            ],
            "each source contributes its fire target to the shared deferred batch"
        );

        dispatch_deferred_named_events_with_sequences(
            chained,
            &data_registry,
            &sequence_registry,
            &reaction_registry,
            &system_registry,
            &script_ctx,
        );
        assert_eq!(
            script_ctx.system_commands.take(),
            vec![
                SystemReactionCommand::PlaySound {
                    audience: None,
                    sound: "event_chain".to_string(),
                    bus: Some("sfx".to_string()),
                    at: None,
                },
                SystemReactionCommand::PlaySound {
                    audience: None,
                    sound: "event_chain".to_string(),
                    bus: Some("sfx".to_string()),
                    at: None,
                },
                SystemReactionCommand::PlaySound {
                    audience: None,
                    sound: "event_chain".to_string(),
                    bus: Some("sfx".to_string()),
                    at: None,
                },
            ],
            "the existing deferred dispatcher executes every chained target"
        );
    }

    #[test]
    fn camera_follow_does_not_fallback_when_marked_movement_pawn_lacks_transform() {
        use postretro_entities::{EntityRegistry, Transform};
        use postretro_foundation::PlayerMovementComponent;

        let mut registry = EntityRegistry::new();
        let descriptor = minimal_player_descriptor();
        let marked = registry.spawn(Transform {
            position: Vec3::new(1.0, 2.0, 3.0),
            ..Transform::default()
        });
        registry
            .set_component(
                marked,
                PlayerMovementComponent::from_descriptor(&descriptor),
            )
            .expect("marked pawn receives movement");
        registry
            .remove_component::<Transform>(marked)
            .expect("test strips transform from marked pawn");
        registry.mark_local_player_pawn(marked).unwrap();

        let fallback = registry.spawn(Transform {
            position: Vec3::new(50.0, 0.0, 0.0),
            ..Transform::default()
        });
        registry
            .set_component(
                fallback,
                PlayerMovementComponent::from_descriptor(&descriptor),
            )
            .expect("fallback pawn receives movement");

        let mut camera = Camera::new(Vec3::new(9.0, 8.0, 7.0), 0.0, 0.0);

        assert_eq!(
            followed_player_pawn(&registry),
            Some(marked),
            "valid marked movement pawn remains selected even without transform"
        );
        follow_camera_to_local_pawn(&mut camera, &registry, Vec3::ZERO);
        let post = build_post_movement_command(&camera);

        assert_eq!(
            camera.position,
            Vec3::new(9.0, 8.0, 7.0),
            "camera must not silently follow a different pawn"
        );
        assert_eq!(
            post.aim_origin, camera.position,
            "aim resolves from the unchanged camera when selected pawn lacks transform"
        );
    }

    #[test]
    fn camera_follow_no_marker_fallback_does_not_skip_transformless_first_pawn() {
        use postretro_entities::{EntityRegistry, Transform};
        use postretro_foundation::PlayerMovementComponent;

        let mut registry = EntityRegistry::new();
        let descriptor = minimal_player_descriptor();
        let first = registry.spawn(Transform {
            position: Vec3::new(1.0, 2.0, 3.0),
            ..Transform::default()
        });
        registry
            .set_component(first, PlayerMovementComponent::from_descriptor(&descriptor))
            .expect("first pawn receives movement");
        registry
            .remove_component::<Transform>(first)
            .expect("test strips transform from first pawn");

        let fallback = registry.spawn(Transform {
            position: Vec3::new(50.0, 0.0, 0.0),
            ..Transform::default()
        });
        registry
            .set_component(
                fallback,
                PlayerMovementComponent::from_descriptor(&descriptor),
            )
            .expect("fallback pawn receives movement");

        let mut camera = Camera::new(Vec3::new(9.0, 8.0, 7.0), 0.0, 0.0);

        assert_eq!(
            followed_player_pawn(&registry),
            Some(first),
            "legacy no-marker fallback must pick the same first movement pawn as sim systems"
        );
        follow_camera_to_local_pawn(&mut camera, &registry, Vec3::ZERO);

        assert_eq!(
            camera.position,
            Vec3::new(9.0, 8.0, 7.0),
            "camera must not silently follow a later pawn"
        );
    }

    #[test]
    fn toggle_sprint_latches_on_the_hold_resolution_and_releases_on_the_next() {
        use input::{Activator, ActivatorKind, Binding, PhysicalInput};
        let shift = PhysicalInput::Key(winit::keyboard::KeyCode::ShiftLeft);
        let mut sys = InputSystem::new(vec![
            Binding::new(shift, Action::Sprint)
                .with_activator(Activator::with_threshold(ActivatorKind::Hold, 0.2)),
        ]);
        let mut latch = false;
        let sprint_at = |sys: &mut InputSystem, t: f64, latch: &mut bool| {
            let snap = sys.snapshot_at(t);
            resolve_sprint_intent(
                options::SprintMode::Toggle,
                snap.button(Action::Sprint),
                latch,
            )
        };
        sys.handle_keyboard_event_at(winit::keyboard::KeyCode::ShiftLeft, true, 0.0);
        assert!(
            !sprint_at(&mut sys, 0.1, &mut latch),
            "not before the hold resolves"
        );
        assert!(
            sprint_at(&mut sys, 0.25, &mut latch),
            "latches at the threshold"
        );
        sys.handle_keyboard_event_at(winit::keyboard::KeyCode::ShiftLeft, false, 0.3);
        assert!(
            sprint_at(&mut sys, 0.35, &mut latch),
            "stays latched after release"
        );
        sys.handle_keyboard_event_at(winit::keyboard::KeyCode::ShiftLeft, true, 1.0);
        assert!(sprint_at(&mut sys, 1.1, &mut latch));
        assert!(
            !sprint_at(&mut sys, 1.25, &mut latch),
            "the next resolution releases it"
        );

        // Hold mode follows the command.
        let mut hold_latch = false;
        let snap = sys.snapshot_at(1.5);
        assert!(resolve_sprint_intent(
            options::SprintMode::Hold,
            snap.button(Action::Sprint),
            &mut hold_latch
        ));
    }

    #[test]
    fn sim_command_reuses_frame_resolved_crouch_toggle_across_catchup_ticks() {
        let mut input_system = InputSystem::new(default_bindings());
        input_system.set_physical_input(
            input::PhysicalInput::Key(winit::keyboard::KeyCode::KeyC),
            true,
        );
        let snapshot = input_system.snapshot();
        assert_eq!(snapshot.button(Action::Crouch), ButtonState::Pressed);

        let mut crouch_toggle_active = false;
        let crouch_intent = resolve_crouch_intent(
            CrouchMode::Toggle,
            snapshot.button(Action::Crouch),
            &mut crouch_toggle_active,
        );
        assert!(crouch_intent);
        assert!(crouch_toggle_active);

        let camera = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let commands: Vec<sim::SimCommand> = (0..2)
            .map(|_| {
                build_sim_command(
                    &snapshot,
                    &camera,
                    crate::sim_intents::SimIntents {
                        crouch: crouch_intent,
                        ..Default::default()
                    },
                )
            })
            .collect();

        assert_eq!(commands.len(), 2);
        assert!(
            commands
                .iter()
                .all(|command| command.movement.crouch_intent)
        );
        assert!(
            crouch_toggle_active,
            "a catch-up frame must not re-resolve the same Pressed snapshot and flip the toggle off",
        );
    }

    #[test]
    fn sim_command_strips_dash_edge_after_first_catchup_tick() {
        let mut input_system = InputSystem::new(default_bindings());
        input_system.set_physical_input(
            input::PhysicalInput::Key(winit::keyboard::KeyCode::KeyF),
            true,
        );
        let snapshot = input_system.snapshot();
        assert_eq!(snapshot.button(Action::Dash), ButtonState::Pressed);

        let camera = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let commands: Vec<sim::SimCommand> = (0..2)
            .map(|tick_index| {
                let dash_pressed = tick_index == 0
                    && matches!(snapshot.button(Action::Dash), ButtonState::Pressed);
                build_sim_command(
                    &snapshot,
                    &camera,
                    crate::sim_intents::SimIntents {
                        dash: dash_pressed,
                        ..Default::default()
                    },
                )
            })
            .collect();

        assert!(commands[0].movement.dash_pressed);
        assert!(
            !commands[1].movement.dash_pressed,
            "one physical dash press must not replay as a new dash edge on every catch-up tick",
        );
    }

    #[test]
    fn sim_command_strips_shoot_pressed_edge_after_first_catchup_tick() {
        let mut input_system = InputSystem::new(default_bindings());
        input_system.set_physical_input(
            input::PhysicalInput::MouseButton(winit::event::MouseButton::Left),
            true,
        );
        let snapshot = input_system.snapshot();
        assert_eq!(snapshot.button(Action::Shoot), ButtonState::Pressed);

        let camera = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let commands: Vec<sim::SimCommand> = (0..2)
            .map(|tick_index| {
                let shoot_pressed = tick_index == 0
                    && matches!(snapshot.button(Action::Shoot), ButtonState::Pressed);
                build_sim_command(
                    &snapshot,
                    &camera,
                    crate::sim_intents::SimIntents {
                        shoot: shoot_pressed,
                        ..Default::default()
                    },
                )
            })
            .collect();

        assert!(commands[0].fire_button.pressed);
        assert!(commands[0].fire_button.active);
        assert!(
            !commands[1].fire_button.pressed,
            "one physical shoot press must not replay as a new pressed edge on every catch-up tick",
        );
        assert!(
            commands[1].fire_button.active,
            "held shoot state must remain active across later catch-up ticks",
        );
    }

    #[test]
    fn sim_command_samples_reload_as_held_level_bit() {
        let mut input_system = InputSystem::new(default_bindings());
        input_system.set_physical_input(
            input::PhysicalInput::Key(winit::keyboard::KeyCode::KeyR),
            true,
        );
        let snapshot = input_system.snapshot();
        assert_eq!(snapshot.button(Action::Reload), ButtonState::Pressed);

        let camera = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let commands: Vec<sim::SimCommand> = (0..2)
            .map(|_| {
                build_sim_command(
                    &snapshot,
                    &camera,
                    crate::sim_intents::SimIntents::default(),
                )
            })
            .collect();

        assert!(
            commands.iter().all(|command| command.reload),
            "reload is a level signal and remains true across catch-up ticks while held"
        );
    }

    #[test]
    fn sim_command_strips_drop_edge_after_first_catchup_tick() {
        let mut input_system = InputSystem::new(default_bindings());
        input_system.set_physical_input(
            input::PhysicalInput::Key(winit::keyboard::KeyCode::KeyG),
            true,
        );
        let snapshot = input_system.snapshot();
        assert_eq!(snapshot.button(Action::Drop), ButtonState::Pressed);

        let camera = Camera::new(Vec3::ZERO, 0.0, 0.0);
        let commands: Vec<sim::SimCommand> = (0..2)
            .map(|tick_index| {
                let drop_pressed = tick_index == 0
                    && matches!(snapshot.button(Action::Drop), ButtonState::Pressed);
                build_sim_command(
                    &snapshot,
                    &camera,
                    crate::sim_intents::SimIntents {
                        drop: drop_pressed,
                        ..Default::default()
                    },
                )
            })
            .collect();

        assert!(commands[0].drop_pressed);
        assert!(commands[0].movement.drop_pressed);
        assert!(
            !commands[1].drop_pressed && !commands[1].movement.drop_pressed,
            "one physical drop press must not replay as a new edge on every catch-up tick",
        );
    }

    /// Prime a host command queue past Fix A's buildup latch by ingesting a later no-fire tick,
    /// bringing the pending buffer to `INPUT_BUFFER_TARGET` depth so a lone earlier command
    /// resolves `Real` instead of being withheld during buildup. Needed because Fix A's
    /// one-shot latch withholds the first command until the pending buffer reaches that
    /// depth, so a single ingested fire would not otherwise resolve immediately.
    fn prime_remote_buildup(queues: &mut netcode::HostCommandQueues, client_id: u64, tick: u32) {
        queues.ingest_for_test(
            client_id,
            &postretro_net::wire::InputCommand {
                secondary_button: postretro_net::wire::WireFireButtonState {
                    pressed: false,
                    active: false,
                },
                activation: postretro_net::wire::WireActivationInput::default(),
                teleport_yaw_stamp: 0.0,
                client_tick: tick,
                movement: postretro_net::wire::WireMovementInput {
                    assist_held: false,
                    wish_dir: [0.0, 0.0],
                    jump_pressed: false,
                    dash_pressed: false,
                    running: false,
                    crouch_intent: false,
                    facing_yaw: 0.0,
                    use_pressed: false,
                    drop_pressed: false,
                    aim_pitch: 0.0,
                    firing_slot: 0,
                },
                fire_button: postretro_net::wire::WireFireButtonState {
                    pressed: false,
                    active: false,
                },
                reload: false,
            },
        );
    }

    #[test]
    fn o27_unowned_remote_firing_slot_logs_once_as_warning_and_stays_unarmed() {
        let pawn = postretro_entities::EntityId::from_raw(17);
        let registry = postretro_entities::EntityRegistry::new();
        let mut allocator = netcode::NetworkIdAllocator::for_test();
        allocator.stamp_for_test(pawn);
        let mut weaponless_fire_logged = std::collections::HashSet::new();
        let mut owners = netcode::MovementOwners::default();
        owners.set_for_test(pawn, 7);
        let mut queues = netcode::HostCommandQueues::default();
        queues.ingest_for_test(
            7,
            &postretro_net::wire::InputCommand {
                secondary_button: postretro_net::wire::WireFireButtonState {
                    pressed: false,
                    active: false,
                },
                activation: postretro_net::wire::WireActivationInput::default(),
                teleport_yaw_stamp: 0.0,
                client_tick: 33,
                movement: postretro_net::wire::WireMovementInput {
                    assist_held: false,
                    wish_dir: [0.0, 0.0],
                    jump_pressed: false,
                    dash_pressed: false,
                    running: false,
                    crouch_intent: false,
                    facing_yaw: 0.0,
                    use_pressed: false,
                    drop_pressed: false,
                    aim_pitch: 0.0,
                    firing_slot: 0,
                },
                fire_button: postretro_net::wire::WireFireButtonState {
                    pressed: true,
                    active: true,
                },
                reload: false,
            },
        );
        prime_remote_buildup(&mut queues, 7, 34);
        let resolved = netcode::host_resolve_remote_commands(&owners, &mut queues);
        let resolved = resolved.first().expect("weaponless fire command resolves");

        let captured = crate::scripting::reactions::log_capture::capture(|| {
            let first = App::prepare_remote_pawn_command(
                &allocator,
                &registry,
                &mut weaponless_fire_logged,
                99,
                resolved,
            );
            let second = App::prepare_remote_pawn_command(
                &allocator,
                &registry,
                &mut weaponless_fire_logged,
                100,
                resolved,
            );
            assert_eq!(first.weapon, None);
            assert_eq!(second.weapon, None);
        });

        let weaponless_logs: Vec<_> = captured
            .iter()
            .filter(|(_, message)| message.contains("declared unowned firing slot"))
            .collect();
        assert_eq!(
            weaponless_logs.len(),
            1,
            "the same unowned firing slot logs its rejected fire once"
        );
        assert_eq!(weaponless_logs[0].0, log::Level::Warn);
        assert!(
            captured
                .iter()
                .all(|(level, _)| *level != log::Level::Error),
            "an unowned firing slot is diagnostic, never a fatal error"
        );
    }

    #[test]
    fn o26_remote_fire_resolves_declared_possessed_slot_during_equip_transition() {
        let mut registry = postretro_entities::EntityRegistry::new();
        let pawn = registry.spawn(postretro_entities::Transform::default());
        let active = registry.spawn(postretro_entities::Transform::default());
        let declared = registry.spawn(postretro_entities::Transform::default());
        let mut inventory = postretro_entities::components::inventory::Inventory::default();
        inventory.wieldables[0] = Some(active);
        inventory.wieldables[1] = Some(declared);
        inventory.switch_target = Some(1);
        inventory.switch_origin = Some(0);
        registry.set_component(pawn, inventory).unwrap();

        let mut allocator = netcode::NetworkIdAllocator::for_test();
        allocator.stamp_for_test(pawn);
        let mut owners = netcode::MovementOwners::default();
        owners.set_for_test(pawn, 7);
        let mut queues = netcode::HostCommandQueues::default();
        queues.ingest_for_test(
            7,
            &postretro_net::wire::InputCommand {
                secondary_button: postretro_net::wire::WireFireButtonState {
                    pressed: false,
                    active: false,
                },
                activation: postretro_net::wire::WireActivationInput::default(),
                teleport_yaw_stamp: 0.0,
                client_tick: 33,
                movement: postretro_net::wire::WireMovementInput {
                    assist_held: false,
                    wish_dir: [0.0, 0.0],
                    jump_pressed: false,
                    dash_pressed: false,
                    running: false,
                    crouch_intent: false,
                    facing_yaw: 0.0,
                    use_pressed: false,
                    drop_pressed: false,
                    aim_pitch: 0.0,
                    firing_slot: 1,
                },
                fire_button: postretro_net::wire::WireFireButtonState {
                    pressed: true,
                    active: true,
                },
                reload: false,
            },
        );
        prime_remote_buildup(&mut queues, 7, 34);
        let resolved = netcode::host_resolve_remote_commands(&owners, &mut queues);
        let resolved = resolved.first().expect("remote command resolves");

        let command = App::prepare_remote_pawn_command(
            &allocator,
            &registry,
            &mut std::collections::HashSet::new(),
            99,
            resolved,
        );

        assert_eq!(command.weapon, Some(declared));
    }

    #[test]
    fn simulate_tick_resolves_weapon_aim_after_movement_camera_follow() {
        use std::cell::RefCell;

        use std::rc::Rc;

        use crate::collision::CollisionWorld;
        use postretro_entities::{EntityRegistry, Transform};
        use postretro_foundation::PlayerMovementComponent;

        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let descriptor = minimal_player_descriptor();
        let start_position = Vec3::new(
            0.0,
            descriptor.capsule.half_height + descriptor.capsule.radius + 0.5,
            0.0,
        );
        {
            let mut registry = registry.borrow_mut();
            let player = registry.spawn(Transform {
                position: start_position,
                ..Transform::default()
            });
            registry
                .set_component(
                    player,
                    PlayerMovementComponent::from_descriptor(&descriptor),
                )
                .expect("player movement component attaches to spawned entity");
        }

        let mut camera = Camera::new(Vec3::new(99.0, 99.0, 99.0), 0.0, 0.0);
        let world = CollisionWorld::new();
        let hit_zones = scripting_systems::hit_zones::HitZoneStore::new();
        let mut progress = ProgressTracker::new();
        let mut ai_runtime = postretro_ai::AiRuntime::new();
        let mover_colliders = Vec::new();
        let mut mover_states = kinematic_mover::MoverTickStateTable::default();
        let remote_inputs = Vec::new();
        let command = sim::SimCommand {
            attack_mode_selector: Default::default(),
            attack_mode_press: None,
            assist_held: false,
            input_tick: 0,
            secondary_button: postretro_sim::weapon::FireButtonState {
                pressed: false,
                active: false,
            },
            activation: postretro_foundation::ActivationInput::default(),
            movement: movement::MovementInput {
                wish_dir: glam::Vec2::ZERO,
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                facing_yaw: 0.0,
                facing_pitch: 0.0,
                use_pressed: false,
                drop_pressed: false,
            },
            fire_button: weapon::FireButtonState {
                pressed: true,
                active: true,
            },
            reload: false,
            firing_slot: 0,
            select_slot: None,
            use_pressed: false,
            drop_pressed: false,
        };
        let mut resolved_aim_origin = None;

        let _events = sim::simulate_tick(
            registry.clone(),
            &world,
            &hit_zones,
            None,
            postretro_collision::EnvironmentView::level_only(-9.81),
            None,
            0.0,
            &mut progress,
            postretro_ai::tick_runner!(&mut ai_runtime),
            &mover_colliders,
            &mut mover_states,
            &remote_inputs,
            &command,
            |registry| {
                follow_camera_to_local_pawn(&mut camera, &registry.borrow(), Vec3::ZERO);
                let post = build_post_movement_command(&camera);
                resolved_aim_origin = Some(post.aim_origin);
                post
            },
            TICK_DURATION.as_secs_f32(),
            None,
            |_| {},
        );

        assert_eq!(resolved_aim_origin, Some(camera.position));
        assert_ne!(
            camera.position,
            Vec3::new(99.0, 99.0, 99.0),
            "weapon aim must be resolved from the post-movement followed camera, not the stale frame-start camera",
        );
    }

    fn widget_contains_text(widget: &postretro_ui::descriptor::Widget, needle: &str) -> bool {
        use postretro_ui::descriptor::Widget;

        match widget {
            Widget::Text(text) => text.content == needle,
            Widget::VStack(container) | Widget::HStack(container) => container
                .children
                .iter()
                .any(|child| widget_contains_text(child, needle)),
            Widget::Grid(grid) => grid
                .children
                .iter()
                .any(|child| widget_contains_text(child, needle)),
            _ => false,
        }
    }

    fn button_action<'a>(
        widget: &'a postretro_ui::descriptor::Widget,
        id: &str,
    ) -> Option<&'a str> {
        use postretro_ui::descriptor::Widget;

        match widget {
            Widget::Button(button) if button.id == id => Some(button.on_press.as_str()),
            Widget::VStack(container) | Widget::HStack(container) => container
                .children
                .iter()
                .find_map(|child| button_action(child, id)),
            Widget::Grid(grid) => grid
                .children
                .iter()
                .find_map(|child| button_action(child, id)),
            _ => None,
        }
    }

    fn find_button<'a>(
        widget: &'a postretro_ui::descriptor::Widget,
        id: &str,
    ) -> Option<&'a postretro_ui::descriptor::ButtonWidget> {
        use postretro_ui::descriptor::Widget;

        match widget {
            Widget::Button(button) if button.id == id => Some(button),
            Widget::VStack(container) | Widget::HStack(container) => container
                .children
                .iter()
                .find_map(|child| find_button(child, id)),
            Widget::Grid(grid) => grid
                .children
                .iter()
                .find_map(|child| find_button(child, id)),
            _ => None,
        }
    }

    fn find_slider<'a>(
        widget: &'a postretro_ui::descriptor::Widget,
        id: &str,
    ) -> Option<&'a postretro_ui::descriptor::SliderWidget> {
        use postretro_ui::descriptor::Widget;

        match widget {
            Widget::Slider(slider) if slider.id == id => Some(slider),
            Widget::VStack(container) | Widget::HStack(container) => container
                .children
                .iter()
                .find_map(|child| find_slider(child, id)),
            Widget::Grid(grid) => grid
                .children
                .iter()
                .find_map(|child| find_slider(child, id)),
            _ => None,
        }
    }

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("workspace root exists")
    }

    fn focus_button_action(
        rects: &postretro_ui::tree::FocusRectList,
        result: &input::FocusTickResult,
    ) -> String {
        assert!(
            result.confirmed,
            "activation should confirm the focused button"
        );
        focused_button_on_press(Some(rects), result.focused.as_deref())
            .expect("focused button exposes an onPress action")
    }

    /// Install `scripts-build` beside the test binary, once per test process.
    /// Parallel tests share the result, so none can spawn a half-copied
    /// binary, and a copy older than the built one is replaced — a stale copy
    /// would silently keep old bundler behavior.
    #[cfg(debug_assertions)]
    fn install_scripts_build_next_to_current_exe() -> bool {
        static INSTALLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *INSTALLED.get_or_init(|| {
            let Ok(current_exe) = std::env::current_exe() else {
                return false;
            };
            let Some(target_dir) = current_exe.parent() else {
                return false;
            };
            let name = if cfg!(windows) {
                "scripts-build.exe"
            } else {
                "scripts-build"
            };
            let dest = target_dir.join(name);
            let source = ensure_scripts_build();
            if let (Ok(cs), Ok(cd)) = (source.canonicalize(), dest.canonicalize())
                && cs == cd
            {
                return true;
            }
            let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
            if let (Some(dest_mtime), Some(source_mtime)) = (modified(&dest), modified(&source))
                && dest_mtime >= source_mtime
            {
                return true;
            }
            let staging = dest.with_file_name(format!("{name}.tmp.{}", std::process::id()));
            std::fs::copy(&source, &staging)
                .and_then(|_| std::fs::rename(&staging, &dest))
                .unwrap_or_else(|e| {
                    panic!(
                        "scripts-build found at {} but install to {} failed: {e}",
                        source.display(),
                        dest.display()
                    )
                });
            true
        })
    }

    fn ensure_scripts_build() -> PathBuf {
        fn scripts_build_binary() -> Option<PathBuf> {
            let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            let name = if cfg!(windows) {
                "scripts-build.exe"
            } else {
                "scripts-build"
            };
            let mut dir: Option<&Path> = Some(manifest.as_path());
            while let Some(d) = dir {
                for profile in ["debug", "release"] {
                    let candidate = d.join("target").join(profile).join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
                dir = d.parent();
            }
            None
        }

        if let Some(path) = scripts_build_binary() {
            return path;
        }
        let status = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "-p",
                "postretro-script-compiler",
                "--bin",
                "scripts-build",
            ])
            .status()
            .expect("cargo build scripts-build");
        assert!(status.success(), "failed to build scripts-build");
        scripts_build_binary().expect("scripts-build should exist after build")
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_input_block_validates_cleanly_and_shares_shift() {
        use crate::input::{ActivatorKind, Command, DeviceClass, EffectiveTable, PhysicalInput};
        use postretro_test_log_capture::LogCapture;

        if !install_scripts_build_next_to_current_exe() {
            eprintln!("skipping: could not install scripts-build next to test binary");
            return;
        }
        let mut rt = test_runtime();
        rt.run_mod_init(&workspace_root().join("content/dev"))
            .expect("development TypeScript mod entry bundles and initializes");
        let manifest = rt.mod_manifest().expect("dev mod manifest exists");
        let capture = LogCapture::start();
        let author = crate::input::author_layer_from_block(manifest.input.as_ref());
        capture.assert_not_logged(log::Level::Warn, "[Input]");
        assert_eq!(author.glyphs.xbox.as_deref(), Some("ui/glyphs/xbox"));

        let facts = crate::input::RelevanceFacts {
            attack_modes: 0,
            dash: true,
            crouch: true,
            magazine: true,
            secondary: true,
            assistable: true,
        };
        let table = EffectiveTable::build(&author, &Default::default(), facts, false);
        let shift = PhysicalInput::Key(winit::keyboard::KeyCode::ShiftLeft);
        let on_shift: Vec<(Command, ActivatorKind)> = table
            .entries()
            .iter()
            .filter(|e| e.class == DeviceClass::KeyboardMouse && e.input == shift)
            .map(|e| (e.command, e.activator.kind))
            .collect();
        assert_eq!(
            on_shift,
            [
                (Command::Sprint, ActivatorKind::Hold),
                (Command::Dash, ActivatorKind::Tap)
            ],
            "tap-Shift dashes and hold-Shift sprints"
        );
        assert!(table.conflicting_pairs().is_empty());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_exit_and_quit_confirmations_land_a_repeated_confirm_on_cancel() {
        // Confirm on EXIT opens the confirmation; a second confirm on the next
        // frame lands on its safe choice and closes it. A confirmation closed
        // and reopened on one frame lands there too.
        use crate::input::{InputMode, NavIntent};
        use postretro_ui::tree::CellValues;

        if !install_scripts_build_next_to_current_exe() {
            eprintln!("skipping: could not install scripts-build next to test binary");
            return;
        }
        let mut rt = test_runtime();
        rt.run_mod_init(&workspace_root().join("content/dev"))
            .expect("development TypeScript mod entry bundles and initializes");
        let manifest = rt.mod_manifest().expect("dev mod manifest exists");
        let tree = |name: &str| {
            manifest
                .ui_trees
                .iter()
                .find(|tree| tree.name == name)
                .unwrap_or_else(|| panic!("dev manifest exports {name}"))
                .tree
                .clone()
        };
        let reactions: Vec<&str> = manifest
            .reactions
            .iter()
            .map(|r| r.reaction.name.as_str())
            .collect();
        for (name, prefix, reaction, action) in [
            (
                "dev.exitConfirm",
                "exitConfirm",
                "dev.askExit",
                postretro_ui::actions::EXIT_TO_DESKTOP_ACTION,
            ),
            (
                "dev.quitConfirm",
                "quitConfirm",
                "dev.askQuit",
                postretro_ui::actions::QUIT_TO_MENU_ACTION,
            ),
        ] {
            assert!(reactions.contains(&reaction), "{reaction} is registered");
            let dialog = tree(name);
            let cancel = format!("{prefix}Cancel");
            let confirm = format!("{prefix}Confirm");
            assert_eq!(dialog.initial_focus.as_deref(), Some(cancel.as_str()));
            assert_eq!(
                button_action(&dialog.root, &cancel),
                Some(postretro_ui::actions::CLOSE_DIALOG_ACTION)
            );
            assert_eq!(button_action(&dialog.root, &confirm), Some(action));

            let theme = postretro_ui::theme::UiTheme::engine_default();
            let mut retained = postretro_ui::tree::UiTree::from_descriptor(&dialog, &theme);
            let mut font_system = postretro_ui::text::build_embedded_font_system();
            let slots = std::collections::HashMap::new();
            let cells = CellValues::new();
            retained.build_draw_data_retained(
                [1280, 720],
                &mut font_system,
                &postretro_ui::tree::ImageSizes::new(),
                &slots,
                &cells,
                0.0,
            );
            let mut rects = retained.export_focus_rects(&dialog, [1280, 720], &slots, &cells);
            rects.owner = Some(postretro_ui::tree::FocusRectOwner {
                name: name.to_string(),
                tier: postretro_ui::modal_stack::ScopeTier::Mod,
            });

            let mut app = crate::startup::lifecycle::tests::test_app();
            let tick = |app: &mut App, intents: &[NavIntent]| {
                let session = app.session.as_mut().unwrap();
                let (key, _) = session.ui_focus_target("hud");
                let result = session.ui_focus.tick(
                    Some(&key),
                    Some(&rects),
                    intents,
                    None,
                    &[],
                    InputMode::Focus,
                    0.016,
                );
                session.ui_focus_rects = Some(rects.clone());
                app.ui_focused_id = result.focused.clone();
                if result.confirmed {
                    app.fire_focused_button_activation(result.focused.as_deref());
                }
                result
            };
            // Frame N: the first confirm pushed the dialog (the reaction's
            // effect). Frame N+1: the second confirm.
            app.session
                .as_mut()
                .unwrap()
                .modal_stack
                .push(name, dialog.clone());
            let result = tick(&mut app, &[NavIntent::Confirm]);
            assert_eq!(result.focused.as_deref(), Some(cancel.as_str()));
            assert!(
                !app.pending_exit_to_desktop,
                "{name}: the game keeps running"
            );
            assert_eq!(
                app.session.as_ref().unwrap().modal_stack.active_name(),
                None,
                "{name}: the confirmation closed"
            );

            // Focus the destructive choice, then close and reopen on one frame;
            // the fresh push lands on the safe choice.
            let stack = &mut app.session.as_mut().unwrap().modal_stack;
            stack.push(name, dialog.clone());
            tick(&mut app, &[]);
            let moved = tick(&mut app, &[NavIntent::Right]);
            assert_eq!(moved.focused.as_deref(), Some(confirm.as_str()));
            let stack = &mut app.session.as_mut().unwrap().modal_stack;
            stack.pop();
            stack.push(name, dialog.clone());
            let reopened = tick(&mut app, &[]);
            assert_eq!(reopened.focused.as_deref(), Some(cancel.as_str()), "{name}");
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn production_pause_menu_sdk_tree_drives_cpu_interaction_end_to_end() {
        use crate::input::{InputMode, NavIntent, PointerPos, UiFocusEngine};
        use postretro_scripting_core::data_descriptors::RegisteredUiTree;
        use postretro_ui::descriptor::CaptureMode;
        use postretro_ui::layout::Anchor;
        use postretro_ui::modal_stack::{ModalStack, ScopeTier};
        use postretro_ui::tree::CellValues;

        if !install_scripts_build_next_to_current_exe() {
            eprintln!("skipping: could not install scripts-build next to test binary");
            return;
        }

        let mut rt = test_runtime();
        let content_dev = workspace_root().join("content/dev");
        rt.run_mod_init(&content_dev)
            .expect("development TypeScript mod entry bundles and initializes");

        let pause_entry = rt
            .mod_manifest()
            .expect("dev mod manifest exists")
            .ui_trees
            .iter()
            .find(|tree| tree.name == postretro_ui::demo::PAUSE_MENU_NAME)
            .expect("dev mod manifest exports the pauseMenu tree")
            .clone();
        assert!(
            !pause_entry.always_on,
            "the mod pause menu is pushed-only, never always-on",
        );

        let mod_pause = pause_entry.tree.clone();
        assert_eq!(mod_pause.anchor, Anchor::Center);
        assert_eq!(mod_pause.offset, [0.0, 0.0]);
        assert_eq!(mod_pause.capture_mode, CaptureMode::Capture);
        assert_eq!(mod_pause.initial_focus.as_deref(), Some("pauseResume"));
        assert_eq!(mod_pause.accessible_name.as_deref(), Some("Pause menu"));
        assert_eq!(mod_pause.role, Some(postretro_ui::descriptor::Role::Group));
        assert!(widget_contains_text(&mod_pause.root, "PAUSED"));
        let postretro_ui::descriptor::Widget::VStack(pause_root) = &mod_pause.root else {
            panic!("pause menu root is a vstack");
        };
        assert_eq!(
            pause_root.focus.as_ref().map(|focus| focus.kind()),
            Some(postretro_ui::descriptor::FocusKind::Linear)
        );
        assert_eq!(
            pause_root.focus.as_ref().map(|focus| focus.wrap()),
            Some(true)
        );
        assert_eq!(
            button_action(&mod_pause.root, "pauseResume"),
            Some(postretro_ui::actions::CLOSE_DIALOG_ACTION),
            "Resume resolves to the reserved close action wire value",
        );
        assert_eq!(
            button_action(&mod_pause.root, "pauseExitDesktop"),
            Some("dev.askExit"),
            "Exit to Desktop asks first",
        );
        assert_eq!(
            button_action(&mod_pause.root, "pauseQuitToMenu"),
            Some("dev.askQuit"),
            "Quit to Menu asks first",
        );

        let theme = postretro_ui::theme::UiTheme::engine_default();
        let mut retained = postretro_ui::tree::UiTree::from_descriptor(&mod_pause, &theme);
        let mut font_system = postretro_ui::text::build_embedded_font_system();
        let empty_slots = std::collections::HashMap::new();
        let empty_cells = CellValues::new();
        let draw = retained.build_draw_data_retained(
            [1280, 720],
            &mut font_system,
            &postretro_ui::tree::ImageSizes::new(),
            &empty_slots,
            &empty_cells,
            0.0,
        );
        assert_eq!(
            retained.recompute_count(),
            1,
            "retained descriptor builds layout after the mod-init context has dropped",
        );
        assert!(
            draw.texts.iter().any(|text| text.content == "RESUME"),
            "retained draw data includes the SDK-authored Resume label",
        );
        let focus_rects =
            retained.export_focus_rects(&mod_pause, [1280, 720], &empty_slots, &empty_cells);
        assert_eq!(focus_rects.initial_focus.as_deref(), Some("pauseResume"));
        let resume_rect = focus_rects
            .rects
            .iter()
            .find(|rect| rect.id == "pauseResume")
            .expect("Resume button exports a focus rect");
        assert!(
            resume_rect.rect[2] > 0.0 && resume_rect.rect[3] > 0.0,
            "focus rect proves layout produced usable hit geometry",
        );

        let fallback_path = postretro_ui::CoreRoot::at(workspace_root().join("core"))
            .ui_asset_path("pauseMenu.json");
        let fallback = postretro_ui::tree_asset::load_named_tree(&fallback_path)
            .expect("engine pause fallback loads");
        assert!(
            widget_contains_text(&fallback.root, "PRESS ESC OR B TO RESUME"),
            "fallback marker distinguishes the engine JSON fallback",
        );

        let mut stack = ModalStack::new();
        stack.registry_mut().register(
            postretro_ui::demo::PAUSE_MENU_NAME,
            fallback.clone(),
            ScopeTier::Engine,
            false,
        );
        stack.register_script_trees(vec![pause_entry.clone()], ScopeTier::Mod);
        let resolved = stack
            .tree(postretro_ui::demo::PAUSE_MENU_NAME)
            .expect("pauseMenu resolves through tiered registry");
        assert_eq!(
            button_action(&resolved.root, "pauseResume"),
            Some(postretro_ui::actions::CLOSE_DIALOG_ACTION),
            "the returned mod tree shadows the fallback marker",
        );
        assert!(
            !widget_contains_text(&resolved.root, "PRESS ESC OR B TO RESUME"),
            "shadowed mod tree does not expose the fallback marker",
        );

        stack.push_named(postretro_ui::demo::PAUSE_MENU_NAME, None);
        assert_eq!(
            stack.active_name(),
            Some(postretro_ui::demo::PAUSE_MENU_NAME)
        );
        assert_eq!(
            stack.top_capture_mode(),
            postretro_ui::descriptor::CaptureMode::Capture
        );
        assert_eq!(
            stack.entries()[0].descriptor.initial_focus.as_deref(),
            Some("pauseResume"),
            "initial focus metadata reaches the modal-stack entry",
        );

        let mut keyboard_focus = UiFocusEngine::new();
        let initial = keyboard_focus.tick(
            Some(postretro_ui::demo::PAUSE_MENU_NAME),
            Some(&focus_rects),
            &[],
            None,
            &[],
            input::InputMode::Focus,
            0.0,
        );
        assert_eq!(initial.focused.as_deref(), Some("pauseResume"));
        let keyboard_confirm = keyboard_focus.tick(
            Some(postretro_ui::demo::PAUSE_MENU_NAME),
            Some(&focus_rects),
            &[NavIntent::Confirm],
            None,
            &[],
            input::InputMode::Focus,
            0.0,
        );
        let keyboard_action = focus_button_action(&focus_rects, &keyboard_confirm);

        let mut gamepad_focus = UiFocusEngine::new();
        gamepad_focus.tick(
            Some(postretro_ui::demo::PAUSE_MENU_NAME),
            Some(&focus_rects),
            &[],
            None,
            &[],
            input::InputMode::Focus,
            0.0,
        );
        let gamepad_confirm = gamepad_focus.tick(
            Some(postretro_ui::demo::PAUSE_MENU_NAME),
            Some(&focus_rects),
            &[NavIntent::Confirm],
            None,
            &[],
            InputMode::Focus,
            0.0,
        );
        let gamepad_action = focus_button_action(&focus_rects, &gamepad_confirm);

        let click_pos = PointerPos {
            x: resume_rect.rect[0] as f64 + resume_rect.rect[2] as f64 * 0.5,
            y: resume_rect.rect[1] as f64 + resume_rect.rect[3] as f64 * 0.5,
        };
        let mut pointer_focus = UiFocusEngine::new();
        let pointer_click = pointer_focus.tick(
            Some(postretro_ui::demo::PAUSE_MENU_NAME),
            Some(&focus_rects),
            &[],
            None,
            &[click_pos],
            InputMode::Pointer,
            0.0,
        );
        let pointer_action = focus_button_action(&focus_rects, &pointer_click);

        assert_eq!(
            keyboard_action,
            postretro_ui::actions::CLOSE_DIALOG_ACTION,
            "keyboard confirm resolves the reserved Resume action",
        );
        assert_eq!(
            gamepad_action, keyboard_action,
            "gamepad confirm resolves the same Resume action",
        );
        assert_eq!(
            pointer_action, keyboard_action,
            "pointer click resolves the same Resume action",
        );

        let routed = route_ui_button_action(&keyboard_action, &mut stack);
        assert_eq!(routed, UiButtonAction::CloseDialog);
        assert!(
            stack.is_empty(),
            "ui.closeDialog pops the active pause menu before named-reaction dispatch",
        );

        stack.push_named(postretro_ui::demo::PAUSE_MENU_NAME, None);
        let ordinary = route_ui_button_action("resumePauseMenu", &mut stack);
        assert_eq!(
            ordinary,
            UiButtonAction::NamedReaction,
            "ordinary button action names retain named-reaction dispatch",
        );
        assert_eq!(
            stack.active_name(),
            Some(postretro_ui::demo::PAUSE_MENU_NAME),
            "ordinary names are not intercepted as reserved close actions",
        );

        stack.replace_script_tree_tier(Vec::<RegisteredUiTree>::new(), ScopeTier::Mod);
        assert_eq!(
            stack
                .tree(postretro_ui::demo::PAUSE_MENU_NAME)
                .and_then(|tree| button_action(&tree.root, "pauseResume")),
            None,
            "staged omission reveals the fallback in the registry",
        );
        assert!(
            widget_contains_text(&stack.entries()[0].descriptor.root, "PAUSED"),
            "already-open pause menu keeps its cloned descriptor",
        );
        assert_eq!(
            button_action(&stack.entries()[0].descriptor.root, "pauseResume"),
            Some(postretro_ui::actions::CLOSE_DIALOG_ACTION),
            "already-open menu remains stable until closed",
        );
        stack.pop();
        stack.push_named(postretro_ui::demo::PAUSE_MENU_NAME, None);
        assert!(
            widget_contains_text(
                &stack.entries()[0].descriptor.root,
                "PRESS ESC OR B TO RESUME"
            ),
            "reopening after staged omission resolves the engine fallback",
        );
        assert_eq!(
            button_action(&stack.entries()[0].descriptor.root, "pauseResume"),
            None,
            "fallback has no Resume button or reserved-action dependency",
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    fn production_title_and_options_trees_preserve_composed_control_contracts() {
        use postretro_entities::ReactionDescriptor;
        use postretro_ui::descriptor::{
            BindSource, CellInit, Predicate, PredicateValue, Role, Widget,
        };

        if !install_scripts_build_next_to_current_exe() {
            eprintln!("skipping: could not install scripts-build next to test binary");
            return;
        }

        let mut rt = test_runtime();
        rt.run_mod_init(&workspace_root().join("content/dev"))
            .expect("development TypeScript mod entry bundles and initializes");
        let manifest = rt.mod_manifest().expect("dev mod manifest exists");

        let tree = |name: &str| {
            &manifest
                .ui_trees
                .iter()
                .find(|tree| tree.name == name)
                .unwrap_or_else(|| panic!("dev manifest exports {name}"))
                .tree
        };
        let title = tree("frontend.menuTree");
        assert_eq!(
            button_action(&title.root, "frontendPlay"),
            Some("frontend.openPlay")
        );
        assert_eq!(
            button_action(&title.root, "frontendLevels"),
            Some("frontend.openLevelSelect"),
            "the level picker stays a dev path off the title"
        );
        assert_eq!(
            button_action(&title.root, "frontendOptions"),
            Some("frontend.openOptions")
        );
        assert_eq!(
            button_action(&title.root, "frontendExit"),
            Some("dev.askExit")
        );
        assert_eq!(
            button_action(&title.root, "frontendAccessibility"),
            None,
            "Options → Accessibility is the title menu's route to accessibility"
        );
        assert_eq!(
            button_action(
                &tree(postretro_ui::demo::PAUSE_MENU_NAME).root,
                "pauseOptions"
            ),
            Some("frontend.openOptions"),
            "the pause menu opens the same tabbed options screen"
        );
        assert_eq!(
            button_action(
                &tree(postretro_ui::demo::PAUSE_MENU_NAME).root,
                "pauseAccessibility"
            ),
            None
        );
        assert_eq!(
            button_action(&tree("frontend.devLevelSelect").root, "levelSelectBack"),
            Some(postretro_ui::actions::CLOSE_DIALOG_ACTION)
        );
        {
            use postretro_ui::descriptor::{FocusKind, Widget};
            let Widget::VStack(select_root) = &tree("frontend.devLevelSelect").root else {
                panic!("level select root is a vstack");
            };
            let Some(columns) = select_root.children.iter().find_map(|child| match child {
                Widget::HStack(columns) if columns.focus.is_some() => Some(columns),
                _ => None,
            }) else {
                panic!("level select holds its columns under its title");
            };
            assert_eq!(
                columns.focus.as_ref().map(|focus| focus.kind()),
                Some(FocusKind::Spatial),
                "level select is spatial: Left and Right cross columns"
            );
            for column in &columns.children {
                let Widget::VStack(column) = column else {
                    panic!("each column is a vstack");
                };
                assert!(
                    column.children.iter().any(|child| matches!(
                        child,
                        Widget::VStack(list) if list.scroll.is_some()
                    )),
                    "each column's list scrolls"
                );
            }
        }

        let options_registration = manifest
            .ui_trees
            .iter()
            .find(|tree| tree.name == options::OPTIONS_MENU_TREE_NAME)
            .expect("dev manifest exports options registration");
        assert!(
            options_registration.hide_below,
            "options visually occludes the retained title menu"
        );
        let options_tree = &options_registration.tree;
        let Widget::VStack(options_root) = &options_tree.root else {
            panic!("options root is a vstack")
        };
        assert_eq!(
            options_root.width,
            Some(640.0),
            "tabs replace the two-column layout with one column"
        );
        assert_eq!(
            options_tree.initial_focus.as_deref(),
            Some("optionsTabControls"),
            "focus opens on the first tab"
        );
        assert!(
            options_root.focus.is_some(),
            "one focus group spans the tab strip, the visible panel and BACK"
        );
        assert!(
            options_tree.restores_on_return(),
            "closing a tree pushed above returns focus to the control it left"
        );
        let tab_state = options_root
            .local_state
            .as_ref()
            .expect("the root declares the tab cell's scope over the strip and every panel");
        assert_eq!(
            tab_state.cells.get("tab"),
            Some(&CellInit::String("controls".into())),
            "the tab is presentation-local state that opens on CONTROLS"
        );

        /// Every widget in `widget`'s subtree, in tree order, `widget` included.
        fn collect_widgets<'a>(widget: &'a Widget, out: &mut Vec<&'a Widget>) {
            out.push(widget);
            let children: &[Widget] = match widget {
                Widget::VStack(container) | Widget::HStack(container) => &container.children,
                Widget::Grid(grid) => &grid.children,
                _ => return,
            };
            for child in children {
                collect_widgets(child, out);
            }
        }
        fn find_by_id<'a>(widget: &'a Widget, id: &str) -> Option<&'a Widget> {
            let mut all = Vec::new();
            collect_widgets(widget, &mut all);
            all.into_iter().find(|candidate| {
                let own = match candidate {
                    Widget::Text(text) => text.id.as_deref(),
                    Widget::VStack(container) | Widget::HStack(container) => {
                        container.id.as_deref()
                    }
                    Widget::Grid(grid) => grid.id.as_deref(),
                    Widget::Button(button) => Some(button.id.as_str()),
                    Widget::Slider(slider) => Some(slider.id.as_str()),
                    _ => None,
                };
                own == Some(id)
            })
        }
        fn grids_in(widget: &Widget) -> Vec<&postretro_ui::descriptor::GridWidget> {
            let mut all = Vec::new();
            collect_widgets(widget, &mut all);
            all.into_iter()
                .filter_map(|candidate| match candidate {
                    Widget::Grid(grid) => Some(grid),
                    _ => None,
                })
                .collect()
        }
        let tab_is = |key: &str| Predicate {
            source: BindSource::Local {
                local: "tab".into(),
            },
            equals: Some(PredicateValue::String(key.into())),
            compare: None,
        };

        let tab_strip = options_root
            .children
            .iter()
            .find_map(|child| match child {
                Widget::HStack(strip) if strip.role == Some(Role::Tablist) => Some(strip),
                _ => None,
            })
            .expect("the options root carries a tablist strip outside every panel");
        let strip_focus = tab_strip
            .focus
            .as_ref()
            .expect("the strip is its own nested group");
        assert_eq!(
            (strip_focus.kind(), strip_focus.wrap()),
            (postretro_ui::descriptor::FocusKind::Linear, true),
            "the strip steps across its tabs and wraps; Down leaves for the panel"
        );
        let tab_ids: Vec<&str> = tab_strip
            .children
            .iter()
            .map(|child| match child {
                Widget::Button(button) => button.id.as_str(),
                other => panic!("the tab strip holds only tab buttons, found {other:?}"),
            })
            .collect();
        assert_eq!(
            tab_ids,
            [
                "optionsTabControls",
                "optionsTabGraphics",
                "optionsTabAccessibility"
            ]
        );
        assert!(
            options_root.children.iter().any(|child| {
                find_button(child, "optionsBack").is_some()
                    && find_by_id(child, "optionsPanelControls").is_none()
            }),
            "BACK sits in the footer, outside the tab panels, so every tab reaches it"
        );

        for (tab_id, key, panel_id, grid_len, controls) in [
            (
                "optionsTabControls",
                "controls",
                "optionsPanelControls",
                20,
                &[
                    "optionsRebind",
                    "optionsMouseSensitivity",
                    "optionsInvertYOff",
                    "optionsInvertYOn",
                    "optionsViewFeelScale",
                    "optionsCrouchHold",
                    "optionsCrouchToggle",
                    "optionsSprintHold",
                    "optionsSprintToggle",
                    "optionsGamepadLookSensitivity",
                    "optionsGamepadLookDeadZone",
                    "optionsGamepadInvertYOff",
                    "optionsGamepadInvertYOn",
                    "optionsSwapConfirmCancelOff",
                    "optionsSwapConfirmCancelOn",
                ][..],
            ),
            (
                "optionsTabGraphics",
                "graphics",
                "optionsPanelGraphics",
                14,
                &[
                    "optionsWindowed",
                    "optionsBorderless",
                    "optionsExclusive",
                    "displayModePrev",
                    "displayModeNext",
                    "optionsShadowLow",
                    "optionsShadowMedium",
                    "optionsShadowHigh",
                    "optionsFogLow",
                    "optionsFogMedium",
                    "optionsFogHigh",
                    "optionsSurfaceDepthOff",
                    "optionsSurfaceDepthOn",
                    "optionsReflectionOff",
                    "optionsReflectionLow",
                    "optionsReflectionMedium",
                    "optionsReflectionHigh",
                    "optionsReflectionVeryHigh",
                    "optionsReflectionUltra",
                    "optionsRenderResolutionAuto",
                    "optionsRenderResolutionNative",
                    "optionsRenderResolutionHalf",
                    "optionsRenderResolutionThird",
                    "optionsRenderResolutionQuarter",
                ][..],
            ),
            (
                "optionsTabAccessibility",
                "accessibility",
                "optionsPanelAccessibility",
                // A label and a control for each of the ten accessibility fields.
                20,
                &[
                    "optionsReduceMotion",
                    "optionsHoldTimingScale",
                    "optionsScreenShakeScale",
                    "optionsA11yViewFeelScale",
                    "optionsFlashLimiter",
                    "optionsMasterVolume",
                    "optionsSfxVolume",
                    "optionsMusicVolume",
                    "optionsUiVolume",
                    "optionsMonoAudio",
                ][..],
            ),
        ] {
            let tab = find_button(&options_tree.root, tab_id)
                .unwrap_or_else(|| panic!("{tab_id} is reachable in the options tree"));
            assert_eq!(tab.role, Some(Role::Tab));
            assert_eq!(tab.selected.as_ref(), Some(&tab_is(key)));
            assert_eq!(
                tab.bind.as_ref(),
                tab.selected.as_ref(),
                "{tab_id}: highlight and a11y selection share one predicate"
            );
            assert!(
                tab.style_ranges.is_some(),
                "{tab_id}: highlight is value-driven"
            );
            let reaction = manifest
                .reactions
                .iter()
                .find(|reaction| reaction.reaction.name == tab.on_press)
                .unwrap_or_else(|| panic!("{tab_id} names a registered reaction"));
            let ReactionDescriptor::Primitive(primitive) = &reaction.reaction.descriptor else {
                panic!("{tab_id} reaction is a primitive");
            };
            assert_eq!(
                primitive.primitive, "cellWrite",
                "{tab_id} writes the presentation cell, never a player option"
            );
            assert_eq!(
                primitive.args,
                serde_json::json!({ "scope": tab_state.scope, "cell": "tab", "value": key })
            );

            let panel_widget = find_by_id(&options_tree.root, panel_id)
                .unwrap_or_else(|| panic!("{panel_id} is in the options tree"));
            let Widget::VStack(panel) = panel_widget else {
                panic!("{panel_id} is a vstack");
            };
            assert_eq!(
                panel.visible_when.as_ref(),
                Some(&tab_is(key)),
                "{panel_id} shows only while its tab is selected"
            );
            let grids = grids_in(panel_widget);
            assert_eq!(grids.len(), 1, "{panel_id} lays its rows out in one grid");
            assert_eq!(grids[0].cols, 2);
            assert_eq!(
                grids[0].focus.as_ref().map(|focus| focus.kind()),
                Some(postretro_ui::descriptor::FocusKind::Spatial),
                "{panel_id}: its grid is a nested spatial group"
            );
            assert_eq!(grids[0].children.len(), grid_len, "{panel_id} grid cells");
            assert!(
                grids[0]
                    .children
                    .iter()
                    .all(|child| !matches!(child, Widget::Spacer(_))),
                "{panel_id}: label and control columns have no empty tracks"
            );
            for control in controls {
                assert!(
                    find_button(panel_widget, control).is_some()
                        || find_slider(panel_widget, control).is_some(),
                    "{control} lives in the {key} tab"
                );
            }
        }
        assert_eq!(
            grids_in(&options_tree.root).len(),
            3,
            "no grid sits outside the three tab panels"
        );
        assert_eq!(
            button_action(&options_tree.root, "optionsRebind"),
            Some(postretro_ui::actions::OPEN_CONTROLS_ACTION),
            "the controls tab opens the engine controls panel"
        );

        // Every toggle is one value button on the right, named by its label on
        // the left, firing the field's reserved action — the flash limiter's
        // included — and showing the resolved value.
        let accessibility_panel = find_by_id(&options_tree.root, "optionsPanelAccessibility")
            .expect("accessibility panel is in the options tree");
        let is = |slot: &str, value: bool| Predicate {
            source: BindSource::Slot { slot: slot.into() },
            equals: Some(PredicateValue::Boolean(value)),
            compare: None,
        };
        for (id, field, cases) in [
            (
                "optionsReduceMotion",
                "reduceMotion",
                vec![
                    (
                        vec![
                            is("accessibility.reduceMotionFollowsSystem", true),
                            is("accessibility.reduceMotion", true),
                        ],
                        "SYSTEM (ON)",
                    ),
                    (
                        vec![is("accessibility.reduceMotionFollowsSystem", true)],
                        "SYSTEM (OFF)",
                    ),
                    (vec![is("accessibility.reduceMotion", true)], "ON"),
                    (vec![], "OFF"),
                ],
            ),
            (
                "optionsFlashLimiter",
                "flashLimiter",
                vec![
                    (vec![is("accessibility.flashLimiter", true)], "ON"),
                    (vec![], "OFF"),
                ],
            ),
            (
                "optionsMonoAudio",
                "monoAudio",
                vec![
                    (vec![is("accessibility.monoAudio", true)], "ON"),
                    (vec![], "OFF"),
                ],
            ),
        ] {
            let button = find_button(accessibility_panel, id)
                .unwrap_or_else(|| panic!("{id} is a button in the accessibility tab"));
            assert_eq!(button.on_press, format!("ui.accessibility.cycle.{field}"));
            assert_eq!(button.label, None);
            let label_id = format!("{id}Label");
            assert_eq!(button.labelled_by.as_deref(), Some(label_id.as_str()));
            assert!(
                matches!(
                    find_by_id(accessibility_panel, &label_id),
                    Some(Widget::Text(_))
                ),
                "{id} is named by a text label"
            );
            let actual: Vec<(Vec<Predicate>, &str)> = button
                .value_text
                .iter()
                .map(|case| (case.when.clone(), case.text.as_str()))
                .collect();
            assert_eq!(actual, cases, "{id} shows the field's current value");
        }
        assert!(
            find_by_id(accessibility_panel, "optionsAccessibilityPanel").is_none(),
            "every field is in the tab; it needs no route to the engine panel"
        );

        for (slider, slot) in [
            ("optionsScreenShakeScale", "options.screenShakeScale"),
            ("optionsA11yViewFeelScale", "options.viewFeelScale"),
            ("optionsMasterVolume", "options.masterVolume"),
            ("optionsSfxVolume", "options.sfxVolume"),
            ("optionsMusicVolume", "options.musicVolume"),
            ("optionsUiVolume", "options.uiVolume"),
        ] {
            let slider = find_slider(&options_tree.root, slider)
                .unwrap_or_else(|| panic!("{slider} is reachable in the options tree"));
            assert_eq!(slider.bind.source, BindSource::Slot { slot: slot.into() });
        }
        let sensitivity = find_slider(&options_tree.root, "optionsMouseSensitivity")
            .expect("mouse sensitivity slider is reachable in the options tree");
        assert_eq!(sensitivity.label, None);
        assert_eq!(
            sensitivity.labelled_by.as_deref(),
            Some("optionsMouseSensitivityLabel")
        );
        let display = sensitivity
            .value_display
            .as_ref()
            .expect("mouse sensitivity exposes presentation units");
        assert!((display.min - 1.0).abs() <= f32::EPSILON);
        assert!((display.max - 100.0).abs() <= f32::EPSILON);
        assert_eq!(display.suffix, "%");
        assert_eq!(display.decimal_places, Some(0));
        assert_eq!(
            button_action(&options_tree.root, "optionsBack"),
            Some(postretro_ui::actions::CLOSE_DIALOG_ACTION)
        );
        let high = find_button(&options_tree.root, "optionsShadowHigh")
            .expect("shadow high radio button is reachable in the options tree");
        let checked = high.checked.as_ref().expect("radio exposes checked state");
        assert_eq!(high.bind.as_ref(), Some(checked));
        assert!(
            high.style_ranges.is_some(),
            "radio highlight is value-driven"
        );
        assert_eq!(
            checked.source,
            BindSource::Slot {
                slot: "options.shadowQuality".into()
            }
        );
        assert_eq!(checked.equals, Some(PredicateValue::String("high".into())));

        let graphics_panel = find_by_id(&options_tree.root, "optionsPanelGraphics")
            .expect("graphics panel is in the options tree");
        for (id, slot, value) in [
            ("optionsWindowed", "options.windowMode", "windowed"),
            ("optionsBorderless", "options.windowMode", "borderless"),
            ("optionsExclusive", "options.windowMode", "exclusive"),
            ("optionsReflectionOff", "options.reflectionQuality", "off"),
            ("optionsReflectionLow", "options.reflectionQuality", "low"),
            (
                "optionsReflectionMedium",
                "options.reflectionQuality",
                "medium",
            ),
            ("optionsReflectionHigh", "options.reflectionQuality", "high"),
            (
                "optionsReflectionVeryHigh",
                "options.reflectionQuality",
                "very_high",
            ),
            (
                "optionsReflectionUltra",
                "options.reflectionQuality",
                "ultra",
            ),
        ] {
            let button =
                find_button(graphics_panel, id).unwrap_or_else(|| panic!("{id} is a radio button"));
            assert_eq!(button.role, Some(Role::Radio));
            let checked = button
                .checked
                .as_ref()
                .expect("radio exposes checked state");
            assert_eq!(button.bind.as_ref(), Some(checked));
            assert_eq!(checked.source, BindSource::Slot { slot: slot.into() });
            assert_eq!(checked.equals, Some(PredicateValue::String(value.into())));
            assert_eq!(button.on_press, format!("frontend.{slot}.{value}"));
            let reaction = manifest
                .reactions
                .iter()
                .find(|reaction| reaction.reaction.name == button.on_press)
                .unwrap_or_else(|| panic!("{id} names a registered reaction"));
            let ReactionDescriptor::Primitive(primitive) = &reaction.reaction.descriptor else {
                panic!("{id} reaction is a primitive");
            };
            assert_eq!(primitive.primitive, "setState");
            assert_eq!(
                primitive.args,
                serde_json::json!({ "slot": slot, "value": value })
            );
        }
        for (id, action) in [
            ("displayModePrev", "ui.displayMode.previous"),
            ("displayModeNext", "ui.displayMode.next"),
        ] {
            assert_eq!(button_action(graphics_panel, id), Some(action));
        }
        let display_label = find_by_id(graphics_panel, "optionsDisplayModeLabel")
            .expect("display-mode label is in the graphics panel");
        let Widget::VStack(display_label) = display_label else {
            panic!("display-mode label groups the three mode-specific labels");
        };
        let expected_slots = [
            "window.displayModeWidth",
            "window.displayModeHeight",
            "window.displayModeRefreshHz",
        ];
        for (value, suffix, opacity) in [
            ("windowed", "", 1.0),
            ("exclusive", "Exclusive", 1.0),
            ("borderless", "Borderless", 0.8),
        ] {
            let visible_when = Predicate {
                source: BindSource::Slot {
                    slot: "options.windowMode".into(),
                },
                equals: Some(PredicateValue::String(value.into())),
                compare: None,
            };
            let label = display_label
                .children
                .iter()
                .find_map(|widget| match widget {
                    Widget::Text(text) if text.visible_when.as_ref() == Some(&visible_when) => {
                        Some(text)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{value} display-mode label has its own visibility"));
            assert_eq!(
                label.color,
                postretro_ui::descriptor::ColorValue::Literal([1.0, 1.0, 1.0, opacity])
            );

            let mut panel_widgets = Vec::new();
            collect_widgets(graphics_panel, &mut panel_widgets);
            let controls = panel_widgets
                .iter()
                .filter_map(|widget| match widget {
                    Widget::VStack(container)
                        if container.visible_when.as_ref() == Some(&visible_when) =>
                    {
                        Some(*widget)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                controls.len(),
                1,
                "one display-mode control group is shown for {value}"
            );
            let mut control_widgets = Vec::new();
            collect_widgets(controls[0], &mut control_widgets);
            for (base_id, action) in [
                ("displayModePrev", "ui.displayMode.previous"),
                ("displayModeNext", "ui.displayMode.next"),
            ] {
                let id = format!("{base_id}{suffix}");
                let button = find_button(controls[0], &id)
                    .unwrap_or_else(|| panic!("{value} display-mode group includes {id}"));
                assert_eq!(button.on_press, action);
                assert_eq!(button.visible_when, None);
                assert_eq!(button.bind.as_ref(), Some(&visible_when));
                assert_eq!(button.disabled, value == "borderless");
                let color = button.style_ranges.as_ref().unwrap().entries[0]
                    .color
                    .as_ref()
                    .unwrap();
                assert_eq!(
                    color,
                    &postretro_ui::descriptor::ColorValue::Literal([1.0, 1.0, 1.0, opacity])
                );
            }
            let apply_variants: &[(&str, bool, f32)] = if value == "borderless" {
                &[("displayModeApply", true, 0.8)]
            } else {
                &[
                    ("displayModeApply", false, 1.0),
                    ("displayModeApplyDisabled", true, 0.8),
                ]
            };
            for (base_id, disabled, alpha) in apply_variants {
                let id = format!("{base_id}{suffix}");
                let button = find_button(controls[0], &id).unwrap();
                assert_eq!(button.on_press, "ui.displayMode.apply");
                assert_eq!(button.visible_when, None);
                assert_eq!(button.bind.as_ref(), Some(&visible_when));
                assert_eq!(button.disabled, *disabled);
                assert_eq!(
                    button.style_ranges.as_ref().unwrap().entries[0]
                        .color
                        .as_ref()
                        .unwrap(),
                    &postretro_ui::descriptor::ColorValue::Literal([1.0, 1.0, 1.0, *alpha])
                );
                if value != "borderless" {
                    let predicate = Predicate {
                        source: BindSource::Slot {
                            slot: "window.displayModeCanApply".into(),
                        },
                        equals: Some(PredicateValue::Boolean(!*disabled)),
                        compare: None,
                    };
                    assert!(
                        control_widgets.iter().any(|widget| match widget {
                            Widget::VStack(container)
                                if container.visible_when.as_ref() == Some(&predicate) =>
                                find_button(widget, &id).is_some(),
                            _ => false,
                        }),
                        "{id} is guarded by its eligibility predicate"
                    );
                }
            }

            let mut display_bindings = Vec::new();
            for widget in &control_widgets {
                if let Widget::Text(text) = widget
                    && let Some(bind) = &text.bind
                    && let BindSource::Slot { slot } = &bind.source
                    && slot.starts_with("window.displayMode")
                {
                    display_bindings.push(slot.as_str());
                    assert_eq!(
                        text.visible_when, None,
                        "the parent control group owns {value} text visibility",
                    );
                    assert_eq!(
                        text.color,
                        postretro_ui::descriptor::ColorValue::Literal([1.0, 1.0, 1.0, opacity]),
                        "{value} display text uses the branch opacity",
                    );
                }
            }
            assert_eq!(
                display_bindings, expected_slots,
                "{value} display-mode row binds size and refresh to readonly window slots",
            );
        }

        let reaction = manifest
            .reactions
            .iter()
            .find(|reaction| reaction.reaction.name == high.on_press)
            .expect("shadow high button names a registered reaction");
        let ReactionDescriptor::Primitive(primitive) = &reaction.reaction.descriptor else {
            panic!("shadow high reaction is a primitive");
        };
        assert_eq!(primitive.primitive, "setState");
        assert_eq!(
            primitive.args,
            serde_json::json!({ "slot": "options.shadowQuality", "value": "high" })
        );
    }

    #[test]
    fn nav_menu_policy_opens_closes_pause_and_ignores_other_modals() {
        use postretro_ui::descriptor::{
            Align, AnchoredTree, CaptureMode, ContainerWidget, SpacingValue, Widget,
        };
        use postretro_ui::layout::Anchor;
        use postretro_ui::modal_stack::{ModalStack, ScopeTier};

        fn capturing_tree() -> AnchoredTree {
            AnchoredTree {
                anchor: Anchor::Center,
                offset: [0.0, 0.0],
                root: Widget::VStack(ContainerWidget {
                    gap: SpacingValue::Literal(0.0),
                    padding: SpacingValue::Literal(0.0),
                    align: Align::Start,
                    width: None,
                    scroll: None,
                    fill: None,
                    border: None,
                    id: None,
                    focus_neighbors: Default::default(),
                    focus: None,
                    local_state: None,
                    visible_when: None,
                    role: None,
                    children: Vec::new(),
                }),
                capture_mode: CaptureMode::Capture,
                initial_focus: None,
                text_entry_target: None,
                accessible_name: None,
                role: None,
                restore_on_return: None,
                background: None,
            }
        }

        let mut stack = ModalStack::new();
        stack.registry_mut().register(
            postretro_ui::demo::PAUSE_MENU_NAME,
            capturing_tree(),
            ScopeTier::Engine,
            false,
        );
        stack
            .registry_mut()
            .register("dialog", capturing_tree(), ScopeTier::Engine, false);

        apply_pause_menu_nav_policy(&mut stack);
        assert_eq!(
            stack.active_name(),
            Some(postretro_ui::demo::PAUSE_MENU_NAME),
            "nav.menu opens pauseMenu on an empty modal stack",
        );

        apply_pause_menu_nav_policy(&mut stack);
        assert!(
            stack.is_empty(),
            "nav.menu closes pauseMenu when it is the active modal",
        );

        stack.push_named("dialog", None);
        apply_pause_menu_nav_policy(&mut stack);
        assert_eq!(
            stack.active_name(),
            Some("dialog"),
            "nav.menu is ignored while another modal is active",
        );
        assert_eq!(stack.len(), 1);

        // Cancel from a submenu opened from the pause menu (the options
        // screen) returns to the pause menu; cancel again closes it.
        stack.clear_pushed();
        stack
            .registry_mut()
            .register("options", capturing_tree(), ScopeTier::Mod, false);
        apply_pause_menu_nav_policy(&mut stack);
        stack.push_named("options", None);
        apply_running_cancel_policy(&mut stack, false);
        assert_eq!(
            stack.active_name(),
            Some(postretro_ui::demo::PAUSE_MENU_NAME),
            "cancel pops the submenu and reveals the pause menu",
        );
        assert_eq!(stack.len(), 1, "the options tree is popped");
        apply_running_cancel_policy(&mut stack, false);
        assert!(stack.is_empty(), "cancel closes the pause menu as before");

        // A tree with no pause menu beneath owns its own cancel policy.
        stack.push_named("dialog", None);
        apply_running_cancel_policy(&mut stack, false);
        assert_eq!(stack.active_name(), Some("dialog"));
    }

    // --- resolve_crouch_intent (input-layer toggle/hold derivation) ---

    #[test]
    fn crouch_hold_tracks_button_level() {
        // Hold mode: the resolved bit mirrors the button's active level
        // (Pressed | Held), and the latch is never consulted/mutated.
        let mut latch = false;
        assert!(resolve_crouch_intent(
            CrouchMode::Hold,
            ButtonState::Pressed,
            &mut latch
        ));
        assert!(resolve_crouch_intent(
            CrouchMode::Hold,
            ButtonState::Held,
            &mut latch
        ));
        assert!(!resolve_crouch_intent(
            CrouchMode::Hold,
            ButtonState::Released,
            &mut latch
        ));
        assert!(!resolve_crouch_intent(
            CrouchMode::Hold,
            ButtonState::Inactive,
            &mut latch
        ));
        // Latch is inert in hold mode.
        assert!(!latch);
    }

    #[test]
    fn crouch_toggle_flips_on_press_rising_edge() {
        let mut latch = false;
        // First press latches ON.
        assert!(resolve_crouch_intent(
            CrouchMode::Toggle,
            ButtonState::Pressed,
            &mut latch
        ));
        // Held does not re-flip — the latch stays ON across the hold.
        assert!(resolve_crouch_intent(
            CrouchMode::Toggle,
            ButtonState::Held,
            &mut latch
        ));
        // Release does not flip either.
        assert!(resolve_crouch_intent(
            CrouchMode::Toggle,
            ButtonState::Released,
            &mut latch
        ));
        assert!(resolve_crouch_intent(
            CrouchMode::Toggle,
            ButtonState::Inactive,
            &mut latch
        ));
        // A SECOND press (fresh rising edge) latches OFF.
        assert!(!resolve_crouch_intent(
            CrouchMode::Toggle,
            ButtonState::Pressed,
            &mut latch
        ));
        // ...and stays off while held.
        assert!(!resolve_crouch_intent(
            CrouchMode::Toggle,
            ButtonState::Held,
            &mut latch
        ));
    }

    /// Epsilon for angle and matrix-element comparisons. Mouse-driven yaw
    /// deltas at default sensitivity land around 1e-1 radians, so 1e-5 is
    /// comfortably tight without being flaky on f32 round-off.
    const EPSILON: f32 = 1e-5;

    /// On a frame with zero ticks, accumulated mouse delta must rotate the
    /// camera *and* change the rendered view-projection matrix. Both checks
    /// are required: `RenderCamera::new` takes yaw/pitch as arguments, so an
    /// updated `camera.yaw` alone does not prove rendering sees it.
    #[test]
    fn mouse_delta_applied_on_zero_tick_frame() {
        let mut sys = InputSystem::new(default_bindings());
        let mut camera = Camera::new(Vec3::ZERO, 0.0, 0.0);

        // Accumulate a large horizontal mouse delta. At default sensitivity
        // (0.002 rad/unit) and scale -1.0 this produces yaw_displacement
        // of -0.2 radians — well above EPSILON.
        sys.handle_mouse_delta(100.0, 0.0);
        let look = sys.drain_look_inputs();

        // A 5ms elapsed frame is well below the 16.667ms tick duration, so
        // the accumulator produces zero ticks but still reports a positive
        // frame_dt — the frame shape the look path must handle.
        let initial_state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(initial_state);
        let result = timing.accumulate(Duration::from_millis(5));
        assert_eq!(result.ticks, 0, "5ms elapsed must not produce a tick");
        assert!(
            result.frame_dt > 0.0,
            "frame_dt must be positive on a non-zero elapsed frame",
        );

        // Mirror production: rotate once per render frame, before the (here
        // absent) tick loop.
        camera.rotate(
            look.yaw_delta(result.frame_dt),
            look.pitch_delta(result.frame_dt),
        );

        // Camera yaw must reflect the mouse motion.
        assert!(
            camera.yaw.abs() > EPSILON,
            "camera.yaw should have changed from 0.0, got {}",
            camera.yaw,
        );

        // View-projection assertion — the load-bearing check. Build the
        // baseline matrix with yaw/pitch = 0 and the post-rotation matrix
        // with the camera's actual yaw/pitch. Position is identical in both
        // cases, so any element-wise difference must come from the rotation.
        let aspect = camera.aspect();
        let baseline =
            crate::camera::RenderCamera::new(Vec3::ZERO, aspect, 0.0, 0.0, 0.0, Vec3::ZERO, 0.0)
                .view_projection;
        let rotated = crate::camera::RenderCamera::new(
            Vec3::ZERO,
            aspect,
            camera.yaw,
            camera.pitch,
            0.0,
            Vec3::ZERO,
            0.0,
        )
        .view_projection;

        let baseline_cols = baseline.to_cols_array();
        let rotated_cols = rotated.to_cols_array();
        let any_differs = baseline_cols
            .iter()
            .zip(rotated_cols.iter())
            .any(|(a, b)| (a - b).abs() > EPSILON);
        assert!(
            any_differs,
            "render_camera view projection must differ after applying mouse-driven yaw; \
             baseline={:?} rotated={:?}",
            baseline_cols, rotated_cols,
        );
    }

    #[test]
    fn dependency_reload_requests_rerun_mod_init() {
        // Dependency classification happens in ScriptRuntime; the frame loop
        // queues staged mod-init only for paths that matched that active set.
        assert!(reload_summary_requires_mod_init(ReloadSummary {
            mod_init: true,
        }));
        assert!(!reload_summary_requires_mod_init(ReloadSummary::default()));
    }

    fn staged_tree(name: &str) -> RegisteredUiTree {
        use postretro_ui::descriptor::{
            Align, AnchoredTree, CaptureMode, ContainerWidget, SpacingValue, Widget,
        };
        use postretro_ui::layout::Anchor;

        RegisteredUiTree {
            name: name.to_string(),
            tree: AnchoredTree {
                anchor: Anchor::TopLeft,
                offset: [0.0, 0.0],
                root: Widget::VStack(ContainerWidget {
                    gap: SpacingValue::Literal(0.0),
                    padding: SpacingValue::Literal(0.0),
                    align: Align::Start,
                    width: None,
                    scroll: None,
                    fill: None,
                    border: None,
                    id: None,
                    focus_neighbors: Default::default(),
                    focus: None,
                    local_state: None,
                    visible_when: None,
                    role: None,
                    children: Vec::new(),
                }),
                capture_mode: CaptureMode::Passthrough,
                initial_focus: None,
                text_entry_target: None,
                accessible_name: None,
                role: None,
                restore_on_return: None,
                background: None,
            },
            always_on: true,
            hide_below: false,
        }
    }

    fn staged_built_ui_result(generation: u64) -> StagedManifestBuildResult {
        use std::collections::HashMap;

        StagedManifestBuildResult {
            generation,
            mod_root: PathBuf::from("content/dev"),
            status: StagedManifestBuildStatus::Built(Box::new(
                postretro_scripting_core::staged_manifest::StagedManifest {
                    name: "UiCommit".to_string(),
                    id: "ui-commit".to_string(),
                    version: "1".to_string(),
                    input: None,
                    render: Default::default(),
                    movers: Default::default(),
                    audio: Default::default(),
                    switching: Default::default(),
                    default_weapon_placement: None,
                    entities: Vec::new(),
                    factions: Default::default(),
                    sentiment: Vec::new(),
                    faction_sentiment_decay: 0.0,
                    entity_faction_names: Vec::new(),
                    fluids: Default::default(),
                    ghost_styles: Default::default(),
                    maps: Vec::new(),
                    reactions: Vec::new(),
                    crossings: Vec::new(),
                    events: Vec::new(),
                    trigger_events: Vec::new(),
                    trigger_pools: Vec::new(),
                    default_npc_life_states: None,
                    corpse_budget: None,
                    npc_events: Vec::new(),
                    player_events: Vec::new(),
                    ui_trees: vec![staged_tree("hud")],
                    presentation_templates: Vec::new(),
                    presentation_overlays: Vec::new(),
                    theme: ModThemeTokens {
                        colors: HashMap::from([("critical".to_string(), [0.25, 0.5, 0.75, 1.0])]),
                        ..Default::default()
                    },
                    frontend: Some(Frontend {
                        menu_tree: "mainMenu".to_string(),
                        background_level: Some("backdrop".to_string()),
                        camera: MenuCamera {
                            position: [1.0, 2.0, 3.0],
                            yaw: 0.25,
                            pitch: -0.5,
                        },
                    }),
                    ui_images: Default::default(),
                    loading: Default::default(),
                    saves: None,
                    store_declarations: Default::default(),
                    defense: Default::default(),
                    attack_budgets: Default::default(),
                    dependency_paths: Vec::new(),
                },
            )),
            diagnostics: Vec::new(),
        }
    }

    #[test]
    fn staged_ui_payload_exists_only_for_successful_current_commit() {
        let result = staged_built_ui_result(9);
        let committed = StagedManifestCommitOutcome::Committed {
            generation: 9,
            descriptor_count: 0,
            applied_actions: 0,
            dropped_missing_targets: 0,
            changed_movement_entities: Vec::new(),
        };
        let (trees, theme, frontend) = staged_ui_commit_payload(&result, &committed)
            .expect("successful current staged result commits UI/theme/frontend");
        assert_eq!(trees.len(), 1);
        assert_eq!(trees[0].name, "hud");
        assert_eq!(theme.colors["critical"], [0.25, 0.5, 0.75, 1.0]);
        assert_eq!(
            frontend
                .as_ref()
                .map(|frontend| frontend.menu_tree.as_str()),
            Some("mainMenu")
        );

        for outcome in [
            StagedManifestCommitOutcome::DiscardedStale {
                generation: 8,
                latest_requested: Some(9),
            },
            StagedManifestCommitOutcome::FailedBuild { generation: 9 },
            StagedManifestCommitOutcome::Rejected {
                generation: 9,
                reason: "schema rejected".to_string(),
            },
        ] {
            assert!(
                staged_ui_commit_payload(&result, &outcome).is_none(),
                "non-committed staged outcomes must preserve current UI/theme"
            );
        }
    }

    #[test]
    fn no_start_script_staged_commit_clears_mod_ui_and_theme_snapshot() {
        let result = StagedManifestBuildResult {
            generation: 10,
            mod_root: PathBuf::from("content/dev"),
            status: StagedManifestBuildStatus::NoStartScript,
            diagnostics: Vec::new(),
        };
        let outcome = StagedManifestCommitOutcome::Committed {
            generation: 10,
            descriptor_count: 0,
            applied_actions: 0,
            dropped_missing_targets: 0,
            changed_movement_entities: Vec::new(),
        };

        let (trees, theme, frontend) =
            staged_ui_commit_payload(&result, &outcome).expect("no-start commit is a snapshot");
        assert!(trees.is_empty());
        assert_eq!(theme, ModThemeTokens::default());
        assert_eq!(frontend, None);
    }

    // --- G1b drain-before-drop lifecycle invariant (Task 6) -----------------

    /// RAII temp mod root mirroring `runtime.rs`'s test helper: a fresh dir under
    /// `std::env::temp_dir()`, removed on drop so a panic leaks nothing.
    struct TempModRoot(std::path::PathBuf);
    impl std::ops::Deref for TempModRoot {
        type Target = std::path::Path;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
    impl Drop for TempModRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn temp_mod_root(name: &str) -> TempModRoot {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "postretro_g1b_drain_test_{}_{}_{name}",
            std::process::id(),
            n,
        ));
        std::fs::create_dir_all(&p).unwrap();
        TempModRoot(p)
    }

    fn test_runtime() -> ScriptRuntime {
        let ctx = ScriptCtx::new();
        let mut registry = PrimitiveRegistry::new();
        register_all(&mut registry, ctx.clone());
        ScriptRuntime::new(&registry, &ScriptRuntimeConfig::default(), &ctx).unwrap()
    }

    #[test]
    fn ui_registrations_drain_after_mod_init_returns_with_no_vm_resident_then_render() {
        // Drain-before-drop, the assertable half: `run_mod_init` creates AND drops
        // the authoring VM context *within* the call (scripting.md §2/§11), then
        // stores the manifest as plain Rust. So when `run_mod_init` RETURNS, the VM
        // is already gone and the UI registrations survive as owned data on the
        // manifest. The App then drains that data into the registry (the ordering
        // `App` enforces at main.rs's mod-init handler) — provably after the VM
        // drop, because the VM cannot outlive `run_mod_init`. A frame then renders
        // the registered tree with no VM anywhere in scope.
        let dir = temp_mod_root("drain_order");
        std::fs::write(
            dir.join("start-script.js"),
            r#"
            globalThis.__postretroModManifest = {
                name: "DrainMod",
                id: "drain-mod",
                version: "1",
                uiTrees: [
                    { name: "banner", alwaysOn: true,
                      tree: { anchor: "top", offset: [0.0, 0.0],
                              root: { kind: "text", content: "REGISTERED", fontSize: 18.0, color: [1.0,1.0,1.0,1.0] } } },
                ],
            };
            "#,
        )
        .unwrap();

        let mut rt = test_runtime();
        rt.run_mod_init(&dir).expect("mod-init succeeds");

        // `run_mod_init` has returned: the VM it built is dropped. The manifest
        // carries the registrations as plain Rust (no live VM reference).
        let trees = {
            let manifest = rt.mod_manifest().expect("manifest present after mod-init");
            assert_eq!(manifest.ui_trees.len(), 1, "the UI tree survived as data");
            manifest.ui_trees.clone()
        };

        // Drain into the tiered registry AFTER the VM is gone — the exact ordering
        // the App's mod-init handler enforces (drain, then the VM has already
        // dropped inside run_mod_init).
        let mut stack = postretro_ui::modal_stack::ModalStack::new();
        stack.register_script_trees(trees, postretro_ui::modal_stack::ScopeTier::Mod);

        // A frame renders the registered tree with NO VM resident: resolve by name
        // and build draw data from the resolved descriptor alone.
        let resolved = stack
            .tree("banner")
            .expect("registered tree resolves by name");
        let theme = postretro_ui::theme::UiTheme::engine_default();
        let mut ui = postretro_ui::tree::UiTree::from_descriptor(resolved, &theme);
        let mut fs = postretro_ui::text::build_embedded_font_system();
        let data = ui.build_draw_data_retained(
            [1280, 720],
            &mut fs,
            &postretro_ui::tree::ImageSizes::new(),
            &std::collections::HashMap::new(),
            &postretro_ui::tree::CellValues::new(),
            0.0,
        );
        assert!(
            data.texts.iter().any(|t| t.content == "REGISTERED"),
            "the registered UI renders from drained data with no VM resident",
        );
    }

    #[test]
    fn malformed_theme_token_is_skipped_and_mod_init_still_succeeds() {
        // A structurally-broken `theme` token (a color that is not a [r,g,b,a]
        // tuple) is logged and skipped per-token (`ui.md` §5) rather than
        // aborting the mod — consistent with the `uiTrees` per-entry skip and the
        // Luau theme twin. The mod still loads: its name and any valid sibling
        // token survive; only the malformed token is degraded out. Boot never
        // aborts and never panics.
        let dir = temp_mod_root("bad_theme");
        std::fs::write(
            dir.join("start-script.js"),
            r#"
            globalThis.__postretroModManifest = {
                name: "BadThemeMod",
                id: "bad-theme-mod",
                version: "1",
                theme: { colors: { critical: "not-an-rgba-array", ok: [1, 0, 0, 1] } },
            };
            "#,
        )
        .unwrap();

        let mut rt = test_runtime();
        rt.run_mod_init(&dir)
            .expect("a wrong-type theme token is skipped, not a fatal error");
        let manifest = rt
            .mod_manifest()
            .expect("the manifest still drains despite the bad token");
        // The rest of the manifest still drains.
        assert_eq!(manifest.name, "BadThemeMod");
        // The malformed token is degraded out; the valid sibling token survives.
        assert!(
            !manifest.theme.colors.contains_key("critical"),
            "the malformed `critical` color token should be skipped",
        );
        assert!(
            manifest.theme.colors.contains_key("ok"),
            "the valid `ok` color token should still drain",
        );
    }

    /// Mirrors the consumed-event gate in `window_event` for keyboard input:
    /// when egui reports `consumed`, only the `ToggleDebugPanel` chord is
    /// allowed to fire; every other resolved diagnostic action is dropped and
    /// no input-system forwarding happens.
    ///
    /// This is a unit test of the gate's *decision* — exercising the full
    /// `App::window_event` path would require a window and GPU, which tests
    /// run without (see context/lib/testing_guide.md §3).
    #[cfg(feature = "dev-tools")]
    #[test]
    fn consumed_event_gate_passes_only_toggle_debug_panel() {
        use crate::input::{DiagnosticAction, DiagnosticInputs, default_diagnostic_chords};
        use winit::keyboard::KeyCode;

        // Helper mirroring the consumed-branch decision in `window_event`:
        // returns `Some(action)` only if the chord is `ToggleDebugPanel`.
        fn consumed_gate(
            diagnostics: &mut DiagnosticInputs,
            code: KeyCode,
            pressed: bool,
            repeat: bool,
        ) -> Option<DiagnosticAction> {
            diagnostics
                .handle_key(code, pressed, repeat)
                .filter(|a| *a == DiagnosticAction::ToggleDebugPanel)
        }

        let mut diagnostics = DiagnosticInputs::new(default_diagnostic_chords());
        // Modifier-only events are still forwarded so the resolver's
        // Alt+Shift state stays current under the consumed gate.
        diagnostics.handle_key(KeyCode::ShiftLeft, true, false);
        diagnostics.handle_key(KeyCode::AltLeft, true, false);

        for code in [
            KeyCode::Backslash,
            KeyCode::Digit1,
            KeyCode::KeyV,
            KeyCode::KeyP,
            KeyCode::KeyN,
            KeyCode::KeyA,
            KeyCode::KeyL,
            KeyCode::KeyG,
        ] {
            let blocked = consumed_gate(&mut diagnostics, code, true, false);
            assert_eq!(
                blocked, None,
                "consumed-event gate must suppress non-toggle diagnostic chord {code:?}",
            );
        }

        assert_eq!(
            consumed_gate(&mut diagnostics, KeyCode::Backquote, true, false),
            Some(DiagnosticAction::ToggleDebugPanel),
            "consumed-event gate must allow ToggleDebugPanel through",
        );
    }

    #[cfg(feature = "dev-tools")]
    #[test]
    fn drawable_visible_cell_mask_derives_only_from_drawable_visible_cells() {
        assert_eq!(
            drawable_visible_cell_mask(4, &VisibleCells::Culled(vec![1, 3, 99])),
            Some(vec![false, true, false, true]),
        );
        // DrawAll is an all-visible sentinel. The BVH overlay interprets the
        // absent mask as unfiltered/all-visible when visible-cells-only is on.
        assert_eq!(drawable_visible_cell_mask(4, &VisibleCells::DrawAll), None);
    }

    /// Regression: on a multi-tick frame, look rotation must be applied
    /// exactly once (at render rate), not once per tick. Applying it in the
    /// tick loop would multiply the delta by `ticks` and send the view
    /// spinning.
    #[test]
    fn mouse_delta_not_multiplied_on_multi_tick_frame() {
        let mut sys = InputSystem::new(default_bindings());
        let mut camera = Camera::new(Vec3::ZERO, 0.0, 0.0);

        sys.handle_mouse_delta(100.0, 0.0);
        let look = sys.drain_look_inputs();

        // Force exactly 3 ticks by advancing the accumulator by 3 * TICK_DURATION.
        let initial_state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(initial_state);
        let result = timing.accumulate(TICK_DURATION * 3);
        assert_eq!(result.ticks, 3, "TICK_DURATION * 3 must produce 3 ticks");

        // Production code rotates once before the tick loop and never inside
        // it. Mirror that: one rotation call, regardless of tick count.
        camera.rotate(
            look.yaw_delta(result.frame_dt),
            look.pitch_delta(result.frame_dt),
        );

        // The expected yaw is the single-application delta. Compute it the
        // same way the production code does on a fresh system to avoid
        // analytic drift from the binding table.
        let mut reference_sys = InputSystem::new(default_bindings());
        reference_sys.handle_mouse_delta(100.0, 0.0);
        let reference_look = reference_sys.drain_look_inputs();
        let expected_yaw = reference_look.yaw_delta(result.frame_dt);

        assert!(
            (camera.yaw - expected_yaw).abs() < EPSILON,
            "camera.yaw should equal single-application delta {} (not 3x), got {}",
            expected_yaw,
            camera.yaw,
        );
    }

    // --- Level-load model sweep (distinct-model dedup) ---
    //
    // After classname dispatch spawns one `MeshComponent` entity per `prop_mesh`
    // placement, the sweep collects the distinct `model` handles and uploads each
    // exactly once. `distinct_mesh_models` is the GPU-free collection half — the
    // upload itself needs a GPU (untestable per testing_guide), so we pin the
    // dedup/collection as pure logic here. Empty handles (absent/empty `model`)
    // have nothing to upload and are skipped.

    fn spawn_mesh_entity(registry: &mut postretro_entities::EntityRegistry, model: &str) {
        use postretro_entities::Transform;
        use postretro_entities::components::mesh::MeshComponent;

        let id = registry.spawn(Transform::default());
        registry
            .set_component(id, MeshComponent::stateless(model.to_string()))
            .expect("freshly spawned id is live");
    }

    fn test_model_hit_zones(
        sockets: std::collections::HashMap<String, postretro_model::gltf_loader::SocketBinding>,
    ) -> scripting_systems::hit_zones::ModelHitZones {
        use std::sync::Arc;

        scripting_systems::hit_zones::ModelHitZones::for_test(
            Arc::new(postretro_model::skeleton::Skeleton::default()),
            Arc::new(Vec::new()),
            Vec::new(),
            sockets,
            None,
            Vec::new(),
            Arc::new(postretro_model::pose_modifier::PoseModifierStack::default()),
        )
    }

    fn attachment_resolution_store(
        holder_model: &str,
        sockets: std::collections::HashMap<String, postretro_model::gltf_loader::SocketBinding>,
        attachment_models: &[&str],
    ) -> scripting_systems::hit_zones::HitZoneStore {
        let mut store = scripting_systems::hit_zones::HitZoneStore::new();
        store.insert_for_test(
            postretro_model::ModelHandle::from(holder_model),
            test_model_hit_zones(sockets),
        );
        for attachment_model in attachment_models {
            store.insert_for_test(
                postretro_model::ModelHandle::from(*attachment_model),
                test_model_hit_zones(Default::default()),
            );
        }
        store
    }

    #[test]
    fn distinct_mesh_models_dedups_repeated_handles() {
        use postretro_entities::EntityRegistry;

        let mut registry = EntityRegistry::new();
        spawn_mesh_entity(&mut registry, "models/a/scene.gltf");
        spawn_mesh_entity(&mut registry, "models/b/scene.gltf");
        spawn_mesh_entity(&mut registry, "models/a/scene.gltf");

        let models = distinct_mesh_models(&registry);
        // Two distinct paths despite three entities — each path uploads once.
        assert_eq!(models.len(), 2);
        assert!(models.contains(&"models/a/scene.gltf".to_string()));
        assert!(models.contains(&"models/b/scene.gltf".to_string()));
    }

    #[test]
    fn distinct_mesh_models_skips_empty_handles() {
        use postretro_entities::EntityRegistry;

        // A `prop_mesh` with an absent/empty `model` spawns with an empty handle
        // (logged at spawn); there is nothing to upload, so the sweep skips it.
        let mut registry = EntityRegistry::new();
        spawn_mesh_entity(&mut registry, "");
        spawn_mesh_entity(&mut registry, "models/a/scene.gltf");

        let models = distinct_mesh_models(&registry);
        assert_eq!(models, vec!["models/a/scene.gltf".to_string()]);
    }

    #[test]
    fn distinct_mesh_models_includes_attachment_handles_once() {
        use postretro_entities::components::mesh::MeshComponent;
        use postretro_entities::{EntityRegistry, Transform};

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                MeshComponent::stateless("models/holder.gltf".to_string()).with_attachments([
                    ("hand".to_string(), "models/prop.gltf".to_string()),
                    ("hip".to_string(), "models/prop.gltf".to_string()),
                    ("unused".to_string(), "".to_string()),
                ]),
            )
            .expect("fresh mesh entity accepts its component");

        assert_eq!(
            distinct_mesh_models(&registry),
            vec![
                "models/holder.gltf".to_string(),
                "models/prop.gltf".to_string(),
            ],
            "holder and attachment handles join one first-seen, deduplicated upload union"
        );
    }

    #[test]
    fn distinct_mesh_models_empty_when_no_mesh_entities() {
        use postretro_entities::EntityRegistry;

        let registry = EntityRegistry::new();
        assert!(distinct_mesh_models(&registry).is_empty());
    }

    // Regression: the level-load model sweep + clip resolve ran BEFORE the
    // data-archetype dispatch, so descriptor-spawned animated meshes never had
    // their `clip_index` filled (every state stayed `None` → setAnimationState
    // no-ops). The sweep now runs AFTER archetype dispatch. This pins the seam:
    // when resolve runs against a registry that already holds a
    // descriptor-style mesh entity (unresolved `clip_index: None` states), it
    // resolves the indices — proving the resolve sees descriptor-spawned meshes.
    #[test]
    fn resolve_after_archetype_dispatch_fills_descriptor_mesh_clip_index() {
        use postretro_entities::components::mesh::{
            AnimationState, DEFAULT_CROSSFADE_MS, InterruptPolicy, MeshAnimation, MeshComponent,
        };
        use postretro_entities::{EntityRegistry, Transform};
        use std::collections::HashMap;

        // A descriptor-declared animated mesh as it exists right after
        // `apply_data_archetype_dispatch`: states present, every `clip_index`
        // still `None` (the dispatch builds states but does not resolve them).
        let unresolved = |clip: &str| AnimationState {
            clip: clip.into(),
            looping: true,
            crossfade_ms: DEFAULT_CROSSFADE_MS,
            interrupt: InterruptPolicy::Smooth,
            travel_speed: None,
            max_playback_rate: None,
            scale_with_speed: true,
            playback_rate: None,
            clip_index: None,
        };
        let mut states = HashMap::new();
        states.insert("idle".to_string(), unresolved("idle_clip"));
        states.insert("attack".to_string(), unresolved("attack_clip"));

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        let unresolved_mesh = MeshComponent {
            model: "models/descriptor_mob/scene.gltf".to_string(),
            animation: Some(MeshAnimation::new(states, "idle".to_string())),
            origin_offset: glam::Vec3::ZERO,
            shadow_bias_scale: 1.0,
            shadow_only: false,
            attachments: Vec::new(),
            pose_inputs: None,
            body_frame: Default::default(),
        };
        registry
            .set_component(id, unresolved_mesh.clone())
            .expect("freshly spawned id is live");

        // Before resolve, the descriptor mesh's model is already visible to the
        // sweep — so the single post-dispatch sweep would upload it.
        let models = distinct_mesh_models(&registry);
        assert!(models.contains(&"models/descriptor_mob/scene.gltf".to_string()));

        // Build the clip table the renderer would produce for this model
        // (glTF index order). Hand-built so no GPU is needed.
        let mut tables = scripting_systems::mesh_anim::MeshClipTables::new();
        let meta = vec![
            postretro_render_cpu::mesh_pass::ClipMetadata {
                name: "idle_clip".to_string(),
                duration: 2.0,
            },
            postretro_render_cpu::mesh_pass::ClipMetadata {
                name: "attack_clip".to_string(),
                duration: 0.8,
            },
        ];
        tables.insert_with_bounds(
            postretro_model::ModelHandle::from("models/descriptor_mob/scene.gltf"),
            &meta,
            postretro_render_data::cone_frustum::Aabb::default(),
        );

        let hit_zone_store = scripting_systems::hit_zones::HitZoneStore::new();
        resolve_mesh_entity_bindings(&mut registry, &tables, &hit_zone_store);

        // The descriptor entity's states are now resolved to concrete glTF
        // indices — the contract that makes `setAnimationState` work at spawn.
        let component = registry
            .get_component::<MeshComponent>(id)
            .expect("mesh component still present");
        let anim = component
            .animation
            .as_ref()
            .expect("animation block present");
        assert_eq!(anim.states.get("idle").unwrap().clip_index, Some(0));
        assert_eq!(anim.states.get("attack").unwrap().clip_index, Some(1));

        // Regression: a listen-host net-slot pawn materializes after this whole-
        // registry install sweep. Its body must resolve immediately even when no
        // weapon exists to trigger the later attachment-change path.
        let accepted_pawn = registry.spawn(Transform::default());
        registry
            .set_component(accepted_pawn, unresolved_mesh)
            .expect("accepted pawn materializes its descriptor mesh");
        resolve_accepted_host_pawn_presentation(
            &mut registry,
            &tables,
            &hit_zone_store,
            accepted_pawn,
        );
        let accepted_animation = registry
            .get_component::<MeshComponent>(accepted_pawn)
            .unwrap()
            .animation
            .as_ref()
            .unwrap();
        assert_eq!(accepted_animation.states["idle"].clip_index, Some(0));
        assert_eq!(accepted_animation.states["attack"].clip_index, Some(1));
    }

    #[test]
    fn spawner_only_archetype_is_preuploaded_for_both_roles_and_host_spawn_resolves_clips() {
        use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
        use postretro_entities::components::mesh::MeshComponent;
        use postretro_entities::components::spawner::SpawnerComponent;
        use postretro_entities::{ComponentKind, EntityRegistry, Transform};

        let mut descriptor = behavior_enemy_descriptor("spawner_only");
        descriptor.mesh.as_mut().unwrap().model = "models/spawner_only.gltf".to_string();
        descriptor.mesh.as_mut().unwrap().attachments =
            [("hand".to_string(), "models/spawner_prop.gltf".to_string())]
                .into_iter()
                .collect();
        let descriptors = vec![descriptor.clone()];

        // There is no pre-placed enemy mesh: both role-specific upload sets must
        // discover this model through the resolved map spawner alone.
        let mut registry = EntityRegistry::new();
        let spawner = registry.spawn(Transform::default());
        registry
            .set_component(
                spawner,
                SpawnerComponent {
                    archetype_name: "spawner_only".to_string(),
                    count: 1,
                    spawned_tags: Vec::new(),
                    keep_corpse: false,
                    resolved: true,
                },
            )
            .unwrap();
        assert!(distinct_mesh_models(&registry).is_empty());
        let spawner_models =
            crate::startup::lifecycle::resolved_spawner_mesh_models(&registry, &descriptors);
        let host_upload_models = spawner_models.clone();
        let client_upload_models = spawner_models;
        assert_eq!(
            host_upload_models,
            vec![
                "models/spawner_only.gltf".to_string(),
                "models/spawner_prop.gltf".to_string(),
            ]
        );
        assert_eq!(client_upload_models, host_upload_models);

        // This stands in for the renderer install hook: the shared upload union
        // builds the clip table before either host spawn or client remote
        // materialization can attach the mesh.
        let mut tables = scripting_systems::mesh_anim::MeshClipTables::new();
        tables.insert_with_bounds(
            postretro_model::ModelHandle::from("models/spawner_only.gltf"),
            &[
                postretro_render_cpu::mesh_pass::ClipMetadata {
                    name: "idle_clip".to_string(),
                    duration: 2.0,
                },
                postretro_render_cpu::mesh_pass::ClipMetadata {
                    name: "attack_clip".to_string(),
                    duration: 0.8,
                },
            ],
            postretro_render_data::cone_frustum::Aabb::default(),
        );
        let hit_zone_store = attachment_resolution_store(
            "models/spawner_only.gltf",
            std::collections::HashMap::from([(
                "hand".to_string(),
                postretro_model::gltf_loader::SocketBinding::SkinnedJoint(0),
            )]),
            &["models/spawner_prop.gltf"],
        );

        let context = crate::spawner::SpawnContext::default();
        context.replace_level_data(
            [("spawner_only".to_string(), descriptor)]
                .into_iter()
                .collect(),
            None,
            &[],
        );
        crate::spawner::spawn_from_spawner_targets(&mut registry, &[spawner], &context);

        let spawned = registry
            .iter_with_kind(ComponentKind::Mesh)
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        assert_eq!(spawned.len(), 1);
        resolve_mesh_entity_bindings_for_entities(
            &mut registry,
            &tables,
            &hit_zone_store,
            context.take_pending_mesh_clip_resolves(),
        );

        let mesh = registry.get_component::<MeshComponent>(spawned[0]).unwrap();
        let animation = mesh.animation.as_ref().unwrap();
        assert_eq!(animation.states["idle"].clip_index, Some(0));
        assert_eq!(animation.states["attack"].clip_index, Some(1));
        assert_eq!(
            mesh.attachments[0].binding,
            postretro_entities::components::mesh::AttachmentBinding::Skinned(0)
        );
    }

    #[test]
    fn resolve_stateless_mesh_attachments_uses_skinned_and_rigid_socket_bindings() {
        use postretro_entities::components::mesh::{AttachmentBinding, MeshComponent};
        use postretro_entities::{EntityRegistry, Transform};

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                MeshComponent::stateless("models/holder.gltf".to_string()).with_attachments([
                    ("hand".to_string(), "models/hand_prop.gltf".to_string()),
                    ("rail".to_string(), "models/rail_prop.gltf".to_string()),
                ]),
            )
            .expect("fresh mesh entity accepts its component");
        let rigid_rest = glam::Mat4::from_translation(glam::Vec3::new(1.0, 2.0, 3.0));
        let store = attachment_resolution_store(
            "models/holder.gltf",
            std::collections::HashMap::from([
                (
                    "hand".to_string(),
                    postretro_model::gltf_loader::SocketBinding::SkinnedJoint(4),
                ),
                (
                    "rail".to_string(),
                    postretro_model::gltf_loader::SocketBinding::RigidRest(rigid_rest),
                ),
            ]),
            &["models/hand_prop.gltf", "models/rail_prop.gltf"],
        );

        resolve_mesh_entity_bindings(
            &mut registry,
            &scripting_systems::mesh_anim::MeshClipTables::new(),
            &store,
        );

        let mesh = registry.get_component::<MeshComponent>(id).unwrap();
        assert!(mesh.animation.is_none(), "holder stays stateless");
        assert_eq!(mesh.attachments[0].binding, AttachmentBinding::Skinned(4));
        assert_eq!(
            mesh.attachments[1].binding,
            AttachmentBinding::Rigid(rigid_rest)
        );
    }

    #[test]
    fn unresolved_attachment_socket_or_model_does_not_block_stateless_holder_resolution() {
        use postretro_entities::components::mesh::{AttachmentBinding, MeshComponent};
        use postretro_entities::{EntityRegistry, Transform};

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                MeshComponent::stateless("models/holder.gltf".to_string()).with_attachments([
                    (
                        "missing_socket".to_string(),
                        "models/loaded_prop.gltf".to_string(),
                    ),
                    ("hand".to_string(), "models/missing_prop.gltf".to_string()),
                ]),
            )
            .expect("fresh mesh entity accepts its component");
        let store = attachment_resolution_store(
            "models/holder.gltf",
            std::collections::HashMap::from([(
                "hand".to_string(),
                postretro_model::gltf_loader::SocketBinding::SkinnedJoint(1),
            )]),
            &["models/loaded_prop.gltf"],
        );

        let tables = scripting_systems::mesh_anim::MeshClipTables::new();
        resolve_mesh_entity_bindings(&mut registry, &tables, &store);
        resolve_mesh_entity_bindings(&mut registry, &tables, &store);

        let mesh = registry.get_component::<MeshComponent>(id).unwrap();
        assert_eq!(mesh.attachments[0].binding, AttachmentBinding::Unresolved);
        assert_eq!(mesh.attachments[1].binding, AttachmentBinding::Unresolved);
        assert!(
            !store.mark_attachment_resolution_warning(
                "attachment-socket:models/holder.gltf:missing_socket:models/loaded_prop.gltf"
                    .to_string()
            ),
            "repeated whole-registry resolution must preserve the socket warn-once diagnostic"
        );
        assert!(
            store.mark_attachment_resolution_warning(
                "attachment-model:models/holder.gltf:hand:models/missing_prop.gltf".to_string()
            ),
            "missing attachment models rely on the renderer's path-level diagnostic instead of a second attachment warning"
        );
    }

    #[test]
    fn resolve_after_remote_enemy_materialization_uses_declared_default_clip_not_first_clip() {
        use postretro_entities::components::mesh::{
            AnimationState, DEFAULT_CROSSFADE_MS, InterruptPolicy, MeshComponent,
        };
        use postretro_entities::{EntityRegistry, Transform};
        use postretro_entities::{EntityTypeDescriptor, MeshDescriptor};
        use std::collections::HashMap;

        let unresolved = |clip: &str, looping| AnimationState {
            clip: clip.into(),
            looping,
            crossfade_ms: DEFAULT_CROSSFADE_MS,
            interrupt: InterruptPolicy::Smooth,
            travel_speed: None,
            max_playback_rate: None,
            scale_with_speed: true,
            playback_rate: None,
            clip_index: None,
        };
        let mut states = HashMap::new();
        states.insert("idle".to_string(), unresolved("Idle", true));
        states.insert("attack".to_string(), unresolved("Attack", false));

        let descriptors = vec![EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some("remote_enemy".to_string()),
            inventory: None,
            light: None,
            emitter: None,
            movement: None,
            weapon: None,
            touchable: None,
            mesh: Some(MeshDescriptor {
                model: "models/remote_enemy/scene.gltf".to_string(),
                shadow_only: false,
                attachments: [("hand".to_string(), "models/remote_prop.gltf".to_string())]
                    .into_iter()
                    .collect(),
                shadow_bias_scale: 1.0,
                animations: states,
                default_state: Some("idle".to_string()),
                locomotion: None,
                mounts: None,
            }),
            health: None,
            behavior: None,
            equipment: None,
        }];

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        crate::scripting::builtins::net_descriptor::materialize_net_mesh_presentation(
            "remote_enemy",
            &descriptors,
            &mut registry,
            id,
            None,
        );
        let component = registry
            .get_component::<MeshComponent>(id)
            .expect("remote presentation mesh attached");
        assert_eq!(component.attachments.len(), 1);
        assert_eq!(component.attachments[0].socket, "hand");
        assert_eq!(component.attachments[0].model, "models/remote_prop.gltf");

        let mut tables = scripting_systems::mesh_anim::MeshClipTables::new();
        let meta = vec![
            postretro_render_cpu::mesh_pass::ClipMetadata {
                name: "Attack".to_string(),
                duration: 0.8,
            },
            postretro_render_cpu::mesh_pass::ClipMetadata {
                name: "Idle".to_string(),
                duration: 2.0,
            },
        ];
        tables.insert_with_bounds(
            postretro_model::ModelHandle::from("models/remote_enemy/scene.gltf"),
            &meta,
            postretro_render_data::cone_frustum::Aabb::default(),
        );
        let hit_zone_store = attachment_resolution_store(
            "models/remote_enemy/scene.gltf",
            std::collections::HashMap::from([(
                "hand".to_string(),
                postretro_model::gltf_loader::SocketBinding::SkinnedJoint(2),
            )]),
            &["models/remote_prop.gltf"],
        );

        resolve_mesh_entity_bindings(&mut registry, &tables, &hit_zone_store);

        let component = registry
            .get_component::<MeshComponent>(id)
            .expect("remote presentation mesh attached");
        let anim = component
            .animation
            .as_ref()
            .expect("animation block present");
        assert_eq!(anim.current_state, "idle");
        assert_eq!(anim.states.get("idle").unwrap().clip_index, Some(1));
        assert_eq!(anim.states.get("attack").unwrap().clip_index, Some(0));
        assert_eq!(
            component.attachments[0].binding,
            postretro_entities::components::mesh::AttachmentBinding::Skinned(2),
            "remote descriptor attachments resolve through the existing whole-registry pass"
        );
    }

    #[test]
    fn malformed_gltf_load_returns_err() {
        // The loader contract the degrade AC rides on: a bad/missing model path
        // is `Err`, not a panic — `load_skinned_model` turns that `Err` into a
        // `warn!` + `None`, so the level-load model sweep continues and the
        // `prop_mesh` entity simply renders nothing.
        let bad = std::path::Path::new("definitely/not/a/real/model.gltf");
        assert!(
            postretro_model::gltf_loader::load_model(bad).is_err(),
            "loading a missing glTF must return Err, never panic",
        );
    }

    // --- build_ui_slot_snapshot (state-store → UI read-snapshot boundary) ---

    #[test]
    fn ui_slot_snapshot_clones_present_values_and_skips_valueless_slots() {
        use postretro_entities::SlotValue;

        // The default table carries most engine `player.*` slots with `None`
        // values. Reload feedback and local weapon display slots begin with
        // concrete inactive/empty values. Setting one of the value-less slots
        // asserts the boundary contract: the snapshot clones value-bearing slots
        // and omits value-less ones.
        let mut table = postretro_entities::SlotTable::new();
        table
            .get_mut("player.health")
            .expect("default table declares player.health")
            .value = Some(SlotValue::Number(75.0));

        let snapshot = App::build_ui_slot_snapshot(&table);

        assert_eq!(
            snapshot.get("player.health"),
            Some(&SlotValue::Number(75.0)),
            "value-bearing slot is cloned into the snapshot",
        );
        assert_eq!(
            snapshot.get("player.reloadActive"),
            Some(&SlotValue::Boolean(false)),
            "engine-owned player.reloadActive defaults to false and is cloned",
        );
        assert_eq!(
            snapshot.get("player.reloadProgress"),
            Some(&SlotValue::Number(0.0)),
            "engine-owned player.reloadProgress defaults to zero and is cloned",
        );
        assert_eq!(
            snapshot.get("player.weapon.current"),
            Some(&SlotValue::String(String::new())),
            "local player.weapon.current defaults empty and is cloned",
        );
        assert_eq!(
            snapshot.get("player.weapon.pending"),
            Some(&SlotValue::String(String::new())),
            "local player.weapon.pending defaults empty and is cloned",
        );
        assert_eq!(
            snapshot.get("player.weapon.switching"),
            Some(&SlotValue::Boolean(false)),
            "local player.weapon.switching defaults false and is cloned",
        );
        assert_eq!(
            snapshot.get("player.weaponCharging"),
            Some(&SlotValue::Boolean(false)),
        );
        assert_eq!(
            snapshot.get("player.weaponChargeProgress"),
            Some(&SlotValue::Number(0.0)),
        );
        // `screen.flash` carries its default transparent value, so it is present.
        assert_eq!(
            snapshot.get("screen.flash"),
            Some(&SlotValue::Array(vec![0.0, 0.0, 0.0, 0.0])),
            "engine-owned screen.flash defaults to transparent and is cloned",
        );
        // `input.mode` defaults to `focus`, so it is value-bearing and present.
        assert_eq!(
            snapshot.get("input.mode"),
            Some(&SlotValue::Enum("focus".to_string())),
            "engine-owned input.mode defaults to focus and is cloned",
        );
        // `ui.textEntry` defaults to an empty string, so it is value-bearing and
        // present (the text-edit reactions' writable target).
        assert_eq!(
            snapshot.get("ui.textEntry"),
            Some(&SlotValue::String(String::new())),
            "engine-owned ui.textEntry defaults to empty string and is cloned",
        );
        assert_eq!(
            snapshot.get("options.windowMode"),
            Some(&SlotValue::Enum("windowed".to_string())),
            "window-mode working copy defaults to the windowed enum",
        );
        assert_eq!(
            snapshot.get("options.reflectionQuality"),
            Some(&SlotValue::Enum("high".to_string())),
            "reflection-quality working copy defaults to the high enum",
        );
        for slot in [
            "window.displayModeWidth",
            "window.displayModeHeight",
            "window.displayModeRefreshHz",
            "window.displayModeBitDepth",
            "window.displayModeRevertSeconds",
        ] {
            assert_eq!(
                snapshot.get(slot),
                Some(&SlotValue::Number(0.0)),
                "engine-owned {slot} is a value-bearing number defaulting to zero",
            );
        }
        assert_eq!(
            snapshot.get("window.displayModeMonitor"),
            Some(&SlotValue::String(String::new())),
            "engine-owned window.displayModeMonitor is an empty string when no mode is picked",
        );
        assert_eq!(
            snapshot.get("window.displayModeCanApply"),
            Some(&SlotValue::Boolean(false)),
            "engine-owned Apply eligibility defaults false and is cloned",
        );
        assert!(
            table
                .get("window.displayModeCanApply")
                .unwrap()
                .schema
                .readonly
        );
        // `screen.vignette`/`screen.shake` default to zeroed arrays, so they are
        // value-bearing and present (the screen-effects resolve reads them).
        assert_eq!(
            snapshot.get("screen.vignette"),
            Some(&SlotValue::Array(vec![0.0, 0.0, 0.0, 0.0])),
            "engine-owned screen.vignette defaults to zeroed rgba and is cloned",
        );
        assert_eq!(
            snapshot.get("screen.shake"),
            Some(&SlotValue::Array(vec![0.0, 0.0])),
            "engine-owned screen.shake defaults to zero offset and is cloned",
        );
        // The resource kind and the overheat latch default to `none` and
        // false, so both are value-bearing; the heat and cell numbers are not.
        assert_eq!(
            snapshot.get("player.weaponResource"),
            Some(&SlotValue::Enum("none".to_string())),
            "engine-owned player.weaponResource defaults to none and is cloned",
        );
        assert_eq!(
            snapshot.get("player.overheated"),
            Some(&SlotValue::Boolean(false)),
            "engine-owned player.overheated defaults false and is cloned",
        );
        // The swim slots default dry, so both are value-bearing.
        assert_eq!(
            snapshot.get("player.swimming"),
            Some(&SlotValue::Boolean(false)),
            "engine-owned player.swimming defaults false and is cloned",
        );
        assert_eq!(
            snapshot.get("player.immersion"),
            Some(&SlotValue::Number(0.0)),
            "engine-owned player.immersion defaults 0 and is cloned",
        );
        // The life-state slots default to 0 ms and "" (undeclared), so both
        // are value-bearing.
        assert_eq!(
            snapshot.get("player.lifeStateMs"),
            Some(&SlotValue::Number(0.0)),
            "engine-owned player.lifeStateMs defaults 0 and is cloned",
        );
        assert_eq!(
            snapshot.get("player.lifeState"),
            Some(&SlotValue::String(String::new())),
            "engine-owned player.lifeState defaults to \"\" and is cloned",
        );
        assert!(
            !snapshot.contains_key("player.maxHealth"),
            "value-less slots are skipped",
        );
        assert!(
            !snapshot.contains_key("player.cell"),
            "value-less weapon-resource numbers are skipped",
        );
        // The loading slots are value-bearing at their defaults (0 and "").
        assert_eq!(
            snapshot.get("loading.progress"),
            Some(&SlotValue::Number(0.0))
        );
        assert_eq!(
            snapshot.get("loading.levelName"),
            Some(&SlotValue::String(String::new()))
        );
        // The host-address slots default to "" and false, so both are present.
        assert_eq!(
            snapshot.get("session.hostAddress"),
            Some(&SlotValue::String(String::new()))
        );
        assert_eq!(
            snapshot.get("session.hosting"),
            Some(&SlotValue::Boolean(false))
        );
        // The five session-entry facts have defaults, so all five are present.
        assert_eq!(
            snapshot.get("session.connection"),
            Some(&SlotValue::Enum("offline".to_string()))
        );
        assert_eq!(
            snapshot.get("session.endCause"),
            Some(&SlotValue::Enum(String::new()))
        );
        // The assist progress slots default to 0 and are value-bearing.
        assert_eq!(
            snapshot.get("player.assistProgress"),
            Some(&SlotValue::Number(0.0))
        );
        assert_eq!(
            snapshot.get("player.assistReceivedProgress"),
            Some(&SlotValue::Number(0.0))
        );
        // The session player counts default to 0 and are value-bearing.
        assert_eq!(
            snapshot.get("session.playerCounts.inPlay"),
            Some(&SlotValue::Number(0.0))
        );
        // The applied attack mode defaults to 0, no mode, and is value-bearing.
        assert_eq!(
            snapshot.get("player.attackMode"),
            Some(&SlotValue::Number(0.0))
        );
        // Every player-list row field has a default, so each row slot appears.
        let list_slots: usize = postretro_entities::engine_state_catalog::engine_state_catalog()
            .unwrap()
            .lists()
            .iter()
            .map(|list| list.capacity * list.fields.len())
            .sum();
        assert_eq!(
            snapshot.get("session.players.0.status"),
            Some(&SlotValue::Enum("loading".to_string()))
        );
        assert_eq!(
            snapshot.len(),
            85 + list_slots,
            "only value-bearing player, screen, input, loading, session, saves, UI, options, accessibility and window slots appear, plus the explicitly set player.health",
        );
    }

    #[test]
    fn net_flags_do_not_clobber_positional_map_path() {
        // The positional PRL-map path belongs to the binary's CLI lifecycle.
        // Net parsing must ignore it while `resolve_map_path` preserves it.
        let args = [
            "postretro",
            "content/dev/maps/campaign-test.prl",
            "--host",
            "30000",
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
        let config = netcode::parse_net_config(&args).unwrap();
        assert_eq!(config.role, netcode::NetRole::Host { port: 30000 });
        assert_eq!(
            resolve_map_path(&args).as_deref(),
            Some("content/dev/maps/campaign-test.prl")
        );

        let args = ["postretro", "maps/e1m1.prl", "--connect", "127.0.0.1:27015"]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let config = netcode::parse_net_config(&args).unwrap();
        assert_eq!(
            config.role,
            netcode::NetRole::Connect {
                addr: "127.0.0.1:27015".parse().unwrap()
            }
        );
        assert_eq!(resolve_map_path(&args).as_deref(), Some("maps/e1m1.prl"));

        // Regression: the net flag preceding the map — `postretro --host 30000
        // content/dev/maps/campaign-test.prl`, the shape the bug report names —
        // used to have `resolve_map_path` return "30000" as the map while
        // `parse_net_config` correctly read it as the port. Both parsers must
        // agree on where the port/address ends and the map begins, in whichever
        // order the flag and the positional map appear.
        let args = [
            "postretro",
            "--host",
            "30000",
            "content/dev/maps/campaign-test.prl",
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
        let config = netcode::parse_net_config(&args).unwrap();
        assert_eq!(config.role, netcode::NetRole::Host { port: 30000 });
        assert_eq!(
            resolve_map_path(&args).as_deref(),
            Some("content/dev/maps/campaign-test.prl")
        );

        let args = ["postretro", "--connect", "127.0.0.1:27015", "maps/e1m1.prl"]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let config = netcode::parse_net_config(&args).unwrap();
        assert_eq!(
            config.role,
            netcode::NetRole::Connect {
                addr: "127.0.0.1:27015".parse().unwrap()
            }
        );
        assert_eq!(resolve_map_path(&args).as_deref(), Some("maps/e1m1.prl"));
    }

    // --- Animation clock accumulation (scripting.md §10.3) ---

    const CLOCK_EPSILON: f64 = 1e-9;

    #[test]
    fn anim_clock_half_scale_advances_at_half_rate() {
        // With scale 0.5, accumulating the same deltas yields half the elapsed
        // time of a real-time (scale 1.0) clock.
        let dt = 1.0 / 60.0;
        let mut full = 0.0;
        let mut half = 0.0;
        for _ in 0..600 {
            full = App::advance_anim_clock(full, dt, 1.0);
            half = App::advance_anim_clock(half, dt, 0.5);
        }
        assert!(
            (half - full * 0.5).abs() < CLOCK_EPSILON,
            "half-scale clock should be exactly half the real-time clock: full={full}, half={half}"
        );
    }

    #[test]
    fn anim_clock_zero_scale_holds() {
        let dt = 1.0 / 144.0;
        let mut clock = 5.0;
        for _ in 0..100 {
            clock = App::advance_anim_clock(clock, dt, 0.0);
        }
        assert!(
            (clock - 5.0).abs() < CLOCK_EPSILON,
            "scale 0 must hold the clock in place, got {clock}"
        );
    }

    #[test]
    fn frame_anim_time_uses_visible_frame_clock_unless_frozen() {
        let prev = 7.0;
        let dt = 1.0 / 60.0;
        let scale = 0.5;

        assert_eq!(
            App::frame_anim_time(prev, dt, scale, false),
            App::advance_anim_clock(prev, dt, scale),
            "game-side pose queries and render collection share the visible frame's post-advance clock",
        );
        assert_eq!(
            App::frame_anim_time(prev, dt, scale, true),
            prev,
            "dev freeze holds the shared pose clock",
        );
    }

    #[test]
    fn anim_clock_mid_accumulation_scale_change_produces_no_jump() {
        // Accumulation (not absolute-time scaling) means changing the scale only
        // affects future deltas — the already-accumulated value is untouched, so
        // there is no discontinuity at the scale-change boundary.
        let dt = 0.01;
        let mut clock = 0.0;
        for _ in 0..50 {
            clock = App::advance_anim_clock(clock, dt, 1.0);
        }
        let before_change = clock; // 50 × 0.01 × 1.0 = 0.5
        // Switch to half scale mid-accumulation. The very next frame advances by
        // dt × 0.5 from `before_change` — no retroactive rescale of the prior 0.5.
        let after_first_half_step = App::advance_anim_clock(clock, dt, 0.5);
        assert!(
            (after_first_half_step - (before_change + dt * 0.5)).abs() < CLOCK_EPSILON,
            "scale change must not retroactively rescale accumulated time"
        );
        assert!(
            after_first_half_step > before_change,
            "clock must keep moving forward (no backward jump) across a scale change"
        );
    }

    // --- CellWrite dispatch: presentation cell written, slot table untouched ---
    //
    // G1b AC #6: a `localState` `.set()` (the `CellWrite` system-reaction command,
    // drained by `App::dispatch_system_commands`) must write into the
    // `PresentationCellStore` but leave the authoritative slot table (`SlotTable`)
    // completely untouched.
    //
    // `App` cannot be constructed headlessly (it needs a window and GPU; see
    // context/lib/testing_guide.md §3). The test therefore exercises the
    // two-component seam that the `CellWrite` arm of `dispatch_system_commands`
    // exercises directly:
    //   1. `scripting_systems::presentation_cells::json_to_cell_value` — coerces
    //      the raw JSON value (identical to how the drain does it).
    //   2. `PresentationCellStore::write` — the only mutation the drain performs.
    //   3. `SlotTable` — checked for the absence of any matching entry, proving the
    //      drain never touches the authoritative store.
    // This mirrors the production `CellWrite` arm exactly: that arm calls nothing
    // else.

    #[test]
    fn cell_write_dispatch_writes_presentation_cell_and_leaves_slot_table_untouched() {
        use postretro_entities::SlotTable;
        use scripting_systems::presentation_cells::{PresentationCellStore, json_to_cell_value};

        let scope = "counter".to_string();
        let cell = "count".to_string();
        // The raw JSON value as it arrives from the `CellWrite` command.
        let raw_value = serde_json::Value::Number(serde_json::Number::from(42));

        // --- Drain path: mirror `App::dispatch_system_commands` CellWrite arm ---
        let mut presentation_cells = PresentationCellStore::new();
        let slot_table = SlotTable::new();

        let cell_value = json_to_cell_value(&raw_value)
            .expect("a numeric JSON value must coerce to a SlotValue");
        presentation_cells.write(scope.clone(), cell.clone(), cell_value);

        // --- AC assertion 1: presentation cell now holds the written value ---
        let snapshot = presentation_cells.snapshot();
        assert_eq!(
            snapshot.get(&(scope.clone(), cell.clone())),
            Some(&postretro_entities::SlotValue::Number(42.0)),
            "CellWrite must land in the presentation cell store",
        );

        // --- AC assertion 2: authoritative slot table has NO corresponding entry ---
        // The slot table is keyed by dotted `namespace.slot` names (never by
        // `(scope, cell)` pairs). We verify that no slot with a name that could
        // encode the written cell exists beyond the built-in engine-declared slots —
        // and that the built-in engine slots carry no value for `counter.count`.
        assert!(
            slot_table.get("counter.count").is_none(),
            "CellWrite must NOT create a slot-table entry for the written cell",
        );
        // Cross-check: the default slot table carries its built-in engine slots
        // (player.*, screen.*, input.*, ui.*) but nothing under the `counter`
        // namespace written above.
        assert!(
            slot_table
                .iter()
                .all(|(name, _)| !name.starts_with("counter.")),
            "slot table must have no entries under the `counter` namespace after a CellWrite",
        );
    }

    #[test]
    fn hide_below_keeps_occluded_tree_cells_alive_until_pop() {
        use postretro_entities::{SlotTable, SlotValue};
        use postretro_scripting_core::data_descriptors::RegisteredUiTree;
        use postretro_ui::descriptor::{
            Align, AnchoredTree, CaptureMode, CellInit, ContainerWidget, LocalState, SpacingValue,
            Widget,
        };
        use postretro_ui::layout::Anchor;
        use postretro_ui::modal_stack::{ModalStack, ScopeTier};
        use scripting_systems::presentation_cells::PresentationCellStore;
        use std::collections::BTreeMap;

        fn tree(local_state: Option<LocalState>) -> AnchoredTree {
            AnchoredTree {
                anchor: Anchor::Center,
                offset: [0.0, 0.0],
                root: Widget::VStack(ContainerWidget {
                    gap: SpacingValue::Literal(0.0),
                    padding: SpacingValue::Literal(0.0),
                    align: Align::Start,
                    width: None,
                    scroll: None,
                    fill: None,
                    border: None,
                    id: None,
                    focus_neighbors: Default::default(),
                    focus: None,
                    local_state,
                    visible_when: None,
                    role: None,
                    children: Vec::new(),
                }),
                capture_mode: CaptureMode::Capture,
                initial_focus: None,
                text_entry_target: None,
                accessible_name: None,
                role: None,
                restore_on_return: None,
                background: None,
            }
        }

        let title_state = LocalState {
            scope: "title".to_string(),
            cells: BTreeMap::from([("selection".to_string(), CellInit::Number(7.0))]),
        };
        let mut stack = ModalStack::new();
        stack.register_script_trees(
            [
                RegisteredUiTree {
                    name: "title".to_string(),
                    tree: tree(Some(title_state)),
                    always_on: false,
                    hide_below: false,
                },
                RegisteredUiTree {
                    name: "options".to_string(),
                    tree: tree(None),
                    always_on: false,
                    hide_below: true,
                },
            ],
            ScopeTier::Mod,
        );
        let mut cells = PresentationCellStore::new();
        let slots = SlotTable::new();

        stack.push_named("title", None);
        App::build_ui_read_snapshot(
            &stack,
            &mut cells,
            &slots,
            None,
            0.0,
            input::InputMode::Focus,
            None,
            false,
            None,
            None,
        );
        cells.write(
            "title".to_string(),
            "selection".to_string(),
            SlotValue::Number(42.0),
        );

        stack.push_named("options", None);
        let occluded = App::build_ui_read_snapshot(
            &stack,
            &mut cells,
            &slots,
            None,
            0.0,
            input::InputMode::Focus,
            None,
            false,
            None,
            None,
        );
        assert_eq!(
            occluded
                .trees
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["options"],
        );
        assert_eq!(
            occluded
                .cell_values
                .get(&("title".to_string(), "selection".to_string())),
            Some(&SlotValue::Number(42.0)),
            "the visually occluded title remains a presentation-state owner",
        );

        stack.pop();
        let restored = App::build_ui_read_snapshot(
            &stack,
            &mut cells,
            &slots,
            None,
            0.0,
            input::InputMode::Focus,
            None,
            false,
            None,
            None,
        );
        assert_eq!(restored.trees[0].name, "title");
        assert_eq!(
            restored
                .cell_values
                .get(&("title".to_string(), "selection".to_string())),
            Some(&SlotValue::Number(42.0)),
            "popping options restores the title without reseeding its local state",
        );
    }

    // The first resolve of a renderer takes the default frame time; each later
    // one takes the time since the previous resolve, a load's splash frames
    // included.
    #[test]
    fn next_limiter_frame_measures_time_since_the_previous_resolve() {
        use postretro_render_cpu::flash_limiter::DEFAULT_FRAME_SECONDS;
        let start = Instant::now();
        let mut last_resolve_at = None;

        let first = App::next_limiter_frame(&mut last_resolve_at, start);
        assert_eq!(first.elapsed_seconds, DEFAULT_FRAME_SECONDS);
        assert_eq!(last_resolve_at, Some(start));

        // A load: two seconds of splash frames between resolves.
        let resolved_at = start + Duration::from_millis(2100);
        let after_load = App::next_limiter_frame(&mut last_resolve_at, resolved_at);
        assert!((after_load.elapsed_seconds - 2.1).abs() < 1e-4);

        let next = App::next_limiter_frame(
            &mut last_resolve_at,
            resolved_at + Duration::from_millis(16),
        );
        assert!((next.elapsed_seconds - 0.016).abs() < 1e-4);
    }
}
