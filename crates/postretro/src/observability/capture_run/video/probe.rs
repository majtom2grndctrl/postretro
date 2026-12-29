// Whether the ffmpeg a video needs is there and can encode it, asked before the
// map loads.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Result, bail};
use thiserror::Error;

use super::encoder::{H264_ENCODER, encoder_program};
use super::process::{LONGEST_REASON, Process, Said};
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
    #[error("failed before it listed its encoders ({status}): {reason}")]
    Failed { status: ExitStatus, reason: String },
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
    let mut child = question
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(Unusable::NotStarted)?;
    let mut answer = Said::through(child.stdout.take().expect("it is piped"), LONGEST_ANSWER);
    let mut errors = Said::through(child.stderr.take().expect("it is piped"), LONGEST_REASON);
    // After both, so that it is stopped before they wait for it.
    let mut process = Process(child);
    let Ok(Some(status)) = process.exit_within(limit) else {
        return Err(Unusable::NoAnswer(limit));
    };
    if !status.success() {
        let reason = errors.reason();
        return Err(Unusable::Failed { status, reason });
    }
    if lists_h264(&answer.text()) {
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

    /// What the stand-in, misbehaving by `mode`, is found to be.
    fn answer_of(mode: &str, limit: Duration) -> Result<(), Unusable> {
        let mut question = Command::new(built_binary("stand-in-encoder"));
        question.args(["-hide_banner", "-encoders"]);
        question.env("STAND_IN_ENCODER", mode);
        ask(question, limit)
    }

    #[test]
    fn a_program_that_never_answers_is_given_up() {
        let answer = answer_of("hangs", Duration::from_millis(50));
        assert!(matches!(answer, Err(Unusable::NoAnswer(_))));
    }

    // Regression: it was reported as an ffmpeg with no H.264 encoder.
    #[test]
    fn a_program_that_fails_as_it_starts_is_refused_with_its_status_and_its_words() {
        let unusable = answer_of("broken", ANSWER_TIME).expect_err("it lists nothing");
        let Unusable::Failed { status, .. } = &unusable else {
            panic!("{unusable}");
        };
        let said = unusable.to_string();
        for part in [&status.to_string(), "the stand-in lacks a library"] {
            assert!(said.contains(part), "no `{part}` in: {said}");
        }
    }
}
