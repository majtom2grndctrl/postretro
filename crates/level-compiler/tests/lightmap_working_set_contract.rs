//! Shared CLI working-set budget, from projection through warm memo admission.
//! See: context/plans/done/lighting-scale--lightmap-layer-budget-gate.

mod prl_build_support;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::{SectionId, read_container, read_section_data};

use prl_build_support::{REACH_VERIFY_ENV, prl_build};

const SH_ADMITTED: &str = "SH delta working-set gate: estimated peak ";
const SH_REFUSED: &str = "SH delta working-set gate refused before dense baking: estimated peak ";
const SH_BASE_ADMITTED: &str = "SH base working-set gate: estimated peak ";
const SH_BASE_REFUSED: &str =
    "SH base working-set gate refused before patch shading: estimated peak ";
const LIGHTMAP_ADMITTED: &str = "Lightmap working-set gate: predicted ";
const LIGHTMAP_OVERRUN: &str = "Lightmap working-set gate: predicted overrun of ";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned()
}

fn fixture() -> PathBuf {
    workspace().join("content/dev/maps/test_animated_weight_maps_mixed.map")
}

fn diagnostic(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn command(input: &Path, output: &Path, scratch: &Path) -> Command {
    let mut command = prl_build();
    command
        .current_dir(workspace())
        .env("RUST_LOG", "info")
        .env("NO_COLOR", "1")
        .arg(input)
        .arg("-o")
        .arg(output)
        .args([
            "--no-tui",
            "--verbose",
            "--sh-probe-spacing",
            "4",
            // Fine enough that the lightmap stage's other terms stay above
            // both SH gates' predictions, so a budget at the SH gates
            // admits partitions one at a time. The SH base gate prices each
            // worker's probe brick with every sample's hits and its
            // ray-chunk memo entry.
            "--lightmap-density",
            "0.03125",
            "--soft-shadow-samples",
            "4",
            "--uncompressed-irradiance",
            "-j",
            "1",
        ])
        .arg("--baked-root")
        .arg(scratch.join("baked"));
    command
}

fn build(
    input: &Path,
    scratch: &Path,
    label: &str,
    cache: Option<&Path>,
    budget: Option<u64>,
) -> (Output, PathBuf) {
    build_with_verify(input, scratch, label, cache, budget, true)
}

/// Like `build`, with reach verify mode on or off. A bake whose test
/// asserts `lightmap_section` misses or hits passes `false`: verify mode
/// never reads the memo, so it would log a bypass instead.
fn build_with_verify(
    input: &Path,
    scratch: &Path,
    label: &str,
    cache: Option<&Path>,
    budget: Option<u64>,
    verify: bool,
) -> (Output, PathBuf) {
    let output_path = scratch.join(format!("{label}.prl"));
    let mut command = command(input, &output_path, scratch);
    if !verify {
        command.env(REACH_VERIFY_ENV, "0");
    }
    if let Some(cache) = cache {
        command.arg("--cache-dir").arg(cache);
    } else {
        command.arg("--no-cache");
    }
    if let Some(budget) = budget {
        command
            .arg("--working-set-max-size")
            .arg(budget.to_string());
    }
    (
        command
            .output()
            .expect("run tiny compiler contract fixture"),
        output_path,
    )
}

fn admitted_bytes(log: &str, marker: &str) -> u64 {
    assert_eq!(
        log.matches(marker).count(),
        1,
        "expected one admission line: {log}"
    );
    let tail = log.split_once(marker).unwrap().1;
    let line = tail.lines().next().unwrap();
    assert!(line.contains(", admitted"), "gate was not admitted: {line}");
    tail.split_once(" bytes")
        .unwrap()
        .0
        .parse()
        .expect("gate reports exact bytes")
}

fn assert_success(output: &Output) -> String {
    let log = diagnostic(output);
    assert!(output.status.success(), "tiny compile failed: {log}");
    log
}

fn assert_before_lightmap_work(log: &str) {
    for marker in [
        "[cache] lightmap_section",
        "[cache] shadowmask_atlas",
        "[cache] lightmap_layer",
        "[ShadowmaskAtlas] cut-face estimate:",
    ] {
        assert!(
            !log.contains(marker),
            "refusal ran lightmap work `{marker}`: {log}"
        );
    }
}

/// Markers of the work an SH gate refusal must precede: the colour-space
/// validation and the material stage's texture bakes (the class pass reads
/// diffuses earlier and bakes none), the static emitter tests, and the SH
/// base bake's patch shading and rays.
fn assert_before_sh_work(log: &str) {
    for marker in [
        "Texture color-space validation...",
        "World material bake...",
        "Embedded-emitter classification:",
        "SH volume bake...",
    ] {
        assert!(
            !log.contains(marker),
            "refusal ran SH work `{marker}`: {log}"
        );
    }
    assert_before_lightmap_work(log);
}

/// The one line `marker` opens, which must say the gate refused.
fn refused_bytes(log: &str, marker: &str) -> u64 {
    assert_eq!(
        log.matches(marker).count(),
        1,
        "expected one refusal line: {log}"
    );
    let tail = log.split_once(marker).unwrap().1;
    let line = tail.lines().next().unwrap();
    assert!(line.contains(", refused"), "gate was not refused: {line}");
    tail.split_once(" bytes")
        .unwrap()
        .0
        .parse()
        .expect("gate reports exact bytes")
}

/// One SH gate as its log lines name it, and its seed build's prediction.
#[derive(Clone, Copy, Debug)]
struct ShGate {
    /// Opens the gate's verdict line, admitted or refused.
    verdict: &'static str,
    /// Opens the gate's named refusal error.
    refused: &'static str,
    bytes: u64,
}

/// Both SH gates' seed predictions, cheaper first: the order the pipeline
/// checks them in, whichever gate the fixture prices lower.
fn sh_gates_cheaper_first(log: &str) -> (ShGate, ShGate) {
    let base = ShGate {
        verdict: SH_BASE_ADMITTED,
        refused: SH_BASE_REFUSED,
        bytes: admitted_bytes(log, SH_BASE_ADMITTED),
    };
    let delta = ShGate {
        verdict: SH_ADMITTED,
        refused: SH_REFUSED,
        bytes: admitted_bytes(log, SH_ADMITTED),
    };
    assert!(
        base.bytes > 0 && delta.bytes > 0 && base.bytes != delta.bytes,
        "the fixture must tell the two SH gates apart: {log}"
    );
    if base.bytes < delta.bytes {
        (base, delta)
    } else {
        (delta, base)
    }
}

// The SH base gate admits at its own logged
// prediction and refuses one byte under it by name, before any texture
// bake, emitter test, patch shading or SH ray, cold and warm. Both SH gates
// predict first and check cheapest first, whichever that is: a budget
// between them refuses by the one it fails, and a budget under both by the
// cheaper one.
#[test]
fn sh_base_working_set_gate_refuses_by_name_at_exact_boundary_cold_and_warm() {
    let scratch = tempfile::tempdir().unwrap();
    let cache = scratch.path().join("cache");
    let input = fixture();
    let (seed, _) = build(&input, scratch.path(), "seed", Some(&cache), None);
    let log = assert_success(&seed);
    let (cheaper, dearer) = sh_gates_cheaper_first(&log);
    assert!(
        log.find(cheaper.verdict).unwrap() < log.find(dearer.verdict).unwrap(),
        "the cheaper gate is checked first: {log}"
    );

    for (label, stage_cache) in [("cold", None), ("warm", Some(cache.as_path()))] {
        // Between the predictions: the cheaper gate admits, the dearer
        // refuses by its own name.
        for budget in [cheaper.bytes, dearer.bytes - 1] {
            let (between, path) = build(
                &input,
                scratch.path(),
                &format!("{label}-between-{budget}"),
                stage_cache,
                Some(budget),
            );
            let log = diagnostic(&between);
            assert!(!between.status.success() && !path.exists(), "{log}");
            assert_eq!(admitted_bytes(&log, cheaper.verdict), cheaper.bytes);
            assert_eq!(refused_bytes(&log, dearer.verdict), dearer.bytes);
            assert!(
                log.contains(&format!(
                    "{}{} bytes exceeds budget {budget} bytes",
                    dearer.refused, dearer.bytes
                )),
                "{label}: {log}"
            );
            assert!(!log.contains(cheaper.refused), "{label}: {log}");
            assert_before_sh_work(&log);
        }

        // Under both: the cheaper gate refuses by its own name, and the
        // dearer one is never checked.
        let budget = cheaper.bytes - 1;
        let (below, path) = build(
            &input,
            scratch.path(),
            &format!("{label}-below-both"),
            stage_cache,
            Some(budget),
        );
        let log = diagnostic(&below);
        assert!(!below.status.success() && !path.exists(), "{log}");
        assert_eq!(refused_bytes(&log, cheaper.verdict), cheaper.bytes);
        assert!(
            log.contains(&format!(
                "{}{} bytes exceeds budget {budget} bytes",
                cheaper.refused, cheaper.bytes
            )),
            "{label}: {log}"
        );
        assert!(
            !log.contains(dearer.verdict) && !log.contains(dearer.refused),
            "{label}: the dearer gate is checked after the cheaper one: {log}"
        );
        assert_before_sh_work(&log);
    }
}

/// The number of bytes `log`'s lightmap gate line names after `field`.
fn lightmap_field(log: &str, field: &str) -> u64 {
    let line = log
        .lines()
        .find(|line| line.contains(LIGHTMAP_ADMITTED))
        .expect("one lightmap gate line");
    line.split_once(field)
        .unwrap_or_else(|| panic!("`{field}` in {line}"))
        .1
        .split_once(" bytes")
        .unwrap()
        .0
        .parse()
        .expect("gate reports exact bytes")
}

/// The overrun warning's predicted bytes. The Build Summary repeats each
/// warning, so every copy names the same bytes.
fn overrun_bytes(log: &str) -> u64 {
    let bytes: Vec<u64> = log
        .lines()
        .filter(|line| line.contains(LIGHTMAP_OVERRUN))
        .map(|line| {
            assert!(line.contains("WARN"), "the overrun warns: {line}");
            assert!(line.contains("the stage completes"), "{line}");
            line.split_once(LIGHTMAP_OVERRUN)
                .unwrap()
                .1
                .split_once(" bytes")
                .unwrap()
                .0
                .parse()
                .unwrap()
        })
        .collect();
    assert!(!bytes.is_empty(), "expected an overrun line: {log}");
    assert!(bytes.iter().all(|&b| b == bytes[0]), "{log}");
    bytes[0]
}

// The lightmap gate reports and never refuses. At its logged prediction it
// admits, cold and warm (the warm build serving its memos); one byte under
// the other terms plus the largest partition, it reports a predicted overrun
// of exactly that and the build completes, equal to the admitted build, cold
// and warm; at the SH gates' budget, below the lightmap's other terms, the
// build completes and equals it too. One byte under the SH budget still
// refuses by the SH gate's name before any lightmap line.
#[test]
fn shared_working_set_cli_reaches_lightmap_gate_which_reports_and_completes_cold_and_warm() {
    let scratch = tempfile::tempdir().unwrap();
    let cache = scratch.path().join("cache");
    let input = fixture();
    // The seed asserts `lightmap_section` and `shadowmask_atlas` misses.
    let (seed, _) = build_with_verify(&input, scratch.path(), "seed", Some(&cache), None, false);
    let log = assert_success(&seed);
    let delta = admitted_bytes(&log, SH_ADMITTED);
    let base = admitted_bytes(&log, SH_BASE_ADMITTED);
    // The budget both SH gates admit at: the dearer one's prediction.
    let (_, dearer_sh) = sh_gates_cheaper_first(&log);
    let sh = dearer_sh.bytes;
    let lightmap = admitted_bytes(&log, LIGHTMAP_ADMITTED);
    let other = lightmap_field(&log, "other terms ");
    let largest = lightmap_field(&log, "largest partition ");
    let boundary = other + largest;
    assert!(
        sh < other && boundary <= lightmap,
        "fixture must put the SH gates under the lightmap's other terms: {log}"
    );
    assert!(log.contains("[cache] lightmap_section miss"), "{log}");
    assert!(log.contains("[cache] shadowmask_atlas miss"), "{log}");
    let admission = log
        .split_once(LIGHTMAP_ADMITTED)
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    let layers: u32 = admission
        .split_once(" bytes, ")
        .unwrap()
        .1
        .split_once(" bytes, ")
        .unwrap()
        .1
        .split_once(" packed bake layers")
        .unwrap()
        .0
        .parse()
        .unwrap();
    assert!(layers > 0);

    let mut reference: Option<Vec<u8>> = None;
    let mut same = |path: &Path, what: &str| {
        let bytes = std::fs::read(path).expect("PRL");
        match &reference {
            None => reference = Some(bytes),
            Some(reference) => assert!(&bytes == reference, "{what} differs"),
        }
    };
    for (label, stage_cache) in [("cold", None), ("warm", Some(cache.as_path()))] {
        // The warm bakes assert memo hits.
        let (at_budget, path) = build_with_verify(
            &input,
            scratch.path(),
            &format!("{label}-at"),
            stage_cache,
            Some(lightmap),
            stage_cache.is_none(),
        );
        let at_log = assert_success(&at_budget);
        same(&path, &format!("{label} at the prediction"));
        assert_eq!(admitted_bytes(&at_log, LIGHTMAP_ADMITTED), lightmap);
        assert_eq!(admitted_bytes(&at_log, SH_ADMITTED), delta);
        assert_eq!(admitted_bytes(&at_log, SH_BASE_ADMITTED), base);
        assert!(
            at_log.contains(&format!(
                "budget {lightmap} bytes, {layers} packed bake layers, admitted"
            )),
            "{at_log}"
        );
        if stage_cache.is_some() {
            assert!(at_log.contains("[cache] lightmap_section hit"), "{at_log}");
            assert!(at_log.contains("[cache] shadowmask_atlas hit"), "{at_log}");
        }

        let (below, path) = build_with_verify(
            &input,
            scratch.path(),
            &format!("{label}-below"),
            stage_cache,
            Some(boundary - 1),
            stage_cache.is_none(),
        );
        let below_log = assert_success(&below);
        same(&path, &format!("{label} one byte under the boundary"));
        assert_eq!(overrun_bytes(&below_log), boundary, "{below_log}");
        assert!(
            below_log.contains(&format!(
                "{LIGHTMAP_OVERRUN}{boundary} bytes, budget {} bytes, {layers} packed bake layers",
                boundary - 1
            )),
            "{below_log}"
        );
        assert_eq!(admitted_bytes(&below_log, SH_ADMITTED), delta);
        assert_eq!(admitted_bytes(&below_log, SH_BASE_ADMITTED), base);
        if stage_cache.is_some() {
            assert!(
                below_log.contains("[cache] lightmap_section hit"),
                "{below_log}"
            );
        }
    }

    let (at_sh, path) = build(&input, scratch.path(), "at-sh", None, Some(sh));
    let log = assert_success(&at_sh);
    same(&path, "at the SH budget");
    assert_eq!(admitted_bytes(&log, SH_ADMITTED), delta);
    assert_eq!(admitted_bytes(&log, SH_BASE_ADMITTED), base);
    assert_eq!(overrun_bytes(&log), boundary);
    assert!(
        log.contains("reach the budget alone, so partitions are admitted one at a time"),
        "{log}"
    );

    let (below_sh, path) = build(&input, scratch.path(), "below-sh", None, Some(sh - 1));
    let log = diagnostic(&below_sh);
    assert!(!below_sh.status.success() && !path.exists(), "{log}");
    assert!(
        log.contains(&format!(
            "{}{sh} bytes exceeds budget {} bytes",
            dearer_sh.refused,
            sh - 1
        )),
        "{log}"
    );
    assert!(!log.contains(LIGHTMAP_ADMITTED), "{log}");
    assert_before_sh_work(&log);
}

#[test]
fn retired_working_set_flag_is_rejected() {
    let scratch = tempfile::tempdir().unwrap();
    let retired = ["--sh", "delta", "working", "set", "max", "size"].join("-");
    // Regression: option-first and option-only invocations treated it as input.
    for args in [
        vec![retired.as_str(), "1GiB", "input.map"],
        vec!["input.map", retired.as_str(), "1GiB"],
        vec![retired.as_str()],
    ] {
        let output = prl_build()
            .current_dir(scratch.path())
            .env("NO_COLOR", "1")
            .args(args)
            .output()
            .unwrap();
        let log = diagnostic(&output);
        assert!(!output.status.success());
        assert!(
            log.contains(&format!("unexpected argument: {retired}")),
            "{log}"
        );
        assert!(!scratch.path().join("input.prl").exists());
    }
}

#[test]
fn animated_only_map_compiles_at_sh_budget_with_empty_static_lightmap() {
    let scratch = tempfile::tempdir().unwrap();
    let map = std::fs::read_to_string(fixture()).unwrap();
    let static_origin = "\"origin\" \"48 32 100\"";
    assert_eq!(map.matches(static_origin).count(), 1);
    let map = map.replacen(
        static_origin,
        &format!("{static_origin}\n\"style\" \"2\""),
        1,
    );
    let input = scratch.path().join("animated-only.map");
    std::fs::write(&input, map).unwrap();
    let (seed, _) = build(&input, scratch.path(), "animated-seed", None, None);
    let log = assert_success(&seed);
    // The budget both SH gates admit at: the dearer one's prediction.
    let (_, dearer_sh) = sh_gates_cheaper_first(&log);
    let sh = dearer_sh.bytes;
    assert_eq!(admitted_bytes(&log, LIGHTMAP_ADMITTED), 0);
    let (limited, path) = build(&input, scratch.path(), "animated-limited", None, Some(sh));
    let log = assert_success(&limited);
    assert_eq!(admitted_bytes(&log, LIGHTMAP_ADMITTED), 0);
    assert!(
        log.contains("no static lightmap placements"),
        "fixture must exercise the animated branch: {log}"
    );
    for line in log.lines().filter(|line| line.contains("WARN")) {
        assert!(
            !line.contains("cell blocks")
                && !line.contains("runtime")
                && !line.contains("all-resident"),
            "misleading animated refusal warning: {line}"
        );
    }
    let mut file = Cursor::new(std::fs::read(path).unwrap());
    let meta = read_container(&mut file).unwrap();
    let lightmap = read_section_data(&mut file, &meta, SectionId::Lightmap as u32)
        .unwrap()
        .unwrap();
    assert!(
        LightmapSection::from_bytes(&lightmap)
            .unwrap()
            .blocks
            .is_empty()
    );
    assert!(
        meta.find_section(SectionId::AnimatedLightChunks as u32)
            .is_none()
    );
    assert!(
        meta.find_section(SectionId::AnimatedLightWeightMaps as u32)
            .is_none()
    );
}
