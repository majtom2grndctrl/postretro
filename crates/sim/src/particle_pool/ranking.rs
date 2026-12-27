// Who keeps collision in a frame that asks for more casts than it may make.
// See: context/lib/entity_model.md §8 · context/lib/player_options.md §4

use std::cmp::Ordering;

use glam::{Mat4, Vec3};
use postretro_foundation::ParticleBlend;

use super::{ParticlePool, ParticleWorld};

/// The casts one step may make for collision, and whose view says which
/// particles matter most when they run out.
#[derive(Clone, Copy, Debug)]
pub struct CollisionBudget {
    pub casts: usize,
    /// `None` where nobody looks: blend and age alone then decide.
    pub viewpoint: Option<Viewpoint>,
}

impl CollisionBudget {
    pub const UNLIMITED: Self = Self {
        casts: usize::MAX,
        viewpoint: None,
    };
}

/// Where a view looks from, and what it takes in.
#[derive(Clone, Copy, Debug)]
pub struct Viewpoint {
    pub position: Vec3,
    /// World to clip space.
    pub view_projection: Mat4,
}

impl Viewpoint {
    /// Whether `point` lies between the view's sides, however far away and
    /// whatever stands before it.
    fn takes_in(&self, point: Vec3) -> bool {
        let clip = self.view_projection * point.extend(1.0);
        clip.w > 0.0 && clip.x.abs() <= clip.w && clip.y.abs() <= clip.w
    }
}

/// A particle whose path is not traced to its age yet, and how it ranks. The
/// rank is filled in only for a frame that cannot serve everyone.
#[derive(Clone, Copy)]
pub(super) struct Asking {
    pub(super) index: usize,
    unseen: bool,
    additive: bool,
    /// Metres squared.
    distance: f32,
    /// The order of birth, since a place in the columns repeats in no other run.
    number: u64,
}

impl Asking {
    pub(super) fn of(index: usize) -> Self {
        Self {
            index,
            unseen: false,
            additive: false,
            distance: 0.0,
            number: 0,
        }
    }

    /// From the most noticeable to the least. No two compare equal.
    fn cmp(&self, other: &Self) -> Ordering {
        self.unseen
            .cmp(&other.unseen)
            .then(self.additive.cmp(&other.additive))
            .then(self.distance.total_cmp(&other.distance))
            .then(self.number.cmp(&other.number))
    }
}

impl ParticlePool {
    /// Trace everyone's path to their age. Answers how many from the front of
    /// `asking` got there; the rest are the least noticeable of all who asked,
    /// and must give up colliding.
    pub(super) fn trace(
        &mut self,
        asking: &mut [Asking],
        budget: &CollisionBudget,
        world: &mut impl ParticleWorld,
    ) -> usize {
        let mut left = budget.casts;
        let expected: usize = asking.iter().map(|asked| self.casts_due(asked.index)).sum();
        // Most frames end here, unranked. One that expects to run short ranks
        // first, so that no cast goes to a path nobody will fly.
        if expected <= left && self.trace_all(asking, &mut left, world) {
            return asking.len();
        }
        self.rank(asking, budget.viewpoint.as_ref());
        // Down the ranks, each to the end of its need. Whoever ranks below the
        // first to go short loses too, traced already or not: otherwise the less
        // noticeable would keep what the more noticeable lost.
        for (place, asked) in asking.iter().enumerate() {
            while !self.is_traced(asked.index) {
                if left == 0 {
                    return place;
                }
                self.trace_next(asked.index, world);
                left -= 1;
            }
        }
        asking.len()
    }

    /// Give everyone one cast, and then one more to each it was not enough for,
    /// while a round can be served whole. Answers whether all were traced.
    fn trace_all(
        &mut self,
        asking: &[Asking],
        left: &mut usize,
        world: &mut impl ParticleWorld,
    ) -> bool {
        loop {
            let untraced = |asked: &&Asking| !self.is_traced(asked.index);
            let wanted = asking.iter().filter(untraced).count();
            if wanted == 0 || wanted > *left {
                return wanted == 0;
            }
            for asked in asking {
                if !self.is_traced(asked.index) {
                    self.trace_next(asked.index, world);
                }
            }
            *left -= wanted;
        }
    }

    /// Order `asking` from the most noticeable to the least.
    fn rank(&self, asking: &mut [Asking], viewpoint: Option<&Viewpoint>) {
        for asked in asking.iter_mut() {
            let position = self.positions[asked.index];
            let block = self.blocks.get(self.block_indices[asked.index] as usize);
            asked.additive = block.blend == ParticleBlend::Additive;
            asked.number = self.stretches[asked.index].number;
            if let Some(viewpoint) = viewpoint {
                asked.unseen = !viewpoint.takes_in(position);
                asked.distance = position.distance_squared(viewpoint.position);
            }
        }
        asking.sort_unstable_by(Asking::cmp);
    }

    /// Casts the latest step made.
    pub fn casts(&self) -> usize {
        self.casts
    }
}
