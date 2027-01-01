// Compatibility entry points for reaction primitive registration.
// Handler implementations now live with the subsystems they mutate.

pub use postretro_scripting_core::reaction_registry::ReactionPrimitiveRegistry;

pub fn register_emitter_reaction_primitives(registry: &mut ReactionPrimitiveRegistry) {
    crate::fx::emitter_reactions::register_emitter_reaction_primitives(registry);
    crate::scripting::reactions::animation::register_mesh_reaction_primitives(registry);
    crate::health::reactions::register_health_reaction_primitives(registry);
}

pub fn register_npc_state_reaction_primitives(registry: &mut ReactionPrimitiveRegistry) {
    crate::scripting::reactions::npc_state::register_npc_state_reaction_primitives(registry);
    crate::scripting::reactions::npc_equipment::register_npc_equipment_reactions(registry);
}

pub fn register_grant_reactions(registry: &mut ReactionPrimitiveRegistry) {
    crate::grant::register_grant_reactions(registry);
}

pub use crate::fx::fog_reactions::{
    register_fog_reaction_primitives, register_sequenced_fog_primitives,
};

pub use crate::fx::emissive_reactions::{
    EMISSIVE_PRIMITIVES, register_emissive_reaction_primitives,
    register_sequenced_emissive_primitives,
};

pub use crate::attack_pools::commands::register_sequenced_attack_pool_primitives;
pub use crate::mover_commands::register_sequenced_mover_primitives;
pub use crate::spawner::register_sequenced_spawner_primitives;
pub use crate::traps::commands::register_sequenced_trap_primitives;
pub use crate::trigger_system::register_sequenced_trigger_primitives;

pub fn register_spawner_reaction_primitives(
    registry: &mut ReactionPrimitiveRegistry,
    context: crate::spawner::SpawnContext,
) {
    crate::spawner::register_spawner_reaction_primitives(registry, context);
}

pub fn register_mover_reaction_primitives(
    registry: &mut ReactionPrimitiveRegistry,
    diagnostics: crate::mover_commands::MoverCommandDiagnostics,
    auto_close_timers: crate::kinematic_mover::MoverAutoCloseTimers,
) {
    crate::mover_commands::register_mover_reaction_primitives(
        registry,
        diagnostics,
        auto_close_timers,
    );
}

pub fn register_trigger_reaction_primitives(
    registry: &mut ReactionPrimitiveRegistry,
    diagnostics: crate::mover_commands::MoverCommandDiagnostics,
) {
    crate::trigger_system::register_trigger_reaction_primitives(registry, diagnostics);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_emitter_registrar_keeps_non_fog_reaction_surface() {
        let mut r = ReactionPrimitiveRegistry::new();
        register_emitter_reaction_primitives(&mut r);
        assert!(r.contains("setEmitterRate"));
        assert!(!r.contains("setSpinRate"));
        assert!(r.contains("setAnimationState"));
        assert!(r.contains("applyDamage"));
        assert!(!r.contains("setLightAnimation"));
    }

    #[test]
    fn mover_registrar_exposes_closed_command_vocabulary() {
        let mut r = ReactionPrimitiveRegistry::new();
        register_mover_reaction_primitives(&mut r, Default::default(), Default::default());
        for name in [
            "moverStart",
            "moverStop",
            "moverReverse",
            "moverGoToPathNode",
            "moverSetSpinRate",
            "moverSetBlockPolicy",
        ] {
            assert!(r.contains(name), "missing {name}");
        }
    }

    #[test]
    fn trigger_registrar_exposes_arm_and_disarm() {
        let mut r = ReactionPrimitiveRegistry::new();
        register_trigger_reaction_primitives(&mut r, Default::default());
        assert!(r.contains("armTrigger"));
        assert!(r.contains("disarmTrigger"));
    }

    #[test]
    fn npc_state_registrar_exposes_update_npc_state_and_equipment_steps() {
        let mut r = ReactionPrimitiveRegistry::new();
        register_npc_state_reaction_primitives(&mut r);
        assert!(r.contains("updateNpcState"));
        assert!(r.contains("equipNpc"));
        assert!(r.contains("wieldNpc"));
    }

    #[test]
    fn grant_registrar_exposes_additive_resource_primitives() {
        let mut r = ReactionPrimitiveRegistry::new();
        register_grant_reactions(&mut r);
        assert!(r.contains("grantHealth"));
        assert!(r.contains("grantResource"));
        assert!(r.contains("takeResource"));
        assert!(!r.contains("grantAmmo"));
    }
}
