//! Stands in for ffmpeg in tests of what the engine sends it. It takes exactly
//! the command line the engine gives, keeps the frames it is sent in
//! `<output>.raw`, and encodes nothing. An example, so `cargo test` builds it
//! and `cargo build` does not.
//! See: `context/lib/testing_guide.md`

use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::thread::sleep;
use std::time::Duration;

/// Names how it misbehaves. Unset, it does not.
const MODE_VAR: &str = "STAND_IN_ENCODER";
/// Longer than a small frame takes to draw. A frame larger than the pipe then
/// holds the engine back.
const SLOW_READ: Duration = Duration::from_millis(400);

const BEFORE_SIZE: [&str; 9] = [
    "-hide_banner",
    "-loglevel",
    "error",
    "-y",
    "-f",
    "rawvideo",
    "-pixel_format",
    "rgba",
    "-video_size",
];
const BEFORE_OUTPUT: [&str; 20] = [
    "-framerate",
    "60",
    "-i",
    "pipe:0",
    "-vf",
    "scale=in_range=full:out_range=limited:out_color_matrix=bt709,format=yuv420p",
    "-color_range",
    "tv",
    "-colorspace",
    "bt709",
    "-color_primaries",
    "bt709",
    "-color_trc",
    "bt709",
    "-c:v",
    "libx264",
    "-movflags",
    "+faststart",
    "-f",
    "mp4",
];

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["-hide_banner", "-encoders"] {
        println!(" V....D libx264              stand-in H.264 encoder");
        return Ok(());
    }
    let (size, output) =
        size_and_output(&args).ok_or_else(|| format!("not the engine's command line: {args:?}"))?;
    let slow = match std::env::var(MODE_VAR).as_deref() {
        Err(_) => false,
        Ok("slow") => true,
        Ok(mode) => return Err(format!("{MODE_VAR} has no mode `{mode}`").into()),
    };
    let mut kept = File::create(format!("{output}.raw"))?;
    let mut frames = io::stdin().lock();
    loop {
        if slow {
            sleep(SLOW_READ);
        }
        let mut frame = Vec::new();
        frames.by_ref().take(size).read_to_end(&mut frame)?;
        if frame.is_empty() {
            break;
        }
        kept.write_all(&frame)?;
    }
    fs::write(output, "no video: a stand-in wrote this")?;
    Ok(())
}

/// The bytes of one RGBA frame and the file to write, if `args` is the engine's
/// command line and nothing else.
fn size_and_output(args: &[String]) -> Option<(u64, &str)> {
    let (before_size, args) = args.split_at_checked(BEFORE_SIZE.len())?;
    let (size, args) = args.split_first()?;
    let (before_output, args) = args.split_at_checked(BEFORE_OUTPUT.len())?;
    let [output] = args else {
        return None;
    };
    if before_size != BEFORE_SIZE || before_output != BEFORE_OUTPUT {
        return None;
    }
    let (width, height) = size.split_once('x')?;
    Some((
        width.parse::<u64>().ok()? * height.parse::<u64>().ok()? * 4,
        output,
    ))
}
