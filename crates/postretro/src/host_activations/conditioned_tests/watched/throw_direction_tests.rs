// Which way a throw leaves on every peer, over links that lose and reorder what
// the peers are told.
// See: context/lib/entity_model.md §8

use super::struck_body_tests::{arms, bursts, facing_a_body, fired_from, throwing_bolts};
use super::throws::{MOSS, THREE_WAYS, WAYS, block, content, throws, walled};
use super::*;

/// Metres the wall comes nearer for each metre to the right.
const SLANT: f32 = 0.5;

/// Two rays of one shot, and then one bolt, at a wall that faces aside.
#[test]
fn each_contact_throws_its_own_ways_once_on_every_peer_over_a_lossy_link() {
    let wall = Vec3::new(-SLANT, 0.0, 1.0).normalize();
    for (bolts, contacts) in [(false, 2), (true, 1)] {
        let mut cast = arms();
        if bolts {
            cast = throwing_bolts(cast);
        } else {
            cast.edit(0, |_, weapon| {
                weapon.pellet_count = 2;
                weapon.spread_degrees = 8.0;
            });
        }
        let mut watched = facing_a_body(cast, false, lossy());
        watched.fixture.world = walled(&watched.fixture.world, MOSS, SLANT);
        watched.watch_and_settle(lossy());
        watched.press(firing(), 120);

        let three_ways = block(Some(THREE_WAYS), None);
        let data = content(&watched, three_ways, block(None, None), None);
        for (peer, raised) in bursts(&mut watched) {
            let eye = fired_from(&watched, &peer);
            let case = format!("bolts {bolts}, on the {peer}");
            assert_eq!(raised.len(), contacts, "{case}");
            let mut shots = Vec::new();
            for burst in &raised {
                let throws = throws(&watched.fixture.world, &[], &data, burst);
                assert_eq!(throws.len(), WAYS.len(), "{case}");
                let one_tick = throws.iter().all(|throw| throw.tick == raised[0].tick);
                assert!(one_tick, "{case}: one tick's contacts");
                let shot = if bolts {
                    Vec3::NEG_Z
                } else {
                    (burst.point - eye).normalize()
                };
                for (name, way) in [
                    ("shot", shot),
                    ("reflect", shot - wall * (2.0 * shot.dot(wall))),
                    ("normal", wall),
                ] {
                    let throw = throws.iter().find(|throw| throw.sprite == name).unwrap();
                    let left = throw.way;
                    assert!(left.distance(way) < 0.03, "{case}: {name} left {left}");
                }
                shots.push(shot);
            }
            if let [one, other] = shots[..] {
                assert!(one.distance(other) > 1.0e-3, "{case}: two rays");
            }
        }
    }
}
