// The dev mod's own rooftop under the flash limiter: its sky module, its images, and the brief's scripts.
// See: context/plans/in-progress/living-sky/index.md (Limits; Acceptance, Control)

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use postretro_level_format::sky::{SkyHelperRule, SkyImage, SkySection};
use postretro_render_cpu::flash_clamp::{SkyControlClamp, SkyControlInput, SkyPlay};
use postretro_render_cpu::flash_limiter::{LimiterFrameInput, pack_limiter_frame};
use postretro_render_cpu::sky::frame::{CUT, STUTTER};
use postretro_render_cpu::sky::reference::helper_keeps;
use postretro_render_cpu::sky::test_fixtures::shipped;
use postretro_render_cpu::sky::test_light::{PaintedTexel, most_turns, relit};
use postretro_render_cpu::sky::texel::OUTSIDE;
use postretro_render_cpu::sky::{
    DrawnControls, LevelSky, PackedImages, PackedSky, SkyFrame, SkyMotion, SkyView,
};
use postretro_script_compiler::sky_document::evaluate_sky_document;

struct Rooftop {
    section: SkySection,
    level: LevelSky,
    packed: PackedSky,
    images: BTreeMap<u16, SkyImage>,
}

/// What a run drew, and where the moved control was drawn.
struct Run {
    frames: Vec<SkyFrame>,
    values: Vec<f32>,
}

impl Rooftop {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let content = root.join("content/dev");
        let entry = content.join("skies.ts").canonicalize();
        let entry = entry.expect("the dev mod has a sky module");
        let document = evaluate_sky_document(&entry, &content, Some(&root.join("sdk/lib")));
        let document = document.expect("the module evaluates");
        let section = shipped(&document, &content.join("textures"));
        let (level, laid) = PackedImages::read(&section);
        let mut images = BTreeMap::new();
        LevelSky::read(&section, |index, image| {
            images.insert(index, image.clone());
        });
        Self {
            packed: PackedSky::new(&level, &laid.layout),
            section,
            level,
            images,
        }
    }

    /// The layer the control `power` darkens with a stutter, beside a blink of
    /// `seconds`: the near city's is 280, its signs' 3.
    fn layer(&self, seconds: f32) -> usize {
        let blinks = |rule: &SkyHelperRule| match *rule {
            SkyHelperRule::Blink { seconds: found, .. } => found == seconds,
            _ => false,
        };
        let mut layers = self.level.skies[0].layers.iter();
        layers
            .position(|layer| layer.glow.iter().any(|helper| blinks(&helper.rule)))
            .expect("the layer is there")
    }

    /// Every way a texel of `layer` is painted, once each.
    fn painted(&self, layer: usize) -> BTreeSet<PaintedTexel> {
        let layer = &self.level.skies[0].layers[layer];
        let colour = &self.images[&layer.colour];
        let glow = &self.images[&layer.glow_image.expect("it glows")];
        let maps: Vec<&SkyImage> = layer
            .glow
            .iter()
            .chain(&layer.visible)
            .map(|helper| &self.images[&helper.orders[0]])
            .collect();
        for image in maps.iter().chain([&glow]) {
            assert_eq!([image.width, image.height], [colour.width, colour.height]);
        }
        (0..colour.height)
            .flat_map(|y| (0..colour.width).map(move |x| (x, y)))
            .map(|(x, y)| PaintedTexel {
                orders: maps.iter().map(|map| map.texel(x, y)[0]).collect(),
                alpha: colour.texel(x, y)[3],
                glows: glow.texel(x, y)[..3] != [0; 3],
            })
            .filter(|texel| texel.glows || texel.alpha > 0)
            .collect()
    }

    /// The layers no blink drives, whose texels only a control changes.
    fn steady_layers(&self) -> Vec<usize> {
        let blinks = |rule: &SkyHelperRule| matches!(rule, SkyHelperRule::Blink { .. });
        let layers = self.level.skies[0].layers.iter().enumerate();
        layers
            .filter(|(_, layer)| !layer.glow.iter().any(|helper| blinks(&helper.rule)))
            .map(|(at, _)| at)
            .collect()
    }

    /// Every texel of `layer` that `moved` could change, whether or not one is
    /// painted so: clouds drift under their order map, so any may meet any place
    /// of it. What other controls drive stands painted out of their reach.
    fn mixed(&self, layer: usize, moved: &str) -> BTreeSet<PaintedTexel> {
        let moved = self.level.control(moved).expect("the rooftop has it");
        let layer = &self.level.skies[0].layers[layer];
        let held = |image: u16, channel: usize| -> BTreeSet<u8> {
            let image = &self.images[&image];
            let texels = (0..image.width * image.height)
                .map(|at| image.texel(at % image.width, at / image.width));
            texels.map(|texel| texel[channel]).collect()
        };
        let mut mixed: BTreeSet<PaintedTexel> = held(layer.colour, 3)
            .into_iter()
            .map(|alpha| PaintedTexel {
                orders: Vec::new(),
                alpha,
                glows: false,
            })
            .collect();
        let streaks = |rule: &SkyHelperRule| matches!(rule, SkyHelperRule::Streak { .. });
        if layer.glow_image.is_some() || layer.glow.iter().any(|helper| streaks(&helper.rule)) {
            mixed.extend(mixed.clone().into_iter().map(|mut texel| {
                texel.glows = true;
                texel
            }));
        }
        for helper in layer.glow.iter().chain(&layer.visible) {
            let mut places = BTreeSet::from([OUTSIDE]);
            if let SkyHelperRule::DrivenBy { control, .. } | SkyHelperRule::Streak { control, .. } =
                helper.rule
                && usize::from(control) == moved
            {
                places.extend(helper.orders.iter().flat_map(|&order| held(order, 0)));
            }
            mixed = mixed
                .iter()
                .flat_map(|texel| {
                    places.iter().map(|&place| {
                        let mut texel = texel.clone();
                        texel.orders.push(place);
                        texel
                    })
                })
                .collect();
        }
        mixed
    }

    /// Draws `seconds` at `rate` frames a second, `moved` as `value` has it and
    /// every other control at its start.
    fn run(
        &self,
        limiting: bool,
        rate: u32,
        seconds: f32,
        moved: &str,
        value: impl Fn(f32) -> SkyControlInput,
    ) -> Run {
        let moved = self.level.control(moved).expect("the rooftop has it");
        let mut clamp = SkyControlClamp::for_level(&self.section);
        let mut drawn = DrawnControls::standing_at(self.level.start_values());
        let mut run = Run {
            frames: Vec::new(),
            values: Vec::new(),
        };
        let elapsed = LimiterFrameInput {
            elapsed_seconds: 1.0 / rate as f32,
        };
        for frame in 0..(seconds * rate as f32) as u32 {
            let time = frame as f32 / rate as f32;
            let mut inputs: Vec<SkyControlInput> = self
                .level
                .start_values()
                .into_iter()
                .map(|value| set(value, 0))
                .collect();
            inputs[moved] = value(time);
            clamp.limit(
                &inputs,
                &pack_limiter_frame(elapsed, limiting, false),
                &mut drawn,
            );
            clamp.finish_presentation(true);
            let view = SkyView {
                eye: self.level.skies[0].anchor.into(),
                seconds: f64::from(time),
                controls: &drawn,
                skipping: true,
            };
            let plan = &self.packed.plans[0];
            run.frames
                .push(SkyFrame::pack(plan, 0, &SkyMotion::default(), &view));
            run.values.push(drawn.values[moved]);
        }
        run
    }
}

/// A control `set` to `value` by its script's call number `call`.
fn set(value: f32, call: u32) -> SkyControlInput {
    SkyControlInput {
        value,
        call,
        play: None,
    }
}

/// Set from one end to the other every `ticks` ticks.
fn thrown(ticks: u32) -> impl Fn(f32) -> SkyControlInput {
    move |time| {
        let call = (time * 60.0 + 0.01) as u32 / ticks;
        set(f32::from(u8::from(call.is_multiple_of(2))), call)
    }
}

/// Played over 400 ms, anew every `ticks` ticks.
fn played(ticks: u32) -> impl Fn(f32) -> SkyControlInput {
    const SECONDS: f32 = 0.4;
    move |time| {
        let call = (time * 60.0 + 0.01) as u32 / ticks;
        let share = (time - (call * ticks) as f32 / 60.0).max(0.0) / SECONDS;
        SkyControlInput {
            value: if share < 1.0 { share } else { 0.0 },
            call: call + 1,
            play: Some(SkyPlay {
                map: call,
                seconds: SECONDS,
                running: share < 1.0,
            }),
        }
    }
}

/// The most turns any texel of `painted`, on `layer`, takes in a second of
/// `run`.
fn worst(run: &Run, rate: u32, layer: usize, painted: &BTreeSet<PaintedTexel>) -> u32 {
    painted
        .iter()
        .map(|texel| most_turns(&run.frames, rate, layer, texel))
        .fold(0, u32::max)
}

/// From 1 to 0 over `seconds`, then back over as many from `returns`.
fn there_and_back(seconds: f32, returns: f32) -> impl Fn(f32) -> SkyControlInput {
    move |time| {
        if time < returns {
            set((1.0 - time / seconds).max(0.0), 1)
        } else {
            set(((time - returns) / seconds).min(1.0), 2)
        }
    }
}

#[test]
fn every_window_of_the_near_city_relights_twice_in_a_six_second_blackout() {
    const RATE: u32 = 60;
    let rooftop = Rooftop::new();
    let [city, signs] = [280.0, 3.0].map(|seconds| rooftop.layer(seconds));
    let blackout = there_and_back(6.0, f32::MAX);
    let run = rooftop.run(true, RATE, 6.5, "power", &blackout);
    let stutters = |run: &Run, layer: usize| {
        let helper = run.frames[0].layers[layer].helpers[0] as usize;
        let rules: BTreeSet<u32> = run
            .frames
            .iter()
            .map(|frame| frame.helpers[helper].map[3])
            .collect();
        (helper, rules)
    };
    let (helper, rules) = stutters(&run, city);
    assert_eq!(rules, [STUTTER].into());
    let windows = rooftop.painted(city);
    let lit = windows.iter().filter(|texel| texel.glows);
    let places: BTreeSet<u8> = lit.map(|texel| texel.orders[0]).collect();
    assert!(places.len() > 20, "the windows go one after another");
    for place in places.into_iter().filter(|&place| place != OUTSIDE) {
        let kept = |frame: &SkyFrame| helper_keeps(&frame.helpers[helper], place);
        let history: Vec<f32> = run.frames.iter().map(kept).collect();
        assert_eq!(relit(&history), 2, "windows painted {place}");
        assert_eq!(history[history.len() - 1], 0.0);
    }
    // Seven turns are three flashes: the seventh is a window's own slow blink.
    assert!(worst(&run, RATE, city, &windows) <= 7);

    // The signs' own blink leaves no room for a stutter, so theirs cuts.
    assert_eq!(stutters(&run, signs).1, [CUT].into());
    assert!(worst(&run, RATE, signs, &rooftop.painted(signs)) <= 6);
    let free = rooftop.run(false, RATE, 6.5, "power", &blackout);
    assert_eq!(stutters(&free, signs).1, [STUTTER].into());
}

#[test]
fn no_texel_of_the_near_city_flashes_too_often_however_its_controls_are_thrown_about() {
    let rooftop = Rooftop::new();
    let mut layers = [280.0, 3.0].map(|seconds| {
        let layer = rooftop.layer(seconds);
        (layer, rooftop.painted(layer))
    });
    // The limiter lets the windows' slow blink by, and that may add a flash to
    // a control thrown about: rendering_pipeline.md §7.8 lists it as open.
    let windows = std::mem::take(&mut layers[0].1);
    layers[0].1 = windows
        .into_iter()
        .map(|mut texel| {
            texel.orders[1] = OUTSIDE;
            texel
        })
        .collect();
    for (control, rate) in [("power", 30), ("power", 120), ("tower", 30), ("tower", 120)] {
        for ticks in [1, 7, 33] {
            let run = rooftop.run(true, rate, 2.5, control, thrown(ticks));
            for (layer, painted) in &layers {
                let worst = worst(&run, rate, *layer, painted);
                assert!(
                    worst <= 6,
                    "{control} every {ticks} ticks at {rate}: {worst}"
                );
            }
        }
    }
}

#[test]
fn no_texel_of_the_other_layers_flashes_too_often_whichever_control_is_thrown_about() {
    let rooftop = Rooftop::new();
    let layers = rooftop.steady_layers();
    assert_eq!(layers.len() + 2, rooftop.level.skies[0].layers.len());
    // `storm` moves nothing but the clouds, faster.
    for (control, moves_light) in [
        ("power", true),
        ("clouds", true),
        ("dust", true),
        ("strike", true),
        ("storm", false),
    ] {
        let painted: Vec<_> = layers
            .iter()
            .map(|&layer| (layer, rooftop.mixed(layer, control)))
            .collect();
        let worst_of = |run: &Run, rate: u32| -> u32 {
            let turns = painted
                .iter()
                .map(|(layer, painted)| worst(run, rate, *layer, painted));
            turns.fold(0, u32::max)
        };
        let mut fastest_asked = 0;
        for rate in [30, 120] {
            for ticks in [1, 7, 33] {
                let set = rooftop.run(true, rate, 2.5, control, thrown(ticks));
                let play = rooftop.run(true, rate, 2.5, control, played(ticks));
                for (how, run) in [("set", &set), ("played", &play)] {
                    let worst = worst_of(run, rate);
                    assert!(
                        worst <= 6,
                        "{control} {how} every {ticks} ticks at {rate}: {worst}"
                    );
                }
            }
            // A streak set from end to end shows nothing: only a play lights it.
            let set = rooftop.run(false, rate, 1.5, control, thrown(4));
            let play = rooftop.run(false, rate, 1.5, control, played(4));
            for free in [set, play] {
                fastest_asked = fastest_asked.max(worst_of(&free, rate));
            }
        }
        // With the limiter off it passes three flashes, or this proves nothing.
        assert_eq!(fastest_asked > 6, moves_light, "{control}: {fastest_asked}");
        assert!(moves_light || fastest_asked == 0);
    }
}

// The collapse script takes four seconds; the way back starts as soon as it lands.
#[test]
fn the_tower_falls_and_returns_at_the_speed_its_script_gives() {
    let rooftop = Rooftop::new();
    let script = there_and_back(4.0, 4.05);
    for rate in [30, 240] {
        let run = rooftop.run(true, rate, 8.2, "tower", &script);
        for (frame, value) in run.values.iter().enumerate() {
            let asked = script(frame as f32 / rate as f32).value;
            assert!(
                (value - asked).abs() < 1.0e-4,
                "{value} for {asked} at {rate}"
            );
        }
        assert_eq!(run.values.last(), Some(&1.0));
    }
}
