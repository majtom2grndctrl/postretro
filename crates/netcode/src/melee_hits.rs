// Host judgment of a strike's declared contacts, one client tick at a time.
// See: context/lib/networking.md §Combat authority: FIRE vs HIT

use glam::Vec3;
use postretro_combat_model::{AuthorizedShot, MeleeShot, OpenAuthorizedShot};
use postretro_entities::{ContactHit, EntityId, EntityRegistry, FriendlyFireVerdict};
use postretro_foundation::PlayerMovementComponent;
use postretro_net::wire;
use postretro_physics::collision::{self, CollisionWorld, StopRule};
use postretro_sim::body_line::BodyLine;
use postretro_sim::weapon::melee::{
    push::push_direction, shape::StrikeShape, sweep::MAX_STRIKE_VICTIMS,
};

use crate::command_queue::kept_facings::KeptFacing;
use crate::declared_contact::declared_contact;
use crate::prediction::client_tick_le;
use crate::{
    ActivationOutcome, HIT_RANGE_TOLERANCE, HitDeclarationResult, HostHitIngestContext,
    PendingHitDeclaration, WeaponImpact, emission, shot_verdict, verdict_lands, weapon,
};

/// A point this close to the eye has no line to test: nothing stands between.
const TOUCHING: f32 = 1.0e-5;

/// Take one tick's contacts for an open swing, or `None` when the declaration
/// names no swing of this client's. The shot stays open: later ticks of the
/// window may find more victims.
pub(crate) fn ingest(
    context: &mut HostHitIngestContext<'_>,
    pending: &PendingHitDeclaration,
    mut on_impact: impl FnMut(&mut EntityRegistry),
) -> Option<HitDeclarationResult> {
    let shot_id = crate::wire_convert::shot_id_from_wire(pending.declaration.shot_id);
    let open = context
        .open_shots
        .get(shot_id)
        .filter(|open| open.owner_client_id == pending.client_id)?;
    let mut melee = open.shot.melee.clone()?;
    if context.owners.owner_of(open.shot.pawn) != Some(pending.client_id) {
        return None;
    }
    let damage_type = context
        .registry
        .dealt_damage_type_name(open.shot.damage_type);
    let mut result = HitDeclarationResult {
        sounds: open.shot.sounds.clone(),
        action: open.shot.action.clone(),
        weapon: open
            .shot
            .source_weapon
            .clone()
            .or_else(|| emission::descriptor_name(context.registry, open.shot.weapon)),
        damage_type,
        fire_accepted: true,
        repeat: std::mem::replace(&mut melee.answered, true),
        ..Default::default()
    };
    if let Some(shape) = swing_at(context.registry, &open, &melee, pending) {
        melee.judged = Some(pending.declaration.client_tick);
        result.origin = Some(shape.body.eye);
        // An honest sweep names no more bodies than one strike may hit. Each is
        // named before the first is hurt: a policy of one may remove another.
        let mut named = Vec::new();
        for record in pending.declaration.records.iter().take(MAX_STRIKE_VICTIMS) {
            let mut contact =
                declared_contact(context.registry, context.allocator, &open.shot, record);
            contact.direction = emission::shot_direction(shape.body.eye, contact.point);
            named.push((record, contact));
        }
        for (record, contact) in named {
            let Some(struck) = judge(context, &open.shot, &melee, shape, record, &contact) else {
                continue;
            };
            melee.struck.push(record.target);
            if let Struck::Live(target, verdict) = struck {
                hurt(
                    context,
                    &open.shot,
                    shape,
                    (target, verdict),
                    record,
                    &contact,
                    &mut result,
                );
                on_impact(context.registry);
            }
            result.contacts.push(contact);
        }
    }
    if let Some(stored) = context.open_shots.shots.get_mut(&shot_id) {
        stored.shot.melee = Some(melee);
    }
    Some(result)
}

/// The shape the strike swept on the declared tick: its own yaw, from the pawn
/// as it stands now. `None` outside the window, for a tick already judged, or for
/// one whose command never arrived.
fn swing_at(
    registry: &EntityRegistry,
    open: &OpenAuthorizedShot,
    melee: &MeleeShot,
    pending: &PendingHitDeclaration,
) -> Option<StrikeShape> {
    let tick = pending.declaration.client_tick;
    // Declarations arrive in the order they were made, one for a tick. A repeat
    // would buy its records' sight lines again.
    if !melee.open_on(tick)
        || melee
            .judged
            .is_some_and(|judged| client_tick_le(tick, judged))
    {
        return None;
    }
    let KeptFacing {
        yaw,
        teleport_yaw_stamp,
    } = pending.facing?;
    let movement = registry
        .get_component::<PlayerMovementComponent>(open.shot.pawn)
        .ok()?;
    let reach = open.shot.range * HIT_RANGE_TOLERANCE;
    reach.is_finite().then_some(StrikeShape {
        body: BodyLine::of(registry, open.shot.pawn, 0.0)?,
        yaw: crate::wire_convert::facing_in_teleport_frame(
            yaw,
            movement.teleport.accumulated_yaw,
            teleport_yaw_stamp,
        ),
        arc_degrees: melee.arc_degrees,
        reach,
    })
}

/// What a contact the host takes struck.
enum Struck {
    Live(EntityId, FriendlyFireVerdict),
    /// A body this host has removed or is about to: shown, as a ray's hit on one
    /// is, and hurt no more.
    Gone,
}

/// Judge one declared contact. `None` refuses it whole.
fn judge(
    context: &HostHitIngestContext<'_>,
    shot: &AuthorizedShot,
    melee: &MeleeShot,
    shape: StrikeShape,
    record: &wire::HitRecord,
    contact: &emission::ImpactContact,
) -> Option<Struck> {
    let registry = &*context.registry;
    let point = contact.point;
    let struck = match contact.hit {
        ContactHit::World => return None,
        ContactHit::AbsentBody(_) => Struck::Gone,
        ContactHit::Entity(target) if !registry.exists(target) => Struck::Gone,
        ContactHit::Entity(target) => {
            let verdict = shot_verdict(registry, context.friendly_fire, shot, target);
            if target == shot.pawn || registry.rays_pass(target) || !verdict_lands(verdict) {
                return None;
            }
            if crate::scripting_systems::health::shot_damage_eligible(registry, target, false) {
                Struck::Live(target, verdict)
            } else {
                Struck::Gone
            }
        }
    };
    let reached = melee.struck.len() < MAX_STRIKE_VICTIMS
        && !melee.struck.contains(&record.target)
        && point.is_finite()
        && shape.body.distance(point) <= shape.reach
        && shape.arc_admits(point)
        && in_sight(shape.body.eye, point, context.collision_world);
    reached.then_some(struck)
}

/// Deal one live contact's damage and push.
fn hurt(
    context: &mut HostHitIngestContext<'_>,
    shot: &AuthorizedShot,
    shape: StrikeShape,
    (target, verdict): (EntityId, FriendlyFireVerdict),
    record: &wire::HitRecord,
    contact: &emission::ImpactContact,
    result: &mut HitDeclarationResult,
) {
    let registry = &mut *context.registry;
    let impact = WeaponImpact {
        point: contact.point,
        normal: contact.normal,
        direction: contact.direction,
        target: Some(target),
        zone: record.zone.clone(),
        outcome: ActivationOutcome::Hit(weapon::DamagePayload {
            amount: shot.damage,
            // The declared point never steers the push.
            impulse: shot.knockback.as_ref().map_or(Vec3::ZERO, |knockback| {
                knockback.impulse(shape.yaw, push_direction(registry, shot.pawn, target))
            }),
            damage_type: shot.damage_type,
        }),
    };
    if crate::sim::apply_gated_weapon_impact(
        registry,
        verdict,
        crate::sim::allegiance::AllegianceStamp::frozen(shot.pawn, shot.pawn_faction),
        shot.weapon,
        Some(shot.pawn),
        Some(shot.pawn_life),
        &impact,
        shot.credit_source.clone(),
        shot.damage,
        Some(contact.point),
    ) && crate::sim::player_life::is_player_pawn(registry, target)
    {
        result.damaged_pawns.push(target);
    }
    result.hit_accepted = true;
}

fn in_sight(eye: Vec3, point: Vec3, world: &CollisionWorld) -> bool {
    eye.distance(point) <= TOUCHING || collision::line_of_sight(eye, point, world, StopRule::Shots)
}
