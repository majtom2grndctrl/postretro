// Host seat watching a connected client's shot leave the client's drawn
// avatar: the flight's emergence offset through the production tick and frame
// order (restore, fixed ticks, delayed avatar present, emergence pass).
// See: context/plans/done/coop--remote-presentation-timeline/research.md
// §Emergence offset (O46, O47, O48, O49, O52, O54, O56, O57, O58, O64)

use glam::{Quat, Vec3};
use postretro_combat_model::ShotId;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::PlayerMovementComponent;
use postretro_net::replication::ServerReplication;
use postretro_net::wire::{ComponentPayload, NetworkId};

use super::super::tests::{FIRING_CLIENT, OBSERVING_CLIENT, descriptor};
use super::super::{HostProjectilePresentations, PresentationFlight};
use super::{Observer, TICK_DT, shot};
use crate::collision::MovingBody;
use crate::host_presentation::{
    PRESENTATION_DELAY_TICKS, present_client_pawns, presentation_target_tick,
    record_client_pawn_poses, restore_client_pawn_authoritative_poses,
};
use crate::interpolation::RemoteInterpolationBuffer;
use crate::netcode::replication::produce_owned_snapshots;
use crate::netcode::{HostCommandQueues, MovementOwners};
use crate::predict_reconcile_harness_test_fixtures::component;
use crate::sim::RemoteProjectilePresentationLaunch;
use crate::{LaunchShooter, NetworkIdAllocator, OpenAuthorizedShots, ReplicableSet};

/// Flight speed: 30 m/s, half a metre a tick, along +X from the origin.
const SPEED: f32 = 30.0;
const SHOOTER_AT: Vec3 = Vec3::new(-1.0, 0.0, 1.0);
const HELD_GUN: Vec3 = Vec3::new(0.0, -0.3, 0.0);
const EPSILON: f32 = 1.0e-4;

/// How the shooter moves between ticks.
#[derive(Clone, Copy)]
enum Shooter {
    Still,
    /// Strafes +Z and turns each tick, crouching from tick 8.
    StrafeTurnCrouch,
}

#[derive(Clone, Copy)]
struct Setup {
    offset: bool,
    shooter: Shooter,
    shooter_at: Vec3,
    /// Bump the shooter's teleport generation on the fire tick.
    teleport_on_fire: bool,
    /// The HIT's contact on the flight's path, noted on the fire tick.
    contact_x: Option<f32>,
    /// The shot's range: its nominal path end on +X.
    range: f32,
    /// A splash shot: its flight follows a host march the rig never steps.
    marched: bool,
    /// Whether the observer acknowledges what it receives.
    acking: bool,
}

impl Setup {
    fn eligible() -> Self {
        Self {
            offset: true,
            shooter: Shooter::Still,
            shooter_at: SHOOTER_AT,
            teleport_on_fire: false,
            contact_x: None,
            range: 50.0,
            marched: false,
            acking: true,
        }
    }
}

/// One host render frame's view of the flight.
#[derive(Debug, Clone, Copy)]
struct Frame {
    /// The sprite body's pose: raw `Transform` plus the raw offset.
    sprite: Option<Vec3>,
    /// The flight's raw pose.
    raw: Vec3,
    /// The model body's pose: the blended transform plus the blended offset.
    model: Option<Vec3>,
    /// The blended transform the model body rides.
    blended: Vec3,
}

/// A named exclusion: its setup and the change applied to the rig.
type HostCase = (&'static str, Setup, fn(&mut HostRig));
/// A named change applied to the rig.
type HostChange = (&'static str, fn(&mut HostRig));

struct HostRig {
    setup: Setup,
    registry: EntityRegistry,
    allocator: NetworkIdAllocator,
    replicable: ReplicableSet,
    replication: ServerReplication,
    presentations: HostProjectilePresentations,
    open_shots: OpenAuthorizedShots,
    owners: MovementOwners,
    buffer: RemoteInterpolationBuffer,
    observer: Observer,
    shooter: EntityId,
    shot_id: ShotId,
    flight: Option<(EntityId, u32)>,
    /// The in-tick counter: one past the newest recorded tick between ticks.
    tick: u32,
    /// What the launch point read each time it ran: the shooter's surface
    /// pose and the eye height netcode handed it.
    launches: Vec<(Transform, f32, Vec3)>,
}

impl HostRig {
    fn new(setup: Setup) -> Self {
        let mut registry = EntityRegistry::new();
        let shooter = registry.spawn(Transform {
            position: setup.shooter_at,
            ..Transform::default()
        });
        registry.set_component(shooter, component()).unwrap();
        let mut allocator = NetworkIdAllocator::new();
        let shooter_id = allocator.stamp(shooter);
        let mut owners = MovementOwners::new();
        owners.set(shooter, FIRING_CLIENT);
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let shot_id = ShotId::from_parts(
            shooter_id.0,
            42,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let mut rig = Self {
            setup,
            registry,
            allocator,
            replicable: ReplicableSet::new(),
            replication,
            presentations: HostProjectilePresentations::default(),
            open_shots: OpenAuthorizedShots::new(),
            owners,
            buffer: RemoteInterpolationBuffer::new(),
            observer: Observer::new(),
            shooter,
            shot_id,
            flight: None,
            tick: 1,
            launches: Vec::new(),
        };
        // A shooter history longer than the presentation delay.
        for _ in 0..6 {
            rig.fixed_tick(false);
        }
        rig
    }

    /// One fixed tick in production order: shift previous poses, move the
    /// shooter's authoritative pose, fire on `fire`, advance flights, record
    /// the shooter, publish to the observer.
    fn fixed_tick(&mut self, fire: bool) {
        restore_client_pawn_authoritative_poses(
            &self.buffer,
            &self.owners,
            &self.allocator,
            &mut self.registry,
        );
        self.registry.snapshot_transforms();
        if let Shooter::StrafeTurnCrouch = self.setup.shooter {
            let mut pose = *self
                .registry
                .get_component::<Transform>(self.shooter)
                .unwrap();
            pose.position.z += 0.2;
            pose.rotation *= Quat::from_rotation_y(0.1);
            self.registry.set_component(self.shooter, pose).unwrap();
            if self.tick >= 8 {
                let mut movement = self.movement();
                movement.capsule.eye_height = component().capsule.eye_height - 0.5;
                self.registry.set_component(self.shooter, movement).unwrap();
            }
        }
        if fire {
            if self.setup.teleport_on_fire {
                let mut movement = self.movement();
                movement.teleport.generation = movement.teleport.generation.wrapping_add(1);
                self.registry.set_component(self.shooter, movement).unwrap();
            }
            self.fire();
        }
        self.presentations.advance(
            &mut self.registry,
            &mut self.allocator,
            &mut self.replicable,
            &mut self.replication,
            &self.open_shots,
            TICK_DT,
        );
        record_client_pawn_poses(
            &mut self.buffer,
            &self.owners,
            &self.allocator,
            &self.registry,
            &crate::kinematic_mover::MoverTickStateTable::default(),
            self.tick,
        );
        self.replication.ingest_tick(produce_owned_snapshots(
            &self.registry,
            &self.replicable,
            &mut self.allocator,
            &self.owners,
            &HostCommandQueues::new(),
        ));
        self.presentations.mark_current_poses_ingested();
        if let Some((_, network_id)) = self.flight {
            self.observer.receive(
                &mut self.replication,
                self.tick,
                network_id,
                self.setup.acking,
            );
        }
        self.tick += 1;
    }

    fn movement(&self) -> PlayerMovementComponent {
        self.registry
            .get_component::<PlayerMovementComponent>(self.shooter)
            .unwrap()
            .clone()
    }

    fn fire(&mut self) {
        let mut projectile = descriptor();
        projectile.speed = SPEED;
        projectile.lifetime_ms = 10_000.0;
        let splash = self
            .setup
            .marched
            .then_some(postretro_foundation::SplashDescriptor {
                knockback: None,
                radius: 2.0,
                min_fraction: 0.0,
                self_damage: true,
            });
        let mut authorized = shot(self.shot_id, self.setup.range, splash);
        authorized.pawn = self.shooter;
        self.open_shots.record(authorized, FIRING_CLIENT);
        self.presentations.spawn_remote(
            &mut self.registry,
            &mut self.allocator,
            &mut self.replicable,
            &mut self.replication,
            &RemoteProjectilePresentationLaunch {
                action: None,
                model_scale: 1.0,
                owner_client_id: FIRING_CLIENT,
                shot_id: self.shot_id,
                origin: Vec3::ZERO,
                direction: Vec3::X,
                range: self.setup.range,
                descriptor_class: "test_remote_projectile".to_string(),
                projectile,
            },
            self.tick.wrapping_add(1),
        );
        let flight = *self
            .presentations
            .flights
            .keys()
            .next()
            .expect("one flight");
        let network_id = self.allocator.network_id_for_entity(flight).unwrap().0;
        self.flight = Some((flight, network_id));
        if let Some(contact) = self.setup.contact_x {
            self.presentations.note_contact(
                &self.registry,
                self.shot_id,
                Vec3::X * contact,
                TICK_DT,
            );
        }
    }

    /// One render frame at `alpha`: the delayed avatar present, then the
    /// emergence pass.
    fn frame(&mut self, alpha: f32) -> Option<Frame> {
        present_client_pawns(
            &self.buffer,
            &self.owners,
            &self.allocator,
            &mut self.registry,
            self.tick,
            alpha,
        );
        if self.setup.offset {
            let launches = &mut self.launches;
            self.presentations.seed_emergence_offsets(
                &mut self.registry,
                &self.allocator,
                &self.buffer,
                self.tick,
                alpha,
                &mut |registry: &EntityRegistry, shooter: LaunchShooter| {
                    let pose = registry.presentation().transform(shooter.entity).ok()?;
                    let point = pose.position + Vec3::Y * shooter.eye_height + HELD_GUN;
                    launches.push((pose, shooter.eye_height, point));
                    Some(point)
                },
            );
        }
        let (flight, _) = self.flight?;
        let raw = self
            .registry
            .get_component::<Transform>(flight)
            .ok()?
            .position;
        let surface = self.registry.presentation();
        Some(Frame {
            sprite: surface.transform(flight).ok().map(|pose| pose.position),
            raw,
            model: surface
                .interpolated_transform(flight, alpha)
                .ok()
                .map(|pose| pose.position),
            blended: self
                .registry
                .interpolated_transform(flight, alpha)
                .unwrap()
                .position,
        })
    }

    fn launch(&self) -> Vec3 {
        self.launches
            .first()
            .expect("the pass read a launch point")
            .2
    }

    /// Fire, then render `frames_per_tick` frames per tick (or one frame per
    /// `ticks_per_frame` ticks) for `ticks` ticks.
    fn run(&mut self, frames_per_tick: u32, ticks_per_frame: u32, ticks: u32) -> Vec<Frame> {
        self.fixed_tick(true);
        let mut frames = Vec::new();
        let mut ran = 1;
        while ran <= ticks {
            if frames_per_tick > 0 {
                for frame in 0..frames_per_tick {
                    frames.extend(self.frame(frame as f32 / frames_per_tick as f32));
                }
                self.fixed_tick(false);
                ran += 1;
            } else {
                frames.extend(self.frame(0.0));
                for _ in 0..ticks_per_frame {
                    self.fixed_tick(false);
                }
                ran += ticks_per_frame;
            }
        }
        frames
    }

    /// The registry offset on the flight, drawn or not.
    fn offset(&mut self) -> Vec3 {
        let (flight, _) = self.flight.unwrap();
        let drawn = self.registry.presentation().draws(flight);
        self.registry.set_drawn(flight, true).unwrap();
        let surface = self.registry.presentation();
        let offset = surface.transform(flight).unwrap().position
            - self
                .registry
                .get_component::<Transform>(flight)
                .unwrap()
                .position
            + surface
                .interpolated_transform(flight, 0.0)
                .unwrap()
                .position
            - self
                .registry
                .interpolated_transform(flight, 0.0)
                .unwrap()
                .position;
        self.registry.set_drawn(flight, drawn).unwrap();
        offset
    }
}

/// Each reader moves with its own pose: on no frame its own pose holds, by at
/// most twice its own pose's step.
fn assert_moves_with_its_own_pose(name: &str, drawn: &[Vec3], own: &[Vec3]) {
    for (index, (draw, pose)) in drawn.windows(2).zip(own.windows(2)).enumerate() {
        let own_step = pose[1].distance(pose[0]);
        let step = draw[1].distance(draw[0]);
        assert!(
            step <= 2.0 * own_step + EPSILON,
            "{name} frame {index}: step {step} past twice its own {own_step}"
        );
        if own_step < 1.0e-6 {
            assert!(
                step < 1.0e-6,
                "{name} frame {index}: moved while its own pose held"
            );
        }
    }
}

// AC 17e (O56, O64): at three frames per tick and at one frame per three
// ticks, a model body and a sprite body each draw the launch point on their
// first frame; the model body holds there only until its own pose passes the
// flight's pose at the end of the seed tick; each moves on no frame its own
// pose holds and steps at most twice its own pose's step.
#[test]
fn host_model_and_sprite_bodies_move_with_their_own_poses_at_any_render_rate() {
    for (frames_per_tick, ticks_per_frame) in [(3, 0), (0, 3)] {
        let mut rig = HostRig::new(Setup::eligible());
        let frames = rig.run(frames_per_tick, ticks_per_frame, 18);
        let launch = rig.launch();
        let first = frames[0];
        assert!(
            first.model.unwrap().distance(launch) < EPSILON,
            "model starts at launch"
        );
        assert!(
            first.sprite.unwrap().distance(launch) < EPSILON,
            "sprite starts at launch"
        );
        assert!(
            (launch - first.raw).length() > 0.5,
            "a visible starting offset"
        );
        let s0 = first.raw;
        for frame in &frames {
            if frame.model.unwrap().distance(launch) < EPSILON {
                assert!(
                    (frame.blended - s0).dot(Vec3::X) <= EPSILON,
                    "the model holds only until its own pose passes the seed tick's pose"
                );
            }
        }
        assert!(
            frames
                .iter()
                .any(|frame| frame.model.unwrap().distance(launch) > EPSILON),
            "the model body moves off the launch point"
        );
        let model: Vec<Vec3> = frames.iter().map(|frame| frame.model.unwrap()).collect();
        let blended: Vec<Vec3> = frames.iter().map(|frame| frame.blended).collect();
        let sprite: Vec<Vec3> = frames.iter().map(|frame| frame.sprite.unwrap()).collect();
        let raw: Vec<Vec3> = frames.iter().map(|frame| frame.raw).collect();
        assert_moves_with_its_own_pose("model", &model, &blended);
        assert_moves_with_its_own_pose("sprite", &sprite, &raw);
    }
}

// AC 17a (O46, O64), host seat on the flight's raw pose and raw offset: the
// launch point first, forward while the flight advances, converged by
// max(120 ms of flight, 1.1 x |o|), and the same retirement as without it.
#[test]
fn host_seat_client_shot_converges_from_the_launch_point() {
    let mut rig = HostRig::new(Setup::eligible());
    let frames = rig.run(1, 0, 20);
    let launch = rig.launch();
    let s0 = frames[0].raw;
    let o = launch - s0;
    let converge = (1.1 * o.length()).max(SPEED * 0.120);
    assert!(frames[0].sprite.unwrap().distance(launch) < EPSILON);
    let mut converged = false;
    for pair in frames.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let sampled_step = to.raw.distance(from.raw);
        let step = to.sprite.unwrap() - from.sprite.unwrap();
        assert!(
            sampled_step > 0.0 && step.x > 0.0,
            "forward as the flight advances"
        );
        assert!(step.length() <= 2.0 * sampled_step + EPSILON);
        if (to.raw - s0).x >= converge - EPSILON {
            assert!(to.sprite.unwrap().distance(to.raw) < EPSILON, "converged");
            converged = true;
        }
    }
    assert!(converged);
}

/// A point-blank contact run: per tick, the frame view and whether the
/// flight still draws.
fn contact_run(offset: bool) -> (HostRig, Vec<Frame>, u32, Vec3) {
    let mut rig = HostRig::new(Setup {
        offset,
        contact_x: Some(2.0),
        ..Setup::eligible()
    });
    let mut frames = Vec::new();
    rig.fixed_tick(true);
    let mut undrawn = None;
    for _ in 0..12 {
        match rig.frame(0.0) {
            Some(frame) if frame.sprite.is_some() => frames.push(frame),
            Some(_) if undrawn.is_none() => undrawn = Some((rig.tick, rig.offset())),
            _ => {}
        }
        rig.fixed_tick(false);
    }
    let (tick, offset) = undrawn.expect("the flight reached its contact");
    (rig, frames, tick, offset)
}

// AC 17a (O47, O62), host seat: a contact known before the seed collapses the
// offset from the seed frame with the flight's remaining travel to its plane;
// the flight stops drawing on the same tick as without the offset, and the
// contact undraw zeroes the offset (AC 17g, O52).
#[test]
fn host_contact_inside_the_blend_collapses_onto_the_plane() {
    let (_, frames, undrawn, undraw_offset) = contact_run(true);
    let (_, plain, undrawn_plain, _) = contact_run(false);
    assert_eq!(undrawn, undrawn_plain, "the same contact frame");
    assert_eq!(frames.len(), plain.len());
    let s0 = frames[0].raw;
    let o = frames[0].sprite.unwrap() - s0;
    assert!(o.length() > 0.5, "seeded");
    let plane = (Vec3::X * 2.0 - s0).x;
    let converge = (1.1 * o.length()).max(SPEED * 0.120);
    assert!(plane < converge, "the plane lies inside the blend");
    for frame in &frames[1..] {
        let travel = (frame.raw - s0).x;
        let offset = (frame.sprite.unwrap() - frame.raw).length();
        let bound = o.length() * (plane - travel) / plane;
        assert!(offset <= bound + EPSILON, "{offset} within {bound}");
        assert!(
            offset < o.length() * (1.0 - travel / converge),
            "below the O46 weight"
        );
        assert!(frame.sprite.unwrap().x <= frame.raw.x + EPSILON);
    }
    assert_eq!(
        undraw_offset,
        Vec3::ZERO,
        "the contact undraw zeroes the offset"
    );
}

// AC 17c (O48, O49, O54, O58): no seed when the shooter is hidden, unmapped
// or despawned, past the bound, ahead of the shot, or teleported on the fire
// tick while drawn behind it; each differs from the eligible run in one
// property; the unseeded flight draws its raw pose.
#[test]
fn host_excluded_shots_draw_their_raw_pose() {
    let eligible = HostRig::new(Setup::eligible()).run(1, 0, 4);
    assert!(
        eligible[0].sprite.unwrap().distance(eligible[0].raw) > 0.5,
        "control seeds"
    );
    let setups: [HostCase; 6] = [
        ("hidden", Setup::eligible(), |rig| {
            rig.registry.set_drawn(rig.shooter, false).unwrap();
        }),
        ("unmapped", Setup::eligible(), |rig| {
            rig.allocator.forget(rig.shooter)
        }),
        ("despawned", Setup::eligible(), |rig| {
            rig.registry.despawn(rig.shooter).unwrap();
        }),
        (
            "past the bound",
            Setup {
                shooter_at: Vec3::new(-6.5, 0.0, 1.0),
                ..Setup::eligible()
            },
            |_| {},
        ),
        (
            "ahead of the shot",
            Setup {
                shooter_at: Vec3::new(3.0, 0.0, 1.0),
                ..Setup::eligible()
            },
            |_| {},
        ),
        (
            "teleported on the fire tick",
            Setup {
                teleport_on_fire: true,
                ..Setup::eligible()
            },
            |_| {},
        ),
    ];
    for (name, setup, exclude) in setups {
        let mut rig = HostRig::new(setup);
        exclude(&mut rig);
        let frames = rig.run(1, 0, 4);
        for frame in &frames {
            assert!(frame.sprite.unwrap().is_finite(), "{name}");
            assert!(
                frame.sprite.unwrap().distance(frame.raw) < 1.0e-6,
                "{name}: seeded"
            );
            assert!(
                frame.model.unwrap().distance(frame.blended) < 1.0e-6,
                "{name}: seeded"
            );
        }
    }
}

// AC 17c scope guard: the host's own shot is a gameplay mirror
// (`FollowGameplay`), which the pass never reads or seeds.
#[test]
fn host_own_gameplay_mirror_is_never_seeded() {
    let mut rig = HostRig::new(Setup::eligible());
    let mirror = rig.registry.spawn(Transform::default());
    rig.presentations.flights.insert(
        mirror,
        PresentationFlight::FollowGameplay {
            network_id: NetworkId(99),
            shot_id: Some(rig.shot_id),
            source: rig.shooter,
            pose_dirty: false,
            contact_point: None,
            endpoint: None,
        },
    );
    rig.frame(0.0);
    assert!(rig.launches.is_empty(), "no launch point read");
    let surface = rig.registry.presentation();
    assert_eq!(surface.transform(mirror).unwrap().position, Vec3::ZERO);
}

// AC 17b (O57), host seat: the launch point reads the shooter as drawn this
// frame, the delayed presented pose, yaw and crouched eye, never the
// authoritative pose the tick ran on.
#[test]
fn host_launch_point_reads_the_presented_shooter_not_the_authoritative_one() {
    let standing = component().capsule.eye_height;
    // Crouch lands at tick 8. Fired on that tick the drawn avatar still
    // stands; fired once the delay has passed it, the drawn avatar crouches.
    for (fire_tick, drawn_eye) in [(8, standing), (12, standing - 0.5)] {
        let mut rig = HostRig::new(Setup {
            shooter: Shooter::StrafeTurnCrouch,
            ..Setup::eligible()
        });
        while rig.tick < fire_tick {
            rig.fixed_tick(false);
        }
        rig.fixed_tick(true);
        rig.frame(0.5);
        let (pose, eye, _) = rig.launches[0];
        let shooter_id = rig.allocator.network_id_for_entity(rig.shooter).unwrap();
        let presented = rig
            .buffer
            .presented_pose(
                shooter_id,
                presentation_target_tick(rig.tick, 0.5, PRESENTATION_DELAY_TICKS),
            )
            .unwrap();
        let authoritative = rig.buffer.newest_transform(shooter_id).unwrap();
        assert!(pose.position.distance(presented.transform.position) < 1.0e-5);
        assert!(pose.rotation.angle_between(presented.transform.rotation) < 2.0e-3);
        assert!(
            pose.position.distance(authoritative.position) > 0.1,
            "strafe lead"
        );
        assert!(
            pose.rotation.angle_between(authoritative.rotation) > 0.05,
            "turn lead"
        );
        assert_eq!(Some(eye), presented.eye_height, "the drawn stance's eye");
        assert!(
            (eye - drawn_eye).abs() < 1.0e-6,
            "fire tick {fire_tick}: eye {eye}"
        );
        assert!(
            rig.movement().capsule.eye_height < standing - 0.4,
            "the authority crouched"
        );
    }
}

// AC 17d (O50): the host serializes the flight's raw pose while its offset is
// non-zero; the offset rides only the surface.
#[test]
fn host_serializes_the_raw_flight_pose_with_an_offset_set() {
    let mut rig = HostRig::new(Setup::eligible());
    let frames = rig.run(1, 0, 2);
    let (flight, network_id) = rig.flight.unwrap();
    assert!(rig.offset().length() > 0.5, "an offset is set");
    let raw = rig
        .registry
        .get_component::<Transform>(flight)
        .unwrap()
        .position;
    let snapshots = produce_owned_snapshots(
        &rig.registry,
        &rig.replicable,
        &mut rig.allocator,
        &rig.owners,
        &HostCommandQueues::new(),
    );
    let serialized = snapshots
        .iter()
        .find(|snapshot| snapshot.network_id == network_id)
        .and_then(|snapshot| {
            snapshot
                .components
                .iter()
                .find_map(|component| match component {
                    ComponentPayload::Transform(transform) => Some(Vec3::from(transform.position)),
                    _ => None,
                })
        })
        .expect("the flight serializes a Transform");
    assert_eq!(serialized, raw, "no offset on the wire");
    assert!(frames.last().unwrap().sprite.unwrap().distance(raw) > 1.0e-3);
}

// AC 17g (O52), host seat: flight removal and `despawn_all` take the offset
// with the entity, and a spawn into a freed slot starts at zero.
#[test]
fn host_flight_removal_and_despawn_all_end_the_offset() {
    let (mut rig, _, _, _) = contact_run(true);
    let (flight, _) = rig.flight.unwrap();
    for _ in 0..12 {
        rig.fixed_tick(false);
    }
    assert!(
        !rig.registry.exists(flight),
        "the acknowledged flight was removed"
    );
    let reused = rig.registry.spawn(Transform::default());
    assert_eq!(
        rig.registry
            .presentation()
            .transform(reused)
            .unwrap()
            .position,
        Vec3::ZERO
    );

    let mut rig = HostRig::new(Setup::eligible());
    rig.run(1, 0, 2);
    let (flight, _) = rig.flight.unwrap();
    assert!(rig.offset().length() > 0.5);
    rig.presentations.despawn_all(&mut rig.registry);
    assert!(!rig.registry.exists(flight));
    assert!(rig.presentations.flights.is_empty());
}

/// `id`'s current offset, read through the surface while briefly drawn.
fn raw_offset(registry: &mut EntityRegistry, id: EntityId) -> Vec3 {
    let drawn = registry.presentation().draws(id);
    registry.set_drawn(id, true).unwrap();
    let offset = registry.presentation().transform(id).unwrap().position
        - registry.get_component::<Transform>(id).unwrap().position;
    registry.set_drawn(id, drawn).unwrap();
    offset
}

// AC 17g (O64): a marched flight ends its offset where it stops drawing: on the
// blast release, and on the frame its march finds the wall ahead of the
// release.
#[test]
fn host_marched_flight_ends_the_offset_where_it_stops_drawing() {
    use super::{CombinedCollisionWorld, HostSeatRig, wall_at_x, world_point};
    let wall = wall_at_x(8.0);
    let world = CombinedCollisionWorld::static_only(&wall, MovingBody::Nobody);
    let offset = Vec3::new(-1.0, 0.5, 0.0);

    // Declared up front: the release undraws it.
    let mut rig = HostSeatRig::marched(30.0);
    rig.acking = false;
    rig.declare(vec![world_point(8.0)]);
    rig.registry
        .set_emergence_offset(rig.visual, Some(offset), offset)
        .unwrap();
    while rig.march_tick(&world).is_empty() {
        assert!(rig.draws());
        assert!(raw_offset(&mut rig.registry, rig.visual).distance(offset) < EPSILON);
    }
    assert!(!rig.draws());
    assert_eq!(raw_offset(&mut rig.registry, rig.visual), Vec3::ZERO);

    // The march finds the wall before the declaration binds.
    let mut rig = HostSeatRig::marched(30.0);
    rig.acking = false;
    rig.registry
        .set_emergence_offset(rig.visual, Some(offset), offset)
        .unwrap();
    let mut resolved = false;
    for _ in 0..12 {
        assert!(rig.march_tick(&world).is_empty());
        if rig.draws() {
            assert!(raw_offset(&mut rig.registry, rig.visual).distance(offset) < EPSILON);
        } else {
            resolved = true;
            assert_eq!(raw_offset(&mut rig.registry, rig.visual), Vec3::ZERO);
        }
    }
    assert!(resolved, "the march stopped drawing at the wall");
}

// The flight's path ends inside the blend: about 4 m of offset over 2.5 m of
// remaining range. It stays drawn at its end while its shot is retained, so
// the offset collapses onto the path end and is zero there, its weight never
// rising and no frame stepping backward.
#[test]
fn host_flight_ending_its_path_inside_the_blend_converges_at_its_end() {
    let end = 3.0;
    let mut rig = HostRig::new(Setup {
        shooter_at: Vec3::new(-3.0, 0.0, 1.0),
        range: end,
        ..Setup::eligible()
    });
    let frames = rig.run(1, 0, 14);
    let s0 = frames[0].raw;
    let o = rig.launch() - s0;
    assert!((3.5..4.5).contains(&o.length()), "|o| {}", o.length());
    assert!(
        end - s0.x < (1.1 * o.length()).max(SPEED * 0.120),
        "the path ends inside the blend"
    );
    let last = frames.last().unwrap();
    assert!(
        (last.raw.x - end).abs() < EPSILON,
        "stopped at its path end"
    );
    assert!(
        last.sprite.is_some(),
        "still drawn while its shot is retained"
    );
    for pair in frames.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let (from_sprite, to_sprite) = (from.sprite.unwrap(), to.sprite.unwrap());
        assert!(
            to_sprite.x >= from_sprite.x - EPSILON,
            "sprite stepped backward"
        );
        assert!(
            to.model.unwrap().x >= from.model.unwrap().x - EPSILON,
            "model stepped backward"
        );
        // The raw offset is the weight times o.
        assert!(
            (to_sprite - to.raw).length() <= (from_sprite - from.raw).length() + EPSILON,
            "the weight rose"
        );
    }
    let plane = end - s0.x;
    for frame in &frames {
        let travel = frame.raw.x - s0.x;
        let bound = o.length() * (plane - travel).max(0.0) / plane;
        assert!(
            (frame.sprite.unwrap() - frame.raw).length() <= bound + EPSILON,
            "collapses with the remaining travel to its end"
        );
        if frame.raw.x >= end - EPSILON {
            assert!(
                frame.sprite.unwrap().distance(frame.raw) < EPSILON,
                "sprite at its end"
            );
        }
        if frame.blended.x >= end - EPSILON {
            assert!(
                frame.model.unwrap().distance(frame.blended) < EPSILON,
                "model at its end"
            );
        }
    }
}

// A marched flight frozen short of its path end and still drawn, by a refused
// release or a march dropped with none, holds no offset while it awaits its
// end's acknowledgement.
#[test]
fn host_marched_flight_frozen_short_of_its_end_drops_its_offset() {
    let cases: [HostChange; 2] = [
        ("refused release", |rig| {
            rig.presentations.note_march_release(
                rig.shot_id,
                crate::splash_march::MarchRelease {
                    cursor: Vec3::ZERO,
                    blast: None,
                    on_sky: false,
                },
            );
        }),
        ("march dropped", |rig| {
            rig.open_shots.drop_march(rig.shot_id)
        }),
    ];
    for (name, freeze) in cases {
        let mut rig = HostRig::new(Setup {
            marched: true,
            acking: false,
            ..Setup::eligible()
        });
        rig.fixed_tick(true);
        for _ in 0..3 {
            rig.frame(0.0);
            rig.fixed_tick(false);
        }
        assert!(rig.offset().length() > 0.5, "{name}: seeded and held");
        freeze(&mut rig);
        rig.fixed_tick(false);
        rig.frame(0.0);
        let (flight, _) = rig.flight.unwrap();
        assert!(rig.registry.presentation().draws(flight), "{name}: drawn");
        assert_eq!(
            rig.registry
                .presentation()
                .transform(flight)
                .unwrap()
                .position,
            rig.registry
                .get_component::<Transform>(flight)
                .unwrap()
                .position,
            "{name}: no offset"
        );
    }
}
