// GPU proof of a video filmed by a camera rather than through the player's eye: it
// stands or flies where the runspec says, through walls and with no player at all,
// and lacks nothing of the level there. A stand-in for ffmpeg keeps the frames.
// See: context/lib/rendering_pipeline.md §4, §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::{
    Camera, Eye, FixtureMod, Frame, Hue, MapPoint, Run, Shot, Video, differing_pixels, pixels_apart,
};

/// Two pictures are alike where no more than `MAX_STRAY` pixels differ by more
/// than `SLACK` of 255. A place on a path is rounded at other steps than the
/// same place written out, which may move an edge; lavapipe shows none.
const SLACK: u8 = 4;
const MAX_STRAY: usize = 50;

/// The eye at `position` on the map's axes.
fn eye(position: [f32; 3], yaw_deg: f32, pitch_deg: f32, fov_deg: f32) -> Eye {
    Eye {
        yaw_deg,
        fov_deg,
        ..Camera::new(position, pitch_deg).into()
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_camera -- --ignored`"]
fn camera_path_draws_its_poses() {
    const FIRST: u32 = 4;
    const LAST: u32 = 12;
    const TICKS: u32 = 15;
    /// From the half way pose to the next tick's, the take is slow.
    const SLOW: u32 = 8;
    const FACTOR: u32 = 4;
    let from = eye([300.0, 128.0, 60.0], 170.0, -20.0, 100.0);
    let to = eye([180.0, 64.0, 110.0], -160.0, 0.0, 70.0);
    // Through 180 degrees, not back through 0.
    let half_way = eye([240.0, 96.0, 85.0], -175.0, -10.0, 85.0);
    let fixture = FixtureMod::bake("scripted-run-range");
    let run = Run::new(TICKS);
    let video = Video::default()
        .path(&[(FIRST, from), (LAST, to)])
        .slow(SLOW, SLOW + 1, FACTOR);
    let Some(take) = fixture.take(&run.clone().video(video)) else {
        return;
    };
    let poses = [
        (0, from),
        (FIRST, from),
        (SLOW, half_way),
        (LAST, to),
        (TICKS, to),
    ];
    let stills = fixture
        .capture(
            &run.clone()
                .frames(poses.map(|(tick, eye)| Frame::new(tick, eye))),
        )
        .expect("the first run's adapter");
    for (tick, eye) in poses {
        let still = stills.at(tick, eye);
        // One pose holds through tick 4, the other from tick 12 on.
        let holds = |other: u32| other.clamp(FIRST, LAST) == tick.clamp(FIRST, LAST);
        for shot in &take.ticks() {
            let apart = differing_pixels(still, shot, SLACK);
            let same = apart <= MAX_STRAY;
            assert!(
                same == holds(shot.frame.tick) && (same || apart > 20 * MAX_STRAY),
                "the frame of tick {} differs from tick {tick}'s pose in {apart} pixels",
                shot.frame.tick
            );
        }
    }

    // Each frame between two ticks is a whole step further along the path.
    let part = |frame: u32| {
        let steps = (SLOW - FIRST) * FACTOR + frame;
        let part = steps as f32 / ((LAST - FIRST) * FACTOR) as f32;
        let ease = |from: f32, to: f32| from + (to - from) * part;
        Eye {
            position: std::array::from_fn(|axis| ease(from.position[axis], to.position[axis])),
            yaw_deg: ease(from.yaw_deg, to.yaw_deg + 360.0),
            pitch_deg: ease(from.pitch_deg, to.pitch_deg),
            fov_deg: ease(from.fov_deg, to.fov_deg),
        }
    };
    let stills = fixture
        .capture(&run.frames((0..=FACTOR).map(|frame| Frame::new(SLOW, part(frame)))))
        .expect("the first run's adapter");
    for (frame, shot) in take.through(SLOW).into_iter().enumerate() {
        for (pose, still) in stills.shots.iter().enumerate() {
            let apart = differing_pixels(still, shot, SLACK);
            assert!(
                (apart <= MAX_STRAY) == (pose == frame),
                "frame {frame} after tick {SLOW} differs from pose {pose} in {apart} pixels"
            );
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_camera -- --ignored`"]
fn camera_path_through_a_wall_misses_nothing() {
    const QUALITY: &str = "low";
    const TICKS: u32 = 7;
    /// Large enough that what SH lights covers more than may stray.
    const SIZE: [u32; 2] = [640, 480];
    /// A level loaded whole holds its SH in compressed blocks that straddle
    /// probes. That puts an actor's dim faces up to 16 of 255 off, 198 pixels of
    /// them at most. An actor that lacks SH is black.
    const SH_SLACK: u8 = 32;
    const MAX_FAINT: usize = 300;
    /// A wall lit by its lightmap, and an actor's body by SH.
    const LIT: [MapPoint; 2] = [[2280.0, -248.0, 120.0], [2224.0, -344.0, 115.0]];
    const MIN_LIGHT: f32 = 0.03;
    /// Two corners of each of the level's pools, and of its glow panel. Static
    /// capture runs no script, so it knows no mirror fluid and no panel gone dark.
    const SCRIPTED: [[MapPoint; 2]; 3] = [
        [[2072.0, -424.0, -2.0], [2232.0, -264.0, -2.0]],
        [[2112.0, 192.0, -2.0], [2264.0, 352.0, -2.0]],
        [[2288.0, 216.0, 40.0], [2296.0, 248.0, 72.0]],
    ];
    let poses = [
        (1, eye([2008.0, -344.0, 72.0], 0.0, -20.0, 90.0)),
        // In the wall behind it, 8 units thick.
        (2, eye([1996.0, -344.0, 72.0], 0.0, -20.0, 90.0)),
        // Outside the hull, then above it, half way there first.
        (3, eye([1900.0, -344.0, 72.0], 0.0, -10.0, 90.0)),
        (4, eye([2000.0, -296.0, 386.0], 0.0, -45.0, 90.0)),
        (5, eye([2100.0, -248.0, 700.0], 0.0, -80.0, 90.0)),
    ];
    let [room, wall, outside, _, above] = poses;
    let fixture = FixtureMod::bake_loadable_whole("scripted-run-approach");
    let run = Run::new(TICKS).reflection_quality(QUALITY);
    let filmed = |path: &[(u32, Eye)]| {
        let video = Video::default().sized(SIZE).path(path);
        fixture.take(&run.clone().video(video))
    };
    let Some(take) = filmed(&[room, wall, outside, above]) else {
        return;
    };
    assert_eq!(take.shots.len(), TICKS as usize + 1);
    let held = fixture
        .take(&run.clone().video(Video::default()))
        .expect("the first run's adapter");
    // `assert_eq` would print both documents.
    assert!(take.dump == held.dump, "the camera shows in the dump");

    for (tick, eye) in poses {
        let shot = take.at(tick).seen_from(eye.into());
        let whole = fixture
            .all_resident(Frame::new(tick, eye).sized(SIZE), QUALITY)
            .expect("the first run's adapter");
        let scripted = SCRIPTED.map(|[low, high]| {
            let corners: [MapPoint; 8] = std::array::from_fn(|corner| {
                std::array::from_fn(|axis| [low, high][corner >> axis & 1][axis])
            });
            corners.map(|corner| shot.project(corner))
        });
        let is_scripted = |pixel: &[u32; 2]| {
            scripted.iter().any(|corners| {
                (0..2).all(|axis| {
                    let at = corners.map(|corner| corner[axis]);
                    let [low, high] = [
                        at.into_iter().fold(f32::MAX, f32::min) - 1.0,
                        at.into_iter().fold(f32::MIN, f32::max) + 1.0,
                    ];
                    (low..=high).contains(&(pixel[axis] as f32))
                })
            })
        };
        // An actor's paddle is magenta where SH lights it.
        let lit_by_sh = whole.hue(Hue::Magenta).len();
        assert!(
            lit_by_sh > 2 * MAX_STRAY,
            "at tick {tick}, SH shows on {lit_by_sh} pixels"
        );
        for (slack, most) in [(SLACK, MAX_FAINT), (SH_SLACK, MAX_STRAY)] {
            let mut apart = pixels_apart(&shot, &whole, slack);
            apart.retain(|pixel| !is_scripted(pixel));
            assert!(
                apart.len() <= most,
                "at tick {tick}, {} pixels are over {slack} off the level loaded whole",
                apart.len()
            );
        }
        // The actor's lit side turns away as the camera rises.
        let lit = if tick <= outside.0 {
            &LIT[..]
        } else {
            &LIT[..1]
        };
        for &point in lit {
            let light = shot.light_at(point)[0];
            assert!(light > MIN_LIGHT, "tick {tick}: {light} at {point:?}");
        }
    }

    // Right of the red panel, a glossy one shows it by the room's reflection
    // probe. In the wall the camera keeps that of the last room it stood in.
    let mirrored = |shot: &Shot, eye: Eye| {
        let shot = shot.seen_from(eye.into());
        let [panel_right, _] = shot.project([2272.0, -376.0, 72.0]);
        let mut red = shot.hue(Hue::Red);
        red.retain(|[x, _]| *x as f32 > panel_right + 1.0);
        red.len()
    };
    let from_the_wall = filmed(&[(1, wall.1), (2, outside.1)]).expect("the first run's adapter");
    for (name, (tick, eye), begun) in [("in the wall", wall, 1), ("outside", outside, 2)] {
        let kept = mirrored(take.at(tick), eye);
        assert!(kept > 1600, "{name}, the reflection covers {kept} pixels");
        // A camera that never stood in a room has no probe to keep.
        assert_eq!(mirrored(from_the_wall.at(begun), eye), 0, "{name}");
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_camera -- --ignored`"]
fn fixed_camera_needs_no_pawn() {
    const TICKS: u32 = 2;
    // The map places no `player_spawn`.
    let fixture = FixtureMod::bake("scripted-run-promotion");
    let camera = Camera::new([8.0, 96.0, 64.0], 0.0);
    let filmed = Run::new(TICKS).video(Video::default().camera(camera));
    let Some(take) = fixture.take(&filmed) else {
        return;
    };
    assert_eq!(take.shots.len(), 3);
    let still = fixture
        .capture(&Run::new(0).frames([Frame::new(0, camera)]))
        .expect("the first run's adapter");
    assert!(
        take.at(0).image == still.shots[0].image,
        "the camera's first frame is not its still"
    );

    let failure = fixture
        .failure(&Run::new(TICKS).video(Video::default()))
        .expect("the first run's adapter");
    for named in ["capture.video", "local pawn", "tick 0", "`camera`"] {
        assert!(
            failure.stderr.contains(named),
            "the failure does not name `{named}`:\n{}",
            failure.stderr
        );
    }
    assert_eq!(failure.written, [false]);
}
