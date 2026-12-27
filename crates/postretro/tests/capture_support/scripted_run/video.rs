// A run's video: what the runspec asks for, the frames the engine hands its
// encoder, and the file, read back with the machine's own ffmpeg.

use std::path::{Path, PathBuf};
use std::process::Command;

use image::RgbaImage;
use serde_json::{Value, json};

use super::runspec::{Eye, Frame, View};
use super::sheet::Sheet;
use super::shot::Shot;

/// The variable that tells `crates/test-built-binary/examples/stand-in-encoder.rs`
/// how to misbehave.
pub(crate) const STAND_IN_MODE: &str = "STAND_IN_ENCODER";

/// A run's `capture.video`. The default is the player's view of the whole run,
/// at 160x120, without a contact sheet.
#[derive(Clone, Debug)]
pub(crate) struct Video {
    pub(super) resolution: [u32; 2],
    from: Option<u32>,
    to: Option<u32>,
    /// Each its `from`, `to` and factor.
    slow: Vec<(u32, u32, u32)>,
    camera: Option<Value>,
    viewmodel: bool,
    encoded: bool,
    sheet: bool,
    sheet_tiles: Option<u32>,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            resolution: [160, 120],
            from: None,
            to: None,
            slow: Vec::new(),
            camera: None,
            viewmodel: false,
            encoded: true,
            sheet: false,
            sheet_tiles: None,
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

    /// With `factor` frames for each tick after `from`, through `to`.
    pub(crate) fn slow(mut self, from: u32, to: u32, factor: u32) -> Self {
        self.slow.push((from, to, factor));
        self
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

    /// With a contact sheet beside the MP4.
    pub(crate) fn with_sheet(self) -> Self {
        Self {
            sheet: true,
            ..self
        }
    }

    /// With a contact sheet and no MP4.
    pub(crate) fn sheet_only(self) -> Self {
        Self {
            encoded: false,
            ..self.with_sheet()
        }
    }

    pub(crate) fn tiles(self, tiles: u32) -> Self {
        Self {
            sheet_tiles: Some(tiles),
            ..self
        }
    }

    /// The MP4 and then the sheet, as far as it writes them. The sheet has a
    /// folder of its own, which the stand-in encoder can take away.
    pub(super) fn outputs(&self, folder: &Path) -> Vec<PathBuf> {
        let mp4 = self.encoded.then(|| folder.join("take.mp4"));
        let sheet = self.sheet.then(|| folder.join("sheet").join("take.png"));
        mp4.into_iter().chain(sheet).collect()
    }

    /// Writing `outputs`, as [`Self::outputs`] names them.
    pub(super) fn json(&self, outputs: &[PathBuf]) -> Value {
        let mut video = json!({ "resolution": self.resolution });
        for output in outputs {
            let is_sheet = output.extension().is_some_and(|name| name == "png");
            video[if is_sheet { "sheet" } else { "output" }] = json!(output);
        }
        if let Some(tiles) = self.sheet_tiles {
            video["sheet_tiles"] = json!(tiles);
        }
        for (key, tick) in [("from", self.from), ("to", self.to)] {
            if let Some(tick) = tick {
                video[key] = json!(tick);
            }
        }
        if !self.slow.is_empty() {
            let span = |&(from, to, factor): &(u32, u32, u32)| json!({ "from": from, "to": to, "factor": factor });
            video["slow"] = self.slow.iter().map(span).collect();
        }
        if let Some(camera) = &self.camera {
            video["camera"] = camera.clone();
        }
        if self.viewmodel {
            video["viewmodel"] = json!(true);
        }
        video
    }

    /// The contact sheet among `outputs`, if it writes one.
    pub(super) fn sheet_at(&self, outputs: &[PathBuf]) -> Option<Sheet> {
        let sheet = outputs.last().filter(|_| self.sheet)?;
        Some(Sheet::read(sheet, self.resolution))
    }

    /// The pictures of `rgba`, each with the tick it shows or the last before it.
    pub(super) fn pictures(&self, rgba: &[u8]) -> Vec<Shot> {
        let ticks = (self.from.unwrap_or(0)..).flat_map(|tick| {
            let slow = self
                .slow
                .iter()
                .find(|(from, to, _)| (*from..*to).contains(&tick));
            std::iter::repeat_n(tick, slow.map_or(1, |(_, _, factor)| *factor as usize))
        });
        pictures(rgba, self.resolution, ticks)
    }
}

/// What a run that recorded a video through the stand-in encoder left.
pub(crate) struct Take {
    /// Stdout, byte for byte.
    pub(crate) dump: Vec<u8>,
    pub(crate) stderr: String,
    /// Every frame the encoder was sent, in order.
    pub(crate) shots: Vec<Shot>,
    /// The contact sheet, if the run asked for one.
    pub(crate) sheet: Option<Sheet>,
}

impl Take {
    /// The frames that show a tick and no moment after one.
    pub(crate) fn ticks(&self) -> Vec<Shot> {
        let mut shots = self.shots.clone();
        shots.dedup_by_key(|shot| shot.frame.tick);
        shots
    }

    /// The frames from tick `tick` through the next, both included, in order.
    pub(crate) fn through(&self, tick: u32) -> Vec<&Shot> {
        let slow = self.shots.iter().filter(|shot| shot.frame.tick == tick);
        slow.chain([self.at(tick + 1)]).collect()
    }

    pub(crate) fn at(&self, tick: u32) -> &Shot {
        self.shots
            .iter()
            .find(|shot| shot.frame.tick == tick)
            .unwrap_or_else(|| panic!("no frame of tick {tick}"))
    }
}

/// `rgba` as pictures of `resolution`, one for each of `ticks`.
fn pictures(rgba: &[u8], [width, height]: [u32; 2], ticks: impl Iterator<Item = u32>) -> Vec<Shot> {
    let pictures = rgba.chunks_exact((width * height * 4) as usize);
    assert!(pictures.remainder().is_empty(), "a picture is cut short");
    ticks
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
    /// The contact sheet, if the run asked for one.
    pub(crate) sheet: Option<Sheet>,
}

impl Recorded {
    /// What a run of `video` left at `outputs`, in `folder`.
    pub(super) fn new(folder: tempfile::TempDir, video: &Video, outputs: &[PathBuf]) -> Self {
        Self {
            _folder: folder,
            path: outputs[0].clone(),
            resolution: video.resolution,
            sheet: video.sheet_at(outputs),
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
    /// Decoded as BT.709, limited range, so that the choice is no ffmpeg's own.
    /// What the file is tagged, [`Self::streams`] says.
    pub(crate) fn shots(&self) -> Vec<Shot> {
        let mut decode = Command::new("ffmpeg");
        decode.args(["-v", "error", "-i"]).arg(&self.path);
        decode.args(["-vf", "scale=in_color_matrix=bt709:in_range=limited"]);
        decode.args(["-f", "rawvideo", "-pix_fmt", "rgba"]);
        pictures(
            &output_of(decode, Path::new("pipe:1")),
            self.resolution,
            0..,
        )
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
