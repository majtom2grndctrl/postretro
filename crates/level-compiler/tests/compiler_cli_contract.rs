// Compiler subprocess contracts for reporter selection, plain output, and deterministic bakes.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

mod prl_build_support;

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{SystemTime, UNIX_EPOCH};

use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_level_format::{SectionId, read_container, read_section_data};

use prl_build_support::{REACH_VERIFY_ENV, prl_build};

const SUMMARY_LABELS: &[&str] = &[
    "Parsing",
    "Surface Classes",
    "  materials.toml",
    "Partitioning",
    "DataScript",
    "Light Setup",
    "Watertightness",
    "Visibility",
    "Geometry",
    "BVH Build",
    "Cell Visibility",
    "NavMesh",
    "Probe Grid",
    "SH Gates",
    "TexValidation",
    "Materials",
    "SH Bake",
    "SH Cost Accounting",
    "Delta SH Bake",
    "Direct SH Bake",
    "Animated Direct SH Bake",
    "EntityShadowLights",
    "Direct SH Delta Bake",
    "SH Analysis",
    "Billboard Direct Scatter Bake",
    "ChunkLightList",
    "Atlas Preparation",
    "Coverage Proof",
    "Cell Residency Set",
    "Lightmap Bake",
    "  TexelSteps (CPU sum)",
    "ShadowmaskAtlas",
    "Light & Fog Encode",
    "AnimLightChunks",
    "AnimWeightMaps",
    "  TexelSteps (CPU sum)",
    "Anim Atlas Layout",
    "Stamp & Volume Encode",
    "TextureMips",
    "Emissive Membership",
    "Reflection Probes",
    "ClusterDirectory",
    "Packing",
    "  SH bound",
    "  Lightmap bound",
    "Build Finish",
    "Total",
];

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("level-compiler crate must be two levels below the workspace root")
        .to_path_buf()
}

struct TempBuildDir(PathBuf);

impl TempBuildDir {
    fn new() -> Self {
        // Parallel tests can read the same clock value (macOS ticks in
        // microseconds), so a per-process sequence keeps names unique.
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock must be after the Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "postretro-level-compiler-cli-{}-{nonce}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir(&path).expect("create isolated compiler output directory");
        Self(path)
    }
}

impl Drop for TempBuildDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn compile_fixture(input: &Path, output: &Path, jobs: usize) -> Output {
    compile_fixture_with_irradiance_format(input, output, jobs, true, None, &[])
}

/// Read raw PRL payloads with their container versions, preserving all section
/// IDs so a comparison can cover optional non-SH products as they are added.
fn section_payloads(path: &Path) -> BTreeMap<u32, (u16, Vec<u8>)> {
    let bytes = std::fs::read(path).expect("read compiled PRL");
    let mut cursor = Cursor::new(bytes);
    let metadata = read_container(&mut cursor).expect("read PRL container");
    metadata
        .sections
        .iter()
        .map(|entry| {
            let payload = read_section_data(&mut cursor, &metadata, entry.section_id)
                .expect("read listed PRL section")
                .expect("listed PRL section must have a payload");
            (entry.section_id, (entry.version, payload))
        })
        .collect()
}

#[test]
fn streaming_hint_brushes_preserve_every_non_sh_prl_section() {
    let workspace = workspace_root();
    let mut baseline_map =
        std::fs::read_to_string(workspace.join("content/dev/maps/sdf-shadow-test.map"))
            .expect("read sealed SDF fixture");
    // The source fixture supplies the SDF light and a sealed interior. Add one
    // conventional static light so the comparison exercises lightmap output.
    baseline_map.push_str(
        r#"{
"classname" "light"
"origin" "896 256 192"
"light" "300"
"_color" "255 255 255"
"_falloff_range" "800"
"style" "0"
}
"#,
    );
    let mut hinted_map = baseline_map.clone();
    // These lie inside the same tiny world but must be peeled before static
    // geometry reaches the BSP, collision, lightmap, SDF, or navmesh stages.
    hinted_map.push_str(
        r#"{
"classname" "stream_resident_volume"
"origin" "64 32 32"
{
( 0 0 0 ) ( 0 32 0 ) ( 0 0 32 ) stream_hint_resident 0 0 0 1 1
( 32 0 0 ) ( 32 0 32 ) ( 32 32 0 ) stream_hint_resident 0 0 0 1 1
( 0 0 0 ) ( 0 0 32 ) ( 32 0 0 ) stream_hint_resident 0 0 0 1 1
( 0 32 0 ) ( 32 32 0 ) ( 0 32 32 ) stream_hint_resident 0 0 0 1 1
( 0 0 0 ) ( 32 0 0 ) ( 0 32 0 ) stream_hint_resident 0 0 0 1 1
( 0 0 32 ) ( 0 32 32 ) ( 32 0 32 ) stream_hint_resident 0 0 0 1 1
}
}
{
"classname" "stream_priority_region"
"origin" "96 32 32"
"_stream_priority" "3"
{
( 0 0 0 ) ( 0 32 0 ) ( 0 0 32 ) stream_hint_priority 0 0 0 1 1
( 32 0 0 ) ( 32 0 32 ) ( 32 32 0 ) stream_hint_priority 0 0 0 1 1
( 0 0 0 ) ( 0 0 32 ) ( 32 0 0 ) stream_hint_priority 0 0 0 1 1
( 0 32 0 ) ( 32 32 0 ) ( 0 32 32 ) stream_hint_priority 0 0 0 1 1
( 0 0 0 ) ( 32 0 0 ) ( 0 32 0 ) stream_hint_priority 0 0 0 1 1
( 0 0 32 ) ( 0 32 32 ) ( 32 0 32 ) stream_hint_priority 0 0 0 1 1
}
}
"#,
    );

    let temp = TempBuildDir::new();
    let baseline_input = temp.0.join("baseline.map");
    let hinted_input = temp.0.join("hinted.map");
    let baseline_output = temp.0.join("baseline.prl");
    let hinted_output = temp.0.join("hinted.prl");
    std::fs::write(&baseline_input, baseline_map).expect("write baseline map");
    std::fs::write(&hinted_input, hinted_map).expect("write hinted map");
    assert_success(&compile_fixture(&baseline_input, &baseline_output, 1), 1);
    assert_success(&compile_fixture(&hinted_input, &hinted_output, 1), 1);

    let baseline_sections = section_payloads(&baseline_output);
    let hinted_sections = section_payloads(&hinted_output);
    // Geometry and BVH are the persisted sources of the runtime collision
    // world, so their equality is the collision proof at the PRL boundary.
    for section in [
        SectionId::Cells,
        SectionId::Portals,
        SectionId::Geometry,
        SectionId::Bvh,
        SectionId::Lightmap,
        SectionId::SdfAtlas,
        SectionId::NavMesh,
    ] {
        assert!(
            baseline_sections.contains_key(&(section as u32)),
            "fixture must exercise {section:?}"
        );
    }

    // Assert byte-level equality for every current and future non-SH section,
    // including optional products when they are present in this fixture.
    // This sealed SDF fixture covers resident/priority peeling; the separate
    // doorway fixture exercises valid seam cuts.
    let is_sh_section = |section_id: &u32| {
        matches!(
            SectionId::from_u32(*section_id),
            Some(
                SectionId::DeltaShVolumes
                    | SectionId::OctahedralShVolume
                    | SectionId::DirectShVolume
                    | SectionId::DirectShDeltaVolumes
                    | SectionId::AnimatedDirectShDeltaVolumes
                    | SectionId::BillboardDirectScatterVolume
                    | SectionId::AnimatedBillboardDirectScatterDeltaVolumes
                    | SectionId::ClusterDirectory
                    | SectionId::ClusterShPayloads
            )
        )
    };
    let baseline_non_sh = baseline_sections
        .into_iter()
        .filter(|(section_id, _)| !is_sh_section(section_id))
        .collect::<BTreeMap<_, _>>();
    let hinted_non_sh = hinted_sections
        .into_iter()
        .filter(|(section_id, _)| !is_sh_section(section_id))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        hinted_non_sh, baseline_non_sh,
        "compiler-only streaming hint brushes must preserve every non-SH PRL section"
    );
}

fn compile_fixture_with_irradiance_format(
    input: &Path,
    output: &Path,
    jobs: usize,
    uncompressed_irradiance: bool,
    forced_scale: Option<u8>,
    extra: &[&str],
) -> Output {
    let mut command = prl_build();
    command
        .arg(input)
        .arg("-o")
        .arg(output)
        .arg("--no-cache")
        .arg("--no-tui")
        .arg("-j")
        .arg(jobs.to_string());
    if uncompressed_irradiance {
        command.arg("--uncompressed-irradiance");
    }
    if let Some(scale) = forced_scale {
        command
            .arg("--sh-density-force-scale")
            .arg(scale.to_string());
    }
    command.args(extra).output().expect("spawn prl-build")
}

fn compile_fixture_for_layer_cache_order(
    input: &Path,
    output: &Path,
    cache_dir: Option<&Path>,
    uncompressed_irradiance: bool,
    reach_verify: bool,
) -> Output {
    let mut command = prl_build();
    if !reach_verify {
        // A bake whose output is asserted for lightmap layer hits: verify
        // mode never reads the layer cache.
        command.env(REACH_VERIFY_ENV, "0");
    }
    command
        .env("RUST_LOG", "info")
        .arg(input)
        .arg("-o")
        .arg(output)
        .arg("--no-tui")
        .arg("--verbose")
        .arg("--sh-probe-spacing")
        .arg("4")
        .arg("--lightmap-density")
        .arg("0.25")
        .arg("-j")
        .arg("1");
    if uncompressed_irradiance {
        command.arg("--uncompressed-irradiance");
    }
    if let Some(cache_dir) = cache_dir {
        command.arg("--cache-dir").arg(cache_dir);
    } else {
        command.arg("--no-cache");
    }
    command.output().expect("spawn prl-build")
}

#[test]
fn sh_analysis_is_byte_preserving_for_compiled_prl() {
    let workspace = workspace_root();
    let source = workspace.join("content/dev/maps/specular-shadowmask-capture.map");
    assert!(
        source.is_file(),
        "fixture map missing: {}",
        source.display()
    );

    let temp = TempBuildDir::new();
    let input = temp.0.join("analyzed-contract.map");
    let mut map = std::fs::read_to_string(&source)
        .expect("read analysis source fixture")
        .replacen(
            "\"ambient_color\" \"0 0 0\"",
            "\"ambient_color\" \"0 0 0\"\n\"_sh_density_fidelity\" \"0.5\"",
            1,
        );
    map.push_str(
        r#"// analysis-only mapper protection source
{
"classname" "sh_protect_volume"
"dilation" "0"
{
( 368 400 112 ) ( 368 336 272 ) ( 368 336 112 ) 50-free-textures/concrete_stone_021 0 0 0 1 1
( 368 336 112 ) ( 464 336 272 ) ( 464 336 112 ) 50-free-textures/concrete_stone_021 0 0 0 1 1
( 368 336 112 ) ( 464 400 112 ) ( 368 400 112 ) 50-free-textures/concrete_stone_021 0 0 0 1 1
( 368 400 272 ) ( 464 336 272 ) ( 368 336 272 ) 50-free-textures/concrete_stone_021 0 0 0 1 1
( 464 400 112 ) ( 368 400 272 ) ( 368 400 112 ) 50-free-textures/concrete_stone_021 0 0 0 1 1
( 464 336 112 ) ( 464 400 272 ) ( 464 400 112 ) 50-free-textures/concrete_stone_021 0 0 0 1 1
}
}
"#,
    );
    std::fs::write(&input, map).expect("write analysis contract fixture");
    let baseline = temp.0.join("baseline.prl");
    let analyzed = temp.0.join("analyzed.prl");
    let analysis_json = temp.0.join("analysis.json");
    let common = |output: &Path| {
        let mut command = prl_build();
        command
            .arg(&input)
            .arg("-o")
            .arg(output)
            .arg("--no-cache")
            .arg("--no-tui")
            .arg("--uncompressed-irradiance")
            .arg("--sh-probe-spacing")
            .arg("4")
            .arg("--lightmap-density")
            .arg("0.25")
            .arg("--sh-protect-aabb")
            .arg("0,0,0,1,1,1")
            .arg("-j")
            .arg("1");
        command
    };

    let baseline_build = common(&baseline)
        .output()
        .expect("spawn baseline prl-build");
    assert_success(&baseline_build, 1);
    let analyzed_build = common(&analyzed)
        .arg("--sh-analyze")
        .arg("--sh-analyze-out")
        .arg(&analysis_json)
        .arg("--sh-density-force-scale")
        .arg("3")
        .output()
        .expect("spawn analyzed prl-build");
    assert_success(&analyzed_build, 1);
    assert!(analysis_json.is_file(), "analysis JSON was not written");
    let analysis: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&analysis_json).expect("read analysis JSON"))
            .expect("parse analysis JSON");
    let emitted = analysis
        .get("emitted_reconstruction")
        .expect("analysis must include the final emitted reconstruction report");
    assert_eq!(
        analysis
            .get("protect_aabbs")
            .and_then(|value| value.as_array())
            .map(Vec::len),
        Some(2),
        "analysis must use the CLI + mapper protection union",
    );
    let rel_p95_limit = emitted
        .get("rel_p95_limit")
        .and_then(|value| value.as_f64())
        .expect("emitted report carries its production p95 limit");
    let rel_max_limit = emitted
        .get("rel_max_limit")
        .and_then(|value| value.as_f64())
        .expect("emitted report carries its production max limit");
    assert!((rel_p95_limit - 0.05).abs() < 1.0e-6);
    assert!((rel_max_limit - 0.125).abs() < 1.0e-6);
    assert_eq!(
        emitted
            .get("failing_nodes")
            .and_then(|value| value.as_u64()),
        Some(0),
        "classified hierarchy nodes must all remain inside the production gate",
    );
    assert!(
        emitted
            .get("nodes")
            .and_then(|value| value.as_array())
            .is_some_and(|nodes| !nodes.is_empty()),
        "emitted reconstruction JSON must include node-granularity records",
    );
    assert_eq!(
        std::fs::read(&baseline).expect("read baseline PRL"),
        std::fs::read(&analyzed).expect("read analyzed PRL"),
        "--sh-analyze and its force-scale measurement must not change emitted bytes",
    );
}

#[test]
fn forced_hierarchy_output_round_trips_through_production_loader() {
    let workspace = workspace_root();
    let source = workspace.join("content/dev/maps/specular-shadowmask-capture.map");
    assert!(
        source.is_file(),
        "fixture map missing: {}",
        source.display()
    );

    let temp = TempBuildDir::new();
    let input = temp.0.join("forced-hierarchy.map");
    let map = std::fs::read_to_string(&source)
        .expect("read hierarchy source fixture")
        .replacen(
            "\"classname\" \"light\"",
            "\"classname\" \"light_dynamic\"",
            1,
        );
    std::fs::write(&input, map).expect("write hierarchy fixture without static delta lights");
    let output = temp.0.join("forced-hierarchy.prl");
    let build = prl_build()
        .env("RUST_LOG", "info")
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        .arg("--no-tui")
        .arg("--verbose")
        .arg("--uncompressed-irradiance")
        // The node-scale check decodes id 34 whole, so keep its body.
        .arg("--whole-load-sh")
        // Scale-1 nodes start at even bricks from the grid's snapped origin.
        // At 1 m the room's L1 bricks fill no aligned 2×2×2 block on the
        // world lattice; at 0.5 m they fill dozens.
        .arg("--sh-probe-spacing")
        .arg("0.5")
        .arg("--lightmap-density")
        .arg("0.25")
        .arg("--sh-density-force-level")
        .arg("1")
        .arg("--sh-density-force-scale")
        .arg("1")
        .arg("-j")
        .arg("1")
        .output()
        .expect("spawn forced hierarchy prl-build");
    assert_success(&build, 1);

    let section = read_sh_volume(&output);
    let stderr = String::from_utf8_lossy(&build.stderr);
    assert!(
        section.probes.iter().any(|probe| probe.node_scale == 1),
        "forced hierarchy fixture must emit at least one scale-1 node:\n{stderr}"
    );
    postretro_level_loader::load_prl(output.to_str().expect("UTF-8 fixture path"))
        .expect("production loader must accept forced hierarchy output");
}

fn read_sh_volume(output: &Path) -> OctahedralShVolumeSection {
    let bytes = std::fs::read(output).expect("read compiled PRL");
    let mut cursor = Cursor::new(bytes);
    let metadata = read_container(&mut cursor).expect("read PRL container");
    let section = read_section_data(&mut cursor, &metadata, SectionId::OctahedralShVolume as u32)
        .expect("read OctahedralShVolume section")
        .expect("OctahedralShVolume section must be present");
    OctahedralShVolumeSection::from_bytes(&section)
        .expect("parse OctahedralShVolume; bake with --whole-load-sh to keep its body")
}

fn run_compiler(args: &[&str]) -> Output {
    prl_build().args(args).output().expect("spawn prl-build")
}

fn count_occurrences(haystack: &str, needle: &str) -> usize {
    haystack.match_indices(needle).count()
}

fn assert_success(output: &Output, jobs: usize) {
    assert!(
        output.status.success(),
        "prl-build -j {jobs} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn assert_plain_bytes(stream_name: &str, bytes: &[u8]) {
    assert!(
        !bytes.contains(&0x1b),
        "{stream_name} contains an ESC byte: {:?}",
        String::from_utf8_lossy(bytes),
    );
    assert!(
        bytes.iter().enumerate().all(|(index, byte)| {
            !byte.is_ascii_control()
                || matches!(byte, b'\n' | b'\t')
                || (*byte == b'\r' && bytes.get(index + 1) == Some(&b'\n'))
        }),
        "{stream_name} contains a terminal control byte: {:?}",
        String::from_utf8_lossy(bytes),
    );
}

// `--help` lists the opt-in whole-load SH flag with its default and the
// streaming mode it serves.
#[test]
fn help_lists_whole_load_sh_off_by_default() {
    let help = run_compiler(&["--help"]);
    assert!(help.status.success());
    let help = String::from_utf8_lossy(&help.stdout);
    let line = help
        .lines()
        .find(|line| line.trim_start().starts_with("--whole-load-sh "))
        .unwrap_or_else(|| panic!("--help lists --whole-load-sh:\n{help}"));
    assert!(line.contains("POSTRETRO_SH_STREAMING=off"), "{line}");
    assert!(line.contains("(default: off"), "{line}");
}

#[test]
fn captured_streams_auto_select_plain_reporter_before_fast_pipeline_failure() {
    let workspace = workspace_root();
    let fixture =
        std::fs::read_to_string(workspace.join("content/dev/maps/wedge-shared-plane.map"))
            .expect("read tiny map fixture");
    let fixture = fixture.replace(
        "\"classname\" \"worldspawn\"",
        "\"classname\" \"worldspawn\"\n\"data_script\" \"missing.luau\"",
    );
    assert!(
        fixture.contains("\"data_script\" \"missing.luau\""),
        "fast-failure fixture must carry its missing data-script precheck",
    );
    let temp = TempBuildDir::new();
    let input = temp.0.join("missing-data-script.map");
    let output_path = temp.0.join("unused.prl");
    std::fs::write(&input, fixture).expect("write fast-failure map fixture");

    let output = run_compiler(&[
        input.to_str().expect("temporary input path must be UTF-8"),
        "-o",
        output_path
            .to_str()
            .expect("temporary output path must be UTF-8"),
    ]);

    assert!(!output.status.success(), "missing data script must fail");
    assert_plain_bytes("auto stdout", &output.stdout);
    assert_plain_bytes("auto stderr", &output.stderr);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Parsing map..."),
        "captured streams must reach main's Auto TTY seam and select the line-oriented reporter:\n{stderr}",
    );
    assert!(
        stderr.contains("data_script = missing.luau") && stderr.contains("does not exist"),
        "fixture must fail at the intended cheap post-parse precheck:\n{stderr}",
    );
    assert!(
        !stderr.contains("Texture color-space validation...")
            && !stderr.contains("BSP partitioning..."),
        "the missing data script must fail before any later stage begins:\n{stderr}",
    );
}

#[test]
fn captured_streams_reject_forced_tui_without_terminal_controls() {
    let output = run_compiler(&["unused.map", "--tui"]);

    assert!(
        !output.status.success(),
        "--tui on captured streams must fail"
    );
    assert_plain_bytes("forced TUI stdout", &output.stdout);
    assert_plain_bytes("forced TUI stderr", &output.stderr);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--tui requires stdin, stdout, and stderr to all be attached to terminals"),
        "forced TUI failure must explain the terminal requirement:\n{stderr}",
    );
}

// Regression: successful plain builds finalized their warning tally before
// reporting an over-budget cache live set.
#[test]
fn successful_plain_cache_budget_warning_precedes_exact_final_tally() {
    let workspace = workspace_root();
    let input = workspace.join("content/dev/maps/wedge-shared-plane.map");
    let temp = TempBuildDir::new();
    let cache_dir = temp.0.join("cache");

    let run = |name: &str, cache_budget: &str, build_mode: Option<&str>| {
        let output_path = temp.0.join(format!("{name}.prl"));
        let mut command = prl_build();
        command
            // Isolate the cache-reporting contract from fixture diagnostics
            // such as the warm-SH approximation and missing-light warnings.
            .env("RUST_LOG", "off,prl_build::cache=warn")
            .arg(&input)
            .arg("-o")
            .arg(&output_path)
            .arg("--no-tui")
            .arg("--cache-dir")
            .arg(&cache_dir)
            .arg("--cache-max-size")
            .arg(cache_budget)
            .arg("-j")
            .arg("1");
        if let Some(build_mode) = build_mode {
            command.arg(build_mode);
        }
        command.output().expect("spawn cache-reporting prl-build")
    };

    let over_budget = run("over-budget", "1", None);
    assert_success(&over_budget, 1);
    let over_stdout = String::from_utf8_lossy(&over_budget.stdout);
    let over_stderr = String::from_utf8_lossy(&over_budget.stderr);
    assert_eq!(warning_count(&over_stdout), 1);
    assert_eq!(
        count_occurrences(&over_stdout, "[cache] spared set"),
        1,
        "the final warning history must contain one cache-budget record:\n{over_stdout}"
    );
    assert_eq!(
        count_occurrences(&over_stderr, "[cache] spared set"),
        1,
        "the live plain stream must emit the cache-budget record once:\n{over_stderr}"
    );

    for (name, budget, mode) in [
        ("under-budget", "2GiB", None),
        ("no-cache", "1", Some("--no-cache")),
        ("release", "1", Some("--release")),
    ] {
        let output = run(name, budget, mode);
        assert_success(&output, 1);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            warning_count(&stdout),
            0,
            "{name} must finish with a silent warning tally:\n{stdout}"
        );
        assert_eq!(
            count_occurrences(&stdout, "[cache] spared set"),
            0,
            "{name} final warning history must omit the cache-budget warning:\n{stdout}"
        );
        assert_eq!(
            count_occurrences(&stderr, "[cache] spared set"),
            0,
            "{name} live stream must omit the cache-budget warning:\n{stderr}"
        );
    }
}

/// The Build Summary's row labels through `Total`, each row checked
/// against its format: the label padded to the widest label (at least 15),
/// the duration in hundredths, then, on a stage row with counts, its cached
/// share and SI counts.
fn summary_labels(stdout: &str) -> Vec<&str> {
    let lines = stdout
        .lines()
        .skip_while(|line| *line != "Build Summary:")
        .skip(1);
    let mut labels = Vec::new();
    let mut rows = Vec::new();

    for line in lines {
        assert!(line.starts_with("  "), "summary row: {line:?}");
        let duration = line
            .split_ascii_whitespace()
            .find(|token| {
                token
                    .strip_suffix('s')
                    .and_then(|seconds| seconds.split_once('.'))
                    .is_some_and(|(whole, fraction)| {
                        fraction.len() == 2
                            && whole.chars().all(|c| c.is_ascii_digit())
                            && fraction.chars().all(|c| c.is_ascii_digit())
                    })
            })
            .unwrap_or_else(|| panic!("summary row must contain a duration: {line:?}"));
        let duration_start = line
            .find(&format!(" {duration}"))
            .expect("duration token must occur in its summary row");
        let label = line[2..duration_start].trim_end();
        let seconds: f32 = duration
            .strip_suffix('s')
            .and_then(|seconds| seconds.parse().ok())
            .expect("summary duration must be numeric");
        labels.push(label);
        rows.push((line, label, seconds));
        if label == "Total" {
            break;
        }
    }

    let column = labels
        .iter()
        .map(|label| label.chars().count())
        .fold(15, usize::max);
    for (line, label, seconds) in rows {
        let row = format!("  {label:<column$} {seconds:>6.2}s");
        let counts = line
            .strip_prefix(&row)
            .unwrap_or_else(|| panic!("Build Summary row formatting drifted: {line:?}"));
        assert!(
            counts.is_empty() || (counts.contains("% cached") && counts.contains(" fresh of ")),
            "Build Summary row counts drifted: {line:?}",
        );
    }

    labels
}

fn warning_count(stdout: &str) -> usize {
    let summary_offset = stdout
        .find("Build Summary:")
        .expect("successful compiler output must contain a Build Summary");
    let warning_offset = stdout
        .rfind("Warnings: ")
        .expect("plain compiler output must end with a warning tally section");
    assert!(
        warning_offset > summary_offset,
        "warning tally must follow the successful Build Summary",
    );
    stdout[warning_offset..]
        .lines()
        .find_map(|line| line.strip_prefix("Warnings: "))
        .expect("warning tally section must begin with its count")
        .parse()
        .expect("warning tally must be an integer")
}

/// Real-map projection gate for the default-spacing warren. The budget admits
/// the movers' poses (about 62 MB), whose own gate runs first, and is far under
/// the delta stages' peak. So the build refuses after the production CSR plan
/// but before base SH, which keeps this practical to run whenever animated
/// reach policy or the probe lattice changes.
#[test]
#[ignore = "real warren CSR projection; run on demand with -- --ignored"]
fn warren_over_budget_projects_current_membership_before_base_sh_bake() {
    const BUDGET: u64 = 1 << 30;
    let workspace = workspace_root();
    let input = workspace.join("content/dev/maps/stress-warren-hallway-inspection.map");
    assert!(input.is_file(), "fixture map missing: {}", input.display());

    let temp = TempBuildDir::new();
    let output_path = temp.0.join("must-not-be-written.prl");
    let output = prl_build()
        .env("RUST_LOG", "info")
        .arg(&input)
        .arg("-o")
        .arg(&output_path)
        .arg("--no-cache")
        .arg("--no-tui")
        .arg("--verbose")
        .arg("--sh-probe-spacing")
        .arg("1.0")
        .arg("--lightmap-density")
        .arg("0.25")
        .arg("--working-set-max-size")
        .arg(BUDGET.to_string())
        .output()
        .expect("spawn current-policy warren projection");
    assert!(
        !output.status.success(),
        "a projection over the budget must refuse before baking"
    );

    let diagnostic = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    eprintln!("{diagnostic}");
    assert_eq!(
        count_occurrences(&diagnostic, "derived animated-bake reservation"),
        3,
        "the generated script targets exactly three of the six animated warren lights:\n{diagnostic}",
    );
    let dense_bytes = |section: &str| {
        let marker = format!("{section} dense ");
        assert_eq!(
            count_occurrences(&diagnostic, &marker),
            1,
            "projection must report {section} exactly once:\n{diagnostic}",
        );
        diagnostic
            .split_once(&marker)
            .and_then(|(_, tail)| tail.split_once(" bytes"))
            .and_then(|(bytes, _)| bytes.parse::<u64>().ok())
            .unwrap_or_else(|| {
                panic!("projection must report dense bytes after `{marker}`:\n{diagnostic}")
            })
    };
    assert_eq!(dense_bytes("DeltaShVolumes (id 27)"), 263_098_368);
    assert_eq!(dense_bytes("DirectShDeltaVolumes (id 41)"), 1_263_651_840);
    assert_eq!(
        dense_bytes("AnimatedDirectShDeltaVolumes (id 45)"),
        149_091_840
    );

    let refusal_marker = "SH delta working-set gate refused before dense baking: estimated peak ";
    assert_eq!(
        count_occurrences(&diagnostic, refusal_marker),
        1,
        "projection must emit one pre-base-SH refusal diagnostic:\n{diagnostic}",
    );
    let refusal = diagnostic
        .split_once(refusal_marker)
        .map(|(_, refusal)| refusal)
        .expect("projection diagnostic must expose its refusal details");
    let (peak, refusal) = refusal
        .split_once(&format!(" bytes exceeds budget {BUDGET} bytes ("))
        .and_then(|(peak, tail)| peak.parse::<u64>().ok().map(|peak| (peak, tail)))
        .expect("projection refusal must expose the estimated peak over the budget");
    let (cumulative, copy_chain_factor, carried) = refusal
        .split_once(" cumulative dense bytes × copy-chain factor ")
        .and_then(|(cumulative, factor)| {
            let (factor, carried) = factor.split_once(") plus ")?;
            let carried = carried
                .split_once(" bytes the mover probe channel carries")?
                .0;
            Some((
                cumulative.parse::<u64>().ok()?,
                factor.parse::<u64>().ok()?,
                carried.parse::<u64>().ok()?,
            ))
        })
        .expect(
            "projection refusal must expose cumulative dense bytes, copy-chain factor and the \
             bytes the mover probe channel carries",
        );
    assert_eq!(cumulative, 1_675_842_048);
    assert_eq!(copy_chain_factor, 3);
    // The copy chain, 5,027,526,144 bytes, plus what the map's movers carry
    // through the delta stages.
    assert_eq!(peak, cumulative * copy_chain_factor + carried);
    assert!(
        !diagnostic.contains("SH volume bake..."),
        "a projection over the budget must refuse before the base-SH ray stage:\n{diagnostic}",
    );
    assert!(
        !output_path.exists(),
        "a refused plan-only projection must not emit a PRL",
    );
}

// Regression: throttling and non-TTY reporting were previously verified only
// by manual runs, leaving output determinism and the CLI text contract exposed.
#[test]
#[ignore = "two cold prl-build bakes; run on demand with -- --ignored"]
fn plain_cli_is_deterministic_and_preserves_progress_summary_contracts() {
    let workspace = workspace_root();
    let input = workspace.join("content/dev/maps/specular-shadowmask-capture.map");
    assert!(input.is_file(), "fixture map missing: {}", input.display());

    let temp = TempBuildDir::new();
    let serial_prl = temp.0.join("serial.prl");
    let parallel_prl = temp.0.join("parallel.prl");
    let parallel_jobs = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1);

    let serial = compile_fixture(&input, &serial_prl, 1);
    assert_success(&serial, 1);
    let parallel = compile_fixture(&input, &parallel_prl, parallel_jobs);
    assert_success(&parallel, parallel_jobs);

    let serial_bytes = std::fs::read(&serial_prl).expect("read serial PRL");
    let parallel_bytes = std::fs::read(&parallel_prl).expect("read parallel PRL");
    assert_eq!(
        serial_bytes, parallel_bytes,
        "-j 1 and -j {parallel_jobs} must produce byte-identical PRLs with all other flags fixed",
    );

    let mut warning_counts = Vec::new();
    for (name, output) in [("serial", &serial), ("parallel", &parallel)] {
        assert_plain_bytes(&format!("{name} stdout"), &output.stdout);
        assert_plain_bytes(&format!("{name} stderr"), &output.stderr);

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            summary_labels(&stdout),
            SUMMARY_LABELS,
            "Build Summary row labels or order drifted for the {name} build",
        );
        warning_counts.push(warning_count(&stdout));
        assert!(
            stderr.lines().any(|line| {
                line.contains("Lightmap Bake:") && line.contains('%') && line.contains("ETA")
            }),
            "{name} non-TTY stderr must contain a discrete lightmap percent/ETA progress line:\n{stderr}",
        );
        assert!(
            stderr.lines().any(|line| {
                line.contains("ShadowmaskAtlas:") && line.contains('%') && line.contains("ETA")
            }),
            "{name} non-TTY stderr must contain live shadowmask percent/ETA progress:\n{stderr}",
        );
    }
    assert_eq!(
        warning_counts[0], warning_counts[1],
        "throttling must not change the warning tally",
    );
}

// Acceptance row 8: reflection-probe capture, light share included, is
// independent of the worker count. The fixture holds a pool under an
// animated light, an animated sdf light and a bake-only animated light.
#[test]
#[ignore = "two cold prl-build bakes; run on demand with -- --ignored"]
fn reflection_probes_are_byte_identical_at_one_and_four_jobs() {
    let temp = TempBuildDir::new();
    let maps = temp.0.join("maps");
    std::fs::create_dir(&maps).expect("create fixture maps directory");
    let input = maps.join("reflection_probe_lights.map");
    std::fs::write(&input, include_str!("fixtures/reflection_probe_lights.map"))
        .expect("write fixture map");
    let serial_prl = temp.0.join("serial.prl");
    let parallel_prl = temp.0.join("parallel.prl");

    let serial = compile_fixture(&input, &serial_prl, 1);
    assert_success(&serial, 1);
    let parallel = compile_fixture(&input, &parallel_prl, 4);
    assert_success(&parallel, 4);

    let id = postretro_level_format::SectionId::ReflectionProbes as u32;
    let serial = section_payloads(&serial_prl);
    let parallel = section_payloads(&parallel_prl);
    let probes = serial.get(&id).expect("the pool emits section 54");
    let decoded =
        postretro_level_format::reflection_probes::ReflectionProbesSection::from_bytes(&probes.1)
            .expect("section 54 decodes");
    assert!(
        decoded.probes[0].lights.iter().any(|light| light.is_used()),
        "the capture stores light shares"
    );
    assert_eq!(
        Some(probes),
        parallel.get(&id),
        "-j 1 and -j 4 must emit byte-identical section 54"
    );
}

// Regression: a second layer-cache traversal could hide after the fused stage
// returned because later-stage reporting did not identify that exact boundary.
#[test]
#[ignore = "one cold and one warm full-pipeline prl-build bake; run on demand with -- --ignored"]
fn full_pipeline_closes_layer_cache_reads_at_the_fused_return_boundary() {
    let workspace = workspace_root();
    let fixture = workspace.join("content/dev/maps/specular-shadowmask-capture.map");
    assert!(
        fixture.is_file(),
        "fixture map missing: {}",
        fixture.display()
    );

    let temp = TempBuildDir::new();
    let cold = compile_fixture_for_layer_cache_order(
        &fixture,
        &temp.0.join("cold.prl"),
        None,
        false,
        true,
    );
    assert_success(&cold, 1);
    let cold_stderr = String::from_utf8_lossy(&cold.stderr);
    let cold_shadow_stage = cold_stderr
        .find("Shadowmask atlas bake...")
        .expect("cold build must publish live shadowmask progress");
    let cold_fused_return = cold_stderr
        .find("[Compiler] fused lightmap/shadowmask stage returned")
        .expect("cold build must publish the exact fused-return sentinel");
    let cold_packing_stage = cold_stderr
        .find("Packing and writing...")
        .expect("cold build must reach the later packing stage");
    assert!(
        !cold_stderr.contains("[cache] lightmap_layer "),
        "the cache-disabled cold path must never attempt a layer-cache read:\n{cold_stderr}"
    );
    assert!(
        cold_shadow_stage < cold_fused_return && cold_fused_return < cold_packing_stage,
        "the cold fused-return sentinel must follow live shadowmask work and precede packing"
    );

    let cache_dir = temp.0.join("cache");
    let seeded = compile_fixture_for_layer_cache_order(
        &fixture,
        &temp.0.join("seeded.prl"),
        Some(&cache_dir),
        false,
        true,
    );
    assert_success(&seeded, 1);

    let warm = compile_fixture_for_layer_cache_order(
        &fixture,
        &temp.0.join("warm.prl"),
        Some(&cache_dir),
        true,
        false,
    );
    assert_success(&warm, 1);
    let warm_stderr = String::from_utf8_lossy(&warm.stderr);
    let shadow_stage = warm_stderr
        .find("Shadowmask atlas bake...")
        .expect("warm build must publish live shadowmask progress");
    let fused_return = warm_stderr
        .find("[Compiler] fused lightmap/shadowmask stage returned")
        .expect("warm build must publish the exact fused-return sentinel");
    let packing_stage = warm_stderr
        .find("Packing and writing...")
        .expect("warm build must reach the later packing stage");
    assert!(
        shadow_stage < fused_return && fused_return < packing_stage,
        "the warm fused-return sentinel must follow live shadowmask work and precede packing"
    );

    let layer_accesses: Vec<_> = warm_stderr
        .match_indices("[cache] lightmap_layer ")
        .map(|(offset, _)| offset)
        .collect();
    assert!(
        !layer_accesses.is_empty(),
        "the re-keyed warm section must exercise layer-cache probes:\n{warm_stderr}"
    );
    assert!(
        warm_stderr.contains("[cache] lightmap_section miss"),
        "the irradiance-format change must miss the whole lightmap memo:\n{warm_stderr}"
    );
    assert!(
        warm_stderr.contains("[cache] shadowmask_atlas hit"),
        "the irradiance-format change must leave the shadowmask memo keyed identically:\n{warm_stderr}"
    );
    assert!(
        warm_stderr.contains("[cache] lightmap_layer hit"),
        "the irradiance-format change must retain and read an unchanged layer cache entry:\n{warm_stderr}"
    );
    assert!(
        !warm_stderr.contains("[cache] lightmap_layer miss"),
        "the section-only re-key must not invalidate any layer partition:\n{warm_stderr}"
    );
    assert!(
        layer_accesses
            .iter()
            .all(|&offset| shadow_stage < offset && offset < fused_return),
        "every warm layer-cache probe must occur inside the fused stage, before its exact return sentinel:\n{warm_stderr}"
    );

    let warm_bytes = std::fs::read(temp.0.join("warm.prl")).expect("read warm pipeline output");
    let mut warm_cursor = Cursor::new(warm_bytes);
    let warm_meta = read_container(&mut warm_cursor).expect("decode warm pipeline output");
    assert!(
        warm_meta
            .find_section(SectionId::ShadowmaskAtlas as u32)
            .is_some(),
        "the warm proof fixture must exercise and pack ShadowmaskAtlas"
    );
}

/// The v11 node-aware stored base atlas must be deterministic at the compiler seam:
/// `--no-cache` selects the monolithic bake and the pipeline then chooses the
/// uncompressed debug payload or default BC6H payload. `gate-heavily-lit` keeps
/// the four cold bakes representative without making the regular test target
/// expensive.
#[test]
#[ignore = "four cold prl-build bakes on gate-heavily-lit; run on demand with -- --ignored"]
fn gate_heavily_lit_cold_compact_sh_output_is_deterministic() {
    let workspace = workspace_root();
    let input = workspace.join("content/dev/maps/gate-heavily-lit.map");
    assert!(input.is_file(), "fixture map missing: {}", input.display());

    let temp = TempBuildDir::new();
    let uncompressed_a = temp.0.join("uncompressed-a.prl");
    let uncompressed_b = temp.0.join("uncompressed-b.prl");
    let bc6h_a = temp.0.join("bc6h-a.prl");
    let bc6h_b = temp.0.join("bc6h-b.prl");

    // Each bake's id 34 decodes whole, so it keeps its body.
    for output in [&uncompressed_a, &uncompressed_b] {
        let build = compile_fixture_with_irradiance_format(
            &input,
            output,
            1,
            true,
            Some(1),
            &["--whole-load-sh"],
        );
        assert_success(&build, 1);
    }
    assert_eq!(
        std::fs::read(&uncompressed_a).expect("read first uncompressed PRL"),
        std::fs::read(&uncompressed_b).expect("read second uncompressed PRL"),
        "two uncompressed --no-cache bakes must be byte-identical",
    );
    let uncompressed_section = read_sh_volume(&uncompressed_a);
    assert_eq!(
        uncompressed_section.irradiance_format, IRRADIANCE_FORMAT_RGBA16F,
        "--uncompressed-irradiance must preserve the compact RGBA16F payload",
    );

    for output in [&bc6h_a, &bc6h_b] {
        let build = compile_fixture_with_irradiance_format(
            &input,
            output,
            1,
            false,
            Some(1),
            &["--whole-load-sh"],
        );
        assert_success(&build, 1);
    }
    let first_bc6h = read_sh_volume(&bc6h_a);
    let second_bc6h = read_sh_volume(&bc6h_b);
    assert_eq!(first_bc6h.irradiance_format, IRRADIANCE_FORMAT_BC6H);
    assert_eq!(second_bc6h.irradiance_format, IRRADIANCE_FORMAT_BC6H);
    assert_eq!(
        first_bc6h.compact_atlas.len(),
        second_bc6h.compact_atlas.len(),
        "lossy BC6H output is gated on stable compact-section length, not byte identity",
    );
}

fn compile_overlap_fixture(output: &Path, cache_dir: &Path, verbose: bool) -> Output {
    let mut command = prl_build();
    command
        .env("RUST_LOG", "info")
        .arg(workspace_root().join("content/dev/maps/shadowmask-groups-capture.map"))
        .arg("-o")
        .arg(output)
        .arg("--no-tui")
        .arg("--sh-probe-spacing")
        .arg("4")
        .arg("--lightmap-density")
        .arg("0.25")
        .arg("--cache-dir")
        .arg(cache_dir);
    if verbose {
        command.arg("--verbose");
    }
    command.output().expect("spawn prl-build")
}

fn owner_demand_lines(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|line| line.contains("[ShadowmaskAtlas] peak per-face owner demand:"))
        .collect()
}

// Regression: the CLI guard still expected the retired per-texel conflict graph metric.
// The ownership memo retains per-face demand so hits and misses report the same value.
#[test]
#[ignore = "one cold and two warm prl-build bakes; run on demand with -- --ignored"]
fn verbose_bakes_report_peak_face_owner_demand_on_miss_and_hit_and_quiet_bakes_do_not() {
    let temp = TempBuildDir::new();
    let cache_dir = temp.0.join("cache");

    let cold = compile_overlap_fixture(&temp.0.join("cold.prl"), &cache_dir, true);
    assert_success(&cold, 1);
    let cold_stderr = String::from_utf8_lossy(&cold.stderr);
    assert!(
        cold_stderr.contains("[cache] shadowmask_atlas miss"),
        "{cold_stderr}"
    );
    let cold_lines = owner_demand_lines(&cold_stderr);
    assert_eq!(
        cold_lines.len(),
        1,
        "one owner-demand line per verbose bake:\n{cold_stderr}"
    );
    assert!(
        cold_lines[0].contains("4 candidate light(s) on one face (capacity 4)")
            && cold_lines[0].contains("0 light(s) dropped above the floor"),
        "four overlapping lights must report per-face demand 4 without drops: {}",
        cold_lines[0]
    );

    let warm = compile_overlap_fixture(&temp.0.join("warm.prl"), &cache_dir, true);
    assert_success(&warm, 1);
    let warm_stderr = String::from_utf8_lossy(&warm.stderr);
    assert!(
        warm_stderr.contains("[cache] shadowmask_atlas hit"),
        "{warm_stderr}"
    );
    let peak_text = |line: &str| {
        line.split("[ShadowmaskAtlas] ")
            .nth(1)
            .expect("owner-demand line carries its tag")
            .to_string()
    };
    assert_eq!(
        owner_demand_lines(&warm_stderr)
            .into_iter()
            .map(peak_text)
            .collect::<Vec<_>>(),
        vec![peak_text(cold_lines[0])],
        "a memo hit must report the cold bake's value"
    );

    let quiet = compile_overlap_fixture(&temp.0.join("quiet.prl"), &cache_dir, false);
    assert_success(&quiet, 1);
    let quiet_stderr = String::from_utf8_lossy(&quiet.stderr);
    let quiet_stdout = String::from_utf8_lossy(&quiet.stdout);
    assert!(
        owner_demand_lines(&quiet_stderr).is_empty()
            && owner_demand_lines(&quiet_stdout).is_empty(),
        "a non-verbose bake gains no owner-demand line"
    );
}
