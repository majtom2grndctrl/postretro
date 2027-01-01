//! What a ready bundle's entry resolves from before its commit: the level data
//! the install otherwise reads off its entities, with the load it belongs to.
//! See: context/lib/boot_sequence.md §1 (Presented pose)

use postretro_foundation::NavAgentParams;
use postretro_level_loader::LevelWorld;
use postretro_sim::seam_stage::SeamStage;

use super::{CheckedLevelBundle, LevelCollision};
use crate::runtime_movers::SpawnStateMovers;
use crate::scripting::map_entity::MapEntity;
use crate::startup::InFlightLevelLoad;

/// A level's spawns, seams and baked agent, as its install will read them.
#[derive(Debug)]
pub(crate) struct EntryPoints {
    /// Every `player_spawn`, in map order: the active set is chosen from it
    /// when a pose resolves, since a checkpoint may still change.
    pub(crate) spawn_points: Vec<MapEntity>,
    /// The seams by name and landmark, bound to no entity.
    pub(crate) seams: SeamStage,
    /// The navmesh's agent, which floors where a pawn stands; `None` without
    /// a navmesh.
    pub(crate) agent_params: Option<NavAgentParams>,
    /// Per portal, whether a door holds it shut from the level's start: what a
    /// player who arrives through a seam cannot see past.
    pub(crate) blocked_at_spawn: Vec<bool>,
}

impl EntryPoints {
    /// `movers` are the level's own at their spawn state.
    pub(crate) fn of_level(world: &LevelWorld, movers: &SpawnStateMovers) -> Self {
        Self {
            spawn_points: crate::startup::lifecycle::level_spawn_points(world),
            seams: SeamStage::install(&world.seams, false),
            agent_params: world.navmesh.as_ref().map(crate::nav::section_agent_params),
            blocked_at_spawn: movers.portals_held_shut(world.portals.len()),
        }
    }
}

/// A ready bundle's level data and its load, as a pose or a view reads them.
#[derive(Clone, Copy)]
pub(crate) struct BundleLevel<'a> {
    pub(crate) world: &'a LevelWorld,
    pub(crate) collision: &'a LevelCollision,
    pub(crate) entry: &'a EntryPoints,
    pub(crate) load: &'a InFlightLevelLoad,
}

impl CheckedLevelBundle {
    /// The bundle's level under `load`. Walking its held view keeps state in
    /// [`Self::view`], which a caller holding the bundle inside the App takes
    /// out for the walk and puts back.
    pub(crate) fn level<'a>(&'a self, load: &'a InFlightLevelLoad) -> BundleLevel<'a> {
        BundleLevel {
            world: &self.world,
            collision: &self.collision,
            entry: &self.entry,
            load,
        }
    }
}
