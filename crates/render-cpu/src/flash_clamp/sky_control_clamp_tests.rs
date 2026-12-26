// The limiter's bounds on a sky's controls, judged by what each packed frame draws of every order-map value.
// See: context/plans/in-progress/living-sky/index.md (Limits; Acceptance, Control)

use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::sky::{ORDER_LAST, SkyTransition as Transition};
use serde_json::json;

use super::*;
use crate::sky::frame::{BLINK, CUT, FADE, STREAK, STUTTER};
use crate::sky::test_fixtures::{Authored, CLOUDS, POWER, STRIKE, TOWER, every_rule};
use crate::sky::texel::{driven, place, progress, streaked};
use crate::sky::{LevelSky, PackedImages, PackedSky, SkyFrame, SkyMotion, SkyView};

/// The slowest and the fastest cadence the limiter is held to.
const RATES: [u32; 2] = [30, 240];
const STANDING: SkyControlInput = asked(1.0, 0);

const fn asked(value: f32, call: u32) -> SkyControlInput {
    SkyControlInput {
        value,
        call,
        play: None,
    }
}

/// A play of `seconds` that started at `start`, at `time`.
fn played(call: u32, seconds: f32, start: f32, time: f32) -> SkyControlInput {
    let share = (time - start) / seconds;
    SkyControlInput {
        value: if share < 1.0 { share.max(0.0) } else { 0.0 },
        call,
        play: Some(SkyPlay {
            map: call,
            seconds,
            running: share < 1.0,
        }),
    }
}

/// One peer drawing a level's sky, at `rate` frames a second.
struct Peer {
    level: LevelSky,
    packed: PackedSky,
    clamp: SkyControlClamp,
    drawn: DrawnControls,
    rate: u32,
    limiting: bool,
    frames: Vec<SkyFrame>,
}

impl Peer {
    fn new(sky: &Authored, rate: u32) -> Self {
        Self::of(&sky.level(), rate)
    }

    fn of(section: &SkySection, rate: u32) -> Self {
        let (level, images) = PackedImages::read(section);
        Self {
            packed: PackedSky::new(&level, &images.layout),
            drawn: DrawnControls::standing_at(level.start_values()),
            clamp: SkyControlClamp::for_level(section),
            level,
            rate,
            limiting: true,
            frames: Vec::new(),
        }
    }

    fn seconds(&self) -> f32 {
        self.frames.len() as f32 / self.rate as f32
    }

    /// Draws one frame with every control as `inputs` has it.
    fn draw(&mut self, inputs: &[SkyControlInput]) {
        let elapsed = LimiterFrameInput {
            elapsed_seconds: 1.0 / self.rate as f32,
        };
        let frame = pack_limiter_frame(elapsed, self.limiting, false);
        self.clamp.limit(inputs, &frame, &mut self.drawn);
        self.clamp.finish_presentation(true);
        assert_eq!(self.drawn.values.len(), self.level.controls.len());
        let view = SkyView {
            eye: self.level.skies[0].anchor.into(),
            seconds: f64::from(self.seconds()),
            controls: &self.drawn,
            skipping: true,
        };
        let plan = &self.packed.plans[0];
        self.frames
            .push(SkyFrame::pack(plan, 0, &SkyMotion::default(), &view));
    }

    /// Draws `seconds`, with control `moved` as `input` has it at each time.
    fn run(&mut self, seconds: f32, moved: usize, input: impl Fn(f32) -> SkyControlInput) {
        for _ in 0..(seconds * self.rate as f32).round() as u32 {
            let mut inputs = vec![STANDING; self.level.controls.len()];
            inputs[moved] = input(self.seconds());
            self.draw(&inputs);
        }
    }

    /// The helpers that ever followed `rule`, by their place in the record.
    fn helpers(&self, rule: u32) -> Vec<usize> {
        let layers = &self.frames[0].layers;
        let count: u32 = layers
            .iter()
            .map(|layer| layer.helpers[1] + layer.helpers[2])
            .sum();
        (0..count as usize)
            .filter(|&at| self.frames.iter().any(|frame| frame.helpers[at].map[3] == rule))
            .collect()
    }

    /// How much of a texel painted `order` each frame leaves lit by helper `at`.
    fn history(&self, at: usize, order: u8) -> Vec<f32> {
        let shown = |frame: &SkyFrame| {
            let helper = frame.helpers[at];
            let gone = progress(helper.shift.w, place(order));
            match helper.map[3] {
                STUTTER => driven(gone, Transition::Stutter),
                FADE => driven(gone, Transition::Fade),
                CUT => driven(gone, Transition::Cut),
                STREAK => {
                    let on = streaked(helper.shift.w, place(order), helper.shift.z);
                    f32::from(u8::from(on))
                }
                rule => panic!("no control drives rule {rule}"),
            }
        };
        self.frames.iter().map(shown).collect()
    }

    /// The most times any texel changes direction within one second, on every
    /// helper a control drives.
    fn worst(&self) -> u32 {
        [STUTTER, FADE, CUT, STREAK]
            .into_iter()
            .flat_map(|rule| self.helpers(rule))
            .flat_map(|at| (0..=ORDER_LAST).step_by(6).map(move |order| (at, order)))
            .map(|(at, order)| changes(&self.history(at, order), self.rate as usize))
            .max()
            .expect("a control drives something")
    }
}

/// The most opposing changes within any `span` frames of `history`: two make
/// a flash.
fn changes(history: &[f32], span: usize) -> u32 {
    let moves: Vec<(usize, f32)> = history
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] != pair[1])
        .map(|(frame, pair)| (frame, (pair[1] - pair[0]).signum()))
        .collect();
    let mut worst = 0;
    for (index, &(first, _)) in moves.iter().enumerate() {
        let (mut count, mut last) = (0, 0.0);
        for &(frame, way) in &moves[index..] {
            if frame - first >= span {
                break;
            }
            count += u32::from(way != last);
            last = way;
        }
        worst = worst.max(count);
    }
    worst
}

fn relit(history: &[f32]) -> usize {
    history.windows(2).filter(|pair| pair[0] < pair[1]).count()
}

/// Down from 1 to 0 over `seconds`.
fn blackout(seconds: f32) -> impl Fn(f32) -> SkyControlInput {
    move |time| asked((1.0 - time / seconds).max(0.0), 1)
}

#[test]
fn a_six_second_blackout_draws_as_asked_and_relights_each_texel_twice() {
    for rate in RATES {
        let mut peer = Peer::new(&every_rule(0.0), rate);
        let mut free = Peer::new(&every_rule(0.0), rate);
        free.limiting = false;
        for peer in [&mut peer, &mut free] {
            peer.run(6.5, POWER, blackout(6.0));
        }
        let [glow] = peer.helpers(STUTTER)[..] else {
            panic!("one helper stutters");
        };
        for order in 0..=ORDER_LAST {
            let history = peer.history(glow, order);
            assert_eq!(relit(&history), 2, "{order} at {rate}");
            assert_eq!([history[0], history[history.len() - 1]], [1.0, 0.0]);
            let asked = free.history(glow, order);
            let off = history.iter().zip(&asked).filter(|(a, b)| a != b).count();
            assert!(off <= 1, "{order} at {rate}: rounding alone may move a frame");
        }
        assert!(peer.worst() <= 6);
    }
}

/// Ways to throw a control about: on ticks, and as waves of ramps.
fn shapes() -> Vec<(String, Box<dyn Fn(f32) -> SkyControlInput>)> {
    let mut shapes: Vec<(String, Box<dyn Fn(f32) -> SkyControlInput>)> = Vec::new();
    for ticks in [1, 2, 3, 7, 16, 20, 33, 50] {
        shapes.push((
            format!("toggled every {ticks} ticks"),
            Box::new(move |time| {
                let call = (time * 60.0 + 0.01) as u32 / ticks;
                asked(f32::from(u8::from(call % 2 == 0)), call)
            }),
        ));
    }
    for (seconds, low) in [(0.3, 0.0), (0.7, 0.0), (0.9, 0.35), (1.9, 0.1)] {
        shapes.push((
            format!("down to {low} and back in {seconds} s"),
            Box::new(move |time| {
                let turn = (time / seconds).fract();
                let up = (turn * 2.0 - 1.0).abs();
                asked(low + (1.0 - low) * up, (time / seconds * 2.0) as u32)
            }),
        ));
    }
    // Rests past a second part way, so stutters return over texels a cut left.
    shapes.push((
        "in jumps, with rests".to_owned(),
        Box::new(|time| {
            let steps = [1.0, 0.55, 0.62, 0.5, 0.5, 0.5, 0.5, 0.05, 0.6, 0.57];
            let call = (time * 3.0) as usize;
            asked(steps[call % steps.len()], call as u32)
        }),
    ));
    shapes
}

#[test]
fn no_texel_flashes_more_than_three_times_in_a_second_however_a_control_moves() {
    let mut fastest_asked = 0;
    let section = every_rule(0.0).level();
    for rate in RATES {
        for control in [POWER, CLOUDS, TOWER, STRIKE] {
            for (name, shape) in shapes() {
                let mut peer = Peer::of(&section, rate);
                peer.run(6.0, control, &shape);
                let worst = peer.worst();
                assert!(worst <= 6, "control {control} {name} at {rate}: {worst}");

                let mut free = Peer::of(&section, rate);
                free.limiting = false;
                free.run(2.0, control, &shape);
                fastest_asked = fastest_asked.max(free.worst());
            }
        }
    }
    assert!(fastest_asked > 6, "limiter off, script flashes as it asks");
}

// A control that moves again within the second switches as a cut does; once it
// has rested for one, its stutter is back.
#[test]
fn a_stutter_is_dropped_for_a_quick_return_and_comes_back_after_a_rest() {
    let mut peer = Peer::new(&every_rule(0.0), 240);
    let there_and_back = |time: f32| match time {
        ..1.0 => asked(1.0 - time, 1),
        ..2.0 => asked(time - 1.0, 2),
        ..3.5 => asked(1.0, 2),
        _ => asked((4.5 - time).max(0.0), 3),
    };
    peer.run(5.0, POWER, there_and_back);
    let glow = peer.helpers(STUTTER)[0];
    let at = |seconds: f32| (seconds * 240.0) as usize;
    for order in (0..=ORDER_LAST).step_by(9) {
        let history = peer.history(glow, order);
        assert_eq!(relit(&history[..at(1.0)]), 2, "{order}: stutters down");
        assert_eq!(relit(&history[at(1.0)..at(3.0)]), 1, "{order}: cuts back");
        assert_eq!(relit(&history[at(3.4)..]), 2, "{order}: stutters again");
    }
}

#[test]
fn a_control_set_from_1_to_0_at_once_takes_250_ms_whatever_the_frame_rate() {
    for rate in RATES {
        let mut peer = Peer::new(&every_rule(0.0), rate);
        peer.run(1.0, POWER, |time| if time < 0.2 { STANDING } else { asked(0.0, 1) });
        let glow = peer.helpers(CUT).into_iter().chain(peer.helpers(STUTTER));
        let glow = glow.last().expect("the city's helper");
        let still_at_1 = peer.frames.iter().filter(|frame| frame.helpers[glow].shift.w < 0.0);
        let landed = peer.frames.iter().filter(|frame| frame.helpers[glow].shift.w > 1.0);
        let frames = peer.frames.len() - still_at_1.count() - landed.count() + 1;
        let seconds = frames as f32 / rate as f32;
        let longest = 0.25 + 2.0 / rate as f32;
        assert!((0.249..=longest).contains(&seconds), "{seconds} s at {rate}");
    }
}

/// Where a frame's one streak is, below 0 while it is dark, and its map.
fn streaks(peer: &Peer) -> Vec<(f32, u32)> {
    let at = peer.helpers(STREAK)[0];
    let place = |frame: &SkyFrame| (frame.helpers[at].shift.w, frame.helpers[at].map[0]);
    peer.frames.iter().map(place).collect()
}

#[test]
fn a_play_ends_dark_at_once_and_never_runs_back() {
    for rate in RATES {
        for seconds in [0.1, 0.4, 2.0] {
            let mut peer = Peer::new(&every_rule(0.0), rate);
            peer.run(seconds + 1.0, STRIKE, |time| match time {
                ..0.1 => asked(0.0, 0),
                _ => played(1, seconds, 0.1, time),
            });
            let drawn = streaks(&peer);
            let lit: Vec<f32> = drawn.iter().map(|&(at, _)| at).skip_while(|&at| at < 0.0).collect();
            let run = lit.iter().position(|&at| at < 0.0).expect("it ends");
            assert!(lit[..run].windows(2).all(|pair| pair[0] < pair[1]));
            assert!(lit[run..].iter().all(|&at| at < 0.0), "one run, then dark");
            let (took, least) = (run as f32 / rate as f32, seconds.max(0.25));
            assert!((took - least).abs() <= 2.5 / rate as f32, "{took} s of {seconds}");
        }
    }
}

#[test]
fn streaks_played_every_tick_start_three_times_a_second_and_the_rest_are_dark() {
    // Two maps, so a play that takes another's place shows.
    let mut sky = every_rule(0.0);
    let bolts = sky.layer(2)["glow"]["order"].clone();
    sky.layer(2)["glow"]["order"] = json!([bolts, "opening"]);
    for rate in RATES {
        for ticks in [1, 4, 15] {
            let mut peer = Peer::new(&sky, rate);
            peer.run(5.0, STRIKE, |time| {
                let call = (time * 60.0 + 0.01) as u32 / ticks;
                played(call, 0.4, (call * ticks) as f32 / 60.0, time)
            });
            let drawn = streaks(&peer);
            // A start: lit out of the dark, thrown back, or on another map.
            let starts: Vec<usize> = (1..drawn.len())
                .filter(|&frame| {
                    let ((was, map), (is, shown)) = (drawn[frame - 1], drawn[frame]);
                    is > 0.0 && (was < 0.0 || is < was || map != shown)
                })
                .collect();
            let most = starts
                .iter()
                .map(|&first| {
                    let within = |&&start: &&usize| (first..first + rate as usize).contains(&start);
                    starts.iter().filter(within).count()
                })
                .max()
                .expect("some start");
            assert!(most <= 3, "{most} every {ticks} ticks at {rate}");
            // Played on every frame, most are overtaken before they light.
            assert!(most == 3 || ticks == 1);
            assert!(starts.iter().any(|&start| start > 3 * rate as usize));
            assert!(peer.worst() <= 6);
        }
    }
}

// Refused, a play leaves the streak under way to end as it was.
#[test]
fn a_refused_play_never_touches_the_streak_it_would_have_replaced() {
    let mut peer = Peer::new(&every_rule(0.0), 240);
    // Three slow plays at 0, 0.1 and 0.2 s, and a fourth, quick one at 0.5 s.
    peer.run(3.0, STRIKE, |time| match time {
        ..0.1 => played(1, 2.0, 0.0, time),
        ..0.2 => played(2, 2.0, 0.1, time),
        ..0.5 => played(3, 2.0, 0.2, time),
        _ => played(4, 0.2, 0.5, time),
    });
    let third: Vec<f32> = streaks(&peer)[50..].iter().map(|&(at, _)| at).collect();
    let run = third.iter().position(|&at| at < 0.0).expect("it ends");
    assert!(third[..run].windows(2).all(|pair| pair[0] < pair[1]));
    assert!((run as f32 / 240.0 - 2.0).abs() < 0.05, "at its own pace");
    assert!(third[run..].iter().all(|&at| at < 0.0));
}

#[test]
fn a_level_opens_as_asked_with_nothing_to_fade() {
    let mut peer = Peer::new(&every_rule(0.0), 60);
    let mut inputs = [STANDING; 4];
    inputs[POWER] = asked(0.0, 1);
    inputs[CLOUDS] = asked(0.4, 3);
    inputs[STRIKE] = played(2, 1.0, 0.0, 0.25);
    peer.draw(&inputs);
    assert_eq!(peer.drawn.values, [0.0, 0.4, 0.25, 1.0]);
    assert_eq!(peer.drawn.streaks[STRIKE], 0.25);
    assert_eq!(peer.drawn.plays[STRIKE], 2);
}

#[test]
fn turned_off_it_passes_everything_and_turned_on_it_starts_fresh() {
    let mut peer = Peer::new(&every_rule(0.0), 60);
    let strobe = |time: f32| {
        let call = (time * 60.0 + 0.01) as u32;
        asked(f32::from(u8::from(call % 2 == 0)), call)
    };
    peer.run(1.0, POWER, strobe);
    peer.limiting = false;
    for call in 60..90 {
        let mut inputs = [STANDING; 4];
        inputs[POWER] = asked((call % 2) as f32, call);
        inputs[STRIKE] = SkyControlInput {
            value: 0.7,
            ..played(call, 0.4, 0.0, 0.0)
        };
        peer.draw(&inputs);
        assert_eq!(peer.drawn.values, [inputs[POWER].value, 1.0, 0.7, 1.0]);
        assert_eq!(peer.drawn.streaks, peer.drawn.values);
        assert_eq!([peer.drawn.plays[STRIKE], peer.drawn.plays[POWER]], [call, 0]);
        assert_eq!(peer.drawn.cut, [false; 4]);
    }
    peer.limiting = true;
    let mut inputs = [STANDING; 4];
    inputs[POWER] = asked(0.3, 200);
    peer.draw(&inputs);
    assert_eq!(peer.drawn.values[POWER], 0.3, "nothing to fade from");
    inputs[POWER] = asked(0.0, 201);
    peer.draw(&inputs);
    assert!(peer.drawn.values[POWER] < 0.3, "nothing before it counts");
}

// A frame whose surface acquire failed leaves no trace but its time.
#[test]
fn a_frame_that_never_presents_gives_its_time_to_the_next() {
    let section = every_rule(0.0).level();
    let frame = |seconds: f32| {
        let elapsed = LimiterFrameInput {
            elapsed_seconds: seconds,
        };
        pack_limiter_frame(elapsed, true, false)
    };
    let inputs = |time: f32| {
        let mut inputs = [STANDING; 4];
        inputs[POWER] = asked(f32::from(u8::from(time < 0.1)), u32::from(time >= 0.1));
        inputs[STRIKE] = played(1, 0.1, 0.0, time);
        inputs
    };
    let mut drawn = [DrawnControls::default(), DrawnControls::default()];
    let mut clamps = [(); 2].map(|()| SkyControlClamp::for_level(&section));
    for step in 0..60 {
        let time = step as f32 / 60.0;
        clamps[0].limit(&inputs(time), &frame(1.0 / 60.0), &mut drawn[0]);
        clamps[0].finish_presentation(true);
        // The other draws each frame twice, and the first never presents.
        clamps[1].limit(&inputs(time), &frame(1.0 / 120.0), &mut drawn[1]);
        clamps[1].finish_presentation(false);
        clamps[1].limit(&inputs(time), &frame(1.0 / 120.0), &mut drawn[1]);
        clamps[1].finish_presentation(true);
        for (a, b) in drawn[0].values.iter().zip(&drawn[1].values) {
            assert!((a - b).abs() < 1.0e-5, "{step}");
        }
        assert_eq!(drawn[0].streaks[STRIKE] > 0.0, drawn[1].streaks[STRIKE] > 0.0);
    }
}

// The next level lists its controls in another order, and its limiter counts
// what this one drew.
#[test]
fn a_carried_control_keeps_the_flashes_it_has_shown() {
    let strobe = |time: f32| {
        let call = (time * 60.0 + 0.01) as u32 / 4;
        asked(f32::from(u8::from(call % 2 == 0)), call)
    };
    let mut peer = Peer::new(&every_rule(0.0), 240);
    peer.run(0.8, TOWER, strobe);
    let before = peer.drawn.values[TOWER];
    let fresh = SkyControlClamp::for_level(&every_rule(0.0).level());
    let from = [Some(TOWER), None, None, Some(POWER)];
    peer.clamp = fresh.carrying(&peer.clamp, &from);
    let values = |peer: &mut Peer, seconds: f32| {
        let mut values = Vec::new();
        for _ in 0..(seconds * 240.0) as u32 {
            let mut inputs = [STANDING; 4];
            inputs[POWER] = strobe(peer.seconds());
            peer.draw(&inputs);
            values.push(peer.drawn.values[POWER]);
        }
        values
    };
    let after = values(&mut peer, 0.15);
    assert!((after[0] - before).abs() <= 4.0 / 240.0 + 1.0e-6);
    // The six turns of the last second are spent, so it holds still.
    assert!(after[24..].windows(2).all(|pair| pair[0] == pair[1]), "{after:?}");
    // Stutters the old level's texels never showed wait for a rest.
    assert!(peer.drawn.cut[POWER]);
}

#[test]
fn a_short_blink_runs_at_half_a_second_limited_or_not_and_the_build_names_its_layer() {
    let mut sky = every_rule(0.0);
    sky.keep_only(4);
    sky.layer(0)["glow"][1]["seconds"] = json!(0.2);
    let (mut section, warnings) = sky.built_warning(BlockCodec::Zstd);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].layer.as_deref(), Some("layer 1 (city)"));
    // Not every PRL was built by this build: drawing holds the bound too.
    for helper in &mut section.skies[0].layers[0].glow {
        if let SkyHelperRule::Blink { seconds, .. } = &mut helper.rule {
            assert_eq!(*seconds, 0.5);
            *seconds = 0.2;
        }
    }
    for limiting in [true, false] {
        let mut peer = Peer::of(&section, 240);
        peer.limiting = limiting;
        peer.run(3.0, 0, |_| STANDING);
        let blink = peer.helpers(BLINK)[0];
        let phases: Vec<f32> = peer.frames.iter().map(|frame| frame.helpers[blink].shift.w).collect();
        let loops = phases.windows(2).filter(|pair| pair[1] < pair[0]).count();
        assert_eq!(loops, 5, "six loops in three seconds, limiter {limiting}");
    }
}
