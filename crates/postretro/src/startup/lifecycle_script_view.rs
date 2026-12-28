//! What a level's data script is shown of a level whose placements a swap has
//! already begun to spawn and draw: the entities, and the authored values, a
//! loading-screen install holds when it runs the script.
//! See: context/lib/boot_sequence.md §3 (Swap in parts)

use std::collections::HashSet;

use postretro_entities::components::light::LightComponent;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};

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
    /// Each member's light as it was placed: a frame that draws one writes it
    /// back, carried along. While the script runs, the live ones.
    placed: Vec<(EntityId, LightComponent)>,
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
        if let Ok(light) = registry.get_component::<LightComponent>(id) {
            self.placed.push((id, light.clone()));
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

    /// Swap each kept light with the one in the registry. Twice is not at all.
    fn exchange_placed(&mut self, registry: &mut EntityRegistry) {
        for (id, placed) in &mut self.placed {
            if let Ok(ComponentValue::Light(light)) =
                registry.get_component_value_mut(*id, ComponentKind::Light)
            {
                std::mem::swap(light, placed);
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
