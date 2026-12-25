// GPU proof of what a capture run writes: a dump that holds the values its
// presentation settled, whatever the run draws, and a PNG for each capture up to
// the first that fails.
// See: docs/agent-runs.md · context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::collections::BTreeMap;

use serde_json::Value;

use scripted_run::effects::{FUSE_FIRST, FUSE_LATER, FUSE_STORE, GLOW_FIRST, PANELS, SLIDER};
use scripted_run::{Camera, FixtureMod, Frame, Mode, Run, View, assert_same_pngs, component};

const MAP: &str = "scripted-run-effects";

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_dump -- --ignored`"]
fn capture_run_dump_repeats_and_shows_settled_writes() {
    let fixture = FixtureMod::bake(MAP);
    // Past the one-shot light animation (250 ms), the burst's spin tween
    // (300 ms) and the actor's change of state (500 ms).
    let run = Run::new(60)
        .shots(&[(0, FUSE_FIRST), (10, FUSE_LATER)])
        .frames([Frame::new(60, Camera::of_room(PANELS))]);
    let Some(first) = fixture.capture(&run) else {
        return;
    };
    let second = fixture.capture(&run).expect("the first run's adapter");
    // `assert_eq` would print both documents.
    assert!(first.dump == second.dump, "a second run dumped other bytes");

    let document = &first.document;
    assert_eq!(document["capture"], serde_json::json!(true));
    let read = |tag: &str, kind: &str| {
        component(document, tag, kind).unwrap_or_else(|| panic!("`{tag}` has no {kind}"))
    };
    let light = read("one_shot", "light");
    assert!(light["animation"].is_null(), "still playing: {light}");
    // The last of its two keyframes, red then blue.
    for (channel, settled) in [0.0, 0.0, 1.0].into_iter().enumerate() {
        let value = light["color"][channel].as_f64().expect("a colour channel");
        assert!((value - settled).abs() < 1e-3, "{light}");
    }
    let emitter = read("burst", "billboard_emitter");
    assert!(emitter["burst"].is_null(), "unspent: {emitter}");
    assert!(emitter["spin_animation"].is_null(), "spinning: {emitter}");
    assert_eq!(emitter["spin_rate"], 2.0, "the tween's last rate");

    // Without captures nothing plays the three, so each stays as it was set.
    let batch = fixture.batch(&run);
    for (tag, kind, playing) in [
        ("one_shot", "light", "animation"),
        ("burst", "billboard_emitter", "burst"),
        ("burst", "billboard_emitter", "spin_animation"),
    ] {
        let held = component(&batch, tag, kind).unwrap_or_else(|| panic!("`{tag}` has no {kind}"));
        assert!(
            !held[playing].is_null(),
            "a batch run settled {playing}: {held}"
        );
    }

    // What the settled values above were presented beside.
    assert!(!read("glow_pulse", "emissive_volume")["animation"].is_null());
    assert!(!read("fog_animated", "fog_volume")["animation"].is_null());
    assert_eq!(
        read("changer", "mesh")["animation"]["current_state"],
        "swing"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_dump -- --ignored`"]
fn tick_zero_capture_leaves_run_unchanged() {
    let fixture = FixtureMod::bake(MAP);
    let camera = Camera::of_room(PANELS);
    let run = Run::new(40).shots(&[(0, FUSE_FIRST), (10, FUSE_LATER)]);
    let without = run
        .clone()
        .frames([1, 11, 40].map(|tick| Frame::new(tick, camera)));
    let with = run.frames([0, 1, 11, 40].map(|tick| Frame::new(tick, camera)));
    let Some(without) = fixture.capture(&without) else {
        return;
    };
    let with = fixture.capture(&with).expect("the first run's adapter");

    assert!(without.dump == with.dump, "tick 0 changed the dump");
    assert_same_pngs(&without, &with, "a tick-0 capture was added");
    // The limiter saw the volume dark at tick 0 in both runs, so it lets 4 a
    // second through: 4/60 = 0.067 on the first tick. A run that presents
    // nothing before that tick shows it full.
    for run in [&without, &with] {
        let full = run.at(40, camera).light_at(GLOW_FIRST)[0];
        let shown = run.at(1, camera).light_at(GLOW_FIRST)[0] / full;
        assert!((0.04..0.10).contains(&shown), "{shown} of full at tick 1");
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_dump -- --ignored`"]
fn capture_run_skips_waits_and_crossings_as_batch_does() {
    let fixture = FixtureMod::bake(MAP);
    // The wait is 50 ms long and the crossing needs none, so 40 ticks would do
    // for both.
    let run = Run::new(60)
        .shots(&[(20, FUSE_STORE)])
        .frames([Frame::new(60, Camera::of_room(PANELS))]);
    let Some(captured) = fixture.capture(&run) else {
        return;
    };
    for (kind, document) in [
        ("batch", fixture.batch(&run)),
        ("capture", captured.document),
    ] {
        let slots = &document["slots"];
        assert_eq!(slots["wire.beforeWait"], 1.0, "{kind}: before the wait");
        assert_eq!(slots["wire.afterWait"], 0.0, "{kind}: after the wait");
        assert_eq!(
            slots["wire.crossed"], 0.0,
            "{kind}: the crossing's reaction"
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_dump -- --ignored`"]
fn captures_at_either_end_of_a_run_succeed() {
    const LAST: u32 = 12;
    let fixture = FixtureMod::bake(MAP);
    // The block in it moves on every tick.
    let camera = Camera::of_room(SLIDER);
    let run =
        |ticks: u32, at: &[u32]| Run::new(ticks).frames(at.iter().map(|&t| Frame::new(t, camera)));
    let Some(none) = fixture.capture(&run(0, &[0])) else {
        return;
    };
    let shoot = |run: &Run| fixture.capture(run).expect("the first run's adapter");
    let whole = shoot(&run(LAST, &[0, LAST]));
    let longer = shoot(&run(LAST + 1, &[0, LAST, LAST + 1]));
    assert_same_pngs(&none, &longer, "a run of no ticks draws another tick 0");
    assert_same_pngs(&whole, &longer, "a run's last tick is not that tick");
    assert!(
        longer.at(LAST, camera).png != longer.at(LAST + 1, camera).png,
        "a tick must show"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_dump -- --ignored`"]
fn capture_run_dump_ignores_modes_and_views() {
    let fixture = FixtureMod::bake(MAP);
    let base = Run::new(60).shots(&[(0, FUSE_FIRST), (10, FUSE_LATER)]);
    let listed = base.clone().frames([
        Frame::new(20, View::Player),
        Frame::new(60, Camera::of_room(PANELS)),
    ]);
    let Some(isolated) = fixture.capture(&listed) else {
        return;
    };
    let elsewhere = base.clone().frames([
        Frame::new(0, Camera::of_room(SLIDER)),
        Frame::large(11, View::PlayerWithWeapon),
        Frame::new(11, Camera::of_room(PANELS)),
        Frame::new(33, View::Player),
    ]);
    for (what, run) in [
        ("settled", listed.clone().mode(Mode::Settled)),
        ("streamed", listed.mode(Mode::Streamed)),
        ("with other captures", elsewhere),
    ] {
        let run = fixture.capture(&run).expect("the first run's adapter");
        // `assert_eq` would print both documents.
        assert!(run.dump == isolated.dump, "{what}, a run dumps other bytes");
    }

    let batch = fixture.batch(&base);
    assert_eq!(isolated.document["capture"], true);
    assert_eq!(batch.get("capture"), None);
    let entities = |document: &Value| -> BTreeMap<u64, Value> {
        let records = document["entities"].as_array().expect("a list");
        records
            .iter()
            .map(|record| {
                let id = record["entity"].as_u64().expect("an entity's id");
                (id, record["tags"].clone())
            })
            .collect()
    };
    assert_eq!(entities(&isolated.document), entities(&batch));
    let mut omitted = batch["out_of_frame"].clone();
    let names = omitted["present_not_dumped"]
        .as_array_mut()
        .expect("a list");
    let listed = names.len();
    names.retain(|name| name != "effect_animation" && name != "ghost_links");
    assert_eq!(names.len(), listed - 2, "a batch run plays neither");
    assert_eq!(isolated.document["out_of_frame"], omitted);
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_dump -- --ignored`"]
fn failed_capture_names_itself_and_keeps_earlier_pngs() {
    // The map places no `player_spawn`, so nobody has a view of their own.
    let fixture = FixtureMod::bake("scripted-run-promotion");
    let camera = Camera::new([8.0, 96.0, 64.0], 0.0);
    let run = Run::new(8).frames([
        Frame::new(2, camera),
        Frame::new(5, View::Player),
        Frame::new(8, camera),
    ]);
    let Some(failure) = fixture.failure(&run) else {
        return;
    };
    let output = failure.outputs[1].display().to_string();
    for named in ["capture.frames[1]", "tick 5", &output] {
        assert!(
            failure.stderr.contains(named),
            "the failure does not name `{named}`:\n{}",
            failure.stderr
        );
    }
    assert_eq!(
        failure.written,
        [true, false, false],
        "the capture before the failed one stays, and none follows"
    );
}
