// Tests: the dev mod's own glows as the frame shows them, and how far the
// limiter softens the rocket's exhaust.
// See: context/lib/testing_guide.md

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::light::LightComponent;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_foundation::{ProjectileBodyVisual, ProjectileDescriptor, WeaponGlowDescriptor};

use super::glow_test_fixtures::*;

fn dev_mod() -> Stage {
    Stage::new(crate::level_load::model_tests::dev_descriptors())
}

fn rocket(stage: &Stage) -> ProjectileDescriptor {
    let mut rocket = stage.descriptor("reference_rocket").projectile.unwrap();
    let ProjectileBodyVisual::Model { model, .. } = &mut rocket.visual.body else {
        panic!("the rocket is a model");
    };
    // The rocket's exhaust material glows at strength 17, as this one does.
    *model = BRIGHT_MODEL.to_owned();
    rocket
}

/// The exhaust the glow replaced, `t` in periods.
fn old_pulse(t: f32) -> f32 {
    let turn = std::f32::consts::TAU * t;
    0.55 + 0.33 * (3.0 * turn).sin() + 0.12 * (7.0 * turn + 0.8).sin()
}

#[test]
fn the_dev_rocket_keeps_its_old_pulse_within_the_flash_limit() {
    for hz in [30u32, 60, 144] {
        let dt = 1.0 / f64::from(hz);
        let series = |enabled| {
            let mut stage = dev_mod();
            stage.enabled = enabled;
            stage.dt = dt;
            let rocket = rocket(&stage);
            let authored = rocket.visual.light.as_ref().unwrap().intensity;
            let id = super::limiter_tests::host_projectile(&mut stage, rocket);
            let mut packed = super::limiter_tests::PackedLight::default();
            let (mut body, mut light) = (vec![], vec![]);
            for _ in 0..2 * hz {
                stage.frame();
                body.push(stage.body(id));
                let red = stage
                    .registry
                    .get_component::<LightComponent>(id)
                    .unwrap()
                    .color[0];
                light.push(packed.red(&mut stage) / (authored * red));
            }
            for (body, light) in body.iter().zip(&light) {
                assert!((body - light).abs() < 1e-5, "{body} != {light}");
            }
            body
        };

        let asked = series(false);
        // The instance's phase shifts the loop, so match it at any offset.
        let worst = |offset: f32| {
            asked
                .iter()
                .enumerate()
                .map(|(n, v)| (v - old_pulse(offset + n as f32 * dt as f32)).abs())
                .fold(0.0, f32::max)
        };
        let best = (0..2000)
            .map(|n| worst(n as f32 / 2000.0))
            .fold(f32::MAX, f32::min);
        assert!(best < 0.01, "{hz} Hz: off the old pulse by {best}");

        // Recorded at 60 Hz: 0.864 asked for, 0.792 shown.
        let shown = series(true);
        let transitions = worst_transitions_at(&shown, dt);
        assert!(transitions <= 6, "{hz} Hz: {transitions} transitions");
        let (asked, shown) = (swing(&asked), swing(&shown));
        println!("rocket at {hz} Hz: swing {asked:.3} asked for, {shown:.3} shown");
        assert!(shown > 0.6, "{hz} Hz: flattened to {shown} of {asked}");
    }
}

#[test]
fn the_dev_weapons_and_warrior_show_their_glows_through_the_limiter() {
    let mut descriptors = crate::level_load::model_tests::dev_descriptors();
    for weapon in descriptors.iter_mut().filter_map(|d| d.weapon.as_mut()) {
        // A viewmodel whose materials glow, which the stage's models stand for.
        weapon.viewmodel = Some(MODEL.to_owned());
        // The fixtures hold a primary charge, so give the shotgun's to it.
        if let Some(WeaponGlowDescriptor::ByCharge { .. }) = weapon.glow
            && let Some(charged) = weapon.secondary.take()
        {
            weapon.primary = charged;
        }
    }
    let mut stage = Stage::new(descriptors);
    let pawn = stage.spawn_pawn();
    let rifle = stage.give(pawn, 0, "coop_heat_test");
    let shotgun = stage.give(pawn, 1, "reference_shotgun");
    let settled = |stage: &mut Stage| {
        stage.frames(60);
        stage.glow.first_person().unwrap().strength()
    };
    let near = |actual: f32, expected: f32| {
        assert!((actual - expected).abs() < 1e-3, "{actual} != {expected}");
    };

    near(settled(&mut stage), 0.05);
    stage.set_heat(rifle, 100.0, false);
    near(settled(&mut stage), 1.0);
    stage.set_heat(rifle, 100.0, true);
    let pulse: Vec<f32> = (0..240)
        .map(|_| {
            stage.frame();
            stage.glow.first_person().unwrap().strength()
        })
        .collect();
    assert!(swing(&pulse) > 0.85, "locked out: {}", swing(&pulse));
    let [red, green, _] = stage.glow.first_person().unwrap().color();
    assert!(red > green, "locked out, it pulses red");

    stage.edit::<Inventory>(pawn, |inventory| inventory.active_slot = 1);
    near(settled(&mut stage), 0.05);
    stage.edit::<WeaponComponent>(shotgun, |weapon| hold_charge(weapon, 60));
    near(settled(&mut stage), 1.0);

    let mesh = stage
        .content
        .entities
        .iter()
        .find(|entry| entry.canonical_name.as_deref() == Some("rifle_warrior"))
        .and_then(|entry| entry.mesh.clone())
        .unwrap();
    assert!(mesh.animations["idle_aiming"].glow.is_some());
    assert!(mesh.animations["idle"].glow.is_none());
    let mut warrior = MeshComponent::stateless(MODEL.to_owned());
    warrior.glow = mesh.glow;
    let id = stage.spawn_mesh(warrior);
    let breath: Vec<f32> = (0..240)
        .map(|_| {
            stage.frame();
            stage.body(id)
        })
        .collect();
    assert!(swing(&breath) > 0.85, "the breath: {}", swing(&breath));
}
