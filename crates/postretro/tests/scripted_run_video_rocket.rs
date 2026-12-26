// GPU proof of sprite rockets in slow motion: between two ticks the body flies on,
// its light and its ghost with it, up to the tick that ends the flight.
// See: context/lib/entity_model.md §5 · context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::slow::{
    CONTACT_X, FLIGHT_DEPTH, ROCKET_REACH, ROCKET_STEP, STRIKING_MUZZLE, WALL_DEPTH, gallery,
};
use scripted_run::{FixtureMod, Hue, Run, Shot, Take, Video, centroid};

const FACTOR: u32 = 4;
const SIZE: [u32; 2] = [640, 480];
/// Pixels from the middle of the picture to its side, and the camera's focal
/// length in pixels: it is 90 degrees wide.
const HALF_WIDTH: f32 = 320.0;
/// An edge lands within half a pixel of its place, and so does the middle of the
/// pixels between two edges. Two such places are off by less than this together,
/// also where one is scaled from the rocket's plane to the wall behind.
const ROUNDING: f32 = 1.0;

/// The first trap fires on tick 0. Its rocket is spent after 15 of its steps.
const SPENT: u32 = 16;
/// The second fires on tick 30. Its rocket meets the far wall in its tenth step.
const LAUNCHED: u32 = 31;
const STRUCK: u32 = 41;

/// The gallery from tick `from` through `to`, all of it slow.
fn flights(fixture: &FixtureMod, from: u32, to: u32) -> Option<Take> {
    let video = Video::default()
        .sized(SIZE)
        .camera(gallery())
        .from(from)
        .to(to)
        .slow(from, to, FACTOR);
    fixture.take(&Run::new(to).video(video))
}

/// The rocket's own pixels. Its ghost flies above the middle of the picture.
fn body(shot: &Shot) -> Vec<[u32; 2]> {
    let mut green = shot.hue(Hue::Green);
    green.retain(|[_, y]| *y > SIZE[1] / 2);
    green
}

fn ghost(shot: &Shot) -> Vec<[u32; 2]> {
    let mut green = shot.hue(Hue::Green);
    green.retain(|[_, y]| *y < SIZE[1] / 2);
    green
}

/// The rocket's light on the right wall, where it is bright: a
/// band of rows across the pool, clear of the body below and the ghost above.
fn light(shot: &Shot) -> Vec<[u32; 2]> {
    let [corner, _] = shot.seen_from(gallery().into()).project([320.0, 0.0, 0.0]);
    let mut pool = shot.pixels(|[_, _, blue]| blue > 100);
    pool.retain(|[x, y]| *x as f32 > corner + 1.0 && (190..280).contains(y));
    pool
}

/// Where the middle of `pixels` is, along the picture.
fn middle(pixels: &[[u32; 2]]) -> f32 {
    centroid(pixels)[0] + 0.5
}

/// Where the side of `pixels` away from the far wall is.
fn tail(pixels: &[[u32; 2]]) -> f32 {
    let last = pixels.iter().map(|[x, _]| x).max();
    *last.expect("no such pixel in the picture") as f32 + 1.0
}

/// Asserts that `flight` steps evenly, at the rocket's speed, its ghost at the
/// body and its light where the body is, seen on the wall behind.
#[track_caller]
fn assert_even_flight(flight: &[Shot]) {
    let step = ROCKET_STEP / FACTOR as f32 * HALF_WIDTH / FLIGHT_DEPTH;
    let first = middle(&body(&flight[0]));
    for (frame, shot) in flight.iter().enumerate() {
        let at = middle(&body(shot));
        let lit_from = HALF_WIDTH + (at - HALF_WIDTH) * FLIGHT_DEPTH / WALL_DEPTH;
        for (what, at, due) in [
            ("body", at, first - step * frame as f32),
            ("ghost", middle(&ghost(shot)), at),
            // The pool is centred across from the light.
            ("light", middle(&light(shot)), lit_from),
        ] {
            assert!(
                (at - due).abs() < ROUNDING,
                "frame {frame}: the {what} is at {at}, due at {due}"
            );
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_rocket -- --ignored`"]
fn rocket_body_light_and_ghost_step_evenly() {
    // By then the whole rocket's ghost has faded in.
    const FROM: u32 = 9;
    const TO: u32 = 13;
    let fixture = FixtureMod::bake("scripted-run-slow");
    let Some(take) = flights(&fixture, FROM, TO) else {
        return;
    };
    assert_eq!(take.shots.len() as u32, FACTOR * (TO - FROM) + 1);
    assert_even_flight(&take.shots);
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_rocket -- --ignored`"]
fn ending_rocket_flies_until_its_last_tick() {
    let fixture = FixtureMod::bake("scripted-run-slow");

    // Out of range in the open.
    let from = SPENT - 2;
    let Some(take) = flights(&fixture, from, SPENT) else {
        return;
    };
    let (end, flight) = take.shots.split_last().expect("frames");
    assert_even_flight(flight);
    assert!(body(end).is_empty(), "the spent rocket still shows");
    assert!(light(end).is_empty(), "the spent rocket still lights");

    // Into the far wall, which hides the front of the body as it closes in, so
    // what counts is its tail.
    let from = STRUCK - 3;
    let take = flights(&fixture, from, STRUCK).expect("the first run's adapter");
    let mut trail = None;
    let (end, flight) = take.shots.split_last().expect("frames");
    for (frame, shot) in flight.iter().enumerate() {
        let moment = from as f32 + frame as f32 / FACTOR as f32;
        let flown = STRIKING_MUZZLE[0] + ROCKET_STEP * (moment.floor() - LAUNCHED as f32);
        // Its last step ends at the wall.
        let next = (flown + ROCKET_STEP).min(CONTACT_X);
        let x = flown + (next - flown) * moment.fract();
        let [due, _] = shot.seen_from(gallery().into()).project([
            x - ROCKET_REACH,
            STRIKING_MUZZLE[1],
            STRIKING_MUZZLE[2],
        ]);
        let [at, echo] = [body(shot), ghost(shot)].map(|pixels| tail(&pixels));
        assert!(
            (at - due).abs() < ROUNDING && (echo - at).abs() < ROUNDING,
            "tick {moment}: the body ends at {at}, due at {due}, and its ghost at {echo}"
        );
        // The pool's near side keeps its distance to the light.
        let behind = tail(&light(shot)) - at * FLIGHT_DEPTH / WALL_DEPTH;
        let first = *trail.get_or_insert(behind);
        assert!(
            (behind - first).abs() < 2.0 * ROUNDING,
            "tick {moment}: the light trails the body by {behind}, not {first}"
        );
        assert!(shot.hue(Hue::Red).is_empty(), "tick {moment}: an early hit");
    }
    assert!(body(end).is_empty(), "the rocket outlives its hit");
    assert!(!end.hue(Hue::Red).is_empty(), "the hit does not show");
}
