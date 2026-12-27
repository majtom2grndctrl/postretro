// How the flash limiter holds one sky layer, from its blinks and everything a control does to its texels.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

//! Costs are turns of a texel's light, brighter to darker or back: two make a
//! flash. Each layer has a second's budget of them for each control, less what
//! its own blinks take.

use postretro_level_format::sky::bounds::SHORTEST_BLINK_SECONDS;
use postretro_level_format::sky::{SkyHelper, SkyHelperRule, SkyLayer, SkyRecord, SkyTransition};

use super::value::{FLASH_MAX_TRANSITIONS, FLASH_WINDOW_SECONDS};

pub(super) const BUDGET: u32 = FLASH_MAX_TRANSITIONS as u32;
/// A streak lights a texel once and puts it out.
pub(super) const STREAK_SWITCHES: u32 = 2;

/// What the limiter changes on a layer for as long as it is on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LayerLimits {
    /// Its blinks leave no room for a stutter: that switches as a cut does.
    pub(crate) cuts: bool,
    /// Its blinks hold still: with them running, some control would have no
    /// room on it at all.
    pub(crate) steady: bool,
    /// Soft texels leave whole. Thinned, one's paint goes before its glow, a
    /// turn that quick blinks leave no room for.
    pub(crate) whole: bool,
    /// The most times its blinks switch a texel in a second.
    edges: u32,
}

impl LayerLimits {
    pub(crate) fn of(sky: &SkyRecord, layer: &SkyLayer) -> Self {
        let edges = helpers(layer).map(blink_edges).sum();
        let fades = layer.visible.iter().any(|helper| driver(helper).is_some());
        let whole = edges > 1 && layer.glow_image.is_some() && fades;
        let drivers = helpers(layer).filter_map(driver);
        let shares: Vec<Share> = drivers
            .chain(sky.city_glow_strength.control)
            .map(|control| Share::of(sky, layer, usize::from(control), whole))
            .collect();
        let steady = shares.iter().any(|share| !share.fits(edges));
        let edges = if steady { 0 } else { edges };
        Self {
            cuts: shares
                .iter()
                .any(|share| share.asks && !share.may_stutter(edges)),
            steady,
            whole,
            edges,
        }
    }
}

/// What one control does to the worst texel of one layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Share {
    /// Turns of its light in one pass of the control with no stutter and
    /// nothing else there, 0 where it drives none.
    pub(super) turns: u32,
    /// The control's streaks cross it.
    pub(super) streaks: bool,
    /// The control's stutter is on it.
    asks: bool,
}

impl Share {
    pub(super) fn of(sky: &SkyRecord, layer: &SkyLayer, control: usize, whole: bool) -> Self {
        let is_it = |driver: u8| usize::from(driver) == control;
        let drives = |helper: &SkyHelper| match helper.rule {
            SkyHelperRule::DrivenBy { control, .. } => is_it(control),
            _ => false,
        };
        let number = sky.city_glow_strength;
        let city = (number.control.is_some_and(is_it) && number.from != number.to)
            .then_some(number.from < number.to);
        Self {
            turns: turns_a_pass(
                layer.glow.iter().any(drives),
                layer.visible.iter().any(drives),
                city,
                layer.glow_image.is_some() && !whole,
            ),
            streaks: helpers(layer).any(|helper| match helper.rule {
                SkyHelperRule::Streak { control, .. } => is_it(control),
                _ => false,
            }),
            asks: helpers(layer).any(|helper| match helper.rule {
                SkyHelperRule::DrivenBy {
                    control,
                    transition: SkyTransition::Stutter,
                } => is_it(control),
                _ => false,
            }),
        }
    }

    pub(super) fn pass_on(&self, limits: &LayerLimits) -> u32 {
        self.pass(limits.edges)
    }

    pub(super) fn room_on(&self, limits: &LayerLimits) -> u32 {
        self.room(limits.edges)
    }

    pub(super) fn stutters_on(&self, limits: &LayerLimits) -> bool {
        self.asks && !limits.cuts
    }

    /// Whether its streaks have room beside the value's way there and back,
    /// which comes with every one.
    pub(super) fn draws_streaks(&self) -> bool {
        !self.streaks || self.whole_play(0) <= BUDGET
    }

    fn whole_play(&self, edges: u32) -> u32 {
        2 * self.pass(edges) + STREAK_SWITCHES
    }

    /// What a pass costs beside `edges`. A pass may change light smoothly, and
    /// then a streak or a quick blink that crosses it breaks it into one turn
    /// more.
    fn pass(&self, edges: u32) -> u32 {
        if edges > 1 {
            2 * self.turns
        } else if self.streaks && self.turns == 1 {
            2
        } else {
            self.turns
        }
    }

    /// What `edges` leave of the budget. A lone slow blink is let by where the
    /// control turns the light once a pass, so that stutters keep beside it.
    fn room(&self, edges: u32) -> u32 {
        if edges == 1 && self.turns <= 1 {
            BUDGET
        } else {
            BUDGET.saturating_sub(edges)
        }
    }

    fn fits(&self, edges: u32) -> bool {
        let room = self.room(edges);
        let plays = self.streaks && self.draws_streaks();
        self.pass(edges) <= room && (!plays || self.whole_play(edges) <= room)
    }

    fn may_stutter(&self, edges: u32) -> bool {
        self.pass(edges) == 1 && self.room(edges) == BUDGET
    }
}

fn helpers(layer: &SkyLayer) -> impl Iterator<Item = &SkyHelper> {
    layer.glow.iter().chain(&layer.visible)
}

fn driver(helper: &SkyHelper) -> Option<u8> {
    match helper.rule {
        SkyHelperRule::DrivenBy { control, .. } | SkyHelperRule::Streak { control, .. } => {
            Some(control)
        }
        SkyHelperRule::Blink { .. } => None,
    }
}

/// How often one pass of a control may turn a texel's light, with no stutter.
/// `glow` puts it out; `visible` shows what is behind, which may be brighter;
/// `city` is the city glow on it, `true` where that falls with the control.
/// Two that pull apart make a turn before and a turn after the steeper one. A
/// `thinned` texel's paint has gone before its glow image has.
fn turns_a_pass(glow: bool, visible: bool, city: Option<bool>, thinned: bool) -> u32 {
    match (glow, visible, city) {
        (false, false, None) => 0,
        (true, false, None | Some(true)) | (false, false, Some(_)) => 1,
        (false, true, None) => 1 + u32::from(thinned),
        (true, true, Some(_)) => 5,
        _ => 3,
    }
}

/// The most times a blink switches a texel within a second.
fn blink_edges(helper: &SkyHelper) -> u32 {
    let SkyHelperRule::Blink { seconds, share } = helper.rule else {
        return 0;
    };
    let seconds = seconds.max(SHORTEST_BLINK_SECONDS);
    if seconds * share.min(1.0 - share) > FLASH_WINDOW_SECONDS {
        return 1;
    }
    2 * (FLASH_WINDOW_SECONDS / seconds).ceil() as u32
}

#[cfg(test)]
#[path = "sky_layer_limits_tests.rs"]
mod tests;
