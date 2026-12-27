// Test-only ways to apply a compaction: the replayed reference, checked slices recorded for the mirrors, and slice drains.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_level_format::lightmap_pool::PoolKind;

use super::super::{BlockPool, Slot};
use super::plan::{PoolCopy, RepackKind};
use super::{DrainPlan, JournalOp, LightmapPoolModel, Target};

/// How a compaction applies under test.
#[derive(Debug, Default)]
pub(super) enum Slicing {
    /// In one slice, as production does.
    #[default]
    Whole,
    /// The whole-pool replay (`commit_target`) that parking replaced, the
    /// reference the parked compaction must match.
    Reference,
    /// In slices of `bound` copies within the drain that plans it, each
    /// recorded for the mirrors, and some undone and applied again.
    Checked(CheckedSlices),
    /// Only the first slice of `bound` copies, the rest left parked for
    /// slice drains.
    FirstSlice(usize),
}

#[derive(Debug)]
pub(super) struct CheckedSlices {
    pub bound: usize,
    /// Undo and re-apply the first slice, the last, and every this-many'th.
    pub undo_every: usize,
    /// Record every resident item after each slice, not only what changed.
    pub full: bool,
    pub records: Vec<SliceRecord>,
}

impl CheckedSlices {
    pub(super) fn new(bound: usize, undo_every: usize, full: bool) -> Self {
        Self {
            bound,
            undo_every,
            full,
            records: Vec::new(),
        }
    }
}

/// What one slice did, for a mirror to replay.
#[derive(Debug)]
pub(super) struct SliceRecord {
    pub kind: PoolKind,
    pub copies: Vec<PoolCopy>,
    /// `kind`'s resident items before the slice, on the slice that begins
    /// its compaction.
    pub before: Option<Vec<(u32, Slot)>>,
    /// Each item of `kind` a model write named, with its slot after.
    pub changed: Vec<(u32, Option<Slot>)>,
    /// Every resident item of `kind` after the slice: after each one when
    /// recording in full, else after the last.
    pub residents: Option<Vec<(u32, Slot)>>,
    /// Model writes (journal entries) the slice made.
    pub writes: usize,
    /// Of those, frees: the unseated band leaving both pools.
    pub frees: usize,
    pub began: bool,
    pub ended: bool,
    pub spare: u32,
}

/// One pool as the equivalence and undo checks compare it.
#[derive(Debug, PartialEq)]
pub(super) struct PoolSnapshot {
    slots: Vec<Option<Slot>>,
    held: Vec<Option<Slot>>,
    used_texels: Vec<u64>,
    allocator: BlockPool,
    resident: Vec<u32>,
    layers: u32,
    retiring: bool,
    texture_allocations: u32,
    compaction_spent: bool,
}

#[derive(Debug, PartialEq)]
pub(super) struct ModelSnapshot {
    targets: Vec<Option<Target>>,
    pools: Vec<PoolSnapshot>,
}

/// A shrink as an aborted drain must leave it: its next generation's slots and
/// held room, the blocks it is to copy, and how far it is.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ShrinkSnapshot(Option<OpenShrink>);

/// The pool, its slots and held room, the queue, and the progress.
type OpenShrink = (
    PoolKind,
    [Vec<Option<Slot>>; 2],
    Vec<u32>,
    (bool, usize, bool),
);

impl ShrinkSnapshot {
    pub(super) fn is_open(&self) -> bool {
        self.0.is_some()
    }

    /// Whether its generation arrived, the queued blocks its slices passed, and
    /// whether the slice that swaps is asked for.
    pub(super) fn progress(&self) -> Option<(bool, usize, bool)> {
        self.0.as_ref().map(|open| open.3)
    }

    pub(super) fn queue(&self) -> &[u32] {
        self.0.as_ref().map_or(&[], |open| &open.2)
    }
}

/// The first entry where two lists differ, for a failure message.
fn first_difference<T: PartialEq + std::fmt::Debug>(
    label: &str,
    a: &[T],
    b: &[T],
) -> Option<String> {
    if let Some(at) = (0..a.len().min(b.len())).find(|&at| a[at] != b[at]) {
        return Some(format!("{label}[{at}]: {:?} vs {:?}", a[at], b[at]));
    }
    (a.len() != b.len()).then(|| format!("{label}: {} entries vs {}", a.len(), b.len()))
}

impl ModelSnapshot {
    /// What first differs between two snapshots, if anything.
    pub(super) fn difference(&self, other: &Self) -> Option<String> {
        self.difference_within(other, true)
    }

    /// [`difference`](Self::difference) with the allocators left out. A
    /// rect freed and restored can come back on other shelves, so an undone
    /// drain that allocated holds the same rects in an allocator that need
    /// not be the same.
    pub(super) fn placement_difference(&self, other: &Self) -> Option<String> {
        self.difference_within(other, false)
    }

    fn difference_within(&self, other: &Self, allocators: bool) -> Option<String> {
        if let Some(found) = first_difference("targets", &self.targets, &other.targets) {
            return Some(found);
        }
        self.pools
            .iter()
            .zip(&other.pools)
            .enumerate()
            .find_map(|(index, (a, b))| {
                let label = |field: &str| format!("pool {index} {field}");
                first_difference(&label("slots"), &a.slots, &b.slots)
                    .or_else(|| first_difference(&label("held"), &a.held, &b.held))
                    .or_else(|| {
                        first_difference(&label("used texels"), &a.used_texels, &b.used_texels)
                    })
                    .or_else(|| first_difference(&label("resident"), &a.resident, &b.resident))
                    .or_else(|| {
                        (allocators && a.allocator != b.allocator).then(|| label("allocator"))
                    })
                    .or_else(|| {
                        let gates = |p: &PoolSnapshot| {
                            (
                                p.layers,
                                p.retiring,
                                p.texture_allocations,
                                p.compaction_spent,
                            )
                        };
                        (gates(a) != gates(b)).then(|| {
                            format!("{}: {:?} vs {:?}", label("gates"), gates(a), gates(b))
                        })
                    })
            })
    }
}

impl LightmapPoolModel {
    /// Both pools' placements, room, allocators and gates, and the targets.
    pub(super) fn snapshot(&self) -> ModelSnapshot {
        let pool = |kind: PoolKind| {
            let state = &self.pools[kind];
            let mut resident = state.resident.clone();
            resident.sort_unstable();
            PoolSnapshot {
                slots: state.slots_vec(),
                held: (0..state.slots_vec().len() as u32)
                    .map(|item| state.room.slot(item))
                    .collect(),
                used_texels: state.used_texels(),
                allocator: state.allocator.clone(),
                resident,
                layers: state.layers,
                retiring: self.retiring[kind],
                texture_allocations: state.texture_allocations,
                compaction_spent: state.room.compaction_spent,
            }
        };
        ModelSnapshot {
            targets: self.targets.to_vec(),
            pools: PoolKind::ALL.map(pool).into(),
        }
    }

    pub(super) fn shrink_snapshot(&self) -> ShrinkSnapshot {
        ShrinkSnapshot(self.resize.shrink.as_ref().map(|open| {
            let pool = &open.next.pool;
            let slots = pool.slots_vec();
            let held = (0..slots.len() as u32)
                .map(|item| pool.room.slot(item))
                .collect();
            (
                open.kind,
                [slots, held],
                open.next.queue.clone(),
                (open.arrived, open.copied, open.swap_asked),
            )
        }))
    }

    fn parked_progress(&self, kind: PoolKind) -> Option<(Option<u32>, bool)> {
        self.parked[kind].last().map(|parked| parked.progress())
    }

    pub(super) fn residents_of(&self, kind: PoolKind) -> Vec<(u32, Slot)> {
        let pool = &self.pools[kind];
        let mut residents: Vec<(u32, Slot)> = pool
            .resident
            .iter()
            .map(|&item| (item, pool.slot(item).expect("resident")))
            .collect();
        residents.sort_unstable_by_key(|&(item, _)| item);
        residents
    }

    /// Apply `kind`'s just-parked compaction as `slicing` says, or return
    /// false to apply it whole.
    pub(super) fn apply_slices_for_test(&mut self, kind: PoolKind) -> bool {
        match self.slicing {
            Slicing::Whole | Slicing::Reference => false,
            Slicing::FirstSlice(bound) => {
                self.apply_compaction_slice(kind, bound);
                true
            }
            Slicing::Checked(_) => {
                let Slicing::Checked(mut checks) = std::mem::take(&mut self.slicing) else {
                    unreachable!("matched above");
                };
                self.apply_checked_slices(kind, &mut checks);
                self.slicing = Slicing::Checked(checks);
                true
            }
        }
    }

    /// Every slice in turn, within this drain. A slice chosen for the undo
    /// check rolls back to its journal mark, which must return the model to
    /// the slice before, then applies again, which must reach the same state.
    fn apply_checked_slices(&mut self, kind: PoolKind, checks: &mut CheckedSlices) {
        for index in 0.. {
            let parked = self.parked[kind].last().expect("a compaction is parked");
            let began = parked.progress().0.is_none();
            let ends = parked.copies_left() <= checks.bound;
            let before = began.then(|| self.residents_of(kind));
            let undo = began || ends || index % checks.undo_every == 0;
            let start = undo.then(|| (self.snapshot(), self.parked_progress(kind)));
            let mark = self.journal.len();
            let copies_mark = self.plan.pools[kind].copies.len();
            let ended = self.apply_compaction_slice(kind, checks.bound);
            assert_eq!(
                ended, ends,
                "slice {index} ends the compaction as its copies say"
            );
            if let Some(start) = start {
                let after = (self.snapshot(), self.parked_progress(kind));
                self.rollback_to(mark);
                self.plan.pools[kind].copies.truncate(copies_mark);
                let undone = (self.snapshot(), self.parked_progress(kind));
                assert!(
                    undone == start,
                    "undoing slice {index} returns the model to the slice before it: {:?}",
                    undone.0.difference(&start.0)
                );
                self.apply_compaction_slice(kind, checks.bound);
                let again = (self.snapshot(), self.parked_progress(kind));
                assert!(
                    again == after,
                    "slice {index} applied again reaches the same state: {:?}",
                    again.0.difference(&after.0)
                );
            }
            let record = self.record_slice(kind, mark, copies_mark, before, checks.full);
            checks.records.push(SliceRecord {
                began,
                ended,
                ..record
            });
            if ended {
                break;
            }
        }
    }

    fn record_slice(
        &self,
        kind: PoolKind,
        mark: usize,
        copies_mark: usize,
        before: Option<Vec<(u32, Slot)>>,
        full: bool,
    ) -> SliceRecord {
        let ops = &self.journal[mark..];
        let changed = ops
            .iter()
            .filter_map(|op| match *op {
                JournalOp::Repoint { kind: k, item, .. }
                | JournalOp::Free { kind: k, item, .. }
                | JournalOp::Place { kind: k, item, .. }
                | JournalOp::Reserve { kind: k, item, .. }
                | JournalOp::ReturnRoom { kind: k, item, .. }
                | JournalOp::Land { kind: k, item, .. }
                | JournalOp::HoldSeat { kind: k, item }
                | JournalOp::DropRoom { kind: k, item, .. } => Some((k, item)),
                _ => None,
            })
            .filter(|&(k, _)| k == kind)
            .map(|(_, item)| (item, self.pools[kind].slot(item)))
            .collect();
        let ended = self
            .parked_progress(kind)
            .is_some_and(|(_, installed)| installed);
        SliceRecord {
            kind,
            copies: self.plan.pools[kind].copies[copies_mark..].to_vec(),
            before,
            changed,
            residents: (full || ended).then(|| self.residents_of(kind)),
            writes: ops.len(),
            frees: ops
                .iter()
                .filter(|op| matches!(op, JournalOp::Free { .. }))
                .count(),
            began: false,
            ended,
            spare: self.pools[kind].spare_layer(),
        }
    }

    /// A drain that plans `kind`'s compaction for its whole targeted demand
    /// and applies only its first `bound` copies, with no pair in it: the
    /// shape milestone 2's landing drain takes.
    pub(super) fn drain_compaction_start(&mut self, kind: PoolKind, bound: usize) -> &DrainPlan {
        self.begin_test_drain();
        let slicing = std::mem::replace(&mut self.slicing, Slicing::FirstSlice(bound));
        let compacted = self.compact(kind, &[]);
        self.slicing = slicing;
        self.plan.pools[kind].repack = compacted.map(RepackKind::Compaction);
        self.finish();
        &self.plan
    }

    /// A drain that applies the next slice of `kind`'s parked compaction and
    /// nothing else.
    pub(super) fn drain_compaction_slice(&mut self, kind: PoolKind, bound: usize) -> &DrainPlan {
        self.begin_test_drain();
        self.apply_compaction_slice(kind, bound);
        self.finish();
        &self.plan
    }

    fn begin_test_drain(&mut self) {
        self.drain += 1;
        self.settle_reset();
        self.journal.clear();
        self.touched.clear();
        self.plan.clear();
        self.scratch.never_refused.clear();
        self.scratch.try_list.clear();
        self.scratch.band_ready.clear();
        self.scratch.victims_built = false;
        self.scratch.demand_changed = false;
    }

    /// Where `kind`'s parked compaction stands, for a slice drain's test.
    pub(super) fn compaction_progress(&self, kind: PoolKind) -> Option<(Option<u32>, bool)> {
        self.parked_progress(kind)
    }
}
