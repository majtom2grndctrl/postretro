// Combat slots around a target behind see-through surfaces, static or a door's,
// through the AI tick and steering: a firing spot needs its sight line and its
// shot line.
// See: context/lib/entity_model.md §7c

use super::*;
use crate::collision::moving::{CombinedCollisionWorld, MoverCollider};
use crate::collision::shot_queries::line_of_sight_combined;
use crate::collision::test_movers::{BoxBrush, DoorPoses, boxed_mover};
use crate::collision::test_surfaces::{
    SeeThroughRules, SurfaceRule, SurfacedLevel, TextureSurface, fence, glass,
};
use crate::collision::{MovingBody, StopRule};
use crate::decide::DECIDE_INTERVAL_TICKS;
use glam::Quat;

const RIFLE: &str = "enemy.rifle";
/// The graph's standoff: the ring combat slots sit on.
const STANDOFF: f32 = 4.0;
const PANE_HEIGHT: f32 = 4.0;

fn target_pos() -> Vec3 {
    Vec3::new(20.0, chaser_rest_y(), 20.0)
}

fn floor() -> SurfacedLevel {
    SurfacedLevel::default().with_box(
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(40.0, 0.0, 40.0),
        TextureSurface::Opaque,
    )
}

/// Four walls a metre round the target, across every line to it: each one's
/// least and greatest corner.
fn booth_walls() -> [(Vec3, Vec3); 4] {
    let wall = |min: [f32; 2], max: [f32; 2]| {
        (
            Vec3::new(min[0], 0.0, min[1]),
            Vec3::new(max[0], PANE_HEIGHT, max[1]),
        )
    };
    [
        wall([18.95, 18.95], [19.0, 21.05]),
        wall([21.0, 18.95], [21.05, 21.05]),
        wall([18.95, 18.95], [21.05, 19.0]),
        wall([18.95, 21.0], [21.05, 21.05]),
    ]
}

/// The booth of `surface`, built into the level.
fn booth(surface: TextureSurface) -> CollisionWorld {
    booth_walls()
        .into_iter()
        .fold(floor(), |level, (min, max)| {
            level.with_box(min, max, surface)
        })
        .build()
}

const BOOTH_DOOR: u32 = 5;

/// The booth of `surface` as one door, shut where it is built and lifted clear
/// of every line when open.
fn booth_door(surface: TextureSurface) -> [MoverCollider; 1] {
    let brushes = booth_walls().map(|(min, max)| BoxBrush {
        min,
        max,
        sides: [surface; 6],
    });
    [boxed_mover(BOOTH_DOOR, &brushes)]
}

fn booth_door_at(open: bool) -> DoorPoses {
    let lift = if open { 20.0 } else { 0.0 };
    DoorPoses::default().place(BOOTH_DOOR, Vec3::Y * lift, Quat::IDENTITY)
}

/// A metre-wide pane of `surface` west of the target, across the line from the
/// spot due west of it and no other.
fn window(surface: TextureSurface) -> CollisionWorld {
    floor()
        .with_box(
            Vec3::new(19.0, 0.0, 19.5),
            Vec3::new(19.05, PANE_HEIGHT, 20.5),
            surface,
        )
        .build()
}

fn chase_and_shoot_graph() -> BehaviorGraphDescriptor {
    test_behavior_graph!({
            initial: "chase".to_string(),
            activities: BTreeMap::from([(
                "chase".to_string(),
                authored_state(
                    "walk",
                    MotionVerb::ChaseTarget,
                    Some(ActionVerb::attack("attack")),
                ),
            )]),
            transitions: BTreeMap::new(),
            candidate_filter: None,
            retaliation: None,
            patrol: None,
            attacks: BTreeMap::from([(
                "attack".to_string(),
                AttackParams {
                    strike: None,
                    sound: None,
                    weapon: Some(RIFLE.to_string()),
                    cooldown_ms: None,
                    engagement_radius: None,
                    standoff_distance: None,
                    queue_range: None,
                    draws: None,
                    mode: None,
    },
            )]),
            engagement_radius: Some(STANDOFF),
            move_speed: TEST_MOVE_SPEED,
        })
}

/// A rifle enemy at the standoff due west of its target, deciding at the
/// production cadence.
struct Stalk {
    reg: EntityRegistry,
    runtime: AiRuntime,
    nav: NavGraph,
    descriptors: [EntityTypeDescriptor; 1],
    pawn: EntityId,
    enemy: EntityId,
}

impl Stalk {
    fn new() -> Self {
        let mut reg = EntityRegistry::new();
        let pawn = spawn_player(&mut reg, target_pos());
        let enemy = spawn_enemy(
            &mut reg,
            target_pos() - Vec3::X * STANDOFF,
            authored_brain(&chase_and_shoot_graph(), "chase"),
            50.0,
        );
        Self {
            reg,
            runtime: AiRuntime::noticing_on_sight(),
            nav: OpenFloor::new().nav_graph(),
            descriptors: [projectile_weapon_descriptor(RIFLE, 20.0, 5.0, 0.0)],
            pawn,
            enemy,
        }
    }

    /// One AI and steering tick against `world`; the shots it launched.
    fn tick(&mut self, world: &CollisionWorld) -> usize {
        self.tick_past(world, &[], &DoorPoses::default())
    }

    /// [`Self::tick`] with `movers` standing at `poses`.
    fn tick_past(
        &mut self,
        world: &CollisionWorld,
        movers: &[MoverCollider],
        poses: &DoorPoses,
    ) -> usize {
        let result = run_ai_tick_with_navigation_and_impact(
            &mut self.reg,
            &mut self.runtime,
            STEER_DT,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav {
                    gate: crate::nav::NavGate::OPEN,
                    movers,
                    poses,
                },
                nav_graph: Some(&self.nav),
                collision_world: Some(world),
                descriptors: &self.descriptors,
                descriptor_generation: 0,
                factions: &FactionRegistry::default(),
                faction_sentiment: &RefCell::new(FactionSentimentState::default()),
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        );
        agent_steering::tick(
            &mut self.reg,
            world,
            Some(&self.nav),
            postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
            STEER_DT,
        );
        result.projectile_spawns.len()
    }

    fn slot(&self) -> Option<Vec3> {
        enemy_combat_slot(&self.reg, self.enemy)
    }

    fn held(&self) -> u32 {
        self.reg
            .get_component::<BrainComponent>(self.enemy)
            .unwrap()
            .activity_held_count(0)
            .unwrap()
    }

    fn position(&self, entity: EntityId) -> Vec3 {
        self.reg
            .get_component::<Transform>(entity)
            .unwrap()
            .position
    }

    /// Whether shots pass from an eye standing at `spot` to the target's aim.
    fn shot_line_clear(&self, world: &CollisionWorld, spot: Vec3) -> bool {
        let eye_height = postretro_sim::body_line::EYE_FACTOR * self.nav.agent_params().height;
        let aim = self.position(self.pawn) + Vec3::Y * player_eye_height(&self.reg, self.pawn);
        line_of_sight_combined(
            spot + Vec3::Y * eye_height,
            aim,
            &CombinedCollisionWorld::static_only(world, MovingBody::Nobody),
            StopRule::Shots,
        )
    }
}

fn player_eye_height(reg: &EntityRegistry, pawn: EntityId) -> f32 {
    reg.get_component::<PlayerMovementComponent>(pawn)
        .unwrap()
        .capsule
        .eye_height
}

#[test]
fn an_npc_with_glass_on_every_line_takes_a_spot_and_fires_once_the_player_leaves_it() {
    let glazed = booth(glass());
    let mut stalk = Stalk::new();
    for tick in 0..60 {
        assert_eq!(stalk.tick(&glazed), 0, "tick {tick}: no shot");
        assert_eq!(stalk.slot(), None, "tick {tick}: no spot");
    }
    assert_eq!(
        enemy_acquired_target(&stalk.reg, stalk.enemy),
        Some(stalk.pawn),
        "fixture: it sees the player"
    );
    assert_eq!(stalk.held(), 1);

    // Out of the booth to its south-west, clear of the lines through it.
    let outside = Vec3::new(17.0, chaser_rest_y(), 27.0);
    let pawn = stalk.pawn;
    set_enemy_position(&mut stalk.reg, pawn, outside);
    let mut shots = 0;
    let spot = (0..DECIDE_INTERVAL_TICKS)
        .find_map(|_| {
            shots += stalk.tick(&glazed);
            stalk.slot()
        })
        .expect("a spot by the next decide");
    assert!(stalk.shot_line_clear(&glazed, spot), "{spot}");
    for _ in 0..300 {
        shots += stalk.tick(&glazed);
    }
    assert_eq!(shots, 1, "it fires its one shot of the activity");

    // The same booth of fence: a spot and a shot at once.
    let fenced = booth(fence());
    let mut stalk = Stalk::new();
    assert_eq!(stalk.tick(&fenced), 1, "a fence holds no shot");
    assert!(stalk.slot().is_some(), "nor any spot");
    assert_eq!(stalk.held(), 0);
}

/// The level itself holds nothing see-through: the door alone tells sight from
/// shots.
#[test]
fn an_npc_with_a_shut_glass_door_on_every_line_takes_a_spot_and_fires_once_it_opens() {
    let level = floor().build();
    let (shut, open) = (booth_door_at(false), booth_door_at(true));

    let glazed = booth_door(glass());
    let mut stalk = Stalk::new();
    for tick in 0..60 {
        let shots = stalk.tick_past(&level, &glazed, &shut);
        assert_eq!(shots, 0, "tick {tick}: no shot");
        assert_eq!(stalk.slot(), None, "tick {tick}: no spot");
    }
    assert_eq!(
        enemy_acquired_target(&stalk.reg, stalk.enemy),
        Some(stalk.pawn),
        "it sees the player through the door"
    );
    assert_eq!(stalk.held(), 1);

    let mut shots = 0;
    (0..DECIDE_INTERVAL_TICKS)
        .find_map(|_| {
            shots += stalk.tick_past(&level, &glazed, &open);
            stalk.slot()
        })
        .expect("a spot by the next decide");
    for _ in 0..60 {
        shots += stalk.tick_past(&level, &glazed, &open);
    }
    assert_eq!(shots, 1, "it fires its one shot of the activity");
    assert_eq!(stalk.held(), 1, "the opening adds no hold");

    // The same door of fence, shut: a spot and a shot at once.
    let fenced = booth_door(fence());
    let mut stalk = Stalk::new();
    let shots = stalk.tick_past(&level, &fenced, &shut);
    assert_eq!(shots, 1, "a fence holds no shot");
    assert!(stalk.slot().is_some(), "nor any spot");
    assert_eq!(stalk.held(), 0);
}

#[test]
fn an_npc_behind_a_pane_moves_to_a_spot_with_a_clear_shot_and_fires() {
    let start = target_pos() - Vec3::X * STANDOFF;

    // Past a fence it keeps the spot it stands on and fires from there.
    let mut stalk = Stalk::new();
    assert_eq!(stalk.tick(&window(fence())), 1);
    let spot = stalk.slot().expect("the west spot");
    assert!(distance_xz(spot, start) < 0.5, "{spot}");

    let glazed = window(glass());
    let mut stalk = Stalk::new();
    let mut fired_from = None;
    for tick in 0..600 {
        let from = stalk.position(stalk.enemy);
        let shots = stalk.tick(&glazed);
        if let Some(spot) = stalk.slot() {
            assert!(
                stalk.shot_line_clear(&glazed, spot),
                "tick {tick}: no spot behind the glass: {spot}"
            );
        }
        if tick == 0 {
            assert!(stalk.slot().is_some(), "a clear spot is on offer");
            assert_eq!((shots, stalk.held()), (0, 1), "held where it stands");
        }
        if shots > 0 {
            fired_from = Some(from);
            break;
        }
    }
    let from = fired_from.expect("it fires once clear of the glass");
    assert!(stalk.shot_line_clear(&glazed, from), "{from}");
    assert!(distance_xz(from, start) > 0.5, "it moved to fire: {from}");
}

#[test]
fn an_npc_behind_a_fence_that_blocks_sight_neither_sees_nor_takes_a_spot() {
    let blind = booth(TextureSurface::Cutout(SeeThroughRules {
        sight: SurfaceRule::Stop,
        ..SeeThroughRules::CUTOUT_DEFAULT
    }));
    let mut stalk = Stalk::new();
    for tick in 0..60 {
        assert_eq!(stalk.tick(&blind), 0, "tick {tick}: no shot");
        assert_eq!(stalk.slot(), None, "tick {tick}: no spot");
        assert_eq!(enemy_acquired_target(&stalk.reg, stalk.enemy), None);
    }
    assert_eq!(stalk.held(), 0);

    // The key removed: it sees, takes a spot and fires.
    let plain = booth(fence());
    let shots: usize = (0..60).map(|_| stalk.tick(&plain)).sum();
    assert_eq!(shots, 1);
    assert_eq!(
        enemy_acquired_target(&stalk.reg, stalk.enemy),
        Some(stalk.pawn)
    );
    assert!(stalk.slot().is_some());
}
