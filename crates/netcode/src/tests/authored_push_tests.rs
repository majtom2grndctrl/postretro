// An authored knockback direction on a declared hit turns with the yaw the host
// judged the shot by, and never with the point the client declared.
// See: context/lib/networking.md §Combat authority

use super::splash_march_tests::Rig;
use super::*;
use crate::command_queue::kept_facings::KeptFacing;
use postretro_combat_model::MeleeShot;
use postretro_entities::components::agent::AgentComponent;

const RIGHT: &str = r#"{ "speed": 6.0, "direction": { "right": 1.0 } }"#;
/// A quarter turn left of -Z, so -X is ahead and -Z is to the right.
const QUARTER_TURN: f32 = std::f32::consts::FRAC_PI_2;

fn to_the_right() -> KnockbackDescriptor {
    serde_json::from_str(RIGHT).expect("the push parses")
}

fn assert_push(actual: Vec3, expected: Vec3) {
    assert!(
        actual.distance(expected) < 1.0e-4,
        "{actual} against {expected}"
    );
}

fn pushed(fixture: &HitIngestFixture) -> Vec3 {
    fixture
        .registry
        .get_component::<PlayerMovementComponent>(fixture.target)
        .unwrap()
        .knockback_velocity
}

/// The fixture with a target that takes knockback, its shot edited.
fn fixture_with(edit: impl FnOnce(&mut AuthorizedShot)) -> HitIngestFixture {
    let mut fixture = HitIngestFixture::new(CollisionWorld::new());
    fixture
        .registry
        .set_component(fixture.target, movement_component_with_eye_height(0.5))
        .unwrap();
    let mut shot = fixture.open_shots.get(fixture.shot_id).unwrap().shot;
    shot.fire_origin = attacker_eye(&fixture.registry, fixture.pawn).unwrap();
    shot.knockback = Some(to_the_right());
    edit(&mut shot);
    fixture.open_shots.record(shot, 7);
    fixture
}

#[test]
fn a_declared_gun_hits_authored_push_follows_the_yaw_it_fired_along() {
    let mut fixture = fixture_with(|shot| shot.facing_yaw = QUARTER_TURN);
    let record = fixture.record(Vec3::new(4.0, 0.5, 0.0), None);
    let declaration = fixture.declaration(vec![record]);
    assert!(fixture.ingest(7, &declaration));
    assert_push(pushed(&fixture), Vec3::NEG_Z * 6.0);
}

#[test]
fn a_declared_direct_hit_beside_splash_pushes_along_the_yaw_it_fired_along() {
    let mut rig = Rig::with(CollisionWorld::new(), 0.0, |shot| {
        shot.knockback = Some(to_the_right());
        shot.facing_yaw = QUARTER_TURN;
    });
    let enemy = rig.target(Vec3::new(6.0, 0.0, 0.2));
    rig.f
        .registry
        .set_component(enemy, AgentComponent::new(0.3, 1.8, 0.3, 4.0))
        .unwrap();
    let record = rig.enemy_record(enemy, Vec3::new(5.9, 0.0, 0.15));
    rig.declare(vec![record]);
    rig.run();
    let agent = rig
        .f
        .registry
        .get_component::<AgentComponent>(enemy)
        .unwrap();
    assert_push(agent.knockback_velocity, Vec3::NEG_Z * 6.0);
}

/// What a swing declared at `point` on a tick the client faced `yaw` pushes
/// the target by.
fn declared_strike_push(knockback: KnockbackDescriptor, yaw: f32, point: Vec3) -> Vec3 {
    let mut fixture = fixture_with(|shot| {
        shot.knockback = Some(knockback);
        // The swing began facing elsewhere.
        shot.facing_yaw = 1.0;
        shot.melee = Some(MeleeShot {
            arc_degrees: 360.0,
            base_tick: 0,
            window: (0, 4),
            judged: None,
            struck: Vec::new(),
            answered: false,
            closed_tick: None,
        });
    });
    let declaration = fixture.declaration(vec![fixture.record(point, None)]);
    let mut declared = PendingHitDeclarations::new();
    declared.push(7, declaration);
    let mut pending = declared.declarations.pop_front().unwrap();
    pending.facing = Some(KeptFacing {
        yaw,
        teleport_yaw_stamp: 0.0,
    });
    let result = melee_hits::ingest(
        &mut HostHitIngestContext {
            registry: &mut fixture.registry,
            friendly_fire: LiveFriendlyFire::with_empty_overlay(&fixture.factions),
            collision_world: &fixture.collision_world,
            allocator: &fixture.allocator,
            owners: &fixture.owners,
            open_shots: &mut fixture.open_shots,
        },
        &pending,
        |_| {},
    )
    .expect("the swing is open");
    assert!(result.hit_accepted, "a contact at {point} lands");
    pushed(&fixture)
}

#[test]
fn a_declared_strikes_push_reads_the_judged_yaw_and_never_the_declared_point() {
    let away = KnockbackDescriptor {
        speed: 6.0,
        upward_bias: 0.0,
        direction: None,
    };
    for point in [Vec3::new(3.5, 0.5, 0.0), Vec3::new(2.0, 0.0, 3.0)] {
        assert_push(
            declared_strike_push(to_the_right(), 0.0, point),
            Vec3::X * 6.0,
        );
        assert_push(
            declared_strike_push(to_the_right(), QUARTER_TURN, point),
            Vec3::NEG_Z * 6.0,
        );
        // The target stands four metres along +X from the pawn.
        assert_push(
            declared_strike_push(away, QUARTER_TURN, point),
            Vec3::X * 6.0,
        );
    }
}
