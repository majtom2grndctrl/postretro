//! What a walk's pool size changes cost: each resize's frames, each level hold by what it waited for, and the waits for a swap.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_render_cpu::lightmap_pool::{
    DrainPlan, LightmapPoolModel, PerPool, PoolKind, PoolResize,
};

/// What a level hold was for, by what its drains planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldCause {
    /// A shrink's layout, and its copies where they hold the level.
    Shrink,
    /// A planned regrow's copies.
    Regrow,
    /// A growth a waiting pair needed: its sizing, and its copies where they
    /// hold the level.
    Growth,
    /// A downward repack or a compaction, its copies included.
    Repack,
    /// A plan that found no layout, or one let go.
    Nothing,
}

impl HoldCause {
    pub(crate) const COUNT: usize = 5;
    pub(crate) const ALL: [Self; Self::COUNT] = [
        Self::Shrink,
        Self::Regrow,
        Self::Growth,
        Self::Repack,
        Self::Nothing,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Shrink => "shrink",
            Self::Regrow => "regrow",
            Self::Growth => "growth",
            Self::Repack => "repack",
            Self::Nothing => "nothing",
        }
    }
}

/// One cause's ended holds.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HoldTally {
    pub(crate) holds: u64,
    /// Drains from each hold's first to the one that ends it, both counted,
    /// as the controller counts one.
    pub(crate) drains: u64,
    pub(crate) longest: u64,
    /// Drawn blocks that waited on such a hold, in block-frames.
    pub(crate) late: u64,
}

#[derive(Debug, Default, Clone, Copy)]
struct OpenHold {
    drains: u64,
    late: u64,
    planned: [bool; HoldCause::COUNT],
}

impl OpenHold {
    /// The first cause planned, in [`HoldCause::ALL`]'s order.
    fn cause(&self) -> HoldCause {
        HoldCause::ALL
            .into_iter()
            .find(|&cause| self.planned[cause as usize])
            .unwrap_or(HoldCause::Nothing)
    }
}

/// One resize that began, in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResizeRun {
    pub(crate) kind: PoolKind,
    pub(crate) from_layers: u32,
    pub(crate) to_layers: u32,
    /// Asked for, begun (its layout fits, its generation is asked for), and
    /// live; `None` when the walk ended first.
    pub(crate) asked: u64,
    pub(crate) begun: u64,
    pub(crate) live: Option<u64>,
    pub(crate) blocks_copied: u64,
}

impl ResizeRun {
    pub(crate) fn shrinks(&self) -> bool {
        self.to_layers < self.from_layers
    }

    /// Frames from the ask to the swap.
    pub(crate) fn frames(&self) -> Option<u64> {
        self.live.map(|live| live - self.asked)
    }
}

/// A drain that evicted for a shrink's layout, or landed it: the frame
/// thread's time in the model, and the band blocks it evicted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LayoutLanding {
    pub(crate) nanos: u64,
    pub(crate) evicted: u64,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct SizeChangeStats {
    /// Asks, a shrink's then a regrow's, and those taken back before they
    /// began.
    pub(crate) shrinks_asked: u64,
    pub(crate) regrows_asked: u64,
    pub(crate) withdrawn: u64,
    pub(crate) misfits: u64,
    pub(crate) runs: Vec<ResizeRun>,
    pub(crate) layouts: Vec<LayoutLanding>,
    /// Growths sized apart from their beginning, and drains one stood sized
    /// and not begun.
    pub(crate) growths_sized: u64,
    pub(crate) sized_drains: u64,
    /// Waits for a swap with the level unheld, their drains and the longest.
    pub(crate) swap_waits: u64,
    pub(crate) swap_wait_drains: u64,
    pub(crate) longest_swap_wait: u32,
    holds: [HoldTally; HoldCause::COUNT],
    open: Option<OpenHold>,
    last_cause: Option<HoldCause>,
    asked_on: PerPool<Option<u64>>,
}

impl SizeChangeStats {
    pub(crate) fn hold(&self, cause: HoldCause) -> HoldTally {
        self.holds[cause as usize]
    }

    pub(super) fn asked(&mut self, kind: PoolKind, resize: PoolResize, frame: u64, stood: bool) {
        self.withdrawn += u64::from(stood);
        match resize {
            PoolResize::Shrink(_) => self.shrinks_asked += 1,
            PoolResize::Regrow(_) => self.regrows_asked += 1,
        }
        self.asked_on[kind] = Some(frame);
    }

    /// A drain planned: what it began, landed and copied. Returns what it
    /// planned of each cause, for [`Self::drain_hold`] once its jobs are sent.
    pub(super) fn drain(
        &mut self,
        model: &LightmapPoolModel,
        frame: u64,
        plan_nanos: u64,
    ) -> [bool; HoldCause::COUNT] {
        let plan = model.plan();
        // Nothing else evicts in a drain a planned resize already held.
        let mut layout = self.open.is_some() && model.held_for_resize() && !plan.evicted.is_empty();
        for kind in PoolKind::ALL {
            let pool = &plan.pools[kind];
            assert!(
                !pool.growth_dropped && !pool.shrink_dropped,
                "a walk resets no pool and gives up no generation"
            );
            let begun = match (pool.shrink_request, pool.growth_request) {
                (Some(shrink), _) => Some((shrink.from_layers, shrink.to_layers)),
                (None, Some(growth)) if model.regrows(kind) => {
                    Some((growth.from_layers, growth.to_layers))
                }
                _ => None,
            };
            if let Some((from_layers, to_layers)) = begun {
                self.runs.push(ResizeRun {
                    kind,
                    from_layers,
                    to_layers,
                    asked: self.asked_on[kind].expect("a resize begins once asked for"),
                    begun: frame,
                    live: None,
                    blocks_copied: 0,
                });
            }
            self.misfits += u64::from(pool.shrink_misfit);
            layout |= pool.shrink_request.is_some() || pool.shrink_misfit;
            if let (Some(slice), Some(run)) = (&pool.shrink_slice, self.open_run(kind)) {
                run.blocks_copied += slice.entries.len() as u64;
            }
            self.growths_sized += u64::from(pool.growth_sized.is_some());
        }
        if layout {
            self.layouts.push(LayoutLanding {
                nanos: plan_nanos,
                evicted: plan.evicted.len() as u64,
            });
        }
        let sized = model.sized_growths();
        self.sized_drains += u64::from(sized.lightmap.is_some() || sized.mask.is_some());
        let wait = model.swap_wait();
        self.swap_waits += u64::from(wait.drains == 1);
        self.swap_wait_drains += u64::from(wait.drains > 0);
        self.longest_swap_wait = wait.longest;
        planned(plan, model)
    }

    /// Holds begun, one still open among them, as the controller counts them.
    pub(crate) fn holds_begun(&self) -> u64 {
        let ended: u64 = self.holds.iter().map(|tally| tally.holds).sum();
        ended + u64::from(self.open.is_some())
    }

    /// The drain left the level's pools `held`, as its outcome says.
    pub(super) fn drain_hold(&mut self, planned: [bool; HoldCause::COUNT], held: bool) {
        if !held && self.open.is_none() {
            return;
        }
        let open = self.open.get_or_insert_default();
        open.drains += 1;
        for (seen, now) in open.planned.iter_mut().zip(planned) {
            *seen |= now;
        }
        if held {
            return;
        }
        let ended = self.open.take().expect("a hold is open");
        let cause = ended.cause();
        let tally = &mut self.holds[cause as usize];
        tally.holds += 1;
        tally.drains += ended.drains;
        tally.longest = tally.longest.max(ended.drains);
        tally.late += ended.late;
        self.last_cause = Some(cause);
    }

    /// After a frame's last drain: `blocks` drawn blocks waited on a hold, the
    /// one open or the last one.
    pub(super) fn late_on_hold(&mut self, blocks: u64) {
        match (&mut self.open, self.last_cause) {
            (Some(open), _) => open.late += blocks,
            (None, Some(cause)) => self.holds[cause as usize].late += blocks,
            (None, None) => assert_eq!(blocks, 0, "a block waited on no hold"),
        }
    }

    pub(super) fn went_live(&mut self, kind: PoolKind, frame: u64) {
        if let Some(run) = self.open_run(kind) {
            run.live = Some(frame);
        }
    }

    fn open_run(&mut self, kind: PoolKind) -> Option<&mut ResizeRun> {
        let last = self.runs.iter_mut().rfind(|run| run.kind == kind)?;
        last.live.is_none().then_some(last)
    }
}

/// What a drain planned of each cause.
fn planned(plan: &DrainPlan, model: &LightmapPoolModel) -> [bool; HoldCause::COUNT] {
    let mut planned = [false; HoldCause::COUNT];
    for kind in PoolKind::ALL {
        let pool = &plan.pools[kind];
        let mut note = |cause: HoldCause, seen: bool| planned[cause as usize] |= seen;
        note(
            HoldCause::Shrink,
            pool.shrink_request.is_some() || pool.shrink_misfit,
        );
        let begun = pool.growth_request.is_some();
        note(HoldCause::Regrow, begun && model.regrows(kind));
        note(
            HoldCause::Growth,
            (begun && !model.regrows(kind)) || pool.growth_sized.is_some() || pool.growth.is_some(),
        );
        note(
            HoldCause::Repack,
            pool.repack.is_some() || !pool.copies.is_empty(),
        );
    }
    planned
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cause(of: &[HoldCause]) -> [bool; HoldCause::COUNT] {
        HoldCause::ALL.map(|cause| of.contains(&cause))
    }

    // A hold's drains count from its first to the one that ends it, and its
    // late blocks join its cause, those counted after it ended included.
    #[test]
    fn a_hold_is_filed_under_what_its_drains_planned() {
        let mut stats = SizeChangeStats::default();
        stats.drain_hold(cause(&[HoldCause::Repack]), false);
        stats.late_on_hold(0);
        assert_eq!(stats.hold(HoldCause::Repack), HoldTally::default());

        stats.drain_hold(cause(&[]), true);
        stats.late_on_hold(2);
        stats.drain_hold(cause(&[HoldCause::Repack]), true);
        stats.drain_hold(cause(&[]), false);
        stats.late_on_hold(1);
        let repack = HoldTally {
            holds: 1,
            drains: 3,
            longest: 3,
            late: 3,
        };
        assert_eq!(stats.hold(HoldCause::Repack), repack);

        // A shrink's drains may record a repack's last copies.
        stats.drain_hold(cause(&[HoldCause::Repack]), true);
        stats.drain_hold(cause(&[HoldCause::Shrink]), false);
        assert_eq!(stats.hold(HoldCause::Shrink).holds, 1);
        stats.drain_hold(cause(&[]), true);
        stats.drain_hold(cause(&[]), false);
        assert_eq!(stats.hold(HoldCause::Nothing).holds, 1);
        assert_eq!(stats.hold(HoldCause::Repack), repack);
    }
}
