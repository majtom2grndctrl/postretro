// One recording: the frames it wants of the run, the camera they are drawn
// from, and the files they end in.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};

use super::encoder::Encoder;
use super::publish::{Staged, publish_both};
use super::request::{SheetRequest, VideoRequest, VideoView};
use super::schedule::{FrameSchedule, VideoFrame};
use super::sheet::ContactSheet;
use crate::capture::{CameraPose, CaptureTempFile, stage_capture_png};
use crate::render::{CaptureAdapterIdentity, FirstPersonPass};

/// Gives no file its name until [`Self::finish`].
pub(in crate::observability::capture_run) struct VideoTake {
    view: VideoView,
    schedule: FrameSchedule,
    movie: Option<Movie>,
    sheet: Option<Sheet>,
}

/// The MP4 file being encoded.
struct Movie {
    // Before `file`, so it is stopped before the file is removed.
    encoder: Encoder,
    file: CaptureTempFile,
    output: PathBuf,
}

/// The contact sheet being filled.
struct Sheet {
    page: ContactSheet,
    output: PathBuf,
}

/// What one frame of a video is drawn from.
pub(in crate::observability::capture_run) enum FrameCamera {
    /// The player's own view, with or without the weapon.
    Player(FirstPersonPass),
    Placed(CameraPose),
}

impl VideoTake {
    /// Records `request` of a run of `run_ticks`, through the encoder `ffmpeg`
    /// names, or the one on `PATH`, if it asks for more than a contact sheet.
    pub(in crate::observability::capture_run) fn start(
        request: &VideoRequest,
        run_ticks: u32,
        ffmpeg: Option<&Path>,
    ) -> Result<Self> {
        let schedule = FrameSchedule::new(request, run_ticks);
        let movie = request
            .output
            .as_deref()
            .map(|output| Movie::start(ffmpeg, output, request.resolution))
            .transpose()?;
        let sheet = request
            .sheet
            .as_ref()
            .map(|SheetRequest { output, tiles }| {
                let frames = schedule.recorded_frames();
                Sheet {
                    page: ContactSheet::new(frames, *tiles, request.resolution),
                    output: output.clone(),
                }
            });
        Ok(Self {
            view: request.view.clone(),
            schedule,
            movie,
            sheet,
        })
    }

    /// The frame that shows the state after `tick` ticks.
    pub(in crate::observability::capture_run) fn frame_on(&self, tick: u32) -> VideoFrame {
        self.schedule.frame_on(tick)
    }

    /// The frames between the tick before `tick` and `tick` itself, in order.
    pub(in crate::observability::capture_run) fn frames_before(
        &self,
        tick: u32,
    ) -> impl Iterator<Item = VideoFrame> + use<> {
        self.schedule.frames_before(tick)
    }

    pub(in crate::observability::capture_run) fn camera_of(
        &self,
        frame: VideoFrame,
    ) -> FrameCamera {
        match &self.view {
            VideoView::Player { viewmodel: true } => FrameCamera::Player(FirstPersonPass::Record),
            VideoView::Player { viewmodel: false } => FrameCamera::Player(FirstPersonPass::Omit),
            VideoView::Camera(path) => FrameCamera::Placed(path.pose_at(frame.time())),
        }
    }

    /// Takes the pixels of `frame`, the next recorded one.
    pub(in crate::observability::capture_run) fn send(
        &mut self,
        frame: VideoFrame,
        rgba: Vec<u8>,
    ) -> Result<()> {
        if let Some(sheet) = &mut self.sheet {
            sheet.page.show(frame.label(), &rgba);
        }
        match &mut self.movie {
            Some(movie) => {
                let begun = Instant::now();
                movie.encoder.send(rgba).with_context(|| movie.failure())?;
                log::trace!(
                    "[Capture] waited for the encoder for {:.3} ms",
                    begun.elapsed().as_secs_f64() * 1000.0
                );
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Ends the video and gives both files their names once both are whole. On
    /// any failure neither name changes. `adapter` drew the frames.
    pub(in crate::observability::capture_run) fn finish(
        self,
        adapter: &CaptureAdapterIdentity,
    ) -> Result<()> {
        let movie = self.movie.map(Movie::finish).transpose()?;
        let sheet = self.sheet.map(|sheet| sheet.stage(adapter)).transpose()?;
        match (sheet, movie) {
            (Some(sheet), Some(movie)) => publish_both(sheet, movie),
            (Some(only), None) | (None, Some(only)) => only.publish(),
            (None, None) => Ok(()),
        }
        .context("capture.video could not take its place")
    }
}

impl Movie {
    fn start(ffmpeg: Option<&Path>, output: &Path, resolution: [u32; 2]) -> Result<Self> {
        let file = CaptureTempFile::beside(output)?;
        let encoder = Encoder::start(ffmpeg, file.path(), resolution)?;
        Ok(Self {
            encoder,
            file,
            output: output.to_path_buf(),
        })
    }

    fn finish(self) -> Result<Staged> {
        let failure = self.failure();
        self.encoder.finish().context(failure)?;
        Ok(Staged {
            file: self.file,
            output: self.output,
        })
    }

    fn failure(&self) -> String {
        format!("capture.video.output `{}` failed", self.output.display())
    }
}

impl Sheet {
    /// The finished PNG, not yet under its name.
    fn stage(self, adapter: &CaptureAdapterIdentity) -> Result<Staged> {
        let file = stage_capture_png(&self.output, self.page.rgba(), self.page.size(), adapter)
            .with_context(|| format!("capture.video.sheet `{}` failed", self.output.display()))?;
        Ok(Staged {
            file,
            output: self.output,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::sheet::tests::{RESOLUTION, frame, tiles};
    use super::*;

    #[test]
    fn sheet_shows_frames_of_the_whole_span_each_over_its_own_tick() {
        let request = VideoRequest {
            output: None,
            sheet: Some(SheetRequest {
                output: "a.png".into(),
                tiles: 24,
            }),
            resolution: RESOLUTION,
            from: 60,
            to: Some(200),
            slow: Vec::new(),
            view: VideoView::Player { viewmodel: false },
        };
        let mut take = VideoTake::start(&request, 240, None).expect("a sheet needs no encoder");
        for tick in 0..=240 {
            let shown = take.frame_on(tick);
            if shown.recorded {
                take.send(shown, frame(tick)).expect("the sheet takes it");
            }
        }
        let tiles = tiles(&take.sheet.expect("the sheet").page);
        assert_eq!(tiles.len(), 24);
        assert_eq!((tiles[0].0, tiles[23].0), (60, 200));
        for (tick, label) in tiles {
            assert_eq!(label, tick.to_string());
        }
    }
}
