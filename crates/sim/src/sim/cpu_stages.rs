// The fixed tick's CPU stage set, reported per tick on `TickEvents::cpu`.
// See: context/lib/rendering_pipeline.md §12

use postretro_stage_timing::StageSet;

/// Stages inside one `simulate_tick_with_presentation_aim` call. The binary
/// sums them across a frame's ticks and places `sim_tick` under its
/// fixed-step stage. Work the binary does around the call (post-tick host
/// bookkeeping) is fixed-step time outside `sim_tick`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimStage {
    /// The whole authoritative tick.
    Tick,
    /// Kinematic mover advance and terminus events.
    Movers,
    /// Remote and local player movement.
    Movement,
    /// Trigger volumes (with their in-tick script dispatch) and touch pickups.
    Triggers,
    /// Ready remote-hit ingest and projectile flight.
    Projectiles,
    /// Enemy AI policy through the injected runner.
    Ai,
    /// Projectile traps: pending requests, repeat schedules and their shots.
    Traps,
    /// Agent steering, animation locomotion, presentation poses, auto-close
    /// timers and the mover blocking pass.
    Steering,
    /// Remote and local weapon commands and projectile launch bookkeeping.
    Weapons,
    /// Inside `Steering`: `agent_steering::tick` — path replans, separation
    /// and every agent's collide-and-slide.
    SteerAgents,
    /// Inside `Steering`: player and brain animation locomotion plus
    /// presentation pose inputs.
    SteerPose,
    /// Inside `Steering`: auto-close timers and the mover blocking pass.
    SteerMovers,
    /// Inside `Tick`: per-body environment resolution (gravity, push, fluid)
    /// for every body that resolves this tick — host movement's local and
    /// remote pawns (inside `Movement`) and agent gravity (inside
    /// `SteerAgents`). It spans two siblings, so it sits under `Tick` and
    /// overlaps them: never add it to its siblings. Absent when no body
    /// resolved.
    Environment,
    /// Inside `Weapons`: hitscan pellets' fluid-crossing queries for splash
    /// facts. Absent in a tick that fired no hitscan.
    WeaponFluidCrossings,
    /// Inside `Tick`: the tick overlap check for every body whose own movement
    /// moved it — host movement's pawns (inside `Movement`) and agents (inside
    /// `SteerAgents`). Like `Environment` it spans two siblings: never add it to
    /// them. Absent when no body moved or the check is off (`movement.md` §1).
    OverlapCheck,
    /// Player-event evaluation and in-tick fires, after the tick settles.
    /// Runs outside `Tick`, so it reports beside it.
    PlayerEvents,
    /// Defense-layer clamp and recharge at tick start, after the respawn
    /// drain. Runs outside `Tick`, so it reports beside it.
    DefenseLayers,
    /// Inside `Ai`: giving each enemy the weapons it carries and attacks with,
    /// what a crowd shares of them included. Entered once a tick, enemies or not.
    AiWeaponSetup,
    /// Inside `Ai`: target offers and due-tick selection, candidate line of
    /// sight included. Entered once per evaluated enemy.
    AiTargeting,
    /// Inside `Ai`: the combat-positioning batch and the queries it is built
    /// from. Absent on a tick with no engaged enemy.
    AiPositioning,
    /// Inside `Ai`: the selected target's debounced perception query.
    /// Entered once per enemy with a target.
    AiPerception,
    /// Inside `Ai`: clocks, guard facts (reachability included), transitions,
    /// steering intent and the attack proposal. Entered per enemy.
    AiGraph,
    /// Inside `Ai`: combat-slot write-back, attack-turn arbitration and
    /// applying every outcome to the registry.
    AiApply,
    /// Status applications from fluids, due status ticks through the damage
    /// chokepoint and their impact policies, then expiry: after `Weapons`,
    /// before the death sweep.
    Statuses,
    /// Weapon-speed evaluation at tick start, beside `DefenseLayers`. Runs
    /// outside `Tick`, so it reports beside it.
    WeaponSpeeds,
}

impl StageSet for SimStage {
    const ALL: &'static [Self] = &[
        Self::Tick,
        Self::Movers,
        Self::Movement,
        Self::Triggers,
        Self::Projectiles,
        Self::Ai,
        Self::Traps,
        Self::Steering,
        Self::Weapons,
        Self::SteerAgents,
        Self::SteerPose,
        Self::SteerMovers,
        Self::Environment,
        Self::WeaponFluidCrossings,
        Self::OverlapCheck,
        Self::PlayerEvents,
        Self::DefenseLayers,
        Self::AiWeaponSetup,
        Self::AiTargeting,
        Self::AiPositioning,
        Self::AiPerception,
        Self::AiGraph,
        Self::AiApply,
        Self::Statuses,
        Self::WeaponSpeeds,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn label(self) -> &'static str {
        match self {
            Self::Tick => "sim_tick",
            Self::Movers => "sim_movers",
            Self::Movement => "sim_movement",
            Self::Triggers => "sim_triggers",
            Self::Projectiles => "sim_projectiles",
            Self::Ai => "sim_ai",
            Self::Traps => "sim_traps",
            Self::Steering => "sim_steering",
            Self::Weapons => "sim_weapons",
            Self::SteerAgents => "sim_steer_agents",
            Self::SteerPose => "sim_steer_pose",
            Self::SteerMovers => "sim_steer_movers",
            Self::Environment => "sim_environment",
            Self::WeaponFluidCrossings => "sim_weapon_fluid_crossings",
            Self::OverlapCheck => "sim_overlap_check",
            Self::PlayerEvents => "sim_player_events",
            Self::DefenseLayers => "sim_defense_layers",
            Self::AiWeaponSetup => "sim_ai_weapon_setup",
            Self::AiTargeting => "sim_ai_targeting",
            Self::AiPositioning => "sim_ai_positioning",
            Self::AiPerception => "sim_ai_perception",
            Self::AiGraph => "sim_ai_graph",
            Self::AiApply => "sim_ai_apply",
            Self::Statuses => "sim_statuses",
            Self::WeaponSpeeds => "sim_weapon_speeds",
        }
    }

    fn parent(self) -> Option<Self> {
        match self {
            Self::Tick | Self::PlayerEvents | Self::DefenseLayers | Self::WeaponSpeeds => None,
            Self::SteerAgents | Self::SteerPose | Self::SteerMovers => Some(Self::Steering),
            Self::WeaponFluidCrossings => Some(Self::Weapons),
            Self::AiWeaponSetup
            | Self::AiTargeting
            | Self::AiPositioning
            | Self::AiPerception
            | Self::AiGraph
            | Self::AiApply => Some(Self::Ai),
            _ => Some(Self::Tick),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_stages_are_registered_with_their_labels_and_parents() {
        assert!(SimStage::ALL.contains(&SimStage::Environment));
        assert!(SimStage::ALL.contains(&SimStage::WeaponFluidCrossings));
        assert!(SimStage::ALL.contains(&SimStage::OverlapCheck));
        assert_eq!(SimStage::Environment.label(), "sim_environment");
        assert_eq!(SimStage::OverlapCheck.label(), "sim_overlap_check");
        assert_eq!(SimStage::OverlapCheck.parent(), Some(SimStage::Tick));
        assert_eq!(
            SimStage::WeaponFluidCrossings.label(),
            "sim_weapon_fluid_crossings"
        );
        // Player resolves run inside `Movement` and agent resolves inside
        // `SteerAgents`, so the one stage summing both nests under the tick.
        assert_eq!(SimStage::Environment.parent(), Some(SimStage::Tick));
        assert_eq!(
            SimStage::WeaponFluidCrossings.parent(),
            Some(SimStage::Weapons)
        );
    }

    #[test]
    fn index_matches_position_in_all() {
        for (position, &stage) in SimStage::ALL.iter().enumerate() {
            assert_eq!(stage.index(), position, "{stage:?}");
        }
    }
}
