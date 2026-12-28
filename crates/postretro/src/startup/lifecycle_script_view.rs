//! What a level's data script is shown of a level whose placements a swap has
//! already begun to spawn and draw: the entities, and the authored values, a
//! loading-screen install holds when it runs the script.
//! See: context/lib/boot_sequence.md §3 (Swap in parts)

use std::collections::HashSet;

use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::components::light::LightComponent;
use postretro_entities::{Component, ComponentKind, ComponentValue, EntityId, EntityRegistry};

use super::lifecycle_world_cpu::WorldInstallState;
use super::*;

/// The level's entities as its data script may meet them. Everything else alive
/// then is a placement whose stage comes after the script, or a carried
/// player's.
#[derive(Default)]
pub(super) struct ScriptView {
    /// What was alive before the level spawned anything.
    carried: HashSet<EntityId>,
    members: HashSet<EntityId>,
    /// Each member's light and emitter as they were placed: a frame that draws
    /// one writes it back, its burst fired or its light carried along. While the
    /// script runs, the live ones.
    placed: Vec<(EntityId, ComponentValue)>,
}

impl ScriptView {
    /// Admit every entity the level's own sections spawned, once they all have
    /// and before any placement.
    pub(super) fn admit_sections(&mut self, registry: &EntityRegistry) {
        for id in live(registry) {
            if !self.carried.contains(&id) {
                self.admit(registry, id);
            }
        }
    }

    /// Admit an entity as it is now, before a frame draws it.
    pub(super) fn admit(&mut self, registry: &EntityRegistry, id: EntityId) {
        self.members.insert(id);
        self.keep_placed::<LightComponent>(registry, id);
        self.keep_placed::<BillboardEmitterComponent>(registry, id);
    }

    fn keep_placed<T: Component + Clone>(&mut self, registry: &EntityRegistry, id: EntityId) {
        if let Ok(component) = registry.get_component::<T>(id) {
            self.placed.push((id, component.clone().into_value()));
        }
    }

    pub(super) fn holds(&self, id: EntityId) -> bool {
        self.members.contains(&id)
    }

    /// Run `script` over the members alone, as they were placed.
    pub(super) fn show<T>(
        &mut self,
        registry: &std::cell::RefCell<EntityRegistry>,
        script: impl FnOnce() -> T,
    ) -> T {
        {
            let mut registry = registry.borrow_mut();
            let hidden = live(&registry).filter(|id| !self.holds(*id)).collect();
            registry.hide_from_scripts(hidden);
            self.exchange_placed(&mut registry);
        }
        let answer = script();
        let mut registry = registry.borrow_mut();
        self.exchange_placed(&mut registry);
        registry.hide_from_scripts(HashSet::new());
        answer
    }

    /// Swap each kept component with the one in the registry. Twice is not at
    /// all.
    fn exchange_placed(&mut self, registry: &mut EntityRegistry) {
        for (id, placed) in &mut self.placed {
            if let Ok(value) = registry.get_component_value_mut(*id, placed.kind()) {
                std::mem::swap(value, placed);
            }
        }
    }
}

fn live(registry: &EntityRegistry) -> impl Iterator<Item = EntityId> {
    registry
        .iter_with_kind(ComponentKind::Transform)
        .map(|(id, _)| id)
}

impl App {
    /// Right before the level spawns its first entity: on a swap, what is alive
    /// is a carried player's.
    pub(super) fn note_what_a_swap_carried(&self, state: &mut WorldInstallState) {
        if let (Some(view), Some(session)) = (state.script_view.as_mut(), self.session.as_ref()) {
            view.carried = live(&session.scripting.script_ctx.registry.borrow()).collect();
        }
    }
}
