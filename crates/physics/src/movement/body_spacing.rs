// The minimum distance between players and living NPCs, as a velocity rule: the
// distance function, the near-body list a tick reads, and the limit applied
// before the collision sweep. Pure: the result depends on the arguments alone,
// so host movement, client prediction and reconcile replay agree.
// See: context/lib/movement.md §6 (Body spacing)

use glam::{Vec2, Vec3};
use postretro_foundation::{GroundRef, PlayerMovementComponent};

use crate::collision::moving::CombinedCollisionWorld;
use crate::movement::SubstrateResult;
use crate::movement::body_capsule;
use crate::movement::grade::WallClimb;
use crate::movement::shove_ledge::{Swept, sweep_held_at_ledge};
use crate::movement::substrate::{integrate_collision, player_step_params};

/// Clearance past the longer reach, in metres: how far a camera at a
/// player's centre stays from the skin of whoever it is pressed against. With it
/// a torso stays outside the band where a mesh dissolves near the camera.
pub const BODY_CLEARANCE: f32 = 0.3;

/// Speed a player may press into an NPC at, m/s. Pushed in the open, an NPC gives
/// way at two thirds of it: about 1 m/s, so a horde parts slowly and stays in
/// melee reach.
const PRESS_NPC_SPEED: f32 = 1.5;

/// Speed a player may press into a teammate at, m/s. A still teammate moves at
/// half of it: about 1.5 m/s, so nobody holds a doorway.
const PRESS_TEAMMATE_SPEED: f32 = 3.0;

/// Share of the overlap each body opens per tick. A half each clears a pair in
/// one tick, so a pushed pair settles instead of swinging about the distance.
const RELEASE_SHARE: f32 = 0.5;

/// Fastest two bodies are parted, m/s: players on one spawn slide clear over
/// about a tenth of a second instead of jumping apart.
const MAX_SHOVE_SPEED: f32 = 4.0;

/// Overlap ignored as rounding, metres, so a body standing at the distance is
/// never nudged.
const CONTACT_SLACK: f32 = 1.0e-4;

/// Centres nearer than this, in metres, have no usable direction between them.
const COINCIDENT_DISTANCE: f32 = 1.0e-3;

/// Rounding allowed when testing a velocity against a limit, m/s.
const SPEED_SLACK: f32 = 1.0e-4;

/// Two limits whose directions cross at less than this (a sine) meet too far
/// away to be worth a corner.
const PARALLEL_SPREAD: f32 = 1.0e-3;

/// How far past touching spans, in metres, a body above or below still counts as
/// near: a crouched player may stand up into its height within the tick.
const NEAR_VERTICAL_MARGIN: f32 = 1.0;

/// Bodies one body reads per tick, nearest first. A full ring of stock enemies
/// around a player at the minimum distance is five or six; of larger ones, about
/// this many.
pub const MAX_NEAR_BODIES: usize = 8;

/// The least centre-to-centre distance on the ground plane between two bodies,
/// in metres; the same from either side. The capsules never overlap, and a
/// player's camera stays clear of the other body's reach. An NPC has no camera
/// to clear, so a player's own reach counts between players only, and never
/// moves an NPC out of its attack range. The one owner of the distance: melee reach,
/// standoffs and lunge stops read it here.
pub fn min_body_distance(a: BodySize, b: BodySize) -> f32 {
    let clear_of_camera = |body: BodySize, viewer: BodySize| match viewer.kind {
        BodyKind::Player => body.reach + BODY_CLEARANCE,
        BodyKind::Npc => 0.0,
    };
    (a.radius + b.radius)
        .max(clear_of_camera(a, b))
        .max(clear_of_camera(b, a))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    Player,
    Npc,
}

/// How much room a body needs, in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodySize {
    /// The collision capsule's radius.
    pub radius: f32,
    /// How far the head and chest reach from the centre; never less than
    /// `radius`.
    pub reach: f32,
    pub kind: BodyKind,
}

impl BodySize {
    /// A player no wider than its capsule.
    pub const fn player(radius: f32) -> Self {
        Self {
            radius,
            reach: radius,
            kind: BodyKind::Player,
        }
    }

    /// An NPC no wider than its capsule.
    pub const fn npc(radius: f32) -> Self {
        Self {
            radius,
            reach: radius,
            kind: BodyKind::Npc,
        }
    }

    /// This size with an authored reach. `None`, or one inside the capsule,
    /// changes nothing.
    pub fn reaching(self, reach: Option<f32>) -> Self {
        Self {
            reach: reach.map_or(self.reach, |reach| reach.max(self.radius)),
            ..self
        }
    }
}

/// One body that takes up space, as another body reads it for a tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacedBody {
    /// Capsule centre, world space.
    pub centre: Vec3,
    pub size: BodySize,
    /// Centre to head, end cap included.
    pub half_extent: f32,
}

/// The nearest bodies to one body: a fixed-size value, so a prediction history
/// can keep it beside each command.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NearBodies {
    bodies: [NearBody; MAX_NEAR_BODIES],
    len: u8,
}

/// A [`SpacedBody`] and which way the reader leaves it when both stand on one
/// spot. The two bodies of a pair hold opposite answers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NearBody {
    pub body: SpacedBody,
    leaves_toward_positive_x: bool,
}

impl NearBodies {
    const VACANT: NearBody = NearBody {
        body: SpacedBody {
            centre: Vec3::ZERO,
            size: BodySize::npc(0.0),
            half_extent: 0.0,
        },
        leaves_toward_positive_x: false,
    };

    pub const EMPTY: Self = Self {
        bodies: [Self::VACANT; MAX_NEAR_BODIES],
        len: 0,
    };

    /// The up to [`MAX_NEAR_BODIES`] candidates nearest to touching `reader`:
    /// those at its height first, then those just above or below, each nearest
    /// first. Equal distances order by position, then id, so the pick never
    /// depends on the order candidates arrive in.
    ///
    /// Each id only names its body: the reader's own is skipped, and the order
    /// of two ids decides which way each goes when they share a spot. Peers that
    /// must agree on that must order the ids alike.
    pub fn nearest(
        reader_id: u64,
        reader: &SpacedBody,
        candidates: impl IntoIterator<Item = (u64, SpacedBody)>,
    ) -> Self {
        let clearance = |body: &SpacedBody| {
            horizontal(body.centre - reader.centre).length()
                - min_body_distance(reader.size, body.size)
        };
        // Not touching heights: only a reader that stands up within the tick, or
        // a body it rises to, can meet these.
        let apart = |body: &SpacedBody| {
            (body.centre.y - reader.centre.y).abs() >= reader.half_extent + body.half_extent
        };
        let mut near = Self::EMPTY;
        let mut ids = [0; MAX_NEAR_BODIES];
        for (id, body) in candidates {
            let above = (body.centre.y - reader.centre.y).abs();
            let clear = clearance(&body);
            if id == reader_id
                || !clear.is_finite()
                || above >= reader.half_extent + body.half_extent + NEAR_VERTICAL_MARGIN
            {
                continue;
            }
            let place = near
                .as_slice()
                .iter()
                .zip(&ids)
                .take_while(|(kept, kept_id)| {
                    let kept = &kept.body;
                    apart(kept)
                        .cmp(&apart(&body))
                        .then(clearance(kept).total_cmp(&clear))
                        .then(kept.centre.x.total_cmp(&body.centre.x))
                        .then(kept.centre.z.total_cmp(&body.centre.z))
                        .then((**kept_id).cmp(&id))
                        .is_le()
                })
                .count();
            if place >= MAX_NEAR_BODIES {
                continue;
            }
            near.len = (near.len + 1).min(MAX_NEAR_BODIES as u8);
            let end = near.len as usize;
            near.bodies.copy_within(place..end - 1, place + 1);
            ids.copy_within(place..end - 1, place + 1);
            ids[place] = id;
            near.bodies[place] = NearBody {
                body,
                leaves_toward_positive_x: reader_id > id,
            };
        }
        near
    }

    pub fn as_slice(&self) -> &[NearBody] {
        &self.bodies[..self.len as usize]
    }
}

/// What spacing makes of one body's velocity this tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct SpacedMotion {
    /// The body's own velocity, with the part that closed inside the distance
    /// gone. This is what it keeps.
    pub(super) own: Vec3,
    /// Slows `own` for this tick only: the resistance of whoever it presses.
    pub(super) resistance: Vec3,
    /// Moves the body out of whoever is too close, for this tick only. The part
    /// the ledge rule governs.
    pub(super) shove: Vec3,
}

/// Apply spacing to `velocity`, m/s, of the body `reader` over a step of `dt`
/// seconds. `None` when no body is near enough to matter, so the caller's motion
/// stays bit-identical. Horizontal only: vertical velocity passes through.
///
/// Every limit reads the bodies where they stand at the start of the step, so
/// the order bodies step in never shows. Two players step at once and each may
/// close half the gap between them; an NPC reads players that have already
/// moved, and closes all of it.
pub(super) fn space_motion(
    reader: &SpacedBody,
    velocity: Vec3,
    bodies: &[NearBody],
    dt: f32,
) -> Option<SpacedMotion> {
    if dt <= 0.0 || !velocity.is_finite() {
        return None;
    }
    let mut contacts = [Contact::default(); MAX_NEAR_BODIES];
    let mut count = 0;
    for contact in bodies
        .iter()
        .take(MAX_NEAR_BODIES)
        .filter_map(|near| Contact::between(reader, near, dt))
    {
        contacts[count] = contact;
        count += 1;
    }
    let contacts = &contacts[..count];

    let wanted = horizontal(velocity);
    let own = limit(wanted, contacts, &speeds(contacts, |c| c.closing_limit));
    // What is left of own speed once the overlap pushes back.
    let walk_limits = speeds(contacts, |c| {
        if c.release > 0.0 {
            (own.dot(c.toward) - c.release).max(0.0)
        } else {
            c.closing_limit
        }
    });
    let walk = limit(own, contacts, &walk_limits);
    // The rest of the push, less whatever speed the body already leaves at.
    // Never faster than the nearest body asks: several on one side would add up
    // and throw this one past them.
    let need = |c: &Contact| (c.release - own.dot(c.toward).abs()).max(0.0);
    let push: Vec2 = contacts.iter().map(|c| c.toward * -need(c)).sum();
    let push = push.clamp_length_max(contacts.iter().map(need).fold(0.0, f32::max));
    // A push out of one body must not carry this one into another, nor an NPC
    // deeper into a player it already touches.
    let shove_limits = speeds(contacts, |c| {
        if c.release > 0.0 && reader.size.kind == BodyKind::Player {
            f32::INFINITY
        } else {
            (c.closing_limit - walk.dot(c.toward)).max(0.0)
        }
    });
    let shove = nearest_within(push, contacts, &shove_limits);
    if own == wanted && walk == own && shove == Vec2::ZERO {
        return None;
    }
    Some(SpacedMotion {
        own: Vec3::new(own.x, velocity.y, own.y),
        resistance: level(walk - own),
        shove: level(shove),
    })
}

/// The room a player needs.
pub fn player_size(movement: &PlayerMovementComponent) -> BodySize {
    BodySize::player(movement.capsule.radius).reaching(movement.spacing_radius)
}

/// What moves a player for this tick only, m/s.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Spacing {
    resistance: Vec3,
    shove: Vec3,
}

/// Apply spacing to a player about to sweep: its own velocity keeps what spacing
/// leaves of it, and [`sweep_spaced`] moves it by the rest.
pub(super) fn space_player(
    component: &mut PlayerMovementComponent,
    position: Vec3,
    bodies: &[NearBody],
    dt: f32,
) -> Spacing {
    let capsule = body_capsule(component);
    let reader = SpacedBody {
        centre: position,
        size: player_size(component),
        half_extent: capsule.half_height + capsule.radius,
    };
    let Some(motion) = space_motion(&reader, component.velocity, bodies, dt) else {
        return Spacing::default();
    };
    // Out of the protected layers first: they rejoin next tick, and one left
    // running into a body would come back as a kick away from it.
    let blocked = component.velocity - motion.own;
    let blocked = drop_blocked(&mut component.push_velocity, blocked);
    drop_blocked(&mut component.knockback_velocity, blocked);
    component.velocity = motion.own;
    Spacing {
        resistance: motion.resistance,
        shove: motion.shove,
    }
}

/// [`integrate_collision`] with `spacing` on top, which leaves no momentum. A
/// shove holds a grounded player at a ledge.
#[allow(clippy::too_many_arguments)]
pub(super) fn sweep_spaced(
    component: &mut PlayerMovementComponent,
    collision: &CombinedCollisionWorld<'_>,
    dt: f32,
    position: Vec3,
    previous_ground: GroundRef,
    carry_ground: GroundRef,
    jumped: bool,
    spacing: Spacing,
    wall_climb: Option<WallClimb>,
) -> (Vec3, SubstrateResult) {
    let Spacing { resistance, shove } = spacing;
    let sweep = |component: &mut PlayerMovementComponent, shove: Vec3| {
        integrate_collision(
            component,
            collision,
            dt,
            position,
            previous_ground,
            carry_ground,
            jumped,
            resistance + shove,
            wall_climb,
        )
    };
    if shove == Vec3::ZERO || !component.is_grounded() {
        return sweep(component, shove);
    }
    let start = SweptState::of(component);
    sweep_held_at_ledge(
        collision,
        body_capsule(component),
        player_step_params(component),
        component.velocity + resistance,
        shove,
        dt,
        |shove| {
            start.restore(component);
            let (to, result) = sweep(component, shove);
            Swept {
                from: result.checked_start,
                to,
                outcome: (to, result),
            }
        },
    )
}

/// Everything [`integrate_collision`] writes on a player, so a refused shove can
/// be swept again from the start. The component itself owns heap data.
struct SweptState {
    velocity: Vec3,
    knockback_velocity: Vec3,
    push_velocity: Vec3,
    ground: GroundRef,
    air_ticks: u32,
}

impl SweptState {
    fn of(component: &PlayerMovementComponent) -> Self {
        Self {
            velocity: component.velocity,
            knockback_velocity: component.knockback_velocity,
            push_velocity: component.push_velocity,
            ground: component.ground,
            air_ticks: component.air_ticks,
        }
    }

    fn restore(&self, component: &mut PlayerMovementComponent) {
        component.velocity = self.velocity;
        component.knockback_velocity = self.knockback_velocity;
        component.push_velocity = self.push_velocity;
        component.ground = self.ground;
        component.air_ticks = self.air_ticks;
    }
}

/// Take `blocked`, the velocity a limit removed, out of `layer` as far as the
/// layer runs that way. Returns what is left for the next layer.
pub(super) fn drop_blocked(layer: &mut Vec3, blocked: Vec3) -> Vec3 {
    let direction = blocked.normalize_or_zero();
    let dropped = direction * layer.dot(direction).clamp(0.0, blocked.length());
    *layer -= dropped;
    blocked - dropped
}

/// One body whose height overlaps the reader's.
#[derive(Debug, Clone, Copy, Default)]
struct Contact {
    /// Unit direction from the reader to the body.
    toward: Vec2,
    offset: Vec2,
    min_distance: f32,
    /// Fastest the reader's own velocity may run along `toward`.
    closing_limit: f32,
    /// Speed the overlap pushes back at; zero outside the distance.
    release: f32,
}

impl Contact {
    fn between(reader: &SpacedBody, near: &NearBody, dt: f32) -> Option<Self> {
        let other = &near.body;
        let above = (other.centre.y - reader.centre.y).abs();
        if above >= reader.half_extent + other.half_extent {
            return None;
        }
        let offset = horizontal(other.centre - reader.centre);
        let distance = offset.length();
        let toward = if distance > COINCIDENT_DISTANCE {
            offset / distance
        } else if near.leaves_toward_positive_x {
            Vec2::NEG_X
        } else {
            Vec2::X
        };
        let min_distance = min_body_distance(reader.size, other.size);
        let inside = min_distance - distance;
        let press = match (reader.size.kind, other.size.kind) {
            (BodyKind::Player, BodyKind::Npc) => PRESS_NPC_SPEED,
            (BodyKind::Player, BodyKind::Player) => PRESS_TEAMMATE_SPEED,
            // An NPC never pushes a player. NPCs keep apart by steering.
            (BodyKind::Npc, _) => 0.0,
        };
        let gap_share = match (reader.size.kind, other.size.kind) {
            (BodyKind::Player, BodyKind::Player) => 0.5,
            _ => 1.0,
        };
        let overlapping = inside > CONTACT_SLACK;
        Some(Self {
            toward,
            offset,
            min_distance,
            closing_limit: press + (-inside).max(0.0) * gap_share / dt,
            release: if overlapping {
                (inside * RELEASE_SHARE / dt).min(MAX_SHOVE_SPEED)
            } else {
                0.0
            },
        })
    }

    /// Whether a body moving along `velocity` would come within the distance if
    /// it kept going. A body walking past one stays clear of its limit.
    fn is_ahead_of(&self, velocity: Vec2) -> bool {
        self.release > 0.0
            || velocity
                .try_normalize()
                .is_some_and(|heading| heading.perp_dot(self.offset).abs() < self.min_distance)
    }
}

/// One closing speed per contact, m/s; infinite where nothing limits.
type ClosingSpeeds = [f32; MAX_NEAR_BODIES];

fn speeds(contacts: &[Contact], speed: impl Fn(&Contact) -> f32) -> ClosingSpeeds {
    let mut speeds = [f32::INFINITY; MAX_NEAR_BODIES];
    for (slot, contact) in speeds.iter_mut().zip(contacts) {
        *slot = speed(contact);
    }
    speeds
}

/// The velocity nearest `velocity` that closes on no contact in its way faster
/// than `limits`. Sliding around one body can turn it toward another, so
/// contacts join until none is left ahead.
fn limit(velocity: Vec2, contacts: &[Contact], limits: &ClosingSpeeds) -> Vec2 {
    let mut held = [f32::INFINITY; MAX_NEAR_BODIES];
    let mut limited = velocity;
    loop {
        let mut joined = false;
        for (index, contact) in contacts.iter().enumerate() {
            if held[index].is_infinite()
                && limited.dot(contact.toward) > limits[index]
                && contact.is_ahead_of(limited)
            {
                held[index] = limits[index];
                joined = true;
            }
        }
        if !joined {
            return limited;
        }
        limited = nearest_within(velocity, contacts, &held);
    }
}

/// The point nearest `velocity` within every limit, solved exactly, so contact
/// order never shows in the answer: `velocity` itself, its projection on one
/// limit, or the corner where two meet. No limit is negative, so standing still
/// is always within them.
fn nearest_within(velocity: Vec2, contacts: &[Contact], limits: &ClosingSpeeds) -> Vec2 {
    let within = |v: Vec2| {
        contacts
            .iter()
            .zip(limits)
            .all(|(contact, limit)| v.dot(contact.toward) <= limit + SPEED_SLACK)
    };
    if within(velocity) {
        return velocity;
    }
    let mut nearest = Vec2::ZERO;
    let mut consider = |candidate: Vec2| {
        if velocity.distance_squared(candidate) < velocity.distance_squared(nearest)
            && within(candidate)
        {
            nearest = candidate;
        }
    };
    for (index, contact) in contacts.iter().enumerate() {
        let limit = limits[index];
        if limit.is_infinite() {
            continue;
        }
        let toward = contact.toward;
        consider(velocity - toward * (velocity.dot(toward) - limit));
        for (other, other_limit) in contacts.iter().zip(limits).skip(index + 1) {
            let spread = toward.perp_dot(other.toward);
            if other_limit.is_infinite() || spread.abs() < PARALLEL_SPREAD {
                continue;
            }
            consider((other.toward.perp() * -limit + toward.perp() * other_limit) / spread);
        }
    }
    nearest
}

fn horizontal(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

fn level(v: Vec2) -> Vec3 {
    Vec3::new(v.x, 0.0, v.y)
}
