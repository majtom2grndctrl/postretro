// How a capture run's views settle or stream, shown by the source where no
// value a test can read would show it.
// See: context/lib/testing_guide.md

use std::path::Path;

use super::*;
use crate::session::level_streaming::PlayDrainCapSource;

// A developer's launch can seed another cap from the environment, or move
// it later. That reader never runs in a test whose environment sets
// nothing, so what shows a capture run never reaches it is the source.
#[test]
fn streamed_views_drain_under_the_production_cap() {
    let cap = SessionStreaming::with_sh_mode(ShStreamingMode::Async).play_drain_cap_in_force();
    assert_eq!(cap.source, PlayDrainCapSource::Production);

    let crate_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let owner =
        std::fs::read_to_string(crate_src.join("session/level_streaming/owner.rs")).unwrap();
    let (_, constructor) = owner
        .split_once("fn with_sh_mode(")
        .expect("a capture run's streaming owner");
    let (constructor, _) = constructor.split_once("\n    }\n").unwrap();
    let mut sources = vec![("with_sh_mode".to_owned(), constructor.to_owned())];
    let mut folders = vec![crate_src.join("observability/capture_run")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.display().to_string();
            if !name.ends_with("_tests.rs") {
                sources.push((name, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    assert!(sources.len() > 1);
    for (name, source) in sources {
        for reader in [
            "at_launch",
            "seed_play_drain_cap",
            "play_drain_cap_override",
        ] {
            assert!(!source.contains(reader), "{name} reaches `{reader}`");
        }
    }
}

// Growth an earlier view caused must not decide where this one's blocks sit.
#[test]
fn a_view_of_its_own_empties_the_pools_before_its_sessions_open() {
    let source = include_str!("residency.rs");
    let (_, alone) = source.split_once("Self::Alone(views) => {").unwrap();
    let (alone, _) = alone.split_once("Self::Kept(views) =>").unwrap();
    let restore = alone.find(".restore_streamed_pools()").expect("restores");
    let open = alone.find(".open_sessions(").expect("opens sessions");
    assert!(restore < open);
}

// Only a streamed run's bytes may depend on when a batch happens to land.
#[test]
fn a_streamed_run_never_waits_for_sh_to_land() {
    let production = include_str!("residency.rs");
    let (_, streamed) = production.split_once("impl StreamedViews {").unwrap();
    let waits = "land_sh_synchronously(";
    assert!(!production.contains(waits));
    assert!(!streamed.contains("open_capture_sh("));
    assert!(include_str!("../../capture/sh.rs").contains(waits));
}
