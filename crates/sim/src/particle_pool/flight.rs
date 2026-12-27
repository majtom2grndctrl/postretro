// How a colliding particle flies: straight stretches, each traced against the
// world before the particle flies it.
// See: context/lib/entity_model.md §8.

//! The path is worked out in fixed steps from the throw, whatever the frame
//! rate, and cut into stretches straight enough that a chord stands for each.
//! The chord is what is traced and what is drawn, so a particle is never drawn
//! past a wall its trace met.

use glam::Vec3;
use postretro_foundation::{ParticleBlend, ParticleCollide};
use postretro_physics::collision::particle_queries::ParticleHit;

use super::ParticlePool;
use super::birth::Motion;

/// The step the path is worked out in.
const PATH_STEP: f32 = 1.0 / 60.0;
/// How far, in metres, a chord may leave the path it stands for: one sprite
/// pixel at the default 32 to the metre.
const MAX_BEND: f32 = 1.0 / 32.0;
/// The longest stretch, as a share of the particle's life.
const MAX_STRETCH_SHARE: f32 = 0.25;
/// Casts one particle may make. The last covers the rest of its life in one
/// chord, so no part of a path goes untraced.
pub(super) const MAX_CASTS: u8 = 12;
/// The farthest off a surface a piece stops. Small ones stop half their size
/// off it, so their art is not sunk in the wall.
const MAX_STANDOFF: f32 = 0.1;
/// The least a stop counts as facing its surface. A path that grazes one would
/// otherwise back off its whole length.
const MIN_FACING: f32 = 0.25;

/// What the pool asks of the world while particles move.
pub trait ParticleWorld {
    /// Fill each position's gravity and push.
    fn accelerations(&mut self, positions: &[Vec3], accelerations: &mut [(f32, Vec3)]);

    /// The first surface between two points, both included.
    fn cast(&mut self, from: Vec3, to: Vec3) -> Option<ParticleHit>;
}

/// How a particle moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flight {
    /// Free, and not stepped yet: its first step covers its whole age.
    New,
    /// By each frame's own step, through anything.
    Free,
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
}

/// What a particle does at the end of its stretch.
#[derive(Debug, Clone, Copy)]
enum Then {
    FlyOn,
    Rest,
    End,
}

impl Stretch {
    /// A particle at its birth, with nothing traced yet.
    pub(super) fn launched(position: Vec3, velocity: Vec3) -> Self {
        Self {
            from: position,
            to: position,
            start: 0.0,
            end: 0.0,
            exit_velocity: velocity,
            casts: 0,
            then: Then::FlyOn,
        }
    }

    fn position_at(&self, age: f32) -> Vec3 {
        let span = self.end - self.start;
        if span <= 0.0 {
            return self.to;
        }
        self.from
            .lerp(self.to, ((age - self.start) / span).clamp(0.0, 1.0))
    }

    /// Where the path goes from the end of this one, traced for a particle
    /// `size` metres across.
    fn next(
        &self,
        motion: Motion,
        size: Option<f32>,
        collide: ParticleCollide,
        world: &mut impl ParticleWorld,
    ) -> Self {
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
        while end < limit {
            let step = PATH_STEP.min(limit - end);
            // Sampled mid-step, so a volume's edge is met neither early nor late.
            let sampled = to + velocity * (step * 0.5);
            let mut acceleration = [(0.0, Vec3::ZERO)];
            world.accelerations(&[sampled], &mut acceleration);
            let [(gravity, push)] = acceleration;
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
        };
        if let Some(hit) = world.cast(from, to) {
            stretch.stop_at(hit, size, collide);
        }
        stretch
    }

    fn stop_at(&mut self, hit: ParticleHit, size: Option<f32>, collide: ParticleCollide) {
        let path = self.to - self.from;
        let length = path.length();
        let direction = path / length;
        let standoff = size.map_or(MAX_STANDOFF, |size| (size * 0.5).min(MAX_STANDOFF));
        let facing = (-direction.dot(hit.normal)).max(MIN_FACING);
        let travel = (hit.distance - standoff / facing).max(0.0);
        self.to = self.from + direction * travel;
        self.end = self.start + (self.end - self.start) * (travel / length);
        self.exit_velocity = Vec3::ZERO;
        self.then = match collide {
            _ if !hit.holds => Then::End,
            ParticleCollide::Die => Then::End,
            // A bounce rests until its own path is traced.
            ParticleCollide::Stick | ParticleCollide::Bounce(_) => Then::Rest,
        };
    }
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
    /// Bring a flying particle to its age, tracing each stretch it reaches.
    pub(super) fn fly(&mut self, index: usize, world: &mut impl ParticleWorld) {
        let motion = self.motions[index];
        let age = self.ages[index];
        loop {
            let stretch = self.stretches[index];
            // One whose life is over is about to go: nothing left to trace.
            if age < stretch.end || age >= motion.lifetime {
                self.positions[index] = stretch.position_at(age);
                let span = stretch.end - stretch.start;
                if span > 0.0 {
                    self.velocities[index] = (stretch.to - stretch.from) / span;
                }
                return;
            }
            match stretch.then {
                Then::FlyOn => {
                    let block = self.blocks.get(self.block_indices[index] as usize);
                    let collide = block.collide.expect("a flying particle collides");
                    let size = self.shades[index].size;
                    self.stretches[index] = stretch.next(motion, size, collide, world);
                }
                Then::Rest => {
                    self.rest(index, &stretch);
                    return;
                }
                Then::End => {
                    self.positions[index] = stretch.to;
                    self.ages[index] = motion.lifetime;
                    return;
                }
            }
        }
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
