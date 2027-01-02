// Main-thread staged mod-manifest commit lifecycle. The scripting runtime owns
// build/validation; this app-side seam applies successful snapshots to the
// session, active level, and UI in their required commit order.
// See: context/lib/boot_sequence.md §1 · context/lib/scripting.md

use postretro_foundation::SwitchingDescriptor;
use postretro_scripting_core::runtime::{
    ModAudioProfile, ModRenderProfile, OnQuit, StagedManifestCommitOutcome,
};
use postretro_scripting_core::staged_manifest::{
    StagedManifestBuildResult, StagedManifestBuildStatus,
};

use crate::App;

fn invalidate_refreshed_view_feel_state_effects(
    outcome: &StagedManifestCommitOutcome,
    followed_pawn: Option<postretro_entities::EntityId>,
    state: &mut crate::view_feel::ViewFeelState,
) -> bool {
    let Some(followed_pawn) = followed_pawn else {
        return false;
    };
    let StagedManifestCommitOutcome::Committed {
        changed_movement_entities,
        ..
    } = outcome
    else {
        return false;
    };
    if !changed_movement_entities.contains(&followed_pawn) {
        return false;
    }

    state.clear_state_effects();
    true
}

fn clear_replaced_presentation_overlay_state(
    pool: &mut crate::presentation_pool::PresentationPool,
    client_facts: &mut crate::netcode::ClientOverlayFactState,
    host_facts: &mut crate::netcode::HostOverlayFactTracker,
) {
    pool.clear_all_overlays();
    client_facts.clear_projections();
    host_facts.clear_for_authoring();
}

/// Renderer profile (bloom, reflection and specular style, ghost
/// transparency, particle grid) a staged manifest result commits, if any.
///
/// `None` means "leave the active profile alone" — every non-`Committed`
/// outcome (stale, failed build, rejected, release no-op) plus a committed
/// build that failed. A committed `NoStartScript` restores the default profile,
/// mirroring how the rest of the staged snapshot is replaced wholesale.
pub(crate) fn staged_render_profile(
    result: &StagedManifestBuildResult,
    outcome: &StagedManifestCommitOutcome,
) -> Option<ModRenderProfile> {
    if !matches!(outcome, StagedManifestCommitOutcome::Committed { .. }) {
        return None;
    }

    match &result.status {
        StagedManifestBuildStatus::Built(manifest) => Some(manifest.render),
        StagedManifestBuildStatus::NoStartScript => Some(ModRenderProfile::default()),
        StagedManifestBuildStatus::Failed => None,
    }
}

/// Audio profile a staged manifest result commits, if any. Same whole-snapshot
/// rule as the render profile: only a committed result moves it, and a
/// committed `NoStartScript` restores the engine seed.
pub(crate) fn staged_audio_profile(
    result: &StagedManifestBuildResult,
    outcome: &StagedManifestCommitOutcome,
) -> Option<ModAudioProfile> {
    if !matches!(outcome, StagedManifestCommitOutcome::Committed { .. }) {
        return None;
    }

    match &result.status {
        StagedManifestBuildStatus::Built(manifest) => Some(manifest.audio),
        StagedManifestBuildStatus::NoStartScript => Some(ModAudioProfile::default()),
        StagedManifestBuildStatus::Failed => None,
    }
}

/// The input block a staged manifest result commits: `Some(None)` for a
/// committed result with no block (the engine table applies), `None` when
/// nothing commits.
pub(crate) fn staged_input_block(
    result: &StagedManifestBuildResult,
    outcome: &StagedManifestCommitOutcome,
) -> Option<Option<postretro_scripting_core::runtime::ModInputBlock>> {
    if !matches!(outcome, StagedManifestCommitOutcome::Committed { .. }) {
        return None;
    }
    match &result.status {
        StagedManifestBuildStatus::Built(manifest) => Some(manifest.input.clone()),
        StagedManifestBuildStatus::NoStartScript => Some(None),
        StagedManifestBuildStatus::Failed => None,
    }
}

/// Switching policy a staged manifest result commits, if any. Like the render
/// profile, it is a whole-snapshot App policy: a committed no-start result
/// restores defaults, while every rejected or failed result retains the active
/// setting.
pub(crate) fn staged_switching(
    result: &StagedManifestBuildResult,
    outcome: &StagedManifestCommitOutcome,
) -> Option<SwitchingDescriptor> {
    if !matches!(outcome, StagedManifestCommitOutcome::Committed { .. }) {
        return None;
    }

    match &result.status {
        StagedManifestBuildStatus::Built(manifest) => Some(manifest.switching),
        StagedManifestBuildStatus::NoStartScript => Some(SwitchingDescriptor::default()),
        StagedManifestBuildStatus::Failed => None,
    }
}

/// What quitting does to the run in play from here on, by the same rule. The
/// slots of the `saves` block are the ones the mod booted with.
fn staged_on_quit(
    result: &StagedManifestBuildResult,
    outcome: &StagedManifestCommitOutcome,
) -> Option<OnQuit> {
    if !matches!(outcome, StagedManifestCommitOutcome::Committed { .. }) {
        return None;
    }
    match &result.status {
        StagedManifestBuildStatus::Built(manifest) => Some(manifest.saves.on_quit),
        StagedManifestBuildStatus::NoStartScript => Some(OnQuit::default()),
        StagedManifestBuildStatus::Failed => None,
    }
}

/// Kinematic-mover default committed with a staged manifest snapshot. Static
/// mover components read this only when their next level is installed.
pub(crate) fn staged_mover_auto_close_ms(
    result: &StagedManifestBuildResult,
    outcome: &StagedManifestCommitOutcome,
) -> Option<f32> {
    if !matches!(outcome, StagedManifestCommitOutcome::Committed { .. }) {
        return None;
    }
    match &result.status {
        StagedManifestBuildStatus::Built(manifest) => Some(manifest.movers.auto_close_ms),
        StagedManifestBuildStatus::NoStartScript => {
            Some(crate::runtime_movers::ENGINE_AUTO_CLOSE_MS)
        }
        StagedManifestBuildStatus::Failed => None,
    }
}

impl App {
    /// Recompose and validate installed-level reactions after a successful mod
    /// commit, before subscribers and trigger bindings copy validated bodies.
    /// The spawn authority first refreshes its spawn cache, gives each player
    /// the quick-melee weapons the commit names, and rebinds the mounts of NPCs
    /// whose carried items the commit changed.
    pub(crate) fn rebuild_reactions_after_staged_commit(&mut self) {
        // A parked tail is a snapshot of a body the author may have just
        // edited away, so a hot reload drops every pending instance (O40) —
        // with a `warn!` naming the count, matching the level-teardown
        // clear. The level stays, so its clock keeps counting. Its own
        // session borrow, scoped tight like the recompose borrow below.
        if let Some(session) = self.session.as_ref() {
            session.scripting.scheduler.clear_for_hot_reload();
            let clip_mark_skips = &session.scripting.script_ctx.clip_mark_skips;
            clip_mark_skips.borrow_mut().clear();
            let sales = &session.scripting.script_ctx.sales;
            sales.borrow_mut().warnings.clear();
            let asks = &session.scripting.script_ctx.asks;
            asks.borrow_mut().warnings.clear();
            if session.scripting.spawn_context.runtime_spawn_authority() {
                let data = session.scripting.script_ctx.data_registry.borrow();
                session
                    .scripting
                    .spawn_context
                    .refresh_npc_descriptors(&data.entities);
                postretro_sim::scripting::builtins::refresh_quick_melee(
                    &mut session.scripting.script_ctx.registry.borrow_mut(),
                    &data.entities,
                );
                // Reload exceptions change canonical carried items even in a
                // frame with no fixed tick. Rebind their CPU mounts before
                // presentation.
                postretro_sim::scripting::builtins::npc_mounts::drain_equipment_changes(
                    &mut session.scripting.script_ctx.registry.borrow_mut(),
                    &data.entities,
                    &session.mesh_clip_tables,
                    &session.hit_zone_store,
                );
            }
        }
        if let Some(session) = self.session.as_ref() {
            session
                .scripting
                .script_ctx
                .data_registry
                .borrow_mut()
                .recompose_active_sets(&self.active_level_tags);
        }
        // Pass A can remove Primitive bodies, including their IR inputs.
        // Rebuild metadata from survivors before Pass B inspects scoped
        // fire targets, matching fresh CPU installation.
        if let Some(session) = self.session.as_ref() {
            crate::startup::reaction_validation::validate_reaction_bodies_pass_a(
                &session.scripting.script_ctx,
            );
        }
        self.rebuild_active_system_reaction_bindings();
        if let Some(session) = self.session.as_ref() {
            let script_ctx = session.scripting.script_ctx.clone();
            crate::startup::reaction_validation::validate_trigger_coupled_pass_b(
                &script_ctx,
                &session.scripting.system_reaction_ir_bindings.borrow(),
            );
        }
        self.rebuild_active_reaction_subscribers();
        self.rebuild_active_trigger_bindings();
        // E18 V5 re-derives Exit edges into the freshly-rebuilt
        // `self.trigger_bindings` (a fresh table would lose an earlier
        // insert). `mem::take` isolates the mutable `trigger_bindings`
        // borrow from the shared session borrow the pass also needs.
        let mut trigger_bindings = std::mem::take(&mut self.trigger_bindings);
        if let Some(session) = self.session.as_ref() {
            let script_ctx = session.scripting.script_ctx.clone();
            crate::startup::reaction_validation::derive_interruptible_wait_exit_edges(
                &script_ctx,
                &mut trigger_bindings,
            );
        }
        self.trigger_bindings = trigger_bindings;
        // Pin P3: the reloaded descriptors' sound keys play on the next
        // event, and a newly unknown key warns once.
        if let Some(session) = self.session.as_mut() {
            session.refresh_descriptor_sounds();
        }
        self.check_weapon_clips();
    }

    pub(crate) fn poll_staged_manifest_results(&mut self) {
        // A reload rebuilds every binding of the installed level, and would arm
        // one whose `levelLoad` has not fired over half its placements. It
        // commits once the level is whole.
        if self.swap_under_way().is_some() {
            return;
        }
        let staged = match self.session.as_mut() {
            Some(session) => session
                .scripting
                .script_runtime
                .poll_staged_manifest_builds(),
            None => return,
        };
        for result in staged {
            // `commit_staged_manifest_result` and the active-set recompose touch
            // the session-owned runtime/ctx/registry; the rebuild + UI commit are
            // App methods. Scope the session borrow to the commit call so the App
            // methods below can re-borrow `self`.
            let outcome = {
                let session = self.session.as_mut().expect("frontend session installed");
                session
                    .scripting
                    .script_runtime
                    .commit_staged_manifest_result(
                        &result,
                        &session.scripting.script_ctx,
                        &session.scripting.sequence_registry,
                    )
            };
            invalidate_refreshed_view_feel_state_effects(
                &outcome,
                self.view_feel_followed_pawn,
                &mut self.view_feel_state,
            );
            let committed = match &outcome {
                StagedManifestCommitOutcome::Committed { .. } => true,
                StagedManifestCommitOutcome::DiscardedStale { .. }
                | StagedManifestCommitOutcome::FailedBuild { .. }
                | StagedManifestCommitOutcome::Rejected { .. }
                | StagedManifestCommitOutcome::ReleaseNoop => false,
            };
            if committed {
                // A reload commit resets CPU timing: this frame and the partial
                // window before it are dropped (rendering_pipeline.md §12).
                self.cpu_timer.discard_partial();
                self.cpu_timer.exclude_frame();
                #[cfg(feature = "dev-tools")]
                self.playback
                    .note_change(crate::playback::ChangeKind::ScriptReload);
                let events = match &result.status {
                    StagedManifestBuildStatus::Built(manifest) => manifest.events.clone(),
                    StagedManifestBuildStatus::NoStartScript => Vec::new(),
                    StagedManifestBuildStatus::Failed => Vec::new(),
                };
                let presentation_templates = match &result.status {
                    StagedManifestBuildStatus::Built(manifest) => {
                        manifest.presentation_templates.clone()
                    }
                    StagedManifestBuildStatus::NoStartScript => Vec::new(),
                    StagedManifestBuildStatus::Failed => Vec::new(),
                };
                let presentation_overlays = match &result.status {
                    StagedManifestBuildStatus::Built(manifest) => {
                        manifest.presentation_overlays.clone()
                    }
                    StagedManifestBuildStatus::NoStartScript => Vec::new(),
                    StagedManifestBuildStatus::Failed => Vec::new(),
                };
                let level_installed = self.has_installed_level();
                if let Some(session) = self.session.as_mut() {
                    let mod_id = session
                        .scripting
                        .script_runtime
                        .committed_mod_identity()
                        .map(|(id, _)| id.to_string());
                    session.scripting.impact_policy_runtime.set_mod_id(mod_id);
                    session
                        .scripting
                        .impact_policy_runtime
                        .replace_global_events(events);
                    session
                        .scripting
                        .impact_policy_runtime
                        .replace_presentation_templates(presentation_templates.clone());
                    session
                        .scripting
                        .impact_policy_runtime
                        .replace_presentation_overlays(presentation_overlays);
                    clear_replaced_presentation_overlay_state(
                        &mut session.presentation_pool,
                        &mut session.client_overlay_facts,
                        &mut session.host_overlay_fact_tracker,
                    );
                    // The committed vocabulary and descriptors are live now.
                    // Spawns before the next level install evaluate layer
                    // parameters and weapon speeds against them, not the
                    // previous commit's.
                    postretro_sim::sim::defense_parameters::DefenseParameters::install(
                        &session.scripting.script_ctx,
                    );
                    postretro_sim::sim::weapon_speeds::WeaponSpeeds::install(
                        &session.scripting.script_ctx,
                    );
                    postretro_sim::sim::strike_timings::install_strike_timings(
                        &session.scripting.script_ctx,
                        level_installed.then_some(&session.hit_zone_store),
                    );
                    crate::startup::effect_sprites::warn_missing_effect_sprites(
                        &session
                            .scripting
                            .script_ctx
                            .data_registry
                            .borrow()
                            .particles,
                        &crate::startup::effect_sprites::sprite_texture_roots(
                            &self.content_root,
                            &self.core_root,
                        ),
                    );
                    // The commit replaces the mod's `occupancy` references whole,
                    // before the state schema resets and crossings rebind below.
                    // Families kept across it keep their values.
                    let staged_trees: &[postretro_scripting_core::data_descriptors::RegisteredUiTree] =
                        match &result.status {
                            StagedManifestBuildStatus::Built(manifest) => &manifest.ui_trees,
                            _ => &[],
                        };
                    let references = crate::session::occupancy_families::mod_scope_references(
                        &session.scripting.script_ctx,
                        staged_trees.iter().map(|registered| &registered.tree),
                    );
                    session.occupancy_families.commit_mod(
                        &references,
                        &mut session.scripting.script_ctx.slot_table.borrow_mut(),
                    );
                }
                self.install_presentation_templates(presentation_templates);
                if let Some(endpoint) = self
                    .session
                    .as_mut()
                    .and_then(|session| session.net_endpoint.as_mut())
                {
                    // Store removal is invisible to reconcile plans, so every
                    // committed manifest rebuilds the cache rather than trying to
                    // detect only additions. Host participants are re-registered
                    // against the fresh tracker so their next records are baselines.
                    endpoint.reset_state_slot_schema();
                }
            }
            if committed && self.has_installed_level() {
                self.rebuild_reactions_after_staged_commit();
                self.refresh_respawn_placements();
            }
            // Live wielders take the reloaded speeds now, even in a frame that
            // runs no tick. After the subscriber rebuild, which binds the
            // expressions again: each binding warns once per fault, and one
            // reload must warn once.
            if committed && let Some(session) = self.session.as_ref() {
                postretro_sim::sim::weapon_speeds::reevaluate_weapon_speeds(
                    &mut session.scripting.script_ctx.registry.borrow_mut(),
                );
            }
            if committed {
                // A reload that declares, drops or reorders fluids re-resolves
                // the installed level's fluid volumes against the new table.
                self.refresh_environment_fluids();
                self.refresh_ghost_styles();
                self.refresh_level_surfaces();
            }
            // Ahead of the UI commit so the first frame that presents the
            // reloaded UI already renders through the reloaded bloom profile,
            // reflection style, specular style, ghost transparency and
            // particle grid.
            if let Some(render_profile) = staged_render_profile(&result, &outcome) {
                self.apply_mod_bloom_render_profile(render_profile);
                self.apply_mod_reflection_profile(render_profile);
                self.apply_mod_specular_style(render_profile);
                self.apply_mod_ghost_transparency(render_profile);
                self.apply_mod_particle_profile(render_profile);
            }
            if let Some(audio_profile) = staged_audio_profile(&result, &outcome) {
                self.apply_mod_audio_profile(audio_profile);
            }
            if let Some(switching) = staged_switching(&result, &outcome) {
                self.switching = switching;
            }
            if let Some(mover_auto_close_ms) = staged_mover_auto_close_ms(&result, &outcome)
                && let Some(session) = self.session.as_mut()
            {
                session.scripting.mover_auto_close_ms = mover_auto_close_ms;
            }
            if let Some(on_quit) = staged_on_quit(&result, &outcome)
                && let Some(session) = self.session.as_mut()
            {
                session.saves.set_on_quit(on_quit);
            }
            self.commit_staged_ui_manifest(&result, &outcome);
            // Hot reload re-validates the input block; player overrides stay.
            if let Some(input_block) = staged_input_block(&result, &outcome) {
                self.load_author_bindings(input_block.as_ref());
            }
            if committed {
                self.install_network_mod_content();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::MovementStateEdge;
    use postretro_foundation::{
        BobParams, ImpulseChannels, ImpulseParams, ImpulseStateParams, ImpulseStates,
        MovementStateKind, SwayParams, TiltParams, ViewFeelParams,
    };
    use postretro_scripting_core::runtime::{ModBloomProfile, ModBloomResolution};
    use postretro_scripting_core::staged_manifest::StagedManifest;
    use std::path::PathBuf;

    const GENERATION: u64 = 12;

    fn quarter_pixelated() -> ModRenderProfile {
        ModRenderProfile {
            bloom: ModBloomProfile {
                resolution: ModBloomResolution::Quarter,
                pixelated: true,
            },
            reflections: postretro_scripting_core::runtime::ModReflectionProfile {
                style: postretro_scripting_core::runtime::ModReflectionStyle::Smooth,
            },
            specular: postretro_scripting_core::runtime::ModSpecularProfile {
                style: postretro_scripting_core::runtime::ModSpecularStyle::Smooth,
            },
            ghosts: postretro_scripting_core::runtime::ModGhostTransparency::Dither,
            particles: postretro_scripting_core::runtime::ModParticleProfile {
                pixels_per_meter: 16.0,
            },
        }
    }

    fn built_result(render: ModRenderProfile) -> StagedManifestBuildResult {
        built_result_with_switching(render, SwitchingDescriptor::default())
    }

    fn built_result_with_switching(
        render: ModRenderProfile,
        switching: SwitchingDescriptor,
    ) -> StagedManifestBuildResult {
        built_result_with(render, switching, ModAudioProfile::default())
    }

    fn built_result_with(
        render: ModRenderProfile,
        switching: SwitchingDescriptor,
        audio: ModAudioProfile,
    ) -> StagedManifestBuildResult {
        StagedManifestBuildResult {
            generation: GENERATION,
            mod_root: PathBuf::from("content/dev"),
            status: StagedManifestBuildStatus::Built(Box::new(StagedManifest {
                name: "RenderProfile".to_string(),
                id: "render-profile".to_string(),
                version: "1".to_string(),
                input: None,
                render,
                movers: Default::default(),
                audio,
                switching,
                default_weapon_placement: None,
                dropped_wieldables: Default::default(),
                item_spawns: Default::default(),
                default_viewmodel_motion: None,
                entities: Vec::new(),
                factions: Default::default(),
                sentiment: Vec::new(),
                faction_sentiment_decay: 0.0,
                entity_faction_names: Vec::new(),
                fluids: Default::default(),
                ghost_styles: Default::default(),
                particles: Default::default(),
                surfaces: Default::default(),
                impact_defaults: Default::default(),
                maps: Vec::new(),
                reactions: Vec::new(),
                crossings: Vec::new(),
                events: Vec::new(),
                trigger_events: Vec::new(),
                trigger_pools: Vec::new(),
                ui_trees: Vec::new(),
                presentation_templates: Vec::new(),
                presentation_overlays: Vec::new(),
                theme: Default::default(),
                frontend: None,
                ui_images: Default::default(),
                loading: Default::default(),
                saves: Default::default(),
                store_declarations: Default::default(),
                defense: Default::default(),
                attack_budgets: Default::default(),
                resources: Default::default(),
                transactions: Default::default(),
                player_requests: Default::default(),
                dependency_paths: Vec::new(),
                default_npc_life_states: None,
                corpse_budget: None,
                npc_events: Vec::new(),
                player_events: Vec::new(),
            })),
            diagnostics: Vec::new(),
        }
    }

    fn status_result(status: StagedManifestBuildStatus) -> StagedManifestBuildResult {
        StagedManifestBuildResult {
            generation: GENERATION,
            mod_root: PathBuf::from("content/dev"),
            status,
            diagnostics: Vec::new(),
        }
    }

    fn committed() -> StagedManifestCommitOutcome {
        StagedManifestCommitOutcome::Committed {
            generation: GENERATION,
            descriptor_count: 0,
            applied_actions: 0,
            dropped_missing_targets: 0,
            changed_movement_entities: Vec::new(),
        }
    }

    fn non_committed_outcomes() -> Vec<StagedManifestCommitOutcome> {
        vec![
            StagedManifestCommitOutcome::DiscardedStale {
                generation: GENERATION - 1,
                latest_requested: Some(GENERATION),
            },
            StagedManifestCommitOutcome::FailedBuild {
                generation: GENERATION,
            },
            StagedManifestCommitOutcome::Rejected {
                generation: GENERATION,
                reason: "incompatible store schema".to_string(),
            },
            StagedManifestCommitOutcome::ReleaseNoop,
        ]
    }

    fn lifecycle_view_feel(impulse_tension: f32) -> ViewFeelParams {
        ViewFeelParams {
            bob: Some(BobParams {
                vertical_frequency: 1.0,
                lateral_frequency: 0.5,
                vertical_amplitude: 0.08,
                lateral_amplitude: 0.04,
                speed_threshold: 0.0,
                grounded_only: true,
            }),
            tilt: Some(TiltParams {
                max_angle: 8.0,
                speed_reference: 4.0,
                tension: 10.0,
                grounded_only: true,
            }),
            sway: Some(SwayParams {
                amplitude: 1.0,
                frequency: 0.8,
                speed_scale: 0.1,
                grounded_only: false,
            }),
            impulse: Some(ImpulseParams {
                tension: impulse_tension,
                max: ImpulseChannels {
                    fov: 20.0,
                    pitch: 20.0,
                    roll: 20.0,
                },
                states: ImpulseStates {
                    normal: None,
                    dash: Some(ImpulseStateParams {
                        tension: None,
                        enter: Some(ImpulseChannels {
                            fov: 8.0,
                            pitch: -2.0,
                            roll: 1.0,
                        }),
                        exit: None,
                    }),
                    crouch: None,
                    slide: None,
                    vault: None,
                },
            }),
            pose: None,
        }
    }

    fn approx_eq(left: f32, right: f32) -> bool {
        (left - right).abs() <= 1.0e-5
    }

    // Regression: movement refresh either kept an old kick or reset unrelated view feel.
    #[test]
    fn followed_pawn_movement_refresh_clears_only_view_feel_state_effects() {
        let followed = postretro_entities::EntityId::from_raw(4);
        let remote = postretro_entities::EntityId::from_raw(8);
        let mut before = lifecycle_view_feel(12.0);
        before.pose = Some(postretro_foundation::PoseParams {
            slide: Some(postretro_foundation::PoseRow {
                channels: postretro_foundation::PoseChannels {
                    pitch: 0.0,
                    roll: 0.0,
                    eye_drop: 0.15,
                    fov: 5.0,
                },
                enter_rate: 18.0,
                exit_rate: 12.0,
            }),
            vault: None,
        });
        // The slide row's output on a sliding frame of `frame_dt`.
        let slide_pose = |params: &ViewFeelParams,
                          state: &mut crate::view_feel::ViewFeelState,
                          frame_dt: f32| {
            crate::view_feel::pose::evaluate(
                params.pose.as_ref(),
                crate::view_feel::pose::PoseFrame {
                    movement_state: MovementStateKind::Slide,
                    vault: None,
                    aim_pitch_deg: 0.0,
                    presented_eye: glam::Vec3::ZERO,
                    eye_height_above_feet: 10.0,
                    offset_y: 0.0,
                },
                state.pose_mut(),
                frame_dt,
                1.0,
            )
        };
        let mut after = before.clone();
        after.impulse.as_mut().unwrap().tension = 24.0;
        let edge = crate::view_feel::TimedMovementEdge {
            edge: MovementStateEdge {
                from: MovementStateKind::Normal,
                to: MovementStateKind::Dash,
            },
            age: 0.0,
        };
        let mut state = crate::view_feel::ViewFeelState::default();
        let mut cached_pawn = None;
        let mut cached_descriptor = None;
        crate::sync_view_feel_driver(
            &mut state,
            &mut cached_pawn,
            &mut cached_descriptor,
            Some((followed, &before)),
        );
        let kicked = crate::view_feel::evaluate_with_edges(
            &before,
            5.0,
            3.0,
            true,
            &[edge],
            &mut state,
            0.05,
            1.0,
        );
        assert!(kicked.impulse_fov > 0.0);
        assert!(kicked.impulse_pitch < 0.0);
        assert!(kicked.impulse_roll > 0.0);
        assert!(!approx_eq(kicked.bob_vertical, 0.0));
        assert!(!approx_eq(kicked.bob_lateral, 0.0));
        assert!(!approx_eq(kicked.tilt_roll, 0.0));
        assert!(
            !approx_eq(kicked.sway_yaw, 0.0)
                || !approx_eq(kicked.sway_pitch, 0.0)
                || !approx_eq(kicked.sway_roll, 0.0)
        );
        let held_slide = slide_pose(&before, &mut state, 1.0);
        assert!(held_slide.eye_drop > 0.1);
        let continuous_state = state;

        let remote_outcome = StagedManifestCommitOutcome::Committed {
            generation: GENERATION,
            descriptor_count: 1,
            applied_actions: 1,
            dropped_missing_targets: 0,
            changed_movement_entities: vec![remote],
        };
        assert!(!invalidate_refreshed_view_feel_state_effects(
            &remote_outcome,
            Some(followed),
            &mut state,
        ));
        let remote_slide = slide_pose(&before, &mut state, 0.0);
        assert!(approx_eq(remote_slide.eye_drop, held_slide.eye_drop));
        assert!(approx_eq(remote_slide.fov, held_slide.fov));
        let after_remote = crate::view_feel::evaluate_with_edges(
            &before,
            5.0,
            3.0,
            true,
            &[],
            &mut state,
            0.0,
            1.0,
        );
        assert!(approx_eq(after_remote.impulse_fov, kicked.impulse_fov));
        assert!(approx_eq(after_remote.impulse_pitch, kicked.impulse_pitch));
        assert!(approx_eq(after_remote.impulse_roll, kicked.impulse_roll));

        let followed_outcome = StagedManifestCommitOutcome::Committed {
            generation: GENERATION,
            descriptor_count: 1,
            applied_actions: 1,
            dropped_missing_targets: 0,
            changed_movement_entities: vec![followed],
        };
        assert!(invalidate_refreshed_view_feel_state_effects(
            &followed_outcome,
            Some(followed),
            &mut state,
        ));
        let refreshed_slide = slide_pose(&after, &mut state, 0.0);
        assert!(approx_eq(refreshed_slide.eye_drop, 0.0));
        assert!(approx_eq(refreshed_slide.fov, 0.0));
        crate::sync_view_feel_driver(
            &mut state,
            &mut cached_pawn,
            &mut cached_descriptor,
            Some((followed, &after)),
        );
        let cleared = crate::view_feel::evaluate_with_edges(
            &after,
            5.0,
            3.0,
            true,
            &[],
            &mut state,
            0.0,
            1.0,
        );
        assert!(approx_eq(cleared.impulse_fov, 0.0));
        assert!(approx_eq(cleared.impulse_pitch, 0.0));
        assert!(approx_eq(cleared.impulse_roll, 0.0));
        assert!(approx_eq(cleared.bob_vertical, kicked.bob_vertical));
        assert!(approx_eq(cleared.bob_lateral, kicked.bob_lateral));
        assert!(approx_eq(cleared.tilt_roll, kicked.tilt_roll));
        assert!(approx_eq(cleared.sway_yaw, kicked.sway_yaw));
        assert!(approx_eq(cleared.sway_pitch, kicked.sway_pitch));
        assert!(approx_eq(cleared.sway_roll, kicked.sway_roll));
        assert!(approx_eq(
            state.bob_vertical_phase,
            continuous_state.bob_vertical_phase
        ));
        assert!(approx_eq(
            state.bob_lateral_phase,
            continuous_state.bob_lateral_phase
        ));
        assert!(approx_eq(state.tilt_roll, continuous_state.tilt_roll));
        assert!(approx_eq(
            state.tilt_roll_velocity,
            continuous_state.tilt_roll_velocity
        ));
        assert!(approx_eq(state.sway_clock, continuous_state.sway_clock));
        assert_eq!(cached_pawn, Some(followed));
        assert_eq!(cached_descriptor.as_ref(), Some(&after));

        crate::sync_view_feel_driver(
            &mut state,
            &mut cached_pawn,
            &mut cached_descriptor,
            Some((remote, &after)),
        );
        assert_eq!(state, crate::view_feel::ViewFeelState::default());

        let _ = crate::view_feel::evaluate_with_edges(
            &after,
            5.0,
            3.0,
            true,
            &[edge],
            &mut state,
            0.05,
            1.0,
        );
        crate::sync_view_feel_driver(&mut state, &mut cached_pawn, &mut cached_descriptor, None);
        assert_eq!(state, crate::view_feel::ViewFeelState::default());
        assert_eq!(cached_pawn, None);
        assert_eq!(cached_descriptor, None);
    }

    #[test]
    fn committed_built_reload_commits_the_manifest_render_profile() {
        assert_eq!(
            staged_render_profile(&built_result(quarter_pixelated()), &committed()),
            Some(quarter_pixelated()),
        );
    }

    #[test]
    fn committed_no_start_script_reload_restores_the_default_profile() {
        assert_eq!(
            staged_render_profile(
                &status_result(StagedManifestBuildStatus::NoStartScript),
                &committed(),
            ),
            Some(ModRenderProfile::default()),
        );
    }

    #[test]
    fn committed_failed_build_leaves_the_active_profile_untouched() {
        assert_eq!(
            staged_render_profile(
                &status_result(StagedManifestBuildStatus::Failed),
                &committed()
            ),
            None,
        );
    }

    #[test]
    fn non_committed_outcomes_leave_the_active_profile_untouched() {
        // Spec invariant: a profile changes only after a successful commit, even
        // when the discarded result carries a fully built manifest.
        let result = built_result(quarter_pixelated());
        for outcome in non_committed_outcomes() {
            assert_eq!(
                staged_render_profile(&result, &outcome),
                None,
                "{outcome:?} must not move the active bloom profile",
            );
        }
    }

    // With smooth active, a failed build, a rejected, a stale
    // and a release no-op init each keep smooth; a committed init with no
    // start script restores pixel. The active style is folded through the
    // same commit decision and chokepoint the reload path applies.
    #[test]
    fn specular_style_survives_failed_rejected_and_stale_inits_and_a_committed_no_start_restores_pixel()
     {
        use crate::startup::render_profile::renderer_specular_style;
        use postretro_render_cpu::frame_uniforms::SpecularStyle;
        let mut active = SpecularStyle::Pixel;
        let mut commit = |result: &StagedManifestBuildResult,
                          outcome: &StagedManifestCommitOutcome| {
            if let Some(profile) = staged_render_profile(result, outcome) {
                active = renderer_specular_style(profile.specular.style);
            }
            active
        };
        assert_eq!(
            commit(&built_result(quarter_pixelated()), &committed()),
            SpecularStyle::Smooth,
            "a committed smooth manifest commits smooth"
        );
        assert_eq!(
            commit(
                &status_result(StagedManifestBuildStatus::Failed),
                &committed()
            ),
            SpecularStyle::Smooth,
            "a committed failed build keeps smooth"
        );
        let pixel_manifest = built_result(ModRenderProfile::default());
        for outcome in non_committed_outcomes() {
            assert_eq!(
                commit(&pixel_manifest, &outcome),
                SpecularStyle::Smooth,
                "{outcome:?} keeps smooth even with a built pixel manifest"
            );
        }
        assert_eq!(
            commit(
                &status_result(StagedManifestBuildStatus::NoStartScript),
                &committed()
            ),
            SpecularStyle::Pixel,
            "a committed init with no start script restores pixel"
        );
    }

    // A manifest reload that changes attenuation or the ghost bus
    // profile reaches the audio subsystem only through a successful commit.
    #[test]
    fn staged_audio_profile_commits_only_successful_whole_snapshots() {
        let authored = ModAudioProfile {
            attenuation: postretro_scripting_core::runtime::ModAttenuation {
                min_distance: 4.0,
                max_distance: 80.0,
                curve: postretro_scripting_core::runtime::ModAttenuationCurve::Quadratic,
            },
            ghost: postretro_scripting_core::runtime::ModGhostAudio {
                volume: 0.7,
                high_pass_hz: 250.0,
                low_pass_hz: 3000.0,
                drive: 0.3,
            },
        };
        let result = built_result_with(
            ModRenderProfile::default(),
            SwitchingDescriptor::default(),
            authored,
        );
        assert_eq!(staged_audio_profile(&result, &committed()), Some(authored));
        assert_eq!(
            staged_audio_profile(
                &status_result(StagedManifestBuildStatus::NoStartScript),
                &committed(),
            ),
            Some(ModAudioProfile::default()),
        );
        assert_eq!(
            staged_audio_profile(
                &status_result(StagedManifestBuildStatus::Failed),
                &committed()
            ),
            None,
        );
        for outcome in non_committed_outcomes() {
            assert_eq!(staged_audio_profile(&result, &outcome), None, "{outcome:?}");
        }
    }

    #[test]
    fn staged_switching_commits_only_successful_whole_snapshots() {
        let expected = SwitchingDescriptor {
            commit_on_direct_select: false,
            cycle_commit_dwell_ms: 125.0,
            block_during_reload: true,
        };
        let result = built_result_with_switching(quarter_pixelated(), expected);
        assert_eq!(staged_switching(&result, &committed()), Some(expected));
        assert_eq!(
            staged_switching(
                &status_result(StagedManifestBuildStatus::NoStartScript),
                &committed(),
            ),
            Some(SwitchingDescriptor::default()),
        );
        assert_eq!(
            staged_switching(
                &status_result(StagedManifestBuildStatus::Failed),
                &committed(),
            ),
            None,
        );
        for outcome in non_committed_outcomes() {
            assert_eq!(staged_switching(&result, &outcome), None);
        }
    }

    // Regression: a cosmetic reload erased same-participation roster ordering.
    #[test]
    fn overlay_authoring_replacement_clears_projections_but_preserves_revision() {
        let entity = postretro_entities::EntityId::from_raw(4);
        let mut pool = crate::presentation_pool::PresentationPool::new(1);
        pool.refresh_overlay(
            crate::presentation_pool::OverlayKind::DamagedEnemies,
            entity,
            postretro_entities::PresentationTemplateHandle::from("old-overlay"),
            1.0,
            1,
            u64::from(entity.to_raw()),
        );
        let mut client_facts = crate::netcode::ClientOverlayFactState::default();
        assert!(
            client_facts.receive(postretro_net::wire::WireOverlayRoster {
                revision: 7,
                server_script_time: 1.0,
                entries: Vec::new(),
            },)
        );
        let mut host_facts = crate::netcode::HostOverlayFactTracker::default();

        clear_replaced_presentation_overlay_state(&mut pool, &mut client_facts, &mut host_facts);

        assert_eq!(pool.live_counts(), (0, 0));
        assert_eq!(client_facts.revision(), Some(7));
        assert_eq!(client_facts.pending_len(), 0);
        let stale = postretro_net::wire::WireOverlayRoster {
            revision: 6,
            server_script_time: 1.1,
            entries: Vec::new(),
        };
        assert!(
            !client_facts.receive(stale.clone()),
            "cosmetic replacement preserves ordering"
        );
        client_facts.clear();
        assert!(
            client_facts.receive(stale),
            "true participation reset starts a fresh lifecycle"
        );
    }

    // The commit-path drain alone rebinds a reload's mount change in a frame
    // that runs no fixed tick; the per-tick drain is covered by inspection.
    #[test]
    fn staged_commit_rebinds_marked_npc_mounts_without_a_fixed_tick() {
        use crate::scripting::builtins::data_archetype_test_fixtures::mesh_descriptor;
        use postretro_entities::components::mesh::MeshComponent;
        use postretro_entities::data_descriptors::MountDescriptor;
        use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
        use postretro_entities::{NpcEquipmentItems, NpcEquipmentSpawn, Transform};

        let mut app = crate::startup::lifecycle::tests::test_app();
        let ctx = crate::startup::lifecycle::tests::script_ctx(&app);
        let hand = ("hand_r".to_owned(), "rifle_hand.gltf".to_owned());
        let mut descriptor = mesh_descriptor("grunt", false);
        descriptor.mesh.as_mut().unwrap().mounts = Some(vec![MountDescriptor {
            item: "rifle".into(),
            attachments: Some([hand.clone()].into_iter().collect()),
            holstered: None,
            muzzle_socket: None,
        }]);
        ctx.data_registry.borrow_mut().entities = vec![descriptor];
        let npc = {
            let mut registry = ctx.registry.borrow_mut();
            let npc = registry.spawn(Transform::default());
            registry
                .set_component(
                    npc,
                    DescriptorProvenance {
                        canonical_name: "grunt".into(),
                        owned_components: Default::default(),
                        map_overrides: Default::default(),
                        spawn_path: DescriptorSpawnPath::MapPlacement,
                    },
                )
                .unwrap();
            let body = MeshComponent::stateless("decraniated".into());
            registry
                .set_component(npc, body.with_attachments([hand]))
                .unwrap();
            registry
                .install_npc_equipment(
                    npc,
                    NpcEquipmentItems {
                        carried_weapons: vec!["rifle".into()],
                        wielded_weapon: Some("rifle".into()),
                        ..Default::default()
                    },
                    NpcEquipmentSpawn {
                        draw_seed: 0,
                        key: None,
                        spawner: None,
                    },
                )
                .unwrap();
            // A reload that strips the rifle marks this NPC's mounts changed.
            let stripped = NpcEquipmentItems::default();
            assert!(registry.replace_npc_equipment_items(npc, stripped));
            npc
        };

        app.rebuild_reactions_after_staged_commit();

        let registry = ctx.registry.borrow();
        let mesh = registry.get_component::<MeshComponent>(npc).unwrap();
        assert!(
            mesh.attachments.is_empty(),
            "the commit drops the stripped rifle from the hand"
        );
    }
}
