// The client seat's emergence blend over direct snapshot applies: which shots
// seed, how the offset presents across frame alphas, and every end.
// See: context/plans/done/coop--remote-presentation-timeline/research.md
// §Emergence offset (O48, O51, O52, O53, O58, O60, O61, O63)

use glam::{Quat, Vec3};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_net::wire::{
    ComponentPayload, EntityRecord, NetworkId, SnapshotMessage, WireGroundRef, WireMovementState,
    WirePlayerMovementState, WireProjectilePresentation, WireShotId, WireTeleportState,
    WireTransform,
};

use super::super::ClientReplication;
use crate::LaunchShooter;

const SHOOTER: u32 = 2;
const SHOT: u32 = 9;
const EYE: f32 = 1.5;
const HELD_GUN: Vec3 = Vec3::new(0.0, -0.3, 0.0);
const SHOOTER_AT: Vec3 = Vec3::new(-1.0, 0.0, 1.0);

fn transform(position: Vec3, yaw: f32) -> ComponentPayload {
    let rotation = Quat::from_rotation_y(yaw);
    ComponentPayload::Transform(WireTransform {
        position: position.to_array(),
        rotation: rotation.to_array(),
        scale: [1.0; 3],
    })
}

fn movement(generation: u8) -> ComponentPayload {
    let mut teleport = WireTeleportState::default();
    teleport.generation = generation;
    ComponentPayload::PlayerMovementState(WirePlayerMovementState {
        life_state: 255,
        life_state_elapsed_ticks: 0,
        life_state_table_revision: 0,
        assistable: false,
        teleport,
        knockback_velocity: [0.0; 3],
        push_velocity: [0.0; 3],
        velocity: [0.0; 3],
        ground: WireGroundRef::World,
        air_jumps_remaining: 1,
        air_dashes_remaining: 1,
        dash_cooldown_ms: 0.0,
        air_ticks: 0,
        movement_state: WireMovementState::Normal,
        coyote_timer_ms: 0.0,
        jump_buffer_timer_ms: 0.0,
        jump_spent: false,
        swim_reentry_latched: false,
        capsule_half_height: 0.8,
        capsule_eye_height: EYE,
        aim_pitch: 0.0,
    })
}

fn facts(pawn: u32) -> WireProjectilePresentation {
    WireProjectilePresentation {
        sprite_size: None,
        model_scale: 1.0,
        shot_id: Some(WireShotId {
            pawn,
            start_tick: 0,
            lane: 0,
            ordinal: 0,
        }),
    }
}

fn record(
    network_id: u32,
    baseline: u32,
    components: Vec<ComponentPayload>,
    projectile: Option<WireProjectilePresentation>,
) -> EntityRecord {
    if baseline == 1 {
        EntityRecord::FullBaseline {
            assist_facts: None,
            action_prompt: None,
            network_id,
            baseline_id: 1,
            last_processed_client_tick: None,
            local_player: false,
            entity_class: None,
            active_weapon_archetype: None,
            npc_equipment: None,
            projectile_presentation: projectile,
            presentation_binding: None,
            rays_pass: false,
            takes_up_space: None,
            weapon_action: None,
            weapon_mode: 0,
            components,
        }
    } else {
        EntityRecord::Delta {
            assist_facts: None,
            action_prompt: None,
            network_id,
            baseline_ref: baseline - 1,
            new_baseline_id: baseline,
            last_processed_client_tick: None,
            local_player: false,
            entity_class: None,
            active_weapon_archetype: None,
            npc_equipment: None,
            projectile_presentation: projectile,
            presentation_binding: None,
            rays_pass: false,
            takes_up_space: None,
            weapon_action: None,
            weapon_mode: 0,
            components,
        }
    }
}

fn snapshot(sequence: u32, server_tick: u32, records: Vec<EntityRecord>) -> SnapshotMessage {
    SnapshotMessage {
        sequence,
        server_tick,
        records,
        state_schema_fingerprint: [0; 32],
        state_records: Vec::new(),
        faction_sentiment_record: None,
        friendly_fire_record: None,
        ghost_audio: None,
        sky_controls: None,
        server_script_time: 0.0,
        level_tick: 0,
    }
}

/// A shot flying +X at 0.5 m per tick from x = 0.5 at its first sample.
fn shot_x(tick: u32, first_tick: u32) -> f32 {
    0.5 + 0.5 * (tick - first_tick) as f32
}

/// A named change applied to the rig.
type RigCase = (&'static str, fn(&mut Rig));

struct Rig {
    registry: EntityRegistry,
    client: ClientReplication,
    sequence: u32,
    shot_baseline: u32,
    shooter_baseline: u32,
    launches: Vec<(EntityId, Vec3)>,
    /// Run the emergence pass each frame.
    offset: bool,
}

impl Rig {
    /// A remote player shooter mapped in the opening window and drawn; the
    /// window closes on the first frame.
    fn new() -> Self {
        let mut rig = Self {
            registry: EntityRegistry::new(),
            client: ClientReplication::new(),
            sequence: 0,
            shot_baseline: 0,
            shooter_baseline: 0,
            launches: Vec::new(),
            offset: true,
        };
        let shooter = rig.shooter_record(SHOOTER_AT, 0.0, 0);
        rig.apply(100, vec![shooter]);
        rig.client
            .cache_remote_entity_class(NetworkId(SHOOTER), "pawn:player");
        rig.frame(100.0);
        assert!(rig.registry.presentation().draws(rig.shooter()));
        rig
    }

    fn apply(&mut self, tick: u32, records: Vec<EntityRecord>) {
        let message = snapshot(self.sequence, tick, records);
        self.sequence += 1;
        self.client.apply_snapshot(&mut self.registry, &message);
    }

    fn shot_record(&mut self, x: f32, pawn: u32) -> EntityRecord {
        self.shot_baseline += 1;
        record(
            SHOT,
            self.shot_baseline,
            vec![transform(Vec3::X * x, 0.0)],
            Some(facts(pawn)),
        )
    }

    fn shooter_record(&mut self, at: Vec3, yaw: f32, generation: u8) -> EntityRecord {
        rig_shooter(&mut self.shooter_baseline, at, yaw, generation)
    }

    /// A render frame: sampling, then the emergence pass.
    fn frame(&mut self, render_tick: f64) {
        self.client
            .sample_into_registry(&mut self.registry, render_tick, 0.0, 1.0);
        if self.offset {
            let launches = &mut self.launches;
            self.client.seed_emergence_offsets(
                &mut self.registry,
                &mut |registry: &EntityRegistry, shooter: LaunchShooter| {
                    let pose = registry.presentation().transform(shooter.entity).ok()?;
                    let point = pose.position + Vec3::Y * shooter.eye_height + HELD_GUN;
                    launches.push((shooter.entity, point));
                    Some(point)
                },
            );
        }
    }

    fn shooter(&self) -> EntityId {
        self.client
            .entity_for_network_id(NetworkId(SHOOTER))
            .unwrap()
    }

    fn shot(&self) -> Option<EntityId> {
        self.client.entity_for_network_id(NetworkId(SHOT))
    }

    fn drawn(&self) -> Option<Vec3> {
        let shot = self.shot()?;
        self.registry
            .presentation()
            .transform(shot)
            .ok()
            .map(|pose| pose.position)
    }

    fn sampled(&self) -> Vec3 {
        self.registry
            .get_component::<Transform>(self.shot().unwrap())
            .unwrap()
            .position
    }

    /// The registry offset of `entity` drawn or not: drawn for the read.
    fn offset_of(&mut self, entity: EntityId) -> Vec3 {
        let drawn = self.registry.presentation().draws(entity);
        self.registry.set_drawn(entity, true).unwrap();
        let surface = self.registry.presentation();
        let offset = surface
            .interpolated_transform(entity, 0.0)
            .unwrap()
            .position
            - self
                .registry
                .interpolated_transform(entity, 0.0)
                .unwrap()
                .position
            + surface.transform(entity).unwrap().position
            - self
                .registry
                .get_component::<Transform>(entity)
                .unwrap()
                .position;
        self.registry.set_drawn(entity, drawn).unwrap();
        offset
    }

    /// Map the shot after the window at tick 102 and give it a second sample
    /// at 104; the shooter stays still.
    fn fire(&mut self) {
        let first = self.shot_record(shot_x(102, 102), SHOOTER);
        self.apply(102, vec![first]);
        let second = self.shot_record(shot_x(104, 102), SHOOTER);
        self.apply(104, vec![second]);
    }

    /// Keep the shot flying to `tick`, one snapshot per two ticks.
    fn fly_to(&mut self, tick: u32) {
        let x = shot_x(tick, 102);
        let next = self.shot_record(x, SHOOTER);
        self.apply(tick, vec![next]);
    }
}

fn rig_shooter(baseline: &mut u32, at: Vec3, yaw: f32, generation: u8) -> EntityRecord {
    *baseline += 1;
    record(
        SHOOTER,
        *baseline,
        vec![transform(at, yaw), movement(generation)],
        None,
    )
}

/// An eligible shot: seeded at the launch point on its emergence frame.
fn seeded_rig() -> Rig {
    let mut rig = Rig::new();
    rig.fire();
    rig.frame(102.0);
    let launch = SHOOTER_AT + Vec3::Y * EYE + HELD_GUN;
    let drawn = rig.drawn().expect("emerged");
    assert!(
        drawn.distance(launch) < 1.0e-5,
        "emerges at the launch point"
    );
    assert!(rig.sampled().distance(Vec3::X * 0.5) < 1.0e-5);
    rig
}

// AC 17e (O56, O63), client seat: a model-bodied player's shot draws its
// launch point on its emergence frame and the same pose at every frame alpha.
#[test]
fn client_mesh_body_draws_the_launch_point_and_is_alpha_invariant() {
    let mut rig = seeded_rig();
    for render_tick in [102.0, 102.5, 103.0] {
        if render_tick > 102.0 {
            rig.fly_to(106);
            rig.frame(render_tick);
        }
        let shot = rig.shot().unwrap();
        let surface = rig.registry.presentation();
        let poses: Vec<Vec3> = [0.0, 0.5, 1.0]
            .into_iter()
            .map(|alpha| {
                surface
                    .interpolated_transform(shot, alpha)
                    .unwrap()
                    .position
            })
            .collect();
        assert!(poses.iter().all(|pose| pose.distance(poses[0]) < 1.0e-6));
        assert!(poses[0].distance(rig.drawn().unwrap()) < 1.0e-6);
    }
}

// AC 17c (O53): a shot that emerges held on one sample, because a newer
// snapshot omitted it, seeds nothing and gains nothing when it moves.
#[test]
fn one_sample_emergence_seeds_nothing() {
    for omitted in [false, true] {
        let mut rig = Rig::new();
        let first = rig.shot_record(shot_x(102, 102), SHOOTER);
        rig.apply(102, vec![first]);
        if omitted {
            rig.apply(104, Vec::new());
        } else {
            let second = rig.shot_record(shot_x(104, 102), SHOOTER);
            rig.apply(104, vec![second]);
        }
        rig.frame(102.0);
        assert!(rig.drawn().is_some(), "emerged");
        let seeded = rig.drawn().unwrap().distance(rig.sampled()) > 1.0e-4;
        assert_eq!(seeded, !omitted, "omitted {omitted}");
        if omitted {
            rig.fly_to(106);
            rig.fly_to(108);
            for render_tick in [104.0, 105.0, 106.0, 107.0] {
                rig.frame(render_tick);
                let drawn = rig.drawn().unwrap();
                assert!(drawn.is_finite());
                assert!(drawn.distance(rig.sampled()) < 1.0e-6, "no offset gained");
            }
        }
    }
}

// Regression: the seed read its flight direction from the two newest buffered
// samples, so a host snap-back onto a late contact buffered ahead of the
// emergence frame reversed it and the shot lost its offset.
#[test]
fn seed_direction_reads_the_drawn_segment_not_a_reversing_newest_pair() {
    let mut rig = Rig::new();
    rig.fire();
    rig.fly_to(106);
    // The flight passed its contact and the host put it back next tick.
    let snapped = rig.shot_record(shot_x(106, 102) - 0.6, SHOOTER);
    rig.apply(108, vec![snapped]);
    rig.frame(102.0);
    let launch = SHOOTER_AT + Vec3::Y * EYE + HELD_GUN;
    let drawn = rig.drawn().expect("emerged");
    assert!(
        drawn.distance(launch) < 1.0e-5,
        "seeded along the drawn segment: drew {drawn:?}"
    );
    rig.frame(103.0);
    assert!(
        rig.drawn().unwrap().x <= rig.sampled().x + 1.0e-6,
        "never ahead of the sampled flight"
    );
}

// AC 17c (O58): a shooter drawn across a teleport from where it stood at the
// shot's first sample seeds nothing; the same run without the generation
// change seeds.
#[test]
fn teleport_between_the_drawn_shooter_and_the_fire_seeds_nothing() {
    for teleported in [false, true] {
        let mut rig = Rig::new();
        let first = rig.shot_record(shot_x(102, 102), SHOOTER);
        rig.apply(102, vec![first]);
        let second = rig.shot_record(shot_x(104, 102), SHOOTER);
        let moved = rig.shooter_record(SHOOTER_AT + Vec3::Z, 0.0, u8::from(teleported));
        rig.apply(104, vec![second, moved]);
        let third = rig.shot_record(shot_x(106, 102), SHOOTER);
        rig.apply(106, vec![third]);
        // The render tick snaps past the shot's first sample and the move.
        rig.frame(104.5);
        let seeded = rig.drawn().unwrap().distance(rig.sampled()) > 1.0e-4;
        assert_eq!(seeded, !teleported, "teleported {teleported}");
    }
}

// AC 17c (O48): no seed when the shooter is the local pawn, unmapped, hidden,
// or not a player pawn; each differs from the eligible run in that alone.
#[test]
fn shooter_eligibility_guards() {
    let cases: [RigCase; 4] = [
        ("local pawn", |rig| {
            rig.client.local_pawn = Some(NetworkId(SHOOTER))
        }),
        ("not a player pawn", |rig| {
            rig.client
                .cache_remote_entity_class(NetworkId(SHOOTER), "descriptor:imp");
        }),
        ("hidden", |rig| {
            let shooter = rig.shooter();
            rig.registry.set_drawn(shooter, false).unwrap();
        }),
        ("unmapped", |rig| {
            rig.client.remove_mapping(NetworkId(SHOOTER));
        }),
    ];
    // Control: the eligible run seeds.
    seeded_rig();
    for (name, exclude) in cases {
        let mut rig = Rig::new();
        exclude(&mut rig);
        rig.fire();
        rig.frame(102.0);
        let drawn = rig.drawn().expect("emerged");
        assert!(drawn.distance(rig.sampled()) < 1.0e-6, "{name}: seeded");
        assert!(rig.launches.is_empty(), "{name}: read a launch point");
    }
}

// AC 17c (O60): a player's shot mapped inside the opening window draws its
// baseline pose from its mapping frame and never seeds.
#[test]
fn shot_mapped_inside_the_opening_window_never_seeds() {
    let mut rig = Rig {
        registry: EntityRegistry::new(),
        client: ClientReplication::new(),
        sequence: 0,
        shot_baseline: 0,
        shooter_baseline: 0,
        launches: Vec::new(),
        offset: true,
    };
    let shooter = rig.shooter_record(SHOOTER_AT, 0.0, 0);
    let first = rig.shot_record(shot_x(102, 102), SHOOTER);
    rig.apply(102, vec![shooter, first]);
    rig.client
        .cache_remote_entity_class(NetworkId(SHOOTER), "pawn:player");
    let second = rig.shot_record(shot_x(104, 102), SHOOTER);
    rig.apply(104, vec![second]);
    for render_tick in [101.0, 102.0, 103.0] {
        rig.frame(render_tick);
        assert!(rig.drawn().is_some(), "drawn from its mapping frame");
        assert!(rig.drawn().unwrap().distance(rig.sampled()) < 1.0e-6);
    }
    assert!(rig.launches.is_empty());
}

/// The shot's drawn path over frames 103..=109 after the seed, with `after`
/// applied to the shooter right after the seed frame.
fn drawn_path(after: fn(&mut Rig)) -> Vec<Vec3> {
    let mut rig = seeded_rig();
    after(&mut rig);
    let mut path = Vec::new();
    for tick in (106..=112).step_by(2) {
        rig.fly_to(tick);
    }
    for render_tick in 103..=109 {
        rig.frame(f64::from(render_tick));
        path.push(rig.drawn().unwrap());
    }
    path
}

// AC 17f (O61): after the seed, a shooter that turns, moves, teleports, is
// hidden or despawns leaves its shot's drawn path unchanged frame for frame.
#[test]
fn shooter_changes_after_the_seed_leave_the_drawn_path_unchanged() {
    let still = drawn_path(|_| {});
    assert!(
        still[0].distance(Vec3::X * 1.0) > 1.0e-3,
        "the path still carries the offset"
    );
    let changes: [RigCase; 4] = [
        ("turns and moves", |rig| {
            let moved = rig.shooter_record(SHOOTER_AT + Vec3::new(0.5, 0.0, 0.5), 1.0, 0);
            let shot = rig.shot_record(shot_x(105, 102), SHOOTER);
            rig.apply(105, vec![moved, shot]);
        }),
        ("teleports", |rig| {
            let moved = rig.shooter_record(SHOOTER_AT + Vec3::new(0.0, 0.0, 4.0), 0.0, 1);
            let shot = rig.shot_record(shot_x(105, 102), SHOOTER);
            rig.apply(105, vec![moved, shot]);
        }),
        ("hidden", |rig| {
            let shooter = rig.shooter();
            rig.registry.set_drawn(shooter, false).unwrap();
        }),
        ("despawns", |rig| {
            let shooter = rig.shooter();
            rig.client
                .apply_despawn_now(&mut rig.registry, NetworkId(SHOOTER));
            assert!(!rig.registry.exists(shooter));
        }),
    ];
    for (name, change) in changes {
        let path = drawn_path(change);
        for (frame, (changed, unchanged)) in path.iter().zip(&still).enumerate() {
            assert!(
                changed.distance(*unchanged) < 1.0e-5,
                "{name}: frame {frame} drew {changed:?}, unchanged {unchanged:?}"
            );
        }
    }
}

// AC 17g (O13, O16, O52): a tombstone landing while the body still flies
// leaves the offset blending; retirement at the drawn end zeroes it, and the
// sweep of the retired, tombstoned body leaves its slot to a spawn at zero.
#[test]
fn retirement_and_sweep_end_the_offset_a_flying_tombstone_does_not() {
    let mut rig = seeded_rig();
    let shot = rig.shot().unwrap();
    rig.apply(
        106,
        vec![EntityRecord::Despawn {
            network_id: SHOT,
            tombstone_id: 9,
            reason: 0,
        }],
    );
    rig.frame(102.5);
    assert!(rig.drawn().is_some(), "still flying");
    assert!(rig.offset_of(shot).length() > 1.0e-3, "still blending");
    rig.frame(104.0);
    assert!(rig.drawn().is_none(), "retired at its newest sample");
    assert_eq!(rig.offset_of(shot), Vec3::ZERO, "retirement zeroes it");
    rig.frame(104.5);
    assert!(!rig.registry.exists(shot), "the sweep despawned it");
    let reused = rig.registry.spawn(Transform::default());
    assert_eq!(
        rig.offset_of(reused),
        Vec3::ZERO,
        "a new spawn starts at zero"
    );
}

// AC 17g (O52): an identity clear that keeps the entity zeroes its offset
// before the next draw; despawn, level unload and demotion take the entity
// and its offset with them.
#[test]
fn identity_clear_despawn_unload_and_demotion_end_the_offset() {
    let mut rig = seeded_rig();
    let shot = rig.shot().unwrap();
    assert!(rig.offset_of(shot).length() > 1.0e-3);
    rig.client.clear_identity_state(NetworkId(SHOT));
    rig.client.flush_ended_emergence(&mut rig.registry);
    assert!(rig.registry.exists(shot));
    assert_eq!(rig.offset_of(shot), Vec3::ZERO, "identity clear");

    let mut rig = seeded_rig();
    let shot = rig.shot().unwrap();
    rig.client
        .apply_despawn_now(&mut rig.registry, NetworkId(SHOT));
    assert!(!rig.registry.exists(shot), "despawn");

    let mut rig = seeded_rig();
    let shot = rig.shot().unwrap();
    rig.client.despawn_all_mapped(&mut rig.registry);
    rig.client.reset_for_demotion();
    assert!(!rig.registry.exists(shot), "demotion");
    assert!(rig.client.projectile_presentations.is_empty());
    assert!(rig.client.ended_emergence.is_empty());

    let mut rig = seeded_rig();
    let shot = rig.shot().unwrap();
    let _ = rig.client.reset_for_level_unload();
    rig.registry.clear_for_level_unload();
    assert!(!rig.registry.exists(shot), "level unload");
    let reused = rig.registry.spawn(Transform::default());
    assert_eq!(rig.offset_of(reused), Vec3::ZERO);
}

// AC 17f (O51): under starvation after emergence the offset holds with the
// sampled flight; a render-tick snap advances it with the flight.
#[test]
fn starvation_holds_the_offset_and_a_snap_advances_it() {
    let mut rig = seeded_rig();
    rig.frame(103.0);
    let held = rig.drawn().unwrap() - rig.sampled();
    let held_sampled = rig.sampled();
    // No newer sample: the render tick passes the newest and the pose holds.
    for render_tick in [104.0, 105.0, 106.0] {
        rig.frame(render_tick);
        let offset = rig.drawn().unwrap() - rig.sampled();
        if rig.sampled().distance(held_sampled) < 1.0e-6 {
            assert!(
                offset.distance(held) < 1.0e-6,
                "holds while the flight holds"
            );
        } else {
            assert!(offset.length() <= held.length() + 1.0e-6, "never backward");
        }
    }
    for tick in (106..=120).step_by(2) {
        rig.fly_to(tick);
    }
    rig.frame(110.0);
    let snapped = rig.drawn().unwrap() - rig.sampled();
    assert!(
        snapped.length() < held.length(),
        "a snap advances it with the flight"
    );
}
