// Proof of what a run that records a video leaves where its runspec says: both
// files, or on any failure neither. Refusals made before the map loads need no
// GPU adapter; the other tests do.
// See: context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::fs;
use std::path::Path;
use std::process::Command;

use scripted_run::{Aim, FixtureMod, Input, Run, STAND_IN_MODE, Video, stand_in_encoder};
use serde_json::{Value, json};

const RANGE: &str = "scripted-run-range";
/// Holds no program, `ffmpeg` included.
const NO_PATH: (&str, &str) = ("PATH", "no-such-folder");

/// A run of the range in which every tick looks another way.
fn turning(ticks: u32) -> Run {
    (0..ticks).fold(Run::new(ticks), |run, tick| {
        let aim = Some(Aim::new(tick as f32 * 5.0, 0.0));
        run.input(
            tick,
            Input {
                aim,
                ..Input::default()
            },
        )
    })
}

/// What the engine says as it refuses the runspec at `runspec`, which asks for
/// `video` of the file `map`, no level at all. The refusal of a map that loads
/// is "failed to load".
fn refusal(runspec: &Path, map: &Path, video: Value, launch: impl Fn(&mut Command)) -> String {
    fs::write(map, "no level").expect("write a map that cannot load");
    let spec = json!({ "map": map, "ticks": 4, "capture": { "video": video } });
    fs::write(runspec, spec.to_string()).expect("write the runspec");
    let mut engine = Command::new(env!("CARGO_BIN_EXE_postretro-engine"));
    engine.arg("--headless").arg(runspec);
    launch(&mut engine);
    let refused = engine.output().expect("launch the engine");
    assert!(!refused.status.success(), "the run succeeded");
    assert!(refused.stdout.is_empty(), "a failed run prints a document");
    String::from_utf8_lossy(&refused.stderr).into_owned()
}

const MAP_LOAD: &str = "failed to load";

#[test]
fn unusable_encoder_fails_before_the_map_loads() {
    let temp = tempfile::tempdir().expect("create the run's folder");
    let folder = temp.path();
    let [runspec, map] = ["run.json", "level.prl"].map(|name| folder.join(name));
    let [output, sheet] = ["take.mp4", "take.png"].map(|name| folder.join(name));
    let refusal = |video: Value, launch: &dyn Fn(&mut Command)| {
        let said = refusal(&runspec, &map, video, launch);
        assert!(!output.exists() && !sheet.exists(), "{said}");
        said
    };
    let encoded = json!({ "output": output, "sheet": sheet, "resolution": [64, 48] });

    let not_a_program = folder.join("notes.txt");
    fs::write(&not_a_program, "ffmpeg, some day").expect("write the notes");
    let stand_in = stand_in_encoder();
    for (program, mode) in [
        (None, None),
        (Some(&not_a_program), None),
        (Some(&stand_in), Some("no-h264")),
        (Some(&stand_in), Some("broken")),
    ] {
        let said = refusal(encoded.clone(), &|engine| {
            engine.env(NO_PATH.0, NO_PATH.1);
            if let Some(program) = program {
                engine.arg("--ffmpeg").arg(program);
            }
            if let Some(mode) = mode {
                engine.env(STAND_IN_MODE, mode);
            }
        });
        let tried = program.map_or("ffmpeg".into(), |program| program.display().to_string());
        for named in ["capture.video.output", &format!("`{tried}`"), "`--ffmpeg"] {
            assert!(said.contains(named), "no `{named}` in:\n{said}");
        }
        assert!(!said.contains(MAP_LOAD), "{said}");
    }

    // A flag that names nothing is not the one on `PATH`, which would do.
    let said = refusal(encoded.clone(), &|engine| {
        engine.arg("--ffmpeg");
    });
    assert!(
        said.starts_with("[Headless] `--ffmpeg` needs a path"),
        "{said}"
    );

    // An encoder that would do, or a run that needs none, gets as far as the map.
    let said = refusal(encoded.clone(), &|engine| {
        engine.arg("--ffmpeg").arg(&stand_in);
    });
    assert!(said.contains(MAP_LOAD), "{said}");
    let alone = json!({ "sheet": sheet, "resolution": [64, 48] });
    let said = refusal(alone, &|engine| {
        engine.env(NO_PATH.0, NO_PATH.1);
    });
    assert!(said.contains(MAP_LOAD), "{said}");
}

#[test]
fn video_outputs_are_checked_before_the_first_tick() {
    let temp = tempfile::tempdir().expect("create the run's folder");
    let folder = temp.path();
    fs::create_dir(folder.join("takes")).expect("create a folder of takes");
    // A map and a runspec that an output's extension allows it to name.
    let [runspec, map] = ["run.png", "level.mp4"].map(|name| folder.join(name));
    let refused = |output: &str, sheet: &str, named: &[&str]| {
        let [output, sheet] = [output, sheet].map(|name| folder.join(name));
        let video = json!({ "output": output, "sheet": sheet, "resolution": [64, 48] });
        let said = refusal(&runspec, &map, video, |engine| {
            engine.arg("--ffmpeg").arg(stand_in_encoder());
        });
        for named in named {
            assert!(said.contains(named), "no `{named}` in:\n{said}");
        }
        assert!(!said.contains(MAP_LOAD), "{said}");
    };
    let [output, sheet] = ["capture.video.output", "capture.video.sheet"];
    refused(
        "takes/../level.mp4",
        "a.png",
        &[output, "takes/../level.mp4", "the map"],
    );
    refused(
        "a.mp4",
        "takes/../run.png",
        &[sheet, "takes/../run.png", "the runspec"],
    );
    refused(
        "missing/a.mp4",
        "a.png",
        &[output, "missing/a.mp4", "does not exist"],
    );
    refused(
        "a.mp4",
        "missing/a.png",
        &[sheet, "missing/a.png", "does not exist"],
    );
    // Their extensions differ, so only a link makes the two one file.
    #[cfg(unix)]
    {
        fs::write(folder.join("take.mp4"), "an older take").expect("write an older take");
        std::os::unix::fs::symlink("take.mp4", folder.join("take.png")).expect("link to it");
        refused(
            "take.mp4",
            "take.png",
            &[sheet, "take.png", "same file as capture.video.output"],
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_outputs -- --ignored`"]
fn sheet_needs_no_ffmpeg() {
    const TICKS: u32 = 9;
    // A tile's own size, so its picture is its frame, pixel for pixel.
    let video = Video::default().sized([320, 240]);
    let fixture = FixtureMod::bake(RANGE);
    let alone = turning(TICKS)
        .video(video.clone().sheet_only().tiles(4))
        .env(NO_PATH.0, NO_PATH.1);
    let Some(sheet) = fixture.sheet(&alone) else {
        return;
    };
    let take = fixture
        .take(&turning(TICKS).video(video))
        .expect("the first run's adapter");
    for (tile, tick) in (0..).zip([0, 3, 6, 9]) {
        for shot in &take.shots {
            assert_eq!(
                sheet.picture(tile) == shot.image,
                shot.frame.tick == tick,
                "tile {tile} against the frame of tick {}",
                shot.frame.tick
            );
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_outputs -- --ignored`"]
fn failed_take_leaves_its_outputs_alone() {
    const TICKS: u32 = 8;
    const OLD: &str = "an older take";
    let fixture = FixtureMod::bake(RANGE);
    let run = turning(TICKS).video(Video::default().with_sheet());
    for (mode, reasons) in [
        ("dies", ["capture.video.output", "the stand-in died"]),
        (
            "fails-at-the-end",
            ["capture.video.output", "the stand-in could not finish"],
        ),
        (
            "takes-the-sheet-folder",
            ["capture.video.sheet", "take.png"],
        ),
    ] {
        for existing in [false, true] {
            let temp = tempfile::tempdir().expect("create the run's folder");
            let folder = temp.path();
            let sheets = folder.join("sheet");
            fs::create_dir(&sheets).expect("create the sheet's folder");
            if existing {
                for output in [folder.join("take.mp4"), sheets.join("take.png")] {
                    fs::write(output, OLD).expect("write an older take");
                }
            }
            let Some(failure) = fixture.failure_in(folder, &run.clone().env(STAND_IN_MODE, mode))
            else {
                return;
            };
            for reason in reasons {
                assert!(
                    failure.stderr.contains(reason),
                    "{mode}: no `{reason}` in:\n{}",
                    failure.stderr
                );
            }
            // Beside the runspec and what the stand-in kept, only the older take.
            let taken = folder.join("sheet.taken");
            assert_eq!(taken.exists(), mode == "takes-the-sheet-folder", "{mode}");
            let sheets = if taken.exists() { taken } else { sheets };
            for (folder, output) in [(folder, "take.mp4"), (sheets.as_path(), "take.png")] {
                let old = existing.then(|| (output.to_string(), OLD.as_bytes().to_vec()));
                let found = left_in(folder);
                assert!(found.iter().eq(old.iter()), "{mode}: {:?}", names(&found));
            }
        }
    }
}

/// The files in `folder` by name, but for the runspec and the frames a stand-in
/// encoder kept.
fn left_in(folder: &Path) -> Vec<(String, Vec<u8>)> {
    fs::read_dir(folder)
        .expect("read the folder")
        .map(|entry| entry.expect("read an entry").path())
        .filter(|path| path.is_file())
        .map(|path| {
            let name = path.file_name().expect("a file has a name");
            let bytes = fs::read(&path).expect("read the file");
            (name.to_string_lossy().into_owned(), bytes)
        })
        .filter(|(name, _)| name != "run.json" && !name.ends_with(".raw"))
        .collect()
}

fn names(files: &[(String, Vec<u8>)]) -> Vec<&str> {
    files.iter().map(|(name, _)| name.as_str()).collect()
}
