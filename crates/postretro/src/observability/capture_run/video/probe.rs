// Whether the ffmpeg a video needs is there and can encode it, asked before the
// map loads.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Result, bail};
use thiserror::Error;

use super::encoder::{H264_ENCODER, encoder_program};
use super::process::{Process, Said};
use crate::startup::cli_flags::FFMPEG_FLAG;

/// A first launch may wait for a virus scan or a cold disk.
const ANSWER_TIME: Duration = Duration::from_secs(30);
/// Many times what any build lists.
const LONGEST_ANSWER: usize = 1 << 20;

#[derive(Debug, Error)]
enum Unusable {
    #[error("did not start: {0}")]
    NotStarted(std::io::Error),
    #[error("gave no list of its encoders within {} s", .0.as_secs())]
    NoAnswer(Duration),
    #[error("has no H.264 encoder: it does not list `{H264_ENCODER}`")]
    NoH264,
}

/// Refuses an encoder that could not record a video, naming the one tried:
/// `ffmpeg`, or the one on `PATH`.
pub(in crate::observability::capture_run) fn check_encoder(ffmpeg: Option<&Path>) -> Result<()> {
    let program = encoder_program(ffmpeg);
    let mut question = Command::new(program);
    question.args(["-hide_banner", "-encoders"]);
    if let Err(unusable) = ask(question, ANSWER_TIME) {
        bail!(
            "capture.video.output needs ffmpeg, and `{}` {unusable}; name another with \
             `{FFMPEG_FLAG} <path>`, or ask for a `sheet` alone, which needs none",
            program.display()
        );
    }
    Ok(())
}

/// Runs `question`, which lists a program's encoders, for no longer than `limit`.
fn ask(mut question: Command, limit: Duration) -> Result<(), Unusable> {
    let child = question
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(Unusable::NotStarted)?;
    let mut process = Process(child);
    let answer = process
        .0
        .stdout
        .take()
        .map(|stdout| Said::through(stdout, LONGEST_ANSWER));
    if !matches!(process.exit_within(limit), Ok(Some(_))) {
        return Err(Unusable::NoAnswer(limit));
    }
    if answer.is_some_and(|answer| lists_h264(&answer.text())) {
        Ok(())
    } else {
        Err(Unusable::NoH264)
    }
}

/// Each line of the list holds an encoder's abilities, its name and what it is.
fn lists_h264(encoders: &str) -> bool {
    encoders
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some(H264_ENCODER))
}

#[cfg(test)]
mod tests {
    use postretro_test_built_binary::built_binary;

    use super::*;

    #[test]
    fn encoder_list_must_name_the_h264_encoder_itself() {
        let list = |line: &str| format!("Encoders:\n V..... = Video\n ------\n{line}\n");
        assert!(lists_h264(&list(
            " V....D libx264              libx264 H.264 / AVC (codec h264)"
        )));
        for other in [
            " V....D libx264rgb           libx264 H.264 / AVC RGB (codec h264)",
            " V....D mpeg4                MPEG-4 part 2, not libx264",
            "",
        ] {
            assert!(!lists_h264(&list(other)), "{other}");
        }
    }

    #[test]
    fn a_program_that_never_answers_is_given_up() {
        let mut question = Command::new(built_binary("stand-in-encoder"));
        question.args(["-hide_banner", "-encoders"]);
        question.env("STAND_IN_ENCODER", "hangs");
        let limit = Duration::from_millis(50);
        assert!(matches!(ask(question, limit), Err(Unusable::NoAnswer(_))));
    }
}
