// The host's per-tick record of what each pawn does with its active weapon, and with
// its quick-melee weapon beside it. It reads the weapon state and the host's copy of a
// client's switch, never a drawn clip, so a host that renders nothing sends the same
// records.
// See: context/lib/networking.md §Combat authority

use std::collections::HashMap;

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::{ActivationToken, activation_duration_ticks, activation_ticks_ms};
use postretro_net::wire::{
    WireCharge, WireStrike, WireWeaponAction, WireWeaponActionKind, weapon_mode_position,
};
use postretro_sim::weapon::held_charge::{pawn_drops_charge, running_charge};
use postretro_sim::weapon::quick_melee::quick_in_play;
use postretro_sim::weapon::shown_swing::quick_swing;

use crate::command_queue::{HostCommandQueues, MovementOwners, active_wieldable_for_pawn};
use crate::replication::ReplicableSet;

/// Slack, in ticks, for the rounding a timer gathers over whole ticks.
const TICK_SLACK: f64 = 1.0e-3;

/// One pawn's action as of the tick stamped `recorded`.
#[derive(Debug, Clone, Copy)]
struct PawnAction {
    recorded: u32,
    record: Option<WireWeaponAction>,
    /// The weapon-state timer behind `record`; `None` for a client's put-away
    /// or draw, which its switch declaration dates.
    timer: Option<ActionTimer>,
    activations: PawnActivations,
}

/// A swing or a charge, dated by the tick it was first seen to have begun on. Its weapon
/// counts the ticks of its pawn's commands, which can slip against the host's, so from
/// then on the host's own ticks time it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PawnActivation {
    token: ActivationToken,
    action: WireWeaponAction,
}

impl PawnActivation {
    /// The swing `pawn` shows: its quick weapon's, or that of `hand`. `previous` goes on
    /// until another begins or something cuts it. It is held past its length, for as long
    /// as its weapon keeps it, so that it is not taken for another.
    fn swing(
        registry: &EntityRegistry,
        pawn: EntityId,
        hand: Option<&WeaponComponent>,
        previous: Option<Self>,
        now: u32,
    ) -> Option<Self> {
        let shown = quick_swing(registry, pawn).map(|(_, quick)| quick);
        let shown = shown.or(hand).and_then(WeaponComponent::swing_shown);
        if let Some((swing, age)) = shown
            && previous.is_none_or(|previous| previous.token != swing.token)
        {
            return Some(Self {
                token: swing.token,
                action: WireWeaponAction {
                    kind: WireWeaponActionKind::Strike(WireStrike {
                        lane: swing.token.lane as u8,
                        index: swing.index,
                        mode: weapon_mode_position(swing.mode),
                    }),
                    start_tick: now.wrapping_sub(age),
                    duration_ms: swing.length_ms,
                },
            });
        }
        let keeps = |weapon: &WeaponComponent, token| {
            weapon.swing.is_some_and(|swing| swing.token == token)
        };
        previous.filter(|previous| {
            let mut weapons = hand.into_iter().chain(quick_weapon(registry, pawn));
            weapons.any(|weapon| keeps(weapon, previous.token))
        })
    }

    /// The charge `pawn` holds, with its quick weapon or with `hand`, full or not.
    /// `previous` goes on while that is the one held.
    fn charge(
        registry: &EntityRegistry,
        pawn: EntityId,
        hand: Option<&WeaponComponent>,
        previous: Option<Self>,
        now: u32,
    ) -> Option<Self> {
        let mut weapons = quick_weapon(registry, pawn).into_iter().chain(hand);
        let held = weapons.find_map(running_charge)?;
        let inventory = registry.get_component::<Inventory>(pawn).ok()?;
        if pawn_drops_charge(registry, pawn, inventory) {
            return None;
        }
        let begun = Self {
            token: held.token,
            action: WireWeaponAction {
                kind: WireWeaponActionKind::Charge(WireCharge {
                    lane: held.token.lane as u8,
                    mode: weapon_mode_position(held.mode),
                }),
                start_tick: now.wrapping_sub(held.elapsed_ticks),
                // The whole ticks the charge fills in, not the authored time, which can
                // end between two. Rounded down, so that it is over on the full tick
                // and not one later.
                duration_ms: activation_ticks_ms(held.full_ticks) as u32,
            },
        };
        let same = previous.filter(|previous| previous.token == held.token);
        Some(same.unwrap_or(begun))
    }

    /// Its record, through every tick its length touches.
    fn running(&self, now: u32) -> Option<WireWeaponAction> {
        let ticks = activation_duration_ticks(self.action.duration_ms as f32);
        (now.wrapping_sub(self.action.start_tick) < ticks).then_some(self.action)
    }
}

/// The quick-melee weapon `pawn` runs, whatever it does.
fn quick_weapon(registry: &EntityRegistry, pawn: EntityId) -> Option<&WeaponComponent> {
    let inventory = registry.get_component::<Inventory>(pawn).ok()?;
    let quick = quick_in_play(registry, inventory)?;
    registry.get_component(quick.weapon).ok()
}

/// What a pawn's activations show, whether or not its record tells of it.
#[derive(Debug, Clone, Copy, Default)]
struct PawnActivations {
    swing: Option<PawnActivation>,
    charge: Option<PawnActivation>,
}

impl PawnActivations {
    /// Those of `pawn`, with `hand` its weapon in hand, at the end of the tick stamped
    /// `now`. `self` holds those it last showed.
    fn next(
        self,
        registry: &EntityRegistry,
        pawn: EntityId,
        hand: Option<&WeaponComponent>,
        now: u32,
    ) -> Self {
        Self {
            swing: PawnActivation::swing(registry, pawn, hand, self.swing, now),
            charge: PawnActivation::charge(registry, pawn, hand, self.charge, now),
        }
    }

    /// The record of them: a running swing, else a charge for as long as it is held.
    fn action(&self, now: u32) -> Option<WireWeaponAction> {
        let swing = self.swing.and_then(|swing| swing.running(now));
        swing.or(self.charge.map(|charge| charge.action))
    }
}

/// A running weapon-state timer and the tick it began on. The state holds only
/// its elapsed time, which on a chained shell starts at the carry of the shell
/// before it, so the start is held here from the tick it was first seen on.
#[derive(Debug, Clone, Copy)]
struct ActionTimer {
    weapon: EntityId,
    kind: WireWeaponActionKind,
    total_ms: u32,
    elapsed_ms: f64,
    start: u32,
}

impl ActionTimer {
    /// `component`'s running timer at the end of the tick stamped `now`.
    /// `previous` is the pawn's timer at the end of the tick stamped `then`.
    fn read(
        weapon: EntityId,
        component: &WeaponComponent,
        previous: Option<(Self, u32)>,
        now: u32,
        tick_ms: f64,
    ) -> Option<Self> {
        let kind = match component.state {
            WieldableState::Lowering => WireWeaponActionKind::PutAway,
            WieldableState::Raising => WireWeaponActionKind::Draw,
            WieldableState::Reloading | WieldableState::ShellLoading => {
                WireWeaponActionKind::Reload
            }
            WieldableState::Idle
            | WieldableState::Chained(_)
            | WieldableState::Charging(_)
            | WieldableState::Executing(_) => return None,
        };
        let total_ms = component.state_total_ms;
        if total_ms == 0 {
            return None;
        }
        let elapsed_ms = f64::from(total_ms.saturating_sub(component.state_remaining_ms))
            + component.state_elapsed_sub_ms;
        let start = previous
            .filter(|(timer, _)| {
                timer.weapon == weapon && timer.kind == kind && timer.total_ms == total_ms
            })
            .and_then(|(timer, then)| {
                timer.start_after(elapsed_ms, now.wrapping_sub(then), tick_ms)
            })
            .unwrap_or_else(|| now.wrapping_sub(ticks_before(elapsed_ms, tick_ms)));
        Some(Self {
            weapon,
            kind,
            total_ms,
            elapsed_ms,
            start,
        })
    }

    /// This timer's start `passed` ticks on, when it reads `elapsed_ms`; `None`
    /// when a new action runs. A tick the timer stood still on moves the start
    /// with it, so the action still ends when the state does.
    fn start_after(&self, elapsed_ms: f64, passed: u32, tick_ms: f64) -> Option<u32> {
        let advanced = ((elapsed_ms - self.elapsed_ms) / tick_ms).round();
        (0.0..=f64::from(passed))
            .contains(&advanced)
            .then(|| self.start.wrapping_add(passed - advanced as u32))
    }
}

/// Whole ticks before this one that a timer first seen at `elapsed_ms` began.
/// Its own first tick counts: a reload has run one tick when that tick ends, a
/// raise none, and a chained shell its carry of under one tick.
fn ticks_before(elapsed_ms: f64, tick_ms: f64) -> u32 {
    ((elapsed_ms / tick_ms - TICK_SLACK).ceil() - 1.0).max(0.0) as u32
}

/// The mode `pawn`'s weapon in hand applies, as records number it.
pub(crate) fn active_weapon_mode(registry: &EntityRegistry, pawn: EntityId) -> u8 {
    let weapon = active_wieldable_for_pawn(registry, pawn)
        .and_then(|weapon| registry.get_component::<WeaponComponent>(weapon).ok());
    weapon_mode_position(weapon.and_then(|weapon| weapon.applied_mode))
}

/// Each replicated pawn's running weapon action, as snapshots carry it.
#[derive(Debug, Default)]
pub(crate) struct WeaponActionRecords(HashMap<EntityId, PawnAction>);

impl WeaponActionRecords {
    pub(crate) fn of(&self, pawn: EntityId) -> Option<WireWeaponAction> {
        self.0.get(&pawn)?.record
    }

    pub(crate) fn forget(&mut self, pawn: EntityId) {
        self.0.remove(&pawn);
    }

    /// `switch` is the put-away or draw a client's declared switch runs, which
    /// covers a reload it left running. A client's own weapon state is read for
    /// its reload alone: its switch times both halves. `activations` finds
    /// what the pawn's activations show from what they last showed.
    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        pawn: EntityId,
        weapon: Option<(EntityId, &WeaponComponent)>,
        client: bool,
        switch: Option<WireWeaponAction>,
        activations: impl FnOnce(PawnActivations) -> PawnActivations,
        now: u32,
        tick_ms: f64,
    ) {
        let entry = self.0.entry(pawn).or_insert(PawnAction {
            recorded: now,
            record: None,
            timer: None,
            activations: PawnActivations::default(),
        });
        let previous = entry.timer.map(|timer| (timer, entry.recorded));
        let timer = match (switch, weapon) {
            (None, Some((weapon, component)))
                if !client || component.state.is_reload_activity() =>
            {
                ActionTimer::read(weapon, component, previous, now, tick_ms)
            }
            _ => None,
        };
        let activations = activations(entry.activations);
        let timed = timer.map(|timer| WireWeaponAction {
            kind: timer.kind,
            start_tick: timer.start,
            duration_ms: timer.total_ms,
        });
        *entry = PawnAction {
            recorded: now,
            record: switch.or(timed).or(activations.action(now)),
            timer,
            activations,
        };
    }
}

/// Record each pawn's weapon action for the snapshots that follow. Call once
/// per fixed tick while the host's counter still reads `in_tick_counter`, after
/// the tick's switches have settled: a reload or shell that something cut on
/// the tick it began never reaches a record. `host_pawn` is the listen host's
/// own. Allocates only for a pawn's first record.
pub fn host_record_weapon_actions(
    registry: &EntityRegistry,
    owners: &MovementOwners,
    queues: &HostCommandQueues,
    host_pawn: Option<EntityId>,
    replicable: &mut ReplicableSet,
    in_tick_counter: u32,
    tick_dt: f32,
) {
    let now = crate::stamp_of_running_tick(in_tick_counter);
    let tick_ms = f64::from(tick_dt) * 1000.0;
    let records = replicable.weapon_actions_mut();
    let clients = owners.iter().map(|(pawn, client)| (pawn, Some(client)));
    for (pawn, client) in clients.chain(host_pawn.map(|pawn| (pawn, None))) {
        let active = active_wieldable_for_pawn(registry, pawn);
        let weapon = active.and_then(|weapon| {
            let component = registry.get_component::<WeaponComponent>(weapon).ok()?;
            Some((weapon, component))
        });
        let switch = client
            .zip(active)
            .and_then(|(client, active)| queues.switch_weapon_action(client, active));
        let hand = weapon.map(|(_, component)| component);
        let activations = |previous: PawnActivations| previous.next(registry, pawn, hand, now);
        let client = client.is_some();
        records.record(pawn, weapon, client, switch, activations, now, tick_ms);
    }
    records.0.retain(|_, action| action.recorded == now);
}

#[cfg(test)]
mod charge_tests;
#[cfg(test)]
mod strike_tests;
