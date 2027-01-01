//! A level's collision as prep builds it: the static world, a collider per
//! kinematic mover, those movers at their spawn state, and the digest of it all
//! peers hold against one another.
//! See: context/lib/boot_sequence.md §3 (Level Install Order)

use postretro_level_loader::LevelWorld;

use crate::collision::moving::{CombinedCollisionWorld, MoverCollider};
use crate::collision::{CollisionMeshError, CollisionWorld, MovingBody};
use crate::runtime_movers::{SpawnStateMovers, build_loaded_mover_colliders, level_content_digest};

/// What the install puts in place of the released level's collision, plus the
/// mover poses a level no mover of which has spawned is tested against.
#[derive(Debug)]
pub(crate) struct LevelCollision {
    pub(crate) static_world: CollisionWorld,
    pub(crate) movers: Vec<MoverCollider>,
    pub(crate) spawn_state: SpawnStateMovers,
    /// What a peer's level must match to play with this one. It reads every
    /// triangle, so it is made with the rest and not when the level is named.
    pub(crate) content_digest: [u8; 32],
}

impl LevelCollision {
    pub(crate) fn from_level(world: &LevelWorld) -> Result<Self, CollisionMeshError> {
        Ok(Self {
            static_world: CollisionWorld::from_level(world)?,
            movers: build_loaded_mover_colliders(world),
            spawn_state: SpawnStateMovers::of_level(world),
            content_digest: level_content_digest(&world.kinematic_geometry, world),
        })
    }

    /// The static world with every mover where it spawns, for a player arriving.
    pub(crate) fn at_spawn_state(&self) -> CombinedCollisionWorld<'_> {
        CombinedCollisionWorld::new(
            &self.static_world,
            &self.movers,
            &self.spawn_state,
            MovingBody::Player,
        )
    }
}
