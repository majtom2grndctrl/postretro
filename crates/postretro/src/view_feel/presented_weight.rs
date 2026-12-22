// Render-side timing of a presented 0..=1 weight: how it follows a live source,
// releases when the source ends, and holds on a zero-length frame.
// See: context/lib/movement.md §1

/// Shortest ease back to neutral, seconds, after a source ends with weight
/// left.
pub(crate) const MIN_RELEASE_S: f32 = 0.1;

/// Progress drop, as a share of the cycle, that reads as a new cycle rather
/// than a reconcile nudging the current one.
pub(crate) const RESTART_PROGRESS_DROP: f32 = 0.05;

pub(crate) fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What a source asks for this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LiveWeight {
    pub(crate) weight: f32,
    /// How long a release from this source runs, seconds.
    pub(crate) release_s: f32,
}

/// One frame's weights, before any view-feel scale. `live` and `release` let a
/// caller blend two value sets by their own weights.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WeightFrame {
    /// What this frame shows: the larger of `live` and `release`, or last
    /// frame's weight on a `hold`.
    pub(crate) presented: f32,
    pub(crate) live: f32,
    pub(crate) release: f32,
    /// A zero-length frame: everything presented holds.
    pub(crate) hold: bool,
}

/// A weight that never steps when its source ends. The caller owns the source
/// and says when it ended early; a source that ran out just stops, with no
/// release.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct PresentedWeight {
    /// Weight presented last frame.
    presented: f32,
    /// The weight a release started from, and how long it has run.
    release_from: f32,
    release_elapsed_s: f32,
    /// How long that release runs, fixed as it begins: a source that starts
    /// meanwhile, or after it is over, must not move it along its ease.
    release_s: f32,
    /// How long a release from the latest live source would run.
    live_release_s: f32,
}

impl PresentedWeight {
    pub(crate) fn presented(&self) -> f32 {
        self.presented
    }

    /// Ease the weight last presented back to 0, counting from this frame, over
    /// the `release_s` of the source that was live last.
    pub(crate) fn begin_release(&mut self) {
        self.release_from = self.presented;
        self.release_elapsed_s = 0.0;
        self.release_s = self.live_release_s;
    }

    /// The weight last presented, for a source that starts from it. Ends any
    /// release, which that source now carries on from.
    pub(crate) fn take_over(&mut self) -> f32 {
        self.release_from = 0.0;
        self.presented
    }

    /// Let go of everything: the next frame starts from neutral.
    pub(crate) fn rest(&mut self) {
        *self = Self::default();
    }

    /// The source moved under the weight. [`Self::follow_handover`] eases from
    /// the weight last presented onto it over `over_s`, counting from this
    /// frame.
    pub(crate) fn begin_handover(&mut self, over_s: f32) {
        self.begin_release();
        self.release_s = over_s;
    }

    /// Advance by one frame toward `target`, exactly on it once the latest
    /// handover has run. Unlike [`Self::follow`], which presents the larger of
    /// two overlapping weights, a handover leaves one value for another, so it
    /// never dips between two equal ones.
    pub(crate) fn follow_handover(&mut self, target: f32, frame_dt: f32) -> f32 {
        let frame_dt = frame_dt.max(0.0);
        self.release_elapsed_s += frame_dt;
        let share = if self.release_elapsed_s < self.release_s {
            smoothstep(self.release_elapsed_s / self.release_s)
        } else {
            1.0
        };
        if frame_dt > 0.0 {
            self.presented = self.release_from * (1.0 - share) + target * share;
        }
        self.presented
    }

    /// Advance by one frame. A release and a live source overlapping present
    /// the larger weight.
    pub(crate) fn follow(&mut self, live: Option<LiveWeight>, frame_dt: f32) -> WeightFrame {
        if let Some(live) = live {
            self.live_release_s = live.release_s;
        }
        let frame_dt = frame_dt.max(0.0);
        self.release_elapsed_s += frame_dt;
        let release = if self.release_s > 0.0 {
            self.release_from * (1.0 - smoothstep(self.release_elapsed_s / self.release_s))
        } else {
            0.0
        };
        let live = live.map_or(0.0, |live| live.weight);
        let hold = frame_dt == 0.0;
        if !hold {
            self.presented = live.max(release);
        }
        WeightFrame {
            presented: self.presented,
            live,
            release,
            hold,
        }
    }
}

/// Shares of a cycle spent easing in and out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EaseShares {
    pub(crate) ease_in: f32,
    pub(crate) ease_out: f32,
}

impl EaseShares {
    /// Weight at `progress`: up over the first `ease_in` share, held, down over
    /// the last `ease_out` share to exactly 0 at the end. Both ramps are
    /// smoothsteps, so the weight starts and settles with no velocity step. A
    /// zero `ease_in` starts at full weight; a zero `ease_out` holds full
    /// weight to the end, and the release that follows eases it back.
    pub(crate) fn envelope(self, progress: f32) -> f32 {
        let up = if self.ease_in > 0.0 {
            smoothstep(progress / self.ease_in)
        } else {
            1.0
        };
        let down = if self.ease_out > 0.0 {
            smoothstep((1.0 - progress) / self.ease_out)
        } else {
            1.0
        };
        up.min(down)
    }
}

/// A timed cycle as this frame presents it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Cycle {
    /// Presented share of the cycle, 0..=1.
    pub(crate) progress: f32,
    pub(crate) length_s: f32,
    pub(crate) shares: EaseShares,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CycleFrame {
    pub(crate) weight: WeightFrame,
    /// The weight started following a cycle this frame.
    pub(crate) joined: bool,
    /// A release began this frame, from the weight last presented.
    pub(crate) released: bool,
}

/// A weight shaped by a cycle's own progress, so it tracks the cycle itself
/// rather than a timer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct CycleWeight {
    weight: PresentedWeight,
    /// Progress last frame, while a cycle runs.
    progress: Option<f32>,
    /// Share of the ramp onto this cycle that has run. A share, not a time, so
    /// a cycle whose length is still being measured changes the ramp's speed
    /// and never its position.
    join_share: f32,
}

impl CycleWeight {
    /// Advance by one frame.
    ///
    /// A cycle the weight was not following eases in from neutral over the
    /// cycle's time × `ease_in`: one that starts, one that appears already in
    /// progress, or a rewind past [`RESTART_PROGRESS_DROP`] read as a new one.
    /// The ramp counts this frame, so it never holds back a cycle that started
    /// this frame. A cycle that ends or rewinds releases over its time ×
    /// `ease_out`, at least [`MIN_RELEASE_S`]. A zero-length frame still marks
    /// a join or a release, but holds the weight.
    pub(crate) fn advance(&mut self, cycle: Option<Cycle>, frame_dt: f32) -> CycleFrame {
        let rewound = match (cycle, self.progress) {
            (Some(cycle), Some(last)) => cycle.progress < last - RESTART_PROGRESS_DROP,
            _ => false,
        };
        let joined = rewound || (cycle.is_some() && self.progress.is_none());
        let released = rewound || (cycle.is_none() && self.progress.is_some());
        if released {
            self.weight.begin_release();
        }
        if joined {
            self.join_share = 0.0;
        }
        self.progress = cycle.map(|cycle| cycle.progress);
        let live = cycle.map(|cycle| {
            let ease_in_s = cycle.length_s * cycle.shares.ease_in;
            self.join_share = if ease_in_s > 0.0 {
                self.join_share + frame_dt.max(0.0) / ease_in_s
            } else {
                1.0
            };
            LiveWeight {
                weight: cycle
                    .shares
                    .envelope(cycle.progress)
                    .min(smoothstep(self.join_share)),
                release_s: (cycle.length_s * cycle.shares.ease_out).max(MIN_RELEASE_S),
            }
        });
        CycleFrame {
            weight: self.weight.follow(live, frame_dt),
            joined,
            released,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    fn live(weight: f32) -> Option<LiveWeight> {
        Some(LiveWeight {
            weight,
            release_s: MIN_RELEASE_S,
        })
    }

    #[test]
    fn presented_weight_releases_only_when_told_to() {
        let mut ran_out = PresentedWeight::default();
        ran_out.follow(live(0.8), FRAME);
        let mut ended_early = ran_out;

        assert_eq!(ran_out.follow(None, FRAME).presented, 0.0);

        ended_early.begin_release();
        let first = ended_early.follow(None, FRAME).presented;
        assert!(first < 0.8 && first > 0.7, "one frame into a 0.1 s ease");
        let last = (0..6)
            .map(|_| ended_early.follow(None, FRAME).presented)
            .last();
        assert_eq!(last, Some(0.0));
    }

    #[test]
    fn a_release_keeps_its_own_length_under_a_cycle_of_another() {
        let cycle = |length_s: f32, progress: f32| {
            Some(Cycle {
                progress,
                length_s,
                shares: EaseShares {
                    ease_in: 0.2,
                    ease_out: 0.2,
                },
            })
        };
        for (ended_s, next_s) in [(0.5, 2.5), (2.5, 0.5)] {
            let mut alone = CycleWeight::default();
            for frame in 0..60 {
                alone.advance(cycle(ended_s, frame as f32 / 120.0), FRAME);
            }
            assert_eq!(alone.weight.presented(), 1.0);
            alone.advance(None, FRAME);
            // Joined inside both releases, and once the quick one is over but
            // the slow one would still be running.
            for joined_at in [1, 3, 8] {
                let mut alone = alone;
                for _ in 0..joined_at {
                    alone.advance(None, FRAME);
                }
                let mut joined = alone;
                for frame in 0..60 {
                    let next = cycle(next_s, frame as f32 * FRAME / next_s.max(1.0));
                    let released = alone.advance(None, FRAME).weight.release;
                    assert_eq!(
                        joined.advance(next, FRAME).weight.release,
                        released,
                        "{ended_s} s then {next_s} s, joined at {joined_at}, frame {frame}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_handover_leaves_one_value_for_another_and_holds_between_equal_ones() {
        let mut weight = PresentedWeight::default();
        assert_eq!(weight.follow_handover(0.8, FRAME), 0.8, "none running");

        weight.begin_handover(0.1);
        assert_eq!(weight.follow_handover(0.2, 0.0), 0.8, "holds in no time");
        assert!((weight.follow_handover(0.2, 0.05) - 0.5).abs() < 1.0e-6);
        assert_eq!(weight.follow_handover(0.2, 0.051), 0.2);

        weight.begin_handover(0.1);
        assert!((weight.follow_handover(0.2, 0.05) - 0.2).abs() < 1.0e-6);

        weight.begin_handover(0.0);
        assert_eq!(weight.follow_handover(1.0, FRAME), 1.0, "no time to take");
        weight.rest();
        assert_eq!(weight, PresentedWeight::default());
    }

    #[test]
    fn taking_over_ends_the_release_it_starts_from() {
        let mut weight = PresentedWeight::default();
        weight.follow(live(1.0), FRAME);
        weight.begin_release();
        let released = weight.follow(None, FRAME * 2.0).presented;
        assert!(released > 0.0 && released < 1.0);

        assert_eq!(weight.take_over(), released);
        let frame = weight.follow(live(released), FRAME);
        assert_eq!((frame.presented, frame.release), (released, 0.0));
        assert_eq!(weight.follow(None, FRAME).presented, 0.0);
    }
}
