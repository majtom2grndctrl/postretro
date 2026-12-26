// Checks that a capture run can write what it asks for, made before its map loads.
// See: context/lib/rendering_pipeline.md §7.8

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::video::check_encoder;
use super::{CaptureRequest, CaptureSection};
use crate::capture::{path_alias_key, preflight_output_path, reject_path_alias};

/// Refuse a run that could not write everything it asks for: an output that is
/// the map, the runspec or another capture's output under any spelling, or one
/// that cannot be written where it is named. Paths resolve against the working
/// directory, as the runspec's `map` does. Leaves nothing behind.
pub(crate) fn check_capture_outputs(
    capture: &CaptureSection,
    map: &Path,
    runspec: &Path,
) -> Result<()> {
    let named: Vec<(String, &Path)> = match &capture.request {
        CaptureRequest::Frames(frames) => frames
            .iter()
            .enumerate()
            .map(|(index, frame)| {
                (
                    format!("capture.frames[{index}].output"),
                    frame.output.as_path(),
                )
            })
            .collect(),
        CaptureRequest::Video(video) => {
            let output = video.output.as_deref();
            let sheet = video.sheet.as_ref().map(|sheet| sheet.output.as_path());
            [
                ("capture.video.output", output),
                ("capture.video.sheet", sheet),
            ]
            .into_iter()
            .filter_map(|(key, output)| Some((key.to_string(), output?)))
            .collect()
        }
    };
    let mut claimed: HashMap<PathBuf, usize> = HashMap::with_capacity(named.len());
    for (index, (key, output)) in named.iter().enumerate() {
        let mut check = || -> Result<()> {
            reject_path_alias(output, map, "map")?;
            reject_path_alias(output, runspec, "runspec")?;
            if let Some(earlier) = claimed.insert(path_alias_key(output)?, index) {
                let (key, output) = &named[earlier];
                bail!("names the same file as {key} `{}`", output.display());
            }
            preflight_output_path(output)
        };
        check().with_context(|| format!("{key} `{}`", output.display()))?;
    }
    Ok(())
}

/// Refuse a run whose video could not be encoded, by `ffmpeg` or by the one on
/// `PATH`. A run that encodes nothing starts no program.
pub(crate) fn check_capture_encoder(capture: &CaptureSection, ffmpeg: Option<&Path>) -> Result<()> {
    match &capture.request {
        CaptureRequest::Video(video) if video.output.is_some() => check_encoder(ffmpeg),
        CaptureRequest::Video(_) | CaptureRequest::Frames(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::section::{CaptureFrame, CaptureMode, CapturePose};
    use super::*;

    /// A folder holding a map and a runspec, for outputs named inside it.
    struct RunFolder {
        directory: tempfile::TempDir,
    }

    impl RunFolder {
        fn new() -> Self {
            let directory = tempfile::tempdir().expect("temporary directory");
            fs::write(directory.path().join("level.prl"), b"map").expect("map fixture");
            fs::write(directory.path().join("run.json"), b"{}").expect("runspec fixture");
            fs::create_dir(directory.path().join("shots")).expect("output folder");
            Self { directory }
        }

        /// The check's failure text, or `None` when the outputs pass.
        fn refusal(&self, outputs: &[&str]) -> Option<String> {
            let root = self.directory.path();
            let frames = outputs
                .iter()
                .map(|output| CaptureFrame {
                    tick: 0,
                    output: root.join(output),
                    resolution: [64, 64],
                    pose: CapturePose::PlayerView { viewmodel: false },
                })
                .collect();
            let capture = CaptureSection {
                mode: CaptureMode::Isolated,
                reflection_quality: None,
                request: CaptureRequest::Frames(frames),
            };
            check_capture_outputs(&capture, &root.join("level.prl"), &root.join("run.json"))
                .err()
                .map(|error| format!("{error:#}"))
        }
    }

    #[test]
    fn capture_outputs_reject_the_map_and_the_runspec_under_any_spelling() {
        let folder = RunFolder::new();
        for (output, source) in [
            ("level.prl", "map"),
            ("shots/../level.prl", "map"),
            ("run.json", "runspec"),
            ("./run.json", "runspec"),
        ] {
            let error = folder
                .refusal(&["shots/a.png", output])
                .expect("an output that overwrites an input is refused");
            assert!(error.contains("capture.frames[1].output"), "{error}");
            assert!(
                error.contains(&format!("must not alias the {source}: ")),
                "{error}"
            );
            assert!(
                error.contains(Path::new(output).file_name().unwrap().to_str().unwrap()),
                "{error}"
            );
        }
        assert_eq!(folder.refusal(&["level.png", "run.png"]), None);
    }

    #[test]
    fn capture_outputs_reject_one_new_file_spelled_two_ways() {
        let folder = RunFolder::new();
        let error = folder
            .refusal(&["shots/a.png", "shots/b.png", "shots/../shots/a.png"])
            .expect("the third output overwrites the first");
        assert!(error.contains("capture.frames[2].output"), "{error}");
        assert!(
            error.contains("same file as capture.frames[0].output"),
            "{error}"
        );
        assert!(error.contains("a.png"), "{error}");
        // One file name in two folders is two files.
        assert_eq!(folder.refusal(&["shots/a.png", "a.png"]), None);
    }

    // The file systems macOS and Windows format by default ignore case.
    #[test]
    fn capture_outputs_differing_only_in_case_alias_where_the_platform_folds_case() {
        let folds = cfg!(any(windows, target_os = "macos"));
        let folder = RunFolder::new();
        for (outputs, reason) in [
            (["shots/a.png", "shots/A.png"], "capture.frames[0].output"),
            (["shots/a.png", "LEVEL.prl"], "must not alias the map"),
            (["shots/a.png", "Run.json"], "must not alias the runspec"),
        ] {
            let refusal = folder.refusal(&outputs);
            assert_eq!(refusal.is_some(), folds, "{outputs:?}: {refusal:?}");
            if let Some(error) = refusal {
                assert!(error.contains(reason), "{error}");
                let authored = folder.directory.path().join(outputs[1]);
                assert!(error.contains(&authored.display().to_string()), "{error}");
            }
        }
    }

    #[test]
    fn capture_outputs_reject_a_folder_whether_or_not_it_exists() {
        let folder = RunFolder::new();
        for (output, reason) in [
            ("shots", "not a regular file"),
            ("shots/", "names a folder"),
            ("new/", "names a folder"),
            ("new/.", "names a folder"),
        ] {
            let error = folder
                .refusal(&["shots/a.png", output])
                .expect("a folder is no PNG");
            assert!(error.contains("capture.frames[1].output"), "{error}");
            assert!(error.contains(output), "{error}");
            assert!(error.contains(reason), "{error}");
        }
        assert_eq!(folder.refusal(&["shots/a.png", "new"]), None);
    }

    #[test]
    fn capture_outputs_reject_a_missing_folder_and_leave_nothing_behind() {
        let folder = RunFolder::new();
        let error = folder
            .refusal(&["shots/a.png", "missing/b.png"])
            .expect("a folder that does not exist is refused");
        assert!(error.contains("capture.frames[1].output"), "{error}");
        assert!(error.contains("b.png"), "{error}");
        assert!(error.contains("does not exist"), "{error}");
        let written = fs::read_dir(folder.directory.path().join("shots"))
            .expect("output folder reads")
            .count();
        assert_eq!(written, 0, "the checks write no PNG and leave no probe");
    }
}
