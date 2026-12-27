// The ffmpeg process that turns a take's frames into an H.264 file.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Context, Error, Result, anyhow};

use super::process::{LONGEST_REASON, Process, Said, noticing_a_wait};
use super::queue::{Closed, FrameQueue};

pub(super) const H264_ENCODER: &str = "libx264";
/// Frames per second of the file, one for each tick of the sim.
const FRAME_RATE: &str = "60";
/// Looked up on `PATH`, where the launch names no other.
const DEFAULT_PROGRAM: &str = "ffmpeg";
/// How long an encoder that took its last frame early may still take to end.
const ENDING_TIME: Duration = Duration::from_secs(5);
/// How long the end of a video may take before the run says what it waits for.
const QUIET_TIME: Duration = Duration::from_secs(10);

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
    // Last, as its own drop asks.
    said: Said,
}

impl Encoder {
    /// Starts `ffmpeg`, or the one on `PATH`, encoding frames of `resolution`
    /// into the file at `output`, over what it holds.
    pub(super) fn start(
        ffmpeg: Option<&Path>,
        output: &Path,
        resolution: [u32; 2],
    ) -> Result<Self> {
        Self::running(encoding(encoder_program(ffmpeg), output, resolution)?)
    }

    fn running(mut command: Command) -> Result<Self> {
        let program = PathBuf::from(command.get_program());
        let child = command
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
            program,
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
                Err(failure(&self.program, ended, &mut self.said))
            }
        }
    }

    /// Ends the video and waits for the file to be whole.
    pub(super) fn finish(self) -> Result<()> {
        let program = self.program.clone();
        let notice = || {
            eprintln!(
                "[Capture] waiting for `{}` to finish the video",
                program.display()
            );
        };
        noticing_a_wait(QUIET_TIME, notice, || self.ended())
    }

    fn ended(self) -> Result<()> {
        // `said` first, so that it is dropped last here too.
        let Self {
            mut said,
            program,
            mut process,
            frames,
        } = self;
        if frames.finish().is_err() {
            let ended = process.exit_within(ENDING_TIME).ok().flatten();
            return Err(failure(&program, ended, &mut said));
        }
        let status = process
            .0
            .wait()
            .with_context(|| format!("failed to wait for `{}`", program.display()))?;
        if status.success() {
            Ok(())
        } else {
            Err(failure(&program, Some(status), &mut said))
        }
    }
}

/// The command that encodes the frames of `resolution` on its input into the
/// file at `output`, over what it holds.
fn encoding(program: &Path, output: &Path, [width, height]: [u32; 2]) -> Result<Command> {
    // A relative path may start with `-`, as an option does, or hold a `:`, as
    // the name of a protocol does.
    let output = std::path::absolute(output)
        .with_context(|| format!("failed to resolve `{}`", output.display()))?;
    let mut command = Command::new(program);
    command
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
        .arg(output);
    Ok(command)
}

/// Why `program` left no whole video: how it `ended`, unless it still runs, and
/// what it `said`.
fn failure(program: &Path, ended: Option<ExitStatus>, said: &mut Said) -> Error {
    let program = program.display();
    let Some(status) = ended else {
        return anyhow!("`{program}` stopped taking frames and did not end");
    };
    let reason = said.reason();
    anyhow!("`{program}` ended before the video was whole ({status}): {reason}")
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use postretro_test_built_binary::built_binary;

    use super::*;

    // Regression: Windows deletes no file that a program still holds open.
    #[test]
    fn an_encoder_dropped_behind_its_launcher_has_ended_what_it_launched() {
        let folder = tempfile::tempdir().expect("temporary directory");
        let output = folder.path().join("take.mp4");
        let mut command =
            encoding(&built_binary("stand-in-encoder"), &output, [2, 2]).expect("the command line");
        command.env("STAND_IN_ENCODER", "launches");
        let mut encoder = Encoder::running(command).expect("the launcher starts");
        encoder.send(vec![0; 16]).expect("it takes a frame");
        // The launched one makes this file when it starts.
        let started = output.with_extension("mp4.raw");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !started.exists() {
            assert!(Instant::now() < deadline, "nothing was launched");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(encoder);
        // And this one last, when it has read every frame.
        assert!(output.exists(), "what it launched still runs");
    }
}
