// Test harness: which copy-order planner runs, and the check of the indexed one against the reference.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// `Checked` mode plans with the indexed planner, then with the reference on the
// same input, and panics at the first difference in result, build orders tried,
// copies, hops or homes. The reference's work counts are kept apart from `WORK`.

use std::cell::Cell;

use super::super::super::BlockPlacement;
use super::super::plan::PoolCopy;
use super::reference::{ReferenceScratch, plan};
use super::{CopyOrderInput, CopyOrderScratch, CopyOrderStats, NoCopyOrder, WORK};

/// Which planner `plan_copy_order` runs on this thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in super::super) enum Planner {
    /// The indexed planner alone, as production runs.
    #[default]
    Indexed,
    /// This reference alone, its results written where the indexed planner's go.
    Reference,
    /// Both, every result compared; a difference panics.
    Checked,
}

/// What `Checked` mode compared on this thread: plans where both planners
/// found an order and where neither did, build orders that failed within
/// them, the reference's own work (kept out of `WORK`, which then holds the
/// indexed planner's alone), and each planner's wall time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in super::super) struct Compared {
    pub found: u64,
    pub none_found: u64,
    pub orders_failed: u64,
    pub reference_work: [u64; 4],
    pub indexed_micros: u64,
    pub reference_micros: u64,
}

thread_local! {
    static PLANNER: Cell<Planner> = const { Cell::new(Planner::Indexed) };
    static COMPARED: Cell<Compared> = const {
        Cell::new(Compared {
            found: 0,
            none_found: 0,
            orders_failed: 0,
            reference_work: [0; 4],
            indexed_micros: 0,
            reference_micros: 0,
        })
    };
}

/// Run `body` with `planner` on this thread, and return what it compared.
pub(in super::super) fn with_planner<T>(
    planner: Planner,
    body: impl FnOnce() -> T,
) -> (T, Compared) {
    let was = PLANNER.with(|p| p.replace(planner));
    COMPARED.with(|c| c.take());
    let out = body();
    PLANNER.with(|p| p.set(was));
    (out, COMPARED.with(Cell::take))
}

pub(super) fn planner() -> Planner {
    PLANNER.with(Cell::get)
}

/// Everything one plan leaves behind, as the two planners compare it.
#[derive(Debug, PartialEq)]
pub(super) struct Outcome {
    pub result: Result<CopyOrderStats, NoCopyOrder>,
    pub copies: Vec<PoolCopy>,
    pub homes: Vec<u32>,
    /// `(block, from, parked)` of every hop of the last attempt.
    pub hops: Vec<(u32, Option<BlockPlacement>, bool)>,
    /// `(ordered, budget left)` after each build order tried.
    pub attempts: Vec<(bool, usize)>,
}

impl Outcome {
    pub(super) fn of(
        result: Result<CopyOrderStats, NoCopyOrder>,
        copies: &[PoolCopy],
        scratch: &CopyOrderScratch,
    ) -> Self {
        Self {
            result,
            copies: copies.to_vec(),
            homes: scratch.homes.clone(),
            hops: scratch
                .hops
                .iter()
                .map(|h| (h.block, h.from, h.parked))
                .collect(),
            attempts: scratch.attempts.clone(),
        }
    }
}

/// Plan with the reference, writing copies, homes, hops and attempts where
/// the indexed planner writes them.
pub(super) fn plan_into(
    input: CopyOrderInput<'_>,
    scratch: &mut CopyOrderScratch,
    copies: &mut Vec<PoolCopy>,
) -> Result<CopyOrderStats, NoCopyOrder> {
    let mut s = ReferenceScratch::default();
    let result = plan(input, &mut s, copies);
    scratch.homes.clone_from(&s.homes);
    scratch.hops.clone_from(&s.hops);
    scratch.attempts.clone_from(&s.attempts);
    result
}

/// Compare the indexed planner's plan, already in `scratch` and `copies`
/// from `start`, against the reference's for the same input.
pub(super) fn compare(
    input: CopyOrderInput<'_>,
    scratch: &CopyOrderScratch,
    copies: &[PoolCopy],
    result: Result<CopyOrderStats, NoCopyOrder>,
    indexed_micros: u64,
) {
    let indexed = Outcome::of(result, copies, scratch);
    let mut s = ReferenceScratch::default();
    let mut reference_copies = Vec::new();
    let indexed_work = WORK.with(Cell::get);
    let started = std::time::Instant::now();
    let reference_result = plan(input, &mut s, &mut reference_copies);
    let reference_micros = started.elapsed().as_micros() as u64;
    let after = WORK.with(|work| work.replace(indexed_work));
    let reference = Outcome {
        result: reference_result,
        copies: reference_copies,
        homes: s.homes,
        hops: s.hops.iter().map(|h| (h.block, h.from, h.parked)).collect(),
        attempts: s.attempts,
    };
    if indexed != reference {
        panic!(
            "the indexed copy order differs from the reference for {} blocks in {} layers: {}",
            input.moves.len(),
            input.layers,
            first_difference(&indexed, &reference)
        );
    }
    COMPARED.with(|c| {
        let mut compared = c.get();
        match result {
            Ok(_) => compared.found += 1,
            Err(_) => compared.none_found += 1,
        }
        let failed = indexed.attempts.iter().filter(|&&(ordered, _)| !ordered);
        compared.orders_failed += failed.count() as u64;
        for (kind, total) in compared.reference_work.iter_mut().enumerate() {
            *total += after[kind] - indexed_work[kind];
        }
        compared.indexed_micros += indexed_micros;
        compared.reference_micros += reference_micros;
        c.set(compared);
    });
}

fn first_difference(a: &Outcome, b: &Outcome) -> String {
    fn list<T: PartialEq + std::fmt::Debug>(label: &str, a: &[T], b: &[T]) -> Option<String> {
        if let Some(at) = (0..a.len().min(b.len())).find(|&at| a[at] != b[at]) {
            return Some(format!("{label}[{at}]: {:?} vs {:?}", a[at], b[at]));
        }
        (a.len() != b.len()).then(|| format!("{label}: {} vs {} entries", a.len(), b.len()))
    }
    if a.result != b.result {
        return format!("result {:?} vs {:?}", a.result, b.result);
    }
    list("attempts", &a.attempts, &b.attempts)
        .or_else(|| list("copies", &a.copies, &b.copies))
        .or_else(|| list("hops", &a.hops, &b.hops))
        .or_else(|| list("homes", &a.homes, &b.homes))
        .unwrap_or_default()
}
