use glam::Vec3;
use postretro_entities::{
    Audience, EMITTER_AT_TOKEN, Emitter, EntityId, EventMoment, ImpactContact, Recipients,
    SystemCommandFireContext, ThrowSite,
};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::*;

fn registry() -> SystemReactionRegistry {
    let mut registry = SystemReactionRegistry::new();
    register_system_reaction_primitives(&mut registry);
    registry
}

/// `spawnParticles(robotHit, { at: on.emitter })` as the SDK writes it.
fn at_emitter() -> Value {
    json!({
        "effect": { "kind": "particles", "name": "robotHit", "layers": [] },
        "at": EMITTER_AT_TOKEN,
    })
}

fn fired_at(source: &str, emitter: Option<Emitter>) -> SystemCommandFireContext {
    SystemCommandFireContext {
        source: source.to_string(),
        emitter,
        ..Default::default()
    }
}

#[test]
fn a_throw_takes_its_events_emitter_and_moment() {
    let registry = registry();
    let queue = SystemCommandQueue::new();
    let moment = EventMoment {
        tick: 12,
        age_secs: -0.01,
    };
    let entity = Emitter::Entity {
        id: EntityId::from_raw(4),
        origin: Vec3::new(1.0, 2.0, 3.0),
    };
    let contacts = Emitter::Contacts(vec![ImpactContact::new(Vec3::ONE, Vec3::Y, None)]);
    for emitter in [entity, contacts] {
        queue.replace_fire_context(fired_at("named:activate", Some(emitter.clone())));
        queue.replace_event_moment(Some(moment));
        assert!(
            registry
                .dispatch("spawnParticles", &at_emitter(), &queue)
                .unwrap()
        );
        assert_eq!(
            queue.take_ordered(),
            [(
                Recipients::Local,
                SystemReactionCommand::SpawnParticles {
                    audience: None,
                    effect: "robotHit".to_string(),
                    at: ThrowSite::Event {
                        emitter,
                        moment: Some(moment),
                    },
                }
            )]
        );
    }
}

/// A shot's own event runs on every machine, so an audience that names a player
/// is skipped with the warning `playSound` gives.
#[test]
fn a_shots_own_event_refuses_a_targeted_audience_as_play_sound_does() {
    let registry = registry();
    let queue = SystemCommandQueue::new();
    let capture = LogCapture::start();
    let contacts = Emitter::Contacts(vec![ImpactContact::new(Vec3::ONE, Vec3::Y, None)]);
    queue.replace_fire_context(fired_at("named:rifle.impact", Some(contacts)));
    for (primitive, mut args) in [
        ("spawnParticles", at_emitter()),
        (
            "playSound",
            json!({ "sound": "thud", "at": EMITTER_AT_TOKEN }),
        ),
    ] {
        args["audience"] = json!(Audience::Player);
        for _ in 0..2 {
            assert!(registry.dispatch(primitive, &args, &queue).unwrap());
        }
        assert!(queue.take_ordered().is_empty());
        capture.assert_logged_once(
            log::Level::Warn,
            &format!("source 'named:rifle.impact' does not publish audience for {primitive}"),
        );
    }
}

#[test]
fn a_source_with_no_emitter_throws_nothing_and_warns_once() {
    let registry = registry();
    let queue = SystemCommandQueue::new();
    let capture = LogCapture::start();
    queue.replace_fire_context(fired_at("named:levelLoad", None));
    for _ in 0..3 {
        registry
            .dispatch("spawnParticles", &at_emitter(), &queue)
            .expect("a skipped throw is not an error");
    }
    assert!(queue.take_ordered().is_empty());
    capture.assert_logged_once(
        log::Level::Warn,
        "spawnParticles `robotHit` reads `on.emitter`, but source `named:levelLoad` publishes no emitter",
    );
}

#[test]
fn a_throw_with_no_place_or_no_effect_is_refused() {
    let registry = registry();
    let queue = SystemCommandQueue::new();
    let handle = at_emitter()["effect"].clone();
    let emitter = Emitter::Entity {
        id: EntityId::from_raw(4),
        origin: Vec3::ZERO,
    };
    queue.replace_fire_context(fired_at("named:activate", Some(emitter)));
    for (args, reason) in [
        (json!({ "effect": handle }), "missing field `at`"),
        (
            json!({ "effect": handle, "at": "@activators" }),
            "`at` must be `on.emitter`",
        ),
        (
            json!({ "effect": "robotHit", "at": EMITTER_AT_TOKEN }),
            "`defineParticles` effect",
        ),
        (
            json!({ "effect": { "kind": "status", "name": "burning" }, "at": EMITTER_AT_TOKEN }),
            "`defineParticles` effect",
        ),
    ] {
        let error = registry
            .dispatch("spawnParticles", &args, &queue)
            .unwrap_err()
            .to_string();
        assert!(error.contains(reason), "{error}");
    }
    assert!(queue.take_ordered().is_empty());
}
