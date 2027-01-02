// Tests: the dev plasma rifle's vents, warmed by its bolts and brought to full
// by its charge, as asked for and through the limiter.
// See: context/lib/testing_guide.md

use postretro_entities::components::weapon::WeaponComponent;
use postretro_foundation::{
    ActivationInput, ActivationRelease, PresentationEasing, UnchargedGlow, VisualHeat,
};

use super::FrameShots;
use super::dev_content_tests::{dev_mod, weapon_source};
use super::glow_test_fixtures::*;
use super::visual_heat_tests::shot;

const PLASMA: &str = "reference_plasma_bolt";
/// The primary's recovery.
const BOLT_GAP: f64 = 0.13;
/// Bolts in a full count of plasma. The fourteenth brings the vents to full heat.
const FULL_BURST: u32 = 20;
/// The secondary's full charge, in seconds and in fixed ticks.
const CHARGE_S: f64 = 2.0;
const CHARGE_TICKS: u32 = 120;

/// The vents at full charge, brighter than any firing makes them.
const FULL_CHARGE: f64 = 1.33;

/// Scripted time is met by the first frame at or past it.
const EPSILON: f64 = 1e-9;

#[derive(Clone, Copy)]
struct Frame {
    /// Since the first bolt would be fired.
    at: f64,
    /// Since the last shot, the charged one included.
    since_shot: Option<f64>,
    charge: Option<f32>,
    shown: f32,
}

/// Fire `bolts` bolts. With `charges`, hold a charge from when the next would
/// fall due until it is full, and let go. Then watch the vents cool.
fn play(hz: u32, limited: bool, bolts: u32, charges: bool) -> Vec<Frame> {
    let mut stage = dev_mod();
    stage.enabled = limited;
    stage.dt = 1.0 / f64::from(hz);
    stage.source = weapon_source("rpg", "model.gltf");
    let mut descriptors = stage.content.entities.to_vec();
    for weapon in descriptors.iter_mut().filter_map(|d| d.weapon.as_mut()) {
        weapon.viewmodel = Some(MODEL.to_owned());
        // The fixtures hold a primary charge, so give the plasma's to it.
        if let Some(charged) = weapon.secondary.take_if(|lane| lane.charge.is_some()) {
            weapon.primary = charged;
        }
    }
    stage.content.replace_entity_types(descriptors);
    let pawn = stage.spawn_pawn();
    let weapon = stage.give(pawn, 0, PLASMA);
    stage.mount_in_hand(pawn, PLASMA);
    stage.frames(30);

    let begun = stage.time;
    let charge_at = f64::from(bolts) * BOLT_GAP;
    // One past the last tick, no charge is ever begun.
    let mut ticks = if charges { 0 } else { CHARGE_TICKS + 2 };
    let (mut fired, mut last_shot) = (0, None);
    let mut frames = vec![];
    while stage.time < begun + charge_at + CHARGE_S + 2.5 {
        let at = stage.time - begun;
        let mut shoots = false;
        if fired < bolts && at >= f64::from(fired) * BOLT_GAP - EPSILON {
            fired += 1;
            shoots = true;
        }
        // Tick 0 begins the charge, and the one after full lets it go.
        while ticks <= CHARGE_TICKS + 1 && at >= charge_at + f64::from(ticks) / 60.0 - EPSILON {
            let release = (ticks > CHARGE_TICKS).then_some(ActivationRelease {
                token: CHARGE,
                release_tick: ticks,
            });
            shoots |= release.is_some();
            let input = ActivationInput {
                initiation: (ticks == 0).then_some(CHARGE),
                release,
                ..Default::default()
            };
            stage.edit::<WeaponComponent>(weapon, |weapon| charge_tick(weapon, ticks, input));
            ticks += 1;
        }
        if shoots {
            last_shot = Some(stage.time);
        }
        let since_shot = last_shot.map(|shot| stage.time - shot);
        let shots = [shot(pawn, PLASMA)];
        stage.frame_firing(FrameShots {
            weapon: if shoots { &shots } else { &[] },
            ..Default::default()
        });
        let shown = stage.in_hand().unwrap().strength();
        assert_eq!(stage.mount(pawn, 0), shown, "third person");
        let held = stage.registry.get_component::<WeaponComponent>(weapon);
        frames.push(Frame {
            at,
            since_shot,
            charge: postretro_sim::weapon::held_charge::held_charge(held.unwrap())
                .map(|(_, fraction)| fraction),
            shown,
        });
    }
    frames
}

#[test]
fn the_dev_plasma_charges_from_the_heat_its_bolts_leave() {
    let glow = dev_mod().descriptor(PLASMA).glow.unwrap();
    assert_eq!(
        glow.uncharged,
        UnchargedGlow::ByVisualHeat {
            cold: level(0.0),
            hot: level(1.0),
            visual_heat: VisualHeat {
                heat_per_shot: 7.5,
                hot_at: 100.0,
                cool_per_second: 33.0,
                cool_delay_ms: 500.0,
                easing: PresentationEasing::EaseIn,
            },
        }
    );
    assert_eq!(glow.full, Some(level(FULL_CHARGE as f32)));
    // Both looks of the rifle have vents to light.
    for gltf in ["model.gltf", "exo_red.gltf"] {
        assert!(!weapon_source("rpg", gltf).is_dark(), "{gltf}");
    }
}

/// The vents' level at `heat`, a fraction of `hotAt`: a cubic ease-in to 1.
fn vents(heat: f64) -> f64 {
    heat.powi(3)
}

#[track_caller]
fn near(actual: f32, expected: f64, what: &str) {
    assert!(
        (f64::from(actual) - expected).abs() < 1e-3,
        "{what}: {actual} != {expected}"
    );
}

/// The first frame at or past `at`.
fn level_at(frames: &[Frame], at: f64) -> f32 {
    let frame = frames.iter().find(|frame| frame.at >= at - EPSILON);
    frame.expect("a frame so late").shown
}

// Every frame, of a tap, a short burst and a full count, with and without a
// charge after it, follows the heat the shots left and the charge held over it.
#[test]
fn the_dev_plasma_follows_its_shots_and_its_charge() {
    let cooled = |heat: f64, since: f64| (heat - 0.33 * (since - 0.5).max(0.0)).max(0.0);
    for (bolts, charges) in [
        (0, true),
        (8, false),
        (8, true),
        (FULL_BURST, false),
        (FULL_BURST, true),
    ] {
        let frames = play(60, false, bolts, charges);
        let mut warmth: f64 = 0.0;
        for (index, frame) in frames.iter().enumerate() {
            if frame.since_shot == Some(0.0) {
                let before = index
                    .checked_sub(1)
                    .and_then(|before| Some(cooled(warmth, frames[before].since_shot? + DT)));
                warmth = (before.unwrap_or(0.0) + 0.075).min(1.0);
            }
            let idle = vents(cooled(warmth, frame.since_shot.unwrap_or(0.0)));
            let charge = f64::from(frame.charge.unwrap_or(0.0));
            near(
                frame.shown,
                idle * (1.0 - charge) + FULL_CHARGE * charge,
                &format!("{bolts} bolts, charge {charges}, at {:.3}", frame.at),
            );
        }
    }
}

#[test]
fn the_dev_plasma_builds_late_in_a_burst_then_holds_and_fades() {
    let frames = play(60, false, FULL_BURST, false);
    let after = |bolts: u32| level_at(&frames, f64::from(bolts - 1) * BOLT_GAP);
    near(after(5), 0.0527, "after 5 bolts");
    near(after(8), 0.216, "after 8 bolts");
    near(after(12), 0.729, "after 12 bolts");
    assert_eq!(after(14), 1.0, "after 14 bolts");
    assert_eq!(after(20), 1.0, "after 20 bolts");
    let last_shot = 19.0 * BOLT_GAP;
    near(level_at(&frames, last_shot + 0.5), 1.0, "before cooling");
    near(level_at(&frames, last_shot + 1.5), 0.3008, "cooling");
    assert!(level_at(&frames, last_shot + 3.4) > 0.0, "still fading");
    assert_eq!(level_at(&frames, last_shot + 3.6), 0.0, "faded");
}

// The heat goes on cooling under a charge. After a full burst the vents dip a
// little before they climb. The shot adds one bolt's heat to what is left, so a
// charge that began hot leaves them faintly lit.
#[test]
fn the_dev_plasma_charges_from_cold_and_from_warm() {
    for (bolts, begins, early, half_way, after_shot) in [
        (0, 0.0, 0.3325, 0.665, 0.0004),
        (8, 0.216, 0.4614, 0.6949, 0.0022),
        (FULL_BURST, 1.0, 0.9992, 0.9177, 0.154),
    ] {
        let frames = play(60, false, bolts, true);
        let what = |moment: &str| format!("after {bolts} bolts, {moment}");
        let charge_at = f64::from(bolts) * BOLT_GAP;
        let held = |frame: &&Frame| frame.charge.is_some();
        let begun = frames.iter().find(held).unwrap();
        near(begun.shown, begins, &what("as the charge begins"));
        let at_charge = |least: f32| {
            let reached = |frame: &&Frame| frame.charge.is_some_and(|charge| charge >= least);
            frames.iter().find(reached).unwrap().shown
        };
        near(at_charge(0.25), early, &what("a quarter charged"));
        near(at_charge(0.5), half_way, &what("half charged"));
        let released = frames.iter().rposition(|frame| frame.charge.is_some());
        let released = released.unwrap() + 1;
        assert!(frames[released].at > charge_at + CHARGE_S);
        let at_full = frames[released - 1].shown;
        near(at_full, FULL_CHARGE, &what("at full charge"));
        near(frames[released].shown, after_shot, &what("as it fires"));
        assert_eq!(frames.last().unwrap().shown, 0.0, "{}", what("cooled"));
    }
}

#[test]
fn the_dev_plasma_glows_within_the_flash_limit() {
    for hz in [30_u32, 60, 144, 240] {
        for (bolts, charges) in [
            (0, true),
            (8, true),
            (FULL_BURST, false),
            (FULL_BURST, true),
        ] {
            let asked = play(hz, false, bolts, charges);
            let shown = play(hz, true, bolts, charges);
            let bolts_end = f64::from(bolts) * BOLT_GAP;
            let release_at = bolts_end + if charges { CHARGE_S } else { 0.0 };
            let dt = 1.0 / f64::from(hz);
            // The most the limiter holds back, and for how long.
            let gap = |from: f64, to: f64| {
                let off = asked
                    .iter()
                    .zip(&shown)
                    .filter(|(asked, _)| (from..to).contains(&asked.at))
                    .map(|(asked, shown)| (asked.shown - shown.shown).abs());
                let late = off.clone().filter(|&off| off > 1e-3).count() as f64 * dt;
                (off.fold(0.0, f32::max), late)
            };
            let (warming, charging) = (gap(0.0, bolts_end), gap(bolts_end, release_at));
            let after = gap(release_at, f64::MAX);
            let steps: Vec<f32> = shown.iter().map(|frame| frame.shown).collect();
            let transitions = worst_transitions_at(&steps, dt);
            let what = format!("{hz} Hz, {bolts} bolts, charge {charges}");
            assert!(transitions <= 6, "{what}: {transitions} transitions");
            // The limiter moves a glow by 4 a second at most. The steepest bolt
            // adds 0.2, so it lands in 0.05 s, well before the next one. All the
            // bolts together add 1, and the release takes off 1.33 at most.
            assert!(warming.0 < 0.2, "{what}: {warming:?} while warming");
            assert!(warming.1 < 1.0 / 4.0, "{what}: {warming:?} while warming");
            assert!(charging.0 < 1e-3, "{what}: {charging:?} while charging");
            if charges {
                assert!(
                    after.1 < FULL_CHARGE / 4.0,
                    "{what}: {after:?} after the release"
                );
            } else {
                assert!(after.0 < 1e-3, "{what}: {after:?} while fading");
            }
        }
    }
}
