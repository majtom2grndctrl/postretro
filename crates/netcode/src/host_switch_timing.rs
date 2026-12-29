// Remote equip follows client ticks; host machine timers cannot commit it.
// See: context/lib/networking.md §Combat authority
use crate::command_queue::{
    HostCommandQueues, MovementOwners, ResolvedPawnCommand, SwitchDelivery, WeaponOwners,
};
use crate::host_switch::{send_switch_accepted, send_switch_refusal};
use crate::prediction::client_tick_le;
use postretro_entities::components::{inventory::Inventory, weapon::WeaponComponent};
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::MAX_EQUIP_MS;
use postretro_net::transport::NetServer;
use postretro_net::wire::{
    ClientSwitchDeclaration, SwitchDeclarationKind, WireWeaponAction, WireWeaponActionKind,
};
use postretro_sim::weapon::pawn_gate::VaultSparedCharges;

#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingLower {
    pub declaration: ClientSwitchDeclaration,
    pub origin_slot: usize,
    pub outgoing: EntityId,
    pub target: EntityId,
    pub repoint_tick: u32,
    /// The snapshot stamp of the host tick `declaration` was applied on.
    pub applied_stamp: u32,
    /// The running lower as peers see it. A re-target keeps it.
    pub put_away: WireWeaponAction,
}
#[derive(Debug, Clone, Copy)]
struct RaiseGate {
    weapon: EntityId,
    repoint_tick: u32,
    fire_tick: u32,
    /// The raise as peers see it.
    draw: WireWeaponAction,
}
#[derive(Debug, Default)]
pub(crate) struct HostSwitchTiming {
    pub lower: Option<PendingLower>,
    raise: Option<RaiseGate>,
    deferred_begin: Option<EntityId>,
    /// The client tick of the first switch this resolution answered, which cut
    /// what its client was running. The switch lane takes it.
    pub cut_tick: Option<u32>,
}
/// The independent lanes before starts and presses drain this resolution.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SwitchFrontier {
    pub cursor: Option<u32>,
    pub newest: Option<u32>,
    pub oldest_start: Option<u32>,
    pub oldest_press: Option<u32>,
    pub live_horizon: Option<u32>,
}
impl SwitchFrontier {
    pub fn ready(self, tick: u32) -> bool {
        self.cursor
            .is_some_and(|cursor| client_tick_le(tick, cursor))
            && self
                .newest
                .is_some_and(|newest| client_tick_le(tick, newest))
            && !self
                .oldest_start
                .is_some_and(|older| !client_tick_le(tick, older))
            && !self
                .oldest_press
                .is_some_and(|older| !client_tick_le(tick, older))
            && self
                .live_horizon
                .is_none_or(|horizon| client_tick_le(tick, horizon))
    }
}
pub(crate) enum SwitchAction {
    Declaration(SwitchDelivery),
    Repoint,
}
pub(crate) type SwitchApply<'a> =
    dyn FnMut(&mut HostSwitchTiming, SwitchAction, SwitchFrontier) + 'a;
impl HostSwitchTiming {
    fn reload_refused(&self, weapon: EntityId, tick: u32) -> bool {
        self.lower.is_some_and(|lower| lower.outgoing == weapon)
            || self.raise.is_some_and(|raise| {
                raise.weapon == weapon
                    && client_tick_le(raise.repoint_tick, tick)
                    && client_tick_le(tick, raise.fire_tick)
            })
    }
    fn start_refused(&self, weapon: EntityId, tick: u32) -> bool {
        self.lower.is_some_and(|lower| lower.outgoing == weapon)
            || self.raise.is_some_and(|raise| {
                raise.weapon == weapon
                    && client_tick_le(raise.repoint_tick, tick)
                    && !client_tick_le(raise.fire_tick, tick)
            })
    }
    /// The put-away or draw of `active`, the weapon in the pawn's hand, that
    /// this switch runs now that `cursor` is the client's newest resolved tick.
    /// One declared to last 0 ms is none.
    fn weapon_action(&self, active: EntityId, cursor: Option<u32>) -> Option<WireWeaponAction> {
        let action = if let Some(lower) = self.lower {
            (lower.outgoing == active).then_some(lower.put_away)
        } else {
            self.raise
                .filter(|raise| {
                    raise.weapon == active
                        && !cursor.is_some_and(|cursor| client_tick_le(raise.fire_tick, cursor))
                })
                .map(|raise| raise.draw)
        };
        action.filter(|action| action.duration_ms > 0)
    }
}
/// Accept `declaration`, applied on the host tick stamped `applied`, or refuse
/// it for `None`.
fn reply(
    server: &mut NetServer,
    client: u64,
    declaration: ClientSwitchDeclaration,
    applied: Option<u32>,
) {
    if let Some(applied) = applied {
        send_switch_accepted(
            server,
            client,
            declaration.declaration_id,
            declaration.slot,
            applied,
        );
    } else {
        send_switch_refusal(server, client, declaration.declaration_id, declaration.slot);
    }
}
/// Refuse `declaration`. Its owner ended the raise of the weapon in hand at
/// that press, and the refusal leaves that weapon ready, so the host's gate on
/// it ends too. A press before the repoint re-targeted the lower ahead of the
/// raise, and a re-sync begins nothing: neither ended it.
fn refuse(
    timing: &mut HostSwitchTiming,
    registry: &EntityRegistry,
    server: &mut NetServer,
    pawn: EntityId,
    client: u64,
    declaration: ClientSwitchDeclaration,
) {
    let held = registry
        .get_component::<Inventory>(pawn)
        .ok()
        .and_then(Inventory::active_wieldable);
    if declaration.kind == SwitchDeclarationKind::Switch
        && timing.raise.is_some_and(|gate| {
            held == Some(gate.weapon) && client_tick_le(gate.repoint_tick, declaration.client_tick)
        })
    {
        timing.raise = None;
    }
    reply(server, client, declaration, None);
}
fn abandon(registry: &mut EntityRegistry, pawn: EntityId, lower: PendingLower) {
    crate::sim::refuse_local_wieldable_switch(
        registry,
        pawn,
        usize::from(lower.declaration.slot),
        lower.origin_slot,
    );
    if let Ok(postretro_entities::ComponentValue::Weapon(weapon)) =
        registry.get_component_value_mut(lower.outgoing, postretro_entities::ComponentKind::Weapon)
    {
        crate::sim::finish_wieldable_lower(weapon);
    }
}
/// Release and liveness are checked before commands and after simulation. A
/// slot refilled in the same tick is not this declaration's target instance.
fn repair(
    timing: &mut HostSwitchTiming,
    registry: &mut EntityRegistry,
    server: &mut NetServer,
    pawn: EntityId,
    client: u64,
    weapon_owners: &mut WeaponOwners,
) {
    if timing.raise.is_some_and(|gate| {
        !registry
            .get_component::<Inventory>(pawn)
            .is_ok_and(|inventory| inventory.wieldables.contains(&Some(gate.weapon)))
            || registry
                .get_component::<WeaponComponent>(gate.weapon)
                .is_err()
    }) {
        timing.raise = None;
    }
    let Some(lower) = timing.lower else {
        return;
    };
    let normalized = crate::sim::normalize_wieldable_inventory(registry, pawn);
    if normalized.as_ref().is_some_and(|(_, changed)| *changed) {
        weapon_owners.mark_attachment_dirty(pawn);
    }
    let accepted = normalized.as_ref().is_some_and(|(inventory, _)| {
        inventory
            .wieldables
            .get(usize::from(lower.declaration.slot))
            .copied()
            .flatten()
            == Some(lower.target)
            && !inventory.wieldables.contains(&Some(lower.outgoing))
            && inventory.active_wieldable() == Some(lower.target)
    });
    let still_lowering = normalized.as_ref().is_some_and(|(inventory, _)| {
        inventory.active_slot == lower.origin_slot
            && inventory
                .wieldables
                .get(lower.origin_slot)
                .copied()
                .flatten()
                == Some(lower.outgoing)
            && inventory.switch_target == Some(usize::from(lower.declaration.slot))
            && inventory
                .wieldables
                .get(usize::from(lower.declaration.slot))
                .copied()
                .flatten()
                == Some(lower.target)
    });
    if still_lowering {
        return;
    }
    timing.lower = None;
    timing.deferred_begin = None;
    if !accepted {
        abandon(registry, pawn, lower);
    }
    weapon_owners.mark_attachment_dirty(pawn);
    reply(
        server,
        client,
        lower.declaration,
        accepted.then_some(lower.applied_stamp),
    );
}
#[allow(clippy::too_many_arguments)]
fn repoint(
    timing: &mut HostSwitchTiming,
    registry: &mut EntityRegistry,
    server: &mut NetServer,
    pawn: EntityId,
    client: u64,
    weapon_owners: &mut WeaponOwners,
    tick_dt: f32,
    stamp: u32,
) {
    repair(timing, registry, server, pawn, client, weapon_owners);
    let Some(lower) = timing.lower.take() else {
        return;
    };
    timing.deferred_begin = None;
    let Ok(mut inventory) = registry.get_component::<Inventory>(pawn).cloned() else {
        reply(server, client, lower.declaration, None);
        return;
    };
    if let Ok(postretro_entities::ComponentValue::Weapon(weapon)) =
        registry.get_component_value_mut(lower.outgoing, postretro_entities::ComponentKind::Weapon)
    {
        crate::sim::finish_wieldable_lower(weapon);
    }
    inventory.active_slot = usize::from(lower.declaration.slot);
    inventory.end_switch();
    inventory.switch_origin = None;
    let _ = registry.set_component(pawn, inventory);
    timing.raise = Some(RaiseGate {
        weapon: lower.target,
        repoint_tick: lower.repoint_tick,
        fire_tick: lower
            .repoint_tick
            .wrapping_add(crate::sim::wieldable_equip_ticks(
                lower.declaration.raise_ms,
                tick_dt,
            )),
        draw: WireWeaponAction {
            kind: WireWeaponActionKind::Draw,
            start_tick: stamp,
            duration_ms: lower.declaration.raise_ms,
        },
    });
    weapon_owners.mark_attachment_dirty(pawn);
    reply(server, client, lower.declaration, Some(lower.applied_stamp));
}
#[allow(clippy::too_many_arguments)]
fn apply(
    timing: &mut HostSwitchTiming,
    action: SwitchAction,
    frontier: SwitchFrontier,
    registry: &mut EntityRegistry,
    server: &mut NetServer,
    pawn: EntityId,
    client: u64,
    weapon_owners: &mut WeaponOwners,
    block_reload: bool,
    tick_dt: f32,
    stamp: u32,
) {
    let SwitchAction::Declaration(delivery) = action else {
        repoint(
            timing,
            registry,
            server,
            pawn,
            client,
            weapon_owners,
            tick_dt,
            stamp,
        );
        return;
    };
    let (mut declaration, malformed) = match delivery {
        SwitchDelivery::Apply(declaration) => (declaration, false),
        SwitchDelivery::Refuse(declaration) => (declaration, true),
    };
    // The client owns both durations; the host's own weapon rows never time or
    // refuse its switch. The clamp keeps a repoint inside the tick range.
    declaration.lower_ms = declaration.lower_ms.min(MAX_EQUIP_MS);
    declaration.raise_ms = declaration.raise_ms.min(MAX_EQUIP_MS);
    let mut original_repoint = None;
    if let Some(parked) = timing.lower {
        if client_tick_le(declaration.client_tick, parked.repoint_tick) {
            timing.lower = None;
            original_repoint = Some(parked);
            reply(server, client, parked.declaration, None);
        } else {
            repoint(
                timing,
                registry,
                server,
                pawn,
                client,
                weapon_owners,
                tick_dt,
                stamp,
            );
        }
    }
    if malformed {
        if let Some(parked) = original_repoint {
            abandon(registry, pawn, parked);
        }
        timing.deferred_begin = None;
        refuse(timing, registry, server, pawn, client, declaration);
        return;
    }
    // The client put its weapon away as it made the switch, whatever the answer. A
    // re-sync cuts nothing: its client switched earlier, and may have swung since.
    if declaration.kind == SwitchDeclarationKind::Switch {
        crate::weapon::quick_melee::cut_all_weapons(registry, pawn);
        timing.cut_tick.get_or_insert(declaration.client_tick);
    }
    let Some((mut inventory, active_changed)) =
        crate::sim::normalize_wieldable_inventory(registry, pawn)
    else {
        refuse(timing, registry, server, pawn, client, declaration);
        return;
    };
    if active_changed {
        weapon_owners.mark_attachment_dirty(pawn);
    }
    let slot = usize::from(declaration.slot);
    let target = inventory.wieldables.get(slot).copied().flatten();
    let outgoing = inventory.active_wieldable();
    let blocked = outgoing
        .and_then(|weapon| registry.get_component::<WeaponComponent>(weapon).ok())
        .is_some_and(|weapon| {
            weapon.block_during_reload.unwrap_or(block_reload) && weapon.state.is_reload_activity()
        });
    let capability_refused = !crate::sim::player_life::permits(
        registry,
        pawn,
        postretro_foundation::Capability::SwitchWeapon,
    );
    if target.is_none() || (slot != inventory.active_slot && (blocked || capability_refused)) {
        if let Some(parked) = original_repoint {
            abandon(registry, pawn, parked);
        }
        timing.deferred_begin = None;
        refuse(timing, registry, server, pawn, client, declaration);
        return;
    }
    if slot == inventory.active_slot {
        if let Some(parked) = original_repoint {
            abandon(registry, pawn, parked);
            timing.deferred_begin = None;
        }
        // A lagged owner projection can resync an already-held active weapon.
        // Accept without interrupting its charge, burst or remaining raise gate:
        // only a switch cut the first two, above.
        reply(server, client, declaration, Some(stamp));
        return;
    }
    if declaration.kind == SwitchDeclarationKind::Resync {
        if let Some(parked) = original_repoint {
            abandon(registry, pawn, parked);
        }
        if let Some(outgoing) = outgoing
            && let Ok(postretro_entities::ComponentValue::Weapon(weapon)) = registry
                .get_component_value_mut(outgoing, postretro_entities::ComponentKind::Weapon)
        {
            weapon.cancel_activation();
        }
        inventory.active_slot = slot;
        inventory.end_switch();
        inventory.switch_origin = None;
        let _ = registry.set_component(pawn, inventory);
        timing.raise = None;
        timing.deferred_begin = None;
        weapon_owners.mark_attachment_dirty(pawn);
        reply(server, client, declaration, Some(stamp));
        return;
    }
    let (Some(outgoing), Some(target)) = (outgoing, target) else {
        refuse(timing, registry, server, pawn, client, declaration);
        return;
    };
    let Ok(component) = registry.get_component::<WeaponComponent>(outgoing) else {
        refuse(timing, registry, server, pawn, client, declaration);
        return;
    };
    let steps = crate::sim::wieldable_equip_ticks(declaration.lower_ms, tick_dt);
    let repoint_tick = original_repoint.map_or_else(
        || declaration.client_tick.wrapping_add(steps - 1),
        |lower| lower.repoint_tick,
    );
    let defer =
        !frontier.ready(repoint_tick) && crate::sim::wieldable_reload_due(component, tick_dt);
    inventory.begin_switch(slot, declaration.raise_ms);
    let lower = PendingLower {
        declaration,
        origin_slot: inventory.active_slot,
        outgoing,
        target,
        repoint_tick,
        applied_stamp: stamp,
        put_away: original_repoint.map_or(
            WireWeaponAction {
                kind: WireWeaponActionKind::PutAway,
                start_tick: stamp,
                duration_ms: declaration.lower_ms,
            },
            |lower| lower.put_away,
        ),
    };
    let _ = registry.set_component(pawn, inventory);
    timing.lower = Some(lower);
    timing.raise = None;
    timing.deferred_begin = defer.then_some(outgoing);
    if !defer
        && let Ok(postretro_entities::ComponentValue::Weapon(weapon)) =
            registry.get_component_value_mut(outgoing, postretro_entities::ComponentKind::Weapon)
    {
        crate::sim::begin_wieldable_lower(weapon, declaration.lower_ms);
    }
}
/// Equip callbacks run inside command resolution before starts and presses drain.
/// `in_tick_counter` is the host's counter for the running tick, which dates
/// each switch it applies.
#[allow(clippy::too_many_arguments)]
pub fn host_resolve_remote_commands_with_switches(
    registry: &mut EntityRegistry,
    server: &mut NetServer,
    owners: &MovementOwners,
    queues: &mut HostCommandQueues,
    weapon_owners: &mut WeaponOwners,
    block_reload: bool,
    tick_dt: f32,
    in_tick_counter: u32,
) -> Vec<ResolvedPawnCommand> {
    let stamp = crate::stamp_of_running_tick(in_tick_counter);
    let mut commands = Vec::new();
    for (pawn, client) in owners.iter() {
        if let Some(timing) = queues.switch_timing_mut(client) {
            repair(timing, registry, server, pawn, client, weapon_owners);
        }
        let inventory = registry.get_component::<Inventory>(pawn);
        let quick = inventory.map(Inventory::quick_start_slots);
        let spared = VaultSparedCharges::of_pawn(registry, pawn);
        queues.note_start_slots(client, quick.unwrap_or_default(), spared);
        let mut callback = |timing: &mut HostSwitchTiming, action, frontier| {
            apply(
                timing,
                action,
                frontier,
                registry,
                server,
                pawn,
                client,
                weapon_owners,
                block_reload,
                tick_dt,
                stamp,
            );
        };
        if let Some(resolved) = queues.resolve_tick_with_switches(client, Some(&mut callback)) {
            let mut remote = ResolvedPawnCommand {
                pawn,
                client_id: client,
                command: resolved.command,
                teleport_yaw_stamp: resolved.teleport_yaw_stamp,
                aim_pitch: queues.current_aim_pitch(client).unwrap_or(0.0),
                client_tick: resolved.client_tick,
                rejected_activation: resolved.rejected_activation,
                reload_press_tick: resolved.reload_press_tick,
                source: resolved.source,
            };
            if let Ok(movement) =
                registry.get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
            {
                remote.command.movement.facing_yaw = crate::wire_convert::facing_in_teleport_frame(
                    remote.command.movement.facing_yaw,
                    movement.teleport.accumulated_yaw,
                    remote.teleport_yaw_stamp,
                );
            }
            commands.push(remote);
        }
    }
    commands
}
/// Touch/scripts may end a lower after resolution; settle them before snapshots.
pub fn host_settle_switches(
    registry: &mut EntityRegistry,
    server: &mut NetServer,
    owners: &MovementOwners,
    queues: &mut HostCommandQueues,
    weapon_owners: &mut WeaponOwners,
) {
    for (pawn, client) in owners.iter() {
        if let Some(timing) = queues.switch_timing_mut(client) {
            timing.deferred_begin = None;
            repair(timing, registry, server, pawn, client, weapon_owners);
        }
    }
}
impl HostCommandQueues {
    /// The put-away or draw `client`'s switch runs on `active`, the weapon in
    /// its pawn's hand. The host's own weapon component cannot tell: it never
    /// raises for a client, and lowers only until the client's repoint.
    pub(crate) fn switch_weapon_action(
        &self,
        client: u64,
        active: EntityId,
    ) -> Option<WireWeaponAction> {
        self.switch_timing(client)?
            .weapon_action(active, self.resolved_cursor(client))
    }
    pub fn switch_start_refused(&self, client: u64, weapon: EntityId, tick: u32) -> bool {
        self.switch_timing(client)
            .is_some_and(|timing| timing.start_refused(weapon, tick))
    }
    pub fn remote_equip_gate(
        &self,
        client: u64,
        weapon: EntityId,
        reload_tick: u32,
    ) -> crate::sim::RemoteEquipGate {
        let Some(timing) = self.switch_timing(client) else {
            return Default::default();
        };
        crate::sim::RemoteEquipGate {
            reload_refused: timing.reload_refused(weapon, reload_tick),
            begin_lower_after_machine: timing
                .lower
                .filter(|_| timing.deferred_begin == Some(weapon))
                .map(|lower| lower.declaration.lower_ms),
        }
    }
}
