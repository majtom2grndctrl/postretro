// SH analysis memo fixture builds: hit and miss on what the span reads, `--sh-analyze` bypass, mover finish, grid and flood once.
// See: context/lib/build_pipeline.md §Build Cache (SH analysis) · context/lib/testing_guide.md §3

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use postretro_level_format::{SectionId, read_container, read_section_data};
use postretro_test_log_capture::LogCapture;

use super::SH_ANALYSIS_STAGE_ID;
use crate::bake_counters::{BakeCounts, counted};
use crate::cache::StageCache;

/// What one fixture build left.
struct Build {
    prl: Vec<u8>,
    counts: BakeCounts,
    /// The orchestrator thread's `[cache]` info lines, in order.
    cache_lines: Vec<String>,
    /// The orchestrator thread's warnings, in order.
    warnings: Vec<String>,
}

impl Build {
    fn analysis(&self) -> Option<&str> {
        self.cache_lines.iter().find_map(|line| {
            line.strip_prefix("[cache] sh_analysis ")
                .filter(|rest| *rest == "hit" || *rest == "miss")
        })
    }

    fn section(&self, id: SectionId) -> Option<Vec<u8>> {
        let mut cursor = Cursor::new(&self.prl);
        let meta = read_container(&mut cursor).unwrap();
        read_section_data(&mut cursor, &meta, id as u32).unwrap()
    }
}

/// A build of `<root>/maps/fixture.map` to `<root>/<name>.prl`.
struct Compile<'a> {
    root: &'a Path,
    name: &'a str,
    /// Warm over `<root>/cache` when set; `--no-cache` otherwise.
    cached: bool,
    flags: &'a [&'a str],
}

impl Compile<'_> {
    fn args(&self) -> crate::Args {
        let path = |p: &Path| p.to_string_lossy().into_owned();
        let mut argv = vec![
            path(&self.root.join("maps/fixture.map")),
            "-o".to_owned(),
            path(&self.root.join(format!("{}.prl", self.name))),
            "--baked-root".to_owned(),
            path(&self.root.join("baked")),
            "--whole-load-sh".to_owned(),
            "--lightmap-density".to_owned(),
            "0.25".to_owned(),
        ];
        argv.extend(self.flags.iter().map(|flag| (*flag).to_owned()));
        if self.cached {
            argv.extend(["--cache-dir".to_owned(), path(&self.root.join("cache"))]);
        } else {
            argv.push("--no-cache".to_owned());
        }
        crate::parse_args_from(argv.into_iter()).expect("arguments parse")
    }

    fn run(&self) -> Build {
        let args = self.args();
        self.run_over(&args, crate::construct_stage_cache(&args))
    }

    fn run_over(&self, args: &crate::Args, cache: Option<StageCache>) -> Build {
        let ((cache_lines, warnings), counts) = counted(2, || {
            // The pipeline orchestrates on this worker; the span logs here.
            let logs = LogCapture::start();
            crate::pipeline::lightmap_stage::with_reach_verify(false, || {
                crate::pipeline::run(
                    args,
                    cache,
                    Instant::now(),
                    Arc::new(crate::reporter::PlainReporter::new(
                        Instant::now(),
                        crate::logger::LogSink::default(),
                    )),
                    Arc::new(crate::governor::Governor::new(2, false)),
                )
            })
            .expect("the fixture compiles");
            let records = logs.records();
            let cache_lines = records
                .iter()
                .filter(|record| record.level == log::Level::Info)
                .map(|record| record.message.clone())
                .filter(|message| message.starts_with("[cache]"))
                .collect();
            let warnings = records
                .iter()
                .filter(|record| record.level <= log::Level::Warn)
                .map(|record| record.message.clone())
                .collect();
            (cache_lines, warnings)
        });
        Build {
            prl: std::fs::read(self.root.join(format!("{}.prl", self.name)))
                .expect("the build wrote its PRL"),
            counts,
            cache_lines,
            warnings,
        }
    }
}

fn write_map(root: &Path, map: &str) {
    let path = root.join("maps/fixture.map");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, map).unwrap();
}

fn build(root: &Path, name: &str, cached: bool, flags: &[&str]) -> Build {
    Compile {
        root,
        name,
        cached,
        flags,
    }
    .run()
}

fn mover_gate_map() -> String {
    std::fs::read_to_string(crate::fixture_pipeline::fixture_path(
        "test_mover_light_gate",
    ))
    .expect("the mover light gate fixture")
}

/// `map` with `text` after its worldspawn's classname line.
fn with_worldspawn_key(map: &str, text: &str) -> String {
    let edited = map.replacen(
        "\"classname\" \"worldspawn\"\n",
        &format!("\"classname\" \"worldspawn\"\n{text}\n"),
        1,
    );
    assert_ne!(edited, map, "a worldspawn to key");
    edited
}

/// Build `map` warm over the cache and cold with `flags`: the warm build
/// takes `expected` from the memo and equals the cold one.
fn assert_warm_equals_cold(
    root: &Path,
    name: &str,
    map: &str,
    flags: &[&str],
    expected: &str,
) -> Build {
    write_map(root, map);
    let warm = build(root, &format!("{name}-warm"), true, flags);
    let cold = build(root, &format!("{name}-cold"), false, flags);
    assert_eq!(
        warm.analysis(),
        Some(expected),
        "{name}: the memo {expected}es: {:#?}",
        warm.cache_lines
    );
    assert!(warm.prl == cold.prl, "{name}: warm equals cold");
    assert_eq!(
        warm.counts.sh_analyses,
        u64::from(expected == "miss"),
        "{name}: the pass runs only on a miss"
    );
    warm
}

// AC D1: a no-op hits the SH analysis memo and equals cold, the pass not
// run; each change to what the span reads misses and equals cold: an SH
// input (a light's colour), the fidelity parameters (`--sh-density-fidelity`
// and worldspawn `_sh_density_fidelity`), the flags (`--sh-density-force-level`,
// `--sh-protect-aabb`, `--sh-delta-max-size`, `--uncompressed-irradiance`)
// and the worldspawn SH keys (`_sh_coarsen`).
#[test]
fn a_no_op_hits_the_analysis_memo_and_each_input_change_misses() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let base = mover_gate_map();
    write_map(root, &base);
    let seed = build(root, "seed", true, &[]);
    assert_eq!(seed.analysis(), Some("miss"), "{:#?}", seed.cache_lines);
    assert_warm_equals_cold(root, "no-op", &base, &[], "hit");

    let recoloured = base.replacen(
        "\"light\" \"300\"\n",
        "\"light\" \"300\"\n\"_color\" \"255 200 160\"\n",
        1,
    );
    assert_ne!(recoloured, base);
    let variants: [(&str, String, &[&str]); 9] = [
        ("light colour", recoloured, &[]),
        (
            "cli fidelity",
            base.clone(),
            &["--sh-density-fidelity", "0.5"],
        ),
        (
            "worldspawn fidelity",
            with_worldspawn_key(&base, "\"_sh_density_fidelity\" \"0.5\""),
            &[],
        ),
        (
            "worldspawn coarsen opt-out",
            with_worldspawn_key(&base, "\"_sh_coarsen\" \"0\""),
            &[],
        ),
        (
            "force level",
            base.clone(),
            &["--sh-density-force-level", "1"],
        ),
        (
            "force scale",
            base.clone(),
            &["--sh-density-force-scale", "1"],
        ),
        (
            "protect box",
            base.clone(),
            &["--sh-protect-aabb", "-2,-2,-2,2,2,2"],
        ),
        (
            "delta cap",
            base.clone(),
            &["--sh-delta-max-size", "200MiB"],
        ),
        ("uncompressed", base.clone(), &["--uncompressed-irradiance"]),
    ];
    for (name, map, flags) in &variants {
        assert_warm_equals_cold(root, name, map, flags, "miss");
    }
    // Each variant's entry serves it again.
    let (name, map, flags) = &variants[1];
    assert_warm_equals_cold(root, &format!("{name} again"), map, flags, "hit");
}

/// The script-membership fixture's map, scripted by `<root>/scripts/fixture.luau`,
/// with its curve light tagged `curve_wave`.
fn scripted_map() -> String {
    let map = std::fs::read_to_string(crate::fixture_pipeline::fixture_path(
        "script_light_membership_fixture",
    ))
    .expect("the script-membership fixture");
    let map = map.replacen(
        "\"data_script\" \"../scripts/script-light-membership-fixture.ts\"",
        "\"data_script\" \"../scripts/fixture.luau\"",
        1,
    );
    let tagged = map.replacen(
        "\"brightness_curve\"",
        "\"_tags\" \"curve_wave\"\n\"brightness_curve\"",
        1,
    );
    assert_ne!(tagged, map, "the curve light is tagged");
    tagged
}

/// A Luau data script pulsing the lights tagged with each of `tags`.
fn pulse_script(tags: &[&str]) -> String {
    let lookups: String = tags
        .iter()
        .map(|tag| {
            format!(
                "  for _, light in Postretro.getMapEntities(\"light\", {{ tag = \"{tag}\" }}) do\n\
                 \x20   for _, step in light:pulse({{ min = 0.2, max = 1.0, periodMs = 1000 }}) do\n\
                 \x20     table.insert(sequence, step)\n\
                 \x20   end\n\
                 \x20 end\n"
            )
        })
        .collect();
    format!(
        "local Postretro = require(\"postretro\")\n\n\
         function setupLevel(_ctx)\n\
         \x20 local sequence = {{}}\n\
         {lookups}\
         \x20 return {{\n\
         \x20   reactions = {{\n\
         \x20     Postretro.defineReaction(\"levelLoad\", {{ sequence = sequence }}),\n\
         \x20   }},\n\
         \x20 }}\n\
         end\n"
    )
}

fn write_script(root: &Path, script: &str) {
    let path = root.join("scripts/fixture.luau");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, script).unwrap();
}

// AC D1: a data-script edit that newly targets an animated light, the
// light itself unchanged, marks its descriptor slot script-mutable: the
// memo misses and the build equals cold. The script's own edit leaves the
// light alone, so only the mutable slots move.
#[test]
fn a_data_script_newly_targeting_an_animated_light_misses_and_equals_cold() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    write_map(root, &scripted_map());
    write_script(root, &pulse_script(&["script_wave"]));
    let seed = build(root, "seed", true, &[]);
    assert_eq!(seed.analysis(), Some("miss"), "{:#?}", seed.cache_lines);
    write_script(root, &pulse_script(&["script_wave"]));
    let no_op = build(root, "no-op", true, &[]);
    assert_eq!(no_op.analysis(), Some("hit"), "{:#?}", no_op.cache_lines);

    write_script(root, &pulse_script(&["script_wave", "curve_wave"]));
    let warm = build(root, "retargeted-warm", true, &[]);
    let cold = build(root, "retargeted-cold", false, &[]);
    assert_eq!(warm.analysis(), Some("miss"), "{:#?}", warm.cache_lines);
    assert!(warm.prl == cold.prl, "the retargeted build equals cold");
    assert!(
        warm.prl != no_op.prl,
        "the new target changes what the analysis emits"
    );
}

// AC D1, P26: on a map with movers, moving only a mover's path moves its
// provisional channel, so the memo misses and the build equals cold, id 57
// included; a no-op's hit runs the mover finish over the served sections
// and yields the cold build's id 57.
#[test]
fn moving_only_a_mover_path_misses_and_a_hit_yields_the_cold_mover_channel() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let base = mover_gate_map();
    write_map(root, &base);
    let cold = build(root, "cold", false, &[]);
    let channel = cold
        .section(SectionId::MoverProbeChannel)
        .expect("the fixture ships id 57");
    build(root, "seed", true, &[]);
    let no_op = assert_warm_equals_cold(root, "no-op", &base, &[], "hit");
    assert_eq!(
        no_op.section(SectionId::MoverProbeChannel),
        Some(channel.clone()),
        "a hit yields the cold mover channel"
    );

    let moved = base.replacen(
        "\"origin\" \"-64 160 104\"",
        "\"origin\" \"-64 176 104\"",
        1,
    );
    assert_ne!(moved, base, "the west plate's end moves");
    let warm = assert_warm_equals_cold(root, "moved path", &moved, &[], "miss");
    assert_ne!(
        warm.section(SectionId::MoverProbeChannel),
        Some(channel),
        "the move reaches id 57"
    );
}

/// Every warning but the ones naming a build's own output path.
fn analysis_warnings(build: &Build) -> Vec<String> {
    build
        .warnings
        .iter()
        .filter(|warning| !warning.contains(".prl"))
        .cloned()
        .collect()
}

// AC D1: with analysis output requested the memo is bypassed, never read or
// written, and the pass runs as cold runs it: warm writes the same analysis
// file and warnings as cold, on a map with movers. A later plain build then
// still hits the entry its seed wrote.
#[test]
fn sh_analyze_bypasses_the_memo_and_writes_the_cold_analysis_on_a_mover_map() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    write_map(root, &mover_gate_map());
    let out = |name: &str| root.join(format!("{name}.sh-analysis.json"));
    let flags = |name: &str| -> Vec<String> {
        vec![
            "--sh-analyze".to_owned(),
            "--sh-analyze-out".to_owned(),
            out(name).to_string_lossy().into_owned(),
        ]
    };
    let compile = |name: &str, cached: bool| {
        let flags = flags(name);
        let flags: Vec<&str> = flags.iter().map(String::as_str).collect();
        build(root, name, cached, &flags)
    };
    let cold = compile("cold", false);
    build(root, "seed", true, &[]);
    let warm = compile("warm", true);
    assert_eq!(warm.analysis(), None, "{:#?}", warm.cache_lines);
    assert_eq!(warm.counts.sh_analyses, 1, "the pass runs");
    assert!(warm.prl == cold.prl, "warm equals cold");
    assert_eq!(
        std::fs::read(out("warm")).expect("warm wrote its analysis"),
        std::fs::read(out("cold")).expect("cold wrote its analysis"),
        "the same analysis file"
    );
    assert_eq!(analysis_warnings(&warm), analysis_warnings(&cold));
    let after = build(root, "after", true, &[]);
    assert_eq!(after.analysis(), Some("hit"), "{:#?}", after.cache_lines);
}

// The probe grid is laid out once per build and the affinity flood runs once:
// one portal graph, each light flooded once and each affinity cell located
// at most once, however many decompositions read them, cold and warm.
#[test]
fn the_probe_grid_is_laid_out_once_and_each_light_floods_once() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    write_map(root, &mover_gate_map());
    for (name, cached) in [("cold", false), ("seed", true), ("warm", true)] {
        let counts = build(root, name, cached, &[]).counts;
        eprintln!(
            "{name}: {} grid layout(s), {} portal graph(s), {} light flood(s), {} cell(s) \
             located, over {} decomposition(s) of {} light(s)",
            counts.probe_grid_layouts,
            counts.portal_graphs,
            counts.light_floods,
            counts.cells_located,
            counts.decompositions,
            counts.decomposed_lights,
        );
        assert_eq!(counts.probe_grid_layouts, 1, "{name}: one grid");
        assert_eq!(counts.portal_graphs, 1, "{name}: one portal graph");
        // Four baked lights, each at its own origin.
        assert_eq!(counts.light_floods, 4, "{name}: each light floods once");
        assert!(
            counts.decompositions > 1 && counts.decomposed_lights > counts.light_floods,
            "{name}: several decompositions read the one flood"
        );
    }
}

// X2 (P16): a build stopped right after the memo entry is filed, before the
// span ends, then re-run, serves the entry and equals cold.
#[test]
fn a_build_stopped_after_the_analysis_entry_is_filed_reruns_equal_to_cold() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    write_map(root, &mover_gate_map());
    let cold = build(root, "cold", false, &[]);
    let compile = Compile {
        root,
        name: "stopped",
        cached: true,
        flags: &[],
    };
    let args = compile.args();
    let filed = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&filed);
    let stopping = crate::construct_stage_cache(&args)
        .expect("a cached build")
        .with_entry_write_hook(move |stage| {
            if stage == SH_ANALYSIS_STAGE_ID {
                counter.fetch_add(1, Ordering::SeqCst);
                panic!("the build stops after the SH analysis entry is filed");
            }
        });
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compile.run_over(&args, Some(stopping))
    }));
    assert!(stopped.is_err(), "the hook stops the build");
    assert_eq!(filed.load(Ordering::SeqCst), 1, "the entry is filed");

    let rerun = build(root, "rerun", true, &[]);
    assert_eq!(rerun.analysis(), Some("hit"), "{:#?}", rerun.cache_lines);
    assert!(rerun.prl == cold.prl, "the re-run equals cold");
}
