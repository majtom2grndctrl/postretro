// The `capture.video` key: its JSON, the checks on it, and the typed request.
// See: context/lib/rendering_pipeline.md §7.8

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer};
use thiserror::Error;

use super::camera_json::{CameraError, CameraJson};
use super::camera_path::CameraPath;
use super::sheet::page_size;
use super::slow::{SlowError, SlowSpan, check_spans, slow_spans};
use crate::capture::{ViewError, validate_resolution};
use crate::json_key::named;
use crate::observability::runspec::present;

/// A video of a span of the run. It writes `output`, `sheet` or both, each path
/// resolved against the working directory, as the runspec's `map` is.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VideoRequest {
    /// The MP4 file.
    pub(crate) output: Option<PathBuf>,
    pub(crate) sheet: Option<SheetRequest>,
    /// Both even with an `output`: H.264 halves the colour planes.
    pub(crate) resolution: [u32; 2],
    /// The tick of the first recorded frame.
    pub(crate) from: u32,
    /// The tick of the last. `None` records to the run's end.
    pub(crate) to: Option<u32>,
    /// In tick order, none over another.
    pub(crate) slow: Vec<SlowSpan>,
    pub(crate) view: VideoView,
}

/// A contact sheet of the video, which needs no encoder.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SheetRequest {
    /// The PNG file.
    pub(crate) output: PathBuf,
    /// How many tiles it has, if the video has as many frames.
    pub(crate) tiles: u32,
}

/// Where a video looks from, on every tick of its run. The weapon belongs to
/// the player's own view, so only that view can ask for it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum VideoView {
    Player { viewmodel: bool },
    Camera(CameraPath),
}

/// How many tiles a sheet may be asked for. Two hold the video's ends.
const SHEET_TILES: RangeInclusive<u32> = 2..=256;
const DEFAULT_SHEET_TILES: u32 = 24;
/// A sheet's whole page is held in memory, at four bytes a pixel. Only frames
/// many times taller than wide come near this.
const MOST_SHEET_PIXELS: u64 = 200_000_000;

#[derive(Debug, Error)]
pub(in crate::observability::capture_run) enum VideoError {
    #[error("capture.video needs an `output`, a `sheet` or both")]
    NothingToWrite,
    #[error("capture.video.output must name an .mp4 file, got `{}`", .output.display())]
    NotMp4 { output: PathBuf },
    #[error("capture.video.sheet must name a .png file, got `{}`", .sheet.display())]
    NotPng { sheet: PathBuf },
    #[error("capture.video.sheet_tiles = {tiles} must be from {} to {}", SHEET_TILES.start(), SHEET_TILES.end())]
    SheetTiles { tiles: u32 },
    #[error("capture.video.sheet_tiles needs a `sheet` to put them on")]
    TilesWithoutSheet,
    #[error(
        "capture.video.sheet would be {width}x{height} pixels with all its tiles, more than {} million; ask for fewer `sheet_tiles` or a `resolution` less tall for its width",
        MOST_SHEET_PIXELS / 1_000_000
    )]
    SheetTooLarge { width: u32, height: u32 },
    // `refusal`, not `source`: the message already carries it.
    #[error("capture.video: {refusal}")]
    Resolution { refusal: ViewError },
    #[error(
        "capture.video.resolution {width}x{height} must be even both ways to encode an `output`"
    )]
    OddResolution { width: u32, height: u32 },
    #[error(transparent)]
    Slow(#[from] SlowError),
    #[error(transparent)]
    Camera(#[from] CameraError),
    #[error(
        "capture.video.viewmodel cannot be true beside `camera`; the weapon belongs to the player's own view"
    )]
    ViewmodelBesideCamera,
}

/// A tick of the video that its run does not have.
#[derive(Debug, Error)]
pub(crate) enum VideoTickError {
    #[error("capture.video.to = {to} is past the run's end; ticks is {ticks}")]
    ToPastEnd { to: u32, ticks: u32 },
    #[error(
        "capture.video.from = {from} must be less than capture.video.to = {to}, which is the run's `ticks` when left out"
    )]
    EmptySpan { from: u32, to: u32 },
    #[error(
        "capture.video.slow[{index}] runs from tick {} to {}, outside the recorded span, {from} to {to}",
        .span.from,
        .span.to
    )]
    SlowOutsideSpan {
        index: usize,
        span: SlowSpan,
        from: u32,
        to: u32,
    },
    #[error("capture.video.camera[{index}].tick = {tick} is past the run's end; ticks is {ticks}")]
    CameraPastEnd { index: usize, tick: u32, ticks: u32 },
}

impl VideoRequest {
    /// The tick of the last recorded frame, in a run of `run_ticks`.
    pub(super) fn last_tick(&self, run_ticks: u32) -> u32 {
        self.to.unwrap_or(run_ticks)
    }

    /// Holds every tick the request names to a run of `run_ticks`.
    pub(crate) fn check_ticks(&self, run_ticks: u32) -> Result<(), VideoTickError> {
        let (from, to) = (self.from, self.last_tick(run_ticks));
        if to > run_ticks {
            return Err(VideoTickError::ToPastEnd {
                to,
                ticks: run_ticks,
            });
        }
        if from >= to {
            return Err(VideoTickError::EmptySpan { from, to });
        }
        let outside = |span: &SlowSpan| span.from < from || span.to > to;
        if let Some(index) = self.slow.iter().position(outside) {
            return Err(VideoTickError::SlowOutsideSpan {
                index,
                span: self.slow[index],
                from,
                to,
            });
        }
        let VideoView::Camera(path) = &self.view else {
            return Ok(());
        };
        match path
            .keys()
            .iter()
            .enumerate()
            .find(|(_, key)| key.tick > run_ticks)
        {
            Some((index, key)) => Err(VideoTickError::CameraPastEnd {
                index,
                tick: key.tick,
                ticks: run_ticks,
            }),
            None => Ok(()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a `capture.video` object")]
pub(in crate::observability::capture_run) struct VideoJson {
    #[serde(default, deserialize_with = "output")]
    output: Option<PathBuf>,
    #[serde(default, deserialize_with = "sheet")]
    sheet: Option<PathBuf>,
    #[serde(default, deserialize_with = "sheet_tiles")]
    sheet_tiles: Option<u32>,
    #[serde(deserialize_with = "resolution")]
    resolution: [u32; 2],
    #[serde(default, deserialize_with = "from")]
    from: u32,
    #[serde(default, deserialize_with = "to")]
    to: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    camera: Option<CameraJson>,
    #[serde(default, deserialize_with = "viewmodel")]
    viewmodel: bool,
    #[serde(default, deserialize_with = "slow_spans")]
    slow: Vec<SlowSpan>,
}

fn output<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<PathBuf>, D::Error> {
    named("capture.video.output", deserializer).map(Some)
}

fn sheet<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<PathBuf>, D::Error> {
    named("capture.video.sheet", deserializer).map(Some)
}

fn sheet_tiles<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    named("capture.video.sheet_tiles", deserializer).map(Some)
}

fn resolution<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u32; 2], D::Error> {
    named("capture.video.resolution", deserializer)
}

fn from<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    named("capture.video.from", deserializer)
}

fn to<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    named("capture.video.to", deserializer).map(Some)
}

fn viewmodel<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    named("capture.video.viewmodel", deserializer)
}

impl VideoJson {
    pub(in crate::observability::capture_run) fn checked(self) -> Result<VideoRequest, VideoError> {
        if self.output.is_none() && self.sheet.is_none() {
            return Err(VideoError::NothingToWrite);
        }
        if let Some(output) = &self.output
            && !has_extension(output, "mp4")
        {
            return Err(VideoError::NotMp4 {
                output: output.clone(),
            });
        }
        let sheet = checked_sheet(self.sheet, self.sheet_tiles)?;
        validate_resolution(self.resolution)
            .map_err(|refusal| VideoError::Resolution { refusal })?;
        let [width, height] = self.resolution;
        if self.output.is_some() && (width % 2 != 0 || height % 2 != 0) {
            return Err(VideoError::OddResolution { width, height });
        }
        if let Some(sheet) = &sheet {
            check_page(sheet.tiles, self.resolution)?;
        }
        check_spans(&self.slow)?;
        let view = match self.camera {
            Some(_) if self.viewmodel => return Err(VideoError::ViewmodelBesideCamera),
            Some(camera) => VideoView::Camera(camera.checked()?),
            None => VideoView::Player {
                viewmodel: self.viewmodel,
            },
        };
        Ok(VideoRequest {
            output: self.output,
            sheet,
            resolution: self.resolution,
            from: self.from,
            to: self.to,
            slow: self.slow,
            view,
        })
    }
}

fn checked_sheet(
    sheet: Option<PathBuf>,
    tiles: Option<u32>,
) -> Result<Option<SheetRequest>, VideoError> {
    let Some(sheet) = sheet else {
        return match tiles {
            Some(_) => Err(VideoError::TilesWithoutSheet),
            None => Ok(None),
        };
    };
    if !has_extension(&sheet, "png") {
        return Err(VideoError::NotPng { sheet });
    }
    let tiles = tiles.unwrap_or(DEFAULT_SHEET_TILES);
    if !SHEET_TILES.contains(&tiles) {
        return Err(VideoError::SheetTiles { tiles });
    }
    Ok(Some(SheetRequest {
        output: sheet,
        tiles,
    }))
}

fn check_page(tiles: u32, resolution: [u32; 2]) -> Result<(), VideoError> {
    let [width, height] = page_size(tiles, resolution);
    if u64::from(width) * u64::from(height) > MOST_SHEET_PIXELS {
        return Err(VideoError::SheetTooLarge { width, height });
    }
    Ok(())
}

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod tests;
