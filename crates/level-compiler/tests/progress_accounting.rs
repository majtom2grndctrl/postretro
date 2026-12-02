//! Progress accounting and cost causes through the binary, on two sealed rooms each lit by
//! one static light, a crate floating in room A. A no-op rebuild and a crate move read
//! mostly cached; the plain reporter's lines, the Build Summary's rows and the telemetry
//! finish events carry the same counts (S5, S6). A moved light, and a retextured crate top
//! (a one-brush edit that moves no BSP split), are each named alone as the cause of the
//! re-tracing stages, with their re-traced counts (S8). The crate move moves a split, so it
//! names the re-partition and the light it bakes whole beside the crate (L3, L3b).
//! See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

mod mover_cache_support;
mod prl_build_support;

use std::collections::HashMap;
use std::path::Path;

use postretro_telemetry::{Envelope, Kind, TELEMETRY_ENV};
use serde_json::Value;

use mover_cache_support::{RETEXTURE, box_brush, box_brush_textured, light};
use prl_build_support::{BuildDir, REACH_VERIFY_ENV, copy_dir, link_dev_textures, prl_build};

/// Room B's offset along x from room A, in map units: past either light's
/// reach.
const ROOM_B: i32 = 1024;

#[derive(Clone, Copy, Default)]
struct Edit {
    /// The crate raised 32 u.
    crate_raised: bool,
    /// The crate's top retextured: every plane stays, so no split moves.
    crate_retextured: bool,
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
    let (crate_min, crate_max) = ([-160, -32, 64 + lift], [-96, 32, 128 + lift]);
    world.push(if edit.crate_retextured {
        box_brush_textured(crate_min, crate_max, 1, RETEXTURE)
    } else {
        box_brush(crate_min, crate_max, 1)
    });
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

/// A count as the reporters print it: SI with three significant digits,
/// exact below 1,000, rounded half up with the carry (a test oracle beside
/// the compiler's own formatter).
fn si(count: u64) -> String {
    if count < 1_000 {
        return count.to_string();
    }
    let count = u128::from(count);
    let mut dropped = 1;
    let scaled = loop {
        let divisor = 10u128.pow(dropped);
        let scaled = count / divisor + u128::from(count % divisor >= divisor / 2);
        if scaled < 1_000 {
            break scaled;
        }
        dropped += 1;
    };
    let group = dropped.div_ceil(3);
    let decimals = group * 3 - dropped;
    let prefix = ['k', 'M', 'G', 'T', 'P', 'E'][group as usize - 1];
    let unit = 10u128.pow(decimals);
    match decimals {
        0 => format!("{scaled}{prefix}"),
        _ => format!(
            "{}.{:0width$}{prefix}",
            scaled / unit,
            scaled % unit,
            width = decimals as usize
        ),
    }
}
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

    /// The count tokens on the plain reporter's last counted line for
    /// `stage`, as printed (SI).
    fn plain_counts(&self, stage: &str) -> Option<[String; 3]> {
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
        let token = |index: usize| words[index].trim_end_matches(',').to_owned();
        Some([
            token(at("cached,") - 1),
            token(at("fresh") - 1),
            token(at("of") + 1),
        ])
    }

    /// The Build Summary's row for `stage`.
    fn summary_row(&self, stage: &str) -> &str {
        let prefix = format!("  {stage} ");
        self.stdout
            .lines()
            .skip_while(|line| *line != "Build Summary:")
            .find(|line| line.starts_with(&prefix))
            .unwrap_or_else(|| panic!("a summary row for {stage}\n{}", self.stdout))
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

    /// A stage's `baked whole:` lines as the Build Summary prints them, from
    /// the summary event's raw `baked_whole` rows (L3b): each reach the
    /// stage baked whole, past the dense-change threshold with its share or
    /// for a flipped embedded-emitter flag.
    fn baked_whole_lines(&self, stage: &str) -> Vec<String> {
        let row = self.summary()["cost_causes"]["stages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["stage"] == stage)
            .unwrap_or_else(|| panic!("{stage} has a cost row"));
        row["baked_whole"]
            .as_array()
            .unwrap()
            .iter()
            .map(|whole| {
                let name = whole["name"].as_str().unwrap();
                match whole["reason"].as_str().unwrap() {
                    "embedded_flip" => {
                        return format!("    baked whole: {name} (embedded-emitter flag flipped)");
                    }
                    reason => assert_eq!(reason, "dense_change", "{whole}"),
                }
                let (changed, total, percent) = (
                    whole["changed"].as_u64().unwrap(),
                    whole["total"].as_u64().unwrap(),
                    whole["percent"].as_u64().unwrap(),
                );
                assert!(changed <= total && changed > 0, "{whole}");
                let share = match whole["unit"].as_str().unwrap() {
                    "lightmap tiles" => {
                        format!("changed set reaches {percent}% of its lightmap tiles")
                    }
                    "map" => format!("changed set {percent}% of the map"),
                    unit => format!("changed set {percent}% of {unit}"),
                };
                format!("    baked whole: {name} ({share}, past the dense-change threshold)")
            })
            .collect()
    }

    /// A stage's re-partition from the summary event: re-cut faces, re-cut
    /// brushes and their labels.
    fn recut(&self, stage: &str) -> (u64, u64, Vec<String>) {
        let row = self.summary()["cost_causes"]["stages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["stage"] == stage)
            .unwrap_or_else(|| panic!("{stage} has a cost row"));
        let labels = row["recut_brush_labels"]
            .as_array()
            .map(|labels| {
                labels
                    .iter()
                    .map(|label| label.as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        (
            row["recut_faces"].as_u64().unwrap_or(0),
            row["recut_brushes"].as_u64().unwrap_or(0),
            labels,
        )
    }

    /// S6: every finish event's counts are the summary event row's, the
    /// plain reporter's last line's and the Build Summary row's, the text
    /// forms in SI; a zero total reads as nothing to do; a stage without a
    /// total carries null counts and prints no counted line.
    fn assert_counts_agree(&self) {
        let finished = self.finish_counts();
        let rows = self.summary_counts();
        assert!(finished.len() > 20, "{finished:?}");
        for (stage, counts) in &finished {
            assert_eq!(rows.get(stage), Some(counts), "{stage}: summary row");
            match counts {
                (Some(cached), Some(fresh), Some(total)) => {
                    assert_eq!(cached + fresh, *total, "{stage}");
                    let row = self.summary_row(stage);
                    if *total == 0 {
                        assert!(
                            self.stderr
                                .lines()
                                .any(|line| line == format!("  {stage}: nothing to do")),
                            "{stage}: nothing to do\n{}",
                            self.stderr
                        );
                        assert!(!row.contains("% cached"), "{stage}: {row}");
                        continue;
                    }
                    assert_eq!(
                        self.plain_counts(stage),
                        Some([si(*cached), si(*fresh), si(*total)]),
                        "{stage}: plain"
                    );
                    let share = format!(
                        "{:>3}% cached  {:>5} fresh of {}",
                        cached * 100 / total,
                        si(*fresh),
                        si(*total)
                    );
                    assert!(row.ends_with(&share), "{stage}: `{row}` ends `{share}`");
                }
                (None, None, None) => {
                    assert_eq!(self.plain_counts(stage), None, "{stage}");
                    assert!(!self.summary_row(stage).contains("% cached"), "{stage}");
                }
                partial => panic!("{stage}: partly null counts {partial:?}"),
            }
        }
        self.assert_totals_agree();
    }

    /// S7: the Build Summary's totals give the fresh compute time and the
    /// fully cached stages the summary event carries.
    fn assert_totals_agree(&self) {
        let summary = self.summary();
        let fresh_ms = summary["fresh_compute_ms"].as_f64().expect("fresh compute");
        let fresh_line = self
            .stdout
            .lines()
            .find(|line| line.starts_with("  Fresh compute "))
            .unwrap_or_else(|| panic!("a fresh compute line\n{}", self.stdout));
        let seconds: f64 = fresh_line
            .split_whitespace()
            .nth(2)
            .and_then(|token| token.strip_suffix('s'))
            .and_then(|token| token.parse().ok())
            .unwrap_or_else(|| panic!("seconds in `{fresh_line}`"));
        assert!(
            (seconds - fresh_ms / 1000.0).abs() <= 0.0051,
            "{fresh_line} against {fresh_ms} ms"
        );

        let cached: Vec<&str> = summary["fully_cached_stages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stage| stage.as_str().unwrap())
            .collect();
        let shown = match cached.len() {
            0 => "none".to_owned(),
            1..=5 => cached.join(", "),
            count => format!("{count} of "),
        };
        assert!(
            self.stdout.lines().any(|row| {
                row.strip_prefix("  Fully cached ")
                    .is_some_and(|rest| rest.trim_start().starts_with(&shown))
            }),
            "Fully cached {shown}\n{}",
            self.stdout
        );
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
    assert!(built.summary()["fresh_compute_ms"].as_f64().is_some());
    assert!(
        !built.stdout.contains("Re-traced because of:"),
        "a no-op prints no cost block\n{}",
        built.stdout
    );
    assert!(
        built.causes().is_empty(),
        "a no-op re-traces nothing: {:?}",
        built.causes()
    );
}

// S5, S6 and S8 on a crate move: the re-tracing stages read mostly cached,
// every surface agrees, and the cost causes name the crate's brush alone as
// changed, with re-traced counts, and no light. Lifting the crate moves a
// BSP split through room A's walls: the crate's own planes tie on score in
// room A's region, and the order-free splitter takes a horizontal one, so
// each stage also names a re-partition (L3), its face count as the
// telemetry carries it and only room A's unedited brushes. The re-cut
// covers most of room A's light's reach, so it bakes whole past the
// dense-change threshold and each stage names it with its share (L3b),
// the Build Summary line matching the telemetry's raw row.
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
    // The Build Summary's cost block: each stage's re-traced work in SI,
    // the lightmap counted in texels, the crate's brush named under it, and
    // no light.
    for stage in ["Lightmap Bake", "SH Bake"] {
        let (_, _, samples, rays) = &causes[stage];
        let noun = if stage == "Lightmap Bake" {
            "texels"
        } else {
            "samples"
        };
        let rays = rays.map_or_else(String::new, |rays| format!(" and {} rays", si(rays)));
        let heading = format!("  {stage}: {} {noun}{rays} re-traced", si(*samples));
        let block = cost_block(&built.stdout, &heading);
        let (recut_faces, recut_brushes, recut_labels) = built.recut(stage);
        // The lift re-cuts most of the small room around its one light, so
        // the light bakes whole past the dense-change threshold (L3b): the
        // block names it with its share, and still the crate and the
        // re-partition behind the cost.
        let mut expected = built.baked_whole_lines(stage);
        assert!(!expected.is_empty(), "{stage}: the lift is dense");
        expected.push(format!("    changed brush: {crate_label}"));
        assert!(recut_faces > 0, "{stage}: the lift re-partitions room A");
        let plural =
            |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        expected.push(format!(
            "    re-partition: {} re-cut (in {} unedited {})",
            plural(recut_faces, "face", "faces"),
            recut_brushes,
            if recut_brushes == 1 {
                "brush"
            } else {
                "brushes"
            }
        ));
        expected.extend(
            recut_labels
                .iter()
                .take(5)
                .map(|label| format!("      re-cut brush: {label}")),
        );
        if recut_labels.len() > 5 {
            expected.push(format!("      and {} more", recut_labels.len() - 5));
        }
        let room_a: Vec<String> = (0..6)
            .map(|brush| format!("entity 0 'worldspawn' brush {brush}"))
            .collect();
        assert!(
            recut_labels.iter().all(|label| room_a.contains(label)),
            "{stage}: only room A's brushes re-cut: {recut_labels:?}"
        );
        assert_eq!(recut_labels.len() as u64, recut_brushes, "{stage}");
        assert_eq!(block, expected, "{}", built.stdout);
    }
    assert!(!built.stdout.contains("changed light:"), "{}", built.stdout);
}

/// The lines under `heading` in the Build Summary's cost block, up to the
/// next stage's heading or the block's end.
fn cost_block(stdout: &str, heading: &str) -> Vec<String> {
    let mut lines = stdout
        .lines()
        .skip_while(|line| *line != "Re-traced because of:")
        .skip_while(|line| *line != heading);
    assert_eq!(lines.next(), Some(heading), "`{heading}` in\n{stdout}");
    lines
        .take_while(|line| line.starts_with("    "))
        .map(str::to_owned)
        .collect()
}

// S8 on a one-brush edit that moves no BSP split: retexturing the crate's top
// keeps every brush plane, so the splitter sees the same candidates and no
// face re-cuts. Each re-tracing stage names the crate's brush alone, with
// its re-traced work, and no light, no re-partition and nothing baked whole.
#[test]
fn a_crate_retexture_moves_no_split_and_names_only_the_crate() {
    let cache = base_cache();
    let built = warm(
        Edit {
            crate_retextured: true,
            ..Edit::default()
        },
        cache.path(),
    );
    built.assert_counts_agree();
    let crate_label = format!("entity 0 'worldspawn' brush {CRATE_BRUSH}");
    let causes = built.causes();
    for stage in ["Lightmap Bake", "SH Bake"] {
        let (lights, brushes, samples, rays) = causes
            .get(stage)
            .unwrap_or_else(|| panic!("{stage} named a cause: {causes:?}"));
        assert_eq!(
            brushes,
            std::slice::from_ref(&crate_label),
            "{stage}: {causes:?}"
        );
        assert!(lights.is_empty(), "{stage}: {causes:?}");
        assert!(*samples > 0, "{stage}");
        assert_eq!(
            built.recut(stage),
            (0, 0, Vec::new()),
            "{stage}: no split moved"
        );
        assert!(
            built.baked_whole_lines(stage).is_empty(),
            "{stage}: nothing baked whole"
        );
        let noun = if stage == "Lightmap Bake" {
            "texels"
        } else {
            "samples"
        };
        let rays = rays.map_or_else(String::new, |rays| format!(" and {} rays", si(rays)));
        let heading = format!("  {stage}: {} {noun}{rays} re-traced", si(*samples));
        assert_eq!(
            cost_block(&built.stdout, &heading),
            [format!("    changed brush: {crate_label}")],
            "{}",
            built.stdout
        );
    }
    assert_eq!(causes.len(), 2, "{causes:?}");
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
    // The Build Summary names the moved light under each re-tracing
    // stage, and no brush.
    let named = built
        .stdout
        .lines()
        .filter(|line| *line == format!("    changed light: {moved}"))
        .count();
    assert_eq!(named, causes.len(), "{}", built.stdout);
    assert!(!built.stdout.contains("changed brush:"), "{}", built.stdout);
}
