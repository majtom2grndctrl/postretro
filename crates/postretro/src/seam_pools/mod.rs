//! The running level's pool sizes around a seam: which compiled size its
//! streamed pools stand at while another level is held beside it, and when that
//! one is let go. The renderer's fit guard decides when each change may start.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

mod asks;
mod policy;
mod step;
mod turns;

use std::sync::Arc;

use postretro_render_cpu::seam_window::SeamWindow;

use crate::level_load::SeamLoad;
use crate::render::LevelSetId;

use asks::AskedPools;
pub(crate) use policy::Release;
use policy::{EntryWindow, ResizePolicy, Want};
use turns::{Family, Turns};

/// What every frame's step carries to the next.
#[derive(Debug, Default)]
pub(crate) struct SeamPools {
    running: Option<RunningPools>,
    held: Option<HeldLoad>,
    crossing: Crossing,
}

/// How far a crossing to the held level has come.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Crossing {
    /// An activated seam waits for the held level.
    pub(crate) wait_open: bool,
    /// The swap to it is queued.
    pub(crate) swap_queued: bool,
}

#[derive(Debug)]
struct RunningPools {
    set: LevelSetId,
    policy: ResizePolicy,
    /// The size its pools are on their way to.
    want: Want,
    turns: Turns,
    asked: AskedPools,
    /// The local eye's last cell, as of the last frame.
    local: Option<u32>,
    /// The families whose growths log no warning.
    quiet: [bool; Family::ALL.len()],
}

/// The load held beside the running level for one of its seams.
#[derive(Debug)]
struct HeldLoad {
    generation: u64,
    /// The running level's window at the seam.
    exit: Arc<SeamWindow>,
    set: Option<LevelSetId>,
    /// The load's own window there, once read and priced.
    entry: Option<Arc<SeamWindow>>,
    missing: bool,
    /// Its set has arrived: what it settles on may take its pools past its
    /// window, up to its whole map's size, and warns of nothing.
    quiet: bool,
}

impl RunningPools {
    /// For `held`, the load the level was until now, if it was held.
    fn new(set: LevelSetId, held: Option<HeldLoad>) -> Self {
        let quiet = held.as_ref().is_some_and(|held| held.quiet);
        let entered = held.and_then(|held| held.entry);
        Self {
            set,
            turns: Turns::of_level(entered.as_ref()),
            policy: ResizePolicy::of_level(entered),
            want: Want::AsTheyStand,
            asked: AskedPools::default(),
            local: None,
            // As the renderer was told; the next step says what holds now.
            quiet: [quiet; Family::ALL.len()],
        }
    }
}

impl HeldLoad {
    fn entry_window(&self) -> EntryWindow {
        match (&self.entry, self.missing) {
            (Some(_), _) => EntryWindow::Known,
            (None, true) => EntryWindow::Missing,
            (None, false) => EntryWindow::Unread,
        }
    }

    fn note_load(&mut self, load: &SeamLoad) {
        match load {
            SeamLoad::NoWindow => self.missing = true,
            SeamLoad::Windowed(load) => self.entry = Some(Arc::new(load.window.clone())),
        }
    }
}

impl SeamPools {
    /// The load of `generation` starts beside the running level, for the seam
    /// `exit` is that level's window at.
    pub(crate) fn hold(
        &mut self,
        running: Option<LevelSetId>,
        generation: u64,
        exit: Arc<SeamWindow>,
    ) {
        // The load it follows may be the level that runs by now.
        self.follow_running(running);
        self.held = Some(HeldLoad {
            generation,
            exit,
            set: None,
            entry: None,
            missing: false,
            quiet: false,
        });
    }

    // Nothing opens a wait or queues a swap to a held level yet.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set_crossing(&mut self, crossing: Crossing) {
        self.crossing = crossing;
    }

    /// A crossing waits for the held level, or its swap is queued.
    pub(crate) fn crosses(&self) -> bool {
        self.crossing.wait_open || self.crossing.swap_queued
    }

    /// A crossing waits for the held level.
    pub(crate) fn wait_open(&self) -> bool {
        self.crossing.wait_open
    }

    pub(crate) fn swap_queued(&self) -> bool {
        self.crossing.swap_queued
    }

    /// Whether any of the running level's streamed pools stand at a seam
    /// window's size, or are asked to shrink to it: from the first shrink's
    /// ask until every one is back at the size compiled for the whole map.
    pub(crate) fn at_window_size(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|pools| pools.turns.at_window_size())
    }

    /// A level that starts running after being held stands at its window's
    /// size; any other at its whole map's.
    fn follow_running(&mut self, set: Option<LevelSetId>) {
        if self.running.as_ref().map(|running| running.set) == set {
            return;
        }
        let held = self.held.take_if(|held| set.is_some() && held.set == set);
        self.running = set.map(|set| RunningPools::new(set, held));
    }
}
