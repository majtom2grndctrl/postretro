// Controller installation, retention and tick boundaries.
// See: context/lib/entity_model.md §7c.

use super::*;

impl AiWeaponControllers {
    /// Install/refresh only at the same lifecycle boundary as bound brain data.
    /// A valid replacement preserves live resources and owed recovery while
    /// cancelling old execution; missing/dead actors release all private data.
    pub(crate) fn sync(
        &mut self,
        registry: &EntityRegistry,
        programs: &BrainPrograms,
        mut is_quiescent: impl FnMut(EntityId) -> bool,
    ) {
        self.actors
            .retain(|actor, _| programs.get(*actor).is_some() && !is_quiescent(*actor));
        for (actor, value) in registry.iter_with_kind(ComponentKind::Brain) {
            let ComponentValue::Brain(brain) = value else {
                continue;
            };
            if is_quiescent(actor) {
                continue;
            }
            let Some(program) = programs.get(actor) else {
                continue;
            };
            let actor_weapons = self.actors.entry(actor).or_default();
            let (graph, generation) = program.installation();
            if actor_weapons
                .graph
                .as_ref()
                .is_some_and(|installed| Arc::ptr_eq(installed, graph))
                && actor_weapons.descriptor_generation == Some(generation)
            {
                continue;
            }
            actor_weapons.weapons.retain(|canonical, _| {
                brain.graph.attacks.keys().any(|attack| {
                    program
                        .resolved_projectile_attack(attack)
                        .is_some_and(|resolved| resolved.canonical_weapon_name() == canonical)
                })
            });
            for attack in brain.graph.attacks.keys() {
                let Some(resolved) = program.resolved_projectile_attack(attack) else {
                    continue;
                };
                let canonical = resolved.canonical_weapon_name();
                let descriptor = resolved.descriptor();
                match actor_weapons.weapons.get_mut(canonical) {
                    Some(weapon) if !Arc::ptr_eq(&weapon.descriptor, descriptor) => {
                        weapon.component.refresh_from_descriptor(descriptor);
                        weapon.descriptor = Arc::clone(descriptor);
                        weapon.attack_name = None;
                    }
                    Some(_) => {}
                    None => {
                        actor_weapons.weapons.insert(
                            canonical.to_string(),
                            AiWeapon {
                                descriptor: Arc::clone(descriptor),
                                component: WeaponComponent::from_descriptor_with_canonical(
                                    descriptor,
                                    Some(canonical),
                                ),
                                attack_name: None,
                                clip_moment: false,
                                first_shot_due: false,
                            },
                        );
                    }
                }
            }
            if actor_weapons.active.as_ref().is_some_and(|canonical| {
                actor_weapons
                    .weapons
                    .get(canonical)
                    .is_none_or(|weapon| weapon.component.state.activation_cursor().is_none())
            }) {
                actor_weapons.active = None;
            }
            actor_weapons.graph = Some(Arc::clone(graph));
            actor_weapons.descriptor_generation = Some(generation);
        }
    }

    /// Private components are absent from the registry's resource sweep.
    /// Advance them through the same passive helper exactly once per AI tick.
    pub(crate) fn begin_tick(&mut self, dt_ms: f32) {
        self.tick = self.tick.wrapping_add(1);
        for actor in self.actors.values_mut() {
            for weapon in actor.weapons.values_mut() {
                advance_authoritative_weapon_resource(&mut weapon.component, dt_ms);
            }
        }
    }

    pub(crate) fn remove_actor(&mut self, actor: EntityId) {
        self.actors.remove(&actor);
    }

    /// Cancel one actor's execution in flight, keeping its installed weapons,
    /// paid resources and owed recovery. Attack-turn arbitration ends a burst
    /// here when its turn ends, its enemy holds none for it, or its attack no
    /// longer resolves in the current graph, so no shot of it lands without a
    /// turn.
    pub(crate) fn cancel_actor(&mut self, actor: EntityId) {
        let Some(actor_weapons) = self.actors.get_mut(&actor) else {
            return;
        };
        actor_weapons.cancel_all();
    }

    /// The attack whose execution this actor has in flight, if any.
    pub(crate) fn executing_attack(&self, actor: EntityId) -> Option<&str> {
        let actor_weapons = self.actors.get(&actor)?;
        let weapon = actor_weapons.weapons.get(actor_weapons.active.as_ref()?)?;
        weapon
            .component
            .state
            .activation_cursor()
            .and(weapon.attack_name.as_deref())
    }

    /// The weapon whose execution this actor has in flight, if any.
    pub(crate) fn active_weapon(&self, actor: EntityId) -> Option<&str> {
        self.actors.get(&actor)?.active.as_deref()
    }

    pub(crate) fn cancel_activations(&mut self) {
        for actor in self.actors.values_mut() {
            actor.cancel_all();
        }
    }
}
