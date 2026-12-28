//! The level's placements on their way to becoming entities: the slot each one
//! takes, and which one its stage spawns next.
//! See: context/lib/boot_sequence.md §3

use std::collections::HashSet;

use postretro_entities::{EntityId, EntityRegistry, ReservedSlot};
use postretro_foundation::NavAgentParams;
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;
use postretro_sim::blocked_placement::{stands_inside_volume, warn_inside_volume};

use super::lifecycle_commit_units::StageProgress;
use crate::collision::NpcVolumes;
use crate::scripting::builtins::data_archetype::{ArchetypeSweep, placed_archetype};
use crate::scripting::builtins::{
    ClassnameDispatch, client_suppresses_placement, dispatch_placement,
};
use crate::scripting::map_entity::MapEntity;

/// When a placement's turn comes among its stage's: the lowest rank first, map
/// order within one.
pub(super) type PlacementRank = Box<dyn Fn(&MapEntity) -> f32>;

/// The stage that makes a placement's entity. It makes exactly one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpawnStage {
    BuiltIn,
    Archetype,
}

struct Placement {
    entity: MapEntity,
    /// `None` for a placement that makes no entity.
    stage: Option<SpawnStage>,
    /// Its stage has not come to it yet.
    pending: bool,
    /// The slot its entity takes; `None` when the registry had no room for it.
    slot: Option<ReservedSlot>,
    /// A connected client leaves it to the host's snapshots.
    suppressed: bool,
    /// Its entity, when that stands in a volume it cannot leave.
    stuck: Option<EntityId>,
}

impl Placement {
    fn awaits(&self, stage: SpawnStage) -> bool {
        self.pending && self.stage == Some(stage)
    }
}

/// Every placement but the player starts and the region companions, in map
/// order.
#[derive(Default)]
pub(super) struct LevelPlacements {
    placements: Vec<Placement>,
    /// Map order when `None`. Set before the slots are reserved.
    pub(super) rank: Option<PlacementRank>,
    /// Indices of `placements`, in the order the stages visit them.
    order: Vec<usize>,
    /// The entry of `order` the running stage visits next.
    next: usize,
    /// Classnames the built-in handlers claimed.
    built_in: HashSet<String>,
    /// The running archetype sweep.
    sweep: Option<ArchetypeSweep>,
}

impl LevelPlacements {
    /// Take the level's placements and reserve each its slot, before any of
    /// them spawns. Slots follow the order whole stages spawn in, the built-in
    /// placements' then the archetypes', each in map order: queries, groups and
    /// `npcs` list entities by slot, so no visiting order shows to a script.
    pub(super) fn lay_out(
        &mut self,
        entities: Vec<MapEntity>,
        dispatch: &ClassnameDispatch,
        descriptors: &[EntityTypeDescriptor],
        suppress_host_replicated: bool,
        registry: &mut EntityRegistry,
    ) {
        self.placements = entities
            .into_iter()
            .map(|entity| {
                let suppressed =
                    suppress_host_replicated && client_suppresses_placement(&entity, descriptors);
                let stage = if dispatch.lookup(&entity.classname).is_some() {
                    Some(SpawnStage::BuiltIn)
                } else if !suppressed && placed_archetype(descriptors, &entity).is_some() {
                    Some(SpawnStage::Archetype)
                } else {
                    None
                };
                Placement {
                    entity,
                    stage,
                    pending: true,
                    slot: None,
                    suppressed,
                    stuck: None,
                }
            })
            .collect();
        for stage in [SpawnStage::BuiltIn, SpawnStage::Archetype] {
            for placement in &mut self.placements {
                if placement.awaits(stage) {
                    placement.slot = registry.reserve_slot();
                }
            }
        }
        self.order = (0..self.placements.len()).collect();
        if let Some(rank) = &self.rank {
            let ranks: Vec<f32> = self
                .placements
                .iter()
                .map(|placement| rank(&placement.entity))
                .collect();
            self.order.sort_by(|&a, &b| ranks[a].total_cmp(&ranks[b]));
        }
    }

    /// Spawn the next placement a built-in handler claims.
    pub(super) fn dispatch_next(
        &mut self,
        dispatch: &ClassnameDispatch,
        registry: &mut EntityRegistry,
    ) -> StageProgress {
        let mut built_in = std::mem::take(&mut self.built_in);
        let progress = self.visit_next(SpawnStage::BuiltIn, |placement| {
            let entity = &placement.entity;
            let handler = dispatch.lookup(&entity.classname);
            // An archetype's placement keeps its slot for the sweep.
            let slot = handler.and_then(|_| placement.slot.take());
            if dispatch_placement(entity, handler, slot, registry) {
                built_in.insert(entity.classname.clone());
            }
        });
        self.built_in = built_in;
        if progress == StageProgress::Done && !self.placements.is_empty() {
            log::info!(
                "[Loader] dispatched {total} map entities; {built_in} classname(s) handled by built-in handlers",
                built_in = self.built_in.len(),
                total = self.placements.len(),
            );
        }
        progress
    }

    /// Spawn the next placement a descriptor archetype claims.
    pub(super) fn sweep_next(
        &mut self,
        descriptors: &[EntityTypeDescriptor],
        agent_params: Option<NavAgentParams>,
        volumes: &NpcVolumes,
        registry: &mut EntityRegistry,
    ) -> StageProgress {
        let mut sweep = self.sweep.take().unwrap_or_else(|| {
            self.log_suppressed();
            ArchetypeSweep::new(descriptors)
        });
        let progress = self.visit_next(SpawnStage::Archetype, |placement| {
            // A connected client must not spawn local copies of
            // host-authoritative map entities, nor say anything of them.
            if placement.suppressed {
                return;
            }
            let entity = &placement.entity;
            let built_in = placement.stage == Some(SpawnStage::BuiltIn);
            let Some(descriptor) = placed_archetype(descriptors, entity).filter(|_| !built_in)
            else {
                sweep.pass_over(entity, descriptors, built_in);
                return;
            };
            let slot = placement.slot.take();
            let spawned = sweep.spawn(entity, descriptor, slot, registry, agent_params);
            placement.stuck = spawned.filter(|id| stands_inside_volume(volumes, registry, *id));
        });
        if progress == StageProgress::More {
            self.sweep = Some(sweep);
            return progress;
        }
        let spawned = sweep.into_spawned();
        if !spawned.is_empty() {
            log::info!(
                "[Loader] dispatched {} map entities through descriptor archetypes",
                spawned.len(),
            );
        }
        for enemy in self
            .placements
            .iter()
            .filter_map(|placement| placement.stuck)
        {
            warn_inside_volume(registry, enemy);
        }
        progress
    }

    /// Visit, in order, up to and including the next placement that awaits
    /// `stage`: one unit. The last of them takes the rest of the order too, so a
    /// stage over N placements to spawn takes N calls, and one over none takes
    /// one. A placement `stage` spawned before is not visited again.
    fn visit_next(
        &mut self,
        stage: SpawnStage,
        mut visit: impl FnMut(&mut Placement),
    ) -> StageProgress {
        while let Some(&index) = self.order.get(self.next) {
            self.next += 1;
            let placement = &mut self.placements[index];
            if placement.stage != Some(stage) {
                visit(placement);
                continue;
            }
            if !std::mem::take(&mut placement.pending) {
                continue;
            }
            visit(placement);
            let rest = &self.order[self.next..];
            if rest
                .iter()
                .any(|&later| self.placements[later].awaits(stage))
            {
                return StageProgress::More;
            }
        }
        self.next = 0;
        StageProgress::Done
    }

    fn log_suppressed(&self) {
        let dropped = self
            .placements
            .iter()
            .filter(|placement| placement.suppressed)
            .count();
        if dropped > 0 {
            log::info!(
                "[Loader] connected client: suppressing {dropped} host-replicated map \
                 placement(s); they arrive via host snapshots"
            );
        }
    }
}
