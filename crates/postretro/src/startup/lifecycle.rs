//! Level source resolution, level identity and the one load-failure route;
//! declares the `lifecycle_*` siblings that load, install, finish and rebuild a level.
//! See: context/lib/boot_sequence.md §1 · §4

#[cfg(test)]
#[path = "allegiance_drain_tests.rs"]
mod allegiance_drain_tests;
#[cfg(test)]
#[path = "attack_mode_content_tests.rs"]
mod attack_mode_content_tests;
#[cfg(test)]
#[path = "bundle_pose_tests.rs"]
mod bundle_pose_tests;
#[cfg(test)]
#[path = "bundle_reservation_tests.rs"]
mod bundle_reservation_tests;
#[cfg(test)]
#[path = "character_loadout_wire_tests.rs"]
mod character_loadout_wire_tests;
#[cfg(test)]
#[path = "coop_items_tests.rs"]
mod coop_items_tests;
#[cfg(test)]
#[path = "held_script_vm_tests.rs"]
mod held_script_vm_tests;
#[path = "host_named_level.rs"]
mod host_named_level;
#[cfg(test)]
#[path = "host_named_level_tests.rs"]
mod host_named_level_tests;
#[path = "lifecycle_beside.rs"]
mod lifecycle_beside;
#[cfg(test)]
#[path = "lifecycle_blocked_placement_tests.rs"]
mod lifecycle_blocked_placement_tests;
#[path = "lifecycle_boot_state.rs"]
mod lifecycle_boot_state;
#[path = "lifecycle_bundle_ready.rs"]
mod lifecycle_bundle_ready;
#[cfg(test)]
#[path = "lifecycle_carrier_limits_tests.rs"]
mod lifecycle_carrier_limits_tests;
#[cfg(test)]
#[path = "lifecycle_client_assist_tests.rs"]
mod lifecycle_client_assist_tests;
#[path = "lifecycle_commit.rs"]
mod lifecycle_commit;
#[cfg(test)]
#[path = "lifecycle_commit_crowd_fixtures.rs"]
mod lifecycle_commit_crowd_fixtures;
#[cfg(test)]
#[path = "lifecycle_commit_registration_tests.rs"]
mod lifecycle_commit_registration_tests;
#[path = "lifecycle_commit_run.rs"]
mod lifecycle_commit_run;
#[cfg(test)]
#[path = "lifecycle_commit_run_fixtures.rs"]
mod lifecycle_commit_run_fixtures;
#[cfg(test)]
#[path = "lifecycle_commit_run_tests.rs"]
mod lifecycle_commit_run_tests;
#[cfg(test)]
#[path = "lifecycle_commit_stage_tests.rs"]
mod lifecycle_commit_stage_tests;
#[path = "lifecycle_commit_stages.rs"]
mod lifecycle_commit_stages;
#[cfg(test)]
#[path = "lifecycle_commit_swap_gpu_tests.rs"]
mod lifecycle_commit_swap_gpu_tests;
#[cfg(test)]
#[path = "lifecycle_commit_swap_tests.rs"]
mod lifecycle_commit_swap_tests;
#[cfg(test)]
#[path = "lifecycle_commit_tests.rs"]
mod lifecycle_commit_tests;
#[cfg(test)]
#[path = "lifecycle_commit_unit_tests.rs"]
mod lifecycle_commit_unit_tests;
#[path = "lifecycle_commit_units.rs"]
mod lifecycle_commit_units;
#[path = "lifecycle_commit_watch.rs"]
mod lifecycle_commit_watch;
#[path = "lifecycle_convert.rs"]
mod lifecycle_convert;
#[cfg(test)]
#[path = "lifecycle_environment_install_tests.rs"]
pub(crate) mod lifecycle_environment_install_tests;
#[path = "lifecycle_finish.rs"]
mod lifecycle_finish;
#[path = "lifecycle_held_script_vm.rs"]
mod lifecycle_held_script_vm;
#[cfg(test)]
#[path = "lifecycle_hold_test_fixtures.rs"]
mod lifecycle_hold_test_fixtures;
#[cfg(test)]
#[path = "lifecycle_hold_tests.rs"]
mod lifecycle_hold_tests;
#[path = "lifecycle_install.rs"]
mod lifecycle_install;
#[path = "lifecycle_install_presentation.rs"]
mod lifecycle_install_presentation;
#[cfg(test)]
#[path = "lifecycle_install_tests.rs"]
mod lifecycle_install_tests;
#[path = "lifecycle_install_world.rs"]
mod lifecycle_install_world;
#[path = "lifecycle_level_data.rs"]
mod lifecycle_level_data;
#[path = "lifecycle_level_name.rs"]
mod lifecycle_level_name;
#[cfg(test)]
#[path = "lifecycle_life_state_tests.rs"]
mod lifecycle_life_state_tests;
#[path = "lifecycle_load.rs"]
mod lifecycle_load;
#[cfg(test)]
#[path = "lifecycle_load_tests.rs"]
mod lifecycle_load_tests;
#[path = "lifecycle_model_sweep.rs"]
mod lifecycle_model_sweep;
#[path = "lifecycle_net.rs"]
mod lifecycle_net;
#[cfg(test)]
#[path = "lifecycle_progress_install_tests.rs"]
mod lifecycle_progress_install_tests;
#[cfg(test)]
#[path = "lifecycle_reaction_install_tests.rs"]
mod lifecycle_reaction_install_tests;
#[path = "lifecycle_reaction_rebuild.rs"]
mod lifecycle_reaction_rebuild;
#[cfg(test)]
#[path = "lifecycle_reaction_rebuild_tests.rs"]
mod lifecycle_reaction_rebuild_tests;
#[cfg(test)]
#[path = "lifecycle_relevel_tests.rs"]
mod lifecycle_relevel_tests;
#[cfg(test)]
#[path = "lifecycle_request_tests.rs"]
mod lifecycle_request_tests;
#[path = "lifecycle_script_view.rs"]
mod lifecycle_script_view;
#[path = "lifecycle_spawn_residency.rs"]
mod lifecycle_spawn_residency;
#[path = "lifecycle_spawners.rs"]
mod lifecycle_spawners;
#[path = "lifecycle_sprite_collections.rs"]
mod lifecycle_sprite_collections;
#[cfg(test)]
#[path = "lifecycle_streaming_window_tests.rs"]
mod lifecycle_streaming_window_tests;
#[cfg(test)]
#[path = "lifecycle_strike_timing_tests.rs"]
mod lifecycle_strike_timing_tests;
#[cfg(test)]
#[path = "lifecycle_surface_report_tests.rs"]
mod lifecycle_surface_report_tests;
#[path = "lifecycle_swap.rs"]
mod lifecycle_swap;
#[cfg(test)]
#[path = "lifecycle_swap_crossing_tests.rs"]
mod lifecycle_swap_crossing_tests;
#[path = "lifecycle_swap_doors.rs"]
mod lifecycle_swap_doors;
#[cfg(test)]
#[path = "lifecycle_swap_edge_tests.rs"]
mod lifecycle_swap_edge_tests;
#[cfg(test)]
#[path = "lifecycle_swap_ends_tests.rs"]
mod lifecycle_swap_ends_tests;
#[cfg(test)]
#[path = "lifecycle_swap_keep_fixtures.rs"]
mod lifecycle_swap_keep_fixtures;
#[cfg(test)]
#[path = "lifecycle_swap_keep_tests.rs"]
mod lifecycle_swap_keep_tests;
#[cfg(test)]
#[path = "lifecycle_swap_numbers_tests.rs"]
mod lifecycle_swap_numbers_tests;
#[cfg(test)]
#[path = "lifecycle_swap_record_tests.rs"]
#[cfg(feature = "dev-tools")]
mod lifecycle_swap_record_tests;
#[path = "lifecycle_swap_report.rs"]
mod lifecycle_swap_report;
#[cfg(test)]
#[path = "lifecycle_swap_restart_tests.rs"]
mod lifecycle_swap_restart_tests;
#[cfg(test)]
#[path = "lifecycle_swap_test_fixtures.rs"]
mod lifecycle_swap_test_fixtures;
#[cfg(test)]
#[path = "lifecycle_swap_tests.rs"]
mod lifecycle_swap_tests;
#[cfg(test)]
#[path = "lifecycle_test_fixtures.rs"]
pub(in crate::startup) mod lifecycle_test_fixtures;
#[cfg(test)]
#[path = "lifecycle_unload_tests.rs"]
mod lifecycle_unload_tests;
#[path = "lifecycle_world_archetypes.rs"]
mod lifecycle_world_archetypes;
#[path = "lifecycle_world_cpu.rs"]
mod lifecycle_world_cpu;
#[path = "lifecycle_world_data_script.rs"]
mod lifecycle_world_data_script;
#[path = "lifecycle_world_entities.rs"]
mod lifecycle_world_entities;
#[path = "lifecycle_world_handles.rs"]
mod lifecycle_world_handles;
#[path = "lifecycle_world_level_load.rs"]
mod lifecycle_world_level_load;
#[path = "lifecycle_world_models.rs"]
mod lifecycle_world_models;
#[path = "lifecycle_world_placements.rs"]
mod lifecycle_world_placements;
#[cfg(test)]
#[path = "menu_ask_tests.rs"]
pub(super) mod menu_ask_tests;
#[cfg(test)]
#[path = "occupancy_inside_tests.rs"]
mod occupancy_inside_tests;
#[cfg(test)]
#[path = "open_menu_audience_tests.rs"]
mod open_menu_audience_tests;
#[cfg(test)]
#[path = "open_menu_lifecycle_tests.rs"]
mod open_menu_lifecycle_tests;
#[cfg(test)]
#[path = "open_menu_test_fixtures.rs"]
mod open_menu_test_fixtures;
#[cfg(test)]
#[path = "save_verbs_tests.rs"]
mod save_verbs_tests;
#[cfg(test)]
#[path = "seam_checkpoint_tests.rs"]
mod seam_checkpoint_tests;
#[cfg(test)]
#[path = "seam_coop_swap_tests.rs"]
mod seam_coop_swap_tests;
#[cfg(test)]
#[path = "seam_coop_tests.rs"]
mod seam_coop_tests;
#[cfg(test)]
#[path = "seam_coop_walk_tests.rs"]
mod seam_coop_walk_tests;
#[cfg(test)]
#[path = "seam_crossing_record_tests.rs"]
mod seam_crossing_record_tests;
#[cfg(test)]
#[path = "seam_doorway_test_fixtures.rs"]
mod seam_doorway_test_fixtures;
#[cfg(test)]
#[path = "seam_event_tests.rs"]
mod seam_event_tests;
#[cfg(test)]
#[path = "seam_fallback_tests.rs"]
mod seam_fallback_tests;
#[cfg(test)]
#[path = "seam_hallway_tests.rs"]
mod seam_hallway_tests;
#[cfg(test)]
#[path = "seam_hold_tests.rs"]
mod seam_hold_tests;
#[cfg(test)]
#[path = "seam_install_tests.rs"]
mod seam_install_tests;
#[cfg(test)]
#[path = "seam_level_change_tests.rs"]
mod seam_level_change_tests;
#[cfg(all(test, feature = "observe-live"))]
#[path = "seam_observe_tests.rs"]
mod seam_observe_tests;
#[cfg(test)]
#[path = "seam_pair_party_tests.rs"]
mod seam_pair_party_tests;
#[cfg(test)]
#[path = "seam_party_test_fixtures.rs"]
mod seam_party_test_fixtures;
#[cfg(test)]
#[path = "seam_prefetch_test_fixtures.rs"]
mod seam_prefetch_test_fixtures;
#[cfg(test)]
#[path = "seam_prefetch_tests.rs"]
mod seam_prefetch_tests;
#[cfg(test)]
#[path = "seam_settle_tests.rs"]
mod seam_settle_tests;
#[cfg(test)]
#[path = "seam_sight_tests.rs"]
mod seam_sight_tests;
#[cfg(test)]
#[path = "seam_store_tests.rs"]
mod seam_store_tests;
#[cfg(test)]
#[path = "seam_swap_tests.rs"]
mod seam_swap_tests;
#[cfg(test)]
#[path = "seam_test_fixtures.rs"]
mod seam_test_fixtures;
#[cfg(test)]
#[path = "seam_window_crossing_tests.rs"]
mod seam_window_crossing_tests;
#[path = "session_entry.rs"]
pub(crate) mod session_entry;
#[cfg(test)]
#[path = "session_entry_tests.rs"]
mod session_entry_tests;
#[path = "session_membership.rs"]
pub(crate) mod session_membership;
#[cfg(test)]
#[path = "session_membership_tests.rs"]
mod session_membership_tests;
#[cfg(test)]
#[path = "session_players_tests.rs"]
mod session_players_tests;
#[cfg(test)]
#[path = "spawn_pose_handoff_fixtures.rs"]
mod spawn_pose_handoff_fixtures;
#[cfg(test)]
#[path = "spawn_pose_handoff_tests.rs"]
mod spawn_pose_handoff_tests;
#[cfg(test)]
#[path = "spawn_pose_reservation_tests.rs"]
mod spawn_pose_reservation_tests;
#[path = "spawn_pose_stand_in.rs"]
mod spawn_pose_stand_in;
#[cfg(test)]
#[path = "spawn_pose_stand_in_fixtures.rs"]
mod spawn_pose_stand_in_fixtures;
#[cfg(test)]
#[path = "spawn_pose_stand_in_tests.rs"]
mod spawn_pose_stand_in_tests;
#[cfg(test)]
#[path = "swap_dropped_weapon_tests.rs"]
mod swap_dropped_weapon_tests;
#[cfg(test)]
#[path = "swap_save_tests.rs"]
mod swap_save_tests;

#[cfg(test)]
pub(crate) use lifecycle_commit_watch::StageClock;
#[cfg(all(feature = "capture", feature = "observability"))]
pub(crate) use lifecycle_install::install_level_into_renderer;
#[cfg(feature = "observability")]
pub(crate) use lifecycle_install::populate_level_lights;
#[cfg(all(feature = "capture", feature = "observability"))]
pub(crate) use lifecycle_install_presentation::{
    LevelSpriteInputs, install_level_sprites, upload_level_fog_masks,
};
#[cfg(all(feature = "capture", feature = "observability"))]
pub(crate) use lifecycle_install_world::install_level_ghost_links;
#[cfg(feature = "observability")]
pub(crate) use lifecycle_install_world::resolve_carried_light_bindings_after_mover_spawn;
pub(in crate::startup) use lifecycle_level_name::client_seats;
#[cfg(test)]
pub(crate) use lifecycle_model_sweep::parse_sweep_models;
pub(crate) use lifecycle_model_sweep::{ModelClipEntry, model_clip_entry};
#[cfg(all(feature = "capture", feature = "observability"))]
pub(crate) use lifecycle_model_sweep::{ParsedSweepModel, upload_parsed_models};
use lifecycle_reaction_rebuild::{
    SubscriberRebuild, build_trigger_bindings, rebuild_reaction_subscribers,
};
#[cfg(test)]
pub(crate) use lifecycle_spawners::resolve_spawners_for_level;
pub(crate) use lifecycle_spawners::resolved_spawner_mesh_models;
pub(crate) use lifecycle_sprite_collections::{SpriteSources, level_sprite_requests};
pub(crate) use lifecycle_swap::LevelSwap;
#[cfg(test)]
pub(crate) use lifecycle_swap_report::SwapReport;
#[cfg(any(test, feature = "observability"))]
pub(crate) use lifecycle_world_cpu::install_world_cpu;
pub(crate) use lifecycle_world_cpu::{
    is_region_companion, start_installed_presentation_animations,
};
pub(crate) use lifecycle_world_entities::level_spawn_points;
#[cfg(any(test, feature = "observability"))]
pub(crate) use lifecycle_world_handles::install_world_gravity_and_nav;
pub(crate) use lifecycle_world_handles::{
    LevelMemory, WorldInstallHandles, bind_installed_first_player,
};

use std::path::{Component, Path, PathBuf};

use glam::Vec3;
use winit::event_loop::ActiveEventLoop;

use crate::App;
use crate::render;
use crate::scripting::builtins::descriptor_materializes_ai_enemy;
use crate::startup::{
    BootState, InFlightLevelLoad, LevelLoadEntry, LevelSource, LoopExit, StartupTimings,
};
use crate::trigger_bindings::TriggerBindingTable;
use crate::trigger_pools::{
    TriggerPoolInstallReport, TriggerPoolSeedPolicy, install_trigger_pools,
};
use postretro_scripting_core::reaction_dispatch::validate_sequence_primitives;

#[cfg(test)]
use crate::camera::Camera;

pub(crate) const FRONTEND_CLEAR_COLOR: render::ClearColor = render::ClearColor {
    r: 0.015,
    g: 0.018,
    b: 0.024,
    a: 1.0,
};

pub(crate) fn level_source_for_load_entry(entry: &LevelLoadEntry) -> LevelSource {
    if let Some(id) = entry.catalog_id.as_ref() {
        LevelSource::Catalog(id.clone())
    } else {
        LevelSource::Path(PathBuf::from(&entry.path))
    }
}

impl InFlightLevelLoad {
    /// The name a peer knows its level by.
    pub(crate) fn identity(&self) -> String {
        level_identity(
            &level_source_for_load_entry(&self.entry),
            &self.content_root,
        )
    }
}

/// Stable logical identity for the level parity gate. Catalog loads use their
/// author-declared handle; raw paths are lexically normalized relative to the
/// content root (or retain an absolute identity when outside it). A `path:` tag
/// keeps the two addressing modes distinct even when they name the same file.
pub(crate) fn level_identity(source: &LevelSource, content_root: &Path) -> String {
    match source {
        LevelSource::Catalog(id) => id.clone(),
        LevelSource::Path(path) => {
            let cwd = std::env::current_dir().unwrap_or_default();
            let absolute = lexical_normalize(if path.is_absolute() {
                path.clone()
            } else {
                cwd.join(path)
            });
            let root = lexical_normalize(if content_root.is_absolute() {
                content_root.to_path_buf()
            } else {
                cwd.join(content_root)
            });
            let normalized = absolute.strip_prefix(&root).unwrap_or(&absolute);
            format!("path:{}", normalized.to_string_lossy().replace('\\', "/"))
        }
    }
}

pub(crate) fn lexical_normalize(path: PathBuf) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

impl App {
    pub(crate) fn has_installed_level(&self) -> bool {
        self.level_is_installed_state() && self.level.is_some()
    }

    pub(crate) fn resolve_level_source(&self, source: LevelSource) -> Option<InFlightLevelLoad> {
        match source {
            LevelSource::Catalog(id) => {
                let entry = {
                    let session = self.session.as_ref()?;
                    let data_registry = session.scripting.script_ctx.data_registry.borrow();
                    data_registry
                        .maps
                        .iter()
                        .find(|entry| entry.id == id)
                        .cloned()
                };

                let Some(entry) = entry else {
                    log::warn!(
                        "[Loader] catalog level load ignored: map id `{id}` is not registered"
                    );
                    return None;
                };

                let map_path = self.content_root.join(&entry.path);
                Some(InFlightLevelLoad {
                    map_path,
                    content_root: self.content_root.clone(),
                    entry: LevelLoadEntry {
                        catalog_id: Some(entry.id),
                        path: entry.path,
                        name: entry.name,
                        tags: entry.tags,
                        loading_tree: entry.loading_tree,
                    },
                    host_named: false,
                })
            }
            LevelSource::Path(map_path) => {
                let name = map_path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .filter(|stem| !stem.is_empty())
                    .unwrap_or_else(|| map_path.display().to_string());
                Some(InFlightLevelLoad {
                    content_root: self.content_root.clone(),
                    entry: LevelLoadEntry {
                        catalog_id: None,
                        path: map_path.to_string_lossy().into_owned(),
                        name,
                        tags: Vec::new(),
                        loading_tree: Vec::new(),
                    },
                    map_path,
                    host_named: false,
                })
            }
        }
    }

    /// The one failure route every level load ends through, whatever failed
    /// (a stage, the upload, an uncaptured wgpu error, the commit's checks,
    /// or the main-thread oracle's install): the load's stages stop and
    /// retire, so nothing reports twice, then a CLI boot load exits non-zero
    /// and a runtime load enters Frontend. A load beside a running level
    /// takes the route's beside half instead: reported once, its stages
    /// retiring, and the running level left Running (pin P31).
    pub(super) fn finish_level_failure(&mut self, reason: String, event_loop: &impl LoopExit) {
        if self.level_loads.beside_active() {
            self.finish_beside_level_failure(&reason);
            return;
        }
        // An arrival belongs to the load that carried the seam.
        self.clear_seam_crossing();
        self.retire_active_level_load();
        let host_named = self.level_load.as_ref().is_some_and(|load| load.host_named);
        let level = self
            .level_load
            .take()
            .map(|load| failed_level_label(&load.entry))
            .unwrap_or_else(|| "the level".to_string());
        self.end_loading_screen();
        let was_boot_load = std::mem::take(&mut self.boot_load);
        if was_boot_load {
            log::error!(
                "[Loader] loading {level} failed: {reason}; boot map load failed, exiting non-zero"
            );
            self.exit_result = Err(anyhow::anyhow!("{reason}"));
            event_loop.exit();
            return;
        }

        // Say why the player lands on Frontend: a loading-screen load
        // unloads the previous level before it starts, so a failure leaves
        // no level to return to.
        log::error!(
            "[Loader] loading {level} failed: {reason}; entering frontend, since no level is \
             installed to return to (a loading-screen load unloads the previous level before \
             it starts)"
        );
        #[cfg(feature = "dev-tools")]
        self.playback_level_failed(format!("loading {level} failed: {reason}"));
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_splash();
        }
        self.boot_state = BootState::Frontend;
        // Landing on the frontend ends a run whose level failed to load, as
        // any frontend entry does; the run file still names that level.
        // Continue and New game cleared the menu to start that level, so it
        // comes back: without it no verb, Host or Join can be pressed.
        let mut run_load_failed = false;
        if self.session_role() != crate::session::role_state::SessionRole::Client
            && let Some(session) = self.session.as_mut()
        {
            run_load_failed = session.saves.run_load_queued();
            crate::session::saves::end_run_at_frontend(session);
        }
        if run_load_failed && !self.frontend_menu_is_present() {
            // The menu and its backdrop, as a return to the frontend shows.
            self.navigate_to_frontend();
        }
        // A connected client's failed host-named load puts the menu back,
        // whose install would have cleared it, with no backdrop load: the
        // backdrop may be the very level that failed.
        if host_named {
            self.present_frontend_menu();
        }
        self.request_redraw();
    }
}

/// How a failure line names the level that failed: its catalog id and path,
/// or the path alone for a raw-path load.
fn failed_level_label(entry: &LevelLoadEntry) -> String {
    match &entry.catalog_id {
        Some(id) => format!("`{id}` ({})", entry.path),
        None => format!("`{}`", entry.path),
    }
}

/// Fixture paths the crate's tests import as `lifecycle::tests::*`.
#[cfg(test)]
pub(crate) mod tests {
    #[cfg(all(debug_assertions, feature = "dev-tools"))]
    pub(crate) use super::lifecycle_commit_tests::{CommitCase, commit_case, frame_hash, gpu_app};
    #[cfg(feature = "dev-tools")]
    pub(crate) use super::lifecycle_test_fixtures::catalog_map;
    pub(super) use super::lifecycle_test_fixtures::descriptor;
    pub(crate) use super::lifecycle_test_fixtures::{
        connect_test_app_as_client, declare_fluids, drop_in_flight_load, install_capture_world,
        install_capture_world_as, install_descriptor_world, level_world, runtime_audience_manifest,
        script_ctx, test_app,
    };
    pub(crate) use super::seam_test_fixtures::load_entry;
}
