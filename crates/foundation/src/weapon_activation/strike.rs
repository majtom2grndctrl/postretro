//! Compiled strikes and the fixed ticks one swing of each runs on.
//! See: context/lib/entity_model.md §Components (Weapon activations)
use super::{ACTIVATION_TICKS_PER_SECOND, ActivationLane};
use crate::{DescriptorError, KnockbackDescriptor, StrikeDescriptor, composed_duration_ms};
use std::sync::Arc;

/// Attack speed as a start declares it, in thousandths.
pub const UNIT_SPEED_THOUSANDTHS: u16 = 1000;
const SPEED_THOUSANDTHS_MIN: u16 = 100;
const SPEED_THOUSANDTHS_MAX: u16 = 10_000;

/// What a start says about the strike it begins: the speed its wielder latched
/// and the strike's index in the action. Both 0 when the start is no strike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeclaredStrike {
    pub speed_thousandths: u16,
    pub index: u8,
}

/// A strike's timing at speed 1, in whole milliseconds from its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrikeTiming {
    pub swing_ms: u32,
    pub window_ms: (u32, u32),
    pub chain_ms: Option<(u32, u32)>,
}

/// Tick offsets from the tick a swing began on. Both ends of each span count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StrikeTicks {
    pub window_first: u32,
    pub window_last: u32,
    /// The last tick the strike is live on.
    pub live_last: u32,
    pub chain: Option<ChainTicks>,
}

/// The ticks a press continues the combo on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChainTicks {
    pub opens: u32,
    pub last: u32,
}

impl StrikeTiming {
    /// A swing that is all window, for `length_ms` from its start: an NPC's on a
    /// clip moment with a span.
    pub fn open_for(length_ms: u32) -> Self {
        Self {
            swing_ms: length_ms,
            window_ms: (0, length_ms),
            chain_ms: None,
        }
    }

    /// The swing as another that starts `next_ms` after it leaves it.
    pub(super) fn cut_at(self, next_ms: u32) -> Self {
        let (start, end) = self.window_ms;
        Self {
            swing_ms: self.swing_ms.min(next_ms),
            window_ms: (start.min(next_ms), end.min(next_ms)),
            ..self
        }
    }

    /// The ticks a swing at this speed runs on. Tick `k` spans
    /// `[k, k + 1)` tick lengths, and a span is open on every tick it touches.
    /// `continues`: a later strike follows in the action; without one the chain
    /// is unread and the strike is live to the end of its swing.
    pub fn ticks(
        &self,
        speed_thousandths: u16,
        ticks_per_second: u32,
        continues: bool,
    ) -> StrikeTicks {
        let speed = f32::from(speed_thousandths) / f32::from(UNIT_SPEED_THOUSANDTHS);
        let compose = |ms| composed_duration_ms(ms, speed, u32::MAX);
        let tick_of = |ms| tick_of(ms, ticks_per_second);
        let window_ms = (compose(self.window_ms.0), compose(self.window_ms.1));
        let window_first = tick_of(window_ms.0);
        let window_last = tick_of(window_ms.1);
        let chain = self
            .chain_ms
            .filter(|_| continues)
            .map(|(start, end)| (compose(start), compose(end)));
        match chain {
            Some((start, end)) => {
                // The next strike never starts before the window has closed.
                let opens = tick_of(start).max(window_last + 1);
                StrikeTicks {
                    window_first,
                    window_last,
                    live_last: opens - 1,
                    // A window that outlasts the chain leaves no next strike.
                    chain: (window_ms.1 <= end).then(|| ChainTicks {
                        opens,
                        last: tick_of(end).max(opens),
                    }),
                }
            }
            None => {
                let swing_ticks = (u64::from(compose(self.swing_ms)) * u64::from(ticks_per_second))
                    .div_ceil(1000)
                    .min(1 << 30) as u32;
                StrikeTicks {
                    window_first,
                    window_last,
                    live_last: swing_ticks.saturating_sub(1).max(window_last),
                    chain: None,
                }
            }
        }
    }
}

/// The tick of a swing that `ms` falls on, the one it starts on being 0.
fn tick_of(ms: u32, ticks_per_second: u32) -> u32 {
    (u64::from(ms) * u64::from(ticks_per_second) / 1000).min(1 << 30) as u32
}

/// Whether a swing whose window opens `opens_ms` after it starts is sure to be
/// ended first by one starting `next` seconds after it. Both start on whole
/// ticks, so by the longest that gap can come to; and a window that opens on its
/// swing's own tick always hits. By attack speed 1: a faster swing may open
/// sooner by a tick.
pub fn never_opens_before(opens_ms: u32, next: f64) -> bool {
    /// Clip times are inexact: a whole tick stays one.
    const SLACK_TICKS: f64 = 1.0e-3;
    let opens = tick_of(opens_ms, ACTIVATION_TICKS_PER_SECOND);
    let gap = (next * f64::from(ACTIVATION_TICKS_PER_SECOND) - SLACK_TICKS).ceil();
    opens > 0 && gap <= f64::from(opens)
}

/// One installed strike. An omitted value inherits the weapon's.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledStrike {
    pub name: Arc<str>,
    pub arc_degrees: f32,
    pub reach: Option<f32>,
    pub damage: Option<f32>,
    pub damage_type: Option<Arc<str>>,
    pub knockback: Option<KnockbackDescriptor>,
    pub timing: StrikeTiming,
}

impl CompiledStrike {
    /// `path` names the step; `last`: no strike follows, so none needs a chain.
    pub fn compile(
        strike: &StrikeDescriptor,
        path: &str,
        last: bool,
    ) -> Result<Self, DescriptorError> {
        strike.validate(path)?;
        if strike.chain.is_none() && !last {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`{path}.chain` is required before a later strike (strike `{}`)",
                    strike.name
                ),
            });
        }
        let damage_type = strike
            .damage_type
            .as_ref()
            .map(|handle| handle.handle(&format!("{path}.damageType")))
            .transpose()
            .map_err(|reason| DescriptorError::InvalidShape { reason })?;
        Ok(Self {
            name: Arc::from(strike.name.as_str()),
            arc_degrees: strike.arc,
            reach: strike.reach,
            damage: strike.damage,
            damage_type: damage_type.map(|handle| Arc::from(handle.name())),
            knockback: strike.knockback,
            timing: StrikeTiming::authored(strike, last),
        })
    }
}

/// The strike an execution runs, latched whole at its start so nothing that
/// changes mid-swing moves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveStrike {
    pub index: u8,
    pub speed_thousandths: u16,
    pub ticks: StrikeTicks,
    /// Client tick the swing counts from: the start, or a charge's release.
    pub base_tick: u32,
    /// Start tick of the combo's first strike.
    pub combo_start: u32,
}

impl LiveStrike {
    /// What the start of this strike says of it.
    pub fn declared(self) -> DeclaredStrike {
        DeclaredStrike {
            speed_thousandths: self.speed_thousandths,
            index: self.index,
        }
    }

    /// First and last client tick the window is open on.
    pub fn window(&self) -> (u32, u32) {
        (
            self.base_tick.wrapping_add(self.ticks.window_first),
            self.base_tick.wrapping_add(self.ticks.window_last),
        )
    }
}

/// The memory a finished strike leaves: which strike a press inside its chain
/// is. It belongs to the action and mode that ran it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StrikeChain {
    pub lane: ActivationLane,
    pub mode: Option<u8>,
    pub next: u8,
    pub base_tick: u32,
    pub ticks: ChainTicks,
    pub combo_start: u32,
}

impl StrikeChain {
    /// The chain `strike` leaves, if a press can continue from it.
    pub fn after(strike: LiveStrike, lane: ActivationLane, mode: Option<u8>) -> Option<Self> {
        Some(Self {
            lane,
            mode,
            next: strike.index + 1,
            base_tick: strike.base_tick,
            ticks: strike.ticks.chain?,
            combo_start: strike.combo_start,
        })
    }

    /// Whether a start of `lane` in `mode` at client tick `start_tick` is this
    /// chain's next strike.
    pub fn continues(&self, lane: ActivationLane, mode: Option<u8>, start_tick: u32) -> bool {
        self.lane == lane
            && self.mode == mode
            && (self.ticks.opens..=self.ticks.last)
                .contains(&start_tick.wrapping_sub(self.base_tick))
    }
}

/// Whether a refused start at `refused_tick` ends the combo that began at
/// `combo_start`. A refusal reaches a client late, by when it may have begun a
/// newer combo, which it leaves alone. Both peers ask this.
pub fn refusal_ends_combo(refused_tick: u32, combo_start: u32) -> bool {
    refused_tick.wrapping_sub(combo_start) as i32 >= 0
}

/// A strike's recovery at `speed_thousandths`; at speed 1, as authored.
pub fn composed_recovery_ms(recovery_ms: f32, speed_thousandths: u16) -> f32 {
    if speed_thousandths == UNIT_SPEED_THOUSANDTHS {
        return recovery_ms;
    }
    let speed = f32::from(speed_thousandths) / f32::from(UNIT_SPEED_THOUSANDTHS);
    composed_duration_ms(recovery_ms.round() as u32, speed, u32::MAX) as f32
}

/// A wielder's attack speed as its starts declare it.
pub fn attack_speed_thousandths(speed: f32) -> u16 {
    let thousandths = (speed * f32::from(UNIT_SPEED_THOUSANDTHS)).round();
    clamp_speed_thousandths(thousandths as u16)
}

/// A declared speed held to the range `weaponSpeed` accepts.
pub fn clamp_speed_thousandths(declared: u16) -> u16 {
    declared.clamp(SPEED_THOUSANDTHS_MIN, SPEED_THOUSANDTHS_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(swing: u32, window: (u32, u32), chain: Option<(u32, u32)>) -> StrikeTiming {
        StrikeTiming {
            swing_ms: swing,
            window_ms: window,
            chain_ms: chain,
        }
    }

    fn at(timing: StrikeTiming, rate: u32) -> StrikeTicks {
        timing.ticks(UNIT_SPEED_THOUSANDTHS, rate, true)
    }

    #[test]
    fn a_span_is_open_on_every_tick_it_touches() {
        // 120..200 ms: ticks of 33.3, 16.7 and 4.17 ms.
        let slash = timing(400, (120, 200), Some((260, 650)));
        let windows = [30, 60, 240].map(|rate| {
            let ticks = at(slash, rate);
            (ticks.window_first, ticks.window_last)
        });
        assert_eq!(windows, [(3, 6), (7, 12), (28, 48)]);
        // Between two ticks, and no length at all: the tick holding its start.
        let point = at(timing(400, (20, 21), None), 60);
        assert_eq!((point.window_first, point.window_last), (1, 1));
        let start = at(timing(0, (0, 0), None), 60);
        assert_eq!((start.window_first, start.window_last), (0, 0));
        assert_eq!(
            start.live_last, 0,
            "a strike of no length ends as it starts"
        );
    }

    #[test]
    fn a_strike_is_live_until_its_chain_opens_and_its_window_has_closed() {
        let ticks = at(timing(400, (120, 200), Some((260, 650))), 60);
        assert_eq!(ticks.live_last, 14);
        assert_eq!(
            ticks.chain,
            Some(ChainTicks {
                opens: 15,
                last: 39
            })
        );
        // Chain and window share a tick: the window finishes first.
        let touching = at(timing(400, (120, 200), Some((200, 650))), 60);
        assert_eq!(touching.live_last, touching.window_last);
        assert_eq!(touching.chain.unwrap().opens, touching.window_last + 1);
        // An action's last strike reads no chain and runs its whole swing.
        let last = timing(400, (120, 200), Some((260, 650))).ticks(1000, 60, false);
        assert_eq!((last.live_last, last.chain), (23, None));
    }

    #[test]
    fn a_chain_shorter_than_a_tick_opens_on_one() {
        for rate in [30, 60, 240] {
            let chain = at(timing(400, (0, 100), Some((261, 262))), rate)
                .chain
                .unwrap();
            assert_eq!(chain.opens, chain.last, "{rate} Hz");
        }
    }

    #[test]
    fn a_window_that_outlasts_its_chain_leaves_no_next_strike() {
        // Only a clip's span can do this; authored numbers fail load.
        let ticks = at(timing(400, (120, 700), Some((260, 650))), 60);
        assert_eq!(ticks.chain, None);
        assert_eq!(ticks.live_last, ticks.window_last);
    }

    #[test]
    fn speed_divides_each_baseline_on_its_own() {
        let slash = timing(400, (120, 200), Some((260, 650)));
        // 60, 100, 130 and 325 ms.
        let fast = slash.ticks(2000, 60, true);
        assert_eq!((fast.window_first, fast.window_last), (3, 6));
        assert_eq!(fast.chain, Some(ChainTicks { opens: 7, last: 19 }));
        // 240, 400, 520 and 1300 ms.
        let slow = slash.ticks(500, 60, true);
        assert_eq!((slow.window_first, slow.window_last), (14, 24));
        assert_eq!(
            slow.chain,
            Some(ChainTicks {
                opens: 31,
                last: 78
            })
        );
        assert_eq!(clamp_speed_thousandths(0), 100);
        assert_eq!(clamp_speed_thousandths(u16::MAX), 10_000);
    }

    #[test]
    fn a_chain_belongs_to_its_action_and_mode_across_the_tick_wrap() {
        let strike = LiveStrike {
            index: 0,
            speed_thousandths: 1000,
            ticks: at(timing(400, (120, 200), Some((260, 650))), 60),
            base_tick: u32::MAX - 5,
            combo_start: u32::MAX - 5,
        };
        let chain = StrikeChain::after(strike, ActivationLane::Primary, Some(1)).unwrap();
        let from_base = |offset| strike.base_tick.wrapping_add(offset);
        let primary = |offset| chain.continues(ActivationLane::Primary, Some(1), from_base(offset));
        assert_eq!([14, 15, 39, 40].map(primary), [false, true, true, false]);
        assert!(!chain.continues(ActivationLane::Secondary, Some(1), from_base(20)));
        assert!(!chain.continues(ActivationLane::Primary, None, from_base(20)));

        assert!(refusal_ends_combo(from_base(20), strike.combo_start));
        assert!(refusal_ends_combo(strike.combo_start, strike.combo_start));
        assert!(!refusal_ends_combo(
            strike.combo_start.wrapping_sub(1),
            strike.combo_start
        ));
    }
}
