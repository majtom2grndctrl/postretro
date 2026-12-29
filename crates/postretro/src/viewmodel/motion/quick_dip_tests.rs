// Tests: the weapon in hand going down for the quick-melee weapon and coming back.

use postretro_entities::{EntityRegistry, Transform};

use super::*;

const TICK: f32 = 1.0 / 60.0;
const LENGTH_S: f32 = 0.4;
const SHARES: EaseShares = EaseShares {
    ease_in: 0.3,
    ease_out: 0.4,
};

struct Run {
    dip: QuickDip,
    weapon: EntityId,
    shares: Option<EaseShares>,
}

impl Run {
    fn new() -> Self {
        Self {
            dip: QuickDip::default(),
            weapon: EntityRegistry::new().spawn(Transform::default()),
            shares: Some(SHARES),
        }
    }

    fn frame(&mut self, quick: Option<QuickInView>) -> f32 {
        let clock = FrameClock {
            frame_dt: TICK,
            tick_dt: TICK,
            alpha: 0.0,
            ticks: 1,
        };
        self.dip.advance(quick, self.shares, clock)
    }

    fn at(&mut self, seconds: f32, charges: bool) -> f32 {
        let quick = QuickInView {
            weapon: self.weapon,
            progress: (seconds / LENGTH_S).min(1.0),
            length_s: LENGTH_S,
            charges,
            bare_strikes: 0,
        };
        self.frame(Some(quick))
    }

    /// Its first `ticks` ticks.
    fn swing(&mut self, ticks: u32) -> Vec<f32> {
        (0..ticks)
            .map(|tick| self.at(tick as f32 * TICK, false))
            .collect()
    }
}

const SWING_TICKS: u32 = 24;

fn assert_smooth(weights: &[f32]) {
    // The steepest an ease over the shortest ramp here gets, a little rounded up.
    let most = 1.6 * TICK / MIN_RELEASE_S.min(SHARES.ease_in * LENGTH_S);
    for pair in weights.windows(2) {
        assert!((pair[1] - pair[0]).abs() <= most, "{pair:?} in {weights:?}");
    }
}

#[test]
fn a_swing_takes_the_weapon_down_and_has_it_back_as_it_ends() {
    let mut run = Run::new();
    let mut weights = vec![0.0];
    weights.extend(run.swing(SWING_TICKS));
    weights.push(run.frame(None));
    assert_smooth(&weights);
    assert!(weights.contains(&1.0), "all the way down: {weights:?}");
    assert_eq!(weights.last(), Some(&0.0), "with no release after it");
}

#[test]
fn a_strike_chained_onto_another_finds_the_weapon_down_already() {
    let mut run = Run::new();
    let first = run.swing(12);
    let down = *first.last().unwrap();
    assert_eq!(down, 1.0);
    let second = run.swing(12);
    assert!(second.iter().all(|weight| *weight == 1.0), "{second:?}");
}

#[test]
fn a_cut_swing_lets_the_weapon_back_up_at_the_release_rate() {
    let mut run = Run::new();
    let mut weights = run.swing(10);
    let release = (MIN_RELEASE_S / TICK).ceil() as usize + 1;
    weights.extend((0..release).map(|_| run.frame(None)));
    assert_smooth(&weights);
    assert_eq!(weights.last(), Some(&0.0));
}

#[test]
fn a_held_charge_keeps_the_weapon_down_and_its_strike_brings_it_back() {
    let mut run = Run::new();
    let charge: Vec<_> = (0..120).map(|t| run.at(t as f32 * TICK, true)).collect();
    assert_smooth(&charge);
    assert!(charge[20..].iter().all(|weight| *weight == 1.0));
    let mut strike = run.swing(SWING_TICKS);
    strike.push(run.frame(None));
    assert_eq!(strike[0], 1.0);
    assert_smooth(&strike);
    assert_eq!(strike.last(), Some(&0.0));
}

#[test]
fn a_group_turned_off_keeps_the_weapon_up() {
    assert_eq!(quick_shares(ViewmodelMotionGroup::Off), None);
    let mut run = Run::new();
    run.shares = None;
    assert!(run.swing(SWING_TICKS).iter().all(|weight| *weight == 0.0));
}
