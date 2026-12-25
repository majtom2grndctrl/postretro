// Ghost judging apart from collection: fades, clamps and cached bodies step once
// a judged frame, whatever any view sees and however many views draw.
// See: context/lib/rendering_pipeline.md §1, §7.8 · context/lib/entity_model.md §7d

use super::*;

const FRAME: f32 = 1.0 / 60.0;
/// A ghost at opacity 1, so its presented opacity is its membership, limited.
const OPAQUE: GhostLook = GhostLook {
    opacity: 1.0,
    ..STYLE
};

/// Two seconds of a 10 Hz membership strobe through the limiter; `views(n)`
/// draw frame `n` of it. Returns what each drawn view presented, by frame.
fn strobe_drawn_by(views: impl Fn(usize) -> usize) -> Vec<Vec<f32>> {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let mut fixture = Fixture::new();
    let mut membership = 0.0;
    (0..120)
        .map(|n| {
            membership = ramp(membership, square(10.0, n as f32 * FRAME), FRAME);
            fixture.judge_with(
                &registry,
                &[member(pawn, membership, false)],
                |_| OPAQUE,
                Some(limiter(FRAME, true)),
            );
            (0..views(n))
                .map(|_| {
                    fixture.view(&VisibleCells::DrawAll);
                    fixture.presented().0
                })
                .collect()
        })
        .collect()
}

// Regression: the clamp stepped where a view collected, so a frame drawn twice
// limited its ghosts twice and one drawn by no view never aged them.
#[test]
fn a_judged_look_is_the_same_however_many_views_draw_it() {
    let once = strobe_drawn_by(|_| 1);
    let some = strobe_drawn_by(|n| n % 4);
    let mut membership = 0.0;
    let held = once.iter().enumerate().any(|(n, drawn)| {
        membership = ramp(membership, square(10.0, n as f32 * FRAME), FRAME);
        drawn[0] < membership - 0.05
    });
    assert!(held, "the strobe engages the limiter");
    for (n, (once, some)) in once.iter().zip(&some).enumerate() {
        assert_eq!(some.len(), n % 4);
        for drawn in some {
            assert!((drawn - once[0]).abs() < 1e-6, "frame {n}: {some:?}");
        }
    }
}

// A ghost no view has drawn still holds the body it had when it last lived, so
// a view that first sees it mid-fade shows that body.
#[test]
fn a_ghost_no_view_drew_keeps_the_body_it_fades_with() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let mut fixture = Fixture::new();
    let limit = Some(limiter(FRAME, true));
    fixture.collect_with(
        &registry,
        &[member(pawn, 1.0, false)],
        &VisibleCells::Culled(Vec::new()),
        |_| OPAQUE,
        limit,
    );
    assert!(fixture.collector.instances().is_empty(), "culled");
    registry.despawn(pawn).unwrap();
    fixture.judge_with(&registry, &[member(pawn, 0.95, true)], |_| OPAQUE, limit);

    fixture.view(&VisibleCells::DrawAll);
    let instances = fixture.collector.instances();
    assert_eq!(instances.len(), 2, "its body and its weapon");
    let holder = mapping().matrix() * real_holder_transform(BodyFrame::View);
    assert!(instances[0].transform.abs_diff_eq(holder, 1e-5));
    assert!((fixture.presented().0 - 0.95).abs() < 1e-5);
}

#[test]
fn a_judged_frame_of_no_duration_holds_the_look() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let mut fixture = Fixture::new();
    let mut present = |membership: f32, elapsed: f32| {
        fixture.collect_with(
            &registry,
            &[member(pawn, membership, false)],
            &VisibleCells::DrawAll,
            |_| OPAQUE,
            Some(limiter(elapsed, true)),
        );
        fixture.presented().0
    };
    assert!((present(0.5, FRAME) - 0.5).abs() < 1e-5);
    for _ in 0..5 {
        assert!((present(0.6, 0.0) - 0.5).abs() < 1e-5, "no time, no step");
    }
    let stepped = present(0.6, FRAME);
    let cap = INTENSITY_RATE_PER_SECOND * FRAME;
    assert!(stepped > 0.5 && stepped <= 0.5 + cap + 1e-5, "{stepped}");
}
