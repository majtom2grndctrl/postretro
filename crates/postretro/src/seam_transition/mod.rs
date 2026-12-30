//! Crossing a seam with no loading screen: from the region a player's eye is in
//! to a load beside the running level, held and settling; and from the seam's
//! activation, through the wait at its door, to the swap. It names that load by
//! its generation and leaves its phase to `LevelLoads`.
//! See: context/lib/entity_model.md §7e · context/lib/rendering_pipeline.md §4 (Seam windows)

mod arrivals;
mod dispatch;
#[cfg(feature = "observe-live")]
mod dump;
mod evaluate;
mod eye_cells;
mod fallback;
mod promotions;
mod queued_swap;
mod report;
mod settle;
mod sight;
mod table;
mod target;
mod wait;

pub(crate) use dispatch::PrefetchEnd;
pub(crate) use eye_cells::{EyeCells, Viewer};
#[cfg(test)]
pub(crate) use promotions::PromotionScene;
#[cfg(test)]
pub(crate) use settle::SettleKey;
pub(crate) use settle::SettleTarget;
#[cfg(test)]
pub(crate) use sight::SeamSight;
#[cfg(test)]
pub(crate) use table::{Holder, Side};

use std::time::{Duration, Instant};

use arrivals::Arrivals;
use queued_swap::QueuedSwap;
use report::CrossingNames;
use sight::LiveDoors;
use wait::SeamWait;

use crate::App;

/// What the running level wants of the level beyond its seams. A seam is its
/// index in id 61.
#[derive(Debug, Default)]
pub(crate) struct SeamTransition {
    /// The last frame's pick.
    target: Option<u16>,
    prefetch: Option<Prefetch>,
    /// Seams whose load failed. None loads again before a level change.
    failed: Vec<FailedSeam>,
    /// The seam whose load gave way to a growth the running level needed. What
    /// loads for it next gives way unwarned, until no eye is in its window.
    need_released: Option<u16>,
    /// The one seam players wait at.
    wait: Option<SeamWait>,
    /// Set by an evaluation, taken at the next redraw boundary.
    queued: Option<QueuedSwap>,
    /// Seams whose request for a loading screen a later load request replaced
    /// in the queue, until that queue drains.
    gave_way: Vec<u16>,
    scratch: SeamScratch,
}

/// What each frame that asks about the held level refills. Nothing in it is read
/// before it is.
#[derive(Debug, Default)]
struct SeamScratch {
    arrivals: Arrivals,
    doors: LiveDoors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FailedSeam {
    seam: u16,
    /// A warning has said why it cannot be loaded ahead.
    warned: bool,
}

/// The seam the load beside the running level is for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Prefetch {
    seam: u16,
    generation: u64,
    dispatched: Instant,
    /// Its load was seen to hold its bundle.
    ready: bool,
    names: CrossingNames,
}

impl SeamTransition {
    /// The next redraw loads for another seam in place of the one loaded for.
    pub(crate) fn supersedes_next(&self) -> bool {
        let held = self.prefetch.as_ref().map(|held| held.seam);
        held.is_some() && self.target.is_some() && self.target != held
    }

    /// The seam the load beside the running level is for.
    fn loaded_for(&self) -> Option<u16> {
        self.prefetch.as_ref().map(|held| held.seam)
    }

    /// How long ago the load of `generation` began, if it is the one ahead.
    pub(crate) fn since_dispatch_of(&self, generation: u64) -> Option<Duration> {
        let held = self.prefetch.as_ref();
        let held = held.filter(|held| held.generation == generation)?;
        Some(held.dispatched.elapsed())
    }

    fn waiting_seam(&self) -> Option<u16> {
        self.wait.as_ref().map(|wait| wait.seam)
    }

    /// Players wait at a seam for the level beyond it.
    pub(crate) fn wait_open(&self) -> bool {
        self.wait.is_some()
    }

    /// The next redraw boundary swaps to the held level.
    pub(crate) fn swap_queued(&self) -> bool {
        self.queued.is_some()
    }

    /// `seam`'s queued request gives way to another load's.
    pub(crate) fn request_gave_way(&mut self, seam: u16) {
        self.gave_way.push(seam);
    }

    /// The seams of [`Self::request_gave_way`] since the last drain.
    pub(crate) fn take_requests_that_gave_way(&mut self) -> Vec<u16> {
        std::mem::take(&mut self.gave_way)
    }

    fn has_failed(&self, seam: u16) -> bool {
        self.failed.iter().any(|failed| failed.seam == seam)
    }
}

impl App {
    /// Follow every player's eye, pick the seam to load for, then size the
    /// running level's pools. Once a Running frame, ticks or none, after its
    /// polls and before its streaming drains. `camera_cell` holds the eye the
    /// frame draws from.
    pub(crate) fn step_seams(&mut self, camera_cell: u32) {
        self.follow_player_eyes(camera_cell);
        self.pick_prefetch_target();
        self.step_seam_pools();
    }

    /// Turn the held prefetch's streaming, and its lights, to where the players
    /// arrive, once a Running frame ahead of its streaming step.
    pub(crate) fn settle_held_prefetch(&mut self) {
        let Some(&Prefetch { seam, .. }) = self.seam_transition.prefetch.as_ref() else {
            return;
        };
        if self.held_seam().is_none() {
            return;
        }
        // While players only walk up to the seam, where each would land changes
        // nothing: it is worked out once someone crosses.
        if !self.seam_transition.wait_open() && self.viewers_inside(seam).is_empty() {
            self.drive_held_level(&self.settle_key_from(seam, None));
            return;
        }
        let mut arrivals = std::mem::take(&mut self.seam_transition.scratch.arrivals);
        if self.map_arrivals(seam, &mut arrivals) {
            let key = self.settle_key(seam, arrivals.mapped());
            self.drive_held_level(&key);
            self.predict_held_promotions(arrivals.mapped());
        }
        self.seam_transition.scratch.arrivals = arrivals;
    }
}

#[cfg(test)]
impl SeamTransition {
    pub(crate) fn target(&self) -> Option<u16> {
        self.target
    }

    /// The seam loaded for, and that load's generation.
    pub(crate) fn prefetch(&self) -> Option<(u16, u64)> {
        let held = self.prefetch.as_ref()?;
        Some((held.seam, held.generation))
    }

    /// The load ahead began `age` ago.
    pub(crate) fn dispatched_ago(&mut self, age: Duration) {
        let held = self.prefetch.as_mut().expect("a load ahead");
        held.dispatched = Instant::now() - age;
    }

    pub(crate) fn failed(&self) -> Vec<u16> {
        self.failed.iter().map(|failed| failed.seam).collect()
    }

    pub(crate) fn need_released(&self) -> Option<u16> {
        self.need_released
    }

    /// The seam that waits, and for how long it has read its load unready.
    pub(crate) fn wait(&self) -> Option<(u16, Option<Duration>)> {
        let wait = self.wait.as_ref()?;
        Some((wait.seam, wait.unready.map(|unready| unready.lasted)))
    }

    /// The open wait has read its load unready for `lasted`.
    pub(crate) fn wait_has_lasted(&mut self, lasted: Duration) {
        let wait = self.wait.as_mut().expect("a wait");
        let unready = wait.unready.as_mut().expect("its clock runs");
        unready.lasted = lasted;
    }

    pub(crate) fn wait_holders(&self) -> Vec<Holder> {
        let wait = self.wait.as_ref();
        wait.map(|wait| wait.holders.iter().copied().collect())
            .unwrap_or_default()
    }

    /// The seam and generation of the swap queued.
    pub(crate) fn queued(&self) -> Option<(u16, u64)> {
        self.queued.map(|swap| (swap.seam, swap.generation))
    }

    /// Stand a wait at `seam`, for a test no player walks through.
    pub(crate) fn stand_wait_at(&mut self, seam: u16) {
        self.wait = Some(SeamWait::open(
            seam,
            table::PrefetchReading::Loading,
            table::Holders::from([Holder::NotReady]),
            CrossingNames::default(),
            Instant::now(),
        ));
    }

    /// Queue the swap through `seam` to the load of `generation`, likewise.
    pub(crate) fn stand_swap(&mut self, seam: u16, generation: u64) {
        self.queued = Some(QueuedSwap { seam, generation });
    }

    /// No player waits and no swap is queued.
    pub(crate) fn clear_crossing(&mut self) {
        (self.wait, self.queued) = (None, None);
    }
}
