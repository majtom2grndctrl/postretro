// GPU proof of what a capture looks through: the player's own view, an override
// equal to it, and the weapon the player's own view can draw.
// See: docs/agent-runs.md · context/lib/rendering_pipeline.md §7.8 · context/lib/movement.md §1

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use serde_json::Value;

use scripted_run::{
    Aim, Camera, Eye, FixtureMod, Frame, Hue, Input, Run, Variant, View, assert_same_pngs,
    centroid, of_player,
};

const MAP: &str = "scripted-run-player";
/// Off both axes. Its angles survive the turn to radians and back, and the yaw
/// survives the player's rotation; 45 degrees, say, does not.
const ASKEW: Aim = Aim::new(36.0, -11.0);
/// Along map +x, dipping as [`ASKEW`] does.
const DIPPING: Aim = Aim::new(0.0, ASKEW.pitch_deg);
/// The player spawns facing this way.
const SPAWN_YAW_DEG: f32 = 60.0;
/// The teleporter's destination faces this way.
const ARRIVAL_YAW_DEG: f32 = 120.0;

fn walk(aim: Aim) -> Input {
    Input {
        aim: Some(aim),
        forward: true,
        ..Input::default()
    }
}

fn look(aim: Aim) -> Input {
    Input {
        aim: Some(aim),
        ..Input::default()
    }
}

/// What the dump says of the way the player faces, apart from their body.
fn dumped_facing_deg(document: &Value) -> f32 {
    let yaw = document["player"]["facing_yaw"].as_f64();
    (yaw.expect("a facing") as f32).to_degrees()
}

fn magazine(document: &Value) -> u64 {
    scripted_run::components(document, "weapon")
        .find(|(_, weapon)| weapon["credit_source"] == "held_gun")
        .and_then(|(_, weapon)| weapon["magazine"].as_u64())
        .expect("the player holds the fixture's gun")
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_view -- --ignored`"]
fn player_pose_equals_the_dumped_eye_override() {
    const TICKS: u32 = 20;
    let fixture = FixtureMod::bake(MAP);
    let aimed = walk(ASKEW);
    let unaimed = Input { aim: None, ..aimed };
    let installed = fixture.batch(&Run::new(0));
    assert_eq!(dumped_facing_deg(&installed).round(), SPAWN_YAW_DEG);
    let spawned = Eye::of_player(&installed, 0.0);
    assert_eq!(spawned.yaw_deg.round(), SPAWN_YAW_DEG);
    for (what, input, pitch_deg, yaw_deg) in [
        ("aimed", aimed, ASKEW.pitch_deg, ASKEW.yaw_deg),
        ("with no aim command", unaimed, 0.0, spawned.yaw_deg),
    ] {
        let run = Run::new(TICKS).input(0, input);
        let document = fixture.batch(&run);
        let eye = Eye::of_player(&document, pitch_deg.to_radians());
        assert_eq!(eye.yaw_deg, yaw_deg, "{what}: the way the player faces");
        let facing = dumped_facing_deg(&document);
        assert!(
            (facing - yaw_deg).abs() < 1e-3,
            "{what}: the dump faces {facing}, not {yaw_deg}"
        );
        let run = run.frames([
            Frame::large(TICKS, View::Player),
            Frame::large(TICKS, eye),
            Frame::large(
                TICKS,
                Eye {
                    yaw_deg: eye.yaw_deg + 1.0,
                    ..eye
                },
            ),
        ]);
        let Some(run) = fixture.capture(&run) else {
            return;
        };
        let [player, held, turned] = &run.shots[..] else {
            panic!("three captures");
        };
        assert!(player.png == held.png, "{what}: the two poses differ");
        assert!(held.png != turned.png, "{what}: a degree of yaw must show");
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_view -- --ignored`"]
fn player_pose_ignores_the_ticks_own_aim() {
    let fixture = FixtureMod::bake(MAP);

    const N: u32 = 10;
    let aimed_from = |tick: u32| {
        Run::new(N + 1)
            .input(0, look(Aim::AHEAD))
            .input(tick, look(ASKEW))
            .frames([N, N + 1].map(|tick| Frame::new(tick, View::Player)))
    };
    let Some(at_n) = fixture.capture(&aimed_from(N)) else {
        return;
    };
    let after_n = fixture
        .capture(&aimed_from(N + 1))
        .expect("the first run's adapter");
    assert!(
        at_n.shots[0].png == after_n.shots[0].png,
        "the aim of tick {N} shows in the capture before it"
    );
    assert!(
        at_n.shots[1].png != after_n.shots[1].png,
        "the aim of tick {N} never shows"
    );

    let spawned = Eye::of_player(&fixture.batch(&Run::new(0)), 0.0);
    assert_eq!(spawned.yaw_deg.round(), SPAWN_YAW_DEG);
    let run = Run::new(1).input(0, look(ASKEW)).frames([
        Frame::new(0, View::Player),
        Frame::new(0, spawned),
        Frame::new(1, View::Player),
    ]);
    let run = fixture.capture(&run).expect("the first run's adapter");
    assert!(
        run.shots[0].png == run.shots[1].png,
        "a tick-0 capture does not show the spawn facing at pitch 0"
    );
    assert!(run.shots[0].png != run.shots[2].png, "the aim never shows");

    // The player walks into the teleporter on this tick.
    const K: u32 = 82;
    let run = Run::new(K + 1).input(0, walk(DIPPING));
    let before = Run::new(K).input(0, walk(DIPPING));
    let generation = |run: &Run| {
        of_player(&fixture.batch(run), "player_movement")["teleport"]["generation"].clone()
    };
    assert_eq!([generation(&before), generation(&run)], [0, 1]);
    let arrived = Eye::of_player(&fixture.batch(&run), DIPPING.pitch_deg.to_radians());
    assert_eq!(arrived.yaw_deg.round(), ARRIVAL_YAW_DEG);
    let unturned = Eye {
        yaw_deg: 0.0,
        ..arrived
    };
    let run = run.frames([
        Frame::new(K + 1, View::Player),
        Frame::new(K + 1, arrived),
        Frame::new(K + 1, unturned),
    ]);
    let run = fixture.capture(&run).expect("the first run's adapter");
    assert!(
        run.shots[0].png == run.shots[1].png,
        "the view does not face the way the teleporter turned the player"
    );
    assert!(
        run.shots[0].png != run.shots[2].png,
        "the turn must show from where the player arrives"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_view -- --ignored`"]
fn facing_keeps_a_teleporters_turn_in_view_until_the_next_aim() {
    // The player walks into the teleporter on this tick and stops.
    const K: u32 = 82;
    const NEXT_AIM: u32 = K + 30;
    let fixture = FixtureMod::bake(MAP);
    let run = |ticks: u32| {
        Run::new(ticks)
            .input(0, walk(DIPPING))
            .input(K + 1, Input::default())
            .input(NEXT_AIM, look(ASKEW))
    };
    let expected = [
        (K + 1, ARRIVAL_YAW_DEG, DIPPING),
        (NEXT_AIM, ARRIVAL_YAW_DEG, DIPPING),
        (NEXT_AIM + 1, ASKEW.yaw_deg, ASKEW),
    ];
    let eyes = expected.map(|(tick, yaw_deg, aim)| {
        let document = fixture.batch(&run(tick));
        let facing = dumped_facing_deg(&document);
        assert!(
            (facing - yaw_deg).abs() < 1e-3,
            "tick {tick}: the dump faces {facing}"
        );
        let eye = Eye::of_player(&document, aim.pitch_deg.to_radians());
        assert!((eye.yaw_deg - yaw_deg).abs() < 1e-3, "tick {tick}: {eye:?}");
        (tick, eye)
    });
    let run = run(NEXT_AIM + 1).frames(
        eyes.iter()
            .flat_map(|&(tick, eye)| [Frame::new(tick, View::Player), Frame::new(tick, eye)]),
    );
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    for (tick, eye) in eyes {
        assert!(
            run.at(tick, View::Player).png == run.at(tick, eye).png,
            "tick {tick}: the view does not face {eye:?}"
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_view -- --ignored`"]
fn player_pose_without_a_pawn_fails_by_name() {
    const TICK: u32 = 3;
    // The map places no `player_spawn`.
    let fixture = FixtureMod::bake("scripted-run-promotion");
    let run = Run::new(TICK).frames([
        Frame::new(TICK, Camera::new([8.0, 96.0, 64.0], 0.0)),
        Frame::new(TICK, View::Player),
    ]);
    let Some(failure) = fixture.failure(&run) else {
        return;
    };
    let output = failure.outputs[1].display().to_string();
    for named in ["capture.frames[1]", "tick 3", &output, "local pawn"] {
        assert!(
            failure.stderr.contains(named),
            "the failure does not name `{named}`:\n{}",
            failure.stderr
        );
    }
    assert_eq!(
        failure.written,
        [true, false],
        "the override on the same tick, and it alone, is drawn"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_view -- --ignored`"]
fn same_tick_same_pose_captures_match() {
    const TICK: u32 = 12;
    let fixture = FixtureMod::bake(MAP);
    // Shows the swinging actor.
    let stage = Camera::new([140.0, 100.0, 64.0], -10.0);
    let views = [
        View::PlayerWithWeapon,
        View::PlayerWithWeapon,
        stage.into(),
        stage.into(),
        View::PlayerWithWeapon,
        stage.into(),
    ];
    let base = Run::new(TICK).input(0, walk(Aim::AHEAD));
    let run = base
        .clone()
        .frames(views.map(|view| Frame::new(TICK, view)));
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    for (index, shot) in run.shots.iter().enumerate() {
        let first = run.at(TICK, shot.frame.view);
        assert!(
            shot.png == first.png,
            "capture {index} differs from the first of its view"
        );
    }
    assert!(
        !run.at(TICK, stage).hue(Hue::Magenta).is_empty(),
        "the actor whose pose each capture samples is in view"
    );
    let once = base.frames([Frame::new(TICK, stage)]);
    let once = fixture.capture(&once).expect("the first run's adapter");
    assert!(run.dump == once.dump, "more captures changed the dump");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_view -- --ignored`"]
fn viewmodel_flag_draws_only_an_equipped_weapon() {
    /// The weapon is a 0.4 m cube 1.2 m ahead, and all else in view is grey,
    /// red or magenta.
    const MIN_PIXELS: usize = 200;
    const TICKS: [u32; 2] = [0, 20];
    let fixture = FixtureMod::bake(MAP);
    let run = Run::new(20)
        .input(0, look(Aim::AHEAD))
        .frames(TICKS.map(|tick| Frame::new(tick, View::Player)))
        .frames(TICKS.map(|tick| Frame::new(tick, View::PlayerWithWeapon)));
    let Some(armed) = fixture.capture(&run) else {
        return;
    };
    fixture.set_variant(Variant {
        player_armed: false,
        ..Variant::default()
    });
    let unarmed = fixture.capture(&run).expect("the first run's adapter");
    for tick in TICKS {
        let weapon = |view: View| armed.at(tick, view).hue(Hue::Blue).len();
        assert_eq!(weapon(View::Player), 0, "tick {tick}: drawn unasked");
        let drawn = weapon(View::PlayerWithWeapon);
        assert!(drawn >= MIN_PIXELS, "tick {tick}: {drawn} weapon pixels");
        assert!(
            unarmed.at(tick, View::Player).png == unarmed.at(tick, View::PlayerWithWeapon).png,
            "tick {tick}: an empty hand draws something"
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_view -- --ignored`"]
fn viewmodel_shows_weapon_actions_and_no_view_feel() {
    let fixture = FixtureMod::bake(MAP);
    let with_feel = Variant {
        weapon_feel: true,
        ..Variant::default()
    };
    fixture.set_variant(with_feel);

    // One shot makes room in the magazine; the reload lasts 60 ticks, and its
    // dip holds the middle three fifths of them.
    const RELOAD: u32 = 20;
    const MID: u32 = RELOAD + 30;
    let fire = |aim| Input {
        fire: true,
        ..look(aim)
    };
    let run = Run::new(MID)
        .input(0, look(Aim::AHEAD))
        .input(5, fire(Aim::AHEAD))
        .input(6, look(Aim::AHEAD))
        .input(
            RELOAD,
            Input {
                reload: true,
                ..look(Aim::AHEAD)
            },
        )
        .input(RELOAD + 1, look(Aim::AHEAD))
        .frames([RELOAD, MID].map(|tick| Frame::new(tick, View::PlayerWithWeapon)));
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    let [rest, dipped] =
        [RELOAD, MID].map(|tick| centroid(&run.at(tick, View::PlayerWithWeapon).hue(Hue::Blue))[0]);
    // Placed 0.45 m right of the middle, the weapon dips to 0.45 m left of it.
    assert!(
        rest > 80.0 && dipped < 80.0,
        "the reload takes the weapon from column {rest} to {dipped} of 160"
    );

    // On this tick the player lands from the dais; the runspec turns it and
    // fires on the same one.
    const K: u32 = 45;
    let run = |ticks: u32| {
        Run::new(ticks)
            .input(0, walk(Aim::AHEAD))
            .input(
                K,
                Input {
                    forward: true,
                    ..fire(ASKEW)
                },
            )
            .input(K + 1, look(ASKEW))
    };
    let [before, after] = [K, K + 1].map(|ticks| fixture.batch(&run(ticks)));
    let ground = |document: &Value| of_player(document, "player_movement")["ground"].clone();
    assert_eq!([ground(&before), ground(&after)], ["Airborne", "World"]);
    assert_eq!([magazine(&before), magazine(&after)], [4, 3]);
    let run = run(K + 12)
        .frames([K + 1, K + 2, K + 4, K + 12].map(|t| Frame::new(t, View::PlayerWithWeapon)));
    let felt = fixture.capture(&run).expect("the first run's adapter");
    fixture.set_variant(Variant::default());
    let still = fixture.capture(&run).expect("the first run's adapter");
    for shot in &felt.shots {
        assert!(!shot.hue(Hue::Blue).is_empty(), "the weapon is in view");
    }
    assert_same_pngs(&felt, &still, "the weapon's view feel shows");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_view -- --ignored`"]
fn viewmodel_draws_the_reload_clip_and_the_arms_at_its_tick() {
    /// Far fewer than the weapon or the arm covers of 160 x 120.
    const MIN_PIXELS: usize = 100;
    // The reload lasts 60 ticks, its clip furthest over at the middle.
    const RELOAD: u32 = 20;
    const EARLY: u32 = RELOAD + 6;
    const MID: u32 = RELOAD + 30;
    let fixture = FixtureMod::bake(MAP);
    fixture.set_variant(Variant {
        weapon_clips: true,
        ..Variant::default()
    });
    let run = Run::new(MID)
        .input(0, look(Aim::AHEAD))
        .input(
            5,
            Input {
                fire: true,
                ..look(Aim::AHEAD)
            },
        )
        .input(6, look(Aim::AHEAD))
        .input(
            RELOAD,
            Input {
                reload: true,
                ..look(Aim::AHEAD)
            },
        )
        .input(RELOAD + 1, look(Aim::AHEAD))
        .frames([RELOAD, EARLY, MID].map(|tick| Frame::new(tick, View::Player)))
        .frames([RELOAD, EARLY, MID].map(|tick| Frame::new(tick, View::PlayerWithWeapon)));
    // Alone or after others, a capture shows the clip where its tick has it.
    let Some(first) = fixture.capture_isolated(&run) else {
        return;
    };
    let [rest, early, mid] = [RELOAD, EARLY, MID].map(|tick| {
        let armed = first.at(tick, View::PlayerWithWeapon);
        // The room holds some of the arm's magenta too.
        let bare = first.at(tick, View::Player).hue(Hue::Magenta).len();
        let arm = armed.hue(Hue::Magenta).len();
        assert!(
            arm >= bare + MIN_PIXELS,
            "tick {tick}: {arm} magenta pixels with the arm, {bare} without"
        );
        let weapon = armed.hue(Hue::Blue);
        assert!(weapon.len() >= MIN_PIXELS, "tick {tick}: the weapon draws");
        centroid(&weapon)
    });
    // The clip swings the weapon up and over, from 0.45 m right of the middle to
    // 0.15 m left of it.
    assert!(
        early[1] < rest[1] - 5.0,
        "early in the reload it rises from row {} to {}",
        rest[1],
        early[1]
    );
    assert!(
        rest[0] > 80.0 && mid[0] < 80.0,
        "the reload takes it from column {} to {} of 160",
        rest[0],
        mid[0]
    );
    let again = fixture.capture(&run).expect("the first run's adapter");
    assert_same_pngs(&first, &again, "a second run of the reload");
}
