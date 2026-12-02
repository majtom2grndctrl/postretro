// The emergence blend's pure math and its registry writes.
// See: context/plans/in-progress/coop--remote-presentation-timeline/research.md
// §Emergence offset (O46, O47, O49, O51, O54, O62, O63)

use glam::Vec3;
use postretro_entities::{EntityRegistry, Transform};

use super::*;

const SPEED: f32 = 30.0;

fn at(position: Vec3) -> Transform {
    Transform {
        position,
        ..Transform::default()
    }
}

/// A launch point behind and beside `s0` on a +X flight.
fn behind(s0: Vec3) -> Vec3 {
    s0 + Vec3::new(-1.0, 0.6, 0.8)
}

fn drawn(blend: &mut EmergenceBlend, s: Vec3, contact: Option<f32>) -> Vec3 {
    s + blend.advance(s, contact).unwrap_or(Vec3::ZERO)
}

// AC 17c (O49, O54): the plan seeds nothing for a non-finite, too-short or
// too-long offset, a launch point level with or ahead of the shot, or a flight
// with no direction or speed.
#[test]
fn plan_refuses_implausible_or_leading_launch_points() {
    let s0 = Vec3::new(2.0, 1.0, 0.0);
    assert!(EmergenceBlend::plan(behind(s0), s0, Vec3::X, SPEED).is_some());
    let refused = [
        (Vec3::splat(f32::NAN), Vec3::X, SPEED),
        (s0 + Vec3::new(-0.005, 0.0, 0.0), Vec3::X, SPEED),
        (
            s0 + Vec3::new(-MAX_EMERGENCE_OFFSET - 0.01, 0.0, 0.0),
            Vec3::X,
            SPEED,
        ),
        (s0 + Vec3::new(0.0, 0.5, 0.5), Vec3::X, SPEED),
        (s0 + Vec3::new(0.3, 0.5, 0.5), Vec3::X, SPEED),
        (behind(s0), Vec3::ZERO, SPEED),
        (behind(s0), Vec3::X, 0.0),
        (behind(s0), Vec3::X, f32::INFINITY),
    ];
    for (launch, direction, speed) in refused {
        assert!(
            EmergenceBlend::plan(launch, s0, direction, speed).is_none(),
            "{launch:?} along {direction:?} at {speed}"
        );
    }
    // The bound itself still seeds.
    let at_bound = s0 + Vec3::new(-MAX_EMERGENCE_OFFSET, 0.0, 0.0);
    assert!(EmergenceBlend::plan(at_bound, s0, Vec3::X, SPEED).is_some());
}

/// Fly `blend` from `s0` along +X in `step` increments until it converges,
/// returning each frame's drawn pose and sampled pose.
fn fly(blend: &mut EmergenceBlend, s0: Vec3, step: f32, frames: usize) -> Vec<(Vec3, Vec3)> {
    (0..frames)
        .map(|frame| {
            let s = s0 + Vec3::X * step * frame as f32;
            (drawn(blend, s, None), s)
        })
        .collect()
}

// AC 17a (O46): the emergence frame draws at the launch point; every frame the
// sampled flight advances the drawn pose moves forward, by at most twice the
// sampled step; the offset is zero by max(120 ms of flight, 1.1 x |o|).
#[test]
fn blend_starts_at_launch_moves_forward_bounded_and_converges_by_the_pinned_travel() {
    let s0 = Vec3::new(2.0, 1.0, 0.0);
    // Speed-bound (30 m/s x 120 ms = 3.6 m > 1.1 x |o|) and offset-bound
    // (1.1 x 5.5 m > 3.6 m) convergence.
    for (launch, expected_length) in [
        (behind(s0), SPEED * CONVERGENCE_SECONDS),
        (
            s0 + Vec3::new(-5.0, 1.5, 1.5),
            1.1 * Vec3::new(-5.0, 1.5, 1.5).length(),
        ),
    ] {
        let mut blend = EmergenceBlend::plan(launch, s0, Vec3::X, SPEED).unwrap();
        let step = SPEED / 60.0;
        let frames = fly(&mut blend.clone(), s0, step, 40);
        assert!(
            frames[0].0.distance(launch) < 1.0e-5,
            "emerges at the launch point"
        );
        for pair in frames.windows(2) {
            let ((from, sampled_from), (to, sampled_to)) = (pair[0], pair[1]);
            let sampled_step = sampled_to.distance(sampled_from);
            assert!((to - from).x > 0.0, "moves forward along the flight");
            assert!(
                to.distance(from) <= 2.0 * sampled_step + 1.0e-5,
                "step {} within twice the sampled step {sampled_step}",
                to.distance(from)
            );
        }
        // Zero exactly once the flight has travelled the pinned length.
        let short = s0 + Vec3::X * (expected_length - 0.01);
        assert!(blend.clone().advance(short, None).is_some());
        let reached = s0 + Vec3::X * expected_length;
        assert_eq!(
            blend.advance(reached, None),
            None,
            "converged by {expected_length} m"
        );
    }
}

// AC 17f (O51): travel is the furthest the sampled flight reached, so a held
// or stepped-back flight holds the offset and a snap advances it with the
// flight.
#[test]
fn blend_holds_while_the_flight_holds_and_snaps_with_it() {
    let s0 = Vec3::ZERO;
    let mut blend = EmergenceBlend::plan(behind(s0), s0, Vec3::X, SPEED).unwrap();
    let first = blend.advance(Vec3::X * 0.5, None).unwrap();
    assert_eq!(blend.advance(Vec3::X * 0.5, None), Some(first), "held");
    assert_eq!(
        blend.advance(Vec3::X * 0.2, None),
        Some(first),
        "no step backward"
    );
    let snapped = blend.advance(Vec3::X * 2.0, None).unwrap();
    let mut fresh = EmergenceBlend::plan(behind(s0), s0, Vec3::X, SPEED).unwrap();
    assert_eq!(
        fresh.advance(Vec3::X * 2.0, None),
        Some(snapped),
        "a snap advances it"
    );
}

// AC 17a (O47, O62): a contact known inside the blend collapses the offset
// with the remaining travel to its plane, zero on reaching the plane; the
// collapse never slows convergence; a contact known before the seed collapses
// from the full weight at zero travel.
#[test]
fn contact_collapses_the_offset_with_remaining_travel_to_its_plane() {
    let s0 = Vec3::ZERO;
    let launch = behind(s0);
    let o_length = (launch - s0).length();
    let length = SPEED * CONVERGENCE_SECONDS;

    // Known at p_k = 0.4 with the plane at p_c = 1.5, short of L = 3.6.
    let mut blend = EmergenceBlend::plan(launch, s0, Vec3::X, SPEED).unwrap();
    let mut uncollapsed = blend;
    blend.advance(Vec3::X * 0.4, None);
    let plane = blend.plane_travel(Vec3::X * 1.5, Vec3::X);
    assert!((plane - 1.5).abs() < 1.0e-6);
    let known = blend.advance(Vec3::X * 0.4, Some(plane)).unwrap();
    let known_length = known.length();
    uncollapsed.advance(Vec3::X * 0.4, None);
    let mut previous = Vec3::X * 0.4 + known;
    for travel in [0.5, 0.8, 1.1, 1.4, 1.49] {
        let s = Vec3::X * travel;
        let offset = blend.advance(s, Some(plane)).unwrap();
        let bound = known_length * (1.5 - travel) / (1.5 - 0.4);
        assert!(
            offset.length() <= bound + 1.0e-5,
            "within the collapse bound"
        );
        let o46 = uncollapsed.advance(s, None).unwrap().length();
        assert!(
            offset.length() < o46,
            "below the O46 weight past the known pose"
        );
        let drawn = s + offset;
        assert!(
            drawn.x < 1.5 && drawn.x <= s.x,
            "never past the plane or the sampled pose"
        );
        assert!(drawn.x > previous.x, "moves forward");
        previous = drawn;
    }
    assert_eq!(
        blend.advance(Vec3::X * 1.5, Some(plane)),
        None,
        "zero at the plane"
    );

    // A far plane never slows convergence past O46's travel.
    let mut far = EmergenceBlend::plan(launch, s0, Vec3::X, SPEED).unwrap();
    far.advance(Vec3::X * 0.2, Some(50.0));
    assert!(far.advance(Vec3::X * (length - 0.01), Some(50.0)).is_some());
    assert_eq!(far.advance(Vec3::X * length, Some(50.0)), None);

    // Known before the seed: p_k = 0, w_k = 1.
    let mut early = EmergenceBlend::plan(launch, s0, Vec3::X, SPEED).unwrap();
    let seeded = early.advance(s0, Some(1.0)).unwrap();
    assert!(
        (seeded.length() - o_length).abs() < 1.0e-5,
        "full weight at the seed"
    );
    let half = early.advance(Vec3::X * 0.5, Some(1.0)).unwrap();
    assert!((half.length() - o_length * 0.5).abs() < 1.0e-4);

    // A plane already reached, or one the flight runs along, ends the blend
    // without a non-finite weight.
    let mut reached = EmergenceBlend::plan(launch, s0, Vec3::X, SPEED).unwrap();
    let along = reached.plane_travel(Vec3::X, Vec3::Y);
    assert_eq!(reached.advance(s0, Some(along)), None);
    let mut zero_normal = EmergenceBlend::plan(launch, s0, Vec3::X, SPEED).unwrap();
    let travel = zero_normal.plane_travel(Vec3::X, Vec3::ZERO);
    assert!(travel.is_finite());
    assert_eq!(zero_normal.advance(s0, Some(travel)), None);
}

// A path end inside the blend collapses the offset onto it from the seed, and
// a contact known later collapses from that frame's weight: the weight is the
// smallest of the three, never rises, and is zero at the nearer plane.
#[test]
fn path_end_and_contact_collapses_take_the_smaller_weight_and_never_rise() {
    let s0 = Vec3::ZERO;
    let launch = behind(s0);
    let o_length = (launch - s0).length();
    for contact in [None, Some(1.2), Some(2.5)] {
        let mut blend = EmergenceBlend::plan(launch, s0, Vec3::X, SPEED).unwrap();
        blend.collapse_onto_path_end(blend.plane_travel(Vec3::X * 2.0, Vec3::X));
        let mut previous = o_length;
        let mut converged_at = None;
        for step in 0..=40 {
            let travel = 0.1 * step as f32;
            let known = contact.filter(|_| travel >= 0.6);
            let offset = blend
                .advance(Vec3::X * travel, known)
                .map_or(0.0, |offset| offset.length());
            assert!(offset <= previous + 1.0e-5, "{contact:?}: rose at {travel}");
            if offset == 0.0 && converged_at.is_none() {
                converged_at = Some(travel);
            }
            previous = offset;
        }
        let plane = contact.map_or(2.0, |contact: f32| contact.min(2.0));
        let converged_at = converged_at.expect("converged");
        assert!(
            (converged_at - plane).abs() < 0.1 + 1.0e-4,
            "{contact:?}: zero at {converged_at}, nearer plane {plane}"
        );
    }
}

/// The offset a surface read adds, at `alpha`.
fn surface_offset(registry: &EntityRegistry, id: postretro_entities::EntityId, alpha: f32) -> Vec3 {
    registry
        .presentation()
        .interpolated_transform(id, alpha)
        .unwrap()
        .position
        - registry.interpolated_transform(id, alpha).unwrap().position
}

// AC 17e, 17g (O52, O63): the seed puts both offset values so each, added to
// its own transform, is the launch point; the client's write keeps previous
// equal to current, the host's keeps the shifted previous; the end zeroes both.
#[test]
fn seed_write_and_end_set_the_registry_offset_per_seat() {
    let mut registry = EntityRegistry::new();
    let id = registry.spawn(at(Vec3::ZERO));
    registry.snapshot_transforms();
    registry.set_component(id, at(Vec3::X * 0.5)).unwrap();
    let launch = Vec3::new(-1.0, 0.6, 0.8);
    let blend = EmergenceBlend::plan(launch, Vec3::X * 0.5, Vec3::X, SPEED).unwrap();
    seed(&mut registry, id, &blend);
    for alpha in [0.0, 0.25, 0.5, 1.0] {
        let pose = registry
            .presentation()
            .interpolated_transform(id, alpha)
            .unwrap()
            .position;
        assert!(
            pose.distance(launch) < 1.0e-5,
            "alpha {alpha} draws at the launch"
        );
    }
    assert!(
        registry
            .presentation()
            .transform(id)
            .unwrap()
            .position
            .distance(launch)
            < 1.0e-5
    );
    assert_eq!(
        registry.get_component::<Transform>(id).unwrap().position,
        Vec3::X * 0.5
    );

    write(&mut registry, id, OffsetSeat::Host, Vec3::Y);
    assert!(
        surface_offset(&registry, id, 0.0).distance(launch) < 1.0e-5,
        "host keeps previous"
    );
    assert!(surface_offset(&registry, id, 1.0).distance(Vec3::Y) < 1.0e-6);
    write(&mut registry, id, OffsetSeat::Client, Vec3::Z);
    for alpha in [0.0, 0.5, 1.0] {
        assert!(surface_offset(&registry, id, alpha).distance(Vec3::Z) < 1.0e-6);
    }
    end(&mut registry, id);
    for alpha in [0.0, 0.5, 1.0] {
        assert_eq!(surface_offset(&registry, id, alpha), Vec3::ZERO);
    }
    registry.despawn(id).unwrap();
    end(&mut registry, id);
}
