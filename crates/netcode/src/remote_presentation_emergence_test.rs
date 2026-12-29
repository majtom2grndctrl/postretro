// A player's projectile seen from the client seat over the relay: it draws its
// first frame at its shooter's launch point and converges onto its sampled
// flight. A synthetic launch point stands in for the engine's.
// See: context/plans/done/coop--remote-presentation-timeline/research.md
// §Emergence offset · context/lib/testing_guide.md

use std::cell::RefCell;
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{EntityId, Transform};
use postretro_net::harness::LinkConfig;
use postretro_net::wire::{
    NetworkId, WeaponCue, WeaponCueAnchor, WeaponCueContact, WeaponCueKind, WireShotId,
};

use super::endpoint::NetEndpoint;
use super::predict_reconcile_harness_test_fixtures::{CLIENT_ID, START, idle_command};
use super::predict_reconcile_relay_link_test_fixtures::fixed_delay_link;
use super::predict_reconcile_relay_test_fixtures::RelayHarness;

/// Projectile speed in metres per host tick (30 m/s).
const SPEED_PER_TICK: f32 = 0.5;
const SPEED: f32 = SPEED_PER_TICK * 60.0;
/// The synthetic held-gun offset below the drawn eye.
const HELD_GUN: Vec3 = Vec3::new(0.0, -0.3, 0.0);
/// The flight runs along +X from the origin.
const FLIGHT: Vec3 = Vec3::X;

/// What differs between runs; each excluded run changes one field of
/// [`Setup::eligible`].
#[derive(Clone, Copy)]
struct Setup {
    link: LinkConfig,
    /// Run the emergence pass (a build with the offset).
    offset: bool,
    /// The shooter's spawn path, or no shooter (the shot names the client's
    /// own pawn, network id 1).
    shooter: Option<DescriptorSpawnPath>,
    shooter_at: Vec3,
    /// Hide the shooter's display copy on the client before the shot.
    hide_shooter: bool,
    /// The shooter moves along Z each tick, and the shot spawns the tick it is
    /// first replicated, so both emerge together.
    spawn_together: bool,
    /// A wall whose impact cue names the shot.
    wall_x: Option<f32>,
    /// Ticks the shot holds still after spawning before it flies.
    hold_ticks: u32,
    /// Spawn the shooter before the client joins and the shot right after, so
    /// both map inside the participation epoch's opening window.
    in_window: bool,
    frames: usize,
}

impl Setup {
    fn eligible() -> Self {
        Self {
            link: fixed_delay_link(0x2600),
            offset: true,
            shooter: Some(DescriptorSpawnPath::NetworkSlot),
            shooter_at: Vec3::new(-1.0, START.y, 1.0),
            hide_shooter: false,
            spawn_together: false,
            wall_x: None,
            hold_ticks: 0,
            in_window: false,
            frames: 60,
        }
    }
}

/// One client frame's view of the shot.
#[derive(Debug, Clone, Copy)]
struct Seen {
    frame: u64,
    /// Drawn pose through the presentation surface, `None` while undrawn.
    drawn: Option<Vec3>,
    /// The raw `Transform`: the pose sampled this frame.
    sampled: Option<Vec3>,
    /// The launch point the pass resolved this frame, if it asked.
    launch: Option<Vec3>,
    contact_known: bool,
    mapped: bool,
    shooter_drawn: bool,
}

struct Run {
    seen: Vec<Seen>,
    flash_frames: Vec<u64>,
    flash_points: Vec<Vec3>,
    impact_frames: Vec<u64>,
}

impl Run {
    fn emerged(&self) -> usize {
        self.seen
            .iter()
            .position(|seen| seen.drawn.is_some())
            .expect("the shot emerged")
    }

    /// The first frame after emergence with no body.
    fn retired(&self) -> Option<usize> {
        let emerged = self.emerged();
        self.seen[emerged..]
            .iter()
            .position(|seen| seen.drawn.is_none())
            .map(|offset| emerged + offset)
    }

    /// The drawn minus the sampled pose on each drawn frame.
    fn offsets(&self) -> Vec<Vec3> {
        self.seen
            .iter()
            .filter_map(|seen| Some(seen.drawn? - seen.sampled?))
            .collect()
    }

    fn seeded(&self) -> bool {
        self.offsets().iter().any(|offset| offset.length() > 1.0e-4)
    }
}

fn client_pose(h: &RelayHarness, network_id: NetworkId) -> (Option<Vec3>, Option<Vec3>, bool) {
    let NetEndpoint::Client { replication, .. } = &h.endpoint else {
        unreachable!("the relay endpoint is a client");
    };
    let Some(id) = replication.entity_for_network_id(network_id) else {
        return (None, None, false);
    };
    (
        h.client_registry
            .presentation()
            .transform(id)
            .ok()
            .map(|transform| transform.position),
        h.client_registry
            .get_component::<Transform>(id)
            .ok()
            .map(|transform| transform.position),
        replication.flight_contact_known(network_id),
    )
}

fn client_entity(h: &RelayHarness, network_id: NetworkId) -> Option<EntityId> {
    let NetEndpoint::Client { replication, .. } = &h.endpoint else {
        unreachable!("the relay endpoint is a client");
    };
    replication.entity_for_network_id(network_id)
}

fn run(setup: Setup) -> Run {
    let mut h = RelayHarness::new(setup.link, setup.link);
    h.sample_remotes = true;
    let launches: Rc<RefCell<Vec<(u64, Vec3)>>> = Rc::default();
    let frame_clock: Rc<RefCell<u64>> = Rc::default();
    if setup.offset {
        let launches = Rc::clone(&launches);
        let frame_clock = Rc::clone(&frame_clock);
        h.launch_point = Some(Box::new(move |registry, shooter| {
            let pose = registry.presentation().transform(shooter.entity).ok()?;
            let point = pose.position + Vec3::Y * shooter.eye_height + HELD_GUN;
            launches.borrow_mut().push((*frame_clock.borrow(), point));
            Some(point)
        }));
    }
    let spawn_shooter = |h: &mut RelayHarness| {
        setup.shooter.map(|spawn_path| {
            h.spawn_replicated_host_shooter(
                Transform {
                    position: setup.shooter_at,
                    ..Transform::default()
                },
                spawn_path,
            )
        })
    };
    let shooter = if setup.in_window {
        let shooter = spawn_shooter(&mut h);
        h.join();
        shooter
    } else {
        h.join();
        for _ in 0..60 {
            h.frame(&idle_command());
        }
        spawn_shooter(&mut h)
    };
    if !setup.spawn_together && !setup.in_window {
        for _ in 0..40 {
            h.frame(&idle_command());
        }
        if let Some((_, shooter_id)) = shooter {
            let entity = client_entity(&h, shooter_id).expect("the client maps the shooter");
            assert!(
                h.client_registry.presentation().draws(entity),
                "the shooter is drawn before the shot"
            );
            if setup.hide_shooter {
                h.client_registry.set_drawn(entity, false).unwrap();
            }
        }
    }
    if h.host_tick.is_multiple_of(2) {
        h.frame(&idle_command());
    }
    let spawn_tick = h.host_tick;
    let pawn = shooter.map_or(1, |(_, network_id)| network_id.0);
    let (projectile, network_id) =
        h.spawn_replicated_host_projectile_shot_by(Transform::default(), spawn_tick, pawn);
    let contact_tick = setup
        .wall_x
        .map(|wall| spawn_tick + setup.hold_ticks + (wall / SPEED_PER_TICK) as u32);
    let mut seen = Vec::new();
    for _ in 0..setup.frames {
        let tick = h.host_tick;
        let flown = tick
            .wrapping_sub(spawn_tick)
            .saturating_sub(setup.hold_ticks);
        let mut x = SPEED_PER_TICK * flown as f32;
        if let Some(wall) = setup.wall_x {
            x = x.min(wall);
        }
        h.host_registry
            .set_component(
                projectile,
                Transform {
                    position: FLIGHT * x,
                    ..Transform::default()
                },
            )
            .unwrap();
        if setup.spawn_together
            && let Some((entity, _)) = shooter
        {
            let z = setup.shooter_at.z + 0.05 * tick.wrapping_sub(spawn_tick) as f32;
            h.host_registry
                .set_component(
                    entity,
                    Transform {
                        position: Vec3::new(setup.shooter_at.x, setup.shooter_at.y, z),
                        ..Transform::default()
                    },
                )
                .unwrap();
        }
        if Some(tick) == contact_tick {
            let wall = setup.wall_x.unwrap();
            let cue = WeaponCue {
                shot_id: WireShotId {
                    pawn,
                    start_tick: spawn_tick,
                    lane: 0,
                    ordinal: 0,
                },
                kind: WeaponCueKind::Impact,
                sound: Some("impact".into()),
                additional_sound: None,
                alias: None,
                anchor: WeaponCueAnchor::Contacts(vec![WeaponCueContact {
                    point: [wall, 0.0, 0.0],
                    normal: [-1.0, 0.0, 0.0],
                    target: None,
                }]),
                tick: super::observer_cue_tick(tick),
                projectile: Some(network_id),
                damaged_pawns: Vec::new(),
                weapon: None,
                damage_type: None,
                origin: None,
            };
            h.server.send_weapon_cues(CLIENT_ID, vec![cue]);
        }
        *frame_clock.borrow_mut() = h.frame + 1;
        h.frame(&idle_command());
        give_client_copy_projectile_provenance(&mut h, network_id);
        let (drawn, sampled, contact_known) = client_pose(&h, network_id);
        let mapped = client_entity(&h, network_id).is_some();
        let shooter_drawn = shooter
            .and_then(|(_, shooter_id)| client_entity(&h, shooter_id))
            .is_some_and(|entity| h.client_registry.presentation().draws(entity));
        let launch = launches
            .borrow()
            .iter()
            .rev()
            .find(|(frame, _)| *frame == h.frame)
            .map(|(_, point)| *point);
        seen.push(Seen {
            frame: h.frame,
            drawn,
            sampled,
            launch,
            contact_known,
            mapped,
            shooter_drawn,
        });
    }
    let impact_frames = h
        .presented_cues
        .iter()
        .filter(|(_, cue)| cue.projectile == Some(network_id))
        .map(|(frame, _)| *frame)
        .collect();
    Run {
        seen,
        flash_frames: h.flash_frames.clone(),
        flash_points: h.flash_points.iter().map(|(_, point)| *point).collect(),
        impact_frames,
    }
}

/// The relay client carries no projectile descriptor table; stamp the
/// provenance materialization would, so the contact flash resolves.
fn give_client_copy_projectile_provenance(h: &mut RelayHarness, network_id: NetworkId) {
    use postretro_entities::provenance::DescriptorProvenance;
    if let Some(id) = client_entity(h, network_id)
        && h.client_registry
            .get_component::<DescriptorProvenance>(id)
            .is_err()
    {
        h.client_registry
            .set_component(
                id,
                DescriptorProvenance {
                    canonical_name: "bolt".into(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::ProjectilePresentation,
                },
            )
            .unwrap();
    }
}

/// The O46 rows on an eligible run: emerges at the launch point, moves forward
/// on every frame the sampled flight advances by at most twice its step, and
/// reaches the sampled pose by max(120 ms of flight, 1.1 x |o|) of travel.
fn assert_emerges_at_launch_and_converges(run: &Run) {
    let emerged = run.emerged();
    let first = run.seen[emerged];
    let launch = first
        .launch
        .expect("the pass read the shooter on the emergence frame");
    let drawn = first.drawn.unwrap();
    let s0 = first.sampled.unwrap();
    assert!(
        drawn.distance(launch) < 1.0e-4,
        "emerges at the launch point: drawn {drawn:?}, launch {launch:?}"
    );
    let o = launch - s0;
    assert!(o.length() > 0.5, "a visible starting offset: {o:?}");
    let converge_travel = (1.1 * o.length()).max(SPEED * 0.120);
    let end = run.retired().unwrap_or(run.seen.len());
    let mut converged = false;
    for pair in run.seen[emerged..end].windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let (drawn_from, drawn_to) = (from.drawn.unwrap(), to.drawn.unwrap());
        let (sampled_from, sampled_to) = (from.sampled.unwrap(), to.sampled.unwrap());
        let sampled_step = sampled_to.distance(sampled_from);
        if sampled_step > 1.0e-6 {
            assert!(
                (drawn_to - drawn_from).dot(FLIGHT) > 0.0,
                "frame {}: moves forward while the flight advances",
                to.frame
            );
            assert!(
                drawn_to.distance(drawn_from) <= 2.0 * sampled_step + 1.0e-4,
                "frame {}: step {} within twice the sampled step {sampled_step}",
                to.frame,
                drawn_to.distance(drawn_from)
            );
        } else {
            assert!(
                drawn_to.distance(drawn_from) < 1.0e-5,
                "holds while the flight holds"
            );
        }
        let travel = (sampled_to - s0).dot(FLIGHT);
        if travel >= converge_travel - 1.0e-4 {
            assert!(
                drawn_to.distance(sampled_to) < 1.0e-4,
                "frame {}: converged by {converge_travel} m of travel",
                to.frame
            );
            converged = true;
        }
    }
    assert!(converged, "the run flies past the convergence travel");
}

// AC 17a (O46), client seat, another client's shot.
#[test]
fn another_clients_shot_emerges_at_the_shooters_launch_point_and_converges() {
    let run = run(Setup::eligible());
    assert_emerges_at_launch_and_converges(&run);
}

// AC 17a (O46), client seat, the host's shot.
#[test]
fn the_hosts_shot_emerges_at_the_shooters_launch_point_and_converges() {
    let run = run(Setup {
        shooter: Some(DescriptorSpawnPath::PlayerSpawn),
        ..Setup::eligible()
    });
    assert_emerges_at_launch_and_converges(&run);
}

/// The retirement rows: one flash, burst and sound on the retirement frame.
fn retirement(run: &Run) -> (usize, Vec<u64>, Vec<Vec3>, Vec<u64>) {
    let retired = run.retired().expect("the shot retired");
    (
        retired,
        run.flash_frames.clone(),
        run.flash_points.clone(),
        run.impact_frames.clone(),
    )
}

// AC 17a (O46, O50): a wall past the convergence travel retires the shot on
// the same frame, with the same flash, flash point and impact, as a run with
// no offset; no drawn frame crosses the clamp plane.
#[test]
fn wall_retirement_equals_the_run_without_the_offset() {
    let wall = Setup {
        wall_x: Some(6.0),
        frames: 90,
        ..Setup::eligible()
    };
    let with = run(wall);
    let without = run(Setup {
        offset: false,
        ..wall
    });
    assert!(with.seeded() && !without.seeded());
    assert_emerges_at_launch_and_converges(&with);
    assert_eq!(retirement(&with), retirement(&without));
    let (retired, flash_frames, flash_points, impact_frames) = retirement(&with);
    assert_eq!(
        flash_frames,
        [with.seen[retired].frame],
        "one flash on retirement"
    );
    assert_eq!(impact_frames, flash_frames, "impact with the flash");
    assert_eq!(flash_points, [Vec3::X * 6.0], "flash at the contact");
    assert!(
        with.seen
            .iter()
            .filter_map(|seen| seen.drawn)
            .all(|drawn| drawn.x <= 6.0 + 1.0e-4),
        "never past the plane"
    );
}

// AC 17a (O47, O62): a point-blank wall whose contact becomes known inside the
// blend collapses the offset with the sampled flight's remaining travel to the
// plane: within that bound and below the O46 weight on every frame after the
// flight advances past the pose where it became known, forward, never past the
// sampled pose or the plane, and the same retirement as without the offset.
#[test]
fn point_blank_contact_collapses_the_offset_onto_the_wall() {
    const WALL: f32 = 2.5;
    let point_blank = Setup {
        wall_x: Some(WALL),
        frames: 60,
        ..Setup::eligible()
    };
    let with = run(point_blank);
    let without = run(Setup {
        offset: false,
        ..point_blank
    });
    assert_eq!(retirement(&with), retirement(&without));
    let emerged = with.emerged();
    let retired = with.retired().expect("the shot retired");
    let first = with.seen[emerged];
    let s0 = first.sampled.unwrap();
    let o = first.drawn.unwrap() - s0;
    assert!(o.length() > 0.5, "seeded: {o:?}");
    let converge_travel = (1.1 * o.length()).max(SPEED * 0.120);
    let plane_travel = (Vec3::X * WALL - s0).dot(FLIGHT);
    assert!(
        plane_travel < converge_travel,
        "the plane lies inside the blend"
    );
    let known = (emerged..retired)
        .find(|&index| with.seen[index].contact_known)
        .expect("the contact became known while drawn");
    let known_seen = with.seen[known];
    let known_travel = (known_seen.sampled.unwrap() - s0).dot(FLIGHT);
    let known_length = (known_seen.drawn.unwrap() - known_seen.sampled.unwrap()).length();
    assert!(
        known_length > 1.0e-3,
        "the offset is non-zero when the contact is known"
    );
    assert!(
        plane_travel - known_travel > SPEED_PER_TICK,
        "the plane is more than one sampled step beyond the known pose"
    );
    let mut previous = known_seen.drawn.unwrap();
    let mut checked = 0;
    for seen in &with.seen[known + 1..retired] {
        let (drawn, sampled) = (seen.drawn.unwrap(), seen.sampled.unwrap());
        let travel = (sampled - s0).dot(FLIGHT);
        let offset = (drawn - sampled).length();
        let bound = known_length * (plane_travel - travel) / (plane_travel - known_travel);
        assert!(
            offset <= bound + 1.0e-4,
            "frame {}: {offset} within {bound}",
            seen.frame
        );
        if travel > known_travel + 1.0e-4 {
            let o46 = o.length() * (1.0 - travel / converge_travel);
            assert!(
                offset < o46,
                "frame {}: {offset} below the O46 {o46}",
                seen.frame
            );
            checked += 1;
        }
        assert!(
            drawn.x <= sampled.x + 1.0e-5 && drawn.x <= WALL,
            "never ahead"
        );
        assert!(drawn.x >= previous.x - 1.0e-5, "never backward");
        previous = drawn;
    }
    assert!(
        checked > 0,
        "frames ran between the known pose and the wall"
    );
}

// AC 17c (O48, O49, O53, O54, O58, O60): each run differs from the eligible
// one in one property and seeds nothing; it draws its sampled pose on every
// frame, never a non-finite one.
#[test]
fn excluded_shots_draw_their_sampled_pose() {
    let mut runs = vec![
        (
            "no shooter: the shot names the local pawn",
            Setup {
                shooter: None,
                ..Setup::eligible()
            },
        ),
        (
            "shooter hidden",
            Setup {
                hide_shooter: true,
                ..Setup::eligible()
            },
        ),
        (
            "not a player pawn",
            Setup {
                shooter: Some(DescriptorSpawnPath::RuntimeSpawn),
                ..Setup::eligible()
            },
        ),
        (
            "past the bound",
            Setup {
                shooter_at: Vec3::new(-6.5, START.y, 1.0),
                ..Setup::eligible()
            },
        ),
        (
            "not behind the shot",
            Setup {
                shooter_at: Vec3::new(4.0, START.y, 1.0),
                ..Setup::eligible()
            },
        ),
        (
            "emerged held on one sample",
            Setup {
                hold_ticks: 12,
                ..Setup::eligible()
            },
        ),
    ];
    // Control: the eligible run seeds.
    assert!(run(Setup::eligible()).seeded());
    for (name, setup) in runs.drain(..) {
        let run = run(setup);
        run.emerged();
        assert!(!run.seeded(), "{name}: seeded an offset");
        assert!(
            run.seen
                .iter()
                .filter_map(|seen| seen.drawn)
                .all(|drawn| drawn.is_finite()),
            "{name}: a non-finite pose"
        );
    }
}

// AC 17f (O59): a shooter and its shot that emerge on one frame seed from the
// shooter's pose drawn that frame.
#[test]
fn shooter_and_shot_emerging_on_one_frame_seed_from_that_frames_pose() {
    let run = run(Setup {
        spawn_together: true,
        ..Setup::eligible()
    });
    let emerged = run.emerged();
    let shooter_emerged = run
        .seen
        .iter()
        .position(|seen| seen.shooter_drawn)
        .expect("the shooter emerged");
    assert_eq!(
        shooter_emerged, emerged,
        "shooter and shot emerge on one frame"
    );
    assert_emerges_at_launch_and_converges(&run);
}

// AC 17c (O60): a player's shot mapped inside the opening window never leaves
// the gate: it draws its baseline pose from its mapping frame, unseeded.
#[test]
fn shot_mapped_inside_the_opening_window_seeds_nothing() {
    let run = run(Setup {
        in_window: true,
        ..Setup::eligible()
    });
    let mapped = run
        .seen
        .iter()
        .position(|seen| seen.mapped)
        .expect("the shot mapped");
    assert!(run.seen[mapped].shooter_drawn, "the shooter is drawn");
    assert!(
        run.seen[mapped].drawn.is_some(),
        "drawn from its mapping frame"
    );
    assert!(!run.seeded());
}
