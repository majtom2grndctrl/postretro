//! What size the running level's streamed pools should stand at, and when the
//! level held beside it is let go. A pure function of which compiled cell set
//! each player's eye is in: nothing here reads a distance, a time or what
//! either level demands, and it decides no order between them.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use std::sync::Arc;

use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_format::sh_pool_size::ShPoolBound;
use postretro_render_cpu::seam_window::SeamWindow;

use crate::seam_transition::{EyeCells, Viewer};

/// What is known of the held level's own window at the seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryWindow {
    /// Its file is still being read.
    Unread,
    /// It has none, so nothing bounds the pools it would make.
    Missing,
    /// It has one, and its load is priced.
    Known,
}

/// The level held beside the running one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeldLevel<'a> {
    /// The running level's window at the seam it is held for.
    pub(crate) exit: &'a Arc<SeamWindow>,
    pub(crate) entry: EntryWindow,
}

/// What growths the running level's demand needed left its pools at, as the
/// pools count themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NeedReached {
    pub(crate) lightmap: PerPool<u32>,
    pub(crate) sh: Option<ShPoolBound>,
}

/// One frame's facts.
#[derive(Debug)]
pub(crate) struct Facts<'a> {
    pub(crate) eyes: &'a EyeCells,
    /// `None` too once a load failed, a superseding one among them.
    pub(crate) held: Option<HeldLevel<'a>>,
    /// Another seam's level takes the held one's place at the next redraw.
    pub(crate) superseded: bool,
    /// Growths that landed since the last frame, in pools that stood below the
    /// whole map's size, their family's shrink over or not.
    pub(crate) grown: NeedReached,
    /// A crossing waits for the held level, or goes on with it behind a loading
    /// screen at the next redraw.
    pub(crate) wait_open: bool,
    /// The swap to the held level is queued.
    pub(crate) swap_queued: bool,
}

/// A window's size for the pools, raised to what a need took them past it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowSize {
    pub(crate) window: Arc<SeamWindow>,
    pub(crate) least: NeedReached,
}

/// The size the running level's pools should stand at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Want {
    /// Wherever they stand: no change starts.
    AsTheyStand,
    /// The bound compiled for the level's whole map.
    WholeMap,
    Window(WindowSize),
}

/// Why the held level is let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Release {
    /// No player's eye is in the window it is held for.
    WindowEmpty,
    /// It has no window at the seam.
    NoEntryWindow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Decision {
    pub(crate) want: Want,
    pub(crate) release: Option<Release>,
}

/// What the policy remembers of the running level.
#[derive(Debug, Default)]
pub(crate) struct ResizePolicy {
    /// The window the running level was entered at, until the local eye leaves
    /// its region.
    entered: Option<Arc<SeamWindow>>,
    raised: Option<Raised>,
}

/// What needs took the pools to while a level was held at `exit`. It outlives
/// a level a need released, so the one held next undoes no growth.
#[derive(Debug)]
struct Raised {
    exit: Arc<SeamWindow>,
    least: NeedReached,
}

impl ResizePolicy {
    /// For a level that just started running; `entered` is the window its
    /// pools were first sized for.
    pub(crate) fn of_level(entered: Option<Arc<SeamWindow>>) -> Self {
        Self {
            entered,
            ..Self::default()
        }
    }

    pub(crate) fn step(&mut self, facts: &Facts<'_>) -> Decision {
        let release = facts.held.and_then(|held| releases(held, facts));
        self.follow_needs(facts, release);
        Decision {
            want: self.want(facts),
            release,
        }
    }

    fn follow_needs(&mut self, facts: &Facts<'_>, release: Option<Release>) {
        match facts.held {
            Some(held) => {
                let raised = self.raised.get_or_insert_with(|| Raised {
                    exit: Arc::clone(held.exit),
                    least: NeedReached::default(),
                });
                raised.exit = Arc::clone(held.exit);
            }
            None => {
                let ends = self
                    .raised
                    .as_ref()
                    .is_some_and(|raised| !facts.eyes.any_in(&raised.exit.cells.window));
                if ends {
                    self.raised = None;
                }
            }
        }
        if let Some(raised) = &mut self.raised {
            raised.least.raise(&facts.grown);
        }
        if release == Some(Release::WindowEmpty) {
            self.raised = None;
        }
    }

    fn want(&mut self, facts: &Facts<'_>) -> Want {
        // A regrow would only be taken back for the next one.
        if facts.held.is_some() && facts.superseded {
            return Want::AsTheyStand;
        }
        let local = facts.eyes.of(Viewer::Local);
        let in_region = |window: &SeamWindow| local.is_some_and(|c| window.cells.in_region(c));
        if let Some(held) = facts.held.filter(|held| in_region(held.exit)) {
            return match held.entry {
                // No regrow either: it may follow a level held at another
                // seam, whose window the pools go on from.
                EntryWindow::Unread => Want::AsTheyStand,
                EntryWindow::Missing => Want::WholeMap,
                EntryWindow::Known => {
                    self.entered.take_if(|entered| entered != held.exit);
                    Want::Window(WindowSize {
                        window: Arc::clone(held.exit),
                        least: self
                            .raised
                            .as_ref()
                            .map(|raised| raised.least.clone())
                            .unwrap_or_default(),
                    })
                }
            };
        }
        self.entered
            .take_if(|entered| local.is_some_and(|cell| !entered.cells.in_region(cell)));
        match &self.entered {
            Some(_) => Want::AsTheyStand,
            None => Want::WholeMap,
        }
    }
}

fn releases(held: HeldLevel<'_>, facts: &Facts<'_>) -> Option<Release> {
    if held.entry == EntryWindow::Missing {
        return Some(Release::NoEntryWindow);
    }
    let watched = facts.eyes.any_in(&held.exit.cells.window);
    let kept = facts.wait_open || facts.swap_queued || watched;
    (!kept).then_some(Release::WindowEmpty)
}

impl NeedReached {
    fn raise(&mut self, grown: &Self) {
        self.lightmap = PerPool::from_fn(|kind| self.lightmap[kind].max(grown.lightmap[kind]));
        let Some(grown) = &grown.sh else {
            return;
        };
        let sh = self.sh.get_or_insert_default();
        sh.dense_slots = sh.dense_slots.max(grown.dense_slots);
        for (&family, &(entries, tiles)) in &grown.sparse {
            let least = sh.sparse.entry(family).or_default();
            *least = (least.0.max(entries), least.1.max(tiles));
        }
    }
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
