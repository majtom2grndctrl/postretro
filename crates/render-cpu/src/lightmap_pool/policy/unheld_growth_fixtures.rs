// A model whose jobs land in later drains, on a mirror that keeps every generation's texels: which item last wrote each one.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Streaming frame bounds)

use std::collections::VecDeque;

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_loader::{LightmapBlockClass, LightmapTarget};

pub(super) use super::unheld_growth_reached::Reached;
use super::*;

mod checks;
mod landing;

pub(super) const EDGE: u32 = 64;
pub(super) const ALIGN: u32 = 4;
pub(super) const A: [bool; 2] = [true, false];
pub(super) const NONE: [bool; 2] = [false, false];
pub(super) const FULL: (u32, u32) = (EDGE, EDGE);

pub(super) fn request<'a>(
    set: &'a [LightmapTarget],
    remove: &'a [u32],
    ready: &'a [u32],
) -> DrainRequest<'a> {
    DrainRequest {
        target_set: set,
        target_remove: remove,
        ready,
        ..DrainRequest::default()
    }
}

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

    fn layers(&self) -> u32 {
        self.texels.len() as u32 / (EDGE * EDGE) - 1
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
        /// The block table live when the drain planned, and the second one.
        table: usize,
        next_table: Option<usize>,
        holds: bool,
    },
    Shrink {
        kind: PoolKind,
        slice: ShrinkSlice,
        from: usize,
        to: usize,
        next_table: usize,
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

type RigState = (
    parked_checks::ModelSnapshot,
    parked_checks::ShrinkSnapshot,
    [PerPool<Option<PoolGrowth>>; 2],
    PerPool<Option<PoolResize>>,
    PerPool<(u32, bool, Option<resize::Misfit>)>,
    Option<usize>,
);

/// Whether an item other than the one `seat` was made for sits on part of it.
fn is_taken(pool: &PoolState, seat: Slot) -> bool {
    pool.resident_items().iter().any(|&item| {
        let slot = pool.slot(item).unwrap();
        slot.owner != seat.owner
            && slot.layer == seat.layer
            && slot.x < seat.x + seat.width
            && seat.x < slot.x + slot.width
            && slot.y < seat.y + seat.height
            && seat.y < slot.y + slot.height
    })
}

/// The renderer's drain without its GPU: each drain's jobs go out in order
/// and land, a drain's together, when the caller says.
pub(super) struct Rig {
    pub model: LightmapPoolModel,
    generations: PerPool<Vec<Generation>>,
    live: PerPool<usize>,
    growing: PerPool<Option<usize>>,
    /// Every block table made, the live one, and a shrink's second.
    tables: Vec<Vec<BlockTableEntry>>,
    live_table: usize,
    next_table: Option<usize>,
    out: VecDeque<Vec<Job>>,
    /// The model as the last plan found it, for an abort.
    before: RigState,
    /// Each block a shrink queued, with its seats when it was: every half's in
    /// the shrinking pool, live then next.
    queued: Vec<(u32, Vec<[Slot; 2]>)>,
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
            tables: vec![Self::blank_table(&model)],
            live_table: 0,
            next_table: None,
            out: VecDeque::new(),
            before: Self::state(&model),
            queued: Vec::new(),
            was_held: false,
            slices_first: false,
            reached: Reached::default(),
            model,
        }
    }

    /// A block table as it is created: no entry resident.
    fn blank_table(model: &LightmapPoolModel) -> Vec<BlockTableEntry> {
        std::iter::once(BlockTableEntry::None)
            .chain((0..model.block_count()).map(|block| model.entry_of(block, None)))
            .collect()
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

    /// Plan a new generation's first drain: the level's hold ends, and what is
    /// out still lands.
    pub(super) fn plan_reset(&mut self, request: DrainRequest<'_>, drains: usize) -> &DrainPlan {
        self.land(drains);
        self.was_held = false;
        self.before = Self::state(&self.model);
        self.model.plan_drain_from_empty(request);
        self.check_rects();
        self.model.plan()
    }

    /// Once nothing can fail a reset's drain, no job out holds the level.
    pub(super) fn send_reset(&mut self) -> &DrainPlan {
        for job in self.out.iter_mut().flatten() {
            let (Job::Plan { holds, .. } | Job::Slice { holds, .. } | Job::Shrink { holds, .. }) =
                job;
            *holds = false;
        }
        self.send()
    }

    /// What an abort restores: every placement, held seat and layer count,
    /// both generations of a shrinking pool, and each pool's growth, sized and
    /// begun, resize asked for, layer limit and refused layout, and the blocks
    /// evicted for an offered one.
    fn state(model: &LightmapPoolModel) -> RigState {
        let growing = PerPool::from_fn(|kind| model.growing(kind));
        (
            model.snapshot(),
            model.shrink_snapshot(),
            [model.sized_growths(), growing],
            PerPool::from_fn(|kind| model.asked_resize(kind)),
            PerPool::from_fn(|kind| {
                let limit = model.pools[kind].max_layers;
                (
                    limit,
                    model.growth_abandoned(kind),
                    model.resize.misfit[kind],
                )
            }),
            model
                .plan_state
                .offered_layout()
                .map(|layout| layout.evicted),
        )
    }

    /// Abort the planned drain: the model is as the plan found it.
    pub(super) fn abort(&mut self) {
        self.model.abort_drain();
        let (now, shrink, growths, asked, limits, evicted) = Self::state(&self.model);
        assert_eq!(now.placement_difference(&self.before.0), None);
        assert_eq!(shrink, self.before.1);
        assert_eq!((growths, asked), (self.before.2, self.before.3));
        assert_eq!(limits, self.before.4);
        // A reset lets the layout go for good, its abort included.
        assert!(evicted.is_none() || evicted == self.before.5);
        self.reached.aborts_while_shrinking += u32::from(shrink.is_open());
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
        let layout = self.model.plan_state.offered_layout();
        self.reached.eviction_drains += u32::from(layout.is_some_and(|layout| layout.evicted > 0));
        let mut slices = Vec::new();
        let shrink = self.model.shrink_snapshot();
        self.queued.truncate(shrink.queue().len());
        for &block in &shrink.queue()[self.queued.len()..] {
            let seats = PoolKind::ALL.iter().flat_map(|&kind| {
                let next = self.model.resize.next_of(kind);
                let live = &self.model.pools[kind];
                let halves = self
                    .model
                    .halves(block)
                    .filter(move |&(half, _)| half == kind);
                halves.filter_map(move |(_, item)| Some([live.slot(item)?, next?.slot(item)?]))
            });
            let seats: Vec<_> = seats.collect();
            let mut before = self.queued.iter().filter(|(queued, _)| *queued == block);
            let moved = before.any(|(_, was)| was.iter().zip(&seats).any(|(a, b)| a[0] != b[0]));
            self.reached.moved_while_queued += u32::from(moved);
            self.queued.push((block, seats));
        }
        if let (Some((false, ..)), Some((false, ..))) =
            (shrink.progress(), self.before.1.progress())
        {
            self.reached.queued_installs +=
                (shrink.queue().len() - self.before.1.queue().len()) as u32;
        }
        for kind in PoolKind::ALL {
            let pool = &plan.pools[kind];
            if pool.growth_dropped || pool.shrink_dropped {
                self.growing[kind] = None;
            }
            if pool.shrink_dropped {
                self.next_table = None;
                self.reached.dropped_shrinks += 1;
            }
            self.reached.misfits += u32::from(pool.shrink_misfit);
            let shrunk = self.model.live_layers(kind) < self.model.first_layers(kind);
            self.reached.repacks_while_shrunk += u32::from(shrunk && pool.repack.is_some());
            if let Some(slice) = &pool.shrink_slice {
                assert_eq!(held, !self.model.grows_unheld());
                assert!(
                    slice.copies.len() <= self.model.repack_copies_this_drain().max(2),
                    "a slice keeps a repack's count"
                );
                self.reached.shrink_copies += slice.copies.len() as u32;
                let at = |of: &parked_checks::ShrinkSnapshot| of.progress().unwrap().1;
                let passed = at(&shrink) - at(&self.before.1);
                self.reached.passed_over += (passed - slice.entries.len()) as u32;
                let copied = |b: u32| slice.entries.iter().any(|entry| entry.index == b + 1);
                for (block, seats) in &self.queued[at(&self.before.1)..at(&shrink)] {
                    if copied(*block) {
                        continue;
                    }
                    let next = self.model.resize.next_of(kind).unwrap();
                    for &[live, next_seat] in seats {
                        let sources = &self.model.pools[kind];
                        self.reached.reused_sources += u32::from(is_taken(sources, live));
                        self.reached.reused_destinations += u32::from(is_taken(next, next_seat));
                    }
                }
                slices.push(Job::Shrink {
                    kind,
                    slice: slice.clone(),
                    from: self.live[kind],
                    to: self.growing[kind].expect("a slice copies into a generation"),
                    next_table: self.next_table.expect("and fills a table"),
                    holds: held,
                });
                if held {
                    self.model.slices_requested();
                }
            }
            if let Some(shrink) = pool.shrink_request {
                assert_eq!(self.growing, PerPool::default(), "one resize at a time");
                assert!(shrink.to_layers < shrink.from_layers);
                self.growing[kind] = Some(self.generations[kind].len());
                self.generations[kind].push(Generation::new(shrink.to_layers));
                self.next_table = Some(self.tables.len());
                self.tables.push(Self::blank_table(&self.model));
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
                self.reached.regrows += u32::from(self.model.regrows(kind));
                self.reached.growths_while_shrunk += u32::from(shrunk && !self.model.regrows(kind));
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
            table: self.live_table,
            next_table: self.next_table,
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
                self.assert_tables_sample_their_blocks();
            }
        }
        if self.out.is_empty() {
            for block in 0..self.model.block_count() {
                assert_eq!(
                    self.tables[self.live_table][block as usize + 1],
                    self.model.table_entry(block),
                    "block {block}'s entry with every job landed"
                );
            }
        }
    }
}

/// Land every job out, planning nothing.
pub(super) fn land_all(rig: &mut Rig) {
    while rig.jobs_out() {
        rig.land(1);
    }
}

/// `layers` whole-layer blocks fill the lightmap pool, the last as band when
/// `band_last`; the rest of `blocks` wait to be targeted, with no planes. A
/// slice copies one layer.
pub(super) fn full_pool_held(blocks: usize, layers: u32, band_last: bool, hold: GrowthHold) -> Rig {
    let mut rig = Rig::new(&vec![(FULL, NONE); blocks], PerPool::both(layers), hold);
    rig.model.set_growth_layers_per_drain(1);
    let set: Vec<LightmapTarget> = (0..layers)
        .map(|block| match band_last && block == layers - 1 {
            true => band(block, 9),
            false => mandatory(block),
        })
        .collect();
    let ready: Vec<u32> = (0..layers).collect();
    assert_eq!(rig.drain(request(&set, &[], &ready), 0).installed, ready);
    rig.land(1);
    rig
}

/// Block 2 fits the mask pool only once a downward pass repacks it, and the
/// lightmap pool, which block 3 fills with the rest, not at all.
pub(super) fn one_pool_repacks_and_the_other_grows(hold: GrowthHold) -> Rig {
    let blocks = [
        ((64, 24), A),
        ((64, 16), A),
        ((64, 40), A),
        ((64, 24), NONE),
        ((4, 4), A),
    ];
    let mut rig = Rig::new(&blocks, PerPool::both(1), hold);
    rig.model.set_repack_copies_per_drain(1);
    let set = [mandatory(0), mandatory(1), mandatory(3)];
    rig.drain(request(&set, &[], &[0, 1, 3]), 0);
    rig
}

/// Ask for the growth `ready` needs and land its size: the hold's drains, and
/// no more. Returns the landing drain's plan.
pub(super) fn size_growth(rig: &mut Rig, set: &[LightmapTarget], ready: &[u32]) -> DrainPlan {
    rig.drain(request(set, &[], ready), 1);
    assert!(
        rig.model.level_held(),
        "the worker holds the pools it reads"
    );
    assert!(rig.run_chain(), "the drain asked for a plan");
    rig.drain(DrainRequest::default(), 1).clone()
}
