// What one shot throws on the shooter, the host and a watcher, each by its own
// content: off a body, a declared surface, an unclaimed one and a moving door.
// See: context/lib/entity_model.md §8

use glam::Quat;
use postretro_foundation::{ImpactBlock, WeaponImpactThrow};

use super::struck_body_tests::{arms, bursts, facing_a_body, throwing_bolts};
use super::throws::{MOSS, TILE, block, content, facing, thrown};
use super::*;
use crate::collision::test_movers::textured_door_slab;
use crate::mod_digest::mod_compatibility_digest_from_registry;

const DOOR: u32 = 3;

#[test]
fn a_ray_and_a_bolt_throw_what_the_thing_they_strike_declares_on_every_peer() {
    for bolts in [false, true] {
        for (wall, expected) in [(None, "gore"), (Some(MOSS), "spores"), (Some(TILE), "grit")] {
            let cast = if bolts {
                throwing_bolts(arms())
            } else {
                arms()
            };
            let mut watched = facing(cast, wall);
            watched.press(firing(), 60);
            let (moss, body) = (block(Some("spores"), None), block(Some("gore"), None));
            let data = content(&watched, moss, body, None);
            for (peer, raised) in bursts(&mut watched) {
                let case = format!("{expected}, bolts {bolts}, on the {peer}");
                let [burst] = raised.as_slice() else {
                    panic!("{case}: {} bursts", raised.len());
                };
                let level = &watched.fixture.world;
                assert_eq!(thrown(level, &[], &data, burst), expected, "{case}");
            }
        }
    }
}

/// The first weapon's type has no row on what it strikes, and the second's has.
/// A body that throws nothing for the first throws what its weapon adds.
#[test]
fn damage_type_rows_and_what_a_weapon_brings_hold_on_every_peer() {
    let arc = || "arc".to_owned();
    let weapons = [
        None,
        Some(WeaponImpactThrow::Add(arc())),
        Some(WeaponImpactThrow::Replace(arc())),
    ];
    for (wall, expected) in [
        (
            Some(MOSS),
            [
                ["spores", "scorch"],
                ["spores+arc", "scorch+arc"],
                ["arc", "arc"],
            ],
        ),
        (None, [["", "gore"], ["arc", "gore+arc"], ["arc", "arc"]]),
    ] {
        let mut watched = facing(arms(), wall);
        watched.press(firing(), 1);
        watched.press(selecting(1), 60);
        watched.press(firing(), 60);
        let raised = bursts(&mut watched);
        for (weapons, expected) in weapons.iter().zip(expected) {
            let moss = block(Some("spores"), Some("scorch"));
            let body = block(None, Some("gore"));
            let mut data = content(&watched, moss, body, weapons.clone());
            // A mod default's row never stands in for one a surface leaves out.
            let defaults = data.impact_defaults.surface.as_mut().unwrap();
            let row = ImpactBlock::throwing("ash").any;
            defaults.by_damage_type.insert("kinetic".to_owned(), row);
            for (peer, raised) in &raised {
                let throws: Vec<_> = raised
                    .iter()
                    .map(|burst| thrown(&watched.fixture.world, &[], &data, burst))
                    .collect();
                assert_eq!(throws, expected, "{weapons:?} on the {peer}");
            }
        }
    }
}

#[test]
fn a_sliding_doors_face_throws_its_effect_and_the_default_on_a_peer_without_the_door() {
    for bolts in [false, true] {
        let cast = if bolts {
            throwing_bolts(arms())
        } else {
            arms()
        };
        let mut watched = facing(cast, None);
        let without = watched.watch_and_settle(LinkConfig::perfect());
        watched.watchers[without].doorless = true;
        // It slides across the shot, in front of the target.
        watched.fixture.doors.colliders = vec![textured_door_slab(DOOR, 2.0, 3.0, 0.25, MOSS)];
        for tick in 0..60u8 {
            let along = 0.02 * f32::from(tick);
            let place = Vec3::new(along, -1.0, -3.0);
            let poses = &mut watched.fixture.doors.poses;
            poses.set(DOOR, place, Quat::IDENTITY);
            watched.step(if tick == 0 { firing() } else { neutral() });
        }
        let (moss, body) = (block(Some("spores"), None), block(Some("gore"), None));
        let data = content(&watched, moss, body, None);
        for (peer, raised) in bursts(&mut watched) {
            let case = format!("bolts {bolts}, on the {peer}");
            let [burst] = raised.as_slice() else {
                panic!("{case}: {} bursts", raised.len());
            };
            let fixture = &watched.fixture;
            let (doors, expected) = if peer == format!("watcher {without}") {
                (&[][..], "grit")
            } else {
                (fixture.doors.colliders.as_slice(), "spores")
            };
            assert_eq!(
                thrown(&fixture.world, doors, &data, burst),
                expected,
                "{case}"
            );
        }
    }
}

#[test]
fn each_peer_throws_what_its_own_content_says() {
    let named = |effect| block(Some(effect), None);
    for (wall, hosts_own) in [(Some(MOSS), "spores+arc"), (None, "gore+arc")] {
        let mut watched = facing(arms(), wall);
        watched.press(firing(), 60);
        let arc = WeaponImpactThrow::Add("arc".to_owned());
        let hosts = content(&watched, named("spores"), named("gore"), Some(arc));
        let unknown = WeaponImpactThrow::Add("nowhere".to_owned());
        let watchers = content(&watched, named("ash"), named("ash"), Some(unknown));
        assert_eq!(
            mod_compatibility_digest_from_registry(&watchers),
            mod_compatibility_digest_from_registry(&hosts),
            "the host admits it"
        );
        for (peer, raised) in bursts(&mut watched) {
            let (data, expected) = match peer.as_str() {
                "watcher 0" => (&watchers, "ash"),
                _ => (&hosts, hosts_own),
            };
            let throws: Vec<_> = raised
                .iter()
                .map(|burst| thrown(&watched.fixture.world, &[], data, burst))
                .collect();
            assert_eq!(throws, [expected], "{peer}");
        }
    }
}

/// The host has removed the body by the time it hears of the hit.
#[test]
fn a_body_removed_first_throws_its_own_effect_and_one_nobody_knows_the_default() {
    for bolts in [false, true] {
        for (known, expected) in [(true, "gore"), (false, "ash")] {
            let cast = if bolts {
                throwing_bolts(arms())
            } else {
                arms()
            };
            let mut watched = if known {
                facing_a_body(cast, false, delayed(100))
            } else {
                let mut watched = Watched::new(cast, delayed(100));
                watched.watch_and_settle(LinkConfig::perfect());
                watched
            };
            watched.press(firing(), 1);
            if known {
                watched.fixture.remove_target();
            }
            watched.idle(120);
            let mut data = content(&watched, block(None, None), block(Some("gore"), None), None);
            data.impact_defaults.body = Some(block(Some("ash"), None));
            for (peer, raised) in bursts(&mut watched) {
                let throws: Vec<_> = raised
                    .iter()
                    .map(|burst| thrown(&watched.fixture.world, &[], &data, burst))
                    .collect();
                assert_eq!(throws, [expected], "bolts {bolts}, on the {peer}");
            }
        }
    }
}
