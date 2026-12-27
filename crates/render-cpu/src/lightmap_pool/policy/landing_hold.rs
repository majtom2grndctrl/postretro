// A held level whose slices land in a later drain than the one that plans
// them: the hold lasts until its last slice lands, and a grown generation goes
// live at its last copy's landing.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds; Bounded lightmap pool)
//
// The renderer plans a slice, then asks its stream thread to build it. The
// model's slots already stand where the planned copies put them, which is
// right for everything planned after: batches land in request order. But the
// controller may send nothing until the last slice has landed, so the hold
// counts the slices out. A harness that runs each plan in its own drain
// never asks for this, and its holds end in the drain of the last slice.

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};

use super::LightmapPoolModel;

#[derive(Debug, Default)]
pub(super) struct LandingHold {
    /// Slices land in a later drain: the renderer's choice.
    pub(super) later: bool,
    /// A held level's slice batches asked for and not landed.
    out: u32,
    /// The hold's last slice landed before this drain planned: it plans as
    /// the hold's last drain.
    last_drain: bool,
    /// Generations that landed since a plan last reported one.
    live: PerPool<Option<LandedGeneration>>,
    /// Those the last plan reported, back in `live` should its drain abort.
    reported: PerPool<Option<LandedGeneration>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LandedGeneration {
    Grown,
    Regrown,
    Shrunk,
}

impl LandingHold {
    pub(super) fn slices_out(&self) -> bool {
        self.out > 0
    }

    /// Whether this drain ends the hold, read once.
    pub(super) fn take_last_drain(&mut self) -> bool {
        std::mem::take(&mut self.last_drain)
    }

    /// A from-empty reset ended the hold; its slices still land, unheard.
    pub(super) fn forget(&mut self) {
        self.out = 0;
    }

    /// The drain whose plan reported them aborted, its report with it: the
    /// next plan reports them.
    pub(super) fn unreport_generations(&mut self) {
        let reported = std::mem::take(&mut self.reported);
        for kind in PoolKind::ALL {
            self.live[kind] = self.live[kind].or(reported[kind]);
        }
    }
}

impl LightmapPoolModel {
    /// Slices land in a later drain from now on: the renderer's choice. The
    /// caller reports each with [`slices_requested`](Self::slices_requested)
    /// and [`slices_landed`](Self::slices_landed), and each grown
    /// generation's last copy with
    /// [`generation_landed`](Self::generation_landed).
    pub fn land_slices_later(&mut self) {
        self.landing_hold.later = true;
    }

    /// A held level's drain sent a batch of slices to be built. Not part of
    /// the drain: call it once nothing can fail the drain.
    pub fn slices_requested(&mut self) {
        self.landing_hold.out += 1;
    }

    /// The oldest such batch landed. Not called for one a from-empty reset
    /// outlived: the reset ended its hold.
    pub fn slices_landed(&mut self) {
        debug_assert!(self.landing_hold.out > 0, "a slice landed unasked");
        self.landing_hold.out = self.landing_hold.out.saturating_sub(1);
    }

    /// The level was held until what landed ahead of the next drain: that
    /// drain plans as a held one, which carries nothing, so what it finds
    /// deferred stays the hold's to the first batch after.
    pub fn hold_through_next_drain(&mut self) {
        self.landing_hold.last_drain = true;
    }

    /// The slice that swaps `kind`'s next generation in landed: that
    /// generation is live, and the old one retires; after a shrink, the two
    /// block tables likewise. Not part of any drain: an abort keeps it.
    pub fn generation_landed(&mut self, kind: PoolKind) {
        let landed = if self.resize.shrinks(kind) {
            self.land_shrink_swap();
            LandedGeneration::Shrunk
        } else {
            let landed = match self.regrows(kind) {
                true => LandedGeneration::Regrown,
                false => LandedGeneration::Grown,
            };
            self.make_generation_live(kind);
            if landed == LandedGeneration::Regrown {
                self.end_landed_regrow(kind);
            }
            landed
        };
        self.landing_hold.live[kind] = Some(landed);
    }

    /// Report the generations that landed since the last plan: at a drain's
    /// start, and again after one whose own slices landed in it. An abort of
    /// that drain leaves them to the next plan.
    pub fn report_landed_generations(&mut self) {
        let live = std::mem::take(&mut self.landing_hold.live);
        self.landing_hold.reported = live;
        if live == PerPool::default() {
            return;
        }
        for kind in PoolKind::ALL {
            let plan = &mut self.plan.pools[kind];
            let regrew = live[kind] == Some(LandedGeneration::Regrown);
            plan.generation_live |= regrew || live[kind] == Some(LandedGeneration::Grown);
            plan.regrew |= regrew;
            plan.generation_shrunk |= live[kind] == Some(LandedGeneration::Shrunk);
        }
        self.plan.report = self.report(self.plan.repacked(), self.plan.grew());
    }
}
