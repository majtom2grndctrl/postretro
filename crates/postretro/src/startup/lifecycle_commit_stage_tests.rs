//! The commit's stage list: its order, its marks, and the stages a headless
//! install takes from it.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_commit_stages::{COMMIT_STAGES, StageBody};

/// `name mark`, `-` for a stage the next mark covers. `h` marks the stages a
/// headless install runs.
const PINNED_STAGES: &str = "
      identity                 -
      planar_mirror            -
      deferred_descriptors     -
      gravity_and_navigation   -
      presentation_resets      -
      set_publish              set_publish
      level_world              -
      light_bridge             -
      collision                -
    h presentation_context     -
    h volumes_and_links        -
    h movers                   bridges_populated
    h placements               -
    h classname_dispatch       classname_dispatch
    h map_groups               -
    h data_script              -
    h trigger_bindings         data_script
    h descriptors              -
    h archetype_sweep          -
    h boot_pawn                -
    h spawners                 -
    h traps                    -
    h trigger_pools            -
    h spawner_models           archetype_sweep
    h model_tables             -
    h model_install            -
    h model_bindings           model_bindings
    h strike_timings           -
    h first_player_bind        -
    h progress_membership      progress_membership
      host_registration        host_registration
      sprite_collections       sprite_collections
    h level_load               -
    h progress_already_met     -
    h level_load_models        level_load_event
      level_load_registration  level_load_registration
      level_load_sprites       level_load_sprites
    h link_bindings            -
      respawn_placements       -
      teleporters              -
      mover_navigation         -
      ghost_links              -
      sky_controls             -
      accessibility_entry      -
      carried_lights           -
      tick_state               -
      install_warnings         -
      fluid_drift              -
      player_events            -
      weapon_attachment        post_load_bindings
      installed_animations     -
      seams                    -
      spawn_pose_hints         -
      camera_pose              camera_pose
      fog_masks                fog_masks
      level_sounds             audio_load
      level_clocks             -
      model_cache_sweep        -
      loading_images           -
      streaming_sessions       streaming_sessions
      enter_running            enter_running
";

#[test]
fn stage_order_marks_and_headless_stages_are_pinned() {
    let listed: Vec<String> = COMMIT_STAGES
        .iter()
        .map(|stage| {
            let headless = match stage.body {
                StageBody::World(_) | StageBody::Models => "h ",
                StageBody::App(_) => "",
            };
            format!("{headless}{} {}", stage.name, stage.mark.unwrap_or("-"))
        })
        .collect();
    let pinned: Vec<String> = PINNED_STAGES
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect();
    assert_eq!(listed, pinned);
}

// The order's reasons, for whoever edits the pin above.
#[test]
fn stages_run_after_what_they_read() {
    let at = |name: &str| {
        let mut found = COMMIT_STAGES
            .iter()
            .enumerate()
            .filter(|(_, stage)| stage.name == name)
            .map(|(index, _)| index);
        let index = found.next().unwrap_or_else(|| panic!("a stage `{name}`"));
        assert_eq!(found.next(), None, "`{name}` is one stage");
        index
    };
    for (before, after, why) in [
        (
            "identity",
            "collision",
            "parity precedes the world it names",
        ),
        (
            "light_bridge",
            "volumes_and_links",
            "light ids precede fog ids",
        ),
        (
            "collision",
            "movers",
            "movers spawn into the level's collision",
        ),
        (
            "classname_dispatch",
            "map_groups",
            "a group's members have spawned",
        ),
        (
            "map_groups",
            "data_script",
            "the level script asks for a group's members",
        ),
        ("boot_pawn", "first_player_bind", "the bind takes the pawn"),
        (
            "first_player_bind",
            "respawn_placements",
            "seat 0's placement is taken",
        ),
        ("model_bindings", "strike_timings", "clips time the strikes"),
        (
            "progress_membership",
            "level_load",
            "nothing it spawns can join",
        ),
        (
            "host_registration",
            "level_load",
            "placements are registered",
        ),
        (
            "sprite_collections",
            "level_load",
            "placements' sprites are too",
        ),
        (
            "level_load_models",
            "level_load_registration",
            "what it spawned",
        ),
        (
            "level_load_registration",
            "enter_running",
            "the own pawn is last",
        ),
        (
            "boot_pawn",
            "install_warnings",
            "the wade-only warning reads the pawn",
        ),
        (
            "boot_pawn",
            "fluid_drift",
            "drift reads the pawn's descriptor",
        ),
        (
            "level_load",
            "installed_animations",
            "they start what it spawned",
        ),
        ("tick_state", "seams", "an arrival tests against the movers"),
        ("identity", "spawn_pose_hints", "a hint follows its relevel"),
        (
            "first_player_bind",
            "spawn_pose_hints",
            "and the host's own start",
        ),
        (
            "tick_state",
            "spawn_pose_hints",
            "and the kept spawn points",
        ),
        ("seams", "camera_pose", "the camera takes the arrival"),
        ("model_install", "model_cache_sweep", "a miss can still hit"),
        ("streaming_sessions", "enter_running", "the edge asks them"),
    ] {
        assert!(at(before) < at(after), "{before} before {after}: {why}");
    }
    assert_eq!(at("enter_running"), COMMIT_STAGES.len() - 1);
}
