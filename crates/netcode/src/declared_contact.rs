// What a client's declared hit record says of its contact, as the host reads it
// before the shot's damage: the body it names, how the shot flew, its size.
// See: context/lib/networking.md §Combat authority

use std::sync::Arc;

use glam::Vec3;
use postretro_combat_model::AuthorizedShot;
use postretro_entities::EntityRegistry;
use postretro_entities::reactions::emitter::ContactHit;
use postretro_net::wire::{self, NetworkId};

use crate::emission::{ImpactContact, shot_direction};
use crate::{NetworkIdAllocator, PRESENTATION_CONTACT_TARGET, declared_normal};

/// `record` as a contact of `shot`. A body this host has removed is still named,
/// by its network id and what it was. Validates nothing.
pub(crate) fn declared_contact(
    registry: &mut EntityRegistry,
    allocator: &NetworkIdAllocator,
    shot: &AuthorizedShot,
    record: &wire::HitRecord,
) -> ImpactContact {
    let point = Vec3::from_array(record.point);
    let (hit, body) = declared_body(registry, allocator, record.target);
    ImpactContact {
        hit,
        body,
        direction: shot_flight(shot, point),
        radius: contact_radius(shot),
        ..ImpactContact::new(point, declared_normal(record), None)
    }
}

/// The body a record's `target` names, and its name.
fn declared_body(
    registry: &mut EntityRegistry,
    allocator: &NetworkIdAllocator,
    target: u32,
) -> (ContactHit, Option<Arc<str>>) {
    if target == PRESENTATION_CONTACT_TARGET {
        return (ContactHit::World, None);
    }
    let network_id = NetworkId(target);
    match allocator
        .entity_for_network_id(network_id)
        .filter(|&id| registry.exists(id))
    {
        Some(id) => (ContactHit::Entity(id), registry.body_name(id)),
        None => (
            ContactHit::AbsentBody(target),
            allocator.body_name(network_id),
        ),
    }
}

/// The unit way `shot` reached `point`; zero when the shot froze no origin.
pub(crate) fn shot_flight(shot: &AuthorizedShot, point: Vec3) -> Vec3 {
    match shot.projectile_direction {
        Some(direction) => direction,
        None => hitscan_origin(shot).map_or(Vec3::ZERO, |origin| shot_direction(origin, point)),
    }
}

/// Where a cue of `shot` says its contacts were reached from: the eye a ray
/// left, or a point short of the one contact a projectile makes, back along
/// its flight.
pub(crate) fn contacts_origin(shot: &AuthorizedShot, contacts: &[ImpactContact]) -> Option<Vec3> {
    match (shot.projectile_direction, contacts) {
        (Some(direction), [contact, ..]) => Some(contact.point - direction),
        (Some(_), []) => None,
        (None, _) => hitscan_origin(shot),
    }
}

/// A projectile's contact is its centre, this far off the surface.
pub(crate) fn contact_radius(shot: &AuthorizedShot) -> f32 {
    shot.projectile_radius.unwrap_or(0.0)
}

/// A shot with no aim to freeze carries a zero origin.
fn hitscan_origin(shot: &AuthorizedShot) -> Option<Vec3> {
    (shot.fire_origin != Vec3::ZERO).then_some(shot.fire_origin)
}
