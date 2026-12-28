// Host march of a connected client's splash shot: one world-contact step per
// host tick against that tick's poses (bodies too once its client left
// undeclared, from the cursor at the leave), the on-path credit rule, and
// release.
// See: context/lib/networking.md §Combat authority (march and credit)

use glam::Vec3;
use postretro_combat_model::AuthorizedShot;
use postretro_net::wire;

use postretro_entities::reactions::emitter::{ContactHit, ImpactContact};

use crate::collision::StopRule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::shot_queries::{
    cast_sphere_exact_combined, contact_is_sky, mover_enclosing_point,
};
use crate::declared_contact::{contact_radius, contacts_origin, declared_contact, shot_flight};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::allegiance::{AllegianceStamp, ShotAllegiance};
use postretro_entities::{EntityId, EntityRegistry, LiveFriendlyFire};

/// Travel this close to the reach counts as having reached it.
const REACH_EPSILON: f32 = 1.0e-4;

/// How far beyond a declared world point a host surface still counts as at
/// it: float noise between the client's cast and the host's of one
/// surface. Any wider, and a point declared short of a wall the cursor has
/// not reached yet would take the blast in open air.
const AT_POINT_SLACK: f32 = 0.1;

/// One open client splash shot's march along its frozen path.
#[derive(Debug, Clone)]
pub struct SplashMarch {
    pub(crate) shot: AuthorizedShot,
    /// `None` once its client left ([`Self::orphan`]).
    pub(crate) owner_client_id: Option<u64>,
    /// Distance along the frozen path the march has cleared.
    pub(crate) travelled: f32,
    /// The host's own first world contact; the march stops there.
    pub(crate) contact: Option<MarchContact>,
    /// Travel reached range or lifetime without a contact.
    pub(crate) exhausted: bool,
    /// The bound declaration, from the tick it arrives.
    pub(crate) declaration: Option<BoundDeclaration>,
    /// The host tick (in-tick counter) the march first stepped on. Its travel
    /// is uniform from there, so it names the tick the cursor reached any point.
    pub(crate) first_step_tick: Option<u32>,
    /// The host tick its contact was found on.
    pub(crate) contact_tick: Option<u32>,
    /// Its client left undeclared while it waited at a world contact found
    /// without bodies: the next step sweeps the segment from the cursor to
    /// that contact for bodies ([`Self::sweep_bodies_before_contact`]).
    pub(crate) body_sweep_pending: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MarchContact {
    pub(crate) distance: f32,
    pub(crate) point: Vec3,
    pub(crate) normal: Vec3,
    /// The body struck. Only an undeclared orphaned march sweeps bodies
    /// ([`BoundDeclaration::Undeclared`]); every other contact is world.
    pub(crate) target: Option<EntityId>,
    /// The hit zone struck on `target`, as a host rocket's impact keeps it.
    pub(crate) zone: Option<String>,
}

/// What an undeclared orphaned march's body sweep reads on one tick: the
/// tick's registry and hit zones, posed at `anim_time`, and the live table.
pub(crate) struct MarchBodies<'a> {
    pub(crate) registry: &'a EntityRegistry,
    pub(crate) friendly_fire: LiveFriendlyFire<'a>,
    pub(crate) hit_zone_store: &'a HitZoneStore,
    pub(crate) anim_time: f64,
}

/// What a splash declaration's first valid record says, judged once on arrival.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BoundDeclaration {
    /// No valid record: the client saw no impact.
    Empty,
    /// The first valid record lies off the host path: the host's own march
    /// contact decides.
    OffPath,
    /// Its client left before declaring, so no point was chosen: the march's
    /// own first contact decides, bodies included, as a host rocket's flight
    /// finds it. Bodies the shot passes under the live table are passed. Path
    /// the cursor cleared before the leave stays world-only: bodies' poses
    /// now cannot stand in for where they stood then.
    Undeclared,
    /// The first valid record, on the host path `distance` along it.
    OnPath {
        distance: f32,
        record: wire::HitRecord,
    },
}

/// Where a march's blast lands, or that none does.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MarchOutcome {
    /// The deciding point is not reached yet, or the declaration is not here.
    Wait,
    /// The host's own world contact decides, with its own surface.
    HostContact(MarchContact),
    /// The client's declared on-path point decides.
    Declared(wire::HitRecord),
    /// No blast: FIRE stands, the hit is refused.
    Refused,
}

impl SplashMarch {
    pub(crate) fn new(shot: AuthorizedShot, owner_client_id: u64) -> Option<Self> {
        let flight = Flight::of(&shot)?;
        // An unusable flight is born exhausted: it releases as refused.
        let exhausted = !flight.valid();
        Some(Self {
            shot,
            owner_client_id: Some(owner_client_id),
            travelled: 0.0,
            contact: None,
            exhausted,
            declaration: None,
            first_step_tick: None,
            contact_tick: None,
            body_sweep_pending: false,
        })
    }

    /// Its client left. The rocket flies on and lands as that client's shot,
    /// by its frozen stamp: where the client declared it, or with no
    /// declaration at its own first contact, world or body
    /// ([`BoundDeclaration::Undeclared`]). Its release sends no verdict. A
    /// march already waiting at a world contact for the declaration found it
    /// without bodies, so its next step sweeps that last segment for them.
    pub(crate) fn orphan(&mut self) {
        self.owner_client_id = None;
        if self.declaration.is_none() {
            self.declaration = Some(BoundDeclaration::Undeclared);
            self.body_sweep_pending = self
                .contact
                .as_ref()
                .is_some_and(|contact| contact.target.is_none());
        }
    }

    /// Whether the march has stopped casting: it found its contact or ran out.
    pub(crate) fn resolved(&self) -> bool {
        self.contact.is_some() || self.exhausted
    }

    /// Where the march's cursor stands on its frozen path.
    pub(crate) fn cursor(&self) -> Vec3 {
        match &self.contact {
            Some(contact) => contact.point,
            None => {
                self.shot.fire_origin
                    + self.shot.projectile_direction.unwrap_or(Vec3::ZERO) * self.travelled
            }
        }
    }

    /// One host tick of travel against this tick's world, testing world
    /// contacts only, unless the march is undeclared and orphaned: then
    /// `bodies` too. Never steps on the FIRE tick, as a host-spawned
    /// projectile does not.
    pub(crate) fn step(
        &mut self,
        world: &CombinedCollisionWorld<'_>,
        bodies: &MarchBodies<'_>,
        current_tick: u32,
    ) {
        if current_tick == self.shot.fire_tick {
            return;
        }
        if std::mem::take(&mut self.body_sweep_pending) {
            self.sweep_bodies_before_contact(world, bodies);
        }
        if self.resolved() {
            return;
        }
        self.first_step_tick.get_or_insert(current_tick);
        self.advance_cursor(world, bodies);
        if self.contact.is_some() {
            self.contact_tick = Some(current_tick);
        }
    }

    /// The host tick the march reached `outcome`'s deciding point: its
    /// contact's tick, or the tick its cursor first stood at or past the
    /// declared point. An observer cue names it even when the declaration binds
    /// later, since the flight ended there (`release_tick` otherwise).
    pub(crate) fn deciding_tick(&self, outcome: &MarchOutcome, release_tick: u32) -> u32 {
        let reached = match (outcome, &self.declaration) {
            (MarchOutcome::HostContact(_), _) => self.contact_tick,
            (MarchOutcome::Declared(_), Some(BoundDeclaration::OnPath { distance, .. })) => {
                self.tick_reaching(*distance)
            }
            _ => None,
        };
        reached.unwrap_or(release_tick)
    }

    /// Replay the march's per-tick travel from its first step to the tick it
    /// first covered `distance`: each stepped tick adds one step, clamped at
    /// the reach, exactly as [`Self::step`] accumulates it.
    fn tick_reaching(&self, distance: f32) -> Option<u32> {
        let mut tick = self.first_step_tick?;
        let flight = Flight::of(&self.shot)?;
        let mut travelled = 0.0;
        loop {
            let segment = flight.step.min((flight.reach - travelled).max(0.0));
            travelled += segment;
            if travelled >= distance || segment <= 0.0 {
                return Some(self.contact_tick.map_or(tick, |contact| tick.min(contact)));
            }
            tick = tick.wrapping_add(1);
        }
    }

    /// An orphaned march waiting at a world contact it found without bodies:
    /// sweep the segment from the cursor to that contact with the shot's
    /// frozen allegiance, and strike the first body there the row stops on.
    /// The contact's tick stands: the cursor reached that body by then.
    fn sweep_bodies_before_contact(
        &mut self,
        world: &CombinedCollisionWorld<'_>,
        bodies: &MarchBodies<'_>,
    ) {
        let Some(held) = self.contact.as_ref() else {
            return;
        };
        let Some(flight) = Flight::of(&self.shot) else {
            return;
        };
        let length = held.distance - self.travelled;
        if length <= 0.0 {
            return;
        }
        if let Some(body) =
            flight.contact_or_body_ahead(world, bodies, &self.shot, self.travelled, length)
            && body.target.is_some()
            && body.distance <= held.distance
        {
            self.contact = Some(body);
        }
    }

    /// One tick's cursor travel and contact search.
    fn advance_cursor(&mut self, world: &CombinedCollisionWorld<'_>, bodies: &MarchBodies<'_>) {
        let Some(flight) = Flight::of(&self.shot) else {
            self.exhausted = true;
            return;
        };
        let position = flight.origin + flight.direction * self.travelled;
        // A sweep from inside a mover's brush meets its far face: a cursor
        // enclosed in one that stops shots is struck where it is, before any
        // expiry. One only overlapping a surface, or inside a gate shots pass,
        // is the sweep's to judge.
        if mover_enclosing_point(world, position).is_some() {
            self.contact = Some(MarchContact {
                distance: self.travelled,
                point: position,
                normal: -flight.direction,
                target: None,
                zone: None,
            });
            return;
        }
        let remaining = (flight.reach - self.travelled).max(0.0);
        let segment = flight.step.min(remaining);
        let contact = if matches!(self.declaration, Some(BoundDeclaration::Undeclared)) {
            flight.contact_or_body_ahead(world, bodies, &self.shot, self.travelled, segment)
        } else {
            flight.contact_ahead(world, self.travelled, segment)
        };
        if let Some(contact) = contact {
            self.contact = Some(contact);
            return;
        }
        self.travelled += segment;
        if self.travelled >= flight.reach - REACH_EPSILON {
            self.exhausted = true;
            return;
        }
        self.look_ahead_at_declared_point(world, &flight);
    }

    /// The cursor has reached a declared world point with no host contact
    /// yet: a host surface within [`AT_POINT_SLACK`] beyond the point is the
    /// host's contact there, though the cursor has not reached it.
    fn look_ahead_at_declared_point(
        &mut self,
        world: &CombinedCollisionWorld<'_>,
        flight: &Flight,
    ) {
        let distance = match &self.declaration {
            Some(BoundDeclaration::OnPath { distance, record })
                if record.target == crate::PRESENTATION_CONTACT_TARGET =>
            {
                *distance
            }
            _ => return,
        };
        if self.travelled < distance {
            return;
        }
        let ahead = (distance + AT_POINT_SLACK).min(flight.reach) - self.travelled;
        if ahead > 0.0 {
            self.contact = flight.contact_ahead(world, self.travelled, ahead);
        }
    }

    /// Judge the declaration on its first valid record, once.
    pub(crate) fn bind(&mut self, declaration: &wire::HitDeclaration) {
        if self.declaration.is_some() {
            return;
        }
        let first_valid = declaration
            .records
            .iter()
            .take(self.shot.pellet_count)
            .find(|record| crate::valid_projectile_contact(&self.shot, record));
        self.declaration = Some(match first_valid {
            None => BoundDeclaration::Empty,
            Some(record) => match self.on_path_distance(Vec3::from_array(record.point)) {
                Some(distance) => BoundDeclaration::OnPath {
                    distance,
                    record: record.clone(),
                },
                None => BoundDeclaration::OffPath,
            },
        });
    }

    /// Distance along the frozen path to `point`, when it lies within the
    /// frozen on-path tolerance of the path.
    fn on_path_distance(&self, point: Vec3) -> Option<f32> {
        let flight = Flight::of(&self.shot)?;
        let tolerance = self.shot.splash_on_path_tolerance?;
        let along = (point - self.shot.fire_origin).dot(flight.direction);
        let nearest =
            self.shot.fire_origin + flight.direction * along.clamp(0.0, flight.reach.max(0.0));
        // The distance is not clamped to the reach: a point past it is one the
        // march never covers.
        (point.distance(nearest) <= tolerance).then_some(along.max(0.0))
    }

    /// The deciding point, once the march and the declaration both allow it.
    pub(crate) fn outcome(&self) -> MarchOutcome {
        let Some(declaration) = &self.declaration else {
            return MarchOutcome::Wait;
        };
        match declaration {
            BoundDeclaration::Empty => MarchOutcome::Refused,
            BoundDeclaration::OffPath | BoundDeclaration::Undeclared => {
                match (&self.contact, self.exhausted) {
                    (Some(contact), _) => MarchOutcome::HostContact(contact.clone()),
                    (None, true) => MarchOutcome::Refused,
                    (None, false) => MarchOutcome::Wait,
                }
            }
            BoundDeclaration::OnPath { distance, record } => {
                let world_record = record.target == crate::PRESENTATION_CONTACT_TARGET;
                match &self.contact {
                    // A host contact nearer than the declared point wins with
                    // its own surface; so does one at a declared world point.
                    Some(contact)
                        if contact.distance < *distance
                            || (world_record && contact.distance <= distance + AT_POINT_SLACK) =>
                    {
                        MarchOutcome::HostContact(contact.clone())
                    }
                    // A contact beyond it means the march covered it.
                    Some(_) => MarchOutcome::Declared(record.clone()),
                    None if self.travelled >= *distance => MarchOutcome::Declared(record.clone()),
                    None if self.exhausted => MarchOutcome::Refused,
                    None => MarchOutcome::Wait,
                }
            }
        }
    }
}

/// The frozen flight facts a march steps with.
struct Flight {
    origin: Vec3,
    direction: Vec3,
    radius: f32,
    /// Distance per host tick.
    step: f32,
    /// Frozen range, capped by frozen lifetime.
    reach: f32,
}

impl Flight {
    fn of(shot: &AuthorizedShot) -> Option<Self> {
        let direction = shot.projectile_direction?;
        let speed = shot.projectile_speed?;
        let tick_seconds = shot.projectile_tick_seconds?;
        let lifetime = shot.projectile_lifetime_seconds?;
        let radius = shot.projectile_radius?;
        Some(Self {
            origin: shot.fire_origin,
            direction,
            radius,
            step: speed * tick_seconds,
            reach: shot.range.min(speed * lifetime),
        })
    }

    fn valid(&self) -> bool {
        self.origin.is_finite()
            && self.direction.is_finite()
            && (self.direction.length_squared() - 1.0).abs() <= 1.0e-3
            && self.radius.is_finite()
            && self.radius >= 0.0
            && self.step.is_finite()
            && self.step > 0.0
            && self.reach.is_finite()
            && self.reach >= 0.0
    }

    /// The first world contact within `length` ahead of `travelled`.
    fn contact_ahead(
        &self,
        world: &CombinedCollisionWorld<'_>,
        travelled: f32,
        length: f32,
    ) -> Option<MarchContact> {
        let position = self.origin + self.direction * travelled;
        let hit = cast_sphere_exact_combined(
            world,
            position,
            self.radius,
            self.direction,
            length,
            StopRule::Shots,
        )?;
        let toi = hit.time_of_impact.max(0.0);
        Some(MarchContact {
            distance: travelled + toi,
            point: position + self.direction * toi,
            normal: hit.normal,
            target: None,
            zone: None,
        })
    }

    /// The first world or body contact within `length` ahead of `travelled`,
    /// through the host projectile's own query: the shot's frozen stamp and
    /// damage type read against the live table, so bodies its row passes are
    /// passed and the first it stops on is struck.
    fn contact_or_body_ahead(
        &self,
        world: &CombinedCollisionWorld<'_>,
        bodies: &MarchBodies<'_>,
        shot: &AuthorizedShot,
        travelled: f32,
        length: f32,
    ) -> Option<MarchContact> {
        let position = self.origin + self.direction * travelled;
        let allegiance = ShotAllegiance::new(
            bodies.registry,
            bodies.friendly_fire,
            AllegianceStamp::frozen(shot.pawn, shot.pawn_faction),
            shot.damage_type,
        );
        let impact = crate::sim::resolve_projectile_impact(
            world,
            bodies.registry,
            bodies.hit_zone_store,
            bodies.anim_time,
            position,
            self.direction,
            length,
            self.radius,
            None,
            shot.pawn,
            allegiance,
            shot.damage,
        )?;
        let toi = (impact.point - position).dot(self.direction).max(0.0);
        Some(MarchContact {
            distance: travelled + toi,
            point: impact.point,
            normal: impact.normal,
            target: impact.target,
            zone: impact.zone,
        })
    }
}

/// One march's release: who fired it, and what the host settled.
pub(crate) struct Released {
    /// `None` for an orphaned march, whose client left.
    pub(crate) client_id: Option<u64>,
    pub(crate) shot_id: postretro_combat_model::ShotId,
    /// Where the march's cursor stood when it released.
    pub(crate) cursor: Vec3,
    /// The host tick the march reached its deciding point, at or before the
    /// release tick ([`SplashMarch::deciding_tick`]).
    pub(crate) deciding_tick: u32,
    pub(crate) result: crate::HitDeclarationResult,
}

impl Released {
    pub(crate) fn march_release(&self) -> MarchRelease {
        MarchRelease {
            cursor: self.cursor,
            blast: self.result.projectile_contact,
            on_sky: self.result.on_sky,
        }
    }
}

/// How a march ended, for its observer flight: the cursor's last position,
/// and the blast point, which a refusal does not have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarchRelease {
    pub cursor: Vec3,
    pub blast: Option<Vec3>,
    /// The blast is on a sky face: the flight ends there without a flash.
    pub on_sky: bool,
}

/// A blast this far behind a flight's pose still counts as at it: float noise
/// between the cursor and the blast point.
const FLIGHT_END_EPSILON: f32 = 1.0e-4;

/// Where a marched flight ends at its release, and whether that end is the
/// blast point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FlightEnd {
    pub(crate) point: Vec3,
    /// The flight ends at the blast, so its end pose may flash. One standing
    /// past the blast, or a refusal's, never flashes there.
    pub(crate) at_blast: bool,
}

impl MarchRelease {
    /// Where the observer flight standing at `pose` ends. A blast it has not
    /// passed ends it there; a blast behind it never pulls it back, so it ends
    /// where it stands; a refusal ends it at the march's last cursor. The
    /// blast flashes once at its own point, never at an end pose apart from
    /// it (`networking.md` §Combat authority, Observers).
    pub(crate) fn flight_end(&self, pose: Option<Vec3>, direction: Vec3) -> FlightEnd {
        match (self.blast, pose) {
            (None, _) => FlightEnd {
                point: self.cursor,
                at_blast: false,
            },
            (Some(blast), Some(pose)) if (blast - pose).dot(direction) < -FLIGHT_END_EPSILON => {
                FlightEnd {
                    point: pose,
                    at_blast: false,
                }
            }
            (Some(blast), _) => FlightEnd {
                point: blast,
                at_blast: true,
            },
        }
    }
}

/// Step every open march one host tick against this tick's world, then
/// release each that reached its deciding point with its declaration in
/// hand: the authoritative blast, then its verdict and presentation. Runs in
/// the Projectiles stage, before host projectiles advance and before AI.
/// `on_march_release` hears every release, refusals included, so the
/// observer flight can end where the march did, and names the shot's
/// projectile presentation for its impact cue. `anim_time` poses hit zones
/// for an orphaned march's body sweep, as it does for host projectiles.
#[allow(clippy::too_many_arguments)]
pub fn host_step_splash_marches(
    server: &mut crate::NetServer,
    registry: &mut postretro_entities::EntityRegistry,
    friendly_fire: postretro_entities::LiveFriendlyFire<'_>,
    world: &CombinedCollisionWorld<'_>,
    hit_zone_store: &crate::scripting_systems::hit_zones::HitZoneStore,
    anim_time: f64,
    allocator: &crate::NetworkIdAllocator,
    open_shots: &mut crate::OpenAuthorizedShots,
    current_tick: u32,
    mut on_impact: impl FnMut(&mut postretro_entities::EntityRegistry),
    mut on_march_release: impl FnMut(
        postretro_combat_model::ShotId,
        MarchRelease,
    ) -> Option<postretro_net::wire::NetworkId>,
    mut on_remote_impact: impl FnMut(crate::emission::WeaponEmission),
) -> bool {
    let mut accepted_any_hit = false;
    for released in step_and_release(
        registry,
        friendly_fire,
        world,
        hit_zone_store,
        anim_time,
        allocator,
        open_shots,
        current_tick,
        &mut on_impact,
    ) {
        let projectile = on_march_release(released.shot_id, released.march_release());
        accepted_any_hit |= crate::finish_hit_declaration(
            server,
            registry,
            world,
            allocator,
            released.client_id,
            released.shot_id,
            true,
            released.result,
            released.deciding_tick,
            &mut |_, _, _| projectile.map(crate::ProjectileContactPresentation::at_contact),
            &mut on_remote_impact,
        );
    }
    accepted_any_hit
}

/// The march half of [`host_step_splash_marches`]: each released blast's
/// result, in release order, without sending anything.
#[allow(clippy::too_many_arguments)]
pub(crate) fn step_and_release(
    registry: &mut postretro_entities::EntityRegistry,
    friendly_fire: postretro_entities::LiveFriendlyFire<'_>,
    world: &CombinedCollisionWorld<'_>,
    hit_zone_store: &crate::scripting_systems::hit_zones::HitZoneStore,
    anim_time: f64,
    allocator: &crate::NetworkIdAllocator,
    open_shots: &mut crate::OpenAuthorizedShots,
    current_tick: u32,
    on_impact: &mut impl FnMut(&mut postretro_entities::EntityRegistry),
) -> Vec<Released> {
    if open_shots.marches.is_empty() {
        return Vec::new();
    }
    // One fixed order, so blasts on one tick credit kills the same way on
    // every run. The order buffer is kept between ticks, so a tick allocates
    // only when more marches are open than ever before.
    let mut order = std::mem::take(&mut open_shots.march_order);
    order.clear();
    order.extend(open_shots.marches.keys().copied());
    order.sort_unstable_by_key(|id| {
        let wire = crate::wire_convert::shot_id_to_wire(*id);
        (wire.pawn, wire.start_tick, wire.lane, wire.ordinal)
    });
    let mut released = Vec::new();
    for &id in &order {
        let Some(march) = open_shots.marches.get_mut(&id) else {
            continue;
        };
        // Nothing steps or lands on the FIRE tick, as a host rocket's spawn
        // grace holds it at its launch.
        if current_tick == march.shot.fire_tick {
            continue;
        }
        march.step(
            world,
            &MarchBodies {
                registry: &*registry,
                friendly_fire,
                hit_zone_store,
                anim_time,
            },
            current_tick,
        );
        let outcome = march.outcome();
        if outcome == MarchOutcome::Wait {
            continue;
        }
        let Some(march) = open_shots.marches.remove(&id) else {
            continue;
        };
        let cursor = march.cursor();
        let deciding_tick = march.deciding_tick(&outcome, current_tick);
        let result = release(
            registry,
            friendly_fire,
            world,
            hit_zone_store,
            allocator,
            &march.shot,
            outcome,
            on_impact,
        );
        released.push(Released {
            client_id: march.owner_client_id,
            shot_id: id,
            cursor,
            deciding_tick,
            result,
        });
    }
    open_shots.march_order = order;
    released
}

/// The one authoritative blast at the deciding point. Occlusion and the
/// entity set read this release tick's world.
#[allow(clippy::too_many_arguments)]
fn release(
    registry: &mut postretro_entities::EntityRegistry,
    friendly_fire: postretro_entities::LiveFriendlyFire<'_>,
    world: &CombinedCollisionWorld<'_>,
    hit_zone_store: &crate::scripting_systems::hit_zones::HitZoneStore,
    allocator: &crate::NetworkIdAllocator,
    shot: &AuthorizedShot,
    outcome: MarchOutcome,
    on_impact: &mut impl FnMut(&mut postretro_entities::EntityRegistry),
) -> crate::HitDeclarationResult {
    use crate::weapon::{ActivationOutcome, DamagePayload, WeaponImpact};

    let refused = crate::HitDeclarationResult {
        sounds: shot.sounds.clone(),
        action: shot.action.clone(),
        fire_accepted: true,
        hit_accepted: false,
        projectile_contact: None,
        on_sky: false,
        contacts: Vec::new(),
        weapon: shot
            .source_weapon
            .clone()
            .or_else(|| crate::emission::descriptor_name(registry, shot.weapon)),
        damage_type: registry.dealt_damage_type_name(shot.damage_type),
        origin: None,
        deferred: false,
        damaged_pawns: Vec::new(),
    };
    let Some(splash) = shot.splash.as_ref() else {
        return refused;
    };
    let hit = |point: Vec3, normal: Vec3, target, zone| WeaponImpact {
        point,
        normal,
        direction: shot_flight(shot, point),
        target,
        zone,
        outcome: ActivationOutcome::Hit(DamagePayload {
            amount: shot.damage,
            impulse: Vec3::ZERO,
            damage_type: shot.damage_type,
        }),
    };
    // The shot's own stamp, never its pawn's live faction: a march may
    // release after the pawn left.
    let stamp = AllegianceStamp::frozen(shot.pawn, shot.pawn_faction);
    // The contact names its body before the blast can remove it.
    let (impact, contact) = match outcome {
        MarchOutcome::Wait | MarchOutcome::Refused => return refused,
        // A body an orphaned march struck is the impact target, as a host
        // rocket's is, so the weapon's direct push composes with splash.
        MarchOutcome::HostContact(contact) => {
            let struck = ImpactContact {
                body: contact.target.and_then(|target| registry.body_name(target)),
                direction: shot_flight(shot, contact.point),
                radius: contact_radius(shot),
                ..ImpactContact::new(contact.point, contact.normal, contact.target)
            };
            (
                hit(contact.point, contact.normal, contact.target, contact.zone),
                struck,
            )
        }
        MarchOutcome::Declared(record) => {
            // Keep the declared target only if it remains shot-eligible and the
            // shot lands on it under the live table, as a direct projectile's
            // declaration does: a body it passes or reduces to nothing is
            // dropped, and the blast keeps the declared point and normal. One
            // already dead or removed takes nothing, and the contact names it.
            let mut contact = declared_contact(registry, allocator, shot, &record);
            let target = match contact.hit {
                ContactHit::Entity(target)
                    if crate::shot_lands_on(registry, friendly_fire, shot, target) =>
                {
                    declared_target_live(registry, target).then_some(target)
                }
                ContactHit::Entity(_) => {
                    contact.hit = ContactHit::World;
                    contact.body = None;
                    None
                }
                ContactHit::AbsentBody(_) | ContactHit::World => None,
            };
            let zone = target.and(record.zone.clone());
            (hit(contact.point, contact.normal, target, zone), contact)
        }
    };
    let on_sky = contact.hit == ContactHit::World
        && contact_is_sky(
            world.static_world,
            impact.point,
            shot.projectile_radius.unwrap_or(0.0),
            impact.normal,
        );
    let direction = shot.projectile_direction.unwrap_or(Vec3::ZERO);
    let attacker = registry.exists(shot.pawn).then_some(shot.pawn);
    // Splash replaces direct health damage, but a declared enemy still takes
    // the weapon's direct push, as from a host rocket.
    if impact.target.is_some()
        && let Some(knockback) = shot.knockback
    {
        let mut direct_push = impact.clone();
        direct_push.outcome = ActivationOutcome::Hit(DamagePayload {
            amount: 0.0,
            impulse: postretro_foundation::knockback_impulse(
                knockback.speed,
                knockback.upward_bias,
                direction,
            ),
            damage_type: shot.damage_type,
        });
        crate::sim::apply_authorized_shot_impact_damage(
            registry,
            friendly_fire,
            shot.weapon,
            attacker,
            Some(shot.pawn_life),
            stamp,
            &direct_push,
            shot.credit_source.clone(),
            0.0,
        );
    }
    let mut damaged_pawns = Vec::new();
    let hit_accepted = crate::sim::splash::emit_shot_splash_damage(
        registry,
        friendly_fire,
        hit_zone_store,
        world,
        impact.point,
        crate::sim::blast_sightline_origin(
            world,
            &impact,
            shot.projectile_radius.unwrap_or(0.0),
            direction,
        ),
        splash,
        shot.damage,
        shot.weapon,
        shot.pawn,
        Some(shot.pawn_life),
        true,
        stamp,
        shot.credit_source.clone(),
        shot.damage_type,
        on_impact,
        &mut |registry, target| {
            if crate::sim::player_life::is_player_pawn(registry, target) {
                damaged_pawns.push(target);
            }
        },
    );
    crate::HitDeclarationResult {
        hit_accepted,
        damaged_pawns,
        projectile_contact: Some(impact.point),
        on_sky,
        origin: contacts_origin(shot, std::slice::from_ref(&contact)),
        contacts: if on_sky { Vec::new() } else { vec![contact] },
        ..refused
    }
}

fn declared_target_live(
    registry: &postretro_entities::EntityRegistry,
    target: postretro_entities::EntityId,
) -> bool {
    crate::scripting_systems::health::shot_damage_eligible(registry, target, true)
}
