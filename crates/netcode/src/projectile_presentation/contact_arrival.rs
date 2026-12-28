// A client direct shot's host flight flying on to a contact its HIT named early,
// and the host impact presentation held for that arrival.
// See: context/lib/networking.md §Wire/codec invariants (A remote projectile
// retires where it is drawn)

use glam::Vec3;
use postretro_combat_model::ShotId;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_net::wire::NetworkId;

use crate::collision::moving::CombinedCollisionWorld;
use crate::emission::{Emitter, WeaponEmission};
use crate::weapon;

use super::{HostProjectilePresentations, PresentationFlight};

/// Where a client's projectile ended, as the host settled it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectileContact {
    pub point: Vec3,
    /// On a sky face: the flight ends there and nothing marks it.
    pub on_sky: bool,
}

impl From<Vec3> for ProjectileContact {
    fn from(point: Vec3) -> Self {
        Self {
            point,
            on_sky: false,
        }
    }
}

/// The projectile presentation a HIT's contact names, and when its flight
/// reaches that contact on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectileContactPresentation {
    /// The shot's projectile presentation; the impact cue names it.
    pub network_id: NetworkId,
    /// Host ticks after the ingesting one until the flight reaches the contact:
    /// 0 when that tick's advance arrives there. The impact cue names the
    /// arrival tick.
    pub arrival_ticks: u32,
    /// The host's burst, impact sound and named events wait for the arrival
    /// ([`HostProjectilePresentations::present_impacts_on_arrival`]) instead
    /// of presenting on ingestion.
    pub presents_on_arrival: bool,
}

impl ProjectileContactPresentation {
    /// A flight already at its contact, or one that never flies on to it.
    pub fn at_contact(network_id: NetworkId) -> Self {
        Self {
            network_id,
            arrival_ticks: 0,
            presents_on_arrival: false,
        }
    }
}

/// One client direct shot whose contact its flight has not reached: its
/// `impact` emission, once the HIT's ingestion produced one.
#[derive(Debug)]
pub(super) struct ArrivalImpact {
    shot_id: ShotId,
    emission: Option<WeaponEmission>,
}

impl PresentationFlight {
    /// Host ticks after this one until a straight-line flight at its current
    /// pose reaches its noted contact: 0 when this tick's advance arrives
    /// there. Each advance short of it flies one ordinary step (speed × `dt`);
    /// a flight already past the contact, at the end of its path, or whose
    /// path ends within the step arrives at once. `None` with no contact
    /// pending. Measured once, at intake.
    pub(super) fn ticks_to_contact(
        &self,
        registry: &EntityRegistry,
        id: EntityId,
        dt: f32,
    ) -> Option<u32> {
        let Self::StraightLine {
            direction,
            speed,
            remaining_range,
            remaining_lifetime,
            path_finished,
            contact_point: Some(contact),
            endpoint: None,
            marched: false,
            ..
        } = self
        else {
            return None;
        };
        let Ok(pose) = registry.get_component::<Transform>(id) else {
            return Some(0);
        };
        let step = speed * dt;
        if *path_finished || !step.is_finite() || step <= 0.0 {
            return Some(0);
        }
        let distance = (*contact - pose.position).dot(*direction);
        let remaining_path = remaining_range.min(speed * remaining_lifetime);
        // Both shrink by one step per advance short of the contact; the flight
        // arrives on the advance that begins within one step of either.
        let ticks = (distance / step).ceil().min((remaining_path / step).ceil()) - 1.0;
        // NaN and anything below one tick arrive now.
        Some(if ticks >= 1.0 { ticks as u32 } else { 0 })
    }
}

impl HostProjectilePresentations {
    /// Retain a validated contact on the shot's remote-fire flight, which
    /// flies on to it at its speed (`dt` is the host fixed tick `advance`
    /// runs), and answer the shot's presentation and when it arrives. A live
    /// flight's impact then presents on its arrival. A shot whose flight
    /// already retired still names it, at its contact. Unknown shots answer
    /// `None`, so contact state cannot leak forward into a later presentation.
    pub fn note_contact(
        &mut self,
        registry: &EntityRegistry,
        shot_id: ShotId,
        contact: impl Into<ProjectileContact>,
        dt: f32,
    ) -> Option<ProjectileContactPresentation> {
        let contact = contact.into();
        for (&id, flight) in &mut self.flights {
            if let PresentationFlight::StraightLine {
                network_id,
                shot_id: live,
                contact_point,
                contact_on_sky,
                endpoint: None,
                marched: false,
                ..
            } = flight
                && *live == shot_id
            {
                let network_id = *network_id;
                *contact_point = Some(contact.point);
                *contact_on_sky = contact.on_sky;
                let arrival_ticks = flight.ticks_to_contact(registry, id, dt).unwrap_or(0);
                // `advance` counts this down rather than measuring again, so
                // the arrival lands on the tick the cue names.
                if let PresentationFlight::StraightLine {
                    contact_ticks_left, ..
                } = flight
                {
                    *contact_ticks_left = arrival_ticks;
                }
                if !self
                    .arrival_impacts
                    .iter()
                    .any(|held| held.shot_id == shot_id)
                {
                    self.arrival_impacts.push(ArrivalImpact {
                        shot_id,
                        emission: None,
                    });
                }
                return Some(ProjectileContactPresentation {
                    network_id,
                    arrival_ticks,
                    presents_on_arrival: true,
                });
            }
        }
        self.presentation_for_shot(shot_id)
            .map(ProjectileContactPresentation::at_contact)
    }

    /// Present each remote impact on the tick its flight reaches the contact.
    /// Runs after `advance`, before the tick's impacts reach the drains: an
    /// impact whose flight has not arrived leaves `impacts` and is held; a
    /// held one whose flight arrived (or is gone) bursts on the host and
    /// rejoins `impacts`, for its sound and named events. Every other impact
    /// (hitscan, marched, a flight already at its contact) passes through.
    /// `world` is this tick's, movers included, for what each contact struck.
    pub fn present_impacts_on_arrival(
        &mut self,
        registry: &mut EntityRegistry,
        world: &CombinedCollisionWorld<'_>,
        impacts: &mut Vec<WeaponEmission>,
    ) {
        if self.arrival_impacts.is_empty() {
            return;
        }
        let mut index = 0;
        while index < impacts.len() {
            let held = impacts[index].shot_id.and_then(|shot| {
                self.arrival_impacts
                    .iter_mut()
                    .find(|held| held.shot_id == shot && held.emission.is_none())
            });
            match held {
                Some(held) => held.emission = Some(impacts.remove(index)),
                None => index += 1,
            }
        }
        let mut index = 0;
        while index < self.arrival_impacts.len() {
            if self.awaits_arrival(self.arrival_impacts[index].shot_id) {
                index += 1;
                continue;
            }
            let Some(emission) = self.arrival_impacts.remove(index).emission else {
                continue;
            };
            if let Emitter::Contacts(contacts) = &emission.emitter {
                weapon::spawn_impact_effects_for_contacts(
                    registry,
                    contacts,
                    &weapon::BurstSource {
                        weapon: emission.weapon.as_deref(),
                        damage_type: emission.damage_type.as_ref(),
                        world: Some(world),
                        late_secs: 0.0,
                    },
                );
            }
            impacts.push(emission);
        }
    }

    /// Whether `shot_id`'s flight still flies toward a noted contact.
    fn awaits_arrival(&self, shot_id: ShotId) -> bool {
        self.flights.values().any(|flight| {
            matches!(
                flight,
                PresentationFlight::StraightLine {
                    shot_id: live,
                    contact_point: Some(_),
                    endpoint: None,
                    marched: false,
                    ..
                } if *live == shot_id
            )
        })
    }
}
