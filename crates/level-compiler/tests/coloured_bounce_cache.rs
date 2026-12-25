//! PNG edits, sidecar reuse, stage-cache contents and material-stage ordering
//! through the real compiler CLI.
//! See: context/lib/build_pipeline.md §Compiler pipeline, §Build Cache

mod coloured_bounce_support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use coloured_bounce_support::fixtures;
use coloured_bounce_support::{
    Bake, DELTA_START, FOUR_SHADOW_SAMPLES, Fixture, Run, SH_START, TAIL_START,
    TEXTURE_VALIDATION_START, cache_tally, corrupt_pixels, current_compiler, grey_compiler,
    sidecars, write_png,
};

/// Info, which carries each memo's hit and miss lines. The delta cache's
/// per-entry lines stay debug: its summary line counts the same entries, so
/// reading both would count each twice. The lightmap stage's debug line
/// counts the inert verdicts it filed.
const TALLY_LOG: &str = "info,prl_build::pipeline::lightmap_stage=debug";
const LABEL: &str = "room";

/// Every stage that logs a `hit` or `miss` line per entry for the red-wall
/// room. Coloured bounce added none; the SH base's patch layers and gathered
/// volume have since replaced its grouped entries, the colour-blind direct
/// delta bakes (ids 41 and 45) gained per-light memos, id 35 its section
/// memo, the SH analysis span its memo, reflection capture a placement memo,
/// and the class pass its diffuse alphas. The cell residency set is absent:
/// the room is one cell with no portals, so that stage omits id 51 before it
/// reads or writes the cache.
/// Entry kinds without a line of their own are counted by
/// [`summarised_writes`].
const CACHED_STAGES: [&str; 20] = [
    "animated_billboard_direct_scatter",
    "animated_direct_sh_delta_light",
    "animated_lm_weight_maps",
    "billboard_direct_scatter",
    "cell_visibility",
    "chunk_light_list",
    "diffuse_alpha",
    "direct_sh_delta_light",
    "direct_sh_section",
    "direct_sh_volume",
    "indirect_delta_sh_subblock",
    "lightmap_layer",
    "lightmap_section",
    "navmesh",
    PLACEMENT,
    "reflection_probes",
    "sh_analysis",
    "sh_base_volume",
    "sh_patch_layer",
    "shadowmask_atlas",
];

/// The reflection-probe placement memo: one entry per build, whose hit line
/// counts the probes it replays rather than entries.
const PLACEMENT: &str = "reflection_probe_placement";

/// The stages whose keys fold the material table: the SH base's gathered
/// volume and per-light patch layers, and the indirect deltas.
const SH_STAGES: [&str; 3] = [
    "sh_base_volume",
    "sh_patch_layer",
    "indirect_delta_sh_subblock",
];

/// A gathered-volume hit reads no patch layer: it stands in for them all.
fn served_by_volume(bake: &Bake, stage: &str) -> bool {
    stage == "sh_patch_layer" && tally(&bake.log, "sh_base_volume") == (1, 0)
}

fn cache_dir(fixture: &Fixture) -> PathBuf {
    fixture.root().join("cache")
}

fn run_with(fixture: &Fixture, compiler: &Path, cache: bool, workers: u32, extra: &[&str]) -> Run {
    let workers = workers.to_string();
    let cache_dir = cache_dir(fixture).to_string_lossy().into_owned();
    let mut flags = vec!["--jobs", workers.as_str()];
    flags.extend(FOUR_SHADOW_SAMPLES);
    if cache {
        flags.extend(["--cache-dir", cache_dir.as_str()]);
    } else {
        flags.push("--no-cache");
    }
    flags.extend(extra);
    fixture.run(compiler, LABEL, TALLY_LOG, &flags)
}

/// The current compiler with the SH bodies kept (`--whole-load-sh`). A build
/// that writes id 50 otherwise omits the bodies of ids 27 and 34, which
/// [`lighting`] compares, and every bounce assertion would hold vacuously.
fn run(fixture: &Fixture, cache: bool, workers: u32, extra: &[&str]) -> Run {
    let mut flags = vec!["--whole-load-sh"];
    flags.extend(extra);
    run_with(fixture, &current_compiler(), cache, workers, &flags)
}

fn bake(fixture: &Fixture, cache: bool, workers: u32) -> Bake {
    run(fixture, cache, workers, &[]).into_bake()
}

/// The bounce-bearing sections: base SH (34) and indirect deltas (27).
fn lighting(bake: &Bake) -> BTreeMap<u32, Vec<u8>> {
    bake.required(&[34, 27])
}

fn tally(log: &str, stage: &str) -> (usize, usize) {
    cache_tally(log).get(stage).copied().unwrap_or_default()
}

fn all_miss(bake: &Bake, totals: Option<&Bake>) {
    for stage in SH_STAGES {
        let (hits, misses) = tally(&bake.log, stage);
        assert!(
            hits == 0 && misses > 0,
            "{stage} must rebake every entry:\n{}",
            bake.log
        );
        // A previous build the gathered volume served counted no layer.
        if let Some(previous) = totals.filter(|previous| !served_by_volume(previous, stage)) {
            let (old_hits, old_misses) = tally(&previous.log, stage);
            assert_eq!(
                misses,
                old_hits + old_misses,
                "{stage} entry count stays fixed"
            );
        }
    }
}

fn all_hit(bake: &Bake, previous: &Bake) {
    for stage in SH_STAGES {
        if served_by_volume(bake, stage) {
            assert_eq!(tally(&bake.log, stage), (0, 0), "{stage}:\n{}", bake.log);
            continue;
        }
        let (hits, misses) = tally(&bake.log, stage);
        let (old_hits, old_misses) = tally(&previous.log, stage);
        assert!(
            hits > 0 && misses == 0,
            "{stage} must reuse every entry:\n{}",
            bake.log
        );
        if !served_by_volume(previous, stage) {
            assert_eq!(
                hits,
                old_hits + old_misses,
                "{stage} entry count stays fixed"
            );
        }
    }
}

/// The directories a build may add beside its entries: the prune's per-map
/// use `records/`, the identity `baselines/` a miss diffs against, the SH
/// `ray-records/` chunks and their refs, and the reflection capture's
/// per-probe parts in `reflection-probes/`. None holds a stage entry.
const CACHE_SUBDIRECTORIES: [&str; 4] =
    ["records", "baselines", "ray-records", "reflection-probes"];

/// Top-level cache entries by file name. Entries are content digests.
fn cache_entries(dir: &Path) -> BTreeSet<String> {
    let mut entries = BTreeSet::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().unwrap().is_dir() {
            assert!(
                CACHE_SUBDIRECTORIES.contains(&name.as_str()),
                "unexpected cache subdirectory {name}"
            );
            continue;
        }
        assert!(
            name.len() == 64 && name.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "cache holds only digest-named stage entries, found {name}"
        );
        entries.insert(name);
    }
    entries
}

/// [`cache_tally`] with each placement line counted as the one entry it
/// reads or writes.
fn entry_tally(log: &str) -> BTreeMap<String, (usize, usize)> {
    let mut tally = cache_tally(log);
    let lines = |outcome: &str| {
        let line = format!("[cache] {PLACEMENT} {outcome}");
        log.lines().filter(|logged| logged.contains(&line)).count()
    };
    let (hits, misses) = (lines("hit"), lines("miss"));
    tally.remove(PLACEMENT);
    if hits + misses > 0 {
        tally.insert(PLACEMENT.to_owned(), (hits, misses));
    }
    tally
}

/// `M` of `H of M ...`, less `H`: what a memo's summary line says missed.
fn missed_of(counts: &str) -> usize {
    let mut words = counts.split_whitespace();
    let hits: usize = words
        .next()
        .and_then(|word| word.parse().ok())
        .expect("a hit count");
    assert_eq!(words.next(), Some("of"), "{counts}");
    let probed: usize = words
        .next()
        .and_then(|word| word.parse().ok())
        .expect("a probed count");
    probed - hits
}

/// The count right before `marker` in `text`.
fn count_before(text: &str, marker: &str) -> usize {
    text.split_once(marker)
        .and_then(|(head, _)| head.rsplit(' ').next())
        .and_then(|word| word.parse().ok())
        .unwrap_or_else(|| panic!("a count before {marker:?} in {text:?}"))
}

/// Entries a build writes with no per-entry `hit` or `miss` line, by kind:
/// each memo's summary line counts what it missed, and so wrote; each record
/// is one entry per build that files it. Every kind of entry the build writes
/// is either here or in [`CACHED_STAGES`]; a new kind is one neither counts.
fn summarised_writes(
    log: &str,
    tally: &BTreeMap<String, (usize, usize)>,
) -> BTreeMap<&'static str, usize> {
    let mut writes: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut add = |kind: &'static str, count: usize| *writes.entry(kind).or_default() += count;
    for line in log.lines() {
        let Some((_, rest)) = line.split_once("[cache] ") else {
            continue;
        };
        if let Some(rest) = rest.strip_prefix("sh_ray_chunk: ") {
            add("sh_ray_chunk", count_before(rest, " entries written"));
        } else if let Some(rest) = rest.strip_prefix("sh_ray_records: ") {
            // A build that keeps or prices records files one manifest; a
            // volume hit files none.
            if !rest.starts_with("volume hit") {
                add("sh_ray_records", 1);
            }
        } else if let Some(rest) = rest.strip_prefix("lightmap block memo: ") {
            add("lightmap_block", missed_of(rest));
        } else if let Some(rest) = rest.strip_prefix("lightmap layer encode: ") {
            add("lightmap_layer_encode", missed_of(rest));
        } else if let Some(filed) = rest
            .strip_prefix("lightmap inert verdict: ")
            .and_then(|rest| rest.strip_suffix(" filed"))
        {
            add(
                "lightmap_inert_verdict",
                filed.parse().expect("a filed verdict count"),
            );
        } else if let Some(rest) = rest.strip_prefix("shadowmask layer: ") {
            add("shadowmask_layer", missed_of(rest));
        } else if let Some(rest) = rest.strip_prefix("shadowmask cut estimate: ") {
            add("shadowmask_cut_estimate", missed_of(rest));
        } else if let Some(rest) = rest.strip_prefix("animated_lm_weight_map_entry ") {
            // The total; each light's own line repeats its share of it.
            if !rest.starts_with("light ") {
                add("animated_lm_weight_map_entry", count_before(rest, " baked"));
            }
        } else if let Some(rest) = rest.strip_prefix("cluster_sh_payload_chunk ") {
            add("cluster_sh_payload_chunk", count_before(rest, " encoded"));
        }
    }
    // A gathered volume that misses files its bake time beside it.
    add(
        "sh_base_bake_time",
        tally.get("sh_base_volume").map_or(0, |&(_, misses)| misses),
    );
    // The room's one static light files its lightmap directory.
    add("lightmap_light", 1);
    // A successful cached build files its brush record.
    add("brush_sources", 1);
    writes
}

#[test]
#[ignore = "focused cold-bake/material-cache integration gate"]
fn mean_edits_rekey_every_sh_entry_but_auxiliary_and_fluid_edits_hit() {
    let fixture = Fixture::red_wall();
    let first = bake(&fixture, true, 1);
    all_miss(&first, None);
    let warm = bake(&fixture, true, 1);
    all_hit(&warm, &first);
    assert_eq!(lighting(&first), lighting(&warm));
    assert_eq!(first.sidecars, warm.sidecars);

    // One 255→254 red texel out of 256 leaves the 8-bit mean at 255.
    write_png(&fixture.texture("red"), |i| {
        [if i == 0 { 254 } else { 255 }, 0, 0, 255]
    });
    let tiny = bake(&fixture, true, 1);
    all_hit(&tiny, &warm);
    assert_eq!(lighting(&tiny), lighting(&warm));
    assert_ne!(
        tiny.sidecars, warm.sidecars,
        "changed source still produces a new sidecar"
    );

    for (name, colour) in [
        ("red_n", [128, 128, 255, 255]),
        ("red_s", [64; 4]),
        ("water", [127, 80, 20, 255]),
    ] {
        write_png(&fixture.texture(name), |_| colour);
        let edited = bake(&fixture, true, 2);
        all_hit(&edited, &tiny);
        assert_eq!(
            lighting(&edited),
            lighting(&tiny),
            "{name} does not affect static-world bounce"
        );
    }
    // A regional repaint moves the mean, so every SH base and indirect entry misses.
    write_png(&fixture.texture("red"), |i| {
        if i < 128 {
            [0, 0, 255, 255]
        } else {
            [255, 0, 0, 255]
        }
    });
    let repainted = bake(&fixture, true, 2);
    all_miss(&repainted, Some(&tiny));
    for id in [34, 27] {
        assert_ne!(
            repainted.sections[&id], tiny.sections[&id],
            "mean repaint must change id {id}"
        );
    }
    let repeated = bake(&fixture, true, 1);
    all_hit(&repeated, &repainted);
    assert_eq!(lighting(&repainted), lighting(&repeated));
}

#[test]
#[ignore = "focused cold-bake/glow-cache integration gate"]
fn glow_mask_changes_rekey_but_nonzero_emissive_intensity_changes_hit() {
    let fixture = Fixture::red_wall();
    fixture.edit_map(|map| map.replace("bounce/red", "bounce/glow_panel"));
    write_png(&fixture.texture("glow_panel"), |i| {
        if i < 128 { [255; 4] } else { [64, 16, 16, 255] }
    });
    write_png(&fixture.texture("glow_panel_e"), |i| {
        if i < 128 {
            [1, 0, 0, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    let first = bake(&fixture, true, 1);
    all_miss(&first, None);
    write_png(&fixture.texture("glow_panel_e"), |i| {
        if i < 128 {
            [255, 120, 20, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    let brighter = bake(&fixture, true, 2);
    all_hit(&brighter, &first);
    assert_eq!(lighting(&first), lighting(&brighter));
    assert_ne!(first.sidecars, brighter.sidecars);
    // One extra marked dark texel leaves the retained constant colour unchanged.
    write_png(&fixture.texture("glow_panel_e"), |i| {
        if i <= 128 {
            [255, 120, 20, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    let unchanged_mean = bake(&fixture, true, 1);
    all_hit(&unchanged_mean, &brighter);
    assert_eq!(lighting(&brighter), lighting(&unchanged_mean));
    write_png(&fixture.texture("glow_panel_e"), |_| [0, 0, 0, 255]);
    let unmasked = bake(&fixture, true, 1);
    all_miss(&unmasked, Some(&first));
    assert_ne!(unmasked.sections[&27], first.sections[&27]);
}

/// Id 60's records, by texture name.
fn emissive_strengths(bake: &Bake) -> BTreeMap<String, f32> {
    let section = postretro_level_format::emissive::EmissiveSection::from_bytes(
        bake.section(postretro_level_format::SectionId::Emissive),
    )
    .unwrap();
    bake.names()
        .into_iter()
        .zip(section.textures.iter().map(|texture| texture.strength))
        .collect()
}

/// Every cached stage but reflection capture reuses every entry, and
/// reflection capture misses: the build re-ran only what reads strength.
fn only_capture_misses(bake: &Bake, case: &str) {
    assert_eq!(
        tally(&bake.log, "reflection_probes"),
        (0, 1),
        "{case}: reflection capture must miss:\n{}",
        bake.log
    );
    for (stage, (_, misses)) in cache_tally(&bake.log) {
        if stage == "reflection_probes" {
            assert!(
                misses > 0,
                "{case}: reflection capture must miss:\n{}",
                bake.log
            );
        } else {
            assert_eq!(misses, 0, "{case}: {stage} must stay warm:\n{}", bake.log);
        }
    }
}

// Acceptance A1d and pin P53: a strength edit on a texture a static-world face
// shows re-runs only reflection capture and id 60; lightmap, SH and `.prm`
// caches stay warm, and `emissive = 0` leaves the bounce mean (and so every
// SH key) where it was. A syntax error after a good build reads defaults and
// no earlier strength survives the warm cache.
#[test]
#[ignore = "focused materials.toml strength warm/cold cache gate"]
fn strength_edits_miss_only_reflection_capture_and_a_syntax_error_reads_defaults() {
    let mut fixture = Fixture::red_wall();
    // Tallies the lightmap stages' own cache lines too.
    fixture.reach_verify = false;
    write_png(&fixture.texture("red_e"), |i| {
        if i < 128 {
            [255, 128, 0, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    let toml = fixture.root().join("materials.toml");
    std::fs::write(&toml, "[\"bounce/red\"]\nemissive = 4\n").unwrap();
    let first = bake(&fixture, true, 1);
    assert_eq!(emissive_strengths(&first)["bounce/red"], 4.0);
    assert_eq!(emissive_strengths(&first)["bounce/white"], 0.0);

    for (strength, case) in [(2.0, "edited strength"), (0.0, "emissive = 0")] {
        std::fs::write(&toml, format!("[\"bounce/red\"]\nemissive = {strength}\n")).unwrap();
        let edited = bake(&fixture, true, 1);
        only_capture_misses(&edited, case);
        all_hit(&edited, &first);
        assert_eq!(lighting(&edited), lighting(&first), "{case}");
        assert_eq!(
            edited.sidecars, first.sidecars,
            "{case}: .prm sidecars reused"
        );
        assert_eq!(
            emissive_strengths(&edited)["bounce/red"],
            strength,
            "{case}"
        );
        assert_ne!(
            edited.section(postretro_level_format::SectionId::Emissive),
            first.section(postretro_level_format::SectionId::Emissive),
            "{case}: id 60 is rewritten"
        );
    }

    std::fs::write(&toml, "[\"bounce/red\"\nemissive = 4\n").unwrap();
    let broken = bake(&fixture, true, 1);
    assert!(
        broken
            .log
            .contains(&format!("{}:1: syntax error:", toml.display())),
        "the syntax error names file and line:\n{}",
        broken.log
    );
    only_capture_misses(&broken, "syntax error");
    all_hit(&broken, &first);
    assert_eq!(
        emissive_strengths(&broken)["bounce/red"],
        1.0,
        "every texture reads its default; no earlier strength survives"
    );
}

#[test]
#[ignore = "focused sidecar/cache/worker determinism gate"]
fn sidecar_reuse_and_rebake_preserve_bytes_with_and_without_stage_cache() {
    let mut cold_reference = None;
    for cache in [false, true] {
        let fixture = Fixture::red_wall();
        let first = bake(&fixture, cache, 1);
        assert!(!first.sidecars.is_empty());
        let reused = bake(&fixture, cache, 2);
        assert_eq!(
            lighting(&first),
            lighting(&reused),
            "sidecars reused with stage cache {cache}"
        );
        assert_eq!(first.sidecars, reused.sidecars);
        if cache {
            all_miss(&first, None);
            all_hit(&reused, &first);
        } else {
            for stage in SH_STAGES {
                assert_eq!(
                    tally(&first.log, stage),
                    (0, 0),
                    "no-cache builds construct no stage cache key"
                );
            }
        }
        std::fs::remove_dir_all(fixture.materials(LABEL)).unwrap();
        let rebuilt = bake(&fixture, cache, 2);
        assert_eq!(
            lighting(&first),
            lighting(&rebuilt),
            "rebuilt sidecars retain lighting bytes"
        );
        assert_eq!(
            first.sidecars, rebuilt.sidecars,
            "sidecar format and bytes stay fixed"
        );
        if cache {
            all_hit(&rebuilt, &reused);
            let cold: &Bake = cold_reference.as_ref().unwrap();
            assert_eq!(
                rebuilt.sections[&27], cold.sections[&27],
                "warm indirect deltas are exact"
            );
            assert_eq!(
                rebuilt.sections[&34], cold.sections[&34],
                "warm id 34 bakes the cold bytes"
            );
            // Warm sidecars must also work when the stage cache is empty.
            std::fs::remove_dir_all(cache_dir(&fixture)).unwrap();
            let empty_cache = bake(&fixture, true, 2);
            all_miss(&empty_cache, Some(&first));
            assert_eq!(lighting(&empty_cache), lighting(&first));
            assert_eq!(empty_cache.sidecars, first.sidecars);
            // A rejected sidecar is regenerated before a populated SH cache hits.
            let name = empty_cache.sidecars.keys().next().unwrap();
            std::fs::write(fixture.materials(LABEL).join(name), b"truncated prm").unwrap();
            let repaired = bake(&fixture, true, 1);
            all_hit(&repaired, &empty_cache);
            assert_eq!(lighting(&repaired), lighting(&first));
            assert_eq!(repaired.sidecars, first.sidecars);
        } else {
            cold_reference = Some(first);
        }
    }
}

// The build writes no cache entry for means: every entry a cold build writes
// belongs to one logged miss of a known stage (`CACHED_STAGES`), or to a
// write a known memo's summary line or a known record accounts for
// (`summarised_writes`), and a warm build reads every known stage's entries
// and writes nothing new.
#[test]
#[ignore = "focused cold/warm stage-cache contents gate"]
fn cold_and_warm_builds_cache_entries_only_for_pre_change_stages() {
    let mut fixture = Fixture::red_wall();
    // Tallies every stage's cache lines, the lightmap ones included.
    fixture.reach_verify = false;
    // `-v` logs the lightmap layer partitions' own cache lines.
    let cold = run(&fixture, true, 1, &["-v"]).into_bake();
    let cold_tally = entry_tally(&cold.log);
    assert_eq!(
        cold_tally.keys().map(String::as_str).collect::<Vec<_>>(),
        CACHED_STAGES,
        "cold build caches exactly the known stages:\n{}",
        cold.log
    );
    for (stage, (hits, _)) in &cold_tally {
        assert_eq!(*hits, 0, "{stage} has nothing to hit in a fresh cache");
    }
    let cold_entries = cache_entries(&cache_dir(&fixture));
    // Reflection capture files its per-probe parts under `reflection-probes/`,
    // not as top-level entries.
    let cold_misses: usize = cold_tally
        .iter()
        .filter(|(stage, _)| stage.as_str() != "reflection_probes")
        .map(|(_, (_, misses))| misses)
        .sum();
    let summarised = summarised_writes(&cold.log, &cold_tally);
    assert_eq!(
        cold_entries.len(),
        cold_misses + summarised.values().sum::<usize>(),
        "one entry per known stage miss and per summarised write, and no other \
         entry: {cold_misses} stage misses, summarised {summarised:?}\n{}",
        cold.log
    );

    let warm = run(&fixture, true, 1, &["-v"]).into_bake();
    let warm_tally = entry_tally(&warm.log);
    for (stage, (hits, misses)) in &warm_tally {
        assert!(
            CACHED_STAGES.contains(&stage.as_str()),
            "warm build reads an unknown stage {stage}"
        );
        assert_eq!(*misses, 0, "{stage} must be warm:\n{}", warm.log);
        assert_eq!(*hits, cold_tally[stage].1, "{stage} reads every entry");
    }
    for stage in CACHED_STAGES {
        // A lightmap section hit serves the layer without reading partitions,
        // a gathered-volume hit the SH base's patch layers, and a direct SH
        // section hit its per-light entries.
        if !["lightmap_layer", "sh_patch_layer", "direct_sh_volume"].contains(&stage) {
            assert!(warm_tally.contains_key(stage), "{stage} must be read warm");
        }
    }
    assert_eq!(
        cache_entries(&cache_dir(&fixture)),
        cold_entries,
        "a warm build writes no entry"
    );
    assert_eq!(lighting(&cold), lighting(&warm));
}

/// One-shot pre-change oracle: a stage cache the saved pre-colour compiler
/// wrote serves no SH base entry and misses every indirect delta entry,
/// while the stages coloured bounce left alone hit that same cache. A fresh
/// cache holds the pre-colour build's entries, with the SH base's layers and
/// gathered volume in place of its probe groups.
#[test]
#[ignore = "one-shot pre-change oracle: needs POSTRETRO_GREY_PRL_BUILD"]
fn pre_colour_stage_cache_misses_both_sh_stages_while_unchanged_stages_hit() {
    let Some(grey) =
        grey_compiler("pre_colour_stage_cache_misses_both_sh_stages_while_unchanged_stages_hit")
    else {
        return;
    };
    let mut fixture = Fixture::red_wall();
    // Every stage colour left alone, the lightmap ones included, must hit.
    fixture.reach_verify = false;
    let old = run_with(&fixture, &grey, true, 1, &[]).into_bake();
    let old_entries = cache_entries(&cache_dir(&fixture));
    let (_, old_groups) = tally(&old.log, "sh_group");
    assert!(old_groups > 0, "pre-colour build cached SH groups");

    let current = bake(&fixture, true, 1);
    let current_tally = cache_tally(&current.log);
    // The grouped entries are not read at all: the SH base's patch layers
    // and gathered volume replaced them, under their own stage ids.
    assert_eq!(tally(&current.log, "sh_group"), (0, 0));
    assert_eq!(
        tally(&current.log, "sh_base_volume"),
        (0, 1),
        "the gathered volume misses"
    );
    let (layer_hits, layer_misses) = tally(&current.log, "sh_patch_layer");
    assert!(
        layer_hits == 0 && layer_misses > 0,
        "every patch layer misses:\n{}",
        current.log
    );
    let (delta_hits, delta_misses) = tally(&current.log, "indirect_delta_sh_subblock");
    assert!(
        delta_hits == 0 && delta_misses > 0,
        "every pre-colour indirect delta entry misses:\n{}",
        current.log
    );
    // Reflection captures key on the SH bytes, so they follow SH; every other
    // cached stage must find the pre-colour entry, proving the cache was read.
    for (stage, (hits, misses)) in &current_tally {
        if SH_STAGES.contains(&stage.as_str()) || stage == "reflection_probes" {
            continue;
        }
        assert!(
            *hits > 0 && *misses == 0,
            "{stage} is unchanged by colour and must hit the old cache"
        );
    }
    assert!(current_tally.len() > SH_STAGES.len() + 1);

    let fresh = Fixture::red_wall();
    run(&fresh, true, 1, &[]).into_bake();
    assert_eq!(
        cache_entries(&cache_dir(&fresh)).len(),
        old_entries.len() - old_groups + layer_misses + 1,
        "coloured bounce caches no entry the pre-colour build did not, beyond \
         the SH base's layers and volume in place of its groups"
    );
}

#[test]
#[ignore = "focused compiler refusal-before-materials gate"]
fn budget_and_invalid_animation_fail_before_corrupt_world_texture_is_read() {
    let fixture = Fixture::red_wall();
    corrupt_pixels(&fixture.texture("red"));
    let refused = run(&fixture, false, 1, &["--working-set-max-size", "0"]);
    let log = &refused.log;
    assert!(!refused.succeeded());
    // A zero budget fails both SH gates; the cheaper prediction refuses by
    // its own name.
    assert!(
        log.contains("SH base working-set gate refused before patch shading")
            || log.contains("SH delta working-set gate refused before dense baking"),
        "{log}"
    );
    assert!(
        !log.contains(TEXTURE_VALIDATION_START),
        "a refusing gate must precede texture-root validation: {log}"
    );
    assert!(
        !log.contains("decoding PNG"),
        "gate must beat bad source: {log}"
    );
    assert!(!log.contains(SH_START), "{log}");
    assert!(sidecars(&fixture.materials(LABEL)).is_empty());

    fixture.edit_map(|map| {
        map.replacen(
            "\"_color\" \"255 255 255\"",
            "\"_color\" \"255 255 255\"\n\"color_curve\" \"[0, 1, 0, 0] [500, 0, 1, 0]\"\n\"period_ms\" \"500\"",
            1,
        )
    });
    let invalid = run(&fixture, false, 1, &[]);
    let log = &invalid.log;
    assert!(!invalid.succeeded());
    assert!(log.contains("color animation is only valid on"), "{log}");
    assert!(
        !log.contains(TEXTURE_VALIDATION_START),
        "invalid animation must precede texture-root reads: {log}"
    );
    assert!(!log.contains(SH_START), "{log}");
    assert!(sidecars(&fixture.materials(LABEL)).is_empty());
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    /// Valid PNG header, undecodable pixels.
    Decode,
    /// An `_e` at half the diffuse's dimensions.
    EmissiveSize,
}

#[test]
#[ignore = "focused world/mover-versus-fluid material failure ordering gate"]
fn world_and_mover_faults_precede_sh_while_fluid_only_faults_follow_both_sh_bakes() {
    for (name, fault, late) in [
        ("red", Fault::Decode, false),
        ("red", Fault::EmissiveSize, false),
        ("lift", Fault::Decode, false),
        ("lift", Fault::EmissiveSize, false),
        ("water", Fault::Decode, true),
        ("water", Fault::EmissiveSize, true),
    ] {
        let case = format!("{name} {fault:?}");
        let fixture = Fixture::red_wall();
        // The mover's name is interned at Geometry, so it belongs to the
        // material stage even though no static-world face uses it.
        fixture.edit_map(|map| map + &fixtures::mover_entity("bounce/lift"));
        fixtures::write_texture(fixture.root(), "lift", [40, 160, 40]);
        let expected = match fault {
            Fault::Decode => {
                corrupt_pixels(&fixture.texture(name));
                format!("{name}.png")
            }
            Fault::EmissiveSize => {
                image::RgbaImage::from_pixel(8, 8, image::Rgba([255; 4]))
                    .save(fixture.texture(&format!("{name}_e")))
                    .unwrap();
                format!("{name}_e.png is 8x8")
            }
        };
        let output = run(&fixture, false, 1, &[]);
        let log = &output.log;
        assert!(!output.succeeded(), "{case} must fail the build");
        assert!(log.contains(&expected), "{case} must name its fault: {log}");
        if matches!(fault, Fault::Decode) {
            assert!(log.contains("decoding PNG"), "{case}: {log}");
        }
        assert_eq!(
            log.contains(SH_START),
            late,
            "{case}: world and mover materials fail before SH: {log}"
        );
        assert_eq!(
            log.contains(DELTA_START),
            late,
            "{case}: fluid-only faults follow delta SH: {log}"
        );
        assert_eq!(
            log.contains(TAIL_START),
            late,
            "{case}: fluid-only sources belong to the texture tail: {log}"
        );
        if late {
            assert!(
                !sidecars(&fixture.materials(LABEL)).is_empty(),
                "{case}: world materials already baked"
            );
        }
    }
}
