// A pool's planned resizes: what a caller asks for, when it may begin, and what it waits behind.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// The caller names the layer count, a bound the level's compiler wrote; the
// model never picks one. An ask stands until its pool reaches that count or
// the caller withdraws it. It begins in an unheld drain that leaves nothing
// else open in either pool: no size change, repack, plan or generation still
// retiring, and no growth a waiting pair needs, which goes first. Until then
// it costs nothing and holds nothing. Once it begins it holds the level to its
// swap, unless the level's `GrowthHold` copies beside installs. One that can
// neither begin nor is waiting for anything is refused, and each drain says so
// while it stands.
//
// A regrow copies as a growth does, with no pair waiting on it. A shrink is
// planned first (`shrink_layout`), then copies block by block (`shrink`).

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};

use super::plan::PoolGrowth;
use super::pool_state::PoolState;
use super::shrink::{Kept, Shrink};
use super::{JournalOp, LightmapPoolModel};

/// A planned resize a caller asks of one pool, to this many usable layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolResize {
    Shrink(u32),
    Regrow(u32),
}

impl PoolResize {
    fn met_by(self, layers: u32) -> bool {
        match self {
            Self::Shrink(to) => layers <= to,
            Self::Regrow(to) => layers >= to,
        }
    }
}

/// Why an asked resize cannot begin, though nothing it waits for is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeRefusal {
    /// As many demanded texels stand as a shrink to these layers, or to more,
    /// last had no room for.
    DoesNotFit,
    /// No planning worker is left to lay a shrink out, or the pool takes no
    /// more layers, its last growth given up.
    CannotBuild,
}

/// A shrink whose layout did not fit, or whose generation was given up: the
/// layers it asked for, and the pool's mandatory and visible demand then, in
/// slot texels. Each plan holds the level, so none is asked for that many
/// layers or fewer until demand falls below it. No eviction lifts this. Demand
/// cannot fall below none: there the next ask lifts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Misfit {
    pub(super) layers: u32,
    pub(super) texels: u64,
}

#[derive(Debug, Default)]
pub(super) struct ResizeState {
    pub(super) asked: PerPool<Option<PoolResize>>,
    /// The caller lets no planned resize begin.
    pub(super) refused: bool,
    /// Layers of each pool's first generation.
    pub(super) first: PerPool<u32>,
    pub(super) misfit: PerPool<Option<Misfit>>,
    /// The shrink begun and not yet swapped. One a level.
    pub(super) shrink: Option<Box<Shrink>>,
    /// Blocks a drain evicts for a layout:
    /// [`SHRINK_EVICTIONS_PER_DRAIN`](super::shrink::SHRINK_EVICTIONS_PER_DRAIN)
    /// outside tests.
    pub(super) evictions_per_drain: Option<usize>,
    /// What the drain's landing, drop or swap let go of, for its undo.
    pub(super) kept: Option<Kept>,
    /// The last plan's writes that are on the live table are those to the
    /// next one: a swap since made it live. An aborted swap leaves this set:
    /// its plan is cleared of writes, and the next drain's start reads it once.
    pub(super) next_table_live: bool,
}

impl ResizeState {
    pub(super) fn new(first: PerPool<u32>) -> Self {
        Self {
            first,
            ..Self::default()
        }
    }

    /// Whether `kind`'s pool has a next generation to keep in step.
    pub(super) fn shrinks(&self, kind: PoolKind) -> bool {
        self.shrink.as_ref().is_some_and(|open| open.kind == kind)
    }

    pub(super) fn next_of(&self, kind: PoolKind) -> Option<&PoolState> {
        let open = self.shrink.as_ref().filter(|open| open.kind == kind)?;
        Some(&open.next.pool)
    }

    pub(super) fn next_pool(&mut self, kind: PoolKind) -> Option<&mut PoolState> {
        let open = self.shrink.as_mut().filter(|open| open.kind == kind)?;
        Some(&mut open.next.pool)
    }
}

impl LightmapPoolModel {
    /// Ask for a planned resize of `kind`'s pool, in place of any asked
    /// before. One already begun finishes first. Only a model that spreads
    /// its growth resizes.
    pub fn ask_resize(&mut self, kind: PoolKind, resize: PoolResize) {
        assert!(self.growth_spreads(), "a resize spreads across drains");
        let (PoolResize::Shrink(layers) | PoolResize::Regrow(layers)) = resize;
        assert!(layers > 0, "a pool keeps a layer");
        self.resize.misfit[kind].take_if(|misfit| misfit.texels == 0);
        self.resize.asked[kind] = Some(resize);
    }

    /// `kind`'s resize asked for and not done, begun or not.
    pub fn asked_resize(&self, kind: PoolKind) -> Option<PoolResize> {
        self.resize.asked[kind]
    }

    /// Take back what [`ask_resize`](Self::ask_resize) asked of `kind`, sized
    /// or not. False, with nothing changed, when it has begun: it finishes. A
    /// layout still out on the planning worker is let go when it lands.
    pub fn withdraw_resize(&mut self, kind: PoolKind) -> bool {
        let begun = match self.resize.asked[kind] {
            Some(PoolResize::Shrink(to)) => self.shrinking(kind).is_some_and(|s| s.to_layers == to),
            Some(PoolResize::Regrow(to)) => self.regrowing_to(kind) == Some(to),
            None => false,
        };
        if !begun {
            self.resize.asked[kind] = None;
        }
        !begun
    }

    /// Whether a planned resize may begin, until said otherwise: permitted by
    /// default, as [`permit_growth`](Self::permit_growth) is, and apart from
    /// it, since a growth a pair needs goes ahead of every planned resize. A
    /// refusal that finds a shrink's layout still out lets that layout go.
    pub fn permit_resize(&mut self, permitted: bool) {
        self.resize.refused = !permitted;
    }

    /// Layers of `kind`'s first generation. Not what a regrow asks for: a
    /// level loaded beside another first takes less than its whole map's.
    pub fn first_layers(&self, kind: PoolKind) -> u32 {
        self.resize.first[kind]
    }

    /// The end of an unheld drain's pairs: the first ask that may begin
    /// does, or, a shrink, asks for its layout and holds the level for it.
    pub(super) fn begin_asked_resize(&mut self) {
        let waits = self.size_change_open()
            || self.plan_out()
            || self.scratch.spreading
            || self.scratch.chain_waits
            || self.reset_spreading()
            || self.retiring.any()
            || self.repack_copies_out();
        if waits {
            return;
        }
        for kind in PoolKind::ALL {
            let Some(ask) = self.resize.asked[kind] else {
                continue;
            };
            if ask.met_by(self.pools[kind].layers) {
                self.close_ask(kind);
                continue;
            }
            if self.resize.refused {
                continue;
            }
            let begun = match ask {
                PoolResize::Shrink(layers) => self.request_shrink(kind, layers),
                PoolResize::Regrow(layers) => self.begin_regrow(kind, layers),
            };
            match begun {
                Ok(()) => return,
                Err(refusal) => self.plan.pools[kind].resize_refused = Some(refusal),
            }
        }
    }

    /// Whether what holds the level is a planned resize, from the drain that
    /// asks for a shrink's layout or a regrow's generation to its swap. A
    /// resize begins only with nothing else open, so a hold is never part one
    /// and part a growth's or a repack's.
    pub fn held_for_resize(&self) -> bool {
        let begun =
            self.resize.shrink.is_some() || PoolKind::ALL.iter().any(|&kind| self.regrows(kind));
        self.level_held() && (begun || (self.plan_out() && self.plan_state.lays_out))
    }

    /// `kind`'s ask is done with.
    pub(super) fn close_ask(&mut self, kind: PoolKind) {
        if let Some(ask) = self.resize.asked[kind].take() {
            self.journal.push(JournalOp::CloseAsk { kind, ask });
        }
    }

    /// `kind`'s regrown generation landed: its ask is done, unless another took
    /// its place. Not part of any drain: an abort keeps it.
    pub(super) fn end_landed_regrow(&mut self, kind: PoolKind) {
        let layers = self.pools[kind].layers;
        self.resize.asked[kind]
            .take_if(|ask| matches!(ask, PoolResize::Regrow(_)) && ask.met_by(layers));
    }

    /// Undo of [`JournalOp::CloseAsk`].
    pub(super) fn reopen_ask(&mut self, kind: PoolKind, ask: PoolResize) {
        self.resize.asked[kind] = Some(ask);
    }

    /// Ask for the generation of a regrow to `layers`, or as many as the pool
    /// may hold. Refused when it holds that many.
    fn begin_regrow(&mut self, kind: PoolKind, layers: u32) -> Result<(), ResizeRefusal> {
        let pool = &mut self.pools[kind];
        let growth = PoolGrowth {
            from_layers: pool.layers,
            to_layers: layers.min(pool.max_layers),
        };
        if growth.to_layers <= growth.from_layers {
            return Err(ResizeRefusal::CannotBuild);
        }
        pool.texture_allocations += 1;
        self.start_growth(kind, growth, Some(layers));
        self.journal.push(JournalOp::BeginRegrow { kind });
        Ok(())
    }

    /// Undo of [`JournalOp::BeginRegrow`].
    pub(super) fn unbegin_regrow(&mut self, kind: PoolKind) {
        self.withdraw_growth(kind);
        self.pools[kind].texture_allocations -= 1;
    }
}
