// Declared model glow: interpolation, the overheat latch, missing state, curve
// clocks and phases, and the packed lanes.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter), §9

use super::*;
use postretro_entities::VisualHeat;
use postretro_level_format::emissive::EMISSIVE_VALUE_CEILING;

const COLD: GlowLevel = GlowLevel {
    strength: 0.5,
    color: [0.0, 0.25, 1.0],
};
const HOT: GlowLevel = GlowLevel {
    strength: 4.5,
    color: [1.0, 0.75, 0.0],
};
const HALFWAY: GlowLevel = GlowLevel {
    strength: 2.5,
    color: [0.5, 0.5, 0.5],
};
const ALARM: GlowLevel = GlowLevel {
    strength: 9.0,
    color: [1.0, 0.0, 0.0],
};

fn heat(fraction: f32, overheated: bool) -> WeaponGlowReading {
    WeaponGlowReading {
        heat: Some(WeaponHeatReading {
            fraction,
            overheated,
        }),
        ..Default::default()
    }
}

fn by_heat(overheated: Option<GlowDescriptor>) -> WeaponGlowDescriptor {
    WeaponGlowDescriptor::ByHeat {
        cold: COLD,
        hot: HOT,
        overheated,
    }
}

fn read(glow: &WeaponGlowDescriptor, weapon: WeaponGlowReading) -> GlowLevel {
    evaluate_weapon_glow(glow, weapon, GlowClock::default())
}

fn curve(strength: &[f32], play_count: Option<u32>) -> GlowDescriptor {
    GlowDescriptor::Curve(GlowCurve {
        period_ms: 500.0,
        strength: strength.into(),
        play_count,
        color: [1.0, 0.5, 0.25],
    })
}

fn at(elapsed_seconds: f64, phase: f32) -> GlowClock {
    GlowClock {
        elapsed_seconds,
        phase,
    }
}

// Each weapon form blends strength and colour linearly, exact at both ends,
// and holds an end past it.
#[test]
fn a_weapon_state_blends_strength_and_color_linearly() {
    let charge = |fraction| WeaponGlowReading {
        charge: Some(fraction),
        ..Default::default()
    };
    let cell = |fraction| WeaponGlowReading {
        cell: Some(fraction),
        ..Default::default()
    };
    let by_charge = WeaponGlowDescriptor::ByCharge {
        idle: COLD,
        full: HOT,
    };
    let by_cell = WeaponGlowDescriptor::ByCell {
        empty: COLD,
        full: HOT,
    };
    let by_visual_heat = WeaponGlowDescriptor::ByVisualHeat {
        cold: COLD,
        hot: HOT,
        visual_heat: VisualHeat {
            heat_per_shot: 1.0,
            hot_at: 8.0,
            cool_per_second: 1.0,
            cool_delay_ms: 0.0,
        },
    };
    for (fraction, expected) in [
        (0.0, COLD),
        (0.5, HALFWAY),
        (1.0, HOT),
        (-2.0, COLD),
        (3.0, HOT),
    ] {
        assert_eq!(read(&by_heat(None), heat(fraction, false)), expected);
        assert_eq!(read(&by_visual_heat, heat(fraction, false)), expected);
        assert_eq!(read(&by_charge, charge(fraction)), expected);
        assert_eq!(read(&by_cell, cell(fraction)), expected);
    }
}

// `overheated` plays while the latch holds, whatever the fraction; without
// it, or with the latch off at a full fraction, the blend goes on.
#[test]
fn the_overheat_latch_alone_plays_the_overheated_glow() {
    let alarmed = by_heat(Some(GlowDescriptor::Steady(ALARM)));
    for fraction in [0.0, 0.5, 1.0] {
        assert_eq!(read(&alarmed, heat(fraction, true)), ALARM);
    }
    assert_eq!(read(&alarmed, heat(1.0, false)), HOT);
    assert_eq!(read(&alarmed, heat(0.5, false)), HALFWAY);
    assert_eq!(read(&by_heat(None), heat(0.5, true)), HALFWAY);
}

// The clock reaches an overheated curve, and a plain weapon glow.
#[test]
fn a_weapon_glow_that_is_a_curve_runs_on_the_clock() {
    let ramp = curve(&[0.0, 4.0], None);
    for glow in [
        by_heat(Some(ramp.clone())),
        WeaponGlowDescriptor::Plain(ramp),
    ] {
        let level = evaluate_weapon_glow(&glow, heat(1.0, true), at(0.125, 0.0));
        assert_eq!(level.strength, 1.0);
        assert_eq!(level.color, [1.0, 0.5, 0.25]);
    }
}

// State nobody can answer for shows each form at rest: cold, idle, and a
// full cell. A NaN is no answer.
#[test]
fn missing_weapon_state_shows_the_glow_at_rest() {
    let alarmed = by_heat(Some(GlowDescriptor::Steady(ALARM)));
    let by_charge = WeaponGlowDescriptor::ByCharge {
        idle: COLD,
        full: HOT,
    };
    let by_cell = WeaponGlowDescriptor::ByCell {
        empty: COLD,
        full: HOT,
    };
    let unreadable = WeaponGlowReading {
        charge: Some(f32::NAN),
        cell: Some(f32::NAN),
        ..heat(f32::NAN, false)
    };
    for weapon in [WeaponGlowReading::default(), unreadable] {
        assert_eq!(read(&alarmed, weapon), COLD);
        assert_eq!(read(&by_charge, weapon), COLD);
        assert_eq!(read(&by_cell, weapon), HOT);
    }
}

// N samples are N − 1 intervals over the period, linear between them.
#[test]
fn a_curve_interpolates_linearly_between_its_samples() {
    let glow = curve(&[1.0, 3.0, 2.0], None);
    for (seconds, expected) in [
        (0.0, 1.0),
        (0.125, 2.0),
        (0.25, 3.0),
        (0.375, 2.5),
        (0.4375, 2.25),
    ] {
        let level = evaluate_glow(&glow, at(seconds, 0.0));
        assert_eq!(level.strength, expected, "at {seconds}");
        assert_eq!(level.color, [1.0, 0.5, 0.25]);
    }
    assert_eq!(
        evaluate_glow(&curve(&[2.0], None), at(0.3, 0.7)).strength,
        2.0,
        "one sample is steady"
    );
}

#[test]
fn a_looping_curve_wraps_and_a_finite_one_settles_on_its_last_sample() {
    let looping = curve(&[1.0, 3.0, 2.0], None);
    // An hour in, the clock still finds its place in the period.
    for start in [0.5, 1.5, 3600.0] {
        assert_eq!(evaluate_glow(&looping, at(start, 0.0)).strength, 1.0);
        assert_eq!(
            evaluate_glow(&looping, at(start + 0.125, 0.0)).strength,
            2.0
        );
    }
    let twice = curve(&[1.0, 3.0, 2.0], Some(2));
    assert_eq!(evaluate_glow(&twice, at(0.125, 0.0)).strength, 2.0);
    assert_eq!(
        evaluate_glow(&twice, at(0.625, 0.0)).strength,
        2.0,
        "its second play"
    );
    for settled in [1.0, 1.125, 3600.0] {
        assert_eq!(evaluate_glow(&twice, at(settled, 0.0)).strength, 2.0);
    }
    assert_eq!(
        evaluate_glow(&twice, at(-1.0, 0.0)).strength,
        1.0,
        "before it starts"
    );
}

#[test]
fn phase_separates_two_instances_of_a_looping_curve_alone() {
    let looping = curve(&[0.0, 4.0], None);
    assert_eq!(evaluate_glow(&looping, at(0.125, 0.0)).strength, 1.0);
    assert_eq!(evaluate_glow(&looping, at(0.125, 0.5)).strength, 3.0);
    assert_eq!(
        evaluate_glow(&looping, at(0.375, 0.5)).strength,
        1.0,
        "the offset one wraps"
    );
    let finite = curve(&[0.0, 4.0], Some(1));
    assert_eq!(
        evaluate_glow(&finite, at(0.125, 0.0)),
        evaluate_glow(&finite, at(0.125, 0.5))
    );
}

// Strength packs exactly, past the ceiling included, since a dim material may
// ask for more; colour within half a 10-bit step, exact at 0 and 1.
#[test]
fn packed_glow_round_trips_over_the_whole_range() {
    for step in 0..=1280 {
        let strength = EMISSIVE_VALUE_CEILING * step as f32 / 1280.0;
        let channel = step as f32 / 1280.0;
        let level = GlowLevel {
            strength,
            color: [channel, 1.0 - channel, channel * channel],
        };
        let lanes = PresentedGlow::limited(level).pack();
        assert_eq!(lanes[0] & 1, 0, "the dissolve bit stays clear");
        let read = PresentedGlow::unpack(lanes).expect("declared");
        assert_eq!(read.strength.to_bits(), strength.to_bits());
        for (got, want) in read.color.into_iter().zip(level.color) {
            assert!((got - want).abs() <= 0.5 / 1023.0 + 1e-6, "{got} vs {want}");
        }
    }
    let past = GlowLevel {
        strength: 200.0,
        color: [0.0, 1.0, 0.0],
    };
    assert_eq!(
        PresentedGlow::unpack(PresentedGlow::limited(past).pack()),
        Some(past)
    );
}

#[test]
fn a_declared_strength_of_zero_packs_apart_from_no_glow() {
    let dark = PresentedGlow::limited(GlowLevel {
        strength: 0.0,
        color: [0.0; 3],
    });
    assert_ne!(dark.pack(), [0, 0]);
    assert_eq!(PresentedGlow::unpack(dark.pack()).unwrap().strength, 0.0);
    // The undeclared lanes, with and without the dissolve bit.
    assert_eq!(PresentedGlow::unpack([0, 0]), None);
    assert_eq!(PresentedGlow::unpack([1, 0]), None);
}

#[test]
fn an_unsound_level_packs_a_sound_one() {
    let level = PresentedGlow::limited(GlowLevel {
        strength: f32::NAN,
        color: [f32::NAN, -1.0, 7.0],
    });
    assert_eq!(
        PresentedGlow::unpack(level.pack()),
        Some(GlowLevel {
            strength: 0.0,
            color: [0.0, 0.0, 1.0]
        })
    );
}

// The shader multiplies the packed strength by the material's before it caps
// the product, so a huge finite strength must not carry that to infinity. The
// bound sits far past the ceiling: a dim material may want a big multiplier.
#[test]
fn a_huge_strength_packs_one_that_no_material_overflows() {
    for strength in [1e38, f32::MAX, f32::INFINITY] {
        let glow = PresentedGlow::limited(sound_level(GlowLevel {
            strength,
            color: [1.0; 3],
        }));
        assert_eq!(glow.strength(), MAX_GLOW_STRENGTH);
        let read = PresentedGlow::unpack(glow.pack()).expect("declared");
        assert_eq!(read.strength, MAX_GLOW_STRENGTH);
        assert!((EMISSIVE_VALUE_CEILING * read.strength).is_finite());
    }
    // What takes a material of strength 0.0001 to the ceiling passes whole.
    let wanted = EMISSIVE_VALUE_CEILING / 1e-4;
    assert_eq!(sound_strength(wanted), wanted);
}
