// GPU proof of the poses that things take between two ticks of a slow video: what
// moves on its own, the player's eye and aim, and the weapon in their hand.
// See: context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::slow::STAGE;
use scripted_run::{
    Aim, FixtureMod, Hue, Input, Run, Shot, Take, Variant, Video, centroid, differing_pixels,
};

const FACTOR: u32 = 4;
const SIZE: [u32; 2] = [640, 480];
/// Along the picture, and down it.
const X: usize = 0;
const Y: usize = 1;

fn look(yaw_deg: f32) -> Input {
    Input {
        aim: Some(Aim::new(yaw_deg, 0.0)),
        ..Input::default()
    }
}

/// Asserts that what `hue` shows moves one way along `axis` from the frame of tick
/// `tick` to the next tick's, on every frame between. Each thing here covers more
/// than a pixel a frame, and an edge lands within half a pixel of its place, so
/// rounding cannot hide a step.
#[track_caller]
fn assert_in_order(take: &Take, tick: u32, hue: Hue, axis: usize, what: &str) {
    let places: Vec<f32> = take
        .through(tick)
        .into_iter()
        .map(|shot| centroid(&shot.hue(hue))[axis])
        .collect();
    assert_eq!(places.len() as u32, FACTOR + 1);
    let way = (places[FACTOR as usize] - places[0]).signum();
    assert!(
        places
            .windows(2)
            .all(|pair| (pair[1] - pair[0]) * way > 0.0),
        "{what}: the frames from tick {tick} show it at {places:?}"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_poses -- --ignored`"]
fn moving_things_take_poses_between_ticks() {
    let fixture = FixtureMod::bake("scripted-run-slow");
    // By then the enemy walks at its full speed.
    const AT_SPEED: u32 = 12;
    let stage = Video::default()
        .sized(SIZE)
        .camera(STAGE)
        .from(AT_SPEED)
        .slow(AT_SPEED, AT_SPEED + 1, FACTOR);
    let Some(take) = fixture.take(&Run::new(AT_SPEED + 1).video(stage)) else {
        return;
    };
    for (hue, axis, what) in [
        (Hue::Red, X, "the mover"),
        (Hue::Magenta, X, "the enemy"),
        (Hue::Blue, Y, "the particle"),
    ] {
        assert_in_order(&take, AT_SPEED, hue, axis, what);
    }

    // The player faces a green panel. A command shows from the next tick on.
    const STRAFE: u32 = 4;
    const TURN: u32 = 22;
    const CROUCH: u32 = 26;
    let run = Run::new(CROUCH + 2)
        .input(0, look(180.0))
        .input(
            STRAFE,
            Input {
                strafe: true,
                ..Input::default()
            },
        )
        .input(STRAFE + 7, Input::default())
        .input(TURN - 2, look(170.0))
        // The short way is through 180 degrees; the long one loses the panel.
        .input(TURN, look(-170.0))
        .input(
            CROUCH,
            Input {
                crouch: true,
                ..Input::default()
            },
        );
    let eye = Video::default()
        .sized(SIZE)
        .from(STRAFE)
        .slow(STRAFE + 6, STRAFE + 7, FACTOR)
        .slow(TURN, TURN + 1, FACTOR)
        .slow(CROUCH, CROUCH + 1, FACTOR);
    let take = fixture
        .take(&run.video(eye))
        .expect("the first run's adapter");
    for (tick, axis, what) in [
        (STRAFE + 6, X, "the panel past the walking eye"),
        (TURN, X, "the panel past the turning view"),
        (CROUCH, Y, "the panel over the crouching eye"),
    ] {
        assert_in_order(&take, tick, Hue::Green, axis, what);
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_poses -- --ignored`"]
fn viewmodel_holds_still_and_dips_by_quarters() {
    const FIRE: u32 = 5;
    const TURN: u32 = 10;
    const RELOAD: u32 = 14;
    let running = Input {
        forward: true,
        ..look(0.0)
    };
    let turned = Input {
        aim: Some(Aim::new(36.0, -11.0)),
        ..running
    };
    let run = Run::new(RELOAD + 3)
        .input(0, running)
        .input(
            FIRE,
            Input {
                fire: true,
                ..running
            },
        )
        .input(FIRE + 1, running)
        .input(TURN, turned)
        .input(
            RELOAD,
            Input {
                reload: true,
                ..turned
            },
        )
        .input(RELOAD + 1, turned)
        .video(
            Video::default()
                .sized(SIZE)
                .with_weapon()
                .from(TURN - 1)
                .slow(TURN - 1, TURN + 2, FACTOR)
                .slow(RELOAD, RELOAD + 2, FACTOR),
        );
    let fixture = FixtureMod::bake("scripted-run-player");
    // The held gun dips to the left; a reload clip lifts the other. The first also
    // authors look lag and kicks, which a video leaves out as a still does.
    for (weapon_feel, weapon_clips, axis, what) in [
        (true, false, X, "the dipping gun"),
        (false, true, Y, "the gun with a reload clip"),
    ] {
        fixture.set_variant(Variant {
            weapon_feel,
            weapon_clips,
            ..Variant::default()
        });
        let Some(take) = fixture.take(&run) else {
            return;
        };
        let held: Vec<&Shot> = take
            .shots
            .iter()
            .filter(|shot| shot.frame.tick < RELOAD)
            .collect();
        assert!(held.len() as u32 > 3 * FACTOR);
        for pair in held.windows(2) {
            let tick = pair[1].frame.tick;
            assert!(
                pair[0].hue(Hue::Blue) == pair[1].hue(Hue::Blue),
                "{what}: it moves on screen by tick {tick}"
            );
            assert!(
                differing_pixels(pair[0], pair[1], 0) > 0,
                "{what}: the view holds still at tick {tick}"
            );
        }
        // The reload shows from the tick after its command on.
        assert_in_order(&take, RELOAD + 1, Hue::Blue, axis, what);
    }
}
