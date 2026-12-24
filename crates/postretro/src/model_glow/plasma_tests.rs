// Tests: the dev plasma rifle's vents, warmed by its bolts and brought to full
// by its charge, as asked for and through the limiter.
// See: context/lib/testing_guide.md

use postretro_entities::components::weapon::WeaponComponent;
use postretro_foundation::{ActivationInput, ActivationRelease, UnchargedGlow, VisualHeat};

use super::FrameShots;
use super::dev_content_tests::{dev_mod, weapon_source};
use super::glow_test_fixtures::*;
use super::visual_heat_tests::shot;

const PLASMA: &str = "reference_plasma_bolt";
/// The primary's recovery.
const BOLT_GAP: f64 = 0.13;
/// The secondary's full charge, in seconds and in fixed ticks.
const CHARGE_S: f64 = 2.0;
const CHARGE_TICKS: u32 = 120;

/// Scripted time is met by the first frame at or past it.
const EPSILON: f64 = 1e-9;

#[derive(Clone, Copy)]
struct Frame {
    /// Since the first bolt, or since the charge began if none was fired.
    at: f64,
    /// Since the last shot, the charged one included.
    since_shot: Option<f64>,
    charge: Option<f32>,
    shown: f32,
}

/// Fire `bolts` bolts, hold a charge from when the next would fall due until it
/// is full, let go, and watch the vents cool.
fn play(hz: u32, limited: bool, bolts: u32) -> Vec<Frame> {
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
    let (mut fired, mut ticks, mut last_shot) = (0, 0, None);
    let mut frames = vec![];
    while stage.time < begun + charge_at + CHARGE_S + 1.0 {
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
        let shown = stage.glow.first_person().unwrap().strength();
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
            hot: level(0.7),
            visual_heat: VisualHeat {
                heat_per_shot: 12.5,
                hot_at: 100.0,
                cool_per_second: 67.0,
                cool_delay_ms: 250.0,
            },
        }
    );
    assert_eq!(glow.full, Some(level(1.0)));
    // Both looks of the rifle have vents to light.
    for gltf in ["model.gltf", "exo_red.gltf"] {
        assert!(!weapon_source("rpg", gltf).is_dark(), "{gltf}");
    }
}

// Eight bolts reach 0.7. The charge then blends from the heat left at each
// moment to full, so a warm gun's vents rise, dip as the heat runs out under a
// young charge, and climb. The shot it fires leaves one bolt's heat.
#[test]
fn the_dev_plasma_warms_climbs_from_there_and_cools() {
    let near = |actual: f32, expected: f64, what: &str| {
        assert!(
            (f64::from(actual) - expected).abs() < 1e-4,
            "{what}: {actual} != {expected}"
        );
    };
    let cooled = |heat: f64, since: f64| (heat - 0.67 * (since - 0.25).max(0.0)).max(0.0);
    for bolts in [0_u32, 8] {
        let frames = play(60, false, bolts);
        let charge_at = f64::from(bolts) * BOLT_GAP;
        let released = frames
            .iter()
            .position(|frame| frame.charge.is_none() && frame.at > charge_at + 1.0)
            .unwrap();
        let mut warmth: f64 = 0.0;
        for (index, frame) in frames.iter().enumerate() {
            if frame.since_shot == Some(0.0) {
                let before = index
                    .checked_sub(1)
                    .and_then(|before| Some(cooled(warmth, frames[before].since_shot? + DT)));
                warmth = (before.unwrap_or(0.0) + 0.125).min(1.0);
            }
            let heat = 0.7 * cooled(warmth, frame.since_shot.unwrap_or(0.0));
            let charge = f64::from(frame.charge.unwrap_or(0.0));
            near(
                frame.shown,
                heat * (1.0 - charge) + charge,
                &format!("{bolts} bolts at {:.3}", frame.at),
            );
        }

        let held = frames.iter().find(|frame| frame.charge.is_some());
        let warm = if bolts == 0 { 0.0 } else { 0.7 };
        near(held.unwrap().shown, warm, "as the charge begins");
        near(frames[released - 1].shown, 1.0, "at full charge");
        near(frames[released].shown, 0.7 * 0.125, "as it fires");
        near(frames.last().unwrap().shown, 0.0, "cooled");
    }
}

#[test]
fn the_dev_plasma_glows_within_the_flash_limit() {
    for hz in [30_u32, 60, 144, 240] {
        for bolts in [0_u32, 8] {
            let (asked, shown) = (play(hz, false, bolts), play(hz, true, bolts));
            let charge_at = f64::from(bolts) * BOLT_GAP;
            let release_at = charge_at + CHARGE_S;
            let gap = |from: f64, to: f64| {
                asked
                    .iter()
                    .zip(&shown)
                    .filter(|(asked, _)| (from..to).contains(&asked.at))
                    .map(|(asked, shown)| (asked.shown - shown.shown).abs())
                    .fold(0.0, f32::max)
            };
            let dt = 1.0 / f64::from(hz);
            let (warm_up, charging) = (gap(0.0, charge_at), gap(charge_at, release_at));
            let release = gap(release_at, f64::MAX);
            // How long after the release what shows meets what is asked for.
            let behind = asked
                .iter()
                .zip(&shown)
                .filter(|(asked, shown)| {
                    asked.at >= release_at && (asked.shown - shown.shown).abs() > 1e-3
                })
                .count() as f64
                * dt;
            let steps: Vec<f32> = shown.iter().map(|frame| frame.shown).collect();
            let transitions = worst_transitions_at(&steps, dt);
            println!(
                "plasma at {hz} Hz after {bolts} bolts: behind by {warm_up:.4} warming, \
                 {charging:.4} charging, {release:.4} on release for {:.0} ms, {transitions} \
                 transitions",
                behind * 1000.0
            );
            assert!(transitions <= 6, "{hz} Hz: {transitions} transitions");
            // Bolts and charge show as asked, near enough. Only the release, a
            // fall no limited glow may make at once, visibly takes its time.
            assert!(warm_up < 0.08, "{hz} Hz: {warm_up} behind while warming");
            assert!(charging < 1e-3, "{hz} Hz: {charging} behind while charging");
            assert!(behind < 0.25, "{hz} Hz: {behind} s to follow the release");
        }
    }
}
