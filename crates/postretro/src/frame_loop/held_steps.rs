// What the host's frame does around the simulated tick while the level is held.
// The simulated tick's own steps answer in `postretro_sim::sim::hold`.
// See: context/lib/entity_model.md §5 (Held level)

postretro_sim::hold_steps! {
    /// The steps of the host's fixed-tick loop: the tick start, the settle and
    /// the registration sweep.
    pub(super) enum HostStep {
        /// Remote clients' pawns, posed and driven.
        ClientPawns: Runs [
            "app.host_restore_client_pawn_authoritative_poses",
            "app.host_record_client_pawn_poses",
            "app.host_resolve_remote_commands",
            "app.host_prepare_remote_pawn_commands",
        ],
        /// The local pawn's command. An entity the level holds has none.
        LocalPawn: Runs [
            "held_intents",
            "build_tick_command",
            "has_player_pawn",
            "followed_player_pawn",
            "local_player_ground",
            "local_wieldable_occupancy",
            "crate::client_weapon::local_live_execution",
            "crate::runtime_teleporters::local_teleport_identity",
            "crate::runtime_teleporters::local_teleported_since",
            "crate::local_eye::eye_endpoint",
            "crate::runtime_teleporters::apply_local_camera_turn",
            "follow_camera_to_local_pawn",
        ],
        /// A timeline plays the local pawn, and its count never waits.
        InputTimeline: Runs ["app.play_input_next_tick", "app.play_input_tick_ran"],
        /// Nothing held acts, so what spawns in the tick is the players'.
        PlayersSpawns: Runs ["script_ctx.registry.set_players_spawn"],
        /// The age a hit's particles are drawn at. A player's shot lands as ever.
        HitAge: Runs ["script_ctx.registry.set_hit_age_secs"],
        /// Dates what the tick raised.
        EventMoments: Runs ["outcome.end_tick", "self.moments.end_tick"],
        /// The queue keeps what the placements entered as they spawned.
        NpcLifeStates: Skipped ["session.scripting.dispatch_npc_life_state_entries"],
        /// Nothing held takes the damage a policy answers.
        ScriptImpacts: Runs [
            "app.evaluate_pending_script_impacts",
            "scripting.evaluate_pending_in_tick_impacts_with_overlay_sink",
            "scripting.evaluate_pending_in_tick_impacts",
            "identities.record_damage",
            "on_impact",
        ],
        /// A command to a held link waits before it is queued here.
        Presentation: Runs [
            "app.apply_pending_ghost_link_commands",
            "app.apply_pending_ghost_audio_commands",
            "app.apply_pending_sky_controls",
            "app.record_ghost_link_history",
            "app.publish_observer_weapon_cues",
            "app.observe_weapon_tick",
        ],
        /// An NPC holds none of these.
        Inventories: Runs ["sim::normalize_wieldable_inventories"],
        TickStart: Runs ["sim::begin_tick", "sim::finish_tick_start"],
        /// A command to a held seam waits. A respawn latches its pawn.
        Seams: Runs [
            "postretro_sim::seam_commands::apply_pending_seam_mutations",
            "app.seam_stage.latch_spawned_in",
        ],
        DefenseLayers: Carried ["postretro_sim::sim::defense_layers::recharge_defense_layers"],
        /// An enemy's limits wait with its level.
        CarrierLimits: Carried ["postretro_sim::sim::evaluate_carrier_limits"],
        WeaponSpeeds: Runs ["postretro_sim::sim::weapon_speeds::evaluate_weapon_speeds"],
        /// Its steps answer for themselves.
        Simulation: Runs ["sim::simulate_started_tick_with_presentation_aim"],
        /// The development agent is the level's.
        DebugAgent: Carried ["update_debug_chase_agent_destination"],
        RemoteHits: Runs [
            "app.host_take_ready_hit_declarations",
            "netcode::host_ingest_ready_hit_declarations",
            "netcode::host_step_splash_marches",
            "app.host_flush_pending_hit_declarations",
            "app.host_run_remote_hit_death_sweep",
        ],
        ProjectilePresentations: Runs [
            "projectile_presentations.note_contact",
            "app.host_spawn_projectile_presentations",
            "app.host_note_local_projectile_contacts",
            "app.host_advance_projectile_presentations",
        ],
        /// A wait that began after the swap frame counts on.
        Waits: Runs ["session.scripting.scheduler.evaluate"],
        SpawnedMeshes: Runs ["resolve_mesh_entity_bindings_for_entities"],
        /// The changes keep until the level's models stand.
        NpcMounts: Skipped [
            "postretro_sim::scripting::builtins::npc_mounts::drain_equipment_changes",
        ],
        /// A placement's light shines from the frame that first draws it.
        Lights: Runs ["app.presentation.light_bridge.absorb_dynamic_lights"],
        SessionCounts: Runs ["session.session_players.publish_tick"],
        /// No volume of a held level says who is in it, so a family reads what
        /// it last did.
        Occupancy: Skipped ["session.occupancy_families.publish_tick"],
        Accumulators: Runs [
            "scripting_systems::slot_accumulators::evaluate_slot_accumulators",
        ],
        WeaponAuthority: Runs [
            "app.host_settle_switches",
            "app.host_record_activation_progress",
            "app.host_record_authorized_shots",
        ],
        /// Nothing held dies, so none is owed.
        NpcProgress: Runs ["session.scripting.dispatch_npc_progress"],
        /// The mod's own. It answers what players ask for from a menu too, since a
        /// sale needs nothing of the level's.
        PlayerEvents: Runs ["app.player_events.run_tick"],
        /// A released seat is the session's. What its player left there goes.
        ReleasedPlayers: Runs ["app.forget_released_players"],
        TickCount: Runs ["app.host_advance_fixed_sim_tick"],
        /// The install registers the placements.
        Registration: Carried [
            "identities.register_before_remote_hits",
            "app.host_register_descriptor_entities_after_fixed_sim_tick",
        ],
    }
}

postretro_sim::hold_steps! {
    /// The steps after the frame's ticks: the script drain, the removal pass and
    /// the send. They run whole, so none is asked for.
    pub(super) enum FrameEndStep {
        /// What the ticks raised, all of it the players' while the level is held.
        /// A command to a held thing waits (`postretro_entities::HeldCommands`).
        Reactions: Runs [
            "named_drains::drain_frame_named_events",
            "postretro_sim::residual_drain::drain_frame_residuals",
            "postretro_sim::teleporter_system::drain_teleport_residuals",
            "postretro_sim::seam_system::drain_seam_residuals",
            "postretro_sim::item_taken::drain_item_taken_residuals",
            "postretro_sim::seam_system::drain_seam_door_events",
            "dispatch_deferred_named_events_with_sequences",
            "crate::weapon_actions::run_clip_marks",
            "session.scripting.scheduler.drain_landings_resolving_seats",
        ],
        /// They reach the players, the screen and the session.
        SystemCommands: Runs ["app.dispatch_system_commands"],
        /// What the players are shown, and what their keys do by it.
        PressPrompts: Runs ["app.settle_press_prompts"],
        /// The mod's own.
        Crossings: Runs ["frame_order::run_crossing_stage"],
        /// No seam of a held level activates.
        SeamRequests: Runs ["app.pick_seam_level_request"],
        Options: Runs ["app.update_player_options", "app.commit_render_extents"],
        PlayerSave: Runs ["maybe_save_connected_client_per_owner_state"],
        ScriptImpacts: Runs ["app.evaluate_pending_script_impacts"],
        /// Nothing held asks to go.
        Removals: Runs ["impact_effects::run_end_of_frame_removal_pass"],
        Overlays: Runs [
            "netcode::update_host_overlay_roster",
            "session.scripting.impact_policy_runtime.update_damaged_enemy_overlays",
            "app.select_host_revive_markers",
            "app.anchor_host_revive_markers",
        ],
        /// It carries what is registered.
        Send: Runs ["app.net_serialize_and_send"],
        Poses: Runs [
            "app.host_present_client_pawns",
            "app.seed_emergence_offsets",
            "app.withhold_hidden_items",
            "app.update_ghost_links",
        ],
        ReloadFeedback: Runs [
            "sim::clear_reload_feedback_for_weapon",
            "sim::clear_owner_reload_feedback_for_weapons",
        ],
    }
}

#[cfg(test)]
mod tests {
    use postretro_sim::sim::hold::step_scan::assert_answers;

    use super::super::source;
    use super::{FrameEndStep, HostStep};

    const HANDLES: [&str; 11] = [
        "script_ctx",
        "script_ctx.registry",
        "script_ctx.registry.",
        "registry",
        "registry.",
        "registry_ref",
        "registry_ref.",
        "session",
        "app",
        "app.",
        "session.scripting.",
    ];

    /// Production change this catches: a step added to the host's tick with no
    /// answer for a held level, or a skipped one called where nothing asks.
    #[test]
    fn every_step_of_the_hosts_tick_says_what_it_does_while_the_level_is_held() {
        let source = ["fixed_ticks.rs", "host_tick.rs", "host_settle.rs"]
            .map(source::file)
            .concat();
        assert_answers(
            "HostStep",
            &HostStep::rows(),
            &source,
            &HANDLES,
            &[
                "HeldTick::of",
                "app.is_connected_client",
                "registry.get_component",
                "script_ctx.registry.local_player_movement_pawn",
                // A client's; a swap leaves none behind.
                "client_tick::run",
                "app.client_end_frame",
                // The files read here.
                "host_tick::run",
                "host_settle::run",
            ],
        );
    }

    #[test]
    fn every_step_after_the_ticks_says_what_it_does_while_the_level_is_held() {
        let source = ["script_drain.rs", "frame_end.rs"]
            .map(source::file)
            .concat();
        assert_answers(
            "FrameEndStep",
            &FrameEndStep::rows(),
            &source,
            &HANDLES,
            &[
                "app.is_connected_client",
                "registry.get_component",
                "registry.local_player_pawn",
                "registry.seat_for_pawn",
            ],
        );
    }
}
