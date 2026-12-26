// The ffmpeg process that turns a take's frames into an H.264 file.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Context, Error, Result, anyhow};

use super::process::{Process, Said};
use super::queue::{Closed, FrameQueue};

pub(super) const H264_ENCODER: &str = "libx264";
/// Frames per second of the file, one for each tick of the sim.
const FRAME_RATE: &str = "60";
/// Looked up on `PATH`, where the launch names no other.
const DEFAULT_PROGRAM: &str = "ffmpeg";
/// How much of what the encoder says an error quotes.
const LONGEST_REASON: usize = 4096;
/// How long an encoder that took its last frame early may still take to end.
const ENDING_TIME: Duration = Duration::from_secs(5);

/// The program a launch encodes with: `ffmpeg`, where it names one.
pub(super) fn encoder_program(ffmpeg: Option<&Path>) -> &Path {
    ffmpeg.unwrap_or(Path::new(DEFAULT_PROGRAM))
}

/// A running encoder. Dropped unfinished, it is stopped.
pub(super) struct Encoder {
    /// Names it in errors.
    program: PathBuf,
    // Before the queue, whose thread may be waiting for it to read.
    process: Process,
    frames: FrameQueue,
    said: Said,
}

impl Encoder {
    /// Starts `ffmpeg`, or the one on `PATH`, encoding frames of `resolution`
    /// into the file at `output`, over what it holds.
    pub(super) fn start(
        ffmpeg: Option<&Path>,
        output: &Path,
        [width, height]: [u32; 2],
    ) -> Result<Self> {
        let program = encoder_program(ffmpeg);
        let child = Command::new(program)
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(["-f", "rawvideo", "-pixel_format", "rgba"])
            .arg("-video_size")
            .arg(format!("{width}x{height}"))
            .args(["-framerate", FRAME_RATE, "-i", "pipe:0"])
            // Untagged RGB input converts by BT.601 unless told, and a player
            // then shows other colours than the stills.
            .args([
                "-vf",
                "scale=in_range=full:out_range=limited:out_color_matrix=bt709,format=yuv420p",
            ])
            .args(["-color_range", "tv", "-colorspace", "bt709"])
            .args(["-color_primaries", "bt709", "-color_trc", "bt709"])
            .args(["-c:v", H264_ENCODER, "-movflags", "+faststart", "-f", "mp4"])
            .arg(output)
            .stdin(Stdio::piped())
            // The run's own stdout carries nothing but its document.
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("failed to start `{}`", program.display()))?;
        let mut process = Process(child);
        let input = process.0.stdin.take().context("the encoder has no input")?;
        let errors = process
            .0
            .stderr
            .take()
            .context("the encoder has no stderr")?;
        Ok(Self {
            program: program.to_path_buf(),
            process,
            frames: FrameQueue::writing_to(input),
            said: Said::through(errors, LONGEST_REASON),
        })
    }

    /// Hands over one frame of tightly packed RGBA8. Waits while the encoder is
    /// several frames behind.
    pub(super) fn send(&mut self, rgba: Vec<u8>) -> Result<()> {
        match self.frames.send(rgba) {
            Ok(()) => Ok(()),
            Err(Closed) => {
                let ended = self.process.exit_within(ENDING_TIME).ok().flatten();
                Err(failure(&self.program, ended, &self.said))
            }
        }
    }

    /// Ends the video and waits for the file to be whole.
    pub(super) fn finish(self) -> Result<()> {
        let Self {
            program,
            mut process,
            frames,
            said,
        } = self;
        if frames.finish().is_err() {
            let ended = process.exit_within(ENDING_TIME).ok().flatten();
            return Err(failure(&program, ended, &said));
        }
        let status = process
            .0
            .wait()
            .with_context(|| format!("failed to wait for `{}`", program.display()))?;
        if status.success() {
            Ok(())
        } else {
            Err(failure(&program, Some(status), &said))
        }
    }
}

/// Why `program` left no whole video: how it `ended`, unless it still runs, and
/// what it `said`.
fn failure(program: &Path, ended: Option<ExitStatus>, said: &Said) -> Error {
    let program = program.display();
    let Some(status) = ended else {
        return anyhow!("`{program}` stopped taking frames and did not end");
    };
    let mut reason = said.text();
    if reason.is_empty() {
        reason.push_str("it gave no reason");
    }
    anyhow!("`{program}` ended before the video was whole ({status}): {reason}")
}
