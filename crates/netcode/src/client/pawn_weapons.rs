// Every pawn's weapon on the tick this client draws the pawn at: the mounted model,
// and the step the engine's clips over the body follow.
// See: context/lib/networking.md §Host-side remote-pawn presentation

//! A remote pawn is drawn at the render tick, behind the interpolation delay. This
//! client's own pawn is predicted, so what the host says of it is drawn as soon as it
//! can be: on the clock the timed HUD meters run on, which trails the host by the
//! transit alone.

use std::collections::HashMap;

use postretro_entities::{EntityRegistry, EntityTypeDescriptor};
use postretro_net::wire::{ComponentPayload, EntityRecord, NetworkId};

use super::ClientReplication;
use crate::descriptor_class::decode_replicated_descriptor_class;
use crate::host_ticks::stamp_of_host_presented_tick;
use crate::pawn_weapons::{PawnWeaponTimeline, PresentedPawnWeapon};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::state_slots::HOLD_CAP_TICKS;
use crate::weapon_mounts::DEFAULT_WIELDER_CLASS;

#[derive(Debug, Default)]
pub(super) struct PawnWeapons(HashMap<NetworkId, HeardPawn>);

#[derive(Debug, Default)]
struct HeardPawn {
    timeline: PawnWeaponTimeline,
    /// The last tick the pawn is known to have stood as last heard, while a snapshot
    /// that leaves it out may be hiding a change. `None` once such a snapshot means
    /// the pawn has not changed.
    ///
    /// The host leaves a pawn out when this client has acked its newest state, but
    /// also when that state went out once behind an unacked first baseline, and was
    /// lost. Only a delta shows that the baseline's ack is through.
    unsure_after: Option<u32>,
}

impl PawnWeapons {
    /// Note an applied record from a snapshot stamped `server_tick`, `last_accepted`
    /// being the stamp of the snapshot accepted before it. Only a record that carries
    /// movement state speaks for the weapon and what it does.
    pub(super) fn observe(&mut self, record: &EntityRecord, server_tick: u32, last_accepted: u32) {
        let (EntityRecord::FullBaseline {
            network_id,
            components,
            active_weapon_archetype,
            weapon_action,
            weapon_mode,
            ..
        }
        | EntityRecord::Delta {
            network_id,
            components,
            active_weapon_archetype,
            weapon_action,
            weapon_mode,
            ..
        }) = record
        else {
            return;
        };
        if !components
            .iter()
            .any(|payload| matches!(payload, ComponentPayload::PlayerMovementState(_)))
        {
            return;
        }
        let pawn = self.0.entry(NetworkId(*network_id)).or_default();
        pawn.timeline.observe(
            server_tick,
            pawn.unsure_after.unwrap_or(last_accepted),
            active_weapon_archetype.as_deref(),
            *weapon_mode,
            *weapon_action,
        );
        let delta = matches!(record, EntityRecord::Delta { .. });
        pawn.unsure_after = (!delta).then_some(server_tick);
    }

    /// Note a record this client refused: whatever it said of the pawn goes unheard.
    pub(super) fn miss(&mut self, network_id: NetworkId, last_accepted: u32) {
        if let Some(pawn) = self.0.get_mut(&network_id) {
            pawn.unsure_after.get_or_insert(last_accepted);
        }
    }

    pub(super) fn forget(&mut self, network_id: NetworkId) {
        self.0.remove(&network_id);
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// The weapon drawn in the pawn's hand, or the first heard of when none is drawn
    /// yet. `None` for a pawn no news has come of.
    pub(super) fn drawn(&self, network_id: NetworkId) -> Option<Option<String>> {
        let timeline = &self.0.get(&network_id)?.timeline;
        let state = timeline.in_hand().or_else(|| timeline.first())?;
        Some(state.weapon.as_deref().map(str::to_owned))
    }
}

impl ClientReplication {
    /// Move every pawn's weapon to the tick the pawn is drawn at, and mount what it
    /// then holds. A remote pawn's is the tick remote sampling drew; an entity that has
    /// yet to emerge waits at its first sample. `meter_clock` is this client's own
    /// ([`ClientStateApply::timed_slot_clock`](crate::ClientStateApply::timed_slot_clock)).
    /// Before a clock names a tick, a pawn shows the newest news of it.
    pub(crate) fn present_pawn_weapons(
        &mut self,
        meter_clock: Option<f64>,
        registry: &mut EntityRegistry,
        descriptors: &[EntityTypeDescriptor],
        hit_zone_store: &HitZoneStore,
        mesh_clip_tables: &MeshClipTables,
    ) {
        let render_tick = self.presented_tick();
        let newest = f64::from(self.latest_server_tick().unwrap_or(0));
        let mut changed = Vec::new();
        for (&network_id, HeardPawn { timeline, .. }) in &mut self.pawn_weapons.0 {
            let tick = if self.local_pawn == Some(network_id) {
                // The clock counts the host's ticks as its counter does. Like the
                // meters it holds through an outage.
                let clock = meter_clock.map_or(newest, |clock| {
                    stamp_of_host_presented_tick(clock).min(newest + HOLD_CAP_TICKS)
                });
                Some(clock.max(timeline.tick()))
            } else {
                let emerges = self.presentation_gate.hidden_until(network_id);
                render_tick.map(|tick| emerges.map_or(tick, |at| tick.max(f64::from(at))))
            };
            if timeline.present(tick) {
                changed.push(network_id);
            }
        }
        for network_id in changed {
            if let Some(presented) = self.presented_pawn_weapon(network_id) {
                presented.mount(registry, descriptors, hit_zone_store, mesh_clip_tables);
            }
        }
    }

    /// Every pawn as the last [`crate::client_present_pawn_weapons`] left it.
    pub fn presented_pawn_weapons(&self) -> impl Iterator<Item = PresentedPawnWeapon<'_>> {
        let pawns = self.pawn_weapons.0.keys();
        pawns.filter_map(|&network_id| self.presented_pawn_weapon(network_id))
    }

    /// This client's own pawn among [`Self::presented_pawn_weapons`].
    pub fn presented_own_weapon(&self) -> Option<PresentedPawnWeapon<'_>> {
        self.presented_pawn_weapon(self.local_pawn?)
    }

    fn presented_pawn_weapon(&self, network_id: NetworkId) -> Option<PresentedPawnWeapon<'_>> {
        let own = self.local_pawn == Some(network_id);
        let class = if own {
            let armed = self.local_pawn_entity_class.as_deref();
            decode_replicated_descriptor_class(armed.unwrap_or(DEFAULT_WIELDER_CLASS))
                .canonical_name()
        } else {
            self.remote_entity_class(network_id)?
        };
        Some(PresentedPawnWeapon {
            pawn: self.entity_for_network_id(network_id)?,
            class,
            own,
            timeline: &self.pawn_weapons.0.get(&network_id)?.timeline,
        })
    }
}

#[cfg(test)]
#[path = "pawn_weapons_tests.rs"]
mod tests;
