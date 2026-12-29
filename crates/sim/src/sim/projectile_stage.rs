// Authoritative fixed-tick projectile resolution and per-frame prediction.
// See: context/lib/entity_model.md §5, §7

use std::cell::RefCell;
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, LiveFriendlyFire, Transform,
};

use crate::collision::StopRule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::shot_queries::{cast_sphere_exact_combined, contact_is_sky};
use crate::emission::{Emitter, ImpactContact, WeaponEmission, freeze_contacts};
use crate::scripting_systems::hit_zones::{
    EntityRayHit, HitZoneStore, nearest_entity_hit_ignoring,
};
use crate::sim::allegiance::{AllegianceStamp, ShotAllegiance};
use crate::sim::weapon_stage::apply_authorized_shot_impact_damage;
use crate::weapon::{self, ActivationOutcome, DamagePayload, WeaponImpact};

enum PendingProjectileAction {
    Update {
        projectile: EntityId,
        transform: Transform,
        component: ProjectileComponent,
    },
    Expire {
        projectile: EntityId,
        component: ProjectileComponent,
    },
    Impact {
        projectile: EntityId,
        component: ProjectileComponent,
        impact: WeaponImpact,
        contact: ImpactContact,
        on_sky: bool,
    },
}

enum ProjectileResolution<'a> {
    Impact {
        projectile: EntityId,
        component: &'a ProjectileComponent,
        impact: &'a WeaponImpact,
        /// `impact` as it presents, named while the struck body still stood.
        contact: ImpactContact,
        /// Ended on a sky face: it still strikes, and leaves nothing to see or
        /// hear.
        on_sky: bool,
    },
    Expire {
        component: &'a ProjectileComponent,
    },
}

// One a finished shot, handed straight to its listener: boxing the impact would
// only add an allocation to every hit.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum PredictedProjectileResolution {
    Impact {
        shot_id: postretro_foundation::ShotId,
        impact: WeaponImpact,
        /// Frozen effective sounds from the originating action.
        source_sounds: Option<std::sync::Arc<postretro_foundation::ActivationSounds>>,
        /// Whether this contact is presented. False for a hidden flight, and
        /// for one that ended on a sky face.
        visible: bool,
        /// Weapon descriptor the projectile was fired from.
        source_weapon: Option<String>,
        source_action: Option<std::sync::Arc<postretro_foundation::WeaponActivationDescriptor>>,
        contact: ImpactContact,
        /// The type the shot deals, by name.
        damage_type: Option<std::sync::Arc<str>>,
    },
    Expired {
        shot_id: postretro_foundation::ShotId,
    },
}

/// One locally simulated projectile's contact, carried out of the tick in
/// which the projectile despawns. One that ended on a sky face has none, so
/// nothing presents it on any peer.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectileContactEvent {
    pub projectile: EntityId,
    pub point: Vec3,
    pub normal: Vec3,
    pub target: Option<EntityId>,
    /// `target`'s canonical name, frozen before this tick's damage.
    pub body: Option<std::sync::Arc<str>>,
    /// The unit way the projectile was flying.
    pub direction: Vec3,
    /// The projectile's radius: `point` is its centre.
    pub radius: f32,
    /// The type the shot deals, by name.
    pub damage_type: Option<std::sync::Arc<str>>,
    /// Frozen effective sounds from the originating action.
    pub source_sounds: Option<std::sync::Arc<postretro_foundation::ActivationSounds>>,
    /// Weapon descriptor the projectile was fired from.
    pub source_weapon: Option<String>,
    pub source_action: Option<std::sync::Arc<postretro_foundation::WeaponActivationDescriptor>>,
    pub source_shot: Option<postretro_foundation::ShotId>,
    /// The first projectile of its shot; contacts sharing it on one tick
    /// are one impact.
    pub activation: EntityId,
    /// Player pawns this contact or its blast damaged, in dispatch order.
    /// Empty, and unallocated, when it damaged none.
    pub damaged_pawns: Vec<EntityId>,
}

/// One `impact` per shot among a tick's projectile contacts, in the order
/// each shot first made contact, carrying every contact of that group.
pub(crate) fn projectile_impact_emissions(
    contacts: &[ProjectileContactEvent],
) -> Vec<WeaponEmission> {
    let mut emissions: Vec<(EntityId, WeaponEmission)> = Vec::new();
    for contact in contacts {
        let impact = ImpactContact {
            body: contact.body.clone(),
            direction: contact.direction,
            radius: contact.radius,
            ..ImpactContact::new(contact.point, contact.normal, contact.target)
        };
        match emissions
            .iter_mut()
            .find(|(activation, _)| *activation == contact.activation)
        {
            Some((
                _,
                WeaponEmission {
                    emitter: Emitter::Contacts(points),
                    ..
                },
            )) => points.push(impact),
            _ => emissions.push((
                contact.activation,
                WeaponEmission {
                    sounds: contact.source_sounds.clone(),
                    action: contact.source_action.clone(),
                    shot_id: contact.source_shot,
                    address: "impact",
                    // One unit back along the flight, so the direction read
                    // back from the two is the flight's own.
                    origin: Some(contact.point - contact.direction),
                    emitter: Emitter::Contacts(vec![impact]),
                    weapon: contact.source_weapon.clone(),
                    shooter: None,
                    damage_type: contact.damage_type.clone(),
                },
            )),
        }
    }
    emissions
        .into_iter()
        .map(|(_, emission)| emission)
        .collect()
}

struct WorldHit {
    toi: f32,
    point: Vec3,
    normal: Vec3,
}

/// A zero-radius sphere reaches an exact triangle contact (level or mover), so
/// a splash sightline starting at that point immediately re-hits the same
/// triangle.
/// This moves only that sightline origin, by less than a millimetre, toward the
/// projectile side of the contact. Damage and falloff remain centered exactly
/// at the impact point.
pub(super) const WORLD_IMPACT_SPLASH_OCCLUSION_EPSILON: f32 = 1.0e-3;

enum NearestProjectileHit {
    World(WorldHit),
    Entity(EntityRayHit),
}

/// Advance all locally authoritative projectiles by `dt`.
///
/// The snapshot/walk phase is deliberately registry-immutable. Contact effects,
/// damage, component writes, and despawns run afterward so one projectile can
/// never invalidate another iterator entry mid-walk. The same body accepts a
/// frame delta for the later connected-client prediction path.
/// `friendly_fire` is the table each impact's attacker row is read from.
pub fn advance(
    registry: &Rc<RefCell<EntityRegistry>>,
    friendly_fire: LiveFriendlyFire<'_>,
    collision_world: &CombinedCollisionWorld<'_>,
    hit_zone_store: &HitZoneStore,
    anim_time: f64,
    dt: f32,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
) -> Vec<ProjectileContactEvent> {
    let mut contacts = Vec::new();
    advance_matching(
        registry,
        friendly_fire,
        collision_world,
        hit_zone_store,
        anim_time,
        dt,
        |_| true,
        |registry, resolution| {
            let ProjectileResolution::Impact {
                projectile,
                component,
                impact,
                contact,
                on_sky,
            } = resolution
            else {
                return;
            };
            let mut damaged_pawns = Vec::new();
            let mut note_damaged = |registry: &EntityRegistry, target: EntityId| {
                if crate::sim::player_life::is_player_pawn(registry, target) {
                    damaged_pawns.push(target);
                }
            };
            // stat-seam: frozen at fire
            let damage_type = registry.dealt_damage_type_name(component.damage_type);
            if !on_sky {
                weapon::spawn_impact_effect_at(
                    registry,
                    &contact,
                    &burst_source(component, damage_type.as_ref(), collision_world),
                );
                if let Some(config) = component.impact_light.as_ref() {
                    weapon::spawn_projectile_impact_light(registry, impact.point, config);
                }
            }

            let stamp = AllegianceStamp::frozen(component.owner_pawn, component.owner_faction);
            // stat-seam: the projectile's own snapshot, frozen at its fire.
            if let Some(splash) = component.splash.as_ref() {
                // Splash replaces direct health damage. An explicitly authored
                // direct shove still composes with the blast's radial shove.
                apply_authorized_shot_impact_damage(
                    registry,
                    friendly_fire,
                    component.owner_weapon,
                    credited_attacker(registry, component),
                    Some(component.owner_life),
                    stamp,
                    impact,
                    component.credit_source.clone(),
                    0.0,
                );
                crate::sim::splash::emit_shot_splash_damage(
                    registry,
                    friendly_fire,
                    hit_zone_store,
                    collision_world,
                    impact.point,
                    super::mover_blast::blast_sightline_origin(
                        collision_world,
                        impact,
                        component.radius,
                        Vec3::from_array(component.direction),
                    ),
                    splash,
                    component.damage,
                    component.owner_weapon,
                    component.owner_pawn,
                    Some(component.owner_life),
                    !component.attackerless,
                    stamp,
                    component.credit_source.clone(),
                    component.damage_type, // stat-seam: frozen at fire
                    on_impact,
                    &mut note_damaged,
                );
            } else {
                let target_is_damage_eligible = impact.target.is_none_or(|target| {
                    crate::scripting_systems::health::shot_damage_eligible(registry, target, true)
                });
                if target_is_damage_eligible
                    && let ActivationOutcome::Hit(payload) = &impact.outcome
                {
                    if apply_authorized_shot_impact_damage(
                        registry,
                        friendly_fire,
                        component.owner_weapon,
                        credited_attacker(registry, component),
                        Some(component.owner_life),
                        stamp,
                        impact,
                        component.credit_source.clone(),
                        payload.amount,
                    ) && let Some(target) = impact.target
                    {
                        note_damaged(registry, target);
                    }
                    on_impact(registry);
                }
            }
            if on_sky {
                return;
            }
            contacts.push(ProjectileContactEvent {
                projectile,
                point: impact.point,
                normal: impact.normal,
                target: impact.target,
                body: contact.body,
                direction: contact.direction,
                radius: contact.radius,
                damage_type,
                source_sounds: component.source_sounds.clone(),
                source_weapon: component.source_weapon.clone(),
                source_action: component.source_action.clone(),
                source_shot: component.source_shot,
                activation: component.activation.unwrap_or(projectile),
                damaged_pawns,
            });
        },
    );
    contacts
}

/// What a projectile's own snapshot says of the burst its contact throws.
fn burst_source<'a>(
    component: &'a ProjectileComponent,
    damage_type: Option<&'a std::sync::Arc<str>>,
    collision_world: &'a CombinedCollisionWorld<'a>,
) -> weapon::BurstSource<'a> {
    weapon::BurstSource {
        weapon: component.source_weapon.as_deref(),
        damage_type,
        world: Some(collision_world),
        late_secs: 0.0,
    }
}

/// The attacker a projectile's damage credits: its live owner, unless the shot
/// is attackerless (a trap's), whose damage comes from an unknown source.
fn credited_attacker(
    registry: &EntityRegistry,
    component: &ProjectileComponent,
) -> Option<EntityId> {
    (!component.attackerless && registry.exists(component.owner_pawn))
        .then_some(component.owner_pawn)
}

/// Return the origin for a splash sightline. `WorldHit::normal` is the
/// combined (static or mover) contact normal, oriented toward the projectile
/// side at a non-penetrating hit.
pub fn projectile_splash_occlusion_origin(projectile_radius: f32, impact: &WeaponImpact) -> Vec3 {
    if projectile_radius != 0.0 || impact.target.is_some() {
        return impact.point;
    }

    let Some(normal) = impact.normal.try_normalize() else {
        return impact.point;
    };
    let origin = impact.point + normal * WORLD_IMPACT_SPLASH_OCCLUSION_EPSILON;
    if origin.is_finite() {
        origin
    } else {
        impact.point
    }
}

/// Close the fire tick for projectiles created after [`advance`] ran.
///
/// Authoritative projectile flight resolves before AI so impact damage can
/// inform that tick's target selection. AI and weapon fire run later and may
/// create projectiles, so they cannot consume their spawn grace through the
/// flight pass itself. Clear only that one-tick marker here: new projectiles
/// stay at their launch transform and begin moving on the next fixed tick.
pub(crate) fn finish_spawn_tick(
    registry: &mut EntityRegistry,
    projectiles: impl IntoIterator<Item = EntityId>,
) {
    for id in projectiles {
        let Ok(mut component) = registry.get_component::<ProjectileComponent>(id).cloned() else {
            continue;
        };
        if component.spawned {
            component.spawned = false;
            let _ = registry.set_component(id, component);
        }
    }
}

/// Advance only locally-predicted connected-client projectiles. Their collision
/// result is a declaration, never a local Health mutation. Standalone gameplay
/// projectiles carry no prediction authority, while every `Some(shot_id)` is
/// valid, including the first client's first shot (`0`). `friendly_fire` is
/// the client's table, which decides the bodies a flight passes as the host's
/// does.
pub fn advance_predicted(
    registry: &Rc<RefCell<EntityRegistry>>,
    friendly_fire: LiveFriendlyFire<'_>,
    collision_world: &CombinedCollisionWorld<'_>,
    hit_zone_store: &HitZoneStore,
    anim_time: f64,
    dt: f32,
    on_resolution: &mut impl FnMut(PredictedProjectileResolution),
) {
    advance_matching(
        registry,
        friendly_fire,
        collision_world,
        hit_zone_store,
        anim_time,
        dt,
        |component| component.predicted_shot_id.is_some(),
        |registry, resolution| match resolution {
            ProjectileResolution::Impact {
                component,
                impact,
                contact,
                on_sky,
                ..
            } => {
                let visible = component.predicted_visible && !on_sky;
                // stat-seam: frozen at fire
                let damage_type = registry.dealt_damage_type_name(component.damage_type);
                if visible {
                    weapon::spawn_impact_effect_at(
                        registry,
                        &contact,
                        &burst_source(component, damage_type.as_ref(), collision_world),
                    );
                }
                if visible && let Some(config) = component.impact_light.as_ref() {
                    weapon::spawn_projectile_impact_light(registry, impact.point, config);
                }
                on_resolution(PredictedProjectileResolution::Impact {
                    shot_id: component
                        .predicted_shot_id
                        .expect("predicted advance filters to declaration-authorized projectiles"),
                    impact: impact.clone(),
                    source_sounds: component.source_sounds.clone(),
                    visible,
                    source_weapon: component.source_weapon.clone(),
                    source_action: component.source_action.clone(),
                    contact,
                    damage_type,
                });
            }
            ProjectileResolution::Expire { component, .. } => {
                on_resolution(PredictedProjectileResolution::Expired {
                    shot_id: component
                        .predicted_shot_id
                        .expect("predicted advance filters to declaration-authorized projectiles"),
                });
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn advance_matching(
    registry: &Rc<RefCell<EntityRegistry>>,
    friendly_fire: LiveFriendlyFire<'_>,
    collision_world: &CombinedCollisionWorld<'_>,
    hit_zone_store: &HitZoneStore,
    anim_time: f64,
    dt: f32,
    should_advance: impl Fn(&ProjectileComponent) -> bool,
    mut on_resolution: impl for<'a> FnMut(&mut EntityRegistry, ProjectileResolution<'a>),
) {
    if !dt.is_finite() || dt < 0.0 {
        return;
    }

    let snapshot: Vec<(EntityId, Transform, ProjectileComponent)> = {
        let registry = registry.borrow();
        registry
            .iter_with_kind(ComponentKind::Projectile)
            .filter_map(|(id, value)| {
                let ComponentValue::Projectile(component) = value else {
                    return None;
                };
                if !should_advance(component) {
                    return None;
                }
                let transform = registry.get_component::<Transform>(id).ok()?;
                Some((id, *transform, component.clone()))
            })
            .collect()
    };

    let mut pending = Vec::with_capacity(snapshot.len());
    for (projectile_id, transform, mut component) in snapshot {
        if component.spawned {
            component.spawned = false;
            pending.push(PendingProjectileAction::Update {
                projectile: projectile_id,
                transform,
                component,
            });
            continue;
        }

        let direction = Vec3::from_array(component.direction);
        if !direction.is_finite()
            || (direction.length_squared() - 1.0).abs() > 1.0e-3
            || !component.speed.is_finite()
            || component.speed <= 0.0
            || !component.radius.is_finite()
            || component.radius < 0.0
            || !component.remaining_range.is_finite()
            || !component.remaining_lifetime.is_finite()
        {
            pending.push(PendingProjectileAction::Expire {
                projectile: projectile_id,
                component,
            });
            continue;
        }

        let remaining_range = component.remaining_range.max(0.0);
        let remaining_lifetime = component.remaining_lifetime.max(0.0);
        let lifetime_distance = component.speed * remaining_lifetime;
        let segment_length = component.flight_length(dt);
        let expires_after_segment = segment_length >= remaining_range
            || segment_length >= lifetime_distance
            || component.remaining_range <= 0.0
            || component.remaining_lifetime <= 0.0;

        // Enclosure is a contact, and contact wins over expiry, so it is
        // asked before the sweep even with nothing left to travel.
        let enclosed = super::mover_blast::enclosed_step_impact(
            collision_world,
            transform.position,
            direction,
            component.damage,
        );
        if let Some(mut impact) = enclosed.or_else(|| {
            let registry = registry.borrow();
            // The stamp frozen at launch decides the bodies the flight passes.
            let allegiance = ShotAllegiance::new(
                &registry,
                friendly_fire,
                AllegianceStamp::frozen(component.owner_pawn, component.owner_faction),
                component.damage_type, // stat-seam: frozen at fire
            );
            resolve_projectile_impact(
                collision_world,
                &registry,
                hit_zone_store,
                anim_time,
                transform.position,
                direction,
                segment_length,
                component.radius,
                Some(projectile_id),
                component.owner_pawn,
                allegiance,
                component.damage,
            )
        }) {
            if let ActivationOutcome::Hit(payload) = &mut impact.outcome {
                payload.impulse = Vec3::from_array(component.knockback_impulse);
                payload.damage_type = component.damage_type; // stat-seam: frozen at fire
            }
            let on_sky = impact.target.is_none()
                && contact_is_sky(
                    collision_world.static_world,
                    impact.point,
                    component.radius,
                    impact.normal,
                );
            // Named here, before any of the tick's impacts applies: an earlier
            // one's damage or policy may remove the body this one struck.
            let mut contact = ImpactContact::new(impact.point, impact.normal, impact.target);
            contact.direction = direction;
            contact.radius = component.radius;
            freeze_contacts(
                &mut registry.borrow_mut(),
                std::slice::from_mut(&mut contact),
                None,
            );
            pending.push(PendingProjectileAction::Impact {
                projectile: projectile_id,
                component,
                impact,
                contact,
                on_sky,
            });
            continue;
        }

        if expires_after_segment {
            // The segment was already swept above. A contact at the final range
            // or lifetime boundary wins over expiry; only an empty sweep expires.
            pending.push(PendingProjectileAction::Expire {
                projectile: projectile_id,
                component,
            });
            continue;
        }

        let travel_time = segment_length / component.speed;
        component.remaining_range = (remaining_range - segment_length).max(0.0);
        component.remaining_lifetime = (remaining_lifetime - travel_time).max(0.0);
        if component.flipbook_active {
            component.elapsed_flight_age += travel_time;
        }
        pending.push(PendingProjectileAction::Update {
            projectile: projectile_id,
            transform: Transform {
                position: transform.position + direction * segment_length,
                ..transform
            },
            component,
        });
    }

    let mut registry = registry.borrow_mut();
    for action in pending {
        match action {
            PendingProjectileAction::Update {
                projectile,
                transform,
                component,
            } => {
                if registry.exists(projectile) {
                    // Connected clients skip the registry-wide stage-0 snapshot.
                    // Preserve the prior frame pose before each predicted write so
                    // rigid model bodies interpolate over the flight segment.
                    if component.predicted_shot_id.is_some() {
                        registry.snapshot_transform(projectile);
                    }
                    let _ = registry.set_component(projectile, transform);
                    let _ = registry.set_component(projectile, component);
                }
            }
            PendingProjectileAction::Expire {
                projectile,
                component,
            } => {
                if registry.exists(projectile) {
                    on_resolution(
                        &mut registry,
                        ProjectileResolution::Expire {
                            component: &component,
                        },
                    );
                    let _ = registry.despawn(projectile);
                }
            }
            PendingProjectileAction::Impact {
                projectile,
                component,
                impact,
                contact,
                on_sky,
            } => {
                if !registry.exists(projectile) {
                    continue;
                }
                on_resolution(
                    &mut registry,
                    ProjectileResolution::Impact {
                        projectile,
                        component: &component,
                        impact: &impact,
                        contact,
                        on_sky,
                    },
                );
                let _ = registry.despawn(projectile);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_projectile_impact(
    collision_world: &CombinedCollisionWorld<'_>,
    registry: &EntityRegistry,
    hit_zone_store: &HitZoneStore,
    anim_time: f64,
    origin: Vec3,
    direction: Vec3,
    range: f32,
    radius: f32,
    active_projectile: Option<EntityId>,
    owner_pawn: EntityId,
    allegiance: ShotAllegiance<'_>,
    damage: f32,
) -> Option<WeaponImpact> {
    nearest_projectile_hit(
        collision_world,
        registry,
        hit_zone_store,
        anim_time,
        origin,
        direction,
        range,
        radius,
        active_projectile,
        owner_pawn,
        allegiance,
    )
    .map(|hit| match hit {
        NearestProjectileHit::World(world) => WeaponImpact {
            point: world.point,
            normal: world.normal,
            direction,
            target: None,
            zone: None,
            outcome: ActivationOutcome::Hit(DamagePayload {
                amount: damage,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            }),
        },
        NearestProjectileHit::Entity(entity) => WeaponImpact {
            point: entity.point,
            normal: entity.normal,
            direction,
            target: Some(entity.target),
            zone: entity.zone,
            outcome: ActivationOutcome::Hit(DamagePayload {
                amount: damage,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            }),
        },
    })
}

#[allow(clippy::too_many_arguments)]
fn nearest_projectile_hit(
    collision_world: &CombinedCollisionWorld<'_>,
    registry: &EntityRegistry,
    hit_zone_store: &HitZoneStore,
    anim_time: f64,
    origin: Vec3,
    direction: Vec3,
    range: f32,
    radius: f32,
    active_projectile: Option<EntityId>,
    owner_pawn: EntityId,
    allegiance: ShotAllegiance<'_>,
) -> Option<NearestProjectileHit> {
    // A mover contact is a world contact: the same tie rule against entities.
    let world_hit = cast_sphere_exact_combined(
        collision_world,
        origin,
        radius,
        direction,
        range,
        StopRule::Shots,
    )
    .map(|hit| WorldHit {
        toi: hit.time_of_impact.max(0.0),
        point: origin + direction * hit.time_of_impact.max(0.0),
        normal: hit.normal,
    });
    let entity_hit = nearest_entity_hit_ignoring(
        registry,
        hit_zone_store,
        anim_time,
        origin,
        direction,
        range,
        radius,
        |id| {
            projectile_collision_excludes(registry, active_projectile, owner_pawn, id)
                || allegiance.passes(registry, id)
        },
    );

    match (world_hit, entity_hit) {
        (Some(world), Some(entity)) if entity.toi < world.toi => {
            Some(NearestProjectileHit::Entity(entity))
        }
        (Some(world), _) => Some(NearestProjectileHit::World(world)),
        (None, Some(entity)) => Some(NearestProjectileHit::Entity(entity)),
        (None, None) => None,
    }
}

fn projectile_collision_excludes(
    registry: &EntityRegistry,
    active_projectile: Option<EntityId>,
    owner_pawn: EntityId,
    candidate: EntityId,
) -> bool {
    if candidate == owner_pawn
        || active_projectile == Some(candidate)
        || registry
            .has_component_kind(candidate, ComponentKind::Projectile)
            .unwrap_or(false)
    {
        return true;
    }
    registry
        .get_component::<postretro_entities::provenance::DescriptorProvenance>(candidate)
        .is_ok_and(|provenance| {
            provenance.spawn_path
                == postretro_entities::provenance::DescriptorSpawnPath::ProjectilePresentation
        })
}

#[cfg(test)]
fn test_shot_id(tick: u32) -> postretro_foundation::ShotId {
    postretro_foundation::ShotId::from_parts(
        4,
        tick,
        postretro_foundation::ActivationLane::Primary,
        0,
    )
}

/// Hide resource-dependent cosmetics while keeping the flight and declaration live.
pub fn set_predicted_projectile_visible(
    registry: &mut EntityRegistry,
    id: EntityId,
    visible: bool,
) {
    if let Ok(ComponentValue::Projectile(component)) =
        registry.get_component_value_mut(id, ComponentKind::Projectile)
    {
        component.predicted_visible = visible;
    }
    if !visible {
        for kind in [
            ComponentKind::SpriteVisual,
            ComponentKind::Mesh,
            ComponentKind::BillboardEmitter,
            ComponentKind::Light,
        ] {
            let _ = registry.remove_component_kind(id, kind);
        }
    }
}

/// Apply accepted charge to still-live flights without rewinding a swept segment.
pub fn correct_predicted_projectile(
    registry: &mut EntityRegistry,
    old: &weapon::ResolvedWeaponShot,
    corrected: &weapon::ResolvedWeaponShot,
) {
    let ids: Vec<_> = registry
        .iter_with_kind(ComponentKind::Projectile)
        .filter_map(|(id, value)| {
            let ComponentValue::Projectile(component) = value else {
                return None;
            };
            (component.predicted_shot_id == Some(old.activation.shot_id)).then_some(id)
        })
        .collect();
    for id in ids {
        let Ok(mut component) = registry.get_component::<ProjectileComponent>(id).cloned() else {
            continue;
        };
        let traveled = (old.activation.values.range - component.remaining_range).max(0.0);
        component.remaining_range = (corrected.activation.values.range - traveled).max(0.0);
        component.damage = corrected.activation.values.damage;
        component.splash = corrected.splash.clone();
        if let Some(projectile) = &corrected.projectile {
            component.speed = projectile.speed;
            component.radius = projectile.radius;
            if let postretro_foundation::ProjectileBodyVisual::Sprite { size, .. } =
                projectile.visual.body
                && let Ok(mut visual) = registry
                    .get_component::<postretro_entities::components::sprite_visual::SpriteVisual>(
                        id,
                    )
                    .cloned()
            {
                visual.size = size;
                let _ = registry.set_component(id, visual);
            }
        }
        let direction = Vec3::from_array(component.direction);
        component.knockback_impulse = corrected
            .knockback
            .map_or(Vec3::ZERO, |push| {
                push.impulse(postretro_foundation::yaw_facing(direction), direction)
            })
            .to_array();
        let _ = registry.set_component(id, component);
        if let Ok(mut transform) = registry.get_component::<Transform>(id).cloned() {
            transform.scale = Vec3::splat(corrected.projectile_model_scale);
            let _ = registry.set_component(id, transform);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::CollisionWorld;
    use crate::collision::MovingBody;
    use glam::Vec3;
    use postretro_entities::components::deferred_effect::{
        DeferredEffectComponent, DeferredEffectKind,
    };
    use postretro_entities::components::health::{HealthComponent, Hitbox};
    use postretro_entities::components::light::LightComponent;
    use postretro_entities::components::mesh::MeshComponent;
    use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
    use postretro_foundation::{ProjectileImpactLight, SplashDescriptor};

    fn spawn_target(registry: &mut EntityRegistry, position: Vec3, half_extents: Vec3) -> EntityId {
        let target = registry.spawn(Transform {
            position,
            ..Transform::default()
        });
        registry
            .set_component(
                target,
                HealthComponent {
                    max: 20.0,
                    current: 20.0,
                    hitbox: Some(Hitbox {
                        half_extents,
                        offset: Vec3::ZERO,
                    }),
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: Default::default(),
                    contributor_ledger: Default::default(),
                },
            )
            .expect("target health attaches");
        target
    }

    fn spawn_projectile(
        registry: &mut EntityRegistry,
        range: f32,
        radius: f32,
        damage: f32,
    ) -> EntityId {
        let owner_pawn = registry.spawn(Transform::default());
        let owner_weapon = registry.spawn(Transform::default());
        let projectile = registry.spawn(Transform::default());
        registry
            .set_component(
                projectile,
                ProjectileComponent {
                    source_sounds: None,
                    predicted_visible: true,
                    source_action: None,
                    source_shot: None,
                    knockback_impulse: [0.0; 3],
                    direction: Vec3::NEG_Z.to_array(),
                    speed: 1.0,
                    radius,
                    remaining_range: range,
                    remaining_lifetime: 10.0,
                    damage,
                    credit_source: "test.projectile".to_string(),
                    owner_pawn,
                    owner_life: 0,
                    owner_faction: None,
                    owner_weapon,
                    attackerless: false,
                    spawned: true,
                    predicted_shot_id: None,
                    elapsed_flight_age: 0.0,
                    flipbook_active: false,
                    impact_light: None,
                    splash: None,
                    source_weapon: None,
                    source_mode: None,
                    activation: None,
                    damage_type: None,
                },
            )
            .expect("projectile component attaches");
        projectile
    }

    fn advance_once(registry: &Rc<RefCell<EntityRegistry>>, dt: f32) {
        let world = CollisionWorld::default();
        let zones = HitZoneStore::new();
        let mut ignore_impact = |_: &mut EntityRegistry| {};
        advance(
            registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            dt,
            &mut ignore_impact,
        );
    }

    #[test]
    fn projectile_knockback_survives_weapon_removal_and_composes_with_harmless_splash() {
        use postretro_foundation::PlayerMovementComponent;
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = {
            let mut registry = registry.borrow_mut();
            let target = spawn_target(&mut registry, Vec3::new(0.0, 0.0, -2.0), Vec3::splat(0.25));
            registry
                .set_component(target, crate::sim::tests::trigger_movement())
                .unwrap();
            let projectile = spawn_projectile(&mut registry, 5.0, 0.0, 0.0);
            let mut component = registry
                .get_component::<ProjectileComponent>(projectile)
                .unwrap()
                .clone();
            component.spawned = false;
            component.knockback_impulse = [0.0, 0.0, -4.0];
            component.splash = Some(SplashDescriptor {
                radius: 5.0,
                min_fraction: 0.0,
                self_damage: false,
                knockback: Some(postretro_foundation::SplashKnockbackDescriptor {
                    speed: 6.0,
                    upward_bias: 0.0,
                    min_fraction: 1.0,
                    self_scale: 0.0,
                }),
            });
            registry.despawn(component.owner_weapon).unwrap();
            registry.set_component(projectile, component).unwrap();
            target
        };
        advance_once(&registry, 3.0);
        let registry = registry.borrow();
        assert!(
            (registry
                .get_component::<PlayerMovementComponent>(target)
                .unwrap()
                .velocity
                .z
                + 10.0)
                .abs()
                < 1.0e-5
        );
        assert!(
            (registry
                .get_component::<HealthComponent>(target)
                .unwrap()
                .current
                - 20.0)
                .abs()
                < 1.0e-5
        );
    }

    #[test]
    fn finish_spawn_tick_consumes_only_known_launch_grace_without_moving() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 5.0, 0.0, 5.0);
        let unrelated = spawn_projectile(&mut registry.borrow_mut(), 5.0, 0.0, 5.0);

        finish_spawn_tick(&mut registry.borrow_mut(), [projectile]);

        {
            let registry = registry.borrow();
            assert_eq!(
                registry
                    .get_component::<Transform>(projectile)
                    .expect("projectile keeps its launch transform")
                    .position,
                Vec3::ZERO,
            );
            assert!(
                !registry
                    .get_component::<ProjectileComponent>(projectile)
                    .expect("projectile keeps flight state")
                    .spawned,
                "the fire-tick grace closes after all projectile producers",
            );
            assert!(
                registry
                    .get_component::<ProjectileComponent>(unrelated)
                    .expect("unreported projectile remains untouched")
                    .spawned,
                "finalization must not scan or rewrite the projectile column",
            );
        }

        advance_once(&registry, 1.0);
        assert_eq!(
            registry
                .borrow()
                .get_component::<Transform>(projectile)
                .expect("projectile begins flight on the next tick")
                .position,
            Vec3::NEG_Z,
        );
    }

    fn impact_light() -> ProjectileImpactLight {
        ProjectileImpactLight {
            color: [0.4, 0.8, 1.0],
            intensity: 3.5,
            radius: 4.0,
            peak_radius: Some(9.0),
            fade_ms: 180.0,
        }
    }

    fn set_impact_light(
        registry: &mut EntityRegistry,
        projectile: EntityId,
        config: ProjectileImpactLight,
    ) {
        let mut component = registry
            .get_component::<ProjectileComponent>(projectile)
            .expect("projectile component exists")
            .clone();
        component.impact_light = Some(config);
        registry
            .set_component(projectile, component)
            .expect("impact configuration updates projectile state");
    }

    fn impact_lights(registry: &EntityRegistry) -> Vec<EntityId> {
        registry
            .iter_with_kind(ComponentKind::Light)
            .map(|(id, _)| id)
            .collect()
    }

    fn wall_at_z(z: f32) -> CollisionWorld {
        let points = vec![
            Vec3::new(-1.0, -1.0, z),
            Vec3::new(1.0, -1.0, z),
            Vec3::new(1.0, 1.0, z),
            Vec3::new(-1.0, 1.0, z),
        ];
        CollisionWorld::from_triangles_for_test(points, vec![[0, 1, 2], [0, 2, 3]])
    }

    fn wall_at_x(x: f32) -> CollisionWorld {
        let points = vec![
            Vec3::new(x, -4.0, -4.0),
            Vec3::new(x, 4.0, -4.0),
            Vec3::new(x, 4.0, 4.0),
            Vec3::new(x, -4.0, 4.0),
        ];
        CollisionWorld::from_triangles_for_test(points, vec![[0, 1, 2], [0, 2, 3]])
    }

    #[test]
    fn impact_flash_spawns_at_contact_point_expands_and_schedules_despawn() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        set_impact_light(&mut registry.borrow_mut(), projectile, impact_light());
        let world = wall_at_z(-0.5);
        let zones = HitZoneStore::new();
        let mut ignore_impact = |_: &mut EntityRegistry| {};

        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );
        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );

        let registry_ref = registry.borrow();
        assert!(!registry_ref.exists(projectile));
        let flashes = impact_lights(&registry_ref);
        assert_eq!(flashes.len(), 1, "only a real contact spawns one flash");
        let flash = flashes[0];
        let transform = registry_ref
            .get_component::<Transform>(flash)
            .expect("flash has a hit-point transform");
        let light = registry_ref
            .get_component::<LightComponent>(flash)
            .expect("flash carries a point light");
        assert!(transform.position.distance(Vec3::new(0.0, 0.0, -0.5)) <= 1.0e-6);
        assert!(Vec3::from_array(light.origin).distance(Vec3::new(0.0, 0.0, -0.5)) <= 1.0e-6);
        assert!(!light.follow_transform);
        assert!((light.intensity - 3.5).abs() <= f32::EPSILON);
        assert!((light.falloff_range - 4.0).abs() <= f32::EPSILON);
        let animation = light.animation.as_ref().expect("flash fades once");
        for (actual, expected) in animation
            .brightness
            .as_deref()
            .expect("flash authors a brightness fade")
            .iter()
            .zip([1.0, 0.0])
        {
            assert!((*actual - expected).abs() <= f32::EPSILON);
        }
        for (actual, expected) in animation
            .radius
            .as_deref()
            .expect("flash authors its radius curve")
            .iter()
            .zip([4.0, 9.0])
        {
            assert!((*actual - expected).abs() <= f32::EPSILON);
        }
        let deferred = registry_ref
            .get_component::<DeferredEffectComponent>(flash)
            .expect("flash gets the ordinary deferred-effect component");
        assert_eq!(deferred.pending.len(), 1);
        assert_eq!(deferred.pending[0].kind, DeferredEffectKind::Despawn);
        assert_eq!(deferred.pending[0].remaining_us, 180_000);
        drop(registry_ref);

        let mut registry = registry.borrow_mut();
        crate::impact_effects::tick_deferred_effects(&mut registry, 0.180);
        crate::impact_effects::run_end_of_frame_removal_pass(&mut registry, |_| {});
        assert!(
            !registry.exists(flash),
            "the completed flash self-despawns through the ordinary deferred path"
        );
    }

    #[test]
    fn travel_bound_expiry_with_impact_light_spawns_no_flash() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 0.5, 0.0, 5.0);
        set_impact_light(&mut registry.borrow_mut(), projectile, impact_light());

        advance_once(&registry, 1.0);
        advance_once(&registry, 1.0);

        let registry = registry.borrow();
        assert!(!registry.exists(projectile));
        assert!(
            impact_lights(&registry).is_empty(),
            "travel-bound expiry keeps the particles-only behavior"
        );
    }

    #[test]
    fn spawned_projectile_skips_fire_pass_then_damages_on_later_impact_pass() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);

        advance_once(&registry, 1.0);
        let current = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live")
            .current;
        assert!(
            (current - 20.0).abs() <= f32::EPSILON,
            "the spawned marker forbids a fire-pass impact"
        );
        assert!(registry.borrow().exists(projectile));

        advance_once(&registry, 1.0);
        let current = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live")
            .current;
        assert!(
            (current - 15.0).abs() <= f32::EPSILON,
            "damage lands only on the later impact pass"
        );
        assert!(!registry.borrow().exists(projectile));
        let health = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live")
            .clone();
        let credit = health
            .contributor_ledger
            .entries()
            .first()
            .expect("projectile damage uses the shared credit ledger");
        assert_eq!(credit.source_id, "test.projectile");
    }

    #[test]
    fn projectile_impact_uses_splash_without_direct_damage_and_keeps_unsplashed_direct_path() {
        let direct_registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let direct_target = spawn_target(
            &mut direct_registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let direct_neighbor = spawn_target(
            &mut direct_registry.borrow_mut(),
            Vec3::new(1.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        spawn_projectile(&mut direct_registry.borrow_mut(), 2.0, 0.0, 5.0);
        advance_once(&direct_registry, 1.0);
        advance_once(&direct_registry, 1.0);
        assert!(
            (direct_registry
                .borrow()
                .get_component::<HealthComponent>(direct_target)
                .unwrap()
                .current
                - 15.0)
                .abs()
                <= f32::EPSILON
        );
        assert!(
            (direct_registry
                .borrow()
                .get_component::<HealthComponent>(direct_neighbor)
                .unwrap()
                .current
                - 20.0)
                .abs()
                <= f32::EPSILON
        );

        let splash_registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let splash_target = spawn_target(
            &mut splash_registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let splash_neighbor = spawn_target(
            &mut splash_registry.borrow_mut(),
            Vec3::new(1.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut splash_registry.borrow_mut(), 2.0, 0.0, 5.0);
        let mut component = splash_registry
            .borrow()
            .get_component::<ProjectileComponent>(projectile)
            .expect("projectile component attaches")
            .clone();
        component.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 2.0,
            min_fraction: 0.0,
            self_damage: true,
        });
        splash_registry
            .borrow_mut()
            .set_component(projectile, component)
            .expect("splash snapshot attaches to projectile");
        advance_once(&splash_registry, 1.0);
        advance_once(&splash_registry, 1.0);

        let splash_target_health = splash_registry
            .borrow()
            .get_component::<HealthComponent>(splash_target)
            .expect("struck target remains live")
            .clone();
        assert!((splash_target_health.current - 15.0).abs() <= f32::EPSILON);
        assert_eq!(
            splash_target_health
                .contributor_ledger
                .total_recorded_hits(),
            1
        );
        assert!(
            splash_registry
                .borrow()
                .get_component::<HealthComponent>(splash_neighbor)
                .expect("neighbor remains live")
                .current
                < 20.0,
            "a splash projectile damages radial neighbors while the direct branch does not",
        );
        // Observers take the splash burst from the impact cue, so the host's own
        // simulation spawns exactly one and queues no second presentation route.
        let mut bursts = Vec::new();
        splash_registry
            .borrow_mut()
            .drain_impact_particle_requests_into(&mut bursts);
        assert_eq!(
            bursts.len(),
            1,
            "a host-local splash detonation bursts exactly once"
        );
    }

    #[test]
    fn projectile_and_rocket_splash_respect_npc_body_and_wreckage_hit_rules() {
        use std::collections::BTreeMap;

        use crate::impact_policy::ImpactPolicyRuntime;
        use postretro_entities::components::{
            brain::BrainComponent, entity_state::EntityStateComponent,
        };
        use postretro_entities::{
            BehaviorGraphDescriptor, LifeStatesDescriptor, NpcBody, NpcLifeStateProfile, ScriptCtx,
        };
        use postretro_foundation::ImpactEventDescriptor;
        use serde_json::json;

        let graph: BehaviorGraphDescriptor = serde_json::from_value(json!({
            "initial": "idle",
            "activities": { "idle": { "motion": "hold" } },
            "transitions": {},
            "moveSpeed": 0.0,
        }))
        .unwrap();
        let living = NpcLifeStateProfile::default();
        let down = NpcLifeStateProfile {
            body: NpcBody::Down,
            ..living
        };
        let corpse = NpcLifeStateProfile {
            body: NpcBody::Corpse,
            shots_pass: true,
            splash_pass: false,
        };
        let solid = NpcLifeStateProfile {
            body: NpcBody::Corpse,
            shots_pass: false,
            splash_pass: true,
        };
        let probe = ImpactEventDescriptor {
            id: "hit-rule-probe".into(),
            is_override: false,
            levels: Vec::new(),
            filter_tag: Some("hit-rule-probe".into()),
            policy: vec![json!({
                "primitive": "setState", "target": "@impact.target",
                "args": { "name": "after-hit", "value": { "op": "input", "name": "@impact.healthAfter" } },
            })],
        };

        // The final array gives the front target's expected contact, direct
        // damage, and splash damage. A healthy rear target proves pass-through.
        let cases = [
            ("down", Some(Some(down)), 0.0, [true, true, true]),
            (
                "alive at zero HP",
                Some(Some(living)),
                0.0,
                [true, true, true],
            ),
            ("stateless at zero HP", Some(None), 0.0, [true, true, true]),
            (
                "default corpse",
                Some(Some(corpse)),
                20.0,
                [false, false, true],
            ),
            (
                "solid splash-pass corpse",
                Some(Some(solid)),
                20.0,
                [true, true, false],
            ),
            ("breakable wreck", None, 0.0, [true, false, false]),
            ("healthy breakable", None, 20.0, [true, true, true]),
            ("healthy NPC", Some(Some(living)), 20.0, [true, true, true]),
        ];
        let world = CollisionWorld::default();
        let collision = CombinedCollisionWorld::static_only(&world, MovingBody::Nobody);
        let zones = HitZoneStore::new();
        for (name, npc, hp, [stops, direct_damage, splash_damage]) in cases {
            for (queued_despawn, rocket) in
                [(false, false), (false, true), (true, false), (true, true)]
            {
                let ctx = ScriptCtx::new();
                let mut policy = ImpactPolicyRuntime::new(ctx.clone());
                policy.replace_global_events(vec![probe.clone()]);

                let (front, rear, projectile) = {
                    let mut registry = ctx.registry.borrow_mut();
                    let front = spawn_target(&mut registry, -0.35 * Vec3::Z, Vec3::splat(0.1));
                    let rear = spawn_target(&mut registry, -0.8 * Vec3::Z, Vec3::splat(0.1));
                    for target in [front, rear] {
                        registry
                            .set_tags(target, vec!["hit-rule-probe".into()])
                            .unwrap();
                    }
                    let mut health = registry
                        .get_component::<HealthComponent>(front)
                        .unwrap()
                        .clone();
                    health.current = hp;
                    health.death_handled = npc.is_none() && hp == 0.0;
                    registry.set_component(front, health).unwrap();
                    if let Some(profile) = npc {
                        registry
                            .set_component(front, BrainComponent::from_graph(&graph))
                            .unwrap();
                        if let Some(profile) = profile {
                            let life = LifeStatesDescriptor {
                                initial: "alive".into(),
                                states: Default::default(),
                                npc_states: BTreeMap::from([
                                    ("alive".into(), living),
                                    ("body".into(), profile),
                                ])
                                .into(),
                                rejoin: Default::default(),
                                state_ids: BTreeMap::from([
                                    ("alive".into(), 0),
                                    ("body".into(), 1),
                                ])
                                .into(),
                                table_revision: 0,
                            };
                            registry.bind_npc_life_states(front, Some(&life), None);
                            if profile.body != NpcBody::Living {
                                assert!(registry.enter_npc_life_state(front, "body"));
                            }
                        }
                    }
                    if queued_despawn {
                        crate::impact_effects::despawn(&mut registry, front, Some(4000.0));
                    }

                    let projectile = spawn_projectile(&mut registry, 2.0, 0.0, 5.0);
                    if rocket {
                        let mut component = registry
                            .get_component::<ProjectileComponent>(projectile)
                            .unwrap()
                            .clone();
                        component.splash = Some(SplashDescriptor {
                            knockback: None,
                            radius: 2.0,
                            min_fraction: 1.0,
                            self_damage: false,
                        });
                        registry.set_component(projectile, component).unwrap();
                    }
                    (front, rear, projectile)
                };

                advance_once(&ctx.registry, 1.0);
                let contacts = advance(
                    &ctx.registry,
                    postretro_entities::LiveFriendlyFire::engine_defaults(),
                    &collision,
                    &zones,
                    0.0,
                    1.0,
                    &mut |registry| {
                        policy.evaluate_pending_in_registry(registry);
                    },
                );
                let case = format!("{name}, queued despawn: {queued_despawn}, rocket: {rocket}");
                assert_eq!(contacts.len(), 1, "{case}");
                assert_eq!(
                    contacts[0].target,
                    Some(if stops { front } else { rear }),
                    "{case}"
                );
                let registry = ctx.registry.borrow();
                assert!(!registry.exists(projectile), "{case}");

                let live_queued = queued_despawn
                    && hp > 0.0
                    && npc
                        .flatten()
                        .is_none_or(|profile| profile.body == NpcBody::Living);
                let front_damaged =
                    !live_queued && if rocket { splash_damage } else { direct_damage };
                for (target, before, damaged) in
                    [(front, hp, front_damaged), (rear, 20.0, rocket || !stops)]
                {
                    let after_hit = damaged.then_some(before - 5.0);
                    let state = registry
                        .get_component::<EntityStateComponent>(target)
                        .unwrap();
                    let health = registry.get_component::<HealthComponent>(target).unwrap();
                    assert_eq!(
                        state.get_opt("after-hit"),
                        after_hit,
                        "policy on {target:?}: {case}"
                    );
                    assert_eq!(
                        health.current,
                        after_hit.unwrap_or(before).max(0.0),
                        "health on {target:?}: {case}"
                    );
                }
            }
        }
    }

    // Regression: a zero-radius world impact began its splash LoS ray on the
    // contacted triangle, falsely occluding every nonzero-distance target.
    #[test]
    fn zero_radius_world_impact_splash_hits_projectile_side_and_blocks_far_side() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let near_side = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(1.0, 0.0, -0.5),
            Vec3::splat(0.1),
        );
        let far_side = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(1.0, 0.0, -1.5),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        let mut component = registry
            .borrow()
            .get_component::<ProjectileComponent>(projectile)
            .expect("projectile component attaches")
            .clone();
        component.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 2.0,
            min_fraction: 0.0,
            self_damage: true,
        });
        registry
            .borrow_mut()
            .set_component(projectile, component)
            .expect("splash snapshot attaches to projectile");

        let world = wall_at_z(-1.0);
        let zones = HitZoneStore::new();
        let mut ignore_impact = |_: &mut EntityRegistry| {};
        // The launch consumes its grace tick before the zero-radius flight
        // reaches the static-world wall.
        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );
        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );

        let registry = registry.borrow();
        assert!(
            registry
                .get_component::<HealthComponent>(near_side)
                .expect("near-side target remains live")
                .current
                < 20.0,
            "the projectile-side target has a clear splash sightline",
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(far_side)
                .expect("far-side target remains live")
                .current,
            20.0,
            "the same static wall still occludes the far-side target",
        );
    }

    #[test]
    fn reference_rocket_cluster_applies_falloff_spares_static_world_shadow_and_harms_owner() {
        // This is the headless counterpart of content/dev/maps/splash-damage-demo.map:
        // a rocket strikes the direct target, with a static wall shadowing one
        // grouped target while the owner is point-blank inside the blast.
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let direct = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let near = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(1.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let clear = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, 2.25),
            Vec3::splat(0.1),
        );
        let shadowed = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(3.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        {
            let mut registry = registry.borrow_mut();
            for target in [direct, near, clear, shadowed] {
                let mut health = registry
                    .get_component::<HealthComponent>(target)
                    .expect("fixture target starts with health")
                    .clone();
                // Keep every target alive after the blast so their remaining
                // HP exposes the three distinct falloff amounts directly.
                health.max = 100.0;
                health.current = 100.0;
                registry
                    .set_component(target, health)
                    .expect("fixture target health updates");
            }
        }
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 36.0);

        let mut component = registry
            .borrow()
            .get_component::<ProjectileComponent>(projectile)
            .expect("reference rocket carries projectile state")
            .clone();
        let owner = component.owner_pawn;
        component.credit_source = "player.reference-rocket:primary".to_string();
        component.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 5.0,
            min_fraction: 0.2,
            self_damage: true,
        });
        registry
            .borrow_mut()
            .set_component(projectile, component)
            .expect("reference rocket carries its splash tuning at launch");
        registry
            .borrow_mut()
            .set_component(
                owner,
                Transform {
                    // The projectile hits the direct target's front face here;
                    // this owner volume contains that point, exercising the
                    // zero-length line-of-sight and self-damage path together.
                    position: Vec3::new(0.0, 0.0, -0.65),
                    ..Transform::default()
                },
            )
            .expect("owner takes the fixture player's point-blank position");
        registry
            .borrow_mut()
            .set_component(
                owner,
                HealthComponent {
                    max: 100.0,
                    current: 100.0,
                    hitbox: Some(Hitbox {
                        half_extents: Vec3::splat(0.2),
                        offset: Vec3::ZERO,
                    }),
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: Default::default(),
                    contributor_ledger: Default::default(),
                },
            )
            .expect("owner is a live damageable player fixture");

        let world = wall_at_x(1.5);
        let zones = HitZoneStore::new();
        let mut ignore_impact = |_: &mut EntityRegistry| {};
        // A launch consumes its grace tick before advancing and detonating.
        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );
        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );

        let registry = registry.borrow();
        let current = |entity| {
            registry
                .get_component::<HealthComponent>(entity)
                .expect("fixture target remains addressable until the death sweep")
                .current
        };
        assert!(
            current(direct) < current(near) && current(near) < current(clear),
            "nearest-volume falloff must make clustered damage strictly decrease"
        );
        assert!(
            current(clear) < 100.0,
            "the clear ranged target takes splash"
        );
        assert!(
            (current(shadowed) - 100.0).abs() <= f32::EPSILON,
            "the static-world wall spares its shadowed target"
        );
        assert!(
            current(owner) < 100.0,
            "the point-blank owner takes self damage"
        );

        for target in [direct, near, clear, owner] {
            let health = registry
                .get_component::<HealthComponent>(target)
                .expect("damaged target keeps health through the assertion");
            assert_eq!(
                health.contributor_ledger.total_recorded_hits(),
                1,
                "each splash target reaches the damage chokepoint exactly once"
            );
            assert_eq!(
                health
                    .contributor_ledger
                    .entries()
                    .first()
                    .expect("damage chokepoint records the rocket contributor")
                    .source_id,
                "player.reference-rocket:primary"
            );
        }
        let shadowed_health = registry
            .get_component::<HealthComponent>(shadowed)
            .expect("shadowed target remains live");
        assert!(shadowed_health.contributor_ledger.entries().is_empty());
    }

    #[test]
    fn projectile_passes_through_its_owner_and_damages_a_later_target() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        let owner = registry
            .borrow()
            .get_component::<ProjectileComponent>(projectile)
            .expect("projectile component attaches")
            .owner_pawn;
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        registry
            .borrow_mut()
            .set_component(
                owner,
                HealthComponent {
                    max: 20.0,
                    current: 20.0,
                    hitbox: Some(Hitbox {
                        half_extents: Vec3::splat(0.25),
                        offset: Vec3::ZERO,
                    }),
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: Default::default(),
                    contributor_ledger: Default::default(),
                },
            )
            .expect("owner hitbox attaches around the projectile spawn point");

        advance_once(&registry, 1.0);
        advance_once(&registry, 1.0);

        let registry = registry.borrow();
        assert_eq!(
            registry
                .get_component::<HealthComponent>(owner)
                .expect("owner remains live")
                .current,
            20.0,
            "the projectile must not self-impact after its spawn grace pass"
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(target)
                .expect("later target remains live")
                .current,
            15.0,
            "excluding the owner must not exclude other targets"
        );
        assert!(
            !registry.exists(projectile),
            "the projectile resolves once on the later target"
        );
    }

    #[test]
    fn projectile_expiring_at_range_limit_applies_no_damage() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::splat(0.05),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 0.5, 0.0, 5.0);

        advance_once(&registry, 1.0);
        advance_once(&registry, 1.0);

        let current = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live")
            .current;
        assert!((current - 20.0).abs() <= f32::EPSILON);
        assert!(!registry.borrow().exists(projectile));
    }

    #[test]
    fn projectile_radius_hits_an_aabb_missed_by_its_center_ray() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.35, 0.0, -0.5),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.3, 5.0);

        advance_once(&registry, 1.0);
        advance_once(&registry, 1.0);

        let current = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live")
            .current;
        assert!(
            (current - 15.0).abs() <= f32::EPSILON,
            "the swept width should reach the expanded hitbox"
        );
        assert!(!registry.borrow().exists(projectile));
    }

    fn contact(activation: u32, weapon: &str, x: f32) -> ProjectileContactEvent {
        ProjectileContactEvent {
            source_sounds: None,
            projectile: EntityId::from_raw(100 + x as u32),
            point: Vec3::new(x, 0.0, 0.0),
            normal: Vec3::Z,
            target: None,
            body: None,
            direction: Vec3::NEG_Z,
            radius: 0.0,
            damage_type: None,
            source_weapon: Some(weapon.to_string()),
            source_action: None,
            source_shot: None,
            activation: EntityId::from_raw(activation),
            damaged_pawns: Vec::new(),
        }
    }

    // Pin P14: one impact per activation per tick, with every contact.
    #[test]
    fn projectile_contacts_group_into_one_impact_per_activation() {
        let emissions = projectile_impact_emissions(&[
            contact(1, "shotgun", 0.0),
            contact(2, "rifle", 5.0),
            contact(1, "shotgun", 1.0),
        ]);
        assert_eq!(emissions.len(), 2, "two activations made contact this tick");
        assert!(
            emissions
                .iter()
                .all(|emission| emission.address == "impact")
        );
        assert_eq!(emissions[0].weapon.as_deref(), Some("shotgun"));
        let flying = |point| ImpactContact {
            direction: Vec3::NEG_Z,
            ..ImpactContact::new(point, Vec3::Z, None)
        };
        assert_eq!(
            emissions[0].emitter,
            Emitter::Contacts(vec![flying(Vec3::ZERO), flying(Vec3::X)]),
        );
        assert_eq!(emissions[0].origin, Some(Vec3::Z));
        assert_eq!(emissions[1].weapon.as_deref(), Some("rifle"));
        assert!(projectile_impact_emissions(&[]).is_empty());
    }

    #[test]
    fn projectile_dispatch_point_is_the_contact_point_for_direct_hits_and_none_for_splash() {
        for splash in [false, true] {
            let registry = Rc::new(RefCell::new(EntityRegistry::new()));
            let target = spawn_target(
                &mut registry.borrow_mut(),
                Vec3::new(0.0, 0.0, -0.75),
                Vec3::splat(0.1),
            );
            let neighbor = spawn_target(
                &mut registry.borrow_mut(),
                Vec3::new(1.0, 0.0, -0.75),
                Vec3::splat(0.1),
            );
            let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
            if splash {
                let mut registry = registry.borrow_mut();
                let mut component = registry
                    .get_component::<ProjectileComponent>(projectile)
                    .unwrap()
                    .clone();
                component.splash = Some(SplashDescriptor {
                    knockback: None,
                    radius: 2.0,
                    min_fraction: 0.0,
                    self_damage: true,
                });
                registry.set_component(projectile, component).unwrap();
            }

            let world = CollisionWorld::default();
            let zones = HitZoneStore::new();
            assert!(
                advance(
                    &registry,
                    postretro_entities::LiveFriendlyFire::engine_defaults(),
                    &crate::collision::moving::CombinedCollisionWorld::static_only(
                        &world,
                        crate::collision::MovingBody::Nobody
                    ),
                    &zones,
                    0.0,
                    1.0,
                    &mut |_| {}
                )
                .is_empty()
            );
            let contacts = advance(
                &registry,
                postretro_entities::LiveFriendlyFire::engine_defaults(),
                &crate::collision::moving::CombinedCollisionWorld::static_only(
                    &world,
                    crate::collision::MovingBody::Nobody,
                ),
                &zones,
                0.0,
                1.0,
                &mut |_| {},
            );
            assert_eq!(contacts.len(), 1);

            let dispatches = registry.borrow_mut().take_impact_dispatches();
            if splash {
                assert!(
                    dispatches
                        .iter()
                        .any(|dispatch| dispatch.target == neighbor),
                    "the blast damaged the neighbor"
                );
                assert!(
                    dispatches.iter().all(|dispatch| dispatch.point.is_none()),
                    "a splash receiver is not at the blast centre"
                );
            } else {
                assert_eq!(dispatches.len(), 1);
                assert_eq!(dispatches[0].target, target);
                assert_eq!(dispatches[0].point, Some(contacts[0].point));
            }
        }
    }

    // Pin P14: the projectile despawns on the tick it hits; its contact survives.
    #[test]
    fn projectile_despawned_on_hit_reports_its_full_contact_and_source() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        {
            let mut registry = registry.borrow_mut();
            let mut component = registry
                .get_component::<ProjectileComponent>(projectile)
                .unwrap()
                .clone();
            component.source_weapon = Some("enemy.rifle".to_string());
            registry.set_component(projectile, component).unwrap();
        }

        let world = CollisionWorld::default();
        let zones = HitZoneStore::new();
        // The spawn tick only clears the launch grace; the next tick hits.
        assert!(
            advance(
                &registry,
                postretro_entities::LiveFriendlyFire::engine_defaults(),
                &crate::collision::moving::CombinedCollisionWorld::static_only(
                    &world,
                    crate::collision::MovingBody::Nobody
                ),
                &zones,
                0.0,
                1.0,
                &mut |_| {}
            )
            .is_empty()
        );
        let contacts = advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut |_| {},
        );

        assert!(
            !registry.borrow().exists(projectile),
            "despawned in the hit tick"
        );
        let [event] = contacts.as_slice() else {
            panic!("one contact, got {contacts:?}");
        };
        assert_eq!(event.target, Some(target));
        assert_eq!(event.source_weapon.as_deref(), Some("enemy.rifle"));
        assert_eq!(
            event.activation, projectile,
            "a lone projectile is its own activation"
        );
        assert!(event.normal.is_finite() && event.normal != Vec3::ZERO);
        let emissions = projectile_impact_emissions(&contacts);
        assert_eq!(emissions.len(), 1);
        assert_eq!(emissions[0].weapon.as_deref(), Some("enemy.rifle"));
    }

    // Two projectiles strike one crate on one tick, and the first one's policy
    // removes it before the second applies.
    #[test]
    fn projectiles_name_the_body_they_struck_after_an_earlier_one_removes_it() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = {
            let mut registry = registry.borrow_mut();
            let target = spawn_target(&mut registry, Vec3::new(0.0, 0.0, -0.75), Vec3::splat(0.1));
            registry
                .set_component(
                    target,
                    DescriptorProvenance {
                        canonical_name: "crate".into(),
                        owned_components: Default::default(),
                        map_overrides: Default::default(),
                        spawn_path: DescriptorSpawnPath::MapPlacement,
                    },
                )
                .unwrap();
            for _ in 0..2 {
                spawn_projectile(&mut registry, 2.0, 0.0, 5.0);
            }
            target
        };
        advance_once(&registry, 1.0);
        let world = CollisionWorld::default();
        let contacts = advance(
            &registry,
            LiveFriendlyFire::engine_defaults(),
            &CombinedCollisionWorld::static_only(&world, MovingBody::Nobody),
            &HitZoneStore::new(),
            0.0,
            1.0,
            &mut |registry| {
                let _ = registry.despawn(target);
            },
        );

        assert!(!registry.borrow().exists(target));
        assert_eq!(contacts.len(), 2);
        let mut bursts = Vec::new();
        registry
            .borrow_mut()
            .drain_impact_particle_requests_into(&mut bursts);
        assert_eq!(bursts.len(), 2, "one burst a contact");
        for (contact, burst) in contacts.iter().zip(&bursts) {
            assert_eq!(contact.body.as_deref(), Some("crate"));
            assert_eq!(contact.direction, Vec3::NEG_Z);
            assert_eq!(
                burst.target,
                postretro_foundation::ImpactTarget::Body("crate".into())
            );
            assert_eq!(burst.direction, Vec3::NEG_Z);
        }
    }

    #[test]
    fn independent_projectiles_resolve_their_own_later_tick_impacts() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target_a = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let target_b = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(1.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let projectile_a = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        let projectile_b = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 7.0);
        registry
            .borrow_mut()
            .set_component(
                projectile_b,
                Transform {
                    position: Vec3::X,
                    ..Transform::default()
                },
            )
            .expect("second projectile starts on its own lane");

        advance_once(&registry, 1.0);
        for target in [target_a, target_b] {
            let current = registry
                .borrow()
                .get_component::<HealthComponent>(target)
                .expect("target remains live")
                .current;
            assert!((current - 20.0).abs() <= f32::EPSILON);
        }

        advance_once(&registry, 1.0);
        let health_a = registry
            .borrow()
            .get_component::<HealthComponent>(target_a)
            .expect("first target remains live")
            .current;
        assert!((health_a - 15.0).abs() <= f32::EPSILON);
        let health_b = registry
            .borrow()
            .get_component::<HealthComponent>(target_b)
            .expect("second target remains live")
            .current;
        assert!((health_b - 13.0).abs() <= f32::EPSILON);
        assert!(!registry.borrow().exists(projectile_a));
        assert!(!registry.borrow().exists(projectile_b));
    }

    #[test]
    fn projectile_contact_at_final_range_boundary_wins_over_expiry() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.6),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 0.5, 0.0, 5.0);

        advance_once(&registry, 1.0);
        advance_once(&registry, 1.0);

        let current = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live")
            .current;
        assert!(
            (current - 15.0).abs() <= f32::EPSILON,
            "the final swept segment resolves its contact before expiring"
        );
        assert!(!registry.borrow().exists(projectile));
    }

    #[test]
    fn projectile_world_contact_wins_when_world_and_entity_tois_are_equal() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.5),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 1.0, 0.0, 5.0);
        let world = wall_at_z(-0.4);
        let zones = HitZoneStore::new();
        let mut ignore_impact = |_: &mut EntityRegistry| {};

        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );
        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );

        let current = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live")
            .current;
        assert!(
            (current - 20.0).abs() <= f32::EPSILON,
            "world wins the equal-TOI tie, so the entity takes no damage"
        );
        assert!(!registry.borrow().exists(projectile));
    }

    #[test]
    fn entity_contact_just_before_wall_wins_without_movement_skin_inflation() {
        // Regression: movement's skin distance advanced the projectile/world
        // contact ahead of an entity whose expanded volume was physically first.
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.41),
            Vec3::splat(0.02),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 1.0, 0.1, 5.0);
        let world = wall_at_z(-0.4);
        let zones = HitZoneStore::new();
        let mut ignore_impact = |_: &mut EntityRegistry| {};

        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );
        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut ignore_impact,
        );

        let current = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live")
            .current;
        assert!((current - 15.0).abs() <= f32::EPSILON);
        assert!(!registry.borrow().exists(projectile));
    }

    #[test]
    fn projectile_collision_excludes_model_body_and_independent_observer_visual() {
        // Regression: a zone-bearing model body hit itself at TOI zero, while an
        // independent visual projectile could consume another projectile's flight.
        let mut registry = EntityRegistry::new();
        let active = spawn_projectile(&mut registry, 1.0, 0.1, 5.0);
        let owner = registry
            .get_component::<ProjectileComponent>(active)
            .expect("projectile component attaches")
            .owner_pawn;
        registry
            .set_component(
                active,
                MeshComponent::stateless("models/bolt.gltf".to_string()),
            )
            .expect("model body attaches");
        let observer = registry.spawn(Transform::default());
        registry
            .set_component(
                observer,
                MeshComponent::stateless("models/bolt.gltf".to_string()),
            )
            .expect("observer model attaches");
        registry
            .set_component(
                observer,
                DescriptorProvenance {
                    canonical_name: "bolt_weapon".to_string(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::ProjectilePresentation,
                },
            )
            .expect("observer provenance attaches");
        let intentional_mesh_target = registry.spawn(Transform::default());
        registry
            .set_component(
                intentional_mesh_target,
                MeshComponent::stateless("models/target.gltf".to_string()),
            )
            .expect("intentional mesh target attaches");

        assert!(projectile_collision_excludes(
            &registry,
            Some(active),
            owner,
            active,
        ));
        assert!(projectile_collision_excludes(
            &registry,
            Some(active),
            owner,
            owner,
        ));
        assert!(projectile_collision_excludes(
            &registry,
            Some(active),
            owner,
            observer,
        ));
        assert!(!projectile_collision_excludes(
            &registry,
            Some(active),
            owner,
            intentional_mesh_target,
        ));
    }

    #[test]
    fn projectile_skips_damage_when_target_dies_between_fire_and_impact() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);

        advance_once(&registry, 1.0);
        let mut health = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live before its independent death")
            .clone();
        health.current = 0.0;
        registry
            .borrow_mut()
            .set_component(target, health)
            .expect("other damage source can kill the target during flight");

        advance_once(&registry, 1.0);

        let health = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target entity persists for the liveness check")
            .clone();
        assert!(health.current.abs() <= f32::EPSILON);
        assert!(health.contributor_ledger.entries().is_empty());
        assert!(!registry.borrow().exists(projectile));
    }

    // Regression: a queued despawn left a positive-HP target registry-live, so
    // a later projectile from the same flight batch damaged and dispatched it.
    #[test]
    fn projectile_batch_skips_later_impact_after_target_commits_to_despawn() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let first = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        let later = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);

        advance_once(&registry, 1.0);
        let world = CollisionWorld::default();
        let zones = HitZoneStore::new();
        let mut policy_fires = 0;
        advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut |registry| {
                policy_fires += 1;
                crate::impact_effects::despawn(registry, target, Some(1000.0));
            },
        );

        let registry = registry.borrow();
        let health = registry
            .get_component::<HealthComponent>(target)
            .expect("queued despawn keeps the target live");
        assert!((health.current - 15.0).abs() <= f32::EPSILON);
        assert_eq!(health.contributor_ledger.total_recorded_hits(), 1);
        assert_eq!(policy_fires, 1);
        assert!(
            crate::scripting_systems::health::is_terminally_committed_to_removal(&registry, target,)
        );
        assert!(!registry.exists(first));
        assert!(!registry.exists(later));
    }

    #[test]
    fn flipbook_age_advances_after_spawn_pass_for_authoritative_and_predicted_projectiles() {
        let authoritative_registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let authoritative =
            spawn_projectile(&mut authoritative_registry.borrow_mut(), 2.0, 0.0, 5.0);
        let predicted_registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let predicted = spawn_projectile(&mut predicted_registry.borrow_mut(), 2.0, 0.0, 5.0);
        {
            let mut component = authoritative_registry
                .borrow()
                .get_component::<ProjectileComponent>(authoritative)
                .expect("authoritative projectile component attaches")
                .clone();
            component.flipbook_active = true;
            authoritative_registry
                .borrow_mut()
                .set_component(authoritative, component)
                .expect("authoritative projectile component updates");
        }
        {
            let mut component = predicted_registry
                .borrow()
                .get_component::<ProjectileComponent>(predicted)
                .expect("predicted projectile component attaches")
                .clone();
            component.flipbook_active = true;
            component.predicted_shot_id = Some(test_shot_id(7));
            predicted_registry
                .borrow_mut()
                .set_component(predicted, component)
                .expect("predicted projectile component updates");
        }

        let world = CollisionWorld::default();
        let zones = HitZoneStore::new();
        let mut ignore_impact = |_: &mut EntityRegistry| {};
        advance(
            &authoritative_registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            0.25,
            &mut ignore_impact,
        );
        let mut no_predicted_resolution = |_resolution: PredictedProjectileResolution| {};
        advance_predicted(
            &predicted_registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            0.25,
            &mut no_predicted_resolution,
        );
        assert!(
            authoritative_registry
                .borrow()
                .get_component::<ProjectileComponent>(authoritative)
                .expect("authoritative projectile remains live after its spawn pass")
                .elapsed_flight_age
                .abs()
                <= f32::EPSILON,
            "the authoritative spawn pass must leave the flipbook on frame zero"
        );
        assert!(
            predicted_registry
                .borrow()
                .get_component::<ProjectileComponent>(predicted)
                .expect("predicted projectile remains live after its spawn pass")
                .elapsed_flight_age
                .abs()
                <= f32::EPSILON,
            "the predicted spawn pass must leave the flipbook on frame zero"
        );

        advance(
            &authoritative_registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            0.25,
            &mut ignore_impact,
        );
        advance_predicted(
            &predicted_registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            0.25,
            &mut no_predicted_resolution,
        );
        let authoritative_age = authoritative_registry
            .borrow()
            .get_component::<ProjectileComponent>(authoritative)
            .expect("authoritative projectile remains live after its travel pass")
            .elapsed_flight_age;
        let predicted_age = predicted_registry
            .borrow()
            .get_component::<ProjectileComponent>(predicted)
            .expect("predicted projectile remains live after its travel pass")
            .elapsed_flight_age;
        assert!((authoritative_age - 0.25).abs() <= f32::EPSILON);
        assert!((predicted_age - 0.25).abs() <= f32::EPSILON);
    }

    #[test]
    fn predicted_projectile_declares_later_impact_without_mutating_target_health() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        let mut component = registry
            .borrow()
            .get_component::<ProjectileComponent>(projectile)
            .expect("projectile component attaches")
            .clone();
        component.predicted_shot_id = Some(test_shot_id(0));
        component.impact_light = Some(impact_light());
        component.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 2.0,
            min_fraction: 0.0,
            self_damage: true,
        });
        registry
            .borrow_mut()
            .set_component(projectile, component)
            .expect("prediction shot id attaches");

        let world = CollisionWorld::default();
        let zones = HitZoneStore::new();
        let mut resolutions = Vec::new();
        advance_predicted(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut |resolution| resolutions.push(resolution),
        );
        assert!(
            resolutions.is_empty(),
            "spawn pass never resolves an impact"
        );

        advance_predicted(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut |resolution| resolutions.push(resolution),
        );

        assert_eq!(resolutions.len(), 1);
        match &resolutions[0] {
            PredictedProjectileResolution::Impact {
                shot_id, impact, ..
            } => {
                assert_eq!(*shot_id, test_shot_id(0));
                assert_eq!(impact.target, Some(target));
            }
            PredictedProjectileResolution::Expired { .. } => {
                panic!("the target contact must declare an impact, not expiry")
            }
        }
        let current = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .expect("target remains live")
            .current;
        assert!(
            (current - 20.0).abs() <= f32::EPSILON,
            "connected-client prediction declares the hit; it never writes enemy Health"
        );
        assert_eq!(
            impact_lights(&registry.borrow()).len(),
            1,
            "the predicted contact still produces its local presentation flash"
        );
    }

    // Regression: connected-client model projectiles updated only current Transform,
    // leaving mesh interpolation pinned to their spawn pose.
    #[test]
    fn predicted_model_projectile_snapshots_each_frame_before_transform_update() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 10.0, 0.0, 5.0);
        let mut component = registry
            .borrow()
            .get_component::<ProjectileComponent>(projectile)
            .expect("projectile component attaches")
            .clone();
        component.predicted_shot_id = Some(test_shot_id(17));
        {
            let mut registry = registry.borrow_mut();
            registry
                .set_component(projectile, component)
                .expect("prediction shot id attaches");
            registry
                .set_component(
                    projectile,
                    MeshComponent::stateless("models/projectiles/test-rocket.gltf".to_string()),
                )
                .expect("rigid model body attaches");
        }

        let world = CollisionWorld::default();
        let zones = HitZoneStore::new();
        let mut resolutions = Vec::new();
        advance_predicted(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            0.0,
            &mut |resolution| resolutions.push(resolution),
        );
        advance_predicted(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            &zones,
            0.0,
            1.0,
            &mut |resolution| resolutions.push(resolution),
        );

        let registry = registry.borrow();
        assert!(resolutions.is_empty());
        assert!(registry.get_component::<MeshComponent>(projectile).is_ok());
        let previous = registry
            .interpolated_transform(projectile, 0.0)
            .expect("model body retains its prior frame pose");
        let midpoint = registry
            .interpolated_transform(projectile, 0.5)
            .expect("model body interpolates between frame poses");
        let current = registry
            .interpolated_transform(projectile, 1.0)
            .expect("model body reaches its current frame pose");
        assert!((previous.position.z - 0.0).abs() <= f32::EPSILON);
        assert!((midpoint.position.z + 0.5).abs() <= f32::EPSILON);
        assert!((current.position.z + 1.0).abs() <= f32::EPSILON);
    }
    #[test]
    fn held_world_participation_rechecks_queued_projectile_contact_after_pickup() {
        use postretro_entities::components::inventory::Inventory;
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let holder = registry.borrow_mut().spawn(Transform::default());
        let first = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        let later = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        advance_once(&registry, 1.0);
        let mut policies = 0;
        let contacts = advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &CollisionWorld::new(),
                crate::collision::MovingBody::Nobody,
            ),
            &HitZoneStore::new(),
            0.0,
            1.0,
            &mut |registry| {
                policies += 1;
                let mut inventory = Inventory::default();
                inventory.wieldables[9] = Some(target);
                registry.set_component(holder, inventory).unwrap();
            },
        );
        let registry = registry.borrow();
        assert_eq!(policies, 1);
        assert_eq!(
            contacts.len(),
            2,
            "accepted endpoints still present after pickup; target damage is rechecked"
        );
        let health = registry.get_component::<HealthComponent>(target).unwrap();
        assert_eq!(health.current, 15.0);
        assert_eq!(health.contributor_ledger.total_recorded_hits(), 1);
        assert!(!registry.exists(first));
        assert!(!registry.exists(later));
    }

    #[test]
    fn direct_projectile_hit_deals_its_frozen_damage_type() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        registry
            .borrow_mut()
            .set_defense_vocabulary(std::sync::Arc::new(
                postretro_foundation::defense::DefenseVocabulary {
                    layers: Vec::new(),
                    damage_types: vec![postretro_foundation::defense::DamageTypeDeclaration {
                        name: "heavy".to_string(),
                        matrix: std::collections::BTreeMap::from([(
                            "health".to_string(),
                            postretro_foundation::defense::PoolMultiplier::Scale(2.0),
                        )]),
                    }],
                    default_damage_type: None,
                    statuses: Vec::new(),
                },
            ));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        {
            let mut registry = registry.borrow_mut();
            let mut component = registry
                .get_component::<ProjectileComponent>(projectile)
                .unwrap()
                .clone();
            component.damage_type = Some(0);
            registry.set_component(projectile, component).unwrap();
        }
        advance_once(&registry, 1.0);
        advance_once(&registry, 1.0);
        let current = registry
            .borrow()
            .get_component::<HealthComponent>(target)
            .unwrap()
            .current;
        assert!(
            (current - 10.0).abs() <= f32::EPSILON,
            "heavy is ×2: {current}"
        );
    }

    // A direct impact drains a shield by the projectile's frozen type, taking
    // that type's matrix entry for the layer.
    #[test]
    fn direct_projectile_hit_drains_a_shield_by_its_frozen_damage_type() {
        use postretro_entities::components::defense_layers::{
            DefenseLayer, DefenseLayersComponent,
        };
        use postretro_foundation::defense::{
            DamageTypeDeclaration, DefenseVocabulary, PoolMultiplier,
        };
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        registry
            .borrow_mut()
            .set_defense_vocabulary(std::sync::Arc::new(DefenseVocabulary {
                layers: vec!["shield".to_string()],
                damage_types: vec![DamageTypeDeclaration {
                    name: "plasma".to_string(),
                    matrix: std::collections::BTreeMap::from([(
                        "shield".to_string(),
                        PoolMultiplier::Scale(1.5),
                    )]),
                }],
                default_damage_type: None,
                statuses: Vec::new(),
            }));
        let target = spawn_target(
            &mut registry.borrow_mut(),
            Vec3::new(0.0, 0.0, -0.75),
            Vec3::splat(0.1),
        );
        registry
            .borrow_mut()
            .set_component(
                target,
                DefenseLayersComponent {
                    descriptor: None,
                    layers: vec![DefenseLayer {
                        name: "shield".to_string(),
                        value: 10.0,
                        capacity: 10.0,
                        recharge_delay_ms: 3_000.0,
                        recharge_rate: 0.0,
                        resist: Vec::new(),
                        refill: Default::default(),
                    }],
                    health_resist: Vec::new(),
                    last_hit_tick: None,
                },
            )
            .unwrap();
        let projectile = spawn_projectile(&mut registry.borrow_mut(), 2.0, 0.0, 5.0);
        {
            let mut registry = registry.borrow_mut();
            let mut component = registry
                .get_component::<ProjectileComponent>(projectile)
                .unwrap()
                .clone();
            component.damage_type = Some(0);
            registry.set_component(projectile, component).unwrap();
        }
        advance_once(&registry, 1.0);
        advance_once(&registry, 1.0);
        let mut registry = registry.borrow_mut();
        let shield = registry
            .get_component::<DefenseLayersComponent>(target)
            .unwrap()
            .layers[0]
            .value;
        assert!(
            (shield - 2.5).abs() <= 1.0e-5,
            "plasma is ×1.5 on the shield: {shield}"
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(target)
                .unwrap()
                .current,
            20.0,
            "the shield absorbs the whole impact"
        );
        let dispatches = registry.take_impact_dispatches();
        assert_eq!(dispatches.len(), 1);
        assert_eq!(dispatches[0].damage_type, Some(0));
        assert!((dispatches[0].absorbed - 7.5).abs() <= 1.0e-5);
    }
}
