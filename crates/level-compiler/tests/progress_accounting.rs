//! Progress accounting and cost causes through the binary, on two sealed rooms each lit by
//! one static light, a crate floating in room A. A no-op rebuild and a crate move read
//! mostly cached; the plain reporter's lines, the Build Summary's rows and the telemetry
//! finish events carry the same counts (S5, S6). A moved light and a moved crate are each
//! named as the cause of the re-tracing stages, with their re-traced counts, and nothing
//! unchanged is named (S8).
//! See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

mod mover_cache_support;
mod prl_build_support;

use std::collections::HashMap;
use std::path::Path;

use postretro_telemetry::{Envelope, Kind, TELEMETRY_ENV};
use serde_json::Value;

use mover_cache_support::{box_brush, light};
use prl_build_support::{BuildDir, REACH_VERIFY_ENV, copy_dir, link_dev_textures, prl_build};

/// Room B's offset along x from room A, in map units: past either light's
/// reach.
const ROOM_B: i32 = 1024;

#[derive(Clone, Copy, Default)]
struct Edit {
    /// The crate raised 32 u.
    crate_raised: bool,
    /// Room B's light moved 32 u along y.
    light_b_moved: bool,
}

/// A sealed 512 u room at x offset `ox`: floor, ceiling and four walls.
fn room(ox: i32) -> Vec<String> {
    vec![
        box_brush([ox - 272, -272, -16], [ox + 272, 272, 0], 1),
        box_brush([ox - 272, -272, 256], [ox + 272, 272, 272], 1),
        box_brush([ox - 272, -272, 0], [ox - 256, 272, 256], 1),
        box_brush([ox + 256, -272, 0], [ox + 272, 272, 256], 1),
        box_brush([ox - 256, -272, 0], [ox + 256, -256, 256], 1),
        box_brush([ox - 256, 256, 0], [ox + 256, 272, 256], 1),
    ]
}

/// The worldspawn brush index of the crate: after both rooms' six.
const CRATE_BRUSH: usize = 12;

fn map(edit: Edit) -> String {
    let mut world = room(0);
    world.extend(room(ROOM_B));
    let lift = if edit.crate_raised { 32 } else { 0 };
    world.push(box_brush([-160, -32, 64 + lift], [-96, 32, 128 + lift], 1));
    let light_b_y = if edit.light_b_moved { 32 } else { 0 };
    let entities = [
        format!("{{\n\"classname\" \"worldspawn\"\n{}\n}}", world.join("\n")),
        "{\n\"classname\" \"player_spawn\"\n\"origin\" \"64 0 32\"\n}".to_string(),
        light([-64, 0, 192], 288, ""),
        light([ROOM_B, light_b_y, 192], 288, ""),
    ];
    entities.join("\n") + "\n"
}

struct Built {
    _dir: BuildDir,
    stdout: String,
    stderr: String,
    events: Vec<Envelope>,
}

/// Build `edit`'s map with the telemetry sink on, over the stage cache at
/// `<state>/cache` and the material sidecars at `<state>/baked`.
fn build(edit: Edit, state: &Path) -> Built {
    let dir = BuildDir::temp();
    let maps = dir.path().join("maps");
    std::fs::create_dir_all(&maps).expect("create maps directory");
    link_dev_textures(dir.path());
    let input = maps.join("progress-accounting.map");
    std::fs::write(&input, map(edit)).expect("write fixture map");
    let prl = dir.path().join("progress-accounting.prl");
    let sink = dir.path().join("telemetry.jsonl");
    let output = prl_build()
        .env("RUST_LOG", "info")
        .env(REACH_VERIFY_ENV, "0")
        .env(TELEMETRY_ENV, &sink)
        .arg(&input)
        .arg("-o")
        .arg(&prl)
        .args(["--no-tui", "--jobs", "6"])
        .args(["--sh-probe-spacing", "1", "--lightmap-density", "0.25"])
        .arg("--cache-dir")
        .arg(state.join("cache"))
        .arg("--baked-root")
        .arg(state.join("baked"))
        .output()
        .expect("spawn prl-build");
    let (stdout, stderr) = (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    );
    assert!(
        output.status.success(),
        "prl-build failed\n{stdout}{stderr}"
    );
    let events = std::fs::read_to_string(&sink)
        .expect("telemetry sink")
        .lines()
        .map(|line| Envelope::parse_line(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect();
    Built {
        _dir: dir,
        stdout,
        stderr,
        events,
    }
}

/// The base map built into a fresh stage cache and sidecar root.
fn base_cache() -> tempfile::TempDir {
    let state = tempfile::tempdir().expect("build state dir");
    build(Edit::default(), state.path());
    state
}

/// `edit` built over a copy of the base build's cache and sidecars.
fn warm(edit: Edit, state: &Path) -> Built {
    let copy = tempfile::tempdir().expect("build state copy");
    copy_dir(state, copy.path());
    build(edit, copy.path())
}

type Counts = (Option<u64>, Option<u64>, Option<u64>);
/// A stage's cost causes: lights, brushes, samples and rays re-traced.
type Causes = (Vec<String>, Vec<String>, u64, Option<u64>);

fn counts_of(value: &Value) -> Counts {
    (
        value["cached"].as_u64(),
        value["fresh"].as_u64(),
        value["total"].as_u64(),
    )
}

impl Built {
    /// Each stage's counts on its finish or skip event.
    fn finish_counts(&self) -> HashMap<String, Counts> {
        self.events
            .iter()
            .filter(|event| event.kind == Kind::BakeStage)
            .filter(|event| event.payload["transition"] != "begin")
            .map(|event| {
                (
                    event.payload["stage"].as_str().unwrap().to_owned(),
                    counts_of(&event.payload),
                )
            })
            .collect()
    }

    fn summary(&self) -> &Value {
        &self
            .events
            .iter()
            .find(|event| event.kind == Kind::BakeSummary)
            .expect("a summary event")
            .payload
    }

    /// Each stage row's counts in the summary event.
    fn summary_counts(&self) -> HashMap<String, Counts> {
        self.summary()["timings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["stage"] == true)
            .map(|row| (row["name"].as_str().unwrap().to_owned(), counts_of(row)))
            .collect()
    }

    /// The counts on the plain reporter's last line for `stage`.
    fn plain_counts(&self, stage: &str) -> Option<Counts> {
        let prefix = format!("  {stage}: ");
        let line = self
            .stderr
            .lines()
            .rev()
            .find(|line| line.starts_with(&prefix) && line.contains(" cached, "))?;
        let words: Vec<&str> = line.split_whitespace().collect();
        let at = |word: &str| {
            words
                .iter()
                .position(|w| *w == word)
                .unwrap_or_else(|| panic!("`{word}` in {line}"))
        };
        let number = |index: usize| words[index].trim_end_matches(',').parse::<u64>().ok();
        Some((
            number(at("cached,") - 1),
            number(at("fresh") - 1),
            number(at("of") + 1),
        ))
    }

    /// The summary's cost causes: per stage, (lights, brushes, samples, rays).
    fn causes(&self) -> HashMap<String, Causes> {
        let strings = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_owned())
                .collect()
        };
        self.summary()["cost_causes"]["stages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stage| {
                (
                    stage["stage"].as_str().unwrap().to_owned(),
                    (
                        strings(&stage["lights"]),
                        strings(&stage["brushes"]),
                        stage["samples"].as_u64().unwrap(),
                        stage["rays"].as_u64(),
                    ),
                )
            })
            .collect()
    }

    /// S6: every finish event's counts are the summary row's and the plain
    /// reporter's last line's; a stage without a total carries null counts
    /// and prints no counted line.
    fn assert_counts_agree(&self) {
        let finished = self.finish_counts();
        let rows = self.summary_counts();
        assert!(finished.len() > 20, "{finished:?}");
        for (stage, counts) in &finished {
            assert_eq!(rows.get(stage), Some(counts), "{stage}: summary row");
            match counts {
                (Some(cached), Some(fresh), Some(total)) => {
                    assert_eq!(cached + fresh, *total, "{stage}");
                    assert_eq!(self.plain_counts(stage), Some(*counts), "{stage}: plain");
                }
                (None, None, None) => assert_eq!(self.plain_counts(stage), None, "{stage}"),
                partial => panic!("{stage}: partly null counts {partial:?}"),
            }
        }
    }

    fn stage(&self, stage: &str) -> (u64, u64, u64) {
        match self.finish_counts().get(stage) {
            Some(&(Some(cached), Some(fresh), Some(total))) => (cached, fresh, total),
            other => panic!("{stage}: {other:?}"),
        }
    }
}

// S5 and S6 on a no-op rebuild: the lightmap, SH and cell visibility stages are
// fully cached, the Build Summary's totals name them, and every surface
// carries the same counts.
#[test]
fn a_no_op_reads_fully_cached_and_every_surface_agrees() {
    let cache = base_cache();
    let built = warm(Edit::default(), cache.path());
    built.assert_counts_agree();
    let cached_stages: Vec<&str> = built.summary()["fully_cached_stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    // Materials counts each world texture cached when its stored sidecar
    // served it.
    for stage in ["Lightmap Bake", "SH Bake", "Cell Visibility", "Materials"] {
        let (cached, fresh, total) = built.stage(stage);
        assert!(
            total > 0 && fresh == 0 && cached == total,
            "{stage}: {cached} cached, {fresh} fresh of {total}\n{}",
            built.stderr
        );
        assert!(cached_stages.contains(&stage), "{stage}: {cached_stages:?}");
    }
    assert!(built.stdout.contains("Fully cached: "), "{}", built.stdout);
    assert!(built.summary()["fresh_compute_ms"].as_f64().is_some());
    assert!(
        built.causes().is_empty(),
        "a no-op re-traces nothing: {:?}",
        built.causes()
    );
}

// S5, S6 and S8 on a crate move: the re-tracing stages read mostly cached,
// every surface agrees, and the cost causes name the crate's brush alone,
// with re-traced counts, and no light.
#[test]
fn a_crate_move_reads_mostly_cached_and_names_only_the_crate() {
    let cache = base_cache();
    let built = warm(
        Edit {
            crate_raised: true,
            ..Edit::default()
        },
        cache.path(),
    );
    built.assert_counts_agree();
    for stage in ["Lightmap Bake", "SH Bake"] {
        let (cached, fresh, _) = built.stage(stage);
        assert!(
            fresh > 0 && cached > fresh,
            "{stage}: {cached} cached, {fresh} fresh"
        );
    }
    let crate_label = format!("entity 0 'worldspawn' brush {CRATE_BRUSH}");
    let causes = built.causes();
    for stage in ["Lightmap Bake", "SH Bake"] {
        let (lights, brushes, samples, _) = causes
            .get(stage)
            .unwrap_or_else(|| panic!("{stage} named a cause: {causes:?}"));
        assert_eq!(
            brushes,
            std::slice::from_ref(&crate_label),
            "{stage}: {causes:?}"
        );
        assert!(lights.is_empty(), "{stage}: {causes:?}");
        assert!(*samples > 0, "{stage}");
    }
    assert!(
        built
            .stdout
            .contains(&format!("    changed brush: {crate_label}")),
        "{}",
        built.stdout
    );
}

// S8 on a light move: the moved light alone is named, with re-traced
// counts, and no brush.
#[test]
fn a_light_move_names_only_that_light() {
    let cache = base_cache();
    let built = warm(
        Edit {
            light_b_moved: true,
            ..Edit::default()
        },
        cache.path(),
    );
    built.assert_counts_agree();
    let causes = built.causes();
    let lightmap = causes.get("Lightmap Bake").expect("the lightmap re-traced");
    assert_eq!(lightmap.0.len(), 1, "{causes:?}");
    let moved = &lightmap.0[0];
    assert!(
        moved.contains(&format!("origin \"{ROOM_B} 32 192\"")),
        "the moved light by its entity: {moved}"
    );
    for (stage, (lights, brushes, samples, _)) in &causes {
        assert_eq!(lights, std::slice::from_ref(moved), "{stage}: {causes:?}");
        assert!(brushes.is_empty(), "{stage}: {causes:?}");
        assert!(*samples > 0, "{stage}");
    }
}
