// GPU proof that a cut stays a cut in slow motion: what a tick spawns, removes,
// switches or teleports waits for that tick's own frame.
// See: context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::effects::{BURST, CHANGER, FUSE_VANISH, SLIDER};
use scripted_run::{
    Aim, Camera, Eye, FixtureMod, Frame, Hue, Input, Run, Shot, Take, Video, differing_pixels,
    of_player,
};

const FACTOR: u32 = 4;

/// The frames after tick `tick` and before the next.
fn between(take: &Take, tick: u32) -> Vec<&Shot> {
    let frames = take.through(tick);
    assert_eq!(frames.len() as u32, FACTOR + 1);
    frames[1..FACTOR as usize].to_vec()
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_cuts -- --ignored`"]
fn burst_is_the_same_burst_at_any_factor() {
    /// The burst's particles spawn on the first tick and live 0.2 s, 12 ticks:
    /// the first is their first frame, the other the first without them.
    const SPAWNED: u32 = 1;
    const GONE: u32 = 12;
    const TICKS: u32 = 14;
    let fixture = FixtureMod::bake("scripted-run-effects");
    let video = || Video::default().camera(Camera::of_room(BURST));
    let Some(plain) = fixture.take(&Run::new(TICKS).video(video())) else {
        return;
    };
    let slow = video().slow(0, TICKS, FACTOR);
    let slow = fixture
        .take(&Run::new(TICKS).video(slow))
        .expect("the first run's adapter");
    assert_eq!(slow.shots.len() as u32, FACTOR * TICKS + 1);
    for (plain, slow) in plain.shots.iter().zip(slow.ticks()) {
        let tick = plain.frame.tick;
        assert_eq!(tick, slow.frame.tick);
        assert!(plain.image == slow.image, "tick {tick} differs at factor 4");
    }
    let particles = |shot: &Shot| shot.hue(Hue::Blue).len();
    for shot in &slow.shots {
        let tick = shot.frame.tick;
        let alive = (SPAWNED..GONE).contains(&tick);
        assert_eq!(particles(shot) > 0, alive, "a frame from tick {tick} on");
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_cuts -- --ignored`"]
fn switched_and_removed_enemies_wait_for_their_tick() {
    /// The changer's half second is over, and its next clip shows from here on.
    const SWITCHED: u32 = 34;
    /// The player's shot of the tick before has removed the actor.
    const REMOVED: u32 = 41;
    /// Between the two ticks the camera hops from one enemy's room to the other's.
    const HOP: u32 = 37;
    let [changer, vanishing] = [CHANGER, SLIDER].map(|room| Eye::from(Camera::of_room(room)));
    let video = Video::default()
        .sized([320, 240])
        .path(&[(HOP, changer), (HOP + 1, vanishing)])
        .from(SWITCHED - 2)
        .slow(SWITCHED - 2, SWITCHED + 1, FACTOR)
        .slow(REMOVED - 1, REMOVED, FACTOR);
    let run = Run::new(REMOVED)
        .shots(&[(REMOVED - 1, FUSE_VANISH)])
        .video(video);
    let fixture = FixtureMod::bake("scripted-run-effects");
    let Some(take) = fixture.take(&run) else {
        return;
    };
    let paddle = |shot: &Shot| shot.hue(Hue::Magenta);

    let held = paddle(take.at(SWITCHED - 2));
    assert!(!held.is_empty());
    for shot in between(&take, SWITCHED - 1) {
        assert!(paddle(shot) == held, "the enemy leaves its old clip early");
    }
    assert!(
        paddle(take.at(SWITCHED)) != held,
        "the switch does not show"
    );
    // The new clip plays on between ticks.
    let swinging = take.through(SWITCHED);
    assert!(
        swinging
            .windows(2)
            .all(|pair| paddle(pair[0]) != paddle(pair[1]))
    );

    let stood = paddle(take.at(REMOVED - 1));
    assert!(!stood.is_empty());
    for shot in between(&take, REMOVED - 1) {
        assert!(paddle(shot) == stood, "the enemy goes before its tick");
    }
    assert!(paddle(take.at(REMOVED)).is_empty(), "it is never removed");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_cuts -- --ignored`"]
fn teleport_is_never_smeared() {
    /// The player walks into the teleporter on this tick.
    const ENTERED: u32 = 84;
    /// Off the axis, so the actor that swings beside the teleporter is out of view.
    const AIM: Aim = Aim::new(12.0, -11.0);
    let walk = |ticks| {
        Run::new(ticks).input(
            0,
            Input {
                aim: Some(AIM),
                forward: true,
                ..Input::default()
            },
        )
    };
    let fixture = FixtureMod::bake("scripted-run-player");
    let [before, after] = [ENTERED, ENTERED + 1].map(|ticks| fixture.batch(&walk(ticks)));
    let generation =
        |document| of_player(document, "player_movement")["teleport"]["generation"].clone();
    assert_eq!([generation(&before), generation(&after)], [0, 1]);

    let video =
        Video::default()
            .sized([320, 240])
            .from(ENTERED - 1)
            .slow(ENTERED - 1, ENTERED + 1, FACTOR);
    let Some(take) = fixture.take(&walk(ENTERED + 1).video(video)) else {
        return;
    };
    let walking = take.through(ENTERED - 1);
    assert!(
        walking
            .windows(2)
            .all(|pair| pair[0].image != pair[1].image),
        "a step of the walk does not show"
    );
    let old = take.at(ENTERED);
    for shot in between(&take, ENTERED) {
        assert!(shot.image == old.image, "the view leaves before its tick");
    }
    let arrived = Eye::of_player(&after, AIM.pitch_deg.to_radians());
    let still = walk(ENTERED + 1).frames([Frame::large(ENTERED + 1, arrived)]);
    let still = fixture.capture(&still).expect("the first run's adapter");
    let new = take.at(ENTERED + 1);
    assert!(
        new.image == still.shots[0].image,
        "the tick's own frame does not show the new place, turned"
    );
    assert!(differing_pixels(old, new, 0) > 0);
}
