// What a run recorded, read back with the machine's own ffmpeg.

use std::path::{Path, PathBuf};
use std::process::Command;

use image::RgbaImage;
use serde_json::Value;

use super::runspec::{Frame, View};
use super::shot::Shot;

/// One video file, in a folder that goes when this does.
pub(crate) struct Recorded {
    _folder: tempfile::TempDir,
    path: PathBuf,
    resolution: [u32; 2],
}

impl Recorded {
    pub(super) fn new(folder: tempfile::TempDir, path: PathBuf, resolution: [u32; 2]) -> Self {
        Self {
            _folder: folder,
            path,
            resolution,
        }
    }

    /// What `ffprobe` says of the file's streams, each frame counted.
    pub(crate) fn streams(&self) -> Vec<Value> {
        let mut probe = Command::new("ffprobe");
        probe
            .args(["-v", "error", "-count_frames", "-show_streams"])
            .args(["-of", "json"]);
        let answer: Value =
            serde_json::from_slice(&output_of(probe, &self.path)).expect("ffprobe writes JSON");
        answer["streams"].as_array().expect("streams").clone()
    }

    /// Every picture, in order. `tick` is its place in a video of a whole run.
    pub(crate) fn shots(&self) -> Vec<Shot> {
        let mut decode = Command::new("ffmpeg");
        decode.args(["-v", "error", "-i"]).arg(&self.path);
        decode.args(["-f", "rawvideo", "-pix_fmt", "rgba"]);
        let [width, height] = self.resolution;
        output_of(decode, Path::new("pipe:1"))
            .chunks_exact((width * height * 4) as usize)
            .enumerate()
            .map(|(tick, rgba)| Shot {
                frame: Frame::new(tick as u32, View::Player).sized(self.resolution),
                png: Vec::new(),
                image: RgbaImage::from_raw(width, height, rgba.to_vec()).expect("a whole picture"),
            })
            .collect()
    }
}

/// Runs `program` with `last` as its last argument, to success.
fn output_of(mut program: Command, last: &Path) -> Vec<u8> {
    let output = program.arg(last).output().expect("run the ffmpeg tools");
    assert!(
        output.status.success(),
        "{program:?} failed\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}
