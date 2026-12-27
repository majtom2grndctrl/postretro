// The host's judgment of a strike's declared contacts, run through production
// intake.
// See: context/lib/networking.md §Combat authority: FIRE vs HIT

use super::allegiance_shot_tests::{player_shooter, same_faction, set_faction};
use super::*;
use crate::ingest_hit_harness_test::{corpse_shot_rule, retaliation_graph};
use crate::teleport_tests::command;
use postretro_combat_model::MeleeShot;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{
    ContactHit, FriendlyFireRowDescriptor, FriendlyFireShots, PLAYER_FACTION_INDEX,
};
use postretro_foundation::{
    ActivationCursor, ActivationLane, ActivationPhase, ActivationProgram, ActivationStep,
    ActivationToken,
};
use std::f32::consts::FRAC_PI_2;

mod cuts;
mod rig;

use rig::*;

/// One declared contact with the target, and the scene it is judged in.
struct Contact {
    tick: u32,
    point: Vec3,
    arrange: fn(&mut Rig),
}

impl Contact {
    /// Mid-window, in the open, well inside the reach and the arc.
    fn plain() -> Self {
        Self {
            tick: FIRST + 2,
            point: at(3.5, 0.0),
            arrange: |_| {},
        }
    }

    fn on(tick: u32) -> Self {
        Self {
            tick,
            ..Self::plain()
        }
    }

    fn touching(point: Vec3) -> Self {
        Self {
            point,
            ..Self::plain()
        }
    }

    fn arranged(arrange: fn(&mut Rig)) -> Self {
        Self {
            arrange,
            ..Self::plain()
        }
    }

    fn rig(&self) -> Rig {
        let mut rig = Rig::new();
        (self.arrange)(&mut rig);
        rig.play_to(FIRST - 2);
        rig.declare(self.tick, vec![rig.target_contact(self.point)]);
        rig.play_to(self.tick);
        rig
    }
}

fn corpse(rig: &mut Rig, shots_pass: bool) {
    let target = rig.f.target;
    let registry = &mut rig.f.registry;
    let brain = BrainComponent::from_graph(&retaliation_graph());
    registry.set_component(target, brain).unwrap();
    registry.bind_npc_life_states(target, Some(&corpse_shot_rule(shots_pass)), None);
    assert!(registry.enter_npc_life_state(target, "dead"));
}

/// The target as an ally, whose row stops the strike and scales it to `damage`.
fn ally(rig: &mut Rig, damage: f32) {
    let target = rig.f.target;
    player_shooter(&mut rig.f);
    set_faction(&mut rig.f, target, PLAYER_FACTION_INDEX);
    rig.f.factions = same_faction(FriendlyFireRowDescriptor {
        shots: Some(FriendlyFireShots::Stop),
        ..FriendlyFireRowDescriptor::damage(damage)
    });
}

/// A wall two metres ahead, as wide as the point at 36 degrees looks past.
fn wall(rig: &mut Rig) {
    rig.f.collision_world = wall_at_x(2.0);
}

/// Every check the host makes of a contact but the open shot's: a contact it
/// refuses, then one it takes.
fn checks() -> [(&'static str, Contact, Contact); 8] {
    [
        (
            "before the window",
            Contact::on(FIRST - 1),
            Contact::on(FIRST),
        ),
        ("after the window", Contact::on(LAST + 1), Contact::on(LAST)),
        (
            "a tick whose command never arrived",
            Contact::arranged(|rig| rig.lost = Some(FIRST + 2)),
            Contact {
                tick: FIRST + 3,
                ..Contact::arranged(|rig| rig.lost = Some(FIRST + 2))
            },
        ),
        (
            "a corpse shots pass",
            Contact::arranged(|rig| corpse(rig, true)),
            Contact::arranged(|rig| corpse(rig, false)),
        ),
        (
            "a row that leaves nothing",
            Contact::arranged(|rig| ally(rig, 0.0)),
            Contact::arranged(|rig| ally(rig, 0.5)),
        ),
        (
            "behind a wall",
            Contact::arranged(wall),
            Contact {
                point: at(3.5, 36.0),
                ..Contact::arranged(wall)
            },
        ),
        (
            "past the reach and its tolerance",
            Contact::touching(at(REACH * HIT_RANGE_TOLERANCE + 0.01, 0.0)),
            Contact::touching(at(REACH * HIT_RANGE_TOLERANCE - 0.01, 0.0)),
        ),
        (
            "outside the arc",
            Contact::touching(at(3.5, ARC * 0.5 + 12.0)),
            Contact::touching(at(3.5, ARC * 0.5 + 2.0)),
        ),
    ]
}

#[test]
fn each_check_refuses_a_contact_whole_and_leaves_the_swing_open_for_another() {
    for (what, refused, _) in checks() {
        let mut rig = refused.rig();
        let target = rig.f.target;
        assert_eq!(rig.hurt(target), 0.0, "{what}");
        assert!(
            rig.health(target).contributor_ledger.entries().is_empty(),
            "{what}: no credit"
        );
        assert_eq!(rig.push(target), Vec3::ZERO, "{what}");
        assert_eq!(
            rig.settled(),
            Settled {
                verdicts: vec![false],
                ..Settled::default()
            },
            "{what}: refused with no policy or event"
        );

        // Seen past the wall, whatever the scene.
        let point = at(3.5, 36.0);
        let (body, net) = rig.bystander(point);
        rig.declare(LAST, vec![rig.contact(net, point)]);
        rig.play_to(LAST);
        rig.step();
        assert_eq!(rig.hurt(body), DAMAGE, "{what}: the swing stays open");
        assert_eq!(
            rig.settled(),
            Settled {
                verdicts: vec![],
                policies: vec![body],
                events: vec![vec![body]],
            },
            "{what}: and has had its verdict"
        );
    }
}

#[test]
fn each_check_takes_the_contact_that_meets_it() {
    for (what, _, taken) in checks() {
        let mut rig = taken.rig();
        let target = rig.f.target;
        assert_eq!(
            rig.settled(),
            Settled {
                verdicts: vec![true],
                policies: vec![target],
                events: vec![vec![target]],
            },
            "not {what}"
        );
        assert!(rig.hurt(target) > 0.0, "not {what}");
        // A corpse takes damage and no push.
        assert_eq!(
            rig.push(target) != Vec3::ZERO,
            !rig.f.registry.npc_is_dead(target),
            "not {what}"
        );
    }
}

#[test]
fn a_refused_record_leaves_the_others_of_its_declaration() {
    for refused_first in [true, false] {
        let mut rig = Rig::new();
        let point = at(3.0, 20.0);
        let (body, net) = rig.bystander(point);
        let mut records = vec![
            rig.target_contact(at(9.0, 0.0)),
            rig.contact(net, point),
            // Itself, which no strike hits.
            rig.contact(rig.f.shot_id.pawn, at(0.0, 0.0)),
            // A body the host does not know.
            rig.contact(u32::MAX, point),
        ];
        if !refused_first {
            records.reverse();
        }
        rig.declare(FIRST, records);
        rig.play_to(FIRST);
        assert_eq!(
            rig.settled(),
            Settled {
                verdicts: vec![true],
                policies: vec![body],
                events: vec![vec![body]],
            }
        );
        assert_eq!(rig.hurt(rig.f.target), 0.0);
    }
}

#[test]
fn a_swing_hits_no_more_bodies_than_the_hosts_own_sweep_would() {
    use postretro_sim::weapon::melee::sweep::MAX_STRIKE_VICTIMS;

    let mut rig = Rig::new();
    let point = at(3.0, 0.0);
    let bodies: Vec<_> = (0..=MAX_STRIKE_VICTIMS)
        .map(|_| rig.bystander(point))
        .collect();
    let records: Vec<_> = bodies
        .iter()
        .map(|&(_, net)| rig.contact(net, point))
        .collect();
    let (first, last) = records.split_at(20);
    rig.declare(FIRST, first.to_vec());
    rig.declare(FIRST + 1, last.to_vec());
    rig.play_to(FIRST + 1);
    let mut struck: Vec<_> = bodies.iter().map(|&(body, _)| body).collect();
    struck.pop();
    assert_eq!(rig.settled().policies, struck);
}

// A declaration may carry more records than any sweep makes, each of them a sight
// line for the host.
#[test]
fn a_declaration_is_judged_no_further_than_one_strike_can_hit() {
    use postretro_sim::weapon::melee::sweep::MAX_STRIKE_VICTIMS;

    for (behind, lands) in [(MAX_STRIKE_VICTIMS - 1, true), (MAX_STRIKE_VICTIMS, false)] {
        let mut rig = Rig::new();
        let target = rig.f.target;
        let mut records = vec![rig.target_contact(at(9.0, 0.0)); behind];
        records.push(rig.target_contact(at(3.5, 0.0)));
        rig.declare(FIRST, records);
        rig.play_to(FIRST);
        assert_eq!(rig.hurt(target) > 0.0, lands, "behind {behind} others");
    }
}

#[test]
fn a_tick_is_judged_once_however_often_it_is_declared() {
    for (again, lands) in [(FIRST, false), (FIRST + 1, false), (FIRST + 2, true)] {
        let mut rig = Rig::new();
        let target = rig.f.target;
        rig.declare(FIRST + 1, vec![rig.target_contact(at(9.0, 0.0))]);
        rig.play_to(FIRST + 1);
        rig.declare(again, vec![rig.target_contact(at(3.5, 0.0))]);
        rig.play_to(FIRST + 2);
        assert_eq!(rig.hurt(target) > 0.0, lands, "{again} after {}", FIRST + 1);
    }
}

// Pinned ordering P14.
#[test]
fn a_victim_named_again_by_the_same_swing_is_hit_once() {
    type Declare = fn(&mut Rig, wire::HitRecord);
    let ways: [(&str, Declare); 2] = [
        ("two declarations", |rig, record| {
            rig.declare(FIRST, vec![record.clone()]);
            rig.declare(FIRST + 1, vec![record]);
        }),
        ("one declaration", |rig, record| {
            rig.declare(FIRST, vec![record.clone(), record]);
        }),
    ];
    for (what, declare) in ways {
        let mut rig = Rig::new();
        let target = rig.f.target;
        let record = rig.target_contact(at(3.5, 0.0));
        declare(&mut rig, record);
        rig.play_to(FIRST + 1);
        assert_eq!(rig.hurt(target), DAMAGE, "{what}");
        assert_eq!(
            rig.settled(),
            Settled {
                verdicts: vec![true],
                policies: vec![target],
                events: vec![vec![target]],
            },
            "{what}"
        );
    }
}

// Pinned ordering P36.
#[test]
fn contacts_that_wait_together_are_judged_each_on_its_own_tick() {
    for first_lands in [true, false] {
        let mut rig = Rig::new();
        let target = rig.f.target;
        let point = at(3.0, 20.0);
        let (second, net) = rig.bystander(point);
        rig.play_to(FIRST - 1);
        let first_point = if first_lands { 3.5 } else { 9.0 };
        rig.declare(FIRST, vec![rig.target_contact(at(first_point, 0.0))]);
        rig.declare(FIRST + 1, vec![rig.contact(net, point)]);
        rig.judge();
        assert_eq!(rig.settled(), Settled::default(), "both wait");

        rig.play_to(FIRST);
        let first: Vec<_> = first_lands.then_some(target).into_iter().collect();
        assert_eq!(
            rig.settled(),
            Settled {
                verdicts: vec![first_lands],
                policies: first.clone(),
                events: first.iter().map(|&body| vec![body]).collect(),
            }
        );
        rig.play_to(FIRST + 1);
        assert_eq!(
            rig.settled(),
            Settled {
                verdicts: vec![],
                policies: vec![second],
                events: vec![vec![second]],
            }
        );
    }
}

#[test]
fn a_contact_hurts_on_its_own_tick_and_pushes_along_the_yaw_of_that_tick() {
    let rightward: KnockbackDescriptor =
        serde_json::from_str(r#"{ "speed": 6.0, "direction": { "right": 1.0 } }"#).unwrap();
    // The client turns a quarter left between the two ticks. Facing +X, its
    // right is +Z; facing -Z, its right is +X.
    let yaw_at = |tick| if tick <= FIRST { AHEAD } else { 0.0 };
    for (tick, right) in [(FIRST, Vec3::Z), (FIRST + 1, Vec3::X)] {
        for point in [at(3.5, 40.0), at(1.0, 0.0)] {
            let mut rig = Rig::new();
            let target = rig.f.target;
            rig.yaw_at = yaw_at;
            let shot = rig.f.shot_mut();
            shot.knockback = Some(rightward);
            shot.melee.as_mut().unwrap().arc_degrees = 360.0;
            rig.declare(tick, vec![rig.target_contact(point)]);
            rig.play_to(tick - 1);
            assert_eq!(rig.hurt(target), 0.0, "no sooner than its tick");
            rig.play_to(tick);
            assert_eq!(rig.hurt(target), DAMAGE);
            let push = rig.push(target);
            assert!(push.distance(right * 6.0) < 1.0e-4, "{push} for {point}");
        }
    }
}

// Regression: the host dropped the zone a declared strike named, so a client's
// swing at the head did body damage while a host's did the head's.
#[test]
fn a_contact_in_a_hit_zone_takes_the_zones_multiplier() {
    for (zone, multiplier) in [(Some("head"), 3.0), (Some("tail"), 1.0), (None, 1.0)] {
        let mut rig = Rig::new();
        let target = rig.f.target;
        let mut health = rig.health(target);
        health.zone_multipliers.insert("head".into(), 3.0);
        rig.f.registry.set_component(target, health).unwrap();
        let record = rig.f.record(at(3.5, 0.0), zone);
        rig.declare(FIRST, vec![record]);
        rig.play_to(FIRST);
        assert_eq!(rig.hurt(target), DAMAGE * multiplier, "{zone:?}");
    }
}
