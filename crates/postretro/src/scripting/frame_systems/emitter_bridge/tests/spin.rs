// Spin animation tweens on a locally driven emitter.

use super::*;

#[test]
fn spin_animation_two_second_tween_zero_to_two_pi_reads_pi_at_one_second() {
    let mut registry = EntityRegistry::new();
    let mut comp = base_component(0.0);
    comp.spin_animation = Some(SpinAnimation {
        duration: 2.0,
        rate_curve: vec![0.0, std::f32::consts::TAU],
    });
    let id = spawn_emitter(&mut registry, comp);
    let mut bridge = Harness::new();

    // Step 1 second of simulated time in fine increments so the
    // accumulator-then-anim phase order matches production.
    let dt = 1.0 / 60.0;
    let mut t = 0.0;
    for _ in 0..=60 {
        update_bridge(&mut bridge, &mut registry, dt, t);
        t += dt;
    }
    let after = registry
        .get_component::<BillboardEmitterComponent>(id)
        .unwrap();
    // At t = 1.0 (mid-tween), linear interp on [0, 2π] gives π.
    let expected = std::f32::consts::PI;
    assert!(
        (after.spin_rate - expected).abs() < 0.05,
        "expected spin_rate ≈ π at t=1.0s; got {}",
        after.spin_rate
    );
    // Tween still active mid-flight.
    assert!(after.spin_animation.is_some());
}

#[test]
fn spin_animation_completes_and_clears_at_end_of_duration() {
    let mut registry = EntityRegistry::new();
    let mut comp = base_component(0.0);
    comp.spin_animation = Some(SpinAnimation {
        duration: 1.0,
        rate_curve: vec![0.0, 1.0, 2.5],
    });
    let id = spawn_emitter(&mut registry, comp);
    let mut bridge = Harness::new();

    // Step well past the tween duration.
    let dt = 1.0 / 60.0;
    let mut t = 0.0;
    for _ in 0..120 {
        update_bridge(&mut bridge, &mut registry, dt, t);
        t += dt;
    }
    let after = registry
        .get_component::<BillboardEmitterComponent>(id)
        .unwrap();
    assert!(after.spin_animation.is_none(), "tween should clear");
    assert!(
        (after.spin_rate - 2.5).abs() < 1e-5,
        "spin_rate should settle to last keyframe; got {}",
        after.spin_rate
    );
}
