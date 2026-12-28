// GPU proof that a run past the limit on particle casts gives the same captures
// whoever else looks: which particles lose their collision never follows a camera.
// See: context/lib/entity_model.md §8 · context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::{Camera, Eye, FixtureMod, Frame, Hue, Mode, Run, View, assert_same_pngs};

/// Every particle that kept its collision is on a wall by now.
const SETTLED: u32 = 60;
/// Looks down the room the burst fills.
const CROWDED: Camera = Camera::new([8.0, 64.0, 64.0], 0.0);
/// Looks down the room past its wall, away from the crawl hole between them.
const BEYOND: Camera = Camera::new([28.0, 208.0, 64.0], 0.0);

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_crowd -- --ignored`"]
fn a_crowd_past_the_cast_limit_draws_the_same_whoever_else_looks() {
    let with_player = FixtureMod::bake("scripted-run-crowd");
    let alone = FixtureMod::bake("scripted-run-crowd-alone");
    for (fixture, mode, has_player) in [
        (&with_player, Mode::Isolated, true),
        (&with_player, Mode::Settled, true),
        (&alone, Mode::Isolated, false),
    ] {
        let run = Run::new(SETTLED).mode(mode);
        let mut kept = vec![Frame::new(SETTLED, CROWDED)];
        if has_player {
            kept.push(Frame::new(SETTLED, View::Player));
        }
        let Some(few) = fixture.capture(&run.clone().frames(kept.clone())) else {
            return;
        };
        // From both ends of the crowd while it is traced, and past the wall.
        let facing_back = Eye {
            yaw_deg: 180.0,
            ..Camera::new([152.0, 64.0, 64.0], 0.0).into()
        };
        let joined = (0..4)
            .flat_map(|tick| {
                [View::from(CROWDED), facing_back.into()].map(|view| Frame::new(tick, view))
            })
            .chain(kept)
            .chain([Frame::new(SETTLED, BEYOND)]);
        let joined = fixture
            .capture(&run.frames(joined))
            .expect("the first run's adapter");
        let why = format!("{mode:?}, a player {has_player}: other captures change what is drawn");
        assert_same_pngs(&few, &joined, &why);

        // Without both, no particle was refused a cast and the run proves nothing.
        let blue = |camera| joined.at(SETTLED, camera).hue(Hue::Blue).len();
        assert!(
            blue(CROWDED) > 0,
            "{mode:?}, a player {has_player}: none stayed on the walls"
        );
        assert!(
            blue(BEYOND) > 0,
            "{mode:?}, a player {has_player}: none lost its collision"
        );
    }
}
