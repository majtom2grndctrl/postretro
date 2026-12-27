// The host's judgment of a strike's declared contacts, run through production
// intake: the client's commands and declarations cross the codec, and the
// host's verdicts reach the client.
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

const CLIENT: u64 = 7;
/// The first and last client tick the strike's window is open on.
const FIRST: u32 = 20;
const LAST: u32 = 24;
const REACH: f32 = 4.0;
const ARC: f32 = 90.0;
const DAMAGE: f32 = 10.0;
/// The yaw that faces +X, where the target stands.
const AHEAD: f32 = -FRAC_PI_2;
/// The pawn's eye is at this height; its feet are below the origin.
const EYE: f32 = 0.5;

/// `distance` from the body, `degrees` off +X, level with the eye.
fn at(distance: f32, degrees: f32) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Vec3::new(distance * cos, EYE, distance * sin)
}

/// What the host did since the last look.
#[derive(Debug, Default, PartialEq)]
struct Settled {
    /// Whether each verdict sent accepted a hit.
    verdicts: Vec<bool>,
    /// The bodies whose impact policies ran, in order.
    policies: Vec<EntityId>,
    /// The bodies each `impact` event names.
    events: Vec<Vec<EntityId>>,
}

/// A client's swing in progress on the host, over [`HitIngestFixture`]'s pawn
/// and target.
struct Rig {
    f: HitIngestFixture,
    queues: HostCommandQueues,
    pending: PendingHitDeclarations,
    server: NetServer,
    client: NetClient,
    host_tick: u32,
    next_command: u32,
    /// The yaw each command carries.
    yaw_at: fn(u32) -> f32,
    /// A command that never arrives.
    lost: Option<u32>,
    settled: Settled,
}

impl Rig {
    fn new() -> Self {
        let mut f = HitIngestFixture::new(CollisionWorld::new());
        let mut queues = HostCommandQueues::new();
        let program = ActivationProgram::new(vec![ActivationStep::Shot], None, 18).unwrap();
        let host_tick = 100;
        assert!(queues.activations.accept(
            CLIENT,
            f.shot_id.activation(),
            f.weapon,
            &program,
            host_tick,
        ));
        queues.activations.settle_shot(CLIENT, f.shot_id, true);
        let shot = f.shot_mut();
        shot.damage = DAMAGE;
        shot.range = REACH;
        shot.knockback = Some(KnockbackDescriptor {
            speed: 6.0,
            upward_bias: 0.0,
            direction: None,
        });
        shot.melee = Some(MeleeShot {
            arc_degrees: ARC,
            window: (FIRST, LAST),
            struck: Vec::new(),
            answered: false,
            closed_tick: None,
        });
        let (server, client) = hit_refusal_link();
        let target = f.target;
        let mut rig = Self {
            f,
            queues,
            pending: PendingHitDeclarations::new(),
            server,
            client,
            host_tick,
            next_command: 14,
            yaw_at: |_| AHEAD,
            lost: None,
            settled: Settled::default(),
        };
        rig.pushable(target);
        rig.run_strike(rig.f.shot_id.start_tick, ActivationLane::Primary);
        rig
    }

    fn pushable(&mut self, body: EntityId) {
        self.f
            .registry
            .set_component(body, AgentComponent::new(0.3, 1.8, 0.3, 4.0))
            .unwrap();
    }

    /// Another body the swing may hit, and its network id.
    fn bystander(&mut self, position: Vec3) -> (EntityId, u32) {
        let body = self.f.spawn_splash_target(position);
        self.pushable(body);
        (body, self.f.allocator.stamp(body).0)
    }

    /// Have the weapon run the strike a start on `start_tick` and `lane` began.
    fn run_strike(&mut self, start_tick: u32, lane: ActivationLane) {
        self.set_weapon_state(WieldableState::Executing(ActivationCursor {
            token: ActivationToken { start_tick, lane },
            pawn: self.f.shot_id.pawn,
            accepted_tick: start_tick,
            last_real_tick: start_tick,
            last_advanced_tick: None,
            phase: ActivationPhase::Swinging,
            step: 0,
            ordinal: 0,
            due_tick: LAST,
            charge: 0.0,
            mode: None,
            strike: None,
        }));
    }

    fn set_weapon_state(&mut self, state: WieldableState) {
        let mut weapon = self
            .f
            .registry
            .get_component::<WeaponComponent>(self.f.weapon)
            .unwrap()
            .clone();
        weapon.state = state;
        self.f
            .registry
            .set_component(self.f.weapon, weapon)
            .unwrap();
    }

    /// One host tick on which the client's next command arrives.
    fn step(&mut self) {
        let tick = self.next_command;
        self.next_command += 1;
        if self.lost != Some(tick) {
            assert!(
                self.queues
                    .ingest(CLIENT, &command(tick, (self.yaw_at)(tick), 0.0))
            );
        }
        self.stall();
    }

    /// One host tick on which no command arrives.
    fn stall(&mut self) {
        self.host_tick += 1;
        self.queues.resolve_tick(CLIENT);
        self.judge();
    }

    /// Run until the host has resolved client tick `tick`.
    fn play_to(&mut self, tick: u32) {
        while !self.queues.has_reached(CLIENT, tick) {
            self.step();
        }
    }

    fn declare(&mut self, client_tick: u32, records: Vec<wire::HitRecord>) {
        let sent = wire::ClientMessage::HitDeclaration(wire::HitDeclaration {
            client_tick,
            ..self.f.declaration(records)
        });
        let Ok(wire::ClientMessage::HitDeclaration(received)) = wire::decode(&wire::encode(&sent))
        else {
            panic!("a declaration crosses the codec");
        };
        assert!(self.pending.push_at(CLIENT, received, self.host_tick));
    }

    fn contact(&self, target: u32, point: Vec3) -> wire::HitRecord {
        wire::HitRecord {
            target,
            ..self.f.record(point, None)
        }
    }

    fn target_contact(&self, point: Vec3) -> wire::HitRecord {
        self.contact(self.f.target_net.0, point)
    }

    /// The host's intake for the tick it just simulated.
    fn judge(&mut self) {
        let (policies, events) = (&mut self.settled.policies, &mut self.settled.events);
        host_flush_pending_hit_declarations(
            &mut self.server,
            &mut self.f.registry,
            LiveFriendlyFire::with_empty_overlay(&self.f.factions),
            &self.f.collision_world,
            &self.f.allocator,
            &self.f.owners,
            &self.queues,
            &mut self.f.open_shots,
            &mut self.pending,
            self.host_tick,
            |registry| {
                let hits = registry.take_impact_dispatches();
                policies.extend(hits.iter().map(|hit| hit.target));
            },
            |_, _, _| panic!("a strike presents no projectile"),
            |event| {
                let emission::Emitter::Contacts(contacts) = event.emitter else {
                    panic!("an impact comes from its contacts");
                };
                events.push(
                    contacts
                        .iter()
                        .filter_map(|contact| match contact.hit {
                            ContactHit::Entity(body) => Some(body),
                            ContactHit::World => None,
                        })
                        .collect(),
                );
            },
        );
        for packet in self.server.packets_to_send(CLIENT) {
            self.client.process_packet(&packet);
        }
        let mut clock = ClientTimeSync::new();
        for fact in client_drive_time_sync(&mut self.client, &mut clock, 0) {
            let ClientShotFact::Verdict(verdict) = fact else {
                panic!("the strike's start was authorized: {fact:?}");
            };
            assert!(verdict.accept);
            assert_eq!(
                verdict.shot_id,
                crate::wire_convert::shot_id_to_wire(self.f.shot_id)
            );
            self.settled.verdicts.push(verdict.hit_accepted);
        }
    }

    fn settled(&mut self) -> Settled {
        std::mem::take(&mut self.settled)
    }

    fn health(&self, body: EntityId) -> HealthComponent {
        self.f
            .registry
            .get_component::<HealthComponent>(body)
            .unwrap()
            .clone()
    }

    fn hurt(&self, body: EntityId) -> f32 {
        let health = self.health(body);
        health.max - health.current
    }

    fn push(&self, body: EntityId) -> Vec3 {
        self.f
            .registry
            .get_component::<AgentComponent>(body)
            .unwrap()
            .knockback_velocity
    }

    fn window(&mut self) -> (u32, u32) {
        self.f.shot_mut().melee.as_ref().unwrap().window
    }

    fn shot_is_open(&self) -> bool {
        self.f.open_shots.get(self.f.shot_id).is_some()
    }
}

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
