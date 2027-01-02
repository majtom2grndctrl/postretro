//! The commit's stage list: its order, its marks, and the stages a headless
//! install takes from it.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_commit_stages::{COMMIT_STAGES, OnSwap, StageBody, SwapPart};

/// `name mark swap`: `-` for a stage the next mark covers, and where a swap runs
/// it. `h` marks the stages a headless install runs.
const PINNED_STAGES: &str = "
      identity                 -                        frame
      level_name               -                        arming
      planar_mirror            -                        frame
      deferred_descriptors     -                        frame
      gravity                  -                        frame
      navigation               -                        stepper
      presentation_resets      -                        frame
      set_publish              set_publish              frame
      level_world              -                        frame
      light_bridge             -                        frame
      collision                -                        frame
    h presentation_context     -                        frame
    h volumes_and_links        -                        frame
    h movers                   bridges_populated        frame
    h placements               -                        frame
    h classname_dispatch       classname_dispatch       frame+stepper
    h map_groups               -                        stepper
    h mod_set                  -                        frame
    h data_script              -                        stepper
    h level_set                -                        arming
    h trigger_bindings         data_script              arming
    h descriptors              -                        frame
    h archetype_sweep          -                        frame+stepper
    h boot_pawn                -                        frame
    h spawners                 -                        frame+stepper
    h dropped_weapons          -                        frame
    h traps                    -                        stepper
      level_let_go             -                        arming
    h trigger_pools            -                        arming
    h spawner_models           archetype_sweep          stepper
    h model_tables             -                        frame
    h model_install            -                        frame+stepper
    h model_bindings           model_bindings           frame+stepper
    h strike_timings           -                        frame+stepper
      carried_numbers          -                        frame
    h first_player_bind        -                        frame
      carried_player           -                        frame
    h progress_membership      -                        stepper
    h progress_subscriptions   progress_membership      arming
      host_registration        host_registration        stepper
      sprite_collections       sprite_collections       frame
      level_tick               -                        arming
      run_memory               -                        arming
    h free_slots               -                        arming
    h level_load               -                        arming
    h progress_already_met     -                        arming
    h held_commands            -                        arming
    h level_load_models        level_load_event         arming
      level_load_registration  level_load_registration  arming
    h link_bindings            -                        arming
      respawn_placements       -                        frame
      teleporters              -                        arming
      mover_navigation         -                        arming
      ghost_links              -                        frame
      sky_controls             -                        frame
      surfaces                 -                        frame
      accessibility_entry      -                        arming
      carried_lights           -                        frame
      tick_state               -                        frame
      tick_bindings            -                        arming
      install_warnings         -                        arming
      fluid_drift              -                        frame
      mod_player_events        -                        frame
      player_events            -                        arming
      weapon_attachment        post_load_bindings       frame
      installed_animations     -                        frame+arming
      seams                    -                        frame
      spawn_pose_hints         -                        arming
      camera_pose              camera_pose              frame
      fog_masks                fog_masks                frame
      level_sounds             audio_load               frame
      level_clocks             -                        frame
      model_cache_sweep        -                        arming
      loading_images           -                        arming
      streaming_sessions       streaming_sessions       frame
      enter_running            enter_running            arming
";

#[test]
fn stage_order_marks_swap_parts_and_headless_stages_are_pinned() {
    let listed: Vec<String> = COMMIT_STAGES
        .iter()
        .map(|stage| {
            let headless = match stage.body {
                StageBody::World(_) | StageBody::WorldUnits(_) | StageBody::Models => "h ",
                StageBody::App(_) | StageBody::AppUnits(_) => "",
            };
            let on_swap = match stage.on_swap {
                OnSwap::Frame => "frame",
                OnSwap::FrameThenStepper => "frame+stepper",
                OnSwap::FrameThenArming => "frame+arming",
                OnSwap::Stepper => "stepper",
                OnSwap::Arming => "arming",
            };
            let mark = stage.mark.unwrap_or("-");
            format!("{headless}{} {mark} {on_swap}", stage.name)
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
            "level_name",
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
        ("boot_pawn", "carried_numbers", "a pawn to carry them to"),
        (
            "carried_numbers",
            "first_player_bind",
            "the bind's shield and speeds may read them",
        ),
        ("first_player_bind", "carried_player", "a pawn to carry to"),
        ("carried_player", "seams", "the seams take the crossing"),
        (
            "seams",
            "camera_pose",
            "the eye travels on for one who arrived by the seam",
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
            "so is every sprite it can throw",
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
        (
            "level_name",
            "spawn_pose_hints",
            "a hint follows its relevel",
        ),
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

/// The stages as a swap runs them, one entry a share.
fn swap_order() -> Vec<(SwapPart, &'static str)> {
    [SwapPart::Frame, SwapPart::Stepper, SwapPart::Arming]
        .into_iter()
        .flat_map(|part| {
            COMMIT_STAGES
                .iter()
                .filter(move |stage| stage.on_swap.share_in(part).is_some())
                .map(move |stage| (part, stage.name))
        })
        .collect()
}

// Taken in three parts, a stage still follows whatever it reads.
#[test]
fn a_swaps_parts_keep_every_stage_behind_what_it_reads() {
    let order = swap_order();
    let first = |name: &str| order.iter().position(|(_, stage)| *stage == name).unwrap();
    let last = |name: &str| order.iter().rposition(|(_, stage)| *stage == name).unwrap();
    for (before, after, why) in [
        ("placements", "classname_dispatch", "the slots are taken"),
        ("descriptors", "archetype_sweep", "a body's height"),
        ("archetype_sweep", "model_install", "the meshes to load"),
        ("model_tables", "model_install", "nothing clears them after"),
        (
            "model_install",
            "model_bindings",
            "a mesh binds what loaded",
        ),
        ("boot_pawn", "weapon_attachment", "the pawn holds it"),
        ("model_install", "weapon_attachment", "and its model loaded"),
        ("movers", "tick_state", "the table is filled"),
        ("tick_state", "seams", "an arrival tests against the movers"),
        ("seams", "camera_pose", "the camera takes the arrival"),
    ] {
        assert!(first(before) < first(after), "{before}, {after}: {why}");
    }
    for (before, after, why) in [
        (
            "classname_dispatch",
            "map_groups",
            "its members have spawned",
        ),
        ("map_groups", "data_script", "the script asks the groups"),
        ("archetype_sweep", "progress_membership", "all are counted"),
        ("archetype_sweep", "host_registration", "all are registered"),
        ("spawner_models", "model_install", "a spawner's models load"),
        ("model_install", "model_cache_sweep", "a miss can still hit"),
        (
            "navigation",
            "mover_navigation",
            "the graph takes the movers",
        ),
        ("trigger_bindings", "tick_bindings", "the table is filled"),
        ("link_bindings", "tick_bindings", "and the links'"),
        ("host_registration", "level_name", "peers hear once all are"),
        ("level_name", "level_load", "and before the level acts"),
        ("level_tick", "level_load", "its waits count from tick 0"),
        ("level_load", "installed_animations", "what it spawned"),
        ("data_script", "level_set", "its reactions join the mod's"),
        ("level_set", "trigger_bindings", "they bind the whole set"),
        ("level_set", "progress_subscriptions", "and subscribe to it"),
        ("progress_membership", "progress_subscriptions", "over them"),
        ("level_let_go", "trigger_pools", "a held trigger arms late"),
        ("level_let_go", "level_load", "it acts on the level at once"),
        ("free_slots", "level_load", "what it spawns is in order"),
        ("level_load", "held_commands", "they follow it"),
        ("held_commands", "level_load_models", "what they spawned"),
    ] {
        assert!(last(before) < last(after), "{before}, {after}: {why}");
    }
    assert_eq!(order.last(), Some(&(SwapPart::Arming, "enter_running")));
}

// What a peer, a trigger or a reaction would notice waits for the last frame,
// and nothing after it is left to the stepper.
#[test]
fn nothing_of_a_swapped_level_acts_before_the_last_frame() {
    let order = swap_order();
    for stage in [
        "level_name",
        "level_set",
        "level_let_go",
        "trigger_pools",
        "level_tick",
        "level_load",
        "progress_already_met",
        "held_commands",
        "teleporters",
        "tick_bindings",
        "spawn_pose_hints",
    ] {
        let parts: Vec<SwapPart> = order
            .iter()
            .filter(|(_, name)| *name == stage)
            .map(|(part, _)| *part)
            .collect();
        assert_eq!(parts, [SwapPart::Arming], "{stage}");
    }
    // `spawners` has a part on the swap frame for the item points alone
    // (`the_swap_frame_fills_the_item_points_of_the_arrival_cells_and_no_spawner`).
    for stage in ["traps", "host_registration"] {
        assert!(
            !order.contains(&(SwapPart::Frame, stage)),
            "{stage} waits for the stepper"
        );
    }
}
