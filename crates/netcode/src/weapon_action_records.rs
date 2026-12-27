// The host's per-tick record of what each pawn does with its active weapon.
// It reads the weapon state and the host's copy of a client's switch, never a
// drawn clip, so a host that renders nothing sends the same records.
// See: context/lib/networking.md §Combat authority

use std::collections::HashMap;

use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_net::wire::{WireWeaponAction, WireWeaponActionKind};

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
    /// its reload alone: its switch times both halves.
    fn record(
        &mut self,
        pawn: EntityId,
        weapon: Option<(EntityId, &WeaponComponent)>,
        client: bool,
        switch: Option<WireWeaponAction>,
        now: u32,
        tick_ms: f64,
    ) {
        let entry = self.0.entry(pawn).or_insert(PawnAction {
            recorded: now,
            record: None,
            timer: None,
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
        *entry = PawnAction {
            recorded: now,
            record: switch.or(timer.map(|timer| WireWeaponAction {
                kind: timer.kind,
                start_tick: timer.start,
                duration_ms: timer.total_ms,
            })),
            timer,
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
        records.record(pawn, weapon, client.is_some(), switch, now, tick_ms);
    }
    records.0.retain(|_, action| action.recorded == now);
}
