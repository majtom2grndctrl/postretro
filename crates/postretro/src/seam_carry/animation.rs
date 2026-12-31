//! The player's own body past a swap, as shadows and mirrors show it: a pawn in the
//! same model goes on with the stride it was in.
//! See: context/lib/scripting.md §10.3 (Mesh Animation)

use postretro_entities::components::mesh::{FadeSourceKind, MeshAnimation, MeshComponent};
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
use postretro_model::ModelHandle;
use postretro_model::sample_params::instance_phase;

use crate::scripting_systems::mesh_anim::MeshClipTables;

/// A pawn's animation as it was in the level left.
#[derive(Debug, Clone)]
pub(super) struct CarriedAnimation {
    pawn: EntityId,
    model: String,
    animation: MeshAnimation,
}

impl CarriedAnimation {
    pub(super) fn of(registry: &EntityRegistry, pawn: EntityId) -> Option<Self> {
        let mesh = registry.get_component::<MeshComponent>(pawn).ok()?;
        Some(Self {
            pawn,
            model: mesh.model.clone(),
            animation: mesh.animation.clone()?,
        })
    }

    /// `heir` goes on with it. The states stay its own, for each level says which
    /// clip of the model a state plays.
    pub(super) fn hand_to(
        &self,
        heir: EntityId,
        registry: &mut EntityRegistry,
        tables: &MeshClipTables,
    ) {
        let mesh = registry.get_component_value_mut(heir, ComponentKind::Mesh);
        let Ok(ComponentValue::Mesh(mesh)) = mesh else {
            return;
        };
        if mesh.model != self.model {
            return;
        }
        let left = &self.animation;
        let usable = |own: &&mut MeshAnimation| own.is_state_usable(&left.current_state);
        let Some(own) = mesh.animation.as_mut().filter(usable) else {
            return;
        };
        let mut animation = MeshAnimation {
            states: std::mem::take(&mut own.states),
            default_state: std::mem::take(&mut own.default_state),
            speed_scale: own.speed_scale,
            zero_phase_states: std::mem::take(&mut own.zero_phase_states),
            declares_glow: own.declares_glow,
            action: own.action,
            ..left.clone()
        };
        if animation.fade_source == FadeSourceKind::Snapshot {
            // The pose it fades from was kept for the pawn that is gone.
            animation.previous_state = None;
            animation.previous_entered_at = None;
            animation.previous_rebase_time = None;
            animation.fade_source = FadeSourceKind::Clip;
            animation.interrupted_outgoing = None;
        }
        // Each entity draws a loop from a point of its own.
        let duration = animation
            .states
            .get(&animation.current_state)
            .and_then(|state| state.clip_index)
            .zip(tables.get(&ModelHandle::from(self.model.as_str())))
            .and_then(|(clip, table)| table.duration(clip))
            .unwrap_or(0.0);
        let phase = |entity: EntityId| {
            let phase = instance_phase(entity.to_raw(), duration);
            animation.loop_phase(&animation.current_state, phase)
        };
        let shift = f64::from(phase(self.pawn) - phase(heir));
        let loops = |state: &str| animation.states.get(state).is_some_and(|it| it.looping);
        let current_loops = loops(&animation.current_state);
        let previous_loops = animation.previous_state.as_deref().is_some_and(loops);
        if current_loops {
            animation.rebase_elapsed += shift;
        }
        if previous_loops {
            animation.previous_rebase_elapsed += shift;
        }
        *own = animation;
    }
}

#[cfg(test)]
#[path = "animation_tests.rs"]
pub(super) mod tests;
