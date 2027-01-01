// Weapon actions: each weapon's clips, played on its wielder's drawn body over its
// locomotion, and the local weapon's on the first-person weapon.
// See: context/lib/entity_model.md §7b

use postretro_entities::components::mesh::ActionLayer;
use postretro_entities::{
    ComponentKind, ComponentValue, DataRegistry, DescriptorProvenance, EntityId, EntityRegistry,
};

use crate::netcode::DEFAULT_WIELDER_CLASS;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::seam_carry::Heirs;
use crate::viewmodel::motion::FrameClock;

use arms::HoldClock;
use client::view_weapon;
use clip_links::{ClipLinks, WielderKey};
use local::LocalWeapon;
use peers::PeerBodies;
use track::{ActionTrack, FadePolicy, FiredEvent};
use view::WeaponView;

mod arms;
mod client;
mod clip_links;
mod clip_marks;
mod host_reload;
mod local;
mod peers;
mod plays;
mod quick_view;
mod track;
mod view;
mod view_links;
mod weapon_links;

pub(crate) use client::PredictedTick;
pub(crate) use clip_marks::run_clip_marks;
pub(crate) use host_reload::{HostAnswers, HostView};
pub(crate) use local::TickOutcome;

/// The weapon action of every player body on this machine, and of its own player's
/// first-person weapon, for as long as one level.
#[derive(Clone, Debug)]
pub(crate) struct WeaponActions {
    links: ClipLinks,
    local: LocalWeapon,
    local_body: ActionTrack,
    /// The class the local body's clips resolve for.
    local_wielder: Option<WielderKey>,
    /// The bodies of the pawns whose weapon another machine runs.
    peers: PeerBodies,
    view: WeaponView,
    hold_clock: HoldClock,
}

impl Default for WeaponActions {
    fn default() -> Self {
        Self {
            links: ClipLinks::default(),
            local: LocalWeapon::default(),
            local_body: ActionTrack::new(FadePolicy::EveryChange),
            local_wielder: None,
            peers: PeerBodies::default(),
            view: WeaponView::default(),
            hold_clock: HoldClock::default(),
        }
    }
}

impl WeaponActions {
    /// Warn about what this machine's models lack of the clips that every weapon's
    /// view, and every player class's starting weapons on its body, name, and of what
    /// every player class's arms need. Runs once the level's models are in, and again
    /// when a reload replaces the descriptors.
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
        let known = |weapon| {
            let wielder = pawn.and_then(|pawn| archetype(registry, pawn));
            let wielder = wielder.unwrap_or(DEFAULT_WIELDER_CLASS);
            let known = view_weapon(links, registry, content, models, weapon)?;
            let (wielder, _) = links.body(content, models, wielder, archetype(registry, weapon)?);
            *local_wielder = Some(wielder);
            Some(known)
        };
        self.local.observe_tick(
            registry,
            pawn,
            tick_dt,
            outcome,
            known,
            self.view.local_tracks(Some(&mut self.local_body)),
        );
    }

    /// Write every player body's action layer for this frame, after its ticks and
    /// before anything samples a drawn body.
    ///
    /// The local pawn's body plays its own weapon machine where this peer runs one. Every
    /// other pawn, a connected client's own among them, plays what
    /// [`advance_peers`](Self::advance_peers) last found. A body that stops being either
    /// is cleared, so it cannot keep a clip. No other mesh is touched: an NPC's own graph
    /// plays its weapon clips.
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
        // A pawn taken over since the view was presented has a body of its own.
        let layer = if connected_client || self.local.pawn() != pawn {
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
            self.local.presented(clock),
            clock.tick_dt,
            |weapon, action| links.body_entry(wielder?, weapon, action),
            fired,
        )
    }

    /// Whose weapon the local tracks watch, and at which tick they are.
    #[cfg(test)]
    pub(crate) fn watching(&self) -> (Option<EntityId>, f64) {
        (self.local.pawn(), self.local.latest_tick())
    }

    /// Past a seam: the local pawn's clips play on, on the body and weapons that
    /// stand in for its own. All else goes, as in [`Self::clear_level`].
    pub(crate) fn pass_to(&mut self, heirs: &Heirs) {
        if !self.local.pass_to(heirs) {
            self.clear_level();
            return;
        }
        self.peers.clear();
        self.links.pass_to_level(self.local_wielder);
    }

    /// Forget the level: what played, what resolved, and which warnings it gave.
    pub(crate) fn clear_level(&mut self) {
        self.local.reset();
        self.local_body.reset();
        self.local_wielder = None;
        self.peers.clear();
        self.view.reset();
        self.hold_clock = HoldClock::default();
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
mod app_tests;
#[cfg(test)]
mod charge_clip_tests;
#[cfg(test)]
mod clip_marks_test_fixtures;
#[cfg(test)]
mod clip_marks_tests;
#[cfg(test)]
pub(crate) mod dev_body_test_fixtures;
#[cfg(test)]
mod dev_body_tests;
#[cfg(test)]
mod hot_reload_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
pub(crate) mod machine_test_fixtures;
#[cfg(test)]
mod machine_tests;
#[cfg(test)]
pub(crate) mod melee_test_fixtures;
#[cfg(test)]
mod peer_strike_tests;
#[cfg(test)]
mod peers_tests;
#[cfg(test)]
mod quick_swing_tests;
#[cfg(test)]
mod real_viewmodel_tests;
#[cfg(test)]
mod sampling_cost_measurement;
#[cfg(test)]
mod strike_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unlayered_tests;
#[cfg(test)]
mod view_tests;
