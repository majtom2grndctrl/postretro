// The bursts one shot throws on the shooter, the host and a watcher: once each,
// alike in what they struck, which weapon struck it and which way the shot flew.
// See: context/lib/networking.md §Presentation events vs. replicated state

use postretro_entities::EntityTypeDescriptor;
use postretro_foundation::defense::HandleRef;
use postretro_foundation::{AuthoredHandle, ImpactParticleRequest, ImpactTarget};

use super::super::receive_alternate::{descriptor_named, dev_mod_descriptors};
use super::*;

pub(super) const BODY: &str = "crate";
/// Kills whatever [`Fixture::weaken_target`] leaves this much.
const ONE_HIT: f32 = 1.0;

/// Four rifles that deal `kinetic`, `shock` from the second, and are dead straight.
pub(super) fn arms() -> Cast {
    let mut cast = Cast::new(timed(300, 250));
    for slot in 0..SLOT_NAMES.len() {
        let name = if slot == 1 { "shock" } else { "kinetic" };
        cast.edit(slot, |_, weapon| {
            weapon.damage_type = Some(AuthoredHandle::from_handle(&HandleRef::DamageType {
                name: name.into(),
            }));
            weapon.bloom_per_shot_degrees = 0.0;
            weapon.movement_spread_degrees = 0.0;
            weapon.spread_vertical_bias = 0.0;
        });
    }
    cast
}

/// The first weapon throws bolts that take a few ticks to reach the target.
pub(super) fn throwing_bolts(mut cast: Cast) -> Cast {
    let bolt = descriptor(true, false, 1, "press");
    cast.edit(0, |_, weapon| {
        weapon.resolution = bolt.resolution;
        weapon.projectile = bolt.projectile;
        weapon.muzzle_offset = None;
    });
    cast
}

/// The first weapon is a blade long enough to reach the target from the start.
fn striking(mut cast: Cast) -> Cast {
    cast.edit(0, |_, weapon| {
        let blade = serde_json::json!({
            "damage": 5, "range": 20.0, "resolution": "melee",
            "primary": { "trigger": "press", "recoveryMs": 0, "steps": [{
                "kind": "strike", "name": "lunge", "arc": 60, "swingMs": 200,
                "window": { "startMs": 0, "endMs": 60 },
            }] },
            "lowerMs": 0, "raiseMs": 0,
        });
        let blade: WeaponDescriptor = serde_json::from_value(blade).unwrap();
        let damage_type = weapon.damage_type.take();
        *weapon = blade.validate().unwrap();
        weapon.damage_type = damage_type;
    });
    cast
}

/// What the target is, wherever a peer looks it up.
fn body(enemy: bool) -> EntityTypeDescriptor {
    let (_, entities) = dev_mod_descriptors();
    let mut body = descriptor_named(&entities, "reference_rifle");
    body.canonical_name = Some(BODY.into());
    (body.weapon, body.touchable, body.mesh) = (None, None, None);
    if enemy {
        body.behavior = entities.iter().find_map(|entity| entity.behavior.clone());
        assert!(body.behavior.is_some());
    }
    body
}

/// `cast`'s shooter on `link`, and a watcher who has seen it and the target.
pub(super) fn facing_a_body(mut cast: Cast, enemy: bool, link: LinkConfig) -> Watched {
    cast.descriptors.push(body(enemy));
    let mut watched = Watched::new(cast, link);
    watched.fixture.declare_damage_types(&["kinetic", "shock"]);
    watched.fixture.replicate_target(BODY);
    watched.watch_and_settle(LinkConfig::perfect());
    watched.idle(30);
    watched
}

/// The eye `peer` says a ray left. The fixture's shooter fires from a set one,
/// and the host freezes its own pawn's for the rest.
pub(super) fn fired_from(watched: &Watched, peer: &str) -> Vec3 {
    let eye = Vec3::Y * 0.5;
    if peer == "shooter" {
        return eye;
    }
    let host = watched.fixture.host.borrow();
    let pawn = watched.fixture.host_actors.pawn;
    host.get_component::<Transform>(pawn).unwrap().position + eye
}

/// Every burst each peer has thrown since the last call, in throw order.
pub(super) fn bursts(watched: &mut Watched) -> Vec<(String, Vec<ImpactParticleRequest>)> {
    fn drained(registry: &mut EntityRegistry) -> Vec<ImpactParticleRequest> {
        let mut thrown = Vec::new();
        registry.drain_impact_particle_requests_into(&mut thrown);
        thrown
    }
    let mut peers = vec![
        (
            "shooter".to_owned(),
            drained(&mut watched.fixture.local.borrow_mut()),
        ),
        (
            "host".to_owned(),
            drained(&mut watched.fixture.host.borrow_mut()),
        ),
    ];
    for (index, watcher) in watched.watchers.iter_mut().enumerate() {
        peers.push((
            format!("watcher {index}"),
            drained(&mut watcher.peer.registry),
        ));
    }
    peers
}

/// What a burst says of its shot: weapon, then damage type.
fn shot_of(burst: &ImpactParticleRequest) -> (Option<&str>, Option<&str>) {
    (
        burst.shot.weapon.as_deref(),
        burst.shot.damage_type.as_deref(),
    )
}

#[track_caller]
fn assert_one_burst_each_on(watched: &mut Watched, target: &ImpactTarget, case: &str) {
    for (peer, thrown) in bursts(watched) {
        let [burst] = thrown.as_slice() else {
            panic!("{case}: {} bursts on the {peer}", thrown.len());
        };
        assert_eq!(&burst.target, target, "{case}: {peer}");
        assert_eq!(shot_of(burst), (ORIGIN, Some("kinetic")), "{case}: {peer}");
        assert!(burst.direction.dot(Vec3::NEG_Z) > 0.95, "{case}: {peer}");
    }
}

#[test]
fn a_killing_shot_names_its_body_once_on_every_peer() {
    for (enemy, bolts) in [(false, false), (true, false), (false, true), (true, true)] {
        let case = format!("enemy {enemy}, bolts {bolts}");
        let cast = if bolts {
            throwing_bolts(arms())
        } else {
            arms()
        };
        let mut watched = facing_a_body(cast, enemy, LinkConfig::perfect());
        watched.fixture.weaken_target(ONE_HIT);
        watched.press(firing(), 1);
        watched.idle_until(|watched| watched.fixture.damage() >= TARGET_HP);
        watched.fixture.remove_target();
        watched.idle(60);
        assert_one_burst_each_on(&mut watched, &ImpactTarget::Body(BODY.into()), &case);
    }
}

#[test]
fn a_shot_at_a_body_the_host_removed_first_still_names_it_on_every_peer() {
    for bolts in [false, true] {
        let cast = if bolts {
            throwing_bolts(arms())
        } else {
            arms()
        };
        let mut watched = facing_a_body(cast, false, delayed(100));
        watched.press(firing(), 1);
        watched.fixture.remove_target();
        watched.idle(120);
        let verdicts = &watched.fixture.verdicts;
        assert!(!verdicts.is_empty(), "bolts {bolts}: the host answered");
        let landed = verdicts.iter().any(|verdict| verdict.hit_accepted);
        assert!(!landed, "bolts {bolts}: it deals nothing");
        let body = ImpactTarget::Body(BODY.into());
        assert_one_burst_each_on(&mut watched, &body, &format!("bolts {bolts}"));
    }
}

#[test]
fn a_body_no_peer_can_name_is_an_unknown_body_and_never_the_world() {
    let mut watched = Watched::new(arms(), LinkConfig::perfect());
    watched.fixture.declare_damage_types(&["kinetic", "shock"]);
    watched.watch_and_settle(LinkConfig::perfect());
    watched.press(firing(), 60);
    assert_one_burst_each_on(&mut watched, &ImpactTarget::UnknownBody, "unknown");
}

#[test]
fn each_burst_names_the_weapon_that_threw_it_through_a_switch() {
    let mut watched = facing_a_body(arms(), false, LinkConfig::perfect());
    watched.press(firing(), 1);
    watched.press(selecting(1), 60);
    watched.press(firing(), 60);
    for (peer, thrown) in bursts(&mut watched) {
        let shots: Vec<_> = thrown.iter().map(shot_of).collect();
        let expected = [(ORIGIN, Some("kinetic")), (TARGET, Some("shock"))];
        assert_eq!(shots, expected, "{peer}");
    }
}

#[test]
fn every_peer_has_each_pellets_own_way_however_late_it_hears() {
    let mut cast = arms();
    cast.edit(0, |_, weapon| {
        weapon.pellet_count = 2;
        weapon.spread_degrees = 8.0;
    });
    let mut watched = facing_a_body(cast, false, LinkConfig::perfect());
    let late = watched.watch_and_settle(LinkConfig::perfect());
    bursts(&mut watched);
    watched.watchers[late].cueless = true;
    watched.press(firing(), 40);
    watched.watchers[late].cueless = false;
    watched.idle(20);

    for (index, (peer, thrown)) in bursts(&mut watched).into_iter().enumerate() {
        let eye = fired_from(&watched, &peer);
        let [one, other] = thrown.as_slice() else {
            panic!("{} bursts on the {peer}", thrown.len());
        };
        for burst in [one, other] {
            let way = (burst.point - eye).normalize();
            assert!(
                burst.direction.distance(way) < 0.02,
                "{peer}: {} for {way}",
                burst.direction
            );
        }
        assert!(one.direction.distance(other.direction) > 1.0e-3, "{peer}");
        // The watchers follow the shooter and the host.
        let ticks_late = one.age_secs / DT;
        if index == 2 + late {
            assert!(ticks_late > 10.0, "{peer}: {ticks_late}");
        } else {
            assert!(ticks_late < 1.0, "{peer}: {ticks_late}");
        }
    }
}

#[test]
fn a_strike_names_its_body_once_on_every_peer_even_one_the_host_removed_first() {
    for removed_first in [false, true] {
        let link = if removed_first {
            delayed(100)
        } else {
            LinkConfig::perfect()
        };
        let mut watched = facing_a_body(striking(arms()), false, link);
        watched.press(firing(), 1);
        if removed_first {
            watched.fixture.remove_target();
        }
        watched.idle(120);
        let body = ImpactTarget::Body(BODY.into());
        let case = format!("removed first {removed_first}");
        assert_one_burst_each_on(&mut watched, &body, &case);
    }
}
