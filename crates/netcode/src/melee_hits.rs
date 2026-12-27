// Host judgment of a strike's declared contacts, one client tick at a time.
// See: context/lib/networking.md §Combat authority: FIRE vs HIT

use glam::Vec3;
use postretro_combat_model::{AuthorizedShot, MeleeShot, OpenAuthorizedShot};
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::PlayerMovementComponent;
use postretro_net::wire;
use postretro_physics::collision::{self, CollisionWorld, StopRule};
use postretro_sim::body_line::BodyLine;
use postretro_sim::weapon::melee::{
    push::push_direction, shape::StrikeShape, sweep::MAX_STRIKE_VICTIMS,
};

use crate::command_queue::kept_facings::KeptFacing;
use crate::prediction::client_tick_le;
use crate::{
    ActivationOutcome, HIT_RANGE_TOLERANCE, HitDeclarationResult, HostHitIngestContext, NetworkId,
    PendingHitDeclaration, WeaponImpact, declared_normal, emission, shot_verdict, verdict_lands,
    weapon,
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
    let mut result = HitDeclarationResult {
        sounds: open.shot.sounds.clone(),
        action: open.shot.action.clone(),
        weapon: open
            .shot
            .source_weapon
            .clone()
            .or_else(|| emission::descriptor_name(context.registry, open.shot.weapon)),
        fire_accepted: true,
        repeat: std::mem::replace(&mut melee.answered, true),
        ..Default::default()
    };
    if let Some(shape) = swing_at(context.registry, &open, &melee, pending) {
        melee.judged = Some(pending.declaration.client_tick);
        // An honest sweep names no more bodies than one strike may hit.
        for record in pending.declaration.records.iter().take(MAX_STRIKE_VICTIMS) {
            let Some(target) = strike(context, &open.shot, &melee, shape, record, &mut result)
            else {
                continue;
            };
            melee.struck.push(target);
            on_impact(context.registry);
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

/// Land one declared contact, naming the body it hit.
fn strike(
    context: &mut HostHitIngestContext<'_>,
    shot: &AuthorizedShot,
    melee: &MeleeShot,
    shape: StrikeShape,
    record: &wire::HitRecord,
    result: &mut HitDeclarationResult,
) -> Option<EntityId> {
    let registry = &mut *context.registry;
    let target = context
        .allocator
        .entity_for_network_id(NetworkId(record.target))?;
    let point = Vec3::from_array(record.point);
    let verdict = shot_verdict(registry, context.friendly_fire, shot, target);
    let lands = target != shot.pawn
        && melee.struck.len() < MAX_STRIKE_VICTIMS
        && !melee.struck.contains(&target)
        && crate::scripting_systems::health::shot_damage_eligible(registry, target, false)
        && verdict_lands(verdict)
        && point.is_finite()
        && shape.body.distance(point) <= shape.reach
        && shape.arc_admits(point)
        && in_sight(shape.body.eye, point, context.collision_world);
    if !lands {
        return None;
    }
    let normal = declared_normal(record);
    let impact = WeaponImpact {
        point,
        normal,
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
        Some(point),
    ) && crate::sim::player_life::is_player_pawn(registry, target)
    {
        result.damaged_pawns.push(target);
    }
    result.hit_accepted = true;
    result
        .contacts
        .push(emission::ImpactContact::new(point, normal, Some(target)));
    Some(target)
}

fn in_sight(eye: Vec3, point: Vec3, world: &CollisionWorld) -> bool {
    eye.distance(point) <= TOUCHING || collision::line_of_sight(eye, point, world, StopRule::Shots)
}
