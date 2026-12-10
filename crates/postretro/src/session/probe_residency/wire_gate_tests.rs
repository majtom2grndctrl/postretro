//! Grep gate (AC 34, ip-check invariant 15): reflection-probe residency is
//! local presentation state. No probe residency, slot or fade state is
//! reachable from snapshot, wire or digest code, nor from the level install
//! code that publishes the parity digest, and one pose's world digest
//! is the same whether the level's probes stream or load all-resident.
//! See: context/lib/networking.md §What gates · context/lib/rendering_pipeline.md §4

use std::path::{Path, PathBuf};

use postretro_level_loader::ReflectionProbeStreamingMode::{AllResident, Stream};

use super::test_fixture::StreamedProbePrl;

/// Names of probe residency, slot and fade state: the app's controller and
/// session, the loader's stream source and mode, the render-cpu slot pool
/// and fade, and the renderer's drain, pools and meter.
const RESIDENCY_NAMES: &[&str] = &[
    "probe_streaming",
    "probe_residency",
    "ProbeResidency",
    "ProbeStreamingSession",
    "ProbeSlot",
    "reflection_probe_pool",
    "ProbePool",
    "ProbeInstallMode",
    "PROBE_INSTALL",
    "REFLECTION_PROBE_FADE",
    "probe_fade",
    "ReflectionProbeStream",
    "reflection_probe_stream",
    "ReflectionProbeResidency",
    "ReflectionProbeDrain",
];

/// The crates that build snapshots, the wire and its digests.
const WIRE_CRATES: &[&str] = &["net", "netcode", "sim"];

/// The engine's digest and wire-facing files: the level content digest and
/// the teleporter content it folds, the mod digest, content hashing and the
/// network diagnostics.
const ENGINE_WIRE_PATHS: &[&str] = &[
    "src/runtime_movers.rs",
    "src/runtime_teleporters.rs",
    "src/runtime_teleporters",
    "src/mod_digest.rs",
    "src/content_hash.rs",
    "src/network_diagnostics.rs",
];

/// The level install file that publishes the level's parity (its identity
/// and world digest), and the one function in it that does. The rest of the
/// file installs the level's renderer resources, probes included, by name,
/// so only the publishing function is scanned.
const PARITY_FILE: &str = "src/startup/lifecycle_install.rs";
const PARITY_FUNCTION: &str = "fn install_level_identity(";

/// The crates that hold slot pools and fades, which no wire crate may depend
/// on.
const PRESENTATION_CRATES: &[&str] = &["postretro-render-cpu", "postretro-renderer"];

fn rust_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).expect("a directory reads") {
            rust_files(&entry.expect("a directory entry").path(), out);
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        out.push(path.to_path_buf());
    }
}

/// `path` relative to `root`, components joined by `/`.
fn display(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

// AC 34: no probe residency, slot or fade name appears in the wire crates'
// sources or the engine's digest and wire files, and no wire crate depends
// on the crates that hold probe pools and fades.
#[test]
fn no_probe_residency_slot_or_fade_state_reaches_snapshot_wire_or_digest_code() {
    let engine = Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates = engine.parent().expect("the crates directory");
    let mut files = Vec::new();
    for name in WIRE_CRATES {
        rust_files(&crates.join(name).join("src"), &mut files);
    }
    for path in ENGINE_WIRE_PATHS {
        let path = engine.join(path);
        if path.exists() {
            rust_files(&path, &mut files);
        }
    }
    let shown: Vec<String> = files.iter().map(|path| display(path, crates)).collect();
    for expected in [
        "net/src/wire/control.rs",
        "netcode/src/lib.rs",
        "sim/src/lib.rs",
        "postretro/src/runtime_movers.rs",
        "postretro/src/mod_digest.rs",
    ] {
        assert!(
            shown.iter().any(|path| path == expected),
            "{expected} is scanned"
        );
    }
    let mut scanned: Vec<(String, usize, String)> = Vec::new();
    for (path, shown) in files.iter().zip(&shown) {
        let source = std::fs::read_to_string(path).expect("a source file reads");
        scanned.push((shown.clone(), 0, source));
    }
    let (parity_start, parity) = parity_publication(
        &std::fs::read_to_string(engine.join(PARITY_FILE)).expect("the install file reads"),
    );
    assert!(
        parity.contains("set_level_parity(Some(") && parity.contains("level_content_digest"),
        "the scanned function publishes the parity digest"
    );
    scanned.push((format!("postretro/{PARITY_FILE}"), parity_start, parity));
    for (shown, first_line, source) in &scanned {
        for (line_number, line) in source.lines().enumerate() {
            for name in RESIDENCY_NAMES {
                assert!(
                    !line.contains(name),
                    "{shown}:{}: `{name}` reaches wire or digest code",
                    first_line + line_number + 1
                );
            }
        }
    }
    for name in WIRE_CRATES {
        let manifest = std::fs::read_to_string(crates.join(name).join("Cargo.toml"))
            .expect("a crate manifest reads");
        for dependency in PRESENTATION_CRATES {
            assert!(
                !manifest
                    .lines()
                    .any(|line| line.trim_start().starts_with(dependency)
                        && line.trim_start()[dependency.len()..]
                            .trim_start()
                            .starts_with(['=', '.'])),
                "{name} depends on {dependency}"
            );
        }
    }
}

/// The parity-publishing method of `source` and its first line's index:
/// from its signature to the closing brace at its impl's method indent.
fn parity_publication(source: &str) -> (usize, String) {
    let lines: Vec<&str> = source.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.contains(PARITY_FUNCTION))
        .expect("the install file defines the parity-publishing function");
    let indent = lines[start].len() - lines[start].trim_start().len();
    let closing = format!("{}}}", " ".repeat(indent));
    let end = start
        + lines[start..]
            .iter()
            .position(|line| *line == closing)
            .expect("the function closes");
    (start, lines[start..=end].join("\n"))
}

// AC 34: one level, at one pose, has the same world digest whether its
// probes stream or load all-resident: the digest reads no residency.
#[test]
fn a_streamed_and_an_all_resident_load_have_the_same_world_digest() {
    let prl = StreamedProbePrl::write(2);
    let streamed = prl.load_in(Stream);
    let resident = prl.load_in(AllResident);
    assert_eq!(streamed.reflection_probe_streaming, Stream);
    assert_eq!(resident.reflection_probe_streaming, AllResident);
    assert_eq!(
        crate::runtime_movers::level_content_digest(&streamed.kinematic_geometry, &streamed),
        crate::runtime_movers::level_content_digest(&resident.kinematic_geometry, &resident),
    );
}
