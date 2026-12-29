//! Effects a reaction or a policy names, on a host and two clients: who throws
//! each, where, and how often.
//! See: context/lib/networking.md §Presentation events vs. replicated state
use super::*;
use crate::frame_loop::event_moments::EventMoments;
use crate::frame_loop::named_drains::{NamedFrameEvents, drain_frame_named_events};
use postretro_entities::components::health::{
    DamageContext, DamageProducer, HealthComponent, HitFacing, apply_damage_with_context,
};
use postretro_entities::{
    AiCue, AiEmission, Emitter, FireOrigin, FireSubject, ImpactContact, SystemCommandFireContext,
    WeaponEmission,
};

/// One throw as the frame's particle step would draw it.
#[derive(Debug, Clone, PartialEq)]
struct Thrown {
    effect: String,
    point: Vec3,
    normal: Vec3,
    direction: Vec3,
}

impl Thrown {
    fn new(effect: &str, point: Vec3) -> Self {
        Self {
            effect: effect.into(),
            point,
            normal: Vec3::ZERO,
            direction: Vec3::ZERO,
        }
    }
}

/// Run what a machine was left to present through its own command drain, and
/// take the throws that makes.
fn thrown(app: &mut App, commands: &mut Vec<SystemReactionCommand>) -> Vec<Thrown> {
    let ctx = script_ctx(app);
    for command in commands.drain(..) {
        ctx.system_commands.push(command);
    }
    app.dispatch_system_commands();
    let throws = ctx.registry.borrow_mut().take_named_throws();
    throws
        .into_iter()
        .map(|throw| Thrown {
            effect: throw.effect.to_string(),
            point: throw.point,
            normal: throw.normal,
            direction: throw.direction,
        })
        .collect()
}

/// The host's throws, then each client's.
fn thrown_everywhere(h: &mut Harness) -> [Vec<Thrown>; 3] {
    h.route();
    h.advance(12);
    let host = thrown(&mut h.host, &mut h.host_commands);
    let [a, b] = h.peers.as_mut_slice() else {
        panic!("two clients");
    };
    [
        host,
        thrown(&mut a.app, &mut a.commands),
        thrown(&mut b.app, &mut b.commands),
    ]
}

fn three_machines() -> Harness {
    let mut h = Harness::new();
    h.connect_late();
    h.advance(40);
    h
}

fn no_events(moments: &EventMoments) -> NamedFrameEvents<'_> {
    NamedFrameEvents {
        movement: &[],
        ai: &[],
        observer: &[],
        weapon: &[],
        movers: &[],
        deaths: &[],
        moments,
    }
}

fn throw_args(effect: &str, audience: Option<&str>) -> Value {
    let mut args = json!({
        "effect": { "kind": "particles", "name": effect, "layers": [] },
        "at": "@emitter",
    });
    if let Some(audience) = audience {
        args["audience"] = json!(audience);
    }
    args
}

fn throw_reaction(event: &str, effect: &str, audience: Option<&str>) -> NamedReaction {
    let args = throw_args(effect, audience);
    primitive(event, "spawnParticles", None, args)
}

fn drain(app: &App, events: NamedFrameEvents<'_>) {
    let follow = drain_frame_named_events(
        events,
        &app.session.as_ref().unwrap().scripting,
        &script_ctx(app),
    );
    assert!(follow.is_empty());
}

#[test]
fn a_throw_at_an_enemys_event_shows_once_on_every_machine_though_the_enemy_is_gone() {
    let mut h = three_machines();
    h.install_reactions(vec![
        throw_reaction("ai.pounce", "robotHit", None),
        throw_reaction("ai.pounce", "sparks", Some("everyone")),
        // An enemy's event has no player, so nothing is named by these.
        throw_reaction("ai.pounce", "nobody", Some("@player")),
        throw_reaction("ai.pounce", "nobody", Some("@activators")),
    ]);
    let point = Vec3::new(3.0, 4.0, 5.0);
    let ctx = script_ctx(&h.host);
    let enemy = ctx.registry.borrow_mut().spawn(Transform {
        position: point,
        ..Default::default()
    });
    let graph: postretro_entities::BehaviorGraphDescriptor = serde_json::from_value(json!({
        "initial": "idle",
        "activities": { "idle": { "motion": "hold" } },
        "transitions": {},
        "moveSpeed": 0.0,
    }))
    .unwrap();
    let pounce = AiEmission {
        sounds: None,
        action: None,
        shot_id: None,
        address: Some("ai.pounce".into()),
        emitter: postretro_sim::emission::entity_emitter(&ctx.registry.borrow(), enemy),
        cue: AiCue::Entered {
            graph: std::sync::Arc::new(graph),
            path: vec![0],
        },
        weapon: None,
        damage_type: None,
    };
    ctx.registry.borrow_mut().despawn(enemy).unwrap();
    drain(
        &h.host,
        NamedFrameEvents {
            ai: &[pounce],
            ..no_events(&EventMoments::default())
        },
    );
    let expected = [Thrown::new("robotHit", point), Thrown::new("sparks", point)];
    for (machine, throws) in thrown_everywhere(&mut h).into_iter().enumerate() {
        assert_eq!(throws, expected, "machine {machine}");
    }
    for (machine, throws) in thrown_everywhere(&mut h).into_iter().enumerate() {
        assert!(throws.is_empty(), "machine {machine} never repeats one");
    }
}

/// The engine fires no event that has both a place and players, so this states
/// one: the first client set it off, with the host beside it.
#[test]
fn a_throw_shows_once_on_each_machine_its_audience_names_and_on_no_other() {
    let mut h = three_machines();
    let point = Vec3::new(3.0, 4.0, 5.0);
    let ctx = script_ctx(&h.host);
    let lever = ctx.registry.borrow_mut().spawn(Transform {
        position: point,
        ..Default::default()
    });
    for (audience, shows) in [
        (None, [true; 3]),
        (Some("everyone"), [true; 3]),
        (Some("@activators"), [false, true, false]),
        (Some("@trigger"), [true, true, false]),
    ] {
        let before = ctx
            .system_commands
            .replace_fire_context(SystemCommandFireContext {
                emitter: Some(postretro_sim::emission::entity_emitter(
                    &ctx.registry.borrow(),
                    lever,
                )),
                origin: FireOrigin::HostOnly(FireSubject::Trigger {
                    player: Some(Seat(1)),
                    trigger: lever,
                    occupants: vec![Seat(0), Seat(1)],
                }),
                ..Default::default()
            });
        let scripting = &h.host.session.as_ref().unwrap().scripting;
        let args = throw_args("robotHit", audience);
        let ran = scripting
            .system_registry
            .dispatch("spawnParticles", &args, &ctx.system_commands);
        assert!(ran.unwrap());
        ctx.system_commands.replace_fire_context(before);
        for (machine, throws) in thrown_everywhere(&mut h).into_iter().enumerate() {
            let expected = shows[machine].then(|| Thrown::new("robotHit", point));
            let expected: Vec<_> = expected.into_iter().collect();
            assert_eq!(throws, expected, "{audience:?} on machine {machine}");
        }
    }
}

/// Every machine runs a shot's own event, so each throws at the contacts it
/// has and none is sent.
#[test]
fn a_throw_at_a_shots_impact_shows_once_a_contact_on_every_machine() {
    let mut h = three_machines();
    let reactions = || vec![throw_reaction("impact", "robotHit", None)];
    h.install_reactions(reactions());
    for peer in &h.peers {
        script_ctx(&peer.app)
            .data_registry
            .borrow_mut()
            .populate_level(reactions(), vec![], &[]);
    }
    let origin = Vec3::ZERO;
    let points = [Vec3::new(0.0, 0.0, -8.0), Vec3::new(0.0, 6.0, -8.0)];
    let contacts = points.map(|point| ImpactContact {
        direction: point.normalize(),
        ..ImpactContact::new(point, Vec3::Z, None)
    });
    let shot = WeaponEmission {
        sounds: None,
        action: None,
        shot_id: None,
        address: "impact",
        emitter: Emitter::Contacts(contacts.to_vec()),
        weapon: None,
        damage_type: None,
        origin: Some(origin),
        shooter: None,
    };
    drain(
        &h.host,
        NamedFrameEvents {
            weapon: &[shot],
            ..no_events(&EventMoments::default())
        },
    );
    for peer in &h.peers {
        let contacts = points.map(|point| wire::WeaponCueContact {
            point: point.to_array(),
            normal: Vec3::Z.to_array(),
            target: None,
        });
        let cue = netcode::weapon_cues::materialize_observer_weapon_cue(
            wire::WeaponCue {
                shot_id: wire::WireShotId {
                    pawn: 1,
                    start_tick: 1,
                    lane: 0,
                    ordinal: 0,
                },
                kind: wire::WeaponCueKind::Impact,
                sound: None,
                additional_sound: None,
                alias: None,
                anchor: wire::WeaponCueAnchor::Contacts(contacts.to_vec()),
                tick: 0,
                projectile: None,
                damaged_pawns: Vec::new(),
                weapon: None,
                damage_type: None,
                origin: Some(origin.to_array()),
            },
            &peer.replication,
            &mut script_ctx(&peer.app).registry.borrow_mut(),
            &[],
        )
        .unwrap();
        drain(
            &peer.app,
            NamedFrameEvents {
                observer: &[cue],
                ..no_events(&EventMoments::default())
            },
        );
    }
    let expected = points.map(|point| Thrown {
        normal: Vec3::Z,
        direction: point.normalize(),
        ..Thrown::new("robotHit", point)
    });
    for (machine, throws) in thrown_everywhere(&mut h).into_iter().enumerate() {
        assert_eq!(throws, expected, "machine {machine}");
    }
}

#[test]
fn a_policys_throw_shows_once_on_every_machine_whichever_side_of_its_despawn() {
    let throw = json!({
        "primitive": "spawnParticles",
        "target": "@impact.target",
        "args": { "effect": { "kind": "particles", "name": "robotHit", "layers": [] } },
    });
    let despawn = json!({ "primitive": "despawn", "target": "@impact.target", "args": {} });
    let mut h = three_machines();
    let ctx = script_ctx(&h.host);
    let hit = Thrown {
        normal: Vec3::NEG_X,
        direction: Vec3::X,
        ..Thrown::new("robotHit", Vec3::new(4.5, 1.2, 0.3))
    };
    // Script damage says nothing of where it landed.
    let at_its_centre = Thrown::new("robotHit", Vec3::Y);
    let throw_first = vec![throw.clone(), despawn.clone()];
    let despawn_first = vec![despawn, throw];
    for (steps, point, expected) in [
        (&throw_first, Some(hit.point), &hit),
        (&despawn_first, Some(hit.point), &hit),
        (&throw_first, None, &at_its_centre),
        (&despawn_first, None, &at_its_centre),
    ] {
        let mut policy = postretro_sim::impact_policy::ImpactPolicyRuntime::new(ctx.clone());
        policy.replace_global_events(vec![postretro_foundation::ImpactEventDescriptor {
            id: "robot".into(),
            is_override: false,
            levels: vec![],
            filter_tag: Some("robot".into()),
            policy: steps.clone(),
        }]);
        let mut registry = ctx.registry.borrow_mut();
        let robot = registry.spawn(Transform::default());
        let health = postretro_entities::HealthDescriptor {
            max: 10.0,
            hitbox: Some(postretro_entities::HitboxDescriptor {
                half_extents: [0.5, 1.0, 0.5],
                offset: Some(Vec3::Y.to_array()),
            }),
            ..Default::default()
        };
        registry
            .set_component(robot, HealthComponent::from_descriptor(&health))
            .unwrap();
        registry.set_tags(robot, vec!["robot".into()]).unwrap();
        let mut context = DamageContext::new("rifle", DamageProducer::InTick);
        context.point = point;
        context.facing = HitFacing {
            normal: expected.normal,
            direction: expected.direction,
        };
        let payload = postretro_foundation::DamagePayload {
            amount: 1.0,
            ..Default::default()
        };
        apply_damage_with_context(&mut registry, robot, &payload, context);
        policy.evaluate_pending_in_registry(&mut registry);
        for removed in registry.take_end_of_frame_removals() {
            registry.despawn(removed).unwrap();
        }
        assert!(!registry.exists(robot));
        drop(registry);
        for (machine, throws) in thrown_everywhere(&mut h).into_iter().enumerate() {
            let expected = std::slice::from_ref(expected);
            assert_eq!(throws, expected, "{point:?} on machine {machine}");
        }
    }
}
