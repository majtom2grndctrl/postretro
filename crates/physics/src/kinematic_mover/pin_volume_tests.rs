// A mover meets a blocking volume behind or above a body as it meets a drawn
// wall there, for the bodies the volume stops, and as open space for the rest.
// See: context/lib/movement.md §6 (Moving bases) · context/lib/entity_model.md §7 (Blocking Volumes)

use std::collections::BTreeMap;

use glam::Vec3;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{
    BlockPolicy, EntityId, KinematicMoverMode, LifeStatesDescriptor, NpcBody, NpcLifeStateProfile,
};
use postretro_foundation::{BehaviorGraphDescriptor, BehaviorGraphEnvelope};
use postretro_level_format::blocking_volumes::BlockedBodies;

use super::pin_test_fixtures::*;
use crate::collision::test_volumes::volume_box;
use crate::collision::{CollisionWorld, MovingBody, OVERLAP_TOLERANCE, SKIN_DISTANCE};

const MOVER: u32 = 1;
const POLICIES: [BlockPolicy; 4] = [
    BlockPolicy::Displace,
    BlockPolicy::Stop,
    BlockPolicy::Reverse,
    BlockPolicy::Crush,
];

/// What stands where the body is being moved to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Barrier {
    Nothing,
    Drawn,
    Volume(BlockedBodies),
}

impl Barrier {
    fn stops(self, body: MovingBody) -> bool {
        match self {
            Barrier::Nothing => false,
            Barrier::Drawn => true,
            Barrier::Volume(blocks) => match body {
                MovingBody::Player => blocks.stops_players(),
                MovingBody::Npc => blocks.stops_npcs(),
                MovingBody::Nobody => false,
            },
        }
    }

    fn world(self, min: Vec3, max: Vec3) -> CollisionWorld {
        match self {
            Barrier::Nothing => static_boxes(&[floor()]),
            Barrier::Drawn => static_boxes(&[floor(), (min, max)]),
            Barrier::Volume(blocks) => static_boxes(&[floor()])
                .with_blocking_volumes_for_test(&[volume_box(blocks, min, max)]),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Course {
    /// A door closing along -X onto a body in front of the barrier.
    Pushed,
    /// A platform carrying its rider along +X into the barrier.
    Carried,
    /// A lift raising its rider under the barrier.
    Lifted,
}

fn rig(
    course: Course,
    barrier: Barrier,
    policy: BlockPolicy,
    spawn: fn(&mut Rig, Vec3) -> EntityId,
) -> (Rig, EntityId, EntityId) {
    let (barrier, collider, path, body_at) = match course {
        Course::Pushed => (
            barrier.world(Vec3::new(-2.0, 0.0, -5.0), Vec3::new(-1.0, 3.0, 5.0)),
            box_collider(
                MOVER,
                &[(Vec3::new(0.0, 0.0, -1.0), Vec3::new(2.0, 3.0, 1.0))],
            ),
            [Vec3::new(3.0, 0.0, 0.0), Vec3::new(-4.0, 0.0, 0.0)],
            Vec3::new(1.0, rest_y(0.0), 0.0),
        ),
        Course::Carried => (
            barrier.world(Vec3::new(3.0, 0.6, -5.0), Vec3::new(4.0, 6.0, 5.0)),
            box_collider(
                MOVER,
                &[(Vec3::new(-1.0, -0.2, -1.0), Vec3::new(1.0, 0.0, 1.0))],
            ),
            [Vec3::new(0.0, 0.2, 0.0), Vec3::new(6.0, 0.2, 0.0)],
            Vec3::new(0.0, rest_y(0.2), 0.0),
        ),
        Course::Lifted => (
            barrier.world(Vec3::new(-5.0, 3.5, -5.0), Vec3::new(5.0, 4.0, 5.0)),
            deck(MOVER, 1.5),
            [Vec3::new(0.0, 0.2, 0.0), Vec3::new(0.0, 5.0, 0.0)],
            Vec3::new(0.0, rest_y(0.2), 0.0),
        ),
    };
    let mut rig = Rig::new(barrier);
    let mover = rig.add_mover(
        collider,
        path.to_vec(),
        2.0,
        KinematicMoverMode::Once,
        policy,
    );
    rig.edit_mover(mover, |mover| {
        mover.crush_damage = 5.0;
        mover.crush_interval_ms = 100.0;
    });
    let body = spawn(&mut rig, body_at);
    give_health(&mut rig, body, 1000.0);
    rig.settle(20);
    (rig, mover, body)
}

fn give_health(rig: &mut Rig, body: EntityId, current: f32) {
    rig.registry
        .set_component(
            body,
            HealthComponent {
                max: 1000.0,
                current,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: Default::default(),
                contributor_ledger: Default::default(),
            },
        )
        .expect("health attaches");
}

/// Everything a tick shows of the mover and the body.
#[derive(Debug, Clone, Copy)]
struct Moment {
    body: Vec3,
    mover: Vec3,
    held: bool,
    blocked_events: usize,
    impacts: usize,
}

fn run(rig: &mut Rig, mover: EntityId, body: EntityId, ticks: usize) -> Vec<Moment> {
    rig.start(mover);
    (0..ticks)
        .map(|_| {
            let report = rig.tick();
            Moment {
                body: rig.position(body),
                mover: rig.mover_position(mover),
                held: rig.mover(mover).blocked,
                blocked_events: report.blocked_events(MOVER),
                impacts: report.impacts,
            }
        })
        .collect()
}

fn assert_same(what: &str, got: &[Moment], want: &[Moment]) {
    for (tick, (got, want)) in got.iter().zip(want).enumerate() {
        assert!(
            (got.body - want.body).length() < 1.0e-3
                && (got.mover - want.mover).length() < 1.0e-3
                && (got.held, got.blocked_events, got.impacts)
                    == (want.held, want.blocked_events, want.impacts),
            "{what}, tick {tick}: {got:?}, want {want:?}"
        );
    }
}

/// Puts a body of one kind into a rig.
type SpawnBody = fn(&mut Rig, Vec3) -> EntityId;

#[test]
fn a_mover_answers_a_volume_as_a_wall_for_the_bodies_it_stops_and_as_nothing_for_the_rest() {
    let bodies: [(MovingBody, SpawnBody); 2] = [
        (MovingBody::Player, Rig::add_pawn),
        (MovingBody::Npc, Rig::add_agent),
    ];
    for (kind, spawn) in bodies {
        for course in [Course::Pushed, Course::Carried, Course::Lifted] {
            for policy in POLICIES {
                let trace = |barrier| {
                    let (mut rig, mover, body) = rig(course, barrier, policy, spawn);
                    run(&mut rig, mover, body, 200)
                };
                let (open, walled) = (trace(Barrier::Nothing), trace(Barrier::Drawn));
                let last = |trace: &[Moment]| trace.last().expect("the course ran").body;
                // These two answer the first touch, wall or no wall.
                let holds_at_touch = matches!(course, Course::Pushed)
                    && matches!(policy, BlockPolicy::Stop | BlockPolicy::Reverse);
                assert!(
                    holds_at_touch
                        || (last(&open) - last(&walled)).length() > 0.5
                        || walled.iter().any(|moment| moment.impacts > 0),
                    "{kind:?} {course:?} {policy:?}: the drawn wall changes the outcome"
                );
                for blocks in [
                    BlockedBodies::EVERYONE,
                    BlockedBodies::PLAYERS,
                    BlockedBodies::NPCS,
                ] {
                    let barrier = Barrier::Volume(blocks);
                    let what = format!("{kind:?} {course:?} {policy:?} {blocks:?}");
                    let want = if barrier.stops(kind) { &walled } else { &open };
                    assert_same(&what, &trace(barrier), want);
                }
            }
        }
    }
}

#[test]
fn a_body_a_yielding_mover_holds_for_ends_no_tick_in_the_volume() {
    let bodies: [(&str, SpawnBody); 2] = [("player", Rig::add_pawn), ("NPC", Rig::add_agent)];
    for (who, spawn) in bodies {
        for course in [Course::Pushed, Course::Carried, Course::Lifted] {
            for policy in [
                BlockPolicy::Displace,
                BlockPolicy::Stop,
                BlockPolicy::Reverse,
            ] {
                let barrier = Barrier::Volume(BlockedBodies::EVERYONE);
                let (mut rig, mover, body) = rig(course, barrier, policy, spawn);
                rig.start(mover);
                for tick in 0..200 {
                    rig.tick();
                    let depth = rig.static_overlap(body);
                    assert!(
                        depth <= OVERLAP_TOLERANCE,
                        "{who} {course:?} {policy:?}, tick {tick}: {depth} m into the volume"
                    );
                }
            }
        }
    }
}

// --- Downed and dead --------------------------------------------------------------

/// Make `npc` a downed or a dead NPC by the life state it declares, or a dead
/// one that declares none.
fn lay_out(rig: &mut Rig, npc: EntityId, state: Option<NpcBody>) {
    let graph = BehaviorGraphDescriptor {
        envelope: BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: "idle".into(),
            activities: Default::default(),
            transitions: Default::default(),
        },
        move_speed: 1.0,
        ai: Default::default(),
        knockback: Default::default(),
        attacks: Default::default(),
        candidate_filter: None,
        engagement_radius: None,
        patrol: None,
        retaliation: None,
    };
    rig.registry
        .set_component(npc, BrainComponent::from_graph(&graph))
        .unwrap();
    let Some(body) = state else {
        return give_health(rig, npc, 0.0);
    };
    let laid_out = NpcLifeStateProfile {
        body,
        ..Default::default()
    };
    rig.registry.bind_npc_life_states(
        npc,
        Some(&LifeStatesDescriptor {
            initial: "alive".into(),
            states: Default::default(),
            npc_states: BTreeMap::from([
                ("alive".into(), NpcLifeStateProfile::default()),
                ("laid-out".into(), laid_out),
            ])
            .into(),
            state_ids: BTreeMap::from([("alive".into(), 0), ("laid-out".into(), 1)]).into(),
            rejoin: Default::default(),
            table_revision: 0,
        }),
        None,
    );
    rig.registry.enter_npc_life_state(npc, "laid-out");
}

fn settle_death(rig: &mut Rig, npc: EntityId) {
    let mut health = rig
        .registry
        .get_component::<HealthComponent>(npc)
        .unwrap()
        .clone();
    health.death_handled = true;
    rig.registry.set_component(npc, health).unwrap();
}

#[test]
fn a_crusher_pins_a_downed_enemy_against_a_volume_and_never_a_dead_one() {
    let barrier = Barrier::Volume(BlockedBodies::NPCS);
    let crushed = |barrier, state, settled: bool| {
        let (mut rig, mover, npc) =
            rig(Course::Pushed, barrier, BlockPolicy::Crush, Rig::add_agent);
        lay_out(&mut rig, npc, state);
        if settled {
            settle_death(&mut rig, npc);
        }
        rig.edit_mover(mover, |mover| mover.crush_interval_ms = 1.0);
        let trace = run(&mut rig, mover, npc, 140);
        (
            trace.iter().map(|moment| moment.impacts).sum::<usize>(),
            trace.last().unwrap().body.x,
        )
    };
    let face = -1.0 + RADIUS + SKIN_DISTANCE;

    let (hits, x) = crushed(barrier, Some(NpcBody::Down), false);
    assert!(hits > 0 && x > face - 0.01, "downed: {hits} hits, at {x}");
    // Zero health awaiting the sweep may still turn into a down state.
    let (hits, _) = crushed(barrier, None, false);
    assert!(hits > 0, "a death the sweep has not accepted: {hits} hits");

    for state in [None, Some(NpcBody::Corpse)] {
        let (_, x) = crushed(barrier, state, true);
        let (drawn_hits, drawn_x) = crushed(Barrier::Drawn, state, true);
        let (open_hits, open_x) = crushed(Barrier::Nothing, state, true);
        let (volume_hits, _) = crushed(barrier, state, true);
        assert_eq!(
            volume_hits, open_hits,
            "{state:?}: the volume pins no dead body"
        );
        assert!(
            (x - open_x).abs() < 1.0e-3 && x < face - 0.5,
            "{state:?}: at {x}"
        );
        assert!(
            drawn_hits > open_hits && drawn_x > x,
            "{state:?}: control, a drawn wall pins it: {drawn_hits} hits"
        );
    }
}
