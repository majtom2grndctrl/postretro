// Rate and burst emission, the per-emitter cap and what a spawn carries.

use super::*;

#[test]
fn rate_ten_spawns_about_ten_particles_per_second() {
    let mut registry = EntityRegistry::new();
    let id = spawn_emitter(&mut registry, base_component(10.0));
    let mut bridge = Harness::new();

    // Tick 2 seconds in 60Hz steps. Expect ~20 particles total.
    let dt = 1.0 / 60.0;
    let steps = (2.0 / dt) as i32;
    for i in 0..steps {
        update_bridge(&mut bridge, &mut registry, dt, i as f32 * dt);
    }
    let total = count_particles_for(&bridge.pool, id);
    assert!(
        (18..=22).contains(&total),
        "expected ~20 particles for rate=10 over 2s, got {total}"
    );
}

#[test]
fn burst_some_twenty_spawns_twenty_and_resets_burst() {
    let mut registry = EntityRegistry::new();
    let mut comp = base_component(0.0);
    comp.burst = Some(20);
    let id = spawn_emitter(&mut registry, comp);
    let mut bridge = Harness::new();

    update_bridge(&mut bridge, &mut registry, 1.0 / 60.0, 0.0);
    let total = count_particles_for(&bridge.pool, id);
    assert_eq!(total, 20);
    let after = registry
        .get_component::<BillboardEmitterComponent>(id)
        .unwrap();
    assert_eq!(after.burst, None);
}

#[test]
fn rate_zero_no_burst_spawns_zero_particles() {
    let mut registry = EntityRegistry::new();
    let id = spawn_emitter(&mut registry, base_component(0.0));
    let mut bridge = Harness::new();

    for i in 0..120 {
        update_bridge(&mut bridge, &mut registry, 1.0 / 60.0, i as f32 / 60.0);
    }
    assert_eq!(count_particles_for(&bridge.pool, id), 0);
}

#[test]
fn accumulator_cleared_when_rate_drops_to_zero() {
    let mut registry = EntityRegistry::new();
    let id = spawn_emitter(&mut registry, base_component(10.0));
    let mut bridge = Harness::new();

    // First tick at rate=10, dt=0.07 → accumulator advances to 0.7,
    // sub-1.0 so no spawn. Confirm via internal state.
    update_bridge(&mut bridge, &mut registry, 0.07, 0.0);
    assert!(bridge.states[&id].accumulator > 0.5);
    assert_eq!(count_particles_for(&bridge.pool, id), 0);

    // Drop rate to 0 — accumulator must clear.
    let mut comp = base_component(0.0);
    registry.set_component(id, comp.clone()).unwrap();
    update_bridge(&mut bridge, &mut registry, 0.01, 0.07);
    assert_eq!(bridge.states[&id].accumulator, 0.0);

    // Restore rate. With dt=0.05 and rate=10, accumulator advances to 0.5
    // — must NOT carry over the previous 0.7 to spawn an immediate particle.
    comp.rate = 10.0;
    registry.set_component(id, comp).unwrap();
    update_bridge(&mut bridge, &mut registry, 0.05, 0.08);
    assert_eq!(
        count_particles_for(&bridge.pool, id),
        0,
        "no carry-over particle should spawn"
    );
}

#[test]
fn over_cap_burst_clamps_to_headroom_and_resets_burst() {
    let mut registry = EntityRegistry::new();
    let id = spawn_emitter(&mut registry, base_component(0.0));
    let mut bridge = Harness::new();

    // Pre-fill: spawn (MAX_SPRITES - 5) particles attached to `id` by
    // hand (bypass the bridge for setup).
    for _ in 0..(MAX_SPRITES - 5) {
        assert!(bridge.pool.spawn_emitter(
            id,
            &ParticleParameters {
                lifetime: 100.0,
                buoyancy: 0.0,
                drag: 0.0,
                size_curve: [1.0].into(),
                opacity_curve: [1.0].into(),
                collection: 0,
                tint: [1.0; 3]
            },
            Vec3::ZERO,
            Vec3::ZERO,
            0.0
        ));
    }
    // Fire burst of 20; only 5 should land.
    let mut comp = base_component(0.0);
    comp.burst = Some(20);
    registry.set_component(id, comp).unwrap();
    update_bridge(&mut bridge, &mut registry, 1.0 / 60.0, 0.0);

    let total = count_particles_for(&bridge.pool, id);
    assert_eq!(total, MAX_SPRITES);
    let after = registry
        .get_component::<BillboardEmitterComponent>(id)
        .unwrap();
    assert_eq!(after.burst, None);
}

#[test]
fn over_cap_rate_drops_further_spawns() {
    let mut registry = EntityRegistry::new();
    let id = spawn_emitter(&mut registry, base_component(0.0));
    let mut bridge = Harness::new();

    // Pre-fill MAX_SPRITES particles.
    for _ in 0..MAX_SPRITES {
        assert!(bridge.pool.spawn_emitter(
            id,
            &ParticleParameters {
                lifetime: 100.0,
                buoyancy: 0.0,
                drag: 0.0,
                size_curve: [1.0].into(),
                opacity_curve: [1.0].into(),
                collection: 0,
                tint: [1.0; 3]
            },
            Vec3::ZERO,
            Vec3::ZERO,
            0.0
        ));
    }
    // Fire continuous rate.
    let comp = base_component(60.0);
    registry.set_component(id, comp).unwrap();
    for i in 0..30 {
        update_bridge(&mut bridge, &mut registry, 1.0 / 60.0, i as f32 / 60.0);
    }
    assert_eq!(count_particles_for(&bridge.pool, id), MAX_SPRITES);
}

#[test]
fn spawn_directions_distribute_within_cone() {
    // 500 spawns with spread = π/4. Mean direction must align with
    // velocity to within a tolerance.
    let mut registry = EntityRegistry::new();
    let mut comp = base_component(0.0);
    comp.spread = std::f32::consts::FRAC_PI_4;
    comp.velocity = [0.0, 1.0, 0.0]; // up
    comp.burst = Some(500);
    let id = spawn_emitter(&mut registry, comp);
    let mut bridge = Harness::new();
    update_bridge(&mut bridge, &mut registry, 1.0 / 60.0, 0.0);

    let mut sum = Vec3::ZERO;
    for p in bridge.pool.iter().filter(|p| p.emitter == Some(id)) {
        sum += p.velocity;
    }
    let mean = sum / 500.0;
    let mean_dir = mean.normalize();
    // Ideal mean for a solid-angle-uniform cone of half-angle α is along
    // axis with length (1 + cos α) / 2. We just check direction alignment.
    let dot_with_axis = mean_dir.dot(Vec3::Y);
    assert!(
        dot_with_axis > 0.9,
        "mean direction should hug Y axis; dot={dot_with_axis}"
    );
}

#[test]
fn spawned_particles_latch_emitter_reference_and_spin_rate() {
    let mut registry = EntityRegistry::new();
    let mut comp = base_component(0.0);
    comp.burst = Some(3);
    comp.spin_rate = 1.25;
    let id = spawn_emitter(&mut registry, comp);
    let mut bridge = Harness::new();
    update_bridge(&mut bridge, &mut registry, 1.0 / 60.0, 0.0);

    let mut found = 0;
    bridge.pool.step(&registry, 0.1, |_| (0.0, Vec3::ZERO));
    for p in bridge.pool.iter() {
        assert_eq!(p.emitter, Some(id));
        assert!((p.rotation - 0.125).abs() < 1e-6);
        found += 1;
    }
    assert_eq!(found, 3);
}

#[test]
fn trail_particles_stamp_the_registered_collection_id_without_fallback() {
    use postretro_visibility::VisibleCells;
    let mut registry = EntityRegistry::new();
    let mut component = base_component(0.0);
    component.sprite = "smoke_puff/smoke_puff_00.png".into();
    component.lifetime = 0.45;
    component.burst = Some(1);
    let emitter = spawn_emitter(&mut registry, component.clone());
    let mut bridge = Harness::new();
    let expected = derive_collection_id(
        &component.sprite,
        Some(component.lifetime),
        None,
        0.0,
        None,
        None,
    );
    let expected_index = bridge.collector.register_sprite(&expected);
    update_bridge(&mut bridge, &mut registry, 1.0 / 60.0, 0.0);
    let particle = bridge.pool.iter().next().unwrap();
    assert_eq!(particle.collection, expected_index);
    assert_eq!(particle.emitter, Some(emitter));
    bridge
        .collector
        .collect(&registry, &bridge.pool, None, &VisibleCells::DrawAll);
    assert_eq!(
        bridge
            .collector
            .iter_collections()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        vec![expected.as_str()]
    );
}

/// End-to-end test: an FGD `billboard_emitter` map entity flows through
/// `apply_classname_dispatch` (classname-dispatch path), the bridge ticks
/// once, and at least one particle lands at the map entity's origin.
/// Covers the dispatch → spawn → bridge pipeline in one shot. Lives here
/// (not under `scripting::builtins`) because the `scripting_systems` mount
/// only exists in the binary crate root, so integration tests that touch
/// the bridge must live inside the systems tree.
#[test]
fn dispatch_then_bridge_tick_produces_particle_at_map_origin() {
    use std::collections::HashMap;

    use crate::scripting::builtins::{
        ClassnameDispatch, MapEntity, apply_classname_dispatch, register_builtins,
    };

    let mut dispatch = ClassnameDispatch::new();
    register_builtins(&mut dispatch);

    let mut kv = HashMap::new();
    // High rate guarantees at least one spawn within a 0.5 s tick window.
    kv.insert("rate".to_string(), "60".to_string());
    let entities = vec![MapEntity {
        map_ordinal: None,
        classname: "billboard_emitter".to_string(),
        origin: Vec3::new(10.0, 20.0, 30.0),
        angles: Vec3::ZERO,
        key_values: kv,
        tags: vec![],
    }];

    let mut registry = EntityRegistry::new();
    let handled = apply_classname_dispatch(&entities, &dispatch, &mut registry);
    assert!(
        handled.contains("billboard_emitter"),
        "billboard_emitter should dispatch successfully",
    );

    let mut bridge = Harness::new();
    update_bridge(&mut bridge, &mut registry, 0.5, 0.0);

    let found_at_origin = bridge
        .pool
        .iter()
        .any(|p| (p.position - Vec3::new(10.0, 20.0, 30.0)).length() < 1e-3);
    assert!(
        found_at_origin,
        "expected at least one particle spawned at the map entity origin",
    );
}
