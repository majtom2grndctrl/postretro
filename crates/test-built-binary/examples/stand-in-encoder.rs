//! Stands in for ffmpeg in tests of what the engine sends it. It takes exactly
//! the command line the engine gives, keeps the frames it is sent in
//! `<output>.raw`, and encodes nothing. An example, so `cargo test` builds it
//! and `cargo build` does not.
//! See: `context/lib/testing_guide.md`

use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::process::Command;
use std::thread::{park, sleep};
use std::time::Duration;

/// Names how it misbehaves. Unset, it does not.
const MODE_VAR: &str = "STAND_IN_ENCODER";
/// How many frames it takes in the mode that dies.
const FRAMES_BEFORE_DEATH: u32 = 3;
/// The folder that one mode takes away, beside the file it writes.
const SHEET_FOLDER: &str = "sheet";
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

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Sound,
    /// Takes a while over each frame.
    Slow,
    /// Never answers what encoders it has.
    Hangs,
    /// Fails before it does anything, as one that lacks a library does.
    Broken,
    /// Starts another of itself, a sound one, and waits for it.
    Launches,
    /// Lists its encoders, none of them for H.264.
    NoH264,
    /// Fails with frames still to come.
    Dies,
    /// Takes every frame and fails then, its file half written.
    FailsAtTheEnd,
    /// Succeeds, and moves the folder [`SHEET_FOLDER`] away: whatever was to be
    /// written there after it cannot be.
    TakesTheSheetFolder,
}

impl Mode {
    fn of_environment() -> Result<Self, String> {
        match std::env::var(MODE_VAR).as_deref() {
            Err(_) => Ok(Self::Sound),
            Ok("slow") => Ok(Self::Slow),
            Ok("hangs") => Ok(Self::Hangs),
            Ok("broken") => Ok(Self::Broken),
            Ok("launches") => Ok(Self::Launches),
            Ok("no-h264") => Ok(Self::NoH264),
            Ok("dies") => Ok(Self::Dies),
            Ok("fails-at-the-end") => Ok(Self::FailsAtTheEnd),
            Ok("takes-the-sheet-folder") => Ok(Self::TakesTheSheetFolder),
            Ok(mode) => Err(format!("{MODE_VAR} has no mode `{mode}`")),
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = Mode::of_environment()?;
    match mode {
        Mode::Broken => return Err("the stand-in lacks a library".into()),
        Mode::Launches => return launch(&args),
        _ => {}
    }
    if args == ["-hide_banner", "-encoders"] {
        if mode == Mode::Hangs {
            loop {
                park();
            }
        }
        println!(" V..... = Video");
        println!(" V....D mpeg4                stand-in MPEG-4 encoder, not libx264");
        if mode != Mode::NoH264 {
            println!(" V....D libx264              stand-in H.264 encoder");
        }
        return Ok(());
    }
    let (size, output) =
        size_and_output(&args).ok_or_else(|| format!("not the engine's command line: {args:?}"))?;
    let mut kept = File::create(format!("{output}.raw"))?;
    let mut frames = io::stdin().lock();
    for taken in 0.. {
        if mode == Mode::Slow {
            sleep(SLOW_READ);
        }
        if mode == Mode::Dies && taken == FRAMES_BEFORE_DEATH {
            return Err("the stand-in died".into());
        }
        let mut frame = Vec::new();
        frames.by_ref().take(size).read_to_end(&mut frame)?;
        if frame.is_empty() {
            break;
        }
        kept.write_all(&frame)?;
    }
    fs::write(output, "no video: a stand-in wrote this")?;
    match mode {
        Mode::FailsAtTheEnd => Err("the stand-in could not finish".into()),
        Mode::TakesTheSheetFolder => {
            let folder = Path::new(output).with_file_name(SHEET_FOLDER);
            Ok(fs::rename(&folder, folder.with_extension("taken"))?)
        }
        _ => Ok(()),
    }
}

fn launch(args: &[String]) -> Result<(), Box<dyn Error>> {
    let mut launched = Command::new(std::env::current_exe()?);
    let status = launched.args(args).env_remove(MODE_VAR).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(status.to_string().into())
    }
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
