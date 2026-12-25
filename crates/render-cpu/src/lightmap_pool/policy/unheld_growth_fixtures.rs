// A model whose jobs land in later drains, on a mirror that keeps every generation's texels: which item last wrote each one.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Streaming frame bounds)

use std::collections::VecDeque;

use postretro_level_format::lightmap_pool::{PerPool, PoolKind, mask_item};
use postretro_level_loader::{LightmapBlockClass, LightmapTarget};

use super::super::{BlockAddresses, MaskAddresses};
use super::*;

pub(super) const EDGE: u32 = 64;
pub(super) const ALIGN: u32 = 4;
pub(super) const A: [bool; 2] = [true, false];
pub(super) const NONE: [bool; 2] = [false, false];

pub(super) fn mandatory(block: u32) -> LightmapTarget {
    LightmapTarget {
        block,
        class: LightmapBlockClass::Mandatory,
        lead: 0,
    }
}

pub(super) fn band(block: u32, lead: u32) -> LightmapTarget {
    LightmapTarget {
        block,
        class: LightmapBlockClass::Band,
        lead,
    }
}

/// One generation's texels, each naming the item that last wrote it.
struct Generation {
    texels: Vec<Option<u32>>,
}

impl Generation {
    fn new(layers: u32) -> Self {
        Self {
            texels: vec![None; ((layers + 1) * EDGE * EDGE) as usize],
        }
    }

    fn row(place: BlockPlacement, y: u32, width: u32) -> std::ops::Range<usize> {
        assert!(place.x + width <= EDGE && place.y + y < EDGE);
        let at = ((place.layer * EDGE + place.y + y) * EDGE + place.x) as usize;
        at..at + width as usize
    }

    fn read(&self, place: BlockPlacement, width: u32, height: u32) -> Vec<Option<u32>> {
        (0..height)
            .flat_map(|y| self.texels[Self::row(place, y, width)].to_vec())
            .collect()
    }

    fn write(&mut self, place: BlockPlacement, width: u32, texels: &[Option<u32>]) {
        for (y, row) in texels.chunks(width as usize).enumerate() {
            self.texels[Self::row(place, y as u32, width)].copy_from_slice(row);
        }
    }

    fn holds(&self, item: u32, place: BlockPlacement, width: u32, height: u32) -> bool {
        self.read(place, width, height)
            .iter()
            .all(|&texel| texel == Some(item))
    }
}

/// What a drain asked of the stream thread, with the generations it saw.
enum Job {
    Plan {
        plan: Box<DrainPlan>,
        live: PerPool<usize>,
        growing: PerPool<Option<usize>>,
        holds: bool,
    },
    Slice {
        kind: PoolKind,
        slice: GrowthSlice,
        from: usize,
        to: usize,
        holds: bool,
    },
}

/// What a run reached, so a test can show its cases reach the orders it is
/// about.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Reached {
    pub swaps: u32,
    /// Second writes landed, and those that landed after their swap.
    pub second_writes: u32,
    pub second_writes_past_swap: u32,
    /// Slices asked for while an earlier drain's uploads were out.
    pub slices_behind_uploads: u32,
    /// Uploads into a rect another item held in the growing generation.
    pub retenanted: u32,
    pub repack_copies: u32,
    /// Drains a sized growth waited, not permitted.
    pub refused_drains: u32,
}

/// The renderer's drain without its GPU: each drain's jobs go out in order
/// and land, a drain's together, when the caller says.
pub(super) struct Rig {
    pub model: LightmapPoolModel,
    generations: PerPool<Vec<Generation>>,
    live: PerPool<usize>,
    growing: PerPool<Option<usize>>,
    table: Vec<BlockTableEntry>,
    out: VecDeque<Vec<Job>>,
    /// The model as the last plan found it, for an abort.
    before: (
        parked_checks::ModelSnapshot,
        [PerPool<Option<PoolGrowth>>; 2],
    ),
    /// The level was held before the drain planned.
    was_held: bool,
    /// Run a drain's slices ahead of its uploads, the plan's order, rather
    /// than behind them, the renderer's.
    pub slices_first: bool,
    pub reached: Reached,
}

impl Rig {
    pub(super) fn new(
        blocks: &[((u32, u32), [bool; 2])],
        layers: PerPool<u32>,
        hold: GrowthHold,
    ) -> Self {
        let demand = PoolDemand::new(
            ALIGN,
            blocks.iter().map(|&(extent, _)| extent).collect(),
            Some(blocks.iter().map(|&(_, planes)| planes).collect()),
        );
        let mut model = LightmapPoolModel::new(demand, EDGE, layers).unwrap();
        model.plan_off_thread();
        model.spread_growth();
        model.hold_growth(hold);
        model.land_slices_later();
        Self {
            generations: PerPool::from_fn(|kind| vec![Generation::new(model.pool(kind).layers())]),
            live: PerPool::default(),
            growing: PerPool::default(),
            table: std::iter::once(BlockTableEntry::None)
                .chain((0..model.block_count()).map(|block| model.table_entry(block)))
                .collect(),
            out: VecDeque::new(),
            before: Self::state(&model),
            was_held: false,
            slices_first: false,
            reached: Reached::default(),
            model,
        }
    }

    pub(super) fn jobs_out(&self) -> bool {
        !self.out.is_empty()
    }

    /// Land up to `drains` drains' jobs, oldest first, then plan `request`
    /// and send its own out. A held level's request is empty.
    pub(super) fn drain(&mut self, request: DrainRequest<'_>, drains: usize) -> &DrainPlan {
        self.plan(request, drains);
        self.send()
    }

    /// The first half of [`drain`](Self::drain): plan, asking for nothing, so
    /// a test can abort.
    pub(super) fn plan(&mut self, request: DrainRequest<'_>, drains: usize) -> &DrainPlan {
        let was_held = self.model.level_held();
        assert!(
            !was_held || !request.carries_work(),
            "a held level is sent nothing"
        );
        self.was_held = was_held;
        self.land(drains);
        if was_held {
            self.model.hold_through_next_drain();
        }
        self.before = Self::state(&self.model);
        self.model.plan_drain(request);
        self.check_rects();
        self.model.plan()
    }

    /// What an abort restores: every placement, held seat and layer count, and
    /// each pool's growth, sized and begun.
    fn state(
        model: &LightmapPoolModel,
    ) -> (
        parked_checks::ModelSnapshot,
        [PerPool<Option<PoolGrowth>>; 2],
    ) {
        let growing = PerPool::from_fn(|kind| model.growing(kind));
        (model.snapshot(), [model.sized_growths(), growing])
    }

    /// Abort the planned drain: the model is as the plan found it.
    pub(super) fn abort(&mut self) {
        self.model.abort_drain();
        let (now, growths) = Self::state(&self.model);
        assert_eq!(now.placement_difference(&self.before.0), None);
        assert_eq!(growths, self.before.1);
    }

    /// The second half: the plan's jobs go out, and its growth request.
    pub(super) fn send(&mut self) -> &DrainPlan {
        // A held level's moves and slices hold it until they land.
        let held = self.was_held || self.model.level_held();
        let plan = Box::new(self.model.plan().clone());
        let uploads_out = self
            .out
            .iter()
            .flatten()
            .any(|job| matches!(job, Job::Plan { plan, .. } if !plan.uploads.is_empty()));
        let mut slices = Vec::new();
        for kind in PoolKind::ALL {
            let pool = &plan.pools[kind];
            if pool.growth_dropped {
                self.growing[kind] = None;
            }
            if let Some(slice) = pool.growth_slice {
                self.reached.slices_behind_uploads += u32::from(uploads_out);
                assert_eq!(held, !self.model.grows_unheld());
                slices.push(Job::Slice {
                    kind,
                    slice,
                    from: self.live[kind],
                    to: self.growing[kind].expect("a slice copies into a generation"),
                    holds: held,
                });
                if held {
                    self.model.slices_requested();
                }
            }
            if let Some(growth) = pool.growth_request {
                assert!(self.growing[kind].is_none(), "one generation at a time");
                self.growing[kind] = Some(self.generations[kind].len());
                self.generations[kind].push(Generation::new(growth.to_layers));
            }
        }
        let moves = PoolKind::ALL
            .iter()
            .any(|&kind| !plan.pools[kind].copies.is_empty());
        let holds = moves && held;
        if holds {
            self.model.slices_requested();
        }
        let job = Job::Plan {
            plan,
            live: self.live,
            growing: self.growing,
            holds,
        };
        match self.slices_first {
            true => slices.push(job),
            false => slices.insert(0, job),
        }
        self.out.push_back(slices);
        self.model.plan()
    }

    /// Run the chain the last drain asked for, and offer it to the next.
    pub(super) fn run_chain(&mut self) -> bool {
        let Some(request) = self.model.take_plan_request() else {
            return false;
        };
        let chain = request.run().expect("nothing drops the request");
        self.model.offer_plan(chain).expect("the request is out");
        drop(self.model.take_retired_plan_state());
        true
    }

    /// Drain empty batches, each landing one drain's jobs, to the hold's end.
    pub(super) fn drain_hold(&mut self) {
        for _ in 0..64 {
            if !self.model.level_held() {
                return;
            }
            self.run_chain();
            self.drain(DrainRequest::default(), 1);
        }
        panic!("the hold ends");
    }

    pub(super) fn land(&mut self, drains: usize) {
        for _ in 0..drains {
            let Some(jobs) = self.out.pop_front() else {
                return;
            };
            for job in jobs {
                self.land_job(job);
                self.assert_table_samples_its_blocks();
            }
        }
        if self.out.is_empty() {
            for block in 0..self.model.block_count() {
                assert_eq!(
                    self.table[block as usize + 1],
                    self.model.table_entry(block),
                    "block {block}'s entry with every job landed"
                );
            }
        }
    }

    fn land_job(&mut self, job: Job) {
        match job {
            Job::Slice {
                kind,
                slice,
                from,
                to,
                holds,
            } => {
                let layer = (EDGE * EDGE) as usize;
                let copied =
                    slice.first as usize * layer..(slice.first + slice.count) as usize * layer;
                let texels = self.generations[kind][from].texels[copied.clone()].to_vec();
                self.generations[kind][to].texels[copied].copy_from_slice(&texels);
                if slice.swap {
                    assert_eq!(self.growing[kind], Some(to), "the generation asked for");
                    self.live[kind] = to;
                    self.growing[kind] = None;
                    self.model.generation_landed(kind);
                    self.reached.swaps += 1;
                }
                if holds {
                    self.model.slices_landed();
                }
            }
            Job::Plan {
                plan,
                live,
                growing,
                holds,
            } => {
                self.land_plan(&plan, live, growing);
                if holds {
                    self.model.slices_landed();
                }
            }
        }
    }

    fn land_plan(
        &mut self,
        plan: &DrainPlan,
        live: PerPool<usize>,
        growing: PerPool<Option<usize>>,
    ) {
        for kind in PoolKind::ALL {
            for copy in &plan.pools[kind].copies {
                assert_ne!(copy.src.layer, copy.dst.layer);
                let pool = &mut self.generations[kind][live[kind]];
                let texels = pool.read(copy.src, copy.width, copy.height);
                pool.write(copy.dst, copy.width, &texels);
                self.reached.repack_copies += 1;
            }
        }
        for upload in &plan.uploads {
            let mut fill = |kind: PoolKind, item: u32, place, (width, height): (u32, u32)| {
                let texels = vec![Some(item); (width * height) as usize];
                self.generations[kind][live[kind]].write(place, width, &texels);
            };
            fill(
                PoolKind::Lightmap,
                upload.block,
                upload.placement,
                (upload.width, upload.height),
            );
            for (plane, place) in upload.planes.iter().enumerate() {
                if let Some(place) = *place {
                    let item = mask_item(upload.block, plane);
                    fill(PoolKind::Mask, item, place, upload.plane_extents[plane]);
                }
            }
        }
        for kind in PoolKind::ALL {
            for copy in &plan.pools[kind].second_writes {
                let to = growing[kind].expect("a second write names a growing generation");
                let texels =
                    self.generations[kind][live[kind]].read(copy.src, copy.width, copy.height);
                let was = self.generations[kind][to].read(copy.dst, copy.width, copy.height);
                self.reached.retenanted +=
                    u32::from(was.iter().any(|&t| t.is_some() && !texels.contains(&t)));
                self.generations[kind][to].write(copy.dst, copy.width, &texels);
                self.reached.second_writes += 1;
                self.reached.second_writes_past_swap += u32::from(self.live[kind] == to);
            }
        }
        for write in plan.writes() {
            self.table[write.index as usize] = write.entry;
        }
    }

    /// Every resident entry the table holds samples its own block's texels,
    /// and its own planes', in the live generations.
    fn assert_table_samples_its_blocks(&self) {
        for (block, entry) in self.table.iter().enumerate().skip(1) {
            let block = block as u32 - 1;
            let BlockTableEntry::Resident {
                addresses: BlockAddresses { lightmap, masks },
                width,
                height,
                mask_extents,
            } = *entry
            else {
                continue;
            };
            let live = |kind: PoolKind| &self.generations[kind][self.live[kind]];
            assert!(
                live(PoolKind::Lightmap).holds(block, lightmap, width, height),
                "block {block} at {lightmap:?} samples another's lightmap texels"
            );
            let MaskAddresses::Planes(planes) = masks else {
                continue;
            };
            for (plane, place) in planes.iter().enumerate() {
                let (width, height) = mask_extents[plane];
                assert!(
                    place.is_none_or(|place| {
                        live(PoolKind::Mask).holds(mask_item(block, plane), place, width, height)
                    }),
                    "block {block} plane {plane} at {place:?} samples another's mask texels"
                );
            }
        }
    }

    /// No two items own one rect, held room included, and nothing sits past
    /// the live layers before the swap.
    fn check_rects(&self) {
        if self.model.repack_spreading() {
            // The finished allocators stand ahead of the placements.
            return;
        }
        for kind in PoolKind::ALL {
            let pool = &self.model.pools[kind];
            let owned: Vec<(u32, Slot)> = pool
                .items()
                .iter()
                .filter_map(|&item| Some((item, pool.slot(item).or(pool.room.slot(item))?)))
                .collect();
            let held = !self.model.grows_unheld();
            for (at, &(a, sa)) in owned.iter().enumerate() {
                let within = sa.layer < self.model.live_layers(kind);
                assert!(
                    within || held,
                    "{kind:?} item {a} at {sa:?} before the swap"
                );
                for &(b, sb) in &owned[at + 1..] {
                    let apart = sa.layer != sb.layer
                        || sa.x + sa.width <= sb.x
                        || sb.x + sb.width <= sa.x
                        || sa.y + sa.height <= sb.y
                        || sb.y + sb.height <= sa.y;
                    assert!(apart, "{kind:?} items {a} and {b}: {sa:?} {sb:?}");
                }
            }
        }
    }
}
