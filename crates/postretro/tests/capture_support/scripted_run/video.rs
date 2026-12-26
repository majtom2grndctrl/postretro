// A run's video: what the runspec asks for, the frames the engine hands its
// encoder, and the file, read back with the machine's own ffmpeg.

use std::path::{Path, PathBuf};
use std::process::Command;

use image::RgbaImage;
use serde_json::{Value, json};

use super::runspec::{Eye, Frame, View};
use super::shot::Shot;

/// The variable that tells `crates/test-built-binary/examples/stand-in-encoder.rs`
/// how to misbehave.
pub(crate) const STAND_IN_MODE: &str = "STAND_IN_ENCODER";

/// A run's `capture.video`. The default is the player's view of the whole run,
/// at 160x120.
#[derive(Clone, Debug)]
pub(crate) struct Video {
    pub(super) resolution: [u32; 2],
    from: Option<u32>,
    to: Option<u32>,
    camera: Option<Value>,
    viewmodel: bool,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            resolution: [160, 120],
            from: None,
            to: None,
            camera: None,
            viewmodel: false,
        }
    }
}

impl Video {
    pub(crate) fn sized(self, resolution: [u32; 2]) -> Self {
        Self { resolution, ..self }
    }

    pub(crate) fn from(self, tick: u32) -> Self {
        Self {
            from: Some(tick),
            ..self
        }
    }

    pub(crate) fn to(self, tick: u32) -> Self {
        Self {
            to: Some(tick),
            ..self
        }
    }

    pub(crate) fn with_weapon(self) -> Self {
        Self {
            viewmodel: true,
            ..self
        }
    }

    /// Seen from `eye` for the whole run.
    pub(crate) fn camera(self, eye: impl Into<Eye>) -> Self {
        Self {
            camera: Some(eye.into().json()),
            ..self
        }
    }

    /// Seen from a camera that is at each eye on its tick.
    pub(crate) fn path(self, keys: &[(u32, Eye)]) -> Self {
        let key = |&(tick, eye): &(u32, Eye)| {
            let mut key = eye.json();
            key["tick"] = json!(tick);
            key
        };
        Self {
            camera: Some(keys.iter().map(key).collect()),
            ..self
        }
    }

    pub(super) fn json(&self, output: &Path) -> Value {
        let mut video = json!({ "output": output, "resolution": self.resolution });
        for (key, tick) in [("from", self.from), ("to", self.to)] {
            if let Some(tick) = tick {
                video[key] = json!(tick);
            }
        }
        if let Some(camera) = &self.camera {
            video["camera"] = camera.clone();
        }
        if self.viewmodel {
            video["viewmodel"] = json!(true);
        }
        video
    }

    /// The pictures of `rgba`, each with the tick it shows.
    pub(super) fn pictures(&self, rgba: &[u8]) -> Vec<Shot> {
        pictures(rgba, self.resolution, self.from.unwrap_or(0))
    }
}

/// What a run that recorded a video through the stand-in encoder left.
pub(crate) struct Take {
    /// Stdout, byte for byte.
    pub(crate) dump: Vec<u8>,
    /// Every frame the encoder was sent, in order.
    pub(crate) shots: Vec<Shot>,
}

impl Take {
    pub(crate) fn at(&self, tick: u32) -> &Shot {
        self.shots
            .iter()
            .find(|shot| shot.frame.tick == tick)
            .unwrap_or_else(|| panic!("no frame of tick {tick}"))
    }
}

/// `rgba` as pictures of `resolution`, one for each tick from `first_tick` on.
fn pictures(rgba: &[u8], [width, height]: [u32; 2], first_tick: u32) -> Vec<Shot> {
    let pictures = rgba.chunks_exact((width * height * 4) as usize);
    assert!(pictures.remainder().is_empty(), "a picture is cut short");
    (first_tick..)
        .zip(pictures)
        .map(|(tick, rgba)| Shot {
            frame: Frame::new(tick, View::Player).sized([width, height]),
            png: Vec::new(),
            image: RgbaImage::from_raw(width, height, rgba.to_vec()).expect("a whole picture"),
        })
        .collect()
}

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
        pictures(&output_of(decode, Path::new("pipe:1")), self.resolution, 0)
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
