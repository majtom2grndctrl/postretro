// Weapon activation consumer and resolution seam.
// See: context/lib/entity_model.md §4, §5 · context/lib/networking.md
use super::*;
use crate::collision::MovingBody;
use postretro_entities::components::weapon_speed::{NEUTRAL_WEAPON_SPEED, switch_speed};

#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::too_many_arguments)]
pub(in crate::sim) fn run_local_weapon_command(
    registry: &Rc<RefCell<EntityRegistry>>,
    pawn: Option<EntityId>,
    mod_block_during_reload: bool,
    select_slot: Option<usize>,
    command: &WeaponFireCommand,
    reload_pressed: bool,
    collision_world: &CollisionWorld,
    hit_zone_store: &HitZoneStore,
    anim_time: f64,
    tick_dt: f32,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
) -> LocalWeaponCommandResult {
    run_local_weapon_command_with_content(
        registry,
        pawn,
        mod_block_during_reload,
        &[],
        None,
        select_slot,
        command,
        reload_pressed,
        // The headless wrapper has no movers; shots see the static world alone.
        &CombinedCollisionWorld::static_only(collision_world, MovingBody::Nobody),
        EnvironmentView::level_only(0.0),
        hit_zone_store,
        // The headless wrapper reads only the engine's default rows, no authored factions.
        LiveFriendlyFire::engine_defaults(),
        anim_time,
        tick_dt,
        on_impact,
        Some(Default::default()),
        None,
        false,
    )
}

/// Local authoritative command with the descriptor context required to resolve
/// steady placement for a projectile muzzle, and the environment its hitscan
/// pellets cross for fluid splashes. The wrapper above keeps headless test
/// fixtures on their explicit no-content path, with no volumes.
/// `attack_mode_selector` is `None` when the drop pre-pass already ran this
/// tick's selection over `activation`.
#[allow(clippy::too_many_arguments)]
pub(in crate::sim) fn run_local_weapon_command_with_content(
    registry: &Rc<RefCell<EntityRegistry>>,
    pawn: Option<EntityId>,
    mod_block_during_reload: bool,
    descriptors: &[EntityTypeDescriptor],
    default_weapon_placement: Option<&WeaponPlacementDescriptor>,
    select_slot: Option<usize>,
    command: &WeaponFireCommand,
    reload_pressed: bool,
    collision_world: &CombinedCollisionWorld<'_>,
    environment: EnvironmentView<'_>,
    hit_zone_store: &HitZoneStore,
    friendly_fire: LiveFriendlyFire<'_>,
    anim_time: f64,
    tick_dt: f32,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
    attack_mode_selector: Option<weapon::mode_selection::AttackModeSelectorInput>,
    activation: Option<weapon::execution::ActivationCommand>,
    fire_blocked: bool,
) -> LocalWeaponCommandResult {
    run_local_weapon_command_inner(
        registry,
        pawn,
        mod_block_during_reload,
        descriptors,
        default_weapon_placement,
        select_slot,
        command,
        reload_pressed,
        collision_world,
        environment,
        hit_zone_store,
        friendly_fire,
        anim_time,
        tick_dt,
        on_impact,
        attack_mode_selector,
        activation,
        CommandPass::Authoritative,
        fire_blocked,
    )
}

/// Who runs the local command, and where a switch it begins finds its speed.
#[derive(Clone, Copy)]
enum CommandPass {
    /// The host or single player: the pawn's own speed.
    Authoritative,
    /// A connected client's equip pass. A client's pawn carries no speed
    /// component, so the speed is handed in.
    ClientEquip { switch_speed: f32 },
}

impl CommandPass {
    fn switch_speed(self, registry: &EntityRegistry, pawn: Option<EntityId>) -> f32 {
        match self {
            Self::Authoritative => {
                pawn.map_or(NEUTRAL_WEAPON_SPEED, |pawn| switch_speed(registry, pawn))
            }
            Self::ClientEquip { switch_speed } => switch_speed,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::sim) fn run_client_weapon_equip(
    registry: &Rc<RefCell<EntityRegistry>>,
    pawn: Option<EntityId>,
    mod_block_during_reload: bool,
    select_slot: Option<usize>,
    command: &WeaponFireCommand,
    collision_world: &CollisionWorld,
    hit_zone_store: &HitZoneStore,
    anim_time: f64,
    tick_dt: f32,
    switch_speed: f32,
) -> LocalWeaponCommandResult {
    run_local_weapon_command_inner(
        registry,
        pawn,
        mod_block_during_reload,
        &[],
        None,
        select_slot,
        command,
        false,
        // Equip never fires, so no shot reads the movers.
        &CombinedCollisionWorld::static_only(collision_world, MovingBody::Nobody),
        // Equip never fires, so no pellet crosses a volume.
        EnvironmentView::level_only(0.0),
        hit_zone_store,
        // Nor lands a hit.
        LiveFriendlyFire::engine_defaults(),
        anim_time,
        tick_dt,
        &mut |_| {},
        None,
        None,
        CommandPass::ClientEquip { switch_speed },
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_local_weapon_command_inner(
    registry: &Rc<RefCell<EntityRegistry>>,
    pawn: Option<EntityId>,
    mod_block_during_reload: bool,
    descriptors: &[EntityTypeDescriptor],
    default_weapon_placement: Option<&WeaponPlacementDescriptor>,
    select_slot: Option<usize>,
    command: &WeaponFireCommand,
    reload_pressed: bool,
    collision_world: &CombinedCollisionWorld<'_>,
    environment: EnvironmentView<'_>,
    hit_zone_store: &HitZoneStore,
    friendly_fire: LiveFriendlyFire<'_>,
    anim_time: f64,
    tick_dt: f32,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
    attack_mode_selector: Option<weapon::mode_selection::AttackModeSelectorInput>,
    mut activation: Option<weapon::execution::ActivationCommand>,
    pass: CommandPass,
    // The shooter's pawn-state fire gate, captured at tick start, before this
    // tick's movement ran (`pawn_gate::pawn_fire_blocked`).
    fire_blocked: bool,
) -> LocalWeaponCommandResult {
    let equip_only = matches!(pass, CommandPass::ClientEquip { .. });
    let mut registry = registry.borrow_mut();
    let mut inventory = pawn.and_then(|pawn| {
        normalize_inventory_liveness(&mut registry, pawn).map(|(inventory, _)| inventory)
    });
    let weapon_id = inventory.as_ref().and_then(Inventory::active_wieldable);
    let Some(weapon_id) = weapon_id else {
        return LocalWeaponCommandResult::default();
    };
    let Ok(mut weapon_component) = registry
        .get_component::<WeaponComponent>(weapon_id)
        .cloned()
    else {
        return LocalWeaponCommandResult::default();
    };
    let pawn_alive = pawn.is_some_and(|pawn| weapon::pawn_gate::pawn_can_fire(&registry, pawn));
    // Death and a fire-blocking vault both stop an execution in progress and
    // refuse new starts; a vault holds a fresh press for its exit. A charge
    // whose action opts out of vault interruption keeps charging, its release
    // held for the exit.
    if !pawn_alive
        || (fire_blocked && !weapon::pawn_gate::vault_spares_activation(&weapon_component))
    {
        weapon_component.cancel_activation();
    }
    // A selection applies on its press to the weapon this tick's fire input
    // reaches, before the vault's press hold and the start decision; a vault
    // never stops it, a life state refusing `Fire` does.
    let selected_mode = activation.as_mut().zip(attack_mode_selector).and_then(
        |(activation, attack_mode_selector)| {
            let may_select = pawn.is_some_and(|pawn| {
                crate::sim::player_life::permits(
                    &registry,
                    pawn,
                    postretro_foundation::Capability::Fire,
                )
            });
            weapon::mode_selection::apply_attack_mode_selection(
                &mut weapon_component,
                activation,
                attack_mode_selector,
                may_select,
                tick_dt,
            )
        },
    );
    if let Some(activation) = activation.as_mut() {
        weapon::pawn_gate::hold_presses_over_gate(
            &mut weapon_component,
            &mut activation.primary,
            &mut activation.secondary,
            fire_blocked,
        );
        weapon::pawn_gate::hold_release_over_gate(
            &mut weapon_component,
            &mut activation.input,
            activation.primary,
            activation.secondary,
            fire_blocked,
            activation.tick,
        );
    }
    let mut checked_command = *command;
    checked_command.can_fire &= pawn_alive && !fire_blocked;
    let command = &checked_command;
    let active_slot = inventory
        .as_ref()
        .map_or(0, |inventory| inventory.active_slot);
    let authored_placement = registry
        .get_component::<DescriptorProvenance>(weapon_id)
        .ok()
        .and_then(|provenance| {
            descriptors.iter().find(|descriptor| {
                descriptor.canonical_name.as_deref() == Some(provenance.canonical_name.as_str())
            })
        })
        .and_then(|descriptor| descriptor.weapon.as_ref())
        .and_then(|weapon| weapon.placement.as_ref());
    // Resolve from the pre-switch active weapon captured above. A same-tick
    // switch may repoint inventory later, but it cannot change this shot.
    let placement = postretro_foundation::resolve_weapon_placement(
        default_weapon_placement,
        None,
        authored_placement,
        None,
    );
    let pellet_salt_name =
        (!equip_only).then(|| weapon::pellet_salt_name(&registry, weapon_id, &weapon_component));
    // The descriptor override stays unresolved in the component. Only this
    // App-fed local input gate resolves it against the mod-global policy.
    let block_during_reload = weapon_component
        .block_during_reload
        .unwrap_or(mod_block_during_reload);
    let may_switch = pawn.is_none_or(|pawn| {
        crate::sim::player_life::permits(
            &registry,
            pawn,
            postretro_foundation::Capability::SwitchWeapon,
        )
    }) && !(block_during_reload && weapon_component.state.is_reload_activity());
    let switch_request = inventory
        .as_ref()
        .filter(|_| may_switch)
        .and_then(|inventory| {
            crate::sim::wieldable_switch_request(
                inventory.active_slot,
                inventory.switch_target,
                select_slot
                    .filter(|&slot| inventory.wieldables.get(slot).copied().flatten().is_some()),
            )
        });
    // Every duration of this switch latches here. The lower, the declaration
    // and the repoint all take it from the latch, never from a weapon again.
    let accepted_switch = switch_request
        .zip(inventory.as_mut())
        .map(|(request, inventory)| {
            let incoming = inventory.wieldables[request.target]
                .and_then(|incoming| registry.get_component::<WeaponComponent>(incoming).ok());
            let mut durations = crate::sim::EquipDurations::at_speed(
                Some(&weapon_component),
                incoming,
                pass.switch_speed(&registry, pawn),
            );
            if weapon_component.state == WieldableState::Lowering {
                // A re-target keeps the running lower. Its total is read before
                // the machine runs: an expiry this tick zeroes it.
                durations.lower_ms = weapon_component.state_total_ms;
            }
            // Each accepted declaration supersedes the rollback origin retained
            // for the prior one. Correlated refusals ignore the older declaration.
            inventory.begin_switch(request.target, durations.raise_ms);
            crate::sim::AcceptedSwitch {
                origin: request.origin,
                target: request.target,
                durations,
            }
        });
    let begin_lower = accepted_switch.is_some();
    // An atomic reload already due this tick resolves before the accepted switch
    // owns the state machine. This preserves its credit and terminal delivery;
    // non-expired reloads still take the normal preempt-to-lower path below.
    let complete_reload_before_lower =
        begin_lower && crate::sim::wieldable_reload_due(&weapon_component, tick_dt);
    if let Some(switch) = accepted_switch
        && !complete_reload_before_lower
    {
        crate::sim::begin_wieldable_lower(&mut weapon_component, switch.durations.lower_ms);
    }
    let mut machine = if equip_only {
        super::super::machine::tick_weapon_equip_only(
            &mut registry,
            pawn,
            weapon_id,
            &mut weapon_component,
            tick_dt,
        )
    } else if let Some(activation) = activation {
        tick_weapon_machine_activation(
            &mut registry,
            pawn,
            weapon_id,
            &mut weapon_component,
            reload_pressed,
            command,
            begin_lower,
            tick_dt,
            activation,
            false,
        )
    } else {
        tick_weapon_machine(
            &mut registry,
            pawn,
            weapon_id,
            &mut weapon_component,
            reload_pressed,
            command,
            begin_lower,
            tick_dt,
        )
    };
    // Credit belongs to the weapon that passed the firing state machine, even
    // when this same tick completes a lower or an impact policy repoints the
    // inventory before later pellets land.
    let fire_snapshot = (
        weapon_id,
        weapon_component.effective().credit_source.to_string(),
    );
    if let Some(switch) = accepted_switch
        && complete_reload_before_lower
    {
        let lower_ms = switch.durations.lower_ms;
        crate::sim::begin_wieldable_lower(&mut weapon_component, lower_ms);
        // The outgoing instance has not been ticked as Lowering yet. A zero
        // lower therefore resolves exactly once here, without a second machine
        // pass that would advance cooldown or fire input a second time.
        machine.lowered = lower_ms == 0;
    }
    let mut events = if let Some(attempt) = machine.activation.shot.clone() {
        let shot = weapon::freeze_weapon_shot(&weapon_component, attempt);
        weapon::resolve_activation_shot(
            &registry,
            pawn,
            &mut weapon_component,
            pellet_salt_name.as_deref().unwrap_or("weapon.unknown"),
            active_slot,
            command,
            &placement,
            collision_world,
            environment,
            hit_zone_store,
            friendly_fire,
            anim_time,
            shot,
        )
    } else {
        weapon::tick_resolved_component(
            &registry,
            pawn,
            &mut weapon_component,
            pellet_salt_name.as_deref().unwrap_or("weapon.unknown"),
            active_slot,
            command,
            &placement,
            collision_world,
            environment,
            hit_zone_store,
            friendly_fire,
            anim_time,
            machine.authorization,
        )
    };
    events.overheat = machine.overheat;
    #[cfg(test)]
    // Determinism tests compare the cast set, including pellets a policy makes
    // inapplicable. Capture it before the first policy runs.
    let weapon_impact_points = events.impacts.iter().map(|impact| impact.point).collect();
    let mut repointed_pawn = None;
    if machine.lowered {
        if let (Some(pawn), Some(inventory)) = (pawn, inventory.as_mut())
            && let Some(target_slot) = inventory.switch_target
            && let Some(incoming_id) = inventory.wieldables[target_slot]
            && let Ok(mut incoming) = registry
                .get_component::<WeaponComponent>(incoming_id)
                .cloned()
        {
            finish_lowering(&mut weapon_component);
            incoming.reload_press_consumed = reload_pressed;
            // A held input a selection consumed stays inert on the incoming
            // weapon until released.
            incoming.primary_held_past_selection =
                std::mem::take(&mut weapon_component.primary_held_past_selection);
            incoming.secondary_held_past_selection =
                std::mem::take(&mut weapon_component.secondary_held_past_selection);
            let raise_ms = inventory.end_switch().unwrap_or_default();
            crate::sim::begin_wieldable_raise(&mut incoming, raise_ms);
            inventory.active_slot = target_slot;
            let _ = registry.set_component(incoming_id, incoming);
            let _ = registry.set_component(pawn, inventory.clone());
            repointed_pawn = Some(pawn);
        }
    } else if begin_lower && let (Some(pawn), Some(inventory)) = (pawn, inventory) {
        let _ = registry.set_component(pawn, inventory);
    }
    let _ = registry.set_component(weapon_id, weapon_component);
    // Fire, dry fire and spawn sound from the firing pawn (the weapon itself
    // when no pawn holds it); impacts carry their contacts instead.
    let shooter = entity_emitter(&registry, pawn.unwrap_or(weapon_id));
    let weapon_name = descriptor_name(&registry, weapon_id);
    // The owner's selection cue, at the press, before this tick's fire.
    let mut weapon_events: Vec<WeaponEmission> = selected_mode
        .map(|_| weapon::mode_select_emission(&shooter, weapon_name.clone()))
        .into_iter()
        .collect();
    let reload_emissions = machine
        .deliveries
        .iter()
        .map(|delivery| reload_emission(&registry, delivery))
        .collect();
    let mut projectile_spawns = Vec::new();
    if let Some(pawn) = pawn {
        let mut activation = None;
        for launch in std::mem::take(&mut events.projectile_launches) {
            let source = ProjectileSource {
                weapon: weapon_name.clone(),
                activation,
                attackerless: false,
            };
            if let Some(projectile_id) =
                spawn_projectile(&mut registry, pawn, weapon_id, launch, None, source)
            {
                activation.get_or_insert(projectile_id);
                events
                    .spawned
                    .push(weapon::ActivationOutcome::Spawned(projectile_id));
                projectile_spawns.push(projectile_id);
            }
        }
    }
    let shot_id = events
        .resolved_shot
        .as_ref()
        .map(|shot| shot.activation.shot_id);
    let damage_type = events.resolved_shot.as_ref().and_then(|shot| {
        let index = registry.damage_type_index(shot.damage_type.as_deref());
        registry.dealt_damage_type_name(index)
    });
    // Every contact presents and is named before any damage or policy runs:
    // either may remove a body a later pellet struck.
    let mut contacts = events.impact_contacts();
    let shot_origin = events.activate.as_ref().map(|activate| activate.origin);
    freeze_contacts(&mut registry, &mut contacts, shot_origin);
    weapon::spawn_impact_effects_for_contacts(
        &mut registry,
        &contacts,
        &weapon::BurstSource {
            weapon: weapon_name.as_deref(),
            damage_type: damage_type.as_ref(),
            world: Some(collision_world),
            ..Default::default()
        },
    );
    let mut shot_damaged_pawns = Vec::new();
    for impact in &events.impacts {
        if let Some(target) = impact.target {
            // Match the host's per-record target check. A policy run for an
            // earlier pellet may have removed the shooter or committed the
            // target to removal; the cast keeps its FX but does no later damage
            // or policy work.
            if !pawn.is_some_and(|pawn| registry.exists(pawn)) {
                continue;
            }
            if !crate::scripting_systems::health::shot_damage_eligible(&registry, target, false) {
                continue;
            }
        }
        if let weapon::ActivationOutcome::Hit(payload) = impact.outcome
            && apply_authorized_weapon_impact_damage(
                &mut registry,
                friendly_fire,
                fire_snapshot.0,
                pawn,
                impact,
                fire_snapshot.1.clone(),
                payload.amount,
            )
            && let (Some(shot), Some(target)) = (shot_id, impact.target)
            && crate::sim::player_life::is_player_pawn(&registry, target)
        {
            shot_damaged_pawns.push(crate::sim::ShotDamagedPawn { shot, pawn: target });
        }
        on_impact(&mut registry);
    }
    LocalWeaponCommandResult {
        shot_weapon: events.activate.as_ref().map(|_| weapon_id),
        reload_deliveries: machine.deliveries,
        reload_emissions,
        weapon_events: {
            weapon_events.extend(events.emissions(&shooter, weapon_name, damage_type, contacts));
            weapon_events
        },
        fluid_splashes: events.fluid_splashes,
        repointed_pawn,
        accepted_switch,
        projectile_spawns,
        shot_damaged_pawns,
        #[cfg(test)]
        weapon_impact_points,
    }
}
