// Replicated and installed spin state: seeding, ages and the script clock.

use super::*;

// Regression: the host advanced a new tween by the write-frame delta ahead of its captured start.
#[test]
fn replicated_changed_spin_tween_matches_host_samples_and_completion() {
    for replace_running in [false, true] {
        let mut host_registry = EntityRegistry::new();
        let mut component = base_component(0.0);
        if replace_running {
            component.spin_animation = Some(SpinAnimation {
                duration: 5.0,
                rate_curve: vec![0.0, 2.0],
            });
        }
        let host_id = spawn_emitter(&mut host_registry, component.clone());
        let mut host = Harness::new();
        update_bridge(&mut host, &mut host_registry, 0.5, 10.0);

        component.spin_animation = Some(SpinAnimation {
            duration: 1.0,
            rate_curve: vec![0.0, 1.0],
        });
        host_registry
            .set_component(host_id, component.clone())
            .unwrap();
        let mut client_registry = EntityRegistry::new();
        let client_id = spawn_emitter(&mut client_registry, component.clone());
        let mut client = Harness::new();
        // The write frame advances 10 -> 10.5, so capture publishes start 10.5.
        // Applying at that shared instant seeds age zero, even on a different local clock.
        assert!(client.seed_replicated_state(&client_registry, client_id, Some(0.0)));

        for (host_time, client_time, expected_rate, complete) in [
            (10.5, 110.5, 0.0, false),
            (11.0, 111.0, 0.5, false),
            (11.5, 111.5, 1.0, true),
        ] {
            if host_time == 11.0 {
                // Scalar changes and identical tween rewrites keep elapsed time.
                let mut host_component = host_registry
                    .get_component::<BillboardEmitterComponent>(host_id)
                    .unwrap()
                    .clone();
                host_component.rate = 0.25;
                host_component.spin_animation = component.spin_animation.clone();
                host_registry
                    .set_component(host_id, host_component)
                    .unwrap();
            }
            update_bridge(&mut host, &mut host_registry, 0.5, host_time);
            update_bridge(&mut client, &mut client_registry, 0.5, client_time);
            let host_component = host_registry
                .get_component::<BillboardEmitterComponent>(host_id)
                .unwrap();
            let client_component = client_registry
                .get_component::<BillboardEmitterComponent>(client_id)
                .unwrap();
            assert!((host_component.spin_rate - expected_rate).abs() < 1e-5);
            assert!((client_component.spin_rate - expected_rate).abs() < 1e-5);
            assert_eq!(host_component.spin_animation.is_none(), complete);
            assert_eq!(client_component.spin_animation.is_none(), complete);
            if !complete {
                assert!((host.states[&host_id].spin_elapsed - (host_time - 10.5)).abs() < 1e-5);
                assert!(
                    (client.states[&client_id].spin_elapsed - host.states[&host_id].spin_elapsed)
                        .abs()
                        < 1e-5
                );
            }
        }
    }
}

// Regression: installation starts at zero, not at the first running frame's sample time.
#[test]
fn installed_spin_uses_first_delta_without_emitting_during_install() {
    let mut registry = EntityRegistry::new();
    let mut component = base_component(0.0);
    component.burst = Some(2);
    component.spin_animation = Some(SpinAnimation {
        duration: 1.0,
        rate_curve: vec![0.0, 1.0],
    });
    let id = spawn_emitter(&mut registry, component.clone());
    let mut bridge = Harness::new();
    bridge.start_installed_animations(&registry);
    assert_eq!(
        registry
            .get_component::<BillboardEmitterComponent>(id)
            .unwrap(),
        &component
    );
    assert_eq!(bridge.pool.len(), 0);
    update_bridge(&mut bridge, &mut registry, 0.5, 0.5);
    let half = registry
        .get_component::<BillboardEmitterComponent>(id)
        .unwrap();
    assert!((half.spin_rate - 0.5).abs() < 1e-5);
    assert!(half.spin_animation.is_some());
    assert!(half.burst.is_none());
    assert_eq!(bridge.pool.len(), 2);
    update_bridge(&mut bridge, &mut registry, 0.5, 1.0);
    let completed = registry
        .get_component::<BillboardEmitterComponent>(id)
        .unwrap();
    assert!((completed.spin_rate - 1.0).abs() < 1e-5);
    assert!(completed.spin_animation.is_none());
}

#[test]
fn replicated_spin_seed_samples_same_frame_age_then_advances_locally() {
    let mut registry = EntityRegistry::new();
    let mut component = base_component(0.0);
    component.spin_animation = Some(SpinAnimation {
        duration: 5.0,
        rate_curve: vec![0.0, 1.0],
    });
    let id = spawn_emitter(&mut registry, component);
    let mut bridge = Harness::new();
    assert!(bridge.seed_replicated_state(&registry, id, Some(2.0)));
    update_bridge(&mut bridge, &mut registry, 0.5, 10.0);
    assert!(
        (registry
            .get_component::<BillboardEmitterComponent>(id)
            .unwrap()
            .spin_rate
            - 0.4)
            .abs()
            < 1e-5
    );
    assert_eq!(bridge.states[&id].spin_elapsed, 2.0);
    let mut component = registry
        .get_component::<BillboardEmitterComponent>(id)
        .unwrap()
        .clone();
    component.rate = 0.0;
    registry.set_component(id, component).unwrap();
    assert!(bridge.seed_replicated_state(&registry, id, None));
    update_bridge(&mut bridge, &mut registry, 0.5, 10.5);
    assert_eq!(bridge.states[&id].spin_elapsed, 2.5);
    assert!(
        (registry
            .get_component::<BillboardEmitterComponent>(id)
            .unwrap()
            .spin_rate
            - 0.5)
            .abs()
            < 1e-5
    );
    assert!(bridge.seed_replicated_state(&registry, id, Some(6.0)));
    update_bridge(&mut bridge, &mut registry, 0.5, 11.0);
    let component = registry
        .get_component::<BillboardEmitterComponent>(id)
        .unwrap();
    assert!(component.spin_animation.is_none());
    assert_eq!(component.spin_rate, 1.0);
    bridge.clear();
    assert!(bridge.states.is_empty());
}

// Regression: raw particle time advanced a tween while its replicated script clock held.
#[test]
fn frozen_spin_clock_preserves_seed_and_particles_advance_until_resume() {
    let mut registry = EntityRegistry::new();
    let mut component = base_component(2.0);
    component.spin_animation = Some(SpinAnimation {
        duration: 5.0,
        rate_curve: vec![0.0, 10.0],
    });
    let id = spawn_emitter(&mut registry, component);
    let mut bridge = Harness::new();
    let mut live_counts = HashMap::new();
    assert!(bridge.seed_replicated_state(&registry, id, Some(1.0)));
    for _ in 0..6 {
        bridge.update(&mut registry, 0.5, 0.0, 11.0, &live_counts);
        crate::scripting_systems::particle_sim::tick(&mut bridge.pool, &registry, 0.5, |_| {
            (0.0, Vec3::ZERO)
        });
        live_counts.insert(id, bridge.pool.live_count(id));
        let emitter = registry
            .get_component::<BillboardEmitterComponent>(id)
            .unwrap();
        assert!((emitter.spin_rate - 2.0).abs() < 1e-5);
        assert!(emitter.spin_animation.is_some());
        assert!((bridge.states[&id].spin_elapsed - 1.0).abs() < 1e-5);
    }
    assert_eq!(
        live_counts[&id], 6,
        "emission still consumes raw frame time"
    );
    let oldest_age = bridge.pool.iter().map(|p| p.age).fold(0.0_f32, f32::max);
    assert!(
        (oldest_age - 3.0).abs() < 1e-5,
        "particle simulation also keeps running"
    );
    bridge.update(&mut registry, 0.5, 0.5, 11.5, &live_counts);
    assert!(
        (registry
            .get_component::<BillboardEmitterComponent>(id)
            .unwrap()
            .spin_rate
            - 3.0)
            .abs()
            < 1e-5
    );

    // A write while frozen samples age zero, then consumes the first resumed step.
    let mut replacement = registry
        .get_component::<BillboardEmitterComponent>(id)
        .unwrap()
        .clone();
    replacement.spin_animation = Some(SpinAnimation {
        duration: 1.0,
        rate_curve: vec![0.0, 4.0],
    });
    registry.set_component(id, replacement).unwrap();
    for (time, spin_delta, expected, complete) in [
        (11.5, 0.0, 0.0, false),
        (12.0, 0.5, 2.0, false),
        (12.5, 0.5, 4.0, true),
    ] {
        bridge.update(&mut registry, 0.5, spin_delta, time, &live_counts);
        let emitter = registry
            .get_component::<BillboardEmitterComponent>(id)
            .unwrap();
        assert!((emitter.spin_rate - expected).abs() < 1e-5);
        assert_eq!(emitter.spin_animation.is_none(), complete);
    }
}

#[test]
fn replicated_spin_seed_replaced_locally_starts_at_current_sample() {
    let mut registry = EntityRegistry::new();
    let mut component = base_component(0.0);
    component.spin_animation = Some(SpinAnimation {
        duration: 5.0,
        rate_curve: vec![0.0, 1.0],
    });
    let id = spawn_emitter(&mut registry, component.clone());
    let mut bridge = Harness::new();
    assert!(bridge.seed_replicated_state(&registry, id, Some(2.0)));
    component.spin_animation.as_mut().unwrap().duration = 10.0;
    registry.set_component(id, component).unwrap();
    update_bridge(&mut bridge, &mut registry, 0.5, 10.0);
    assert!(bridge.states[&id].spin_elapsed.abs() < 1e-5);
    update_bridge(&mut bridge, &mut registry, 0.5, 10.5);
    assert!((bridge.states[&id].spin_elapsed - 0.5).abs() < 1e-5);
    assert!(
        (registry
            .get_component::<BillboardEmitterComponent>(id)
            .unwrap()
            .spin_rate
            - 0.05)
            .abs()
            < 1e-5
    );
    assert!(!bridge.seed_replicated_state(&registry, id, Some(f64::NAN)));
    registry.despawn(id).unwrap();
    assert!(!bridge.seed_replicated_state(&registry, id, Some(0.0)));
}
#[test]
fn replicated_none_spin_seed_advances_a_new_tween_and_clear_drops_seed() {
    let mut registry = EntityRegistry::new();
    let mut component = base_component(0.0);
    component.spin_animation = Some(SpinAnimation {
        duration: 5.0,
        rate_curve: vec![0.0, 1.0],
    });
    let id = spawn_emitter(&mut registry, component);
    let mut bridge = Harness::new();
    assert!(bridge.seed_replicated_state(&registry, id, None));
    update_bridge(&mut bridge, &mut registry, 0.5, 10.0);
    assert_eq!(bridge.states[&id].spin_elapsed, 0.5);
    assert!(bridge.seed_replicated_state(&registry, id, Some(2.0)));
    bridge.clear();
    update_bridge(&mut bridge, &mut registry, 0.5, 10.5);
    assert!(bridge.states[&id].spin_elapsed.abs() < 1e-5);
    assert!(!bridge.states[&id].skip_next_spin_advance);
}
#[test]
fn replicated_clear_drops_spin_age_and_skip_before_unseeded_replacement() {
    let mut registry = EntityRegistry::new();
    let mut component = base_component(0.0);
    component.spin_animation = Some(SpinAnimation {
        duration: 5.0,
        rate_curve: vec![0.0, 1.0],
    });
    let id = spawn_emitter(&mut registry, component.clone());
    let mut bridge = Harness::new();
    assert!(bridge.seed_replicated_state(&registry, id, Some(2.0)));
    let mut cleared = component.clone();
    cleared.spin_animation = None;
    registry.set_component(id, cleared).unwrap();
    assert!(bridge.seed_replicated_state(&registry, id, None));
    assert_eq!(bridge.states[&id].spin_elapsed, 0.0);
    assert!(!bridge.states[&id].skip_next_spin_advance);
    registry.set_component(id, component).unwrap();
    assert!(bridge.seed_replicated_state(&registry, id, None));
    update_bridge(&mut bridge, &mut registry, 0.5, 10.0);
    assert_eq!(bridge.states[&id].spin_elapsed, 0.5);
}
