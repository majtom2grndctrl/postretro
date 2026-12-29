// A policy's particle throw: where it goes, whichever step it is listed as, and
// the one copy it hands the peers.

use glam::Vec3;
use postretro_entities::components::health::{
    DamageContext, HealthComponent, HitFacing, Hitbox, apply_damage_with_context,
};
use postretro_entities::{Recipients, SystemReactionCommand, ThrowSite};
use postretro_foundation::{DamagePayload, NamedThrowRequest};
use postretro_test_log_capture::LogCapture;
use serde_json::json;

use super::tests::{evaluate_pending, event, target};
use super::*;

/// `impact.target.spawnParticles(robotHit)` as the SDK writes it.
fn throw_robot_hit() -> Value {
    json!({
        "primitive": "spawnParticles",
        "target": IMPACT_TARGET_TOKEN,
        "args": { "effect": { "kind": "particles", "name": "robotHit", "layers": [] } },
    })
}

fn despawn() -> Value {
    json!({ "primitive": "despawn", "target": IMPACT_TARGET_TOKEN, "args": {} })
}

/// A body whose hitbox centre stands a metre over its transform.
fn robot(ctx: &ScriptCtx) -> EntityId {
    let robot = target(ctx, &["robot"]);
    let mut registry = ctx.registry.borrow_mut();
    let mut health = registry
        .get_component::<HealthComponent>(robot)
        .unwrap()
        .clone();
    health.hitbox = Some(Hitbox {
        half_extents: Vec3::ONE,
        offset: Vec3::Y,
    });
    registry.set_component(robot, health).unwrap();
    let place = Transform {
        position: Vec3::X * 5.0,
        ..Transform::default()
    };
    registry.set_component(robot, place).unwrap();
    robot
}

fn hit(ctx: &ScriptCtx, target: EntityId, point: Option<Vec3>, facing: HitFacing) {
    let mut context = DamageContext::new("throws-test", DamageProducer::InTick);
    context.point = point;
    context.facing = facing;
    let payload = DamagePayload {
        amount: 1.0,
        ..Default::default()
    };
    apply_damage_with_context(&mut ctx.registry.borrow_mut(), target, &payload, context);
}

/// What one hit threw here, and what it queued for the other machines.
fn thrown(ctx: &ScriptCtx) -> (Vec<NamedThrowRequest>, Vec<ThrowSite>) {
    let here = ctx.registry.borrow_mut().take_named_throws();
    let sent = ctx.system_commands.take_ordered();
    let peers = sent
        .into_iter()
        .map(|(recipients, command)| {
            assert_eq!(recipients, Recipients::Peers);
            let SystemReactionCommand::SpawnParticles {
                audience: None,
                effect,
                at,
            } = command
            else {
                panic!("only a throw is sent, not {command:?}");
            };
            assert_eq!(effect, "robotHit");
            at
        })
        .collect();
    (here, peers)
}

#[test]
fn a_policy_that_throws_and_despawns_throws_at_the_hit_whichever_it_lists_first() {
    let point = Vec3::new(4.5, 1.2, 0.3);
    let facing = HitFacing {
        normal: Vec3::NEG_X,
        direction: Vec3::X,
    };
    for steps in [
        [throw_robot_hit(), despawn()],
        [despawn(), throw_robot_hit()],
    ] {
        let ctx = ScriptCtx::new();
        let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
        runtime.replace_global_events(vec![event("only", "robot", steps.to_vec())]);

        let shot = robot(&ctx);
        hit(&ctx, shot, Some(point), facing);
        evaluate_pending(&ctx, &mut runtime);
        let (here, peers) = thrown(&ctx);
        let [throw] = here.as_slice() else {
            panic!("one throw a hit, not {here:?}");
        };
        assert_eq!(&*throw.effect, "robotHit");
        assert_eq!(
            (throw.point, throw.normal, throw.direction),
            (point, facing.normal, facing.direction)
        );
        let expected = ThrowSite::Point {
            point,
            normal: facing.normal,
            direction: facing.direction,
        };
        assert_eq!(peers, [expected], "one copy for the peers");

        // Script damage says nothing of where it landed.
        let scripted = robot(&ctx);
        hit(&ctx, scripted, None, HitFacing::default());
        evaluate_pending(&ctx, &mut runtime);
        let (here, peers) = thrown(&ctx);
        let centre = Vec3::new(5.0, 1.0, 0.0);
        let expected = ThrowSite::Point {
            point: centre,
            normal: Vec3::ZERO,
            direction: Vec3::ZERO,
        };
        assert_eq!(here.len(), 1);
        assert_eq!(here[0].point, centre);
        assert_eq!(peers, [expected]);
    }
}

#[test]
fn a_policy_throw_that_names_no_effect_refuses_its_whole_policy() {
    for args in [
        json!({}),
        json!({ "effect": "robotHit" }),
        json!({ "effect": { "kind": "surface", "name": "robotHit" } }),
        json!({ "effect": { "kind": "particles", "name": "" } }),
    ] {
        let ctx = ScriptCtx::new();
        let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
        let capture = LogCapture::start();
        let mut effect = throw_robot_hit();
        effect["args"] = args;
        runtime.replace_global_events(vec![event("only", "robot", vec![effect, despawn()])]);
        assert!(runtime.policies.is_empty());
        capture.assert_logged_once(log::Level::Warn, "must be a `defineParticles` effect");
    }
}
