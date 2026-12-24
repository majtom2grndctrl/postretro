// Tests: the dev mod's own glows as the frame shows them, and how far the
// limiter softens the rocket's exhaust.
// See: context/lib/testing_guide.md

use postretro_entities::components::light::LightComponent;
use postretro_entities::components::mesh::MeshComponent;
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
    let series = |enabled| {
        let mut stage = dev_mod();
        stage.enabled = enabled;
        let rocket = rocket(&stage);
        let authored = rocket.visual.light.as_ref().unwrap().intensity;
        let id = super::limiter_tests::host_projectile(&mut stage, rocket);
        let mut packed = super::limiter_tests::PackedLight::default();
        let (mut body, mut light) = (vec![], vec![]);
        for _ in 0..120 {
            stage.frame();
            body.push(stage.body(id));
            let red = stage
                .registry
                .get_component::<LightComponent>(id)
                .unwrap()
                .color[0];
            light.push(packed.red(&mut stage) / (authored * red));
        }
        (body, light)
    };
    for (limiter, (body, light)) in [("off", series(false)), ("on", series(true))] {
        for (name, shown) in [("body", &body), ("light", &light)] {
            let (min, max) = shown.iter().fold((f32::MAX, f32::MIN), |(min, max), &v| {
                (min.min(v), max.max(v))
            });
            let transitions = worst_transitions(shown);
            println!(
                "rocket {name}, limiter {limiter}: min {min:.3}, max {max:.3}, \
                 {transitions} transitions in the worst second"
            );
            if limiter == "on" {
                assert!(transitions <= 6, "{name}: {transitions}");
            }
        }
        for (body, light) in body.iter().zip(&light) {
            assert!((body - light).abs() < 1e-5, "{body} != {light}");
        }
        if limiter == "off" {
            // The instance's phase shifts the loop, so match it at any offset.
            let worst = |offset: f32| {
                body.iter()
                    .enumerate()
                    .map(|(n, v)| (v - old_pulse(offset + n as f32 / 60.0)).abs())
                    .fold(0.0, f32::max)
            };
            let best = (0..2000)
                .map(|n| worst(n as f32 / 2000.0))
                .fold(f32::MAX, f32::min);
            assert!(best < 0.01, "off the old pulse by {best}");
        }
    }
}

#[test]
fn the_dev_weapons_and_warrior_show_their_glows_through_the_limiter() {
    let mut stage = dev_mod();
    let hot = stage.descriptor("coop_heat_test").glow;
    assert!(matches!(
        hot,
        Some(WeaponGlowDescriptor::ByHeat {
            overheated: Some(_),
            ..
        })
    ));
    let charged = stage.descriptor("reference_shotgun").glow;
    assert!(matches!(
        charged,
        Some(WeaponGlowDescriptor::ByCharge { .. })
    ));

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
    let shown: Vec<f32> = (0..240)
        .map(|_| {
            stage.frame();
            stage.body(id)
        })
        .collect();
    let swing = shown.iter().fold(0.0f32, |max, &v| max.max(v))
        - shown.iter().fold(1.0f32, |min, &v| min.min(v));
    assert!(swing > 0.85, "the breath shows whole: {swing}");
}
