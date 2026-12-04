// A remote projectile ends where its drawn body reaches its end: the contact a
// matched impact cue names, or, after its tombstone without one, its newest
// received sample. Flash, burst, impact sound and named events fire together
// there; the tombstone only confirms the end.
// See: context/lib/networking.md §Wire/codec invariants (A remote projectile
// retires where it is drawn) · §Presentation events vs. replicated state

use std::collections::{HashMap, HashSet, VecDeque};

use glam::Vec3;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_net::wire::{NetworkId, WeaponCue, WeaponCueAnchor, WeaponCueKind};

use super::held_cues::names_pawn;
use super::{ClientReplication, RetiredProjectilePresentation};

/// Impacts presented before their projectile mapped, remembered so a record
/// that maps afterwards is never drawn. An entry leaves at its projectile's
/// tombstone; past this bound the oldest leaves first (a network id is never
/// recycled, so a stale entry only guards an id that cannot return).
pub(crate) const MAX_PRESENTED_IMPACTS: usize = 256;

/// Where a matched impact cue ends a flight.
#[derive(Debug, Clone, Copy)]
struct Contact {
    point: Vec3,
    /// Unit flight direction; the clamp plane passes through `point` normal to
    /// it. Zero when the body already sits at the contact.
    direction: Vec3,
    tick: u32,
}

/// End-of-flight state for one mapped remote projectile.
#[derive(Debug, Default)]
struct Flight {
    contact: Option<Contact>,
    /// The matched impact cue, presented on the retirement frame.
    cue: Option<WeaponCue>,
    /// The tombstone's despawn reason, once it applied.
    tombstone: Option<u8>,
    /// Reached its drawn end: undrawn, sampling stopped, mapping kept until
    /// its tombstone so a resend or repair cannot spawn it again.
    retired: bool,
    /// Its one contact flash has fired.
    flashed: bool,
}

/// Remote projectile end-of-flight state, cleared by both replication resets.
#[derive(Debug, Default)]
pub(crate) struct ProjectileRetirement {
    flights: HashMap<NetworkId, Flight>,
    presented_impacts: HashSet<NetworkId>,
    presented_order: VecDeque<NetworkId>,
    /// Contact flashes due this frame, spawned with descriptors after sampling.
    pub(crate) flashes: Vec<RetiredProjectilePresentation>,
    /// Matched cues due this frame: their projectile reached its contact.
    pub(crate) cues: Vec<WeaponCue>,
}

impl ProjectileRetirement {
    pub(crate) fn clear(&mut self) {
        self.flights.clear();
        self.presented_impacts.clear();
        self.presented_order.clear();
        self.flashes.clear();
        self.cues.clear();
    }

    fn remember_presented_impact(&mut self, network_id: NetworkId) {
        if self.presented_impacts.insert(network_id) {
            if self.presented_order.len() == MAX_PRESENTED_IMPACTS
                && let Some(oldest) = self.presented_order.pop_front()
            {
                self.presented_impacts.remove(&oldest);
            }
            self.presented_order.push_back(network_id);
        }
    }

    fn forget_presented_impact(&mut self, network_id: NetworkId) -> bool {
        if self.presented_impacts.remove(&network_id) {
            self.presented_order.retain(|id| *id != network_id);
            true
        } else {
            false
        }
    }

    /// Entries held, for the resource-bound tests.
    #[cfg(test)]
    pub(crate) fn len(&self) -> (usize, usize) {
        (self.flights.len(), self.presented_impacts.len())
    }
}

fn contact_point(cue: &WeaponCue) -> Option<Vec3> {
    match &cue.anchor {
        WeaponCueAnchor::Contacts(contacts) => contacts
            .first()
            .map(|contact| Vec3::from_array(contact.point)),
        WeaponCueAnchor::Entity { .. } => None,
    }
}

/// The projectile an impact cue names, if it names one.
fn cue_projectile(cue: &WeaponCue) -> Option<NetworkId> {
    (cue.kind == WeaponCueKind::Impact)
        .then_some(cue.projectile)
        .flatten()
}

/// What becomes of an arriving or released cue.
pub(crate) enum CueRoute {
    /// Present now.
    Present(WeaponCue),
    /// Wait in the held store for its tick.
    Hold(WeaponCue),
    /// Matched to its flying projectile: presents at its drawn contact.
    Matched,
}

impl ClientReplication {
    fn is_flying_projectile(&self, network_id: NetworkId) -> bool {
        self.map.contains_key(&network_id)
            && self.projectile_presentations.contains_key(&network_id)
            && self
                .retirement
                .flights
                .get(&network_id)
                .is_none_or(|flight| !flight.retired)
    }

    fn hits_local_pawn(&self, cue: &WeaponCue) -> bool {
        self.local_pawn.is_some_and(|pawn| names_pawn(cue, pawn))
    }

    /// Bind `cue` to its flying projectile `network_id`: the flight clamps at a
    /// plane through the contact, normal to its direction.
    fn match_cue(&mut self, network_id: NetworkId, cue: WeaponCue) {
        let point = contact_point(&cue).unwrap_or(Vec3::ZERO);
        let from = self.interp.oldest_position(network_id).unwrap_or(point);
        let direction = (point - from).normalize_or_zero();
        let flight = self.retirement.flights.entry(network_id).or_default();
        flight.contact = Some(Contact {
            point,
            direction,
            tick: cue.tick,
        });
        // A second impact cue for one flight never drops the first unfired.
        if let Some(displaced) = flight.cue.replace(cue) {
            self.retirement.cues.push(displaced);
        }
    }

    /// Route an arriving cue. A cue naming a flying projectile matches it and
    /// never presents before the drawn contact; a later cue for a projectile
    /// that already ended adds its burst and sound now.
    pub(super) fn route_arriving_cue(&mut self, cue: WeaponCue) -> CueRoute {
        let Some(projectile) = cue_projectile(&cue) else {
            return CueRoute::Hold(cue);
        };
        if self.hits_local_pawn(&cue) {
            return CueRoute::Hold(cue);
        }
        if self
            .retirement
            .flights
            .get(&projectile)
            .is_some_and(|flight| flight.retired)
        {
            return CueRoute::Present(cue);
        }
        if self.is_flying_projectile(projectile) {
            self.match_cue(projectile, cue);
            return CueRoute::Matched;
        }
        CueRoute::Hold(cue)
    }

    /// Route a cue the held store released this frame. A cue whose projectile
    /// mapped while it waited matches it; a hit on the local pawn retires
    /// its projectile now, hidden or not; an impact whose projectile is not
    /// mapped presents without a flash and keeps that projectile undrawn.
    pub(super) fn route_released_cue(
        &mut self,
        registry: &mut EntityRegistry,
        cue: WeaponCue,
    ) -> CueRoute {
        let Some(projectile) = cue_projectile(&cue) else {
            return CueRoute::Present(cue);
        };
        let mapped = self.map.contains_key(&projectile);
        if self.hits_local_pawn(&cue) {
            if mapped {
                let point = contact_point(&cue).unwrap_or(Vec3::ZERO);
                let flight = self.retirement.flights.entry(projectile).or_default();
                flight.cue = None;
                self.retire(registry, projectile, point, true);
            } else if !self.late_baselines.knows(projectile) {
                self.retirement.remember_presented_impact(projectile);
            }
            return CueRoute::Present(cue);
        }
        if self.is_flying_projectile(projectile) {
            self.match_cue(projectile, cue);
            return CueRoute::Matched;
        }
        // An identity already mapped once has been retired: its tombstone has
        // applied, so no record can map it again and nothing needs guarding.
        if !mapped && !self.late_baselines.knows(projectile) {
            self.retirement.remember_presented_impact(projectile);
        }
        CueRoute::Present(cue)
    }

    /// A projectile just mapped: an impact cue for it that arrived before its
    /// first record stops waiting on its tick and waits on the flight.
    /// A hit on the local pawn keeps its arrival-frame route.
    pub(super) fn adopt_held_cue(&mut self, network_id: NetworkId) {
        let Some(cue) = self.held_cues.take_projectile(network_id) else {
            return;
        };
        if self.hits_local_pawn(&cue) {
            // Back into the store, so it releases with its shot's held cues.
            self.held_cues.restore(cue, &mut self.early_cues);
        } else {
            self.match_cue(network_id, cue);
        }
    }

    /// A projectile record maps after its impact already presented: it is
    /// never drawn and never flashes. Returns whether it was such a record.
    pub(super) fn map_after_presented_impact(
        &mut self,
        registry: &mut EntityRegistry,
        network_id: NetworkId,
        entity_id: EntityId,
    ) -> bool {
        if !self.retirement.presented_impacts.contains(&network_id) {
            return false;
        }
        let _ = registry.set_drawn(entity_id, false);
        let flight = self.retirement.flights.entry(network_id).or_default();
        flight.retired = true;
        flight.flashed = true;
        true
    }

    /// A projectile presentation's tombstone: acked on receipt by the caller.
    /// Returns `true` when the body should leave the registry now (it already
    /// reached its end, or never drew); `false` keeps it flying to its end.
    pub(super) fn tombstone_projectile(&mut self, network_id: NetworkId, reason: u8) -> bool {
        if self.retirement.forget_presented_impact(network_id) {
            self.retirement.flights.remove(&network_id);
            return true;
        }
        let is_projectile = self.projectile_presentations.contains_key(&network_id)
            || self.retirement.flights.contains_key(&network_id);
        if !is_projectile || !self.map.contains_key(&network_id) {
            self.retirement.flights.remove(&network_id);
            return true;
        }
        let flight = self.retirement.flights.entry(network_id).or_default();
        if flight.retired {
            self.retirement.flights.remove(&network_id);
            return true;
        }
        flight.tombstone = Some(reason);
        false
    }

    /// Whether `network_id`'s flight already ended: sampling skips it.
    pub(super) fn projectile_retired(&self, network_id: NetworkId) -> bool {
        self.retirement
            .flights
            .get(&network_id)
            .is_some_and(|flight| flight.retired)
    }

    /// Before the presentation gate: a flight whose contact the render tick
    /// reached (the first received sample at or after the cue's tick) retires
    /// on this frame, hidden or not, so a body that never emerged never draws
    /// away from its contact. Returns whether it retired.
    pub(super) fn retire_if_contact_due(
        &mut self,
        registry: &mut EntityRegistry,
        network_id: NetworkId,
        render_server_tick: f64,
    ) -> bool {
        let Some(contact) = self
            .retirement
            .flights
            .get(&network_id)
            .and_then(|flight| flight.contact)
        else {
            return false;
        };
        let due = self
            .interp
            .first_sample_tick_at_or_after(network_id, contact.tick)
            .is_some_and(|tick| render_server_tick >= f64::from(tick));
        if due {
            self.retire(registry, network_id, contact.point, true);
        }
        due
    }

    /// After sampling: clamp the drawn pose at its end. A matched flight
    /// retires on the first frame its body reaches the contact plane; a
    /// tombstoned flight with no contact retires at its newest sample, never
    /// extrapolating past it. Returns the pose to present, or `None` once it
    /// retired this frame.
    pub(super) fn clamp_flight_end(
        &mut self,
        registry: &mut EntityRegistry,
        network_id: NetworkId,
        render_server_tick: f64,
        pose: Transform,
    ) -> Option<Transform> {
        let Some(flight) = self.retirement.flights.get(&network_id) else {
            return Some(pose);
        };
        if let Some(contact) = flight.contact {
            // A tombstoned flight whose newest sample the render tick reached
            // has nothing left to draw toward: end it at the contact even if
            // no later sample ever carried the end pose.
            let tombstoned_and_drained = flight.tombstone.is_some()
                && self
                    .interp
                    .newest_sample(network_id)
                    .is_some_and(|(tick, _)| render_server_tick >= f64::from(tick));
            if tombstoned_and_drained
                || (pose.position - contact.point).dot(contact.direction) >= 0.0
            {
                self.retire(registry, network_id, contact.point, true);
                return None;
            }
            return Some(pose);
        }
        if let Some(reason) = flight.tombstone
            && let Some((newest_tick, newest)) = self.interp.newest_sample(network_id)
            && render_server_tick >= f64::from(newest_tick)
        {
            let flash = reason == super::super::PROJECTILE_CONTACT_DESPAWN_REASON;
            self.retire(registry, network_id, newest.position, flash);
            return None;
        }
        Some(pose)
    }

    /// End a flight at `point`: undrawn from this frame, its one flash and its
    /// matched cue due now. It stays mapped and undrawn until its tombstone; one
    /// whose tombstone already applied leaves the registry on the next sweep,
    /// so every draw path (ghost membership included) first sees it undrawn
    /// rather than gone.
    fn retire(
        &mut self,
        registry: &mut EntityRegistry,
        network_id: NetworkId,
        point: Vec3,
        flash: bool,
    ) {
        let Some(&entity_id) = self.map.get(&network_id) else {
            return;
        };
        let flight = self.retirement.flights.entry(network_id).or_default();
        if flight.retired {
            return;
        }
        flight.retired = true;
        let cue = flight.cue.take();
        let flash_now = flash && !std::mem::replace(&mut flight.flashed, true);
        if flash_now
            && let Ok(provenance) = registry.get_component::<DescriptorProvenance>(entity_id)
            && provenance.spawn_path == DescriptorSpawnPath::ProjectilePresentation
        {
            let transform = registry
                .get_component::<Transform>(entity_id)
                .copied()
                .unwrap_or_default();
            self.retirement.flashes.push(RetiredProjectilePresentation {
                entity_class: provenance.canonical_name.clone(),
                transform: Transform {
                    position: point,
                    ..transform
                },
            });
        }
        if let Some(cue) = cue {
            self.retirement.cues.push(cue);
        }
        let _ = registry.set_presentation_transform(
            entity_id,
            Transform {
                position: point,
                ..registry
                    .get_component::<Transform>(entity_id)
                    .copied()
                    .unwrap_or_default()
            },
        );
        let _ = registry.set_drawn(entity_id, false);
        self.end_emergence(registry, network_id);
    }

    /// The clamp plane of `network_id`'s known contact, as `(point, normal)`.
    pub(super) fn flight_contact_plane(&self, network_id: NetworkId) -> Option<(Vec3, Vec3)> {
        let contact = self.retirement.flights.get(&network_id)?.contact?;
        Some((contact.point, contact.direction))
    }

    /// Remove every retired flight whose tombstone has applied. Runs at the
    /// start of each sampling pass, a frame after the retirement it follows.
    pub(super) fn sweep_retired_tombstoned(&mut self, registry: &mut EntityRegistry) {
        let done: Vec<NetworkId> = self
            .retirement
            .flights
            .iter()
            .filter(|(_, flight)| flight.retired && flight.tombstone.is_some())
            .map(|(network_id, _)| *network_id)
            .collect();
        for network_id in done {
            self.retirement.flights.remove(&network_id);
            self.apply_despawn_now(registry, network_id);
        }
    }

    /// Before the render clock names a tick, remotes present at once: every
    /// flight with a known end retires there now (its contact, or after its
    /// tombstone its newest sample), and every retiring enemy leaves.
    pub(crate) fn end_pending_presentation_without_clock(&mut self, registry: &mut EntityRegistry) {
        self.sweep_retired_tombstoned(registry);
        let ends: Vec<(NetworkId, Vec3, bool)> = self
            .retirement
            .flights
            .iter()
            .filter(|(_, flight)| !flight.retired)
            .filter_map(|(network_id, flight)| {
                if let Some(contact) = flight.contact {
                    return Some((*network_id, contact.point, true));
                }
                let reason = flight.tombstone?;
                let (_, newest) = self.interp.newest_sample(*network_id)?;
                Some((
                    *network_id,
                    newest.position,
                    reason == super::super::PROJECTILE_CONTACT_DESPAWN_REASON,
                ))
            })
            .collect();
        for (network_id, point, flash) in ends {
            self.retire(registry, network_id, point, flash);
        }
        self.remove_due_enemies(registry, f64::INFINITY);
    }

    /// Forget a cleared identity's flight. A presented-impact entry stays until
    /// the tombstone.
    pub(super) fn forget_flight(&mut self, network_id: NetworkId) {
        self.retirement.flights.remove(&network_id);
    }

    /// Drain this frame's contact flashes.
    pub(crate) fn take_projectile_flashes(&mut self) -> Vec<RetiredProjectilePresentation> {
        std::mem::take(&mut self.retirement.flashes)
    }
}
