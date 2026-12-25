// GPU proof of the renderer settings a capture run draws with: the mod's render
// profile, and every player option at its default whatever the machine saved.
// See: context/lib/player_options.md §4 · context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

#[cfg(target_os = "linux")]
use std::{fs, path::Path, process::Command};

use scripted_run::{Camera, FixtureMod, Frame, Hue, Run, Shot, Variant, differing_pixels};

/// The one view that shows every setting.
const VIEW: Camera = Camera::new([8.0, 128.0, 72.0], -25.0);
/// One entry of `ModManifest.render` for each setting, all off their defaults.
const PROFILE: [(&str, &str); 4] = [
    (
        "bloom",
        "bloom = { resolution = \"eighth\", pixelated = true }",
    ),
    ("reflection style", "reflections = { style = \"smooth\" }"),
    ("specular style", "specular = { style = \"smooth\" }"),
    ("ghost transparency", "ghosts = \"dither\""),
];

/// The Luau source of a profile holding `entries`.
fn profile<'a>(entries: impl IntoIterator<Item = &'a str>) -> String {
    format!(
        "{{ {} }}",
        entries.into_iter().collect::<Vec<_>>().join(", ")
    )
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_profile -- --ignored`"]
fn capture_run_draws_the_mod_profile_at_player_defaults() {
    // Fewer pixels than the smallest subject, the ghost, covers.
    const MIN_CHANGED: usize = 40;
    /// The actor over the pool is out of the view, and its paddle is the only
    /// thing of its hue but the ghost's, which stands right of the pool.
    const MIN_MIRRORED: usize = 30;

    let fixture = FixtureMod::bake("scripted-run-profile");
    let run = Run::new(1).frames([Frame::large(1, VIEW)]);
    let shoot = |run: &Run| {
        fixture
            .capture(run)
            .map(|mut captured| captured.shots.remove(0))
    };
    let rendering = |render: &str| {
        fixture.set_variant(Variant {
            render,
            ..Variant::default()
        });
    };

    rendering(&profile(PROFILE.map(|(_, entry)| entry)));
    let Some(whole) = shoot(&run) else {
        return;
    };

    // Taking one setting back to the engine's default must change the picture,
    // so the capture above drew with the mod's value of it.
    for (dropped, _) in PROFILE {
        let rest = PROFILE
            .into_iter()
            .filter(|(name, _)| *name != dropped)
            .map(|(_, entry)| entry);
        rendering(&profile(rest));
        let without = shoot(&run).expect("the first run's adapter");
        let changed = differing_pixels(&whole, &without, 0);
        assert!(
            changed >= MIN_CHANGED,
            "{dropped}: {changed} pixels changed"
        );
    }
    rendering(&profile(PROFILE.map(|(_, entry)| entry)));

    // The mirror shows the actor, which stands in no other reflection.
    let mirrored = |shot: &Shot| {
        let [ghost_x, _] = shot.project([232.0, 88.0, 0.0]);
        shot.hue(Hue::Magenta)
            .into_iter()
            .filter(|[x, _]| (*x as f32) < ghost_x)
            .count()
    };
    assert_eq!(mirrored(&whole), 0, "the default quality draws no mirror");
    let mirror = shoot(&run.clone().reflection_quality("very_high"));
    let shown = mirrored(&mirror.expect("the first run's adapter"));
    assert!(shown >= MIN_MIRRORED, "the mirror shows {shown} pixels");

    // The same quality saved on the machine is not the run's. Only Linux takes
    // its settings folder from a variable the test can set; elsewhere the
    // engine would read this machine's own, and equal pictures prove nothing.
    #[cfg(target_os = "linux")]
    {
        let config = tempfile::tempdir().expect("create a config home");
        save_reflection_quality(config.path(), "unheard_of");
        assert!(play_refuses_the_saved_quality(config.path()));
        save_reflection_quality(config.path(), "very_high");
        assert!(!play_refuses_the_saved_quality(config.path()));
        let saved = shoot(&run.config_home(config.path())).expect("the first run's adapter");
        assert!(
            saved.png == whole.png,
            "a saved player option reached the capture"
        );
    }
}

#[cfg(target_os = "linux")]
fn save_reflection_quality(config_home: &Path, quality: &str) {
    let folder = config_home.join("postretro");
    fs::create_dir_all(&folder).expect("create the options folder");
    fs::write(
        folder.join("settings.toml"),
        format!("reflection_quality = \"{quality}\"\n"),
    )
    .expect("write the saved options");
}

/// Whether a windowed launch warns of the quality saved under `config_home`,
/// which shows that play looks there. It reads its options, then ends for want
/// of a display.
#[cfg(target_os = "linux")]
fn play_refuses_the_saved_quality(config_home: &Path) -> bool {
    let launch = Command::new(env!("CARGO_BIN_EXE_postretro-engine"))
        .arg("no-such-map.prl")
        .current_dir(config_home)
        .env("XDG_CONFIG_HOME", config_home)
        .env("XDG_DATA_HOME", config_home)
        .env("RUST_LOG", "info")
        .env("DISPLAY", "")
        .env("WAYLAND_DISPLAY", "")
        .env_remove("WAYLAND_SOCKET")
        .output()
        .expect("launch the engine");
    assert!(!launch.status.success(), "it found a display");
    let stderr = String::from_utf8_lossy(&launch.stderr);
    let folder = config_home.join("postretro").display().to_string();
    assert!(stderr.contains(&folder), "it looks elsewhere:\n{stderr}");
    stderr.contains("unrecognized value for `reflection_quality`")
}
