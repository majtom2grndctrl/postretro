// How a colliding particle flies: straight stretches, each traced against the
// world before the particle flies it.
// See: context/lib/entity_model.md §8.

//! The path is worked out in fixed steps from the throw, whatever the frame
//! rate, and cut into stretches straight enough that a chord stands for each.
//! The chord is what is traced and what is drawn, so a particle is never drawn
//! past a wall its trace met.

use glam::Vec3;
use postretro_foundation::{ParticleBlend, ParticleCollide, SurfaceId};
use postretro_physics::collision::particle_queries::ParticleHit;

use super::ParticlePool;
use super::birth::{Birth, Motion};
use super::landing::Contact;

/// The step the path is worked out in.
const PATH_STEP: f32 = 1.0 / 60.0;
/// How far, in metres, a chord may leave the path it stands for: one sprite
/// pixel at the default 32 to the metre.
const MAX_BEND: f32 = 1.0 / 32.0;
/// The longest stretch, as a share of the particle's life.
const MAX_STRETCH_SHARE: f32 = 0.25;
/// About how long a stretch lasts under full gravity, in seconds: what bends
/// [`MAX_BEND`] off its chord by then.
const FALLING_STRETCH: f32 = 0.15;
/// Casts one particle may make. The last covers the rest of its life in one
/// chord, so no part of a path goes untraced.
pub(super) const MAX_CASTS: u8 = 12;
/// Steps a stretch is worked out in before they lengthen, doubling after each
/// so many more: a life of minutes costs a few hundred, not tens of thousands.
/// The last stretch flies on straight from here.
const FINE_STEPS: u32 = 64;
/// The farthest off a surface a piece stops. Small ones stop half their size
/// off it, so their art is not sunk in the wall.
const MAX_STANDOFF: f32 = 0.1;
/// The nearest, so that a bounce never leaves from the surface itself. An
/// emitter's colliding particles start this far out too: a surface its point
/// lies on is not one they meet.
pub(super) const MIN_STANDOFF: f32 = 0.002;
/// The least a stop counts as facing its surface. A path that grazes one would
/// otherwise back off its whole length.
const MIN_FACING: f32 = 0.25;
/// The slowest bounce, in metres per second. Under full gravity one slower
/// would lift a piece about a centimetre.
const MIN_BOUNCE_SPEED: f32 = 0.5;
/// How squarely the pull must press a slow piece onto a surface for it to stay
/// there: the cosine of 45 degrees. Down a steeper one it tumbles on.
const MIN_HOLD: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// About how long a tumble keeps a piece off the surface, in seconds: past the
/// end of its next stretch, which would otherwise meet the surface at once.
const TUMBLE: f32 = FALLING_STRETCH * 1.2;

/// What the pool asks of the world while particles move.
pub trait ParticleWorld {
    /// Fill each position's gravity and push.
    fn accelerations(&mut self, positions: &[Vec3], accelerations: &mut [(f32, Vec3)]);

    /// The first surface between two points, both included.
    fn cast(&mut self, from: Vec3, to: Vec3) -> Option<ParticleHit>;

    /// The surface that claims a texture [`Self::cast`] reported.
    fn surface_of(&self, texture: u16) -> Option<SurfaceId>;
}

/// How a particle moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flight {
    /// Free, and not stepped yet: its first step covers its whole age.
    New,
    /// By each frame's own step, through anything.
    Free,
    /// Colliding, and not stepped yet.
    Launched,
    /// Along its traced stretch.
    Flying,
    /// At rest until its life ends.
    Resting,
}

/// A straight, traced piece of a path.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stretch {
    from: Vec3,
    to: Vec3,
    /// The particle's age at each end.
    start: f32,
    end: f32,
    /// The path's own velocity at `to`, which the next stretch leaves with.
    exit_velocity: Vec3,
    casts: u8,
    then: Then,
    /// The particle's place among all the pool ever held, whatever its place
    /// in the columns.
    pub(super) number: u64,
}

/// What a particle does at the end of its stretch.
#[derive(Debug, Clone, Copy)]
enum Then {
    /// Take its start in the spawn area, in no time.
    Start(Vec3),
    FlyOn,
    Rest(Contact),
    /// `None` on the sky, where nothing lands.
    End(Option<Contact>),
}

impl Stretch {
    /// A particle at its birth, with nothing traced yet.
    pub(super) fn launched(birth: &Birth, number: u64) -> Self {
        let then = if birth.position == birth.source {
            Then::FlyOn
        } else {
            Then::Start(birth.position)
        };
        Self {
            from: birth.source,
            to: birth.source,
            start: 0.0,
            end: 0.0,
            exit_velocity: birth.velocity,
            casts: 0,
            then,
            number,
        }
    }

    /// Whether what is traced says where the particle is at `age`. One whose
    /// life is over is about to go: nothing left to trace.
    fn covers(&self, age: f32, lifetime: f32) -> bool {
        age < self.end || age >= lifetime || matches!(self.then, Then::Rest(_) | Then::End(_))
    }

    fn position_at(&self, age: f32) -> Vec3 {
        let span = self.end - self.start;
        if span <= 0.0 {
            return self.to;
        }
        self.from
            .lerp(self.to, ((age - self.start) / span).clamp(0.0, 1.0))
    }

    /// Where the path goes from the end of this one, traced with one cast for a
    /// particle `size` metres across.
    fn next(
        &self,
        motion: Motion,
        size: Option<f32>,
        collide: ParticleCollide,
        world: &mut impl ParticleWorld,
    ) -> Self {
        let standoff = size.map_or(MAX_STANDOFF, |size| {
            (size * 0.5).clamp(MIN_STANDOFF, MAX_STANDOFF)
        });
        if let Then::Start(start) = self.then {
            return self.start_at(start, standoff, world);
        }
        let casts = self.casts + 1;
        let last = casts >= MAX_CASTS;
        let start = self.end;
        let limit = if last {
            motion.lifetime
        } else {
            (start + motion.lifetime * MAX_STRETCH_SHARE).min(motion.lifetime)
        };
        let from = self.to;
        let (mut to, mut velocity, mut end) = (from, self.exit_velocity, start);
        let mut steps = 0;
        while end < limit {
            if last && steps >= FINE_STEPS {
                to += velocity * (limit - end);
                end = limit;
                break;
            }
            let longer = (1_u32 << (steps / FINE_STEPS).min(16)) as f32;
            let step = (PATH_STEP * longer).min(limit - end);
            steps += 1;
            // Sampled mid-step, so a volume's edge is met neither early nor late.
            let (gravity, push) = pull_at(to + velocity * (step * 0.5), world);
            let turned = accelerate(velocity, motion, gravity, push, step);
            // A steady pull bends a path this far off its chord.
            let bend = (end + step - start) * (turned - self.exit_velocity).length() / 8.0;
            if !last && end > start && bend > MAX_BEND {
                break;
            }
            to += (velocity + turned) * 0.5 * step;
            velocity = turned;
            // A step too small to count at this age still ends the path.
            end = if end + step > end { end + step } else { limit };
        }
        let mut stretch = Self {
            from,
            to,
            start,
            end,
            exit_velocity: velocity,
            casts,
            then: Then::FlyOn,
            number: self.number,
        };
        // Traced a little past its end, so none ends nearer a surface than the
        // piece may stand.
        let ahead = (to - from).normalize_or_zero() * (standoff / MIN_FACING);
        let Some(hit) = world.cast(from, to + ahead) else {
            return stretch;
        };
        let share = share_before(to - from, &hit, standoff);
        if share >= 1.0 {
            return stretch;
        }
        stretch.to = from.lerp(to, share);
        stretch.end = start + (end - start) * share;
        let contact = Contact {
            point: from + (to - from).normalize_or_zero() * hit.distance,
            normal: hit.normal,
            texture: hit.texture,
            mover: hit.mover,
        };
        stretch.then = match collide {
            // One that met a mover ends there, whatever its layer does.
            _ if !hit.holds => Then::End(hit.mover.map(|_| contact)),
            ParticleCollide::Die => Then::End(Some(contact)),
            ParticleCollide::Stick => Then::Rest(contact),
            ParticleCollide::Bounce(keep) => {
                let arriving = self.exit_velocity.lerp(velocity, share);
                // The path may already have turned away where its chord hits.
                let into = arriving.dot(hit.normal).min(0.0);
                let leaving = (arriving - hit.normal * (2.0 * into)) * keep;
                match leave(leaving, stretch.to, hit.normal, motion, world) {
                    Some(velocity) if !last => {
                        stretch.exit_velocity = velocity;
                        Then::FlyOn
                    }
                    _ => Then::Rest(contact),
                }
            }
        };
        stretch
    }

    /// The step from the source to the start, as part of the path. A start
    /// beyond a wall or a mover moves to stop before it: nothing has landed yet.
    fn start_at(&self, start: Vec3, standoff: f32, world: &mut impl ParticleWorld) -> Self {
        let source = self.to;
        let to = match world.cast(source, start) {
            Some(hit) => source.lerp(start, share_before(start - source, &hit, standoff)),
            None => start,
        };
        Self {
            from: to,
            to,
            casts: self.casts + 1,
            then: Then::FlyOn,
            ..*self
        }
    }
}

/// How much of `path` leads up to `standoff` before the surface it hits.
fn share_before(path: Vec3, hit: &ParticleHit, standoff: f32) -> f32 {
    let length = path.length();
    let facing = (-path.dot(hit.normal) / length).max(MIN_FACING);
    ((hit.distance - standoff / facing).max(0.0) / length).min(1.0)
}

/// How a piece bounced to `velocity` leaves its surface. `None` where it stays
/// instead: too slow to lift off, and pressed there by the pull. Down a steep
/// slope it tumbles on, off a wall it falls, and slow with no pull at all it
/// hangs where it stopped.
fn leave(
    velocity: Vec3,
    point: Vec3,
    normal: Vec3,
    motion: Motion,
    world: &mut impl ParticleWorld,
) -> Option<Vec3> {
    let (gravity, push) = pull_at(point, world);
    let pull = push + Vec3::Y * (gravity * motion.gravity_scale);
    let press = -pull.dot(normal);
    if press >= pull.length() * MIN_HOLD {
        let lifts = velocity.length_squared() >= MIN_BOUNCE_SPEED * MIN_BOUNCE_SPEED;
        return lifts.then_some(velocity);
    }
    let lift = press.max(0.0) * TUMBLE * 0.5;
    Some(velocity + normal * (lift - velocity.dot(normal)).max(0.0))
}

/// The gravity and push at one point.
fn pull_at(point: Vec3, world: &mut impl ParticleWorld) -> (f32, Vec3) {
    let mut acceleration = [(0.0, Vec3::ZERO)];
    world.accelerations(&[point], &mut acceleration);
    acceleration[0]
}

/// `velocity` after `delta` seconds of gravity, push and drag.
pub(super) fn accelerate(
    mut velocity: Vec3,
    motion: Motion,
    gravity: f32,
    push: Vec3,
    delta: f32,
) -> Vec3 {
    velocity.y += gravity * motion.gravity_scale * delta;
    velocity += push * delta;
    velocity * (1.0 - motion.drag * delta).max(0.0)
}

impl ParticlePool {
    /// Whether a colliding particle can be placed at its age with no cast more.
    pub(super) fn is_traced(&self, index: usize) -> bool {
        self.stretches[index].covers(self.ages[index], self.motions[index].lifetime)
    }

    /// About how many casts a colliding particle needs to be placed at its age.
    pub(super) fn casts_due(&self, index: usize) -> usize {
        if self.is_traced(index) {
            return 0;
        }
        let stretch = &self.stretches[index];
        let ahead = (self.ages[index] - stretch.end) / FALLING_STRETCH;
        // More than one only in a long frame.
        (1 + ahead as usize).min(usize::from(MAX_CASTS - stretch.casts))
    }

    /// Trace a colliding particle's next stretch, for one cast. The particle
    /// itself stays where it was, so it can still fly on freely from there.
    pub(super) fn trace_next(&mut self, index: usize, world: &mut impl ParticleWorld) {
        let block = self.blocks.get(self.block_indices[index] as usize);
        let collide = block.collide.expect("a flying particle collides");
        self.stretches[index] = self.stretches[index].next(
            self.motions[index],
            self.shades[index].size,
            collide,
            world,
        );
        self.casts += 1;
    }

    /// Bring a traced particle to its age.
    pub(super) fn place(&mut self, index: usize, world: &impl ParticleWorld) {
        let stretch = self.stretches[index];
        let age = self.ages[index];
        self.flights[index] = Flight::Flying;
        if age >= stretch.end {
            match stretch.then {
                Then::Rest(contact) => {
                    self.land(index, contact, world);
                    self.rest(index, &stretch);
                    return;
                }
                Then::End(contact) => {
                    if let Some(contact) = contact {
                        self.land(index, contact, world);
                    }
                    self.positions[index] = stretch.to;
                    self.ages[index] = self.motions[index].lifetime;
                    return;
                }
                Then::Start(_) | Then::FlyOn => {}
            }
        }
        self.positions[index] = stretch.position_at(age);
        let span = stretch.end - stretch.start;
        if span > 0.0 {
            self.velocities[index] = (stretch.to - stretch.from) / span;
        }
    }

    /// Take a particle's collision away for good. Answers how long it has flown
    /// since it was last placed, which it now flies freely.
    pub(super) fn let_go(&mut self, index: usize, delta: f32) -> f32 {
        let launched = self.flights[index] == Flight::Launched;
        self.flights[index] = Flight::Free;
        if launched { self.ages[index] } else { delta }
    }

    /// Leave a particle where its stretch ended, turned as it was then.
    fn rest(&mut self, index: usize, stretch: &Stretch) {
        self.positions[index] = stretch.to;
        self.velocities[index] = Vec3::ZERO;
        self.rotations[index] += self.motions[index].spin * stretch.end;
        self.motions[index].spin = 0.0;
        self.flights[index] = Flight::Resting;
        let block = self.blocks.get(self.block_indices[index] as usize);
        if block.blend == ParticleBlend::Cutout {
            self.settled.settle(index);
        }
    }
}
