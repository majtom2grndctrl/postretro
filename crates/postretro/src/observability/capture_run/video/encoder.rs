// The ffmpeg process that turns a take's frames into an H.264 file.
// See: context/lib/rendering_pipeline.md §7.8

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, bail};

/// Frames per second of the file, one for each tick of the sim.
const FRAME_RATE: &str = "60";
/// Looked up on `PATH`, where the launch names no other.
const DEFAULT_PROGRAM: &str = "ffmpeg";

/// A running encoder. Dropped unfinished, it is stopped.
pub(super) struct Encoder {
    /// Names it in errors.
    program: PathBuf,
    child: Child,
}

impl Encoder {
    /// Starts `program`, or the `ffmpeg` on `PATH`, encoding frames of
    /// `resolution` into the file at `output`, over what it holds.
    pub(super) fn start(
        program: Option<&Path>,
        output: &Path,
        [width, height]: [u32; 2],
    ) -> Result<Self> {
        let program = program.unwrap_or(Path::new(DEFAULT_PROGRAM));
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
            .args(["-c:v", "libx264", "-movflags", "+faststart", "-f", "mp4"])
            .arg(output)
            .stdin(Stdio::piped())
            // The run's own stdout carries nothing but its document.
            .stdout(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to start `{}`", program.display()))?;
        Ok(Self {
            program: program.to_path_buf(),
            child,
        })
    }

    /// Hands over one frame of tightly packed RGBA8.
    pub(super) fn send(&mut self, rgba: &[u8]) -> Result<()> {
        self.child
            .stdin
            .as_mut()
            .context("the encoder has already been told the video ended")?
            .write_all(rgba)
            .with_context(|| format!("`{}` stopped taking frames", self.program.display()))
    }

    /// Ends the video and waits for the file to be whole.
    pub(super) fn finish(mut self) -> Result<()> {
        drop(self.child.stdin.take());
        let status = self
            .child
            .wait()
            .with_context(|| format!("failed to wait for `{}`", self.program.display()))?;
        if !status.success() {
            bail!("`{}` failed: {status}", self.program.display());
        }
        Ok(())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // Both do nothing to a child that `finish` waited for.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
