// GPU proof that a capture draws each promoted map light whole, whatever the
// captures before it promoted: on the receiver's floor and in a planar mirror.
// See: context/lib/rendering_pipeline.md §4, §7.3a, §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::{Camera, FixtureMod, Frame, MapPoint, Run, Shot, Variant};

const MAP: &str = "scripted-run-promotion";
/// The pair, which are all the point lights that may be promoted at once.
const PAIR: Camera = Camera::new([8.0, 96.0, 64.0], 0.0);
const PAIR_FROM_ABOVE: Camera = Camera::new([8.0, 150.0, 100.0], -20.0);
const PAIR_TAGS: [&str; 2] = ["pair_near", "pair_far"];
/// Floor in the shadow of each of the pair's receivers.
const PAIR_SHADOWS: [MapPoint; 2] = [[100.0, 94.0, 0.0], [170.0, 94.0, 0.0]];
const RIVAL: Camera = Camera::new([8.0, 232.0, 64.0], 0.0);
const RIVAL_SHADOW: MapPoint = [250.0, 302.0, 0.0];

/// How far each light's shadow at `points` is drawn in `shot`: 0 where the
/// light is wholly baked, 1 where it is wholly promoted. Static capture draws
/// both ends, with the promotion of `tags` held there.
fn promotion_shown<const N: usize>(
    fixture: &FixtureMod,
    shot: &Shot,
    tags: &[&str],
    points: [MapPoint; N],
) -> [f32; N] {
    let [baked, promoted] = [0.0, 1.0].map(|weight| {
        fixture
            .pinned(shot.frame, tags, weight)
            .expect("the run's adapter")
    });
    points.map(|point| {
        let [baked, promoted, shown] =
            [&baked, &promoted, shot].map(|shot| shot.light_at(point)[0]);
        assert!(
            promoted < 0.7 * baked,
            "the receiver shadows {point:?}: {promoted} against {baked}"
        );
        (baked - shown) / (baked - promoted)
    })
}

/// The first frame after a promotion ramps to 0.06, and to 0.83 at the longest
/// step the ramp takes, so a tenth tells either from 1.
fn assert_whole(shown: &[f32], what: &str) {
    for weight in shown {
        assert!(
            (weight - 1.0).abs() < 0.1,
            "{what}: the shadows show promotion weights {shown:?}"
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_promotion -- --ignored`"]
fn isolated_promotion_starts_whole() {
    let fixture = FixtureMod::bake(MAP);
    let run = Run::new(14).frames([Frame::large(10, PAIR), Frame::large(14, PAIR_FROM_ABOVE)]);
    let Some(run) = fixture.capture_isolated(&run) else {
        return;
    };
    for shot in &run.shots {
        let shown = promotion_shown(&fixture, shot, &PAIR_TAGS, PAIR_SHADOWS);
        assert_whole(&shown, &format!("tick {}", shot.frame.tick));
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_promotion -- --ignored`"]
fn isolated_capture_drops_an_earlier_promotion() {
    // A sixth of a second apart. A light that a view no longer reaches keeps
    // its shadow slot for half a second, and the rival ranks below what would
    // take one from either of the pair.
    let fixture = FixtureMod::bake(MAP);
    let run = Run::new(20).frames([Frame::large(10, PAIR), Frame::large(20, RIVAL)]);
    let Some(run) = fixture.capture_isolated(&run) else {
        return;
    };
    let pair = promotion_shown(&fixture, &run.shots[0], &PAIR_TAGS, PAIR_SHADOWS);
    assert_whole(&pair, "the pair, in the first capture");
    let rival = promotion_shown(&fixture, &run.shots[1], &["rival"], [RIVAL_SHADOW]);
    assert_whole(&rival, "the rival, in the second");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_promotion -- --ignored`"]
fn isolated_mirror_shows_the_entity_shadow() {
    const TICK: u32 = 10;
    /// On the far wall: in the receiver's shadow, and clear of it.
    const WALL: [MapPoint; 2] = [[360.0, 494.0, 36.0], [360.0, 585.0, 54.0]];
    /// Their images: the surface of the pool lies at -2.
    const IMAGES: [MapPoint; 2] = [[360.0, 494.0, -40.0], [360.0, 585.0, -58.0]];
    // The first view also promotes the side room's light, which the second
    // does not reach, so the two draw different numbers of lights.
    let views = [
        (
            Camera::new([8.0, 512.0, 40.0], 0.0),
            &["mirrored", "side"][..],
        ),
        (Camera::new([60.0, 500.0, 44.0], 0.0), &["mirrored"][..]),
    ];
    let fixture = FixtureMod::bake(MAP);
    // The default style breaks an image up into cells, each a little displaced.
    fixture.set_variant(Variant {
        render: "{ reflections = { style = \"smooth\" } }",
        ..Variant::default()
    });
    let run = Run::new(TICK)
        .reflection_quality("very_high")
        .frames(views.map(|(camera, _)| Frame::large(TICK, camera)));
    let Some(run) = fixture.capture_isolated(&run) else {
        return;
    };
    for (shot, (_, tags)) in run.shots.iter().zip(views) {
        // How dark the shadow is, whatever share of the light the pool returns.
        let depth = |shot: &Shot, points: [MapPoint; 2]| {
            let [shadowed, clear] = points.map(|point| shot.light_at(point)[0]);
            shadowed / clear
        };
        let [baked, promoted] = [0.0, 1.0].map(|weight| {
            let pinned = fixture.pinned(shot.frame, tags, weight);
            depth(&pinned.expect("the run's adapter"), WALL)
        });
        let image = depth(shot, IMAGES);
        // A mirror that leaves the promoted light out shows none of it.
        let shown = (baked - image) / (baked - promoted);
        assert_whole(&[shown], "the pool");
    }
}
