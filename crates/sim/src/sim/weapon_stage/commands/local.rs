// Weapon activation consumer and resolution seam.
// See: context/lib/entity_model.md §4, §5 · context/lib/networking.md
use super::quick::run_local_quick_melee;
use super::shot::{ShotScene, ShotWeapon, resolve_weapon_tick};
use super::*;
use crate::collision::MovingBody;
use crate::weapon::quick_melee::{HandTick, QuickMeleeTick};
use postretro_entities::components::weapon_speed::{
    NEUTRAL_WEAPON_SPEED, attack_speed, switch_speed,
};
use postretro_foundation::{ActivatedWeapon, attack_speed_thousandths};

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
    let pawn_alive = pawn.is_some_and(|pawn| weapon::pawn_gate::pawn_can_fire(&registry, pawn));
    let mut result = LocalWeaponCommandResult::default();
    let mut quick_tick = QuickMeleeTick {
        alive: pawn_alive,
        vaulting: fire_blocked,
        aimed: command.can_fire,
        block_during_reload: mod_block_during_reload,
        hand_timer_ends: false,
        hand_lowers: false,
    };
    if let Some(activation) = activation.as_mut()
        && let Some(pawn) = pawn
    {
        activation.input.strike.speed_thousandths =
            attack_speed_thousandths(attack_speed(&registry, pawn));
    }
    let quick_activation = activation.map(|command| command.for_weapon(ActivatedWeapon::Quick));
    activation = activation.map(|command| command.for_weapon(ActivatedWeapon::InHand));
    let mut checked_command = *command;
    checked_command.can_fire &= pawn_alive && !fire_blocked;
    let scene = ShotScene {
        command: &checked_command,
        collision_world,
        environment,
        hit_zone_store,
        friendly_fire,
        anim_time,
    };
    let active = inventory
        .as_ref()
        .and_then(Inventory::active_wieldable)
        .and_then(|id| {
            let component = registry.get_component::<WeaponComponent>(id).ok()?;
            Some((id, component.clone()))
        });
    let Some((weapon_id, mut weapon_component)) = active else {
        if let Some(command) = quick_activation
            && let Some((_, Some(mut quick))) = run_local_quick_melee(
                &mut registry,
                pawn,
                inventory.as_ref(),
                None,
                command,
                quick_tick,
                tick_dt,
                scene,
            )
        {
            quick.present(&mut registry, collision_world);
            quick.land(&mut registry, pawn, friendly_fire, on_impact, &mut result);
        }
        if let Some(pawn) = pawn.filter(|_| !equip_only) {
            weapon::shown_swing::settle_shown_swings(&mut registry, pawn, false);
        }
        return result;
    };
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
        weapon::pawn_gate::hold_release_over_gate(&mut weapon_component, activation, fire_blocked);
    }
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
    quick_tick.hand_timer_ends =
        crate::sim::reload::timer_expires_this_tick(&weapon_component, tick_dt);
    quick_tick.hand_lowers = begin_lower;
    // The quick weapon goes first: its start ends what the hand was doing, and
    // its swing holds the hand's.
    let quick = quick_activation.and_then(|command| {
        run_local_quick_melee(
            &mut registry,
            pawn,
            inventory.as_ref(),
            Some(&mut weapon_component),
            command,
            quick_tick,
            tick_dt,
            scene,
        )
    });
    let hand = quick
        .as_ref()
        .map_or(HandTick::default(), |(hand, _)| *hand);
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
            hand,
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
    let shot = resolve_weapon_tick(
        &registry,
        pawn,
        ShotWeapon {
            entity: weapon_id,
            slot: active_slot,
            pellet_salt_name: pellet_salt_name.as_deref().unwrap_or("weapon.unknown"),
            placement: &placement,
        },
        &mut weapon_component,
        &mut machine.activation,
        scene,
    );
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
    if let Some(pawn) = pawn {
        let hand_started = machine.activation.initiated.is_some();
        weapon::shown_swing::settle_shown_swings(&mut registry, pawn, hand_started);
    }
    // The owner's selection cue, at the press, before this tick's fire.
    if selected_mode.is_some() {
        let shooter = entity_emitter(&registry, pawn.unwrap_or(weapon_id));
        let weapon_name = descriptor_name(&registry, weapon_id);
        result
            .weapon_events
            .push(weapon::mode_select_emission(&shooter, weapon_name));
    }
    result.reload_emissions = machine
        .deliveries
        .iter()
        .map(|delivery| reload_emission(&registry, delivery))
        .collect();
    result.reload_deliveries = machine.deliveries;
    result.repointed_pawn = repointed_pawn;
    result.accepted_switch = accepted_switch;
    let mut quick = quick.and_then(|(_, quick)| quick);
    let mut shot = shot;
    for tick in quick.iter_mut().chain([&mut shot]) {
        tick.present(&mut registry, collision_world);
    }
    for shot in quick.into_iter().chain([shot]) {
        shot.land(&mut registry, pawn, friendly_fire, on_impact, &mut result);
    }
    result
}
