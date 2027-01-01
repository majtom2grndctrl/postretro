// Controller installation, retention and tick boundaries.
// See: context/lib/entity_model.md §7c.

use super::fresh::FreshWeapons;
use super::*;

impl AiWeaponControllers {
    /// Reconcile all carried instances, including weapons no attack names.
    /// Quiescence stops decisions, while settled death alone retires resources.
    pub(crate) fn sync(
        &mut self,
        registry: &mut EntityRegistry,
        programs: &BrainPrograms,
        descriptors: &[postretro_entities::EntityTypeDescriptor],
        generation: u64,
    ) {
        if self.descriptor_generation != Some(generation) {
            self.descriptors.clear();
            let mut seen = HashSet::new();
            for descriptor in descriptors {
                let Some(name) = descriptor.canonical_name.as_ref() else {
                    continue;
                };
                if seen.insert(name.as_str())
                    && let Some(weapon) = descriptor.weapon.as_ref()
                {
                    self.descriptors
                        .insert(name.clone(), Arc::new(weapon.clone()));
                }
            }
            self.descriptor_generation = Some(generation);
        }
        self.actors.retain(|actor, _| {
            programs.get(*actor).is_some() && !registry.npc_death_has_settled(*actor)
        });
        self.live_order.clear();
        self.live_order.extend(
            registry
                .iter_with_kind(ComponentKind::Brain)
                .map(|(id, _)| id),
        );
        let mut fresh = FreshWeapons::default();
        for &actor in &self.live_order {
            if registry.npc_death_has_settled(actor) {
                if registry
                    .npc_equipment(actor)
                    .is_some_and(|equipment| equipment.switching())
                {
                    registry.cancel_npc_equipment_switch(actor);
                }
                continue;
            }
            let Some(program) = programs.get(actor) else {
                continue;
            };
            let (graph, generation) = program.installation();
            // A genuinely removed incoming descriptor cannot finish either
            // phase. Keep canonical names and the hand at the point of reload.
            let incoming_missing = registry
                .npc_equipment(actor)
                .and_then(|equipment| {
                    let switch = equipment.switch()?;
                    match switch.phase {
                        postretro_entities::NpcEquipmentSwitchPhase::Lowering => {
                            switch.target.as_deref()
                        }
                        postretro_entities::NpcEquipmentSwitchPhase::Raising => {
                            equipment.items().wielded_weapon.as_deref()
                        }
                    }
                })
                .is_some_and(|name| !self.descriptors.contains_key(name));
            if incoming_missing {
                registry.cancel_npc_equipment_switch(actor);
            }
            let (revision, life_revision) = match registry.npc_equipment(actor) {
                Some(equipment) => (Some(equipment.revision()), equipment.life_revision()),
                None => (None, 0),
            };
            let actor_weapons = self.actors.entry(actor).or_default();
            if actor_weapons.life_revision != life_revision {
                actor_weapons.weapons.clear();
                actor_weapons.strikes.clear();
                actor_weapons.active = None;
                actor_weapons.graph = None;
                let _ = registry.remove_component::<AmmoReserve>(actor);
            }
            if actor_weapons
                .graph
                .as_ref()
                .is_some_and(|installed| Arc::ptr_eq(installed, graph))
                && actor_weapons.descriptor_generation == Some(generation)
                && actor_weapons.equipment_revision == revision
            {
                continue;
            }
            let equipment = registry.npc_equipment(actor);
            let carried = |name: &str| {
                equipment.map_or_else(
                    || program.carries_weapon(name),
                    |equipment| equipment.carries(name),
                )
            };
            actor_weapons.weapons.retain(|canonical, weapon| {
                carried(canonical)
                    && self.descriptors.contains_key(canonical)
                    && equipment.map_or(0, |equipment| {
                        equipment.weapon_incarnation(canonical).unwrap_or(0)
                    }) == weapon.incarnation
            });
            actor_weapons.builtins.clear();
            for (canonical, descriptor) in &self.descriptors {
                if !carried(canonical) {
                    continue;
                }
                if program.is_builtin_weapon(canonical) {
                    actor_weapons.builtins.insert(canonical.clone());
                }
                let incarnation = equipment.map_or(0, |equipment| {
                    equipment.weapon_incarnation(canonical).unwrap_or(0)
                });
                match actor_weapons.weapons.get_mut(canonical) {
                    Some(weapon) if !Arc::ptr_eq(&weapon.descriptor, descriptor) => {
                        weapon.component.refresh_from_descriptor(descriptor);
                        weapon.descriptor = Arc::clone(descriptor);
                        weapon.attack_name = None;
                    }
                    Some(_) => {}
                    None => {
                        actor_weapons.weapons.insert(
                            canonical.clone(),
                            fresh.weapon(descriptor, canonical, incarnation),
                        );
                    }
                }
            }
            actor_weapons.sync_strikes(program, &mut fresh);
            actor_weapons.hand = equipment
                .and_then(|equipment| equipment.items().wielded_weapon.clone())
                .or_else(|| {
                    equipment
                        .is_none()
                        .then(|| program.implicit_hand().map(str::to_owned))
                        .flatten()
                });
            for weapon in actor_weapons.weapons.values_mut() {
                if weapon
                    .attack_name
                    .as_deref()
                    .is_some_and(|name| !program.attack_available(name))
                {
                    weapon.component.cancel_activation();
                    weapon.attack_name = None;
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
            actor_weapons.equipment_revision = revision;
            actor_weapons.life_revision = life_revision;

            let direct_resources: Vec<String> = actor_weapons
                .weapons
                .values()
                .chain(actor_weapons.strikes.values())
                .filter_map(|weapon| {
                    let ammo = weapon.descriptor.ammo.as_ref()?;
                    ammo.magazine
                        .is_none()
                        .then(|| ammo.resolved_resource_name())
                        .flatten()
                })
                .collect();
            if !direct_resources.is_empty()
                || registry.has_component_kind(actor, ComponentKind::AmmoReserve) == Ok(true)
            {
                let mut reserve = registry
                    .get_component::<AmmoReserve>(actor)
                    .cloned()
                    .unwrap_or_default();
                let vocab = registry.resources().clone();
                reserve
                    .seed_npc_direct_resources(&vocab, direct_resources.iter().map(String::as_str));
                let _ = registry.set_component(actor, reserve);
                postretro_entities::components::ammo_reserve::settle_resources_now(
                    registry,
                    actor,
                    |_| {},
                );
            }
        }
    }

    /// Every fixed tick, independent of decide tier, down and held state.
    pub(crate) fn begin_tick(
        &mut self,
        registry: &mut EntityRegistry,
        dt_ms: f32,
        mut quiescent: impl FnMut(&EntityRegistry, EntityId) -> bool,
    ) {
        self.tick = self.tick.wrapping_add(1);
        self.tick_ms = dt_ms.max(0.0);
        for index in 0..self.live_order.len() {
            let id = self.live_order[index];
            if !self.actors.contains_key(&id) {
                continue;
            }
            self.replay_operations(registry, id);
            let actor = self.actors.get_mut(&id).unwrap();
            for (name, weapon) in &mut actor.weapons {
                advance_authoritative_weapon_resource(&mut weapon.component, dt_ms);
                if actor.hand.as_ref() == Some(name) || actor.builtins.contains(name) {
                    weapon.component.cooldown_remaining_ms =
                        (weapon.component.cooldown_remaining_ms - dt_ms.max(0.0)).max(0.0);
                }
            }
            if registry.is_inventory_owned(id) || quiescent(registry, id) {
                registry.clear_npc_wield_source(id);
                actor.cut_swings();
            }
            self.advance_switch(registry, id, dt_ms, false);
        }
    }

    /// Cancel one actor's burst and swings in flight, keeping its installed
    /// weapons, paid resources and owed recovery.
    pub(crate) fn cancel_actor(&mut self, actor: EntityId) {
        if let Some(actor_weapons) = self.actors.get_mut(&actor) {
            actor_weapons.cancel_all();
        }
    }

    /// Cancel one actor's burst alone. Attack-turn arbitration ends it here when
    /// its turn ends, its enemy holds none for it, or its attack no longer
    /// resolves in the current graph, so no shot of it lands without a turn.
    pub(crate) fn cancel_burst(&mut self, actor: EntityId) {
        if let Some(actor_weapons) = self.actors.get_mut(&actor) {
            actor_weapons.cancel_burst();
        }
    }

    /// The attack whose burst this actor has in flight, if any.
    pub(crate) fn executing_attack(&self, actor: EntityId) -> Option<&str> {
        let actor_weapons = self.actors.get(&actor)?;
        let weapon = actor_weapons.weapons.get(actor_weapons.active.as_ref()?)?;
        weapon
            .component
            .state
            .activation_cursor()
            .and(weapon.attack_name.as_deref())
    }

    /// The weapon whose burst this actor has in flight, if any.
    pub(crate) fn active_weapon(&self, actor: EntityId) -> Option<&str> {
        self.actors.get(&actor)?.active.as_deref()
    }

    pub(crate) fn cancel_activations(&mut self) {
        for actor in self.actors.values_mut() {
            actor.cancel_all();
        }
    }
}
