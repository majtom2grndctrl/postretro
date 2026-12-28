// What an entity's emitter throws: how many, when, from where and which way.

use super::*;
use postretro_foundation::ParticleDirection;
use postretro_sim::particle_pool::{MAX_ADDITIVE_PARTICLES, MAX_EMITTER_PARTICLES};
use postretro_test_log_capture::LogCapture;

const FRAME: f32 = 1.0 / 60.0;

#[test]
fn a_rate_scale_multiplies_the_rate_and_never_a_burst() {
    for (scale, rated) in [(1.0, 20..=21), (2.0, 40..=41), (0.0, 0..=0)] {
        let late = ParticleLayer {
            delay_ms: DrawRange::fixed(1000.0),
            ..burst(5)
        };
        let mut harness = Harness::new(vec![rate(10.0), burst(3), late]);
        let id = harness.spawn();
        harness.scale(id, scale);
        for _ in 0..120 {
            harness.frame(FRAME);
        }
        let thrown = harness.pool.len() - 8;
        assert!(rated.contains(&thrown), "scale {scale}: {thrown} at a rate");
    }
}

// A hidden emitter's time stands still: it throws nothing, owes nothing for the
// time it was hidden, and keeps a burst it has not thrown.
#[test]
fn a_hidden_emitter_holds_its_burst_and_owes_nothing_when_shown() {
    let mut harness = Harness::new(vec![rate(10.0), burst(3)]);
    let id = harness.spawn();
    harness.registry.set_drawn(id, false).unwrap();
    for _ in 0..5 {
        harness.frame(0.5);
    }
    assert_eq!((harness.pool.len(), harness.bridge.tracked_count()), (0, 0));

    harness.registry.set_drawn(id, true).unwrap();
    harness.frame(0.06);
    assert_eq!(harness.pool.len(), 4, "the burst and the rate's first");

    harness.registry.set_drawn(id, false).unwrap();
    harness.frame(0.5);
    harness.place(id, Vec3::new(3.0, 0.0, 0.0));
    harness.frame(0.5);
    assert_eq!(harness.bridge.tracked_count(), 1, "it keeps its place");
    assert_eq!(harness.pool.len(), 4);

    // Shown again elsewhere, it throws from there and not on the way there.
    harness.registry.set_drawn(id, true).unwrap();
    harness.frame(0.06);
    let mut starts: Vec<f32> = harness.pool.iter().map(|p| p.position.x).collect();
    starts.sort_by(f32::total_cmp);
    assert_eq!(starts, [0.0, 0.0, 0.0, 0.0, 3.0]);
}

#[test]
fn an_emitter_throws_from_the_unblended_pose_plus_the_emergence_offset() {
    let mut harness = Harness::new(vec![burst(3)]);
    let id = harness.spawn();
    harness.registry.snapshot_transforms();
    harness.place(id, Vec3::new(4.0, 0.0, 0.0));
    harness
        .registry
        .set_emergence_offset(
            id,
            Some(Vec3::new(7.0, 7.0, 7.0)),
            Vec3::new(-3.0, 1.0, 0.0),
        )
        .unwrap();
    harness.emit(0.1);
    assert_eq!(harness.pool.len(), 3);
    for particle in harness.pool.iter() {
        assert_close(particle.position, Vec3::new(1.0, 1.0, 0.0));
    }
}

#[test]
fn a_turned_emitter_throws_by_its_top_and_its_own_axes() {
    let ways = [
        (ParticleDirection::Normal, Vec3::NEG_X),
        (ParticleDirection::Up, Vec3::Y),
        (ParticleDirection::Along([2.0, 0.0, 0.0]), Vec3::Y),
    ];
    for (direction, way) in ways {
        let mut harness = Harness::new(vec![ParticleLayer {
            direction,
            speed: DrawRange::fixed(3.0),
            ..burst(1)
        }]);
        harness.spawn_at(Transform {
            rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            ..Transform::default()
        });
        harness.emit(FRAME);
        assert_close(harness.velocities()[0], way * 3.0);
    }
}

// Its own speed reaches a particle by the share the layer names, and a jump is
// no speed.
#[test]
fn a_moving_emitter_passes_on_its_speed_and_a_jump_passes_on_none() {
    for (step, speed) in [(0.5, 5.0), (50.0, 0.0)] {
        let mut harness = Harness::new(vec![ParticleLayer {
            delay_ms: DrawRange::fixed(100.0),
            inherit_velocity: 1.0,
            ..burst(1)
        }]);
        let id = harness.spawn();
        harness.emit(0.05);
        harness.place(id, Vec3::new(step, 0.0, 0.0));
        harness.registry.snapshot_transforms();
        harness.emit(0.1);
        assert_close(harness.velocities()[0], Vec3::X * speed);
    }
}

#[test]
fn a_reload_changes_what_is_thrown_next_and_throws_no_spent_burst_again() {
    let mut harness = Harness::new(vec![rate(10.0), burst(3)]);
    harness.spawn();
    harness.frame(0.06);
    let old = harness.pool.len();
    let dust = harness.collector.register_sprite("dust");
    let edited = |layer: ParticleLayer| ParticleLayer {
        sprite: "dust".to_owned(),
        size: Some(DrawRange::fixed(2.0)),
        ..layer
    };
    harness.reload(vec![edited(rate(10.0)), edited(burst(3))]);
    harness.frame(0.1);

    let (new, kept): (Vec<_>, Vec<_>) = harness.pool.iter().partition(|p| p.collection == dust);
    assert_eq!((kept.len(), new.len()), (old, 1), "the rate's next alone");
    assert!(kept.iter().all(|particle| particle.size.is_none()));
    assert_eq!(new[0].size, Some(2.0));

    // Dropped by one reload and put back by the next, it goes on as it was.
    harness.effects = ParticleEffectRegistry::default();
    harness.frame(0.5);
    assert_eq!(harness.pool.len(), old + 1);
    harness.reload(vec![rate(0.0), burst(3)]);
    harness.frame(0.5);
    assert_eq!(harness.pool.len(), old + 1);
}

#[test]
fn an_effect_this_machine_lacks_warns_once_and_throws_nothing_until_a_reload_brings_it() {
    let capture = LogCapture::start();
    let mut harness = Harness::new(vec![]);
    harness.effects = ParticleEffectRegistry::default();
    harness.spawn();
    for _ in 0..10 {
        harness.frame(FRAME);
    }
    assert!(harness.pool.is_empty());
    capture.assert_logged_once(log::Level::Warn, "no effect named `puff`");

    harness.reload(vec![burst(3)]);
    harness.frame(FRAME);
    assert_eq!(harness.pool.len(), 3);
}

#[test]
fn each_emitter_is_capped_and_all_share_the_live_budget() {
    let mut harness = Harness::new(vec![burst(MAX_EMITTER_PARTICLES as u32 - 5), rate(6000.0)]);
    harness.spawn();
    for _ in 0..3 {
        harness.frame(FRAME);
        assert_eq!(harness.pool.len(), MAX_EMITTER_PARTICLES);
    }
    for _ in 0..MAX_ADDITIVE_PARTICLES / MAX_EMITTER_PARTICLES {
        harness.spawn();
    }
    harness.frame(FRAME);
    assert_eq!(harness.pool.len(), MAX_ADDITIVE_PARTICLES);
}

#[test]
fn a_rate_the_budget_turned_away_leaves_no_backlog_once_there_is_room() {
    let mut harness = Harness::new(vec![rate(10.0)]);
    harness.spawn();
    let filler = ParticleEffect {
        name: "filler".to_owned(),
        layers: [ParticleLayer {
            burst: [MAX_ADDITIVE_PARTICLES as u32; 2],
            ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(200.0))
        }]
        .into(),
    };
    harness.pool.throw(
        &postretro_sim::particle_pool::EffectThrow {
            effect: &filler,
            point: Vec3::ZERO,
            normal: Vec3::Y,
            struck: false,
            shot: None,
            velocity: Vec3::ZERO,
            tick: 0,
            order: 0,
            age: 0.0,
        },
        |_| Some(0),
    );
    for _ in 0..3 {
        harness.emit(0.25);
        assert_eq!(harness.pool.len(), MAX_ADDITIVE_PARTICLES);
    }
    harness.pool.step(0.3, |_| (0.0, Vec3::ZERO));
    assert!(harness.pool.is_empty());
    // The next falls due 0.8 s in, and 0.75 have gone.
    harness.emit(0.025);
    assert_eq!(harness.pool.len(), 0);
    harness.emit(0.03);
    assert_eq!(harness.pool.len(), 1);
}

#[test]
fn a_layers_sprite_finds_its_collection_however_it_is_spelled() {
    let mut harness = Harness::new(vec![ParticleLayer {
        sprite: "Trails/Smoke_Puff".to_owned(),
        ..burst(1)
    }]);
    let collection = harness.collector.register_sprite("trails/smoke_puff");
    harness.spawn();
    harness.emit(FRAME);
    let thrown = harness.pool.iter().next().expect("the burst");
    assert_eq!(thrown.collection, collection);
}

/// From a map's `billboard_emitter` to its particles. It lives here because
/// only the binary's crate holds the bridge.
#[test]
fn a_map_emitter_throws_its_effect_where_the_map_puts_it() {
    use crate::scripting::builtins::{
        ClassnameDispatch, MapEntity, apply_classname_dispatch, register_builtins,
    };

    let mut dispatch = ClassnameDispatch::new();
    register_builtins(&mut dispatch);
    let origin = Vec3::new(10.0, 20.0, 30.0);
    let keys = [("particles", PUFF), ("rate_scale", "2")];
    let entity = MapEntity {
        map_ordinal: None,
        classname: "billboard_emitter".to_owned(),
        origin,
        angles: Vec3::ZERO,
        key_values: keys
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into(),
        tags: vec![],
    };
    let mut harness = Harness::new(vec![rate(10.0)]);
    let handled = apply_classname_dispatch(&[entity], &dispatch, &mut harness.registry);
    assert!(handled.contains("billboard_emitter"));

    harness.emit(0.26);
    assert_eq!(harness.pool.len(), 6, "20 a second");
    for particle in harness.pool.iter() {
        assert_close(particle.position, origin);
    }
}
