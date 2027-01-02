//! What each step of the fixed tick does while the level is held: its players
//! go on, and nothing else of it acts.
//! See: context/lib/entity_model.md §5 (Held level)

use postretro_entities::EntityRegistry;

#[cfg(any(test, feature = "test-support"))]
pub mod step_scan;
#[cfg(test)]
mod tests;

/// One step's answer to a held level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InHold {
    /// Runs whole. It reaches the players alone, or changes nothing of what is
    /// held: the damage chokepoint refuses what it aims at a held entity.
    Runs,
    /// Runs, and passes over what [`EntityRegistry::is_held`] says is held.
    Carried,
    /// Does not run. Its caller asks [`HeldTick::runs`].
    Skipped,
}

/// A step with an answer. [`hold_steps!`] declares them.
pub trait HoldStep: Copy {
    fn in_hold(self) -> InHold;
}

/// Whether the level is held, read once for the tick: a hold begins and ends
/// between ticks.
#[derive(Clone, Copy, Debug)]
pub struct HeldTick {
    held: bool,
}

impl HeldTick {
    pub fn of(registry: &EntityRegistry) -> Self {
        Self {
            held: registry.is_level_held(),
        }
    }

    #[inline]
    pub fn runs(self, step: impl HoldStep) -> bool {
        !self.held || step.in_hold() != InHold::Skipped
    }
}

/// Declare the steps of one frame phase: each with its answer and the calls it
/// is made of, spelled as the source spells them. `step_scan` holds the source
/// to the table, so a call that is handed the registry and named in no row
/// fails a test.
#[macro_export]
macro_rules! hold_steps {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $($(#[$doc:meta])* $step:ident: $answer:ident [$($call:literal),+ $(,)?],)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        // A step no hold skips is named by the test alone.
        #[allow(dead_code)]
        $vis enum $name {
            $($(#[$doc])* $step,)+
        }

        impl $crate::sim::hold::HoldStep for $name {
            fn in_hold(self) -> $crate::sim::hold::InHold {
                match self {
                    $(Self::$step => $crate::sim::hold::InHold::$answer,)+
                }
            }
        }

        #[cfg(test)]
        impl $name {
            /// Each step's name, answer and calls.
            fn rows() -> Vec<$crate::sim::hold::step_scan::Row> {
                use $crate::sim::hold::HoldStep;
                vec![$((stringify!($step), Self::$step.in_hold(), vec![$($call),+]),)+]
            }
        }
    };
}

hold_steps! {
    /// The steps of the tick start and the simulated tick.
    pub enum TickStep {
        /// What stands still reads the same as it did a tick ago.
        Snapshot: Runs ["registry.snapshot_transforms", "registry.advance_host_tick"],
        /// Changes no teleporter of a held level: a command to one waits.
        TeleporterArms: Runs ["crate::teleporter_commands::apply_pending_teleporter_mutations"],
        Respawns: Runs [
            "super::respawn::drain",
            "collision.teleporters.latches",
            "registry.set_component",
        ],
        NpcEquipment: Skipped ["super::npc_equipment::apply_requests"],
        DeferredEffects: Carried ["crate::impact_effects::tick_deferred_effects"],
        /// An enemy's counts refill once its level is let go.
        CarrierResources: Carried ["super::resource_parameters::tick_carrier_resources"],
        /// The movers stand at their spawn poses, and players collide with them
        /// there.
        Movers: Skipped [
            "kinematic_mover::run_mover_pin_pretest",
            "kinematic_mover::run_kinematic_mover_tick",
            "auto_close_timers.arm_opened_termini",
            "auto_close_timers.tick",
            "kinematic_mover::run_mover_blocking_pass",
        ],
        /// Held bodies take up their space.
        Bodies: Runs [
            "crate::weapon::pawn_gate::pawn_fire_blocked",
            "crate::body_spacing::BodySnapshot::take",
        ],
        /// No teleporter takes a body here: `Teleporters::armed`.
        Movement: Runs [
            "host_movement::step_pawns",
            "run_movement_tick",
            "crate::life_state_commands::advance_unstepped_life_state_time",
            "sync_player_mesh_origin_offsets",
        ],
        TeleportEvents: Skipped ["bindings.execute_evaluating_impacts"],
        Presence: Runs ["player_life::TriggerStageCapabilities::capture"],
        /// Clears the latch of a player who leaves, and no more.
        SeamLatches: Runs ["seams.stage.settle"],
        /// Nothing of a held level answers a press.
        PressChoice: Carried [
            "touch_system.choose",
            "a_trigger_answers_use",
            "seams.stage.answers_use",
        ],
        Triggers: Skipped [
            "trigger_context.system.run_authoritative_tick_with_capabilities",
            "trigger_context.system.counted_volumes",
            "trigger_context.bindings.execute_evaluating_impacts",
            "trigger_context.bindings.execute",
        ],
        /// The queue keeps them for the first tick of the whole level.
        SeamArrivals: Skipped ["seams.bindings.execute"],
        SeamActivations: Skipped ["seams.stage.run_tick"],
        DropSelection: Runs ["weapon_stage::apply_selections_before_drop"],
        Touch: Carried ["touch_system.run_authoritative_tick_with_capabilities"],
        /// Nothing is taken from a held level, and a command to it waits.
        ItemTakenEvents: Runs ["points.execute"],
        RemoteHits: Runs ["ingest_ready_remote_hits"],
        Projectiles: Runs ["projectile_stage::advance", "projectile_stage::finish_spawn_tick"],
        NpcTiers: Skipped [
            "perception.step",
            "tiers.choose",
            "schedule.scheduler.tiers.settle_after_ai",
        ],
        /// Attack-pool requests keep until it runs. An NPC that goes on, as one
        /// the players' tick spawned would, stands idle until then too.
        Ai: Skipped ["crate::attack_pools::apply_attack_pool_requests", "run_ai"],
        /// A `start_on_spawn` keeps on its trap until it runs.
        Traps: Skipped ["crate::traps::run_trap_stage"],
        PostMovement: Runs ["post_movement"],
        Agents: Skipped ["agent_steering::tick_with_mover_pins"],
        NpcPose: Skipped ["update_brain_animation_playback_rates", "update_npc_rate_scales"],
        PlayerPose: Runs ["update_player_animation_locomotion"],
        /// A held body's feet are put down once.
        PoseInputs: Carried ["update_presentation_pose_inputs"],
        WeaponResources: Carried ["weapon_stage::tick_weapon_resources"],
        Weapons: Runs [
            "weapon_stage::run_remote_weapon_commands",
            "weapon_stage::run_local_weapon_command_with_content",
        ],
        /// A held entity accepts none, so none is due on one.
        Statuses: Runs [
            "registry.apply_latched_statuses",
            "registry.set_status_applications_immediate",
            "super::status_stage::run_status_stage",
        ],
        Deaths: Carried ["run_death_sweep_with_progress"],
        /// Players assist players.
        Assist: Runs ["assist_state.run_host_pass"],
    }
}
