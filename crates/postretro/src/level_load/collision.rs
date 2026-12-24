//! A level's collision as prep builds it: the static world, a collider per
//! kinematic mover, and those movers at their spawn state.
//! See: context/lib/boot_sequence.md §3 (Level Install Order)

use postretro_level_loader::LevelWorld;

use crate::collision::moving::{CombinedCollisionWorld, MoverCollider};
use crate::collision::{CollisionMeshError, CollisionWorld, MovingBody};
use crate::runtime_movers::{SpawnStateMovers, build_loaded_mover_colliders};

/// What the install puts in place of the released level's collision, plus the
/// mover poses a level no mover of which has spawned is tested against.
#[derive(Debug)]
pub(crate) struct LevelCollision {
    pub(crate) static_world: CollisionWorld,
    pub(crate) movers: Vec<MoverCollider>,
    pub(crate) spawn_state: SpawnStateMovers,
}

impl LevelCollision {
    pub(crate) fn from_level(world: &LevelWorld) -> Result<Self, CollisionMeshError> {
        Ok(Self {
            static_world: CollisionWorld::from_level(world)?,
            movers: build_loaded_mover_colliders(world),
            spawn_state: SpawnStateMovers::of_level(world),
        })
    }

    /// The static world with every mover where it spawns, as a player's body
    /// meets it.
    pub(crate) fn at_spawn_state(&self) -> CombinedCollisionWorld<'_> {
        CombinedCollisionWorld::new(
            &self.static_world,
            &self.movers,
            &self.spawn_state,
            MovingBody::Player,
        )
    }
}
