//! The level's placements on their way to becoming entities: the slot each one
//! takes, and which one its stage spawns next.
//! See: context/lib/boot_sequence.md §3

use std::collections::HashSet;

use postretro_entities::{EntityId, EntityRegistry, ReservedSlot};
use postretro_foundation::NavAgentParams;
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;
use postretro_sim::blocked_placement::{stands_inside_volume, warn_inside_volume};
use postretro_sim::sim::is_mesh_entity_to_bind;
use postretro_visibility::VisibleCells;

use super::lifecycle_commit_stages::StageShare;
use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_script_view::ScriptView;
use crate::collision::NpcVolumes;
use crate::level_load::ArrivalCells;
use crate::scripting::builtins::data_archetype::{ArchetypeSweep, placed_archetype};
use crate::scripting::builtins::{
    ClassnameDispatch, client_suppresses_placement, dispatch_placement,
};
use crate::scripting::map_entity::MapEntity;

/// When a placement's turn comes among its stage's: the lowest rank first, map
/// order within one.
#[cfg(test)]
pub(super) type PlacementRank = Box<dyn Fn(&MapEntity) -> f32>;

/// The order the stages visit placements in.
#[derive(Default)]
enum VisitOrder {
    #[default]
    Map,
    /// A swap's: the order its load found, nearest the seam first. The swap
    /// frame's stages take only the placements in its cells.
    Arrival(ArrivalCells),
    #[cfg(test)]
    By(PlacementRank),
}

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
    /// The cell it stands in, if any; known only on a swap.
    cell: Option<u32>,
    /// It stands in a cell the swap frame places.
    first: bool,
    /// A frame drew its cell before it could be drawn there.
    late: bool,
    /// The slot its entity takes; `None` when the registry had no room for it.
    slot: Option<ReservedSlot>,
    /// A connected client leaves it to the host's snapshots.
    suppressed: bool,
    /// Its entity, when that stands in a volume it cannot leave.
    stuck: Option<EntityId>,
    /// Its entity, hidden until its clips and attachments are bound: an item
    /// point's item, for one.
    unbound: Option<EntityId>,
    /// The entity a built-in handler made of it.
    built: Option<EntityId>,
}

impl Placement {
    fn awaits(&self, stage: SpawnStage) -> bool {
        self.pending && self.stage == Some(stage)
    }

    /// `stage` still spawns it in this `share` of its work.
    fn is_due(&self, stage: SpawnStage, share: StageShare) -> bool {
        self.awaits(stage) && (self.first || share != StageShare::SwapFrame)
    }

    /// Its entity is still to come.
    fn is_missing(&self) -> bool {
        self.pending && self.stage.is_some()
    }
}

/// Every placement but the player starts and the region companions, in map
/// order.
#[derive(Default)]
pub(super) struct LevelPlacements {
    placements: Vec<Placement>,
    /// Set before the slots are reserved.
    visiting: VisitOrder,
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
    pub(super) fn arrive_in(&mut self, cells: ArrivalCells) {
        self.visiting = VisitOrder::Arrival(cells);
    }

    #[cfg(test)]
    pub(super) fn visit_by(&mut self, rank: PlacementRank) {
        self.visiting = VisitOrder::By(rank);
    }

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
                    cell: None,
                    first: false,
                    late: false,
                    slot: None,
                    suppressed,
                    stuck: None,
                    unbound: None,
                    built: None,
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
        self.order = match &self.visiting {
            VisitOrder::Map => (0..self.placements.len()).collect(),
            VisitOrder::Arrival(cells) => {
                let nearest_first = cells.nearest_first();
                let mut by_ordinal = vec![None; nearest_first.len()];
                for (index, placement) in self.placements.iter_mut().enumerate() {
                    let ordinal = placement.entity.map_ordinal;
                    let ordinal = ordinal.expect("a level's placement has its map ordinal");
                    placement.cell = cells.cell_of(ordinal);
                    placement.first = cells.hold(placement.cell);
                    by_ordinal[ordinal as usize] = Some(index);
                }
                nearest_first
                    .iter()
                    .filter_map(|&ordinal| by_ordinal[ordinal as usize])
                    .collect()
            }
            #[cfg(test)]
            VisitOrder::By(rank) => {
                let ranks: Vec<f32> = self
                    .placements
                    .iter()
                    .map(|placement| rank(&placement.entity))
                    .collect();
                let mut order: Vec<usize> = (0..ranks.len()).collect();
                order.sort_by(|&a, &b| ranks[a].total_cmp(&ranks[b]));
                order
            }
        };
    }

    /// Spawn nothing for the archetypes' placements that `gone` answers for.
    pub(super) fn leave_out(&mut self, mut gone: impl FnMut(&MapEntity) -> bool) {
        for placement in &mut self.placements {
            if placement.awaits(SpawnStage::Archetype) && gone(&placement.entity) {
                placement.pending = false;
            }
        }
    }

    /// A frame drew `cells`: how many placements it was the first to draw the
    /// cell of and not the entity, which had not spawned or was not bound yet.
    /// One in no cell is drawn by none.
    pub(super) fn count_late(&mut self, cells: &VisibleCells) -> usize {
        let drawn = |cell: u32| match cells {
            VisibleCells::Culled(cells) => cells.binary_search(&cell).is_ok(),
            VisibleCells::DrawAll => true,
        };
        let mut late = 0;
        for placement in &mut self.placements {
            let undrawn = placement.is_missing() || placement.unbound.is_some();
            if undrawn && !placement.late && placement.cell.is_some_and(drawn) {
                placement.late = true;
                late += 1;
            }
        }
        late
    }

    /// `cell` still lacks an entity the level places there.
    pub(super) fn lacks_one_in(&self, cell: u32) -> bool {
        self.placements
            .iter()
            .any(|placement| placement.is_missing() && placement.cell == Some(cell))
    }

    /// `share` of a swap's item points, or all of them, fills `point`.
    pub(super) fn fills(&self, point: EntityId, share: StageShare) -> bool {
        let first = || {
            let mut placements = self.placements.iter();
            placements.any(|placement| placement.first && placement.built == Some(point))
        };
        match share {
            StageShare::Whole => true,
            StageShare::SwapFrame => first(),
            StageShare::Rest => !first(),
        }
    }

    /// `item` stands on `point` now. On a swap it is hidden until bound, as a
    /// placed archetype is.
    pub(super) fn note_item(
        &mut self,
        point: EntityId,
        item: EntityId,
        registry: &mut EntityRegistry,
    ) {
        if !matches!(self.visiting, VisitOrder::Arrival(_))
            || !is_mesh_entity_to_bind(registry, item)
        {
            return;
        }
        let mut placements = self.placements.iter_mut();
        if let Some(placement) = placements.find(|one| one.built == Some(point)) {
            let _ = registry.set_drawn(item, false);
            placement.unbound = Some(item);
        }
    }

    /// The clips and attachments of `entity` are bound: show it, if it was hidden
    /// for them.
    pub(super) fn show_bound(&mut self, entity: EntityId, registry: &mut EntityRegistry) {
        let mut placements = self.placements.iter_mut();
        if let Some(placement) = placements.find(|one| one.unbound == Some(entity)) {
            placement.unbound = None;
            let _ = registry.set_drawn(entity, true);
        }
    }

    /// Spawn the next placement a built-in handler claims, and admit it to the
    /// level's `script` view as it spawned.
    pub(super) fn dispatch_next(
        &mut self,
        dispatch: &ClassnameDispatch,
        share: StageShare,
        mut script: Option<&mut ScriptView>,
        registry: &mut EntityRegistry,
    ) -> StageProgress {
        let mut built_in = std::mem::take(&mut self.built_in);
        let progress = self.visit_next(SpawnStage::BuiltIn, share, |placement| {
            let entity = &placement.entity;
            let handler = dispatch.lookup(&entity.classname);
            // An archetype's placement keeps its slot for the sweep.
            let slot = handler.and_then(|_| placement.slot.take());
            let spawning = slot.as_ref().map(ReservedSlot::entity);
            if dispatch_placement(entity, handler, slot, registry) {
                built_in.insert(entity.classname.clone());
            }
            placement.built = spawning;
            if let (Some(script), Some(spawned)) = (script.as_deref_mut(), spawning) {
                script.admit(registry, spawned);
            }
        });
        self.built_in = built_in;
        let finished = progress == StageProgress::Done && share != StageShare::SwapFrame;
        if finished && !self.placements.is_empty() {
            log::info!(
                "[Loader] dispatched {total} map entities; {built_in} classname(s) handled by built-in handlers",
                built_in = self.built_in.len(),
                total = self.placements.len(),
            );
        }
        progress
    }

    /// Spawn the next placement a descriptor archetype claims. `placed` meets its
    /// entity as it spawned.
    ///
    /// On a swap, frames draw the level before its models are bound. A mesh with
    /// clips or attachments would stand in its bind pose with empty hands, so its
    /// entity is hidden until [`Self::show_bound`].
    pub(super) fn sweep_next(
        &mut self,
        share: StageShare,
        descriptors: &[EntityTypeDescriptor],
        agent_params: Option<NavAgentParams>,
        volumes: &NpcVolumes,
        registry: &mut EntityRegistry,
        mut placed: impl FnMut(&EntityRegistry, &MapEntity, EntityId),
    ) -> StageProgress {
        let mut sweep = self.sweep.take().unwrap_or_else(|| {
            self.log_suppressed();
            ArchetypeSweep::new(descriptors)
        });
        let drawn_first = matches!(self.visiting, VisitOrder::Arrival(_));
        let progress = self.visit_next(SpawnStage::Archetype, share, |placement| {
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
            if let Some(spawned) = spawned {
                placed(registry, entity, spawned);
                if drawn_first && is_mesh_entity_to_bind(registry, spawned) {
                    let _ = registry.set_drawn(spawned, false);
                    placement.unbound = Some(spawned);
                }
            }
            placement.stuck = spawned.filter(|id| stands_inside_volume(volumes, registry, *id));
        });
        // One sweep covers both shares, and says what it did at the end of the
        // last.
        if progress == StageProgress::More || share == StageShare::SwapFrame {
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
    ///
    /// The swap frame's share visits its own placements only. The placements the
    /// stage spawns nothing for, and what is said of them, wait for the rest.
    fn visit_next(
        &mut self,
        stage: SpawnStage,
        share: StageShare,
        mut visit: impl FnMut(&mut Placement),
    ) -> StageProgress {
        while let Some(&index) = self.order.get(self.next) {
            self.next += 1;
            let placement = &mut self.placements[index];
            if placement.stage != Some(stage) {
                if share != StageShare::SwapFrame {
                    visit(placement);
                }
                continue;
            }
            if !placement.is_due(stage, share) {
                continue;
            }
            placement.pending = false;
            visit(placement);
            let rest = &self.order[self.next..];
            if rest
                .iter()
                .any(|&later| self.placements[later].is_due(stage, share))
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
