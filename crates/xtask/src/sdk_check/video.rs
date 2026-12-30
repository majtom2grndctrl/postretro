//! Step 6 of `sdk-check`: a scripted run's contact sheet with no ffmpeg to be
//! found, then its MP4 with one, from the bundle alone.
//!
//! The first run asks for an MP4 as well, and must be refused for want of
//! ffmpeg: that proves the second run, which asks for the sheet alone, had none
//! either. The refusal comes before the engine looks for a GPU adapter, so it
//! always runs. A machine that cannot draw then fails, or skips the drawing
//! under the exception the capture step names. One whose ffmpeg cannot be used
//! skips the MP4 unless `POSTRETRO_REQUIRE_GPU` is set.
//!
//! See: context/lib/build_pipeline.md §SDK bundle · docs/agent-runs.md

use std::fs;
use std::path::Path;
use std::process::{Output, Stdio};

use serde_json::{Value, json};

use super::bundle_tool;
use super::capture::{
    OUTPUT_FOLDER, cannot_draw, check_png, gpu_required, undrawn_allowed, undrawn_hint,
};
use super::headless::{check_document, level_output, parse_document, write_runspec};

/// Relative to the project root, as the docs' command names its runspec.
const SHEET_RUNSPEC: &str = "runs/sdk-check-sheet.json";
const VIDEO_RUNSPEC: &str = "runs/sdk-check-video.json";
const SHEET: &str = "captures/sheet-alone.png";
const VIDEO: &str = "captures/video.mp4";
const VIDEO_SHEET: &str = "captures/video.png";
const TICKS: u32 = 30;
const RESOLUTION: [u32; 2] = [320, 180];
/// The default 24 tiles of [`RESOLUTION`], four across and six down.
const SHEET_SIZE: [u32; 2] = [1300, 1282];

/// What the engine says of an ffmpeg it cannot use, pinned to its source by a
/// test below.
const NO_FFMPEG: &str = "capture.video.output needs ffmpeg";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum VideoOutcome {
    Recorded,
    /// Holds what the engine said of the machine's GPU.
    Skipped(String),
    /// The sheet passed. Holds what the engine said of the machine's ffmpeg.
    SheetAlone(String),
}

/// Run both runspecs through `bin/postretro run`: the sheet's, and the video's
/// without ffmpeg and with it.
pub(super) fn check(tool: &Path, project_root: &Path) -> Result<VideoOutcome, String> {
    let sheet_alone = runspec(json!({ "sheet": SHEET }));
    let both = runspec(json!({ "output": VIDEO, "sheet": VIDEO_SHEET }));
    write_runspec(project_root, SHEET_RUNSPEC, &sheet_alone)?;
    write_runspec(project_root, VIDEO_RUNSPEC, &both)?;
    let folder = project_root.join(OUTPUT_FOLDER);
    fs::create_dir_all(&folder).map_err(|error| format!("create {}: {error}", folder.display()))?;

    let label = "sdk-check: bundle postretro run --headless with a video and no ffmpeg";
    let refused = run(tool, project_root, VIDEO_RUNSPEC, Ffmpeg::Hidden, label)?;
    check_refusal(&refused, project_root).map_err(|problem| format!("{label}: {problem}"))?;

    let label = "sdk-check: bundle postretro run --headless with a contact sheet and no ffmpeg";
    let output = run(tool, project_root, SHEET_RUNSPEC, Ffmpeg::Hidden, label)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if cannot_draw(&stderr) && undrawn_allowed() {
            return Ok(VideoOutcome::Skipped(stderr.trim().to_owned()));
        }
        return Err(format!(
            "{label}: exited with {}:\n{stderr}{}",
            output.status,
            undrawn_hint(&stderr)
        ));
    }
    check_run(&output, project_root, SHEET).map_err(|problem| format!("{label}: {problem}"))?;

    let label = "sdk-check: bundle postretro run --headless with a video";
    let output = run(tool, project_root, VIDEO_RUNSPEC, Ffmpeg::Named, label)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains(NO_FFMPEG) && !gpu_required() {
            return Ok(VideoOutcome::SheetAlone(stderr.trim().to_owned()));
        }
        return Err(format!("{label}: exited with {}:\n{stderr}", output.status));
    }
    check_run(&output, project_root, VIDEO_SHEET)
        .and_then(|()| check_mp4(&read(project_root, VIDEO)?))
        .map_err(|problem| format!("{label}: {problem}"))?;
    Ok(VideoOutcome::Recorded)
}

/// The player's own view of a run that slows down, written to `files`.
fn runspec(files: Value) -> Value {
    let mut video = json!({
        "resolution": RESOLUTION,
        "slow": [{ "from": 10, "to": 20, "factor": 2 }],
    });
    for (key, file) in files.as_object().into_iter().flatten() {
        video[key.as_str()] = file.clone();
    }
    json!({
        "map": level_output(),
        "ticks": TICKS,
        "commands": [{ "tick": 10, "aim": { "yaw_deg": 90.0, "pitch_deg": 0.0 } }],
        "capture": { "video": video },
    })
}

#[derive(Clone, Copy)]
enum Ffmpeg {
    /// Nowhere on `PATH`.
    Hidden,
    /// The one on `PATH`, named with the flag the docs give.
    Named,
}

fn run(
    tool: &Path,
    project_root: &Path,
    runspec: &str,
    ffmpeg: Ffmpeg,
    label: &str,
) -> Result<Output, String> {
    let mut command = bundle_tool(tool, project_root, "run");
    command.args(["--headless", runspec]).stdin(Stdio::null());
    match ffmpeg {
        // A folder with no program in it. An empty or missing PATH would fall
        // back on the system's own folders on some platforms.
        Ffmpeg::Hidden => command.env("PATH", project_root.join(OUTPUT_FOLDER)),
        Ffmpeg::Named => command.args(["--ffmpeg", "ffmpeg"]),
    };
    command
        .output()
        .map_err(|error| format!("{label}: {error}"))
}

fn check_refusal(output: &Output, project_root: &Path) -> Result<(), String> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        return Err("found an ffmpeg it was not to find".into());
    }
    if !stderr.contains(NO_FFMPEG) {
        return Err(format!(
            "exited with {} without saying it needs ffmpeg:\n{stderr}",
            output.status
        ));
    }
    match [VIDEO, VIDEO_SHEET]
        .iter()
        .find(|file| project_root.join(file).exists())
    {
        Some(file) => Err(format!("refused the run and left {file}")),
        None => Ok(()),
    }
}

/// The dump reports a capture run of the fixture, and `sheet` holds every tile.
fn check_run(output: &Output, project_root: &Path, sheet: &str) -> Result<(), String> {
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    let document = parse_document(&output.stdout)?;
    check_document(&document, &level_output(), TICKS)?;
    if document["capture"] != Value::Bool(true) {
        return Err("document does not say it came from a capture run".into());
    }
    check_png(&read(project_root, sheet)?, SHEET_SIZE)
        .map_err(|problem| format!("{sheet}: {problem}"))
}

fn read(project_root: &Path, relative: &str) -> Result<Vec<u8>, String> {
    let path = project_root.join(relative);
    fs::read(&path).map_err(|error| format!("read {}: {error}", path.display()))
}

/// An MP4 opens with an `ftyp` box, whose length comes before its name. One
/// whose encoder never finished has no `moov` box.
fn check_mp4(bytes: &[u8]) -> Result<(), String> {
    if bytes.get(4..8) != Some(b"ftyp") {
        return Err(format!("{VIDEO} is not an MP4"));
    }
    if !bytes.windows(4).any(|name| name == b"moov") {
        return Err(format!("{VIDEO} was never finished"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_root;

    fn source(relative: &str) -> String {
        let root = workspace_root().expect("workspace root");
        fs::read_to_string(root.join(relative)).expect(relative)
    }

    #[test]
    fn only_a_finished_mp4_passes() {
        assert_eq!(check_mp4(b"\0\0\0\x10ftypisom\0\0\0\x08moov"), Ok(()));
        assert!(check_mp4(b"\0\0\0\x10ftypisom\0\0\0\x08mdat").is_err());
        assert!(check_mp4(b"\0\0\0\x08moov").is_err());
        assert!(check_mp4(b"").is_err());
    }

    /// The step reads this message, so a rewording must reach here.
    #[test]
    fn the_engine_message_is_the_one_its_source_prints() {
        let probe = source("crates/postretro/src/observability/capture_run/video/probe.rs");
        assert!(probe.contains(NO_FFMPEG));
    }

    #[test]
    fn the_command_is_the_one_the_docs_give() {
        let docs = source("docs/agent-runs.md");
        assert!(
            docs.lines().any(|line| {
                line.starts_with("bin/postretro run --headless runs/")
                    && line.contains(".json --ffmpeg ")
            }),
            "docs/agent-runs.md no longer records a video from a subfolder's runspec"
        );
    }
}
