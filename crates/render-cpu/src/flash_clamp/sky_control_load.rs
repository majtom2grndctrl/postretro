// What each sky control may switch in a second: a budget on every layer it touches, and one of its own.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use postretro_level_format::sky::{SkyLayer, SkyLayerKind, SkySection};

use super::sky_control_travel::Passes;
use super::sky_layer_limits::{BUDGET, LayerLimits, STREAK_SWITCHES, Share};

/// What a stutter switches on a texel one pass: off, then relit and off twice.
pub(super) const STUTTER_SWITCHES: u32 = 5;
/// A streak that lights its cloud: that light rises and falls too, and one
/// texel may show both.
pub(super) const LIT_STREAK_SWITCHES: u32 = 2 * STREAK_SWITCHES;

/// A pass or a streak needs room in every budget it spends from.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Load {
    /// Its stutters cut on every layer: beside a streak there is no room for
    /// one.
    pub(super) cuts: bool,
    /// Its streaks may light their cloud. Not where it changes that cloud too.
    pub(super) lights: bool,
    /// Some streak of its has no room beside its other work: none is drawn.
    pub(super) draws_streaks: bool,
    budgets: Vec<Budget>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Budget {
    /// What one pass costs here without a stutter; 0 where none does.
    pass: u32,
    /// Streaks spend from it.
    streaks: bool,
    /// A pass that stutters stutters here.
    stutters: bool,
    room: u32,
}

impl Load {
    /// Every control of the level, in the order its section lists them.
    pub(super) fn of_level(section: &SkySection) -> Vec<Self> {
        (0..section.controls.len())
            .map(|control| Self::of(section, control))
            .collect()
    }

    fn of(section: &SkySection, control: usize) -> Self {
        let mut touched: Vec<(&SkyLayer, LayerLimits, Share)> = Vec::new();
        for sky in &section.skies {
            for layer in &sky.layers {
                let limits = LayerLimits::of(sky, layer);
                let share = Share::of(sky, layer, control, limits.whole);
                if share.turns > 0 || share.streaks {
                    touched.push((layer, limits, share));
                }
            }
        }
        let drives = touched.iter().any(|(.., share)| share.turns > 0);
        let streaks = touched.iter().any(|(.., share)| share.streaks);
        let is_mixed = drives && streaks;
        let own = |pass, streaks| Budget {
            pass,
            streaks,
            stutters: false,
            room: BUDGET,
        };
        // The control's own: one where it drives both, however far apart.
        let mut budgets = if is_mixed {
            vec![own(1, true)]
        } else {
            vec![own(1, false), own(0, true)]
        };
        budgets.extend(touched.iter().map(|(_, limits, share)| Budget {
            pass: share.pass_on(limits),
            streaks: share.streaks,
            stutters: !is_mixed && share.stutters_on(limits),
            room: share.room_on(limits),
        }));
        let mut struck = touched.iter().filter(|(layer, _, share)| {
            share.streaks && matches!(layer.kind, SkyLayerKind::Overhead { .. })
        });
        Self {
            cuts: is_mixed,
            lights: struck.all(|(.., share)| share.turns == 0),
            draws_streaks: touched.iter().all(|(.., share)| share.draws_streaks()),
            budgets,
        }
    }

    pub(super) fn stutters(&self) -> bool {
        self.budgets.iter().any(|budget| budget.stutters)
    }

    /// Whether every layer it drives has room for one more pass, which costs
    /// `switches` where it stutters. `streaks` is what its streaks have spent.
    pub(super) fn takes_pass(&self, passes: &Passes, switches: u32, streaks: u32) -> bool {
        self.budgets
            .iter()
            .filter(|budget| budget.pass > 0)
            .all(|budget| {
                let (spent, more) = if budget.stutters {
                    (passes.spent(), switches)
                } else {
                    (budget.pass * passes.count(), budget.pass)
                };
                let streaks = if budget.streaks { streaks } else { 0 };
                spent + more + streaks <= budget.room
            })
    }

    /// Whether its streaks may spend `streaks` in this second, beside `passes`
    /// and one pass more: the streak gives way, never the value.
    pub(super) fn takes_streaks(&self, passes: &Passes, streaks: u32) -> bool {
        let mut struck = self.budgets.iter().filter(|budget| budget.streaks);
        self.draws_streaks
            && struck.all(|budget| budget.pass * (passes.count() + 1) + streaks <= budget.room)
    }
}

#[cfg(test)]
#[path = "sky_control_load_tests.rs"]
mod tests;
