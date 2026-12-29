// Which weapon, and which damage type, a throw answers to on every peer: the
// shot's own, whatever has changed hands by the time it lands.
// See: context/lib/networking.md §Presentation events vs. replicated state

use std::f32::consts::FRAC_PI_2;

use glam::Quat;
use postretro_entities::components::projectile_trap::{ProjectileTrapComponent, TrapRequest};
use postretro_foundation::{
    AttackModeNumbers, GLOW_WHITE, GlowLevel, PresentationEasing, UnchargedGlow, VisualHeat,
};
use postretro_render_cpu::emissive_flash::EmissiveFlashSource;
use postretro_render_cpu::flash_limiter::{LimiterFrameInput, pack_limiter_frame};
use postretro_sim::traps::{install::resolve_traps_for_level, issue_trap_request};
use postretro_sim::weapon::ProjectileLaunch;

use super::struck_body_tests::{arms, bursts, facing_a_body, throwing_bolts};
use super::throws::{MOSS, adds, block, content, facing, thrown, throws};
use super::*;
use crate::model_glow::{FrameShots, GlowStage, ModelGlow};
use crate::scripting_systems::light_bridge::LightBridge;

const BOTH_TYPES: [&str; 2] = ["kinetic", "shock"];

/// The first weapon's only mode deals shock in place of its kinetic. The second
/// names no type, and shock is the mod's default. The third is plain kinetic.
#[test]
fn a_mode_or_the_mods_default_names_the_type_on_every_peer() {
    for bolts in [false, true] {
        let mut cast = if bolts {
            throwing_bolts(arms())
        } else {
            arms()
        };
        cast.edit(0, |_, weapon| {
            let zap = json!({
                "name": "zap",
                "damageType": { "kind": "damageType", "name": "shock" },
            });
            weapon.modes = vec![serde_json::from_value(zap).unwrap()];
            weapon.default_mode = Some("zap".into());
            AttackModeNumbers::default().stamp(weapon);
        });
        cast.edit(1, |_, weapon| weapon.damage_type = None);
        let mut watched = facing(cast, Some(MOSS));
        let fixture = &mut watched.fixture;
        fixture.declare_damage_types_by_default(&BOTH_TYPES, Some(1));
        for slot in 0..3 {
            watched.press(selecting(slot), 60);
            watched.press(firing(), 60);
        }
        let moss = block(Some("spores"), Some("scorch"));
        let data = content(&watched, moss, block(None, None), None);
        for (peer, raised) in bursts(&mut watched) {
            let throws: Vec<_> = raised
                .iter()
                .map(|burst| thrown(&watched.fixture.world, &[], &data, burst))
                .collect();
            let expected = ["scorch", "scorch", "spores"];
            assert_eq!(throws, expected, "bolts {bolts}, on the {peer}");
        }
    }
}

/// The first weapon deals kinetic and adds an arc. The second deals shock and
/// adds ash.
fn two_weapons_content(watched: &Watched) -> postretro_entities::DataRegistry {
    let body = block(Some("gore"), Some("scorch"));
    let mut data = content(watched, block(None, None), body, None);
    adds(&mut data, ORIGIN, "arc");
    adds(&mut data, TARGET, "ash");
    data
}

#[test]
fn a_shot_whose_weapon_is_put_away_before_it_lands_throws_that_weapons_own_on_every_peer() {
    let mut cast = throwing_bolts(arms());
    // A second in the air: longer than the switch, and than a watcher draws late.
    cast.edit(0, |_, weapon| {
        weapon.projectile.as_mut().unwrap().speed = 4.0;
    });
    let mut watched = facing(cast, None);
    watched.press(firing(), 1);
    watched.press(selecting(1), 48);
    assert_eq!(watched.fixture.host_active.last().unwrap().1, 1);
    for (peer, log) in watched.peers() {
        assert_eq!(log.last().weapon, TARGET, "in hand on the {peer}");
    }
    for (peer, raised) in bursts(&mut watched) {
        assert!(raised.is_empty(), "still in the air on the {peer}");
    }
    watched.idle(60);
    let data = two_weapons_content(&watched);
    for (peer, raised) in bursts(&mut watched) {
        let throws: Vec<_> = raised
            .iter()
            .map(|burst| thrown(&watched.fixture.world, &[], &data, burst))
            .collect();
        assert_eq!(throws, ["gore+arc"], "{peer}");
    }
}

/// Launch a bolt of the second weapon at the target's left side as an enemy
/// standing there does.
fn launch_an_enemys_bolt(watched: &mut Watched) {
    let fixture = &mut watched.fixture;
    let mut registry = fixture.host.borrow_mut();
    let place = Vec3::new(-4.0, 0.5, -5.0);
    let enemy = registry.spawn(Transform {
        position: place,
        ..Default::default()
    });
    let network = fixture.allocator.stamp(enemy);
    let bolt = descriptor(true, false, 1, "press").projectile.unwrap();
    let mut launch = ProjectileLaunch::for_test(
        place,
        Vec3::X,
        bolt.speed,
        bolt.radius,
        100.0,
        5.0,
        1.0,
        Vec3::ZERO,
        SLOT_NAMES[1].to_owned(),
        bolt,
        None,
    );
    launch.damage_type = registry.damage_type_index(Some("shock"));
    launch.shot_id = Some(ShotId::from_parts(
        network.0,
        fixture.tick,
        ActivationLane::Primary,
        0,
    ));
    let source = sim::ProjectileSource {
        weapon: Some(SLOT_NAMES[1].to_owned()),
        activation: None,
        attackerless: false,
    };
    sim::spawn_projectile(&mut registry, enemy, enemy, launch, None, source).unwrap();
}

/// Fire a trap that stands at the target's right side and holds the first weapon.
fn fire_a_trap(watched: &mut Watched) {
    let fixture = &mut watched.fixture;
    let mut registry = fixture.host.borrow_mut();
    let trap = registry.spawn(Transform {
        position: Vec3::new(4.0, 0.5, -5.0),
        rotation: Quat::from_rotation_y(FRAC_PI_2),
        ..Default::default()
    });
    let component = ProjectileTrapComponent::new(SLOT_NAMES[0].to_owned(), 1000.0, 0.0, false);
    registry.set_component(trap, component).unwrap();
    resolve_traps_for_level(&mut registry, &fixture.descriptors, true);
    issue_trap_request(&mut registry, trap, TrapRequest::Fire);
}

#[test]
fn a_traps_and_an_enemys_bolt_throw_their_own_weapons_on_the_host_and_every_client() {
    let mut watched = facing(throwing_bolts(arms()), None);
    fire_a_trap(&mut watched);
    watched.idle(60);
    launch_an_enemys_bolt(&mut watched);
    watched.idle(60);
    let data = two_weapons_content(&watched);
    for (peer, raised) in bursts(&mut watched) {
        // The fixture's shooter is sent these cues and presents none.
        if peer == "shooter" {
            continue;
        }
        let level = &watched.fixture.world;
        let throws: Vec<Vec<_>> = raised
            .iter()
            .map(|burst| {
                let throws = throws(level, &[], &data, burst).into_iter();
                throws.map(|throw| (throw.sprite, throw.way)).collect()
            })
            .collect();
        let [trap, enemy] = throws.as_slice() else {
            panic!("{} bursts on the {peer}", throws.len());
        };
        for (throws, names, way) in [
            (trap, ["gore", "arc"], Vec3::NEG_X),
            (enemy, ["scorch", "ash"], Vec3::X),
        ] {
            assert_eq!(throws.len(), 2, "{peer}");
            for ((sprite, left), name) in throws.iter().zip(names) {
                assert_eq!(sprite, name, "{peer}");
                assert!(
                    left.distance(way) < 0.01,
                    "{name} left {left} on the {peer}"
                );
            }
        }
    }
}

/// Dark until fired, then half lit by one shot for ten seconds.
fn warming() -> UnchargedGlow {
    let level = |strength| GlowLevel {
        strength,
        color: GLOW_WHITE,
    };
    UnchargedGlow::ByVisualHeat {
        cold: level(0.0),
        hot: level(1.0),
        visual_heat: VisualHeat {
            heat_per_shot: 50.0,
            hot_at: 100.0,
            cool_per_second: 10.0,
            cool_delay_ms: 10_000.0,
            easing: PresentationEasing::Linear,
        },
    }
}

/// The glow of the weapon the watcher draws in the shooter's hand, on a frame
/// that presents the cues it has had since the last.
fn glow_in_hand(watched: &mut Watched, glow: &mut ModelGlow) -> f32 {
    let watcher = &mut watched.watchers[0];
    let pawn = watcher.pawn(&watched.fixture).unwrap();
    let cues = std::mem::take(&mut watcher.cues);
    let elapsed_seconds = DT;
    GlowStage {
        endpoint: None,
        npc_weapons: AiRuntime::new().weapons(),
        suppressed: None,
        quick: None,
        shots: FrameShots {
            observed: &cues,
            ..Default::default()
        },
        anim_time: f64::from(watched.fixture.tick) * f64::from(DT),
        limiter: &pack_limiter_frame(LimiterFrameInput { elapsed_seconds }, false, false),
        source_of: &|_| Some(EmissiveFlashSource::new(1.0, [1.0; 3])),
    }
    .run(
        &mut watcher.peer.registry,
        &watcher.content.data_registry.borrow(),
        glow,
        &mut LightBridge::new(),
    );
    glow.finish_presentation(true);
    glow.mount(pawn, 0).expect("a glowing weapon").strength()
}

#[test]
fn a_shot_heard_after_a_switch_warms_the_weapon_that_fired_it() {
    let mut cast = arms();
    for slot in [0, 1] {
        cast.edit(slot, |_, weapon| weapon.glow = Some(warming().into()));
    }
    let mut watched = facing_a_body(cast, false, LinkConfig::perfect());
    let mut glow = ModelGlow::default();
    assert_eq!(glow_in_hand(&mut watched, &mut glow), 0.0);

    watched.watchers[0].cueless = true;
    watched.press(firing(), 1);
    watched.press(selecting(1), 48);
    assert!(watched.watchers[0].cues.is_empty());
    watched.watchers[0].cueless = false;
    watched.idle(20);
    assert!(!watched.watchers[0].cues.is_empty(), "the shot is heard");
    assert_eq!(watched.watchers[0].log.last().weapon, TARGET);
    assert_eq!(glow_in_hand(&mut watched, &mut glow), 0.0);

    watched.press(selecting(0), 60);
    assert_eq!(watched.watchers[0].log.last().weapon, ORIGIN);
    let warmed = glow_in_hand(&mut watched, &mut glow);
    assert!((warmed - 0.5).abs() < 1.0e-3, "{warmed}");
}
