//! Step 5 of `sdk-check`: a scripted run that captures, from the bundle alone,
//! and the release engine's refusal of the same runspec.
//!
//! The runspec sits in `runs/` and names outputs in `captures/`, both in the
//! project root: a relative output resolves where the engine runs, never beside
//! the runspec. Drawing needs a GPU the engine accepts, and a machine without
//! one fails. [`ALLOW_UNDRAWN`] is the exception, for a hosted runner: the
//! drawing is skipped and said so. `POSTRETRO_REQUIRE_GPU` overrides it, as it
//! forbids every skip. The refusal needs no adapter and always runs.
//!
//! See: context/lib/build_pipeline.md §SDK bundle · docs/agent-runs.md

use std::fs;
use std::path::Path;
use std::process::{Output, Stdio};

use serde_json::{Value, json};

use super::headless::{check_document, level_output, parse_document, write_runspec};
use super::{bundle_command, bundle_tool};

/// The runspec, relative to the project root, as the docs' command names it.
const RUNSPEC: &str = "runs/sdk-check-capture.json";
pub(super) const OUTPUT_FOLDER: &str = "captures";
/// The player's own view of the installed level, and a placed camera's view of
/// the run's end.
const PLAYER_VIEW: &str = "captures/player.png";
const CAMERA_VIEW: &str = "captures/camera.png";
const TICKS: u32 = 30;
const RESOLUTION: [u32; 2] = [320, 180];

/// What the offscreen renderer reports when no adapter exists, pinned to its
/// source by a test below.
pub(super) const NO_ADAPTER: &str = "frame capture requires a GPU adapter";
/// What the engine says of a GPU below its storage binding minimum, pinned to
/// its source by a test below.
const UNDER_MINIMUM: &str = "bytes per storage buffer binding";
/// Set to let a machine that cannot draw pass without drawing, as a release
/// runner whose GPU is below the minimum does.
const ALLOW_UNDRAWN: &str = "POSTRETRO_SDK_CHECK_ALLOW_UNDRAWN";
/// What an engine built without `observability` says to `--headless`, pinned to
/// its source by a test below.
const RELEASE_REFUSAL: &str = "`--headless` requires the `observability` feature";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum CaptureOutcome {
    Captured,
    /// Holds what the engine said of the machine's GPU.
    Skipped(String),
}

/// Run the capture runspec with the bundle's release engine, which must refuse
/// it, then through `bin/postretro run`, which must write its PNGs and dump.
pub(super) fn check(
    tool: &Path,
    release_engine: &Path,
    project_root: &Path,
) -> Result<CaptureOutcome, String> {
    write_runspec(project_root, RUNSPEC, &runspec())?;
    let folder = project_root.join(OUTPUT_FOLDER);
    fs::create_dir_all(&folder).map_err(|error| format!("create {}: {error}", folder.display()))?;

    let label = "sdk-check: bundle postretro-engine-release --headless";
    let refusal = bundle_command(release_engine, project_root)
        .args(["--headless", RUNSPEC])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{label}: {error}"))?;
    check_refusal(&refusal).map_err(|problem| format!("{label}: {problem}"))?;

    let label = "sdk-check: bundle postretro run --headless with a capture section";
    let output = bundle_tool(tool, project_root, "run")
        .args(["--headless", RUNSPEC])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{label}: {error}"))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        if cannot_draw(&stderr) && undrawn_allowed() {
            return Ok(CaptureOutcome::Skipped(stderr.trim().to_owned()));
        }
        return Err(format!(
            "{label}: exited with {}:\n{stderr}{}",
            output.status,
            undrawn_hint(&stderr)
        ));
    }
    eprint!("{stderr}");
    check_run(&output.stdout, project_root).map_err(|problem| format!("{label}: {problem}"))?;
    Ok(CaptureOutcome::Captured)
}

fn runspec() -> Value {
    json!({
        "map": level_output(),
        "ticks": TICKS,
        "capture": {
            "frames": [
                { "tick": 0, "output": PLAYER_VIEW, "resolution": RESOLUTION },
                {
                    "tick": TICKS,
                    "output": CAMERA_VIEW,
                    "resolution": RESOLUTION,
                    "camera": { "position": [2.5, 2.5, 2.5], "yaw_deg": 45.0, "pitch_deg": -30.0 },
                },
            ],
        },
    })
}

/// The same policy the GPU tests read: any value but empty and `0`.
pub(super) fn gpu_required() -> bool {
    env_set("POSTRETRO_REQUIRE_GPU")
}

/// Whether this run may pass without drawing.
pub(super) fn undrawn_allowed() -> bool {
    env_set(ALLOW_UNDRAWN) && !gpu_required()
}

fn env_set(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| !value.is_empty() && value != "0")
}

/// Whether the engine refused to draw for want of a GPU it accepts. Any other
/// failure is a failure everywhere.
pub(super) fn cannot_draw(stderr: &str) -> bool {
    stderr.contains(NO_ADAPTER) || stderr.contains(UNDER_MINIMUM)
}

/// What to add to a failure that the exception would have let pass.
pub(super) fn undrawn_hint(stderr: &str) -> String {
    if !cannot_draw(stderr) {
        return String::new();
    }
    format!(
        "\nThis machine cannot draw. Run the check on one that can; set {ALLOW_UNDRAWN}=1 only \
         where no pass is taken as proof of drawing."
    )
}

fn check_refusal(output: &Output) -> Result<(), String> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        return Err("ran a runspec it must refuse".into());
    }
    if !stderr.contains(RELEASE_REFUSAL) {
        return Err(format!(
            "exited with {} without naming the `observability` feature:\n{stderr}",
            output.status
        ));
    }
    Ok(())
}

/// The dump reports a capture run of the fixture, and both PNGs landed under
/// the project root with different pictures, which two blank frames would not.
fn check_run(stdout: &[u8], project_root: &Path) -> Result<(), String> {
    let document = parse_document(stdout)?;
    check_document(&document, &level_output(), TICKS)?;
    if document["capture"] != Value::Bool(true) {
        return Err("document does not say it came from a capture run".into());
    }
    let mut pictures = Vec::new();
    for output in [PLAYER_VIEW, CAMERA_VIEW] {
        let path = project_root.join(output);
        let bytes = fs::read(&path).map_err(|error| format!("read {}: {error}", path.display()))?;
        check_png(&bytes, RESOLUTION)
            .map_err(|problem| format!("{}: {problem}", path.display()))?;
        pictures.push(bytes);
    }
    if pictures[0] == pictures[1] {
        return Err(format!("{PLAYER_VIEW} and {CAMERA_VIEW} show one picture"));
    }
    Ok(())
}

/// A PNG of `size` pixels, read from its signature and its IHDR chunk, which
/// always comes first.
pub(super) fn check_png(bytes: &[u8], size: [u32; 2]) -> Result<(), String> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    let side = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|side| side.try_into().ok())
            .map(u32::from_be_bytes)
    };
    if !bytes.starts_with(SIGNATURE) {
        return Err("is not a PNG".into());
    }
    match (side(16), side(20)) {
        (Some(width), Some(height)) if [width, height] == size => Ok(()),
        read => Err(format!("is {read:?}, expected {size:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_root;

    fn read(relative: &str) -> String {
        let root = workspace_root().expect("workspace root");
        fs::read_to_string(root.join(relative)).expect(relative)
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes
    }

    #[test]
    fn only_a_png_of_the_asked_size_passes() {
        let check = |bytes: &[u8]| check_png(bytes, [320, 180]);
        assert_eq!(check(&png(320, 180)), Ok(()));
        assert!(check(&png(180, 320)).is_err());
        assert!(check(&png(320, 180)[..20]).is_err());
        assert!(check(b"").is_err());
        assert!(check(&[0; 64]).is_err());
    }

    /// The step reads these messages, so a rewording must reach here.
    #[test]
    fn the_engine_messages_are_the_ones_its_source_prints() {
        assert!(read("crates/renderer/src/render/renderer_init.rs").contains(NO_ADAPTER));
        assert!(
            read("crates/renderer/src/render/renderer_init_resources.rs").contains(UNDER_MINIMUM)
        );
        assert!(read("crates/postretro/src/startup/session.rs").contains(RELEASE_REFUSAL));
    }

    #[test]
    fn only_a_missing_or_undersized_gpu_counts_as_unable_to_draw() {
        assert!(cannot_draw(&format!("[Headless] {NO_ADAPTER}")));
        assert!(cannot_draw(
            "GPU adapter supports only 1073741824 bytes per storage buffer binding; this engine \
             requires 2147483640 of a DiscreteGpu adapter"
        ));
        assert!(!cannot_draw("[Headless] failed to load the level"));
        assert_eq!(undrawn_hint("[Headless] failed to load the level"), "");
    }

    /// The workflow and this check spell the exception alike.
    #[test]
    fn the_release_workflow_sets_the_exception_this_check_reads() {
        assert!(read(".github/workflows/release.yml").contains(ALLOW_UNDRAWN));
    }

    #[test]
    fn the_command_is_the_one_the_docs_give() {
        assert!(
            read("docs/agent-runs.md").contains("bin/postretro run --headless runs/"),
            "docs/agent-runs.md no longer runs a runspec from a subfolder"
        );
    }
}
