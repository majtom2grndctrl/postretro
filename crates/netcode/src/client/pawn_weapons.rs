// Remote pawns' weapons on the render tick: the mounted model, and the step the
// engine's clips over the body follow.
// See: context/lib/networking.md §Host-side remote-pawn presentation

use std::collections::HashMap;

use postretro_entities::{EntityRegistry, EntityTypeDescriptor};
use postretro_net::wire::{ComponentPayload, NetworkId, WireWeaponAction};

use super::ClientReplication;
use crate::pawn_weapons::{PawnWeaponTimeline, PresentedPawnWeapon};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;

/// The pawns this client does not own. Its own follows what it confirmed on
/// receipt, so it is never observed here.
#[derive(Debug, Default)]
pub(super) struct RemotePawnWeapons(HashMap<NetworkId, PawnWeaponTimeline>);

impl RemotePawnWeapons {
    /// Note a record for `network_id`. Only one that carries movement state speaks
    /// for the weapon and what it does.
    pub(super) fn observe(
        &mut self,
        network_id: NetworkId,
        components: &[ComponentPayload],
        weapon: Option<&str>,
        action: Option<WireWeaponAction>,
        server_tick: u32,
        changed_after: u32,
    ) {
        if components
            .iter()
            .any(|payload| matches!(payload, ComponentPayload::PlayerMovementState(_)))
        {
            self.0.entry(network_id).or_default().observe(
                server_tick,
                changed_after,
                weapon,
                action,
            );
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
        let timeline = self.0.get(&network_id)?;
        let state = timeline.in_hand().or_else(|| timeline.first())?;
        Some(state.weapon.as_deref().map(str::to_owned))
    }
}

impl ClientReplication {
    /// Move every remote pawn's weapon to the tick remote sampling drew, and mount
    /// what it then holds. An entity that has yet to emerge waits at its first
    /// sample; before the render clock names a tick, each pawn shows the newest
    /// news of it.
    pub(crate) fn present_pawn_weapons(
        &mut self,
        registry: &mut EntityRegistry,
        descriptors: &[EntityTypeDescriptor],
        hit_zone_store: &HitZoneStore,
        mesh_clip_tables: &MeshClipTables,
    ) {
        let render_tick = self.presented_tick();
        let mut changed = Vec::new();
        for (&network_id, timeline) in &mut self.remote_pawn_weapons.0 {
            let emerges = self.presentation_gate.hidden_until(network_id);
            let tick = render_tick.map(|tick| emerges.map_or(tick, |at| tick.max(f64::from(at))));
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

    /// The remote pawns as the last [`crate::client_present_pawn_weapons`] left
    /// them.
    pub fn presented_pawn_weapons(&self) -> impl Iterator<Item = PresentedPawnWeapon<'_>> {
        let pawns = self.remote_pawn_weapons.0.keys();
        pawns.filter_map(|&network_id| self.presented_pawn_weapon(network_id))
    }

    fn presented_pawn_weapon(&self, network_id: NetworkId) -> Option<PresentedPawnWeapon<'_>> {
        Some(PresentedPawnWeapon {
            pawn: self.entity_for_network_id(network_id)?,
            class: self.remote_entity_class(network_id)?,
            timeline: self.remote_pawn_weapons.0.get(&network_id)?,
        })
    }
}
