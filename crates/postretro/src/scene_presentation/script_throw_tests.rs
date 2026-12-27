// One effect thrown at one point by a shot, by the policy that shot runs and by
// a reaction to an event of the same tick, frame by frame through the host's
// own drains.
// See: context/lib/entity_model.md §8

use postretro_entities::components::health::{
    DamageContext, DamageProducer, HealthComponent, HitFacing, apply_damage_with_context,
};
use postretro_entities::{
    AiCue, AiEmission, Emitter, ImpactContact, NamedReaction, PrimitiveDescriptor,
    ReactionDescriptor, Transform,
};
use postretro_foundation::{DamagePayload, HealthDescriptor, ImpactEventDescriptor};
use postretro_sim::impact_policy::ImpactPolicyRuntime;
use postretro_sim::scripting_systems::system_reactions::register_system_reaction_primitives;
use serde_json::json;

use super::*;
use crate::frame_loop::event_moments::{EventCounts, EventMoments};
use crate::frame_loop::named_drains::{NamedFrameEvents, drain_frame_named_events};
use crate::startup::lifecycle::tests::{script_ctx, test_app};

const TICK_SECS: f32 = 1.0 / 60.0;
const TICKS: u32 = 12;
const HIT: Vec3 = Vec3::new(0.0, 1.5, 0.0);

/// [`chips`] whose lives differ too.
fn declare(data: &mut DataRegistry) {
    let mut chips = chips();
    chips.layers = Arc::new([ParticleLayer {
        lifetime_ms: DrawRange::new(2000.0, 4000.0),
        ..chips.layers[0].clone()
    }]);
    data.replace_particles(ParticleEffectRegistry::new(vec![chips]));
    data.replace_surfaces(SurfaceRegistry::new(vec![concrete()]));
}

fn effect() -> serde_json::Value {
    json!({ "kind": "particles", "name": "concrete_hit", "layers": [] })
}

fn pounce_at(point: Vec3) -> AiEmission {
    let graph: postretro_entities::BehaviorGraphDescriptor = serde_json::from_value(json!({
        "initial": "idle",
        "activities": { "idle": { "motion": "hold" } },
        "transitions": {},
        "moveSpeed": 0.0,
    }))
    .unwrap();
    AiEmission {
        sounds: None,
        action: None,
        shot_id: None,
        address: Some("ai.pounce".into()),
        emitter: Emitter::Contacts(vec![ImpactContact::new(point, Vec3::Z, None)]),
        cue: AiCue::Entered {
            graph: Arc::new(graph),
            path: vec![0],
        },
        weapon: None,
        damage_type: None,
    }
}

/// The velocity and lifetime of every piece [`TICKS`] ticks throw, presented
/// `ticks_per_frame` at a time.
fn thrown_at(ticks_per_frame: u32) -> Vec<[f32; 4]> {
    let mut app = test_app();
    let ctx = script_ctx(&app);
    // The shared test app has none of a session's reactions.
    let session = app.session.as_mut().unwrap();
    register_system_reaction_primitives(&mut session.scripting.system_registry);
    declare(&mut ctx.data_registry.borrow_mut());
    let reaction = PrimitiveDescriptor {
        primitive: "spawnParticles".into(),
        target: None,
        kind: None,
        tag: None,
        on_complete: None,
        args: json!({ "effect": effect(), "at": "@emitter" }),
    };
    ctx.data_registry.borrow_mut().populate_level(
        vec![NamedReaction {
            name: "ai.pounce".into(),
            unnamed: false,
            descriptor: ReactionDescriptor::Primitive(reaction),
        }],
        vec![],
        &[],
    );
    let mut policy = ImpactPolicyRuntime::new(ctx.clone());
    policy.replace_global_events(vec![ImpactEventDescriptor {
        id: "robot".into(),
        is_override: false,
        levels: vec![],
        filter_tag: Some("robot".into()),
        policy: vec![json!({
            "primitive": "spawnParticles",
            "target": "@impact.target",
            "args": { "effect": effect() },
        })],
    }]);
    let robot = {
        let mut registry = ctx.registry.borrow_mut();
        let robot = registry.spawn(Transform::default());
        let health = HealthDescriptor {
            max: 1000.0,
            ..Default::default()
        };
        registry
            .set_component(robot, HealthComponent::from_descriptor(&health))
            .unwrap();
        registry.set_tags(robot, vec!["robot".into()]).unwrap();
        robot
    };

    let collision = corner("concrete");
    let mut state = PresentationState::new();
    state.particle_render.register_sprite(CHIP);
    state.surfaces = InstalledSurfaces::of_textures(
        &["concrete".to_owned(), "floor_plain".to_owned()],
        &ctx.data_registry.borrow(),
    );
    let frame_dt = TICK_SECS * ticks_per_frame as f32;
    let mut pieces = Vec::new();
    for _ in 0..TICKS / ticks_per_frame {
        let mut moments = EventMoments::default();
        let mut events = Vec::new();
        for tick in 0..ticks_per_frame {
            let mut registry = ctx.registry.borrow_mut();
            registry.advance_host_tick();
            registry.set_hit_age_secs(-TICK_SECS * tick as f32);
            crate::weapon::spawn_impact_effect_at(
                &mut registry,
                &ImpactContact::new(HIT, Vec3::Z, None),
                &crate::weapon::BurstSource::default(),
            );
            let mut context = DamageContext::new("rifle", DamageProducer::InTick);
            context.point = Some(HIT);
            context.facing = HitFacing {
                normal: Vec3::Z,
                direction: Vec3::ZERO,
            };
            let payload = DamagePayload {
                amount: 1.0,
                ..Default::default()
            };
            apply_damage_with_context(&mut registry, robot, &payload, context);
            policy.evaluate_pending_in_registry(&mut registry);
            events.push(pounce_at(HIT));
            let raised = EventCounts {
                ai: events.len(),
                ..Default::default()
            };
            moments.end_tick(&registry, raised);
        }
        ctx.registry.borrow_mut().set_hit_age_secs(-frame_dt);
        let follow = drain_frame_named_events(
            NamedFrameEvents {
                movement: &[],
                ai: &events,
                observer: &[],
                weapon: &[],
                movers: &[],
                deaths: &[],
                moments: &moments,
            },
            &app.session.as_ref().unwrap().scripting,
            &ctx,
        );
        assert!(follow.is_empty());
        app.dispatch_system_commands();

        let world = PresentationWorld {
            script_ctx: &ctx,
            level: None,
            collision: &collision,
            movers: &[],
            mesh_clip_tables: &MeshClipTables::new(),
            hit_zone_store: &HitZoneStore::new(),
            environment_volumes: &Default::default(),
            environment_fluids: &Default::default(),
            net_endpoint: None,
        };
        let step = FrameStep {
            span: StepSpan::Whole,
            frame_dt,
            alpha: 1.0,
            presentation_tick: 0.0,
            mover_poses: &DoorPoses::default(),
            collision_budget: CollisionBudget::UNLIMITED,
        };
        emit_particles(
            &mut state,
            world,
            step,
            &PresentationCpu::new(TimingGate::OFF),
        );
        pieces.extend(state.particle_pool.iter().map(|piece| {
            let [x, y, z] = piece.velocity.to_array();
            [x, y, z, piece.lifetime]
        }));
        state.particle_pool.clear();
    }
    pieces.sort_by(|a, b| a.partial_cmp(b).unwrap());
    pieces
}

#[test]
fn a_shot_a_policy_and_a_reaction_throw_the_same_bursts_at_any_frame_rate() {
    let every_tick = thrown_at(1);
    assert_eq!(every_tick, thrown_at(1), "a run repeats");
    assert_eq!(every_tick, thrown_at(3), "at a third of the frames");

    assert_eq!(every_tick.len(), BURST * 3 * TICKS as usize);
    let mut distinct = every_tick;
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        BURST * 3 * TICKS as usize,
        "no burst is another's double, though all share one point"
    );
}
