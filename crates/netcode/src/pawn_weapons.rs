// What a peer hears from the host of the weapon in a pawn's hand, and of what that
// weapon is doing, held until the tick drawn for the pawn reaches it.
// See: context/lib/networking.md §Host-side remote-pawn presentation

//! One [`PawnWeaponTimeline`] per pawn, on a client and on the host seat. The peer
//! records each change under the host tick it takes hold on, and moves the timeline
//! to the tick it draws once a frame. Everything that shows the weapon reads that
//! one step: the mounted model here, and the engine's clips over the body. So a
//! change draws whole, on one frame.
//!
//! Every tick is in the snapshot stamp's unit ([`crate::host_ticks`]).

use std::collections::VecDeque;
use std::sync::Arc;

use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor};
use postretro_foundation::TICK_DURATION;
use postretro_model::elapsed_over_ticks_ms;
use postretro_net::wire::{WireWeaponAction, WireWeaponActionKind};

use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;

mod host;
#[cfg(test)]
mod tests;

pub use host::{HostPawnWeapons, host_present_pawn_weapons, host_record_pawn_weapons};

/// States kept per pawn. The interpolation delay holds a handful; past the bound the
/// oldest goes, and a later one still says all there is to know.
const MAX_STATES: usize = 32;

/// Ticks a presented state is kept, for a cue that names a tick already drawn. A
/// cue is reliable, so a lossy link can bring it long after its shot.
const HISTORY_TICKS: f64 = 120.0;

/// A pawn's weapon and what it does, from one host tick until the next state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnWeaponState {
    /// The tick it takes hold on.
    pub tick: u32,
    /// The last tick this peer knows the state before still held on, however late its
    /// news. An [`action`](Self::action) no newer than this one was running under that
    /// state, and only shows again.
    pub changed_after: u32,
    /// The stamp of the news that brought it.
    pub stamp: u32,
    /// The weapon's archetype, `None` for an empty hand.
    pub weapon: Option<Arc<str>>,
    /// The mode that weapon applies, by its position from 1 in the weapon's own list;
    /// 0 for none.
    pub mode: u8,
    /// What the pawn does with that weapon, or a strike of its quick-melee weapon.
    pub action: Option<WireWeaponAction>,
    /// The first this peer heard of the pawn. It shows at once, whatever the tick.
    pub first_sight: bool,
}

impl PawnWeaponState {
    /// Whether the action began with this state, not before it.
    pub fn begins_its_action(&self) -> bool {
        self.action
            .is_some_and(|action| action.start_tick > self.changed_after)
    }

    fn begins_a_draw(&self) -> bool {
        self.begins_its_action()
            && self
                .action
                .is_some_and(|action| action.kind == WireWeaponActionKind::Draw)
    }
}

/// A reload the host records, as drawn on one frame. Each shell is one of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresentedReload {
    pub start_tick: u32,
    pub duration_ms: u32,
    /// Share of its time gone by, 0..=1.
    pub progress: f32,
}

/// One pawn's weapon states in tick order: what was drawn lately, what is, and what
/// waits for its tick.
#[derive(Debug, Default)]
pub struct PawnWeaponTimeline {
    states: VecDeque<PawnWeaponState>,
    /// How many of `states`, from the front, the drawn tick has reached.
    presented: usize,
    /// How many it had reached the frame before.
    presented_before: usize,
    /// The drawn tick.
    tick: f64,
    /// The stamp of the newest news, whether or not it changed anything.
    heard: u32,
}

impl PawnWeaponTimeline {
    /// Note what news stamped `stamp` says of the pawn. `changed_after` is the last
    /// tick this peer knows the pawn was still as last heard on. Copies the name only
    /// of a weapon newly in hand.
    pub fn observe(
        &mut self,
        stamp: u32,
        changed_after: u32,
        weapon: Option<&str>,
        mode: u8,
        action: Option<WireWeaponAction>,
    ) {
        if self.heard > stamp {
            return;
        }
        self.heard = stamp;
        let last = self.states.back();
        let same_weapon = last.filter(|last| last.weapon.as_deref() == weapon);
        if same_weapon.is_some_and(|last| last.mode == mode && last.action == action) {
            return;
        }
        let weapon = match same_weapon {
            Some(last) => last.weapon.clone(),
            None => weapon.map(Arc::from),
        };
        // An action names its own first tick. Another weapon comes into the hand no
        // later than what it does there, and a draw begins as it does.
        let begun = action
            .map(|action| action.start_tick)
            .filter(|&start| start > changed_after && start <= stamp);
        let state = PawnWeaponState {
            tick: begun.unwrap_or(stamp).max(last.map_or(0, |last| last.tick)),
            changed_after,
            stamp,
            weapon,
            mode,
            action,
            first_sight: last.is_none(),
        };
        if self.states.len() == MAX_STATES {
            self.drop_oldest();
        }
        self.states.push_back(state);
    }

    /// Draw the pawn at `tick` from here on, or for `None`, before any clock names
    /// one, at the newest news of it. A tick behind the last one takes nothing back.
    /// Returns whether another weapon came into the hand.
    pub fn present(&mut self, tick: Option<f64>) -> bool {
        self.tick = tick.unwrap_or(f64::from(self.heard));
        let now = self.tick;
        self.presented_before = self.presented;
        while self
            .states
            .get(self.presented)
            .is_some_and(|state| state.first_sight || f64::from(state.tick) <= now)
        {
            self.presented += 1;
        }
        let last = self.presented_before.checked_sub(1);
        let changed = self.presented > self.presented_before
            && (last.is_none()
                || last.map(|last| &self.states[last].weapon)
                    != self.in_hand().map(|state| &state.weapon));
        while self.presented_before > 1 && f64::from(self.states[1].tick) < now - HISTORY_TICKS {
            self.drop_oldest();
        }
        changed
    }

    /// The tick the pawn is drawn at.
    pub fn tick(&self) -> f64 {
        self.tick
    }

    /// The states the last [`present`](Self::present) reached, in order.
    pub fn reached(&self) -> impl Iterator<Item = &PawnWeaponState> {
        self.states.range(self.presented_before..self.presented)
    }

    /// The state drawn now.
    pub fn in_hand(&self) -> Option<&PawnWeaponState> {
        self.states.get(self.presented.checked_sub(1)?)
    }

    /// The reload drawn now.
    pub fn reload(&self) -> Option<PresentedReload> {
        let action = self.in_hand()?.action?;
        (action.kind == WireWeaponActionKind::Reload).then(|| {
            let ticks = (self.tick - f64::from(action.start_tick)).max(0.0);
            let elapsed_ms = elapsed_over_ticks_ms(ticks, TICK_DURATION.as_secs_f32());
            let total_ms = f64::from(action.duration_ms.max(1));
            PresentedReload {
                start_tick: action.start_tick,
                duration_ms: action.duration_ms,
                progress: (elapsed_ms / total_ms).min(1.0) as f32,
            }
        })
    }

    /// The oldest state kept.
    pub(crate) fn first(&self) -> Option<&PawnWeaponState> {
        self.states.front()
    }

    /// The newest state heard of, drawn or not.
    #[cfg(any(test, feature = "test-support"))]
    pub fn newest(&self) -> Option<&PawnWeaponState> {
        self.states.back()
    }

    /// The weapon a shot on `tick` left, or `None` where the news this peer holds
    /// cannot tell. A weapon being put away fires nothing.
    pub fn weapon_that_fired(&self, tick: u32) -> Option<&str> {
        let next = self.states.partition_point(|state| state.tick <= tick);
        let held = &self.states[next.checked_sub(1)?];
        let lowering = held.action.is_some_and(|action| {
            action.kind == WireWeaponActionKind::PutAway && tick > action.start_tick
        });
        let fired = match self.states.get(next) {
            Some(next) if next.weapon == held.weapon => held,
            // Only a draw names the tick its weapon came into the hand on. Another
            // change happened somewhere after `changed_after`.
            Some(next) if tick > next.changed_after && !next.begins_a_draw() => {
                lowering.then_some(next)?
            }
            _ => (!lowering).then_some(held)?,
        };
        fired.weapon.as_deref()
    }

    fn drop_oldest(&mut self) {
        let Some(dropped) = self.states.pop_front() else {
            return;
        };
        if self.presented == 0
            && let Some(next) = self.states.front_mut()
        {
            next.first_sight = dropped.first_sight;
        }
        self.presented = self.presented.saturating_sub(1);
        self.presented_before = self.presented_before.saturating_sub(1);
    }
}

/// A pawn whose weapon this peer draws from a [`PawnWeaponTimeline`], as of this
/// frame's step.
#[derive(Debug, Clone, Copy)]
pub struct PresentedPawnWeapon<'a> {
    pub pawn: EntityId,
    /// The canonical class the pawn wields as.
    pub class: &'a str,
    /// Whether it is the pawn this client plays. The host seat's own is never here.
    pub own: bool,
    pub timeline: &'a PawnWeaponTimeline,
}

impl PresentedPawnWeapon<'_> {
    /// Mount the weapon now drawn, and bind what that changed.
    pub(crate) fn mount(
        &self,
        registry: &mut EntityRegistry,
        descriptors: &[EntityTypeDescriptor],
        hit_zone_store: &HitZoneStore,
        mesh_clip_tables: &MeshClipTables,
    ) {
        let weapon = self
            .timeline
            .in_hand()
            .and_then(|state| state.weapon.as_deref());
        if crate::weapon_mounts::update_weapon_mount_attachments(
            registry,
            self.pawn,
            self.class,
            descriptors,
            weapon,
            hit_zone_store,
        ) {
            crate::sim::resolve_mesh_entity_bindings_for_entities(
                registry,
                mesh_clip_tables,
                hit_zone_store,
                [self.pawn],
            );
        }
    }
}
