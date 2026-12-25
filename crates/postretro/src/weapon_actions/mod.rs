// Weapon actions on the wielder's drawn body: each weapon's clips, played on the
// action layer over the body's locomotion.
// See: context/lib/entity_model.md §7b

use postretro_entities::components::mesh::ActionLayer;
use postretro_entities::{
    ComponentKind, ComponentValue, DataRegistry, DescriptorProvenance, EntityId, EntityRegistry,
};

use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::viewmodel::motion::FrameClock;

use clip_links::{ClipLinks, WielderKey};
use local::LocalWeapon;
use peers::PeerBodies;
use track::{ActionTrack, FadePolicy, FiredEvent};

mod clip_links;
mod local;
mod peers;
mod track;

pub(crate) use local::TickOutcome;

/// The class a pawn without provenance wields as, like its weapon mounts.
const DEFAULT_WIELDER: &str = "player";

/// Every player body's weapon action on this machine, for as long as one level.
#[derive(Debug)]
pub(crate) struct WeaponActions {
    links: ClipLinks,
    local: LocalWeapon,
    local_body: ActionTrack,
    /// The class the local body's clips resolve for.
    local_wielder: Option<WielderKey>,
    /// The bodies of the pawns other machines play.
    peers: PeerBodies,
}

impl Default for WeaponActions {
    fn default() -> Self {
        Self {
            links: ClipLinks::default(),
            local: LocalWeapon::default(),
            local_body: ActionTrack::new(FadePolicy::EveryChange),
            local_wielder: None,
            peers: PeerBodies::default(),
        }
    }
}

impl WeaponActions {
    /// Warn about what every player class's starting weapons name and this
    /// machine's models lack. Runs once the level's models are in, and again when a
    /// reload replaces the descriptors.
    pub(crate) fn check_loadouts(&mut self, content: &DataRegistry, models: &HitZoneStore) {
        self.links.check_loadouts(content, models);
    }

    /// Note what the local pawn's weapon did this tick. Runs on every fixed tick of a
    /// peer that simulates its own weapons, since a frame may cover several.
    pub(crate) fn observe_tick(
        &mut self,
        registry: &EntityRegistry,
        content: &DataRegistry,
        models: &HitZoneStore,
        pawn: Option<EntityId>,
        tick_dt: f32,
        outcome: TickOutcome<'_>,
    ) {
        let links = &mut self.links;
        let local_wielder = &mut self.local_wielder;
        let key_of = |weapon| {
            let wielder = pawn.and_then(|pawn| archetype(registry, pawn));
            let wielder = wielder.unwrap_or(DEFAULT_WIELDER);
            let weapon = archetype(registry, weapon)?;
            let (wielder, weapon) = links.body(content, models, wielder, weapon);
            *local_wielder = Some(wielder);
            Some(weapon)
        };
        self.local.observe_tick(
            registry,
            pawn,
            tick_dt,
            outcome,
            key_of,
            &mut self.local_body,
        );
    }

    /// Write every player body's action layer for this frame, after its ticks and
    /// before anything samples a drawn body.
    ///
    /// The local pawn's body plays one only where this peer runs its weapon. Another
    /// machine's pawn plays what [`advance_peers`](Self::advance_peers) last found.
    /// Every other player body is cleared, so one that stops being either cannot
    /// keep a clip. No other mesh is touched: an NPC's own graph plays its
    /// weapon clips.
    pub(crate) fn present(
        &mut self,
        registry: &mut EntityRegistry,
        content: &DataRegistry,
        models: &HitZoneStore,
        pawn: Option<EntityId>,
        connected_client: bool,
        clock: FrameClock,
    ) {
        self.links.sync(content, models);
        let layer = if connected_client {
            self.local.reset();
            self.local_body.reset();
            ActionLayer::default()
        } else {
            // The player hears the view's events, never their own body's.
            self.evaluate_local_body(clock, |_| {})
        };
        registry.for_each_with_kind_mut_reading(
            ComponentKind::Mesh,
            ComponentKind::PlayerMovement,
            |id, mesh, player| {
                let ComponentValue::Mesh(mesh) = mesh else {
                    return;
                };
                if let Some(animation) = mesh.animation.as_mut().filter(|_| player.is_some()) {
                    animation.action = if Some(id) == pawn {
                        layer
                    } else {
                        ActionLayer::default()
                    };
                }
            },
        );
        self.peers.write_layers(registry);
    }

    /// Move the local body to the frame `clock` presents, however it is then drawn.
    fn evaluate_local_body(
        &mut self,
        clock: FrameClock,
        fired: impl FnMut(FiredEvent<'_>),
    ) -> ActionLayer {
        let (links, wielder) = (&self.links, self.local_wielder);
        self.local_body.evaluate(
            self.local.latest_tick() + f64::from(clock.alpha.clamp(0.0, 1.0)),
            clock.tick_dt,
            |weapon, action| links.body_entry(wielder?, weapon, action),
            fired,
        )
    }

    /// Forget the level: what played, what resolved, and which warnings it gave.
    pub(crate) fn clear_level(&mut self) {
        self.local.reset();
        self.local_body.reset();
        self.local_wielder = None;
        self.peers.clear();
        self.links.clear_level();
    }
}

/// The descriptor an entity came from, by which this machine finds its own content.
fn archetype(registry: &EntityRegistry, entity: EntityId) -> Option<&str> {
    let provenance = registry
        .get_component::<DescriptorProvenance>(entity)
        .ok()?;
    Some(&provenance.canonical_name)
}

#[cfg(test)]
mod dev_body_test_fixtures;
#[cfg(test)]
mod dev_body_tests;
#[cfg(test)]
pub(crate) mod machine_test_fixtures;
#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod peers_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unlayered_tests;
