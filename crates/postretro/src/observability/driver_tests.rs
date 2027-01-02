// The headless driver: what a run refuses before it loads a map, and the player
// its summary reads.
// See: context/lib/testing_guide.md · context/lib/boot_sequence.md §3

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::{EntityRegistry, Transform};
use postretro_scripting_core::data_descriptors::{
    AirParams, CapsuleParams, FallParams, GroundParams, PlayerMovementDescriptor, SlopeParams,
    SpeedParams,
};

use super::*;

fn test_movement_descriptor() -> PlayerMovementDescriptor {
    PlayerMovementDescriptor {
        sounds: None,
        shared: SlopeParams::footing_only(45.0).into(),
        capsule: CapsuleParams {
            radius: 0.35,
            half_height: 0.9,
            eye_height: 1.1,
        },
        ground: GroundParams {
            speed: SpeedParams {
                walk: 7.0,
                run: 11.0,
                crouch: 3.0,
            },
            accel: 12.0,
            step_height: 0.35,
            friction: GroundParams::DEFAULT_FRICTION,
            stop_speed: GroundParams::DEFAULT_STOP_SPEED,
        },
        air: AirParams {
            forward_steer: 0.3,
            accel: 2.0,
            max_control_speed: 4.0,
            bunny_hop: true,
            jumps: 1,
            jump_velocity: 5.0,
            climb_jump_cap: 5.0,
            jump_ceiling: 2.0,
        },
        fall: FallParams {
            terminal_velocity: 50.0,
        },
        stuck_stop_enabled: true,
        stuck_stop_threshold: 0.001,
        dash: None,
        forgiveness: None,
        crouch: None,
        slide: None,
        swim: None,
        vault: None,
        view_feel: None,
    }
}

#[test]
fn headless_install_keeps_direct_prl_paths_untagged() {
    assert!(
        active_level_tags_for_headless_install().is_empty(),
        "headless runspecs use raw .prl paths and cannot match scoped pools",
    );
}

// The map is no level, so a check made after the load would report that
// instead.
#[cfg(feature = "capture")]
#[test]
fn capture_outputs_are_checked_before_the_first_tick() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let root = directory.path();
    std::fs::write(root.join("level.prl"), b"not a level").expect("map fixture");
    let spec = root.join("run.json");
    let refusal = |output: &str| {
        let runspec = serde_json::json!({
            "map": root.join("level.prl"),
            "ticks": 1,
            "capture": {
                "frames": [
                    { "tick": 0, "output": root.join("a.png"), "resolution": [64, 64] },
                    { "tick": 1, "output": root.join(output), "resolution": [64, 64] },
                ]
            }
        });
        std::fs::write(&spec, runspec.to_string()).expect("runspec fixture");
        let error = run_headless_inner(
            spec.to_str(),
            TriggerPoolSeedPolicy::ArmAll,
            &postretro_ui::CoreRoot::working_directory(),
            None,
            None,
        )
        .expect_err("the run fails");
        format!("{error:#}")
    };
    for output in ["level.prl", "run.json", "./a.png", "missing/b.png"] {
        let error = refusal(output);
        assert!(error.contains("capture.frames[1].output"), "{error}");
        assert!(
            error.contains(&root.join(output).display().to_string()),
            "{error}"
        );
    }
    assert!(!refusal("b.png").contains(".output"));
    assert!(!root.join("a.png").exists(), "no PNG is written");
}

#[test]
fn headless_summary_reads_the_installed_inventory_pawn_via_local_movement_identity() {
    let mut registry = EntityRegistry::new();
    let pawn = registry.spawn(Transform {
        position: glam::Vec3::new(3.0, 2.0, 1.0),
        ..Transform::default()
    });
    registry
        .set_component(
            pawn,
            PlayerMovementComponent::from_descriptor(&test_movement_descriptor()),
        )
        .unwrap();
    registry.set_component(pawn, Inventory::default()).unwrap();
    registry.mark_local_player_pawn(pawn).unwrap();

    let summary = build_player_summary(&registry, 0.25).expect("installed pawn is summarized");
    assert_eq!(summary.entity, pawn.to_raw());
    assert_eq!(summary.position, [3.0, 2.0, 1.0]);
    assert!((summary.facing_yaw - 0.25).abs() < f32::EPSILON);
}

#[cfg(debug_assertions)]
#[test]
fn a_button_that_changes_the_game_stops_a_headless_run() {
    assert!(crate::tests::install_scripts_build_next_to_current_exe());
    let root = tempfile::tempdir().expect("temporary directory");
    std::fs::create_dir(root.path().join("maps")).expect("maps directory");
    let map = root.path().join("maps/hall.prl");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../content/dev/maps/test-fixtures/sh-streaming-hinted-door.prl");
    std::fs::copy(fixture, &map).expect("the fixture level copies");
    let spec = root.path().join("run.json");
    std::fs::write(
        &spec,
        serde_json::json!({ "map": map, "ticks": 1 }).to_string(),
    )
    .expect("runspec writes");
    std::fs::write(
        root.path().join("start-script.js"),
        r#"globalThis.__postretroModManifest = {
             name: "M", id: "m", version: "1",
             uiTrees: [{ name: "menu", tree: { anchor: "center", offset: [0, 0],
               root: { kind: "button", id: "ghost", label: "G", onPress: "haunt" } } }],
             reactions: [{ name: "haunt", primitive: "setGhostAudio", args: { volume: 0.2 } }],
           };"#,
    )
    .expect("start script writes");

    let error = run_headless_inner(
        spec.to_str(),
        TriggerPoolSeedPolicy::ArmAll,
        &postretro_ui::CoreRoot::working_directory(),
        None,
        None,
    )
    .expect_err("the run stops");
    let error = format!("{error:#}");
    assert!(
        error.contains("button `ghost`") && error.contains("`setGhostAudio` of reaction `haunt`"),
        "{error}"
    );
}
